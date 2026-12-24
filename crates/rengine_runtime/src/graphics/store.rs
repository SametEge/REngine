//! The graphics settings on disk.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

use rengine_ui::graphics::{Api, CardId, Quality, Settings};
use serde::{Deserialize, Deserializer, Serialize};

use crate::studio::settings;

/// Everything that a person chose. The rest follows the computer, so another card or a later
/// version can start with something better.
///
/// Unknown fields are ignored, because the file may come from a newer version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Choice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api: Option<Api>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
    /// The inner value is none for a person who wants no limit. That is `null` in the file.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub limit: Option<Option<u16>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vsync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<bool>,
}

fn present<'de, D: Deserializer<'de>>(source: D) -> Result<Option<Option<u16>>, D::Error> {
    Option::deserialize(source).map(Some)
}

impl Choice {
    /// Note what differs. The card and the interface have to prove themselves first.
    pub fn note(&mut self, old: &Settings, new: &Settings) {
        if new.quality != old.quality {
            self.quality = Some(new.quality);
        }
        if new.limit != old.limit {
            self.limit = Some(new.limit);
        }
        if new.vsync != old.vsync {
            self.vsync = Some(new.vsync);
        }
        if new.overlay != old.overlay {
            self.overlay = Some(new.overlay);
        }
    }
}

fn path(root: &Path) -> PathBuf {
    root.join("settings/graphics.json")
}

/// Read the choice. A profile from before these settings has no file and no choice yet.
pub(crate) fn load(root: &Path) -> io::Result<Choice> {
    settings::read(&path(root))
}

fn save(root: &Path, choice: &Choice) -> io::Result<()> {
    let path = path(root);
    settings::stage(&path, load(root), choice)?.persist(path)?;
    Ok(())
}

type Task = Box<dyn FnOnce() + Send>;

/// Writes files one after the other without holding up a frame. Dropping it waits for them.
pub(crate) struct Store {
    root: Option<PathBuf>,
    tasks: Option<mpsc::Sender<Task>>,
    worker: Option<JoinHandle<()>>,
    failed: Arc<AtomicBool>,
}

impl Store {
    /// Without a folder nothing is remembered.
    pub fn new(root: Option<&Path>) -> Self {
        Self {
            root: root.map(Path::to_owned),
            tasks: None,
            worker: None,
            failed: Arc::default(),
        }
    }

    /// Remember the choice.
    pub fn save(&mut self, choice: Choice) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let failed = Arc::clone(&self.failed);
        self.run(move || {
            // Only the outcome of the latest attempt matters.
            failed.store(save(&root, &choice).is_err(), Ordering::Relaxed);
        });
    }

    /// Whether the choice could not be saved since the last call.
    pub fn failed(&self) -> bool {
        self.failed.swap(false, Ordering::Relaxed)
    }

    /// Run something on the thread of the files.
    pub fn run(&mut self, task: impl FnOnce() + Send + 'static) {
        if self.tasks.is_none() {
            let (sender, tasks) = mpsc::channel::<Task>();
            let worker = std::thread::Builder::new()
                .name("rengine-graphics-files".into())
                .spawn(move || tasks.into_iter().for_each(|task| task()));
            self.worker = worker.ok();
            self.tasks = Some(sender);
        }
        let sent = (self.tasks.as_ref()).is_some_and(|tasks| tasks.send(Box::new(task)).is_ok());
        if !sent {
            self.failed.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.tasks = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    type Test = Result<(), Box<dyn std::error::Error>>;

    fn write(root: &Path, text: &str) -> io::Result<()> {
        fs::create_dir_all(root.join("settings"))?;
        fs::write(path(root), text)
    }

    #[test]
    fn only_what_a_person_changed_is_written() -> Test {
        let dir = tempfile::tempdir()?;
        let mut choice = Choice::default();
        let old = Settings::default();
        let mut new = old.clone();
        choice.note(&old, &new);
        assert_eq!(choice, Choice::default());
        new.overlay = true;
        new.limit = None;
        // The card is noted only after it drew.
        new.api = Some(Api::Dx12);
        choice.note(&old, &new);
        save(dir.path(), &choice)?;
        let text = fs::read_to_string(path(dir.path()))?;
        assert_eq!(text, r#"{"limit":null,"overlay":true}"#);
        assert_eq!(load(dir.path())?, choice);
        choice.api = Some(Api::Vulkan);
        choice.card = Some(CardId {
            vendor: 1,
            device: 2,
            name: "Card".into(),
        });
        new.quality.scale = 77;
        new.vsync = false;
        choice.note(&old, &new);
        save(dir.path(), &choice)?;
        assert_eq!(load(dir.path())?, choice);
        assert_eq!(choice.quality.map(|q| q.scale), Some(77));
        Ok(())
    }

    #[test]
    fn old_partial_and_newer_files_still_open() -> Test {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        // A profile from before the graphics settings.
        assert_eq!(load(root)?, Choice::default());
        write(root, "{}")?;
        assert_eq!(load(root)?, Choice::default());
        write(
            root,
            r#"{"api":"vulkan","card":{"name":"Card"},"quality":{"scale":60},"limit":144,"hdr":{"nits":400}}"#,
        )?;
        let choice = load(root)?;
        assert_eq!(choice.api, Some(Api::Vulkan));
        assert_eq!(
            choice.card.map(|c| (c.device, c.name)),
            Some((0, "Card".into()))
        );
        assert_eq!(choice.limit, Some(Some(144)));
        // Options that the file does not know keep their usual value.
        let usual = Quality::default();
        assert_eq!(choice.quality, Some(Quality { scale: 60, ..usual }));
        assert_eq!((choice.vsync, choice.overlay), (None, None));
        Ok(())
    }

    #[test]
    fn a_damaged_file_is_reported_and_its_bytes_are_kept() -> Test {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for damaged in [
            "",
            "[]",
            "{\"api\":\"glide\"}",
            "{\"limit\":-4}",
            "{\"vsync\":",
        ] {
            write(root, damaged)?;
            assert!(load(root).is_err(), "{damaged}");
        }
        let broken = "{\"vsync\":";
        let mut store = Store::new(Some(root));
        store.save(Choice {
            vsync: Some(false),
            ..Default::default()
        });
        drop(store);
        assert_eq!(load(root)?.vsync, Some(false));
        let kept = fs::read_dir(root.join("settings"))?
            .flatten()
            .filter(|f| f.path() != path(root))
            .filter(|f| fs::read_to_string(f.path()).is_ok_and(|text| text == broken))
            .count();
        assert_eq!(kept, 1);
        Ok(())
    }

    #[test]
    fn the_last_of_many_changes_is_on_disk_when_the_editor_closes() -> Test {
        let dir = tempfile::tempdir()?;
        let mut store = Store::new(Some(dir.path()));
        for fps in 30..90 {
            store.save(Choice {
                limit: Some(Some(fps)),
                ..Default::default()
            });
        }
        drop(store);
        assert_eq!(load(dir.path())?.limit, Some(Some(89)));
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_be_written_is_reported_once() -> Test {
        let dir = tempfile::tempdir()?;
        // A folder in the place of the file.
        fs::create_dir_all(path(dir.path()))?;
        let mut store = Store::new(Some(dir.path()));
        assert!(!store.failed());
        store.save(Choice::default());
        let (sender, done) = mpsc::channel();
        store.run(move || {
            let _ = sender.send(());
        });
        done.recv()?;
        assert!(store.failed());
        assert!(!store.failed());
        // Without a profile folder there is nothing to report.
        let mut homeless = Store::new(None);
        homeless.save(Choice::default());
        assert!(!homeless.failed());
        Ok(())
    }
}

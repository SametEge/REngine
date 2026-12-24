//! Notices a graphics driver that takes the whole editor down.
//!
//! Such a crash leaves no error that could be handled. So the name of an interface is written
//! down before its driver loads, and crossed out after the first pictures. A name that is still
//! there at the next start belongs to a start that never finished.

use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use rengine_ui::graphics::Api;
use serde::{Deserialize, Serialize};

const MAX_BYTES: u64 = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    /// Interfaces whose drivers are loading or draw their first pictures. An interface that
    /// starts twice at the same time is listed twice.
    starting: Vec<Api>,
    /// Interfaces with a start that did not finish.
    skipped: Vec<Api>,
}

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    /// Open and locked during a start. Another editor must not take that for a crash.
    file: Option<fs::File>,
    note: Note,
    /// The editor closes. A thread that still opens a device does not matter any more.
    closed: bool,
}

/// Shared by the threads that load drivers and write files. Its functions wait for the disk.
#[derive(Clone, Default)]
pub(crate) struct Guard(Arc<Mutex<State>>);

impl Guard {
    /// Look for a start that did not finish. Without a folder nothing is remembered.
    pub fn open(root: Option<&Path>) -> Self {
        let mut state = State {
            path: root.map(|root| root.join("settings/graphics-start.json")),
            ..Default::default()
        };
        // A missing file is the usual case. A locked one belongs to an editor that starts at
        // this moment.
        if let Some(file) = state
            .path
            .as_deref()
            .and_then(|path| lock(path, false).ok())
        {
            state.note = read(&file).unwrap_or_default();
            state.file = Some(file);
            state.change(|note| {
                for api in std::mem::take(&mut note.starting) {
                    note.skip(api);
                }
            });
            state.file = None;
        }
        Self(Arc::new(Mutex::new(state)))
    }

    /// Interfaces that must not start on their own again.
    pub fn skipped(&self) -> Vec<Api> {
        self.state().note.skipped.clone()
    }

    /// The driver of this interface loads next.
    pub fn arm(&self, api: Api) {
        let mut state = self.state();
        if !state.closed {
            state.change(|note| note.starting.push(api));
        }
    }

    /// The start of this interface ended without a crash.
    pub fn clear(&self, api: Api) {
        self.state().change(|note| {
            if let Some(at) = note.starting.iter().position(|other| *other == api) {
                note.starting.remove(at);
            }
        });
    }

    /// The editor closes in the usual way.
    pub fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.change(|note| note.starting.clear());
    }

    /// Never start this interface on its own again.
    pub fn skip(&self, api: Api) {
        self.state().change(|note| note.skip(api));
    }

    /// The person wants to try this interface again.
    pub fn forgive(&self, api: Api) {
        self.state()
            .change(|note| note.skipped.retain(|other| *other != api));
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Note {
    fn skip(&mut self, api: Api) {
        if !self.skipped.contains(&api) {
            self.skipped.push(api);
        }
    }
}

impl State {
    /// Change the note on disk. A guard that cannot write must not prevent a start.
    fn change(&mut self, edit: impl FnOnce(&mut Note)) {
        let old = self.note.clone();
        edit(&mut self.note);
        if self.note == old {
            return;
        }
        if self.file.is_none() {
            self.file = self.path.as_deref().and_then(|path| lock(path, true).ok());
        }
        if let Some(file) = &self.file {
            let _ = write(file, &self.note);
        }
        if self.note.starting.is_empty() {
            self.file = None;
        }
    }
}

fn lock(path: &Path, create: bool) -> io::Result<fs::File> {
    if let (true, Some(folder)) = (create, path.parent()) {
        fs::create_dir_all(folder)?;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)?;
    file.try_lock()?;
    Ok(file)
}

fn read(file: &fs::File) -> Option<Note> {
    let mut bytes = vec![];
    file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Replace the content in place, since a lock belongs to the file and not to its name.
fn write(mut file: &fs::File, note: &Note) -> io::Result<()> {
    let bytes = serde_json::to_vec(note)?;
    file.rewind()?;
    file.write_all(&bytes)?;
    file.set_len(bytes.len() as u64)?;
    // A graphics driver can also take the whole system down.
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn an_unfinished_start_is_remembered_until_the_person_chooses_it_again() -> Test {
        let dir = tempfile::tempdir()?;
        let root = Some(dir.path());
        let first = Guard::open(root);
        assert_eq!(first.skipped(), []);
        first.arm(Api::Vulkan);
        // The driver ended the program here. The system releases the lock.
        drop(first);
        let second = Guard::open(root);
        assert_eq!(second.skipped(), [Api::Vulkan]);
        second.arm(Api::Dx12);
        second.clear(Api::Dx12);
        drop(second);
        // A good start with another interface changes nothing about the first one.
        let third = Guard::open(root);
        assert_eq!(third.skipped(), [Api::Vulkan]);
        third.forgive(Api::Vulkan);
        drop(third);
        assert_eq!(Guard::open(root).skipped(), []);
        Ok(())
    }

    #[test]
    fn a_second_editor_does_not_take_a_running_start_for_a_crash() -> Test {
        let dir = tempfile::tempdir()?;
        let root = Some(dir.path());
        let first = Guard::open(root);
        first.arm(Api::Vulkan);
        let second = Guard::open(root);
        assert_eq!(second.skipped(), []);
        // It starts without a guard and leaves the note alone.
        second.arm(Api::Dx12);
        second.clear(Api::Dx12);
        drop(second);
        first.clear(Api::Vulkan);
        assert_eq!(Guard::open(root).skipped(), []);
        // The first one is still protected during its next start.
        first.arm(Api::Dx12);
        drop(first);
        assert_eq!(Guard::open(root).skipped(), [Api::Dx12]);
        Ok(())
    }

    #[test]
    fn starts_at_the_same_time_are_kept_apart() -> Test {
        let dir = tempfile::tempdir()?;
        let root = Some(dir.path());
        let guard = Guard::open(root);
        // The search for cards loads both drivers while a device opens with one of them.
        guard.arm(Api::Dx12);
        guard.arm(Api::Vulkan);
        guard.arm(Api::Dx12);
        guard.clear(Api::Dx12);
        guard.clear(Api::Vulkan);
        drop(guard);
        let guard = Guard::open(root);
        assert_eq!(guard.skipped(), [Api::Dx12]);
        guard.arm(Api::Vulkan);
        guard.arm(Api::Metal);
        guard.close();
        // A thread that is late does not spoil the usual end.
        guard.arm(Api::Vulkan);
        drop(guard);
        assert_eq!(Guard::open(root).skipped(), [Api::Dx12]);
        Ok(())
    }

    #[test]
    fn a_driver_without_an_answer_is_skipped_during_and_after_the_start() -> Test {
        let dir = tempfile::tempdir()?;
        let root = Some(dir.path());
        let guard = Guard::open(root);
        guard.arm(Api::Vulkan);
        guard.skip(Api::Vulkan);
        guard.skip(Api::Vulkan);
        guard.clear(Api::Vulkan);
        guard.arm(Api::Dx12);
        // The lock lasts until the start is over.
        assert_eq!(Guard::open(root).skipped(), []);
        guard.clear(Api::Dx12);
        assert_eq!(guard.skipped(), [Api::Vulkan]);
        assert_eq!(Guard::open(root).skipped(), [Api::Vulkan]);
        guard.skip(Api::Dx12);
        assert_eq!(Guard::open(root).skipped(), [Api::Vulkan, Api::Dx12]);
        Ok(())
    }

    #[test]
    fn damaged_notes_and_a_missing_folder_do_not_prevent_a_start() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings/graphics-start.json");
        fs::create_dir_all(dir.path().join("settings"))?;
        for text in ["", "{", "[1]", "{\"starting\":[\"glide\"]}", "{}"] {
            fs::write(&path, text)?;
            assert_eq!(Guard::open(Some(dir.path())).skipped(), [], "{text}");
        }
        // A shorter note leaves nothing of a longer one behind.
        let long = format!("{{\"starting\":[\"dx12\"]}}{}", " ".repeat(300));
        fs::write(&path, long)?;
        assert_eq!(Guard::open(Some(dir.path())).skipped(), [Api::Dx12]);
        assert_eq!(
            fs::read_to_string(&path)?,
            r#"{"starting":[],"skipped":["dx12"]}"#
        );
        let homeless = Guard::open(None);
        homeless.arm(Api::Vulkan);
        homeless.skip(Api::Vulkan);
        homeless.close();
        assert_eq!(homeless.skipped(), [Api::Vulkan]);
        // A file in the place of the folder.
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, "")?;
        let guard = Guard::open(Some(&blocked));
        guard.arm(Api::Vulkan);
        guard.close();
        assert_eq!(guard.skipped(), []);
        Ok(())
    }
}

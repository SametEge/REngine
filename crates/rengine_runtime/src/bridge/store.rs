//! Keeps the file with the switch and the permissions up to date.
//!
//! One thread writes every decision of the person. It also notices when another window of the
//! editor changed the file, so that a program that was locked out there is locked out here.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::Duration,
};

use rengine_mcp::access::Access;

pub(super) const UNSAVED: &str = "Could not save the permissions for AI programs. They apply until you close REngine. Check free space and file permissions.";
pub(super) const DAMAGED: &str = "The permissions for AI programs could not be read. All of them are off until you allow a program again.";

/// Time between two looks at the file.
const WATCH: Duration = Duration::from_secs(2);

type Edit = Box<dyn FnOnce(&mut Access) + Send>;

/// News about the file.
pub(super) struct Stored {
    /// Content of the file, or nothing if it could not be written.
    pub access: Option<Access>,
    /// Decisions of this window that are part of the news.
    pub edits: usize,
}

/// Thread that owns the file. Dropping it writes what is left first.
pub(super) struct Writer {
    sender: Option<mpsc::Sender<Edit>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// `known` is the content that the editor already has.
    pub fn start(
        root: PathBuf,
        mut known: Access,
        post: impl Fn(Stored) + Send + 'static,
    ) -> Option<Self> {
        let (sender, edits) = mpsc::channel::<Edit>();
        let work = move || {
            let mut seen = None;
            loop {
                match edits.recv_timeout(WATCH) {
                    Ok(first) => {
                        let mut all = vec![first];
                        all.extend(edits.try_iter());
                        let count = all.len();
                        let access = write(&root, all).ok();
                        known = access.clone().unwrap_or(known);
                        post(Stored {
                            access,
                            edits: count,
                        });
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let now = stamp(&root);
                        // A damaged file changes nothing for programs that are already in.
                        if now != seen
                            && let Ok(access) = Access::load(&root)
                            && access != known
                        {
                            known = access.clone();
                            post(Stored {
                                access: Some(access),
                                edits: 0,
                            });
                        }
                        seen = now;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        };
        let thread = thread::Builder::new()
            .name("rengine-bridge-store".into())
            .spawn(work)
            .ok()?;
        Some(Self {
            sender: Some(sender),
            thread: Some(thread),
        })
    }

    pub fn write(&self, edit: impl FnOnce(&mut Access) + Send + 'static) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(Box::new(edit));
        }
    }
}

impl Drop for Writer {
    /// A permission that was taken back right before the end must not return tomorrow.
    fn drop(&mut self) {
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn file(root: &Path) -> PathBuf {
    root.join("bridge").join("access.json")
}

/// Changes whenever somebody replaces the file.
fn stamp(root: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = fs::metadata(file(root)).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn write(root: &Path, edits: Vec<Edit>) -> io::Result<Access> {
    // The person knows about the damage and decided again. The old file stays next to the new
    // one, because a newer version of the editor may still understand it.
    if Access::load(root).is_err_and(|error| error.kind() == io::ErrorKind::InvalidData) {
        fs::rename(file(root), root.join("bridge").join("access-old.json"))?;
    }
    Access::change(root, |access| {
        for edit in edits {
            edit(access);
        }
    })
}

#[cfg(test)]
mod tests {
    use rengine_mcp::{Agent, Permissions};
    use uuid::Uuid;

    use super::*;

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn every_decision_reaches_the_file_before_the_editor_ends() -> Test {
        let root = tempfile::tempdir()?;
        let (one, two) = (Uuid::new_v4(), Uuid::new_v4());
        let (sender, news) = mpsc::channel();
        let writer = Writer::start(root.path().to_owned(), Access::default(), move |stored| {
            let _ = sender.send(stored);
        })
        .ok_or("no thread")?;
        writer.write(|access| access.enabled = true);
        for _ in 0..50 {
            writer.write(move |access| access.allow(Agent::Codex, one, Permissions::reviewed()));
            writer.write(move |access| access.refuse(Agent::Codex, one));
        }
        writer.write(move |access| access.allow(Agent::Cursor, two, Permissions::default()));
        drop(writer);
        let read = Access::load(root.path())?;
        assert_eq!(read.allowed(Agent::Codex, one), None);
        assert_eq!(
            read.allowed(Agent::Cursor, two),
            Some(Permissions::default())
        );
        // The editor hears about each of them exactly once.
        let all: Vec<_> = news.iter().collect();
        assert_eq!(all.iter().map(|stored| stored.edits).sum::<usize>(), 102);
        assert_eq!(all.last().and_then(|s| s.access.clone()), Some(read));
        Ok(())
    }

    #[test]
    fn a_change_of_another_window_arrives() -> Test {
        let root = tempfile::tempdir()?;
        let project = Uuid::new_v4();
        let (sender, news) = mpsc::channel();
        let first = Access::change(root.path(), |access| {
            access.enabled = true;
            access.allow(Agent::Codex, project, Permissions::reviewed());
        })?;
        let _writer = Writer::start(root.path().to_owned(), first, move |stored| {
            let _ = sender.send(stored);
        });
        Access::change(root.path(), |access| access.refuse(Agent::Codex, project))?;
        let stored = news.recv_timeout(WATCH * 5)?;
        assert_eq!(stored.edits, 0);
        let access = stored.access.ok_or("no content")?;
        assert!(access.enabled && access.allowed(Agent::Codex, project).is_none());
        // Nothing new, no news.
        assert!(news.recv_timeout(WATCH * 3 / 2).is_err());
        Ok(())
    }

    #[test]
    fn a_damaged_file_is_kept_next_to_the_new_one() -> Test {
        let root = tempfile::tempdir()?;
        let project = Uuid::new_v4();
        fs::create_dir(root.path().join("bridge"))?;
        fs::write(file(root.path()), "{")?;
        let writer = Writer::start(root.path().to_owned(), Access::default(), |_| {});
        writer
            .as_ref()
            .ok_or("no thread")?
            .write(move |access| access.allow(Agent::Codex, project, Permissions::default()));
        drop(writer);
        let access = Access::load(root.path())?;
        // The switch was off for the person after the damage, and stays off.
        assert!(!access.enabled && access.projects.contains_key(&project));
        let old = root.path().join("bridge").join("access-old.json");
        assert_eq!(fs::read_to_string(old)?, "{");
        Ok(())
    }
}

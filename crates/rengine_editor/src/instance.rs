//! One editor for each user profile. A later start hands its project over and ends.
//!
//! The first editor holds a lock on a file in the folder `running` of the profile. Windows frees
//! it when the process ends, also after a crash. A second file names a pipe. A later start sends
//! one line of JSON with its project there and waits until the window is in front.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    runtime::{Builder, Runtime},
    time::{sleep, timeout},
};
use uuid::Uuid;

/// Folder in the profile for everything that belongs to a running editor.
pub(crate) const FOLDER: &str = "running";
const LOCK: &str = "editor.lock";
const ADDRESS: &str = "editor.json";
/// Longest line that either side reads.
const LONGEST: u64 = 64 << 10;
/// An editor that needs longer than this is stuck.
const PATIENCE: Duration = Duration::from_secs(15);
/// Time between two attempts.
const PAUSE: Duration = Duration::from_millis(50);

/// Why this start neither becomes the editor nor reaches the open one.
#[derive(Debug, Error)]
pub enum Error {
    /// The folder in the profile cannot be used, so nobody can tell whether an editor is open.
    #[error("the settings folder cannot be used: {0}")]
    Folder(#[from] io::Error),
    /// An editor is open but does not react.
    #[error("the open editor does not answer")]
    Silent,
}

/// The place of the only editor of a profile. Dropping it lets the next start take over.
pub struct Seat {
    folder: PathBuf,
    _lock: File,
}

/// Result of [`enter`].
pub enum Place {
    /// No other editor is open.
    First(Seat),
    /// The open editor came to the front and took the project.
    Shown,
}

#[derive(Serialize, Deserialize)]
struct Address {
    pipe: Uuid,
}

#[derive(Serialize, Deserialize)]
struct Request {
    project: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    shown: bool,
}

/// Only the number is stored, so a changed file cannot lead to another computer.
fn pipe_name(id: Uuid) -> String {
    format!(r"\\.\pipe\rengine-start-{id}")
}

fn runtime() -> io::Result<Runtime> {
    Builder::new_current_thread().enable_all().build()
}

async fn send(pipe: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    pipe.write_all(&line).await?;
    pipe.flush().await
}

async fn receive<T: DeserializeOwned>(pipe: &mut (impl AsyncRead + Unpin)) -> io::Result<T> {
    let mut line = Vec::new();
    BufReader::new(pipe.take(LONGEST))
        .read_until(b'\n', &mut line)
        .await?;
    Ok(serde_json::from_slice(&line)?)
}

/// Whether an editor of this profile is open. Nothing is created or changed.
#[must_use]
pub fn is_open(profile: &Path) -> bool {
    File::open(profile.join(FOLDER).join(LOCK))
        .is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

impl Seat {
    /// Take the place, unless an open editor has it.
    ///
    /// # Errors
    ///
    /// The folder or the lock cannot be used.
    pub fn take(profile: &Path) -> io::Result<Option<Self>> {
        let folder = profile.join(FOLDER);
        fs::create_dir_all(&folder)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                folder,
                _lock: lock,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Answer later starts on a thread of its own until the process ends.
    ///
    /// `show` gets the project of the other start. It tells whether the window is in front now.
    ///
    /// # Errors
    ///
    /// The pipe, its address or the thread cannot be created. Later starts find no answer then.
    pub fn listen<S, W>(&self, show: S) -> io::Result<()>
    where
        S: Fn(Option<PathBuf>) -> W + Send + 'static,
        W: Future<Output = bool>,
    {
        let runtime = runtime()?;
        let id = Uuid::new_v4();
        let pipe = {
            let _context = runtime.enter();
            ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .create(pipe_name(id))?
        };
        let address = serde_json::to_vec(&Address { pipe: id })?;
        fs::write(self.folder.join(ADDRESS), address)?;
        std::thread::Builder::new()
            .name("rengine-later-starts".into())
            .spawn(move || runtime.block_on(serve(pipe, show)))?;
        Ok(())
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.folder.join(ADDRESS));
    }
}

/// Answer one start after the other. The next one waits for the single pipe meanwhile.
async fn serve<W: Future<Output = bool>>(
    mut pipe: NamedPipeServer,
    show: impl Fn(Option<PathBuf>) -> W,
) {
    loop {
        if pipe.connect().await.is_ok() {
            // A start that connects and says nothing must not keep the others out.
            let _ = timeout(PATIENCE, reply(&mut pipe, &show)).await;
        } else {
            sleep(PAUSE).await;
        }
        let _ = pipe.disconnect();
    }
}

async fn reply<W: Future<Output = bool>>(
    pipe: &mut NamedPipeServer,
    show: &impl Fn(Option<PathBuf>) -> W,
) -> io::Result<()> {
    let request: Request = receive(pipe).await?;
    let shown = show(request.project.map(PathBuf::from)).await;
    send(pipe, &Answer { shown }).await?;
    // Closing now would drop an answer that is not read yet. The other side closes first.
    let _ = pipe.read_u8().await;
    Ok(())
}

/// Ask the open editor to show itself. `false` if it is closing.
async fn ask(folder: &Path, request: &Request) -> io::Result<bool> {
    let address: Address = serde_json::from_slice(&fs::read(folder.join(ADDRESS))?)?;
    let mut pipe = ClientOptions::new().open(pipe_name(address.pipe))?;
    send(&mut pipe, request).await?;
    Ok(receive::<Answer>(&mut pipe).await?.shown)
}

/// Become the editor of `profile`, or bring the open one to the front with `project`.
///
/// The open editor may still be starting or just be closing, so this tries again for a while.
///
/// # Errors
///
/// See [`Error`].
pub fn enter(profile: &Path, project: Option<&Path>) -> Result<Place, Error> {
    enter_within(PATIENCE, profile, project)
}

fn enter_within(
    patience: Duration,
    profile: &Path,
    project: Option<&Path>,
) -> Result<Place, Error> {
    let began = Instant::now();
    let request = Request {
        project: project.and_then(Path::to_str).map(str::to_owned),
    };
    let folder = profile.join(FOLDER);
    runtime()?.block_on(async {
        loop {
            if let Some(seat) = Seat::take(profile)? {
                return Ok(Place::First(seat));
            }
            let left = patience.checked_sub(began.elapsed()).ok_or(Error::Silent)?;
            if let Ok(Ok(true)) = timeout(left, ask(&folder, &request)).await {
                return Ok(Place::Shown);
            }
            sleep(PAUSE).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, mpsc};

    type Check = Result<(), Box<dyn std::error::Error>>;

    fn first(profile: &Path) -> Result<Seat, Box<dyn std::error::Error>> {
        match enter(profile, None)? {
            Place::First(seat) => Ok(seat),
            Place::Shown => Err("an editor is open".into()),
        }
    }

    #[test]
    fn a_later_start_hands_its_project_to_the_open_editor() -> Check {
        let profile = tempfile::tempdir()?;
        assert!(!is_open(profile.path()));
        let seat = first(profile.path())?;
        assert!(is_open(profile.path()));
        assert!(Seat::take(profile.path())?.is_none());
        let (sender, arrived) = mpsc::channel();
        seat.listen(move |project| {
            let sent = sender.send(project).is_ok();
            async move { sent }
        })?;
        let project = Path::new(r"D:\Oyunlarım\Şehir & Köy · 2");
        for wanted in [Some(project), None, Some(project)] {
            assert!(matches!(enter(profile.path(), wanted)?, Place::Shown));
            assert_eq!(arrived.try_recv()?.as_deref(), wanted);
        }
        // The next start takes over as soon as this editor is done.
        drop(seat);
        assert!(!is_open(profile.path()));
        let next = first(profile.path())?;
        assert!(is_open(profile.path()));
        assert!(arrived.try_recv().is_err());
        drop(next);
        assert!(!profile.path().join(FOLDER).join(ADDRESS).exists());
        Ok(())
    }

    #[test]
    fn a_start_waits_for_an_editor_that_is_still_opening() -> Check {
        let profile = tempfile::tempdir()?;
        let seat = first(profile.path())?;
        // A crash leaves the address of a pipe that is gone, or half a file.
        let address = profile.path().join(FOLDER).join(ADDRESS);
        fs::write(
            &address,
            serde_json::to_vec(&Address {
                pipe: Uuid::new_v4(),
            })?,
        )?;
        let folder = profile.path().to_owned();
        let later = std::thread::spawn(move || matches!(enter(&folder, None), Ok(Place::Shown)));
        std::thread::sleep(Duration::from_millis(150));
        fs::write(&address, b"{\"pipe\":")?;
        std::thread::sleep(Duration::from_millis(150));
        assert!(!later.is_finished());
        seat.listen(|_| async { true })?;
        assert!(later.join().map_err(|_| "the later start stopped")?);
        Ok(())
    }

    #[test]
    fn a_start_replaces_an_editor_that_is_closing() -> Check {
        let profile = tempfile::tempdir()?;
        let seat = Arc::new(Mutex::new(Some(first(profile.path())?)));
        let closing = seat.clone();
        seat.lock()
            .map_err(|_| "lock")?
            .as_ref()
            .ok_or("seat")?
            .listen(move |_| {
                // The event loop is gone already. The process ends a moment later.
                let closing = closing.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(120));
                    drop(closing.lock().map(|mut seat| seat.take()));
                });
                async { false }
            })?;
        let next = first(profile.path())?;
        assert!(is_open(profile.path()));
        drop(next);
        Ok(())
    }

    #[test]
    fn strange_visitors_do_not_disturb_the_open_editor() -> Check {
        let profile = tempfile::tempdir()?;
        let seat = first(profile.path())?;
        let (sender, arrived) = mpsc::channel();
        seat.listen(move |project| {
            let sent = sender.send(project).is_ok();
            async move { sent }
        })?;
        let folder = profile.path().join(FOLDER);
        let address: Address = serde_json::from_slice(&fs::read(folder.join(ADDRESS))?)?;
        runtime()?.block_on(async {
            for line in [&b"\n"[..], b"open D:\\\n", b"[1,2]\n", b"{\"project\":7}\n"] {
                let mut pipe = loop {
                    match ClientOptions::new().open(pipe_name(address.pipe)) {
                        Ok(pipe) => break pipe,
                        Err(_) => sleep(PAUSE).await,
                    }
                };
                pipe.write_all(line).await?;
                // The editor closes the pipe without an answer.
                assert!(receive::<Answer>(&mut pipe).await.is_err());
            }
            // One that leaves at once does not matter either.
            drop(ClientOptions::new().open(pipe_name(address.pipe)));
            Ok::<_, io::Error>(())
        })?;
        assert!(arrived.try_recv().is_err());
        assert!(matches!(enter(profile.path(), None)?, Place::Shown));
        assert_eq!(arrived.try_recv()?, None);
        Ok(())
    }

    #[test]
    fn a_stuck_editor_is_an_error_after_a_while() -> Check {
        let profile = tempfile::tempdir()?;
        let seat = first(profile.path())?;
        let soon = Duration::from_millis(300);
        let late = || enter_within(soon, profile.path(), None);
        // Neither an editor without a pipe nor one that never answers keeps the start for ever.
        assert!(matches!(late(), Err(Error::Silent)));
        seat.listen(|_| std::future::pending())?;
        let began = Instant::now();
        assert!(matches!(late(), Err(Error::Silent)));
        assert!(began.elapsed() < PATIENCE);
        assert!(is_open(profile.path()));
        Ok(())
    }

    #[test]
    fn a_blocked_folder_is_an_error_and_not_a_wait() -> Check {
        let dir = tempfile::tempdir()?;
        let profile = dir.path().join("REngine");
        fs::write(&profile, b"not a folder")?;
        assert!(!is_open(&profile));
        let began = Instant::now();
        assert!(matches!(enter(&profile, None), Err(Error::Folder(_))));
        assert!(began.elapsed() < PATIENCE);
        Ok(())
    }
}

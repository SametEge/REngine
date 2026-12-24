//! Local connection between the server program and the editor.
//!
//! The editor listens on a pipe with a random name that only the owner may open. The name and
//! a random key are in a file below the user's local profile. Both sides prove that they know
//! the key before the first request, and the key itself never travels through the pipe.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Agent, Permissions,
    tools::{Answer, Call, Refusal},
};

/// Changes with every incompatible message.
pub const VERSION: u32 = 1;
/// Largest message in either direction.
pub const MAX_MESSAGE: usize = 4 << 20;
/// Largest accepted beacon or permission file.
const MAX_FILE: u64 = 1 << 20;

/// First message, sent by the server program.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// Protocol of the sender.
    pub version: u32,
    /// Agent that the project was connected to.
    pub agent: Agent,
    /// Project that the agent works on.
    pub project: Uuid,
    /// Makes every proof unique.
    nonce: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Challenge {
    nonce: [u8; 32],
    proof: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    proof: [u8; 32],
}

/// A question to the editor. Every question gets exactly one [`Reply`] on the same connection,
/// before the next question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", content = "value", rename_all = "snake_case")]
pub enum Request {
    /// The agent is running. The text is the name that its program gives itself, and nobody
    /// checked it. The server program repeats this on one connection every [`PULSE`] for as
    /// long as the agent runs. The answer is a [`Reply::Status`].
    Attend(String),
    /// Which project is open, and what is allowed. The answer is a [`Reply::Status`].
    Status,
    /// Open the connected project, if no other project is open. The answer is the
    /// [`Reply::Status`] from before the project is loaded. The server program asks again.
    Open,
    /// Use one tool. The answer is [`Reply::Done`] or [`Reply::Refused`].
    Tool(Call),
}

/// Time between two [`Request::Attend`] of the same agent.
pub const PULSE: std::time::Duration = std::time::Duration::from_secs(2);

/// Answer of the editor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", content = "value", rename_all = "snake_case")]
pub enum Reply {
    /// State of the editor.
    Status(Status),
    /// Result of a tool.
    Done(Answer),
    /// Why there is no result.
    Refused(Refusal),
}

/// State of a running editor. It never says anything about a project that the agent is not
/// connected to, except that another one is open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Project in the editor window, if there is one.
    pub project: Option<Uuid>,
    /// Its name, if it is the connected project.
    pub name: String,
    /// The project center is open, so that a project can be opened from there.
    pub center: bool,
    /// The connected project has changes that are not in its file.
    pub unsaved: bool,
    /// Play is running.
    pub playing: bool,
    /// The user has to decide about a change first.
    pub review: bool,
    /// What the user allowed this agent in the connected project.
    pub allowed: Option<Permissions>,
}

/// Where a running editor listens.
#[derive(Clone, Serialize, Deserialize)]
pub struct Beacon {
    version: u32,
    /// Process of the editor.
    pub process: u32,
    address: String,
    key: [u8; 32],
}

/// Folder with one file for every running editor.
pub fn beacons(root: &Path) -> PathBuf {
    root.join("bridge").join("running")
}

/// The user's local REngine folder. An agent may start a server with an almost empty
/// environment. The home folder still leads to the usual place then.
pub fn root() -> Option<PathBuf> {
    let usual: &[&str] = if cfg!(windows) {
        &["AppData", "Local"]
    } else {
        &[".local", "share"]
    };
    ["LOCALAPPDATA", "XDG_DATA_HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain(
            std::env::home_dir().map(|home| usual.iter().fold(home, |path, name| path.join(name))),
        )
        .find(|path| path.is_absolute())
        .map(|path| path.join("REngine"))
}

/// Read a small regular file. Links are not followed.
pub(crate) fn small(path: &Path) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

/// 32 bytes from the operating system's random source.
fn random() -> [u8; 32] {
    let mut out = [0; 32];
    // A version 4 identifier has 122 random bits. The hash spreads three of them evenly.
    let mut hash = Sha256::new();
    for _ in 0..3 {
        hash.update(Uuid::new_v4().as_bytes());
    }
    out.copy_from_slice(&hash.finalize());
    out
}

/// Every part has a fixed length, so that two different inputs never look the same.
fn proof(side: u8, key: &[u8; 32], client: &[u8; 32], server: &[u8; 32]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update([side]);
    for part in [key, client, server] {
        hash.update(part);
    }
    hash.finalize().into()
}

/// Compare without stopping at the first difference.
fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

fn refused(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason)
}

/// Send one message.
pub fn send(mut stream: impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    stream.write_all(&frame)
}

/// Wait for one message.
pub fn receive<T: DeserializeOwned>(mut stream: impl Read) -> io::Result<T> {
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Memory grows with the data that really arrives.
    let mut body = Vec::new();
    stream.take(len as u64).read_to_end(&mut body)?;
    if body.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_slice(&body).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// An open connection. Reading and writing work on a shared reference.
pub struct Link(sys::Stream);

impl Link {
    /// Ask one question.
    pub fn ask(&self, request: &Request) -> io::Result<Reply> {
        send(&self.0, request)?;
        receive(&self.0)
    }
    /// Next question on the side of the editor.
    pub fn next(&self) -> io::Result<Request> {
        receive(&self.0)
    }
    /// Answer on the side of the editor.
    pub fn answer(&self, reply: &Reply) -> io::Result<()> {
        send(&self.0, reply)
    }
}

impl Beacon {
    /// Beacons of editors that may still be running, newest first.
    pub fn find(root: &Path) -> Vec<(PathBuf, Self)> {
        let Ok(files) = fs::read_dir(beacons(root)) else {
            return Vec::new();
        };
        let mut found: Vec<_> = files
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| {
                let changed = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
                let beacon: Self = serde_json::from_slice(&small(&path).ok()?).ok()?;
                (beacon.version == VERSION).then_some((changed, path, beacon))
            })
            .collect();
        found.sort_by_key(|found| std::cmp::Reverse(found.0));
        found.into_iter().map(|(_, path, b)| (path, b)).collect()
    }

    /// Reach the editor and prove the key in both directions.
    pub fn connect(&self, agent: Agent, project: Uuid) -> io::Result<Link> {
        let stream = sys::connect(&self.address)?;
        let hello = Hello {
            version: VERSION,
            agent,
            project,
            nonce: random(),
        };
        send(&stream, &hello)?;
        let challenge: Challenge = receive(&stream)?;
        if !same(
            &challenge.proof,
            &proof(1, &self.key, &hello.nonce, &challenge.nonce),
        ) {
            return Err(refused("the editor does not know the key"));
        }
        let proof = proof(2, &self.key, &hello.nonce, &challenge.nonce);
        send(&stream, &Response { proof })?;
        Ok(Link(stream))
    }
}

/// Editor side of the connection. Dropping it hides the editor again.
pub struct Listener {
    inner: sys::Listener,
    beacon: Beacon,
    file: PathBuf,
    closed: Arc<AtomicBool>,
}

/// Ends the wait of a [`Listener`] from another thread.
pub struct Closer {
    address: String,
    file: PathBuf,
    closed: Arc<AtomicBool>,
}

impl Closer {
    /// Hide the editor and let [`Listener::accept`] return an error. Connections that are
    /// already open stay with their own threads.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let _ = fs::remove_file(&self.file);
        // The waiting call only wakes up for a client.
        let _ = sys::connect(&self.address);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

impl Listener {
    /// Listen under a new random name and announce it in the profile.
    pub fn open(root: &Path) -> io::Result<Self> {
        let folder = beacons(root);
        fs::create_dir_all(&folder)?;
        // Editors that ended without cleaning up have no pipe any more.
        for (path, old) in Beacon::find(root) {
            if sys::gone(&old.address) {
                let _ = fs::remove_file(path);
            }
        }
        let id = Uuid::new_v4().simple().to_string();
        let address = sys::address(&folder, &id);
        let inner = sys::listen(&address)?;
        let beacon = Beacon {
            version: VERSION,
            process: std::process::id(),
            address,
            key: random(),
        };
        let file = folder.join(format!("{id}.json"));
        let part = folder.join(format!("{id}.part"));
        fs::write(&part, serde_json::to_vec(&beacon)?)?;
        fs::rename(&part, &file)?;
        Ok(Self {
            inner,
            beacon,
            file,
            closed: Arc::default(),
        })
    }

    /// Wait for a client. The handshake is separate, so that a slow client blocks nobody.
    /// After [`Closer::close`] this is an error of the kind
    /// [`ConnectionAborted`](io::ErrorKind::ConnectionAborted).
    pub fn accept(&self) -> io::Result<Guest> {
        let stream = sys::accept(&self.inner);
        if self.closed.load(Ordering::Acquire) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        Ok(Guest {
            stream: stream?,
            key: self.beacon.key,
        })
    }

    /// Handle for another thread that ends the wait.
    pub fn closer(&self) -> Closer {
        Closer {
            address: self.beacon.address.clone(),
            file: self.file.clone(),
            closed: self.closed.clone(),
        }
    }

    /// File that announces this editor.
    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// A client that has not proved the key yet.
pub struct Guest {
    stream: sys::Stream,
    key: [u8; 32],
}

impl Guest {
    /// Check the client. Nothing it sends is used before it proved the key.
    pub fn check(self) -> io::Result<(Hello, Link)> {
        let hello: Hello = receive(&self.stream)?;
        if hello.version != VERSION {
            return Err(refused("the versions do not match"));
        }
        let nonce = random();
        send(
            &self.stream,
            &Challenge {
                nonce,
                proof: proof(1, &self.key, &hello.nonce, &nonce),
            },
        )?;
        let response: Response = receive(&self.stream)?;
        if !same(&response.proof, &proof(2, &self.key, &hello.nonce, &nonce)) {
            return Err(refused("the client does not know the key"));
        }
        Ok((hello, Link(self.stream)))
    }
}

#[cfg(windows)]
mod sys {
    use std::{io, path::Path, time::Duration};

    use interprocess::{
        ConnectWaitMode,
        os::windows::{
            named_pipe::{DuplexPipeStream, PipeListener, PipeListenerOptions, pipe_mode::Bytes},
            security_descriptor::SecurityDescriptor,
        },
    };

    pub(super) type Stream = DuplexPipeStream<Bytes>;
    pub(super) type Listener = PipeListener<Bytes, Bytes>;

    /// Longest wait for a free pipe instance of a busy editor.
    const PATIENCE: Duration = Duration::from_secs(3);

    pub(super) fn address(_: &Path, id: &str) -> String {
        format!(r"\\.\pipe\rengine-{id}")
    }

    /// Without this list Windows would let every account on the computer read from the pipe.
    /// `D:P` drops inherited entries, and the only entry gives access to the owner, the user
    /// that runs the editor. Connections from other computers are refused as well.
    pub(super) fn listen(address: &str) -> io::Result<Listener> {
        let owner = SecurityDescriptor::deserialize(widestring::u16cstr!("D:P(A;;GA;;;OW)"))?;
        PipeListenerOptions::new()
            .path(address)
            .security_descriptor(Some(owner))
            .accept_remote(false)
            .input_buffer_size_hint(64 << 10)
            .output_buffer_size_hint(64 << 10)
            .create_duplex::<Bytes>()
    }

    pub(super) fn accept(listener: &Listener) -> io::Result<Stream> {
        listener.accept()
    }

    pub(super) fn connect(address: &str) -> io::Result<Stream> {
        if !address.starts_with(r"\\.\pipe\rengine-") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Stream::connect_by_path_with_wait_mode(address, ConnectWaitMode::Timeout(PATIENCE))
    }

    /// A pipe disappears with the last handle, so that a missing name is a finished editor.
    pub(super) fn gone(address: &str) -> bool {
        Stream::connect_by_path_with_wait_mode(address, ConnectWaitMode::Timeout(Duration::ZERO))
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }
}

/// The editor itself supports Windows first. This keeps the protocol testable elsewhere.
#[cfg(unix)]
mod sys {
    use std::{
        fs, io,
        os::unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
        path::Path,
    };

    pub(super) type Stream = UnixStream;
    pub(super) type Listener = UnixListener;

    pub(super) fn address(folder: &Path, id: &str) -> String {
        folder.join(id).to_string_lossy().into_owned()
    }

    pub(super) fn listen(address: &str) -> io::Result<Listener> {
        if let Some(folder) = Path::new(address).parent() {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        }
        UnixListener::bind(address)
    }

    pub(super) fn accept(listener: &Listener) -> io::Result<Stream> {
        listener.accept().map(|(stream, _)| stream)
    }

    pub(super) fn connect(address: &str) -> io::Result<Stream> {
        UnixStream::connect(address)
    }

    pub(super) fn gone(address: &str) -> bool {
        UnixStream::connect(address).is_err()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn serve(listener: Listener) -> std::thread::JoinHandle<io::Result<()>> {
        std::thread::spawn(move || {
            let (hello, link) = listener.accept()?.check()?;
            assert_eq!(hello.agent, Agent::Codex);
            while let Ok(request) = link.next() {
                assert!(matches!(request, Request::Status));
                link.answer(&Reply::Status(Status {
                    project: Some(hello.project),
                    ..Status::default()
                }))?;
            }
            Ok(())
        })
    }

    #[test]
    fn both_sides_prove_the_key_before_a_request() -> Test {
        let root = tempfile::tempdir()?;
        let listener = Listener::open(root.path())?;
        let file = listener.file().to_owned();
        let worker = serve(listener);
        let project = Uuid::new_v4();
        let found = Beacon::find(root.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, file);
        let link = found[0].1.connect(Agent::Codex, project)?;
        for _ in 0..3 {
            let Reply::Status(status) = link.ask(&Request::Status)? else {
                return Err("wrong reply".into());
            };
            assert_eq!(status.project, Some(project));
        }
        drop(link);
        worker.join().map_err(|_| "worker failed")??;
        Ok(())
    }

    #[test]
    fn a_wrong_key_is_refused_on_both_sides() -> Test {
        let root = tempfile::tempdir()?;
        // The client expects another key, as if a stranger listened under the old name.
        let listener = Listener::open(root.path())?;
        let mut beacon = Beacon::find(root.path()).remove(0).1;
        let worker = std::thread::spawn(move || listener.accept()?.check().map(drop));
        beacon.key[0] ^= 1;
        let error = beacon.connect(Agent::Codex, Uuid::new_v4()).err();
        assert_eq!(
            error.map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        // The client went away without a proof.
        assert!(worker.join().map_err(|_| "worker failed")?.is_err());

        // A client that ignores the first check still cannot pass the second one.
        let listener = Listener::open(root.path())?;
        let address = listener.beacon.address.clone();
        let worker = std::thread::spawn(move || listener.accept()?.check().map(drop));
        let stream = sys::connect(&address)?;
        let hello = Hello {
            version: VERSION,
            agent: Agent::Cursor,
            project: Uuid::new_v4(),
            nonce: [7; 32],
        };
        send(&stream, &hello)?;
        let challenge: Challenge = receive(&stream)?;
        // Reflecting the proof of the editor must not work either.
        send(
            &stream,
            &Response {
                proof: challenge.proof,
            },
        )?;
        let refused = worker.join().map_err(|_| "worker failed")?;
        assert_eq!(
            refused.map_err(|e| e.kind()),
            Err(io::ErrorKind::PermissionDenied)
        );
        Ok(())
    }

    #[test]
    fn a_message_has_a_limit_and_must_be_complete() {
        let huge = ((MAX_MESSAGE + 1) as u32).to_le_bytes();
        assert!(receive::<Value>(&huge[..]).is_err());
        let mut short = 10_u32.to_le_bytes().to_vec();
        short.extend_from_slice(b"{}");
        assert!(receive::<Value>(&short[..]).is_err());
        assert!(receive::<Value>(&[1, 0][..]).is_err());
        let mut good = Vec::new();
        assert!(send(&mut good, &serde_json::json!({"a": 1})).is_ok());
        assert_eq!(
            receive::<Value>(&good[..]).ok(),
            Some(serde_json::json!({"a": 1}))
        );
    }

    #[test]
    fn a_finished_editor_is_forgotten() -> Test {
        let root = tempfile::tempdir()?;
        let old = Listener::open(root.path())?;
        let (file, text) = (old.file().to_owned(), fs::read(old.file())?);
        drop(old);
        assert!(!file.exists());
        // A crash leaves the file behind. The next editor takes it away.
        fs::write(&file, text)?;
        assert_eq!(Beacon::find(root.path()).len(), 1);
        let new = Listener::open(root.path())?;
        assert!(!file.exists());
        assert!(new.file().is_file());
        // A second editor does not disturb a running one.
        let second = Listener::open(root.path())?;
        assert!(new.file().is_file() && second.file().is_file());
        assert_eq!(Beacon::find(root.path()).len(), 2);
        drop(second);
        // Damaged files, files of a newer version and folders are ignored.
        let folder = beacons(root.path());
        fs::write(folder.join("x.json"), b"{")?;
        fs::create_dir(folder.join("y.json"))?;
        let mut newer: Value = serde_json::from_slice(&fs::read(new.file())?)?;
        newer["version"] = (VERSION + 1).into();
        fs::write(folder.join("z.json"), newer.to_string())?;
        assert_eq!(Beacon::find(root.path()).len(), 1);
        Ok(())
    }

    #[test]
    fn another_thread_ends_the_wait() -> Test {
        let root = tempfile::tempdir()?;
        let listener = Listener::open(root.path())?;
        let file = listener.file().to_owned();
        let closer = listener.closer();
        let worker = std::thread::spawn(move || {
            let first = listener.accept().map(drop).map_err(|e| e.kind());
            // Closed once is closed for good.
            let second = listener.accept().map(drop).map_err(|e| e.kind());
            (first, second)
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!worker.is_finished());
        closer.close();
        let ended = Err(io::ErrorKind::ConnectionAborted);
        // The second wait needs its own wake-up.
        while !worker.is_finished() {
            closer.close();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(worker.join().map_err(|_| "worker failed")?, (ended, ended));
        assert!(!file.exists());
        // Without a listener this does nothing.
        closer.close();
        Ok(())
    }

    #[test]
    fn a_beacon_cannot_lead_to_another_pipe() -> Test {
        let root = tempfile::tempdir()?;
        let listener = Listener::open(root.path())?;
        for address in [
            "",
            r"\\.\pipe\other",
            r"\\server\pipe\rengine-1",
            r"C:\Windows\win.ini",
            "/etc/passwd",
        ] {
            let mut beacon = listener.beacon.clone();
            beacon.address = address.to_owned();
            assert!(beacon.connect(Agent::Codex, Uuid::new_v4()).is_err());
        }
        Ok(())
    }

    #[test]
    fn many_clients_at_once_do_not_mix() -> Test {
        let root = tempfile::tempdir()?;
        let listener = Listener::open(root.path())?;
        let count = 12;
        let server = std::thread::spawn(move || -> io::Result<()> {
            let mut workers = vec![];
            for _ in 0..count {
                let guest = listener.accept()?;
                workers.push(std::thread::spawn(move || -> io::Result<()> {
                    let (hello, link) = guest.check()?;
                    while let Ok(Request::Attend(name)) = link.next() {
                        link.answer(&Reply::Status(Status {
                            project: Some(hello.project),
                            name,
                            ..Status::default()
                        }))?;
                    }
                    Ok(())
                }));
            }
            for worker in workers {
                worker.join().map_err(|_| io::ErrorKind::Other)??;
            }
            Ok(())
        });
        let beacon = Beacon::find(root.path()).remove(0).1;
        let clients: Vec<_> = (0..count)
            .map(|_| {
                let beacon = beacon.clone();
                std::thread::spawn(move || -> io::Result<bool> {
                    let project = Uuid::new_v4();
                    let link = beacon.connect(Agent::Codex, project)?;
                    for n in 0..20 {
                        // Long texts need several reads.
                        let name = format!("{project} {n} ").repeat(400);
                        let Reply::Status(status) = link.ask(&Request::Attend(name.clone()))?
                        else {
                            return Ok(false);
                        };
                        if status.project != Some(project) || status.name != name {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                })
            })
            .collect();
        for client in clients {
            assert!(client.join().map_err(|_| "client failed")??);
        }
        server.join().map_err(|_| "server failed")??;
        Ok(())
    }

    #[test]
    fn a_damaged_or_older_client_is_refused_before_it_can_ask() -> Test {
        let root = tempfile::tempdir()?;
        let hello = serde_json::json!({
            "version": VERSION, "agent": "codex", "project": Uuid::new_v4(), "nonce": vec![0; 32]
        });
        let changed = |key: &str, value: Value| {
            let mut hello = hello.clone();
            hello[key] = value;
            hello
        };
        for first in [
            changed("version", 0.into()),
            changed("version", (VERSION + 1).into()),
            changed("agent", "other".into()),
            changed("project", "..".into()),
            changed("nonce", serde_json::json!([1, 2])),
            changed("extra", 1.into()),
            // A client that skips the greeting.
            serde_json::json!({"request": "status"}),
            Value::Null,
        ] {
            let listener = Listener::open(root.path())?;
            let address = listener.beacon.address.clone();
            let worker = std::thread::spawn(move || listener.accept()?.check().map(drop));
            let stream = sys::connect(&address)?;
            send(&stream, &first)?;
            let answer = worker.join().map_err(|_| "worker failed")?;
            assert!(answer.is_err(), "{first}");
        }
        Ok(())
    }
}

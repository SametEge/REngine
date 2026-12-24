//! Room on disk. Every accepted edit is appended to a journal before anyone hears about it,
//! and a checkpoint of the project follows from time to time. The people, the invitations
//! and the list of files are saved at once. The end of the program loses nothing, and a
//! power failure at most the last half second of edits.

use std::{
    collections::{BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use rengine_collab::{
    change::{self, Change},
    depot::Depot,
    message::{
        Checksum, Commit, FileInfo, Invitation, Key, MAX_FILE, MAX_MESSAGE, Person, Role, label,
    },
    wire::Identity,
};
use rengine_core::{EntityUid, ProjectSnapshot};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::limits;

const VERSION: u32 = 1;
const ROOM: &str = "room.json";
const PEOPLE: &str = "people.json";
const JOURNAL: &str = "journal.jsonl";
/// Folder of the shared files.
pub(crate) const FILES: &str = "files";
/// Characters in the name of a person.
pub(crate) const MAX_NAME: usize = 24;
/// Commits kept for people who come back after an interruption.
const LOG_COUNT: usize = 4096;
const LOG_BYTES: usize = 16 << 20;
/// Largest room at its start, so the whole project fits into one message.
const MAX_START: usize = MAX_MESSAGE - (1 << 20);

/// A room cannot be created, opened or saved.
#[derive(Debug, Error)]
pub enum RoomError {
    /// The disk or the network refused.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The files of the room are damaged or from a newer version.
    #[error("The files of this room are damaged or were made by a newer version.")]
    Damaged,
    /// Another process hosts the same room.
    #[error("This room is already open in another window.")]
    InUse,
    /// The shared files are larger than a room allows.
    #[error("The files of this project are too large for a room.")]
    TooLarge,
    /// The system has no random source.
    #[error("Could not create the keys of the room.")]
    Random,
}

/// Everything a new room starts with.
pub struct Setup {
    /// Identity of the room, also the name of its folder.
    pub id: Uuid,
    /// Project name.
    pub name: String,
    /// Content.
    pub project: ProjectSnapshot,
    /// Objects that flicker like a camp fire.
    pub flames: Vec<EntityUid>,
    /// Display name of the owner.
    pub owner: String,
    /// Key of the owner.
    pub key: Key,
    /// Files that the project needs, if they are on this computer already.
    pub files: Vec<(FileInfo, PathBuf)>,
}

/// Someone who may enter without an invitation.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub person: Person,
    pub key: Key,
    /// Invitation used for the first visit.
    pub invite: Option<[u8; 16]>,
    pub removed: bool,
}

/// The project and its place in the history. The file contains the key of the room.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub version: u32,
    pub id: Uuid,
    pub name: String,
    pub identity: Identity,
    pub epoch: Uuid,
    pub seq: u64,
    pub project: ProjectSnapshot,
    pub flames: Vec<EntityUid>,
    /// Recent edits, so a repeated one never applies twice.
    pub settled: VecDeque<Uuid>,
    /// Entries that left the file catalog. An object that still wants one of them would show
    /// a model that nobody has.
    pub retired: BTreeSet<EntityUid>,
}

impl Record {
    /// Count an edit that is part of the project now.
    pub fn settle(&mut self, commit: &Commit) {
        self.seq = commit.seq;
        self.settled.push_back(commit.edit.id);
        if self.settled.len() > 2 * LOG_COUNT {
            self.settled.pop_front();
        }
        for change in &commit.edit.changes {
            match change {
                Change::Resource {
                    id, after: None, ..
                } => {
                    self.retired.insert(*id);
                }
                Change::Resource { id, .. } => {
                    self.retired.remove(id);
                }
                _ => {}
            }
        }
    }
}

/// What the owner decides and who takes part. The file contains the keys of these people.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct People {
    /// Viewers see proposals too.
    pub open_previews: bool,
    pub members: Vec<Member>,
    pub invites: Vec<Invitation>,
    pub files: Vec<FileInfo>,
}

/// Write a new room to an empty folder. Returns the public key of the room.
pub fn create(folder: &Path, setup: Setup) -> Result<[u8; 32], RoomError> {
    if folder.join(ROOM).exists() {
        return Err(RoomError::InUse);
    }
    let new = !folder.exists();
    let result = fill(folder, setup);
    if new && result.is_err() {
        // Nothing stays of a room that never existed.
        let _ = fs::remove_dir_all(folder);
    }
    result
}

fn fill(folder: &Path, setup: Setup) -> Result<[u8; 32], RoomError> {
    let mut project = setup.project;
    project.open_startup().map_err(|_| RoomError::Damaged)?;
    let files: Vec<_> = setup.files.iter().map(|(info, _)| *info).collect();
    let fair = |info: &FileInfo| (1..=MAX_FILE).contains(&info.size);
    if !files.iter().all(fair) || !limits::fits(files.iter().copied()) {
        return Err(RoomError::TooLarge);
    }
    let identity = Identity::generate().ok_or(RoomError::Random)?;
    let public = identity.public;
    let record = Record {
        version: VERSION,
        id: setup.id,
        name: setup.name,
        identity,
        epoch: Uuid::new_v4(),
        seq: 0,
        project,
        flames: setup.flames,
        settled: VecDeque::new(),
        retired: BTreeSet::new(),
    };
    let text = serde_json::to_vec(&record).map_err(io::Error::from)?;
    if text.len() > MAX_START {
        return Err(RoomError::TooLarge);
    }
    let depot = Depot::open(folder.join(FILES))?;
    for (info, path) in setup.files {
        let data = fs::read(path)?;
        if data.len() as u64 != info.size || Checksum::from(Sha256::digest(&data)) != info.digest {
            return Err(RoomError::Damaged);
        }
        atomic(&depot.path(&info.digest), &data)?;
    }
    let owner = Person {
        id: Uuid::new_v4(),
        name: label(&setup.owner, MAX_NAME).unwrap_or_else(|| "?".into()),
        color: 0,
        role: Role::Owner,
        online: false,
    };
    let people = People {
        open_previews: false,
        members: vec![Member {
            person: owner,
            key: setup.key,
            invite: None,
            removed: false,
        }],
        invites: vec![],
        files,
    };
    // The room exists as soon as its main file does, so that one comes last.
    save_people(folder, &people)?;
    atomic(&folder.join(ROOM), &text)?;
    Ok(public)
}

/// Replace a file completely or not at all.
fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let next = path.with_extension("next");
    let written = File::create(&next).and_then(|mut file| {
        file.write_all(data)?;
        file.sync_all()
    });
    let result = written.and_then(|()| fs::rename(&next, path));
    if result.is_err() {
        // Half a file only takes space, which can be the reason for the error.
        let _ = fs::remove_file(&next);
    }
    result
}

/// Write a checkpoint.
pub(crate) fn save(folder: &Path, record: &Record) -> io::Result<()> {
    atomic(&folder.join(ROOM), &serde_json::to_vec(record)?)
}

/// Write the people, the invitations and the list of files.
pub(crate) fn save_people(folder: &Path, people: &People) -> io::Result<()> {
    atomic(&folder.join(PEOPLE), &serde_json::to_vec(people)?)
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<T, RoomError> {
    serde_json::from_slice(&fs::read(path)?).map_err(|_| RoomError::Damaged)
}

/// Recent commits in memory and on disk.
pub(crate) struct Log {
    folder: PathBuf,
    /// Missing after an error. The next commit opens it again.
    file: Option<File>,
    /// Length of the good part of the file.
    written: usize,
    commits: VecDeque<(Commit, usize)>,
    bytes: usize,
    /// Some lines could still be lost in a power failure.
    loose: bool,
    /// Last commit in the checkpoint on disk.
    pub saved: u64,
    // Held until the room closes.
    _lock: File,
}

impl Log {
    /// Remember a stored commit for people who come back.
    pub fn keep(&mut self, commit: Commit, len: usize) {
        self.bytes += len;
        self.commits.push_back((commit, len));
        while self.commits.len() > LOG_COUNT || self.bytes > LOG_BYTES {
            let Some((_, len)) = self.commits.pop_front() else {
                break;
            };
            self.bytes -= len;
        }
    }

    /// Store the line of a commit before it is published. After an error the journal is the
    /// same as before.
    pub fn append(&mut self, line: &[u8]) -> io::Result<()> {
        let mut file = match self.file.take() {
            Some(file) => file,
            None => journal(&self.folder, self.written)?,
        };
        if let Err(error) = file.write_all(line) {
            // Half a line would hide everything after it.
            drop(file);
            self.file = journal(&self.folder, self.written).ok();
            return Err(error);
        }
        self.file = Some(file);
        self.written += line.len();
        self.loose = true;
        Ok(())
    }

    /// Take back the last line.
    pub fn cut(&mut self, len: usize) {
        self.written -= len;
        self.file = None;
        self.file = journal(&self.folder, self.written).ok();
    }

    /// Newest first.
    pub fn newest(&self) -> impl Iterator<Item = &Commit> {
        self.commits.iter().rev().map(|(commit, _)| commit)
    }

    /// Commits after a position. None when some of them are no longer here.
    pub fn since(&self, seq: u64, last: u64) -> Option<impl Iterator<Item = &Commit>> {
        let missing = usize::try_from(last.checked_sub(seq)?).ok()?;
        let start = self.commits.len().checked_sub(missing)?;
        Some(self.commits.range(start..).map(|(commit, _)| commit))
    }

    /// Drop old commits from a long file.
    fn trim(&mut self, last: u64) -> io::Result<()> {
        // A commit that is neither in memory nor in the checkpoint is only in this file.
        let first = self.commits.front();
        let first = first.map_or(last + 1, |(commit, _)| commit.seq);
        if self.written < 4 * LOG_BYTES || first > self.saved + 1 {
            return Ok(());
        }
        let mut data = vec![];
        for (commit, _) in &self.commits {
            serde_json::to_writer(&mut data, commit)?;
            data.push(b'\n');
        }
        // Windows does not replace an open file.
        self.file = None;
        let result = atomic(&self.folder.join(JOURNAL), &data);
        if result.is_ok() {
            self.written = data.len();
        }
        self.file = journal(&self.folder, self.written).ok();
        result
    }

    /// Work for the disk that is due now, with a new checkpoint or without one.
    pub fn work(&mut self, record: Option<Record>) -> Option<Work> {
        let journal = std::mem::take(&mut self.loose);
        (journal || record.is_some()).then(|| Work {
            folder: self.folder.clone(),
            journal,
            record,
        })
    }

    /// The disk finished some work, or could not. The last commit of the room is newer than
    /// a checkpoint when edits arrived in the meantime.
    pub fn done(&mut self, done: &Done, last: u64) {
        self.loose |= !done.synced;
        if let Some(seq) = done.saved {
            self.saved = seq;
            // The journal is still complete if this fails.
            let _ = self.trim(last);
        }
    }
}

/// Open the journal behind its last good line, and drop what follows. A file that is only
/// open for appending could not become shorter on Windows.
fn journal(folder: &Path, len: usize) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(JOURNAL))?;
    file.set_len(len as u64)?;
    file.seek(SeekFrom::Start(len as u64))?;
    Ok(file)
}

/// Slow work for the disk that must not delay the people in the room.
pub(crate) struct Work {
    folder: PathBuf,
    journal: bool,
    record: Option<Record>,
}

/// Result of [`Work`]. The default means that nothing of it is certain.
#[derive(Debug, Default)]
pub(crate) struct Done {
    synced: bool,
    saved: Option<u64>,
}

impl Work {
    pub fn run(self) -> Done {
        // The system writes everything of a file, whichever handle asks for it.
        let sync = || {
            let path = self.folder.join(JOURNAL);
            OpenOptions::new().write(true).open(path)?.sync_data()
        };
        let synced = !self.journal || sync().is_ok();
        let saved = self.record.filter(|r| save(&self.folder, r).is_ok());
        Done {
            synced,
            saved: saved.map(|record| record.seq),
        }
    }
}

/// Whether a program has the room in this folder open right now.
pub fn running(folder: &Path) -> bool {
    File::open(folder.join("room.lock")).is_ok_and(|lock| lock.try_lock().is_err())
}

/// Open a room and repeat the edits that no checkpoint contains yet.
pub(crate) fn open(folder: &Path) -> Result<(Record, People, Log), RoomError> {
    let lock = File::create(folder.join("room.lock"))?;
    if lock.try_lock().is_err() {
        return Err(RoomError::InUse);
    }
    let mut record: Record = load(&folder.join(ROOM))?;
    let mut people: People = load(&folder.join(PEOPLE))?;
    let owners = people.members.iter();
    let owners = owners.filter(|m| m.person.role == Role::Owner && !m.removed);
    if record.version != VERSION || record.project.open_startup().is_err() || owners.count() != 1 {
        return Err(RoomError::Damaged);
    }
    for member in &mut people.members {
        member.person.online = false;
    }
    let data = match fs::read(folder.join(JOURNAL)) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => vec![],
        Err(error) => return Err(error.into()),
    };
    let mut log = Log {
        folder: folder.into(),
        file: None,
        written: 0,
        commits: VecDeque::new(),
        bytes: 0,
        loose: false,
        saved: record.seq,
        _lock: lock,
    };
    let mut intact = true;
    for line in data.split_inclusive(|b| *b == b'\n') {
        let commit = line.strip_suffix(b"\n");
        let commit = commit.and_then(|line| serde_json::from_slice::<Commit>(line).ok());
        let Some(commit) = commit else {
            // An old line can be part of the checkpoint, and then nothing is missing.
            intact = false;
            continue;
        };
        if commit.seq > record.seq {
            if commit.seq != record.seq + 1
                || change::apply(&mut record.project, &commit.edit.changes).is_err()
            {
                intact = false;
                break;
            }
            record.settle(&commit);
        }
        let previous = log.newest().next();
        intact &= previous.is_none_or(|previous| previous.seq + 1 == commit.seq);
        log.written += line.len();
        log.keep(commit, line.len());
    }
    let last = log.newest().next();
    if !intact || last.is_some_and(|commit| commit.seq != record.seq) {
        // Someone may have seen edits that are gone now, so everybody gets the whole project
        // once. The checkpoint comes first, because the edits are only in the journal.
        record.epoch = Uuid::new_v4();
        save(folder, &record)?;
        log.saved = record.seq;
        log.commits.clear();
        (log.written, log.bytes) = (0, 0);
    }
    log.file = Some(journal(folder, log.written)?);
    Ok((record, people, log))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Outcome, cube, listed, spawn};
    use rengine_collab::change::Edit;
    use rengine_core::Kind;

    fn setup(project: ProjectSnapshot) -> Result<Setup, &'static str> {
        Ok(Setup {
            id: Uuid::new_v4(),
            name: "Forest".into(),
            project,
            flames: vec![],
            owner: " Samet\u{200b} ".into(),
            key: Key::generate().ok_or("random")?,
            files: vec![],
        })
    }

    /// Accept an edit like a room does.
    fn accept(record: &mut Record, log: &mut Log, changes: Vec<Change>) -> Outcome {
        let commit = Commit {
            seq: record.seq + 1,
            author: Uuid::nil(),
            edit: Edit::new(changes),
        };
        let mut line = serde_json::to_vec(&commit)?;
        line.push(b'\n');
        log.append(&line)?;
        let applied = change::apply(&mut record.project, &commit.edit.changes);
        applied.map_err(|why| format!("{why:?}"))?;
        record.settle(&commit);
        log.keep(commit, line.len());
        Ok(())
    }

    fn tree(name: &str) -> Vec<Change> {
        vec![spawn("Ana", cube(name))]
    }

    fn names(record: &Record) -> Vec<&str> {
        let objects = record.project.entities().values();
        let mut names: Vec<_> = objects.map(|data| data.name.as_str()).collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn a_new_room_starts_with_its_owner_and_closed_previews() -> Outcome {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("room");
        create(&folder, setup(ProjectSnapshot::default())?)?;
        let (record, people, log) = open(&folder)?;
        assert_eq!((record.seq, log.saved), (0, 0));
        assert!(!people.open_previews);
        let [owner] = &people.members[..] else {
            return Err("one member".into());
        };
        assert_eq!(owner.person.name, "Samet");
        assert_eq!(owner.person.role, Role::Owner);
        drop(log);
        // Nobody could manage a room without an owner, and two of them would argue.
        for members in [vec![], vec![owner.clone(), owner.clone()]] {
            let other = People {
                members,
                ..people.clone()
            };
            save_people(&folder, &other)?;
            assert!(matches!(open(&folder).err(), Some(RoomError::Damaged)));
        }
        Ok(())
    }

    #[test]
    fn a_room_that_could_not_be_made_leaves_nothing_behind() -> Outcome {
        let dir = tempfile::tempdir()?;
        let data = b"glTF of a hut".to_vec();
        let info = FileInfo {
            id: EntityUid::generate(),
            digest: Sha256::digest(&data).into(),
            size: data.len() as u64,
            kind: rengine_collab::message::FileKind::Model,
        };
        let file = dir.path().join("hut.glb");
        fs::write(&file, &data)?;
        let folder = dir.path().join("room");
        let large = FileInfo {
            size: MAX_FILE + 1,
            ..info
        };
        let other = FileInfo {
            digest: [1; 32],
            ..info
        };
        let missing = dir.path().join("nowhere.glb");
        for (info, path) in [(large, &file), (other, &file), (info, &missing)] {
            let files = vec![(info, path.clone())];
            let setup = Setup {
                files,
                ..setup(ProjectSnapshot::default())?
            };
            assert!(create(&folder, setup).is_err());
            assert!(!folder.exists());
        }
        // A folder that was there before belongs to someone else.
        fs::create_dir(&folder)?;
        fs::write(folder.join("notes.txt"), "mine")?;
        let files = vec![(other, file.clone())];
        let bad = Setup {
            files,
            ..setup(ProjectSnapshot::default())?
        };
        assert!(create(&folder, bad).is_err());
        assert!(folder.join("notes.txt").exists() && !folder.join(ROOM).exists());
        let good = Setup {
            files: vec![(info, file)],
            ..setup(ProjectSnapshot::default())?
        };
        create(&folder, good)?;
        assert_eq!(open(&folder)?.1.files, [info]);
        Ok(())
    }

    #[test]
    fn damage_in_an_old_part_of_the_journal_costs_no_edit() -> Outcome {
        let dir = tempfile::tempdir()?;
        create(dir.path(), setup(ProjectSnapshot::default())?)?;
        let (mut record, _, mut log) = open(dir.path())?;
        let epoch = record.epoch;
        for name in ["a", "b", "c"] {
            accept(&mut record, &mut log, tree(name))?;
        }
        save(dir.path(), &record)?;
        for name in ["d", "e"] {
            accept(&mut record, &mut log, tree(name))?;
        }
        drop(log);
        let path = dir.path().join(JOURNAL);
        let good = fs::read(&path)?;
        // Without damage the history continues, and the two new edits follow.
        let (again, _, log) = open(dir.path())?;
        assert_eq!((again.seq, again.epoch, log.saved), (5, epoch, 3));
        assert_eq!(log.since(1, 5).map(Iterator::count), Some(4));
        drop(log);
        let mut bad = good.clone();
        bad[10] = 0;
        fs::write(&path, bad)?;
        let (again, _, log) = open(dir.path())?;
        assert_eq!(names(&again), ["a", "b", "c", "d", "e"]);
        assert_eq!((again.seq, log.saved), (5, 5));
        // Nobody can continue from a history with a hole.
        assert_ne!(again.epoch, epoch);
        assert_eq!(log.newest().count(), 0);
        assert_eq!(fs::metadata(&path)?.len(), 0);
        drop(log);
        assert_eq!(names(&open(dir.path())?.0), ["a", "b", "c", "d", "e"]);
        Ok(())
    }

    #[test]
    fn a_line_that_was_taken_back_or_torn_never_counts() -> Outcome {
        let dir = tempfile::tempdir()?;
        create(dir.path(), setup(ProjectSnapshot::default())?)?;
        let (mut record, _, mut log) = open(dir.path())?;
        accept(&mut record, &mut log, tree("first"))?;
        let path = dir.path().join(JOURNAL);
        let good = fs::read(&path)?;
        log.append(b"{\"seq\":2}\n")?;
        log.cut(10);
        assert_eq!(fs::read(&path)?, good);
        // The file is gone for a moment, for example on a removed drive.
        log.file = None;
        fs::rename(&path, dir.path().join("away"))?;
        fs::create_dir(&path)?;
        assert!(accept(&mut record, &mut log, tree("lost")).is_err());
        assert!(accept(&mut record, &mut log, tree("lost")).is_err());
        fs::remove_dir(&path)?;
        fs::rename(dir.path().join("away"), &path)?;
        accept(&mut record, &mut log, tree("second"))?;
        drop(log);
        // The power failed in the middle of a line.
        let whole = fs::read(&path)?;
        fs::write(&path, [&whole[..], b"{\"seq\":3,\"auth"].concat())?;
        let (mut again, _, mut log) = open(dir.path())?;
        assert_eq!(names(&again), ["first", "second"]);
        accept(&mut again, &mut log, tree("third"))?;
        drop(log);
        assert_eq!(names(&open(dir.path())?.0), ["first", "second", "third"]);
        Ok(())
    }

    #[test]
    fn a_long_journal_keeps_what_is_only_there() -> Outcome {
        let dir = tempfile::tempdir()?;
        create(dir.path(), setup(ProjectSnapshot::default())?)?;
        let (mut record, _, mut log) = open(dir.path())?;
        accept(&mut record, &mut log, tree("a"))?;
        // The only checkpoint of this test has the first edit.
        save(dir.path(), &record)?;
        for name in ["b", "c"] {
            accept(&mut record, &mut log, tree(name))?;
        }
        let path = dir.path().join(JOURNAL);
        let all = fs::read(&path)?;
        let saved = |seq| Done {
            synced: true,
            saved: Some(seq),
        };
        // As if many edits before these had been written and forgotten.
        let padding = vec![b' '; 4 * LOG_BYTES];
        log.append(&padding)?;
        log.commits.pop_front();
        log.done(&saved(0), 3);
        assert_eq!(fs::read(&path)?.len(), all.len() + padding.len());
        log.done(&saved(1), 3);
        let short = fs::read(&path)?;
        assert!(short.len() < all.len() && all.ends_with(&short));
        accept(&mut record, &mut log, tree("d"))?;
        let short = fs::read(&path)?;
        // One edit alone can be too large for the memory.
        log.append(&padding)?;
        log.commits.clear();
        log.done(&saved(3), 4);
        assert_eq!(fs::read(&path)?.len(), short.len() + padding.len());
        log.done(&saved(4), 4);
        assert_eq!(fs::read(&path)?.len(), 0);
        drop(log);
        // The shorter journal continues where the checkpoint ends.
        fs::write(&path, short)?;
        assert_eq!(names(&open(dir.path())?.0), ["a", "b", "c", "d"]);
        Ok(())
    }

    #[test]
    fn work_for_the_disk_is_repeated_until_it_succeeds() -> Outcome {
        let dir = tempfile::tempdir()?;
        create(dir.path(), setup(ProjectSnapshot::default())?)?;
        let (mut record, _, mut log) = open(dir.path())?;
        assert!(log.work(None).is_none());
        accept(&mut record, &mut log, tree("a"))?;
        // The thread that did it never came back.
        let work = log.work(None).ok_or("work")?;
        assert!(log.work(None).is_none());
        drop(work);
        log.done(&Done::default(), 1);
        let done = log.work(None).ok_or("work again")?.run();
        assert!(done.synced && done.saved.is_none());
        log.done(&done, 1);
        assert!(log.work(None).is_none());
        // Nothing can replace a folder, just as nothing fits on a full disk.
        fs::create_dir(dir.path().join("room.next"))?;
        let done = log.work(Some(record.clone())).ok_or("checkpoint")?.run();
        log.done(&done, 1);
        assert_eq!(log.saved, 0);
        fs::remove_dir(dir.path().join("room.next"))?;
        let done = log.work(Some(record.clone())).ok_or("checkpoint")?.run();
        log.done(&done, 1);
        assert_eq!(log.saved, 1);
        assert_eq!(load::<Record>(&dir.path().join(ROOM))?.seq, 1);
        Ok(())
    }

    #[test]
    fn an_entry_that_left_the_catalog_is_remembered() -> Outcome {
        let dir = tempfile::tempdir()?;
        create(dir.path(), setup(ProjectSnapshot::default())?)?;
        let (mut record, _, mut log) = open(dir.path())?;
        let id = EntityUid::generate();
        let entry = listed("fox.glb", Kind::Model);
        let (before, after) = (None, Some(entry));
        let add = Change::Resource { id, before, after };
        let gone = add.clone().inverse();
        accept(&mut record, &mut log, vec![add.clone()])?;
        assert!(record.retired.is_empty());
        accept(&mut record, &mut log, vec![gone])?;
        drop(log);
        // It is known again from the journal and from the checkpoint.
        let (again, _, log) = open(dir.path())?;
        assert_eq!(again.retired, BTreeSet::from([id]));
        save(dir.path(), &again)?;
        drop(log);
        fs::write(dir.path().join(JOURNAL), "")?;
        let (mut again, _, mut log) = open(dir.path())?;
        assert_eq!(again.retired, BTreeSet::from([id]));
        // Undo brings it back.
        accept(&mut again, &mut log, vec![add])?;
        assert!(again.retired.is_empty());
        Ok(())
    }
}

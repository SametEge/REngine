//! Approved skills of one project. `index.json` alone decides what is installed.
//!
//! Every version is a single document named after its SHA-256. An installation writes that
//! document first and the index last, both through a temporary file. Whatever a crash
//! leaves behind is either invisible or complete, and the next start removes the rest. If the
//! index itself is lost or damaged, it is rebuilt from the documents and nothing is removed.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{
    Candidate, Error, MAX_SKILLS, MAX_TOTAL, MAX_VERSIONS, Manifest, Origin, Package, Result,
    Source, Tool, name,
    package::{bounded, digest},
};

const FORMAT: u32 = 1;
const INDEX: &str = "index.json";
const LOCK: &str = "skills.lock";
const PACKAGES: &str = "packages";
const MAX_INDEX: u64 = 2 << 20;
// Escapes can make the stored document larger than its texts.
const MAX_PACKAGE: u64 = 8 * MAX_TOTAL as u64;

/// One approved version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// SHA-256 of the stored texts.
    pub digest: String,
    /// Version label of its author.
    #[serde(default)]
    pub label: Option<String>,
    /// Where it came from.
    pub source: Source,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub added: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    /// A list without this field is not trusted with a running skill.
    #[serde(default)]
    enabled: bool,
    /// Names of permissions the author has switched off. They survive updates, and as plain
    /// text also the visit of a version that does not know one of the tools.
    #[serde(default)]
    denied: BTreeSet<String>,
    current: String,
    /// Newest first.
    versions: Vec<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Index {
    format: u32,
    #[serde(default)]
    skills: BTreeMap<String, Record>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            format: FORMAT,
            skills: BTreeMap::new(),
        }
    }
}

/// An installed skill, ready to show or use.
#[derive(Clone, Debug)]
pub struct Skill {
    /// Command name.
    pub name: String,
    /// Available in the chat.
    pub enabled: bool,
    /// Permissions the author has switched off.
    pub denied: BTreeSet<Tool>,
    /// Texts of the current version. None if its file is missing or damaged.
    pub package: Option<Arc<Package>>,
    /// Digest of the current version.
    pub current: String,
    /// All kept versions, newest first.
    pub versions: Vec<Version>,
}

impl Skill {
    /// What the skill may use: requested by its header and not switched off.
    pub fn tools(&self) -> BTreeSet<Tool> {
        self.manifest().map_or_else(BTreeSet::new, |manifest| {
            manifest.tools.difference(&self.denied).copied().collect()
        })
    }

    /// Whether the chat can use it now.
    pub fn ready(&self) -> bool {
        self.enabled && self.package.is_some()
    }

    /// Entry of the current version.
    pub fn version(&self) -> Option<&Version> {
        self.versions.iter().find(|v| v.digest == self.current)
    }

    /// Header of the current version.
    pub fn manifest(&self) -> Option<&Manifest> {
        self.package.as_deref().map(Package::manifest)
    }
}

/// What a preview would do in this project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The name is new.
    Install,
    /// Another version is installed.
    Update,
    /// The installed skill of this name gives another author. It may be a different skill
    /// that would lose its place.
    Replace,
    /// This version is already the current one.
    Same,
}

/// The skills of one project. A clone shares the texts, so a worker can change its own copy
/// and hand it back.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    index: Index,
    skills: Vec<Skill>,
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    use io::Write;
    let save = || -> io::Result<()> {
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let mut file = NamedTempFile::new_in(folder)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        // A virus scanner can hold a new file for a moment.
        for wait in [5, 20, 80] {
            match file.persist(path) {
                Ok(_) => return Ok(()),
                Err(error) => file = error.file,
            }
            thread::sleep(Duration::from_millis(wait));
        }
        file.persist(path)?;
        Ok(())
    };
    save().map_err(|_| Error::Storage)
}

impl Index {
    /// Names and digests come from a file, so they are checked like any other input. A name
    /// that a later version reserves keeps working.
    fn is_sound(&self) -> bool {
        self.skills.len() <= MAX_SKILLS
            && self.skills.iter().all(|(name, record)| {
                name::is_valid(name)
                    && (1..=MAX_VERSIONS).contains(&record.versions.len())
                    && record.versions.iter().all(|v| is_digest(&v.digest))
                    && record.versions.iter().any(|v| v.digest == record.current)
            })
    }

    fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(INDEX);
        let damaged = || Error::Broken(INDEX.into());
        let file = match fs::symlink_metadata(&path) {
            // The index is there before the first version, so these have lost it.
            Err(e) if e.kind() == io::ErrorKind::NotFound && stored(dir).next().is_some() => {
                return Err(damaged());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Ok(m) if m.is_file() => fs::File::open(&path).map_err(|_| Error::Storage)?,
            _ => return Err(Error::Storage),
        };
        let bytes = bounded(file, MAX_INDEX, Error::Storage).map_err(|error| match error {
            Error::Size => damaged(),
            error => error,
        })?;
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        if serde_json::from_slice::<Format>(&bytes).is_ok_and(|v| v.format > FORMAT) {
            return Err(Error::Newer);
        }
        serde_json::from_slice::<Self>(&bytes)
            .ok()
            .filter(|index| index.format == FORMAT && index.is_sound())
            .ok_or_else(damaged)
    }

    fn save(&self, dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| Error::Storage)?;
        write(&dir.join(INDEX), &bytes)
    }
}

impl Store {
    /// Load the skills in `dir`, which does not have to exist. The second value is a
    /// problem worth telling, the store is usable in every case.
    pub fn open(dir: PathBuf) -> (Self, Option<Error>) {
        let mut store = Self {
            dir,
            index: Index::default(),
            skills: Vec::new(),
        };
        let problem = match Index::read(&store.dir) {
            Ok(index) => {
                store.load(index);
                store.tidy();
                None
            }
            Err(Error::Broken(_)) => Some(store.repair()),
            Err(error) => Some(error),
        };
        (store, problem)
    }

    /// Installed skills by name.
    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    /// One installed skill. Upper case is accepted, because names are typed in the chat.
    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills
            .iter()
            .find(|skill| skill.name.eq_ignore_ascii_case(name))
    }

    /// Follow the changes of another window. True if something is different now.
    pub fn refresh(&mut self) -> Result<bool> {
        match Index::read(&self.dir) {
            Ok(index) if index == self.index => Ok(false),
            Ok(index) => {
                self.load(index);
                Ok(true)
            }
            Err(Error::Broken(_)) => Err(self.repair()),
            Err(error) => Err(error),
        }
    }

    /// What approving this candidate would do.
    pub fn change(&self, candidate: &Candidate) -> Change {
        let new = candidate.package.manifest();
        let Some(skill) = self.get(&new.name) else {
            return Change::Install;
        };
        if skill.current == candidate.package.digest() && skill.package.is_some() {
            return Change::Same;
        }
        let author = |manifest: &Manifest| manifest.author.as_deref().map(str::to_lowercase);
        match skill.manifest().and_then(author) {
            Some(before) if author(new) != Some(before.clone()) => Change::Replace,
            _ => Change::Update,
        }
    }

    /// Store an approved package. `seen` is the installed version the author compared it
    /// with. A new skill starts enabled, an update keeps the author's choices.
    pub fn install(&mut self, candidate: &Candidate, seen: Option<&str>) -> Result<()> {
        let package = &candidate.package;
        let name = &package.manifest().name;
        if name::is_reserved(name) {
            return Err(Error::Reserved(name.clone()));
        }
        let bytes = package.encode()?;
        let version = Version {
            digest: digest(&bytes),
            label: package.manifest().version.clone(),
            source: candidate.source.clone(),
            added: seconds(SystemTime::now()),
        };
        self.edit(|index, dir| {
            let before = index.skills.get(name).map(|record| record.current.as_str());
            if before != seen {
                return Err(Error::Stale);
            }
            if before.is_none() && index.skills.len() >= MAX_SKILLS {
                return Err(Error::Full);
            }
            write(&file(dir, &version.digest), &bytes)?;
            let record = index.skills.entry(name.clone()).or_insert_with(|| Record {
                enabled: true,
                denied: BTreeSet::new(),
                current: String::new(),
                versions: Vec::new(),
            });
            record.current.clone_from(&version.digest);
            record.versions.retain(|v| v.digest != version.digest);
            record.versions.insert(0, version);
            record.versions.truncate(MAX_VERSIONS);
            Ok(())
        })
    }

    /// Read a kept version for a preview.
    pub fn package(&self, name: &str, digest: &str) -> Result<Arc<Package>> {
        let skill = self.get(name).ok_or(Error::Gone)?;
        if !skill.versions.iter().any(|v| v.digest == digest) {
            return Err(Error::Gone);
        }
        read(&self.dir, &skill.name, digest)
    }

    /// Make a kept version the current one. `seen` is the version it replaces.
    pub fn roll_back(&mut self, name: &str, digest: &str, seen: &str) -> Result<()> {
        self.edit(|index, dir| {
            let record = index.skills.get_mut(name).ok_or(Error::Gone)?;
            if record.current != seen {
                return Err(Error::Stale);
            }
            if !record.versions.iter().any(|v| v.digest == digest) {
                return Err(Error::Gone);
            }
            read(dir, name, digest)?;
            record.current = digest.into();
            Ok(())
        })
    }

    /// Offer the skill in the chat, or stop offering it.
    pub fn enable(&mut self, name: &str, enabled: bool) -> Result<()> {
        self.edit(|index, dir| {
            let record = index.skills.get_mut(name).ok_or(Error::Gone)?;
            if enabled {
                read(dir, name, &record.current)?;
            }
            record.enabled = enabled;
            Ok(())
        })
    }

    /// Switch one requested permission on or off. Nothing beyond the request can be added.
    pub fn permit(&mut self, name: &str, tool: Tool, allowed: bool) -> Result<()> {
        self.edit(|index, _| {
            let record = index.skills.get_mut(name).ok_or(Error::Gone)?;
            if allowed {
                record.denied.remove(tool.name());
            } else {
                record.denied.insert(tool.name().into());
            }
            Ok(())
        })
    }

    /// Remove the skill with all versions.
    pub fn remove(&mut self, name: &str) -> Result<()> {
        self.edit(|index, _| index.skills.remove(name).map(|_| ()).ok_or(Error::Gone))
    }

    /// Change the newest index on the disk, not the one this window has read earlier.
    fn edit(&mut self, change: impl FnOnce(&mut Index, &Path) -> Result<()>) -> Result<()> {
        fs::create_dir_all(&self.dir).map_err(|_| Error::Storage)?;
        let lock = self.lock()?;
        let before = match Index::read(&self.dir) {
            Err(Error::Broken(_)) => {
                drop(lock);
                return Err(self.repair());
            }
            other => other?,
        };
        if !self.dir.join(INDEX).exists() {
            before.save(&self.dir)?;
        }
        let mut index = before.clone();
        let result = change(&mut index, &self.dir).and_then(|()| {
            if index.is_sound() {
                index.save(&self.dir)
            } else {
                Err(Error::Storage)
            }
        });
        // After a refusal the memory still follows the disk.
        let index = if result.is_ok() { index } else { before };
        self.sweep(&index);
        self.load(index);
        result
    }

    fn lock(&self) -> Result<fs::File> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join(LOCK))
            .map_err(|_| Error::Storage)?;
        // A change of another window takes a few milliseconds.
        for _ in 0..20 {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
                Err(fs::TryLockError::Error(_)) => return Err(Error::Storage),
            }
        }
        Err(Error::Busy)
    }

    fn load(&mut self, index: Index) {
        let mut before: BTreeMap<_, _> = std::mem::take(&mut self.skills)
            .into_iter()
            .filter_map(|skill| skill.package.map(|package| (skill.current, package)))
            .collect();
        self.skills = index
            .skills
            .iter()
            .map(|(name, record)| Skill {
                name: name.clone(),
                enabled: record.enabled,
                denied: record
                    .denied
                    .iter()
                    .filter_map(|tool| Tool::from_name(tool))
                    .collect(),
                package: before
                    .remove(&record.current)
                    .or_else(|| read(&self.dir, name, &record.current).ok()),
                current: record.current.clone(),
                versions: record.versions.clone(),
            })
            .collect();
        self.index = index;
    }

    /// Remove the traces of an interrupted installation, unless another window is working.
    fn tidy(&self) {
        if self.dir.is_dir()
            && let Ok(_lock) = self.lock()
            && let Ok(index) = Index::read(&self.dir)
        {
            self.sweep(&index);
        }
    }

    /// Remove files of interrupted installations and of dropped versions. Needs the lock.
    fn sweep(&self, index: &Index) {
        let used: BTreeSet<_> = index
            .skills
            .values()
            .flat_map(|record| &record.versions)
            .map(|v| v.digest.as_str())
            .collect();
        let unused = stored(&self.dir)
            .filter(|(digest, _)| !used.contains(digest.as_str()))
            .map(|(_, entry)| entry);
        let unfinished = [self.dir.clone(), self.dir.join(PACKAGES)]
            .into_iter()
            .flat_map(fs::read_dir)
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"));
        for entry in unused.chain(unfinished) {
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Recover from a damaged list. The result says what the author has to know.
    fn repair(&mut self) -> Error {
        self.recover().err().unwrap_or(Error::Recovered)
    }

    /// Rebuild a damaged list from the stored versions. Everything starts turned off,
    /// because the author's earlier choices are lost. The damaged file is kept.
    fn recover(&mut self) -> Result<()> {
        let _lock = self.lock()?;
        // Another window may have been faster.
        if let Ok(index) = Index::read(&self.dir) {
            self.load(index);
            return Ok(());
        }
        let damaged = self.dir.join(INDEX);
        if damaged.exists() {
            let backup = format!("index.damaged-{}.json", uuid::Uuid::new_v4());
            fs::copy(damaged, self.dir.join(backup)).map_err(|_| Error::Storage)?;
        }
        let mut found: BTreeMap<String, Vec<Version>> = BTreeMap::new();
        for (digest, entry) in stored(&self.dir) {
            let Ok(package) = load(&self.dir, &digest) else {
                continue;
            };
            let added = entry.metadata().and_then(|m| m.modified());
            found
                .entry(package.manifest().name.clone())
                .or_default()
                .push(Version {
                    digest,
                    label: package.manifest().version.clone(),
                    source: Source {
                        origin: Origin::Recovered,
                        name: String::new(),
                    },
                    added: added.map_or(0, seconds),
                });
        }
        let mut index = Index::default();
        for (name, mut versions) in found.into_iter().take(MAX_SKILLS) {
            versions.sort_by(|a, b| (b.added, &b.digest).cmp(&(a.added, &a.digest)));
            versions.truncate(MAX_VERSIONS);
            let Some(newest) = versions.first() else {
                continue;
            };
            let current = newest.digest.clone();
            let record = Record {
                enabled: false,
                denied: BTreeSet::new(),
                current,
                versions,
            };
            index.skills.insert(name, record);
        }
        index.save(&self.dir)?;
        self.load(index);
        Ok(())
    }
}

/// Documents that carry the name of a version, whether the index knows them or not.
fn stored(dir: &Path) -> impl Iterator<Item = (String, fs::DirEntry)> + use<> {
    fs::read_dir(dir.join(PACKAGES))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let digest = name.to_str()?.strip_suffix(".json")?;
            is_digest(digest).then(|| (digest.to_owned(), entry))
        })
}

fn file(dir: &Path, digest: &str) -> PathBuf {
    dir.join(PACKAGES).join(format!("{digest}.json"))
}

/// Read a version and check that it is still what the author approved.
fn load(dir: &Path, expected: &str) -> Result<Package> {
    let broken = || Error::Broken(String::new());
    if !is_digest(expected) {
        return Err(broken());
    }
    let path = file(dir, expected);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(broken());
    }
    let bytes = bounded(
        fs::File::open(path).map_err(|_| broken())?,
        MAX_PACKAGE,
        broken(),
    )?;
    if digest(&bytes) != expected {
        return Err(broken());
    }
    Package::decode(&bytes, expected)
}

fn read(dir: &Path, name: &str, digest: &str) -> Result<Arc<Package>> {
    load(dir, digest)
        .ok()
        .filter(|package| package.manifest().name == name)
        .map(Arc::new)
        .ok_or_else(|| Error::Broken(name.into()))
}

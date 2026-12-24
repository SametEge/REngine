//! Listed files: safe names, contents and moves.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::SetupError;

const CHUNK: usize = 1 << 20;
/// Another program holds the file. The number is the one of Windows.
pub(crate) const SHARING_VIOLATION: i32 = 32;

/// One file of the program and its exact content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Name below the program folder, with `/` between folders.
    pub path: String,
    /// Length in bytes.
    pub size: u64,
    /// SHA-256 of the content in lower case.
    pub sha256: String,
}

/// The place of a listed name below a folder.
///
/// The lists come from files that anybody may have changed. A name that could lead out of the
/// folder, or that Windows reads differently than it is written, has no place.
pub fn below(folder: &Path, name: &str) -> Option<PathBuf> {
    let mut place = folder.to_path_buf();
    for part in name.split('/') {
        if !plain(part) {
            return None;
        }
        place.push(part);
    }
    Some(place)
}

fn plain(part: &str) -> bool {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
    let stem = part.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_lowercase();
    let numbered = |start: &str| {
        stem.strip_prefix(start)
            .is_some_and(|n| n.chars().count() == 1)
    };
    !part.is_empty()
        && part.len() < 200
        && !part.ends_with(['.', ' '])
        && !part.starts_with(' ')
        && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
        && !DEVICES.contains(&stem.as_str())
        && !numbered("com")
        && !numbered("lpt")
}

/// Whether two folders are the same or one lies in the other. Windows ignores upper case.
pub(crate) fn overlaps(a: &Path, b: &Path) -> bool {
    within(a, b) || within(b, a)
}

/// Whether a path is the folder or something below it, also when one of them is written with a
/// short name or leads through a link.
pub(crate) fn within(path: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(folder)) || lower(&real(path)).starts_with(lower(&real(folder)))
}

/// The place of a path without short names and links. Parts that do not exist yet stay as they are.
fn real(path: &Path) -> PathBuf {
    let known = path
        .ancestors()
        .find_map(|p| Some((p, p.canonicalize().ok()?)));
    let Some((known, real)) = known else {
        return path.into();
    };
    match path.strip_prefix(known) {
        Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
        _ => real,
    }
}

/// The same place in the usual spelling. A path to a network keeps its own.
pub fn usual(path: &Path) -> PathBuf {
    let real = real(path);
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        Some(_) => path.into(),
        None => real,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Copy a stream to a file and return its length and SHA-256. `unreadable` names a failure of the
/// source, and `at` hears the length so far.
pub(crate) fn copy(
    from: &mut impl Read,
    unreadable: impl Fn(io::Error) -> SetupError,
    to: &mut impl io::Write,
    place: &Path,
    mut at: impl FnMut(u64) -> Result<(), SetupError>,
) -> Result<(u64, String), SetupError> {
    let mut buffer = vec![0; CHUNK];
    let mut hash = Sha256::new();
    let mut length = 0;
    loop {
        at(length)?;
        let count = from.read(&mut buffer).map_err(&unreadable)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        to.write_all(&buffer[..count])
            .map_err(|e| SetupError::file(place, e))?;
        length += count as u64;
    }
    Ok((length, hex(&hash.finalize())))
}

/// Read a file and describe it.
pub fn describe(path: &Path, name: &str) -> Result<FileEntry, SetupError> {
    let unreadable = |e| SetupError::file(path, e);
    let mut file = File::open(path).map_err(unreadable)?;
    let (size, sha256) = copy(&mut file, unreadable, &mut io::sink(), path, |_| Ok(()))?;
    Ok(FileEntry {
        path: name.into(),
        size,
        sha256,
    })
}

/// Whether the file on the drive is exactly the listed one.
pub(crate) fn same(path: &Path, entry: &FileEntry) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == entry.size)
        && describe(path, &entry.path).is_ok_and(|found| found == *entry)
}

/// Whether a running program or another open file stands in the way.
pub(crate) fn in_use(path: &Path) -> bool {
    OpenOptions::new()
        .write(true)
        .open(path)
        .is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION) && cfg!(windows))
}

/// Repeat a change for a moment. Virus scanners hold new files for a short time.
pub(crate) fn patiently(mut change: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    const PAUSE: Duration = Duration::from_millis(100);
    const TRIES: usize = 30;
    for _ in 0..TRIES {
        match change() {
            Err(e)
                if cfg!(windows)
                    && (e.kind() == io::ErrorKind::PermissionDenied
                        || e.raw_os_error() == Some(SHARING_VIOLATION)) =>
            {
                std::thread::sleep(PAUSE);
            }
            result => return result,
        }
    }
    change()
}

/// Delete a file. One that is already gone counts as deleted.
pub(crate) fn delete(path: &Path) -> Result<(), SetupError> {
    match patiently(|| fs::remove_file(path)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(|e| SetupError::file(path, e)),
    }
}

/// Whether no part of the way from the folder to the file is a link to another place.
pub(crate) fn direct(folder: &Path, path: &Path) -> bool {
    path.ancestors()
        .take_while(|p| *p != folder)
        .all(|p| !p.is_symlink())
}

/// Moves that can be taken back.
#[derive(Default)]
pub(crate) struct Moves {
    done: Vec<(PathBuf, PathBuf)>,
    folders: Vec<PathBuf>,
}

impl Moves {
    /// Move a file to a place where nothing is yet.
    pub(crate) fn step(&mut self, from: &Path, to: &Path) -> Result<(), SetupError> {
        if let Some(parent) = to.parent() {
            self.folders.extend(create(parent)?);
        }
        if to.symlink_metadata().is_ok() {
            let error = io::Error::from(io::ErrorKind::AlreadyExists);
            return Err(SetupError::File(to.into(), error));
        }
        patiently(|| fs::rename(from, to)).map_err(|e| SetupError::file(from, e))?;
        self.done.push((from.into(), to.into()));
        Ok(())
    }

    /// Put everything back in the opposite order. False means that something stayed behind.
    pub(crate) fn undo(self) -> bool {
        let mut complete = true;
        for (from, to) in self.done.iter().rev() {
            complete &= patiently(|| fs::rename(to, from)).is_ok();
        }
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
        complete
    }
}

/// Create a folder and return the new ones, the outermost first.
pub(crate) fn create(folder: &Path) -> Result<Vec<PathBuf>, SetupError> {
    let mut missing: Vec<_> = folder
        .ancestors()
        .take_while(|p| !p.exists())
        .map(Path::to_path_buf)
        .collect();
    missing.reverse();
    fs::create_dir_all(folder).map_err(|e| SetupError::file(folder, e))?;
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn a_listed_name_never_leaves_its_folder() {
        let folder = Path::new("root");
        assert_eq!(
            below(folder, "licenses/Üçüncü taraf.txt"),
            Some(folder.join("licenses").join("Üçüncü taraf.txt"))
        );
        for name in [
            "",
            "/",
            "a//b",
            "/etc/passwd",
            "..",
            "a/../../b",
            "./a",
            "a/.",
            r"..\b",
            r"a\b",
            "C:",
            "C:/Windows",
            "a:stream",
            "a.",
            "a ",
            " a",
            "a\0b",
            "a\nb",
            "nul",
            "NUL.txt",
            "Con .txt",
            "com1",
            "LPT¹.log",
            "conin$",
            "what?",
        ] {
            assert_eq!(below(folder, name), None, "{name:?}");
        }
        for name in ["common.dll", "company.txt", "nullable", "lpt10", "a b"] {
            assert!(below(folder, name).is_some(), "{name}");
        }
    }

    #[test]
    fn upper_case_does_not_hide_an_overlap() {
        let data = Path::new("/Users/Ege/AppData/Local/REngine");
        assert!(overlaps(
            Path::new("/users/ege/appdata/local/rengine"),
            data
        ));
        assert!(overlaps(
            Path::new("/Users/Ege/AppData/Local/REngine/x"),
            data
        ));
        assert!(overlaps(Path::new("/Users/Ege"), data));
        assert!(!overlaps(
            Path::new("/Users/Ege/AppData/Local/REngine 2"),
            data
        ));
        assert!(!overlaps(
            Path::new("/Users/Ege/AppData/Local/Programs/REngine"),
            data
        ));
    }

    #[test]
    fn a_changed_byte_is_noticed() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("a.txt");
        fs::write(&file, "abc")?;
        let entry = describe(&file, "a.txt")?;
        assert_eq!(entry.size, 3);
        assert_eq!(
            entry.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(same(&file, &entry));
        fs::write(&file, "abd")?;
        assert!(!same(&file, &entry));
        fs::remove_file(&file)?;
        assert!(!same(&file, &entry));
        assert!(!same(folder.path(), &entry));
        Ok(())
    }

    #[test]
    fn moves_are_taken_back_completely() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let at = |name: &str| folder.path().join(name);
        fs::write(at("old"), "old")?;
        fs::write(at("new"), "new")?;
        let mut moves = Moves::default();
        moves.step(&at("old"), &at("aside/deep/old"))?;
        moves.step(&at("new"), &at("old"))?;
        assert_eq!(fs::read_to_string(at("old"))?, "new");
        // Nothing is ever overwritten.
        assert!(moves.step(&at("old"), &at("aside/deep/old")).is_err());
        assert!(moves.step(&at("missing"), &at("other")).is_err());
        assert!(moves.undo());
        assert_eq!(fs::read_to_string(at("old"))?, "old");
        assert_eq!(fs::read_to_string(at("new"))?, "new");
        assert!(!at("aside").exists());
        Ok(())
    }

    #[test]
    fn only_new_folders_are_returned() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let deep = folder.path().join("a").join("b");
        let created = create(&deep)?;
        assert_eq!(created, [folder.path().join("a"), deep.clone()]);
        assert_eq!(create(&deep)?, [] as [PathBuf; 0]);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_file_without_sharing_is_in_use() -> Result<(), Box<dyn Error>> {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("a.exe");
        fs::write(&file, "x")?;
        assert!(!in_use(&file));
        assert!(!in_use(&folder.path().join("missing.exe")));
        // Windows opens a running program like this: others may read, but not write.
        let running = OpenOptions::new().read(true).share_mode(1).open(&file)?;
        assert!(in_use(&file));
        drop(running);
        assert!(!in_use(&file));
        Ok(())
    }
}

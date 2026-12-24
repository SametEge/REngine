//! Shared files on disk, named after their content. A download continues where it stopped
//! and only becomes visible after its checksum was verified.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::message::{Checksum, FILE_WINDOW, MAX_FILE};

/// Hexadecimal file name of a checksum.
pub fn hex(digest: &Checksum) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A file cannot be stored.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum DepotError {
    /// The disk refused.
    #[error("Could not store a shared file. Check the free space.")]
    Disk,
    /// The bytes are not the announced content.
    #[error("A shared file arrived damaged.")]
    Damaged,
    /// Not the next bytes. Harmless after a repeated request.
    #[error("A part of a shared file arrived out of order.")]
    Order,
    /// The room lost the file.
    #[error("The room no longer has a shared file.")]
    Missing,
    /// The room keeps sending new files.
    #[error("The room shares more files than one visit can store.")]
    Limit,
}

/// Bytes of unfinished files that wait for someone to come back.
const MAX_IDLE: u64 = 4 * MAX_FILE;

impl From<io::Error> for DepotError {
    fn from(_: io::Error) -> Self {
        Self::Disk
    }
}

struct Partial {
    file: File,
    size: u64,
    have: u64,
    hasher: Sha256,
}

/// Folder of verified files and unfinished downloads.
pub struct Depot {
    folder: PathBuf,
    partial: BTreeMap<Checksum, Partial>,
}

impl Depot {
    /// Use a folder and create it if necessary.
    pub fn open(folder: impl Into<PathBuf>) -> io::Result<Self> {
        let folder = folder.into();
        fs::create_dir_all(&folder)?;
        Ok(Self {
            folder,
            partial: BTreeMap::new(),
        })
    }

    /// Location of a finished file.
    pub fn path(&self, digest: &Checksum) -> PathBuf {
        self.folder.join(hex(digest))
    }

    fn part(&self, digest: &Checksum) -> PathBuf {
        self.folder.join(hex(digest) + ".part")
    }

    /// The whole verified file is here.
    pub fn has(&self, digest: &Checksum) -> bool {
        self.path(digest).is_file()
    }

    /// Start or continue a download. Returns the first missing byte.
    pub fn begin(&mut self, digest: Checksum, size: u64) -> Result<u64, DepotError> {
        if size == 0 || size > MAX_FILE {
            return Err(DepotError::Damaged);
        }
        if let Some(partial) = self.partial.get(&digest) {
            if partial.size == size {
                return Ok(partial.have);
            }
            // One of the two sizes is wrong, and so may be the bytes that came with it.
            self.discard(&digest);
        }
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.part(&digest))?;
        let mut hasher = Sha256::new();
        let mut have = 0;
        let mut buffer = vec![0; 64 << 10];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            have += n as u64;
        }
        if have >= size {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            (hasher, have) = (Sha256::new(), 0);
        }
        let partial = Partial {
            file,
            size,
            have,
            hasher,
        };
        self.partial.insert(digest, partial);
        Ok(have)
    }

    /// First missing byte and size of an unfinished download.
    pub fn progress(&self, digest: &Checksum) -> Option<(u64, u64)> {
        self.partial.get(digest).map(|p| (p.have, p.size))
    }

    /// Add the next bytes. Returns true when the file is complete and verified.
    pub fn write(
        &mut self,
        digest: &Checksum,
        offset: u64,
        data: &[u8],
    ) -> Result<bool, DepotError> {
        let partial = self.partial.get_mut(digest).ok_or(DepotError::Order)?;
        if offset != partial.have {
            return Err(DepotError::Order);
        }
        let have = partial.have + data.len() as u64;
        if have > partial.size {
            self.discard(digest);
            return Err(DepotError::Damaged);
        }
        if let Err(error) = partial.file.write_all(data) {
            // Nobody knows how much of it is in the file.
            self.discard(digest);
            return Err(error.into());
        }
        partial.hasher.update(data);
        partial.have = have;
        if have < partial.size {
            return Ok(false);
        }
        let Some(partial) = self.partial.remove(digest) else {
            return Err(DepotError::Order);
        };
        let sum: Checksum = partial.hasher.finalize().into();
        // The name promises the content, also after a power failure.
        let stored = partial.file.sync_all();
        drop(partial.file);
        if sum != *digest || stored.is_err() {
            let _ = fs::remove_file(self.part(digest));
            stored?;
            return Err(DepotError::Damaged);
        }
        fs::rename(self.part(digest), self.path(digest))?;
        Ok(true)
    }

    fn discard(&mut self, digest: &Checksum) {
        self.partial.remove(digest);
        let _ = fs::remove_file(self.part(digest));
    }

    /// At most one window of a finished file.
    pub fn read(&self, digest: &Checksum, offset: u64) -> Result<Vec<u8>, DepotError> {
        window(&self.path(digest), offset)
    }

    /// Close unfinished downloads. Their bytes stay for the next connection.
    pub fn pause(&mut self) {
        self.partial.clear();
    }

    /// Close one unfinished download. Its bytes stay for the next attempt.
    pub fn release(&mut self, digest: &Checksum) {
        self.partial.remove(digest);
    }

    /// Delete the oldest unfinished files that nobody writes when there are too many bytes
    /// of them.
    pub fn tidy(&self) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let open: Vec<_> = self
            .partial
            .keys()
            .map(|digest| self.part(digest))
            .collect();
        let idle = entries.flatten().map(|entry| entry.path()).filter(|path| {
            path.extension().is_some_and(|end| end == "part") && !open.contains(path)
        });
        let mut idle: Vec<_> = idle
            .filter_map(|path| {
                let data = fs::metadata(&path).ok()?;
                Some((data.modified().ok(), data.len(), path))
            })
            .collect();
        idle.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        let mut bytes = 0;
        for (_, size, path) in idle {
            bytes += size;
            if bytes > MAX_IDLE {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn window(path: &Path, offset: u64) -> Result<Vec<u8>, DepotError> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut data = vec![];
    file.take(FILE_WINDOW).read_to_end(&mut data)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_download_continues_after_a_restart_and_is_verified() -> Outcome {
        let dir = tempfile::tempdir()?;
        let data: Vec<u8> = (0..300_000_u32).map(|n| (n * 7) as u8).collect();
        let digest: Checksum = Sha256::digest(&data).into();
        let size = data.len() as u64;
        let mut depot = Depot::open(dir.path())?;
        assert_eq!(depot.begin(digest, size)?, 0);
        assert!(!depot.write(&digest, 0, &data[..100_000])?);
        assert_eq!(depot.write(&digest, 0, &data[..10]), Err(DepotError::Order));
        assert_eq!(depot.progress(&digest), Some((100_000, size)));
        drop(depot);
        let mut depot = Depot::open(dir.path())?;
        assert!(!depot.has(&digest));
        assert_eq!(depot.begin(digest, size)?, 100_000);
        assert!(depot.write(&digest, 100_000, &data[100_000..])?);
        assert!(depot.has(&digest));
        assert_eq!(depot.read(&digest, 0)?.len() as u64, FILE_WINDOW);
        assert_eq!(depot.read(&digest, 299_990)?, data[299_990..]);
        assert!(depot.read(&digest, size + 5)?.is_empty());
        Ok(())
    }

    #[test]
    fn wrong_content_never_becomes_a_file() -> Outcome {
        let dir = tempfile::tempdir()?;
        let mut depot = Depot::open(dir.path())?;
        let digest = [1; 32];
        assert_eq!(depot.begin(digest, 0), Err(DepotError::Damaged));
        assert_eq!(depot.begin(digest, MAX_FILE + 1), Err(DepotError::Damaged));
        depot.begin(digest, 4)?;
        assert_eq!(depot.write(&digest, 0, b"abcd"), Err(DepotError::Damaged));
        depot.begin(digest, 4)?;
        assert_eq!(depot.write(&digest, 0, b"abcde"), Err(DepotError::Damaged));
        assert!(!depot.has(&digest) && depot.progress(&digest).is_none());
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        // A folder without the bytes starts again instead of trusting an old size.
        depot.begin(digest, 8)?;
        assert!(!depot.write(&digest, 0, b"abcdef")?);
        depot.pause();
        assert_eq!(depot.begin(digest, 5)?, 0);
        // The same for a file that is still open under another size.
        assert!(!depot.write(&digest, 0, b"abc")?);
        assert_eq!(depot.begin(digest, 5)?, 3);
        assert_eq!(depot.begin(digest, 9)?, 0);
        Ok(())
    }

    #[test]
    fn old_unfinished_files_do_not_fill_the_disk() -> Outcome {
        let dir = tempfile::tempdir()?;
        let mut depot = Depot::open(dir.path())?;
        let sizes = [MAX_FILE; 6];
        for (n, size) in sizes.into_iter().enumerate() {
            let digest = [n as u8; 32];
            depot.begin(digest, size)?;
            // Sparse files take no space, but they have a length.
            let file = OpenOptions::new().write(true).open(depot.part(&digest))?;
            file.set_len(size - 1)?;
            let age = std::time::Duration::from_secs(60 * (10 - n as u64));
            file.set_modified(std::time::SystemTime::now() - age)?;
            if n != 0 {
                depot.release(&digest);
            }
        }
        fs::write(depot.path(&[9; 32]), b"finished")?;
        depot.tidy();
        let left = |n: u8| depot.part(&[n; 32]).exists();
        // The first one is the oldest, but someone still writes it.
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(left),
            [true, false, true, true, true, true]
        );
        assert!(depot.has(&[9; 32]));
        Ok(())
    }
}

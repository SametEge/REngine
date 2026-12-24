//! The program that Setup carries: one archive and the list of its files.
//!
//! The archive is the same file as the portable download. The packaging command writes both.

use std::{
    borrow::Cow,
    fs::{self, File},
    io::Cursor,
    path::Path,
};

use semver::Version;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::{
    error::SetupError,
    files::{self, FileEntry, below},
    progress::{Progress, Step},
};

/// Folder that holds everything inside the archive, so that extracting scatters nothing.
pub const FOLDER: &str = "REngine";

/// Version and files of a package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Version of the program.
    pub version: Version,
    /// Every file of the archive.
    pub files: Vec<FileEntry>,
}

/// An archive with a list that fits.
pub struct Package {
    archive: Cow<'static, [u8]>,
    manifest: Manifest,
}

fn damaged(what: impl ToString) -> SetupError {
    SetupError::Damaged(what.to_string())
}

impl Package {
    /// The package inside this program. A build for development has none.
    pub fn carried() -> Result<Option<Self>, SetupError> {
        let list = include_bytes!(concat!(env!("OUT_DIR"), "/package.json"));
        let archive = include_bytes!(concat!(env!("OUT_DIR"), "/package.zip"));
        if list.is_empty() {
            return Ok(None);
        }
        let manifest = serde_json::from_slice(list).map_err(damaged)?;
        Self::new(archive.as_slice(), manifest).map(Some)
    }

    /// Join an archive and its list. Nothing is unpacked yet.
    pub fn new(
        archive: impl Into<Cow<'static, [u8]>>,
        manifest: Manifest,
    ) -> Result<Self, SetupError> {
        for file in &manifest.files {
            if below(Path::new(""), &file.path).is_none() {
                return Err(damaged(format!("name {:?}", file.path)));
            }
        }
        Ok(Self {
            archive: archive.into(),
            manifest,
        })
    }

    /// Version and files.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Room for all files in bytes.
    pub fn size(&self) -> u64 {
        self.manifest.files.iter().map(|f| f.size).sum()
    }

    /// Write every file below a new folder and compare it with the list.
    pub fn unpack(&self, folder: &Path, progress: &Progress) -> Result<(), SetupError> {
        let mut archive = ZipArchive::new(Cursor::new(&*self.archive)).map_err(damaged)?;
        if archive.len() != self.manifest.files.len() {
            return Err(damaged("other number of files"));
        }
        let total = self.size().max(1) as f32;
        let mut before = 0;
        for (index, listed) in self.manifest.files.iter().enumerate() {
            let mut entry = archive.by_index(index).map_err(damaged)?;
            if entry.name().map_err(damaged)? != format!("{FOLDER}/{}", listed.path) {
                return Err(damaged(format!("order at {:?}", listed.path)));
            }
            let place = below(folder, &listed.path).ok_or_else(|| damaged(&listed.path))?;
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent).map_err(|e| SetupError::file(parent, e))?;
            }
            let mut file = File::create_new(&place).map_err(|e| SetupError::file(&place, e))?;
            // A damaged archive may claim any length, so never write more than the list says.
            let mut content = std::io::Read::take(&mut entry, listed.size + 1);
            let at = |length| {
                progress.at(Step::Unpacking, (before + length) as f32 / total);
                progress.check()
            };
            let unreadable = |_| damaged(&listed.path);
            let (size, sha256) = files::copy(&mut content, unreadable, &mut file, &place, at)?;
            if (size, &sha256) != (listed.size, &listed.sha256) {
                return Err(damaged(&listed.path));
            }
            // After a loss of power the new files must not be empty.
            file.sync_all().map_err(|e| SetupError::file(&place, e))?;
            before += size;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{error::Error, io::Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    /// A package with these files, as the packaging command makes it.
    pub(crate) fn package(
        version: &str,
        files: &[(&str, &[u8])],
    ) -> Result<Package, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        let mut list = vec![];
        for (name, content) in files {
            zip.start_file(format!("{FOLDER}/{name}"), SimpleFileOptions::DEFAULT)?;
            zip.write_all(content)?;
            let copy = folder.path().join("copy");
            fs::write(&copy, content)?;
            list.push(files::describe(&copy, name)?);
        }
        let manifest = Manifest {
            version: version.parse()?,
            files: list,
        };
        Ok(Package::new(zip.finish()?.into_inner(), manifest)?)
    }

    const FILES: [(&str, &[u8]); 3] = [
        ("rengine_editor.exe", b"MZ editor"),
        ("licenses/a.txt", b"text"),
        ("empty", b""),
    ];

    #[test]
    fn every_file_arrives_unchanged() -> Result<(), Box<dyn Error>> {
        let package = package("1.2.3", &FILES)?;
        assert_eq!(package.size(), 13);
        let folder = tempfile::tempdir()?;
        let place = folder.path().join("new");
        package.unpack(&place, &Progress::default())?;
        for (name, content) in FILES {
            assert_eq!(fs::read(place.join(name))?, content);
        }
        // The list survives the way through Setup.
        let text = serde_json::to_string(package.manifest())?;
        assert_eq!(
            &serde_json::from_str::<Manifest>(&text)?,
            package.manifest()
        );
        Ok(())
    }

    #[test]
    fn every_damage_is_noticed() -> Result<(), Box<dyn Error>> {
        let good = package("1.0.0", &FILES)?;
        let check = |archive: Vec<u8>, manifest: Manifest| -> Result<bool, Box<dyn Error>> {
            let folder = tempfile::tempdir()?;
            let result = Package::new(archive, manifest)
                .and_then(|p| p.unpack(&folder.path().join("new"), &Progress::default()));
            Ok(matches!(result, Err(SetupError::Damaged(_))))
        };
        let archive = good.archive.to_vec();
        let list = good.manifest.clone();
        assert!(!check(archive.clone(), list.clone())?);
        for cut in [0, 40, archive.len() / 2, archive.len() - 1] {
            assert!(check(archive[..cut].to_vec(), list.clone())?, "cut {cut}");
        }
        // The first content starts after its header of 30 bytes and its name.
        let mut flipped = archive.clone();
        flipped[30 + "REngine/rengine_editor.exe".len()] ^= 1;
        assert!(check(flipped, list.clone())?, "changed content");

        let mut other = list.clone();
        other.files.pop();
        assert!(check(archive.clone(), other)?, "file missing in the list");
        let mut other = list.clone();
        other.files.swap(0, 1);
        assert!(check(archive.clone(), other)?, "other order");
        let mut other = list.clone();
        other.files[0].size -= 1;
        assert!(check(archive.clone(), other)?, "longer than listed");
        let mut other = list;
        other.files[0].path = "../outside.exe".into();
        assert!(check(archive, other)?, "name leads out");
        Ok(())
    }

    #[test]
    fn a_stop_ends_the_work_between_two_parts() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let progress = Progress::default();
        assert!(progress.stop());
        let result = package("1.0.0", &FILES)?.unpack(&folder.path().join("new"), &progress);
        assert!(matches!(result, Err(SetupError::Cancelled)));
        Ok(())
    }
}

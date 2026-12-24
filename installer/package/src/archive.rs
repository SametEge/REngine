//! The portable archive and the list of its files. Setup carries exactly these two.

use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Write},
    path::Path,
};

use rengine_setup::{
    files,
    package::{FOLDER, Manifest, Package},
    progress::Progress,
};
use semver::Version;
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

use crate::error::PackageError;

/// Pack every file of a folder. The same files, version and date always give the same bytes.
pub fn pack(
    folder: &Path,
    version: Version,
    date: Option<[u16; 6]>,
) -> Result<(Vec<u8>, Manifest), PackageError> {
    let options = SimpleFileOptions::DEFAULT
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9))
        .last_modified_time(date.and_then(moment).unwrap_or_default());
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let mut list = vec![];
    for name in names(folder)? {
        let place = folder.join(&name);
        zip.start_file(format!("{FOLDER}/{name}"), options)?;
        let content = fs::read(&place).map_err(PackageError::file(&place))?;
        zip.write_all(&content)
            .map_err(PackageError::file(&place))?;
        list.push(files::describe(&place, &name)?);
    }
    let manifest = Manifest {
        version,
        files: list,
    };
    Ok((zip.finish()?.into_inner(), manifest))
}

fn moment([year, month, day, hour, minute, second]: [u16; 6]) -> Option<DateTime> {
    let small = |n: u16| u8::try_from(n).ok();
    DateTime::from_date_and_time(
        year,
        small(month)?,
        small(day)?,
        small(hour)?,
        small(minute)?,
        small(second)?,
    )
    .ok()
}

/// Unpack an archive with the code of Setup, which compares every file with the list.
pub fn unpack(archive: &[u8], manifest: &Manifest, folder: &Path) -> Result<(), PackageError> {
    let package = Package::new(archive.to_vec(), manifest.clone())?;
    Ok(package.unpack(folder, &Progress::default())?)
}

/// Every file below a folder, in a fixed order and with `/` between folders.
pub fn names(folder: &Path) -> Result<BTreeSet<String>, PackageError> {
    let mut names = BTreeSet::new();
    let mut waiting = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, start)) = waiting.pop() {
        for entry in fs::read_dir(&folder).map_err(PackageError::file(&folder))? {
            let path = entry.map_err(PackageError::file(&folder))?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = format!("{start}{name}");
            if path.is_dir() {
                waiting.push((path, format!("{name}/")));
            } else {
                names.insert(name);
            }
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_files_give_the_same_archive() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        fs::create_dir(folder.path().join("licenses"))?;
        for (name, content) in [
            ("rengine_editor.exe", "MZ editor".repeat(500)),
            ("licenses/a.txt", "text".into()),
            ("Beni oku.txt", "ığüşöç".into()),
        ] {
            fs::write(folder.path().join(name), content)?;
        }
        let version = Version::new(1, 2, 3);
        let date = Some([2026, 12, 24, 3, 4, 5]);
        let (archive, manifest) = pack(folder.path(), version.clone(), date)?;
        let listed: Vec<_> = manifest.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            listed,
            ["Beni oku.txt", "licenses/a.txt", "rengine_editor.exe"]
        );
        assert!(archive.len() < 1500, "{} bytes", archive.len());
        // Only the content and the date of the source count.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(folder.path().join("licenses/a.txt"), "text")?;
        assert_eq!(pack(folder.path(), version.clone(), date)?.0, archive);
        assert_ne!(pack(folder.path(), version, None)?.0, archive);

        let new = folder.path().join("new");
        unpack(&archive, &manifest, &new)?;
        let text = fs::read_to_string(new.join("Beni oku.txt"))?;
        assert_eq!(text, "ığüşöç");
        let mut other = manifest;
        other.files[1].size += 1;
        assert!(matches!(
            unpack(&archive, &other, &folder.path().join("other")),
            Err(PackageError::Unusable(_))
        ));
        Ok(())
    }

    #[test]
    fn an_impossible_date_is_left_out() {
        assert!(moment([2026, 12, 24, 23, 59, 59]).is_some());
        for wrong in [
            [1979, 1, 1, 0, 0, 0],
            [2026, 2, 30, 0, 0, 0],
            [2026, 300, 1, 0, 0, 0],
        ] {
            assert!(moment(wrong).is_none());
        }
    }
}

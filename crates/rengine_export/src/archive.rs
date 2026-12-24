//! The ZIP file for a friend.

use std::io::{Read, Seek, Write};

use chrono::{Datelike, Local, Timelike};
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    Progress,
    make::{ExportError, Files},
};

const CHUNK: usize = 1 << 20;

fn now() -> DateTime {
    let now = Local::now();
    let part = |n: u32| u8::try_from(n).unwrap_or_default();
    DateTime::from_date_and_time(
        u16::try_from(now.year()).unwrap_or_default(),
        part(now.month()),
        part(now.day()),
        part(now.hour()),
        part(now.minute()),
        part(now.second().min(59)),
    )
    .unwrap_or_default()
}

/// Write all files below one folder, so that extracting never scatters them.
pub(crate) fn pack(
    out: impl Write + Seek,
    root: &str,
    files: &Files,
    progress: &Progress,
) -> Result<(), ExportError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(now());
    let total = files.iter().map(|(_, bytes)| bytes.len()).sum();
    let mut done = 0;
    let mut zip = ZipWriter::new(out);
    for (path, bytes) in files {
        zip.start_file(format!("{root}/{path}"), options)?;
        for chunk in bytes.chunks(CHUNK) {
            progress.advance(done, total)?;
            zip.write_all(chunk)?;
            done += chunk.len();
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Read the finished archive like the person who receives it.
pub(crate) fn verify(
    file: impl Read + Seek,
    root: &str,
    files: &Files,
    progress: &Progress,
) -> Result<(), ExportError> {
    let mut zip = ZipArchive::new(file).map_err(|_| ExportError::Verify)?;
    if zip.len() != files.len() {
        return Err(ExportError::Verify);
    }
    let mut buffer = vec![0; CHUNK];
    for (n, (path, bytes)) in files.iter().enumerate() {
        progress.advance(n, files.len())?;
        let mut entry = zip.by_index(n).map_err(|_| ExportError::Verify)?;
        let name = entry.name().map_err(|_| ExportError::Verify)?;
        if name != format!("{root}/{path}") || entry.size() != bytes.len() as u64 {
            return Err(ExportError::Verify);
        }
        let mut rest = bytes.as_slice();
        // Reading to the end also compares the checksum of the archive.
        loop {
            let length = entry.read(&mut buffer).map_err(|_| ExportError::Verify)?;
            if length == 0 {
                break;
            }
            rest = rest
                .strip_prefix(&buffer[..length])
                .ok_or(ExportError::Verify)?;
            if progress.cancelled() {
                return Err(ExportError::Cancelled);
            }
        }
        if !rest.is_empty() {
            return Err(ExportError::Verify);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn files() -> Files {
        vec![
            ("Şövalye'nin Işığı.exe".into(), vec![7; 3 << 20]),
            ("data/game.json".into(), b"{}".to_vec()),
            ("data/assets/empty.bin".into(), vec![]),
        ]
    }

    #[test]
    fn turkish_names_survive_and_every_damage_is_noticed() -> Result<(), ExportError> {
        let progress = Progress::default();
        let mut out = Cursor::new(vec![]);
        pack(&mut out, "Kristal Avı", &files(), &progress)?;
        verify(
            Cursor::new(out.get_ref()),
            "Kristal Avı",
            &files(),
            &progress,
        )?;
        // Windows and other tools read these names as UTF-8 only with this bit.
        let bytes = out.into_inner();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]) & 0x800, 0x800);
        assert!(bytes.len() < 1 << 20, "{}", bytes.len());

        let check = |files: &Files| {
            let result = verify(Cursor::new(&bytes), "Kristal Avı", files, &progress);
            matches!(result, Err(ExportError::Verify))
        };
        let mut other = files();
        other[1].1 = b"[]".to_vec();
        assert!(check(&other), "changed content");
        other = files();
        other[2].0 = "data/assets/other.bin".into();
        assert!(check(&other), "other name");
        other = files();
        other.pop();
        assert!(check(&other), "extra file");
        for cut in [10, bytes.len() / 2, bytes.len() - 1] {
            let result = verify(
                Cursor::new(&bytes[..cut]),
                "Kristal Avı",
                &files(),
                &progress,
            );
            assert!(result.is_err(), "cut after {cut}");
        }
        let mut damaged = bytes.clone();
        damaged[2000] ^= 0xff;
        let result = verify(Cursor::new(damaged), "Kristal Avı", &files(), &progress);
        assert!(matches!(result, Err(ExportError::Verify)));
        Ok(())
    }

    #[test]
    fn a_stop_ends_the_work_between_two_parts() {
        let progress = Progress::default();
        progress.cancel();
        let result = pack(Cursor::new(vec![]), "Oyun", &files(), &progress);
        assert!(matches!(result, Err(ExportError::Cancelled)));
    }
}

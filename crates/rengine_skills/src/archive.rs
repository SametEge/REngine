//! Read a ZIP archive from memory. Nothing is unpacked to the disk.

use std::io::Cursor;

use zip::{CompressionMethod, ZipArchive};

use crate::{
    Candidate, Error, MAX_ENTRIES, Result, Source, name,
    package::{Item, assemble, bounded},
    text,
};

/// Upper bound for directory records before the archive crate builds its index.
const MAX_RECORDS: usize = 8192;
/// File type in a Unix mode, and the two types that a skill can contain.
const TYPE: u32 = 0o170_000;
const FILE: u32 = 0o100_000;
const FOLDER: u32 = 0o040_000;
/// Windows attributes of a folder and of a link.
const DIRECTORY: u32 = 0x10;
const REPARSE_POINT: u32 = 0x400;

pub(crate) fn open(bytes: &[u8], source: Source) -> Result<Candidate> {
    // An archive of 16 MB can list 300 000 empty entries. Stop before parsing them.
    if bytes.windows(4).filter(|w| w == b"PK\x01\x02").count() > MAX_RECORDS {
        return Err(Error::Count);
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::Damaged)?;
    if archive.len() > MAX_ENTRIES {
        return Err(Error::Count);
    }
    // Two entries over the same bytes multiply data for free. Two equal names let other
    // programs show a different file than the one that would be installed.
    if archive.has_duplicate_names() || archive.has_overlapping_entries().unwrap_or(true) {
        return Err(Error::Damaged);
    }
    let (mut items, mut order) = (Vec::new(), Vec::new());
    for index in 0..archive.len() {
        let entry = archive.by_index_data(index).map_err(|_| Error::Damaged)?;
        // Several tools write UTF-8 without the flag that announces it.
        let raw = match std::str::from_utf8(entry.name_raw()) {
            Ok(name) => name.to_owned(),
            Err(_) => entry.name().map_err(|_| Error::Damaged)?.into_owned(),
        };
        // The upper half holds the Unix mode, whichever system the entry claims to be from.
        let attributes = entry.external_attributes();
        let kind = (attributes >> 16) & TYPE;
        if entry.is_symlink()
            || !matches!(kind, 0 | FILE | FOLDER)
            || attributes & REPARSE_POINT != 0
        {
            return Err(Error::Link(text::line(&raw, 60)));
        }
        if entry.encrypted() {
            return Err(Error::Password);
        }
        let folder = raw.ends_with(['/', '\\'])
            || kind == FOLDER
            || (attributes & DIRECTORY != 0 && entry.size() == 0);
        if folder && matches!(raw.as_str(), "." | "./" | ".\\") {
            // Some tools list the top of the archive itself.
            continue;
        }
        let path = name::path(&raw)?;
        if !folder
            && !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(Error::Damaged);
        }
        order.push(index);
        items.push(Item {
            path,
            folder,
            size: entry.size(),
        });
    }
    assemble(&items, source, None, |at, limit| {
        let index = *order.get(at).ok_or(Error::Damaged)?;
        let entry = archive.by_index(index).map_err(|_| Error::Damaged)?;
        let size = entry.size();
        let bytes = bounded(entry, limit, Error::Damaged)?;
        // The limits have already used the announced size. A lie is no accident.
        if bytes.len() as u64 == size {
            Ok(bytes)
        } else {
            Err(Error::Damaged)
        }
    })
}

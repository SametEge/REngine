//! Read a skill folder without following links.

use std::{fs, path::Path};

use crate::{
    Candidate, Error, MAX_ENTRIES, Result, Source, name,
    package::{Item, assemble, bounded},
    text,
};

/// Version control and caches can hold thousands of files. They are not entered.
fn ignored(part: &str) -> bool {
    part.starts_with('.') || matches!(part, "node_modules" | "__pycache__" | "__MACOSX")
}

pub(crate) fn open(root: &Path, source: Source) -> Result<Candidate> {
    let mut items = Vec::new();
    let mut paths = Vec::new();
    let mut waiting = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = waiting.pop() {
        for entry in fs::read_dir(&folder).map_err(|_| Error::Read)? {
            let entry = entry.map_err(|_| Error::Read)?;
            let raw = entry.file_name();
            let part = raw
                .to_str()
                .ok_or_else(|| Error::Path(text::line(&raw.to_string_lossy(), 60)))?;
            if ignored(part) {
                continue;
            }
            let path = name::path(&format!("{prefix}{part}"))?;
            // Metadata of the entry itself. A link or junction is never followed.
            let metadata = fs::symlink_metadata(entry.path()).map_err(|_| Error::Read)?;
            let kind = metadata.file_type();
            if kind.is_symlink() || !(kind.is_dir() || kind.is_file()) {
                return Err(Error::Link(text::line(&path, 60)));
            }
            if items.len() >= MAX_ENTRIES {
                return Err(Error::Count);
            }
            if kind.is_dir() {
                waiting.push((entry.path(), format!("{path}/")));
            }
            items.push(Item {
                path,
                folder: kind.is_dir(),
                size: if kind.is_dir() { 0 } else { metadata.len() },
            });
            paths.push(entry.path());
        }
    }
    let outer = source.name.clone();
    assemble(&items, source, Some(&outer), |index, limit| {
        let path = paths.get(index).ok_or(Error::Read)?;
        bounded(
            fs::File::open(path).map_err(|_| Error::Read)?,
            limit,
            Error::Read,
        )
    })
}

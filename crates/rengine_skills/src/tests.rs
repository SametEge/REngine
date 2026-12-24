use std::{fs, io, path::Path};

use super::*;

mod archives;
mod chats;
mod folders;
mod headers;
mod stores;
mod texts;

type Test = std::result::Result<(), Box<dyn std::error::Error>>;

/// Instructions that pass every check.
fn skill(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: Places trees and rocks.\n---\n{body}\n")
}

/// Fixed random numbers, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

/// An archive entry that can lie in every field, which no ZIP library would write.
#[derive(Clone)]
struct Entry {
    name: Vec<u8>,
    data: Vec<u8>,
    size: usize,
    crc: u32,
    method: u16,
    flags: u16,
    system: u8,
    attributes: u32,
    /// Use the data of another entry instead of writing any.
    at: Option<usize>,
}

impl Entry {
    fn new(name: &str, content: impl AsRef<[u8]>) -> Self {
        let content = content.as_ref();
        let mut crc = flate2::Crc::new();
        crc.update(content);
        Self {
            name: name.into(),
            data: content.into(),
            size: content.len(),
            crc: crc.sum(),
            method: 0,
            flags: 0x800,
            system: 3,
            attributes: 0o100_644 << 16,
            at: None,
        }
    }

    fn deflated(name: &str, content: &[u8]) -> io::Result<Self> {
        use io::Write;
        let level = flate2::Compression::fast();
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), level);
        encoder.write_all(content)?;
        Ok(Self {
            data: encoder.finish()?,
            method: 8,
            ..Self::new(name, content)
        })
    }
}

fn zip(entries: &[Entry]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for entry in entries {
        let mut common = Vec::new();
        for field in [20, entry.flags, entry.method, 0, 33] {
            common.extend(field.to_le_bytes());
        }
        for field in [entry.crc, entry.data.len() as u32, entry.size as u32] {
            common.extend(field.to_le_bytes());
        }
        common.extend((entry.name.len() as u16).to_le_bytes());
        common.extend([0; 2]);

        let at = entry.at.unwrap_or(out.len()) as u32;
        if entry.at.is_none() {
            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend(&entry.name);
            out.extend(&entry.data);
        }
        directory.extend(b"PK\x01\x02");
        directory.extend([20, entry.system]);
        directory.extend(&common);
        directory.extend([0; 6]);
        directory.extend(entry.attributes.to_le_bytes());
        directory.extend(at.to_le_bytes());
        directory.extend(&entry.name);
    }
    let count = (entries.len() as u16).to_le_bytes();
    let (size, start) = (directory.len() as u32, out.len() as u32);
    out.extend(directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn unpack(bytes: &[u8]) -> Result<Candidate> {
    let source = Source {
        origin: Origin::Archive,
        name: "test.zip".into(),
    };
    crate::archive::open(bytes, source)
}

fn open(entries: &[Entry]) -> Result<Candidate> {
    unpack(&zip(entries))
}

/// A skill with nothing but instructions.
fn single(text: &str) -> Result<Candidate> {
    open(&[Entry::new("SKILL.md", text)])
}

/// What holds for every package that passes, whatever the source looked like.
fn check(candidate: &Candidate) {
    let package = &candidate.package;
    assert!(is_valid_name(&package.manifest().name));
    assert!(package.files().contains_key("SKILL.md"));
    assert!(package.size() <= MAX_TOTAL);
    for (path, content) in package.files() {
        assert_eq!(name::path(path).as_ref(), Ok(path));
        assert_eq!(text::clean(content).as_ref(), Some(content));
    }
}

/// Every file below a folder, with `/` between the names.
fn listing(root: &Path) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut waiting = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = waiting.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                waiting.push((entry.path(), format!("{name}/")));
            } else {
                out.push(name);
            }
        }
    }
    out.sort();
    Ok(out)
}

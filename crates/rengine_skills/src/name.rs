//! Names from strangers: the skill's own name and the file names in its package.

use std::collections::BTreeMap;

use crate::{Error, MAX_ENTRIES, Result, text};

const MAX_PATH: usize = 240;
const MAX_DEPTH: usize = 8;

/// Commands of the chat, built-in skills and words that would pass as part of the editor.
const RESERVED: [&str; 24] = [
    "admin",
    "approve",
    "assistant",
    "autocombact",
    "autocompact",
    "blender",
    "clear",
    "compact",
    "delete",
    "editor",
    "help",
    "install",
    "login",
    "meshy",
    "model",
    "onay",
    "project",
    "rengine",
    "scene",
    "settings",
    "skill",
    "skills",
    "system",
    "yardim",
];

/// The rule of the specification: 1 to 64 characters of a-z, 0-9 and single hyphens inside.
pub fn is_valid(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// Names that would imitate the editor itself. A new skill cannot take one.
pub fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name) || name.starts_with("rengine-") || device(name)
}

/// Windows opens a device for these, whatever extension or trailing spaces follow.
fn device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).trim_end();
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
    })
}

/// A relative path with `/` between plain names. Everything else is refused, although no
/// name from a package is ever used as a file name on this computer.
pub(crate) fn path(raw: &str) -> Result<String> {
    let bad = || Error::Path(text::line(raw, 60));
    // Older Windows tools write backslashes. Both must obey the same rules.
    let name = raw.replace('\\', "/");
    let name = name.strip_suffix('/').unwrap_or(&name);
    let name = name.strip_prefix("./").unwrap_or(name);
    if name.is_empty() || name.len() > MAX_PATH || !text::is_plain(name) {
        return Err(bad());
    }
    for part in name.split('/') {
        if part.is_empty()
            || matches!(part, "." | "..")
            || part.starts_with(char::is_whitespace)
            || part.ends_with(char::is_whitespace)
            || part.ends_with('.')
            || part.contains(|c: char| c.is_control() || r#":<>"|?*"#.contains(c))
            || device(part)
        {
            return Err(bad());
        }
    }
    if name.split('/').count() > MAX_DEPTH {
        return Err(bad());
    }
    Ok(name.into())
}

/// Compare names like Windows does: one letter for one letter, and the dotless ı of Turkish
/// is not an I.
fn fold(path: &str) -> String {
    path.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) if c != 'ı' => one,
                _ => c,
            }
        })
        .collect()
}

/// All names of one package. Refuses two entries that Windows would merge.
#[derive(Default)]
pub(crate) struct Names(BTreeMap<String, bool>);

impl Names {
    pub fn add(&mut self, path: &str, folder: bool) -> Result<()> {
        let twins = || Error::Twins(text::line(path, 60));
        for (at, _) in path.match_indices('/') {
            // A parent can be named by many entries, but it cannot also be a file.
            if self.0.insert(fold(&path[..at]), true) == Some(false) {
                return Err(twins());
            }
        }
        match self.0.insert(fold(path), folder) {
            Some(before) if !(before && folder) => return Err(twins()),
            _ => {}
        }
        if self.0.len() > MAX_ENTRIES {
            return Err(Error::Count);
        }
        Ok(())
    }
}

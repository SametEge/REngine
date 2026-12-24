//! Files that the instructions point to.

use std::collections::BTreeSet;

use crate::name;

/// Folders of the format. A path into one of them is a reference wherever it stands.
const FOLDERS: [&str; 3] = ["references/", "assets/", "scripts/"];
/// More than any real skill names. A longer list would only bury the preview.
const MAX_NAMED: usize = 32;
/// Longest target that can still be a path. Without it, a text of nothing but brackets would
/// be searched to its end for every one of them.
const MAX_TARGET: usize = 256;

/// Relative paths in the instructions: targets of Markdown links, and everything that starts
/// with a folder of the format.
pub(crate) fn named(body: &str) -> BTreeSet<String> {
    let links = body.match_indices("](").map(|(at, mark)| {
        let target = &body[at + mark.len()..];
        let end = target
            .char_indices()
            .take(MAX_TARGET)
            .find(|(_, c)| *c == ')' || c.is_whitespace());
        &target[..end.map_or(0, |(end, _)| end)]
    });
    let paths = body
        .split(|c: char| c.is_whitespace() || "()[]<>{}\"'`,;|*=".contains(c))
        .filter(|word| {
            let word = word.strip_prefix("./").unwrap_or(word);
            FOLDERS.iter().any(|folder| word.starts_with(folder))
        });
    let mut out = BTreeSet::new();
    for path in links.chain(paths).filter_map(file) {
        out.insert(path);
        if out.len() == MAX_NAMED {
            break;
        }
    }
    out
}

/// The file behind a target, without the anchor. None for addresses and folders.
fn file(target: &str) -> Option<String> {
    let target = target.split(['#', '?']).next()?.replace("%20", " ");
    let path = name::path(target.trim_end_matches(['.', ':', '!'])).ok()?;
    let (_, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
    let real =
        (1..=8).contains(&extension.len()) && extension.bytes().all(|b| b.is_ascii_alphanumeric());
    real.then_some(path)
}

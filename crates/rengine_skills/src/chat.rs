//! How a skill reaches the chat: by command, by suggestion, and as bounded text.

use crate::{
    Package, name,
    package::{SKILL, legal},
    text,
};

pub use crate::suggest::suggest;

/// Most skill text in one request. The instructions always fit.
pub const MAX_PROMPT: usize = 96 << 10;
/// Most characters of a description in the catalog.
const MAX_ENTRY: usize = 240;

/// `/name request` typed by the author.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command<'a> {
    /// Name without the slash, as typed. [`crate::Store::get`] accepts it in any case.
    pub name: &'a str,
    /// Everything after the name.
    pub request: &'a str,
}

/// Recognize a command at the start of a message. A path or a date is not a command.
pub fn command(text: &str) -> Option<Command<'_>> {
    let rest = text.trim_start().strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (name, request) = rest.split_at(end);
    name::is_valid(&name.to_ascii_lowercase()).then_some(Command {
        name,
        request: request.trim(),
    })
}

/// Text of a skill as it is sent with a request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    /// Instructions without the header.
    pub body: String,
    /// Other texts that the instructions name, by path.
    pub files: Vec<(String, String)>,
    /// Texts that are installed but not sent.
    pub waiting: Vec<String>,
}

/// Where a text names a file. "data.md" does not name "a.md".
fn mention(text: &str, name: &str) -> Option<usize> {
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.match_indices(name)
        .map(|(at, _)| at)
        .find(|at| !text[..*at].ends_with(inside))
}

/// Instructions plus the files they refer to, in the order of their first mention. A request
/// has a single answer, so the model cannot ask for a file later. Licenses are never sent.
pub fn prompt(package: &Package) -> Prompt {
    package.prompt.clone()
}

/// Looks for the name of every file in the instructions. With hundreds of files that takes
/// too long for the chat, which measures the request after every key. So the package does it
/// once, on the thread that checks it.
pub(crate) fn compose(package: &Package) -> Prompt {
    let body = package.body().to_owned();
    let first = |path: &str| {
        let file = path.rsplit('/').next().unwrap_or(path);
        // A Markdown link writes a space in its own way.
        let link = path.replace(' ', "%20");
        [path, &link, file]
            .into_iter()
            .find_map(|name| mention(&body, name))
    };
    let mut named: Vec<_> = package
        .files()
        .iter()
        .filter(|(path, _)| *path != SKILL && !legal(path))
        .map(|(path, text)| (first(path), path, text))
        .collect();
    named.sort_by_key(|(at, path, _)| (at.unwrap_or(usize::MAX), *path));
    let mut room = MAX_PROMPT.saturating_sub(body.len());
    let mut files = Vec::new();
    let mut waiting = Vec::new();
    for (at, path, text) in named {
        if at.is_some() && text.len() <= room {
            room -= text.len();
            files.push((path.clone(), text.clone()));
        } else {
            waiting.push(path.clone());
        }
    }
    Prompt {
        body,
        files,
        waiting,
    }
}

/// Names and shortened descriptions of the skills that a model may recommend. It costs far
/// less than the instructions, which are only sent for the skill in use.
pub fn catalog<'a>(skills: impl IntoIterator<Item = &'a crate::Skill>) -> Vec<(String, String)> {
    skills
        .into_iter()
        .filter(|skill| skill.ready())
        .filter_map(|skill| {
            let description = text::line(&skill.manifest()?.description, MAX_ENTRY);
            Some((skill.name.clone(), description))
        })
        .collect()
}

/// The first known `/name` in a reply. The model can recommend a skill, the author decides.
pub fn mentioned<'a>(reply: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.' | ':');
    names
        .into_iter()
        .filter_map(|name| {
            let command = format!("/{name}");
            reply.match_indices(&command).find_map(|(at, _)| {
                let before = reply[..at].chars().next_back();
                let mut after = reply[at + command.len()..].chars();
                // A full stop ends a sentence, but a dot inside a word belongs to a path.
                let ends = match after.next() {
                    Some('.' | ':') => !after.next().is_some_and(char::is_alphanumeric),
                    Some(c) => !inside(c),
                    None => true,
                };
                (ends && !before.is_some_and(inside)).then_some((at, name))
            })
        })
        .min_by_key(|(at, _)| *at)
        .map(|(_, name)| name)
}

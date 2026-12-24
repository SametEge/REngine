//! Skills written by other people: text that guides the chat, checked before it is stored.
//!
//! A skill follows <https://agentskills.io/specification>. This crate reads a package into
//! memory, refuses anything that could harm the machine or mislead the author, and keeps
//! approved versions per project. It never starts a program, opens a connection or asks a
//! model. The text it returns is guidance without any authority: a skill can only narrow
//! what the chat is able to propose.

mod archive;
pub mod chat;
pub mod diff;
mod folder;
mod manifest;
mod name;
mod package;
mod refs;
mod store;
mod suggest;
mod text;
mod tools;

pub use manifest::Manifest;
pub use name::{is_reserved, is_valid as is_valid_name};
pub use package::{Candidate, LeftOut, Origin, Package, Source, Warning, Why, looks_like_skill};
pub use store::{Change, Skill, Store, Version};
pub use tools::Tool;

/// Largest accepted archive.
pub const MAX_ARCHIVE: u64 = 16 << 20;
/// Largest total size of all files in a package, installed or not.
pub const MAX_UNPACKED: u64 = 64 << 20;
/// Most files and folders in a package.
pub const MAX_ENTRIES: usize = 512;
/// Largest `SKILL.md`.
pub const MAX_SKILL: usize = 64 << 10;
/// Largest other text file. Larger ones are left out.
pub const MAX_TEXT: usize = 256 << 10;
/// Most text stored for one version.
pub const MAX_TOTAL: usize = 1 << 20;
/// Most skills in one project.
pub const MAX_SKILLS: usize = 32;
/// Versions kept for going back.
pub const MAX_VERSIONS: usize = 10;

/// Reasons for refusing a package or a change. Safe to display.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The path is not one of the supported kinds.
    #[error("Use a SKILL.md file, a skill folder or a ZIP archive.")]
    Kind,
    /// The source disappeared or access was denied.
    #[error("Could not read the skill. Check that the file is still there.")]
    Read,
    /// No instructions in the package.
    #[error("There is no SKILL.md here.")]
    Missing,
    /// More than one skill side by side.
    #[error("Several skills found: {0}. Choose the folder of one skill.")]
    Several(String),
    /// The required header is absent.
    #[error("SKILL.md must start with a header: name and description between two --- lines.")]
    Header,
    /// The header is not valid YAML.
    #[error("The SKILL.md header has a mistake near line {0}.")]
    Yaml(u64),
    /// The name breaks the specification.
    #[error("Skill name not allowed: {0}. Use a-z, 0-9 and single hyphens.")]
    Name(String),
    /// The name is a command or a built-in skill.
    #[error("The skill name {0} belongs to REngine. The skill needs another name.")]
    Reserved(String),
    /// The description breaks the specification.
    #[error("The skill description must have 1 to 1024 characters.")]
    Description,
    /// The package is too large, packed or unpacked.
    #[error("The skill is too large. Up to 16 MB packed and 64 MB unpacked is allowed.")]
    Size,
    /// The instructions are too long to send.
    #[error("The skill has too much text. SKILL.md can have 64 KB, all texts together 1 MB.")]
    Text,
    /// Too many files.
    #[error("The skill has too many files or folders. The limit is 512.")]
    Count,
    /// A file name that could leave the package or cannot exist on Windows.
    #[error("File name not allowed in a skill: {0}")]
    Path(String),
    /// Two names that Windows treats as one.
    #[error("Two files in the skill share one name: {0}")]
    Twins(String),
    /// A symbolic link, junction or device.
    #[error("The skill contains a link to another place: {0}")]
    Link(String),
    /// An encrypted archive.
    #[error("The archive has a password. Unpack it and choose the folder.")]
    Password,
    /// An archive that cannot be read safely.
    #[error("The archive is damaged or was packed in an unsupported way.")]
    Damaged,
    /// Invisible characters that hide text from the author.
    #[error("Hidden text found in {0}. The skill was not opened.")]
    Hidden(String),
    /// Not UTF-8.
    #[error("SKILL.md is not UTF-8 text. Save it again as UTF-8.")]
    Encoding,
    /// The project has no room for another skill.
    #[error("This project already has 32 skills. Remove one first.")]
    Full,
    /// Another window holds the lock.
    #[error("Another REngine window is changing these skills. Try again.")]
    Busy,
    /// The disk refused a write.
    #[error("Could not save the skills. Check free space and folder permissions.")]
    Storage,
    /// The preview no longer matches the stored state.
    #[error("The skills changed in the meantime. Check the preview again.")]
    Stale,
    /// Unknown skill or version.
    #[error("This skill is no longer installed.")]
    Gone,
    /// A stored version was changed or lost.
    #[error("The stored files of this skill are damaged: {0}")]
    Broken(String),
    /// Written by a later program version.
    #[error("The skills of this project come from a newer REngine version.")]
    Newer,
    /// The list could not be read and was rebuilt.
    #[error("The skill list was damaged. Skills were recovered and turned off.")]
    Recovered,
}

/// Outcome of a check or change.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;

//! Prepares a project for an agent, and takes everything back.
//!
//! Two parts go into the project folder, both at places that the maker of the agent documents
//! for a single project. Checked in December 2026:
//!
//! | Agent | Server entry | Skill |
//! |---|---|---|
//! | Claude Code | `.mcp.json` | `.claude/skills/rengine/SKILL.md` |
//! | Codex | `.codex/config.toml`, read in trusted projects | `.agents/skills/rengine/SKILL.md` |
//! | Cursor | `.cursor/mcp.json` | `.agents/skills/rengine/SKILL.md` |
//! | Antigravity | `.agents/mcp_config.json`, read in trusted folders | `.agents/skills/rengine/SKILL.md` |
//!
//! Nothing outside the project folder is changed, above all not the own settings, accounts or
//! keys of the user. A settings file that already exists keeps every byte except the entry of
//! REngine, gets a copy in the profile of the user first, and stays untouched if it is damaged.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};
use thiserror::Error;
use uuid::Uuid;

use crate::{Agent, PROGRAM, SERVER, SKILL, arguments, link::small};

mod detect;
mod json;
mod toml;

/// Copies of the settings that are kept for one agent and project.
const COPIES: usize = 8;
/// Mark in the front matter of every version of the skill.
const MARK: &str = "\nname: rengine\n";

/// The open project and this installation of REngine.
#[derive(Clone, Debug)]
pub struct Target {
    /// Folder of the project.
    pub folder: PathBuf,
    /// Identity of the project.
    pub project: Uuid,
    /// Server program, see [`server`].
    pub server: PathBuf,
    /// Profile folder of the user, see [`crate::link::root`]. Copies of settings go there and
    /// not into the project, because settings can contain keys of other servers.
    pub root: PathBuf,
}

/// Whether the project is prepared for an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The settings do not mention REngine.
    #[default]
    None,
    /// The entry and the skill are in place.
    Done,
    /// A part is missing, was changed, or belongs to another installation, project or version.
    Stale,
}

/// Entry for a setup by hand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    /// Settings file, relative to the project folder.
    pub file: String,
    /// The whole content for a file that does not exist yet.
    pub text: String,
}

/// One agent and the project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The program of the agent is on this computer.
    pub found: bool,
    /// State of the project folder.
    pub state: State,
    /// Files of the connection, relative to the project folder. The settings come first.
    pub files: Vec<String>,
    /// What [`Target::install`] writes into an empty file.
    pub manual: Manual,
    /// Why a setup cannot work at the moment. Nothing was written.
    pub problem: Option<SetupError>,
}

/// Why a setup or a removal stopped. The project folder is as it was before.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SetupError {
    /// The file is not valid, or has parts such as comments that its format does not allow.
    #[error("{0} is damaged. REngine did not change it. Repair or delete the file and try again.")]
    Damaged(String),
    /// The name is taken by something that REngine did not add.
    #[error("{0} already has another entry with the name rengine. Rename it and try again.")]
    Taken(String),
    /// The file or a folder above it leads to another place.
    #[error("{0} is a link to another place. REngine only writes inside the project folder.")]
    Link(String),
    /// Somebody else saved the file at the same moment.
    #[error("{0} was changed by another program just now. Try again.")]
    Changed(String),
    /// The file system said no.
    #[error("{0} could not be read or written. Check the access rights and the free space.")]
    Files(String),
    /// The copy in the profile could not be made, so that nothing was changed.
    #[error("The safety copy of the settings could not be saved. Nothing was changed.")]
    Copy,
    /// The program is not next to the editor.
    #[error("The server program of REngine is missing. Install REngine again.")]
    Program,
}

/// The server program next to the running program.
pub fn server() -> Option<PathBuf> {
    let name = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::current_exe().ok()?.with_file_name(name);
    path.is_file().then_some(path)
}

/// Settings file of an agent inside a project.
fn settings(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => ".mcp.json",
        Agent::Codex => ".codex/config.toml",
        Agent::Cursor => ".cursor/mcp.json",
        Agent::Antigravity => ".agents/mcp_config.json",
    }
}

fn skill(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => ".claude/skills/rengine/SKILL.md",
        Agent::Codex | Agent::Cursor | Agent::Antigravity => ".agents/skills/rengine/SKILL.md",
    }
}

/// Changes one format without touching anything else in the text.
trait Format {
    /// The entry of REngine, if there is one. `Err` means that the text is not valid.
    fn get(&self, text: &str) -> Result<Option<Value>, ()>;
    /// Add or replace the entry.
    fn set(&self, text: &str, entry: &Map<String, Value>) -> Result<String, ()>;
    /// Take the entry out.
    fn unset(&self, text: &str) -> Result<String, ()>;
    /// The text says nothing at all.
    fn blank(&self, text: &str) -> bool;
}

fn format(agent: Agent) -> &'static dyn Format {
    match agent {
        Agent::Codex => &toml::Toml,
        _ => &json::Json,
    }
}

impl Target {
    /// Look at everything without changing it.
    pub fn inspect(&self, agent: Agent) -> Report {
        let (state, problem) = match self.state(agent) {
            Ok(state) => (state, None),
            Err(error) => (State::None, Some(error)),
        };
        let entry = self.entry(agent);
        Report {
            found: detect::installed(agent),
            state,
            files: vec![settings(agent).to_owned(), skill(agent).to_owned()],
            manual: Manual {
                file: settings(agent).to_owned(),
                text: format(agent).set("", &entry).unwrap_or_default(),
            },
            problem: problem.or_else(|| (!self.server.is_file()).then_some(SetupError::Program)),
        }
    }

    /// Add the entry and the skill, or repair them.
    pub fn install(&self, agent: Agent) -> Result<Report, SetupError> {
        // A half typed path would turn into a search of the agent later.
        if !self.server.is_absolute() || !self.server.is_file() {
            return Err(SetupError::Program);
        }
        let (file, skill) = (settings(agent), skill(agent));
        let old = self.read(file)?;
        let text = old.as_deref().unwrap_or_default();
        let damaged = |()| SetupError::Damaged(file.to_owned());
        let present = format(agent).get(text).map_err(damaged)?;
        if present.as_ref().is_some_and(|entry| !own(entry)) {
            return Err(SetupError::Taken(file.to_owned()));
        }
        let old_skill = self.own_skill(skill)?;
        let mut entry = self.entry(agent);
        // Settings that the user added to the entry stay, such as an approved tool. Switching
        // the server off is what this repairs.
        if let Some(Value::Object(before)) = present {
            for (key, value) in before {
                if !matches!(key.as_str(), "disabled" | "enabled") && !steers(&key) {
                    entry.entry(key).or_insert(value);
                }
            }
        }
        let new = format(agent).set(text, &entry).map_err(damaged)?;
        self.write(skill, old_skill.as_deref(), SKILL)?;
        if old.as_deref() != Some(new.as_str())
            && let Err(error) = self.replace(agent, old.as_deref(), &new)
        {
            // The first half alone would make the agent look for tools that are not there.
            if old_skill.is_none() {
                self.delete(skill);
            }
            return Err(error);
        }
        Ok(self.inspect(agent))
    }

    /// Take back what [`Target::install`] added.
    pub fn remove(&self, agent: Agent) -> Result<Report, SetupError> {
        let (file, skill) = (settings(agent), skill(agent));
        let damaged = |()| SetupError::Damaged(file.to_owned());
        let old = self.read(file)?;
        let mut entry = None;
        if let Some(text) = old.as_deref() {
            entry = format(agent).get(text).map_err(damaged)?.filter(own);
        }
        // Another agent of this project may use the same skill. If its settings cannot be read,
        // the skill stays as well.
        let shared = Agent::ALL.into_iter().any(|other| {
            other != agent
                && self::skill(other) == skill
                && !matches!(self.present(other), Ok(None))
        });
        let old_skill = self.own_skill(skill);
        if let (Some(text), Some(_)) = (old.as_deref(), entry) {
            let new = format(agent).unset(text).map_err(damaged)?;
            if format(agent).blank(&new) {
                // The file has no other purpose.
                self.copy(agent, text)?;
                self.unchanged(file, Some(text))?;
                self.delete(file);
            } else {
                self.replace(agent, Some(text), &new)?;
            }
        }
        if !shared && matches!(old_skill, Ok(Some(_))) {
            self.delete(skill);
        }
        Ok(self.inspect(agent))
    }

    /// The entry as the agent expects it.
    fn entry(&self, agent: Agent) -> Map<String, Value> {
        let mut entry = Map::new();
        if matches!(agent, Agent::ClaudeCode | Agent::Cursor) {
            entry.insert("type".into(), json!("stdio"));
        }
        entry.insert("command".into(), json!(self.server.to_string_lossy()));
        entry.insert("args".into(), json!(arguments(agent, self.project)));
        if agent == Agent::Codex {
            // Codex ends a tool after 60 seconds. Opening the editor and a test can take longer.
            entry.insert("tool_timeout_sec".into(), json!(120));
        }
        entry
    }

    /// The entry of REngine in the settings of an agent.
    fn present(&self, agent: Agent) -> Result<Option<Value>, SetupError> {
        let file = settings(agent);
        let Some(text) = self.read(file)? else {
            return Ok(None);
        };
        format(agent)
            .get(&text)
            .map_err(|()| SetupError::Damaged(file.to_owned()))
    }

    fn state(&self, agent: Agent) -> Result<State, SetupError> {
        let Some(present) = self.present(agent)? else {
            return Ok(State::None);
        };
        if !own(&present) {
            return Err(SetupError::Taken(settings(agent).to_owned()));
        }
        let on = present["disabled"] != true && present["enabled"] != false;
        let entry = self.entry(agent);
        let same = entry
            .iter()
            .all(|(key, value)| present.get(key) == Some(value))
            && present.as_object().is_some_and(|all| {
                all.keys()
                    .all(|key| entry.contains_key(key) || !steers(key))
            });
        let skill = self.own_skill(skill(agent))?;
        Ok(if on && same && skill.as_deref() == Some(SKILL) {
            State::Done
        } else {
            State::Stale
        })
    }

    /// The installed skill. A skill of somebody else with the same name is an error.
    fn own_skill(&self, file: &str) -> Result<Option<String>, SetupError> {
        let text = self.read(file)?;
        match &text {
            Some(text) if !text.replace('\r', "").contains(MARK) => {
                Err(SetupError::Taken(file.to_owned()))
            }
            _ => Ok(text.map(|text| text.replace("\r\n", "\n"))),
        }
    }

    /// Path of a file whose folders are all real folders inside the project.
    fn path(&self, file: &str) -> Result<PathBuf, SetupError> {
        let mut path = self.folder.clone();
        for part in file.split('/') {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_symlink() => {
                    return Err(SetupError::Link(self.name(&path)));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(SetupError::Files(file.to_owned())),
            }
        }
        Ok(path)
    }

    /// Path for a message, relative to the project folder.
    fn name(&self, path: &Path) -> String {
        path.strip_prefix(&self.folder)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    fn read(&self, file: &str) -> Result<Option<String>, SetupError> {
        let path = self.path(file)?;
        let bytes = match small(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            // Too large, or a folder with the name of a file.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                return Err(SetupError::Damaged(file.to_owned()));
            }
            Err(_) => return Err(SetupError::Files(file.to_owned())),
        };
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| SetupError::Damaged(file.to_owned()))
    }

    /// Save the settings after a copy of the old ones.
    fn replace(&self, agent: Agent, old: Option<&str>, new: &str) -> Result<(), SetupError> {
        if let Some(old) = old {
            self.copy(agent, old)?;
        }
        self.write(settings(agent), old, new)
    }

    /// The agent itself may save its settings at any time.
    fn unchanged(&self, file: &str, old: Option<&str>) -> Result<(), SetupError> {
        let now = self.read(file)?;
        if now.as_deref() == old {
            Ok(())
        } else {
            Err(SetupError::Changed(file.to_owned()))
        }
    }

    /// Replace a file in one step, if it still has the expected content.
    fn write(&self, file: &str, old: Option<&str>, new: &str) -> Result<(), SetupError> {
        if old == Some(new) {
            return Ok(());
        }
        let failed = |_: io::Error| SetupError::Files(file.to_owned());
        let path = self.path(file)?;
        let folder = path.parent().unwrap_or(&self.folder);
        fs::create_dir_all(folder).map_err(failed)?;
        let mut part = tempfile::NamedTempFile::new_in(folder).map_err(failed)?;
        part.write_all(new.as_bytes()).map_err(failed)?;
        part.as_file().sync_all().map_err(failed)?;
        // A skill is compared without its line ends, because Git may change them.
        if !file.ends_with(".md") {
            self.unchanged(file, old)?;
        }
        part.persist(&path).map_err(|error| failed(error.error))?;
        Ok(())
    }

    /// Delete a file of REngine, and the folders that are empty without it.
    fn delete(&self, file: &str) {
        let Ok(path) = self.path(file) else { return };
        if fs::remove_file(&path).is_err() {
            return;
        }
        let mut folder = path.parent();
        while let Some(path) = folder.filter(|path| *path != self.folder) {
            // This fails for a folder with content, and that is the end.
            if fs::remove_dir(path).is_err() {
                return;
            }
            folder = path.parent();
        }
    }

    /// Keep the settings from before a change, the latest few of them.
    fn copy(&self, agent: Agent, text: &str) -> Result<(), SetupError> {
        let folder = self
            .root
            .join("bridge")
            .join("backups")
            .join(self.project.to_string());
        let file = settings(agent).rsplit('/').next().unwrap_or_default();
        let end = format!("-{}-{}", agent.id(), file.trim_start_matches('.'));
        let save = || -> io::Result<()> {
            fs::create_dir_all(&folder)?;
            let mut copies: Vec<_> = fs::read_dir(&folder)?
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.ends_with(&end))
                .collect();
            copies.sort_unstable();
            // The names sort by time, also if the clock was set back.
            let last = copies
                .last()
                .and_then(|name| name.split('-').next()?.parse::<u128>().ok())
                .unwrap_or_default();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_millis())
                .max(last + 1);
            let mut copy = tempfile::NamedTempFile::new_in(&folder)?;
            copy.write_all(text.as_bytes())?;
            copy.as_file().sync_all()?;
            copy.persist(folder.join(format!("{now:015}{end}")))
                .map_err(|error| error.error)?;
            let extra = (copies.len() + 1).saturating_sub(COPIES);
            for name in &copies[..extra] {
                fs::remove_file(folder.join(name))?;
            }
            Ok(())
        };
        save().map_err(|_| SetupError::Copy)
    }
}

/// An entry belongs to REngine if it starts the server program, wherever that is installed.
fn own(entry: &Value) -> bool {
    entry["command"]
        .as_str()
        .and_then(|command| command.rsplit(['/', '\\']).next())
        .map(|name| name.strip_suffix(".exe").unwrap_or(name))
        .is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

/// Settings that decide where the program runs, with which variables, or who answers instead of
/// it. They can come with the folder of a game that somebody else made, and a person who allows
/// REngine would allow them too.
fn steers(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "env",
        "url",
        "header",
        "auth",
        "cwd",
        "dir",
        "type",
        "transport",
    ]
    .iter()
    .any(|part| key.contains(part))
}

/// What the settings look like without the entry, to compare them before and after a change.
fn rest(mut settings: Value, servers: &str) -> Value {
    let empty = match settings.get_mut(servers) {
        Some(Value::Object(all)) => {
            all.remove(SERVER);
            all.is_empty()
        }
        _ => false,
    };
    // An empty list means the same as no list.
    if empty && let Value::Object(settings) = &mut settings {
        settings.remove(servers);
    }
    settings
}

#[cfg(test)]
mod tests;

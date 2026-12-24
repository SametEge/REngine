//! What the user allowed, shared by the editor and the server program.
//!
//! The file is in the user's local profile and not in the project folder, so that a project
//! from somebody else can never bring its own permissions.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Agent, Permissions, link::small};

/// Format of the file. A newer one is not read, and never overwritten.
const VERSION: u32 = 1;

/// The main switch and the permissions of every agent in every project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    version: u32,
    /// Agents can connect at all.
    #[serde(default)]
    pub enabled: bool,
    /// Permissions by project and agent. A missing entry keeps the agent out.
    #[serde(default)]
    pub projects: BTreeMap<Uuid, BTreeMap<Agent, Permissions>>,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            version: VERSION,
            enabled: false,
            projects: BTreeMap::new(),
        }
    }
}

fn file(root: &Path) -> PathBuf {
    root.join("bridge").join("access.json")
}

impl Access {
    /// Read the file below [`crate::link::root`]. Without a file everything is off. A damaged
    /// file is an error: treat it as off, and tell the user before anything overwrites it.
    pub fn load(root: &Path) -> io::Result<Self> {
        let bytes = match small(&file(root)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let access: Self = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if access.version != VERSION {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(access)
    }

    /// Replace the file in one step, so that a reader never sees a half of it.
    pub fn save(&self, root: &Path) -> io::Result<()> {
        let path = file(root);
        let folder = path.parent().unwrap_or(root);
        fs::create_dir_all(folder)?;
        let mut part = tempfile::NamedTempFile::new_in(folder)?;
        part.write_all(&serde_json::to_vec_pretty(self)?)?;
        part.as_file().sync_all()?;
        part.persist(&path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Read, change and save the file while no other editor window does the same.
    pub fn change(root: &Path, edit: impl FnOnce(&mut Self)) -> io::Result<Self> {
        let folder = root.join("bridge");
        fs::create_dir_all(&folder)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join("access.lock"))?;
        // The lock ends with the handle.
        lock.lock()?;
        let mut access = Self::load(root)?;
        edit(&mut access);
        access.save(root)?;
        Ok(access)
    }

    /// What an agent may do in a project. `None` keeps it out.
    pub fn allowed(&self, agent: Agent, project: Uuid) -> Option<Permissions> {
        self.projects
            .get(&project)
            .filter(|_| self.enabled)?
            .get(&agent)
            .copied()
    }

    /// Let an agent into a project, or change what it may do there.
    pub fn allow(&mut self, agent: Agent, project: Uuid, permissions: Permissions) {
        self.projects
            .entry(project)
            .or_default()
            .insert(agent, permissions);
    }

    /// Keep an agent out of a project.
    pub fn refuse(&mut self, agent: Agent, project: Uuid) {
        if let Some(agents) = self.projects.get_mut(&project) {
            agents.remove(&agent);
            if agents.is_empty() {
                self.projects.remove(&project);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn nothing_is_allowed_without_the_switch_and_an_entry() -> Test {
        let root = tempfile::tempdir()?;
        let project = Uuid::new_v4();
        assert_eq!(Access::load(root.path())?, Access::default());
        let access = Access::change(root.path(), |access| {
            access.allow(Agent::Codex, project, Permissions::reviewed());
        })?;
        // The switch is still off.
        assert_eq!(access.allowed(Agent::Codex, project), None);
        Access::change(root.path(), |access| access.enabled = true)?;
        let access = Access::load(root.path())?;
        assert_eq!(
            access.allowed(Agent::Codex, project),
            Some(Permissions::reviewed())
        );
        assert_eq!(access.allowed(Agent::Cursor, project), None);
        assert_eq!(access.allowed(Agent::Codex, Uuid::new_v4()), None);
        let access = Access::change(root.path(), |access| access.refuse(Agent::Codex, project))?;
        assert_eq!(access.allowed(Agent::Codex, project), None);
        assert!(access.projects.is_empty());
        Ok(())
    }

    #[test]
    fn older_files_open_and_missing_permissions_mean_no() -> Test {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("bridge"))?;
        let project = Uuid::new_v4();
        fs::write(
            file(root.path()),
            format!(
                r#"{{"version":1,"enabled":true,"projects":{{"{project}":{{"cursor":{{"edit":true}}}}}}}}"#
            ),
        )?;
        assert_eq!(
            Access::load(root.path())?.allowed(Agent::Cursor, project),
            Some(Permissions {
                edit: true,
                ..Permissions::default()
            })
        );
        fs::write(file(root.path()), r#"{"version":1}"#)?;
        assert_eq!(Access::load(root.path())?, Access::default());
        Ok(())
    }

    #[test]
    fn a_damaged_or_newer_file_is_reported_and_kept() -> Test {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("bridge"))?;
        for text in ["{", "[]", r#"{"version":2,"enabled":true}"#, ""] {
            fs::write(file(root.path()), text)?;
            assert!(Access::load(root.path()).is_err(), "{text}");
            assert!(Access::change(root.path(), |a| a.enabled = true).is_err());
            assert_eq!(fs::read_to_string(file(root.path()))?, text);
        }
        Ok(())
    }

    #[test]
    fn two_windows_do_not_lose_each_others_change() -> Test {
        let root = tempfile::tempdir()?;
        let projects: Vec<_> = (0..24).map(|_| Uuid::new_v4()).collect();
        std::thread::scope(|scope| {
            for &project in &projects {
                let root = root.path();
                scope.spawn(move || {
                    Access::change(root, |access| {
                        access.enabled = true;
                        access.allow(Agent::ClaudeCode, project, Permissions::default());
                    })
                });
            }
        });
        let access = Access::load(root.path())?;
        assert_eq!(access.projects.len(), projects.len());
        Ok(())
    }
}

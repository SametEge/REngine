//! Looks for the programs of the agents at the places where their makers install them.
//!
//! Only the existence of files counts. No program is started, and no setting is read.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use crate::Agent;

/// Folders of this user and computer.
#[derive(Default)]
struct Places {
    home: PathBuf,
    local: PathBuf,
    roaming: PathBuf,
    machine: PathBuf,
    search: Vec<PathBuf>,
}

impl Places {
    fn here() -> Self {
        let folder = |name| env::var_os(name).map(PathBuf::from).unwrap_or_default();
        Self {
            home: env::home_dir().unwrap_or_default(),
            local: folder("LOCALAPPDATA"),
            roaming: folder("APPDATA"),
            machine: folder("ProgramFiles"),
            search: env::var_os("PATH")
                .map(|path| env::split_paths(&path).collect())
                .unwrap_or_default(),
        }
    }

    /// A command that a terminal would find.
    fn command(&self, name: &str) -> bool {
        let endings: &[&str] = if cfg!(windows) {
            &[".exe", ".cmd", ".bat"]
        } else {
            &[""]
        };
        self.search
            .iter()
            .filter(|folder| folder.is_absolute())
            .any(|folder| {
                endings
                    .iter()
                    .any(|ending| folder.join(format!("{name}{ending}")).is_file())
            })
    }

    /// A package from the Microsoft Store. Its folder is the same on every computer.
    fn package(&self, name: &str) -> bool {
        exists(&self.local, &format!("Microsoft/WindowsApps/{name}"))
    }

    /// An extension of Visual Studio Code. The folder also has the version in its name.
    fn extension(&self, name: &str) -> bool {
        fs::read_dir(self.home.join(".vscode/extensions")).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with(name))
        })
    }

    fn has(&self, agent: Agent) -> bool {
        match agent {
            Agent::ClaudeCode => {
                self.command("claude")
                    || exists(&self.home, ".local/bin/claude.exe")
                    || exists(&self.home, ".local/bin/claude")
                    || exists(&self.roaming, "npm/claude.cmd")
                    || exists(&self.local, "AnthropicClaude/claude.exe")
                    || self.package("Claude_pzs8sxrjxfjjc")
                    || self.extension("anthropic.claude-code-")
            }
            Agent::Codex => {
                self.command("codex")
                    || exists(&self.local, "Programs/OpenAI/Codex/bin/codex.exe")
                    || exists(&self.roaming, "npm/codex.cmd")
                    || self.package("OpenAI.Codex_2p2nqsd0c76g0")
                    || self.extension("openai.chatgpt-")
            }
            Agent::Cursor => {
                self.command("cursor")
                    || self.command("cursor-agent")
                    || exists(&self.local, "Programs/cursor/Cursor.exe")
                    || exists(&self.machine, "cursor/Cursor.exe")
            }
            Agent::Antigravity => {
                self.command("antigravity")
                    || self.command("agy")
                    || exists(&self.local, "Programs/Antigravity/Antigravity.exe")
                    || exists(&self.machine, "Antigravity/Antigravity.exe")
            }
        }
    }
}

/// An unknown folder is empty, and a relative path must not count.
fn exists(folder: &Path, file: &str) -> bool {
    folder.is_absolute() && folder.join(file).exists()
}

pub(super) fn installed(agent: Agent) -> bool {
    Places::here().has(agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_at_each_usual_place() -> std::io::Result<()> {
        let places = |root: &Path| Places {
            home: root.join("home"),
            local: root.join("local"),
            roaming: root.join("roaming"),
            machine: root.join("machine"),
            search: vec![PathBuf::from("."), root.join("path")],
        };
        let mut cases = vec![
            (Agent::ClaudeCode, "home/.local/bin/claude.exe"),
            (Agent::ClaudeCode, "roaming/npm/claude.cmd"),
            (
                Agent::ClaudeCode,
                "home/.vscode/extensions/anthropic.claude-code-2.1.0/x",
            ),
            (
                Agent::ClaudeCode,
                "local/Microsoft/WindowsApps/Claude_pzs8sxrjxfjjc/x",
            ),
            (Agent::Codex, "local/Programs/OpenAI/Codex/bin/codex.exe"),
            (
                Agent::Codex,
                "local/Microsoft/WindowsApps/OpenAI.Codex_2p2nqsd0c76g0/x",
            ),
            (
                Agent::Codex,
                "home/.vscode/extensions/openai.chatgpt-26.1/x",
            ),
            (Agent::Cursor, "local/Programs/cursor/Cursor.exe"),
            (Agent::Cursor, "machine/cursor/Cursor.exe"),
            (
                Agent::Antigravity,
                "local/Programs/Antigravity/Antigravity.exe",
            ),
        ];
        if cfg!(windows) {
            cases.push((Agent::Codex, "path/codex.cmd"));
            cases.push((Agent::Antigravity, "path/agy.exe"));
        } else {
            cases.push((Agent::Codex, "path/codex"));
        }
        for (agent, file) in cases {
            let root = tempfile::tempdir()?;
            let here = places(root.path());
            assert!(Agent::ALL.into_iter().all(|agent| !here.has(agent)));
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap_or(root.path()))?;
            fs::write(&path, b"")?;
            for other in Agent::ALL {
                assert_eq!(here.has(other), other == agent, "{other:?} {file}");
            }
        }
        // Without any information nothing is found, and nothing goes wrong.
        assert!(
            Agent::ALL
                .into_iter()
                .all(|agent| !Places::default().has(agent))
        );
        Ok(())
    }
}

//! Connects a coding agent to the open editor.
//!
//! An agent such as Claude Code starts the small `rengine_mcp` program and talks to it over
//! standard input and output. The program passes a fixed set of scene tools on to the editor
//! through a local connection that only the same user can open. It has no tool for a shell, a
//! free file path, the network or a secret, and the editor checks every request again.
//!
//! The editor uses four modules of this library: [`setup`] prepares a project for an agent,
//! [`access`] stores what the user allowed, [`link`] carries the requests, and [`tools`] has
//! their types together with everything that can be decided without a window.

pub mod access;
pub mod link;
pub mod protocol;
pub mod remote;
pub mod setup;
pub mod tools;

mod launch;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Key of the server in the settings of an agent, and prefix of its tools there.
pub const SERVER: &str = "rengine";
/// File name of the server program without its extension.
pub const PROGRAM: &str = "rengine_mcp";
/// Folder inside a project where an agent may leave a model, picture or sound for the editor.
pub const INCOMING: &str = "incoming";
/// Where the user finds the switches for agents. The messages for agents mention it.
pub const PLACE: &str = "Settings > Accounts > AI programs";
/// Text of the project skill, the same for every agent. It belongs into a folder called
/// [`SERVER`], as the file `SKILL.md`.
pub const SKILL: &str = include_str!("SKILL.md");

/// Command line of the server program for one agent in one project.
pub fn arguments(agent: Agent, project: Uuid) -> [String; 4] {
    [
        "--agent".to_owned(),
        agent.id().to_owned(),
        "--project".to_owned(),
        project.to_string(),
    ]
}

/// Coding agents with a tested way to add a project skill and a local server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
    /// Anthropic's Claude Code.
    ClaudeCode,
    /// OpenAI's Codex.
    Codex,
    /// The Cursor editor.
    Cursor,
    /// Google's Antigravity.
    Antigravity,
}

impl Agent {
    /// Display order.
    pub const ALL: [Self; 4] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Cursor,
        Self::Antigravity,
    ];

    /// Product name.
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Antigravity => "Antigravity",
        }
    }

    /// Stable name for arguments and files.
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Antigravity => "antigravity",
        }
    }

    /// Inverse of [`Agent::id`].
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.id() == id)
    }
}

/// What the user allowed one agent to do in one project. A connected agent can always read
/// the scene. Nothing here lets it change the scene on its own: every change is a preview, and
/// the user applies it in the editor. A missing value means no.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    /// Import files and prepare previews.
    pub edit: bool,
    /// Start and stop Play, and run the automatic Play test.
    pub play: bool,
    /// Look for problems before an export.
    pub export: bool,
}

impl Permissions {
    /// Starting point after a new connection. Every change still waits for the user.
    pub fn reviewed() -> Self {
        Self {
            edit: true,
            play: true,
            export: true,
        }
    }
}

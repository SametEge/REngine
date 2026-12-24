//! Connection of external AI programs. A person keeps talking to Claude Code, Codex, Cursor or
//! Antigravity in that program, and the program works in the open project with REngine's tools.
//! No account, key or password of the person is involved, and none is shown here.

use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

pub use rengine_mcp::{Agent, Permissions};

mod dialog;
mod entry;
mod steps;

pub(crate) use entry::{changes, heading, headline, menu_label, origin, sign_width, summary};

/// Local connection that programs use to reach this editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// Switched off. Nothing listens, and every running connection has ended.
    #[default]
    Off,
    /// Switched on, but not open yet.
    Opening,
    /// Programs can connect.
    Ready,
    /// Switched on, but the connection could not be opened. [`View::trouble`] says why.
    Failed,
}

/// Whether a program is on this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Found {
    /// The search is still running.
    #[default]
    Unknown,
    /// Not in the usual places.
    No,
    /// Installed.
    Yes,
}

/// Whether the open project is prepared for a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Setup {
    /// The settings of the program do not mention REngine.
    #[default]
    None,
    /// The skill and the server entry are in place.
    Done,
    /// A part is missing, was changed or belongs to another version of REngine.
    /// [`Command::Install`] repairs it.
    Stale,
}

/// Server entry for a setup by hand, exactly as [`Command::Install`] would write it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manual {
    /// Settings file of the program. Relative to the project folder unless it is absolute.
    pub file: String,
    /// The whole content for a file that does not exist yet.
    pub text: String,
}

/// One program and the open project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// On this computer.
    pub found: Found,
    /// In the open project.
    pub setup: Setup,
    /// The program is running and connected to this project right now.
    pub live: bool,
    /// What the person allowed in this project. An allowed program can always read the scene.
    /// `None` keeps it out. That is also the state of a project that came from another computer
    /// together with its settings files, until the person allows the program here.
    pub allowed: Option<Permissions>,
    /// Last request in UTC seconds, or zero.
    pub used: i64,
    /// A setup or removal is still being written.
    pub busy: bool,
    /// Why the last setup or removal stopped. English, translated when it is drawn.
    pub problem: Option<String>,
    /// Files of this connection, relative to the project folder.
    pub files: Vec<String>,
    /// Text for a setup by hand.
    pub manual: Option<Manual>,
}

/// Kind of a request in the activity list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Opened the project in this editor.
    Opened,
    /// Read the scene, its objects or the list of assets.
    Looked,
    /// Added a model, picture or sound to the project.
    Added,
    /// Prepared a preview.
    Proposed,
    /// The person applied the preview.
    Applied,
    /// The person or the program dropped the preview.
    Discarded,
    /// Took back its own last change.
    Undone,
    /// Started Play.
    Played,
    /// Stopped Play.
    Stopped,
    /// Ran the automatic Play test.
    Tested,
    /// Looked for problems before an export.
    Checked,
}

/// One request of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Origin.
    pub agent: Agent,
    /// Kind.
    pub what: What,
    /// Changes in a preview or an edit, otherwise zero.
    pub count: usize,
    /// The editor said no, for example because a permission is missing.
    pub refused: bool,
    /// UTC seconds.
    pub at: i64,
}

/// Preview of a program that is visible in the scene and waits for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    /// Origin.
    pub agent: Agent,
    /// Purpose in the words of the program. It is drawn as a quote and never translated, so
    /// that it cannot pass for a message of REngine. [`crate::Review`] keeps the editor's words.
    /// Empty when the program takes back its own last change.
    pub title: String,
    /// Number of changes.
    pub changes: usize,
}

/// External programs for one UI pass.
#[derive(Default)]
pub struct View {
    /// The switch and the state behind it.
    pub access: Access,
    /// A problem that concerns every program, such as a missing server program.
    /// English, translated when it is drawn.
    pub trouble: Option<String>,
    /// Folder of the open project. Without a project there is nothing to set up.
    pub folder: Option<PathBuf>,
    /// State of the programs. A missing entry counts as [`Program::default`].
    pub programs: BTreeMap<Agent, Program>,
    /// Set as long as the open review belongs to a program and not to the chat of the editor.
    pub proposal: Option<Proposal>,
    /// Latest requests for the open project, newest first.
    pub recent: Vec<Event>,
}

impl View {
    /// State of one program.
    pub fn program(&self, agent: Agent) -> &Program {
        static NEW: LazyLock<Program> = LazyLock::new(Program::default);
        self.programs.get(&agent).unwrap_or(&NEW)
    }
    /// Programs that are connected to the open project right now.
    pub fn live(&self) -> impl Iterator<Item = Agent> {
        Agent::ALL
            .into_iter()
            .filter(|agent| self.program(*agent).live)
    }
}

/// What a person wants to do with external programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Let programs connect, or end every connection and refuse new ones.
    Enable(bool),
    /// Look for installed programs and their setup again.
    Search,
    /// Add the skill and the server entry to the open project, or repair them. Settings of the
    /// person stay as they are. This also switches the access on.
    Install(Agent),
    /// Take back exactly what [`Command::Install`] added and end the connection.
    Remove(Agent),
    /// Let a program into the open project, or change what it may do there. This applies to the
    /// next request.
    Allow(Agent, Permissions),
    /// Keep a program out of the open project and end its connection. The setup stays.
    Refuse(Agent),
    /// Show the project folder in the file manager.
    Folder,
}

/// Input that was not sent yet, and what is open in the dialog.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) command: Option<Command>,
    /// Program in the details. Without a choice the most relevant one is shown.
    chosen: Option<Agent>,
    /// The removal of this program waits for a confirmation.
    removing: Option<Agent>,
    /// The person wanted to connect a program before a project was open.
    resume: bool,
    /// "Skip for now" was pressed in the guide.
    skipped: bool,
    /// Button that copied a text last, and when.
    copied: Option<(egui::Id, f64)>,
}

impl crate::Panels {
    /// Consume the wish of the person once after layout.
    pub fn take_connect_command(&mut self) -> Option<Command> {
        self.connect.command.take()
    }
}

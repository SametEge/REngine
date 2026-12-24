//! The fixed set of tools: their names, inputs, answers and permissions.
//!
//! None of them runs a command, opens a path, reaches the network or reads a secret. A call is
//! checked against its schema when the agent sends it and again when it reaches the editor.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

use crate::{Agent, INCOMING, PLACE, Permissions};

pub mod answer;
pub mod change;
mod list;
mod schema;

pub use answer::{Answer, Overview};
pub use change::{Changes, Files, Plan};
pub use list::{Tool, list};

/// Text from outside, short and without control characters, for a message.
pub fn clean(text: &str) -> String {
    schema::short(text)
}

/// Name of the tool that only the server program answers: which project is open.
pub const STATUS: &str = "editor_status";
/// Name of the tool that only the server program answers: open the editor with the project.
pub const OPEN: &str = "open_project";

/// One tool call that the editor carries out. Every value of this type passed the schema of
/// its tool, also after it was received from another process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "Raw",
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case"
)]
pub enum Call {
    /// Objects, sun, files and scenes of the open project.
    ReadScene(ReadScene),
    /// Read and check a file from the `incoming` folder. It joins the project together with
    /// the first applied preview that uses it.
    ImportFile(ImportFile),
    /// Show changes in the editor without applying them. A waiting preview of the same agent
    /// is replaced.
    PreviewChanges(Changes),
    /// Ask whether the user applied or dismissed the preview. The editor answers at once and
    /// remembers the latest outcomes. The server program repeats the question until the user
    /// has decided or the time of the agent is over.
    ApplyPreview(ApplyPreview),
    /// Drop the waiting preview of the agent.
    DiscardPreview(DiscardPreview),
    /// Prepare a preview that takes back the last applied change of the agent, as long as
    /// nothing newer was changed.
    UndoChange(Nothing),
    /// Start Play in the editor window.
    StartPlay(Nothing),
    /// Stop Play and report how far it came.
    StopPlay(Nothing),
    /// Score and progress of the running or the last Play.
    ReadPlay(Nothing),
    /// Let the scripted player try the scene without the window.
    TestPlay(Nothing),
    /// Look for problems before an export. Nothing is written or uploaded.
    CheckExport(CheckExport),
}

/// A tool without arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nothing {}

/// Arguments of `read_scene`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadScene {
    /// Part of a name, or an object id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// First object of the answer.
    pub offset: usize,
    /// Most objects in the answer.
    pub limit: usize,
    /// Read the waiting preview instead of the applied scene.
    pub preview: bool,
}

impl Default for ReadScene {
    fn default() -> Self {
        Self {
            search: None,
            offset: 0,
            limit: 80,
            preview: false,
        }
    }
}

/// Arguments of `import_file`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFile {
    /// Plain file name inside the `incoming` folder of the project.
    pub file: String,
}

/// Arguments of `apply_preview`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPreview {
    /// Identity from `preview_changes`.
    pub preview: Uuid,
    /// Longest wait for the user in seconds. Only the server program uses it.
    #[serde(default = "wait")]
    pub wait_seconds: u64,
}

fn wait() -> u64 {
    25
}

/// Arguments of `discard_preview`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscardPreview {
    /// Identity from `preview_changes`.
    pub preview: Uuid,
}

/// Destination of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Store {
    /// A ZIP file for another person.
    #[default]
    Friend,
    /// Steam.
    Steam,
    /// Epic Games Store.
    Epic,
}

/// Arguments of `check_export`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckExport {
    /// Destination of the export.
    pub target: Store,
}

/// Untrusted form of a [`Call`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    tool: String,
    #[serde(default)]
    arguments: Option<Value>,
}

impl TryFrom<Raw> for Call {
    type Error = CallError;

    fn try_from(raw: Raw) -> Result<Self, Self::Error> {
        Self::parse(&raw.tool, raw.arguments)
    }
}

/// Why a call is not usable.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CallError {
    /// No tool has this name.
    #[error("Unknown tool: {0}")]
    Unknown(String),
    /// The arguments do not fit the schema. The text names the place and the rule.
    #[error("{0}")]
    Input(String),
}

/// Part of the permissions that a tool needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// [`Permissions::edit`].
    Edit,
    /// [`Permissions::play`].
    Play,
    /// [`Permissions::export`].
    Export,
}

impl Permission {
    /// Name of the switch in the editor.
    pub fn label(self) -> &'static str {
        match self {
            Self::Edit => "Suggest changes",
            Self::Play => "Start and test the game",
            Self::Export => "Check the export",
        }
    }
}

/// Why the editor did not do what was asked. The reader is the agent, which can correct itself
/// or explain it to the user.
#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum Refusal {
    /// The user never connected the agent to this project, or took the connection back.
    #[error(
        "The user has not connected {name} to this project in REngine, or took the connection back. Ask the user to open the project in REngine and connect {name} under {PLACE}.",
        name = .0.label()
    )]
    NotConnected(Agent),
    /// A switch of the user is off.
    #[error(
        "The user has not allowed this. It needs the switch “{}” in REngine under {PLACE}. Do not look for a way around it.",
        .0.label()
    )]
    NotAllowed(Permission),
    /// The editor shows another project or no project.
    #[error("The project is not open in REngine. Use open_project, or ask the user to open it.")]
    NotOpen,
    /// The user has to decide or wait for something in the editor.
    #[error("REngine is busy: {0}")]
    Busy(String),
    /// Editing needs a stopped game.
    #[error("Play is running. Use stop_play first, or wait until the user has finished.")]
    Playing,
    /// There is no preview with this identity.
    #[error(
        "This preview is not waiting any more. Read the scene, and prepare a new preview if it is still needed."
    )]
    NoPreview,
    /// Nothing in the history belongs to the agent.
    #[error("There is no applied change of yours in this session that could be taken back.")]
    NothingToUndo,
    /// Something newer than the change of the agent would be undone as well.
    #[error(
        "The scene was changed after your last change. Only the user can go further back, with Ctrl+Z in REngine."
    )]
    NotLast,
    /// The values do not fit the scene. The text says which one and why.
    #[error("{0}")]
    Input(String),
    /// The step was tried and did not work.
    #[error("{0}")]
    Failed(String),
}

impl Call {
    /// Check the arguments of a tool and translate them. A `null` counts as a missing value.
    pub fn parse(name: &str, arguments: Option<Value>) -> Result<Self, CallError> {
        let tool = list()
            .iter()
            .find(|tool| tool.name == name && name != STATUS && name != OPEN)
            .ok_or_else(|| CallError::Unknown(schema::short(name)))?;
        let arguments = tool.check(arguments)?;
        // The names of the variants are those of the tools.
        let call = json!({"tool": name, "arguments": arguments});
        serde_json::from_value::<Checked>(call)
            .map(Self::from)
            .map_err(|error| CallError::Input(error.to_string()))
    }

    /// The tool is only useful in an open editor, and worth opening it. The others are about a
    /// preview or a game that cannot exist in a closed one.
    pub fn opens(&self) -> bool {
        matches!(
            self,
            Self::ReadScene(_)
                | Self::ImportFile(_)
                | Self::PreviewChanges(_)
                | Self::StartPlay(_)
                | Self::TestPlay(_)
                | Self::CheckExport(_)
        )
    }

    /// Name of the tool.
    pub fn name(&self) -> &'static str {
        match self {
            Self::ReadScene(_) => "read_scene",
            Self::ImportFile(_) => "import_file",
            Self::PreviewChanges(_) => "preview_changes",
            Self::ApplyPreview(_) => "apply_preview",
            Self::DiscardPreview(_) => "discard_preview",
            Self::UndoChange(_) => "undo_change",
            Self::StartPlay(_) => "start_play",
            Self::StopPlay(_) => "stop_play",
            Self::ReadPlay(_) => "read_play",
            Self::TestPlay(_) => "test_play",
            Self::CheckExport(_) => "check_export",
        }
    }

    /// Permission that the tool needs. A connected agent can always read.
    pub fn permission(&self) -> Option<Permission> {
        match self {
            Self::ReadScene(_) | Self::ReadPlay(_) => None,
            Self::ImportFile(_)
            | Self::PreviewChanges(_)
            | Self::ApplyPreview(_)
            | Self::DiscardPreview(_)
            | Self::UndoChange(_) => Some(Permission::Edit),
            Self::StartPlay(_) | Self::StopPlay(_) | Self::TestPlay(_) => Some(Permission::Play),
            Self::CheckExport(_) => Some(Permission::Export),
        }
    }
}

/// Same variants as [`Call`], for arguments that already passed the schema. Without it, reading
/// a call would run into its own check again and again.
#[derive(Deserialize)]
#[serde(tag = "tool", content = "arguments", rename_all = "snake_case")]
enum Checked {
    ReadScene(ReadScene),
    ImportFile(ImportFile),
    PreviewChanges(Changes),
    ApplyPreview(ApplyPreview),
    DiscardPreview(DiscardPreview),
    UndoChange(Nothing),
    StartPlay(Nothing),
    StopPlay(Nothing),
    ReadPlay(Nothing),
    TestPlay(Nothing),
    CheckExport(CheckExport),
}

impl From<Checked> for Call {
    fn from(call: Checked) -> Self {
        match call {
            Checked::ReadScene(a) => Self::ReadScene(a),
            Checked::ImportFile(a) => Self::ImportFile(a),
            Checked::PreviewChanges(a) => Self::PreviewChanges(a),
            Checked::ApplyPreview(a) => Self::ApplyPreview(a),
            Checked::DiscardPreview(a) => Self::DiscardPreview(a),
            Checked::UndoChange(a) => Self::UndoChange(a),
            Checked::StartPlay(a) => Self::StartPlay(a),
            Checked::StopPlay(a) => Self::StopPlay(a),
            Checked::ReadPlay(a) => Self::ReadPlay(a),
            Checked::TestPlay(a) => Self::TestPlay(a),
            Checked::CheckExport(a) => Self::CheckExport(a),
        }
    }
}

impl Permissions {
    /// Whether the user allowed a call.
    pub fn check(&self, call: &Call) -> Result<(), Refusal> {
        let Some(needed) = call.permission() else {
            return Ok(());
        };
        let allowed = match needed {
            Permission::Edit => self.edit,
            Permission::Play => self.play,
            Permission::Export => self.export,
        };
        if allowed {
            Ok(())
        } else {
            Err(Refusal::NotAllowed(needed))
        }
    }
}

/// Endings of the files that can be imported. The content is checked separately.
const ENDINGS: [&str; 6] = ["glb", "gltf", "png", "jpg", "jpeg", "wav"];

/// Turn the name from `import_file` into a path. The name cannot leave the `incoming` folder
/// of the project, and neither the folder nor the file may be a link to another place.
pub fn incoming(project: &Path, name: &str) -> Result<PathBuf, Refusal> {
    let wrong = |text: &str| Refusal::Input(text.to_owned());
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let device = ["con", "prn", "aux", "nul", "conin$", "conout$"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || stem.len() >= 4
            && stem.is_char_boundary(3)
            && ["com", "lpt"]
                .iter()
                .any(|port| stem[..3].eq_ignore_ascii_case(port))
            && stem[3..].chars().count() == 1;
    if name.is_empty()
        || name.chars().count() > 128
        || name.starts_with(['.', ' '])
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        || device
    {
        return Err(wrong(
            "Give only the name of a file, without a folder. The file has to be in the folder “incoming” of the project.",
        ));
    }
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    if !ending.is_some_and(|e| ENDINGS.iter().any(|known| e.eq_ignore_ascii_case(known))) {
        return Err(wrong(
            "Only GLB, glTF with embedded data, PNG, JPEG and WAV files can be imported.",
        ));
    }
    let folder = project.join(INCOMING);
    // A link or junction is not a directory here.
    if !fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) {
        return Err(wrong(
            "The project has no folder “incoming”. Create it next to scene.json and put the file there.",
        ));
    }
    let path = folder.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Ok(path),
        Ok(_) => Err(wrong("Folders and links cannot be imported.")),
        Err(_) => Err(Refusal::Input(format!(
            "There is no file “{name}” in the folder “incoming” of the project."
        ))),
    }
}

#[cfg(test)]
mod tests;

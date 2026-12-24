//! Results of the tools, in the words and units that a person sees in the editor.

use rengine_core::{Components, EntityUid, Gameplay, ProjectSnapshot, SceneEntity, Shape, visible};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Permissions;

use super::{
    ReadScene,
    change::{Color, Files, Form, Role, linear_to_hex, to_degrees},
};

/// Result of one tool. On the wire to the agent only the inner object is visible.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", content = "value", rename_all = "snake_case")]
pub enum Answer {
    /// Answer to [`super::Call::ReadScene`].
    Scene(Box<Scene>),
    /// Answer to [`super::Call::ImportFile`].
    File(Imported),
    /// Answer to [`super::Call::PreviewChanges`] and [`super::Call::UndoChange`].
    Preview(Preview),
    /// Answer to [`super::Call::ApplyPreview`] and [`super::Call::DiscardPreview`].
    Decision(Decision),
    /// Answer to [`super::Call::StartPlay`], [`super::Call::StopPlay`] and
    /// [`super::Call::ReadPlay`].
    Play(Play),
    /// Answer to [`super::Call::TestPlay`].
    Trial(Trial),
    /// Answer to [`super::Call::CheckExport`].
    Export(Export),
}

impl Answer {
    /// The inner object as JSON text, with numbers as short as they were in the editor.
    pub fn text(&self) -> String {
        let text = match self {
            Self::Scene(answer) => serde_json::to_string(answer),
            Self::File(answer) => serde_json::to_string(answer),
            Self::Preview(answer) => serde_json::to_string(answer),
            Self::Decision(answer) => serde_json::to_string(answer),
            Self::Play(answer) => serde_json::to_string(answer),
            Self::Trial(answer) => serde_json::to_string(answer),
            Self::Export(answer) => serde_json::to_string(answer),
        };
        // Other people choose names as well, and only the agent would read what they hide.
        visible(&text.unwrap_or_default())
    }
}

/// What the server program knows about the editor. The editor itself never sends this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Overview {
    /// The editor and the project.
    pub editor: Editor,
    /// The user has let the agent into this project.
    pub connected: bool,
    /// What the agent may do. All off without a connection.
    pub allowed: Permissions,
    /// Name of the connected project, if it is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The project has changes that are not in its file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<bool>,
    /// Play is running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playing: Option<bool>,
    /// A change waits for the user in the editor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<bool>,
    /// What the agent can do now.
    pub next: String,
}

/// Where the connected project is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Editor {
    /// Open in a running editor.
    Ready,
    /// The editor runs without a project.
    Center,
    /// The editor runs with another project.
    Other,
    /// An editor runs but does not answer at the moment.
    Busy,
    /// No editor runs, or none lets agents in.
    Closed,
}

/// The open scene, or the part of it that was asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Name of the project.
    pub project: String,
    /// Scene in the editor window.
    pub scene: String,
    /// Scene that opens first in the game.
    pub start_scene: String,
    /// Every scene of the project.
    pub scenes: Vec<String>,
    /// Grows with every change.
    pub revision: u64,
    /// The project has changes that are not in its file.
    pub unsaved: bool,
    /// The objects show the waiting preview, not the applied scene.
    pub preview: bool,
    /// Object that the user selected in the editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<EntityUid>,
    /// The sun.
    pub sun: SunView,
    /// Models, pictures and sounds of the project.
    pub files: Vec<File>,
    /// Number of objects that match the question.
    pub total: usize,
    /// Continue here to read the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    /// Objects of the scene in a stable order.
    pub objects: Vec<Object>,
}

/// Direction and strength of the sun.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SunView {
    /// Bearing in degrees from -Z towards +X.
    pub azimuth: f32,
    /// Degrees above the horizon.
    pub elevation: f32,
    /// Brightness in lux.
    pub lux: f32,
    /// Color as `#rrggbb`.
    pub color: String,
}

/// Type of a project file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// Triangle model.
    Model,
    /// Picture for the surface of an object.
    Texture,
    /// Sound that starts with Play.
    Sound,
}

impl From<rengine_core::Kind> for FileKind {
    fn from(kind: rengine_core::Kind) -> Self {
        match kind {
            rengine_core::Kind::Model => Self::Model,
            rengine_core::Kind::Texture => Self::Texture,
            rengine_core::Kind::Audio => Self::Sound,
        }
    }
}

/// One entry of the project files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// Identity for `place`, `texture` and `sound`.
    pub id: EntityUid,
    /// Name in the editor.
    pub name: String,
    /// Type.
    pub kind: FileKind,
    /// Width, height and depth of a model in meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
}

/// One object of the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    /// Identity in later calls.
    pub id: EntityUid,
    /// Name in the object list. A slash separates folders.
    pub name: String,
    /// What it is.
    pub kind: Form,
    /// Center in meters. Y points up.
    pub position: [f32; 3],
    /// Degrees around X, Y and Z, as in the inspector. Missing without a rotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    /// Width, height and depth in meters.
    pub size: [f32; 3],
    /// Color as `#rrggbb`.
    pub color: Color,
    /// Model file of this object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<EntityUid>,
    /// Object that this one follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<EntityUid>,
    /// Part in the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Points for collecting it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<u8>,
    /// The player cannot walk through it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub solid: bool,
    /// Neither visible nor part of the game.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// The user protected it against changes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Picture on its surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<EntityUid>,
    /// Sound that starts with Play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<EntityUid>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Three decimals are a millimeter. The rest is noise from 32-bit numbers.
pub(super) fn round(value: f32) -> f32 {
    let rounded = (f64::from(value) * 1000.).round() / 1000.;
    // No "-0.0" in an answer.
    rounded as f32 + 0.
}

impl Form {
    fn of(data: &SceneEntity) -> Self {
        let Components {
            camera,
            light,
            hud,
            empty,
            ..
        } = data.components;
        for (on, form) in [
            (camera, Self::Camera),
            (light, Self::Light),
            (hud, Self::Text),
            (empty, Self::Group),
        ] {
            if on {
                return form;
            }
        }
        match data.shape {
            Shape::Cube => Self::Cube,
            Shape::Sphere => Self::Sphere,
            Shape::Cylinder => Self::Cylinder,
            Shape::Cone => Self::Cone,
            Shape::Plane => Self::Plane,
            Shape::Mesh(_) => Self::Model,
        }
    }
}

impl Object {
    /// Describe one object of a scene.
    pub fn new(project: &ProjectSnapshot, id: EntityUid, data: &SceneEntity) -> Self {
        let (role, points) = match data.gameplay {
            Some(Gameplay::Player) => (Some(Role::Player), None),
            Some(Gameplay::Collectible { points }) => (Some(Role::Collectible), points),
            Some(Gameplay::Finish) => (Some(Role::Finish), None),
            None => (None, None),
        };
        let t = &data.transform;
        Self {
            id,
            name: data.name.clone(),
            kind: Form::of(data),
            position: t.translation.map(round),
            rotation: Some(to_degrees(t.rotation).map(round)).filter(|r| *r != [0.; 3]),
            size: t.scale.map(round),
            color: Color(data.color),
            file: match data.shape {
                Shape::Mesh(file) => Some(file),
                _ => None,
            },
            parent: data.components.parent,
            role,
            points,
            solid: project.is_solid(data),
            hidden: data.components.hidden,
            locked: data.components.locked,
            texture: data.components.texture,
            sound: data.components.sound,
        }
    }
}

impl Scene {
    /// Answer a question about a scene. The caller adds what only the editor knows: the name
    /// of the project, [`Scene::unsaved`], [`Scene::preview`] and the selection.
    pub fn read(question: &ReadScene, project: &ProjectSnapshot, files: &Files<'_>) -> Self {
        let wanted = question.search.as_deref().map(str::to_lowercase);
        let matches = |id: EntityUid, data: &SceneEntity| {
            wanted.as_deref().is_none_or(|text| {
                data.name.to_lowercase().contains(text) || id.to_string() == text
            })
        };
        let found: Vec<_> = project
            .entities()
            .iter()
            .filter(|(id, data)| matches(**id, data))
            .collect();
        let start = question.offset.min(found.len());
        let end = (start + question.limit).min(found.len());
        let sun = project.lighting();
        Self {
            project: String::new(),
            scene: project.active_scene().to_owned(),
            start_scene: project.startup_scene().to_owned(),
            scenes: project.scene_names().map(str::to_owned).collect(),
            revision: project.revision(),
            unsaved: false,
            preview: false,
            selected: None,
            sun: SunView {
                azimuth: round(sun.azimuth_degrees),
                elevation: round(sun.elevation_degrees),
                lux: round(sun.illuminance_lux),
                color: linear_to_hex(sun.color),
            },
            files: project
                .resources()
                .iter()
                .map(|(&id, resource)| File {
                    id,
                    name: resource.name.clone(),
                    kind: resource.kind.into(),
                    size: files.placed_size(resource).map(|size| size.map(round)),
                })
                .collect(),
            total: found.len(),
            next_offset: (end < found.len()).then_some(end),
            objects: found[start..end]
                .iter()
                .map(|(id, data)| Object::new(project, **id, data))
                .collect(),
        }
    }
}

/// A file from the `incoming` folder that the editor has read and checked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    /// Identity for `place`, `texture` and `sound` in the next preview.
    pub id: EntityUid,
    /// Name that it has in the project files.
    pub name: String,
    /// Type by content.
    pub kind: FileKind,
    /// Width, height and depth of a model in meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// Triangles of a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// The file already belonged to the project. Otherwise it joins the project together with
    /// the first applied preview that uses it.
    pub in_project: bool,
}

/// Changes that are visible in the editor but not applied. Only the user can apply them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    /// Identity for `apply_preview` and `discard_preview`.
    pub preview: Uuid,
    /// One line for every change.
    pub changes: Vec<String>,
    /// Objects that the preview adds.
    pub created: Vec<Created>,
}

/// A new object of a preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// Identity, valid after the preview is applied.
    pub id: EntityUid,
    /// Name.
    pub name: String,
    /// Alias from the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

/// What happened to a preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It is part of the scene and can be undone.
    Applied,
    /// The user or the agent dropped it. The scene is unchanged.
    Dismissed,
    /// The user has not decided yet.
    Waiting,
}

/// Outcome of a preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// The preview.
    pub preview: Uuid,
    /// What happened to it.
    pub state: State,
    /// Revision of the scene now.
    pub revision: u64,
}

/// State of Play in the editor window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Play {
    /// Play is running. Otherwise the values are those of its end.
    pub running: bool,
    /// Time in the game.
    pub seconds: f32,
    /// Collected points.
    pub score: u32,
    /// Points in the scene.
    pub goal: u32,
    /// The player won.
    pub won: bool,
    /// Place of the player or character in meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<[f32; 3]>,
}

/// How the automatic Play test ended. The names are those of `rengine_game::trial::Outcome`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every point was collected and the round was won.
    Finished,
    /// Some points or the finish were out of reach.
    Unfinished,
    /// There is a player, but nothing to collect and no finish.
    Goalless,
    /// The imported character walks.
    Walks,
    /// The imported character cannot leave its place.
    Stuck,
    /// The scene has nobody to control.
    Nobody,
    /// The test took too long.
    Stopped,
}

/// Result of the automatic Play test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trial {
    /// How it ended.
    pub outcome: Outcome,
    /// Collected points.
    pub score: u32,
    /// Points in the scene.
    pub goal: u32,
    /// Length in game time.
    pub seconds: u32,
    /// Collectibles or the finish without a known route.
    pub missed: Vec<Missed>,
}

/// A goal that the automatic player did not reach.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missed {
    /// Identity.
    pub id: EntityUid,
    /// Name.
    pub name: String,
}

/// Weight of a result before an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The export stops until this is fixed.
    Blocker,
    /// The game works, but the user should know this.
    Warning,
    /// Checked and in order.
    Passed,
}

/// One result before an export.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// Weight.
    pub level: Level,
    /// Part of the game, for example `assets`.
    pub area: String,
    /// Explanation in English.
    pub text: String,
}

/// Everything that was checked before an export. Nothing is written or uploaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Export {
    /// Something must be fixed before an export.
    pub blocked: bool,
    /// The check read the saved file, and the project has newer changes.
    pub unsaved: bool,
    /// Results, the most serious first.
    pub issues: Vec<Issue>,
}

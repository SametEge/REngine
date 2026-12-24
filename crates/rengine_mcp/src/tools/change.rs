//! A list of wishes from an agent becomes one edit of the scene.
//!
//! Agents write colors as `#rrggbb`, angles in degrees and sizes in meters, exactly like the
//! inspector shows them. The translation happens here and does not need a window.

use std::collections::{BTreeMap, BTreeSet};

use glam::{EulerRot, Mat3, Quat, Vec3};
use rengine_core::{
    Components, EntityUid, Gameplay, Kind, Lighting, ProjectSnapshot, Resource, SceneEntity,
    SceneOp, Shape, Transform,
};
use serde::{Deserialize, Serialize};

use super::{
    Refusal,
    answer::{Created, round},
};

/// Most wishes in one preview, the same number as for the built-in assistant. Objects that
/// only follow their parent do not count.
pub const MAX_CHANGES: usize = 64;

pub(super) const ALIAS: &str =
    "An alias is @, a lowercase letter and up to 31 lowercase letters, digits or _.";

/// Arguments of `preview_changes`. Every list may be empty, but not all of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    /// Short description that the user reads above the preview.
    pub title: String,
    /// New objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<NewObject>,
    /// Copies of models from the project files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub place: Vec<NewModel>,
    /// Changes of existing objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change: Vec<ObjectChange>,
    /// Objects to remove, together with everything below them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<EntityUid>,
    /// The sun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<Sun>,
}

/// What an object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// Box.
    Cube,
    /// Ball.
    Sphere,
    /// Upright cylinder.
    Cylinder,
    /// Upright cone.
    Cone,
    /// Flat ground.
    Plane,
    /// Invisible parent for other objects.
    Group,
    /// View at the start of Play.
    Camera,
    /// Symbol of the sun.
    Light,
    /// Its name is a line of text on the screen during Play.
    Text,
    /// Copy of a model file. `place` creates it.
    Model,
}

/// Part of an object in the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Moved with the keyboard.
    Player,
    /// Gives points when the player touches it.
    Collectible,
    /// Ends the game after every point was collected.
    Finish,
}

/// Property that `clear` can take away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The object no longer follows another one.
    Parent,
    /// The object is plain scenery again.
    Role,
    /// Back to the own surface.
    Texture,
    /// No sound.
    Sound,
}

/// Display color, written as `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub [f32; 3]);

impl TryFrom<String> for Color {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        const FORM: &str = "Write a color as #rrggbb, for example #3fa34d.";
        let digits = text.strip_prefix('#').ok_or(FORM)?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(FORM);
        }
        let number = u32::from_str_radix(digits, 16).map_err(|_| FORM)?;
        Ok(Self([16, 8, 0].map(|shift| {
            f32::from(((number >> shift) & 0xff) as u8) / 255.
        })))
    }
}

impl From<Color> for String {
    fn from(Color(color): Color) -> Self {
        let [r, g, b] = color.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// The sun stores linear light, while agents and people think in display colors.
pub(super) fn linear_to_hex(color: [f32; 3]) -> String {
    Color(color.map(|v| {
        if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    }))
    .into()
}

fn linear(Color(color): Color) -> [f32; 3] {
    color.map(|v| {
        let light = if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        light.clamp(0., 1.)
    })
}

/// Same axes and order as the inspector.
fn from_degrees(degrees: [f32; 3]) -> Quat {
    let [x, y, z] = degrees.map(f32::to_radians);
    Quat::from_euler(EulerRot::XYZ, x, y, z)
}

/// Rounding must not push a part of the rotation above one, which the project refuses.
fn stored(rotation: Quat) -> [f32; 4] {
    rotation.normalize().to_array().map(|v| v.clamp(-1., 1.))
}

pub(super) fn to_degrees(rotation: [f32; 4]) -> [f32; 3] {
    let (x, y, z) = Quat::from_array(rotation).to_euler(EulerRot::XYZ);
    [x, y, z].map(f32::to_degrees)
}

/// An object in the scene, or `@alias` of an object from the same call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Target {
    /// Existing object.
    Object(EntityUid),
    /// New object of this call.
    Alias(String),
}

impl TryFrom<String> for Target {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if !text.starts_with('@') {
            return EntityUid::try_from(text)
                .map(Self::Object)
                .map_err(|_| "Use an object id from read_scene, or the @alias of a new object.");
        }
        if is_alias(&text) {
            Ok(Self::Alias(text))
        } else {
            Err(ALIAS)
        }
    }
}

impl From<Target> for String {
    fn from(target: Target) -> Self {
        match target {
            Target::Object(id) => id.to_string(),
            Target::Alias(alias) => alias,
        }
    }
}

pub(super) fn is_alias(text: &str) -> bool {
    let mut letters = text.bytes();
    letters.next() == Some(b'@')
        && letters.next().is_some_and(|b| b.is_ascii_lowercase())
        && text.len() <= 33
        && letters.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Properties that new and existing objects share.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Surface color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Object to follow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Target>,
    /// Part in the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Points of a collectible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<u8>,
    /// The player cannot walk through it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid: Option<bool>,
    /// Keep it out of the picture and the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// Picture file for the surface.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<EntityUid>,
    /// Sound file that starts with Play.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<EntityUid>,
}

/// A new object without a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewObject {
    /// Name for this object inside the same call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Name in the object list.
    pub name: String,
    /// What it is.
    pub kind: Form,
    /// Center in meters.
    pub position: [f32; 3],
    /// Degrees around X, Y and Z.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    /// Width, height and depth in meters. One meter each without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// The rest.
    #[serde(flatten)]
    pub look: Look,
}

/// A copy of a model file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewModel {
    /// Name for this object inside the same call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Model file from `read_scene` or `import_file`.
    pub file: EntityUid,
    /// Name in the object list. The file name without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Point that the model stands on.
    pub ground: [f32; 3],
    /// Degrees around X, Y and Z.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    /// Height in meters. The model keeps its proportions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// The rest.
    #[serde(flatten)]
    pub look: Look,
}

/// New values for an object. Missing values stay as they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectChange {
    /// The object.
    pub object: Target,
    /// New name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New center in meters. Everything below the object moves along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    /// New degrees around X, Y and Z.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    /// New width, height and depth in meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// Properties to take away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<Part>,
    /// The rest.
    #[serde(flatten)]
    pub look: Look,
}

/// New values for the sun. Missing values stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sun {
    /// Bearing in degrees from -Z towards +X.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub azimuth: Option<f32>,
    /// Degrees above the horizon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f32>,
    /// Brightness in lux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lux: Option<f32>,
    /// Color of the light.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// What the editor knows about model, picture and sound files.
pub struct Files<'a> {
    /// Files that were imported for the agent and are not part of the project yet.
    pub staged: &'a BTreeMap<EntityUid, Resource>,
    /// Width, height and depth of a model by its stored source.
    pub size: &'a dyn Fn(EntityUid) -> Option<[f32; 3]>,
}

impl Files<'_> {
    /// Size of a new copy with the settings of its catalog entry.
    pub fn placed_size(&self, resource: &Resource) -> Option<[f32; 3]> {
        if resource.kind != Kind::Model {
            return None;
        }
        let [x, y, z] = (self.size)(resource.source)?.map(|side| side * resource.scale);
        Some(if resource.z_up { [x, z, y] } else { [x, y, z] })
    }
}

/// One edit of the scene that can be undone in a single step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Operations in order.
    pub ops: Vec<SceneOp>,
    /// Objects that the edit creates.
    pub created: Vec<Created>,
    /// One English line for every change.
    pub lines: Vec<String>,
}

fn wrong(text: impl Into<String>) -> Refusal {
    Refusal::Input(text.into())
}

/// Working copy of the touched objects.
struct Draft<'a> {
    project: &'a ProjectSnapshot,
    files: &'a Files<'a>,
    aliases: BTreeMap<&'a str, EntityUid>,
    /// New and changed objects.
    objects: BTreeMap<EntityUid, SceneEntity>,
    removed: BTreeSet<EntityUid>,
    /// Imported files that become part of the project with this edit.
    joined: BTreeSet<EntityUid>,
}

impl Changes {
    /// Translate the wishes into one edit and try it on a copy of the project. The project
    /// itself does not change.
    pub fn plan(&self, project: &ProjectSnapshot, files: &Files<'_>) -> Result<Plan, Refusal> {
        let wishes = self.add.len()
            + self.place.len()
            + self.change.len()
            + self.remove.len()
            + usize::from(self.sun.is_some());
        if wishes == 0 {
            return Err(wrong(
                "The preview is empty. Fill at least one of add, place, change, remove and sun.",
            ));
        }
        if wishes > MAX_CHANGES {
            return Err(wrong(format!(
                "These are {wishes} changes. One preview can hold {MAX_CHANGES}. Split the work."
            )));
        }
        let mut draft = Draft {
            project,
            files,
            aliases: BTreeMap::new(),
            objects: BTreeMap::new(),
            removed: BTreeSet::new(),
            joined: BTreeSet::new(),
        };
        let mut plan = Plan::default();
        // Every alias is known before the first object, so that their order does not matter.
        let aliases = self
            .add
            .iter()
            .map(|o| o.alias.as_deref())
            .chain(self.place.iter().map(|o| o.alias.as_deref()));
        let mut new = vec![];
        for name in aliases {
            let id = EntityUid::generate();
            new.push(id);
            if let Some(name) = name
                && draft.aliases.insert(name, id).is_some()
            {
                return Err(wrong(format!("The alias {name} is used twice.")));
            }
        }
        let mut order = vec![];
        let (added, placed) = new.split_at(self.add.len());
        for (&id, wish) in added.iter().zip(&self.add) {
            let data = draft.object(wish)?;
            plan.note(id, &data, wish.alias.clone());
            order.push(id);
            draft.objects.insert(id, data);
        }
        for (&id, wish) in placed.iter().zip(&self.place) {
            let data = draft.model(wish)?;
            plan.note(id, &data, wish.alias.clone());
            order.push(id);
            draft.objects.insert(id, data);
        }
        for wish in &self.change {
            plan.lines.push(draft.change(wish)?);
        }
        for &id in &self.remove {
            plan.lines.push(draft.remove(id)?);
        }
        plan.ops = draft.operations(&order);
        if let Some(sun) = &self.sun {
            let lighting = sun.over(project.lighting());
            if lighting != project.lighting() {
                plan.lines.push(format!(
                    "Sun: {:.0}° around, {:.0}° high, {:.0} lux",
                    lighting.azimuth_degrees, lighting.elevation_degrees, lighting.illuminance_lux
                ));
                plan.ops.push(SceneOp::SetLighting { lighting });
            }
        }
        if plan.ops.is_empty() {
            return Err(wrong("These values are already in the scene."));
        }
        // The same rules as for every other edit.
        project
            .clone()
            .edit(&plan.ops)
            .map_err(|error| wrong(error.to_string()))?;
        Ok(plan)
    }
}

impl Plan {
    fn note(&mut self, id: EntityUid, data: &SceneEntity, alias: Option<String>) {
        let [x, y, z] = data.transform.translation;
        self.lines
            .push(format!("Add {} at {x:.2}, {y:.2}, {z:.2} m", data.name));
        self.created.push(Created {
            id,
            name: data.name.clone(),
            alias,
        });
    }
}

impl Draft<'_> {
    fn get(&self, id: EntityUid) -> Option<&SceneEntity> {
        if self.removed.contains(&id) {
            return None;
        }
        self.objects
            .get(&id)
            .or_else(|| self.project.entities().get(&id))
    }

    fn resolve(&self, target: &Target) -> Result<EntityUid, Refusal> {
        match target {
            Target::Alias(alias) => {
                self.aliases.get(alias.as_str()).copied().ok_or_else(|| {
                    wrong(format!("No new object of this call has the alias {alias}."))
                })
            }
            Target::Object(id) => Ok(*id),
        }
    }

    fn existing(&self, id: EntityUid) -> Result<&SceneEntity, Refusal> {
        self.get(id).ok_or_else(|| {
            wrong(format!(
                "There is no object {id} in the open scene. Read the scene again."
            ))
        })
    }

    /// Catalog entry behind an identity, and whether it is new in the project.
    fn resource(&mut self, id: EntityUid) -> Option<Resource> {
        if let Some(known) = self.project.resources().get(&id) {
            return Some(known.clone());
        }
        let staged = self.files.staged.get(&id)?.clone();
        self.joined.insert(id);
        Some(staged)
    }

    fn attached(&mut self, id: EntityUid, kind: Kind, wanted: &str) -> Result<Resource, Refusal> {
        self.resource(id)
            .filter(|resource| resource.kind == kind)
            .ok_or_else(|| {
                wrong(format!(
                    "{id} is not a {wanted} of this project. Use a file from read_scene or import_file."
                ))
            })
    }

    fn dress(&mut self, data: &mut SceneEntity, look: &Look) -> Result<(), Refusal> {
        if let Some(parent) = &look.parent {
            let parent = self.resolve(parent)?;
            data.components.parent = Some(parent);
        }
        if let Some(role) = look.role {
            data.gameplay = Some(match role {
                Role::Player => Gameplay::Player,
                Role::Finish => Gameplay::Finish,
                Role::Collectible => Gameplay::Collectible {
                    points: match data.gameplay {
                        Some(Gameplay::Collectible { points }) => points.or(Some(1)),
                        _ => Some(1),
                    },
                },
            });
        }
        if let Some(points) = look.points {
            let Some(Gameplay::Collectible { points: old }) = &mut data.gameplay else {
                return Err(wrong(format!(
                    "Only a collectible has points. Give “{}” the role collectible.",
                    data.name
                )));
            };
            *old = Some(points);
        }
        if let Some(solid) = look.solid
            && (solid != data.components.collider || solid != self.project.is_solid(data))
        {
            data.components.collider = solid;
            // Older Pine Ridge scenes treat every object without this mark as solid.
            data.components.walkable = !solid;
        }
        if let Some(hidden) = look.hidden {
            data.components.hidden = hidden;
        }
        if let Some(texture) = look.texture {
            let file = self.attached(texture, Kind::Texture, "texture")?;
            data.components.texture = Some(texture);
            if !file.preserve_tint {
                data.color = [1.; 3];
            }
        }
        if let Some(sound) = look.sound {
            self.attached(sound, Kind::Audio, "sound")?;
            data.components.sound = Some(sound);
        }
        if let Some(color) = look.color
            && String::from(color) != String::from(Color(data.color))
        {
            data.color = color.0;
        }
        Ok(())
    }

    fn object(&mut self, wish: &NewObject) -> Result<SceneEntity, Refusal> {
        let mut components = Components::default();
        let mut shape = Shape::Cube;
        let mut color = [0.64, 0.74, 0.84];
        match wish.kind {
            Form::Cube => {}
            Form::Sphere => shape = Shape::Sphere,
            Form::Cylinder => shape = Shape::Cylinder,
            Form::Cone => shape = Shape::Cone,
            Form::Plane => shape = Shape::Plane,
            Form::Group => components.empty = true,
            Form::Camera => components.camera = true,
            Form::Light => {
                components.light = true;
                shape = Shape::Sphere;
                color = [1., 0.85, 0.25];
            }
            Form::Text => components.hud = true,
            Form::Model => return Err(wrong("Use “place” for a model file.")),
        }
        let mut data = SceneEntity {
            components,
            gameplay: None,
            name: wish.name.trim().to_owned(),
            shape,
            transform: Transform {
                translation: wish.position,
                rotation: stored(from_degrees(wish.rotation.unwrap_or_default())),
                scale: wish.size.unwrap_or([1.; 3]),
            },
            color,
        };
        self.dress(&mut data, &wish.look)?;
        Ok(data)
    }

    fn model(&mut self, wish: &NewModel) -> Result<SceneEntity, Refusal> {
        let resource = self.resource(wish.file);
        let known = resource.as_ref().filter(|r| r.kind == Kind::Model);
        // A generated model is its own source, as long as an object of the project uses it.
        let generated = || {
            resource.is_none()
                && self
                    .project
                    .all_objects()
                    .any(|d| d.shape == Shape::Mesh(wish.file))
        };
        let source = match known {
            Some(known) => known.source,
            None if generated() => wish.file,
            None => {
                return Err(wrong(format!(
                    "{} is not a model of this project. Use a file from read_scene or import_file.",
                    wish.file
                )));
            }
        };
        let own = (self.files.size)(source).ok_or_else(|| {
            wrong("The file of this model is missing or damaged. Ask the user to import it again.")
        })?;
        let mut size = Vec3::from(own) * known.map_or(1., |r| r.scale);
        let z_up = known.is_some_and(|r| r.z_up);
        if let Some(height) = wish.height {
            size *= height / if z_up { size.z } else { size.y }.max(f32::MIN_POSITIVE);
        }
        let size = size.clamp(Vec3::splat(0.001), Vec3::splat(1000.));
        let mut turn = from_degrees(wish.rotation.unwrap_or_default());
        if z_up {
            turn *= Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        }
        let turn = turn.normalize();
        // Half of the height that the turned model needs above the ground.
        let reach = (Mat3::from_quat(turn).abs() * size * 0.5).y;
        let name = match (&wish.name, known) {
            (Some(name), _) => name.trim().to_owned(),
            (None, Some(known)) => stem(&known.name),
            (None, None) => "Model".to_owned(),
        };
        let mut data = SceneEntity {
            components: Components::default(),
            gameplay: None,
            name,
            shape: Shape::Mesh(wish.file),
            transform: Transform {
                translation: (Vec3::from(wish.ground) + Vec3::Y * reach).to_array(),
                rotation: stored(turn),
                scale: size.to_array(),
            },
            color: [1.; 3],
        };
        self.dress(&mut data, &wish.look)?;
        Ok(data)
    }

    /// The object and everything below it.
    fn family(&self, id: EntityUid) -> Vec<EntityUid> {
        let mut children = BTreeMap::<_, BTreeSet<EntityUid>>::new();
        for &key in self.project.entities().keys().chain(self.objects.keys()) {
            if let Some(parent) = self.get(key).and_then(|data| data.components.parent) {
                children.entry(parent).or_default().insert(key);
            }
        }
        let mut found = vec![id];
        let mut from = 0;
        while let Some(parent) = found.get(from) {
            // Taking the children out also ends a loop that the project would refuse later.
            found.extend(children.remove(parent).into_iter().flatten());
            from += 1;
        }
        found
    }

    fn unlocked(&self, id: EntityUid) -> Result<&SceneEntity, Refusal> {
        let data = self.existing(id)?;
        if data.components.locked {
            return Err(wrong(format!(
                "The user locked “{}”. Only the user can unlock it in the editor.",
                data.name
            )));
        }
        Ok(data)
    }

    fn change(&mut self, wish: &ObjectChange) -> Result<String, Refusal> {
        let id = self.resolve(&wish.object)?;
        let old = self.unlocked(id)?.clone();
        let mut data = old.clone();
        for part in &wish.clear {
            match part {
                Part::Parent => data.components.parent = None,
                Part::Role => data.gameplay = None,
                Part::Texture => data.components.texture = None,
                Part::Sound => data.components.sound = None,
            }
        }
        self.dress(&mut data, &wish.look)?;
        if let Some(name) = &wish.name {
            data.name = name.trim().to_owned();
        }
        let pose = &mut data.transform;
        // An agent that writes back what it has read must not move the object a little.
        if let Some(position) = wish.position
            && !reads_as(pose.translation, position)
        {
            pose.translation = position;
        }
        if let Some(degrees) = wish.rotation
            && !reads_as(to_degrees(pose.rotation), degrees)
        {
            pose.rotation = stored(from_degrees(degrees));
        }
        if let Some(size) = wish.size
            && !reads_as(pose.scale, size)
        {
            pose.scale = size;
        }
        let pose = *pose;
        let mut followers = 0;
        if pose != old.transform {
            for (key, pose) in self.carried(id, &old.transform, &pose)? {
                let mut follower = self.unlocked(key)?.clone();
                follower.transform = pose;
                self.objects.insert(key, follower);
                followers += 1;
            }
        }
        let line = described(&old, &data, followers);
        self.objects.insert(id, data);
        Ok(line)
    }

    /// Everything below a moved object keeps its place relative to it, as in the editor.
    fn carried(
        &self,
        id: EntityUid,
        from: &Transform,
        to: &Transform,
    ) -> Result<Vec<(EntityUid, Transform)>, Refusal> {
        let turn = Quat::from_array(to.rotation) * Quat::from_array(from.rotation).inverse();
        let ratio = Vec3::from(to.scale) / Vec3::from(from.scale);
        let start = Vec3::from(from.translation);
        let end = Vec3::from(to.translation);
        let mut poses = vec![];
        for key in self.family(id).into_iter().skip(1) {
            let mut t = self.existing(key)?.transform;
            t.translation = (end + turn * ((Vec3::from(t.translation) - start) * ratio)).to_array();
            t.rotation = stored(turn * Quat::from_array(t.rotation));
            t.scale = (Vec3::from(t.scale) * ratio).to_array();
            poses.push((key, t));
        }
        Ok(poses)
    }

    fn remove(&mut self, id: EntityUid) -> Result<String, Refusal> {
        let name = self.unlocked(id)?.name.clone();
        let family = self.family(id);
        for &key in &family {
            self.unlocked(key)?;
        }
        let below = family.len() - 1;
        self.removed.extend(family);
        Ok(match below {
            0 => format!("Remove {name}"),
            n => format!("Remove {name} and {n} below it"),
        })
    }

    /// The most specific operation for each object, so that the review names what changes.
    fn operations(&self, created: &[EntityUid]) -> Vec<SceneOp> {
        let mut ops = vec![];
        for &id in &self.joined {
            if let Some(resource) = self.files.staged.get(&id) {
                ops.push(SceneOp::Resource {
                    id,
                    value: Some(resource.clone()),
                });
            }
        }
        for &entity in created {
            if let Some(data) = self.get(entity) {
                ops.push(SceneOp::SpawnEntity {
                    entity,
                    data: data.clone(),
                });
            }
        }
        for (&entity, data) in &self.objects {
            let Some(old) = self.project.entities().get(&entity) else {
                continue;
            };
            if self.removed.contains(&entity) || data == old {
                continue;
            }
            let mut moved = old.clone();
            moved.transform = data.transform;
            let mut painted = old.clone();
            painted.color = data.color;
            ops.push(if *data == moved {
                SceneOp::UpdateTransform {
                    entity,
                    transform: data.transform,
                }
            } else if *data == painted {
                SceneOp::SetMaterial {
                    entity,
                    color: data.color,
                }
            } else {
                SceneOp::Replace {
                    entity,
                    data: data.clone(),
                }
            });
        }
        // An object that was only created inside this call never reached the scene.
        for &entity in &self.removed {
            if self.project.entities().contains_key(&entity) {
                ops.push(SceneOp::DeleteEntity { entity });
            }
        }
        ops
    }
}

/// The answer of `read_scene` shows these stored values as `text`.
fn reads_as(stored: [f32; 3], text: [f32; 3]) -> bool {
    stored.map(round) == text.map(round)
}

fn described(old: &SceneEntity, new: &SceneEntity, followers: usize) -> String {
    let mut parts = vec![];
    let (from, to) = (&old.transform, &new.transform);
    if old.name != new.name {
        parts.push(format!("name “{}”", new.name));
    }
    let vector = |[x, y, z]: [f32; 3]| format!("{x:.2}, {y:.2}, {z:.2}");
    if from.translation != to.translation {
        parts.push(format!("position {} m", vector(to.translation)));
    }
    if from.rotation != to.rotation {
        parts.push(format!("rotation {}°", vector(to_degrees(to.rotation))));
    }
    if from.scale != to.scale {
        parts.push(format!("size {} m", vector(to.scale)));
    }
    if old.color != new.color {
        parts.push(format!("color {}", String::from(Color(new.color))));
    }
    if old.gameplay != new.gameplay {
        parts.push(match new.gameplay {
            None => "no role".into(),
            Some(Gameplay::Player) => "role player".into(),
            Some(Gameplay::Finish) => "role finish".into(),
            Some(Gameplay::Collectible { points }) => {
                format!("role collectible, {} points", points.unwrap_or_default())
            }
        });
    }
    let (before, after) = (&old.components, &new.components);
    for (changed, text) in [
        (before.parent != after.parent, "parent"),
        (before.hidden != after.hidden, "visibility"),
        (
            (before.collider, before.walkable) != (after.collider, after.walkable),
            "collision",
        ),
        (before.texture != after.texture, "texture"),
        (before.sound != after.sound, "sound"),
    ] {
        if changed {
            parts.push(text.into());
        }
    }
    if parts.is_empty() {
        return format!("{}: unchanged", old.name);
    }
    if followers > 0 {
        parts.push(format!("moves {followers} below it"));
    }
    format!("{}: {}", old.name, parts.join(", "))
}

impl Sun {
    fn over(&self, mut light: Lighting) -> Lighting {
        if let Some(azimuth) = self.azimuth {
            light.azimuth_degrees = if azimuth >= 360. { 0. } else { azimuth };
        }
        if let Some(elevation) = self.elevation {
            light.elevation_degrees = elevation;
        }
        if let Some(lux) = self.lux {
            light.illuminance_lux = lux;
        }
        if let Some(color) = self.color {
            light.color = linear(color);
        }
        light
    }
}

/// "Rocks/Crystal.gltf" becomes an object called "Crystal".
fn stem(resource: &str) -> String {
    let leaf = resource.rsplit('/').next().unwrap_or(resource);
    let name = match leaf.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim(),
        _ => leaf,
    };
    name.chars().take(64).collect()
}

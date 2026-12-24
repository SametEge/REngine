//! Portable authoring data. GPU objects, ECS keys and local accounts stay outside this crate.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::{Uuid, Variant, Version};

/// Draft protocol negotiated before decoding a project or a batch.
pub const PROTOCOL_VERSION: u16 = 1;

/// Stable, project-scoped identity, independent of ECS allocation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct EntityUid(Uuid);

impl EntityUid {
    /// Allocate a new identity once when authoring a spawn operation.
    pub fn generate() -> Self {
        Self(Uuid::new_v4())
    }
}

/// Canonical text, as stored in documents and file names.
impl std::fmt::Display for EntityUid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl TryFrom<String> for EntityUid {
    type Error = SceneError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let id = Uuid::try_parse(&value).map_err(|_| SceneError::InvalidId)?;
        if id.get_version() != Some(Version::Random)
            || id.get_variant() != Variant::RFC4122
            || id.to_string() != value
        {
            return Err(SceneError::InvalidId);
        }
        Ok(Self(id))
    }
}

/// Absolute, right-handed transform with Y up and a unit XYZW quaternion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// World position in meters.
    pub translation: [f32; 3],
    /// Rotation in XYZW order.
    pub rotation: [f32; 4],
    /// Positive scale along each local axis.
    pub scale: [f32; 3],
}

impl Transform {
    /// Check bounds before accepting a transform into the project.
    pub fn validate(&self) -> Result<(), SceneError> {
        let norm_squared: f64 = self.rotation.iter().map(|&v| f64::from(v).powi(2)).sum();
        if self
            .translation
            .iter()
            .all(|v| (-100_000.0..=100_000.0).contains(v))
            && self.scale.iter().all(|v| (0.001..=1000.0).contains(v))
            && self.rotation.iter().all(|v| (-1.0..=1.0).contains(v))
            && (norm_squared - 1.0).abs() <= 1e-5
        {
            Ok(())
        } else {
            Err(SceneError::InvalidTransform)
        }
    }
}

/// A built-in mesh or a stable reference to an imported project asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Unit cube.
    Cube,
    /// Unit sphere.
    Sphere,
    /// Upright cylinder.
    Cylinder,
    /// Upright cone with a circular base.
    Cone,
    /// Horizontal plane.
    Plane,
    /// Geometry in the local asset manifest, independent of its GPU handle.
    Mesh(EntityUid),
}

/// Directional light in world coordinates. The color is linear RGB.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lighting {
    /// Bearing from -Z towards +X.
    pub azimuth_degrees: f32,
    /// Angle above the horizon.
    pub elevation_degrees: f32,
    /// Incident illuminance in lux.
    pub illuminance_lux: f32,
    /// Linear RGB multiplier.
    pub color: [f32; 3],
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            azimuth_degrees: 235.25682,
            elevation_degrees: 52.96473,
            illuminance_lux: 50_000.,
            color: [1.; 3],
        }
    }
}

impl Lighting {
    /// Check the complete sun descriptor, including finite color components.
    pub fn validate(&self) -> Result<(), SceneError> {
        if (0.0..360.).contains(&self.azimuth_degrees)
            && (-90.0..=90.).contains(&self.elevation_degrees)
            && (0.0..=150_000.).contains(&self.illuminance_lux)
            && validate_color(self.color).is_ok()
        {
            Ok(())
        } else {
            Err(SceneError::InvalidLighting)
        }
    }
}

/// Fixed, data-only game behaviors. A collectible without points has no contact rule yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum Gameplay {
    /// Keyboard-controlled pawn followed by the camera.
    Player,
    /// First player contact removes the object and awards the given number of points.
    Collectible {
        /// None disables the event. Zero is invalid.
        points: Option<u8>,
    },
    /// Contact after collecting every active pickup finishes the round.
    Finish,
}

/// Portable fields for a primitive in the initial scene model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneEntity {
    /// Optional authoring and play components.
    #[serde(default, skip_serializing_if = "Components::empty")]
    pub components: Components,
    /// Optional first-game role, absent from older scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gameplay: Option<Gameplay>,
    /// User-facing label.
    pub name: String,
    /// Source geometry.
    pub shape: Shape,
    /// World transform.
    pub transform: Transform,
    /// Display-referred sRGB color, with channels in the range zero to one.
    #[serde(default = "default_color")]
    pub color: [f32; 3],
}

/// Local file type. No executable resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// glTF triangle model.
    Model,
    /// Base color image.
    Texture,
    /// PCM WAV.
    Audio,
}
/// Immutable source version with user-facing catalog settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    /// Source file identity.
    pub source: EntityUid,
    /// Original bytes checksum.
    pub digest: [u8; 32],
    /// Logical path independent of storage.
    pub name: String,
    /// Content type.
    pub kind: Kind,
    /// Scale applied to new instances.
    pub scale: f32,
    /// Rotate Z-up to Y-up.
    pub z_up: bool,
    /// Keep the object's tint when applying this texture.
    #[serde(default)]
    pub preserve_tint: bool,
    /// Repeat this sound during Play.
    #[serde(default)]
    pub looped: bool,
    /// Clip volume relative to full scale.
    #[serde(default)]
    pub gain_db: i8,
}
impl Resource {
    fn validate(&self) -> Result<(), SceneError> {
        if !(-60..=0).contains(&self.gain_db)
            || !(0.001..=1000.).contains(&self.scale)
            || self.name.trim().is_empty()
            || self.name.len() > 192
            || self.name.chars().any(char::is_control)
            || self.name.split('/').any(|s| matches!(s, "" | "." | ".."))
        {
            return Err(SceneError::InvalidName);
        }
        Ok(())
    }
}
/// Optional data stored on an object. Transforms are in world space.
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Components {
    /// Stable scene parent.
    pub parent: Option<EntityUid>,
    /// Hide from rendering and picking.
    pub hidden: bool,
    /// Protect against direct edits.
    pub locked: bool,
    /// Invisible grouping node.
    pub empty: bool,
    /// Start the test camera here.
    pub camera: bool,
    /// Directional light marker.
    pub light: bool,
    /// Solid test obstacle.
    pub collider: bool,
    /// Suppress the implicit obstacle of an older Pine Ridge scene.
    pub walkable: bool,
    /// Show this label at play time.
    pub hud: bool,
    /// Override base color texture.
    pub texture: Option<EntityUid>,
    /// Local clip to start on Play.
    pub sound: Option<EntityUid>,
}
impl Components {
    /// A place in the scene without a shape of its own: a group, camera, light or HUD text.
    pub fn marker(&self) -> bool {
        self.empty || self.camera || self.light || self.hud
    }
    fn empty(&self) -> bool {
        *self == Self::default()
    }
}
fn default_color() -> [f32; 3] {
    [0.64, 0.74, 0.84]
}

/// Initial replayable operation set. Each operation carries absolute values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SceneOp {
    /// Transition between named scenes or configure play controls.
    Scene {
        /// Single, reversible document operation.
        command: SceneCommand,
    },
    /// Publish a version or reverse an import.
    Resource {
        /// Stable library key.
        id: EntityUid,
        /// None removes the entry.
        value: Option<Resource>,
    },
    /// Replace a validated object's authoring fields.
    Replace {
        /// Stable identity.
        entity: EntityUid,
        /// New state.
        data: SceneEntity,
    },
    /// Create a primitive with an author-assigned identity.
    SpawnEntity {
        /// New project identity.
        entity: EntityUid,
        /// Initial state.
        data: SceneEntity,
    },
    /// Replace an existing primitive's transform.
    UpdateTransform {
        /// Target identity.
        entity: EntityUid,
        /// Complete replacement.
        transform: Transform,
    },
    /// Set the display color of a primitive.
    SetMaterial {
        /// Target identity.
        entity: EntityUid,
        /// Display-referred sRGB components.
        color: [f32; 3],
    },
    /// Replace the project's directional light.
    SetLighting {
        /// Complete lighting descriptor.
        lighting: Lighting,
    },
    /// Attach, edit or disable the collectible contact rule.
    SetPickup {
        /// Existing collectible.
        entity: EntityUid,
        /// Awarded points on contact, or None to disable.
        points: Option<u8>,
    },
    /// Remove an existing primitive.
    DeleteEntity {
        /// Target identity.
        entity: EntityUid,
    },
}

/// One ordered edit. Room identity and authorship come from the authenticated session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpBatch {
    /// Client retry token, scoped to a project and actor by the room.
    pub batch_id: Uuid,
    /// Revision observed when editing began.
    pub base_revision: u64,
    /// Operations applied together, in order.
    pub ops: Vec<SceneOp>,
}

/// A read-only view of committed scene data, updated through atomic batches.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct ProjectSnapshot {
    revision: u64,
    lighting: Lighting,
    entities: BTreeMap<EntityUid, SceneEntity>,
    #[serde(default)]
    resources: BTreeMap<EntityUid, Resource>,
    #[serde(default)]
    scenes: scenes::Scenes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotData {
    revision: u64,
    #[serde(default)]
    lighting: Lighting,
    entities: BTreeMap<EntityUid, SceneEntity>,
    #[serde(default)]
    resources: BTreeMap<EntityUid, Resource>,
    #[serde(default)]
    scenes: scenes::Scenes,
}

impl<'de> Deserialize<'de> for ProjectSnapshot {
    fn deserialize<D: serde::Deserializer<'de>>(reader: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let data = SnapshotData::deserialize(reader)?;
        data.scenes.validate().map_err(D::Error::custom)?;
        data.lighting.validate().map_err(D::Error::custom)?;
        if data.revision == u64::MAX {
            return Err(D::Error::custom(SceneError::RevisionExhausted));
        }
        for entity in data.entities.values() {
            entity.validate().map_err(D::Error::custom)?;
        }
        for item in data.entities.values().chain(data.scenes.inactive_objects()) {
            item.validate_resources(&data.resources)
                .map_err(D::Error::custom)?;
        }
        if data.resources.len() > 32 {
            return Err(D::Error::custom(SceneError::InvalidBatch));
        }
        for r in data.resources.values() {
            r.validate().map_err(D::Error::custom)?;
        }
        validate_tree(data.entities.keys().copied(), |id| data.entities.get(&id))
            .map_err(D::Error::custom)?;
        Ok(Self {
            revision: data.revision,
            lighting: data.lighting,
            entities: data.entities,
            resources: data.resources,
            scenes: data.scenes,
        })
    }
}
fn validate_tree<'a>(
    ids: impl Iterator<Item = EntityUid>,
    get: impl Fn(EntityUid) -> Option<&'a SceneEntity>,
) -> Result<(), SceneError> {
    for id in ids {
        let mut parent = get(id).and_then(|d| d.components.parent);
        let mut depth = 0;
        while let Some(key) = parent {
            depth += 1;
            if key == id || depth > 24 {
                return Err(SceneError::InvalidParent);
            }
            parent = get(key).ok_or(SceneError::InvalidParent)?.components.parent;
        }
    }
    Ok(())
}
impl SceneEntity {
    fn validate_resources(
        &self,
        resources: &BTreeMap<EntityUid, Resource>,
    ) -> Result<(), SceneError> {
        for (reference, kind) in [
            (self.components.texture, Kind::Texture),
            (self.components.sound, Kind::Audio),
        ] {
            if let Some(id) = reference
                && !resources.get(&id).is_some_and(|r| r.kind == kind)
            {
                return Err(SceneError::MissingResource);
            }
        }
        if let Shape::Mesh(id) = self.shape
            && resources.get(&id).is_some_and(|r| r.kind != Kind::Model)
        {
            return Err(SceneError::MissingResource);
        }
        Ok(())
    }
    fn validate(&self) -> Result<(), SceneError> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.name.chars().any(char::is_control)
        {
            return Err(SceneError::InvalidName);
        }
        if matches!(
            self.gameplay,
            Some(Gameplay::Collectible { points: Some(0) })
        ) {
            return Err(SceneError::InvalidRule);
        }
        self.transform.validate()?;
        validate_color(self.color)
    }
}

impl ProjectSnapshot {
    /// Prior Pine Ridge projects supplied gameplay obstacles before the checkbox existed.
    pub fn is_solid(&self, entity: &SceneEntity) -> bool {
        entity.components.collider
            || (!entity.components.walkable
                && self
                    .entities
                    .values()
                    .any(|d| d.name == "Landscape / Meadow" && d.shape == Shape::Cylinder))
    }
    /// Project resource catalog.
    pub fn resources(&self) -> &BTreeMap<EntityUid, Resource> {
        &self.resources
    }
    /// Current sun settings.
    pub fn lighting(&self) -> Lighting {
        self.lighting
    }

    /// Current committed revision. An empty project starts at zero.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether both hold the same document, no matter how many edits led to it.
    pub fn same_content(&self, other: &Self) -> bool {
        self.lighting == other.lighting
            && self.entities == other.entities
            && self.resources == other.resources
            && self.scenes == other.scenes
    }

    /// Primitives ordered by stable identity.
    pub fn entities(&self) -> &BTreeMap<EntityUid, SceneEntity> {
        &self.entities
    }

    /// Replay a batch locally. Authentication, byte limits and retries belong to the room.
    pub fn apply(&mut self, batch: &OpBatch) -> Result<(), SceneError> {
        self.apply_recorded(batch).map(drop)
    }

    /// Commit once and return an ordered inverse for the touched fields.
    /// A net no-op can produce an empty history entry.
    pub fn apply_recorded(&mut self, batch: &OpBatch) -> Result<Vec<SceneOp>, SceneError> {
        if self.revision != batch.base_revision {
            return Err(SceneError::Conflict);
        }
        if !(1..=64).contains(&batch.ops.len()) || batch.batch_id.is_nil() {
            return Err(SceneError::InvalidBatch);
        }
        self.edit(&batch.ops)
    }

    /// Commit one local edit of any size, such as moving a large group. The 64 operation
    /// limit only applies to batches from tools and other editors. Atomic like a batch.
    pub fn edit(&mut self, ops: &[SceneOp]) -> Result<Vec<SceneOp>, SceneError> {
        if ops.is_empty() {
            return Err(SceneError::InvalidBatch);
        }
        let next = self
            .revision
            .checked_add(1)
            .ok_or(SceneError::RevisionExhausted)?;
        if let [SceneOp::Scene { command }] = ops {
            let inverse = self.transition(command)?;
            self.revision = next;
            return Ok(vec![SceneOp::Scene { command: inverse }]);
        }
        // Only touched entries are copied. A staged deletion must hide the original.
        let mut staged = BTreeMap::new();
        let mut resources = self.resources.clone();
        let mut lighting = self.lighting;
        for op in ops {
            match op {
                SceneOp::Scene { .. } => return Err(SceneError::InvalidBatch),
                SceneOp::Resource { id, value } => {
                    if let Some(v) = value {
                        v.validate()?;
                        if resources.iter().any(|(key, old)| {
                            key != id && old.name.to_lowercase() == v.name.to_lowercase()
                        }) {
                            return Err(SceneError::InvalidName);
                        }
                        resources.insert(*id, v.clone());
                    } else {
                        resources.remove(id);
                    }
                    if resources.len() > 32 {
                        return Err(SceneError::InvalidBatch);
                    }
                }
                SceneOp::SetLighting {
                    lighting: replacement,
                } => {
                    replacement.validate()?;
                    lighting = *replacement;
                }
                SceneOp::Replace { entity, data } => {
                    data.validate()?;
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned());
                    *current.as_mut().ok_or(SceneError::MissingEntity)? = data.clone();
                }
                SceneOp::SpawnEntity { entity, data } => {
                    if staged.contains_key(entity) || self.entities.contains_key(entity) {
                        return Err(SceneError::DuplicateEntity);
                    }
                    data.validate()?;
                    staged.insert(*entity, Some(data.clone()));
                }
                SceneOp::UpdateTransform { entity, transform } => {
                    transform.validate()?;
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned());
                    current.as_mut().ok_or(SceneError::MissingEntity)?.transform = *transform;
                }
                SceneOp::SetMaterial { entity, color } => {
                    validate_color(*color)?;
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned());
                    current.as_mut().ok_or(SceneError::MissingEntity)?.color = *color;
                }
                SceneOp::SetPickup { entity, points } => {
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned())
                        .as_mut()
                        .ok_or(SceneError::MissingEntity)?;
                    if !matches!(current.gameplay, Some(Gameplay::Collectible { .. }))
                        || *points == Some(0)
                    {
                        return Err(SceneError::InvalidRule);
                    }
                    current.gameplay = Some(Gameplay::Collectible { points: *points });
                }
                SceneOp::DeleteEntity { entity } => {
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned());
                    current.take().ok_or(SceneError::MissingEntity)?;
                }
            }
        }

        if ops.iter().any(|o| {
            matches!(o, SceneOp::Replace { .. } | SceneOp::DeleteEntity { .. })
                || matches!(o, SceneOp::SpawnEntity{data,..} if data.components.parent.is_some())
        }) {
            validate_tree(self.entities.keys().chain(staged.keys()).copied(), |id| {
                staged
                    .get(&id)
                    .map_or_else(|| self.entities.get(&id), Option::as_ref)
            })?;
        }
        for d in staged.values().flatten() {
            d.validate_resources(&resources)?;
        }
        if resources != self.resources {
            let retained = self
                .entities
                .iter()
                .filter_map(|(key, d)| (!staged.contains_key(key)).then_some(d))
                .chain(self.scenes.inactive_objects());
            for d in retained {
                d.validate_resources(&resources)?;
                if let Shape::Mesh(id) = d.shape
                    && self.resources.contains_key(&id)
                    && !resources.contains_key(&id)
                {
                    return Err(SceneError::MissingResource);
                }
            }
        }
        let mut inverse = Vec::new();
        for id in resources
            .keys()
            .chain(self.resources.keys())
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
        {
            if resources.get(&id) != self.resources.get(&id) {
                inverse.push(SceneOp::Resource {
                    id,
                    value: self.resources.get(&id).cloned(),
                });
            }
        }
        self.resources = resources;
        if lighting != self.lighting {
            inverse.push(SceneOp::SetLighting {
                lighting: self.lighting,
            });
            self.lighting = lighting;
        }
        for (id, change) in staged {
            if let Some(data) = change {
                if let Some(prior) = self.entities.get(&id) {
                    if prior != &data {
                        inverse.push(SceneOp::Replace {
                            entity: id,
                            data: prior.clone(),
                        });
                    }
                } else {
                    inverse.push(SceneOp::DeleteEntity { entity: id });
                }
                self.entities.insert(id, data);
            } else if let Some(data) = self.entities.remove(&id) {
                inverse.push(SceneOp::SpawnEntity { entity: id, data });
            }
        }
        self.revision = next;
        Ok(inverse)
    }
}

fn validate_color(color: [f32; 3]) -> Result<(), SceneError> {
    if color.iter().all(|channel| (0.0..=1.0).contains(channel)) {
        Ok(())
    } else {
        Err(SceneError::InvalidColor)
    }
}

/// Errors that leave the committed project unchanged.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SceneError {
    /// A catalog reference must exist and match the required kind.
    #[error("Restore the linked asset in Project Files.")]
    MissingResource,
    /// Only the unlock command may edit a protected object.
    #[error("Unlock the object before editing it.")]
    Locked,
    /// Invalid hierarchy.
    #[error("The parent is missing, would create a loop or is more than 24 levels deep.")]
    InvalidParent,
    /// Rules only apply to collectibles with positive rewards.
    #[error("This rule needs a collectible and a positive score.")]
    InvalidRule,
    /// Sun settings violate the scene tool bounds.
    #[error("The sun direction, intensity or color is out of range.")]
    InvalidLighting,
    /// Incorrect UUID version, variant or representation.
    #[error("The object ID is not valid.")]
    InvalidId,
    /// The author edited an older or unknown revision.
    #[error("The scene changed in the meantime. Try again.")]
    Conflict,
    /// Invalid retry token or operation count.
    #[error("Change between 1 and 64 objects at a time.")]
    InvalidBatch,
    /// Revision numbers never wrap.
    #[error("This project cannot store more revisions.")]
    RevisionExhausted,
    /// An entity was created twice.
    #[error("This object is already in the scene.")]
    DuplicateEntity,
    /// No live target exists at this step.
    #[error("This object is no longer in the scene.")]
    MissingEntity,
    /// The label is empty, too long or contains control characters.
    #[error("Use a unique name of up to 64 characters.")]
    InvalidName,
    /// A component is outside the allowed domain or the rotation is not normalized.
    #[error("Position, rotation or scale is out of range.")]
    InvalidTransform,
    /// Each channel must be finite and in the normalized range.
    #[error("The color is not valid.")]
    InvalidColor,
}

mod scenes;
mod text;
pub use scenes::SceneCommand;
pub use text::{unseen, visible};

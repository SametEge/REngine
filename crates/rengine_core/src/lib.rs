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

/// Portable fields for a primitive in the initial scene model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneEntity {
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

fn default_color() -> [f32; 3] {
    [0.64, 0.74, 0.84]
}

/// Initial replayable operation set. Each operation carries absolute values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SceneOp {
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
}

impl ProjectSnapshot {
    /// Current sun settings.
    pub fn lighting(&self) -> Lighting {
        self.lighting
    }

    /// Current committed revision. An empty project starts at zero.
    pub fn revision(&self) -> u64 {
        self.revision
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
        let next = self
            .revision
            .checked_add(1)
            .ok_or(SceneError::RevisionExhausted)?;
        // Only touched entries are copied. A staged deletion must hide the original.
        let mut staged = BTreeMap::new();
        let mut lighting = self.lighting;
        for op in &batch.ops {
            match op {
                SceneOp::SetLighting {
                    lighting: replacement,
                } => {
                    replacement.validate()?;
                    lighting = *replacement;
                }
                SceneOp::SpawnEntity { entity, data } => {
                    if staged.contains_key(entity) || self.entities.contains_key(entity) {
                        return Err(SceneError::DuplicateEntity);
                    }
                    if data.name.trim().is_empty()
                        || data.name.chars().count() > 64
                        || data.name.chars().any(char::is_control)
                    {
                        return Err(SceneError::InvalidName);
                    }
                    data.transform.validate()?;
                    validate_color(data.color)?;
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
                SceneOp::DeleteEntity { entity } => {
                    let current = staged
                        .entry(*entity)
                        .or_insert_with(|| self.entities.get(entity).cloned());
                    current.take().ok_or(SceneError::MissingEntity)?;
                }
            }
        }

        let mut inverse = Vec::new();
        if lighting != self.lighting {
            inverse.push(SceneOp::SetLighting {
                lighting: self.lighting,
            });
            self.lighting = lighting;
        }
        for (id, change) in staged {
            if let Some(data) = change {
                if let Some(prior) = self.entities.get(&id) {
                    if prior.transform != data.transform {
                        inverse.push(SceneOp::UpdateTransform {
                            entity: id,
                            transform: prior.transform,
                        });
                    }
                    if prior.color != data.color {
                        inverse.push(SceneOp::SetMaterial {
                            entity: id,
                            color: prior.color,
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
    /// Sun settings violate the scene tool bounds.
    #[error("invalid sun direction, intensity or color")]
    InvalidLighting,
    /// Incorrect UUID version, variant or representation.
    #[error("expected a lowercase hyphenated UUID v4")]
    InvalidId,
    /// The author edited an older or unknown revision.
    #[error("base revision does not match the project")]
    Conflict,
    /// Invalid retry token or operation count.
    #[error("a batch requires a non-nil ID and 1 to 64 operations")]
    InvalidBatch,
    /// Revision numbers never wrap.
    #[error("project revision space exhausted")]
    RevisionExhausted,
    /// An entity was created twice.
    #[error("entity identity is already in use")]
    DuplicateEntity,
    /// No live target exists at this step.
    #[error("target entity does not exist")]
    MissingEntity,
    /// The label is empty, too long or contains control characters.
    #[error("invalid entity name")]
    InvalidName,
    /// A component is outside the allowed domain or the rotation is not normalized.
    #[error("invalid transform")]
    InvalidTransform,
    /// Each channel must be finite and in the normalized range.
    #[error("invalid sRGB color")]
    InvalidColor,
}

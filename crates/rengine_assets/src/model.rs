//! CPU geometry shared by the local model processor and the renderer.

use std::{collections::BTreeMap, ops::Range};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use image::RgbaImage;
use thiserror::Error;

use crate::character::Rig;
use crate::glb::{Document, Kind, Primitive};

/// Maximum byte length of a self-contained model submitted for import.
pub const MAX_GLB_BYTES: usize = 64 << 20;

const MAX_VERTICES: usize = 1_500_000;
const MAX_INDICES: usize = 3_000_000;
const MAX_PARTS: usize = 1024;

/// Safe, content-independent failures for the editor and its tool workers.
#[derive(Debug, Error)]
pub enum ModelError {
    /// Malformed GLB, invalid indices, non-finite data or a cyclic scene graph.
    #[error("invalid GLB geometry or image")]
    Invalid,
    /// The character needs a supported humanoid skin and embedded textures.
    #[error("Expected a textured, upright humanoid with valid bind matrices and skin weights.")]
    Character,
    /// A feature unavailable in the static mesh path.
    #[error("expected static GLB triangles with embedded PNG or JPEG textures")]
    Unsupported,
    /// A resource limit would be exceeded.
    #[error("model exceeds the import budget")]
    Limit,
}

/// Packed vertex ready for zero-copy upload from the decoded CPU buffer.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct ModelVertex {
    /// Centered position in the unit box.
    pub position: [f32; 3],
    /// Unit local-space normal.
    pub normal: [f32; 3],
    /// UV coordinates for the base-color texture.
    pub uv: [f32; 2],
    /// Combined glTF material and vertex color in linear RGB.
    pub color: [f32; 3],
}

/// One contiguous triangle list sharing a base-color texture.
pub struct ModelPart {
    pub(crate) vertices: Range<usize>,
    /// Elements in the model's index buffer.
    pub indices: Range<u32>,
    /// Index into the model's texture array, or a white texel.
    pub texture: Option<usize>,
}

/// Immutable bind geometry with an optional playable biped skin.
pub struct Model {
    vertices: Vec<ModelVertex>,
    indices: Vec<u32>,
    parts: Vec<ModelPart>,
    textures: Vec<RgbaImage>,
    size: [f32; 3],
    pub(crate) rig: Option<Rig>,
}

impl Model {
    /// Decode the active GLB scene without reading files or contacting the network.
    /// The import has independent caps for bytes, expanded geometry and decoded textures.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, ModelError> {
        Self::decode(bytes, false)
    }

    /// Import a textured +Z facing, Y-up humanoid and bind in-place motion clips.
    pub fn character_from_glb(bytes: &[u8]) -> Result<Self, ModelError> {
        Self::decode(bytes, true)
    }

    /// True for an asset bound to the playable character controller.
    pub fn playable(&self) -> bool {
        self.rig.is_some()
    }

    fn decode(bytes: &[u8], playable: bool) -> Result<Self, ModelError> {
        let (doc, bin) = Document::parse(bytes)?;
        let mut model = Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            parts: Vec::new(),
            textures: Vec::new(),
            size: [0.; 3],
            rig: None,
        };
        let roots = &doc.scenes.get(doc.scene).ok_or(ModelError::Invalid)?.nodes;
        // A valid node forest queues each node at most once. Bound allocations
        // before copying any attacker-controlled list of roots or children.
        if roots.len() > doc.nodes.len() {
            return Err(ModelError::Invalid);
        }
        let mut stack: Vec<_> = roots.iter().map(|i| (*i, Mat4::IDENTITY)).collect();
        let mut visited = vec![false; doc.nodes.len()];
        while let Some((index, parent)) = stack.pop() {
            let seen = visited.get_mut(index).ok_or(ModelError::Invalid)?;
            if std::mem::replace(seen, true) {
                return Err(ModelError::Invalid);
            }
            let node = doc.nodes.get(index).ok_or(ModelError::Invalid)?;
            if node.skin.is_some() && (!playable || node.mesh.is_none()) {
                return Err(ModelError::Unsupported);
            }
            let world = parent * node.transform()?;
            if !world.is_finite() || !world.determinant().is_normal() {
                return Err(ModelError::Invalid);
            }
            if node.children.len() > doc.nodes.len() - stack.len() {
                return Err(ModelError::Invalid);
            }
            stack.extend(node.children.iter().map(|i| (*i, world)));
            if let Some(mesh) = node.mesh {
                for primitive in &doc.meshes.get(mesh).ok_or(ModelError::Invalid)?.primitives {
                    let start = model.vertices.len();
                    model.append(&doc, bin, primitive, world)?;
                    if playable {
                        let rig = model.rig.get_or_insert_with(Rig::default);
                        rig.bind(
                            &doc,
                            bin,
                            node.skin,
                            primitive,
                            world,
                            &model.vertices[start..],
                        )?;
                    }
                }
            }
        }
        if let Some(rig) = &mut model.rig {
            if !model.parts.iter().any(|p| p.texture.is_some()) {
                return Err(ModelError::Character);
            }
            rig.finish(&model.vertices, &visited)?;
        }
        model.normalize()?;
        if playable {
            let scale = 1.75 / model.size[1];
            model.size = model.size.map(|x| x * scale);
        }
        let mut decoded = BTreeMap::new();
        let mut pixels = 0;
        for part in &mut model.parts {
            if let Some(index) = &mut part.texture {
                let entry = decoded.entry(*index);
                if let std::collections::btree_map::Entry::Vacant(slot) = entry {
                    slot.insert(model.textures.len());
                    model.textures.push(doc.image(bin, *index, &mut pixels)?);
                }
                *index = *decoded.get(index).ok_or(ModelError::Invalid)?;
            }
        }
        Ok(model)
    }

    /// Original bounds in meters, with a minimum scale for flat surfaces.
    pub fn size(&self) -> [f32; 3] {
        self.size
    }

    /// Total triangle count after instancing all nodes in the active scene.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Vertices centered on the origin and scaled per axis to the unit box.
    pub fn vertices(&self) -> &[ModelVertex] {
        &self.vertices
    }

    /// Validated indices relative to the combined vertex buffer.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Material ranges to draw using the same vertex and index buffers.
    pub fn parts(&self) -> &[ModelPart] {
        &self.parts
    }

    /// Decoded sRGB color maps used by the active materials.
    pub fn textures(&self) -> &[RgbaImage] {
        &self.textures
    }

    fn append(
        &mut self,
        doc: &Document,
        bin: &[u8],
        p: &Primitive,
        world: Mat4,
    ) -> Result<(), ModelError> {
        use ModelError::{Invalid, Limit, Unsupported};

        if p.mode.unwrap_or(4) != 4 {
            return Err(Unsupported);
        }
        let a = &p.attributes;
        let positions = doc.stream(bin, a.position, Kind::Vector)?;
        let normals = a
            .normal
            .map(|i| doc.stream(bin, i, Kind::Vector))
            .transpose()?;
        let uvs = a.uv.map(|i| doc.stream(bin, i, Kind::Uv)).transpose()?;
        let colors = a
            .color
            .map(|i| doc.stream(bin, i, Kind::Color))
            .transpose()?;
        let indices = p
            .indices
            .map(|i| doc.stream(bin, i, Kind::Index))
            .transpose()?;
        let (factor, texture) = doc.material(p.material)?;
        let count = positions.count;
        let index_count = indices.as_ref().map_or(count, |s| s.count);
        if !index_count.is_multiple_of(3)
            || (texture.is_some() && uvs.is_none())
            || [&normals, &uvs, &colors]
                .into_iter()
                .flatten()
                .any(|s| s.count != count)
        {
            return Err(Invalid);
        }
        let start = self.vertices.len();
        let offset = self.indices.len();
        if start + count > MAX_VERTICES
            || offset + index_count > MAX_INDICES
            || self.parts.len() >= MAX_PARTS
        {
            return Err(Limit);
        }
        self.vertices.try_reserve(count).map_err(|_| Limit)?;
        self.indices.try_reserve(index_count).map_err(|_| Limit)?;
        let normal_transform = world.inverse().transpose();
        for i in 0..count {
            let point = world.transform_point3(Vec3::from(positions.vector::<3>(i)?));
            let normal = if let Some(n) = &normals {
                normal_transform
                    .transform_vector3(Vec3::from(n.vector::<3>(i)?))
                    .try_normalize()
                    .ok_or(Invalid)?
            } else {
                Vec3::ZERO
            };
            let uv = uvs
                .as_ref()
                .map(|s| s.vector(i))
                .transpose()?
                .unwrap_or_default();
            let color = colors
                .as_ref()
                .map(|s| s.vector(i))
                .transpose()?
                .unwrap_or([1.; 3]);
            if !point.is_finite()
                || point.abs().max_element() > 1e6
                || !color.iter().all(|c| (0.0..=1.0).contains(c))
                || !uv.iter().all(|c| c.abs() <= 1e6)
            {
                return Err(Invalid);
            }
            self.vertices.push(ModelVertex {
                position: point.to_array(),
                normal: normal.to_array(),
                color: (Vec3::from(color) * Vec3::from(factor)).to_array(),
                uv,
            });
        }

        let mirrored = world.determinant() < 0.;
        for first in (0..index_count).step_by(3) {
            let mut tri = [0; 3];
            for (j, index) in tri.iter_mut().enumerate() {
                let value = if let Some(stream) = &indices {
                    stream.index(first + j)? as usize
                } else {
                    first + j
                };
                if value >= count {
                    return Err(Invalid);
                }
                *index = start + value;
            }
            if mirrored {
                tri.swap(1, 2);
            }
            // Indices were checked against exactly the vertices appended above.
            if normals.is_none() {
                let [a, b, c] = tri.map(|v| Vec3::from(self.vertices[v].position));
                let face = (b - a).cross(c - a);
                for index in tri {
                    let n = &mut self.vertices[index].normal;
                    *n = (Vec3::from(*n) + face).to_array();
                }
            }
            self.indices.extend(tri.map(|i| i as u32));
        }
        self.parts.push(ModelPart {
            vertices: start..self.vertices.len(),
            indices: offset as u32..self.indices.len() as u32,
            texture,
        });
        Ok(())
    }

    fn normalize(&mut self) -> Result<(), ModelError> {
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for vertex in &self.vertices {
            let point = Vec3::from(vertex.position);
            low = low.min(point);
            high = high.max(point);
        }
        if (high - low).max_element() <= 0.0 {
            return Err(ModelError::Invalid);
        }
        let size = (high - low).max(Vec3::splat(0.001));
        for v in &mut self.vertices {
            // Subtract the low corner first to retain precision far from the origin.
            v.position = (((Vec3::from(v.position) - low) - (high - low) * 0.5) / size).to_array();
            v.normal = (Vec3::from(v.normal) * size)
                .try_normalize()
                .unwrap_or(Vec3::Y)
                .to_array();
        }
        self.size = size.to_array();
        Ok(())
    }
}

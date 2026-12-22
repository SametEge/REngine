//! Checked, in-memory reader for self-contained glTF 2.0 triangle assets.
//! There is no URI resolver and no automatic loading of extensions or plugins.

use std::io::Cursor;

use glam::{Mat4, Quat, Vec3};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use serde::Deserialize;

use crate::{
    MAX_GLB_BYTES,
    ModelError::{self, Invalid, Limit, Unsupported},
};

#[cfg(test)]
pub(super) mod tests;

type Result<T> = std::result::Result<T, ModelError>;

const MAX_JSON: usize = 2 << 20;
const MAX_IMAGE_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 24 << 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Document {
    asset: Asset,
    buffers: Vec<Buffer>,
    buffer_views: Vec<View>,
    accessors: Vec<Accessor>,
    #[serde(default)]
    pub scene: usize,
    pub scenes: Vec<Scene>,
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    #[serde(default)]
    pub skins: Vec<Skin>,
    #[serde(default)]
    materials: Vec<Material>,
    #[serde(default)]
    textures: Vec<Texture>,
    #[serde(default)]
    images: Vec<Image>,
    #[serde(default)]
    extensions_required: Vec<String>,
}

#[derive(Deserialize)]
struct Asset {
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
    uri: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
    component_type: u16,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    normalized: bool,
    sparse: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
pub(super) struct Scene {
    pub nodes: Vec<usize>,
}

#[derive(Deserialize)]
pub(super) struct Skin {
    pub joints: Vec<usize>,
    #[serde(rename = "inverseBindMatrices")]
    pub inverse: usize,
}

#[derive(Deserialize)]
pub(super) struct Node {
    pub name: Option<String>,
    pub mesh: Option<usize>,
    #[serde(default)]
    pub children: Vec<usize>,
    matrix: Option<[f32; 16]>,
    rotation: Option<[f32; 4]>,
    translation: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
    pub skin: Option<usize>,
}

impl Node {
    pub fn transform(&self) -> Result<Mat4> {
        if let Some(m) = self.matrix {
            if self.rotation.is_some()
                || self.translation.is_some()
                || self.scale.is_some()
                || [m[3], m[7], m[11], m[15]] != [0., 0., 0., 1.]
            {
                return Err(Invalid);
            }
            return Ok(Mat4::from_cols_array(&m));
        }
        let q = Quat::from_array(self.rotation.unwrap_or([0., 0., 0., 1.]));
        if (q.length_squared() - 1.).abs() > 0.001 {
            return Err(Invalid);
        }
        Ok(Mat4::from_scale_rotation_translation(
            Vec3::from(self.scale.unwrap_or([1.; 3])),
            q.normalize(),
            Vec3::from(self.translation.unwrap_or_default()),
        ))
    }
}

#[derive(Deserialize)]
pub(super) struct Mesh {
    pub primitives: Vec<Primitive>,
}

#[derive(Deserialize)]
pub(super) struct Primitive {
    pub attributes: Attributes,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(super) struct Attributes {
    pub position: usize,
    #[serde(rename = "JOINTS_0")]
    pub joints: Option<usize>,
    #[serde(rename = "WEIGHTS_0")]
    pub weights: Option<usize>,
    #[serde(rename = "WEIGHTS_1")]
    pub extra_weights: Option<usize>,
    pub normal: Option<usize>,
    #[serde(rename = "TEXCOORD_0")]
    pub uv: Option<usize>,
    #[serde(rename = "COLOR_0")]
    pub color: Option<usize>,
}

#[derive(Deserialize)]
struct Material {
    #[serde(rename = "pbrMetallicRoughness", default)]
    pbr: Pbr,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pbr {
    base_color_factor: Option<[f32; 4]>,
    base_color_texture: Option<TextureInfo>,
}

#[derive(Deserialize)]
struct TextureInfo {
    index: usize,
    #[serde(default, rename = "texCoord")]
    tex_coord: u32,
}

#[derive(Deserialize)]
struct Texture {
    source: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Image {
    buffer_view: usize,
    mime_type: String,
    uri: Option<String>,
}

fn word(bytes: &mut &[u8]) -> Result<usize> {
    let (head, tail) = bytes.split_first_chunk().ok_or(Invalid)?;
    *bytes = tail;
    Ok(u32::from_le_bytes(*head) as usize)
}

fn chunk<'a>(bytes: &mut &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8]> {
    let length = word(bytes)?;
    let data = bytes.strip_prefix(tag).ok_or(Invalid)?;
    if !length.is_multiple_of(4) {
        return Err(Invalid);
    }
    let (chunk, rest) = data.split_at_checked(length).ok_or(Invalid)?;
    *bytes = rest;
    Ok(chunk)
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<(Self, &[u8])> {
        if bytes.len() > MAX_GLB_BYTES {
            return Err(Limit);
        }
        let mut rest = bytes.strip_prefix(b"glTF").ok_or(Invalid)?;
        if word(&mut rest)? != 2 || word(&mut rest)? != bytes.len() {
            return Err(Invalid);
        }
        let json = chunk(&mut rest, b"JSON")?;
        if json.len() > MAX_JSON {
            return Err(Limit);
        }
        let bin = chunk(&mut rest, b"BIN\0")?;
        let doc: Self = serde_json::from_slice(json).map_err(|_| Invalid)?;
        let [buffer] = doc.buffers.as_slice() else {
            return Err(Unsupported);
        };
        if buffer.uri.is_some()
            || doc.images.iter().any(|i| i.uri.is_some())
            || !doc.extensions_required.is_empty()
            || !rest.is_empty()
            || doc.asset.version != "2.0"
        {
            return Err(Unsupported);
        }
        if bin
            .len()
            .checked_sub(buffer.byte_length)
            .is_none_or(|n| n > 3)
        {
            return Err(Invalid);
        }
        if doc.nodes.len() > 4096 || doc.images.len() > 64 {
            return Err(Limit);
        }
        let data = bin.get(..buffer.byte_length).ok_or(Invalid)?;
        Ok((doc, data))
    }

    fn view<'a>(&self, bin: &'a [u8], index: usize) -> Result<(&'a [u8], Option<usize>)> {
        let v = self.buffer_views.get(index).ok_or(Invalid)?;
        if v.buffer != 0 {
            return Err(Invalid);
        }
        let bytes = bin
            .get(v.byte_offset..)
            .and_then(|b| b.get(..v.byte_length))
            .ok_or(Invalid)?;
        Ok((bytes, v.byte_stride))
    }

    pub fn material(&self, index: Option<usize>) -> Result<([f32; 3], Option<usize>)> {
        let Some(index) = index else {
            return Ok(([1.; 3], None));
        };
        let pbr = &self.materials.get(index).ok_or(Invalid)?.pbr;
        let factor = pbr.base_color_factor.unwrap_or([1.; 4]);
        if !factor.iter().all(|f| (0.0..=1.0).contains(f)) {
            return Err(Invalid);
        }
        let texture = if let Some(info) = &pbr.base_color_texture {
            if info.tex_coord != 0 {
                return Err(Unsupported);
            }
            let index = self.textures.get(info.index).ok_or(Invalid)?.source;
            self.images.get(index).ok_or(Invalid)?;
            Some(index)
        } else {
            None
        };
        Ok(([factor[0], factor[1], factor[2]], texture))
    }

    pub fn image(&self, bin: &[u8], index: usize, pixels: &mut u64) -> Result<RgbaImage> {
        let source = self.images.get(index).ok_or(Invalid)?;
        let (bytes, stride) = self.view(bin, source.buffer_view)?;
        if stride.is_some() {
            return Err(Invalid);
        }
        let format = match source.mime_type.as_str() {
            "image/png" => ImageFormat::Png,
            "image/jpeg" => ImageFormat::Jpeg,
            _ => return Err(Unsupported),
        };
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_SIDE);
        limits.max_image_height = Some(MAX_IMAGE_SIDE);
        limits.max_alloc = Some(160 << 20);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| Invalid)?;
        *pixels += u64::from(image.width()) * u64::from(image.height());
        if *pixels > MAX_PIXELS || image.width() == 0 || image.height() == 0 {
            return Err(Limit);
        }
        Ok(image.into_rgba8())
    }

    pub fn stream<'a>(&self, bin: &'a [u8], index: usize, kind: Kind) -> Result<Stream<'a>> {
        let a = self.accessors.get(index).ok_or(Invalid)?;
        let indexed = matches!(kind, Kind::Index);
        let joints = matches!(kind, Kind::Joints);
        let component = match (a.component_type, a.normalized) {
            (5121, true) => Component::Byte,
            (5123, true) => Component::Short,
            (5126, false) => Component::Float,
            (5121, false) if indexed || joints => Component::Byte,
            (5123, false) if indexed || joints => Component::Short,
            (5125, false) if indexed => Component::Int,
            _ => return Err(Unsupported),
        };
        let channels = match (kind, a.kind.as_str()) {
            (Kind::Index, "SCALAR") if !a.normalized && component != Component::Float => 1,
            (Kind::Joints, "VEC4")
                if !a.normalized && matches!(component, Component::Byte | Component::Short) =>
            {
                4
            }
            (Kind::Weights, "VEC4") => 4,
            (Kind::Matrix, "MAT4") if component == Component::Float => 16,
            (Kind::Vector, "VEC3") if component == Component::Float => 3,
            (Kind::Uv, "VEC2") => 2,
            (Kind::Color, "VEC3") => 3,
            (Kind::Color, "VEC4") => 4,
            _ => return Err(Invalid),
        };
        if a.sparse.is_some() {
            return Err(Unsupported);
        }
        let (view, stride) = self.view(bin, a.buffer_view)?;
        let bytes = view.get(a.byte_offset..).ok_or(Invalid)?;
        let alignment = if indexed { component.width() } else { 4 };
        let view_offset = self
            .buffer_views
            .get(a.buffer_view)
            .ok_or(Invalid)?
            .byte_offset;
        if !a.byte_offset.is_multiple_of(alignment)
            || !view_offset.is_multiple_of(component.width())
            || stride.is_some_and(|s| indexed || !s.is_multiple_of(4))
        {
            return Err(Invalid);
        }
        let width = component.width() * channels;
        let stride = stride.unwrap_or(width);
        if stride < width
            || stride > 252
            || a.count == 0
            || bytes.len() < width
            || (bytes.len() - width) / stride < a.count - 1
        {
            return Err(Invalid);
        }
        Ok(Stream {
            bytes,
            count: a.count,
            stride,
            component,
        })
    }
}

pub(super) enum Kind {
    Joints,
    Weights,
    Matrix,
    Vector,
    Color,
    Uv,
    Index,
}

#[derive(Copy, Clone, PartialEq)]
enum Component {
    Byte,
    Short,
    Int,
    Float,
}

impl Component {
    fn width(self) -> usize {
        match self {
            Self::Byte => 1,
            Self::Short => 2,
            Self::Int | Self::Float => 4,
        }
    }
}

pub(super) struct Stream<'a> {
    bytes: &'a [u8],
    pub count: usize,
    stride: usize,
    component: Component,
}

impl Stream<'_> {
    fn row(&self, index: usize) -> Result<&[u8]> {
        if index >= self.count {
            return Err(Invalid);
        }
        self.bytes.get(index * self.stride..).ok_or(Invalid)
    }

    pub fn joints(&self, index: usize) -> Result<[usize; 4]> {
        let mut row = self.row(index)?;
        let mut indices = [0; 4];
        for k in &mut indices {
            *k = match self.component {
                Component::Byte => usize::from(*row.first().ok_or(Invalid)?),
                Component::Short => {
                    usize::from(u16::from_le_bytes(*row.first_chunk().ok_or(Invalid)?))
                }
                _ => return Err(Invalid),
            };
            row = row.get(self.component.width()..).ok_or(Invalid)?;
        }
        Ok(indices)
    }

    pub fn index(&self, index: usize) -> Result<u32> {
        let row = self.row(index)?;
        Ok(match self.component {
            Component::Byte => u32::from(*row.first().ok_or(Invalid)?),
            Component::Short => u32::from(u16::from_le_bytes(*row.first_chunk().ok_or(Invalid)?)),
            Component::Int => u32::from_le_bytes(*row.first_chunk().ok_or(Invalid)?),
            Component::Float => return Err(Invalid),
        })
    }

    pub fn vector<const N: usize>(&self, index: usize) -> Result<[f32; N]> {
        let mut row = self.row(index)?;
        let mut result = [0.; N];
        for value in &mut result {
            *value = match self.component {
                Component::Byte => f32::from(*row.first().ok_or(Invalid)?) / 255.,
                Component::Short => {
                    f32::from(u16::from_le_bytes(*row.first_chunk().ok_or(Invalid)?)) / 65535.
                }
                Component::Float => f32::from_le_bytes(*row.first_chunk().ok_or(Invalid)?),
                Component::Int => return Err(Invalid),
            };
            if !value.is_finite() {
                return Err(Invalid);
            }
            row = row.get(self.component.width()..).ok_or(Invalid)?;
        }
        Ok(result)
    }
}

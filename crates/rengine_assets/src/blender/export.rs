//! Rebuild GLB from decoded data. Never pass third-party JSON, URI references,
//! compressed images, metadata or unused accessors through to the Python importer.

use std::io::Cursor;

use glam::Vec3;
use image::ImageFormat;
use serde_json::json;

use crate::{MAX_GLB_BYTES, Model, ModelError, ModelVertex};

fn pad(buf: &mut Vec<u8>, byte: u8) {
    buf.resize(buf.len().next_multiple_of(4), byte);
}

pub(super) fn encode(model: &Model) -> Result<Vec<u8>, ModelError> {
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut primitives = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut images = Vec::new();
    let stride = size_of::<ModelVertex>();
    for part in model.parts() {
        let vertices = &model.vertices()[part.vertices.clone()];
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        let view = views.len();
        views.push(json!({"buffer":0, "byteOffset":bin.len(), "byteLength":size_of_val(vertices), "byteStride":stride}));
        for v in vertices {
            low = low.min(Vec3::from(v.position));
            high = high.max(Vec3::from(v.position));
            for x in v
                .position
                .into_iter()
                .chain(v.normal)
                .chain(v.uv)
                .chain(v.color)
            {
                bin.extend(x.to_le_bytes());
            }
        }
        let indices = &model.indices()[part.indices.start as usize..part.indices.end as usize];
        views.push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":size_of_val(indices)}));
        for i in indices {
            bin.extend((i - part.vertices.start as u32).to_le_bytes());
        }
        let a = accessors.len();
        for (offset, kind) in [(0, "VEC3"), (12, "VEC3"), (24, "VEC2"), (32, "VEC3")] {
            accessors.push(
                json!({"bufferView":view,"byteOffset":offset,"count":vertices.len(),
                "type":kind,"componentType":5126}),
            );
        }
        accessors[a]["min"] = json!(low.to_array());
        accessors[a]["max"] = json!(high.to_array());
        accessors.push(
            json!({"bufferView":view+1,"count":indices.len(),"type":"SCALAR","componentType":5125}),
        );
        primitives.push(
            json!({"attributes":{"POSITION":a,"NORMAL":a+1,"TEXCOORD_0":a+2,"COLOR_0":a+3},
            "indices":a+4, "material":materials.len()}),
        );
        let mut pbr = json!({"metallicFactor":0.0});
        if let Some(index) = part.texture {
            pbr["baseColorTexture"] = json!({"index":index});
        }
        materials.push(json!({"pbrMetallicRoughness":pbr}));
        if bin.len() > MAX_GLB_BYTES {
            return Err(ModelError::Limit);
        }
    }
    for image in model.textures() {
        let start = bin.len();
        let mut dst = Cursor::new(Vec::new());
        image
            .write_to(&mut dst, ImageFormat::Png)
            .map_err(|_| ModelError::Invalid)?;
        if bin.len() + dst.get_ref().len() > MAX_GLB_BYTES {
            return Err(ModelError::Limit);
        }
        bin.extend_from_slice(dst.get_ref());
        textures.push(json!({"source":images.len()}));
        images.push(json!({"mimeType":"image/png","bufferView":views.len()}));
        views.push(json!({"buffer":0,"byteOffset":start,"byteLength":bin.len()-start}));
        pad(&mut bin, 0);
    }
    let mut doc = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0,"scale":model.size()}], "meshes":[{"primitives":primitives}],
        "materials":materials, "buffers":[{"byteLength":bin.len()}], "bufferViews":views,
        "accessors":accessors
    });
    if !images.is_empty() {
        doc["images"] = images.into();
        doc["textures"] = textures.into();
    }
    let mut header = serde_json::to_vec(&doc).map_err(|_| ModelError::Invalid)?;
    pad(&mut header, b' ');
    let length = 28 + header.len() + bin.len();
    if length > MAX_GLB_BYTES {
        return Err(ModelError::Limit);
    }
    let mut bytes = Vec::with_capacity(length);
    bytes.extend(b"glTF");
    bytes.extend(2u32.to_le_bytes());
    bytes.extend((length as u32).to_le_bytes());
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(header);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.append(&mut bin);
    Ok(bytes)
}

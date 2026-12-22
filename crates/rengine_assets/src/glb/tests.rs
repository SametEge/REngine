//! Tiny self-contained fixture independent of Blender and the application exporter.

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};
use serde_json::{Value, json};

use crate::{Model, ModelError};

fn pack(document: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = document.to_string().into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let bin_length = bin.len().next_multiple_of(4);
    let length = 28 + json.len() + bin_length;
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend((length as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    bytes.extend((bin_length as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(bin);
    bytes.resize(length, 0);
    bytes
}

fn bot() -> Result<(Value, Vec<u8>), Box<dyn std::error::Error>> {
    let raw = include_bytes!("../../tests/fixtures/trail-bot.glb");
    let mut rest = &raw[12..];
    let doc = serde_json::from_slice(super::chunk(&mut rest, b"JSON")?)?;
    Ok((doc, super::chunk(&mut rest, b"BIN\0")?.to_vec()))
}

#[test]
fn reject_bad_skin_indices_weights_bind_and_cycles() -> Result<(), Box<dyn std::error::Error>> {
    let (doc, bin) = bot()?;
    for (index, value) in [(2, 250), (3, 0)] {
        let mut bad = bin.clone();
        let offset = doc["bufferViews"][index]["byteOffset"]
            .as_u64()
            .ok_or(ModelError::Invalid)? as usize;
        bad[offset] = value;
        assert!(Model::character_from_glb(&pack(&doc, &bad)).is_err());
    }
    for (path, replacement) in [
        ("/skins/0/joints/1", json!(1)),
        ("/skins/0/inverseBindMatrices", json!(0)),
        ("/nodes/1/children/0", json!(1)),
        ("/meshes/0/primitives/0/material", Value::Null),
        ("/nodes/3/name", json!("unknown")),
    ] {
        let mut bad = doc.clone();
        *bad.pointer_mut(path).ok_or(ModelError::Invalid)? = replacement;
        assert!(Model::character_from_glb(&pack(&bad, &bin)).is_err());
    }
    assert!(Model::from_glb(&pack(&doc, &bin)).is_err());
    Ok(())
}

#[test]
fn unrigged_textured_biped_uses_local_skin_and_loops() -> Result<(), Box<dyn std::error::Error>> {
    let (mut doc, bin) = bot()?;
    doc["skins"] = json!([]);
    doc["nodes"] = json!([{"mesh":0}]);
    doc["scenes"][0]["nodes"] = json!([0]);
    doc["meshes"][0]["primitives"][0]["attributes"] = json!({"POSITION":0,"TEXCOORD_0":1});
    let model = Model::character_from_glb(&pack(&doc, &bin))?;
    let mut pose = crate::Locomotion::default();
    let mut vertices = Vec::new();
    for i in 0..180 {
        pose.advance(1. / 60., if i < 120 { 1.6 } else { 4.2 }, false);
        model.animate(pose, &mut vertices);
        assert_eq!(vertices.len(), model.vertices().len());
        assert!(
            vertices
                .iter()
                .all(|v| v.position.iter().all(|n| n.is_finite()))
        );
    }
    assert!(
        vertices
            .iter()
            .zip(model.vertices())
            .any(|(a, b)| a.position != b.position)
    );
    Ok(())
}

fn quad() -> (Value, Vec<u8>) {
    let xyz_uv = [
        [0_f32, 0., 0., 0., 1.],
        [1., 0., 0., 1., 1.],
        [1., 1., 0., 1., 0.],
        [0., 1., 0., 0., 0.],
    ];
    let mut bin: Vec<u8> = xyz_uv
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    bin.extend([0, 1, 2, 0, 2, 3]);
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"children":[1],"translation":[4,5,6]},{"mesh":0,"scale":[2,3,1]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2}]}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[
            {"buffer":0,"byteLength":80,"byteStride":20},
            {"buffer":0,"byteOffset":80,"byteLength":6}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":4,"type":"VEC2"},
            {"bufferView":1,"componentType":5121,"count":6,"type":"SCALAR"}
        ]
    });
    (document, bin)
}

pub(crate) fn textured_quad() -> Result<Vec<u8>, ModelError> {
    let (mut doc, mut bin) = quad();
    let image = RgbaImage::from_raw(
        2,
        2,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    )
    .ok_or(ModelError::Invalid)?;
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| ModelError::Invalid)?;
    bin.resize(bin.len().next_multiple_of(4), 0);
    doc["bufferViews"]
        .as_array_mut()
        .ok_or(ModelError::Invalid)?
        .push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":png.get_ref().len()}));
    bin.extend(png.into_inner());
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["materials"] = json!([{"pbrMetallicRoughness":{
        "baseColorFactor":[0.8,0.5,1,1], "baseColorTexture":{"index":0}
    }}]);
    doc["textures"] = json!([{"source":0}]);
    doc["images"] = json!([{"mimeType":"image/png","bufferView":2}]);
    Ok(pack(&doc, &bin))
}

#[test]
fn interleaved_attributes_keep_authored_scale_and_texture() -> Result<(), ModelError> {
    let model = Model::from_glb(&textured_quad()?)?;
    assert_eq!(model.size(), [2., 3., 0.001]);
    assert_eq!(model.triangles(), 2);
    assert_eq!(model.vertices()[0].position, [-0.5, -0.5, 0.]);
    assert_eq!(model.vertices()[0].uv, [0., 1.]);
    assert_eq!(model.vertices()[0].color, [0.8, 0.5, 1.]);
    assert_eq!(model.parts()[0].texture, Some(0));
    assert_eq!(model.textures()[0].dimensions(), (2, 2));
    Ok(())
}

#[test]
fn mirrored_nodes_reverse_winding_and_preserve_front_normals() -> Result<(), ModelError> {
    let (mut doc, bin) = quad();
    doc["nodes"][1]["scale"][0] = json!(-2);
    let model = Model::from_glb(&pack(&doc, &bin))?;
    assert_eq!(model.indices(), [0, 2, 1, 0, 3, 2]);
    assert_eq!(model.vertices()[0].normal, [0., 0., 1.]);
    Ok(())
}

#[test]
fn external_data_and_unsupported_draw_modes_are_rejected() {
    let (mut doc, bin) = quad();
    doc["buffers"][0]["uri"] = json!("external.bin");
    assert!(matches!(
        Model::from_glb(&pack(&doc, &bin)),
        Err(ModelError::Unsupported)
    ));
    let (mut doc, bin) = quad();
    doc["images"] = json!([{"bufferView":0,"mimeType":"image/png","uri":"external.png"}]);
    assert!(matches!(
        Model::from_glb(&pack(&doc, &bin)),
        Err(ModelError::Unsupported)
    ));
    let (mut doc, bin) = quad();
    doc["meshes"][0]["primitives"][0]["mode"] = json!(5);
    assert!(matches!(
        Model::from_glb(&pack(&doc, &bin)),
        Err(ModelError::Unsupported)
    ));
}

#[test]
fn malformed_ranges_and_non_finite_vertices_fail_before_upload() {
    let (doc, bin) = quad();
    for (path, value) in [
        ("/accessors/0/count", json!(u64::MAX)),
        ("/bufferViews/0/byteStride", json!(0)),
        ("/accessors/1/byteOffset", json!(11)),
        ("/bufferViews/1/byteOffset", json!(u64::MAX)),
        ("/nodes/0/children/0", json!(0)),
        ("/nodes/0/children", json!([1, 1, 1])),
        ("/scenes/0/nodes", json!([0, 0, 0])),
    ] {
        let mut invalid = doc.clone();
        if let Some(field) = invalid.pointer_mut(path) {
            *field = value;
        }
        assert!(Model::from_glb(&pack(&invalid, &bin)).is_err());
    }
    let mut invalid = bin.clone();
    invalid[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(Model::from_glb(&pack(&doc, &invalid)).is_err());
    invalid = bin.clone();
    invalid[80] = 4;
    assert!(Model::from_glb(&pack(&doc, &invalid)).is_err());
    let valid = pack(&doc, &bin);
    for end in 0..valid.len() {
        assert!(Model::from_glb(&valid[..end]).is_err());
    }
}

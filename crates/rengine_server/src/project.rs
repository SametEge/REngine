//! Start a room from a project folder that the editor saved. The folder is only read.

use std::{collections::BTreeMap, fs, path::Path};

use rengine_collab::message::{Checksum, FileInfo, FileKind, Key};
use rengine_core::{EntityUid, ProjectSnapshot, Shape};
use serde::Deserialize;
use uuid::Uuid;

use crate::store::{RoomError, Setup};

#[derive(Deserialize)]
struct Asset {
    digest: Checksum,
    character: bool,
}

/// The parts of a project document that a room needs.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    name: String,
    #[serde(default)]
    assets: BTreeMap<EntityUid, Asset>,
    #[serde(default)]
    flames: Vec<EntityUid>,
    #[serde(flatten)]
    scene: ProjectSnapshot,
}

/// Read a saved project with all files it uses.
pub fn read(folder: &Path, owner: String, key: Key) -> Result<Setup, RoomError> {
    let data = fs::read(folder.join("scene.json"))?;
    let document: Document = serde_json::from_slice(&data).map_err(|_| RoomError::Damaged)?;
    let project = document.scene;
    let assets = folder.join("assets");
    let mut files = BTreeMap::new();
    let mut add = |id: EntityUid, digest, kind, path: std::path::PathBuf| {
        let size = fs::metadata(&path)?.len();
        let info = FileInfo {
            id,
            digest,
            size,
            kind,
        };
        files.insert(id, (info, path));
        Ok::<_, std::io::Error>(())
    };
    for resource in project.resources().values() {
        let path = assets.join(format!("{}.source", resource.source));
        add(resource.source, resource.digest, FileKind::Source, path)?;
    }
    for object in project.all_objects() {
        let Shape::Mesh(id) = object.shape else {
            continue;
        };
        if project.resources().contains_key(&id) {
            continue;
        }
        let asset = document.assets.get(&id).ok_or(RoomError::Damaged)?;
        let kind = if asset.character {
            FileKind::Character
        } else {
            FileKind::Model
        };
        add(id, asset.digest, kind, assets.join(format!("{id}.glb")))?;
    }
    let name = if document.name.is_empty() {
        folder.file_name().map_or_else(
            || "REngine".into(),
            |name| name.to_string_lossy().into_owned(),
        )
    } else {
        document.name
    };
    Ok(Setup {
        id: Uuid::new_v4(),
        name,
        project,
        flames: document.flames,
        owner,
        key,
        files: files.into_values().collect(),
    })
}

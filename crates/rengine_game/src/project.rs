//! Project files on disk. The editor writes them, and an export only ever reads them.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use rengine_core::{EntityUid, ProjectSnapshot, Shape};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Outcome with a message for the user.
pub type Result<T> = std::result::Result<T, &'static str>;
/// The document cannot be used as a project.
pub const INVALID: &str =
    "The scene is damaged or not supported by this version. The file was not changed.";
/// The folder is not a project, or it moved.
pub const MISSING: &str = "Could not find the folder or scene.json. Choose the new location.";
/// Name of the document in a project folder.
pub const SCENE: &str = "scene.json";
/// Largest accepted document.
pub const MAX_SCENE: usize = 16 << 20;

/// Checksum and role of a generated model.
#[derive(Serialize, Deserialize, Clone)]
pub struct Asset {
    /// SHA-256 of the stored file.
    pub digest: [u8; 32],
    /// The model is bound to the animated character controller.
    pub character: bool,
}

/// Content of `scene.json`.
#[derive(Serialize, Deserialize)]
pub struct Document {
    /// Zero for scenes from before the project center, otherwise one.
    #[serde(default)]
    pub version: u32,
    /// Identity that survives renaming and moving the folder.
    #[serde(default)]
    pub id: Option<uuid::Uuid>,
    /// Project name, also the title of an exported game.
    #[serde(default)]
    pub name: String,
    /// Generated models by identity.
    #[serde(default)]
    pub assets: BTreeMap<EntityUid, Asset>,
    /// Objects that flicker like a camp fire.
    #[serde(default)]
    pub flames: Vec<EntityUid>,
    // A legacy snapshot already has these fields at the top level.
    /// All scenes with the shared catalog. The start scene is active after reading.
    #[serde(flatten)]
    pub scene: ProjectSnapshot,
}

impl Document {
    /// Check a document and open its start scene.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut doc: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        doc.scene.open_startup().map_err(|_| INVALID)?;
        if doc.version > 1
            || doc.scene.all_objects().count() > 50000
            || doc.assets.len() > 32
            || doc.flames.len() > 512
            || doc.version == 1 && (doc.id.is_none() || !valid_name(&doc.name))
        {
            return Err(INVALID);
        }
        Ok(doc)
    }
}

/// Read a regular file of limited size. Links are not followed.
pub fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(|_| MISSING)?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(INVALID);
    }
    let mut bytes = vec![];
    fs::File::open(path)
        .map_err(|_| MISSING)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() > max {
        return Err(INVALID);
    }
    Ok(bytes)
}

/// Checksum that ties a document to its files.
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Names that also work as a folder name.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.ends_with('.')
        && s.chars().count() <= 48
        && s.chars()
            .all(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(c))
}

/// File of a generated model.
pub fn model_path(folder: &Path, id: EntityUid) -> PathBuf {
    folder.join("assets").join(format!("{id}.glb"))
}

/// File of an imported source. The name is neutral because the content decides the type.
pub fn source_path(folder: &Path, source: EntityUid) -> PathBuf {
    folder.join("assets").join(format!("{source}.source"))
}

/// Generated models used by the given objects. Catalog entries are not included.
pub fn models<'a>(
    scene: &ProjectSnapshot,
    objects: impl Iterator<Item = &'a rengine_core::SceneEntity>,
) -> BTreeSet<EntityUid> {
    objects
        .filter_map(|d| match d.shape {
            Shape::Mesh(id) if !scene.resources().contains_key(&id) => Some(id),
            _ => None,
        })
        .collect()
}

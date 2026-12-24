//! The data folder of an exported game.
//!
//! `data/game.json` describes one scene and the files it uses. Each file is compared with its
//! checksum before it is decoded, so a damaged copy is reported instead of played wrong.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

use rengine_core::{
    EntityUid, ProjectSnapshot, SceneCommand, SceneEntity, SceneError, SceneOp, Shape,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    Game, LocalClip, MAX_GLB_BYTES, Model, SimulationError,
    media::{self, Media},
    project, source,
};

/// Version of the data folder. A player refuses newer ones.
pub const FORMAT: u32 = 1;
/// Folder next to the player program.
pub const DATA: &str = "data";
/// Description of the game inside [`DATA`].
pub const MANIFEST: &str = "game.json";
/// Folder of the asset files inside [`DATA`].
pub const ASSETS: &str = "assets";

/// Decoded texture: width, height and RGBA bytes.
pub type Image = (u32, u32, Vec<u8>);

/// Content of `game.json`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Version of this layout.
    pub format: u32,
    /// Name in the window title and in the menu.
    pub title: String,
    /// Language of the menu and the score.
    pub turkish: bool,
    /// Objects that flicker like a camp fire.
    pub flames: Vec<EntityUid>,
    /// Files by the identity that the scene refers to.
    pub assets: BTreeMap<EntityUid, Packed>,
    /// The start scene. Nothing else of the project is included.
    pub scene: ProjectSnapshot,
}

/// One asset file.
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Packed {
    /// Plain ASCII name below `data/assets`, safe for every archive tool.
    pub file: String,
    /// SHA-256 in lower-case hexadecimal digits.
    pub sha256: String,
    /// Name that the author sees in Project Files.
    pub name: String,
    /// The model is bound to the animated character controller.
    pub character: bool,
}

/// Answer of a player program to `--about`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// Always `rengine_player`.
    pub program: String,
    /// Newest data folder that it reads.
    pub format: u32,
    /// Version of the program.
    pub version: String,
    /// Built without optimizations, for work on the engine itself.
    pub development: bool,
}

impl About {
    /// Description of the program that calls this.
    pub fn current() -> Self {
        Self {
            program: "rengine_player".into(),
            format: FORMAT,
            version: env!("CARGO_PKG_VERSION").into(),
            development: cfg!(debug_assertions),
        }
    }
}

/// Answer of a player program to `--check`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfTest {
    /// Why the game does not work.
    pub error: Option<String>,
    /// Name of the game.
    pub title: String,
    /// Objects in the start scene.
    pub objects: usize,
    /// Decoded models.
    pub models: usize,
    /// Decoded textures.
    pub textures: usize,
    /// Decoded sounds.
    pub sounds: usize,
    /// Result of the scripted player.
    pub trial: Option<crate::trial::Trial>,
}

/// Why a game cannot start.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PackageError {
    /// The program was started alone, usually from inside an archive.
    #[error(
        "The game files are missing. Extract the whole ZIP file to a folder and start the game from there."
    )]
    Missing,
    /// The description is not readable.
    #[error("The game files are damaged. Extract the ZIP file again.")]
    Damaged,
    /// The description needs a later player.
    #[error("This game needs a newer version of its program.")]
    Newer,
    /// One of the described files is missing or changed.
    #[error("“{0}” is missing or damaged. Extract the ZIP file again.")]
    Asset(String),
}

/// Lower-case hexadecimal digits of a checksum.
pub fn hex(digest: &[u8; 32]) -> String {
    use std::fmt::Write;
    digest.iter().fold(String::new(), |mut text, byte| {
        // Writing to a string cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The meadow of the starter scene limits characters by its name, even while it is hidden.
fn meadow(data: &SceneEntity) -> bool {
    data.name == crate::character::MEADOW && data.shape == Shape::Cylinder
}

/// Catalog entries and generated models that an object needs in the running game.
pub fn needs(data: &SceneEntity) -> impl Iterator<Item = EntityUid> {
    let c = &data.components;
    let mesh = match data.shape {
        Shape::Mesh(id) => Some(id),
        _ => None,
    };
    let all = if c.hidden {
        [None; 3]
    } else {
        [mesh, c.texture, c.sound]
    };
    all.into_iter().flatten()
}

/// The active scene with only the parts that a running game uses. Hidden objects, unused
/// files, other scenes and every name that players cannot see stay behind.
pub fn portable(scene: &ProjectSnapshot) -> Result<ProjectSnapshot, SceneError> {
    let mut used = BTreeSet::new();
    let mut ops = vec![SceneOp::SetLighting {
        lighting: scene.lighting(),
    }];
    let kept = scene.entities().iter();
    for (&entity, data) in kept.filter(|(_, d)| !d.components.hidden || meadow(d)) {
        used.extend(needs(data));
        let mut data = data.clone();
        let label = data.components.hud || meadow(&data);
        let c = &mut data.components;
        c.parent = None;
        c.locked = false;
        if c.hidden {
            c.texture = None;
            c.sound = None;
        }
        if !label {
            data.name = "Object".into();
        }
        ops.push(SceneOp::SpawnEntity { entity, data });
    }
    let files = scene.resources().iter();
    ops.extend(
        files
            .filter(|(id, _)| used.contains(id))
            .map(|(&id, value)| SceneOp::Resource {
                id,
                value: Some(value.clone()),
            }),
    );
    let mut copy = ProjectSnapshot::default();
    copy.edit(&ops)?;
    if scene.alternate_keys() {
        copy.edit(&[SceneOp::Scene {
            command: SceneCommand::AlternateKeys(true),
        }])?;
    }
    Ok(copy)
}

fn plain(file: &str) -> bool {
    file.len() <= 64
        && file.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
}

/// A complete game in memory.
pub struct Package {
    /// Name of the game.
    pub title: String,
    /// Language of the menu and the score.
    pub turkish: bool,
    /// The start scene.
    pub scene: ProjectSnapshot,
    /// Objects that flicker like a camp fire.
    pub flames: Vec<EntityUid>,
    /// Decoded geometry by source.
    pub models: BTreeMap<EntityUid, Arc<Model>>,
    /// Decoded textures by source.
    pub images: BTreeMap<EntityUid, Image>,
    /// Decoded sounds by source.
    pub clips: BTreeMap<EntityUid, LocalClip>,
}

impl Package {
    /// Read and check the data folder next to a player program.
    pub fn open(folder: &Path) -> Result<Self, PackageError> {
        #[derive(Deserialize)]
        struct Head {
            format: u32,
        }
        let data = folder.join(DATA);
        let bytes = project::read(&data.join(MANIFEST), project::MAX_SCENE).map_err(|_| {
            if data.join(MANIFEST).exists() {
                PackageError::Damaged
            } else {
                PackageError::Missing
            }
        })?;
        // The version decides before unknown fields of a later layout can fail.
        let head: Head = serde_json::from_slice(&bytes).map_err(|_| PackageError::Damaged)?;
        if head.format > FORMAT {
            return Err(PackageError::Newer);
        }
        let manifest: Manifest =
            serde_json::from_slice(&bytes).map_err(|_| PackageError::Damaged)?;
        if manifest.assets.len() > 64 {
            return Err(PackageError::Damaged);
        }
        let mut package = Self {
            title: manifest.title,
            turkish: manifest.turkish,
            scene: manifest.scene,
            flames: manifest.flames,
            models: BTreeMap::new(),
            images: BTreeMap::new(),
            clips: BTreeMap::new(),
        };
        for (id, asset) in manifest.assets {
            package
                .load(&data.join(ASSETS), id, &asset)
                .ok_or(PackageError::Asset(asset.name))?;
        }
        package.check_links()?;
        Ok(package)
    }

    fn load(&mut self, folder: &Path, id: EntityUid, asset: &Packed) -> Option<()> {
        if !plain(&asset.file) {
            return None;
        }
        let bytes = project::read(&folder.join(&asset.file), MAX_GLB_BYTES).ok()?;
        if hex(&project::digest(&bytes)) != asset.sha256 {
            return None;
        }
        if asset.character {
            let model = Model::character_from_glb(&bytes).ok()?;
            self.models.insert(id, Arc::new(model));
            return Some(());
        }
        match media::decode(&bytes).ok()? {
            Media::Model(model) => {
                self.models.insert(id, Arc::new(model));
            }
            Media::Texture(image) => {
                let size = (image.width(), image.height());
                self.images
                    .insert(id, (size.0, size.1, image.into_rgba8().into_raw()));
            }
            Media::Audio(clip) => {
                self.clips.insert(id, clip);
            }
        }
        Some(())
    }

    /// Every visible object must find its files.
    fn check_links(&self) -> Result<(), PackageError> {
        for data in self.scene.entities().values() {
            if data.components.hidden {
                continue;
            }
            let c = &data.components;
            let mesh = match data.shape {
                Shape::Mesh(id) => Some(id),
                _ => None,
            };
            let found = |id: Option<EntityUid>, has: &dyn Fn(&EntityUid) -> bool| {
                id.is_none_or(|id| has(&source(&self.scene, id)))
            };
            if !found(mesh, &|id| self.models.contains_key(id))
                || !found(c.texture, &|id| self.images.contains_key(id))
                || !found(c.sound, &|id| self.clips.contains_key(id))
            {
                return Err(PackageError::Damaged);
            }
        }
        Ok(())
    }

    /// Start the game from the beginning.
    pub fn start(&self) -> Result<Game, SimulationError> {
        Game::new(&self.scene, &self.flames, None, |mesh| {
            self.models.get(&mesh).is_some_and(|m| m.playable())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_core::{Kind, Resource};
    use std::fs;

    type Check = std::result::Result<(), Box<dyn std::error::Error>>;

    fn write(folder: &Path, edit: impl Fn(&mut Manifest)) -> Check {
        let model = include_bytes!("../../rengine_runtime/tests/fixtures/Kristal.gltf");
        let (key, file) = (EntityUid::generate(), EntityUid::generate());
        let mut data = crate::course::coin(0, Some(1), true);
        data.shape = Shape::Mesh(key);
        let resource = Resource {
            source: file,
            digest: project::digest(model),
            name: "Işıklı Kristal.gltf".into(),
            kind: Kind::Model,
            scale: 1.,
            z_up: false,
            preserve_tint: false,
            looped: false,
            gain_db: 0,
        };
        let mut scene = crate::course::build(3, true)?;
        scene.edit(&[
            SceneOp::Resource {
                id: key,
                value: Some(resource),
            },
            SceneOp::SpawnEntity {
                entity: EntityUid::generate(),
                data,
            },
        ])?;
        let mut manifest = Manifest {
            format: FORMAT,
            title: "Kristal Avı".into(),
            turkish: true,
            flames: vec![],
            assets: BTreeMap::from([(
                file,
                Packed {
                    file: format!("{file}.gltf"),
                    sha256: hex(&project::digest(model)),
                    name: "Işıklı Kristal.gltf".into(),
                    character: false,
                },
            )]),
            scene,
        };
        edit(&mut manifest);
        let assets = folder.join(DATA).join(ASSETS);
        fs::create_dir_all(&assets)?;
        fs::write(assets.join(format!("{file}.gltf")), model)?;
        fs::write(
            folder.join(DATA).join(MANIFEST),
            serde_json::to_vec(&manifest)?,
        )?;
        Ok(())
    }

    #[test]
    fn a_complete_folder_opens_and_starts() -> Check {
        let dir = tempfile::tempdir()?;
        write(dir.path(), |_| {})?;
        let package = Package::open(dir.path())?;
        assert_eq!(package.title, "Kristal Avı");
        assert_eq!((package.models.len(), package.images.len()), (1, 0));
        let game = package.start()?;
        assert_eq!(game.round().map(|r| r.goal), Some(4));
        Ok(())
    }

    #[test]
    fn a_portable_scene_plays_the_same_and_leaves_private_parts_behind() -> Check {
        let dir = tempfile::tempdir()?;
        write(dir.path(), |_| {})?;
        let mut scene = Package::open(dir.path())?.scene;
        let coin = |name: &str, change: fn(&mut SceneEntity)| {
            let mut data = crate::course::coin(1, Some(9), true);
            data.name = name.into();
            change(&mut data);
            SceneOp::SpawnEntity {
                entity: EntityUid::generate(),
                data,
            }
        };
        let used = scene.resources().keys().next().copied();
        let mut unused = scene.resources().values().next().cloned().ok_or("none")?;
        unused.name = "Gizli taslak.gltf".into();
        unused.source = EntityUid::generate();
        let group = EntityUid::generate();
        scene.edit(&[
            SceneOp::Resource {
                id: EntityUid::generate(),
                value: Some(unused),
            },
            SceneOp::SpawnEntity {
                entity: group,
                data: SceneEntity {
                    name: "Ayşe'ye sürpriz".into(),
                    components: rengine_core::Components {
                        empty: true,
                        locked: true,
                        ..Default::default()
                    },
                    gameplay: None,
                    ..crate::course::coin(1, None, true)
                },
            },
            coin("Gizli altın", |d| d.components.hidden = true),
            coin(crate::character::MEADOW, |d| {
                d.gameplay = None;
                d.components.hidden = true;
                d.shape = Shape::Cylinder;
            }),
            coin("Şövalye: Merhaba!", |d| {
                d.gameplay = None;
                d.components.hud = true;
            }),
        ])?;
        scene.edit(&[SceneOp::Scene {
            command: SceneCommand::AlternateKeys(true),
        }])?;
        scene.edit(&[SceneOp::Scene {
            command: SceneCommand::New("Bitmemiş bölüm".into()),
        }])?;
        scene.open_startup()?;
        let copy = portable(&scene)?;
        let text = serde_json::to_string(&copy)?;
        for private in ["Gizli", "Ayşe", "Bitmemiş", "Oyuncu"] {
            assert!(!text.contains(private), "{private}");
        }
        assert!(text.contains("Şövalye: Merhaba!") && text.contains(crate::character::MEADOW));
        assert_eq!(copy.resources().keys().next().copied(), used);
        assert_eq!(copy.resources().len(), 1);
        assert_eq!(copy.entities().len(), scene.entities().len() - 1);
        assert!(copy.alternate_keys());
        assert_eq!(copy.lighting(), scene.lighting());
        // The same clicks lead to the same end.
        let play = |scene: &ProjectSnapshot| {
            let game = Game::new(scene, &[], None, |_| false)?;
            crate::trial::run(game, scene, || false)
        };
        let result = play(&copy)?;
        assert_eq!(result, play(&scene)?);
        assert_eq!((result.score, result.goal), (4, 4));
        Ok(())
    }

    #[test]
    fn missing_changed_and_foreign_files_are_named() -> Check {
        let dir = tempfile::tempdir()?;
        assert_eq!(
            Package::open(dir.path()).err(),
            Some(PackageError::Missing),
            "only the program was extracted"
        );
        type Change = fn(&mut Manifest);
        let asset = || PackageError::Asset("Işıklı Kristal.gltf".into());
        let cases: [(Change, PackageError); 5] = [
            (|m| m.format = 2, PackageError::Newer),
            (
                |m| m.assets.values_mut().for_each(|a| a.sha256 = "00".into()),
                asset(),
            ),
            (
                |m| {
                    m.assets
                        .values_mut()
                        .for_each(|a| a.file = "../game.json".into())
                },
                asset(),
            ),
            (
                |m| {
                    m.assets
                        .values_mut()
                        .for_each(|a| a.file = "missing.glb".into())
                },
                asset(),
            ),
            (|m| m.assets.clear(), PackageError::Damaged),
        ];
        for (change, error) in cases {
            let dir = tempfile::tempdir()?;
            write(dir.path(), change)?;
            assert_eq!(Package::open(dir.path()).err(), Some(error));
        }
        fs::create_dir_all(dir.path().join(DATA))?;
        fs::write(dir.path().join(DATA).join(MANIFEST), b"{\"format\":")?;
        assert_eq!(Package::open(dir.path()).err(), Some(PackageError::Damaged));
        Ok(())
    }
}

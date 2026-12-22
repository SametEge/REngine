//! Local scene documents and a separate, disposable list of shortcuts.
use crate::{EditorSession, game, interaction::Camera, starter};
use rengine_ai::provider::profiles::now;
use rengine_assets::Model;
use rengine_core::{EntityUid, Gameplay, ProjectSnapshot, Shape};
use rengine_ui::{
    Notice, Panels,
    hub::{Command, Recent, Score, Screen, Template, View},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "Could not write the file. Check the location, free space and permissions.";
const INVALID: &str =
    "The scene is damaged or not supported by this version. The file was not changed.";
const MISSING: &str = "Could not find the folder or scene.json. Choose the new location.";
const PINE_ID: Uuid = Uuid::from_u128(0x1caf0ff1_a996_43d6_b361_6ea418d634b7);
const MAX: usize = 16 << 20;

#[derive(Serialize, Deserialize, Clone)]
struct Asset {
    digest: [u8; 32],
    character: bool,
}
#[derive(Serialize, Deserialize)]
struct Document {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    id: Option<Uuid>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    assets: BTreeMap<EntityUid, Asset>,
    #[serde(default)]
    flames: Vec<EntityUid>,
    // A legacy snapshot already has these fields at the top level.
    #[serde(flatten)]
    scene: ProjectSnapshot,
}
#[derive(Default)]
pub(super) struct Projects {
    pub view: View,
    root: PathBuf,
    pub(super) folder: PathBuf,
    id: Uuid,
    saved: ProjectSnapshot,
    /// Revision for which `view.dirty` was last worked out.
    compared: Option<u64>,
    original: Option<[u8; 32]>,
    assets: BTreeMap<EntityUid, Asset>,
    closing: bool,
    pub exit: bool,
    pub reset_panels: bool,
}
pub(super) fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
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
pub(super) fn atomic(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let mut staged = NamedTempFile::new_in(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
    staged.write_all(bytes).map_err(|_| STORAGE)?;
    staged.as_file().sync_all().map_err(|_| STORAGE)?;
    if replace {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    }
    .map_err(|_| STORAGE)?;
    Ok(())
}
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.ends_with('.')
        && s.chars().count() <= 48
        && s.chars()
            .all(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(c))
}
fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn asset_path(folder: &Path, id: EntityUid) -> Result<PathBuf> {
    let name = serde_json::to_string(&id).map_err(|_| INVALID)?;
    Ok(folder
        .join("assets")
        .join(format!("{}.glb", name.trim_matches('"'))))
}
fn references(scene: &ProjectSnapshot) -> BTreeSet<EntityUid> {
    scene
        .all_objects()
        .filter_map(|d| match d.shape {
            Shape::Mesh(id) if !scene.resources().contains_key(&id) => Some(id),
            _ => None,
        })
        .collect()
}
fn legacy_id(bytes: &[u8]) -> Uuid {
    let mut id = [0; 16];
    id.copy_from_slice(&Sha256::digest(bytes)[..16]);
    Uuid::from_bytes(id)
}
impl Projects {
    fn index(&self) -> PathBuf {
        self.root.join("recent.json")
    }
    fn refresh(&mut self) {
        if self.index().exists() {
            match read(&self.index(), 256 << 10)
                .and_then(|b| serde_json::from_slice::<Vec<Recent>>(&b).map_err(|_| INVALID))
            {
                Ok(list) => self.view.recent = list,
                Err(_) => self.view.notice = Some(
                    "Could not read the list of recent projects. Open projects from their folders."
                        .into(),
                ),
            }
        }
        for row in &mut self.view.recent {
            row.missing = !row.folder.join("scene.json").is_file()
        }
    }
    fn remember(&mut self, row: Option<Recent>, id: Uuid) -> Result<()> {
        fs::create_dir_all(&self.root).map_err(|_| STORAGE)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("recent.lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|_| STORAGE)?;
        self.refresh();
        self.view
            .recent
            .retain(|v| v.id != id && row.as_ref().is_none_or(|r| r.folder != v.folder));
        if let Some(item) = row {
            self.view.recent.insert(0, item)
        }
        self.view.recent.truncate(40);
        let bytes = serde_json::to_vec(&self.view.recent).map_err(|_| STORAGE)?;
        atomic(&self.index(), &bytes, true)
    }
    fn touch(&mut self) {
        let row = Recent {
            id: self.id,
            folder: self.folder.clone(),
            name: self.view.title.clone(),
            opened: now(),
            missing: false,
        };
        if self.remember(Some(row), self.id).is_err() {
            self.view.notice =
                Some("Project opened. Could not save the list of recent projects.".into());
        }
    }
}

impl EditorSession {
    pub(super) fn start_projects(&mut self) {
        let Some(root) = self.studio.character_dir.as_deref().and_then(Path::parent) else {
            return;
        };
        self.files.root = root.to_owned();
        self.files.view.parent = root.join("Projeler");
        // Previous releases kept a single built-in workspace. Its private files
        // stay on this device, under the existing key, even after relocation.
        let pine = root.join("chat/pine-ridge.json").is_file()
            || root.join("settings/projects/pine-ridge.json").is_file();
        if pine && !self.files.index().exists() {
            let folder = self.files.view.parent.join("Pine Ridge");
            let migrate = || -> Result<()> {
                let bytes = serde_json::to_vec_pretty(&Document {
                    version: 1,
                    id: Some(PINE_ID),
                    name: "Pine Ridge".into(),
                    scene: self.project.clone(),
                    flames: self.flames.clone(),
                    assets: BTreeMap::new(),
                })
                .map_err(|_| STORAGE)?;
                fs::create_dir_all(&self.files.view.parent).map_err(|_| STORAGE)?;
                fs::create_dir(&folder).map_err(|_| STORAGE)?;
                atomic(&folder.join("scene.json"), &bytes, false)
            };
            let recent = Recent {
                id: PINE_ID,
                name: "Pine Ridge".into(),
                folder: folder.clone(),
                opened: now(),
                missing: false,
            };
            if migrate()
                .and_then(|()| self.files.remember(Some(recent), PINE_ID))
                .is_err()
            {
                self.files.view.notice =
                    Some("Could not add Pine Ridge. Existing files were kept.".into());
            }
        }
        self.files.view.screen = if pine
            || root.join("recent.json").exists()
            || root.join("settings/user.json").exists()
            || root.join("accounts/profiles.json").exists()
        {
            Screen::Center
        } else {
            Screen::Welcome
        };
        self.files.refresh();
        self.files.saved = self.project.clone();
        self.files.compared = None;
    }
    /// Whether the open work differs from the saved file. Undoing every edit leaves nothing to save.
    fn unsaved(&mut self) -> bool {
        let files = &mut self.files;
        let revision = self.project.revision();
        if files.compared != Some(revision) {
            files.compared = Some(revision);
            files.view.dirty = !self.project.same_content(&files.saved);
        }
        files.view.dirty
    }
    pub(super) fn sync_files(&mut self) {
        let playing = |id| self.live_transform(id).map(|t| (id, t));
        self.files.view.live_pose = self.dragged.or_else(|| self.selected.and_then(playing));
        let score = self.round().map(|r| Score {
            points: r.score,
            goal: r.goal,
            finish: r.finish,
            won: r.finished,
        });
        self.unsaved();
        let view = &mut self.files.view;
        view.score = score;
        view.fly = self.camera.fly;
        view.extra
            .retain(|id| self.project.entities().contains_key(id) && Some(*id) != self.selected);
        view.missing.retain(|id| {
            self.project.resources().contains_key(id)
                || self
                    .project
                    .all_objects()
                    .any(|d| d.shape == Shape::Mesh(*id))
                || self.history.references(*id)
        });
    }
    fn create(&mut self, name: &str, parent: PathBuf, template: Template, count: u8) -> Result<()> {
        let name = name.trim();
        if !valid_name(name) {
            return Err("Enter a project name of 1–48 characters without path characters.");
        }
        if !parent.is_absolute() {
            return Err("Choose a full folder path for the project.");
        }
        let mut flames = vec![];
        let scene = match template {
            Template::Empty => ProjectSnapshot::default(),
            Template::Course => game::build(count, self.turkish()).map_err(|_| INVALID)?,
            Template::Pine => {
                let p = starter::build().map_err(|_| INVALID)?;
                flames = p.flames;
                p.project
            }
        };
        let doc = Document {
            scene,
            name: name.into(),
            version: 1,
            id: Some(Uuid::new_v4()),
            assets: BTreeMap::new(),
            flames,
        };
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|_| STORAGE)?;
        fs::create_dir_all(&parent).map_err(|_| STORAGE)?;
        let folder = parent.join(name);
        fs::create_dir(&folder).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "A folder with this name already exists. Choose another name."
            } else {
                STORAGE
            }
        })?;
        atomic(&folder.join("scene.json"), &bytes, false)?;
        self.open_project(folder, None)
    }
    fn open_project(&mut self, path: PathBuf, expected: Option<Uuid>) -> Result<()> {
        let folder = if path.file_name().is_some_and(|s| s == "scene.json") && !path.is_dir() {
            path.parent().ok_or(MISSING)?.to_owned()
        } else {
            path
        };
        if !folder.is_absolute() {
            return Err("Choose the full path of the project folder.");
        }
        let bytes = read(&folder.join("scene.json"), MAX)?;
        let mut doc: Document = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        doc.scene.open_startup().map_err(|_| INVALID)?;
        if doc.version > 1
            || doc.scene.all_objects().count() > 50000
            || doc.assets.len() > 32
            || doc.flames.len() > 512
            || doc.version == 1 && (doc.id.is_none() || !valid_name(&doc.name))
        {
            return Err(INVALID);
        }
        let id = doc.id.unwrap_or_else(|| legacy_id(&bytes));
        if id.is_nil() || expected.is_some_and(|old| old != id) {
            return Err("This folder belongs to another project. Choose the correct location.");
        }
        let mut models = BTreeMap::new();
        let mut blobs = BTreeMap::new();
        let mut missing = vec![];
        let mut budget = 256 << 20;
        let mut decoded = 0;
        let refs = references(&doc.scene);
        if refs.len() > 32 {
            return Err(INVALID);
        }
        for asset in refs {
            let meta = doc.assets.get(&asset);
            let data = read(
                &asset_path(&folder, asset)?,
                budget.min(rengine_assets::MAX_GLB_BYTES),
            );
            let Ok(data) = data else {
                missing.push(asset);
                continue;
            };
            if meta.is_some_and(|a| a.digest != hash(&data)) {
                missing.push(asset);
                continue;
            }
            let model = if meta.is_some_and(|a| a.character) {
                Model::character_from_glb(&data)
            } else {
                Model::from_glb(&data)
            };
            let Ok(model) = model else {
                missing.push(asset);
                continue;
            };
            budget -= data.len();
            decoded += size_of_val(model.vertices())
                + model.skin_bytes()
                + size_of_val(model.indices())
                + model.textures().iter().map(|t| t.len()).sum::<usize>();
            if decoded > 512 << 20 {
                return Err("The 3D assets of this project exceed the memory limit.");
            }
            blobs.insert(asset, Arc::new(data));
            models.insert(asset, Arc::new(model));
        }
        self.library =
            crate::library::Library::load(&folder, &doc.scene, &mut models, &mut missing)?;
        self.files.view.attachment = None;
        self.files.view.thumbs = self.library.thumbs.clone();
        self.project = doc.scene;
        self.selected = self
            .project
            .entities()
            .iter()
            .find(|(_, d)| d.gameplay == Some(Gameplay::Player) || d.name == "Camp / Supply crate")
            .map(|(id, _)| *id);
        self.flames = doc.flames;
        self.history = Default::default();
        self.clipboard.clear();
        self.files.view.extra.clear();
        self.studio.models = models;
        self.studio.blobs = blobs;
        let key = if id == PINE_ID {
            "pine-ridge".to_owned()
        } else {
            id.to_string()
        };
        self.studio.switch_project(&key);
        self.grid = self.studio.view.settings.project.grid;
        self.camera = if game::Round::from_scene(&self.project).is_some() {
            Camera::course()
        } else {
            Camera::default()
        };
        self.files.view.title = if doc.name.is_empty() {
            folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            doc.name
        };
        self.files.assets = doc.assets;
        self.files.view.missing = missing;
        self.files.folder = folder;
        self.files.id = id;
        self.files.original = Some(Sha256::digest(&bytes).into());
        self.files.saved = self.project.clone();
        self.files.compared = None;
        self.files.view.screen = Screen::Editor;
        self.files.reset_panels = true;
        self.files.touch();
        self.message = None;
        Ok(())
    }
    fn save_project(&mut self) -> Result<()> {
        let f = &mut self.files;
        let scene = f.folder.join("scene.json");
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(f.folder.join(".edit.lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|_| STORAGE)?;
        if f.original != Some(Sha256::digest(read(&scene, MAX)?).into()) {
            return Err(
                "The scene changed on disk. Your open work is safe and the file was not overwritten.",
            );
        }
        self.library.save(&f.folder, &self.project)?;
        let mut assets = BTreeMap::new();
        let refs = references(&self.project);
        if refs.len() > 32 {
            return Err("One scene can use up to 32 different 3D assets.");
        }
        for asset in refs {
            if let Some(data) = self.studio.blobs.get(&asset) {
                let path = asset_path(&f.folder, asset)?;
                fs::create_dir_all(f.folder.join("assets")).map_err(|_| STORAGE)?;
                if path.exists() {
                    if &read(&path, rengine_assets::MAX_GLB_BYTES)? != data.as_ref() {
                        return Err("An asset changed on disk. It was not overwritten.");
                    }
                } else {
                    atomic(&path, data, false)?;
                }
                assets.insert(
                    asset,
                    Asset {
                        digest: hash(data),
                        character: self.studio.models.get(&asset).is_some_and(|m| m.playable()),
                    },
                );
            } else if let Some(meta) = f.assets.get(&asset) {
                assets.insert(asset, meta.clone());
            }
        }
        let doc = Document {
            version: 1,
            id: Some(f.id),
            name: f.view.title.clone(),
            assets,
            scene: self.project.clone(),
            flames: self.flames.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|_| STORAGE)?;
        if bytes.len() > MAX || doc.scene.all_objects().count() > 50000 || !valid_name(&doc.name) {
            return Err(INVALID);
        }
        atomic(&scene, &bytes, true)?;
        f.original = Some(Sha256::digest(&bytes).into());
        f.assets = doc.assets;
        f.saved = doc.scene;
        f.compared = None;
        self.message = Some(Notice::info("Project saved."));
        Ok(())
    }
    pub(super) fn request_exit(&mut self) -> bool {
        if self.files.view.screen == Screen::Confirm {
            return false;
        }
        if self.files.view.screen == Screen::Editor && self.unsaved() {
            if self.play.is_some() {
                let _ = self.action(rengine_ui::Action::TogglePlay);
            }
            self.files.closing = true;
            self.files.view.screen = Screen::Confirm;
            false
        } else {
            true
        }
    }
    pub(super) fn project_command(&mut self, cmd: Command, panels: &mut Panels) {
        self.files.view.notice = None;
        if let Err(msg) = self.transition(cmd) {
            self.files.view.notice = Some(msg.into());
            self.message = Some(Notice::error(msg));
        }
        if std::mem::take(&mut self.files.reset_panels) {
            panels.switch_workspace(self.files.id)
        }
        self.sync_files();
    }
    fn transition(&mut self, cmd: Command) -> Result<()> {
        let screen = self.files.view.screen;
        if (self.studio.active() || self.play.is_some())
            && !matches!(cmd, Command::Cancel | Command::Leave(_))
        {
            return Err("Stop Play or finish the current request first.");
        }
        match (screen, cmd) {
            (Screen::Welcome, Command::Continue) => {
                if self.files.remember(None, Uuid::nil()).is_err() {
                    self.files.view.notice = Some("Could not save the start preference.".into());
                }
                self.files.view.screen = Screen::Center;
            }
            (Screen::Center, Command::Create(name, parent, template, count)) => {
                self.create(&name, parent, template, count)?
            }
            (Screen::Center, Command::Open(path, id)) => self.open_project(path, id)?,
            (Screen::Center, Command::Remove(id)) => self.files.remember(None, id)?,
            (Screen::Editor, Command::Save) => self.save_project()?,
            (Screen::Editor, Command::Center) => {
                self.files.closing = false;
                self.files.view.screen = if self.unsaved() {
                    Screen::Confirm
                } else {
                    self.files.refresh();
                    Screen::Center
                };
            }
            (Screen::Confirm, Command::Leave(save)) => {
                if save {
                    self.save_project()?
                }
                if self.files.closing {
                    self.files.exit = true
                } else {
                    self.files.refresh();
                    self.files.view.screen = Screen::Center;
                }
            }
            (Screen::Confirm, Command::Cancel) => {
                self.files.closing = false;
                self.files.view.screen = Screen::Editor;
            }
            _ => return Err("This action is not available right now."),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

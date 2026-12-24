//! Local scene documents and a separate, disposable list of shortcuts.
use crate::{EditorSession, game, interaction::Camera, starter};
use rengine_ai::provider::profiles::now;
use rengine_assets::Model;
use rengine_core::{EntityUid, Gameplay, ProjectSnapshot, Shape};
pub(super) use rengine_game::project::read;
use rengine_game::project::{
    Asset, Document, INVALID, MAX_SCENE, MISSING, Result, SCENE, digest, model_path, models,
    valid_name,
};
use rengine_ui::{
    Notice, Panels,
    hub::{Command, Recent, Score, Screen, Template, View},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const STORAGE: &str = "Could not write the file. Check the location, free space and permissions.";
const UNSAVED: &str = "Settings and chats are not saved. Check free space and permissions.";
const PINE_ID: Uuid = Uuid::from_u128(0x1caf0ff1_a996_43d6_b361_6ea418d634b7);

#[derive(Default)]
pub(super) struct Projects {
    pub view: View,
    root: PathBuf,
    pub(super) folder: PathBuf,
    pub(super) id: Uuid,
    pub(super) saved: ProjectSnapshot,
    /// Revision for which `view.dirty` was last worked out.
    compared: Option<u64>,
    original: Option<[u8; 32]>,
    assets: BTreeMap<EntityUid, Asset>,
    closing: bool,
    /// Project named outside the window, waiting for the answer about unsaved work.
    next: Option<PathBuf>,
    pub exit: bool,
    pub reset_panels: bool,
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
/// Folder of a project that can be read. The caller keeps its open work if this fails.
fn readable(path: &Path) -> Result<PathBuf> {
    let folder = if path.file_name().is_some_and(|s| s == SCENE) && !path.is_dir() {
        path.parent().ok_or(MISSING)?
    } else {
        path
    };
    if !folder.is_absolute() {
        return Err("Choose the full path of the project folder.");
    }
    Document::parse(&read(&folder.join(SCENE), MAX_SCENE)?)?;
    Ok(folder.to_owned())
}
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}
fn references(scene: &ProjectSnapshot) -> BTreeSet<EntityUid> {
    models(scene, scene.all_objects())
}
fn legacy_id(bytes: &[u8]) -> Uuid {
    let mut id = [0; 16];
    id.copy_from_slice(&digest(bytes)[..16]);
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
            row.missing = !row.folder.join(SCENE).is_file()
        }
    }
    /// Whether settings and shortcuts can be stored at all.
    fn writable(&self) -> bool {
        fs::create_dir_all(&self.root).is_ok() && tempfile::tempfile_in(&self.root).is_ok()
    }
    fn remember(&mut self, row: Option<Recent>, id: Uuid) -> Result<()> {
        if self.root.as_os_str().is_empty() {
            // Without a profile the list would land in the folder of the start.
            return Err(STORAGE);
        }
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
            self.files.view.screen = Screen::Center;
            self.files.view.notice =
                Some("Could not find your user folder. Settings and chats are not saved.".into());
            return;
        };
        self.files.root = root.to_owned();
        self.room = crate::room::Room::open(root);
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
                atomic(&folder.join(SCENE), &bytes, false)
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
        if self.files.view.notice.is_none() && !self.files.writable() {
            let folder = self.files.root.display();
            self.files.view.notice = Some(format!("Could not write to {folder} · {UNSAVED}"));
        }
        self.files.saved = self.project.clone();
        self.files.compared = None;
    }
    /// Whether the open work differs from the saved file. Undoing every edit leaves nothing to save.
    pub(super) fn unsaved(&mut self) -> bool {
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
                || self.room.references(*id)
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
        let mut scene = match template {
            Template::Empty => ProjectSnapshot::default(),
            Template::Course => game::build(count, self.turkish()).map_err(|_| INVALID)?,
            Template::Pine => {
                let p = starter::build().map_err(|_| INVALID)?;
                flames = p.flames;
                p.project
            }
        };
        if !self.turkish() {
            scene.name_only_scene("Main").map_err(|_| INVALID)?;
        }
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
        atomic(&folder.join(SCENE), &bytes, false)?;
        self.open_project(folder, None)
    }
    pub(super) fn open_project(&mut self, path: PathBuf, expected: Option<Uuid>) -> Result<()> {
        let folder = if path.file_name().is_some_and(|s| s == SCENE) && !path.is_dir() {
            path.parent().ok_or(MISSING)?.to_owned()
        } else {
            path
        };
        if !folder.is_absolute() {
            return Err("Choose the full path of the project folder.");
        }
        let bytes = read(&folder.join(SCENE), MAX_SCENE)?;
        let doc = Document::parse(&bytes)?;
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
                &model_path(&folder, asset),
                budget.min(rengine_assets::MAX_GLB_BYTES),
            );
            let Ok(data) = data else {
                missing.push(asset);
                continue;
            };
            if meta.is_some_and(|a| a.digest != digest(&data)) {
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
        let files = &mut self.files;
        self.export.open(&mut files.view.export, &files.root, &key);
        self.load_skills(&key);
        self.grid = self.studio.view.settings.project.grid;
        self.camera = if game::Round::from_scene(&self.project).is_some() {
            Camera::at(rengine_game::View::course())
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
        self.files.original = Some(digest(&bytes));
        self.files.saved = self.project.clone();
        self.files.compared = None;
        self.files.view.screen = Screen::Editor;
        self.files.reset_panels = true;
        self.room.moved();
        self.files.touch();
        self.message = None;
        Ok(())
    }
    pub(super) fn save_project(&mut self) -> Result<()> {
        self.room.can_save()?;
        let f = &mut self.files;
        let scene = f.folder.join(SCENE);
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(f.folder.join(".edit.lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|_| STORAGE)?;
        if f.original != Some(digest(&read(&scene, MAX_SCENE)?)) {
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
                let path = model_path(&f.folder, asset);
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
                        digest: digest(data),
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
        if bytes.len() > MAX_SCENE
            || doc.scene.all_objects().count() > 50000
            || !valid_name(&doc.name)
        {
            return Err(INVALID);
        }
        atomic(&scene, &bytes, true)?;
        if !doc.scene.same_content(&f.saved) {
            // The edits of a room can be new and saved within one frame.
            self.export.outdate(&mut f.view.export);
        }
        f.original = Some(digest(&bytes));
        f.assets = doc.assets;
        f.saved = doc.scene;
        f.compared = None;
        self.room.saved(&f.saved);
        self.message = Some(Notice::info("Project saved."));
        Ok(())
    }
    pub(super) fn request_exit(&mut self) -> bool {
        if self.files.view.screen == Screen::Confirm {
            return false;
        }
        self.keep_copy();
        if self.files.view.screen == Screen::Editor && (self.unsaved() || self.room.guests()) {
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
        // The question about unsaved work keeps a project from outside waiting.
        if self.files.view.screen != Screen::Confirm
            && let Some(path) = self.files.next.take()
            && self.files.view.screen == Screen::Center
        {
            self.open_outside(&path, panels);
        }
        self.settle_panels(panels);
        self.sync_files();
    }
    /// Give another project its own drafts and an empty search. Returns true for a new one.
    pub(super) fn settle_panels(&mut self, panels: &mut Panels) -> bool {
        let moved = std::mem::take(&mut self.files.reset_panels);
        if moved {
            panels.switch_workspace(self.files.id)
        }
        moved
    }
    /// Open a project named on the command line or by a later start.
    pub(super) fn open_outside(&mut self, path: &Path, panels: &mut Panels) {
        self.files.view.notice = None;
        if let Err(reason) = self.arrive(path) {
            let text = format!("Could not open {} · {reason}", path.display());
            self.files.view.notice = Some(text.clone());
            self.message = Some(Notice::error(text));
        }
        self.settle_panels(panels);
        self.sync_files();
    }
    fn arrive(&mut self, path: &Path) -> Result<()> {
        let folder = readable(path)?;
        match self.files.view.screen {
            Screen::Editor if same_folder(&folder, &self.files.folder) => return Ok(()),
            // Its window is in front, so the person cannot have meant to end it.
            Screen::Editor if self.export.exporting() => {
                return Err(crate::export::RUNNING);
            }
            Screen::Editor => self.transition(Command::Center)?,
            Screen::Welcome => self.transition(Command::Continue)?,
            // The open question leads to this project now, even if it was about closing.
            Screen::Confirm => self.files.closing = false,
            Screen::Center => {}
        }
        if self.files.view.screen == Screen::Confirm {
            self.files.next = Some(folder);
            return Ok(());
        }
        self.transition(Command::Open(folder, None))
    }
    fn transition(&mut self, cmd: Command) -> Result<()> {
        let screen = self.files.view.screen;
        if (self.studio.active() || self.play.is_some())
            && !matches!(cmd, Command::Cancel | Command::Leave(_))
        {
            return Err("Stop Play or finish the current request first.");
        }
        // A room follows the window between two frames. A project that opens in the same step
        // must not get there first.
        if screen == Screen::Center
            && matches!(cmd, Command::Create(..) | Command::Open(..))
            && self.room.shared()
        {
            self.part_room(None);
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
                self.keep_copy();
                self.files.view.screen = if self.unsaved() || self.room.guests() {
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

//! Immutable local sources. Neither paths nor file contents enter provider requests.
use crate::{
    EditorSession,
    projects::{atomic, read},
};
use base64::Engine;
use egui::ColorImage;
use glam::{Quat, Vec3};
use rengine_assets::{MAX_GLB_BYTES, Model};
use rengine_core::{
    EntityUid as Id, Kind, ProjectSnapshot, Resource, SceneEntity, SceneError, SceneOp, Shape,
    Transform,
};
use rengine_ui::Notice;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
};
mod thumbnail;
type Result<T> = std::result::Result<T, &'static str>;
/// The scene can refuse a finished import with its own message.
type Placed<T> = std::result::Result<T, Cow<'static, str>>;
pub(super) const FORMAT: &str = "Choose a GLB, glTF with embedded data, PNG, JPEG or PCM WAV file. Export other models from Blender as glTF Binary (.glb).";
pub(super) const FOLDER: &str = "Drop the files inside the folder instead of the folder.";
pub(super) const NEEDS_OBJECT: &str = "Drop a texture or sound onto an object.";
const BAD: &str = "The file is damaged or refers to other files. Embed textures and buffers, then export it as GLB.";
const LIMIT: &str = "Import limit reached (64 MiB per file, 256 MiB in total, 32 assets, 4096 px).";
/// Files accepted from one drop.
pub(super) const QUEUE: usize = 32;
#[derive(Clone, Copy)]
pub(super) enum Target {
    Files,
    Chat,
    Scene([f32; 3], Option<Id>),
}
type Image = (u32, u32, Vec<u8>);
struct Decoded {
    data: Vec<u8>,
    kind: Kind,
    model: Option<Arc<Model>>,
    image: Option<Image>,
    clip: Option<rengine_audio::LocalClip>,
    thumb: ColorImage,
    digest: [u8; 32],
}
struct Job {
    target: Target,
    replace: Option<Id>,
    rx: mpsc::Receiver<(String, Result<Decoded>)>,
    progress: Arc<AtomicU8>,
    /// Named scene that received the drop.
    scene: String,
}
/// Outcome of files that were dropped together or while another import was running.
#[derive(Default)]
struct Batch {
    added: usize,
    last: Option<Notice>,
    failed: Vec<String>,
    reason: Cow<'static, str>,
}
impl Batch {
    fn notice(self) -> Option<Notice> {
        let Some(first) = self.failed.first() else {
            return match self.added {
                0 | 1 => self.last,
                n => Some(Notice::info(format!("Added {n} files to the project."))),
            };
        };
        let mut names = first.clone();
        for name in self.failed.iter().skip(1).take(2) {
            names.push_str(", ");
            names.push_str(name);
        }
        if self.failed.len() > 3 {
            names.push_str(&format!(" +{}", self.failed.len() - 3));
        }
        let reason = self.reason;
        Some(Notice::error(format!(
            "Could not import {names} · {reason}"
        )))
    }
}
#[derive(Default)]
pub(super) struct Library {
    pub sources: BTreeMap<Id, Vec<u8>>,
    pub images: BTreeMap<Id, Image>,
    pub clips: BTreeMap<Id, rengine_audio::LocalClip>,
    pub thumbs: BTreeMap<Id, ColorImage>,
    job: Option<Job>,
    queue: VecDeque<(PathBuf, Target)>,
    batch: Batch,
    memory: BTreeMap<Id, usize>,
}
const CANCELLED: u8 = u8::MAX;
/// The system file dialog is still open.
const CHOOSING: u8 = u8::MAX - 1;

/// Kind of a file by its extension. The decoder checks the content later.
pub(super) fn kind_of(path: &Path) -> Result<Kind> {
    let extension = path.extension().and_then(|e| e.to_str());
    match extension.unwrap_or_default().to_ascii_lowercase().as_str() {
        "glb" | "gltf" => Ok(Kind::Model),
        "png" | "jpg" | "jpeg" => Ok(Kind::Texture),
        "wav" => Ok(Kind::Audio),
        _ if path.is_dir() => Err(FOLDER),
        _ => Err(FORMAT),
    }
}
fn read_source(path: &Path, progress: &AtomicU8) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).map_err(|_| BAD)?;
    if !metadata.is_file() || metadata.len() > MAX_GLB_BYTES as u64 {
        return Err(LIMIT);
    }
    let len = metadata.len() as usize;
    let mut f = fs::File::open(path).map_err(|_| BAD)?;
    let mut data = Vec::with_capacity(len);
    let mut buf = vec![0u8; 256 << 10];
    loop {
        if progress.load(Ordering::Relaxed) == CANCELLED {
            return Err("Import canceled.");
        }
        let n = f.read(&mut buf).map_err(|_| BAD)?;
        if n == 0 {
            break;
        }
        if data.len() + n > len {
            return Err(BAD);
        }
        data.extend_from_slice(&buf[..n]);
        // A late read cannot overwrite cancellation.
        progress.fetch_max((data.len() * 100 / len) as u8, Ordering::Relaxed);
    }
    if data.len() != len {
        return Err(BAD);
    }
    Ok(data)
}

fn embedded(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let buffers = doc["buffers"].as_array_mut().ok_or(BAD)?;
    if buffers.len() != 1 {
        return Err(BAD);
    }
    let uri = buffers[0]
        .as_object_mut()
        .ok_or(BAD)?
        .remove("uri")
        .ok_or(BAD)?;
    let mut bin = base64::engine::general_purpose::STANDARD
        .decode(
            uri.as_str()
                .and_then(|u| {
                    u.strip_prefix("data:application/octet-stream;base64,")
                        .or_else(|| u.strip_prefix("data:application/gltf-buffer;base64,"))
                })
                .ok_or(BAD)?,
        )
        .map_err(|_| BAD)?;
    let mut json = serde_json::to_vec(&doc).map_err(|_| BAD)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let len = json.len() + bin.len() + 28;
    if len > MAX_GLB_BYTES {
        return Err(LIMIT);
    }
    let mut out = b"glTF".to_vec();
    for n in [2, len as u32, json.len() as u32, 0x4e4f534a] {
        out.extend(n.to_le_bytes());
    }
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    Ok(out)
}
fn decode(data: Vec<u8>) -> Result<Decoded> {
    if data.len() > MAX_GLB_BYTES {
        return Err(LIMIT);
    }
    let mut model = None;
    let mut image = None;
    let mut clip = None;
    let kind;
    let thumb;
    if data.starts_with(b"glTF") || data.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{') {
        let converted;
        let src = if data.starts_with(b"glTF") {
            &data
        } else {
            converted = embedded(&data)?;
            &converted
        };
        let mesh = Model::from_glb(src).map_err(|_| BAD)?;
        thumb = thumbnail::model(&mesh);
        model = Some(Arc::new(mesh));
        kind = Kind::Model;
    } else if data.starts_with(b"RIFF") {
        if data.len() < 44
            || &data[8..16] != b"WAVEfmt "
            || data[20..22] != [1, 0]
            || !matches!(data[22..24], [1 | 2, 0])
            || data[34..36] != [16, 0]
            || &data[36..40] != b"data"
            || u32::from_le_bytes(data[40..44].try_into().map_err(|_| BAD)?) as usize
                != data.len() - 44
        {
            return Err("Use a 16-bit PCM WAV file.");
        }
        let rate = u32::from_le_bytes(data[24..28].try_into().map_err(|_| BAD)?);
        let align = usize::from(data[22]) * 2;
        if !(8000..=192000).contains(&rate)
            || data.len() <= 44
            || data.len() > 16 << 20
            || !(data.len() - 44).is_multiple_of(align)
            || data[32..34] != (align as u16).to_le_bytes()
            || data[28..32] != (rate * align as u32).to_le_bytes()
            || data[16..20] != 16u32.to_le_bytes()
            || data[4..8] != ((data.len() - 8) as u32).to_le_bytes()
        {
            return Err("Use a 16-bit PCM WAV file with 8–192 kHz and up to 16 MiB.");
        }
        thumb = thumbnail::waveform(&data[44..]);
        clip =
            Some(rengine_audio::LocalClip::decode(&data).ok_or("Could not decode the WAV file.")?);
        kind = Kind::Audio;
    } else {
        let format = image::guess_format(&data).map_err(|_| FORMAT)?;
        if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
            return Err(FORMAT);
        }
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&data), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(100 << 20);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .map_err(|_| "The image is damaged or larger than 4096 pixels.")?;
        thumb = thumbnail::texture(&decoded);
        image = Some((
            decoded.width(),
            decoded.height(),
            decoded.into_rgba8().into_raw(),
        ));
        kind = Kind::Texture;
    }
    let digest = Sha256::digest(&data).into();
    Ok(Decoded {
        data,
        kind,
        model,
        image,
        clip,
        thumb,
        digest,
    })
}
fn path(dir: &Path, id: Id) -> Result<PathBuf> {
    Ok(dir.join("assets").join(format!(
        "{}.source",
        serde_json::to_string(&id)
            .map_err(|_| BAD)?
            .trim_matches('"')
    )))
}
impl Library {
    pub fn remove(&mut self, id: Id) {
        self.sources.remove(&id);
        self.images.remove(&id);
        self.clips.remove(&id);
        self.thumbs.remove(&id);
        self.memory.remove(&id);
    }
    fn insert(&mut self, id: Id, d: Decoded, models: &mut BTreeMap<Id, Arc<Model>>) -> Result<()> {
        let memory = d.clip.as_ref().map_or(0, |_| d.data.len() * 4)
            + d.image.as_ref().map_or(0, |i| i.2.len())
            + d.model.as_ref().map_or(0, |m| {
                size_of_val(m.vertices())
                    + size_of_val(m.indices())
                    + m.textures().iter().map(|t| t.len()).sum::<usize>()
            });
        if self.memory.values().sum::<usize>() + memory > 512 << 20
            || self.sources.values().map(Vec::len).sum::<usize>() + d.data.len() > 256 << 20
        {
            return Err(LIMIT);
        }
        self.memory.insert(id, memory);
        if let Some(m) = d.model {
            models.insert(id, m);
        }
        if let Some(i) = d.image {
            self.images.insert(id, i);
        }
        if let Some(clip) = d.clip {
            self.clips.insert(id, clip);
        }
        self.sources.insert(id, d.data);
        self.thumbs.insert(id, d.thumb);
        Ok(())
    }
    pub fn load(
        dir: &Path,
        scene: &ProjectSnapshot,
        models: &mut BTreeMap<Id, Arc<Model>>,
        missing: &mut Vec<Id>,
    ) -> Result<Self> {
        let mut lib = Self::default();
        for (&id, r) in scene.resources() {
            let decoded = read(&path(dir, r.source)?, MAX_GLB_BYTES).and_then(decode);
            match decoded {
                Ok(d) if d.kind == r.kind && d.digest == r.digest => {
                    lib.insert(r.source, d, models)?
                }
                _ => missing.push(id),
            }
        }
        Ok(lib)
    }
    pub fn save(&self, dir: &Path, scene: &ProjectSnapshot) -> Result<()> {
        if scene.resources().is_empty() {
            return Ok(());
        }
        let folder = dir.join("assets");
        fs::create_dir_all(&folder).map_err(|_| BAD)?;
        if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            return Err(BAD);
        }
        for r in scene.resources().values() {
            let Some(data) = self.sources.get(&r.source) else {
                continue;
            };
            let file = path(dir, r.source)?;
            if file.exists() {
                if &read(&file, MAX_GLB_BYTES)? != data {
                    return Err("An asset changed on disk. It was not overwritten.");
                }
            } else {
                atomic(&file, data, false)?;
            }
        }
        Ok(())
    }
}
impl EditorSession {
    /// Read and decode one file on a worker thread. Without a path, ask for it in the
    /// system dialog first. A file dropped during an import waits for its turn.
    pub(super) fn begin_import(
        &mut self,
        path: Option<PathBuf>,
        target: Target,
        replace: Option<Id>,
    ) {
        if self.library.job.is_some() {
            match path {
                Some(path) if self.library.queue.len() < QUEUE => {
                    self.library.queue.push_back((path, target));
                    self.files.view.waiting = self.library.queue.len();
                }
                _ => self.message = Some(Notice::error("An import is still running.")),
            }
            return;
        }
        self.forget_unused_sources();
        let (tx, rx) = mpsc::sync_channel(1);
        let choosing = path.is_none();
        let progress = Arc::new(AtomicU8::new(if choosing { CHOOSING } else { 0 }));
        self.library.job = Some(Job {
            rx,
            target,
            replace,
            progress: progress.clone(),
            scene: self.project.active_scene().to_owned(),
        });
        // The event loop keeps drawing from this frame on, even without the focus.
        let view = &mut self.files.view;
        view.importing = true;
        view.choosing = choosing;
        view.progress = 0;

        #[cfg(windows)]
        let dialog = choosing.then(|| {
            let dialog = rfd::FileDialog::new().add_filter(
                rengine_ui::localize("3D · Texture · Sound", self.turkish()),
                &["glb", "gltf", "png", "jpg", "jpeg", "wav"],
            );
            // An owned dialog cannot get lost behind the editor.
            match &self.window {
                Some(window) => dialog.set_parent(window.as_ref()),
                None => dialog,
            }
        });
        std::thread::spawn(move || {
            #[cfg(windows)]
            let path = path.or_else(|| dialog?.pick_file());
            let Some(path) = path else { return };
            // Keep a cancellation that arrived while the dialog was open.
            let _ = progress.compare_exchange(CHOOSING, 0, Ordering::Relaxed, Ordering::Relaxed);
            let load = || {
                kind_of(&path)?;
                decode(read_source(&path, &progress)?)
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let _ = tx.send((name.into_owned(), load()));
        });
    }

    /// Stop at once. The worker notices on its next read and its result has no receiver.
    pub(super) fn cancel_import(&mut self) {
        let Some(job) = self.library.job.take() else {
            return;
        };
        job.progress.store(CANCELLED, Ordering::Relaxed);
        self.library.queue.clear();
        self.library.batch = Batch::default();
        self.files.view.importing = false;
        self.files.view.waiting = 0;
        self.message = Some(Notice::info("Import canceled."));
    }

    /// Drop decoded files that neither the project nor its history can show again.
    fn forget_unused_sources(&mut self) {
        let unused = self
            .library
            .sources
            .keys()
            .copied()
            .filter(|key| {
                !self.project.resources().values().any(|r| r.source == *key)
                    && !self.history.retains_source(*key)
            })
            .collect::<Vec<_>>();
        for key in unused {
            self.library.remove(key);
            self.studio.models.remove(&key);
            self.files.view.thumbs.remove(&key);
        }
    }

    pub(super) fn poll_import(&mut self) {
        let view = &mut self.files.view;
        view.tools = (self.camera.tool, self.camera.local, self.camera.snap);
        view.attachment = view
            .attachment
            .filter(|id| self.project.resources().contains_key(id));
        let state = self
            .library
            .job
            .as_ref()
            .map(|j| j.progress.load(Ordering::Relaxed));
        view.importing = state.is_some();
        view.choosing = state == Some(CHOOSING);
        view.progress = state.filter(|p| *p <= 100).unwrap_or_default();
        view.waiting = self.library.queue.len();
        let Some(job) = self.library.job.take() else {
            return;
        };
        match job.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                self.library.job = Some(job);
                return;
            }
            // The file dialog was closed without a choice.
            Err(mpsc::TryRecvError::Disconnected) => {}
            Ok((name, result)) => self.finish_import(&job, name, result),
        }
        if let Some((path, target)) = self.library.queue.pop_front() {
            self.begin_import(Some(path), target, None);
        } else if let Some(notice) = std::mem::take(&mut self.library.batch).notice() {
            self.message = Some(notice);
        }
    }

    fn finish_import(&mut self, job: &Job, name: String, result: Result<Decoded>) {
        let editing = self.play.is_none()
            && !self.studio.active()
            && self.files.view.screen == rengine_ui::hub::Screen::Editor;
        let moved =
            matches!(job.target, Target::Scene(..)) && self.project.active_scene() != job.scene;
        let result = if !editing {
            Err("Import stopped. Try again in edit mode.".into())
        } else if moved {
            Err("The scene changed during the import. Drop the file again.".into())
        } else {
            result
                .map_err(Cow::from)
                .and_then(|d| self.publish(&name, d, job.target, job.replace))
        };
        let batch = &mut self.library.batch;
        match result {
            Ok(notice) => {
                batch.added += 1;
                batch.last = Some(notice);
            }
            Err(reason) => {
                batch.failed.push(name);
                batch.reason = reason;
            }
        }
    }

    fn publish(
        &mut self,
        name: &str,
        d: Decoded,
        target: Target,
        replace: Option<Id>,
    ) -> Placed<Notice> {
        let catalog = self.project.resources();
        let repeated = catalog
            .iter()
            .find(|(_, v)| v.digest == d.digest)
            .map(|(&id, _)| id);
        if replace.is_none()
            && let Some(id) = repeated
        {
            return self.place(id, target);
        }
        if replace.is_none() && catalog.len() >= 32 {
            return Err(LIMIT.into());
        }
        let id = replace.unwrap_or_else(Id::generate);
        let source = Id::generate();
        let mut res = if let Some(key) = replace {
            catalog.get(&key).ok_or(BAD)?.clone()
        } else {
            let mut n = 1;
            let mut unique = name.to_owned();
            while catalog
                .values()
                .any(|r| r.name.to_lowercase() == unique.to_lowercase())
            {
                n += 1;
                unique = format!("{n} · {name}");
            }
            Resource {
                source,
                digest: d.digest,
                kind: d.kind,
                name: unique,
                scale: 1.,
                z_up: false,
                preserve_tint: false,
                looped: false,
                gain_db: 0,
            }
        };
        if res.kind != d.kind {
            return Err("Choose a file of the same type.".into());
        }
        if res.name.len() > 192 {
            return Err("The file name is too long.".into());
        }
        res.source = source;
        res.digest = d.digest;
        self.library.insert(source, d, &mut self.studio.models)?;

        let mut ops = vec![SceneOp::Resource {
            id,
            value: Some(res.clone()),
        }];
        let result = (|| {
            if let Target::Scene(point, pick) = target {
                ops.push(self.placement(id, &res, point, pick)?);
            }
            self.commit_import(ops)
        })();
        if let Err(message) = result {
            self.library.remove(source);
            self.studio.models.remove(&source);
            return Err(message);
        }
        self.files.view.thumbs = self.library.thumbs.clone();
        self.files.view.missing.retain(|k| *k != id);
        if matches!(target, Target::Chat) {
            self.files.view.attachment = Some(id);
        }
        Ok(if replace.is_some() {
            Notice::info(format!("Updated {} everywhere it is used.", res.name))
        } else {
            placed(&res, target, "Added {} to the project.")
        })
    }
    fn commit_import(&mut self, ops: Vec<SceneOp>) -> Placed<()> {
        let selection = match ops.last() {
            Some(SceneOp::SpawnEntity { entity, .. } | SceneOp::Replace { entity, .. }) => {
                Some(*entity)
            }
            _ => None,
        };
        self.history
            .commit(&mut self.project, self.selected, ops)
            .map_err(|e| e.to_string())?;
        if let Some(key) = selection {
            self.selected = Some(key);
            self.files.view.extra.clear();
        }
        Ok(())
    }
    pub(super) fn preview_transform(&self, id: Id, point: [f32; 3]) -> Option<Transform> {
        let r = self.project.resources().get(&id)?;
        match self.placement(id, r, point, None).ok()? {
            SceneOp::SpawnEntity { data, .. } => Some(data.transform),
            _ => None,
        }
    }
    fn placement(
        &self,
        id: Id,
        r: &Resource,
        point: [f32; 3],
        pick: Option<Id>,
    ) -> Placed<SceneOp> {
        if matches!(r.kind, Kind::Texture | Kind::Audio) {
            let entity = pick.ok_or(NEEDS_OBJECT)?;
            let data = self.project.entities().get(&entity);
            let mut data = data
                .ok_or_else(|| SceneError::MissingEntity.to_string())?
                .clone();
            if data.components.locked {
                return Err("The object is locked.".into());
            }
            if r.kind == Kind::Audio {
                data.components.sound = Some(id);
            } else {
                data.components.texture = Some(id);
                if !r.preserve_tint {
                    data.color = [1.; 3];
                }
            }
            return Ok(SceneOp::Replace { entity, data });
        }
        let mesh = self
            .studio
            .models
            .get(&r.source)
            .ok_or("This model is missing. Import it again.")?;
        let size = Vec3::from(mesh.size()) * r.scale;
        let scale = size.clamp(Vec3::splat(0.001), Vec3::splat(1000.));
        let mut pos = Vec3::from(point);
        if self.camera.snap {
            pos.x = (pos.x * 4.).round() / 4.;
            pos.z = (pos.z * 4.).round() / 4.;
        }
        pos.y += 0.5 * if r.z_up { scale.z } else { scale.y };
        let rotation = if r.z_up {
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        } else {
            Quat::IDENTITY
        };
        let data = SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: self.free_name(&object_name(&r.name)),
            shape: Shape::Mesh(id),
            color: [1.; 3],
            transform: Transform {
                translation: pos.to_array(),
                rotation: rotation.to_array(),
                scale: scale.to_array(),
            },
        };
        Ok(SceneOp::SpawnEntity {
            entity: Id::generate(),
            data,
        })
    }
    /// Use a catalog entry at a drop target and report the outcome.
    pub(super) fn use_resource(&mut self, id: Id, target: Target) {
        self.message = Some(match self.place(id, target) {
            Ok(notice) => notice,
            Err(reason) => Notice::error(reason),
        });
    }
    fn place(&mut self, id: Id, target: Target) -> Placed<Notice> {
        let res = self.project.resources().get(&id).ok_or(BAD)?.clone();
        match target {
            Target::Files => {}
            Target::Chat => self.files.view.attachment = Some(id),
            Target::Scene(point, pick) => {
                let op = self.placement(id, &res, point, pick)?;
                self.commit_import(vec![op])?;
            }
        }
        Ok(placed(&res, target, "{} is already in the project."))
    }
    /// Free place for a model added from a menu, next to its other copies.
    pub(super) fn open_spot(&self, id: Id) -> [f32; 3] {
        let copies: Vec<_> = self
            .project
            .entities()
            .values()
            .filter(|d| d.shape == Shape::Mesh(id))
            .map(|d| d.transform)
            .collect();
        let width = self
            .preview_transform(id, [0.; 3])
            .map_or(1., |t| t.scale[0]);
        let free = |x: f32| {
            copies.iter().all(|t| {
                let reach = 0.5 * (t.scale[0] + width);
                (t.translation[0] - x).abs() >= reach || t.translation[2].abs() >= reach
            })
        };
        let step = (width * 1.25).max(0.5);
        (0..64)
            .map(|n: i32| step * ((n + 1) / 2 * if n % 2 == 1 { 1 } else { -1 }) as f32)
            .find(|x| free(*x))
            .map_or([0.; 3], |x| [x, 0., 0.])
    }
    pub(super) fn local_intent(&mut self, text: &str) {
        if self.studio.active() {
            return;
        }
        let Some(id) = self.files.view.attachment else {
            return;
        };
        let text = text.replace('İ', "i").to_lowercase();
        let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
        let Some(r) = self.project.resources().get(&id).cloned() else {
            return;
        };
        let result = if says(&["küçült", "shrink"]) {
            self.shrink(id)
        } else if match r.kind {
            Kind::Model => says(&["yere koy", "yerleştir", "place"]),
            Kind::Texture => says(&["doku uygula", "texture"]),
            Kind::Audio => false,
        } {
            self.placement(id, &r, self.open_spot(id), self.selected)
                .map(|op| (op, format!("Local preview · {}", r.name)))
        } else {
            Err(
                "Write “place it”, “shrink it” or “apply texture”. The file stays on this computer."
                    .into(),
            )
        };
        let result = result.and_then(|(op, title)| Ok(self.local_preview(vec![op], title)?));
        self.local_review = result.is_ok();
        self.message = result.err().map(Notice::error);
    }
    fn shrink(&self, model: Id) -> Placed<(SceneOp, String)> {
        let entity = self
            .selected
            .filter(|id| {
                self.project
                    .entities()
                    .get(id)
                    .is_some_and(|d| d.shape == Shape::Mesh(model) && !d.components.locked)
            })
            .ok_or("Select an object that uses the attached model.")?;
        let mut transform = self.project.entities()[&entity].transform;
        transform.scale = transform.scale.map(|s| s * 0.5);
        Ok((
            SceneOp::UpdateTransform { entity, transform },
            "Halve the scale".into(),
        ))
    }
}

/// "Rocks/Crystal.gltf" becomes an object called "Crystal".
fn object_name(resource: &str) -> String {
    let leaf = resource.rsplit('/').next().unwrap_or(resource);
    match leaf.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().into(),
        _ => leaf.into(),
    }
}

fn placed(r: &Resource, target: Target, files: &str) -> Notice {
    let text = match (target, r.kind) {
        (Target::Files, _) => files,
        (Target::Chat, _) => "Attached {} to the chat. Nothing is sent.",
        (Target::Scene(..), Kind::Model) => "Placed {} in the scene.",
        (Target::Scene(..), _) => "Applied {} to the object.",
    };
    Notice::info(text.replacen("{}", &r.name, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_and_linked_are_not_resolved() {
        assert!(decode(b"glTF".to_vec()).is_err());
        assert!(decode(br#"{"buffers":[{"uri":"../outside.bin"}]}"#.to_vec()).is_err());
        assert!(decode(b"MZ invalid".to_vec()).is_err());
    }
    #[test]
    fn embedded_and_binary_share_decoder() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let glb = embedded(include_bytes!("../tests/fixtures/Kristal.gltf"))?;
        assert_eq!(decode(glb)?.model.ok_or("model")?.triangles(), 8);
        Ok(())
    }

    #[test]
    fn cancellation_discards_results_and_wav_decodes_without_an_output_device()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend(196u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(160u32.to_le_bytes());
        wav.resize(204, 0);
        fs::write(&path, &wav)?;
        assert!(decode(wav)?.clip.is_some());
        let mut e = EditorSession::starter()?;
        let project = e.project.clone();
        e.begin_import(Some(path.clone()), Target::Files, None);
        assert!(e.files.view.importing && !e.files.view.choosing);
        e.begin_import(Some(path), Target::Files, None);
        assert_eq!(e.files.view.waiting, 1);
        // The panel is free again in the same frame, whatever the worker still does.
        e.cancel_import();
        assert!(!e.files.view.importing && e.files.view.waiting == 0);
        assert_eq!(e.message, Some(Notice::info("Import canceled.")));
        std::thread::sleep(std::time::Duration::from_millis(60));
        e.poll_import();
        assert!(e.library.job.is_none() && e.library.queue.is_empty());
        assert_eq!(e.project, project);
        assert_eq!(e.message, Some(Notice::info("Import canceled.")));
        Ok(())
    }

    #[test]
    fn batch_feedback_counts_files_and_names_the_failed_ones() {
        let notice = |added, failed: &[&str]| {
            Batch {
                added,
                last: (added > 0).then(|| Notice::info("Added b.png to the project.")),
                failed: failed.iter().map(|s| (*s).into()).collect(),
                reason: BAD.into(),
            }
            .notice()
        };
        assert_eq!(notice(0, &[]), None);
        assert_eq!(
            notice(1, &[]),
            Some(Notice::info("Added b.png to the project."))
        );
        assert_eq!(
            notice(3, &[]),
            Some(Notice::info("Added 3 files to the project."))
        );
        let expected = format!("Could not import a.glb · {BAD}");
        assert_eq!(notice(2, &["a.glb"]), Some(Notice::error(expected)));
        let expected = format!("Could not import a, b, c +2 · {BAD}");
        let failed = ["a", "b", "c", "d", "e"];
        assert_eq!(notice(0, &failed), Some(Notice::error(expected)));
    }

    #[test]
    fn extensions_decide_the_drop_target_before_the_content_is_read() {
        for (name, kind) in [
            ("a.GLB", Ok(Kind::Model)),
            ("Yeni Klasör/b.gltf", Ok(Kind::Model)),
            ("c.JPeg", Ok(Kind::Texture)),
            ("d.wav", Ok(Kind::Audio)),
            ("e.fbx", Err(FORMAT)),
            ("README", Err(FORMAT)),
        ] {
            assert_eq!(kind_of(Path::new(name)), kind, "{name}");
        }
        assert_eq!(kind_of(Path::new(env!("CARGO_MANIFEST_DIR"))), Err(FOLDER));
        assert_eq!(object_name("Taşlar/Kristal.gltf"), "Kristal");
        assert_eq!(object_name("2 · Kristal.v2.glb"), "2 · Kristal.v2");
        assert_eq!(object_name(".glb"), ".glb");
    }
}

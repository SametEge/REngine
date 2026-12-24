//! Models, textures and sounds of a shared project. They travel beside the edits and are
//! decoded on a worker, so nobody waits for them.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::PathBuf,
    sync::{Arc, mpsc},
};

use rengine_assets::Model;
use rengine_collab::{
    message::{Checksum, FileInfo, FileKind, MAX_FILE, Role},
    seat::Seat,
};
use rengine_core::{EntityUid, ProjectSnapshot, Shape};
use rengine_game::project::digest;

use crate::{
    library::{Decoded, Library, decode},
    studio::Studio,
};

/// Generated models in one project, and their size in memory.
const MAX_MODELS: usize = 32;
const MAX_DECODED: usize = 512 << 20;
/// Bytes that one frame copies for the room.
const BATCH: usize = 16 << 20;

enum Loaded {
    Source(Box<Decoded>),
    Model(Arc<Model>, Arc<Vec<u8>>),
}

enum Done {
    /// Checksum of a generated model that only this computer has.
    Hashed(EntityUid, FileKind, Checksum),
    Loaded(FileInfo, Result<Loaded, &'static str>),
}

/// Files on their way between this editor and the room.
#[derive(Default)]
pub(super) struct Exchange {
    /// Folder of finished downloads.
    folder: PathBuf,
    /// Files that the room heard about.
    offered: BTreeSet<EntityUid>,
    /// Those that it has.
    delivered: BTreeSet<EntityUid>,
    /// Those that it had no space for.
    refused: BTreeSet<EntityUid>,
    /// Contents on their way to this computer.
    wanted: BTreeSet<Checksum>,
    /// Complete downloads.
    stored: BTreeSet<Checksum>,
    /// Contents that the room lost.
    gone: BTreeSet<Checksum>,
    /// Contents that cannot be used here.
    broken: BTreeSet<Checksum>,
    /// Downloads that wait for the worker.
    ready: VecDeque<FileInfo>,
    /// The same, and the one that the worker has.
    queued: BTreeSet<EntityUid>,
    hashing: BTreeSet<EntityUid>,
    digests: BTreeMap<EntityUid, (FileKind, Checksum)>,
    work: Option<(mpsc::Sender<Done>, mpsc::Receiver<Done>)>,
    loading: bool,
    /// State of the last comparison.
    compared: Option<(u64, usize, usize, bool)>,
    /// Files of the project that are not here yet.
    pub missing: BTreeSet<EntityUid>,
    /// Those of them that the room can deliver.
    pub coming: BTreeSet<EntityUid>,
    /// Those of them that arrived and cannot be used.
    pub lost: BTreeSet<EntityUid>,
}

/// A file that the project uses.
struct Need {
    id: EntityUid,
    digest: Option<Checksum>,
}

fn needs(project: &ProjectSnapshot) -> Vec<Need> {
    let catalog = project.resources();
    let mut needs: Vec<_> = catalog
        .values()
        .map(|r| Need {
            id: r.source,
            digest: Some(r.digest),
        })
        .collect();
    let mut seen = BTreeSet::new();
    for object in project.all_objects() {
        if let Shape::Mesh(id) = object.shape
            && !catalog.contains_key(&id)
            && seen.insert(id)
        {
            needs.push(Need { id, digest: None });
        }
    }
    needs
}

impl Exchange {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            ..Self::default()
        }
    }

    fn sender(&mut self) -> mpsc::Sender<Done> {
        let (sender, _) = self.work.get_or_insert_with(mpsc::channel);
        sender.clone()
    }

    /// Offer what the room lacks and ask for what this computer lacks. Returns false when
    /// nothing changed since the last time, which costs nothing.
    pub fn compare(
        &mut self,
        seat: &Seat,
        project: &ProjectSnapshot,
        library: &Library,
        studio: &Studio,
    ) -> bool {
        let editor = seat.role() >= Role::Editor;
        let here = library.sources.len() + studio.blobs.len() + self.digests.len();
        let state = (project.revision(), seat.files().len(), here, editor);
        if self.compared == Some(state) {
            return false;
        }
        self.compared = Some(state);
        self.missing.clear();
        self.coming.clear();
        self.lost.clear();
        let mut copied = 0;
        for need in needs(project) {
            let mut files = seat.files().iter();
            let shared = files.find(|file| {
                file.id == need.id && need.digest.is_none_or(|digest| digest == file.digest)
            });
            let source = library.sources.get(&need.id);
            if source.is_none() && !studio.blobs.contains_key(&need.id) {
                self.missing.insert(need.id);
                if let Some(file) = shared {
                    self.receive(seat, *file);
                }
                continue;
            }
            if shared.is_some() || !editor || self.offered.contains(&need.id) {
                continue;
            }
            if copied > BATCH {
                // The next frame offers the rest.
                self.compared = None;
                continue;
            }
            if let (Some(data), Some(digest)) = (source, need.digest) {
                copied += data.len();
                self.offer(seat, need.id, FileKind::Source, digest, data.clone().into());
            } else if let Some(data) = studio.blobs.get(&need.id) {
                if let Some((kind, digest)) = self.digests.get(&need.id).copied() {
                    self.offer(seat, need.id, kind, digest, data.clone());
                } else if self.hashing.insert(need.id) {
                    let playable = studio.models.get(&need.id).is_some_and(|m| m.playable());
                    let kind = if playable {
                        FileKind::Character
                    } else {
                        FileKind::Model
                    };
                    let (sender, data, id) = (self.sender(), data.clone(), need.id);
                    std::thread::spawn(move || {
                        let _ = sender.send(Done::Hashed(id, kind, digest(&data)));
                    });
                }
            }
        }
        true
    }

    /// Get a file that the room has, or use the finished download.
    fn receive(&mut self, seat: &Seat, file: FileInfo) {
        if self.broken.contains(&file.digest) {
            self.lost.insert(file.id);
            return;
        }
        if self.gone.contains(&file.digest) {
            return;
        }
        self.coming.insert(file.id);
        if self.stored.contains(&file.digest) {
            // The same content can have more than one name.
            if self.queued.insert(file.id) {
                self.ready.push_back(file);
            }
        } else if self.wanted.insert(file.digest) {
            seat.fetch(file);
        }
    }

    fn offer(
        &mut self,
        seat: &Seat,
        id: EntityUid,
        kind: FileKind,
        digest: Checksum,
        data: Arc<Vec<u8>>,
    ) {
        let size = data.len() as u64;
        self.offered.insert(id);
        if (1..=MAX_FILE).contains(&size) {
            let info = FileInfo {
                id,
                digest,
                size,
                kind,
            };
            seat.provide(info, data);
        }
    }

    /// A download is complete and verified.
    pub fn arrived(&mut self, digest: Checksum) {
        self.wanted.remove(&digest);
        self.stored.insert(digest);
        self.compared = None;
    }

    /// A download will not arrive. Another attempt only makes sense when the room lost the
    /// file and somebody sends it once more.
    pub fn failed(&mut self, digest: Checksum, gone: bool) {
        self.wanted.remove(&digest);
        let list = if gone {
            &mut self.gone
        } else {
            &mut self.broken
        };
        list.insert(digest);
        self.compared = None;
    }

    /// The room has a file of this computer.
    pub fn delivered(&mut self, id: EntityUid) {
        self.delivered.insert(id);
    }

    /// The room has no space for a file of this computer.
    pub fn refused(&mut self, id: EntityUid) {
        self.refused.insert(id);
    }

    /// The room has a new file.
    pub fn announced(&mut self, digest: Checksum) {
        self.gone.remove(&digest);
        self.compared = None;
    }

    /// The room told everything it has. A file from here that is not part of it has to be
    /// offered again. `freed` means that there is more space now.
    pub fn listed(&mut self, files: &[FileInfo], freed: bool) {
        let mut again: Vec<_> = self.delivered.iter().copied().collect();
        again.retain(|id| !files.iter().any(|file| file.id == *id));
        if freed {
            again.extend(std::mem::take(&mut self.refused));
        }
        for id in again {
            self.delivered.remove(&id);
            self.offered.remove(&id);
        }
        self.gone.clear();
        self.compared = None;
    }

    /// Take finished work into the editor. Returns the files that are usable now, and the
    /// reason for the last one that is not.
    pub fn poll(
        &mut self,
        library: &mut Library,
        studio: &mut Studio,
    ) -> (Vec<EntityUid>, Option<&'static str>) {
        let (mut usable, mut problem) = (vec![], None);
        let done: Vec<_> = self.work.iter().flat_map(|(_, rx)| rx.try_iter()).collect();
        for done in done {
            match done {
                Done::Hashed(id, kind, digest) => {
                    self.hashing.remove(&id);
                    self.digests.insert(id, (kind, digest));
                }
                Done::Loaded(info, result) => {
                    self.loading = false;
                    self.queued.remove(&info.id);
                    let result = result.and_then(|loaded| insert(info, loaded, library, studio));
                    match result {
                        Ok(()) => usable.push(info.id),
                        Err(reason) => {
                            self.broken.insert(info.digest);
                            problem = Some(reason);
                        }
                    }
                }
            }
            self.compared = None;
        }
        if !self.loading
            && let Some(info) = self.ready.pop_front()
        {
            self.loading = true;
            let sender = self.sender();
            let path = self.folder.join(rengine_collab::depot::hex(&info.digest));
            std::thread::spawn(move || {
                let _ = sender.send(Done::Loaded(info, read(info, &path)));
            });
        }
        (usable, problem)
    }
}

fn read(info: FileInfo, path: &std::path::Path) -> Result<Loaded, &'static str> {
    const LOST: &str = "Could not read a file of the room.";
    const BAD: &str = "A file of the room cannot be used here.";
    let data = fs::read(path).map_err(|_| LOST)?;
    Ok(match info.kind {
        // The usual reasons speak to someone who chose a file.
        FileKind::Source => Loaded::Source(Box::new(decode(data).map_err(|_| BAD)?)),
        FileKind::Model => {
            let model = Model::from_glb(&data).map_err(|_| BAD)?;
            Loaded::Model(Arc::new(model), Arc::new(data))
        }
        FileKind::Character => {
            let model = Model::character_from_glb(&data).map_err(|_| BAD)?;
            Loaded::Model(Arc::new(model), Arc::new(data))
        }
    })
}

fn insert(
    info: FileInfo,
    loaded: Loaded,
    library: &mut Library,
    studio: &mut Studio,
) -> Result<(), &'static str> {
    match loaded {
        Loaded::Source(decoded) => library.insert(info.id, *decoded, &mut studio.models),
        Loaded::Model(model, data) => {
            let memory = |m: &Model| {
                size_of_val(m.vertices())
                    + m.skin_bytes()
                    + size_of_val(m.indices())
                    + m.textures().iter().map(|t| t.len()).sum::<usize>()
            };
            let used: usize = studio.models.values().map(|m| memory(m)).sum();
            if studio.models.len() >= MAX_MODELS || used + memory(&model) > MAX_DECODED {
                return Err("The 3D assets of this project exceed the memory limit.");
            }
            studio.models.insert(info.id, model);
            studio.blobs.insert(info.id, data);
            Ok(())
        }
    }
}

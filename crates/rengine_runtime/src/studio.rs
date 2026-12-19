//! Local work coordinator. Only a reviewed, revision-bound batch reaches the reducer.
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use rengine_ai::{
    meshy::{self, MeshyError, Task},
    provider::{self, Proposal, Provider},
};
use rengine_assets::{Model, ModelError, blender};
use rengine_core::{
    EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape, Transform,
};
use rengine_ui::{AssistantView, Request, Review};
use thiserror::Error;
use tokio::{runtime::Runtime, sync::oneshot, task::JoinHandle};
use uuid::Uuid;

use crate::{EditorError, EditorSession, interaction::Camera, starter};

#[cfg(test)]
mod tests;

#[derive(Debug, Error)]
enum Failure {
    #[error(transparent)]
    Provider(#[from] provider::Error),
    #[error(transparent)]
    Meshy(#[from] MeshyError),
    #[error(transparent)]
    Blender(#[from] blender::BlenderError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Scene(#[from] SceneError),
    #[error("The local worker is unavailable.")]
    Worker,
    #[error("Select a supported solid object first.")]
    Selection,
    #[error("The scene changed during this request. Review the scene and try again.")]
    Stale,
    #[error("Meshy prompts must be between 1 and 600 characters.")]
    Prompt,
    #[error("No staged action is available.")]
    Missing,
}

type Result<T> = std::result::Result<T, Failure>;

struct Job {
    handle: JoinHandle<()>,
    result: oneshot::Receiver<Result<Reply>>,
}

enum Reply {
    Account(Provider, String),
    Forgotten(Provider),
    Balance(String),
    Disconnected,
    Library(Vec<(String, String)>),
    Started(String, bool),
    Progress(Task),
    Blender(String),
    Proposed(u64, Option<EntityUid>, Proposal),
    Model(u64, Imported),
}

struct Imported {
    name: String,
    model: Arc<Model>,
    bytes: Arc<Vec<u8>>,
}

impl Imported {
    fn decode(name: String, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self {
            name,
            model: Arc::new(Model::from_glb(&bytes)?),
            bytes: Arc::new(bytes),
        })
    }
}

#[derive(Clone)]
enum Paid {
    Generate(String),
    Refine(String),
}

struct Preview {
    project: ProjectSnapshot,
    selected: Option<EntityUid>,
    batch: OpBatch,
    camera: Camera,
}

enum Pending {
    Apply(Box<Preview>),
    Restage(Imported),
    Charge(Paid, Uuid),
    Download(String),
    Blender(String, f32, f32, Option<EntityUid>, u64),
}

#[derive(Default)]
pub(super) struct Studio {
    pub view: AssistantView,
    runtime: Option<Runtime>,
    job: Option<Job>,
    pending: Option<Pending>,
    retry: Option<(Paid, Uuid)>,
    task: Option<String>,
    untextured: bool,
    library: Vec<String>,
    pub models: BTreeMap<EntityUid, Arc<Model>>,
    blobs: BTreeMap<EntityUid, Arc<Vec<u8>>>,
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.stop_job();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Studio {
    pub fn start(&mut self) -> std::result::Result<(), EditorError> {
        self.runtime = Some(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(3)
                .thread_name("rengine-local")
                .enable_all()
                .build()
                .map_err(EditorError::Worker)?,
        );
        Ok(())
    }

    pub fn active(&self) -> bool {
        self.job.is_some() || self.pending.is_some()
    }

    pub fn preview(&self) -> Option<&ProjectSnapshot> {
        if let Some(Pending::Apply(p)) = &self.pending {
            Some(&p.project)
        } else {
            None
        }
    }

    pub fn preview_selection(&self) -> Option<EntityUid> {
        if let Some(Pending::Apply(p)) = &self.pending {
            p.selected
        } else {
            None
        }
    }

    fn stop_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.handle.abort();
        }
        self.view.busy = false;
        self.view.tracking = false;
    }

    fn launch(
        &mut self,
        label: &str,
        work: impl Future<Output = Result<Reply>> + Send + 'static,
    ) -> Result<()> {
        let runtime = self.runtime.as_ref().ok_or(Failure::Worker)?;
        let (tx, result) = oneshot::channel();
        let handle = runtime.spawn(async move {
            let _ = tx.send(work.await);
        });
        self.job = Some(Job { handle, result });
        self.view.message = label.into();
        self.view.error = false;
        self.view.busy = true;
        Ok(())
    }

    fn review(&mut self, pending: Pending, title: &str, detail: String, confirm: &'static str) {
        self.view.review = Some(Review {
            title: title.into(),
            detail,
            confirm,
            preview: matches!(pending, Pending::Apply(_)),
        });
        self.pending = Some(pending);
    }

    fn ensure_meshy(&self) -> Result<()> {
        self.view.meshy.as_ref().ok_or(MeshyError::SignIn)?;
        Ok(())
    }

    fn clear_meshy(&mut self) {
        self.task = None;
        self.retry = None;
        self.library.clear();
        self.view.meshy = None;
        self.view.library.clear();
        self.view.retry = false;
        self.view.resumable = false;
        self.view.ready = false;
        self.view.can_refine = false;
    }

    fn charge_review(&mut self, paid: Paid, id: Uuid) -> Result<()> {
        self.ensure_meshy()?;
        let detail = match &paid {
            Paid::Generate(prompt) => {
                if prompt.trim().is_empty() || prompt.chars().count() > 600 {
                    return Err(Failure::Prompt);
                }
                format!("Send this prompt to Meshy to create untextured geometry?\n\n{prompt}")
            }
            Paid::Refine(_) => {
                "Texture the last completed Meshy preview? This starts a separate paid task.".into()
            }
        };
        self.review(
            Pending::Charge(paid, id),
            "Meshy will spend credits",
            detail,
            "Spend credits",
        );
        Ok(())
    }

    fn download_review(&mut self, task: String, name: &str) -> Result<()> {
        self.ensure_meshy()?;
        let detail = format!(
            "{name}\nDownloading this GLB can use your plan allowance. The scene will remain unchanged until you accept the preview."
        );
        self.review(
            Pending::Download(task),
            "Meshy download",
            detail,
            "Download GLB",
        );
        Ok(())
    }

    fn poll_task(&mut self, message: &str) -> Result<()> {
        let task = self.task.clone().ok_or(Failure::Missing)?;
        self.launch(message, async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            Ok(Reply::Progress(meshy::status(&task).await?))
        })?;
        self.view.tracking = true;
        Ok(())
    }
}

impl EditorSession {
    pub(super) fn poll_studio(&mut self) {
        let Some(job) = &mut self.studio.job else {
            return;
        };
        let result = match job.result.try_recv() {
            Ok(r) => r,
            Err(oneshot::error::TryRecvError::Empty) => return,
            Err(oneshot::error::TryRecvError::Closed) => Err(Failure::Worker),
        };
        self.studio.stop_job();
        if let Err(err) = result.and_then(|reply| self.receive(reply)) {
            self.fail_request(err);
        }
    }

    fn fail_request(&mut self, err: Failure) {
        if matches!(err, Failure::Meshy(MeshyError::SignIn | MeshyError::Revoke)) {
            self.studio.clear_meshy();
        }
        if matches!(err, Failure::Provider(provider::Error::Disconnected)) {
            self.studio.view.active = None;
        }
        self.studio.view.message = err.to_string();
        self.studio.view.error = true;
    }

    pub(super) fn request(&mut self, request: Request) {
        if self.play.is_some() {
            return;
        }
        self.studio.view.error = false;
        self.studio.view.account_feedback = matches!(
            request,
            Request::Connect(_)
                | Request::Check(_)
                | Request::Forget(_)
                | Request::Library
                | Request::MeshyConnect
                | Request::MeshyCheck
                | Request::MeshyForget
                | Request::CheckBlender
        );
        if let Err(err) = self.dispatch(request) {
            self.fail_request(err);
        }
    }

    fn dispatch(&mut self, request: Request) -> Result<()> {
        let s = &mut self.studio;
        match request {
            Request::Cancel => {
                let tracking = s.view.tracking;
                s.stop_job();
                if let Some(Pending::Apply(p)) = s.pending.take() {
                    self.camera = p.camera;
                }
                s.view.review = None;
                s.view.message = if tracking {
                    "Stopped tracking. Meshy may still charge credits or count a download. See Meshy setup."
                } else {
                    "Dismissed. No changes applied to the scene."
                }.into();
                self.prune_models();
                Ok(())
            }
            Request::Accept if s.job.is_none() => self.accept(),
            _ if s.active() => Err(Failure::Missing),
            Request::Accept => Err(Failure::Missing),
            Request::Connect(account) => {
                s.launch("Testing account and saving locally…", async move {
                    let p = account.provider;
                    let m = account.model.trim().to_owned();
                    provider::connect(account).await?;
                    Ok(Reply::Account(p, m))
                })
            }
            Request::Check(p) => s.launch("Checking saved account…", async move {
                Ok(Reply::Account(p, provider::check(p).await?))
            }),
            Request::Forget(p) => s.launch("Removing local account…", async move {
                provider::disconnect(p).await?;
                Ok(Reply::Forgotten(p))
            }),
            Request::Ask(text) => {
                let p = s
                    .view
                    .active
                    .as_ref()
                    .ok_or(provider::Error::Disconnected)?
                    .0;
                let scene = self.project.clone();
                let selected = self.selected;
                s.launch("Preparing a scene proposal…", async move {
                    Ok(Reply::Proposed(
                        scene.revision(),
                        selected,
                        provider::propose(p, &text, &scene, selected).await?,
                    ))
                })
            }
            Request::MeshyConnect => {
                s.clear_meshy();
                s.launch("Approve REngine in your browser to connect Meshy…", async {
                    Ok(Reply::Balance(meshy::connect().await?))
                })
            }
            Request::MeshyCheck => s.launch("Checking Meshy balance…", async {
                Ok(Reply::Balance(meshy::check().await?))
            }),
            Request::MeshyForget => s.launch("Disconnecting Meshy…", async {
                meshy::disconnect().await?;
                Ok(Reply::Disconnected)
            }),
            Request::Library => s.launch("Loading Meshy models…", async {
                Ok(Reply::Library(meshy::list().await?))
            }),
            Request::Import(index) => {
                let task = s.library.get(index).ok_or(Failure::Missing)?.clone();
                let name = s.view.library.get(index).ok_or(Failure::Missing)?.clone();
                s.download_review(task, &name)
            }
            Request::Download if s.view.ready => s.download_review(
                s.task.clone().ok_or(Failure::Missing)?,
                "Latest Meshy model",
            ),
            Request::Generate(prompt) => s.charge_review(Paid::Generate(prompt), Uuid::new_v4()),
            Request::Refine if s.view.can_refine => s.charge_review(
                Paid::Refine(s.task.clone().ok_or(Failure::Missing)?),
                Uuid::new_v4(),
            ),
            Request::Track if s.view.resumable => s.poll_task("Checking Meshy task…"),
            Request::Retry => {
                let (paid, id) = s.retry.clone().ok_or(Failure::Missing)?;
                s.charge_review(paid, id)
            }
            Request::Track | Request::Download | Request::Refine => Err(Failure::Missing),
            Request::CheckBlender => s.launch("Checking Blender…", async {
                let version = tokio::task::spawn_blocking(blender::check)
                    .await
                    .map_err(|_| Failure::Worker)??;
                Ok(Reply::Blender(version))
            }),
            Request::Blender(shape, height, ratio) => {
                self.build_model(shape, height, ratio, self.selected)
            }
        }
    }

    fn build_model(
        &mut self,
        mut shape: String,
        height: f32,
        ratio: f32,
        selection: Option<EntityUid>,
    ) -> Result<()> {
        let mut source = None;
        if shape == "selected" {
            let item = selection
                .and_then(|id| self.project.entities().get(&id))
                .ok_or(Failure::Selection)?;
            match item.shape {
                Shape::Mesh(id) => {
                    source = Some(
                        self.studio
                            .blobs
                            .get(&id)
                            .ok_or(Failure::Selection)?
                            .clone(),
                    )
                }
                Shape::Plane => return Err(Failure::Selection),
                _ => shape = format!("{:?}", item.shape).to_lowercase(),
            }
        }
        let revision = self.project.revision();
        self.studio.launch(
            "Building a copy in a private Blender workspace…",
            async move {
                let asset = tokio::task::spawn_blocking(move || {
                    let bytes = blender::process(
                        source.as_deref().map(Vec::as_slice),
                        &shape,
                        height,
                        ratio,
                    )?;
                    if shape == "selected" {
                        shape = "Optimized copy".into();
                    } else if let Some(first) = shape.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                    Imported::decode(format!("Blender / {shape}"), bytes)
                })
                .await
                .map_err(|_| Failure::Worker)??;
                Ok(Reply::Model(revision, asset))
            },
        )
    }

    fn accept(&mut self) -> Result<()> {
        let s = &mut self.studio;
        s.view.review = None;
        let revision = self.project.revision();
        match s.pending.take().ok_or(Failure::Missing)? {
            Pending::Restage(asset) => self.stage_asset(revision, asset)?,
            Pending::Charge(paid, id) => {
                s.retry = Some((paid.clone(), id));
                s.view.retry = true;
                s.launch("Submitting approved request to Meshy…", async move {
                    match paid {
                        Paid::Generate(prompt) => {
                            Ok(Reply::Started(meshy::generate(&prompt, id).await?, true))
                        }
                        Paid::Refine(task) => {
                            Ok(Reply::Started(meshy::refine(&task, id).await?, false))
                        }
                    }
                })?;
                s.view.tracking = true;
            }
            Pending::Download(task) => {
                s.launch("Downloading and validating Meshy model…", async move {
                    let bytes = meshy::download(&task).await?;
                    let asset = tokio::task::spawn_blocking(move || {
                        Imported::decode("Meshy / Model".into(), bytes)
                    })
                    .await
                    .map_err(|_| Failure::Worker)??;
                    Ok(Reply::Model(revision, asset))
                })?;
                s.view.tracking = true;
            }
            Pending::Blender(shape, height, ratio, selected, base) => {
                if revision != base {
                    return Err(Failure::Stale);
                }
                self.build_model(shape, height, ratio, selected)?;
            }
            Pending::Apply(preview) => {
                if let Err(error) = self.apply_proposal(&preview.batch, preview.selected) {
                    self.camera = preview.camera;
                    self.prune_models();
                    return Err(error.into());
                }
                self.studio.view.message = match preview.batch.ops.len() {
                    1 => "Applied one edit. Undo with Ctrl+Z.".into(),
                    n => format!("Applied {n} edits together. Undo with Ctrl+Z."),
                };
                self.prune_models();
            }
        }
        Ok(())
    }

    fn receive(&mut self, reply: Reply) -> Result<()> {
        let s = &mut self.studio;
        match reply {
            Reply::Account(p, m) => {
                s.view.message = format!("{} connected  /  {m}", p.label());
                s.view.active = Some((p, m));
            }
            Reply::Forgotten(p) => {
                if s.view
                    .active
                    .as_ref()
                    .is_some_and(|(active, _)| *active == p)
                {
                    s.view.active = None;
                }
                s.view.message = format!("Removed the saved {} account.", p.label());
            }
            Reply::Balance(summary) => {
                s.view.meshy = Some(summary);
                s.view.message = "Connected to Meshy. Balance verified.".into();
            }
            Reply::Disconnected => {
                s.clear_meshy();
                s.view.message = "Meshy disconnected.".into();
            }
            Reply::Library(list) => {
                (s.library, s.view.library) = list.into_iter().unzip();
                s.view.message = format!("{} completed Meshy models available.", s.library.len());
            }
            Reply::Started(task, preview) => {
                s.task = Some(task);
                s.untextured = preview;
                s.view.can_refine = false;
                s.view.ready = false;
                s.retry = None;
                s.view.retry = false;
                s.view.resumable = true;
                s.poll_task("Meshy accepted the request. Tracking progress…")?;
            }
            Reply::Progress(Task::Running(status)) => s.poll_task(&status)?,
            Reply::Progress(Task::Ready) => {
                s.view.ready = true;
                s.view.can_refine = s.untextured;
                s.view.resumable = false;
                s.view.message =
                    "Meshy model ready. Open Meshy setup to download or refine.".into();
            }
            Reply::Progress(Task::Failed) => {
                s.view.resumable = false;
                s.view.error = true;
                s.view.message = "Meshy reported a failed or canceled task.".into();
            }
            Reply::Blender(version) => {
                s.view.message = "Local Blender installation verified.".into();
                s.view.blender = Some(version);
            }
            Reply::Proposed(base, selected, proposal) => {
                if self.project.revision() != base {
                    return Err(Failure::Stale);
                }
                match proposal {
                    Proposal::Scene(batch) => self.stage(batch, None)?,
                    Proposal::Meshy { prompt } => {
                        s.charge_review(Paid::Generate(prompt), Uuid::new_v4())?
                    }
                    Proposal::Blender {
                        shape,
                        height,
                        ratio,
                    } => s.review(
                        Pending::Blender(shape.clone(), height, ratio, selected, base),
                        "Local Blender workspace",
                        format!(
                            "Create a {shape} copy at {height:.2} m. Keep {:.1}% of triangles.",
                            ratio * 100.
                        ),
                        "Run Blender",
                    ),
                }
            }
            Reply::Model(base, asset) => self.stage_asset(base, asset)?,
        }
        Ok(())
    }

    fn stage_asset(&mut self, base: u64, asset: Imported) -> Result<()> {
        if self.project.revision() != base {
            // A completed download may have used quota. Keep the private bytes
            // available while the author decides whether to make a new preview.
            self.studio.review(
                Pending::Restage(asset),
                "The scene changed while the model was being prepared",
                "Preview this local copy against the latest scene? This uses no additional credits or downloads.".into(),
                "Preview copy",
            );
            return Ok(());
        }
        self.prune_models();
        let decoded = |model: &Model| {
            size_of_val(model.vertices())
                + size_of_val(model.indices())
                + model.textures().iter().map(|t| t.len()).sum::<usize>()
        };
        if self.studio.models.len() >= 32
            || decoded(&asset.model)
                + self
                    .studio
                    .models
                    .values()
                    .map(|m| decoded(m))
                    .sum::<usize>()
                > 512 << 20
            || self.studio.blobs.values().map(|b| b.len()).sum::<usize>() + asset.bytes.len()
                > 256 << 20
        {
            return Err(ModelError::Limit.into());
        }
        let shape = EntityUid::generate();
        let entity = EntityUid::generate();
        let size = asset.model.size();
        let n = self
            .project
            .entities()
            .values()
            .filter(|item| matches!(item.shape, Shape::Mesh(_)))
            .count();
        let slot = if n.is_multiple_of(2) {
            -(n as i32 / 2)
        } else {
            n.div_ceil(2) as i32
        };
        let x = slot as f32 * (size[0] + 0.35);
        let transform = Transform {
            translation: [x, starter::GROUND + size[1] * 0.5, 2.4],
            rotation: [0., 0., 0., 1.],
            scale: size,
        };
        let name = (1..=self.project.entities().len() + 1)
            .map(|index| format!("{} {index:02}", asset.name))
            .find(|label| {
                self.project
                    .entities()
                    .values()
                    .all(|item| item.name != *label)
            })
            .ok_or(SceneError::InvalidName)?;
        let data = SceneEntity {
            name,
            shape: Shape::Mesh(shape),
            transform,
            color: [1.; 3],
        };
        let batch = OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: base,
            ops: vec![SceneOp::SpawnEntity { entity, data }],
        };
        self.stage(
            batch,
            Some(format!(
                "{} triangles  /  {:.2} m high",
                asset.model.triangles(),
                size[1]
            )),
        )?;
        self.studio.models.insert(shape, asset.model);
        self.studio.blobs.insert(shape, asset.bytes);
        self.camera.focus(&transform);
        Ok(())
    }

    pub(super) fn prune_models(&mut self) {
        let s = &mut self.studio;
        s.models.retain(|id, _| {
            self.history.references(*id)
                || self
                    .project
                    .entities()
                    .values()
                    .any(|item| item.shape == Shape::Mesh(*id))
        });
        s.blobs.retain(|id, _| s.models.contains_key(id));
    }

    fn stage(&mut self, batch: OpBatch, title: Option<String>) -> Result<()> {
        let mut project = self.project.clone();
        project.apply(&batch)?;
        if project.entities().len() > 4096 {
            return Err(ModelError::Limit.into());
        }
        let mut selected = self.selected;
        let mut details = Vec::new();
        for op in &batch.ops {
            let name = |id: &EntityUid| {
                self.project
                    .entities()
                    .get(id)
                    .or_else(|| project.entities().get(id))
                    .map_or("new object", |d| d.name.as_str())
            };
            details.push(match op {
                SceneOp::SpawnEntity { entity, data } => {
                    selected = Some(*entity);
                    let [x, y, z] = data.transform.translation;
                    format!(
                        "Add {}  ·  X {x:.2} m    Y {y:.2} m    Z {z:.2} m",
                        data.name
                    )
                }
                SceneOp::UpdateTransform { entity, transform } => format!(
                    "Transform {}  ·  position {:?}, rotation {:?}, scale {:?}",
                    name(entity),
                    transform.translation,
                    transform.rotation,
                    transform.scale
                ),
                SceneOp::SetMaterial { entity, color } => {
                    format!("Recolor {}  ·  sRGB {color:?}", name(entity))
                }
                SceneOp::DeleteEntity { entity } => format!("Delete {}", name(entity)),
                SceneOp::SetLighting { lighting } => format!(
                    "Sun  ·  {}° bearing, {}° elevation, {} lux, linear RGB {:?}",
                    lighting.azimuth_degrees,
                    lighting.elevation_degrees,
                    lighting.illuminance_lux,
                    lighting.color
                ),
            });
        }
        let title = title.unwrap_or_else(|| match batch.ops.len() {
            1 => "One proposed change".into(),
            n => format!("{n} proposed changes"),
        });
        let selected = selected.filter(|id| project.entities().contains_key(id));
        let preview = Preview {
            batch,
            selected,
            project,
            camera: self.camera.clone(),
        };
        self.studio.review(
            Pending::Apply(Box::new(preview)),
            &title,
            details.join("\n"),
            "Apply",
        );
        Ok(())
    }
}

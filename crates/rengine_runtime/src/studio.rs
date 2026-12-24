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

mod accounts;
mod advice;
mod character;
mod chat;
mod context;
mod external;
mod preferences;
pub(crate) mod settings;
mod shared;
#[cfg(test)]
mod skill_tests;
#[cfg(test)]
mod tests;
pub(crate) use advice::Question;
use character::Build;
pub(crate) use shared::GONE;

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
    #[error("Cannot read or save the local character job. Check the character storage directory.")]
    Storage,
    #[error(
        "Character step failed. Resume in AI Account › Meshy, or choose Local rig after texturing."
    )]
    CharacterTask,
    #[error("No clear ground for a player. Clear some space and resume the saved character.")]
    NoSpawn,
    #[error("That player is already in the scene. Use Redo to restore an undone player.")]
    Duplicate,
    #[error("{0}")]
    Context(&'static str),
    #[error("No staged action is available.")]
    Missing,
    #[error(transparent)]
    Skill(#[from] crate::skills::Problem),
}

type Result<T> = std::result::Result<T, Failure>;

struct Job {
    handle: JoinHandle<()>,
    result: oneshot::Receiver<Result<Reply>>,
}

enum Reply {
    Discovered(Uuid, Vec<String>),
    SignedIn(Box<provider::profiles::Profile>, Vec<String>),
    Profile(Box<accounts::Checked>),
    Removed(Uuid),
    Measured(Box<accounts::Turn>),
    Account(Provider, String),
    Balance(Uuid, String),
    Disconnected,
    Library(Vec<(String, String)>),
    Started(String, bool),
    Progress(Task),
    Blender(String),
    Answer(u64, Option<EntityUid>, provider::chat::Answer),
    Proposed(u64, Option<EntityUid>, Proposal),
    Character(Box<Build>),
    CharacterFailed(Box<Build>),
    Model(u64, Imported),
}

struct Imported {
    name: String,
    model: Arc<Model>,
    bytes: Arc<Vec<u8>>,
    character: Option<Box<Build>>,
}

impl Imported {
    fn decode(name: String, bytes: Vec<u8>) -> Result<Self> {
        Ok(Self {
            name,
            model: Arc::new(Model::from_glb(&bytes)?),
            bytes: Arc::new(bytes),
            character: None,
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
    character: Option<Box<Build>>,
}

enum Pending {
    Resume(Uuid, Uuid),
    Share(preferences::Share),
    Character(Box<Build>),
    Apply(Box<Preview>),
    Restage(Imported),
    Charge(Paid, Uuid),
    Download(String),
    Blender(String, f32, f32, Option<EntityUid>, u64),
}

#[derive(Default)]
pub(super) struct Studio {
    pub view: AssistantView,
    project_key: String,
    conversation: chat::Conversation,
    accounts: accounts::State,
    verified: Vec<(Provider, String)>,
    pub(super) unsent: Option<String>,
    pub(super) skills: crate::skills::Skills,
    pub(super) character_dir: Option<std::path::PathBuf>,
    /// Language of the system, for a profile without a choice of its own.
    pub(super) locale: Option<String>,
    jobs: Vec<Uuid>,
    runtime: Option<Runtime>,
    job: Option<Job>,
    pending: Option<Pending>,
    retry: Option<(Paid, Uuid)>,
    meshy_owner: Option<Uuid>,
    task: Option<String>,
    untextured: bool,
    library: Vec<String>,
    pub models: BTreeMap<EntityUid, Arc<Model>>,
    pub(super) blobs: BTreeMap<EntityUid, Arc<Vec<u8>>>,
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
        self.init_characters();
        // No project transcript or suspended request belongs to the welcome screen.
        // switch_project loads both once the scene has been validated.
        self.load_preferences();
        self.load_profiles();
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

    pub(super) fn switch_project(&mut self, key: &str) {
        let active = self.view.accounts.selected().cloned();
        self.init_chat(key);
        self.load_preferences();
        if let Some(row) = active
            && self.view.choice.is_none()
            && self.view.active.is_none()
        {
            self.view.accounts.active = Some(row.id);
            let _ = self.verified_model(row.provider, row.model);
        }
        self.restore_wait();
        self.view.message.clear();
        self.view.error = false;
        self.view.account_feedback = false;
        self.unsent = None;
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
        self.conversation.receiver = None;
        self.view.stream.clear();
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
        let owner = self.meshy_owner;
        let handle = runtime.spawn(async move {
            let _ = tx.send(meshy::bound(owner, work).await);
        });
        self.job = Some(Job { handle, result });
        self.view.message = label.into();
        self.view.error = false;
        self.view.busy = true;
        Ok(())
    }

    fn review(&mut self, pending: Pending, title: &str, detail: String, confirm: &'static str) {
        let kind = if matches!(pending, Pending::Apply(_)) {
            "Preview"
        } else {
            "Review"
        };
        self.record_tool(&format!("{kind} · {title}"), &detail, Vec::new());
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
        self.meshy_owner = None;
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
        self.studio.poll_models();
        if self.files.view.screen == rengine_ui::hub::Screen::Editor {
            self.check_clock();
        }
        if let Some(rx) = &self.studio.conversation.receiver {
            for part in rx.try_iter() {
                self.studio.view.stream.push_str(&part);
            }
        }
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
        if !self.studio.view.account_feedback {
            self.studio.notice("Request failed", &err.to_string());
        }
        self.studio.view.message = err.to_string();
        self.studio.view.error = true;
    }

    pub(super) fn request(&mut self, request: Request) {
        if self.play.is_some() || self.decide_external(&request) {
            return;
        }
        if let Request::Profiles(rengine_ui::accounts::Command::Models(id)) = request {
            self.studio.fetch_models(id);
            return;
        }
        self.studio.view.error = false;
        self.studio.view.account_feedback = matches!(
            request,
            Request::Connect(..)
                | Request::Discover(..)
                | Request::Profiles(_)
                | Request::SelectModel(..)
                | Request::UseSaved(..)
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
        s.check_skill(&request)?;
        match request {
            Request::Cancel => {
                let tracking = s.view.tracking;
                let chatting = s.conversation.receiver.is_some();
                if chatting && !s.view.stream.is_empty() {
                    s.notice("Stopped", &s.view.stream.clone());
                }
                let review = s.pending.is_some();
                s.stop_job();
                match s.pending.take() {
                    Some(Pending::Resume(..)) => {
                        s.view.review = None;
                        s.view.message = "Message still waiting. Nothing sent.".into();
                        return Ok(());
                    }
                    Some(Pending::Share(share)) => {
                        s.unsent = Some(share.prompt);
                        s.view.review = None;
                        s.view.message = "Nothing sent. Draft restored.".into();
                        return Ok(());
                    }
                    Some(Pending::Apply(p)) => self.camera = p.camera,
                    _ => {}
                }
                s.view.review = None;
                if review {
                    s.record_tool("Dismissed", "No scene changes applied.", Vec::new());
                }
                s.view.message = if chatting {
                    "Response stopped. Edit or retry your message."
                } else if tracking {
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
            Request::Generate(_)
            | Request::Refine
            | Request::Retry
            | Request::Download
            | Request::Import(_)
            | Request::Character(..)
            | Request::Blender(..)
                if self.room.view_only() =>
            {
                Err(Failure::Context(crate::room::VIEWER))
            }
            Request::RevokeShare(p) => {
                s.view.shared.retain(|slot| *slot != p);
                Ok(())
            }
            Request::SaveSettings(settings) => self.apply_preferences(settings),
            Request::Language(turkish) => {
                s.set_language(turkish);
                Ok(())
            }
            Request::Effort(level) => s.select_effort(level),
            Request::FollowProject => {
                s.view.choice = None;
                s.restore_choice();
                s.save_chat();
                Ok(())
            }
            Request::Profiles(command) => self.profile_command(command),
            Request::Discover(id, account) => s.launch("Loading models…", async move {
                Ok(Reply::Discovered(id, provider::discover(account).await?))
            }),
            Request::Connect(name, account) => s.add_profile(name, account),
            Request::Check(p) => s.original(p),
            Request::Forget(p) => s.forget_original(p),
            Request::SelectModel(_, ref m) | Request::UseSaved(_, ref m)
                if !rengine_ui::safe_model_id(m) =>
            {
                Err(provider::Error::Settings.into())
            }
            Request::UseSaved(p, m) => s.use_saved(p, m),
            Request::SelectModel(p, m)
                if s.view.accounts.rows.iter().any(|row| row.provider == p) =>
            {
                s.use_saved(p, m)
            }
            Request::SelectModel(p, m) if s.verified.contains(&(p, m.clone())) => {
                self.receive(Reply::Account(p, m))
            }
            Request::SelectModel(p, m) if !s.verified.iter().any(|(slot, _)| *slot == p) => {
                s.view.choice = Some(rengine_ui::ChatChoice {
                    provider: p,
                    model: m,
                    effort: Default::default(),
                });
                s.restore_choice();
                s.save_chat();
                s.view.message = if s.view.settings.user.turkish {
                    "Mesaj göndermek için seçtiğiniz hesabı bağlayın."
                } else {
                    "Connect the selected account to send a message."
                }
                .into();
                Ok(())
            }
            Request::SelectModel(p, m) => s.launch("Checking model access…", async move {
                Ok(Reply::Account(p, provider::chat::check_model(p, m).await?))
            }),
            Request::Ask(text, attachments) => self.ask(text, attachments),
            Request::ContextPolicy(auto, percent, limit) => self.set_policy(auto, percent, limit),
            Request::Compact(draft, attachments) => self.compact_now(&draft, &attachments),
            Request::Conversation(index) => s.switch_conversation(index),
            Request::MeshyConnect => {
                s.clear_meshy();
                s.launch("Approve REngine in your browser to connect Meshy…", async {
                    let (id, s) = meshy::connect_owned().await?;
                    Ok(Reply::Balance(id, s))
                })
            }
            Request::MeshyCheck => s.launch("Checking Meshy balance…", async {
                let (id, s) = meshy::check_owned().await?;
                Ok(Reply::Balance(id, s))
            }),
            Request::MeshyForget => s.launch("Disconnecting Meshy…", async {
                meshy::disconnect().await?;
                Ok(Reply::Disconnected)
            }),
            Request::Library => s.launch("Loading Meshy models…", async {
                Ok(Reply::Library(meshy::list().await?))
            }),
            Request::Character(index, local) => {
                s.resume_character(index, local, self.project.revision())
            }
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
        if let Some(why) = self.proposal_blocked() {
            self.studio.view.message = why;
            self.studio.view.error = true;
            return Ok(());
        }
        let s = &mut self.studio;
        // Nothing may cost credits or time that cannot end in the scene. The chat only talks.
        if self.room.view_only()
            && !matches!(s.pending, Some(Pending::Share(_) | Pending::Resume(..)))
        {
            return Err(Failure::Context(crate::room::VIEWER));
        }
        if let Some(review) = s.view.review.take()
            && !review.preview
            && !matches!(s.pending, Some(Pending::Share(_) | Pending::Resume(..)))
        {
            s.record_tool(
                "Approved once",
                &format!(
                    "{} · {}. Requires fresh approval to run again.",
                    review.title, review.confirm
                ),
                vec![],
            );
        }
        let revision = self.project.revision();
        match s.pending.take().ok_or(Failure::Missing)? {
            Pending::Resume(turn, target) => return self.resume_turn(turn, target),
            Pending::Share(share) => return self.approve_share(share),
            Pending::Character(job) => s.run_character(job, revision)?,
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
                self.room.rebased(base, revision).ok_or(Failure::Stale)?;
                self.build_model(shape, height, ratio, selected)?;
            }
            Pending::Apply(preview) => {
                if let Err(error) = self.apply_proposal(&preview.batch, preview.selected) {
                    self.camera = preview.camera;
                    self.prune_models();
                    return Err(error.into());
                }
                let changed = self.changed_objects(&preview.batch);
                self.studio.record_tool(
                    "Applied to scene",
                    &format!(
                        "{} edit(s) applied. Undo is available.",
                        preview.batch.ops.len()
                    ),
                    changed,
                );
                if let Some(job) = preview.character {
                    self.studio.view.message = if self.studio.character_applied(job).is_ok() {
                        "Player ready. Play · WASD / arrows to walk, Shift to run, Space to jump."
                            .into()
                    } else {
                        "Player applied. Could not update the local checkpoint.".into()
                    };
                    self.prune_models();
                    return Ok(());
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
            Reply::Discovered(id, mut ids) => {
                ids.retain(|s| rengine_ui::safe_model_id(s));
                if ids.is_empty() {
                    return Err(provider::Error::Model.into());
                }
                s.view.accounts.preview = Some((id, ids));
                s.view.message = "Choose a model, then test and save.".into();
            }
            Reply::SignedIn(row, ids) => return self.signed_in(*row, ids),
            Reply::Profile(data) => return self.checked_profile(*data),
            Reply::Measured(turn) => return self.measured_turn(*turn),
            Reply::Removed(id) => return s.remove_profile(id),
            Reply::CharacterFailed(job) => {
                s.remember(&job);
                return Err(Failure::CharacterTask);
            }
            Reply::Character(job) => s.next_character(job, self.project.revision())?,
            Reply::Account(p, m) => {
                s.view.connection_reason = match &s.view.active {
                    Some((old, previous)) if *old != p || *previous != m => format!(
                        "You switched from {} / {previous}. Access verified.",
                        old.label()
                    ),
                    _ => "You selected this profile. Access verified.".into(),
                };
                s.view.message = format!("{}  /  {m}  ·  {}", p.label(), s.view.connection_reason);
                s.verified_model(p, m)?;
            }
            Reply::Balance(id, summary) => {
                if s.meshy_owner != Some(id) {
                    s.clear_meshy();
                }
                s.meshy_owner = Some(id);
                s.restore_mesh_task(id);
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
                s.save_mesh_task()?;
                s.poll_task("Meshy accepted the request. Tracking progress…")?;
            }
            Reply::Progress(Task::Running(status)) => s.poll_task(&status)?,
            Reply::Progress(Task::Ready) => {
                s.view.ready = true;
                s.view.can_refine = s.untextured;
                s.view.resumable = false;
                s.view.message =
                    "Meshy model ready. Open Skills › Meshy to download or refine.".into();
            }
            Reply::Progress(Task::Failed) => {
                s.task = None;
                s.save_mesh_task()?;
                s.view.resumable = false;
                s.view.error = true;
                s.view.message = "Meshy reported a failed or canceled task.".into();
            }
            Reply::Blender(version) => {
                s.view.message = "Local Blender installation verified.".into();
                s.view.blender = Some(version);
            }
            Reply::Answer(base, selected, answer) => {
                s.view.message.clear();
                if !answer.text.trim().is_empty() {
                    s.record_answer(answer.text);
                }
                if let Some(proposal) = answer.proposal {
                    self.receive(Reply::Proposed(base, selected, proposal))?;
                }
            }
            Reply::Proposed(base, selected, proposal) => {
                let since = base;
                let base = (self.room)
                    .rebased(base, self.project.revision())
                    .ok_or(Failure::Stale)?;
                if self.room.view_only() {
                    return Err(Failure::Context(crate::room::VIEWER));
                }
                s.check_proposal(&proposal)?;
                match proposal {
                    Proposal::Character { prompt } => s.start_character(prompt, base)?,
                    Proposal::Scene(batch) if self.room.overtaken(since, &batch.ops) => {
                        return Err(Failure::Stale);
                    }
                    Proposal::Scene(mut batch) => {
                        batch.base_revision = base;
                        self.stage(batch, None)?;
                    }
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
        let Some(base) = self.room.rebased(base, self.project.revision()) else {
            // A completed download may have used quota. Keep the private bytes
            // available while the author decides whether to make a new preview.
            self.studio.review(
                Pending::Restage(asset),
                "The scene changed while the model was being prepared",
                "Preview this local copy against the latest scene? This uses no additional credits or downloads.".into(),
                "Preview copy",
            );
            return Ok(());
        };
        self.prune_models();
        let decoded = |model: &Model| {
            size_of_val(model.vertices())
                + model.skin_bytes()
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
        let (shape, entity) = asset
            .character
            .as_deref()
            .map(Build::identities)
            .unwrap_or_else(|| (EntityUid::generate(), EntityUid::generate()));
        if self.studio.models.contains_key(&shape) || self.project.entities().contains_key(&entity)
        {
            return Err(Failure::Duplicate);
        }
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
        let x = if asset.character.is_some() {
            1.35
        } else {
            slot as f32 * (size[0] + 0.35)
        };
        let mut transform = Transform {
            translation: [x, starter::GROUND + size[1] * 0.5, 2.4],
            rotation: [0., 0., 0., 1.],
            scale: size,
        };
        if asset.character.is_some() {
            transform.translation = self
                .player_spawn(entity, shape, transform)
                .ok_or(Failure::NoSpawn)?;
        }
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
            components: Default::default(),
            gameplay: None,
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
            if asset.character.is_some() {
                Some(format!(
                    "Player · {} triangles · 1.75 m · Idle / Walk / Run / Jump",
                    asset.model.triangles()
                ))
            } else {
                Some(format!(
                    "{} triangles  /  {:.2} m high",
                    asset.model.triangles(),
                    size[1]
                ))
            },
        )?;
        if let Some(Pending::Apply(preview)) = &mut self.studio.pending {
            preview.character = asset.character;
        }
        self.studio.models.insert(shape, asset.model);
        self.studio.blobs.insert(shape, asset.bytes);
        self.camera.focus(&transform);
        Ok(())
    }

    pub(super) fn prune_models(&mut self) {
        let s = &mut self.studio;
        s.models.retain(|id, _| {
            self.library.sources.contains_key(id)
                || self.history.references(*id)
                || self.room.references(*id)
                || self
                    .project
                    .all_objects()
                    .any(|item| item.shape == Shape::Mesh(*id))
        });
        s.blobs.retain(|id, _| s.models.contains_key(id));
    }

    pub(super) fn local_preview(
        &mut self,
        ops: Vec<SceneOp>,
        title: String,
    ) -> std::result::Result<(), String> {
        self.stage(
            OpBatch {
                base_revision: self.project.revision(),
                batch_id: Uuid::new_v4(),
                ops,
            },
            Some(title),
        )
        .map_err(|e| e.to_string())
    }
    fn stage(&mut self, batch: OpBatch, title: Option<String>) -> Result<()> {
        crate::history::check_edits(&self.project, &batch.ops)?;
        let mut project = self.project.clone();
        project.apply(&batch)?;
        if project.entities().len() > 4096 {
            return Err(ModelError::Limit.into());
        }
        let mut selected = self.selected;
        // Follow ordered operations, including updates to newly spawned entities.
        let mut details = Vec::new();
        let mut edits = BTreeMap::new();
        let mut sun = self.project.lighting();
        for op in &batch.ops {
            if let SceneOp::SetLighting { lighting } = op {
                let describe = |light: &rengine_core::Lighting| {
                    format!(
                        "Bearing {:.1}°   Elevation {:.1}°   {:.1} lux   RGB {:.3?}",
                        light.azimuth_degrees,
                        light.elevation_degrees,
                        light.illuminance_lux,
                        light.color
                    )
                };
                details.push(format!(
                    "Sun\n  − {}\n  + {}",
                    describe(&sun),
                    describe(lighting)
                ));
                sun = *lighting;
                continue;
            }
            if let SceneOp::SpawnEntity { entity, data } = op {
                selected = Some(*entity);
                edits.insert(*entity, data.clone());
                let [x, y, z] = data.transform.translation;
                details.push(format!(
                    "Add {}  ·  X {x:.2} m    Y {y:.2} m    Z {z:.2} m",
                    data.name
                ));
                continue;
            }
            if let SceneOp::Replace { entity, data } = op {
                selected = Some(*entity);
                details.push(format!("{}  ·  Apply texture", data.name));
                continue;
            }
            let entity = match op {
                SceneOp::UpdateTransform { entity, .. }
                | SceneOp::SetMaterial { entity, .. }
                | SceneOp::DeleteEntity { entity } => entity,
                _ => continue,
            };
            let item = match edits.entry(*entity) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(
                    self.project
                        .entities()
                        .get(entity)
                        .ok_or(Failure::Missing)?
                        .clone(),
                ),
            };
            match op {
                SceneOp::UpdateTransform { transform, .. } => {
                    let old = item.transform;
                    let mut changes = vec![item.name.clone()];
                    if old.translation != transform.translation {
                        changes.push(format!(
                            "  Position (m)  {:.3?} › {:.3?}",
                            old.translation, transform.translation
                        ));
                    }
                    if old.rotation != transform.rotation {
                        changes.push(format!(
                            "  Rotation (XYZW)  {:.4?} › {:.4?}",
                            old.rotation, transform.rotation
                        ));
                    }
                    if old.scale != transform.scale {
                        changes.push(format!(
                            "  Scale  {:.3?} › {:.3?}",
                            old.scale, transform.scale
                        ));
                    }
                    if changes.len() == 1 {
                        changes.push("  Transform unchanged".into());
                    }
                    details.push(changes.join("\n"));
                    item.transform = *transform;
                }
                SceneOp::SetMaterial { color, .. } => {
                    details.push(format!(
                        "{}  ·  sRGB {:.3?} › {color:.3?}",
                        item.name, item.color
                    ));
                    item.color = *color;
                }
                SceneOp::DeleteEntity { .. } => details.push(format!("Delete {}", item.name)),
                _ => {}
            }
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
            character: None,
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

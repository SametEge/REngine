//! Skills of the open project: kept by a worker thread, chosen for every chat request.
//!
//! The text of a skill has no authority. It leaves this computer only with a message that
//! the author sends, and only as data. A reply can use nothing but the tools the author has
//! permitted. The request offers no others, and the reply is checked here once more.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, TryRecvError},
    time::Duration,
};

use rengine_ai::provider::{
    Proposal,
    chat::{Context, Guide, Used, shortlist},
    context::Window,
};
use rengine_core::SceneOp;
use rengine_skills::{Candidate, Error, Skill, Store, Tool, chat, diff, looks_like_skill};
use rengine_ui::{
    Notice,
    hub::Screen,
    skills::{Busy, Command, Offer, Pick, Step},
};

use crate::EditorSession;

const CLOSED: &str = "Open a project first. Every project has its own skills.";
const PLAYING: &str = "Stop Play before changing skills.";
const REQUEST: &str = "Finish or dismiss the current request before changing skills.";
const PROFILE: &str = "The profile folder is not available. Skills cannot be stored.";
const LOADING: &str = "Skills are still loading.";
const WORKER: &str = "The local worker is unavailable.";
/// Skills that belong to the editor. The chat knows them without any installed text.
const BUILT_IN: [&str; 2] = ["meshy", "blender"];
/// A local disk answers a quick look within this time, so that the first hint is right.
const GLANCE: Duration = Duration::from_millis(5);
/// Names that are put in order when a model has no room for all of them.
const RANKED: usize = 8;

/// Why a message cannot go out with a skill, or why its reply was refused.
#[derive(Debug, thiserror::Error)]
pub(super) enum Problem {
    #[error("There is no skill called /{0} here. Open Skills to see the installed ones.")]
    Unknown(String),
    #[error("The skill /{0} is turned off. Turn it on under Skills.")]
    Off(String),
    #[error("Skills are still loading. Try again in a moment.")]
    Loading,
    #[error(
        "The skill /{0} is too long for this model. Choose a model with a larger context. Nothing sent."
    )]
    TooLong(String),
    #[error("The skill /{0} changed after this message was held. Send the message again.")]
    Changed(String),
    #[error(
        "The reply used a tool that this skill may not use. Nothing changed. See its permissions under Skills."
    )]
    Tool,
    #[error(transparent)]
    Store(#[from] Error),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Task {
    Load,
    /// Follows other windows and gives way to everything else.
    Refresh,
    Check,
    Save,
}

enum Report {
    /// The author has chosen a package in the system dialog.
    Chosen,
    Canceled,
    Loaded(Store, Option<Error>),
    Refreshed(Store, Result<bool, Error>),
    Checked(Result<Box<Offer>, Error>),
    /// The store follows the disk even after a refusal. The text is for the author.
    Saved(Store, Result<Option<String>, Error>),
    /// The thread ended without a result.
    Lost(Task),
}

/// One thread works at a time. Dropping the receiver cancels its result.
struct Job {
    task: Task,
    reports: mpsc::Receiver<Report>,
}

/// Whether the dragged file or folder is a skill. A thread looks at the disk.
struct Probe {
    path: PathBuf,
    answer: Option<bool>,
    reports: mpsc::Receiver<bool>,
}

/// Skills of one project and the part of them that the conversation uses.
#[derive(Default)]
pub(super) struct Skills {
    /// None without a profile or before the first project.
    folder: Option<PathBuf>,
    /// None until the folder has been read.
    store: Option<Store>,
    job: Option<Job>,
    /// Package that arrived while the store was busy.
    waiting: Option<PathBuf>,
    probe: Option<Probe>,
    shown: bool,
    /// Skill that guides this conversation, by name.
    pub(super) active: Option<String>,
    /// A held message is sent again exactly as it was: with this version, or with no skill.
    pub(super) pinned: Option<Option<Used>>,
    /// Tools of the request on its way. None if no skill narrows them.
    offered: Option<Vec<&'static str>>,
    /// Counts changes for the context meter.
    pub(super) stamp: u64,
    /// Answer of the system dialog in tests, which never open a real one.
    #[cfg(test)]
    chosen: Option<PathBuf>,
}

fn spawn<T: Send + 'static>(
    work: impl FnOnce(&mpsc::Sender<T>) -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (sender, reports) = mpsc::channel();
    // Without a thread the sender is dropped, and the next poll reports it.
    let _ = std::thread::Builder::new()
        .name("rengine-skills".into())
        .spawn(move || {
            let report = work(&sender);
            let _ = sender.send(report);
        });
    reports
}

/// Read a package and compare it with the installed skill of the same name.
fn check(store: &Store, path: &Path) -> Result<Box<Offer>, Error> {
    let candidate = Candidate::open(path)?;
    let installed = store.get(&candidate.package.manifest().name);
    Ok(Box::new(Offer {
        step: Step::from(store.change(&candidate)),
        seen: installed.map(|skill| skill.current.clone()),
        diff: installed
            .and_then(|skill| skill.package.as_deref())
            .map(|old| diff::compare(old, &candidate.package)),
        candidate,
    }))
}

/// Another kept version is an offer like any other, with the differences to the present one.
fn compare(store: &Store, name: &str, digest: &str) -> Result<Box<Offer>, Error> {
    let skill = store.get(name).ok_or(Error::Gone)?;
    let kept = skill.versions.iter().find(|v| v.digest == digest);
    let source = kept.ok_or(Error::Gone)?.source.clone();
    let package = store.package(name, digest)?;
    Ok(Box::new(Offer {
        step: Step::Back,
        seen: Some(skill.current.clone()),
        diff: skill
            .package
            .as_deref()
            .map(|now| diff::compare(now, &package)),
        candidate: Candidate {
            source,
            left_out: Vec::new(),
            warnings: package.warnings(),
            package,
        },
    }))
}

/// The exact version that goes out with a message.
fn used(skill: &Skill) -> Used {
    Used {
        name: skill.name.clone(),
        version: skill.manifest().and_then(|m| m.version.clone()),
        digest: skill.current.clone(),
    }
}

/// Names the reply may recommend. If a model has no room for all of them, the ones that
/// share words with the draft come first.
fn recommend(skills: &[Skill], draft: &str, room: usize) -> Vec<(String, String)> {
    let mut rest = chat::catalog(skills);
    let few = shortlist(rest.clone(), room);
    if few.len() == rest.len() {
        return few;
    }
    let mut first = Vec::new();
    // The draft is compared after every key, so nobody looks for names that cannot fit.
    while first.len() < RANKED && shortlist(first.clone(), room).len() == first.len() {
        let offered = rest
            .iter()
            .map(|(name, about)| (name.as_str(), about.as_str()));
        let best = chat::suggest(draft, offered);
        let Some(at) = best.and_then(|best| rest.iter().position(|(name, _)| name == best)) else {
            break;
        };
        first.push(rest.remove(at));
    }
    shortlist(first.into_iter().chain(rest), room)
}

/// Whether a request is full because of its skill. Then a shorter chat would not help.
pub(super) fn too_long(ctx: &Context, window: Window) -> Option<Problem> {
    let guide = ctx.guide.as_ref()?;
    (guide.tokens() > window.capacity() / 2).then(|| Problem::TooLong(guide.name.clone()))
}

/// One line for a review that sends a message with a skill.
pub(super) fn label(used: Option<&Used>, turkish: bool) -> String {
    let Some(used) = used else {
        return String::new();
    };
    let word = if turkish { "Beceri" } else { "Skill" };
    let version = used.version.as_deref().unwrap_or_default();
    format!("\n\n{word}: /{} {version}", used.name)
        .trim_end()
        .to_owned()
}

impl Skills {
    /// Read another project. Work for the one before has no receiver any more.
    fn open(&mut self, folder: Option<PathBuf>) {
        self.job = None;
        self.store = None;
        self.waiting = None;
        self.offered = None;
        self.stamp += 1;
        self.folder = folder;
        self.load();
    }

    fn load(&mut self) {
        if let Some(folder) = self.folder.clone() {
            self.start(Task::Load, move |_| {
                let (store, problem) = Store::open(folder);
                Report::Loaded(store, problem)
            });
        }
    }

    fn start(
        &mut self,
        task: Task,
        work: impl FnOnce(&mpsc::Sender<Report>) -> Report + Send + 'static,
    ) {
        self.job = Some(Job {
            task,
            reports: spawn(work),
        });
    }

    fn task(&self) -> Option<Task> {
        self.job.as_ref().map(|job| job.task)
    }

    fn report(&mut self) -> Option<Report> {
        let job = self.job.as_ref()?;
        let report = match job.reports.try_recv() {
            Ok(Report::Chosen) => return Some(Report::Chosen),
            Ok(report) => report,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Report::Lost(job.task),
        };
        self.job = None;
        Some(report)
    }

    /// A thread still works, so the window keeps drawing in the background.
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// The skills are being read or changed, so a held message has to wait.
    pub(super) fn settling(&self) -> bool {
        match self.task() {
            Some(Task::Save) => true,
            task => task.is_some() && self.store.is_none(),
        }
    }

    fn find(&self, name: &str) -> Result<&Skill, Problem> {
        let name = name.to_ascii_lowercase();
        let Some(store) = &self.store else {
            return Err(if self.folder.is_some() {
                Problem::Loading
            } else {
                Problem::Unknown(name)
            });
        };
        // A permission that is being switched off must not go out with a message.
        if self.task() == Some(Task::Save) {
            return Err(Problem::Loading);
        }
        match store.get(&name) {
            None => Err(Problem::Unknown(name)),
            Some(skill) if skill.package.is_none() => Err(Error::Broken(name).into()),
            Some(skill) if !skill.enabled => Err(Problem::Off(name)),
            Some(skill) => Ok(skill),
        }
    }

    fn resend<'a>(&self, used: &Used, draft: &'a str) -> Result<(&Skill, &'a str), Problem> {
        let request = match chat::command(draft) {
            Some(command) if command.name.eq_ignore_ascii_case(&used.name) => command.request,
            _ => draft,
        };
        match self.find(&used.name) {
            Ok(skill) if skill.current == used.digest => Ok((skill, request)),
            Err(Problem::Loading) => Err(Problem::Loading),
            _ => Err(Problem::Changed(used.name.clone())),
        }
    }

    /// The skill for a draft, and the request without its name. A name at the start wins
    /// over the skill of the conversation.
    fn call<'a>(&self, draft: &'a str) -> Result<(Option<&Skill>, &'a str), Problem> {
        if let Some(pinned) = &self.pinned {
            return match pinned {
                Some(used) => self
                    .resend(used, draft)
                    .map(|(skill, request)| (Some(skill), request)),
                None => Ok((None, draft)),
            };
        }
        if let Some(command) = chat::command(draft) {
            if BUILT_IN
                .iter()
                .any(|n| command.name.eq_ignore_ascii_case(n))
            {
                return Ok((None, draft));
            }
            return Ok((Some(self.find(command.name)?), command.request));
        }
        match &self.active {
            Some(name) => Ok((Some(self.find(name)?), draft)),
            None => Ok((None, draft)),
        }
    }

    /// Which version would go out with this draft, and what the provider would read.
    pub(super) fn plan(&self, draft: &str) -> Result<(Option<Used>, String), Problem> {
        let (skill, request) = self.call(draft)?;
        Ok((skill.map(used), request.to_owned()))
    }

    /// Put the skill for this draft into the request and return the text without its name.
    /// Without `strict` the draft is still being typed, and an unknown name is no mistake.
    pub(super) fn equip<'a>(
        &self,
        ctx: &mut Context,
        draft: &'a str,
        window: Window,
        strict: bool,
    ) -> Result<&'a str, Problem> {
        let (skill, request) = match self.call(draft) {
            Err(problem) if strict => return Err(problem),
            Err(_) => (None, draft),
            Ok(call) => call,
        };
        let room = window.capacity();
        if let Some((skill, package)) = skill.and_then(|s| Some((s, s.package.as_deref()?))) {
            let prompt = chat::prompt(package);
            let mut guide = Guide {
                name: skill.name.clone(),
                instructions: prompt.body,
                files: prompt.files,
                waiting: prompt.waiting,
                tools: skill.tools().into_iter().map(Tool::name).collect(),
            };
            // The chat and the scene need the other half.
            guide.fit(room / 2);
            ctx.guide = Some(guide);
        } else if let Some(store) = &self.store {
            ctx.catalog = recommend(store.skills(), draft, room / 16);
        }
        Ok(request)
    }

    /// Remember which tools the running request has offered.
    pub(super) fn sent(&mut self, guide: Option<&Guide>) {
        self.offered = guide.map(|guide| guide.tools.clone());
    }

    /// Tools a skill may use now. An approval for a held message depends on them.
    pub(super) fn tools(&self, name: &str) -> Vec<&'static str> {
        self.find(name).map_or_else(
            |_| Vec::new(),
            |skill| skill.tools().into_iter().map(Tool::name).collect(),
        )
    }

    /// Refuse a reply that goes beyond the skill it was asked with.
    pub(super) fn check(&self, proposal: &Proposal) -> Result<(), Problem> {
        let Some(offered) = &self.offered else {
            return Ok(());
        };
        let may = |tool: Tool| offered.contains(&tool.name());
        let allowed = match proposal {
            Proposal::Meshy { .. } | Proposal::Character { .. } => may(Tool::Meshy),
            Proposal::Blender { .. } => may(Tool::Blender),
            Proposal::Scene(batch) => batch.ops.iter().all(|op| match op {
                SceneOp::SpawnEntity { .. } => may(Tool::Spawn),
                SceneOp::UpdateTransform { .. } => may(Tool::Transform),
                SceneOp::SetMaterial { .. } => may(Tool::Material),
                SceneOp::SetLighting { .. } => may(Tool::Lighting),
                SceneOp::DeleteEntity { .. } => may(Tool::Delete),
                // The chat has no tool for any other edit.
                _ => false,
            }),
        };
        if allowed { Ok(()) } else { Err(Problem::Tool) }
    }

    /// Whether the one dragged path is a skill. Unknown counts as no until the disk answers.
    pub(super) fn probe(&mut self, path: Option<&Path>) -> bool {
        let Some(path) = path else {
            self.probe = None;
            return false;
        };
        if self.probe.as_ref().is_none_or(|probe| probe.path != path) {
            let target = path.to_owned();
            let reports = spawn(move |_| looks_like_skill(&target));
            self.probe = Some(Probe {
                path: path.to_owned(),
                answer: reports.recv_timeout(GLANCE).ok(),
                reports,
            });
        }
        self.probe.as_mut().is_some_and(|probe| {
            let news = || probe.reports.try_recv().ok();
            probe.answer = probe.answer.or_else(news);
            probe.answer == Some(true)
        })
    }
}

impl EditorSession {
    /// Read the skills of the project that was just opened. They stay in the profile of
    /// this computer: a project folder from someone else cannot bring approved ones.
    pub(super) fn load_skills(&mut self, project: &str) {
        let root = self.studio.character_dir.as_deref().and_then(Path::parent);
        let folder = root.map(|root| root.join("skills").join(project));
        self.files.view.skills = Default::default();
        self.studio.skills.open(folder);
    }

    fn skill_obstacle(&self) -> Option<&'static str> {
        let skills = &self.studio.skills;
        if self.files.view.screen != Screen::Editor {
            Some(CLOSED)
        } else if self.play.is_some() {
            Some(PLAYING)
        } else if self.studio.active() {
            Some(REQUEST)
        } else if skills.folder.is_none() {
            Some(PROFILE)
        } else if skills.store.is_none() {
            Some(LOADING)
        } else {
            None
        }
    }

    /// Take over finished work and show the present state.
    pub(super) fn poll_skills(&mut self) {
        if let Some(report) = self.studio.skills.report() {
            self.finish_skill_work(report);
        }
        self.leave_missing_skill();
        let blocked = self.skill_obstacle();
        let view = &mut self.files.view.skills;
        view.blocked = blocked;
        if view.active != self.studio.skills.active {
            view.active.clone_from(&self.studio.skills.active);
        }
    }

    fn adopt_skills(&mut self, store: Store) {
        self.files.view.skills.skills = store.skills().to_vec();
        let skills = &mut self.studio.skills;
        skills.store = Some(store);
        skills.stamp += 1;
    }

    fn finish_skill_work(&mut self, report: Report) {
        let error = |error: &Error| Some(Notice::error(error.to_string()));
        match report {
            Report::Chosen => {
                self.files.view.skills.busy = Some(Busy::Checking);
                return;
            }
            // Nothing is different on the disk.
            Report::Refreshed(_, Ok(false)) => {}
            Report::Canceled => self.files.view.skills.busy = None,
            Report::Loaded(store, problem) => {
                self.adopt_skills(store);
                if let Some(problem) = &problem {
                    self.files.view.skills.notice = error(problem);
                    self.message = error(problem);
                }
            }
            Report::Refreshed(store, result) => {
                self.adopt_skills(store);
                if let Err(problem) = &result {
                    self.files.view.skills.notice = error(problem);
                }
            }
            Report::Checked(result) => {
                let view = &mut self.files.view.skills;
                view.busy = None;
                match result {
                    Ok(offer) => view.offer = Some(*offer),
                    Err(problem) => view.notice = error(&problem),
                }
            }
            Report::Saved(store, result) => {
                self.adopt_skills(store);
                let view = &mut self.files.view.skills;
                view.busy = None;
                // Another attempt can work for these, and the author has read the offer.
                if !matches!(result, Err(Error::Busy | Error::Storage)) {
                    view.offer = None;
                }
                view.notice = match &result {
                    Ok(text) => text.clone().map(Notice::info),
                    Err(problem) => error(problem),
                };
                // The author has just decided this and needs no further word about it.
                if self.missing_skill().is_some() {
                    self.studio.set_skill(None);
                }
            }
            // The next look at the window tries again.
            Report::Lost(Task::Refresh) => {}
            Report::Lost(task) => {
                let view = &mut self.files.view.skills;
                view.busy = None;
                view.notice = match task {
                    // Reading a package from someone else is the only part that can fail so.
                    Task::Check => error(&Error::Damaged),
                    _ => Some(Notice::error(WORKER)),
                };
                self.studio.skills.waiting = None;
            }
        }
        if let Some(path) = self.studio.skills.waiting.take() {
            self.check_package(path);
        }
    }

    /// Name of the conversation's skill if it cannot be used any more.
    fn missing_skill(&self) -> Option<&str> {
        let skills = &self.studio.skills;
        let name = skills.active.as_deref()?;
        let ready = skills.store.as_ref()?.get(name).is_some_and(Skill::ready);
        (!ready).then_some(name)
    }

    /// A skill can disappear in another window or with its file. The chat goes on.
    fn leave_missing_skill(&mut self) {
        let Some(name) = self.missing_skill() else {
            return;
        };
        self.message = Some(Notice::error(format!(
            "The skill /{name} is no longer available. The chat continues without it."
        )));
        self.studio.set_skill(None);
    }

    /// Follow changes of another window or in Explorer, without disturbing other work.
    pub(super) fn refresh_skills(&mut self) {
        let active = self.studio.active();
        let skills = &mut self.studio.skills;
        if active || skills.busy() {
            return;
        }
        match skills.store.clone() {
            Some(mut store) => skills.start(Task::Refresh, move |_| {
                let result = store.refresh();
                Report::Refreshed(store, result)
            }),
            // The first attempt did not get a thread.
            None => skills.load(),
        }
    }

    /// The list is read again when its window opens.
    pub(super) fn show_skills(&mut self, open: bool) {
        let before = std::mem::replace(&mut self.studio.skills.shown, open);
        if open && !before {
            self.refresh_skills();
        }
    }

    /// Check a package. Nothing is stored before the author has read and approved it.
    pub(super) fn check_package(&mut self, path: PathBuf) {
        let obstacle = self.skill_obstacle().filter(|reason| *reason != LOADING);
        let view = &mut self.files.view.skills;
        view.notice = obstacle.map(Notice::error);
        if obstacle.is_some() {
            return;
        }
        view.busy = Some(Busy::Checking);
        view.offer = None;
        let skills = &mut self.studio.skills;
        match skills.store.clone() {
            Some(store) if skills.task() != Some(Task::Save) => {
                skills.start(Task::Check, move |_| Report::Checked(check(&store, &path)));
            }
            _ => {
                skills.waiting = Some(path);
                if !skills.busy() {
                    skills.load();
                }
            }
        }
    }

    /// Carry out one decision from the skill window or the chat.
    pub(super) fn skill_command(&mut self, command: Command) {
        match command {
            Command::Use(name) => self.use_skill(name),
            Command::Dismiss => {
                let skills = &mut self.studio.skills;
                skills.waiting = None;
                if skills.task() == Some(Task::Check) {
                    skills.job = None;
                }
                let saving = skills.task() == Some(Task::Save);
                let view = &mut self.files.view.skills;
                view.busy = saving.then_some(Busy::Saving);
                view.offer = None;
                view.notice = None;
            }
            command => self.change_skills(command),
        }
    }

    fn use_skill(&mut self, name: Option<String>) {
        let skills = &self.studio.skills;
        let found = name
            .map(|name| skills.find(&name).map(|skill| skill.name.clone()))
            .transpose();
        let view = &mut self.studio.view;
        match found {
            Err(problem) => {
                view.message = problem.to_string();
                view.error = true;
            }
            Ok(name) => {
                if std::mem::take(&mut view.error) {
                    view.message.clear();
                }
                self.studio.set_skill(name);
            }
        }
    }

    fn change_skills(&mut self, command: Command) {
        let obstacle = self.skill_obstacle();
        let view = &mut self.files.view.skills;
        // The window offers no other change until the running step is done.
        if view.busy.is_some() {
            return;
        }
        view.notice = obstacle.map(Notice::error);
        let Some(store) = self.studio.skills.store.clone() else {
            return;
        };
        if obstacle.is_some() {
            return;
        }
        match command {
            Command::Use(_) | Command::Dismiss => {}
            Command::Choose(pick) => {
                let dialog = self.skill_dialog(pick);
                let view = &mut self.files.view.skills;
                view.offer = None;
                view.busy = Some(Busy::Choosing);
                self.studio.skills.start(Task::Check, move |reports| {
                    let Some(path) = dialog() else {
                        return Report::Canceled;
                    };
                    let _ = reports.send(Report::Chosen);
                    Report::Checked(check(&store, &path))
                });
            }
            Command::Compare(name, digest) => {
                view.offer = None;
                view.busy = Some(Busy::Checking);
                self.studio.skills.start(Task::Check, move |_| {
                    Report::Checked(compare(&store, &name, &digest))
                });
            }
            Command::Approve(digest) => self.approve_skill(store, digest),
            Command::Enable(name, on) => self.save_skills(store, move |store| {
                store.enable(&name, on)?;
                let state = if on { "on" } else { "off" };
                Ok(Some(format!("Skill turned {state}: {name}")))
            }),
            Command::Permit(name, tool, allowed) => self.save_skills(store, move |store| {
                store.permit(&name, tool, allowed)?;
                Ok(None)
            }),
            Command::Remove(name) => self.save_skills(store, move |store| {
                store.remove(&name)?;
                Ok(Some(format!("Skill removed: {name}")))
            }),
        }
    }

    /// Store exactly the version that was on the screen.
    fn approve_skill(&mut self, store: Store, digest: String) {
        let view = &mut self.files.view.skills;
        let shown = view
            .offer
            .as_ref()
            .filter(|offer| offer.candidate.package.digest() == digest);
        let Some(offer) = shown else {
            view.offer = None;
            view.notice = Some(Notice::error(Error::Stale.to_string()));
            return;
        };
        let (step, seen) = (offer.step, offer.seen.clone());
        let candidate = offer.candidate.clone();
        self.save_skills(store, move |store| {
            let name = &candidate.package.manifest().name;
            let done = match step {
                Step::Same => return Ok(None),
                Step::Back => {
                    store.roll_back(name, &digest, seen.as_deref().ok_or(Error::Stale)?)?;
                    "Skill version changed"
                }
                Step::Install => {
                    store.install(&candidate, seen.as_deref())?;
                    "Skill added"
                }
                Step::Update | Step::Replace => {
                    store.install(&candidate, seen.as_deref())?;
                    "Skill updated"
                }
            };
            Ok(Some(format!("{done}: {name}")))
        });
    }

    fn save_skills(
        &mut self,
        mut store: Store,
        change: impl FnOnce(&mut Store) -> Result<Option<String>, Error> + Send + 'static,
    ) {
        self.files.view.skills.busy = Some(Busy::Saving);
        self.studio.skills.start(Task::Save, move |_| {
            let result = change(&mut store);
            Report::Saved(store, result)
        });
    }

    /// The system dialog, opened by the worker. An owned one cannot get lost behind the
    /// editor.
    #[cfg(all(windows, not(test)))]
    fn skill_dialog(
        &self,
        pick: Pick,
    ) -> impl FnOnce() -> Option<PathBuf> + Send + 'static + use<> {
        let dialog = rfd::FileDialog::new().add_filter("SKILL.md · ZIP", &["md", "zip", "skill"]);
        let dialog = match &self.window {
            Some(window) => dialog.set_parent(window.as_ref()),
            None => dialog,
        };
        move || match pick {
            Pick::File => dialog.pick_file(),
            Pick::Folder => dialog.pick_folder(),
        }
    }

    #[cfg(any(not(windows), test))]
    fn skill_dialog(&self, _: Pick) -> impl FnOnce() -> Option<PathBuf> + Send + 'static + use<> {
        #[cfg(test)]
        let path = self.studio.skills.chosen.clone();
        #[cfg(not(test))]
        let path = None;
        move || path
    }
}

#[cfg(test)]
pub(super) mod tests;

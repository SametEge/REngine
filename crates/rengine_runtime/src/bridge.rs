//! Work of external AI programs in the open editor.
//!
//! A program reaches the editor through a local connection that only the same person can open,
//! and only while that person has switched it on. Its questions arrive on threads of their own
//! and are answered here, on the thread of the editor, between two frames. Slow steps go back
//! to the thread of the program that asked.
//!
//! A program that the person let into a project can read the scene. A change is only ever a
//! preview on the same path as the proposals of the built-in assistant, and nothing but a click
//! of the person applies it. Chats, accounts, keys and folders are never part of an answer.

use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use rengine_ai::provider::profiles::now;
use rengine_core::EntityUid;
use rengine_mcp::{
    Agent, Permissions,
    access::Access,
    link::{Reply, Status},
    setup::Report,
    tools::{Answer, Call, Files, Permission, ReadScene, Refusal, answer::Scene},
};
use rengine_ui::{
    Panels,
    connect::{self, Command, Event, What},
    hub::{self, Screen},
};
use uuid::Uuid;

use crate::EditorSession;

mod door;
mod export;
mod incoming;
mod play;
mod proposal;
mod setup;
mod store;
#[cfg(test)]
pub(crate) mod tests;

use door::{Ask, Door, Question, Step};

/// Asks the event loop to look at new messages, also while the window is hidden.
pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

/// Requests in the list for the person.
const RECENT: usize = 20;
/// Longest time for messages before the next frame. The rest waits for the pass after it.
const SHARE: Duration = Duration::from_millis(4);

/// Everything that reaches the thread of the editor.
enum Message {
    /// Programs can connect to this door now.
    Opened(u64),
    /// The door does not work.
    Closed(u64),
    Question(Question),
    /// A program that announced itself is gone.
    Left(u64),
    Stored(store::Stored),
    /// Programs on this computer and their entries in a project.
    Found(Uuid, Vec<(Agent, Report)>),
    /// A setup or removal ended. The report has the reason if it stopped.
    Setup(Uuid, Agent, Report),
}

/// Result of slow work on the thread of a program.
enum Done {
    Plan(Box<proposal::Planned>),
    File(Box<incoming::Loaded>),
    /// Nothing is left to do for the editor.
    Answer(Result<Answer, Refusal>),
}

/// Slow work. It can ask whether the person closed the connection in the meantime.
type Work = Box<dyn FnOnce(&dyn Fn() -> bool) -> Done + Send>;

/// How the editor continues after a tool call.
enum Next {
    Answer(Answer),
    Work(Work),
}

/// State of the connection. It outlives the projects.
pub(super) struct Bridge {
    /// Folder of the profile. Without it nothing is stored and nothing listens.
    root: Option<PathBuf>,
    /// Program that the agents start.
    server: PathBuf,
    wake: Wake,
    sender: mpsc::Sender<Message>,
    messages: mpsc::Receiver<Message>,
    access: Access,
    writer: Option<store::Writer>,
    /// Decisions of the person that are not in the file yet.
    unwritten: usize,
    door: Option<Door>,
    /// Number of the last door, so that nothing from an older one is answered.
    doors: u64,
    /// Running programs by connection, with the project that each one is connected to.
    running: BTreeMap<u64, (Agent, Uuid)>,
    /// A look at the installed programs is on its way.
    searching: bool,
    /// Project that everything below belongs to, or nil.
    project: Uuid,
    proposal: Option<proposal::Proposal>,
    decided: VecDeque<proposal::Decided>,
    changes: Vec<proposal::Change>,
    staged: BTreeMap<EntityUid, incoming::Staged>,
    played: play::Played,
    /// How long a preview has to be visible before a click on Apply counts.
    look: Duration,
}

impl Default for Bridge {
    fn default() -> Self {
        let (sender, messages) = mpsc::channel();
        Self {
            root: None,
            server: PathBuf::new(),
            wake: Arc::new(|| {}),
            sender,
            messages,
            access: Access::default(),
            writer: None,
            unwritten: 0,
            door: None,
            doors: 0,
            running: BTreeMap::new(),
            searching: false,
            project: Uuid::nil(),
            proposal: None,
            decided: VecDeque::new(),
            changes: vec![],
            staged: BTreeMap::new(),
            played: play::Played::default(),
            look: proposal::LOOK,
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some(door) = self.door.take() {
            door.end(Duration::from_secs(1));
        }
    }
}

impl Bridge {
    /// Files that wait for the first approved preview that uses them.
    pub(super) fn holds(&self, source: EntityUid) -> bool {
        self.staged
            .values()
            .any(|file| file.resource.source == source)
    }

    /// Change the permissions now, and in the file of the person right after that.
    fn permit(&mut self, edit: impl Fn(&mut Access) + Send + 'static) {
        edit(&mut self.access);
        if let Some(writer) = &self.writer {
            self.unwritten += 1;
            writer.write(edit);
        }
    }

    /// What the person decided about a program in the open project, also while the switch is off.
    fn granted(&self, agent: Agent) -> Option<Permissions> {
        self.access
            .projects
            .get(&self.project)?
            .get(&agent)
            .copied()
    }

    /// Post messages from another thread.
    fn mailbox(&self) -> impl Fn(Message) + Send + Clone + use<> {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        move |message| {
            // The editor may already be closing.
            if sender.send(message).is_ok() {
                wake();
            }
        }
    }
}

impl EditorSession {
    /// Read the switch and the permissions, and open the connection if the person left it on.
    pub(super) fn start_bridge(&mut self, wake: Wake) {
        let root = self.studio.character_dir.as_deref().and_then(Path::parent);
        let Some(root) = root.map(Path::to_owned) else {
            return;
        };
        self.bridge.wake = wake;
        self.bridge.server = setup::program();
        match Access::load(&root) {
            Ok(access) => self.bridge.access = access,
            // Nothing is allowed after damage. The next decision of the person writes a new file.
            Err(_) => self.files.view.connect.trouble = Some(store::DAMAGED.into()),
        }
        let post = self.bridge.mailbox();
        let known = self.bridge.access.clone();
        self.bridge.writer = store::Writer::start(root.clone(), known, move |stored| {
            post(Message::Stored(stored));
        });
        self.bridge.root = Some(root);
        if self.bridge.access.enabled {
            self.open_door();
        }
        self.show_programs();
    }

    fn open_door(&mut self) {
        let bridge = &mut self.bridge;
        let Some(root) = bridge.root.clone().filter(|_| bridge.door.is_none()) else {
            return;
        };
        bridge.doors += 1;
        let view = &mut self.files.view.connect;
        view.trouble = None;
        match Door::open(root, bridge.doors, bridge.mailbox()) {
            Ok(door) => {
                bridge.door = Some(door);
                view.access = connect::Access::Opening;
            }
            Err(_) => {
                view.access = connect::Access::Failed;
                view.trouble = Some(door::BLOCKED.into());
            }
        }
    }

    /// End every connection. What the person has not approved yet disappears with it.
    fn close_door(&mut self) {
        self.bridge.door = None;
        self.bridge.running.clear();
        for agent in Agent::ALL {
            self.forget_agent(agent);
        }
        let view = &mut self.files.view.connect;
        view.access = connect::Access::Off;
        view.trouble = None;
    }

    /// Take back everything of one program that the person has not approved.
    fn forget_agent(&mut self, agent: Agent) {
        if self
            .bridge
            .proposal
            .as_ref()
            .is_some_and(|proposal| proposal.agent == agent)
        {
            self.drop_proposal();
        }
        self.drop_staged(Some(agent));
    }

    /// Project in the editor window. The project center shows none, and the example scene from
    /// the first start belongs to nobody.
    fn open_project_id(&self) -> Option<Uuid> {
        let open = matches!(self.files.view.screen, Screen::Editor | Screen::Confirm);
        (open && !self.files.id.is_nil()).then_some(self.files.id)
    }

    /// Answer everything that arrived. The result says whether the window has to be drawn.
    pub(super) fn poll_bridge(&mut self, panels: &mut Panels) -> bool {
        let mut visible = self.follow_project();
        visible |= self.follow_proposal();
        self.follow_play();
        let start = Instant::now();
        while let Ok(message) = self.bridge.messages.try_recv() {
            visible |= self.receive_message(message, panels);
            if start.elapsed() > SHARE {
                (self.bridge.wake)();
                break;
            }
        }
        if visible {
            self.show_programs();
        }
        visible
    }

    /// Whether the person can see a difference.
    fn receive_message(&mut self, message: Message, panels: &mut Panels) -> bool {
        let current = self.bridge.door.is_some().then_some(self.bridge.doors);
        let view = &mut self.files.view.connect;
        match message {
            Message::Question(question) => {
                return self.answer_question(question, current, panels);
            }
            Message::Opened(door) if current == Some(door) => {
                view.access = connect::Access::Ready;
            }
            Message::Closed(door) if current == Some(door) => {
                self.bridge.door = None;
                self.bridge.running.clear();
                view.access = connect::Access::Failed;
                view.trouble = Some(door::BLOCKED.into());
            }
            Message::Opened(_) | Message::Closed(_) => return false,
            Message::Left(client) => return self.bridge.running.remove(&client).is_some(),
            Message::Stored(stored) => return self.receive_permissions(stored),
            Message::Found(project, reports) => {
                self.bridge.searching = false;
                for (agent, report) in reports {
                    self.show_report(project, agent, report);
                }
                // Another project was opened during the search.
                if project != self.bridge.project {
                    self.search_programs();
                }
            }
            Message::Setup(project, agent, report) => self.finish_setup(project, agent, report),
        }
        true
    }

    /// Follow the file. Another window of the editor can change it as well.
    fn receive_permissions(&mut self, stored: store::Stored) -> bool {
        self.bridge.unwritten = self.bridge.unwritten.saturating_sub(stored.edits);
        let Some(access) = stored.access else {
            self.files.view.connect.trouble = Some(store::UNSAVED.into());
            return true;
        };
        let trouble = &mut self.files.view.connect.trouble;
        let old = matches!(trouble.as_deref(), Some(store::UNSAVED | store::DAMAGED));
        let solved = old && stored.edits > 0;
        if solved {
            *trouble = None;
        }
        // An answer to an older decision must not cover a newer one.
        if self.bridge.unwritten > 0 || self.bridge.access == access {
            return solved;
        }
        self.bridge.access = access;
        if self.bridge.access.enabled {
            self.open_door();
        } else if self.bridge.door.is_some() {
            self.close_door();
        }
        for agent in Agent::ALL {
            if self
                .bridge
                .granted(agent)
                .is_none_or(|granted| !granted.edit)
            {
                self.forget_agent(agent);
            }
        }
        true
    }

    fn answer_question(
        &mut self,
        question: Question,
        current: Option<u64>,
        panels: &mut Panels,
    ) -> bool {
        let Question {
            door,
            client,
            agent,
            project,
            ask,
            reply,
        } = question;
        let (step, visible) = match ask {
            _ if current != Some(door) => {
                let gone = Reply::Refused(Refusal::NotConnected(agent));
                (Step::End(gone), false)
            }
            Ask::Attend => {
                let new = self.bridge.running.insert(client, (agent, project));
                let status = Reply::Status(self.status_for(agent, project));
                (Step::Answer(status), new.is_none())
            }
            Ask::Status => {
                let status = Reply::Status(self.status_for(agent, project));
                (Step::Answer(status), false)
            }
            Ask::Open => return self.open_for(agent, project, &reply, panels),
            Ask::Tool(call) => {
                let what = kind(&call);
                let next = self.call(agent, project, *call);
                (self.conclude(agent, project, what, next), true)
            }
            Ask::Done(what, done) => {
                let next = self.finish(agent, project, done);
                (self.conclude(agent, project, what, next), true)
            }
        };
        // The program may be gone already.
        let _ = reply.send(step);
        visible
    }

    /// Write a finished call into the list for the person, and pass its result on.
    fn conclude(
        &mut self,
        agent: Agent,
        project: Uuid,
        what: Option<What>,
        next: Result<Next, Refusal>,
    ) -> Step {
        let (what, count) = match &next {
            Ok(Next::Work(_)) => (what, None),
            // An undo is a proposal like every other change until the person agrees.
            Ok(Next::Answer(Answer::Preview(preview))) => {
                (Some(What::Proposed), Some(preview.changes.len()))
            }
            _ => (what, Some(0)),
        };
        if let (Some(what), Some(count)) = (what, count)
            && project == self.bridge.project
        {
            self.log(agent, what, count, next.is_err());
        }
        match next {
            Ok(Next::Work(work)) => Step::Work(work),
            Ok(Next::Answer(answer)) => Step::Answer(Reply::Done(answer)),
            Err(refusal) => Step::Answer(Reply::Refused(refusal)),
        }
    }

    /// What one program may know about this window. It learns nothing about other projects.
    fn status_for(&mut self, agent: Agent, project: Uuid) -> Status {
        let allowed = self.bridge.access.allowed(agent, project);
        if allowed.is_none() {
            return Status::default();
        }
        let center = self.files.view.screen == Screen::Center;
        if self.open_project_id() != Some(project) {
            return Status {
                center,
                allowed,
                ..Default::default()
            };
        }
        Status {
            project: Some(project),
            name: self.files.view.name().to_owned(),
            center,
            unsaved: self.unsaved(),
            playing: self.play.is_some(),
            review: self.studio.active(),
            allowed,
        }
    }

    /// Open the connected project from the project center, as a click on its card would. The
    /// program gets its answer first, because a large project takes a while.
    fn open_for(
        &mut self,
        agent: Agent,
        project: Uuid,
        reply: &mpsc::Sender<Step>,
        panels: &mut Panels,
    ) -> bool {
        let folder = match self.folder_for(agent, project) {
            Ok(folder) => folder,
            Err(refusal) => {
                let _ = reply.send(Step::Answer(Reply::Refused(refusal)));
                return false;
            }
        };
        let status = self.status_for(agent, project);
        let _ = reply.send(Step::Answer(Reply::Status(status)));
        let Some(folder) = folder else { return false };
        self.project_command(hub::Command::Open(folder, Some(project)), panels);
        if self.open_project_id() == Some(project) {
            self.follow_project();
            self.log(agent, What::Opened, 0, false);
        }
        self.call_person();
        true
    }

    /// Folder of a project that can be opened now, or nothing if it is open already.
    fn folder_for(&self, agent: Agent, project: Uuid) -> Result<Option<PathBuf>, Refusal> {
        if self.bridge.access.allowed(agent, project).is_none() {
            return Err(Refusal::NotConnected(agent));
        }
        if self.open_project_id() == Some(project) {
            return Ok(None);
        }
        if self.files.view.screen != Screen::Center {
            return Err(Refusal::Busy(
                "another project is open. Ask the user to open this project in REngine.".into(),
            ));
        }
        let row = self.files.view.recent.iter().find(|row| row.id == project);
        row.filter(|row| !row.missing)
            .map(|row| Some(row.folder.clone()))
            .ok_or_else(|| {
                Refusal::Failed(
                    "The project is not in the list of the project center, or its folder was moved. Ask the user to open it."
                        .into(),
                )
            })
    }

    /// Show in the task bar that the editor waits. The person is in another program right now.
    fn call_person(&self) {
        #[cfg(windows)]
        if let Some(window) = &self.window
            && !window.has_focus()
        {
            window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
        }
    }

    /// Permission of a program for the project in the window. This runs before every single
    /// step, so that a permission that was taken back never works a moment longer.
    fn entry(&self, agent: Agent, project: Uuid) -> Result<Permissions, Refusal> {
        let allowed = self.bridge.access.allowed(agent, project);
        let allowed = allowed.ok_or(Refusal::NotConnected(agent))?;
        if self.open_project_id() != Some(project) {
            return Err(Refusal::NotOpen);
        }
        Ok(allowed)
    }

    fn call(&mut self, agent: Agent, project: Uuid, call: Call) -> Result<Next, Refusal> {
        self.entry(agent, project)?.check(&call)?;
        match call {
            Call::ReadScene(question) => self.read_scene(agent, &question),
            Call::ImportFile(wish) => self.read_incoming(wish.file),
            Call::PreviewChanges(changes) => self.plan_changes(agent, changes),
            Call::ApplyPreview(wish) => self.decision(agent, wish.preview),
            Call::DiscardPreview(wish) => self.withdraw(agent, wish.preview),
            Call::UndoChange(_) => self.propose_undo(agent),
            Call::StartPlay(_) => self.start_play_for(agent),
            Call::StopPlay(_) => self.stop_play_for(agent),
            Call::ReadPlay(_) => Ok(self.play_state()),
            Call::TestPlay(_) => Ok(self.test_play()),
            Call::CheckExport(wish) => Ok(self.check_export_for(wish.target)),
        }
    }

    /// Continue after slow work. The person may have changed everything in the meantime.
    fn finish(&mut self, agent: Agent, project: Uuid, done: Done) -> Result<Next, Refusal> {
        let allowed = self.entry(agent, project)?;
        match done {
            Done::Answer(answer) => answer.map(Next::Answer),
            _ if !allowed.edit => Err(Refusal::NotAllowed(Permission::Edit)),
            Done::Plan(plan) => self.propose(agent, *plan),
            Done::File(file) => self.stage_file(agent, *file),
        }
    }

    fn read_scene(&mut self, agent: Agent, question: &ReadScene) -> Result<Next, Refusal> {
        let own = self
            .bridge
            .proposal
            .as_ref()
            .is_some_and(|p| p.agent == agent);
        if question.preview && !own {
            return Err(Refusal::NoPreview);
        }
        let unsaved = self.unsaved();
        let scene = match self.studio.preview() {
            Some(scene) if question.preview => scene,
            _ => &self.project,
        };
        let models = &self.studio.models;
        let files = Files {
            staged: &BTreeMap::new(),
            size: &|source| models.get(&source).map(|model| model.size()),
        };
        let mut found = Scene::read(question, scene, &files);
        found.project = self.files.view.name().to_owned();
        found.unsaved = unsaved;
        found.preview = question.preview;
        found.selected = self.selected;
        Ok(Next::Answer(Answer::Scene(Box::new(found))))
    }

    /// A change needs the permission of a shared room as well.
    fn may_edit(&self) -> Result<(), Refusal> {
        if self.room.view_only() {
            return Err(Refusal::Busy(
                "the user can only look around in this shared room. Its owner has to allow editing first."
                    .into(),
            ));
        }
        Ok(())
    }

    /// The editor can take a preview of this program right now.
    fn free_for(&self, agent: Agent) -> Result<(), Refusal> {
        let busy = |text: &str| Err(Refusal::Busy(text.into()));
        let own = self
            .bridge
            .proposal
            .as_ref()
            .is_some_and(|p| p.agent == agent);
        if self.play.is_some() {
            Err(Refusal::Playing)
        } else if self.files.view.screen != Screen::Editor {
            busy("the user has to answer a question in the editor first.")
        } else if self.studio.active() && !own {
            busy("the user has to decide about another request first. Try again later.")
        } else if self.files.view.importing {
            busy("the user is importing a file. Try again in a moment.")
        } else if self.dragged.is_some() {
            busy("the user is moving an object. Try again in a moment.")
        } else {
            Ok(())
        }
    }

    /// Everything that belongs to a project ends with it.
    fn follow_project(&mut self) -> bool {
        let project = self.open_project_id().unwrap_or_default();
        if self.bridge.project == project {
            return false;
        }
        self.drop_proposal();
        self.drop_staged(None);
        let bridge = &mut self.bridge;
        bridge.project = project;
        bridge.decided.clear();
        bridge.changes.clear();
        bridge.played = play::Played::default();
        let view = &mut self.files.view.connect;
        view.recent.clear();
        view.folder = (!project.is_nil()).then(|| self.files.folder.clone());
        for program in view.programs.values_mut() {
            *program = connect::Program {
                found: program.found,
                ..Default::default()
            };
        }
        // The files of the setup are only worth a look when somebody uses the connection.
        if !project.is_nil() && self.bridge.access.enabled {
            self.search_programs();
        }
        true
    }

    /// Obey a wish from the connection screen.
    pub(super) fn connect_command(&mut self, command: Command) {
        self.follow_project();
        let project = self.bridge.project;
        match command {
            Command::Search => self.search_programs(),
            Command::Enable(on) => {
                self.bridge.permit(move |access| access.enabled = on);
                if on {
                    self.open_door();
                    self.search_programs();
                } else {
                    self.close_door();
                }
            }
            // Everything else is about the open project.
            _ if project.is_nil() => {}
            Command::Folder => self.show_folder(),
            Command::Install(agent) => {
                // Pressing the button is the permission. An earlier choice of the person stays.
                self.bridge.permit(move |access| {
                    access.enabled = true;
                    let known = access.projects.get(&project);
                    if !known.is_some_and(|agents| agents.contains_key(&agent)) {
                        access.allow(agent, project, Permissions::reviewed());
                    }
                });
                self.open_door();
                self.run_setup(agent, true);
            }
            Command::Remove(agent) => {
                self.bridge
                    .permit(move |access| access.refuse(agent, project));
                self.forget_agent(agent);
                self.run_setup(agent, false);
            }
            Command::Allow(agent, permissions) => {
                self.bridge
                    .permit(move |access| access.allow(agent, project, permissions));
                if !permissions.edit {
                    self.forget_agent(agent);
                }
            }
            Command::Refuse(agent) => {
                self.bridge
                    .permit(move |access| access.refuse(agent, project));
                self.forget_agent(agent);
            }
        }
        self.show_programs();
    }

    /// Bring the view for the next pass up to date.
    fn show_programs(&mut self) {
        let bridge = &self.bridge;
        let view = &mut self.files.view.connect;
        for agent in Agent::ALL {
            let program = view.programs.entry(agent).or_default();
            program.allowed = bridge.granted(agent);
            program.live = program.allowed.is_some()
                && bridge
                    .running
                    .values()
                    .any(|who| *who == (agent, bridge.project));
        }
        view.proposal = bridge.proposal.as_ref().map(|proposal| connect::Proposal {
            agent: proposal.agent,
            title: proposal.title.clone(),
            changes: proposal.lines.len(),
        });
    }

    fn log(&mut self, agent: Agent, what: What, count: usize, refused: bool) {
        let event = Event {
            agent,
            what,
            count,
            refused,
            at: now(),
        };
        let view = &mut self.files.view.connect;
        view.programs.entry(agent).or_default().used = event.at;
        // Looking around takes many calls, and is one line for the person.
        let looked = |e: &Event| (e.agent, e.what, e.refused) == (agent, What::Looked, refused);
        match view.recent.first_mut() {
            Some(last) if what == What::Looked && looked(last) => *last = event,
            _ => view.recent.insert(0, event),
        }
        view.recent.truncate(RECENT);
    }
}

/// Line in the list for the person. Asking for a decision has none, because the decision itself
/// is written there.
fn kind(call: &Call) -> Option<What> {
    Some(match call {
        Call::ReadScene(_) | Call::ReadPlay(_) => What::Looked,
        Call::ImportFile(_) => What::Added,
        Call::PreviewChanges(_) => What::Proposed,
        Call::UndoChange(_) => What::Undone,
        Call::ApplyPreview(_) | Call::DiscardPreview(_) => return None,
        Call::StartPlay(_) => What::Played,
        Call::StopPlay(_) => What::Stopped,
        Call::TestPlay(_) => What::Tested,
        Call::CheckExport(_) => What::Checked,
    })
}

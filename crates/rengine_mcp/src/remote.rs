//! Carries a tool call to the running editor, and opens the editor when a tool needs it.

use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use uuid::Uuid;

use crate::{
    Agent, PLACE, Permissions,
    access::Access,
    launch,
    link::{Beacon, Link, PULSE, Reply, Request, Status},
    protocol::{Backend, Step},
    tools::{
        Answer, ApplyPreview, Call, Overview, Refusal,
        answer::{Editor, State},
    },
};

/// Connections for tools at the same time. More calls wait for their turn.
const CONNECTIONS: usize = 8;
/// Threads that may still wait for an editor that does not answer.
const STUCK: usize = 24;

/// Longest waits.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// For a connection or a question about the state.
    pub answer: Duration,
    /// For a tool. Some of them read large files or play the game.
    pub work: Duration,
    /// For an editor that starts and opens the project.
    pub start: Duration,
    /// Between two questions about the same thing.
    pub pause: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(5),
            work: Duration::from_secs(110),
            start: Duration::from_secs(45),
            pause: Duration::from_millis(300),
        }
    }
}

/// Starts the editor and returns at once.
type Start = Box<dyn Fn() -> io::Result<()> + Send + Sync>;

/// Way to the editor for one agent and one project.
pub struct Remote {
    agent: Agent,
    project: Uuid,
    root: PathBuf,
    patience: Patience,
    start: Start,
    /// Name that the program of the agent gave itself.
    client: Mutex<String>,
    /// Two calls must not start two editors.
    opening: Mutex<()>,
    calls: Count,
    stuck: Count,
}

/// Number of running things, counted down when the [`Turn`] is dropped.
#[derive(Clone, Default)]
struct Count(Arc<AtomicUsize>);
struct Turn(Count);

impl Count {
    fn turn(&self, most: usize) -> Option<Turn> {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < most).then_some(n + 1)
            })
            .ok()
            .map(|_| Turn(self.clone()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What the running editors say.
#[derive(Default)]
struct Found {
    /// Editors that let agents in, with their state.
    editors: Vec<(Arc<Link>, Status)>,
    /// An editor runs but does not answer in time, for example while it loads a large project.
    /// It may be the one with the project of the agent.
    busy: bool,
}

/// Why the editor gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Silence {
    /// The connection ended.
    Gone,
    /// It took too long.
    Late,
    /// The agent does not want the answer any more.
    Cancelled,
}

impl From<Silence> for Refusal {
    fn from(silence: Silence) -> Self {
        Self::Failed(
            match silence {
                Silence::Gone => {
                    "REngine ended the connection. The user closed the project or the editor, or took the connection back. Use editor_status."
                }
                Silence::Late => {
                    "REngine does not answer. It may be busy, or a window in it waits for the user. Try again in a moment."
                }
                Silence::Cancelled => "The call was cancelled.",
            }
            .to_owned(),
        )
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Remote {
    /// Prepare the way. Nothing is connected or started before the first call.
    pub fn new(agent: Agent, project: Uuid, root: PathBuf) -> Self {
        Self {
            agent,
            project,
            root,
            patience: Patience::default(),
            start: Box::new(launch::editor),
            client: Mutex::new(agent.label().to_owned()),
            opening: Mutex::default(),
            calls: Count::default(),
            stuck: Count::default(),
        }
    }

    /// Use other waits and another way to start the editor, for tests without a window.
    pub fn with(
        mut self,
        patience: Patience,
        start: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.patience = patience;
        self.start = Box::new(start);
        self
    }

    /// Show every running editor that the agent is there, until this value is dropped.
    pub fn attend(self: &Arc<Self>) -> io::Result<()> {
        let remote = Arc::downgrade(self);
        let work = move || {
            let mut lines = BTreeMap::new();
            while let Some(remote) = remote.upgrade() {
                remote.pulse(&mut lines);
                drop(remote);
                thread::sleep(PULSE);
            }
        };
        thread::Builder::new()
            .name("pulse".to_owned())
            .spawn(work)
            .map(drop)
    }

    /// One connection for each editor. Its file disappears when the user turns the access off.
    fn pulse(&self, lines: &mut BTreeMap<PathBuf, Arc<Link>>) {
        if self.permissions().is_none() {
            return lines.clear();
        }
        let step = Step::quiet();
        let found = Beacon::find(&self.root);
        lines.retain(|file, _| found.iter().any(|(path, _)| path == file));
        for (file, beacon) in found {
            if !lines.contains_key(&file)
                && let Ok(link) = self.connect(beacon, &step)
            {
                lines.insert(file, link);
            }
        }
        let name = lock(&self.client).clone();
        lines.retain(|_, link| {
            let request = Request::Attend(name.clone());
            matches!(
                self.ask(link, request, self.patience.answer, &step),
                Ok(Reply::Status(_))
            )
        });
    }

    /// The file of the user decides first, so that no window opens for an unknown agent. The
    /// editor checks the same again for every call.
    fn permissions(&self) -> Option<Permissions> {
        Access::load(&self.root)
            .ok()?
            .allowed(self.agent, self.project)
    }

    /// Do something that can block for ever, and stop waiting for it after a while.
    fn within<T: Send + 'static>(
        &self,
        patience: Duration,
        step: &Step,
        work: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<T, Silence> {
        let turn = self.stuck.turn(STUCK).ok_or(Silence::Late)?;
        let (sender, result) = mpsc::sync_channel(1);
        let run = move || {
            let result = work();
            // Free again before the result is known, otherwise the next call comes too early.
            drop(turn);
            let _ = sender.send(result);
        };
        thread::Builder::new()
            .name("link".to_owned())
            .spawn(run)
            .map_err(|_| Silence::Late)?;
        let end = Instant::now() + patience;
        loop {
            match result.recv_timeout(Duration::from_millis(20)) {
                Ok(Ok(value)) => return Ok(value),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Err(Silence::Gone),
                Err(RecvTimeoutError::Timeout) if step.cancelled() => {
                    return Err(Silence::Cancelled);
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() >= end => {
                    return Err(Silence::Late);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn connect(&self, beacon: Beacon, step: &Step) -> Result<Arc<Link>, Silence> {
        let (agent, project) = (self.agent, self.project);
        self.within(self.patience.answer, step, move || {
            beacon.connect(agent, project).map(Arc::new)
        })
    }

    /// Ask one question. After an error the connection is not usable any more, because a late
    /// answer would be taken for the next one.
    fn ask(
        &self,
        link: &Arc<Link>,
        request: Request,
        patience: Duration,
        step: &Step,
    ) -> Result<Reply, Silence> {
        let link = link.clone();
        self.within(patience, step, move || link.ask(&request))
    }

    /// Ask every running editor for its state.
    fn look(&self, step: &Step) -> Found {
        let mut found = Found::default();
        for (_, beacon) in Beacon::find(&self.root) {
            let answer = self.connect(beacon, step).and_then(|link| {
                let reply = self.ask(&link, Request::Status, self.patience.answer, step)?;
                Ok((link, reply))
            });
            match answer {
                Ok((link, Reply::Status(status))) => found.editors.push((link, status)),
                Err(Silence::Late) => found.busy = true,
                // It has just ended, or it does not let this agent in.
                Ok(_) | Err(Silence::Gone | Silence::Cancelled) => {}
            }
        }
        found
    }

    fn shows(&self, status: &Status) -> bool {
        status.project == Some(self.project)
    }

    /// Find the editor with the project, or bring it up.
    fn bring(&self, step: &Step) -> Result<(Arc<Link>, Status), Refusal> {
        let _one = lock(&self.opening);
        let end = Instant::now() + self.patience.start;
        let (mut started, mut asked) = (false, false);
        loop {
            let Found { mut editors, busy } = self.look(step);
            if let Some(at) = editors.iter().position(|(_, status)| self.shows(status)) {
                return Ok(editors.swap_remove(at));
            }
            if step.cancelled() {
                return Err(Silence::Cancelled.into());
            }
            if busy {
                // A second window with the same project could overwrite the work in the first.
                step.report("Waiting for REngine");
            } else if let Some((link, _)) = editors.iter().find(|(_, status)| status.center) {
                if !asked {
                    step.report("Opening the project in REngine");
                    match self.ask(link, Request::Open, self.patience.answer, step)? {
                        Reply::Refused(refusal) => return Err(refusal),
                        Reply::Status(_) | Reply::Done(_) => asked = true,
                    }
                }
            } else if !editors.is_empty() && !asked {
                return Err(Refusal::Busy(
                    "another project is open. Ask the user to open this project in REngine."
                        .to_owned(),
                ));
            } else if editors.is_empty() && !started {
                step.report("Starting REngine");
                (self.start)().map_err(|_| {
                    Refusal::Failed(
                        "REngine could not be started. Ask the user to start it and to open the project."
                            .to_owned(),
                    )
                })?;
                started = true;
            }
            if Instant::now() >= end && busy {
                return Err(Silence::Late.into());
            }
            if Instant::now() >= end {
                return Err(Refusal::Failed(format!(
                    "REngine did not open the project in time. Ask the user to open it, and to check that agents may connect under {PLACE}."
                )));
            }
            thread::sleep(self.patience.pause);
        }
    }

    /// Connection for one tool.
    fn reach(&self, call: &Call, step: &Step) -> Result<Arc<Link>, Refusal> {
        if call.opens() {
            return self.bring(step).map(|(link, _)| link);
        }
        let Found { editors, busy } = self.look(step);
        editors
            .into_iter()
            .find(|(_, status)| self.shows(status))
            .map(|(link, _)| link)
            .ok_or(match call {
                // Its preview or game may still be there.
                _ if busy => Silence::Late.into(),
                Call::ApplyPreview(_) | Call::DiscardPreview(_) => Refusal::NoPreview,
                Call::UndoChange(_) => Refusal::NothingToUndo,
                _ => Refusal::NotOpen,
            })
    }

    /// A switch of the user is off. An editor that shows the project hears of the request as
    /// well: it refuses by itself, and writes the request into the list that the user reads.
    /// Nothing is opened for that.
    fn refuse(&self, call: Call, refusal: Refusal, step: &Step) -> Result<Answer, Refusal> {
        // The list has no line for a question about a preview, only for the decision itself.
        let listed = !matches!(call, Call::ApplyPreview(_) | Call::DiscardPreview(_));
        if listed && let Some(_turn) = self.calls.turn(CONNECTIONS) {
            let editors = self.look(step).editors;
            let shown = editors.into_iter().find(|(_, status)| self.shows(status));
            // The switch may have been turned on a moment ago. The editor knows it best.
            if let Some((link, _)) = shown
                && let Ok(answer) = self.tool(&link, call, step)
            {
                return Ok(answer);
            }
        }
        Err(refusal)
    }

    fn tool(&self, link: &Arc<Link>, call: Call, step: &Step) -> Result<Answer, Refusal> {
        match self.ask(link, Request::Tool(call), self.patience.work, step)? {
            Reply::Done(answer) => Ok(answer),
            Reply::Refused(refusal) => Err(refusal),
            Reply::Status(_) => Err(Refusal::Failed(
                "REngine and this server have different versions. Ask the user to install REngine again."
                    .to_owned(),
            )),
        }
    }

    /// Wait until the user has decided. The editor answers every question at once.
    fn decide(
        &self,
        link: &Arc<Link>,
        wish: &ApplyPreview,
        step: &Step,
    ) -> Result<Answer, Refusal> {
        let end = Instant::now() + Duration::from_secs(wish.wait_seconds);
        loop {
            let answer = self.tool(link, Call::ApplyPreview(wish.clone()), step)?;
            let open = matches!(&answer, Answer::Decision(d) if d.state == State::Waiting);
            if !open || step.cancelled() || Instant::now() >= end {
                return Ok(answer);
            }
            step.report("Waiting for the user in REngine");
            thread::sleep(self.patience.pause);
        }
    }

    fn overview(&self, editor: Editor, status: Status, allowed: Option<Permissions>) -> Overview {
        let ready = editor == Editor::Ready;
        let next = match editor {
            _ if allowed.is_none() => format!(
                "Ask the user to open the project in REngine and to connect {} under {PLACE}.",
                self.agent.label()
            ),
            Editor::Ready if status.playing => {
                "The game is running. Use read_play or stop_play before you change something."
                    .to_owned()
            }
            Editor::Ready if status.review => {
                "A change waits for the decision of the user in REngine.".to_owned()
            }
            Editor::Ready => "Use read_scene.".to_owned(),
            Editor::Center | Editor::Closed => {
                "Use read_scene. It opens the project in REngine first.".to_owned()
            }
            Editor::Other => {
                "REngine shows another project. Ask the user to open this project there.".to_owned()
            }
            Editor::Busy => {
                "REngine runs but does not answer right now. It may be busy, or a window in it waits for the user. Try again in a moment."
                    .to_owned()
            }
        };
        Overview {
            editor,
            connected: allowed.is_some(),
            allowed: allowed.unwrap_or_default(),
            project: ready.then_some(status.name),
            unsaved: ready.then_some(status.unsaved),
            playing: ready.then_some(status.playing),
            review: ready.then_some(status.review),
            next,
        }
    }
}

impl Backend for Remote {
    fn meet(&self, client: &str) {
        client.clone_into(&mut lock(&self.client));
    }

    fn status(&self, step: &Step) -> Overview {
        let allowed = self.permissions();
        let Found { editors, busy } = self.look(step);
        let editor = |status: &Status| {
            if self.shows(status) {
                Editor::Ready
            } else if status.center {
                Editor::Center
            } else {
                Editor::Other
            }
        };
        let rank = |editor: Editor| match editor {
            Editor::Ready => 0,
            Editor::Busy => 1,
            Editor::Center => 2,
            Editor::Other => 3,
            Editor::Closed => 4,
        };
        let best = editors
            .into_iter()
            .map(|(_, status)| (editor(&status), status))
            .chain(busy.then(|| (Editor::Busy, Status::default())))
            .min_by_key(|(editor, _)| rank(*editor));
        let (editor, status) = best.unwrap_or((Editor::Closed, Status::default()));
        self.overview(editor, status, allowed)
    }

    fn open(&self, step: &Step) -> Result<Overview, Refusal> {
        let allowed = self
            .permissions()
            .ok_or(Refusal::NotConnected(self.agent))?;
        let (_, status) = self.bring(step)?;
        Ok(self.overview(Editor::Ready, status, Some(allowed)))
    }

    fn call(&self, call: Call, step: &Step) -> Result<Answer, Refusal> {
        let allowed = self
            .permissions()
            .ok_or(Refusal::NotConnected(self.agent))?;
        if let Err(refusal) = allowed.check(&call) {
            return self.refuse(call, refusal, step);
        }
        let _turn = loop {
            if let Some(turn) = self.calls.turn(CONNECTIONS) {
                break turn;
            }
            if step.cancelled() {
                return Err(Silence::Cancelled.into());
            }
            thread::sleep(Duration::from_millis(20));
        };
        let link = self.reach(&call, step)?;
        match &call {
            Call::ApplyPreview(wish) => self.decide(&link, wish, step),
            _ => self.tool(&link, call, step),
        }
    }
}

#[cfg(test)]
mod tests;

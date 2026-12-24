//! The whole way between a program and the person. A program runs on a thread of its own and
//! uses the real local connection. The editor has no window here and answers between frames.

use std::{
    error::Error,
    fs,
    io::{self, BufRead, BufReader, Write},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

use rengine_ai::provider::{
    Provider,
    chat::{Entry, Role},
};
use rengine_core::{SceneOp, Shape};
use rengine_mcp::{
    link::{Beacon, Link, Request},
    protocol,
    remote::{Patience, Remote},
    setup::SetupError,
    tools::answer::{Decision, Export, Imported, Level, Outcome, Play, Preview, State, Trial},
};
use rengine_ui::{Action, Request as Wish, connect::Setup, hub::Template};
use serde_json::{Value, json};

use super::*;

type Test<T = ()> = Result<T, Box<dyn Error>>;
/// Result from the thread of a program.
pub(crate) type Far<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// Longest wait for something that has to happen.
const PATIENCE: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(1);
/// Words of a private chat and the name of an account.
const SECRET: &str = "geheim-7f3a";
const KRISTAL: &str = include_str!("../../tests/fixtures/Kristal.gltf");

/// An editor in a temporary profile. The test is the person in front of it.
pub(crate) struct Desk {
    pub(crate) e: EditorSession,
    pub(crate) home: tempfile::TempDir,
    panels: Panels,
    /// Answers that made a new frame necessary.
    drawn: usize,
    woken: Arc<AtomicUsize>,
}

/// Connection of a program to the only editor of a profile.
pub(crate) fn reach(root: &Path, agent: Agent, project: Uuid) -> Far<Link> {
    let end = Instant::now() + PATIENCE;
    loop {
        for (_, beacon) in Beacon::find(root) {
            if let Ok(link) = beacon.connect(agent, project) {
                return Ok(link);
            }
        }
        if Instant::now() > end {
            return Err("no editor listens".into());
        }
        thread::sleep(TICK);
    }
}

/// How long the preview has to be visible before a click counts.
pub(crate) fn look(e: &mut EditorSession, time: Duration) {
    e.bridge.look = time;
}

/// Connect a program to the open project of another test. Nothing listens there, because the
/// test asks with [`ask`].
pub(crate) fn trust(e: &mut EditorSession, agent: Agent) {
    e.follow_project();
    let project = e.files.id;
    e.bridge.permit(move |access| {
        access.enabled = true;
        access.allow(agent, project, Permissions::reviewed());
    });
    look(e, Duration::ZERO);
}

/// A program opens its project from the project center.
pub(crate) fn open(e: &mut EditorSession, agent: Agent, project: Uuid) -> Test<Reply> {
    let (reply, answer) = mpsc::channel();
    e.open_for(agent, project, &reply, &mut Panels::default());
    match answer.try_recv()? {
        Step::Answer(reply) => Ok(reply),
        _ => Err("no answer".into()),
    }
}

/// One tool call from its question to its answer, between two frames of the editor.
pub(crate) fn ask(
    e: &mut EditorSession,
    agent: Agent,
    tool: &str,
    arguments: Value,
) -> Test<Result<Answer, Refusal>> {
    let project = e.files.id;
    let mut next = e.call(agent, project, Call::parse(tool, Some(arguments))?);
    loop {
        next = match next {
            Ok(Next::Work(work)) => {
                let done = work(&|| false);
                e.finish(agent, project, done)
            }
            Ok(Next::Answer(answer)) => return Ok(Ok(answer)),
            Err(refusal) => return Ok(Err(refusal)),
        };
    }
}

impl Desk {
    /// A new person with a first project. No program is allowed yet.
    pub(crate) fn new() -> Test<Self> {
        let mut desk = Self::start(tempfile::tempdir()?)?;
        desk.project(hub::Command::Continue)?;
        desk.create("Bahçe")?;
        let studio = &mut desk.e.studio.view;
        studio.active = Some((Provider::Anthropic, SECRET.into()));
        studio.chat.push(Entry {
            provider: Provider::Anthropic,
            role: Role::User,
            title: SECRET.into(),
            text: SECRET.into(),
            objects: vec![],
            skill: None,
        });
        Ok(desk)
    }

    /// Start the editor with a profile.
    fn start(home: tempfile::TempDir) -> Test<Self> {
        let mut e = EditorSession::starter()?;
        e.studio.character_dir = Some(home.path().join("REngine").join("characters"));
        e.studio.start()?;
        e.start_projects();
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        e.start_bridge(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        look(&mut e, Duration::ZERO);
        // An installed editor has the server program next to it.
        e.bridge.server = home.path().join("rengine_mcp.exe");
        fs::write(&e.bridge.server, b"")?;
        Ok(Self {
            e,
            home,
            panels: Panels::default(),
            drawn: 0,
            woken,
        })
    }

    /// Close the editor and start it again.
    fn restart(self) -> Test<Self> {
        let Self { e, home, .. } = self;
        drop(e);
        Self::start(home)
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.home.path().join("REngine")
    }
    pub(crate) fn id(&self) -> Uuid {
        self.e.files.id
    }
    fn folder(&self) -> PathBuf {
        self.e.files.folder.clone()
    }
    fn view(&self) -> &connect::View {
        &self.e.files.view.connect
    }
    fn program(&self, agent: Agent) -> &connect::Program {
        self.view().program(agent)
    }
    fn message(&self) -> &str {
        self.e.message.as_ref().map_or("", |message| &message.text)
    }

    fn project(&mut self, command: hub::Command) -> Test {
        self.e.project_command(command, &mut self.panels);
        self.poll();
        match self.e.files.view.notice.take() {
            Some(text) => Err(text.into()),
            None => Ok(()),
        }
    }
    fn create(&mut self, name: &str) -> Test {
        let parent = self.home.path().join("Projeler");
        self.project(hub::Command::Create(
            name.into(),
            parent,
            Template::Course,
            3,
        ))
    }

    fn poll(&mut self) {
        self.drawn += usize::from(self.e.poll_bridge(&mut self.panels));
    }

    /// Let time pass until something has happened.
    fn until(&mut self, what: &str, happened: impl Fn(&EditorSession) -> bool) -> Test {
        let end = Instant::now() + PATIENCE;
        while !happened(&self.e) {
            if Instant::now() > end {
                return Err(format!("waited in vain: {what}").into());
            }
            thread::sleep(TICK);
            self.poll();
        }
        Ok(())
    }

    /// Run the side of a program while the editor lives on.
    fn with<T: Send>(&mut self, program: impl FnOnce(&Path) -> Far<T> + Send) -> Test<T> {
        self.both(program, |_| Ok(()))
    }

    /// The same, while the person does something between two frames.
    fn both<T: Send>(
        &mut self,
        program: impl FnOnce(&Path) -> Far<T> + Send,
        mut person: impl FnMut(&mut EditorSession) -> Test,
    ) -> Test<T> {
        let root = self.root();
        thread::scope(|scope| {
            let work = scope.spawn(|| program(&root));
            let end = Instant::now() + PATIENCE;
            let mut problem = None;
            while !work.is_finished() {
                self.poll();
                if problem.is_none() {
                    problem = person(&mut self.e).err();
                    if Instant::now() > end {
                        problem = Some("the program waited in vain".into());
                    }
                    if problem.is_some() {
                        // Without this the program would wait for ever.
                        self.e.close_door();
                    }
                }
                thread::sleep(TICK);
            }
            let result = work.join().map_err(|_| "the program panicked")?;
            match problem {
                Some(problem) => Err(problem),
                None => result.map_err(|error| -> Box<dyn Error> { error }),
            }
        })
    }

    /// One question on a connection of its own, as the server program asks it.
    fn ask_about(&mut self, project: Uuid, agent: Agent, request: Request) -> Test<Reply> {
        let reply = self.with(move |root| Ok(reach(root, agent, project)?.ask(&request)?))?;
        self.harmless(&reply)?;
        Ok(reply)
    }

    fn status(&mut self, project: Uuid, agent: Agent) -> Test<Status> {
        match self.ask_about(project, agent, Request::Status)? {
            Reply::Status(status) => Ok(status),
            other => Err(format!("no status: {other:?}").into()),
        }
    }

    fn call(
        &mut self,
        agent: Agent,
        tool: &str,
        arguments: Value,
    ) -> Test<Result<Answer, Refusal>> {
        let call = Call::parse(tool, Some(arguments))?;
        match self.ask_about(self.id(), agent, Request::Tool(call))? {
            Reply::Done(answer) => Ok(Ok(answer)),
            Reply::Refused(refusal) => Ok(Err(refusal)),
            Reply::Status(_) => Err("a status is no result".into()),
        }
    }

    fn preview(&mut self, agent: Agent, changes: Value) -> Test<Preview> {
        match self.call(agent, "preview_changes", changes)?? {
            Answer::Preview(preview) => Ok(preview),
            other => Err(format!("no preview: {other:?}").into()),
        }
    }

    fn decision(&mut self, agent: Agent, preview: Uuid) -> Test<State> {
        match self.call(agent, "apply_preview", json!({"preview": preview}))?? {
            Answer::Decision(Decision { state, .. }) => Ok(state),
            other => Err(format!("no decision: {other:?}").into()),
        }
    }

    /// Nothing private is part of an answer, whatever the program asked.
    fn harmless(&self, reply: &Reply) -> Test {
        let text = serde_json::to_string(reply)?.to_lowercase();
        let home = self.home.path().file_name().ok_or("no name")?;
        let home = home.to_string_lossy().to_lowercase();
        // Every absolute path has a drive, and JSON doubles the character after it.
        for private in [home.as_str(), SECRET, ":\\\\", "projeler", "characters"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
        Ok(())
    }

    /// The person switches the connection on and lets a program into the project.
    pub(crate) fn allow(&mut self, agent: Agent, permissions: Permissions) -> Test {
        self.e.connect_command(Command::Enable(true));
        self.e.connect_command(Command::Allow(agent, permissions));
        self.until("the open connection", |e| {
            e.files.view.connect.access == connect::Access::Ready && !e.bridge.searching
        })
    }

    /// The person has seen the preview and presses a button.
    fn press(&mut self, wish: Wish) {
        self.e.proposal_drawn();
        self.e.request(wish);
    }

    fn incoming(&self, name: &str, bytes: &[u8]) -> Test {
        let folder = self.folder().join("incoming");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join(name), bytes)?;
        Ok(())
    }
}

/// A new object, as an agent would ask for it.
pub(crate) fn tower(name: &str) -> Value {
    json!({
        "title": format!("{name} dik"),
        "add": [{
            "name": name,
            "kind": "cylinder",
            "position": [2, 1.5, 3],
            "size": [1, 3, 1],
            "color": "#c08040",
        }],
    })
}

fn has(e: &EditorSession, name: &str) -> bool {
    e.project.entities().values().any(|data| data.name == name)
}

#[test]
fn nothing_listens_and_nothing_is_allowed_until_the_person_says_so() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    let project = desk.id();
    assert_eq!(desk.view().access, connect::Access::Off);
    assert!(!desk.root().join("bridge").exists());

    // The switch alone lets nobody in. A stranger does not even learn whether a project is open.
    desk.e.connect_command(Command::Enable(true));
    desk.until("the open connection", |e| {
        e.files.view.connect.access == connect::Access::Ready
    })?;
    assert_eq!(desk.status(project, Codex)?, Status::default());
    let nobody = Refusal::NotConnected(Codex);
    for tool in ["read_scene", "start_play", "test_play", "check_export"] {
        assert_eq!(desk.call(Codex, tool, json!({}))?, Err(nobody.clone()));
    }
    let open = desk.ask_about(project, Codex, Request::Open)?;
    assert_eq!(open, Reply::Refused(nobody.clone()));
    // The person sees that somebody tried.
    let tried = desk.view().recent.first().ok_or("no entry")?;
    assert!(tried.refused && tried.agent == Codex && desk.program(Codex).used > 0);

    // Reading is always part of the connection, everything else has its own switch.
    let nothing = Permissions::default();
    desk.e.connect_command(Command::Allow(Codex, nothing));
    assert_eq!(desk.program(Codex).allowed, Some(nothing));
    assert!(desk.call(Codex, "read_scene", json!({}))?.is_ok());
    for (tool, arguments, missing) in [
        ("preview_changes", tower("Kule"), Permission::Edit),
        ("import_file", json!({"file": "a.glb"}), Permission::Edit),
        ("undo_change", json!({}), Permission::Edit),
        ("start_play", json!({}), Permission::Play),
        ("test_play", json!({}), Permission::Play),
        ("check_export", json!({}), Permission::Export),
    ] {
        assert_eq!(
            desk.call(Codex, tool, arguments)?,
            Err(Refusal::NotAllowed(missing))
        );
    }
    assert!(!desk.e.studio.active() && desk.e.play.is_none());
    // Another program of the same person gets nothing from that.
    assert_eq!(
        desk.call(Agent::Cursor, "read_scene", json!({}))?,
        Err(Refusal::NotConnected(Agent::Cursor))
    );

    desk.e.connect_command(Command::Refuse(Codex));
    assert_eq!(desk.call(Codex, "read_scene", json!({}))?, Err(nobody));
    Ok(())
}

#[test]
fn a_running_program_is_shown_until_it_leaves() -> Test {
    let mut desk = Desk::new()?;
    let project = desk.id();
    desk.allow(Agent::Codex, Permissions::reviewed())?;
    assert!(desk.view().live().next().is_none());
    let attend = || Request::Attend("codex-cli".into());
    let link = desk.with(move |root| {
        let link = reach(root, Agent::Codex, project)?;
        link.ask(&attend())?;
        Ok(link)
    })?;
    assert_eq!(desk.view().live().collect::<Vec<_>>(), [Agent::Codex]);
    // A sign of life and a question about the state change nothing that the person can see.
    let drawn = desk.drawn;
    let woken = desk.woken.load(Ordering::SeqCst);
    let link = desk.with(move |_| {
        for _ in 0..5 {
            link.ask(&attend())?;
            link.ask(&Request::Status)?;
        }
        Ok(link)
    })?;
    assert_eq!(desk.drawn, drawn);
    assert!(desk.woken.load(Ordering::SeqCst) >= woken + 10);
    drop(link);
    desk.until("the end of the program", |e| {
        e.files.view.connect.live().next().is_none()
    })
}

#[test]
fn an_approved_change_reaches_the_scene_and_can_be_taken_back() -> Test {
    use Agent::ClaudeCode;
    let mut desk = Desk::new()?;
    desk.allow(ClaudeCode, Permissions::reviewed())?;
    let before = desk.e.project.clone();
    let none = desk.call(ClaudeCode, "undo_change", json!({}))?;
    assert_eq!(none, Err(Refusal::NothingToUndo));

    // The change is only visible, and the agent can read it already.
    let preview = desk.preview(ClaudeCode, tower("Kule"))?;
    let new = preview.created.first().ok_or("nothing new")?.id;
    assert_eq!(preview.changes, ["Add Kule at 2.00, 1.50, 3.00 m"]);
    assert_eq!(desk.e.project, before);
    let shown = desk.e.studio.preview().ok_or("no preview")?;
    assert_eq!(shown.entities()[&new].name, "Kule");
    let review = desk.e.studio.view.review.as_ref().ok_or("no review")?;
    assert!(review.preview && review.title == "One proposed change");
    assert_eq!(review.detail, preview.changes.join("\n"));
    let asked = desk.view().proposal.clone().ok_or("no origin")?;
    assert_eq!(
        (asked.agent, asked.title.as_str(), asked.changes),
        (ClaudeCode, "Kule dik", 1)
    );
    let read = json!({"preview": true, "search": "kule"});
    let Answer::Scene(scene) = desk.call(ClaudeCode, "read_scene", read)?? else {
        return Err("no scene".into());
    };
    assert!(scene.preview && scene.objects.len() == 1);
    let Answer::Scene(scene) = desk.call(ClaudeCode, "read_scene", json!({}))?? else {
        return Err("no scene".into());
    };
    assert!(!scene.preview && scene.objects.iter().all(|o| o.id != new));
    assert_eq!(scene.project, "Bahçe");
    // Asking for the decision is not the decision.
    for _ in 0..3 {
        assert_eq!(desk.decision(ClaudeCode, preview.preview)?, State::Waiting);
    }
    assert_eq!(desk.e.project, before);

    desk.press(Wish::Accept);
    assert_eq!(
        desk.message(),
        "Claude Code · Applied one edit. Undo with Ctrl+Z."
    );
    assert!(has(&desk.e, "Kule") && desk.e.selected == Some(new));
    assert!(desk.view().proposal.is_none() && desk.e.studio.view.review.is_none());
    assert_eq!(desk.decision(ClaudeCode, preview.preview)?, State::Applied);
    let applied = desk.e.project.clone();

    // Taking it back is a preview as well.
    let undo = desk.call(ClaudeCode, "undo_change", json!({}))??;
    let Answer::Preview(undo) = undo else {
        return Err("no preview".into());
    };
    assert_eq!(undo.changes, ["Take back: Add Kule at 2.00, 1.50, 3.00 m"]);
    assert_eq!(desk.e.project, applied);
    desk.press(Wish::Accept);
    assert_eq!(desk.message(), "Claude Code · Edit undone.");
    assert!(desk.e.project.same_content(&before));
    assert_eq!(desk.decision(ClaudeCode, undo.preview)?, State::Applied);
    let again = desk.call(ClaudeCode, "undo_change", json!({}))?;
    assert_eq!(again, Err(Refusal::NothingToUndo));
    // The person can bring it back like every other edit.
    desk.e.action(Action::Redo)?;
    assert!(desk.e.project.same_content(&applied));

    // Two changes can be taken back one after the other, but never one of the person.
    desk.e.action(Action::Undo)?;
    for name in ["Bir", "İki"] {
        desk.preview(ClaudeCode, tower(name))?;
        desk.press(Wish::Accept);
    }
    for name in ["İki", "Bir"] {
        assert!(has(&desk.e, name));
        assert!(desk.call(ClaudeCode, "undo_change", json!({}))?.is_ok());
        desk.press(Wish::Accept);
        assert!(!has(&desk.e, name));
    }
    desk.preview(ClaudeCode, tower("Kule"))?;
    desk.press(Wish::Accept);
    desk.e.action(Action::AddPickup)?;
    let own = desk.e.project.clone();
    let refused = desk.call(ClaudeCode, "undo_change", json!({}))?;
    assert_eq!(refused, Err(Refusal::NotLast));
    assert_eq!(desk.e.project, own);
    // Nothing of the program is in the chat, which goes to an AI account. Only the two steps
    // that the person took back and forth are there, as after every other edit.
    let chat = &desk.e.studio.view.chat;
    let own: Vec<_> = chat.iter().skip(1).map(|entry| &*entry.text).collect();
    assert_eq!(own, ["Edit restored.", "Edit undone."]);
    Ok(())
}

/// The history can start anew while the preview waits, for example in a shared project.
#[test]
fn an_undo_never_claims_more_than_it_did() -> Test {
    use Agent::ClaudeCode;
    let mut desk = Desk::new()?;
    desk.allow(ClaudeCode, Permissions::reviewed())?;
    desk.preview(ClaudeCode, tower("Kule"))?;
    desk.press(Wish::Accept);
    let applied = desk.e.project.clone();
    let undo = desk.call(ClaudeCode, "undo_change", json!({}))??;
    let Answer::Preview(undo) = undo else {
        return Err("no preview".into());
    };
    desk.e.history = Default::default();
    desk.press(Wish::Accept);
    assert_eq!(
        desk.message(),
        "Claude Code · The scene changed in the meantime. Try again."
    );
    assert_eq!(desk.e.project, applied);
    assert_eq!(desk.decision(ClaudeCode, undo.preview)?, State::Dismissed);
    Ok(())
}

#[test]
fn a_refused_change_leaves_the_scene_as_it_was() -> Test {
    use Agent::Cursor;
    let mut desk = Desk::new()?;
    desk.allow(Cursor, Permissions::reviewed())?;
    let before = desk.e.project.clone();
    let history = desk.e.history.available();
    let preview = desk.preview(Cursor, tower("Kule"))?;
    desk.press(Wish::Cancel);
    assert_eq!(
        desk.message(),
        "Cursor · Dismissed. No changes applied to the scene."
    );
    assert_eq!(desk.decision(Cursor, preview.preview)?, State::Dismissed);
    assert_eq!(desk.view().recent[0].what, What::Discarded);
    // A late click finds nothing to apply.
    desk.press(Wish::Accept);
    assert!(desk.e.project == before && desk.e.history.available() == history);

    // The program can take its own preview back.
    let preview = desk.preview(Cursor, tower("Kule"))?;
    let gone = desk.call(
        Cursor,
        "discard_preview",
        json!({"preview": preview.preview}),
    )??;
    assert!(matches!(
        gone,
        Answer::Decision(Decision {
            state: State::Dismissed,
            ..
        })
    ));
    assert!(!desk.e.studio.active() && desk.view().proposal.is_none());
    assert_eq!(
        desk.message(),
        "Cursor · Took the preview back. The scene is unchanged."
    );
    // A newer preview takes the place of the old one.
    let old = desk.preview(Cursor, tower("Eski"))?;
    let new = desk.preview(Cursor, tower("Yeni"))?;
    assert_eq!(desk.decision(Cursor, old.preview)?, State::Dismissed);
    assert_eq!(desk.decision(Cursor, new.preview)?, State::Waiting);
    // An impossible wish does not touch the one that waits.
    let wrong = json!({"title": "x", "remove": [EntityUid::generate()]});
    let wrong = desk.call(Cursor, "preview_changes", wrong)?;
    assert!(matches!(wrong, Err(Refusal::Input(_))), "{wrong:?}");
    assert_eq!(desk.decision(Cursor, new.preview)?, State::Waiting);
    // The scene must be the one that the person saw. This cannot happen with the buttons.
    let op = SceneOp::SetLighting {
        lighting: rengine_core::Lighting {
            illuminance_lux: 1234.,
            ..desk.e.project.lighting()
        },
    };
    desk.e.project.edit(&[op])?;
    let changed = desk.e.project.clone();
    desk.press(Wish::Accept);
    assert!(
        desk.e
            .message
            .as_ref()
            .is_some_and(|message| message.failed)
    );
    assert_eq!(desk.e.project, changed);
    assert_eq!(desk.decision(Cursor, new.preview)?, State::Dismissed);
    let unknown = desk.call(Cursor, "apply_preview", json!({"preview": Uuid::new_v4()}))?;
    assert_eq!(unknown, Err(Refusal::NoPreview));
    Ok(())
}

/// The agent talks to our server program, and only the two real processes are missing.
#[test]
fn a_whole_conversation_ends_with_the_decision_of_the_person() -> Test {
    let mut desk = Desk::new()?;
    desk.allow(Agent::ClaudeCode, Permissions::reviewed())?;
    // The server program reads the permissions from the file.
    desk.until("the saved permissions", |e| e.bridge.unwritten == 0)?;
    let project = desk.id();
    let program = move |root: &Path| -> Far<Vec<Value>> {
        let (input, mut say) = io::pipe()?;
        let (hear, output) = io::pipe()?;
        let patience = Patience {
            pause: TICK,
            ..Patience::default()
        };
        let remote = Remote::new(Agent::ClaudeCode, project, root.to_owned())
            .with(patience, || Err(io::ErrorKind::NotFound.into()));
        let server =
            thread::spawn(move || protocol::serve(BufReader::new(input), output, Arc::new(remote)));
        let mut lines = BufReader::new(hear).lines();
        let mut id = 0;
        let mut ask = |method: &str, params: Value| -> Far<Value> {
            id += 1;
            let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(say, "{line}")?;
            let answer: Value = serde_json::from_str(&lines.next().ok_or("no answer")??)?;
            assert_eq!(answer["id"], id);
            Ok(answer["result"].clone())
        };
        let hello = ask(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "claude-code", "version": "2.1.0"},
            }),
        )?;
        assert_eq!(hello["serverInfo"]["name"], "rengine");
        assert!(ask("tools/list", json!({}))?["tools"].is_array());
        let mut results = vec![];
        let mut tool = |name: &str, arguments: Value| -> Far<Value> {
            let mut result = ask("tools/call", json!({"name": name, "arguments": arguments}))?;
            assert_eq!(result["isError"], false, "{result}");
            Ok(result["structuredContent"].take())
        };
        results.push(tool("editor_status", json!({}))?);
        results.push(tool("read_scene", json!({"search": "oyuncu"}))?);
        for name in ["Kabul", "Ret"] {
            let preview = tool("preview_changes", tower(name))?;
            // This waits until the person has decided.
            let wish = json!({"preview": preview["preview"], "wait_seconds": 50});
            results.push(tool("apply_preview", wish)?);
        }
        drop(say);
        server.join().map_err(|_| "the server panicked")??;
        Ok(results)
    };
    let mut wishes = vec![Wish::Cancel, Wish::Accept];
    let mut since: Option<Instant> = None;
    let results = desk.both(program, |e| {
        // The person looks at the preview for a moment, while the agent already waits.
        if e.bridge.proposal.is_none() {
            since = None;
        } else if since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(200) {
            e.proposal_drawn();
            e.request(wishes.pop().ok_or("too many previews")?);
        }
        Ok(())
    })?;
    assert_eq!(results[0]["editor"], "ready");
    assert_eq!(results[0]["project"], "Bahçe");
    assert_eq!(results[2]["state"], "applied");
    assert_eq!(results[3]["state"], "dismissed");
    assert!(has(&desk.e, "Kabul") && !has(&desk.e, "Ret"));
    let steps: Vec<_> = desk.view().recent.iter().map(|event| event.what).collect();
    assert_eq!(
        steps,
        [
            What::Discarded,
            What::Proposed,
            What::Applied,
            What::Proposed,
            What::Looked
        ]
    );
    Ok(())
}

#[test]
fn a_request_without_permission_is_in_the_list_of_the_person() -> Test {
    use protocol::Backend as _;
    let mut desk = Desk::new()?;
    let play = Permissions {
        play: true,
        ..Permissions::default()
    };
    desk.allow(Agent::ClaudeCode, play)?;
    // The server program reads the permissions from the file.
    desk.until("the saved permissions", |e| e.bridge.unwritten == 0)?;
    let project = desk.id();
    let answers = desk.with(move |root| {
        let patience = Patience {
            pause: TICK,
            ..Patience::default()
        };
        let remote = Remote::new(Agent::ClaudeCode, project, root.to_owned())
            .with(patience, || Err(io::ErrorKind::NotFound.into()));
        let mut answers = vec![];
        for (tool, arguments) in [
            ("undo_change", json!({})),
            ("preview_changes", tower("Kule")),
        ] {
            let call = Call::parse(tool, Some(arguments))?;
            answers.push(remote.call(call, &protocol::Step::quiet()));
        }
        Ok(answers)
    })?;
    for answer in answers {
        assert_eq!(answer, Err(Refusal::NotAllowed(Permission::Edit)));
    }
    let recent = desk.view().recent.iter();
    let lines: Vec<_> = recent.map(|event| (event.what, event.refused)).collect();
    assert_eq!(lines, [(What::Proposed, true), (What::Undone, true)]);
    assert!(!has(&desk.e, "Kule"));
    Ok(())
}

#[test]
fn a_click_on_a_preview_that_nobody_saw_does_not_count() -> Test {
    use Agent::Codex;
    let time = Duration::from_millis(400);
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    look(&mut desk.e, time);
    let before = desk.e.project.clone();
    let first = desk.preview(Codex, tower("Bir"))?;
    // The click was meant for something else and arrives before the first frame.
    thread::sleep(time);
    desk.e.request(Wish::Accept);
    assert!(desk.message().contains("has just arrived"));
    // It also does not count right after the first frame.
    desk.press(Wish::Accept);
    assert_eq!(desk.decision(Codex, first.preview)?, State::Waiting);
    // An exchange at the last moment starts the time again.
    thread::sleep(time);
    let second = desk.preview(Codex, tower("İki"))?;
    desk.press(Wish::Accept);
    assert_eq!(desk.decision(Codex, second.preview)?, State::Waiting);
    assert_eq!(desk.e.project, before);
    thread::sleep(time);
    desk.press(Wish::Accept);
    assert_eq!(desk.decision(Codex, second.preview)?, State::Applied);
    assert!(has(&desk.e, "İki") && !has(&desk.e, "Bir"));
    // Saying no needs no time.
    let third = desk.preview(Codex, tower("Üç"))?;
    desk.e.request(Wish::Cancel);
    assert_eq!(desk.decision(Codex, third.preview)?, State::Dismissed);
    Ok(())
}

#[test]
fn switching_off_ends_everything_at_once() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    let project = desk.id();
    let root = desk.root();
    desk.allow(Codex, Permissions::reviewed())?;
    desk.incoming("Kristal.gltf", KRISTAL.as_bytes())?;
    desk.call(Codex, "import_file", json!({"file": "Kristal.gltf"}))??;
    desk.preview(Codex, tower("Kule"))?;
    let before = desk.e.project.clone();
    let link = desk.with(move |root| {
        let link = reach(root, Codex, project)?;
        link.ask(&Request::Attend(String::new()))?;
        Ok(link)
    })?;
    assert!(desk.program(Codex).live && desk.e.bridge.staged.len() == 1);

    desk.e.connect_command(Command::Enable(false));
    // The person sees the end in the same frame.
    assert_eq!(desk.view().access, connect::Access::Off);
    assert!(!desk.program(Codex).live && !desk.e.studio.active());
    assert!(desk.view().proposal.is_none() && desk.e.bridge.staged.is_empty());
    assert_eq!(desk.e.project, before);
    // An open connection gets one last answer. The permission stays for the next time.
    let (last, closed) = desk.with(move |_| {
        let last = link.ask(&Request::Status)?;
        Ok((last, link.ask(&Request::Status).is_err()))
    })?;
    assert_eq!(last, Reply::Refused(Refusal::NotConnected(Codex)));
    assert!(closed);
    desk.until("the removed announcement", |_| {
        Beacon::find(&root).is_empty()
    })?;
    assert_eq!(desk.program(Codex).allowed, Some(Permissions::reviewed()));

    // Slow work ends as well. Without that a test of the game would go on for a while.
    desk.e.connect_command(Command::Enable(true));
    desk.until("the open connection", |e| {
        let ready = e.files.view.connect.access == connect::Access::Ready;
        ready && !e.bridge.searching && e.bridge.unwritten == 0
    })?;
    let start = Instant::now();
    let call = Request::Tool(Call::parse("test_play", None)?);
    // Everything else is over, so the next sign is the question itself.
    let (woken, quiet) = (desk.woken.clone(), desk.woken.load(Ordering::SeqCst));
    let reply = desk.both(
        move |root| Ok(reach(root, Codex, project)?.ask(&call)?),
        |e| {
            if woken.load(Ordering::SeqCst) > quiet {
                e.connect_command(Command::Enable(false));
            }
            Ok(())
        },
    );
    // Depending on the moment the program gets a refusal, the result or a closed connection.
    if let Ok(reply) = reply {
        desk.harmless(&reply)?;
    }
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(desk.view().access, connect::Access::Off);
    let stopped = play::attempt(&desk.e.project, &[], |_| false, &|| true)?;
    assert_eq!(stopped.outcome, Outcome::Stopped);
    Ok(())
}

#[test]
fn quick_clicks_on_the_switch_leave_exactly_one_connection() -> Test {
    let mut desk = Desk::new()?;
    let (root, project) = (desk.root(), desk.id());
    for _ in 0..10 {
        desk.e.connect_command(Command::Enable(true));
        desk.poll();
        desk.e.connect_command(Command::Enable(false));
    }
    desk.allow(Agent::Codex, Permissions::default())?;
    desk.until("the end of the others", |_| Beacon::find(&root).len() == 1)?;
    assert_eq!(desk.status(project, Agent::Codex)?.project, Some(project));
    // A closed editor leaves no announcement behind.
    let Desk { e, home, .. } = desk;
    drop(e);
    assert!(Beacon::find(&root).is_empty());
    drop(home);
    Ok(())
}

#[test]
fn a_lost_permission_takes_the_preview_and_the_files_back() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.incoming("Kristal.gltf", KRISTAL.as_bytes())?;
    let looking = Permissions {
        edit: false,
        ..Permissions::reviewed()
    };
    for command in [
        Command::Allow(Codex, looking),
        Command::Refuse(Codex),
        Command::Remove(Codex),
    ] {
        desk.allow(Codex, Permissions::reviewed())?;
        desk.call(Codex, "import_file", json!({"file": "Kristal.gltf"}))??;
        let preview = desk.preview(Codex, tower("Kule"))?;
        let before = desk.e.project.clone();
        let files = desk.e.library.sources.len();
        desk.e.connect_command(command);
        assert!(!desk.e.studio.active() && desk.view().proposal.is_none());
        assert!(desk.e.bridge.staged.is_empty());
        assert_eq!(desk.e.library.sources.len(), files - 1);
        desk.press(Wish::Accept);
        assert_eq!(desk.e.project, before);
        let wish = json!({"preview": preview.preview});
        let answer = desk.call(Codex, "apply_preview", wish)?;
        let expected = if command == Command::Allow(Codex, looking) {
            Refusal::NotAllowed(Permission::Edit)
        } else {
            Refusal::NotConnected(Codex)
        };
        assert_eq!(answer, Err(expected));
        desk.until("the removal", |e| !e.files.view.connect.program(Codex).busy)?;
    }
    Ok(())
}

#[test]
fn two_programs_never_see_or_end_each_others_work() -> Test {
    use Agent::{Codex, Cursor};
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    desk.allow(Cursor, Permissions::reviewed())?;
    desk.incoming("Kristal.gltf", KRISTAL.as_bytes())?;
    let Answer::File(file) = desk.call(Codex, "import_file", json!({"file": "Kristal.gltf"}))??
    else {
        return Err("no file".into());
    };
    let preview = desk.preview(Codex, tower("Kule"))?;
    let other = json!({"preview": preview.preview});
    assert!(matches!(
        desk.call(Cursor, "preview_changes", tower("Çit"))?,
        Err(Refusal::Busy(_))
    ));
    for (tool, arguments) in [
        ("discard_preview", other.clone()),
        ("apply_preview", other),
        ("read_scene", json!({"preview": true})),
    ] {
        assert_eq!(desk.call(Cursor, tool, arguments)?, Err(Refusal::NoPreview));
    }
    assert_eq!(desk.decision(Codex, preview.preview)?, State::Waiting);
    desk.press(Wish::Accept);
    // Neither the file nor the change of the other one can be used.
    let place = json!({"title": "x", "place": [{"file": file.id, "ground": [0, 0, 0]}]});
    assert!(matches!(
        desk.call(Cursor, "preview_changes", place)?,
        Err(Refusal::Input(_))
    ));
    assert_eq!(
        desk.call(Cursor, "undo_change", json!({}))?,
        Err(Refusal::NothingToUndo)
    );
    desk.preview(Cursor, tower("Çit"))?;
    desk.press(Wish::Accept);
    assert_eq!(
        desk.call(Codex, "undo_change", json!({}))?,
        Err(Refusal::NotLast)
    );
    assert!(has(&desk.e, "Kule") && has(&desk.e, "Çit"));
    Ok(())
}

#[test]
fn many_questions_at_once_get_their_own_answers() -> Test {
    let mut desk = Desk::new()?;
    let project = desk.id();
    for agent in Agent::ALL {
        desk.allow(agent, Permissions::reviewed())?;
    }
    let objects = desk.e.project.entities().len();
    let done = desk.with(move |root| {
        thread::scope(|scope| {
            let ask = |n: usize| -> Far<usize> {
                let link = reach(root, Agent::ALL[n % 4], project)?;
                for limit in 1..=20 {
                    let call = Call::parse("read_scene", Some(json!({"limit": limit})))?;
                    match link.ask(&Request::Tool(call))? {
                        Reply::Done(Answer::Scene(scene)) => {
                            assert_eq!(scene.total, objects);
                            assert_eq!(scene.objects.len(), limit.min(objects));
                        }
                        other => return Err(format!("{other:?}").into()),
                    }
                }
                Ok(20)
            };
            let all: Vec<_> = (0..32).map(|n| scope.spawn(move || ask(n))).collect();
            all.into_iter()
                .map(|one| one.join().map_err(|_| "a program panicked")?)
                .sum::<Far<usize>>()
        })
    })?;
    assert_eq!(done, 640);
    // Reading is one line for each program, however often it happens in a row.
    assert!(desk.view().recent.len() <= RECENT);

    // A program without an end cannot open more and more connections.
    desk.until("free seats", |_| true)?;
    let (kept, refused, again) = desk.with(move |root| {
        let beacon = Beacon::find(root).pop().ok_or("no editor")?.1;
        let mut links = vec![];
        let mut refused = 0;
        for _ in 0..80 {
            match beacon.connect(Agent::Codex, project) {
                Ok(link) => links.push(link),
                Err(_) => refused += 1,
            }
        }
        let kept = links.len();
        links.clear();
        Ok((kept, refused, reach(root, Agent::Codex, project).is_ok()))
    })?;
    assert!(kept <= 64 && refused >= 16, "{kept} and {refused}");
    assert!(again);
    Ok(())
}

#[test]
fn a_large_change_is_one_step_of_the_history() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    let empty = desk.e.project.clone();
    // One group with 150 stones. A batch of the assistant ends at 64 operations.
    let group = json!({"alias": "@g", "name": "Duvar", "kind": "group", "position": [0, 0, 0]});
    desk.preview(Codex, json!({"title": "Duvar", "add": [group]}))?;
    desk.press(Wish::Accept);
    let find = |e: &EditorSession| {
        let mut all = e.project.entities().iter();
        all.find(|(_, data)| data.name == "Duvar")
            .map(|(&id, _)| id)
    };
    let wall = find(&desk.e).ok_or("no group")?;
    for row in 0..3 {
        let stones: Vec<_> = (0..50)
            .map(|n| {
                json!({
                    "name": format!("Taş {row}/{n}"),
                    "kind": "cube",
                    "position": [n, row, 0],
                    "parent": wall,
                })
            })
            .collect();
        desk.preview(Codex, json!({"title": "Taşlar", "add": stones}))?;
        desk.press(Wish::Accept);
    }
    let before = desk.e.project.clone();
    let moved = json!({"title": "Kaydır", "change": [{"object": wall, "position": [10, 0, 0]}]});
    let preview = desk.preview(Codex, moved)?;
    assert_eq!(preview.changes.len(), 1);
    desk.press(Wish::Accept);
    let place = |e: &EditorSession, name: &str| {
        let mut all = e.project.entities().values();
        all.find(|data| data.name == name)
            .map(|data| data.transform.translation.map(f32::round))
    };
    assert_eq!(place(&desk.e, "Taş 2/49"), Some([59., 2., 0.]));
    assert!(desk.call(Codex, "undo_change", json!({}))?.is_ok());
    desk.press(Wish::Accept);
    assert!(desk.e.project.same_content(&before));
    for _ in 0..4 {
        desk.e.action(Action::Undo)?;
    }
    assert!(desk.e.project.same_content(&empty));
    Ok(())
}

#[test]
fn another_project_stays_private() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    let (first, folder) = (desk.id(), desk.folder());
    let reviewed = Permissions::reviewed();
    desk.allow(Codex, reviewed)?;
    desk.preview(Codex, tower("Kule"))?;
    // The person cannot leave with an open question, and the answer to it is no.
    assert!(desk.project(hub::Command::Center).is_err());
    desk.press(Wish::Cancel);
    desk.project(hub::Command::Center)?;
    assert!(desk.view().folder.is_none() && desk.view().recent.is_empty());
    let center = Status {
        center: true,
        allowed: Some(reviewed),
        ..Status::default()
    };
    assert_eq!(desk.status(first, Codex)?, center);

    desk.create("Gizli")?;
    let second = desk.id();
    assert_ne!(first, second);
    // The program was let into one project, and the other one gives nothing away.
    assert_eq!(desk.program(Codex).allowed, None);
    assert_eq!(desk.status(second, Codex)?, Status::default());
    let closed = desk.status(first, Codex)?;
    let hidden = Status {
        allowed: Some(reviewed),
        ..Status::default()
    };
    assert_eq!(closed, hidden);
    let read = || -> Result<Request, _> { Call::parse("read_scene", None).map(Request::Tool) };
    let answer = desk.ask_about(first, Codex, read()?)?;
    assert_eq!(answer, Reply::Refused(Refusal::NotOpen));
    let answer = desk.ask_about(second, Codex, read()?)?;
    assert_eq!(answer, Reply::Refused(Refusal::NotConnected(Codex)));
    let answer = desk.ask_about(first, Codex, Request::Open)?;
    assert!(matches!(&answer, Reply::Refused(Refusal::Busy(text)) if !text.contains("Gizli")));

    // From the project center the program can open its own project, and only that.
    desk.project(hub::Command::Center)?;
    let answer = desk.ask_about(second, Codex, Request::Open)?;
    assert_eq!(answer, Reply::Refused(Refusal::NotConnected(Codex)));
    assert!(desk.e.files.view.screen == Screen::Center);
    let answer = desk.ask_about(first, Codex, Request::Open)?;
    assert_eq!(answer, Reply::Status(center));
    let status = desk.status(first, Codex)?;
    assert_eq!(
        (status.project, status.name.as_str()),
        (Some(first), "Bahçe")
    );
    assert_eq!(desk.id(), first);
    assert_eq!(desk.view().recent[0].what, What::Opened);
    assert_eq!(desk.view().folder.as_ref(), Some(&folder));

    // A folder that was moved is a question for the person.
    fs::rename(&folder, folder.with_file_name("Taşındı"))?;
    desk.project(hub::Command::Center)?;
    let answer = desk.ask_about(first, Codex, Request::Open)?;
    assert!(matches!(answer, Reply::Refused(Refusal::Failed(_))));
    Ok(())
}

#[test]
fn a_game_belongs_to_whoever_started_it() -> Test {
    use Agent::{Codex, Cursor};
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    desk.allow(Cursor, Permissions::reviewed())?;
    let play = |desk: &mut Desk, agent, tool: &str| -> Test<Play> {
        match desk.call(agent, tool, json!({}))?? {
            Answer::Play(play) => Ok(play),
            other => Err(format!("no game: {other:?}").into()),
        }
    };
    assert_eq!(play(&mut desk, Codex, "read_play")?, Play::default());
    let preview = desk.preview(Codex, tower("Kule"))?;
    let early = desk.call(Codex, "start_play", json!({}))?;
    assert!(matches!(early, Err(Refusal::Busy(_))), "{early:?}");
    assert_eq!(desk.decision(Codex, preview.preview)?, State::Waiting);
    desk.press(Wish::Cancel);

    let started = play(&mut desk, Codex, "start_play")?;
    assert!(started.running && started.goal == 3 && desk.e.play.is_some());
    for _ in 0..30 {
        desk.e
            .advance(Duration::from_millis(40), glam::Vec3::ZERO)?;
    }
    let state = play(&mut desk, Cursor, "read_play")?;
    assert!((state.seconds - 1.2).abs() < 0.01 && state.player.is_some());
    for (agent, tool, arguments) in [
        (Codex, "start_play", json!({})),
        (Codex, "preview_changes", tower("Kule")),
        (Codex, "undo_change", json!({})),
    ] {
        let answer = desk.call(agent, tool, arguments)?;
        let undo = tool == "undo_change" && answer == Err(Refusal::NothingToUndo);
        assert!(undo || answer == Err(Refusal::Playing), "{tool} {answer:?}");
    }
    assert!(matches!(
        desk.call(Cursor, "stop_play", json!({}))?,
        Err(Refusal::Busy(_))
    ));
    let stopped = play(&mut desk, Codex, "stop_play")?;
    assert!(!stopped.running && desk.e.play.is_none());
    assert_eq!(stopped.seconds, state.seconds);
    // The result is still there, and a game of the person belongs to the person.
    desk.e.action(Action::TogglePlay)?;
    desk.poll();
    let stop = desk.call(Codex, "stop_play", json!({}))?;
    assert!(matches!(stop, Err(Refusal::Busy(_))) && desk.e.play.is_some());
    desk.e.action(Action::TogglePlay)?;
    assert!(!play(&mut desk, Codex, "stop_play")?.running);

    // The automatic test plays a copy, while the person sees nothing of it.
    let Answer::Trial(Trial {
        outcome,
        score,
        goal,
        missed,
        ..
    }) = desk.call(Codex, "test_play", json!({}))??
    else {
        return Err("no test".into());
    };
    assert_eq!((outcome, score, goal), (Outcome::Finished, 3, 3));
    assert!(missed.is_empty() && desk.e.play.is_none());
    Ok(())
}

/// The window and a program show the same list, whoever the game is for.
#[test]
fn a_program_reads_the_export_check_of_the_window() -> Test {
    use Agent::Codex;
    use rengine_export::{Progress, Settings, Target};
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    let player = desk.home.path().join("no player.exe");
    desk.e.export.program = Some(player.clone());
    let check = |desk: &mut Desk, target: &str| -> Test<Export> {
        match desk.call(Codex, "check_export", json!({"target": target}))?? {
            Answer::Export(export) => Ok(export),
            other => Err(format!("no check: {other:?}").into()),
        }
    };
    let texts = |export: &Export| -> Vec<String> {
        export
            .issues
            .iter()
            .map(|issue| issue.text.clone())
            .collect()
    };
    let words = |report: &rengine_export::Report| -> Vec<String> {
        report.issues.iter().map(ToString::to_string).collect()
    };
    desk.e
        .export_command(rengine_ui::export::Command::Check(false));
    let end = Instant::now() + PATIENCE;
    while desk.e.files.view.export.report.is_none() && Instant::now() < end {
        desk.e.poll_export(&mut desk.panels);
        thread::sleep(TICK);
    }
    let friend = check(&mut desk, "friend")?;
    let shown = desk.e.files.view.export.report.clone().ok_or("no report")?;
    assert_eq!(texts(&friend), words(&shown));
    assert!(friend.blocked && shown.blocked());

    // The numbers for the stores are those of the latest export.
    let known = Settings {
        steam_app: "4801234".into(),
        steam_depot: "4801235".into(),
        ..Settings::default()
    };
    let store = |export: &Export| {
        let mut issues = export.issues.iter().filter(|issue| issue.area == "store");
        issues.any(|issue| issue.level == Level::Blocker)
    };
    assert!(store(&check(&mut desk, "steam")?));
    desk.e
        .export_command(rengine_ui::export::Command::Close(known.clone()));
    for (name, target) in [("steam", Target::Steam), ("epic", Target::Epic)] {
        let export = check(&mut desk, name)?;
        let settings = Settings {
            target,
            ..known.clone()
        };
        let folder = desk.folder();
        let report = rengine_export::check(&folder, &player, &settings, &Progress::default());
        let report = report.map_err(|_| "the check stopped")?;
        assert_eq!(texts(&export), words(&report));
        assert!(!store(&export), "{export:?}");
        assert!(!texts(&export).concat().contains("480123"));
    }
    Ok(())
}

#[test]
fn the_export_check_reads_the_saved_project() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    // Tests have no player program beside them. Everything else is in order.
    desk.e.export.program = Some(desk.home.path().join("no player.exe"));
    let check = |desk: &mut Desk| -> Test<Export> {
        match desk.call(Codex, "check_export", json!({"target": "friend"}))?? {
            Answer::Export(export) => Ok(export),
            other => Err(format!("no check: {other:?}").into()),
        }
    };
    let good = check(&mut desk)?;
    assert!(!good.unsaved, "{good:?}");
    let areas = |export: &Export, level| {
        let of = export.issues.iter().filter(|issue| issue.level == level);
        of.map(|issue| issue.area.clone()).collect::<Vec<_>>()
    };
    assert_eq!(areas(&good, Level::Blocker), ["program"]);
    assert_eq!(
        areas(&good, Level::Passed),
        ["start_scene", "assets", "links", "play", "secrets"]
    );

    desk.incoming("Kristal.gltf", KRISTAL.as_bytes())?;
    let Answer::File(file) = desk.call(Codex, "import_file", json!({"file": "Kristal.gltf"}))??
    else {
        return Err("no file".into());
    };
    let place = json!({"title": "Kristal", "place": [{"file": file.id, "ground": [3, 0, 3]}]});
    desk.preview(Codex, place)?;
    desk.press(Wish::Accept);
    assert!(check(&mut desk)?.unsaved);
    desk.project(hub::Command::Save)?;
    let saved = check(&mut desk)?;
    assert!(!saved.unsaved, "{saved:?}");
    assert_eq!(areas(&saved, Level::Blocker), ["program"]);
    assert!(areas(&saved, Level::Passed).contains(&"assets".to_owned()));

    let source = desk.e.project.resources()[&file.id].source;
    let source = rengine_game::project::source_path(&desk.folder(), source);
    let bytes = fs::read(&source)?;
    fs::write(&source, [bytes.as_slice(), b" "].concat())?;
    let changed = check(&mut desk)?;
    assert!(changed.blocked && changed.issues[0].text.contains("“Kristal.gltf”"));
    fs::remove_file(&source)?;
    let missing = check(&mut desk)?;
    assert_eq!(areas(&missing, Level::Blocker), ["assets", "program"]);
    fs::write(desk.folder().join("scene.json"), "{")?;
    assert_eq!(
        areas(&check(&mut desk)?, Level::Blocker),
        ["project", "program"]
    );
    Ok(())
}

/// The window shows nothing while a graphics card is replaced, so a click there means nothing.
#[test]
fn a_new_graphics_card_shows_the_preview_before_it_can_be_applied() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    let preview = desk.preview(Codex, tower("Kule"))?;
    desk.e.proposal_drawn();
    desk.e.proposal_hidden();
    desk.e.request(Wish::Accept);
    assert!(
        desk.message().contains("just arrived"),
        "{}",
        desk.message()
    );
    assert_eq!(desk.decision(Codex, preview.preview)?, State::Waiting);
    assert!(!has(&desk.e, "Kule"));
    desk.press(Wish::Accept);
    assert_eq!(desk.decision(Codex, preview.preview)?, State::Applied);
    assert!(has(&desk.e, "Kule"));
    Ok(())
}

#[test]
fn a_file_joins_the_project_only_with_an_approved_change() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    desk.incoming("Kristal.gltf", KRISTAL.as_bytes())?;
    let import = |desk: &mut Desk| -> Test<Imported> {
        match desk.call(Codex, "import_file", json!({"file": "Kristal.gltf"}))?? {
            Answer::File(file) => Ok(file),
            other => Err(format!("no file: {other:?}").into()),
        }
    };
    let assets = desk.folder().join("assets");
    let file = import(&mut desk)?;
    assert!(!file.in_project && file.size.is_some() && file.triangles > Some(0));
    // The same file again is the same file.
    assert_eq!(import(&mut desk)?, file);
    assert!(desk.e.project.resources().is_empty() && !assets.exists());
    let place = json!({
        "title": "Kristal",
        "place": [{"file": file.id, "ground": [3, 0, 3], "height": 2}],
    });
    let first = desk.preview(Codex, place.clone())?;
    assert_eq!(first.changes[0], "Add file Kristal.gltf to the project");
    desk.press(Wish::Cancel);
    // A frame of the editor does not throw the file away, and the agent can try again.
    desk.e.forget_unused_sources();
    assert!(desk.e.project.resources().is_empty() && desk.e.bridge.staged.len() == 1);
    let second = desk.preview(Codex, place)?;
    desk.press(Wish::Accept);
    let new = second.created[0].id;
    assert!(desk.e.project.entities()[&new].shape == Shape::Mesh(file.id));
    assert_eq!(desk.e.project.resources()[&file.id].name, "Kristal.gltf");
    assert!(desk.e.bridge.staged.is_empty());
    let source = desk.e.project.resources()[&file.id].source;
    assert!(desk.e.files.view.thumbs.contains_key(&source));
    assert!(import(&mut desk)?.in_project);

    desk.project(hub::Command::Save)?;
    let (id, folder) = (desk.id(), desk.folder());
    let mut desk = desk.restart()?;
    desk.project(hub::Command::Open(folder, Some(id)))?;
    assert!(desk.e.files.view.missing.is_empty());
    assert_eq!(desk.e.project.resources()[&file.id].name, "Kristal.gltf");
    Ok(())
}

#[test]
fn no_other_file_can_be_reached() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    let bytes = KRISTAL.as_bytes();
    desk.incoming("Resim.png", b"not a picture")?;
    desk.incoming("Notlar.txt", bytes)?;
    fs::create_dir_all(desk.folder().join("incoming").join("alt.glb"))?;
    fs::write(desk.folder().join("Kristal.gltf"), bytes)?;
    let outside = desk.home.path().join("Kristal.gltf");
    fs::write(&outside, bytes)?;
    for name in [
        "../Kristal.gltf",
        "..\\Kristal.gltf",
        "../../Kristal.gltf",
        "./Kristal.gltf",
        "alt.glb",
        "alt.glb/Kristal.gltf",
        "Kristal.gltf",
        "Kristal.gltf:stream.glb",
        "Resim.png",
        "Notlar.txt",
        "CON.glb",
        "",
        &outside.to_string_lossy(),
        "\\\\server\\share\\a.glb",
    ] {
        // The first check happens before the call leaves the program of the agent.
        let Ok(call) = Call::parse("import_file", Some(json!({"file": name}))) else {
            continue;
        };
        let reply = desk.with({
            let project = desk.id();
            move |root| Ok(reach(root, Codex, project)?.ask(&Request::Tool(call))?)
        })?;
        assert!(
            matches!(&reply, Reply::Refused(Refusal::Input(_))),
            "{name}: {reply:?}"
        );
    }
    assert!(desk.e.bridge.staged.is_empty() && desk.e.project.resources().is_empty());
    Ok(())
}

#[test]
fn permissions_survive_a_restart_and_follow_other_windows() -> Test {
    use Agent::{Codex, Cursor};
    let mut desk = Desk::new()?;
    let (id, folder, root) = (desk.id(), desk.folder(), desk.root());
    desk.allow(Codex, Permissions::reviewed())?;
    desk.allow(Cursor, Permissions::default())?;
    // The last click right before the end counts as well.
    desk.e.connect_command(Command::Refuse(Cursor));
    let mut desk = desk.restart()?;
    // The announcement of the first editor is gone, and there is exactly one new one.
    assert_ne!(desk.view().access, connect::Access::Off);
    desk.until("the open connection", |e| {
        e.files.view.connect.access == connect::Access::Ready
    })?;
    assert_eq!(Beacon::find(&root).len(), 1);
    desk.project(hub::Command::Open(folder, Some(id)))?;
    assert_eq!(desk.program(Codex).allowed, Some(Permissions::reviewed()));
    assert_eq!(desk.program(Cursor).allowed, None);
    desk.preview(Codex, tower("Kule"))?;

    // Another window takes the permission back, and later everything.
    Access::change(&root, |access| access.refuse(Codex, id))?;
    desk.until("the other window", |e| {
        e.files.view.connect.program(Codex).allowed.is_none()
    })?;
    assert!(!desk.e.studio.active() && desk.view().proposal.is_none());
    Access::change(&root, |access| access.enabled = false)?;
    desk.until("the switch of the other window", |e| {
        e.files.view.connect.access == connect::Access::Off
    })?;
    Access::change(&root, |access| access.enabled = true)?;
    desk.until("the switch of the other window", |e| {
        e.files.view.connect.access == connect::Access::Ready
    })
}

#[test]
fn a_damaged_permission_file_lets_nobody_in() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    let (id, folder, root) = (desk.id(), desk.folder(), desk.root());
    desk.allow(Codex, Permissions::reviewed())?;
    desk.until("the saved permissions", |e| e.bridge.unwritten == 0)?;
    let Desk { e, home, .. } = desk;
    drop(e);
    let file = root.join("bridge").join("access.json");
    fs::write(&file, "{\"version\": 1, \"enabled\": tr")?;
    let mut desk = Desk::start(home)?;
    assert_eq!(desk.view().access, connect::Access::Off);
    assert_eq!(desk.view().trouble.as_deref(), Some(store::DAMAGED));
    desk.project(hub::Command::Open(folder, Some(id)))?;
    assert_eq!(desk.program(Codex).allowed, None);
    // A new decision replaces the file, and the message goes away.
    desk.allow(Codex, Permissions::default())?;
    desk.until("the new file", |e| {
        e.bridge.unwritten == 0 && e.files.view.connect.trouble.is_none()
    })?;
    let read = Access::load(&root)?;
    assert_eq!(read.allowed(Codex, id), Some(Permissions::default()));
    Ok(())
}

/// Files of a folder with their content.
fn content(folder: &Path) -> io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.clone(), fs::read(path)?);
            }
        }
    }
    Ok(found)
}

#[test]
fn a_setup_prepares_the_project_and_is_taken_back_completely() -> Test {
    let mut desk = Desk::new()?;
    let folder = desk.folder();
    let own = "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"other\" }\n  }\n}\n";
    fs::write(folder.join(".mcp.json"), own)?;
    let before = content(&folder)?;
    let ready = |e: &EditorSession| {
        let view = &e.files.view.connect;
        !e.bridge.searching
            && Agent::ALL
                .into_iter()
                .all(|agent| !view.program(agent).busy)
    };
    // Without the server program nothing is written, and the person learns why.
    desk.e.bridge.server = desk.home.path().join("missing").join("rengine_mcp.exe");
    desk.e.connect_command(Command::Install(Agent::Codex));
    assert!(desk.program(Agent::Codex).busy);
    desk.until("the first try", ready)?;
    let trouble = desk.view().trouble.clone().unwrap_or_default();
    assert_eq!(trouble, SetupError::Program.to_string());
    assert_eq!(content(&folder)?, before);

    let server = desk.home.path().join("rengine_mcp.exe");
    fs::write(&server, b"")?;
    desk.e.bridge.server = server;
    for agent in Agent::ALL {
        desk.e.connect_command(Command::Install(agent));
        desk.until("the setup", ready)?;
        let program = desk.program(agent);
        assert_eq!(program.problem, None);
        assert_eq!(program.setup, Setup::Done);
        assert_eq!(program.allowed, Some(Permissions::reviewed()));
        assert!(program.manual.is_some());
        for file in &program.files {
            assert!(folder.join(file).is_file(), "{file}");
        }
    }
    desk.until("the open connection", |e| {
        e.files.view.connect.access == connect::Access::Ready
    })?;
    // A second look finds the same, and the choice of the person stays after a repair.
    let agent = Agent::Cursor;
    desk.e
        .connect_command(Command::Allow(agent, Permissions::default()));
    fs::remove_file(folder.join(".cursor").join("mcp.json"))?;
    desk.e.connect_command(Command::Search);
    desk.until("the search", ready)?;
    assert_eq!(desk.program(agent).setup, Setup::None);
    desk.e.connect_command(Command::Install(agent));
    desk.until("the repair", ready)?;
    assert_eq!(desk.program(agent).setup, Setup::Done);
    assert_eq!(desk.program(agent).allowed, Some(Permissions::default()));
    // A damaged file of the person is not touched.
    fs::write(folder.join(".cursor").join("mcp.json"), "{")?;
    desk.e.connect_command(Command::Install(agent));
    desk.until("the damaged file", ready)?;
    let problem = desk.program(agent).problem.clone().unwrap_or_default();
    assert!(
        problem.starts_with(".cursor/mcp.json is damaged."),
        "{problem}"
    );
    assert_eq!(
        fs::read_to_string(folder.join(".cursor").join("mcp.json"))?,
        "{"
    );
    fs::remove_file(folder.join(".cursor").join("mcp.json"))?;

    for agent in Agent::ALL {
        desk.e.connect_command(Command::Remove(agent));
        assert_eq!(desk.program(agent).allowed, None);
        desk.until("the removal", ready)?;
        assert_eq!(desk.program(agent).setup, Setup::None);
        assert_eq!(desk.program(agent).problem, None);
    }
    assert_eq!(content(&folder)?, before);
    Ok(())
}

#[test]
fn a_busy_editor_says_why_and_stays_untouched() -> Test {
    use Agent::Codex;
    let mut desk = Desk::new()?;
    desk.allow(Codex, Permissions::reviewed())?;
    let busy = |desk: &mut Desk| -> Test {
        let answer = desk.call(Codex, "preview_changes", tower("Kule"))?;
        assert!(matches!(answer, Err(Refusal::Busy(_))), "{answer:?}");
        // Looking around is always possible.
        assert!(desk.call(Codex, "read_scene", json!({}))?.is_ok());
        Ok(())
    };
    // A proposal of the assistant in the editor waits for the person.
    let op = SceneOp::SetLighting {
        lighting: rengine_core::Lighting {
            illuminance_lux: 1234.,
            ..desk.e.project.lighting()
        },
    };
    desk.e.local_preview(vec![op], "Assistant".into())?;
    let title = |e: &EditorSession| e.studio.view.review.as_ref().map(|r| r.title.clone());
    let shown = title(&desk.e);
    busy(&mut desk)?;
    assert!(shown.is_some() && title(&desk.e) == shown && desk.view().proposal.is_none());
    // Its preview is not a preview of the program either.
    let peek = desk.call(Codex, "read_scene", json!({"preview": true}))?;
    assert_eq!(peek, Err(Refusal::NoPreview));
    // Losing the permission does not end the work of somebody else.
    desk.e.connect_command(Command::Refuse(Codex));
    assert_eq!(title(&desk.e), shown);
    desk.allow(Codex, Permissions::reviewed())?;
    desk.press(Wish::Accept);
    assert_eq!(desk.e.project.lighting().illuminance_lux, 1234.);

    desk.e.files.view.importing = true;
    busy(&mut desk)?;
    desk.e.files.view.importing = false;
    let id = *desk.e.project.entities().keys().next().ok_or("empty")?;
    desk.e.dragged = Some((id, desk.e.project.entities()[&id].transform));
    busy(&mut desk)?;
    desk.e.dragged = None;
    // The question about unsaved work belongs to the person alone.
    desk.project(hub::Command::Center)?;
    assert!(desk.e.files.view.screen == Screen::Confirm);
    busy(&mut desk)?;
    desk.project(hub::Command::Cancel)?;
    desk.preview(Codex, tower("Kule"))?;
    Ok(())
}

#[test]
fn every_message_for_the_person_has_a_turkish_text() {
    let mut count = 0;
    for source in [
        include_str!("door.rs"),
        include_str!("proposal.rs"),
        include_str!("setup.rs"),
        include_str!("store.rs"),
    ] {
        let code = source.split("#[cfg(test)]").next().unwrap_or(source);
        for line in code.lines().map(str::trim).filter(|l| !l.starts_with("//")) {
            for text in line.split('"').skip(1).step_by(2) {
                let sentence = text.starts_with(char::is_uppercase)
                    && text.contains(' ')
                    && text.ends_with('.');
                if sentence {
                    let named = format!("Codex · {text}");
                    for text in [text, named.as_str()] {
                        assert_ne!(rengine_ui::localize(text, true), text, "no translation");
                        assert_eq!(rengine_ui::localize(text, false), text);
                    }
                    count += 1;
                }
            }
        }
    }
    assert!(count >= 9, "only {count} messages found");
    for text in ["Take back the last change", "One proposed change"] {
        assert_ne!(rengine_ui::localize(text, true), text);
    }
}

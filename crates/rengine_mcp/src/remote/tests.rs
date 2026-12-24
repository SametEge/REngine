use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::*;
use crate::{
    link::{Hello, Listener},
    tools::{
        Nothing, Permission, ReadScene,
        answer::{Decision, Play, Scene},
    },
};

type Test = Result<(), Box<dyn std::error::Error>>;

/// What the fake editor does with a request.
enum React {
    Say(Reply),
    /// Take the question and never answer.
    Sleep,
    /// End the connection.
    Leave,
}

type Mind = Arc<dyn Fn(&Hello, &Request) -> React + Send + Sync>;

/// An editor without a window, with the real connection.
struct Editor {
    closer: crate::link::Closer,
    asked: Arc<Mutex<Vec<Request>>>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.closer.close();
    }
}

impl Editor {
    fn open(root: &std::path::Path, mind: Mind) -> io::Result<Self> {
        let listener = Listener::open(root)?;
        let closer = listener.closer();
        let asked = Arc::<Mutex<Vec<Request>>>::default();
        let all = asked.clone();
        thread::spawn(move || {
            while let Ok(guest) = listener.accept() {
                let (mind, all) = (mind.clone(), all.clone());
                thread::spawn(move || -> io::Result<()> {
                    let (hello, link) = guest.check()?;
                    loop {
                        let request = link.next()?;
                        lock(&all).push(request.clone());
                        match mind(&hello, &request) {
                            React::Say(reply) => link.answer(&reply)?,
                            React::Sleep => thread::sleep(Duration::from_secs(3)),
                            React::Leave => return Ok(()),
                        }
                    }
                });
            }
        });
        Ok(Self { closer, asked })
    }
    fn tools(&self) -> usize {
        let asked = lock(&self.asked);
        asked
            .iter()
            .filter(|r| matches!(r, Request::Tool(_)))
            .count()
    }
}

fn play(seconds: f32) -> Answer {
    Answer::Play(Play {
        seconds,
        ..Play::default()
    })
}

fn showing(project: Uuid) -> Status {
    Status {
        project: Some(project),
        name: "Village".to_owned(),
        allowed: Some(Permissions::reviewed()),
        ..Status::default()
    }
}

/// An editor that has the project open and answers every tool.
fn ready(project: Uuid) -> Mind {
    Arc::new(move |_, request| {
        React::Say(match request {
            Request::Tool(Call::ReadScene(_)) => {
                Reply::Done(Answer::Scene(Box::<Scene>::default()))
            }
            Request::Tool(_) => Reply::Done(play(1.)),
            _ => Reply::Status(showing(project)),
        })
    })
}

struct World {
    root: tempfile::TempDir,
    project: Uuid,
}

impl World {
    fn new(allowed: Option<Permissions>) -> Result<Self, Box<dyn std::error::Error>> {
        let world = Self {
            root: tempfile::tempdir()?,
            project: Uuid::new_v4(),
        };
        if let Some(allowed) = allowed {
            Access::change(world.root.path(), |access| {
                access.enabled = true;
                access.allow(Agent::Codex, world.project, allowed);
            })?;
        }
        Ok(world)
    }
    /// The start of the editor is a test failure unless a test expects it.
    fn remote(&self, start: impl Fn() -> io::Result<()> + Send + Sync + 'static) -> Arc<Remote> {
        let patience = Patience {
            answer: Duration::from_millis(400),
            work: Duration::from_millis(900),
            start: Duration::from_millis(2500),
            pause: Duration::from_millis(20),
        };
        let root = self.root.path().to_owned();
        Arc::new(Remote::new(Agent::Codex, self.project, root).with(patience, start))
    }
}

fn never() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn read() -> Call {
    Call::ReadScene(ReadScene::default())
}

fn wish(wait_seconds: u64) -> Call {
    Call::ApplyPreview(ApplyPreview {
        preview: Uuid::new_v4(),
        wait_seconds,
    })
}

#[test]
fn nothing_happens_without_the_consent_of_the_user() -> Test {
    let counted = Arc::new(AtomicUsize::new(0));
    let start = |counted: &Arc<AtomicUsize>| {
        let counted = counted.clone();
        move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    };
    // No file, everything off, and another agent or project.
    let world = World::new(None)?;
    let editor = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(start(&counted));
    let refusal = Refusal::NotConnected(Agent::Codex);
    for round in 0..4 {
        for call in [read(), wish(1), Call::StartPlay(Nothing {})] {
            assert_eq!(remote.call(call, &Step::quiet()), Err(refusal.clone()));
        }
        assert_eq!(remote.open(&Step::quiet()), Err(refusal.clone()));
        Access::change(world.root.path(), |access| match round {
            0 => access.allow(Agent::Codex, world.project, Permissions::reviewed()),
            1 => {
                access.enabled = true;
                access.projects.clear();
                access.allow(Agent::Cursor, world.project, Permissions::reviewed());
            }
            _ => access.allow(Agent::Codex, Uuid::new_v4(), Permissions::reviewed()),
        })?;
    }
    // A damaged file counts as no.
    std::fs::write(world.root.path().join("bridge").join("access.json"), b"{")?;
    assert_eq!(remote.call(read(), &Step::quiet()), Err(refusal));
    let overview = remote.status(&Step::quiet());
    assert!(!overview.connected && overview.allowed == Permissions::default());
    assert!(overview.next.contains(PLACE), "{}", overview.next);

    // One switch is off. The editor is not even asked about a decision.
    let world = World::new(Some(Permissions {
        play: true,
        ..Permissions::default()
    }))?;
    let other = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(start(&counted));
    assert_eq!(
        remote.call(wish(0), &Step::quiet()),
        Err(Refusal::NotAllowed(Permission::Edit))
    );
    assert!(
        remote
            .call(Call::StartPlay(Nothing {}), &Step::quiet())
            .is_ok()
    );
    assert_eq!((editor.tools(), other.tools()), (0, 1));
    assert_eq!(counted.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn an_open_editor_hears_of_a_request_that_a_switch_forbids() -> Test {
    let world = World::new(Some(Permissions {
        play: true,
        ..Permissions::default()
    }))?;
    let started = Arc::new(AtomicUsize::new(0));
    let count = started.clone();
    let remote = world.remote(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let undo = || remote.call(Call::UndoChange(Nothing {}), &Step::quiet());
    let refusal = Refusal::NotAllowed(Permission::Edit);
    // Nothing is opened for a request that gets a no.
    assert_eq!(undo(), Err(refusal.clone()));
    // An editor with another project learns nothing about it.
    let other = Editor::open(world.root.path(), ready(Uuid::new_v4()))?;
    assert_eq!(undo(), Err(refusal.clone()));
    assert_eq!(other.tools(), 0);

    let on = Arc::new(AtomicBool::new(false));
    let (switch, no, project) = (on.clone(), refusal.clone(), world.project);
    let mind: Mind = Arc::new(move |_, request| {
        React::Say(match request {
            Request::Tool(_) if switch.load(Ordering::SeqCst) => Reply::Done(play(2.)),
            Request::Tool(_) => Reply::Refused(no.clone()),
            _ => Reply::Status(showing(project)),
        })
    });
    let editor = Editor::open(world.root.path(), mind)?;
    assert_eq!(undo(), Err(refusal));
    assert_eq!(editor.tools(), 1);
    // The user turned the switch on just now.
    on.store(true, Ordering::SeqCst);
    assert_eq!(undo(), Ok(play(2.)));
    assert_eq!(started.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn a_call_reaches_the_editor_with_the_project() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let stranger = Uuid::new_v4();
    let _other = Editor::open(world.root.path(), ready(stranger))?;
    let editor = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(never);
    let answer = remote.call(read(), &Step::quiet())?;
    assert_eq!(answer, Answer::Scene(Box::default()));
    assert_eq!(
        remote.call(Call::ReadPlay(Nothing {}), &Step::quiet())?,
        play(1.)
    );
    assert_eq!(editor.tools(), 2);
    let overview = remote.open(&Step::quiet())?;
    assert_eq!(overview.editor, crate::tools::answer::Editor::Ready);
    assert_eq!(overview.project.as_deref(), Some("Village"));
    Ok(())
}

#[test]
fn a_closed_editor_is_started_once_and_opens_the_project() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let starts = Arc::new(AtomicUsize::new(0));
    let running = Arc::<Mutex<Option<Editor>>>::default();
    let opened = Arc::new(AtomicBool::new(false));
    let start = {
        let (starts, running) = (starts.clone(), running.clone());
        let (root, project) = (world.root.path().to_owned(), world.project);
        move || {
            starts.fetch_add(1, Ordering::SeqCst);
            let (root, running, opened) = (root.clone(), running.clone(), opened.clone());
            // A window needs a moment, and so does the project.
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(150));
                let ready = ready(project);
                let mind: Mind = Arc::new(move |hello, request| match request {
                    Request::Open => {
                        assert_eq!(hello.project, project);
                        opened.store(true, Ordering::SeqCst);
                        React::Say(Reply::Status(Status {
                            center: true,
                            ..Status::default()
                        }))
                    }
                    _ if opened.load(Ordering::SeqCst) => ready(hello, request),
                    _ => React::Say(Reply::Status(Status {
                        center: true,
                        ..Status::default()
                    })),
                });
                *lock(&running) = Editor::open(&root, mind).ok();
            });
            Ok(())
        }
    };
    let remote = world.remote(start);
    // These never open a window, because they need something that is already there.
    for (call, expected) in [
        (wish(0), Refusal::NoPreview),
        (Call::UndoChange(Nothing {}), Refusal::NothingToUndo),
        (Call::ReadPlay(Nothing {}), Refusal::NotOpen),
        (Call::StopPlay(Nothing {}), Refusal::NotOpen),
    ] {
        assert_eq!(remote.call(call, &Step::quiet()), Err(expected));
    }
    let before = remote.status(&Step::quiet());
    assert_eq!(before.editor, crate::tools::answer::Editor::Closed);
    assert!(before.connected && before.next.contains("read_scene"));
    assert_eq!(starts.load(Ordering::SeqCst), 0);

    // Five calls at the same time need only one editor.
    let calls: Vec<_> = (0..5)
        .map(|_| {
            let remote = remote.clone();
            thread::spawn(move || remote.call(read(), &Step::quiet()))
        })
        .collect();
    for call in calls {
        call.join().map_err(|_| "a call failed")??;
    }
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    let asked = lock(&running)
        .as_ref()
        .map(|editor| lock(&editor.asked).clone());
    let opens = asked
        .iter()
        .flatten()
        .filter(|r| **r == Request::Open)
        .count();
    assert_eq!(opens, 1);
    Ok(())
}

#[test]
fn another_project_of_the_user_stays_open() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    // The editor says nothing about the other project.
    let mind: Mind = Arc::new(|_, _| React::Say(Reply::Status(Status::default())));
    let editor = Editor::open(world.root.path(), mind)?;
    let started = Arc::new(AtomicBool::new(false));
    let flag = started.clone();
    let remote = world.remote(move || {
        flag.store(true, Ordering::SeqCst);
        Ok(())
    });
    let refusal = remote.call(read(), &Step::quiet()).err();
    assert!(matches!(&refusal, Some(Refusal::Busy(text)) if text.contains("another project")));
    assert!(remote.open(&Step::quiet()).is_err());
    assert_eq!(
        remote.call(wish(0), &Step::quiet()),
        Err(Refusal::NoPreview)
    );
    let overview = remote.status(&Step::quiet());
    assert_eq!(overview.editor, crate::tools::answer::Editor::Other);
    assert_eq!((overview.project, overview.unsaved), (None, None));
    assert!(
        !started.load(Ordering::SeqCst),
        "a second editor was started"
    );
    assert!(lock(&editor.asked).iter().all(|r| *r == Request::Status));
    Ok(())
}

#[test]
fn a_busy_editor_is_awaited_and_never_doubled() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let busy = Arc::new(AtomicBool::new(true));
    // An editor that loads a large project has its window, but no time for questions.
    let mind: Mind = {
        let (busy, ready) = (busy.clone(), ready(world.project));
        Arc::new(move |hello, request| {
            if busy.load(Ordering::SeqCst) {
                React::Sleep
            } else {
                ready(hello, request)
            }
        })
    };
    let _editor = Editor::open(world.root.path(), mind)?;
    let started = Arc::new(AtomicBool::new(false));
    let flag = started.clone();
    let remote = world.remote(move || {
        flag.store(true, Ordering::SeqCst);
        Ok(())
    });
    let overview = remote.status(&Step::quiet());
    assert_eq!(overview.editor, crate::tools::answer::Editor::Busy);
    assert!(overview.next.contains("does not answer"));
    // Nobody claims that the preview is gone or that the project is closed.
    for call in [wish(0), Call::UndoChange(Nothing {}), read()] {
        let answer = remote.call(call, &Step::quiet());
        assert!(
            matches!(&answer, Err(Refusal::Failed(text)) if text.contains("does not answer")),
            "{answer:?}"
        );
    }
    let waiting = {
        let remote = remote.clone();
        thread::spawn(move || remote.call(read(), &Step::quiet()))
    };
    thread::sleep(Duration::from_millis(600));
    busy.store(false, Ordering::SeqCst);
    waiting.join().map_err(|_| "a call failed")??;
    assert!(
        !started.load(Ordering::SeqCst),
        "a second editor was started"
    );
    Ok(())
}

#[test]
fn a_start_that_does_not_work_is_explained() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let text = |remote: &Remote| match remote.call(read(), &Step::quiet()) {
        Err(Refusal::Failed(text)) => text,
        other => format!("{other:?}"),
    };
    assert!(text(&world.remote(never)).contains("could not be started"));
    // The program starts, but no editor lets agents in.
    let start = Instant::now();
    let answer = text(&world.remote(|| Ok(())));
    assert!(
        answer.contains("in time") && answer.contains(PLACE),
        "{answer}"
    );
    assert!(start.elapsed() < Duration::from_secs(8));
    // The editor refuses to open the project.
    let mind: Mind = Arc::new(|_, request| {
        React::Say(match request {
            Request::Open => Reply::Refused(Refusal::Failed("The project is damaged.".into())),
            _ => Reply::Status(Status {
                center: true,
                ..Status::default()
            }),
        })
    });
    let _editor = Editor::open(world.root.path(), mind)?;
    assert_eq!(text(&world.remote(never)), "The project is damaged.");
    Ok(())
}

#[test]
fn an_editor_that_hangs_or_leaves_does_not_hold_the_agent() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let project = world.project;
    let tool = |react: fn() -> React| -> Mind {
        Arc::new(move |_, request| match request {
            Request::Tool(_) => react(),
            _ => React::Say(Reply::Status(showing(project))),
        })
    };
    let ask = |mind: Mind| -> Result<(String, Duration), Box<dyn std::error::Error>> {
        let _editor = Editor::open(world.root.path(), mind)?;
        let start = Instant::now();
        let answer = world.remote(never).call(read(), &Step::quiet());
        let Err(Refusal::Failed(text)) = answer else {
            return Err(format!("{answer:?}").into());
        };
        Ok((text, start.elapsed()))
    };
    let (text, time) = ask(tool(|| React::Sleep))?;
    assert!(text.contains("does not answer"), "{text}");
    assert!((800..2500).contains(&time.as_millis()), "{time:?}");
    let (text, time) = ask(tool(|| React::Leave))?;
    assert!(text.contains("ended the connection"), "{text}");
    assert!(time < Duration::from_millis(800), "{time:?}");
    let (text, _) = ask(tool(|| React::Say(Reply::Status(Status::default()))))?;
    assert!(text.contains("different versions"), "{text}");

    // Many calls to an editor that hangs do not collect threads without end.
    let _editor = Editor::open(world.root.path(), Arc::new(|_, _| React::Sleep))?;
    let remote = world.remote(never);
    let calls: Vec<_> = (0..40)
        .map(|_| {
            let remote = remote.clone();
            thread::spawn(move || remote.call(Call::ReadPlay(Nothing {}), &Step::quiet()))
        })
        .collect();
    let mut most = 0;
    while !calls.iter().all(|call| call.is_finished()) {
        most = most.max(remote.stuck.0.load(Ordering::SeqCst));
        thread::sleep(Duration::from_millis(5));
    }
    assert!((1..=STUCK).contains(&most), "{most}");
    for call in calls {
        assert!(call.join().map_err(|_| "a call failed")?.is_err());
    }
    assert_eq!(remote.calls.0.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn the_decision_of_the_user_is_awaited() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let project = world.project;
    let questions = Arc::new(AtomicUsize::new(0));
    let count = questions.clone();
    let mind: Mind = Arc::new(move |_, request| {
        React::Say(match request {
            Request::Tool(Call::ApplyPreview(wish)) => {
                let asked = count.fetch_add(1, Ordering::SeqCst);
                Reply::Done(Answer::Decision(Decision {
                    preview: wish.preview,
                    state: if asked < 4 {
                        State::Waiting
                    } else {
                        State::Applied
                    },
                    revision: asked as u64,
                }))
            }
            _ => Reply::Status(showing(project)),
        })
    });
    let _editor = Editor::open(world.root.path(), mind)?;
    let remote = world.remote(never);
    let state = |answer: Result<Answer, Refusal>| match answer {
        Ok(Answer::Decision(decision)) => Some(decision.state),
        _ => None,
    };
    // Without a wait the agent gets the present state.
    let now = remote.call(wish(0), &Step::quiet());
    assert_eq!(state(now), Some(State::Waiting));
    assert_eq!(questions.load(Ordering::SeqCst), 1);
    let start = Instant::now();
    assert_eq!(
        state(remote.call(wish(10), &Step::quiet())),
        Some(State::Applied)
    );
    assert_eq!(questions.load(Ordering::SeqCst), 5);
    assert!(start.elapsed() < Duration::from_secs(5));
    // The time of the agent ends the wait as well.
    questions.store(0, Ordering::SeqCst);
    let remote = {
        let patience = Patience {
            pause: Duration::from_millis(400),
            ..Patience::default()
        };
        let root = world.root.path().to_owned();
        Remote::new(Agent::Codex, project, root).with(patience, never)
    };
    let start = Instant::now();
    assert_eq!(
        state(remote.call(wish(1), &Step::quiet())),
        Some(State::Waiting)
    );
    assert!((900..3000).contains(&start.elapsed().as_millis()));
    Ok(())
}

#[test]
fn the_editor_sees_the_agent_until_it_leaves() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let editor = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(never);
    let mut lines = BTreeMap::new();
    remote.pulse(&mut lines);
    assert_eq!(lines.len(), 1);
    assert_eq!(*lock(&editor.asked), [Request::Attend("Codex".to_owned())]);
    remote.meet("Codex CLI 26");
    remote.pulse(&mut lines);
    // The same connection is used again.
    let second = Request::Attend("Codex CLI 26".to_owned());
    assert_eq!(lock(&editor.asked).last(), Some(&second));

    // The user takes the connection back. The next pulse ends it, and it stays quiet.
    Access::change(world.root.path(), |access| {
        access.refuse(Agent::Codex, world.project);
    })?;
    remote.pulse(&mut lines);
    remote.pulse(&mut lines);
    assert!(lines.is_empty());
    assert_eq!(lock(&editor.asked).len(), 2);

    // An editor that ends is forgotten, and a new one is found.
    Access::change(world.root.path(), |access| {
        access.allow(Agent::Codex, world.project, Permissions::default());
    })?;
    remote.pulse(&mut lines);
    assert_eq!(lines.len(), 1);
    drop(editor);
    let next = Editor::open(world.root.path(), ready(world.project))?;
    remote.pulse(&mut lines);
    assert_eq!(lines.len(), 1);
    assert_eq!(lock(&next.asked).len(), 1);

    // One that hangs does not stay in the list.
    let _hangs = Editor::open(world.root.path(), Arc::new(|_, _| React::Sleep))?;
    remote.pulse(&mut lines);
    assert_eq!(lines.len(), 1);
    Ok(())
}

#[test]
fn the_background_thread_ends_with_the_server() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let editor = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(never);
    let weak = Arc::downgrade(&remote);
    remote.attend()?;
    let end = Instant::now() + Duration::from_secs(5);
    while lock(&editor.asked).is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!lock(&editor.asked).is_empty());
    drop(remote);
    thread::sleep(Duration::from_millis(600));
    assert!(weak.upgrade().is_none());
    Ok(())
}

#[test]
fn an_agent_talks_to_the_editor_over_the_whole_way() -> Test {
    let world = World::new(Some(Permissions::reviewed()))?;
    let _editor = Editor::open(world.root.path(), ready(world.project))?;
    let remote = world.remote(never);
    let call = |id, name: &str| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name}});
    let input = [
        json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params":
            {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Test"}}}),
        call(1, "editor_status"),
        call(2, "read_scene"),
    ]
    .map(|message| message.to_string())
    .join("\n");
    let out = Shared::default();
    crate::protocol::serve(io::Cursor::new(input), out.clone(), remote)?;
    let text = String::from_utf8(lock(&out.0).clone())?;
    let mut answers = text
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    answers.sort_by_key(|answer| answer["id"].as_i64());
    assert_eq!(answers.len(), 3, "{text}");
    let status = &answers[1]["result"]["structuredContent"];
    assert_eq!(
        (&status["editor"], &status["project"]),
        (&json!("ready"), &json!("Village"))
    );
    assert_eq!(
        answers[2]["result"]["structuredContent"]["objects"],
        json!([])
    );
    Ok(())
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl io::Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

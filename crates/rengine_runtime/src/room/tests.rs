//! Two editors and one room on this computer, without windows. Everything between them takes
//! the real way: encrypted, over TCP, and through the files of both profiles.

use std::{
    fs, io,
    net::{Shutdown, TcpListener, TcpStream},
    sync::{Mutex, atomic::AtomicU16},
    thread,
};

use egui::{Pos2, Rect, vec2};
use glam::Vec3;
use rengine_collab::{change::digest, depot::hex};
use rengine_core::{Kind, Resource, Shape};
use rengine_game::project::Document;
use rengine_ui::{
    Panels, Request as Ask,
    hub::{self, Template},
    room::{Reach, View},
};
use tempfile::TempDir;

use super::*;
use crate::{export::tests::occupy, library::Target as Spot};

mod programs;

type Check<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Something that takes longer is broken. The computer can be busy with other work.
const PATIENCE: Duration = Duration::from_secs(60);
const RED: [f32; 3] = [0.9, 0.1, 0.1];
const BLUE: [f32; 3] = [0.1, 0.2, 0.9];
const GREEN: [f32; 3] = [0.1, 0.8, 0.2];

/// A free port outside of the range from which the system takes ports for connections. So it
/// is still free when a room opens for the second time.
fn free_port() -> Check<u16> {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    // Another run of these tests at the same time starts somewhere else.
    let start = u16::try_from(std::process::id() % 1800)?;
    for _ in 0..500 {
        let step = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 20_000 + (start + step) % 1800 * 16;
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return Ok(port);
        }
    }
    Err("no free port".into())
}

/// One person: an editor without a window, and its profile folder.
struct Desk {
    e: EditorSession,
    /// Object that the person drags right now.
    drag: Option<(EntityUid, Transform)>,
    dir: TempDir,
}

fn session(dir: &Path) -> Check<EditorSession> {
    let mut e = EditorSession::starter()?;
    e.studio.character_dir = Some(dir.join("characters"));
    e.studio.start()?;
    e.start_projects();
    Ok(e)
}

impl Desk {
    fn new() -> Check<Self> {
        let dir = tempfile::tempdir()?;
        let e = session(dir.path())?;
        let drag = None;
        let mut desk = Self { e, drag, dir };
        desk.project(hub::Command::Continue)?;
        // A new profile is Turkish, and new objects get their names in that language.
        desk.e.request(Ask::Language(false));
        Ok(desk)
    }

    fn project(&mut self, command: hub::Command) -> Check {
        self.e.project_command(command, &mut Panels::default());
        match &self.e.files.view.notice {
            Some(notice) => Err(notice.clone().into()),
            None => Ok(()),
        }
    }

    fn create(&mut self, name: &str) -> Check {
        let parent = self.dir.path().join("Projects");
        self.project(hub::Command::Create(
            name.into(),
            parent,
            Template::Empty,
            0,
        ))
    }

    /// The parts of an editor frame that matter here, in their order.
    fn frame(&mut self) {
        self.e.poll_room(0.016);
        self.e.poll_import();
        self.e.sync_files();
        self.e.poll_studio();
        self.e.sync_room(self.drag);
    }

    /// Frames of this editor alone until the room answered everything.
    fn settle(&mut self) -> Check {
        let end = Instant::now() + PATIENCE;
        self.frame();
        while self.room().waiting > 0 {
            if Instant::now() > end {
                return Err(format!("no answer: {}", self.state()).into());
            }
            thread::sleep(Duration::from_millis(2));
            self.frame();
        }
        Ok(())
    }

    /// Close the editor, answer its question with yes, and start it again.
    fn restart(&mut self) -> Check {
        if !self.e.request_exit() {
            self.project(hub::Command::Leave(true))?;
            assert!(self.e.files.exit);
        }
        // The old editor has to be gone before the next one reads its files.
        self.e = EditorSession::starter()?;
        self.e = session(self.dir.path())?;
        Ok(())
    }

    fn act(&mut self, action: Action) -> Check {
        self.e.action(action)?;
        Ok(())
    }

    fn add(&mut self, shape: Shape) -> Check<EntityUid> {
        self.act(Action::Spawn(shape))?;
        self.e.selected.ok_or_else(|| self.state().into())
    }

    fn room(&self) -> &View {
        &self.e.files.view.room
    }

    fn command(&mut self, command: Command) {
        self.e.room_command(command);
    }

    fn has(&self, id: EntityUid) -> bool {
        self.e.project.entities().contains_key(&id)
    }

    fn color(&self, id: EntityUid) -> Option<[f32; 3]> {
        self.e.project.entities().get(&id).map(|d| d.color)
    }

    fn place(&self, id: EntityUid) -> Check<Transform> {
        let object = self.e.project.entities().get(&id);
        Ok(object.ok_or("no object")?.transform)
    }

    fn message(&self) -> &str {
        self.e.message.as_ref().map_or("", |m| &*m.text)
    }

    fn notice(&self) -> &str {
        let notice = self.e.room.notice.as_ref();
        notice.map_or("", |m| &*m.text)
    }

    fn me(&self) -> Check<Uuid> {
        let me = self.room().people.iter().find(|person| person.me);
        Ok(me.ok_or("nobody")?.id)
    }

    /// Private folder of the first room in the list.
    fn place_of_room(&self) -> Check<Place> {
        let row = self.e.room.shelf.index.rooms.first().ok_or("no room")?;
        Ok(self.e.room.shelf.place(row.id))
    }

    fn state(&self) -> String {
        let room = self.room();
        format!(
            "{:?}, {} online, {} waiting, message {:?}, notice {:?}, trouble {:?}",
            room.status,
            room.online().count(),
            room.waiting,
            self.message(),
            self.notice(),
            room.trouble
        )
    }
}

/// Samet, who owns the room, and Ada.
struct Pair {
    a: Desk,
    b: Desk,
}

impl Pair {
    /// Samet has a saved project with two cubes. Ada has only started the editor.
    fn apart() -> Check<(Self, [EntityUid; 2])> {
        let (mut a, b) = (Desk::new()?, Desk::new()?);
        a.create("Camp")?;
        let cubes = [a.add(Shape::Cube)?, a.add(Shape::Cube)?];
        a.project(hub::Command::Save)?;
        Ok((Self { a, b }, cubes))
    }

    /// Both are in the room.
    fn new(role: Role) -> Check<(Self, [EntityUid; 2])> {
        let (mut pair, cubes) = Self::apart()?;
        pair.open()?;
        let link = pair.invite(role)?;
        pair.join(&link)?;
        Ok((pair, cubes))
    }

    /// Frames of both editors until something is true.
    fn until(&mut self, missing: &str, done: impl Fn(&Desk, &Desk) -> bool) -> Check {
        let end = Instant::now() + PATIENCE;
        while !done(&self.a, &self.b) {
            if Instant::now() > end {
                let (a, b) = (self.a.state(), self.b.state());
                return Err(format!("{missing}\n  Samet: {a}\n  Ada: {b}").into());
            }
            self.a.frame();
            self.b.frame();
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Everything arrived, and both show the same project.
    fn agree(&mut self) -> Check {
        self.until("the projects differ", |a, b| {
            a.room().waiting + b.room().waiting == 0 && digest(&a.e.project) == digest(&b.e.project)
        })
    }

    fn open(&mut self) -> Check {
        let port = free_port()?;
        let reach = Reach {
            port,
            ..Reach::default()
        };
        self.a.command(Command::Open("Samet".into(), reach));
        self.until("the room does not open", |a, _| {
            a.room().status == Status::Live
        })
    }

    fn invite(&mut self, role: Role) -> Check<String> {
        let known: Vec<_> = self.a.room().links.iter().map(|link| link.id).collect();
        let fresh = |a: &Desk| {
            let mut links = a.room().links.iter();
            links
                .find(|link| !known.contains(&link.id))
                .map(|link| link.text.clone())
        };
        let (hours, uses) = (1, 1);
        self.a.command(Command::Invite { role, hours, uses });
        self.until("no invitation arrives", |a, _| fresh(a).is_some())?;
        Ok(fresh(&self.a).ok_or("no link")?)
    }

    fn enter(&mut self, link: &str) {
        let (link, name) = (link.into(), "Ada".into());
        self.b.command(Command::Join { link, name });
    }

    fn join(&mut self, link: &str) -> Check {
        self.enter(link);
        self.together()
    }

    fn together(&mut self) -> Check {
        self.until("the two do not meet", |a, b| {
            let live = |desk: &Desk| {
                desk.room().status == Status::Live && desk.room().online().count() == 2
            };
            live(a) && live(b)
        })
    }
}

/// Someone without a second computer opens another window. Both use the same profile folder.
#[test]
fn the_owner_can_try_the_room_in_a_second_window() -> Check {
    let (mut pair, _) = Pair::apart()?;
    // The window is open already when the room begins, so its list does not contain it.
    pair.b.e = session(pair.a.dir.path())?;
    pair.open()?;
    let (room, place) = (
        pair.a.e.room.shelf.index.rooms[0].id,
        pair.a.place_of_room()?,
    );
    let intact = || {
        let files = ["room/room.json", "room/people.json", "room/journal.jsonl"];
        let whole = files.iter().all(|name| place.folder.join(name).is_file());
        whole
            && place
                .ticket()
                .is_some_and(|ticket| ticket.role == Role::Owner)
    };
    pair.until("the way back is not stored", |_, _| intact())?;
    let link = pair.invite(Role::Editor)?;

    // Giving up takes nothing away from the window with the room.
    pair.enter(&link);
    pair.b.command(Command::Leave);
    pair.until("the second window still waits", |_, b| !b.e.room.active())?;
    assert!(intact());

    pair.join(&link)?;
    let (cone, ball) = (pair.a.add(Shape::Cone)?, pair.b.add(Shape::Sphere)?);
    pair.agree()?;
    assert!(pair.a.has(ball) && pair.b.has(cone));
    let view = pair.b.room();
    assert!(!view.hosting && view.role == Some(Role::Editor));
    // The second window shows the room of the first one, but it cannot delete it.
    assert!(
        view.rooms
            .iter()
            .any(|known| known.id == room && known.hosting)
    );
    pair.b.command(Command::Forget(room));
    assert_eq!(
        pair.b.notice(),
        "This room is already open in another window."
    );
    assert!(intact());

    // The visit has an entry of its own, to return to and to forget.
    let visit = pair.b.e.room.shelf.index.rooms[0].id;
    assert_ne!(visit, room);
    pair.b.command(Command::Leave);
    pair.until("the visit goes on", |_, b| !b.e.room.active())?;
    pair.b.command(Command::Return(visit));
    pair.together()?;
    pair.agree()?;
    pair.b.command(Command::Forget(visit));
    pair.until("the entry stays", |_, b| !b.e.room.active())?;
    assert!(!pair.b.e.room.shelf.place(visit).folder.exists() && intact());

    // After all of this the room still belongs to its owner.
    pair.a.restart()?;
    pair.a.command(Command::Return(room));
    pair.until("the room does not open again", |a, _| {
        a.room().status == Status::Live
    })?;
    assert!(pair.a.room().hosting && pair.a.room().role == Some(Role::Owner));
    assert!(pair.a.has(ball) && pair.a.room().rooms.len() == 1);
    Ok(())
}

/// Way of a connection that a test can interrupt.
struct Cable {
    port: u16,
    line: Arc<Wires>,
}

#[derive(Default)]
struct Wires {
    cut: AtomicBool,
    over: AtomicBool,
    streams: Mutex<Vec<TcpStream>>,
}

impl Wires {
    fn connect(&self, near: TcpStream, port: u16) -> io::Result<()> {
        let far = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        if let Ok(mut streams) = self.streams.lock() {
            streams.extend([near.try_clone()?, far.try_clone()?]);
        }
        let ways = [(near.try_clone()?, far.try_clone()?), (far, near)];
        for (mut from, mut to) in ways {
            thread::spawn(move || {
                let _ = io::copy(&mut from, &mut to);
                let _ = to.shutdown(Shutdown::Both);
            });
        }
        Ok(())
    }
}

impl Cable {
    fn new(room: u16) -> Check<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let line = Arc::<Wires>::default();
        let wires = line.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if wires.over.load(Ordering::Acquire) {
                    return;
                }
                if let Ok(stream) = stream
                    && !wires.cut.load(Ordering::Acquire)
                {
                    let _ = wires.connect(stream, room);
                }
            }
        });
        Ok(Self { port, line })
    }

    fn cut(&self) {
        self.line.cut.store(true, Ordering::Release);
        if let Ok(mut streams) = self.line.streams.lock() {
            for stream in streams.drain(..) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    fn mend(&self) {
        self.line.cut.store(false, Ordering::Release);
    }
}

impl Drop for Cable {
    fn drop(&mut self) {
        self.line.over.store(true, Ordering::Release);
        self.cut();
        // The listener looks up when the next one comes.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

#[test]
fn a_guest_works_on_a_copy_and_keeps_the_own_project() -> Check {
    let (mut pair, _) = Pair::apart()?;
    pair.b.create("Own")?;
    let own = pair.b.add(Shape::Cone)?;
    let folder = pair.b.e.files.folder.clone();
    pair.open()?;
    let room = pair.a.room();
    assert!(room.hosting && room.role == Some(Role::Owner) && room.name == "Camp");
    let link = pair.invite(Role::Editor)?;

    // The own project has unsaved work, so the editor asks first.
    pair.enter(&link);
    assert!(pair.b.e.files.view.screen == Screen::Confirm);
    pair.b.project(hub::Command::Cancel)?;
    pair.b.frame();
    assert!(pair.b.e.room.opening.is_none() && pair.b.e.room.visit.is_none());
    assert!(pair.b.has(own));
    pair.enter(&link);
    pair.b.project(hub::Command::Leave(true))?;
    pair.together()?;
    pair.agree()?;
    assert_ne!(pair.b.e.files.folder, folder);
    assert!(!pair.b.has(own));
    let saved = Document::parse(&fs::read(folder.join(SCENE))?)?;
    assert!(saved.scene.entities().contains_key(&own));

    let cone = pair.a.add(Shape::Cone)?;
    let ball = pair.b.add(Shape::Sphere)?;
    pair.agree()?;
    assert!(pair.a.has(ball) && pair.b.has(cone));
    let names = |desk: &Desk| -> Vec<String> {
        let people = desk.room().people.iter();
        people.map(|person| person.name.clone()).collect()
    };
    assert_eq!(names(&pair.a), ["Samet", "Ada"]);
    assert_eq!(names(&pair.b), ["Ada", "Samet"]);
    let ada = pair.b.me()?;
    let mut recent = pair.a.room().recent.iter();
    let entry = recent.find(|entry| entry.who == ada).ok_or("no entry")?;
    assert_eq!(
        (entry.what, entry.name.as_str()),
        (What::Added, "Sphere 01")
    );
    Ok(())
}

#[test]
fn a_drag_is_visible_at_once_and_nobody_else_can_take_the_object() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let ada = pair.b.me()?;
    let start = pair.b.place(cube)?;
    let mut goal = start;
    goal.translation[0] += 3.;
    pair.b.drag = Some((cube, goal));
    pair.until("the drag is not visible", |a, _| {
        let poses = a.e.room.poses(&a.e.project);
        let pose = poses.get(&cube);
        pose.is_some_and(|pose| (pose.translation[0] - goal.translation[0]).abs() < 0.01)
    })?;
    assert_eq!(pair.a.place(cube)?, start);
    assert!(pair.a.e.camera.taken.contains(&cube));
    let person = pair.a.room().person(ada).ok_or("no person")?;
    assert_eq!(person.activity, Activity::Moving);

    pair.a.act(Action::Color(cube, RED))?;
    pair.a.frame();
    assert_eq!(pair.a.message(), "Ada is moving Cube 01 right now.");
    assert_ne!(pair.a.color(cube), Some(RED));
    pair.a.act(Action::Color(other, RED))?;
    pair.until("another object is blocked too", |_, b| {
        b.color(other) == Some(RED)
    })?;

    pair.b.drag = None;
    pair.b.act(Action::Transform(cube, goal))?;
    pair.until("the object stays taken", |a, _| {
        a.e.camera.taken.is_empty() && a.place(cube).is_ok_and(|place| place == goal)
    })?;
    pair.a.act(Action::Color(cube, RED))?;
    pair.agree()?;
    assert_eq!(pair.b.color(cube), Some(RED));
    assert_eq!(pair.b.place(cube)?, goal);
    Ok(())
}

#[test]
fn the_later_of_two_edits_waits_for_a_decision() -> Check {
    let (mut pair, [cube, _]) = Pair::new(Role::Editor)?;
    let samet = pair.a.me()?;
    for (mine, color) in [(true, BLUE), (false, GREEN)] {
        pair.a.act(Action::Color(cube, RED))?;
        // The room has this edit before Ada hears of it.
        pair.a.settle()?;
        pair.b.act(Action::Color(cube, color))?;
        pair.until("Ada is not asked", |_, b| b.room().card.is_some())?;
        let card = pair.b.room().card.clone().ok_or("no card")?;
        assert_eq!(card.item, "Cube 01");
        assert_eq!(card.why, Why::Fields(vec!["color".into()]));
        assert_eq!((card.by, card.more, card.behind), (Some(samet), 0, 0));
        assert!(card.replaceable);
        // Until then, the work of Samet stays.
        pair.agree()?;
        assert_eq!(pair.b.color(cube), Some(RED));

        pair.b.command(Command::Settle(mine));
        pair.until("the card stays", |_, b| b.room().card.is_none())?;
        pair.agree()?;
        let expected = if mine { color } else { RED };
        assert_eq!(pair.a.color(cube), Some(expected));
    }
    Ok(())
}

#[test]
fn undo_takes_back_only_the_own_work() -> Check {
    let (mut pair, [cube, _]) = Pair::new(Role::Editor)?;
    let first = pair.b.color(cube);
    pair.b.act(Action::Color(cube, BLUE))?;
    pair.agree()?;
    let mut moved = pair.a.place(cube)?;
    moved.translation[1] += 2.;
    pair.a.act(Action::Transform(cube, moved))?;
    pair.agree()?;

    pair.b.act(Action::Undo)?;
    assert_eq!(pair.b.message(), "Edit undone.");
    pair.agree()?;
    assert_eq!((pair.a.color(cube), pair.a.place(cube)?), (first, moved));
    pair.b.act(Action::Redo)?;
    assert_eq!(pair.b.message(), "Edit restored.");
    pair.agree()?;
    assert_eq!(
        (pair.a.color(cube), pair.a.place(cube)?),
        (Some(BLUE), moved)
    );

    // Samet decides about the color afterwards, so it is not Ada's anymore.
    pair.a.act(Action::Color(cube, RED))?;
    pair.agree()?;
    pair.b.act(Action::Undo)?;
    let kept = "Samet changed Cube 01 after you, so nothing was undone.";
    assert_eq!(pair.b.message(), kept);
    pair.agree()?;
    assert_eq!(pair.a.color(cube), Some(RED));
    // The own history of Samet knows nothing about all of this.
    pair.a.act(Action::Undo)?;
    pair.agree()?;
    assert_eq!(pair.b.color(cube), Some(BLUE));
    pair.a.act(Action::Undo)?;
    pair.agree()?;
    assert_ne!(pair.b.place(cube)?, moved);
    // Everything before the room belongs to the project now.
    pair.a.act(Action::Undo)?;
    pair.agree()?;
    assert!(pair.a.has(cube));
    Ok(())
}

#[test]
fn a_proposal_about_several_objects_points_at_none_of_them() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let ada = pair.b.me()?;
    let paint = |entity| SceneOp::SetMaterial {
        entity,
        color: GREEN,
    };
    let both = vec![paint(cube), paint(other)];
    pair.b.e.local_preview(both, "Paint".into())?;
    let seen = |a: &Desk| {
        let person = a.room().person(ada);
        person.map(|p| (p.proposal, p.activity, p.subject.clone()))
    };
    let whole = Some((2, Activity::Ai(AiStage::Review), None));
    pair.until("Samet sees no proposal", |a, _| seen(a) == whole)
}

/// Both work on the same object. Its upper handle belongs to the hand of the person here.
#[test]
fn the_name_of_someone_else_leaves_the_own_handle_free() -> Check {
    let (mut pair, [cube, _]) = Pair::new(Role::Editor)?;
    let ada = pair.b.me()?;
    pair.b.act(Action::Select(Some(cube)))?;
    pair.until("Samet does not see what Ada selected", |a, _| {
        let visit = a.e.room.entered();
        let seen = visit.and_then(|visit| visit.seat.seen().get(&ada));
        seen.is_some_and(|seen| seen.presence.selection.contains(&cube))
    })?;
    let area = Rect::from_min_size(Pos2::ZERO, vec2(900., 600.));
    let name = |a: &mut Desk| {
        let output = egui::Context::default().run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            a.e.draw_room(&painter, area, None);
        });
        output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("Ada") => {
                Some(t.visual_bounding_rect())
            }
            _ => None,
        })
    };
    let camera = pair.a.e.camera.view_projection(area.aspect_ratio());
    let at = camera.project_point3(Vec3::from(pair.a.place(cube)?.translation));
    let center = area.center() + vec2(at.x, -at.y) * area.size() * 0.5;
    let handle = Rect::from_min_max(center - vec2(6., 64.), center + vec2(6., 0.));
    pair.a.act(Action::Select(None))?;
    let usual = name(&mut pair.a).ok_or("no name")?;
    assert!(usual.intersects(handle), "the test needs a name in the way");
    pair.a.act(Action::Select(Some(cube)))?;
    let moved = name(&mut pair.a).ok_or("no name")?;
    assert!(!moved.intersects(handle), "{moved:?} covers {handle:?}");
    Ok(())
}

#[test]
fn a_proposal_is_visible_before_its_approval_and_follows_the_work_of_others() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let ada = pair.b.me()?;
    let paint = |entity, color| vec![SceneOp::SetMaterial { entity, color }];
    pair.b.e.local_preview(paint(cube, GREEN), "Paint".into())?;
    let seen = |a: &Desk| {
        let person = a.room().person(ada);
        person.map(|p| (p.proposal, p.activity, p.subject.clone()))
    };
    let review = Activity::Ai(AiStage::Review);
    let whole = Some((1, review, Some("Cube 01".to_owned())));
    pair.until("Samet sees no proposal", |a, _| seen(a) == whole)?;
    assert_ne!(pair.a.color(cube), Some(GREEN));
    pair.a.command(Command::Peek(Some(ada)));
    pair.a.frame();
    assert_eq!(pair.a.room().peek, Some(ada));
    let ghosts = pair.a.e.ghosts();
    assert!(ghosts.len() == 1 && ghosts[0].color == GREEN);

    // Samet goes on. The proposal stays on top of the present scene.
    pair.a.act(Action::Color(other, RED))?;
    pair.until("Ada does not see the new work", |_, b| {
        b.color(other) == Some(RED)
    })?;
    let proposal = pair.b.e.studio.preview().ok_or("no proposal")?;
    let color = |id| proposal.entities().get(&id).map(|d| d.color);
    assert_eq!((color(cube), color(other)), (Some(GREEN), Some(RED)));

    pair.b.e.request(Ask::Accept);
    assert!(
        !pair.b.e.studio.view.error,
        "{}",
        pair.b.e.studio.view.message
    );
    pair.agree()?;
    assert_eq!(pair.a.color(cube), Some(GREEN));
    pair.until("the proposal stays", |a, _| {
        a.room().peek.is_none() && seen(a).is_some_and(|(changes, ..)| changes == 0)
    })?;
    // One step of the own history takes it back.
    pair.b.act(Action::Undo)?;
    pair.agree()?;
    assert_ne!(pair.a.color(cube), Some(GREEN));

    // A proposal that nobody else should see leaves no trace of its content.
    pair.b.command(Command::SharePreviews(false));
    pair.b.e.local_preview(paint(cube, BLUE), "Paint".into())?;
    let hidden = Some((0, review, None));
    pair.until("Samet sees no sign of it", |a, _| seen(a) == hidden)?;
    // It cannot outlive its object.
    pair.a.act(Action::Delete(cube))?;
    pair.until("the proposal survives", |_, b| {
        b.e.studio.preview().is_none()
    })?;
    let text = &pair.b.e.studio.view.message;
    assert!(text.contains("no longer fits"), "{text}");
    pair.agree()
}

#[test]
fn work_continues_without_a_connection_and_comes_together_again() -> Check {
    let (mut pair, [cube, other]) = Pair::apart()?;
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    let mut invite = Invite::parse(&link)?;
    let cable = Cable::new(invite.address.port)?;
    invite.address.port = cable.port;
    pair.join(&invite.text())?;

    cable.cut();
    pair.until("nobody notices", |a, b| {
        b.room().status == Status::Away && a.room().online().count() == 1
    })?;
    let cone = pair.a.add(Shape::Cone)?;
    pair.a.act(Action::Color(cube, RED))?;
    let ball = pair.b.add(Shape::Sphere)?;
    pair.b.frame();
    pair.b.act(Action::Color(cube, BLUE))?;
    pair.b.frame();
    pair.b.act(Action::Color(other, GREEN))?;
    pair.until("nothing waits", |_, b| b.room().waiting == 3)?;
    assert!(pair.b.room().trouble.is_some());
    assert_eq!(pair.b.color(cube), Some(BLUE));

    cable.mend();
    pair.b.command(Command::Retry);
    pair.together()?;
    pair.until("Ada is not asked", |_, b| b.room().card.is_some())?;
    pair.agree()?;
    for desk in [&pair.a, &pair.b] {
        assert!(desk.has(cone) && desk.has(ball));
        assert_eq!(desk.color(other), Some(GREEN));
        assert_eq!(desk.color(cube), Some(RED));
    }
    pair.b.command(Command::Settle(true));
    pair.until("the card stays", |_, b| b.room().card.is_none())?;
    pair.agree()?;
    assert_eq!(pair.a.color(cube), Some(BLUE));
    Ok(())
}

#[test]
fn work_from_outside_joins_when_the_guest_returns() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let room = pair.b.room().rooms.first().ok_or("no room")?.id;
    pair.b.act(Action::Color(other, GREEN))?;
    pair.agree()?;
    pair.b.command(Command::Leave);
    // The local copy is complete without a question.
    assert!(!pair.b.e.room.shared() && !pair.b.e.unsaved());
    pair.until("Samet does not notice", |a, b| {
        a.room().online().count() == 1 && b.room().status == Status::Alone
    })?;

    let ball = pair.b.add(Shape::Sphere)?;
    pair.b.act(Action::Color(cube, BLUE))?;
    let cone = pair.a.add(Shape::Cone)?;
    pair.a.act(Action::Color(cube, RED))?;
    pair.a.settle()?;
    // Outside of the room, Ada has a normal history.
    pair.b.act(Action::Undo)?;
    pair.b.act(Action::Redo)?;
    assert_eq!(pair.b.color(cube), Some(BLUE));

    pair.b.command(Command::Return(room));
    pair.together()?;
    pair.until("Ada is not asked", |_, b| b.room().card.is_some())?;
    pair.agree()?;
    for desk in [&pair.a, &pair.b] {
        assert!(desk.has(cone) && desk.has(ball));
        assert_eq!(desk.color(cube), Some(RED));
        assert_eq!(desk.color(other), Some(GREEN));
    }
    let card = pair.b.room().card.clone().ok_or("no card")?;
    assert_eq!((card.item.as_str(), card.more), ("Cube 01", 0));
    pair.b.command(Command::Settle(false));
    pair.agree()?;
    assert_eq!(pair.b.color(cube), Some(RED));
    Ok(())
}

#[test]
fn both_editors_can_close_and_find_their_way_back() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let room = pair.b.room().rooms.first().ok_or("no room")?.id;
    pair.b.act(Action::Color(cube, BLUE))?;
    pair.agree()?;
    // Ada closes the editor. Her copy is stored without a question.
    assert!(pair.b.e.request_exit());
    pair.b.restart()?;
    pair.b.frame();
    let row = pair.b.room().rooms.first().ok_or("no room")?;
    assert!(row.id == room && row.name == "Camp" && !row.hosting && !row.open);
    let copy = pair.b.e.files.view.recent.first().ok_or("no project")?;
    let copy = copy.folder.clone();
    pair.b.project(hub::Command::Open(copy, None))?;
    pair.b.frame();
    assert!(pair.b.room().rooms[0].open);
    assert_eq!(pair.b.color(cube), Some(BLUE));
    let ball = pair.b.add(Shape::Sphere)?;
    pair.b.act(Action::Color(other, GREEN))?;
    pair.b.project(hub::Command::Save)?;
    pair.b.restart()?;

    // Samet goes on, and his editor with the room ends as well.
    pair.a.act(Action::Color(other, RED))?;
    pair.a.settle()?;
    pair.a.restart()?;
    pair.a.frame();
    assert!(pair.a.room().rooms[0].hosting);
    // Ada is early. Her editor waits for the room.
    pair.b.command(Command::Return(room));
    pair.until("Ada does not wait", |_, b| {
        b.room().status == Status::Connecting && b.room().trouble.is_some()
    })?;
    assert!(pair.b.has(ball));
    pair.a.command(Command::Return(room));
    pair.together()?;
    pair.until("Ada is not asked", |_, b| b.room().card.is_some())?;
    pair.agree()?;
    for desk in [&pair.a, &pair.b] {
        assert!(desk.has(ball));
        assert_eq!(desk.color(cube), Some(BLUE));
        assert_eq!(desk.color(other), Some(RED));
    }
    pair.b.command(Command::Settle(true));
    pair.until("the card stays", |_, b| b.room().card.is_none())?;
    pair.agree()?;
    assert_eq!(pair.a.color(other), Some(GREEN));
    Ok(())
}

#[test]
fn guests_return_by_themselves_when_the_owner_opens_the_room_again() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let room = pair.a.room().rooms.first().ok_or("no room")?.id;
    // The editor asks before it takes the room away from someone.
    assert!(!pair.a.e.unsaved() && !pair.a.e.request_exit());
    assert!(pair.a.e.files.view.screen == Screen::Confirm);
    pair.a.project(hub::Command::Cancel)?;
    pair.a.command(Command::Leave);
    pair.until("Ada does not notice", |a, b| {
        a.room().status == Status::Alone && b.room().status == Status::Away
    })?;
    let trouble = pair.b.room().trouble.clone().unwrap_or_default();
    assert!(trouble.contains("closed"), "{trouble}");
    let ball = pair.b.add(Shape::Sphere)?;
    pair.a.act(Action::Color(cube, RED))?;
    pair.a.frame();
    assert_eq!(pair.b.color(cube), pair.b.color(other));

    pair.a.command(Command::Return(room));
    pair.together()?;
    pair.agree()?;
    assert!(pair.a.has(ball));
    assert_eq!(pair.b.color(cube), Some(RED));
    Ok(())
}

#[test]
fn someone_who_may_only_watch_changes_nothing() -> Check {
    let (mut pair, [cube, _]) = Pair::new(Role::Viewer)?;
    let (samet, ada) = (pair.a.me()?, pair.b.me()?);
    let before = digest(&pair.b.e.project);
    assert!(pair.b.room().view_only() && pair.b.e.camera.look_only);
    let blocked = [
        Action::Spawn(Shape::Cube),
        Action::Color(cube, RED),
        Action::Delete(cube),
        Action::Undo,
    ];
    for action in blocked {
        pair.b.act(action)?;
        assert_eq!(pair.b.message(), VIEWER);
    }
    assert_eq!(digest(&pair.b.e.project), before);
    // An edit on another way is gone after one frame.
    let op = SceneOp::SetMaterial {
        entity: cube,
        color: RED,
    };
    pair.b.e.project.edit(std::slice::from_ref(&op))?;
    pair.b.frame();
    assert_eq!(pair.b.message(), VIEWER);
    assert_eq!(digest(&pair.b.e.project), before);
    // The same for an AI proposal, which stays only a proposal.
    pair.b.e.local_preview(vec![op], "Paint".into())?;
    pair.b.frame();
    pair.b.e.request(Ask::Accept);
    assert_eq!(pair.b.e.studio.view.message, VIEWER);
    pair.b.e.request(Ask::Cancel);
    assert_eq!(digest(&pair.b.e.project), before);

    // Watching works.
    pair.a.act(Action::Color(cube, BLUE))?;
    pair.agree()?;
    pair.b.act(Action::Select(Some(cube)))?;
    pair.b.command(Command::Follow(Some(samet)));
    assert_eq!(pair.b.e.selected, Some(cube));

    pair.a.command(Command::Role(ada, Role::Editor));
    pair.until("Ada still only watches", |_, b| !b.room().view_only())?;
    assert_eq!(pair.b.message(), "The owner lets you edit now.");
    let ball = pair.b.add(Shape::Sphere)?;
    pair.agree()?;
    assert!(pair.a.has(ball));
    pair.a.command(Command::Role(ada, Role::Viewer));
    pair.until("Ada still edits", |_, b| b.room().view_only())?;
    let text = "You can only look around in this room now.";
    assert_eq!(pair.b.message(), text);

    // After the goodbye, the copy stays and the key does not.
    let (place, copy) = (pair.b.place_of_room()?, pair.b.e.files.folder.clone());
    pair.a.command(Command::Remove(ada));
    pair.until("Ada is still in the room", |_, b| {
        b.room().status == Status::Alone && !b.e.room.active()
    })?;
    assert_eq!(pair.b.notice(), "The owner removed you from this room.");
    assert!(pair.b.room().rooms.is_empty() && !place.folder.exists());
    assert!(pair.b.has(ball) && copy.join(SCENE).is_file());
    pair.b.act(Action::Color(cube, RED))?;
    assert_eq!(pair.b.color(cube), Some(RED));
    Ok(())
}

#[test]
fn own_changes_of_someone_who_may_only_watch_stay_in_their_own_copy() -> Check {
    let (mut pair, [cube, _]) = Pair::new(Role::Viewer)?;
    let room = pair.b.room().rooms.first().ok_or("no room")?.id;
    let first = pair.b.e.files.folder.clone();
    pair.b.command(Command::Leave);
    pair.b.act(Action::Color(cube, RED))?;
    pair.b.command(Command::Return(room));
    pair.together()?;
    pair.agree()?;
    assert_ne!(pair.b.color(cube), Some(RED));
    assert_ne!(pair.b.e.files.folder, first);
    let kept = "Your own changes stay in the project Camp. The room opened as a new copy.";
    assert_eq!(pair.b.message(), kept);
    let saved = Document::parse(&fs::read(first.join(SCENE))?)?;
    assert_eq!(
        saved.scene.entities().get(&cube).map(|d| d.color),
        Some(RED)
    );
    Ok(())
}

const CRYSTAL: &str = "rengine_runtime/tests/fixtures/Kristal.gltf";
const ROBOT: &str = "rengine_assets/tests/fixtures/trail-bot.glb";

fn fixture(path: &str) -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    crates.join(path)
}

/// Read a file into the project, as the button of the library does.
fn import(desk: &mut Desk, path: PathBuf, target: Spot) -> Check {
    desk.e.begin_import(Some(path), target, None);
    let end = Instant::now() + PATIENCE;
    while desk.e.files.view.importing {
        if Instant::now() > end {
            return Err(format!("the import stalls: {}", desk.state()).into());
        }
        thread::sleep(Duration::from_millis(5));
        desk.frame();
    }
    match &desk.e.message {
        Some(notice) if notice.failed => Err(notice.text.clone().into()),
        _ => Ok(()),
    }
}

/// Everything that the project shows is on this computer.
fn complete(desk: &Desk) -> bool {
    let e = &desk.e;
    let mut files = e.project.resources().values();
    let listed = files.all(|file| e.library.sources.contains_key(&file.source));
    let mut objects = e.project.entities().values();
    listed
        && objects.all(|object| match object.shape {
            Shape::Mesh(id) => {
                let source = rengine_game::source(&e.project, id);
                e.studio.models.contains_key(&source)
            }
            _ => true,
        })
}

#[test]
fn models_and_pictures_reach_everyone_and_stay_in_the_copy() -> Check {
    let (mut pair, _) = Pair::apart()?;
    // One file is older than the room, and others arrive while Ada is there.
    let spot = Spot::Scene([1., 0., 2.], None);
    import(&mut pair.a, fixture(CRYSTAL), spot)?;
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    pair.join(&link)?;
    let picture = pair.b.dir.path().join("Moss.png");
    image::RgbaImage::from_pixel(32, 16, image::Rgba([40, 160, 70, 255])).save(&picture)?;
    import(&mut pair.b, picture, Spot::Files)?;
    // A generated model has no entry in the library.
    let bytes = fs::read(fixture(ROBOT))?;
    let (mesh, entity) = (EntityUid::generate(), EntityUid::generate());
    let model = rengine_assets::Model::character_from_glb(&bytes)?;
    pair.a.e.studio.models.insert(mesh, Arc::new(model));
    pair.a.e.studio.blobs.insert(mesh, Arc::new(bytes));
    let cube = pair.a.e.project.entities().values().next();
    let mut data = cube.ok_or("no object")?.clone();
    data.shape = Shape::Mesh(mesh);
    let robot = [SceneOp::SpawnEntity { entity, data }];
    pair.a.e.project.edit(&robot)?;

    pair.until("a file is missing", |a, b| {
        let both = |desk: &Desk| {
            let files = desk.e.project.resources().len();
            files == 2 && desk.has(entity) && complete(desk)
        };
        both(a) && both(b)
    })?;
    pair.agree()?;
    let playable = |desk: &Desk| {
        let model = desk.e.studio.models.get(&mesh);
        model.is_some_and(|model| model.playable())
    };
    assert!(playable(&pair.b));
    for desk in [&pair.a, &pair.b] {
        assert!(desk.e.files.view.missing.is_empty() && !desk.e.room.expects(mesh));
        assert_eq!(desk.e.files.view.thumbs.len(), 2);
    }

    // Her copy has them too, without the room.
    pair.b.restart()?;
    let copy = pair.b.e.files.view.recent.first().ok_or("no project")?;
    let copy = copy.folder.clone();
    pair.b.project(hub::Command::Open(copy, None))?;
    assert!(complete(&pair.b) && playable(&pair.b));
    assert!(pair.b.e.files.view.missing.is_empty());
    Ok(())
}

#[test]
fn a_file_that_the_room_lost_comes_again_from_someone_who_has_it() -> Check {
    let (mut pair, _) = Pair::apart()?;
    import(&mut pair.a, fixture(CRYSTAL), Spot::Files)?;
    pair.open()?;
    let mut files = pair.a.e.project.resources().values();
    let name = hex(&files.next().ok_or("no file")?.digest);
    let stored = pair.a.place_of_room()?.room().join("files").join(name);
    pair.until("the room does not get the file", |_, _| stored.is_file())?;
    let link = pair.invite(Role::Editor)?;
    fs::remove_file(&stored)?;
    pair.join(&link)?;
    pair.until("nobody sends the file again", |_, b| {
        b.e.project.resources().len() == 1 && complete(b)
    })?;
    assert!(stored.is_file() && pair.b.e.files.view.missing.is_empty());
    Ok(())
}

#[test]
fn a_file_that_cannot_be_used_is_shown_as_missing() -> Check {
    let (mut pair, _) = Pair::new(Role::Editor)?;
    let (id, source) = (EntityUid::generate(), EntityUid::generate());
    let bytes = b"This is not a model.".to_vec();
    let value = Some(Resource {
        source,
        digest: rengine_game::project::digest(&bytes),
        name: "Broken.glb".into(),
        kind: Kind::Model,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    });
    pair.a.e.library.sources.insert(source, bytes);
    pair.a.e.project.edit(&[SceneOp::Resource { id, value }])?;
    pair.until("Ada does not hear about the damage", |_, b| {
        b.e.files.view.missing == [id]
    })?;
    let bad = "A file of the room cannot be used here.";
    assert_eq!(pair.b.message(), bad);
    // It stays visible, and the editor does not try it again and again.
    pair.b.e.message = None;
    let ball = pair.a.add(Shape::Sphere)?;
    pair.until("the work stops", |_, b| b.has(ball))?;
    assert!(pair.b.e.files.view.missing == [id] && pair.b.message().is_empty());
    Ok(())
}

#[test]
fn the_camera_goes_along_until_its_owner_moves_it() -> Check {
    let (mut pair, _) = Pair::new(Role::Editor)?;
    let samet = pair.a.me()?;
    let near = |a: &Desk, b: &Desk| {
        let (goal, view) = (a.e.camera.view, b.e.camera.view);
        goal.eye().distance(view.eye()) < 0.02 && goal.pivot.distance(view.pivot) < 0.02
    };
    pair.a.e.camera.view.yaw += 1.5;
    pair.a.e.camera.view.pivot.x += 4.;
    pair.b.command(Command::Follow(Some(samet)));
    pair.until("Ada does not arrive", |a, b| {
        near(a, b) && b.room().following == Some(samet)
    })?;
    pair.a.e.camera.view.distance += 3.;
    pair.until("Ada stays behind", near)?;
    // Another scene as well.
    let scene = SceneCommand::New("Cave".into());
    pair.a.act(Action::Scene(scene))?;
    pair.until("Ada is in another scene", |_, b| {
        b.e.project.active_scene() == "Cave"
    })?;

    pair.b.e.camera.view.yaw += 0.4;
    pair.until("the camera is not free", |_, b| {
        b.room().following.is_none()
    })?;
    let own = pair.b.e.camera.view;
    pair.a.e.camera.view.pivot.x -= 9.;
    let goal = pair.a.e.camera.view.pivot.x;
    pair.until("Samet does not move", |_, b| {
        let visit = b.e.room.entered();
        let seen = visit.and_then(|visit| visit.seat.seen().get(&samet));
        seen.is_some_and(|seen| (seen.presence.target[0] - goal).abs() < 0.01)
    })?;
    pair.b.frame();
    assert!(pair.b.e.camera.view == own);
    Ok(())
}

/// The whole window of a person, as far as it goes without a graphics card.
struct Window {
    context: egui::Context,
    panels: Panels,
    time: f64,
    /// Scene image.
    view: egui::Rect,
    shapes: Vec<egui::Shape>,
}

impl Window {
    fn new() -> Self {
        Self {
            context: egui::Context::default(),
            panels: Panels::default(),
            time: 0.,
            view: egui::Rect::NOTHING,
            shapes: vec![],
        }
    }

    fn frame(&mut self, desk: &mut Desk, events: Vec<egui::Event>) {
        fn flatten(shape: egui::Shape, out: &mut Vec<egui::Shape>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.into_iter().for_each(|s| flatten(s, out)),
                shape => out.push(shape),
            }
        }
        self.time += 0.04;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440., 920.));
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (output, view) = crate::frame::editor_pass(
            &mut desk.e,
            &mut self.panels,
            Duration::from_millis(40),
            &self.context,
            egui::TextureId::User(1),
            (raw, None),
            &mut vec![],
        );
        self.view = view;
        self.shapes.clear();
        for clipped in output.shapes {
            flatten(clipped.shape, &mut self.shapes);
        }
    }

    /// Frames of this window and of the other editor until something is true.
    fn until(
        &mut self,
        pair: &mut Pair,
        missing: &str,
        done: impl Fn(&Self, &Pair) -> bool,
    ) -> Check {
        let end = Instant::now() + PATIENCE;
        while !done(self, pair) {
            if Instant::now() > end {
                let (a, b) = (pair.a.state(), pair.b.state());
                return Err(format!("{missing}\n  Samet: {a}\n  Ada: {b}").into());
            }
            self.frame(&mut pair.a, vec![]);
            pair.b.frame();
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Place of a point of the scene in the window.
    fn at(&self, desk: &Desk, point: [f32; 3]) -> egui::Pos2 {
        let matrix = desk.e.camera.view_projection(self.view.aspect_ratio());
        let point = matrix.project_point3(point.into());
        let half = self.view.size() * 0.5;
        self.view.center() + egui::vec2(point.x * half.x, -point.y * half.y)
    }

    /// Edges in the color of a person.
    fn edges(&self, color: egui::Color32) -> usize {
        let edges = self.shapes.iter().filter(|shape| match shape {
            egui::Shape::LineSegment { points, stroke } => {
                stroke.color == color && points.iter().all(|p| self.view.contains(*p))
            }
            _ => false,
        });
        edges.count()
    }

    /// A label in the color of a person, somewhere in the scene.
    fn tag(&self, text: &str, color: egui::Color32) -> bool {
        self.shapes.iter().any(|shape| match shape {
            egui::Shape::Text(label) if label.galley.text() == text => {
                let middle = label.pos + label.galley.size() * 0.5;
                self.view.contains(middle)
                    && self.shapes.iter().any(|shape| match shape {
                        egui::Shape::Rect(rect) => rect.fill == color && rect.rect.contains(middle),
                        _ => false,
                    })
            }
            _ => false,
        })
    }

    /// Pointer of a person.
    fn arrow(&self, color: egui::Color32) -> Option<egui::Pos2> {
        self.shapes.iter().find_map(|shape| match shape {
            egui::Shape::Path(path) if path.fill == color => path.points.first().copied(),
            _ => None,
        })
    }
}

#[test]
fn the_window_shows_the_others_and_tells_them_what_happens_here() -> Check {
    let (mut pair, [cube, other]) = Pair::new(Role::Editor)?;
    let (samet, ada) = (pair.a.me()?, pair.b.me()?);
    let color = pair.a.room().person(ada).ok_or("no person")?.color;
    // Both look at the same place from different sides.
    pair.b.e.camera.view = pair.a.e.camera.view;
    pair.b.e.camera.view.yaw += 0.5;
    pair.b.act(Action::Select(Some(cube)))?;
    pair.a.act(Action::Select(None))?;
    let mut window = Window::new();
    window.until(&mut pair, "no selection of Ada", |window, _| {
        window.tag("Ada", color) && window.edges(color) >= 12
    })?;

    // The pointer above the scene reaches her editor, and hers this window.
    let seen = |pair: &Pair| {
        let visit = pair.b.e.room.entered()?;
        Some(visit.seat.seen().get(&samet)?.presence.clone())
    };
    let middle = window.view.center();
    window.frame(&mut pair.a, vec![egui::Event::PointerMoved(middle)]);
    window.until(&mut pair, "Ada sees no pointer", |_, pair| {
        seen(pair).is_some_and(|presence| presence.cursor.is_some())
    })?;
    let rect = window.view;
    pair.b.e.room.pointer = Some((rect, rect.center()));
    window.until(&mut pair, "no pointer of Ada", |window, _| {
        let arrow = window.arrow(color);
        arrow.is_some_and(|at| window.view.contains(at))
    })?;

    // A drag in this window moves the object there before anyone lets go.
    let start = pair.a.place(other)?;
    let from = window.at(&pair.a, start.translation);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let to = from + egui::vec2(60., 25.);
    for events in [
        vec![egui::Event::PointerMoved(from), button(from, true)],
        vec![egui::Event::PointerMoved(from + egui::vec2(17., 0.))],
        vec![egui::Event::PointerMoved(to)],
    ] {
        window.frame(&mut pair.a, events);
    }
    window.until(&mut pair, "Ada sees no drag", |_, pair| {
        let poses = pair.b.e.room.poses(&pair.b.e.project);
        poses.get(&other).is_some_and(|pose| *pose != start)
    })?;
    assert!(pair.b.e.camera.taken.contains(&other));
    assert_eq!(pair.b.place(other)?, start);
    window.frame(&mut pair.a, vec![button(to, false)]);
    window.until(&mut pair, "the drag does not end", |_, pair| {
        let (a, b) = (pair.a.place(other).ok(), pair.b.place(other).ok());
        a == b && a != Some(start) && pair.b.e.camera.taken.is_empty()
    })?;

    // Proposals of an AI wait in the scene, in both languages.
    let paint = SceneOp::SetMaterial {
        entity: other,
        color: GREEN,
    };
    pair.b.e.local_preview(vec![paint], "Paint".into())?;
    window.until(&mut pair, "no proposal of Ada", |window, _| {
        window.tag("Ada · AI proposal", color)
    })?;
    pair.a.e.studio.view.settings.user.turkish = true;
    window.until(&mut pair, "no translated proposal", |window, _| {
        window.tag("Ada · YZ önerisi", color)
    })?;

    // Nobody disturbs the own game.
    pair.a.act(Action::TogglePlay)?;
    window.until(&mut pair, "Ada does not notice the game", |_, pair| {
        seen(pair).is_some_and(|presence| presence.activity == Activity::Playing)
    })?;
    window.frame(&mut pair.a, vec![]);
    assert!(window.edges(color) == 0 && window.arrow(color).is_none());
    assert!(!window.tag("Ada · YZ önerisi", color));
    Ok(())
}

#[test]
fn a_running_game_is_not_interrupted_when_the_room_is_ready() -> Check {
    let (mut pair, _) = Pair::apart()?;
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    pair.b.create("Own")?;
    pair.enter(&link);
    pair.b.act(Action::TogglePlay)?;
    pair.until("Ada does not hear about the room", |_, b| {
        b.room().trouble.as_deref() == Some(BUSY)
    })?;
    assert!(pair.b.e.play.is_some() && pair.b.e.files.view.name() == "Own");
    assert_eq!(pair.b.room().status, Status::Connecting);
    // The invitation is used up, so the own key is safe already.
    pair.until("the way back is not stored", |_, b| !b.e.room.shelf.busy())?;
    assert!(pair.b.place_of_room()?.ticket().is_some());
    assert!(!pair.b.room().rooms[0].open);

    pair.b.act(Action::TogglePlay)?;
    pair.together()?;
    pair.agree()?;
    let rooms = &pair.b.room().rooms;
    assert!(rooms.len() == 1 && rooms[0].open && rooms[0].name == "Camp");
    Ok(())
}

/// The room of someone else replaces the open project, which would end its export.
#[test]
fn a_running_export_is_not_interrupted_when_the_room_is_ready() -> Check {
    let (mut pair, _) = Pair::apart()?;
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    pair.b.create("Own")?;
    let release = occupy(&mut pair.b.e);
    pair.enter(&link);
    assert_eq!(pair.b.notice(), RUNNING);
    let mut panels = Panels::default();
    let ended = |desk: &mut Desk, panels: &mut Panels| {
        let end = Instant::now() + PATIENCE;
        while desk.e.export.exporting() && Instant::now() < end {
            desk.e.poll_export(panels);
            thread::sleep(Duration::from_millis(2));
        }
        !desk.e.export.exporting()
    };
    drop(release);
    assert!(ended(&mut pair.b, &mut panels));
    // It can also begin while the room is on its way.
    pair.enter(&link);
    let release = occupy(&mut pair.b.e);
    pair.until("Ada does not hear about the room", |_, b| {
        b.room().trouble.as_deref() == Some(RUNNING)
    })?;
    assert!(pair.b.e.export.exporting() && pair.b.e.files.view.name() == "Own");
    drop(release);
    assert!(ended(&mut pair.b, &mut panels));
    pair.together()?;
    pair.agree()?;
    assert_eq!(pair.b.e.files.view.name(), "Camp");
    Ok(())
}

/// Until the room has it, work from outside is only in the file on this computer.
#[test]
fn an_export_waits_until_work_from_outside_is_in_the_room() -> Check {
    use rengine_ui::export::{Command as Export, Failure};
    let (mut pair, [cube, _]) = Pair::new(Role::Editor)?;
    pair.b.act(Action::Color(cube, BLUE))?;
    pair.agree()?;
    let scene = pair.b.e.files.folder.join(SCENE);
    let saved = fs::read(&scene)?;
    let mut outside = pair.b.e.project.clone();
    outside.edit(&[SceneOp::SetMaterial {
        entity: cube,
        color: GREEN,
    }])?;
    let changes = rengine_collab::change::diff(&pair.b.e.project, &outside);
    pair.b.e.room.visit.as_mut().ok_or("no room")?.offline = changes;
    pair.b.e.export_command(Export::Check(true));
    let export = &mut pair.b.e.files.view.export;
    let Some(Err(Failure::Editor(why))) = export.outcome.take() else {
        return Err("the check has started".into());
    };
    assert!(why.contains("not in it yet") && export.work.is_none());
    assert_eq!(fs::read(&scene)?, saved);
    // The next frames bring it into the room.
    pair.until("the work stays outside", |a, _| {
        a.color(cube) == Some(GREEN)
    })?;
    pair.b.e.export_command(Export::Check(true));
    assert!(pair.b.e.files.view.export.work.is_some());
    assert_ne!(fs::read(&scene)?, saved);
    Ok(())
}

#[test]
fn a_room_that_nobody_wanted_leaves_nothing_behind() -> Check {
    let (mut pair, _) = Pair::apart()?;
    let port = free_port()?;
    let reach = Reach {
        port,
        ..Reach::default()
    };
    let rooms = pair.a.dir.path().join("rooms");
    let folders = |rooms: &Path| -> usize {
        let entries = fs::read_dir(rooms).into_iter().flatten().flatten();
        entries.filter(|entry| entry.path().is_dir()).count()
    };
    pair.a.command(Command::Open("Samet".into(), reach.clone()));
    pair.a.frame();
    assert_eq!(pair.a.room().status, Status::Connecting);
    // Nothing else can start meanwhile.
    pair.a.command(Command::Open("Samet".into(), reach.clone()));
    assert_eq!(pair.a.notice(), "Leave the open room first.");
    pair.a.command(Command::Leave);
    pair.until("the room stays", |a, _| !a.e.room.active())?;
    assert!(pair.a.room().rooms.is_empty() && folders(&rooms) == 0);

    // The editor can also close at any moment.
    pair.a.command(Command::Open("Samet".into(), reach.clone()));
    pair.a.restart()?;
    assert!(folders(&rooms) == 0);
    // The name and the way to reach the room are still there for the next time.
    pair.a.frame();
    let room = pair.a.room();
    assert_eq!((room.own_name.as_str(), &room.reach), ("Samet", &reach));
    Ok(())
}

/// A later start of the program and an external program open a project in one step, without a
/// frame in between that would show the project center to the room.
#[test]
fn a_project_from_outside_never_reaches_the_room() -> Check {
    let mut other = Desk::new()?;
    other.create("Garden")?;
    let garden = other.e.files.folder.clone();
    let mut panels = Panels::default();
    // The guest loses nothing, so the project opens at once.
    let (mut pair, _) = Pair::new(Role::Editor)?;
    let shared = digest(&pair.a.e.project);
    pair.b.e.open_outside(&garden, &mut panels);
    assert_eq!(pair.b.e.files.folder, garden);
    pair.until("Ada did not leave", |a, _| a.room().online().count() == 1)?;
    assert_eq!(digest(&pair.a.e.project), shared);
    // The owner decides first, because the room ends with the project.
    let (mut pair, cubes) = Pair::new(Role::Editor)?;
    pair.a.e.open_outside(&garden, &mut panels);
    assert!(pair.a.e.files.view.screen == Screen::Confirm);
    pair.a.project(hub::Command::Leave(false))?;
    assert_eq!(pair.a.e.files.folder, garden);
    pair.until("the room did not close", |_, b| {
        b.room().status == Status::Away
    })?;
    assert!(cubes.iter().all(|id| pair.b.has(*id)));
    Ok(())
}

/// Everyone in a room knows its number. A link with this number and another computer behind it
/// must not get the key that opens the real room.
#[test]
fn a_link_to_a_known_room_cannot_lead_to_another_computer() -> Check {
    let (mut pair, _) = Pair::new(Role::Editor)?;
    let real = pair.invite(Role::Editor)?;
    pair.b.command(Command::Leave);
    pair.until("Ada does not leave", |_, b| {
        b.room().status == Status::Alone
    })?;
    pair.b.command(Command::Dismiss);
    // Another guest opens an own room and exchanges the number in its link.
    let (mut trap, _) = Pair::apart()?;
    trap.open()?;
    let mut forged = Invite::parse(&trap.invite(Role::Editor)?)?;
    forged.address.room = Invite::parse(&real)?.address.room;
    pair.enter(&forged.text());
    pair.until("nobody refuses the link", |_, b| !b.notice().is_empty())?;
    assert_eq!(
        pair.b.notice(),
        "This invitation leads to another computer than before. Ask the owner of the room, or forget the room first."
    );
    assert_eq!(pair.b.room().status, Status::Alone);
    trap.a.frame();
    assert!(trap.a.room().people.iter().all(|person| person.me));
    // A new link from the real room still works.
    pair.enter(&real);
    pair.together()
}

#[test]
fn a_wrong_entry_is_explained_and_changes_nothing() -> Check {
    let (mut pair, _) = Pair::apart()?;
    let reach = |host: &str| Reach {
        host: host.into(),
        port: 1,
        ..Reach::default()
    };
    for (command, why) in [
        (
            Command::Open(" \n".into(), reach("")),
            "Enter the name that the others should see.",
        ),
        (
            Command::Open("Samet".into(), reach("my home")),
            "This is not a valid address. Use a name or an IP address without spaces.",
        ),
        (
            Command::Invite {
                role: Role::Editor,
                hours: 1,
                uses: 1,
            },
            "Wait until the room is connected.",
        ),
        (
            Command::Join {
                link: "https://example.com".into(),
                name: "Samet".into(),
            },
            "This is not a room invitation. Copy the whole link again.",
        ),
        (
            Command::Return(Uuid::nil()),
            "This room is not in the list anymore. Ask the owner for a new invitation.",
        ),
    ] {
        pair.a.command(command);
        assert_eq!(pair.a.notice(), why);
        pair.a.command(Command::Dismiss);
        assert_eq!(pair.a.notice(), "");
        assert!(pair.a.e.room.opening.is_none());
    }
    // A project has to be open before others can come.
    pair.b
        .command(Command::Open("Ada".into(), Reach::default()));
    assert_eq!(pair.b.notice(), "Open a project first.");

    // The own link leads to the list, where the room belongs to this computer.
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    pair.a.command(Command::Leave);
    let name = "Samet".into();
    let own = link.clone();
    pair.a.command(Command::Join { link: own, name });
    assert_eq!(
        pair.a.notice(),
        "This is your own room. Open it from the list."
    );
    // Forgetting the room makes the link worthless, but not the project.
    let (place, folder) = (pair.a.place_of_room()?, pair.a.e.files.folder.clone());
    let room = pair.a.e.room.shelf.index.rooms[0].id;
    pair.a.command(Command::Forget(room));
    pair.until("the room stays", |a, _| !a.e.room.active())?;
    assert!(!place.folder.exists() && folder.join(SCENE).is_file());
    pair.enter(&link);
    pair.until("Ada hears nothing", |_, b| b.room().trouble.is_some())?;
    pair.b.command(Command::Leave);
    pair.until("Ada still waits", |_, b| !b.e.room.active())?;
    assert!(pair.b.room().rooms.is_empty());
    Ok(())
}

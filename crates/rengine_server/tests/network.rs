//! Slow, broken and hostile connections. The people in the room keep their work, and
//! nobody notices the strangers in front of it.

mod support;

use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    PROTOCOL_VERSION,
    change::{Change, Clash, Edit, Refusal, Target},
    client::{End, SILENCE},
    link::{Address, Invite},
    message::{Activity, Commit, Denial, Event, Hello, Key, MAX_MESSAGE, Presence, Request, Role},
    seat::{Blocked, News, Phase, Seat, Ticket},
    wire::{self, Packet, Receiver, Sealed, Sender, WireError, encode},
};
use rengine_core::{EntityUid, SceneOp};
use support::{
    Friend, Network, Outcome, PATIENCE, Party, agree, cube, local, sample,
    stage::{Stage, live, snapshot},
    visitor::{Visitor, boss, guest, hello},
    wait,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpSocket, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    runtime::Runtime,
    time::timeout,
};

/// Time that a closed connection needs at most, including the limit for a handshake.
const EVICTION: Duration = Duration::from_secs(12);

/// Repeatable numbers for the random tests.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (x ^ (x >> 31)) % limit
    }
}

/// A friend whose connection goes through a network of their own.
fn join_through(
    party: &Party,
    owner: &mut Friend,
    network: &Network,
    role: Role,
    name: &str,
) -> Outcome<Friend> {
    let mut friend = Friend::enter(
        ticket_through(party, owner, network, role, name)?,
        seat_of(party, name),
    )?;
    wait("a friend to enter", &mut [owner, &mut friend], |f| {
        f[1].live()
    })?;
    Ok(friend)
}

fn ticket_through(
    party: &Party,
    owner: &mut Friend,
    network: &Network,
    role: Role,
    name: &str,
) -> Outcome<Ticket> {
    let mut invite = party.invite(owner, role, 1)?;
    invite.address.port = network.port;
    Ok(Ticket::new(invite, name.into()).ok_or("random")?)
}

fn seat_of(party: &Party, name: &str) -> PathBuf {
    party.dir.path().join(format!("files of {name}"))
}

/// Run everybody for a moment that belongs to the story of a test.
fn pass_time(people: &mut [&mut Friend], time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        for person in people.iter_mut() {
            person.frame();
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// The usual wait. One slow moment of a busy computer says nothing about the room.
fn typical(mut waits: Vec<Duration>) -> Duration {
    waits.sort_unstable();
    waits.get(waits.len() / 2).copied().unwrap_or(Duration::MAX)
}

/// One person moves an object, and another one sees it. Returns how long it took.
fn deliver(from: &mut Friend, to: &mut Friend, id: EntityUid, place: f32) -> Outcome<Duration> {
    let began = Instant::now();
    from.shift(id, place)?;
    wait("an edit", &mut [from, to], |f| {
        let there = f[1].object(id);
        there.is_ok_and(|o| o.transform.translation[0] == place)
    })?;
    Ok(began.elapsed())
}

fn interruptions(friend: &Friend) -> usize {
    let away = |n: &&News| matches!(n, News::Phase(Phase::Away(_)));
    friend.news.iter().filter(away).count()
}

/// Every accepted edit in the order of the room, as it is on disk.
fn journal(party: &Party) -> Outcome<Vec<Commit>> {
    let text = std::fs::read_to_string(party.folder().join("journal.jsonl"))?;
    let commits = text.lines().map(serde_json::from_str::<Commit>);
    Ok(commits.collect::<Result<_, _>>()?)
}

/// Number that the random test hides in every edit.
fn serial(edit: &Edit) -> Outcome<u32> {
    let [
        Change::Object {
            before,
            after: Some(after),
            ..
        },
    ] = edit.changes.as_slice()
    else {
        return Err("another kind of edit".into());
    };
    let Some(before) = before else {
        let number = after.name.rsplit(' ').next();
        return Ok(number.ok_or("name")?.parse()?);
    };
    let place = after.transform.translation[0];
    Ok(if before.transform.translation[0] != place {
        place as u32 % 1000
    } else {
        (after.color[1] * 1000.).round() as u32
    })
}

#[test]
fn random_edits_over_a_broken_network_arrive_once_and_in_order() -> Outcome {
    let (project, ids) = sample(7)?;
    let (own, shared) = ids.split_at(3);
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let networks = [
        Network::to(party.address.port)?,
        Network::to(party.address.port)?,
        Network::to(party.address.port)?,
    ];
    let mut friends = vec![];
    for (name, network) in ["Deniz", "Ece", "Kaan"].iter().zip(&networks) {
        let friend = join_through(&party, &mut owner, network, Role::Editor, name)?;
        friends.push(friend);
        network.slow(0, 4);
        network.chop(400);
    }
    let mut random = Random(7);
    let mut made = [0_u32; 3];
    let mut spawned = [vec![], vec![], vec![]];
    let mut moved = [0_u32; 3];
    let mut down = [0_u32; 3];
    let (mut round, mut breaks) = (0, 0);
    while round < 70 || breaks < 10 {
        round += 1;
        assert!(round < 500, "only {breaks} interruptions");
        for (n, friend) in friends.iter_mut().enumerate() {
            if random.below(3) == 0 {
                continue;
            }
            made[n] += 1;
            let serial = made[n];
            let object = shared[random.below(shared.len() as u64) as usize];
            match random.below(4) {
                0 => {
                    // No start position has a fraction, so every step is a real change.
                    friend.shift(own[n], serial as f32 + 0.5)?;
                    moved[n] = serial;
                }
                1 => friend.shift(object, (n as u32 * 1000 + 1000 + serial) as f32)?,
                2 => friend.paint(object, [n as f32 / 10., serial as f32 / 1000., 0.])?,
                _ => {
                    let entity = EntityUid::generate();
                    let data = cube(&format!("Made by {n} {serial}"), 0.);
                    friend.edit(SceneOp::SpawnEntity { entity, data })?;
                    spawned[n].push(entity);
                }
            }
        }
        let unlucky = random.below(3) as usize;
        if round % 5 == 0 && friends[unlucky].live() {
            breaks += 1;
            match random.below(3) {
                0 => networks[unlucky].cut(),
                1 => networks[unlucky].break_after(1 + random.below(900)),
                _ => {
                    networks[unlucky].down(true);
                    down[unlucky] = 4;
                }
            }
        }
        for n in 0..3 {
            if down[n] > 0 {
                down[n] -= 1;
                networks[n].down(down[n] > 0);
            }
            if matches!(friends[n].seat.phase(), Phase::Away(_)) {
                friends[n].seat.hurry();
            }
        }
        let [a, b, c] = friends.as_mut_slice() else {
            return Err("three friends".into());
        };
        pass_time(&mut [&mut owner, a, b, c], Duration::from_millis(40));
    }
    for (network, friend) in networks.iter().zip(&friends) {
        network.down(false);
        friend.seat.hurry();
    }
    let [a, b, c] = friends.as_mut_slice() else {
        return Err("three friends".into());
    };
    agree(&mut [&mut owner, a, b, c])?;
    let noticed: usize = friends.iter().map(interruptions).sum();
    assert!(noticed >= 8, "only {noticed} interruptions");

    let commits = journal(&party)?;
    let unique: BTreeSet<_> = commits.iter().map(|c| c.edit.id).collect();
    assert_eq!(unique.len(), commits.len());
    for (n, friend) in friends.iter().enumerate() {
        // A copy that stops following the room would start again and hide the reason.
        let again = |n: &News| matches!(n, News::Phase(Phase::Connecting | Phase::Mismatch));
        assert!(!friend.news.iter().any(again));
        let me = friend.seat.me();
        let accepted = commits.iter().filter(|c| c.author == me);
        let accepted: Vec<_> = accepted.map(|c| serial(&c.edit)).collect::<Outcome<_>>()?;
        assert!(accepted.is_sorted_by(|a, b| a < b), "{accepted:?}");
        let mut refused = vec![];
        for news in &friend.news {
            if let News::Refused { edit, why } = news {
                assert!(matches!(why, Refusal::Conflict(_)), "{why:?}");
                refused.push(serial(edit)?);
            }
        }
        // Every edit has exactly one outcome that its author heard about.
        let mut all = [accepted, refused].concat();
        all.sort_unstable();
        assert_eq!(all, (1..=made[n]).collect::<Vec<_>>());
        for everyone in friends.iter().chain([&owner]) {
            let place = everyone.object(own[n])?.transform.translation[0];
            assert_eq!(
                place,
                if moved[n] == 0 {
                    n as f32
                } else {
                    moved[n] as f32 + 0.5
                }
            );
            for entity in &spawned[n] {
                assert!(everyone.object(*entity).is_ok());
            }
        }
    }
    let spawned: usize = spawned.iter().map(Vec::len).sum();
    assert_eq!(owner.project.entities().len(), ids.len() + spawned);
    Ok(())
}

#[test]
fn edits_without_a_connection_are_merged_and_a_conflict_is_reported() -> Outcome {
    let (project, ids) = sample(4)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, Role::Editor, "Deniz")?;
    network.down(true);
    wait("the loss", &mut [&mut owner, &mut deniz], |f| {
        let seen = f[0].person("Deniz").is_ok_and(|p| !p.online);
        seen && matches!(f[1].seat.phase(), Phase::Away(WireError::Closed))
    })?;
    // The same object in different fields, the same field, and an object each alone.
    deniz.paint(ids[0], [1., 0., 0.])?;
    deniz.shift(ids[1], 20.)?;
    deniz.shift(ids[2], 30.)?;
    owner.shift(ids[0], 10.)?;
    owner.shift(ids[1], 11.)?;
    owner.paint(ids[3], [0., 0., 1.])?;
    wait("the owner", &mut [&mut owner, &mut deniz], |f| {
        f[0].settled()
    })?;
    assert_eq!(deniz.seat.waiting(), 3);
    assert_eq!(deniz.object(ids[1])?.transform.translation[0], 20.);
    assert_eq!(owner.object(ids[2])?.transform.translation[0], 2.);
    network.down(false);
    deniz.seat.hurry();
    agree(&mut [&mut owner, &mut deniz])?;
    for person in [&owner, &deniz] {
        let both = person.object(ids[0])?;
        assert_eq!(both.color, [1., 0., 0.]);
        assert_eq!(both.transform.translation[0], 10.);
        assert_eq!(person.object(ids[1])?.transform.translation[0], 11.);
        assert_eq!(person.object(ids[2])?.transform.translation[0], 30.);
        assert_eq!(person.object(ids[3])?.color, [0., 0., 1.]);
    }
    let refused: Vec<_> = deniz
        .news
        .iter()
        .filter_map(|n| match n {
            News::Refused { edit, why } => Some((edit, why)),
            _ => None,
        })
        .collect();
    let [(edit, Refusal::Conflict(conflicts))] = refused.as_slice() else {
        return Err(format!("another answer: {refused:?}").into());
    };
    let [conflict] = conflicts.as_slice() else {
        return Err(format!("not one conflict: {conflicts:?}").into());
    };
    assert_eq!(edit.changes[0].target(), conflict.target);
    assert!(matches!(conflict.target, Target::Object(_, id) if id == ids[1]));
    let fields = vec!["transform.translation".to_owned()];
    assert_eq!(conflict.clash, Clash::Fields(fields));
    assert_eq!(conflict.by, Some(owner.seat.me()));
    Ok(())
}

#[test]
fn an_edit_made_before_the_interruption_was_noticed_arrives() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, Role::Editor, "Deniz")?;
    network.cut();
    // The window of Deniz stands still, for example while Windows drags it. The connection
    // breaks and comes back in the meantime, and the next frame starts with an edit.
    pass_time(&mut [&mut owner], Duration::from_millis(1500));
    assert!(owner.person("Deniz").is_ok_and(|p| !p.online));
    deniz.paint(ids[0], [0., 1., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.color, [0., 1., 0.]);
    Ok(())
}

#[test]
fn a_frozen_connection_is_noticed_and_replaced() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, Role::Editor, "Deniz")?;
    network.freeze(true);
    deniz.paint(ids[0], [1., 0., 0.])?;
    owner.paint(ids[1], [0., 0., 1.])?;
    // The limit of this wait is a few seconds above the longest accepted silence.
    assert!(SILENCE + Duration::from_secs(3) < PATIENCE);
    wait("both sides to notice", &mut [&mut owner, &mut deniz], |f| {
        let gone = f[0].person("Deniz").is_ok_and(|p| !p.online);
        gone && f[1].seat.phase() == Phase::Away(WireError::Closed)
    })?;
    assert_eq!(deniz.seat.waiting(), 1);
    network.freeze(false);
    deniz.seat.hurry();
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.color, [1., 0., 0.]);
    assert_eq!(deniz.object(ids[1])?.color, [0., 0., 1.]);
    Ok(())
}

fn camera(x: f32) -> Presence {
    Presence {
        scene: "Ana".into(),
        eye: [x, 2., 8.],
        target: [x, 0., 0.],
        cursor: None,
        selection: vec![],
        moving: vec![],
        activity: Activity::Looking,
        subject: None,
    }
}

/// Move the camera like a screen with this pause between two frames.
fn travel(owner: &mut Friend, mover: &mut Friend, pause: Duration, time: Duration) -> f32 {
    let began = Instant::now();
    let mut frames = 0;
    while began.elapsed() < time {
        frames += 1;
        mover.seat.present(&camera(frames as f32));
        mover.frame();
        owner.frame();
        let next = began + pause * frames;
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    frames as f32
}

#[test]
fn someone_who_only_moves_the_camera_stays_connected() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let time = SILENCE + Duration::from_secs(3);
    let last = travel(&mut owner, &mut deniz, Duration::from_millis(16), time);
    let me = deniz.seat.me();
    wait("the last picture", &mut [&mut owner, &mut deniz], |f| {
        let seen = f[0].seat.seen().get(&me);
        seen.is_some_and(|seen| seen.presence == camera(last))
    })?;
    for person in [&owner, &deniz] {
        assert!(person.live());
        assert_eq!(interruptions(person), 0);
    }
    assert!(deniz.seat.latency().is_some());
    Ok(())
}

#[test]
fn an_edit_does_not_wait_behind_a_moving_camera() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    // Five times as many pictures as the editor sends, and just below the limit of the room.
    let pause = Duration::from_millis(10);
    travel(&mut owner, &mut deniz, pause, Duration::from_secs(10));
    // The camera keeps moving during the edits.
    let mut waits = vec![];
    for n in 1..=3 {
        let began = Instant::now();
        deniz.shift(ids[0], n as f32)?;
        while owner.object(ids[0])?.transform.translation[0] != n as f32 {
            travel(&mut owner, &mut deniz, pause, pause);
            assert!(began.elapsed() < PATIENCE, "an edit did not arrive");
        }
        waits.push(began.elapsed());
    }
    let usual = typical(waits);
    assert!(usual < Duration::from_secs(1), "an edit took {usual:?}");
    Ok(())
}

/// Something at the address of a room that gives every visitor the same answer. The port is
/// free again after the drop.
struct Impostor {
    port: u16,
    end: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Impostor {
    fn at(port: u16, answer: &[u8]) -> Outcome<Self> {
        let listener = TcpListener::bind(local(port))?;
        let port = listener.local_addr()?.port();
        let end = Arc::new(AtomicBool::new(false));
        let (over, answer) = (end.clone(), answer.to_vec());
        let thread = thread::spawn(move || {
            for visitor in listener.incoming().flatten() {
                if over.load(Ordering::Relaxed) {
                    return;
                }
                let mut visitor = visitor;
                let mut hello = [0; 70];
                if visitor.read_exact(&mut hello).is_ok() {
                    let _ = visitor.write_all(&answer);
                }
            }
        });
        Ok(Self {
            port,
            end,
            thread: Some(thread),
        })
    }
}

impl Drop for Impostor {
    fn drop(&mut self) {
        self.end.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(local(self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn a_visitor_hears_why_a_connection_is_not_possible() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let good = party.invite(&mut owner, Role::Editor, 1)?;
    let key = Key::generate().ok_or("random")?;
    let forever = |error| Phase::Ended(End::Wire(error));
    let at = |port| Address {
        port,
        ..party.address.clone()
    };
    let version = PROTOCOL_VERSION + 6;
    let [high, low] = version.to_be_bytes();
    let newer = Impostor::at(0, &[1, high, low])?;
    let busy = Impostor::at(0, &[2])?;
    let browser = Impostor::at(0, b"HTTP/1.1 400 Bad Request\r\n\r\n")?;
    let forged = Impostor::at(0, &[0; 49])?;
    let mut secret = good.key.clone();
    secret.secret[31] ^= 1;
    let other_room = Address {
        identity: rengine_collab::wire::Identity::generate()
            .ok_or("random")?
            .public,
        ..party.address.clone()
    };
    let good = good.key;
    let cases = [
        (
            "unknown",
            party.address.clone(),
            key,
            forever(WireError::UnknownKey),
        ),
        (
            "secret",
            party.address.clone(),
            secret,
            forever(WireError::UnknownKey),
        ),
        (
            "room",
            other_room,
            good.clone(),
            forever(WireError::UnknownKey),
        ),
        (
            "version",
            at(newer.port),
            good.clone(),
            forever(WireError::Version(version)),
        ),
        (
            "busy",
            at(busy.port),
            good.clone(),
            Phase::Away(WireError::Busy),
        ),
        (
            "web server",
            at(browser.port),
            good.clone(),
            Phase::Away(WireError::Invalid),
        ),
        (
            "forged",
            at(forged.port),
            good.clone(),
            Phase::Away(WireError::Invalid),
        ),
    ];
    for (case, address, key, expected) in cases {
        let ticket = Ticket::new(Invite { address, key }, case.into()).ok_or("random")?;
        let mut visitor = Friend::enter(ticket, seat_of(&party, case))?;
        wait(case, &mut [&mut visitor], |f| {
            f[0].seat.phase() != Phase::Connecting
        })?;
        assert_eq!(visitor.seat.phase(), expected, "{case}");
        assert!(visitor.project.entities().is_empty() && visitor.seat.people().is_empty());
    }
    // The invitation was not used up by any of them.
    let address = party.address.clone();
    let deniz = party.join(&Invite { address, key: good }, "Deniz")?;
    assert_eq!(deniz.seat.role(), Role::Editor);
    Ok(())
}

#[test]
fn another_room_at_one_of_the_addresses_does_not_end_the_visit() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut invite = party.invite(&mut owner, Role::Editor, 1)?;
    // A link usually has an address for the home network and one for the internet. At home
    // another room can have the first one, and the invited one is closed at the moment.
    invite.address.hosts = vec!["127.0.0.1".into(), "::1".into()];
    drop(owner);
    party.close()?;
    let other = Impostor::at(party.address.port, &[3])?;
    let ticket = Ticket::new(invite, "Deniz".into()).ok_or("random")?;
    let mut deniz = Friend::enter(ticket, seat_of(&party, "Deniz"))?;
    wait("the first answer", &mut [&mut deniz], |f| {
        f[0].seat.phase() != Phase::Connecting
    })?;
    let phase = deniz.seat.phase();
    assert!(matches!(phase, Phase::Away(_)), "{phase:?}");
    drop(other);
    party.reopen()?;
    deniz.seat.hurry();
    wait("the invited room", &mut [&mut deniz], |f| f[0].live())?;
    assert_eq!(deniz.seat.role(), Role::Editor);

    // Someone who was inside before does not give up either, even without another address.
    let (mut ticket, folder) = deniz.leave();
    ticket.address.hosts.truncate(1);
    party.close()?;
    let other = Impostor::at(party.address.port, &[3])?;
    let mut deniz = Friend::enter(ticket, folder)?;
    wait("the first answer", &mut [&mut deniz], |f| {
        f[0].seat.phase() != Phase::Connecting
    })?;
    let phase = deniz.seat.phase();
    assert!(matches!(phase, Phase::Away(_)), "{phase:?}");
    drop(other);
    party.reopen()?;
    deniz.seat.hurry();
    wait("the known room", &mut [&mut deniz], |f| f[0].live())
}

#[test]
fn a_link_with_a_host_name_leads_to_the_room() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut invite = party.invite(&mut owner, Role::Editor, 1)?;
    // This name usually stands for two addresses, and nobody listens at the first one.
    invite.address.hosts = vec!["localhost".into()];
    let deniz = party.join(&invite, "Deniz")?;
    assert_eq!(deniz.seat.role(), Role::Editor);
    assert!(deniz.project.same_content(&project));
    Ok(())
}

#[test]
fn work_on_the_own_project_does_not_reach_a_room_that_is_still_loading() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (project, _) = sample(3)?;
    let (mut own, ids) = sample(2)?;
    let stage = Stage::open()?;
    let ticket = Ticket::new(stage.invite.clone(), "Deniz".into()).ok_or("random")?;
    let folder = dir.path().join("files");
    // The editor still shows the project that was open before.
    let seat = Seat::enter(ticket, folder.clone(), &mut own)?;
    let mut deniz = Friend {
        seat,
        project: own.clone(),
        news: vec![],
        folder,
    };
    let mut act = stage.admit()?;
    act.until(&mut deniz, "hello", |r| matches!(r, Request::Hello(_)))?;
    let blocked = |deniz: &mut Friend| -> Outcome {
        let (entity, data) = (EntityUid::generate(), cube("Own hut", 4.));
        deniz
            .project
            .edit(&[SceneOp::SpawnEntity { entity, data }])?;
        let answer = deniz.seat.push(&mut deniz.project);
        assert_eq!(answer, Err(Blocked::ReadOnly));
        assert!(deniz.project.same_content(&own));
        // An undo or a repeated edit is no way around it.
        assert!(!matches!(
            deniz.seat.step(&mut deniz.project, false),
            Ok(Some(_))
        ));
        assert_eq!(deniz.seat.waiting(), 0);
        Ok(())
    };
    blocked(&mut deniz)?;
    // From here on Deniz may edit, but the project of the room is still on its way. That can
    // take many seconds.
    act.say(&stage.welcome(Role::Editor, vec![]))?;
    let end = Instant::now() + PATIENCE;
    while !deniz.news.contains(&News::Entered) {
        assert!(Instant::now() < end, "no welcome: {:?}", deniz.seat.phase());
        act.frame(&mut deniz)?;
    }
    assert_eq!(deniz.seat.role(), Role::Editor);
    blocked(&mut deniz)?;
    act.say(&snapshot(4, &project))?;
    act.say(&live(4, &project))?;
    while !deniz.live() {
        assert!(Instant::now() < end, "{:?}", deniz.seat.phase());
        act.frame(&mut deniz)?;
    }
    act.listen(&mut deniz, Duration::from_millis(300))?;
    assert_eq!(act.unread(), []);
    assert!(deniz.project.same_content(&project));
    assert!(ids.iter().all(|id| deniz.object(*id).is_err()));
    // Now the same step is an edit of the room.
    let (entity, data) = (EntityUid::generate(), cube("Shared hut", 4.));
    deniz.edit(SceneOp::SpawnEntity { entity, data })?;
    act.until(&mut deniz, "edit", |r| matches!(r, Request::Submit(_)))?;
    Ok(())
}

/// Address of this computer that strangers use, so the room can tell them from the others.
fn elsewhere(n: u8) -> SocketAddr {
    (Ipv4Addr::new(127, 0, 0, n), 0).into()
}

async fn call(room: u16, from: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = TcpSocket::new_v4()?;
    socket.bind(from)?;
    socket.connect(local(room)).await
}

/// Read until the room ends the connection. None when it stays open.
async fn farewell(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut answer = vec![];
    let end = timeout(EVICTION, stream.read_to_end(&mut answer)).await;
    end.ok().map(|_| answer)
}

fn runtime() -> std::io::Result<Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Someone who proved a key and talks to the room without the usual client.
struct Raw {
    receiver: Receiver<OwnedReadHalf>,
    sender: Sender<OwnedWriteHalf>,
}

impl Raw {
    async fn enter(address: &Address, from: SocketAddr, key: &Key) -> Outcome<Self> {
        let (stream, sealed) = shake(address, from, key).await?;
        let (read, write) = stream.into_split();
        let limit = Arc::new(AtomicUsize::new(MAX_MESSAGE));
        let mut raw = Self {
            receiver: Receiver::new(read, sealed.clone(), limit),
            sender: Sender::new(write, sealed),
        };
        let hello = Request::Hello(Hello {
            name: "Raw".into(),
            key: Key::generate(),
            resume: None,
        });
        raw.say(&hello).await?;
        while !matches!(raw.hear().await?, Event::Live { .. }) {}
        Ok(raw)
    }
    async fn say(&mut self, request: &Request) -> Outcome {
        let data = encode(request).ok_or("encode")?;
        Ok(self.sender.message(&data).await?)
    }
    async fn hear(&mut self) -> Outcome<Event> {
        hear(&mut self.receiver).await
    }
}

async fn hear(receiver: &mut Receiver<OwnedReadHalf>) -> Outcome<Event> {
    match timeout(EVICTION, receiver.next()).await?? {
        Packet::Message(data) => Ok(serde_json::from_slice(&data)?),
        Packet::File { .. } => Err("a file".into()),
    }
}

async fn shake(
    address: &Address,
    from: SocketAddr,
    key: &Key,
) -> Result<(TcpStream, Sealed), WireError> {
    let mut stream = call(address.port, from).await?;
    let sealed = wire::connect(&mut stream, &address.identity, key).await?;
    Ok((stream, sealed))
}

#[test]
fn a_visitor_with_another_version_always_hears_the_version_of_the_room() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut hello = b"RNGR".to_vec();
    hello.extend((PROTOCOL_VERSION + 1).to_be_bytes());
    hello.extend([7; 16 + 48]);
    let answers = runtime()?.block_on(async {
        let mut answers = vec![];
        for n in 0..60 {
            let mut stream = call(party.address.port, elsewhere(10 + n)).await?;
            // The whole greeting leaves at once, as every version sends it.
            stream.write_all(&hello).await?;
            // Read in the same steps as the usual client.
            let mut answer = async || Ok((stream.read_u8().await?, stream.read_u16().await?));
            let answer: std::io::Result<_> = answer().await;
            answers.push(answer.map_err(|e| e.kind()));
        }
        Ok::<_, std::io::Error>(answers)
    })?;
    let good = answers.iter().filter(|a| **a == Ok((1, PROTOCOL_VERSION)));
    assert_eq!(good.count(), answers.len(), "{answers:?}");
    Ok(())
}

#[test]
fn an_address_with_too_many_failures_hears_that_the_room_is_busy() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let results = runtime()?.block_on(async {
        for n in 0..24_u8 {
            let mut stream = call(party.address.port, elsewhere(2)).await?;
            stream.write_all(&[n; 200]).await?;
            let answer = farewell(&mut stream).await.ok_or("still open")?;
            // Nothing tells a stranger what listens here.
            assert!(answer.is_empty());
        }
        let mut results = vec![];
        for _ in 0..40 {
            let shaken = shake(&invite.address, elsewhere(2), &invite.key).await;
            results.push(shaken.err());
        }
        Ok::<_, Box<dyn std::error::Error>>(results)
    })?;
    // Everybody else enters as usual.
    let deniz = party.join(&invite, "Deniz")?;
    assert!(deniz.live());
    let busy = results.iter().filter(|r| **r == Some(WireError::Busy));
    assert_eq!(busy.count(), results.len(), "{results:?}");
    Ok(())
}

#[test]
fn garbage_ends_only_its_own_connection() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let key = party.invite(&mut owner, Role::Editor, 8)?.key;
    let address = party.address.clone();
    let strangers = thread::spawn(move || {
        let play = async {
            let mut left = vec![];
            // Before the handshake: a browser, noise, and lengths far beyond any limit.
            let noise: Vec<u8> = (0..90_000_u32).map(|n| (n * 31 % 251) as u8).collect();
            let greetings: [&[u8]; 4] = [
                b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n",
                &noise,
                &[0xff; 4096],
                &[0; 4096],
            ];
            for greeting in greetings {
                let mut stream = call(address.port, elsewhere(3)).await?;
                let _ = stream.write_all(greeting).await;
                left.push(farewell(&mut stream).await);
            }
            // After the handshake, where only a length and noise can follow.
            for (length, body) in [(u16::MAX, 0), (u16::MAX, 65_535), (0, 0), (40, 40)] {
                let (mut stream, _) = shake(&address, elsewhere(3), &key).await?;
                stream.write_all(&length.to_be_bytes()).await?;
                let _ = stream.write_all(&noise[..body]).await;
                left.push(farewell(&mut stream).await);
            }
            // Someone who already entered gets no more patience than a stranger.
            for data in [
                b"not json".to_vec(),
                b"{\"ping\":-1}".to_vec(),
                vec![b'['; 90_000],
            ] {
                let mut raw = Raw::enter(&address, elsewhere(3), &key).await?;
                raw.sender.message(&data).await?;
                loop {
                    match raw.hear().await {
                        Ok(Event::Denied(why)) => {
                            assert_eq!(why, Denial::Rejected);
                            break;
                        }
                        Ok(_) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(left)
        };
        let result = runtime().map_err(Into::into).and_then(|r| r.block_on(play));
        result.map_err(|error| error.to_string())
    });
    let mut waits = vec![];
    while !strangers.is_finished() {
        let place = waits.len() as f32 + 1.;
        waits.push(deliver(&mut owner, &mut deniz, ids[0], place)?);
        pass_time(&mut [&mut owner, &mut deniz], Duration::from_millis(20));
    }
    let usual = typical(waits);
    assert!(usual < Duration::from_secs(1), "an edit took {usual:?}");
    let left = strangers.join().map_err(|_| "the strangers failed")??;
    assert!(left.iter().all(|l| l.is_some()), "still open: {left:?}");
    let silent = &left[..4];
    assert!(silent.iter().flatten().all(Vec::is_empty), "{silent:?}");
    assert_eq!(interruptions(&owner) + interruptions(&deniz), 0);
    Ok(())
}

#[test]
fn silent_strangers_lose_their_place_and_nobody_else_waits() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 4)?;
    let runtime = runtime()?;
    let port = party.address.port;
    let began = Instant::now();
    let mut half = runtime.block_on(async {
        let mut half = vec![];
        for _ in 0..6 {
            let mut stream = call(port, elsewhere(4)).await?;
            stream.write_all(b"RNGR\0").await?;
            half.push(stream);
        }
        Ok::<_, std::io::Error>(half)
    })?;
    // No seventh visitor of the same address, but everyone else.
    let seventh = runtime.block_on(async {
        let mut stream = call(port, elsewhere(4)).await?;
        let first = timeout(EVICTION, stream.read_u8()).await??;
        Ok::<_, Box<dyn std::error::Error>>(first)
    })?;
    assert_eq!(seventh, 2);
    let mut deniz = party.join(&invite, "Deniz")?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    // The strangers were still there all this time.
    assert!(began.elapsed() < Duration::from_secs(8));
    // Their time runs out, and then the address is welcome again.
    let answers = runtime.block_on(async {
        let mut answers = vec![];
        for stream in &mut half {
            answers.push(farewell(stream).await);
        }
        answers
    });
    assert_eq!(answers, vec![Some(vec![]); 6]);
    runtime.block_on(Raw::enter(&invite.address, elsewhere(4), &invite.key))?;
    Ok(())
}

#[test]
fn a_visitor_waits_by_themselves_while_strangers_take_all_places() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let port = party.address.port;
    let runtime = runtime()?;
    let crowd = runtime.block_on(async {
        let mut crowd = vec![];
        for n in 0..16 {
            crowd.push(call(port, elsewhere(5 + n / 6)).await?);
        }
        Ok::<_, std::io::Error>(crowd)
    })?;
    let ticket = Ticket::new(invite, "Deniz".into()).ok_or("random")?;
    let mut deniz = Friend::enter(ticket, seat_of(&party, "Deniz"))?;
    wait("the first answer", &mut [&mut owner, &mut deniz], |f| {
        f[1].seat.phase() != Phase::Connecting
    })?;
    // The people inside do not notice anything.
    let took = deliver(&mut ece, &mut owner, ids[0], 40.)?;
    assert!(took < Duration::from_secs(5) && !deniz.live());
    wait(
        "a free place",
        &mut [&mut owner, &mut deniz, &mut ece],
        |f| f[1].live(),
    )?;
    drop(crowd);
    agree(&mut [&mut owner, &mut deniz, &mut ece])?;
    assert_eq!(deniz.object(ids[0])?.transform.translation[0], 40.);
    // Deniz could read why it took so long.
    let first = deniz.news.iter().find(|n| matches!(n, News::Phase(_)));
    assert_eq!(first, Some(&News::Phase(Phase::Away(WireError::Busy))));
    Ok(())
}

/// Own key of someone whom the owner removed. The room still tells them the reason.
fn outdated(party: &mut Party, owner: &mut Friend) -> Outcome<Key> {
    let mut mallory = party.friend(owner, Role::Editor, "Mallory")?;
    let key = mallory.seat.ticket().keys[0].clone();
    owner.seat.manage(&Request::Remove(mallory.seat.me()));
    wait("the removal", &mut [owner, &mut mallory], |f| {
        f[1].seat.phase() == Phase::Ended(End::Denied(Denial::Removed))
    })?;
    Ok(key)
}

#[test]
fn someone_with_an_old_key_cannot_take_the_places_of_the_others() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 2)?;
    let key = outdated(&mut party, &mut owner)?;
    let address = party.address.clone();
    let runtime = runtime()?;
    let began = Instant::now();
    // The room answers these handshakes, and then hears nothing more.
    let mut silent = runtime.block_on(async {
        let mut silent = vec![];
        for _ in 0..6 {
            silent.push(shake(&address, elsewhere(40), &key).await?.0);
        }
        Ok::<_, WireError>(silent)
    })?;
    let seventh = runtime.block_on(shake(&address, elsewhere(40), &key));
    assert_eq!(seventh.err(), Some(WireError::Busy));
    let mut deniz = party.join(&invite, "Deniz")?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert!(began.elapsed() < Duration::from_secs(8));
    let ends = runtime.block_on(async {
        let mut ends = vec![];
        for stream in &mut silent {
            ends.push(farewell(stream).await);
        }
        ends
    });
    assert!(ends.iter().all(Option::is_some), "still open: {ends:?}");
    // Their time ran out, and the same address is welcome again.
    runtime.block_on(Raw::enter(&invite.address, elsewhere(40), &invite.key))?;
    Ok(())
}

#[test]
fn knocking_again_and_again_with_an_old_key_ends_soon() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let key = outdated(&mut party, &mut owner)?;
    let address = party.address.clone();
    let from = Ipv4Addr::new(127, 0, 0, 41);
    let end = Instant::now() + PATIENCE;
    let mut tries = 0;
    while tries < 24 {
        assert!(Instant::now() < end, "only {tries} tries");
        // Half of them say nothing at all, the others hear that they are out.
        match Visitor::knock_from(from, &address, &key) {
            Ok(mut visitor) if tries % 2 == 0 => {
                visitor.say(&hello("Mallory", None))?;
                assert_eq!(visitor.end()?, Some(Denial::Removed));
                assert!(visitor.learned_nothing());
            }
            Ok(visitor) => drop(visitor),
            // The room did not notice the end of the earlier ones yet.
            Err(WireError::Busy) => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(error) => return Err(error.into()),
        }
        tries += 1;
    }
    pass_time(&mut [&mut owner], Duration::from_millis(500));
    for _ in 0..10 {
        let answer = Visitor::knock_from(from, &address, &key).err();
        assert_eq!(answer, Some(WireError::Busy));
    }
    // Everybody else enters as usual.
    let deniz = party.join(&invite, "Deniz")?;
    assert!(deniz.live() && owner.live());
    Ok(())
}

#[test]
fn someone_who_does_not_read_is_out_soon_after_the_removal() -> Outcome {
    let (project, ids) = sample(20_000)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mallory, own) = guest(&party, &mut boss, Role::Editor, "Mallory")?;
    let me = mallory.me;
    drop(mallory);
    let here = |people: &[rengine_collab::message::Person], online| {
        people.iter().any(|p| p.id == me && p.online == online)
    };
    boss.until(
        "goodbye",
        |e| matches!(e, Event::People(p) if here(p, false)),
    )?;
    // Back again, but this time without reading. The project is much larger than everything
    // that the network keeps, so the room is stuck in the middle of it.
    let mallory = Visitor::knock(&party.address, &own)?;
    mallory.deafen(true);
    mallory.say(&hello("Mallory", None))?;
    boss.until(
        "the return",
        |e| matches!(e, Event::People(p) if here(p, true)),
    )?;
    boss.say(&Request::Remove(me))?;
    boss.until(
        "the removal",
        |e| matches!(e, Event::People(p) if p.iter().all(|p| p.id != me)),
    )?;
    let began = Instant::now();
    while !mallory.broken() {
        let time = began.elapsed();
        assert!(time < Duration::from_secs(8), "still connected");
        mallory.say(&Request::Ping(1))?;
        boss.news()?;
        thread::sleep(Duration::from_millis(50));
    }
    // The people inside did not notice anything.
    boss.submit(vec![boss.moved(ids[0], 3.)?])?;
    boss.news()?;
    assert_eq!(boss.object(ids[0])?.transform.translation[0], 3.);
    Ok(())
}

#[test]
fn a_flood_slows_down_only_its_sender() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    const ALL: u64 = 20_000;
    let flood = thread::spawn(move || {
        let play = async {
            let raw = Raw::enter(&invite.address, elsewhere(9), &invite.key).await?;
            let Raw {
                mut receiver,
                mut sender,
            } = raw;
            let began = Instant::now();
            let send = async {
                for n in 1..=ALL {
                    let Some(ping) = encode(&Request::Ping(n)) else {
                        break;
                    };
                    if sender.message(&ping).await.is_err() {
                        break;
                    }
                }
                std::future::pending::<()>().await;
            };
            let mut answered = vec![];
            let receive = async {
                while began.elapsed() < Duration::from_secs(6) {
                    if let Event::Pong(n @ 1..) = hear(&mut receiver).await? {
                        answered.push(n);
                    }
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::select! {
                () = send => {}
                result = receive => result?,
            }
            Ok::<_, Box<dyn std::error::Error>>((answered, began.elapsed()))
        };
        let result = runtime().map_err(Into::into).and_then(|r| r.block_on(play));
        result.map_err(|error| error.to_string())
    });
    let mut waits = vec![];
    while !flood.is_finished() {
        let place = waits.len() as f32 + 1.;
        waits.push(deliver(&mut owner, &mut deniz, ids[0], place)?);
        pass_time(&mut [&mut owner, &mut deniz], Duration::from_millis(20));
    }
    let usual = typical(waits);
    assert!(usual < Duration::from_secs(1), "an edit took {usual:?}");
    let (answered, time) = flood.join().map_err(|_| "the flood failed")??;
    // 700 at once and 120 per second, with some room for the clock.
    let most = 800. + 130. * time.as_secs_f32();
    assert!(answered.len() as f32 <= most, "{} answers", answered.len());
    // Slow does not mean lost.
    assert!(answered.len() > 700);
    assert_eq!(answered, (1..=answered.len() as u64).collect::<Vec<_>>());
    assert_eq!(interruptions(&owner) + interruptions(&deniz), 0);
    Ok(())
}

#[test]
fn a_flood_of_large_messages_needs_more_patience() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut mallory, _) = guest(&party, &mut boss, Role::Editor, "Mallory")?;
    // Nobody else has to hear about an edit of an object that never existed.
    let lost = Change::Object {
        scene: "Ana".into(),
        id: EntityUid::generate(),
        before: Some(Box::new(cube(&"x".repeat(1 << 20), 1.))),
        after: Some(Box::new(cube("Hut", 1.))),
    };
    const ALL: usize = 40;
    let began = Instant::now();
    for _ in 0..ALL {
        mallory.submit(vec![lost.clone()])?;
    }
    let refused = |visitor: &Visitor| {
        let events = visitor.events.iter();
        events
            .filter(|e| matches!(e, Event::Refused { .. }))
            .count()
    };
    let mut waits = vec![];
    while refused(&mallory) < ALL {
        assert!(!mallory.over && began.elapsed() < 2 * PATIENCE);
        let asked = Instant::now();
        let edit = boss.moved(ids[0], waits.len() as f32 + 1.)?;
        assert_eq!(boss.attempt(vec![edit])?, None);
        waits.push(asked.elapsed());
        mallory.listen()?;
    }
    // Each of them counts as 33 messages. After the first 700 only 120 follow every second,
    // however fast the computer is. Slow does not mean lost.
    let time = began.elapsed();
    assert!(time > Duration::from_secs(4), "all of them after {time:?}");
    let usual = typical(waits);
    assert!(usual < Duration::from_secs(1), "an edit took {usual:?}");
    Ok(())
}

//! A room that ends and starts again. Nothing that somebody saw may be missing afterwards,
//! and damaged files never turn into an empty project.

mod support;

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::{Change, Edit, digest},
    client::End,
    depot::hex,
    link::{Address, Invite},
    message::{
        Commit, Denial, Event, FileInfo, FileKind, Key, Person, Request, Resume, Role, Welcome,
    },
    seat::{News, Phase, Ticket},
    wire::WireError,
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneEntity, SceneOp, Shape};
use rengine_server::{Host, RoomError, Setup, create};
use sha2::{Digest, Sha256};
use support::{
    Friend, Network, Outcome, PATIENCE, Party, agree, all_bytes, cube, local, sample, saved,
    visitor::{RED, Visitor, boss, guest, hello},
    wait,
};
use uuid::Uuid;

/// Copy everything that is on disk right now, as if the computer lost its power.
fn copy(from: &Path, to: &Path) -> Outcome {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        let name = path.file_name().ok_or("name")?;
        if path.is_dir() {
            copy(&path, &to.join(name))?;
        } else if name != "room.lock"
            && let Err(error) = fs::copy(&path, to.join(name))
        {
            // A new version of a file takes the place of the old one at any time.
            let renamed = path.extension().is_some_and(|end| end == "next") && !path.exists();
            assert!(renamed, "{path:?}: {error}");
        }
    }
    Ok(())
}

/// The same ticket for a room at another port, stored as text like the editor does it.
fn moved(ticket: &Ticket, port: u16) -> Outcome<Ticket> {
    let mut ticket: Ticket = serde_json::from_str(&serde_json::to_string(ticket)?)?;
    ticket.address.port = port;
    Ok(ticket)
}

/// Return with a ticket and wait until everything arrived.
fn come_back(ticket: Ticket, folder: PathBuf) -> Outcome<Friend> {
    let mut friend = Friend::enter(ticket, folder)?;
    wait("somebody to come back", &mut [&mut friend], |f| {
        f[0].settled() || matches!(f[0].seat.phase(), Phase::Ended(_))
    })?;
    assert_eq!(friend.seat.phase(), Phase::Live);
    Ok(friend)
}

/// The people without the state of their connection.
fn members(friend: &Friend) -> BTreeMap<Uuid, Person> {
    let people = friend.seat.people().iter().cloned();
    people
        .map(|p| (p.id, Person { online: true, ..p }))
        .collect()
}

fn journal(folder: &Path) -> Outcome<Vec<Commit>> {
    let text = fs::read_to_string(folder.join("journal.jsonl"))?;
    let commits = text.lines().map(serde_json::from_str::<Commit>);
    Ok(commits.collect::<Result<_, _>>()?)
}

/// Open what is on disk right now, as after a crash of the computer.
fn after_a_crash(party: &Party, name: &str) -> Outcome<(Host, Address)> {
    let folder = party.dir.path().join(format!("copy with {name}"));
    copy(&party.folder(), &folder)?;
    let host = Host::start(&folder, local(0)).map_err(|error| format!("{name}: {error:?}"))?;
    let address = Address {
        port: host.address().port(),
        ..party.address.clone()
    };
    Ok((host, address))
}

#[test]
fn everybody_returns_by_themselves_when_the_room_opens_again() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut kaan = party.friend(&mut owner, Role::Viewer, "Kaan")?;
    let open = party.invite(&mut owner, Role::Editor, 2)?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz, &mut kaan])?;
    let (people, invitations) = (members(&owner), owner.seat.invitations().to_vec());
    let identities = [owner.seat.me(), deniz.seat.me(), kaan.seat.me()];
    party.close()?;
    let closed = Phase::Away(WireError::RoomClosed);
    wait("the end", &mut [&mut owner, &mut deniz, &mut kaan], |f| {
        f.iter().all(|p| p.seat.phase() == closed)
    })?;
    // Nobody answers now, and the reason stays readable all the time.
    let end = Instant::now() + Duration::from_millis(1500);
    wait("a few attempts", &mut [&mut owner, &mut deniz], |f| {
        assert!(f.iter().all(|p| p.seat.phase() == closed));
        Instant::now() > end
    })?;
    // Everybody goes on working on their own copy.
    owner.paint(ids[1], [0., 1., 0.])?;
    deniz.shift(ids[1], 21.)?;
    deniz.shift(ids[2], 22.)?;
    assert_eq!((owner.seat.waiting(), deniz.seat.waiting()), (1, 2));
    party.reopen()?;
    for person in [&owner, &deniz, &kaan] {
        person.seat.hurry();
    }
    agree(&mut [&mut owner, &mut deniz, &mut kaan])?;
    for person in [&owner, &deniz, &kaan] {
        assert_eq!(person.object(ids[0])?.color, [1., 0., 0.]);
        assert_eq!(person.object(ids[1])?.color, [0., 1., 0.]);
        assert_eq!(person.object(ids[1])?.transform.translation[0], 21.);
        assert_eq!(person.object(ids[2])?.transform.translation[0], 22.);
        assert_eq!(members(person), people);
    }
    let again = [owner.seat.me(), deniz.seat.me(), kaan.seat.me()];
    assert_eq!(again, identities);
    assert_eq!(owner.seat.invitations(), invitations);
    let ece = party.join(&open, "Ece")?;
    assert_eq!(ece.seat.role(), Role::Editor);
    Ok(())
}

#[test]
fn a_ticket_from_before_the_end_brings_everything_back() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut kaan = party.friend(&mut owner, Role::Viewer, "Kaan")?;
    let removed = party.friend(&mut owner, Role::Editor, "Mallory")?;
    let open = party.invite(&mut owner, Role::Editor, 2)?;
    owner.seat.manage(&Request::Remove(removed.seat.me()));
    owner.seat.manage(&Request::OpenPreviews(true));
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz, &mut kaan])?;
    wait("the new rule", &mut [&mut owner, &mut deniz], |f| {
        f[0].seat.open_previews() && f[0].seat.people().len() == 3
    })?;
    let (people, invitations) = (members(&owner), owner.seat.invitations().to_vec());
    let identities = [owner.seat.me(), deniz.seat.me(), kaan.seat.me()];
    party.close()?;
    wait("the end", &mut [&mut owner, &mut deniz, &mut kaan], |f| {
        let closed = Phase::Away(WireError::RoomClosed);
        f.iter().all(|p| p.seat.phase() == closed)
    })?;
    owner.paint(ids[1], [0., 1., 0.])?;
    deniz.shift(ids[1], 21.)?;
    let away = [owner.leave(), deniz.leave(), kaan.leave()];
    let port = party.address.port;
    party.reopen()?;
    let mut back = vec![];
    for (ticket, folder) in away {
        assert!(!format!("{ticket:?}").contains("secret"));
        back.push(come_back(moved(&ticket, port)?, folder)?);
    }
    let [owner, deniz, kaan] = back.as_mut_slice() else {
        return Err("three people".into());
    };
    agree(&mut [&mut *owner, &mut *deniz, &mut *kaan])?;
    for person in [&*owner, &*deniz, &*kaan] {
        assert_eq!(person.object(ids[0])?.color, [1., 0., 0.]);
        assert_eq!(person.object(ids[1])?.color, [0., 1., 0.]);
        assert_eq!(person.object(ids[1])?.transform.translation[0], 21.);
        assert_eq!(members(person), people);
        assert!(person.seat.open_previews());
    }
    let again = [owner.seat.me(), deniz.seat.me(), kaan.seat.me()];
    assert_eq!(again, identities);
    assert_eq!(kaan.seat.role(), Role::Viewer);
    assert_eq!(owner.seat.invitations(), invitations);
    // Mallory stays outside, and the open invitation still works.
    let (ticket, folder) = removed.leave();
    let mut removed = Friend::enter(moved(&ticket, port)?, folder)?;
    wait("Mallory's answer", &mut [&mut removed], |f| {
        f[0].seat.phase() != Phase::Connecting
    })?;
    let denied = Phase::Ended(End::Denied(Denial::Removed));
    assert_eq!(removed.seat.phase(), denied);
    party.join(&open, "Ece")?;
    Ok(())
}

#[test]
fn people_behind_a_broken_network_do_not_notice_a_restart() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let network = Network::to(party.address.port)?;
    let mut ticket = Ticket::new(invite, "Deniz".into()).ok_or("random")?;
    ticket.address.port = network.port;
    let mut deniz = Friend::enter(ticket, party.dir.path().join("Deniz"))?;
    wait("Deniz", &mut [&mut deniz], |f| f[0].live())?;
    let me = deniz.seat.me();
    network.down(true);
    wait("the loss", &mut [&mut deniz], |f| !f[0].live())?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    owner.paint(ids[1], [0., 0., 1.])?;
    wait("the owner", &mut [&mut owner], |f| f[0].settled())?;
    party.close()?;
    let (ticket, folder) = owner.leave();
    party.reopen()?;
    let mut owner = come_back(ticket, folder)?;
    network.down(false);
    deniz.seat.hurry();
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(deniz.seat.me(), me);
    assert_eq!(owner.object(ids[0])?.color, [1., 0., 0.]);
    assert_eq!(deniz.object(ids[1])?.color, [0., 0., 1.]);
    // The room still has its history, so Deniz only gets the edits that are missing.
    let by = owner.seat.me();
    let missing = |n: &News| matches!(n, News::Changed { by: who, .. } if *who == by);
    assert_eq!(deniz.news.iter().filter(|n| missing(n)).count(), 1);
    Ok(())
}

#[test]
fn a_room_without_a_clean_end_keeps_every_edit_that_somebody_saw() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut spawned = vec![];
    for round in 0..4 {
        for n in 0..15 {
            let entity = EntityUid::generate();
            let data = cube(&format!("Tower {round} {n}"), n as f32);
            deniz.edit(SceneOp::SpawnEntity { entity, data })?;
            spawned.push(entity);
            owner.shift(ids[0], (100 * round + n) as f32 + 0.5)?;
        }
        // The last edit is visible to somebody else, and in this moment the power fails.
        let last = spawned[spawned.len() - 1];
        let place = (100 * round + 14) as f32 + 0.5;
        wait("the last edits", &mut [&mut owner, &mut deniz], |f| {
            let there = f[1].object(ids[0]);
            f[0].object(last).is_ok() && there.is_ok_and(|o| o.transform.translation[0] == place)
        })?;
        let folder = party.dir.path().join(format!("copy {round}"));
        copy(&party.folder(), &folder)?;
        let host = Host::start(&folder, local(0))?;
        assert_eq!(host.room(), party.address.room);
        assert_eq!(host.identity(), party.address.identity);
        // Someone who saw everything continues without a new copy of the project.
        let ticket = moved(owner.seat.ticket(), host.address().port())?;
        let copy = come_back(ticket, party.dir.path().join(format!("owner {round}")))?;
        for entity in &spawned {
            assert_eq!(copy.object(*entity)?, owner.object(*entity)?);
        }
        assert_eq!(copy.object(ids[0])?.transform.translation[0], place);
        assert_eq!(digest(&copy.project), digest(&owner.project));
        assert_eq!(copy.seat.me(), owner.seat.me());
        assert_eq!(journal(&folder)?.len(), 30 * (round + 1));
    }
    Ok(())
}

#[test]
fn a_friend_who_worked_in_the_room_is_known_after_a_crash() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    let folder = party.dir.path().join("copy");
    copy(&party.folder(), &folder)?;
    let host = Host::start(&folder, local(0))?;
    let ticket = moved(deniz.seat.ticket(), host.address().port())?;
    let mut back = Friend::enter(ticket, party.dir.path().join("Deniz again"))?;
    wait("an answer", &mut [&mut back], |f| {
        f[0].seat.phase() != Phase::Connecting
    })?;
    assert_eq!(back.seat.phase(), Phase::Live);
    assert_eq!(back.seat.me(), deniz.seat.me());
    assert_eq!(back.seat.role(), Role::Editor);
    Ok(())
}

#[test]
fn a_damaged_end_of_the_journal_costs_only_the_edits_behind_it() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    for n in 1..=6 {
        owner.shift(ids[0], n as f32 * 10.)?;
    }
    wait("six edits", &mut [&mut owner], |f| f[0].settled())?;
    let good = fs::read(party.folder().join("journal.jsonl"))?;
    let start = |line: usize| -> usize {
        let lines = good.split_inclusive(|b| *b == b'\n').take(line);
        lines.map(<[u8]>::len).sum()
    };
    assert_eq!(start(6), good.len());
    let mut flipped = good.clone();
    flipped[start(5) + 3] = 0;
    let mut middle = good.clone();
    middle[start(2)] = b'x';
    let noise = [&good[..], &[0; 700]].concat();
    let cases = [
        ("cut in the middle", good[..start(5) + 40].to_vec(), 5),
        ("cut before its end", good[..good.len() - 1].to_vec(), 5),
        ("changed", flipped, 5),
        ("changed earlier", middle, 2),
        ("zeros at the end", noise, 6),
        ("nothing left", vec![], 0),
    ];
    for (case, data, kept) in cases {
        let folder = party.dir.path().join(case);
        copy(&party.folder(), &folder)?;
        fs::write(folder.join("journal.jsonl"), data)?;
        let host = Host::start(&folder, local(0)).map_err(|error| format!("{case}: {error:?}"))?;
        // The owner still remembers edits that the room lost, and accepts what is left.
        let ticket = moved(owner.seat.ticket(), host.address().port())?;
        let mut back = come_back(ticket, party.dir.path().join(format!("seat for {case}")))?;
        let place = |f: &Friend| f.object(ids[0]).map(|o| o.transform.translation[0]);
        assert_eq!(place(&back)?, kept as f32 * 10., "{case}");
        // New edits do not end up behind the damaged part.
        back.shift(ids[0], 500.)?;
        wait("a new edit", &mut [&mut back], |f| f[0].settled())?;
        let crashed = party.dir.path().join(format!("{case}, twice"));
        copy(&folder, &crashed)?;
        drop((back, host));
        let host = Host::start(&crashed, local(0))?;
        let ticket = moved(owner.seat.ticket(), host.address().port())?;
        let back = come_back(
            ticket,
            party.dir.path().join(format!("last seat for {case}")),
        )?;
        assert_eq!(place(&back)?, 500., "{case}");
    }
    Ok(())
}

#[test]
fn a_damaged_checkpoint_is_an_error_and_stays_as_it_is() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    owner.paint(ids[0], [1., 0., 0.])?;
    wait("an edit", &mut [&mut owner], |f| f[0].settled())?;
    party.close()?;
    let port = party.address.port;
    for name in ["room.json", "people.json"] {
        let path = party.folder().join(name);
        let good = fs::read(&path)?;
        let text = String::from_utf8(good.clone())?;
        let mut flipped = good.clone();
        flipped[good.len() / 2] = 0;
        let mut damaged = vec![
            vec![],
            b"{}".to_vec(),
            good[..good.len() - 1].to_vec(),
            good[..good.len() / 2].to_vec(),
            vec![0; good.len()],
            flipped,
        ];
        if name == "room.json" {
            damaged.extend([
                text.replacen("\"version\":1", "\"version\":2", 1).into(),
                // An object that no editor would accept.
                text.replacen("\"scale\":[1.0,", "\"scale\":[-1.0,", 1)
                    .into(),
            ]);
        }
        for (n, data) in damaged.into_iter().enumerate() {
            assert_ne!(data, good, "{name}, case {n}");
            fs::write(&path, &data)?;
            let opened = Host::start(&party.folder(), local(port)).err();
            assert!(
                matches!(opened, Some(RoomError::Damaged)),
                "{name}, case {n}: {opened:?}"
            );
            assert_eq!(fs::read(&path)?, data, "{name}, case {n}");
        }
        fs::remove_file(&path)?;
        let opened = Host::start(&party.folder(), local(port)).err();
        assert!(opened.is_some(), "{name}");
        assert!(!path.exists());
        // A file that was never finished does not matter.
        fs::write(&path, &good)?;
        fs::write(path.with_extension("next"), &good[..100])?;
    }
    party.reopen()?;
    let (ticket, folder) = owner.leave();
    let owner = come_back(ticket, folder)?;
    assert_eq!(owner.object(ids[0])?.color, [1., 0., 0.]);
    assert_eq!(owner.project.entities().len(), 3);
    assert_eq!(owner.seat.role(), Role::Owner);
    Ok(())
}

#[test]
fn one_folder_has_one_host_and_one_room() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    for _ in 0..3 {
        let second = Host::start(&party.folder(), local(0));
        assert!(matches!(second.err(), Some(RoomError::InUse)));
    }
    let before = fs::read(party.folder().join("room.json"))?;
    let setup = Setup {
        id: Uuid::new_v4(),
        name: "Another".into(),
        project: ProjectSnapshot::default(),
        flames: vec![],
        owner: "Mallory".into(),
        key: Key::generate().ok_or("random")?,
        files: vec![],
    };
    let created = create(&party.folder(), setup);
    assert!(matches!(created.err(), Some(RoomError::InUse)));
    assert_eq!(fs::read(party.folder().join("room.json"))?, before);
    // The first host did not suffer, and its end makes the folder free.
    owner.paint(ids[0], [1., 0., 0.])?;
    wait("an edit", &mut [&mut owner], |f| f[0].settled())?;
    party.close()?;
    // Neither does a host that could not listen keep it.
    let taken = TcpListener::bind(local(0))?;
    let failed = Host::start(&party.folder(), taken.local_addr()?).err();
    assert!(matches!(failed, Some(RoomError::Io(_))), "{failed:?}");
    party.reopen()
}

/// Send an edit and wait until the room has read it. Returns how often it became part of the
/// project since this person entered.
fn repeat(visitor: &mut Visitor, edit: &Edit) -> Outcome<usize> {
    visitor.say(&Request::Submit(edit.clone()))?;
    visitor.news()?;
    let refused = |e: &Event| matches!(e, Event::Refused { .. });
    assert!(!visitor.events.iter().any(refused));
    let commit = |e: &&Event| matches!(e, Event::Commit(c) if c.edit.id == edit.id);
    Ok(visitor.events.iter().filter(commit).count())
}

#[test]
fn an_edit_that_is_sent_again_counts_once_even_after_a_restart() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let own = Key::generate().ok_or("random")?;
    let before = owner.object(ids[0])?.clone();
    let mut after = before.clone();
    after.transform.translation[0] = 50.;
    let edit = Edit::new(vec![Change::Object {
        scene: "Ana".into(),
        id: ids[0],
        before: Some(Box::new(before)),
        after: Some(Box::new(after)),
    }]);
    let address = party.address.clone();
    // The connection ends right after the edit, before any answer.
    let deniz = Visitor::enter(&address, &invite.key, Some(&own), "Deniz")?;
    deniz.say(&Request::Submit(edit.clone()))?;
    drop(deniz);
    wait("the edit", &mut [&mut owner], |f| {
        let there = f[0].object(ids[0]);
        there.is_ok_and(|o| o.transform.translation[0] == 50.)
    })?;
    // Somebody continues from there and later returns to the first place, so the old edit
    // would fit again.
    owner.shift(ids[0], 60.)?;
    owner.shift(ids[0], 0.)?;
    wait("the owner", &mut [&mut owner], |f| f[0].settled())?;
    let mut deniz = Visitor::enter(&address, &own, None, "Deniz")?;
    assert_eq!(repeat(&mut deniz, &edit)?, 0);
    assert_eq!(repeat(&mut deniz, &edit)?, 0);
    let known = owner.seat.ticket().replica.resume().ok_or("resume")?;
    assert_eq!(known.seq, 3);
    party.close()?;
    party.reopen()?;
    // This time with the position from before the edit, as after a lost answer.
    let resume = Resume {
        epoch: known.epoch,
        seq: 0,
        waiting: vec![edit.id],
    };
    let mut deniz = Visitor::resume(&address, &own, resume, project)?;
    assert_eq!(repeat(&mut deniz, &edit)?, 1);
    // Without any history the room names the edits that are part of the project.
    let resume = Resume {
        epoch: Uuid::new_v4(),
        seq: 0,
        waiting: vec![Uuid::new_v4(), edit.id],
    };
    let deniz = Visitor::resume(&address, &own, resume, ProjectSnapshot::default())?;
    let settled = deniz.events.iter().find_map(|e| match e {
        Event::Snapshot { settled, .. } => Some(settled.clone()),
        _ => None,
    });
    assert_eq!(settled, Some(vec![edit.id]));
    let commits = journal(&party.folder())?;
    let same = commits.iter().filter(|c| c.edit.id == edit.id);
    assert_eq!((same.count(), commits.len()), (1, 3));
    let (ticket, folder) = owner.leave();
    let owner = come_back(ticket, folder)?;
    assert_eq!(owner.object(ids[0])?.transform.translation[0], 0.);
    Ok(())
}

#[test]
fn an_editor_that_crashed_before_the_answer_does_not_repeat_its_edit() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    deniz.paint(ids[0], [1., 0., 0.])?;
    // The last thing on the disk of Deniz is the edit without an answer.
    let ticket = moved(deniz.seat.ticket(), party.address.port)?;
    assert_eq!(ticket.replica.waiting(), 1);
    wait("the edit", &mut [&mut owner], |f| {
        f[0].object(ids[0]).is_ok_and(|o| o.color == [1., 0., 0.])
    })?;
    owner.paint(ids[0], [0., 0., 1.])?;
    wait("the owner", &mut [&mut owner], |f| f[0].settled())?;
    drop(deniz);
    party.close()?;
    let (own, folder) = owner.leave();
    party.reopen()?;
    let mut owner = come_back(own, folder)?;
    let mut deniz = come_back(ticket, party.dir.path().join("Deniz again"))?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(deniz.object(ids[0])?.color, [0., 0., 1.]);
    let refused = |n: &News| matches!(n, News::Refused { .. });
    assert!(!deniz.news.iter().any(refused));
    assert_eq!(journal(&party.folder())?.len(), 2);
    Ok(())
}

#[test]
fn closing_in_the_middle_of_a_checkpoint_keeps_the_newest_state() -> Outcome {
    // Large enough that saving takes a moment.
    let (project, ids) = sample(15_000)?;
    let mut party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (next, id) = (party.folder().join("room.next"), ids[0]);
    // The owner works all the time, so there is always something newer than the checkpoint.
    let work = thread::spawn(move || {
        let mut refused = vec![];
        for n in 1.. {
            let color = [0., n as f32 / 100_000., 1.];
            let Ok(change) = boss.painted(id, color) else {
                break;
            };
            match boss.attempt(vec![change]) {
                Ok(None) => {}
                Ok(Some(why)) => refused.push(why),
                // The room is closed.
                Err(_) => break,
            }
        }
        (boss, refused)
    });
    let end = Instant::now() + PATIENCE;
    while !next.exists() {
        assert!(Instant::now() < end, "no checkpoint");
        thread::sleep(Duration::from_micros(200));
    }
    party.close()?;
    let (mut boss, refused) = work.join().map_err(|_| "the owner failed")?;
    assert_eq!(refused, []);
    assert_eq!(boss.end()?, Some(Denial::Closed));
    assert!(!next.exists());
    let commits = journal(&party.folder())?;
    let seen = boss.events.iter().filter(|e| matches!(e, Event::Commit(_)));
    assert_eq!(seen.count(), commits.len());
    let room = saved(&party.folder(), "room.json")?;
    assert_eq!(room["seq"], commits.len());
    let object: SceneEntity =
        serde_json::from_value(room["project"]["entities"][id.to_string()].clone())?;
    assert_eq!(object, *boss.object(id)?);
    Ok(())
}

#[test]
fn the_end_of_a_room_does_not_wait_for_people_who_do_not_read() -> Outcome {
    let (project, ids) = sample(12_000)?;
    let mut party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (first, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let me = first.me;
    drop(first);
    let is = |event: &Event, online| match event {
        Event::People(people) => people.iter().any(|p| p.id == me && p.online == online),
        _ => false,
    };
    boss.until("goodbye", |e| is(e, false))?;
    // One person is stuck in the middle of a large project, another one never says a word
    // after the handshake, and a third one only opened a connection.
    let deaf = Visitor::knock(&party.address, &own)?;
    deaf.deafen(true);
    deaf.say(&hello("Deniz", None))?;
    boss.until("the return", |e| is(e, true))?;
    let silent = Visitor::knock(&party.address, &own)?;
    let stranger = TcpStream::connect(local(party.address.port))?;
    assert_eq!(boss.attempt(vec![boss.painted(ids[0], RED)?])?, None);
    let began = Instant::now();
    party.close()?;
    let time = began.elapsed();
    assert!(time < Duration::from_secs(10), "the end took {time:?}");
    // Everybody who reads knows the reason, and the port is free again.
    assert_eq!(boss.end()?, Some(Denial::Closed));
    party.reopen()?;
    let again = Visitor::enter(&party.address, &own, None, "Deniz")?;
    assert_eq!(again.object(ids[0])?.color, RED);
    drop((deaf, silent, stranger));
    Ok(())
}

#[test]
fn a_room_that_cannot_save_its_last_state_says_so() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    owner.paint(ids[0], RED)?;
    wait("an edit", &mut [&mut owner], |f| f[0].settled())?;
    // Nothing can replace a folder, just as nothing fits on a full disk.
    let obstacle = party.folder().join("room.next");
    fs::create_dir(&obstacle)?;
    let host = party.host.take().ok_or("host")?;
    assert!(host.close().is_err());
    fs::remove_dir(&obstacle)?;
    // The journal has everything, so nothing is lost.
    party.reopen()?;
    owner.seat.hurry();
    wait("the owner to return", &mut [&mut owner], |f| f[0].settled())?;
    assert_eq!(owner.object(ids[0])?.color, RED);
    let again = boss(&party)?;
    assert_eq!(again.object(ids[0])?.color, RED);
    party.close()
}

fn welcome(visitor: &Visitor) -> Outcome<&Welcome> {
    let welcome = visitor.events.iter().find_map(|e| match e {
        Event::Welcome(welcome) => Some(&**welcome),
        _ => None,
    });
    welcome.ok_or_else(|| "no welcome".into())
}

#[test]
fn every_decision_of_the_owner_is_on_disk_before_anyone_hears_about_it() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (deniz, deniz_key) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (ece, ece_key) = guest(&party, &mut boss, Role::Viewer, "Ece")?;

    let invite = boss.invite(Role::Editor, 3)?;
    let new = Key::generate().ok_or("random")?;
    let (_host, address) = after_a_crash(&party, "an invitation")?;
    let guest = Visitor::enter(&address, &invite, Some(&new), "New")?;
    assert_eq!(guest.person(guest.me)?.role, Role::Editor);

    let (person, role) = (ece.me, Role::Editor);
    boss.say(&Request::Role { person, role })?;
    boss.news()?;
    let (_host, address) = after_a_crash(&party, "another role")?;
    let back = Visitor::enter(&address, &ece_key, None, "Ece")?;
    assert_eq!(back.me, ece.me);
    assert_eq!(back.person(back.me)?.role, Role::Editor);

    boss.say(&Request::Remove(deniz.me))?;
    boss.news()?;
    let (_host, address) = after_a_crash(&party, "a removal")?;
    let mut back = Visitor::hello(&address, &deniz_key, None, "Deniz")?;
    assert_eq!(back.end()?, Some(Denial::Removed));

    boss.say(&Request::Revoke(invite.id))?;
    boss.news()?;
    let (_host, address) = after_a_crash(&party, "a withdrawn invitation")?;
    let mut late = Visitor::hello(&address, &invite, Some(&new), "New")?;
    assert_eq!(late.end()?, Some(Denial::Revoked));

    boss.say(&Request::OpenPreviews(true))?;
    boss.news()?;
    let (_host, address) = after_a_crash(&party, "open previews")?;
    let back = Visitor::enter(&address, &ece_key, None, "Ece")?;
    assert!(welcome(&back)?.open_previews);

    // The sender forgets a file as soon as the room has it.
    let content = b"glTF of a small hut".repeat(50);
    let info = FileInfo {
        id: EntityUid::generate(),
        digest: Sha256::digest(&content).into(),
        size: content.len() as u64,
        kind: FileKind::Model,
    };
    boss.say(&Request::Offer(info))?;
    boss.until("request", |e| matches!(e, Event::Want { .. }))?;
    boss.send_file(info.digest, 0, content.clone());
    boss.until("receipt", |e| *e == Event::Stored(info))?;
    let (_host, address) = after_a_crash(&party, "a file")?;
    let mut back = Visitor::enter(&address, &ece_key, None, "Ece")?;
    assert_eq!(welcome(&back)?.files, [info]);
    let (digest, offset) = (info.digest, 0);
    back.say(&Request::Fetch { digest, offset })?;
    let end = Instant::now() + PATIENCE;
    while !back.heard.contains(&content) {
        assert!(Instant::now() < end, "the file did not arrive");
        back.listen()?;
    }
    Ok(())
}

#[test]
fn a_decision_that_could_not_be_saved_is_saved_later() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let obstacle = party.folder().join("people.next");
    fs::create_dir(&obstacle)?;
    // A full disk is no reason to keep someone inside.
    boss.say(&Request::Remove(deniz.me))?;
    assert_eq!(deniz.end()?, Some(Denial::Removed));
    let mut back = Visitor::hello(&party.address, &own, None, "Deniz")?;
    assert_eq!(back.end()?, Some(Denial::Removed));
    fs::remove_dir(&obstacle)?;
    let end = Instant::now() + PATIENCE;
    for attempt in 0.. {
        assert!(Instant::now() < end, "the removal is not on disk");
        let (_host, address) = after_a_crash(&party, &format!("attempt {attempt}"))?;
        let mut back = Visitor::hello(&address, &own, None, "Deniz")?;
        back.until("answer", |e| {
            matches!(e, Event::Denied(_) | Event::Live { .. })
        })?;
        if back.events.contains(&Event::Denied(Denial::Removed)) {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

#[test]
fn a_long_journal_becomes_shorter_and_loses_nothing() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    for n in 1..=5 {
        owner.shift(ids[0], n as f32 * 10.)?;
    }
    wait("five edits", &mut [&mut owner], |f| f[0].settled())?;
    party.close()?;
    // A real room needs days for a journal of this length. Spaces count the same.
    let path = party.folder().join("journal.jsonl");
    let mut long = String::new();
    for line in fs::read_to_string(&path)?.lines() {
        long.push_str(line);
        long.push_str(&" ".repeat(14 << 20));
        long.push('\n');
    }
    fs::write(&path, &long)?;
    let before = long.len() as u64;
    assert!(before > 64 << 20);
    drop(long);
    party.reopen()?;
    owner.seat.hurry();
    owner.shift(ids[1], 77.)?;
    wait("another edit", &mut [&mut owner], |f| f[0].settled())?;
    let length = || fs::metadata(&path).map_or(0, |data| data.len());
    assert!(length() > before);
    wait("a shorter journal", &mut [&mut owner], |_| {
        length() < before / 2
    })?;
    let places = |visitor: &Visitor| -> Outcome<Vec<f32>> {
        let mut places = vec![];
        for id in &ids {
            places.push(visitor.object(*id)?.transform.translation[0]);
        }
        Ok(places)
    };
    let (_host, address) = after_a_crash(&party, "a shorter journal")?;
    let again = Visitor::enter(&address, &party.owner_key, None, "Samet")?;
    assert_eq!(places(&again)?, [50., 77.]);
    // Edits from now on end up behind the part that is left.
    owner.shift(ids[1], 78.)?;
    wait("one more edit", &mut [&mut owner], |f| f[0].settled())?;
    let (_host, address) = after_a_crash(&party, "one more edit")?;
    let again = Visitor::enter(&address, &party.owner_key, None, "Samet")?;
    assert_eq!(places(&again)?, [50., 78.]);
    Ok(())
}

/// Another program holds the journal for a moment, for example a backup. Only Windows keeps
/// everybody else from writing meanwhile. For the room this is the same as a full disk.
#[cfg(windows)]
#[test]
fn an_edit_that_cannot_be_saved_is_refused_and_the_next_one_counts() -> Outcome {
    use crate::support::visitor::BLUE;
    use rengine_collab::change::Refusal;
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    deniz.paint(ids[0], RED)?;
    agree(&mut [&mut owner, &mut deniz])?;
    let journal = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(party.folder().join("journal.jsonl"))?;
    for _ in 0..3 {
        journal.lock()?;
        deniz.news.clear();
        owner.news.clear();
        deniz.paint(ids[1], RED)?;
        wait("the refusal", &mut [&mut owner, &mut deniz], |f| {
            f[1].news.iter().any(|n| {
                let why = Refusal::Storage;
                matches!(n, News::Refused { why: reason, .. } if *reason == why)
            })
        })?;
        agree(&mut [&mut owner, &mut deniz])?;
        assert_eq!(owner.object(ids[1])?.color, [0.5; 3]);
        // Nobody else saw an edit that a restart would have taken away.
        let changed = |n: &News| matches!(n, News::Changed { .. });
        assert!(!owner.news.iter().any(changed));
        journal.unlock()?;
    }
    deniz.paint(ids[1], BLUE)?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[1])?.color, BLUE);
    let (_host, address) = after_a_crash(&party, "the disk back")?;
    let again = Visitor::enter(&address, &party.owner_key, None, "Samet")?;
    assert_eq!(again.object(ids[0])?.color, RED);
    assert_eq!(again.object(ids[1])?.color, BLUE);
    Ok(())
}

/// The program, which ends together with the test.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rengine_server"));
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn ask(args: &[&str]) -> Outcome<Output> {
    Ok(program().args(args).output()?)
}

/// Open a room with the program. Returns the port it names.
fn run(room: &str, port: u16) -> Outcome<(Program, u16)> {
    let mut command = program();
    command.args(["run", room, "--port", &port.to_string()]);
    let mut program = Program(command.spawn()?);
    let out = program.0.stdout.take().ok_or("output")?;
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line)?;
    let (_, port) = line
        .trim_end_matches(['.', '\r', '\n'])
        .rsplit_once(':')
        .ok_or_else(|| format!("another answer: {line:?}"))?;
    let port = port.parse()?;
    assert!(line.contains(&format!("127.0.0.1:{port}")), "{line}");
    Ok((program, port))
}

/// Project folder as the editor saves it, with one generated model.
fn saved_project(folder: &Path) -> Outcome<(ProjectSnapshot, EntityUid, Vec<u8>)> {
    let (mut project, _) = sample(2)?;
    let model = EntityUid::generate();
    let mut data = cube("Fox", 7.);
    data.shape = Shape::Mesh(model);
    let entity = EntityUid::generate();
    project.edit(&[SceneOp::SpawnEntity { entity, data }])?;
    let bytes: Vec<u8> = (0..300_000_u32).map(|n| (n * 13 % 253) as u8).collect();
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    let mut document = serde_json::to_value(&project)?;
    let fields = document.as_object_mut().ok_or("document")?;
    fields.insert("version".into(), 1.into());
    fields.insert("id".into(), serde_json::to_value(Uuid::new_v4())?);
    fields.insert("name".into(), "Tilki Ormanı".into());
    fields.insert("flames".into(), serde_json::to_value([entity])?);
    let asset = serde_json::json!({ model.to_string(): { "digest": digest, "character": true } });
    fields.insert("assets".into(), asset);
    fs::create_dir_all(folder.join("assets"))?;
    fs::write(folder.join("assets").join(format!("{model}.glb")), &bytes)?;
    fs::write(
        folder.join("scene.json"),
        serde_json::to_vec_pretty(&document)?,
    )?;
    Ok((project, entity, bytes))
}

/// The package asks every program for its version before it takes it.
#[test]
fn the_program_names_its_version_and_ends() -> Outcome {
    let answer = ask(&["--version"])?;
    assert!(answer.status.success());
    let text = String::from_utf8(answer.stdout)?;
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    Ok(())
}

#[test]
fn the_program_makes_a_room_from_a_saved_project_and_survives_a_crash() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (folder, room) = (dir.path().join("My game"), dir.path().join("room"));
    let (project, fox, model) = saved_project(&folder)?;
    let before = all_bytes(&folder)?;
    let [room, saved] = [&room, &folder].map(|p| p.to_string_lossy().into_owned());
    let made = ask(&["new", &room, &saved, "--owner", "Samet"])?;
    assert!(made.status.success(), "{made:?}");
    let link = String::from_utf8(made.stdout)?;
    let invite = Invite::parse(&link)?;
    assert_eq!(invite.address.hosts, ["127.0.0.1"]);
    assert_eq!(invite.address.port, rengine_server::PORT);
    // A second room must not replace the first one.
    assert!(!ask(&["new", &room, &saved])?.status.success());
    assert_eq!(all_bytes(&folder)?, before);

    let (program, port) = run(&room, 0)?;
    let second = ask(&["run", &room, "--port", "0"])?;
    assert_eq!(second.status.code(), Some(1));
    assert!(String::from_utf8(second.stderr)?.contains("already open"));
    let mut ticket = Ticket::new(invite, "Samet".into()).ok_or("random")?;
    ticket.address.port = port;
    let mut owner = Friend::enter(ticket, dir.path().join("owner"))?;
    wait("the owner", &mut [&mut owner], |f| f[0].live())?;
    assert_eq!(owner.seat.role(), Role::Owner);
    assert_eq!(owner.seat.people().len(), 1);
    assert_eq!(owner.seat.ticket().title, "Tilki Ormanı");
    assert_eq!(owner.seat.flames(), [fox]);
    assert!(owner.project.same_content(&project));
    let [file] = owner.seat.files() else {
        return Err("one file".into());
    };
    let file = *file;
    owner.seat.fetch(file);
    wait("the model", &mut [&mut owner], |f| {
        f[0].news.contains(&News::Ready(file.digest))
    })?;
    assert!(fs::read(owner.folder.join(hex(&file.digest)))? == model);

    owner.paint(fox, [1., 0., 0.])?;
    wait("an edit", &mut [&mut owner], |f| f[0].settled())?;
    drop(program);
    wait("the crash", &mut [&mut owner], |f| {
        matches!(f[0].seat.phase(), Phase::Away(_))
    })?;
    owner.shift(fox, 70.)?;
    let (_program, again) = run(&room, port)?;
    assert_eq!(again, port);
    owner.seat.hurry();
    wait("the owner to return", &mut [&mut owner], |f| f[0].settled())?;
    let object = owner.object(fox)?;
    assert_eq!(object.color, [1., 0., 0.]);
    assert_eq!(object.transform.translation[0], 70.);
    let refused = |n: &News| matches!(n, News::Refused { .. });
    assert!(!owner.news.iter().any(refused));
    Ok(())
}

#[test]
fn wrong_arguments_end_with_a_reason_and_leave_nothing_behind() -> Outcome {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("game");
    saved_project(&folder)?;
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let (saved, room, missing) = (path("game"), path("room"), path("nowhere"));
    let broken = path("broken");
    fs::create_dir(&broken)?;
    fs::write(Path::new(&broken).join("scene.json"), "{\"revision\":")?;
    let cases: [(&[&str], &str); 13] = [
        (&["new"], "Name the room folder and the project folder."),
        (
            &["new", &room],
            "Name the room folder and the project folder.",
        ),
        (&["new", &room, &saved, "more"], "Name the room folder"),
        (&["new", &room, &saved, "--owner"], "--owner needs a value."),
        (&["new", &room, &saved, "--owner", " "], "readable name"),
        (&["new", &room, &saved, "--host", "a b"], "host names"),
        (&["new", &room, &saved, "--port", "70000"], ""),
        (
            &["new", &room, &saved, "--colour", "red"],
            "Unknown option --colour.",
        ),
        (&["new", &room, &missing], ""),
        (&["new", &room, &broken], "damaged"),
        (&["run"], "Name the room folder."),
        (&["run", &missing, "--port", "0"], ""),
        (&["run", &room, "--listen", "everywhere"], ""),
    ];
    for (args, reason) in cases {
        let answer = ask(args)?;
        assert_eq!(answer.status.code(), Some(1), "{args:?}");
        assert!(answer.stdout.is_empty(), "{args:?}");
        let text = String::from_utf8(answer.stderr)?;
        assert!(
            text.contains(reason) && text.trim().len() > 5,
            "{args:?}: {text}"
        );
        assert!(!Path::new(&room).exists(), "{args:?}");
        assert!(!Path::new(&missing).exists(), "{args:?}");
    }
    // Without a command the program explains itself.
    for args in [&[][..], &["help"]] {
        let help = ask(args)?;
        assert!(help.status.success());
        let text = String::from_utf8(help.stdout)?;
        assert!(text.contains("rengine_server new") && text.contains("rengine_server run"));
    }
    // A port that is taken is an error, not a silent change.
    let made = ask(&["new", &room, &saved])?;
    assert!(made.status.success());
    let taken = TcpListener::bind(local(0))?;
    let port = taken.local_addr()?.port().to_string();
    let began = Instant::now();
    let answer = ask(&["run", &room, "--port", &port])?;
    assert_eq!(answer.status.code(), Some(1));
    assert!(began.elapsed() < Duration::from_secs(10));
    Ok(())
}

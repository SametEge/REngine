//! Limits of a room: people, invitations, the size of an edit and of the project, large
//! conflicts and proposals. Whatever one person sends, the others keep working.

mod support;

use std::{
    thread,
    time::{Duration, Instant, SystemTime},
};

use rengine_collab::{
    change::{Change, Clash, Conflict, Edit, Refusal, Target},
    message::{
        Denial, Event, Key, MAX_CONFLICTS, MAX_EDIT, MAX_HELD, MAX_INVITES, MAX_MESSAGE,
        MAX_MOVING, MAX_ONLINE, MAX_PEOPLE, MAX_PREVIEW, MAX_PREVIEW_BYTES, MAX_RESOURCES,
        MAX_SELECTION, MAX_VIEWER_MESSAGE, Presence, Request, Role,
    },
    seat::Phase,
    wire::WireError,
};
use rengine_core::{
    EntityUid, Kind, Lighting, ProjectSnapshot, Resource, SceneEntity, SceneOp, Shape,
};
use support::{
    Network, Outcome, Party, agree, cube, sample,
    visitor::{self, BLUE, RED, Visitor, change, guest, looking, refused},
    wait,
};
use uuid::Uuid;

/// Largest project file that an editor saves and opens.
const PROJECT_FILE: usize = 16 << 20;
/// Longest wait for something large. These tests run without optimization.
const LARGE: Duration = Duration::from_secs(60);

fn spawn(data: SceneEntity) -> Change {
    Change::Object {
        scene: "Ana".into(),
        id: EntityUid::generate(),
        before: None,
        after: Some(Box::new(data)),
    }
}

/// Object with a model.
fn fox(model: EntityUid) -> SceneEntity {
    SceneEntity {
        shape: Shape::Mesh(model),
        ..cube("Fox", 1.)
    }
}

/// Entry of the file catalog that nobody uses yet.
fn listed(id: EntityUid, kind: Kind, name: &str) -> Change {
    let entry = Resource {
        source: EntityUid::generate(),
        digest: [7; 32],
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    };
    Change::Resource {
        id,
        before: None,
        after: Some(entry),
    }
}

/// One change for every object.
fn every(project: &ProjectSnapshot, with: impl Fn(&mut SceneEntity)) -> Vec<Change> {
    let objects = project.entities().iter();
    objects
        .map(|(id, data)| {
            let mut data = data.clone();
            with(&mut data);
            change(project, *id, data)
        })
        .collect()
}

/// Enter with an invitation as someone new.
fn newcomer(party: &Party, invite: &Key, name: &str) -> Outcome<(Visitor, Key)> {
    let own = Key::generate().ok_or("random")?;
    let visitor = Visitor::enter(&party.address, invite, Some(&own), name)?;
    Ok((visitor, own))
}

#[test]
fn the_owner_always_finds_a_place() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let invite = boss.invite(Role::Viewer, MAX_ONLINE as u8)?;
    // The connection of the owner breaks, and meanwhile the friends fill the room.
    let owner = boss.me;
    drop(boss);
    let mut inside = vec![];
    for n in 1..MAX_ONLINE {
        inside.push(newcomer(&party, &invite, &format!("Guest {n}"))?);
    }
    let own = Key::generate().ok_or("random")?;
    let late = || Visitor::hello(&party.address, &invite, Some(&own), "Late");
    let mut refused = late()?;
    assert_eq!(refused.end()?, Some(Denial::Full));
    assert!(refused.learned_nothing());
    let mut boss = visitor::boss(&party)?;
    assert_eq!(boss.me, owner);
    let online =
        |people: &[rengine_collab::message::Person]| people.iter().filter(|p| p.online).count();
    assert_eq!(online(&boss.people), MAX_ONLINE);
    assert!(boss.people.iter().all(|p| p.name != "Late"));
    assert_eq!(late()?.end()?, Some(Denial::Full));
    // Someone inside can come again, for example before the room noticed that their old
    // connection is lost. The new one takes the place of the old one.
    let (mut old, own_key) = inside.remove(3);
    let new = Visitor::enter(&party.address, &own_key, None, "Guest 4")?;
    assert_eq!(new.me, old.me);
    assert_eq!(old.end()?, Some(Denial::Replaced));
    inside.push((new, own_key));
    assert_eq!(late()?.end()?, Some(Denial::Full));

    // The link still works for the last person as soon as there is a place.
    let (leaves, _) = inside.pop().ok_or("guest")?;
    leaves.say(&Request::Leave)?;
    boss.until(
        "the goodbye",
        |e| matches!(e, Event::People(people) if online(people) < MAX_ONLINE),
    )?;
    let last = Visitor::enter(&party.address, &invite, Some(&own), "Late")?;
    assert_eq!(last.person(last.me)?.name, "Late");
    // Everybody else is still there.
    for (guest, _) in &mut inside {
        guest.news()?;
    }
    Ok(())
}

#[test]
fn someone_who_lost_the_connection_waits_for_a_place_in_a_full_room() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut invite = party.invite(&mut owner, Role::Editor, MAX_ONLINE as u8)?;
    let key = invite.key.clone();
    invite.address.port = network.port;
    let mut deniz = party.join(&invite, "Deniz")?;
    network.down(true);
    wait("the loss", &mut [&mut owner, &mut deniz], |f| {
        !f[1].live() && f[0].person("Deniz").is_ok_and(|p| !p.online)
    })?;
    let mut others = vec![];
    for n in 1..MAX_ONLINE {
        others.push(newcomer(&party, &key, &format!("Guest {n}"))?);
        owner.frame();
    }
    deniz.paint(ids[0], RED)?;
    network.down(false);
    deniz.seat.hurry();
    wait("an answer", &mut [&mut owner, &mut deniz], |f| {
        assert!(!matches!(f[1].seat.phase(), Phase::Ended(_)));
        f[1].seat.phase() == Phase::Away(WireError::Busy)
    })?;
    // The next attempts follow by themselves, and nothing is lost in the meantime.
    let end = Instant::now() + Duration::from_secs(2);
    wait("some attempts", &mut [&mut owner, &mut deniz], |f| {
        assert!(!f[1].live() && f[1].seat.waiting() == 1);
        Instant::now() > end
    })?;
    let (leaves, _) = others.pop().ok_or("guest")?;
    leaves.say(&Request::Leave)?;
    wait("a place", &mut [&mut owner, &mut deniz], |f| f[1].settled())?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.color, RED);
    Ok(())
}

#[test]
fn a_room_remembers_a_limited_number_of_people() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let mut invite = boss.invite(Role::Viewer, MAX_ONLINE as u8)?;
    let mut known = vec![];
    while known.len() + 1 < MAX_PEOPLE {
        if known.len() % MAX_ONLINE == 0 && !known.is_empty() {
            invite = boss.invite(Role::Viewer, MAX_ONLINE as u8)?;
        }
        let (visitor, own) = newcomer(&party, &invite, "Guest")?;
        known.push((visitor.me, own));
        drop(visitor);
        boss.news()?;
    }
    let invite = boss.invite(Role::Viewer, 1)?;
    let own = Key::generate().ok_or("random")?;
    let mut late = Visitor::hello(&party.address, &invite, Some(&own), "Late")?;
    assert_eq!(late.end()?, Some(Denial::Full));
    // Everybody who was there before can come back.
    let (first, key) = &known[0];
    let back = Visitor::enter(&party.address, key, None, "Guest")?;
    assert_eq!(back.me, *first);
    // The owner decides who makes room for someone new.
    boss.say(&Request::Remove(known[1].0))?;
    boss.news()?;
    let late = Visitor::enter(&party.address, &invite, Some(&own), "Late")?;
    assert_eq!(late.people.len(), MAX_PEOPLE);
    Ok(())
}

#[test]
fn old_invitations_make_room_for_new_ones() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let mut keys = vec![];
    for _ in 0..MAX_INVITES {
        keys.push(boss.invite(Role::Viewer, 1)?);
    }
    let known = |boss: &Visitor| -> Vec<_> {
        let list = boss.invitations();
        list.into_iter().map(|i| i.key).collect()
    };
    assert_eq!(known(&boss), keys);
    // One that nobody can use anymore goes first, and then the oldest one.
    boss.say(&Request::Revoke(keys[9].id))?;
    keys.push(boss.invite(Role::Viewer, 1)?);
    keys.remove(9);
    assert_eq!(known(&boss), keys);
    keys.push(boss.invite(Role::Viewer, 1)?);
    let oldest = keys.remove(0);
    assert_eq!(known(&boss), keys);
    let answer = Visitor::knock(&party.address, &oldest).err();
    assert_eq!(answer, Some(WireError::UnknownKey));
    newcomer(&party, &keys[0], "Guest")?;
    Ok(())
}

#[test]
fn an_invitation_never_works_forever() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let role = Role::Viewer;
    for (hours, uses, longest, most) in
        [(0, 0, 1, 1), (5, 3, 5, 3), (u32::MAX, u8::MAX, 30 * 24, 16)]
    {
        boss.say(&Request::Invite { role, hours, uses })?;
        boss.until("invitation", |e| matches!(e, Event::Invitations(_)))?;
        let invitations = boss.invitations();
        let new = invitations.last().ok_or("invitation")?;
        assert_eq!(new.uses, most);
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        let left = new.expires.checked_sub(now.as_secs()).ok_or("expired")?;
        let end: u64 = longest * 3600;
        assert!((end - 60..=end).contains(&left), "{left} s of {end} s");
    }
    Ok(())
}

/// Edit of a color whose message has an exact length. The state that its author claims to
/// have seen makes it that long, and the room cannot know what they saw.
fn long(
    visitor: &Visitor,
    id: EntityUid,
    color: [f32; 3],
    length: usize,
) -> Outcome<(Uuid, Vec<u8>)> {
    let mut edit = Edit::new(vec![visitor.painted(id, color)?]);
    let short = serde_json::to_vec(&Request::Submit(edit.clone()))?.len();
    let more = length.checked_sub(short).ok_or("length")?;
    if let [
        Change::Object {
            before: Some(before),
            ..
        },
    ] = &mut edit.changes[..]
    {
        before.name.push_str(&"x".repeat(more));
    }
    let id = edit.id;
    let text = serde_json::to_vec(&Request::Submit(edit))?;
    assert_eq!(text.len(), length);
    Ok((id, text))
}

#[test]
fn an_edit_that_would_not_fit_for_the_others_is_refused() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let (mut deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    boss.patience = LARGE;
    deniz.patience = LARGE;
    // The room adds a number and the author before it passes an edit on. A message above the
    // limit would throw everybody out, and again after each return.
    for length in [MAX_MESSAGE, MAX_EDIT + 1] {
        let (edit, text) = long(&deniz, ids[0], RED, length)?;
        deniz.text(text);
        let answer = deniz.until("decision", |e| match e {
            Event::Commit(commit) => commit.edit.id == edit,
            Event::Refused { id, .. } => *id == edit,
            _ => false,
        })?;
        let refused = matches!(
            answer,
            Event::Refused {
                why: Refusal::Limit,
                ..
            }
        );
        assert!(refused, "{length} bytes");
    }
    // The longest edit that everybody can still receive.
    let (edit, text) = long(&deniz, ids[0], BLUE, MAX_EDIT)?;
    deniz.text(text);
    for person in [&mut deniz, &mut boss] {
        person.until(
            "the edit",
            |e| matches!(e, Event::Commit(commit) if commit.edit.id == edit),
        )?;
        assert_eq!(person.object(ids[0])?.color, BLUE);
        // Nobody lost the connection.
        person.news()?;
    }
    // It is longer than everything that the room remembers for people who come back.
    party.close()?;
    party.reopen()?;
    let mut again = Visitor::enter(&party.address, &own, None, "Deniz")?;
    assert_eq!(again.object(ids[0])?.color, BLUE);
    assert_eq!(again.attempt(vec![again.painted(ids[0], RED)?])?, None);
    Ok(())
}

#[test]
fn only_people_who_edit_may_send_long_messages() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let (mut deniz, own) = guest(&party, &mut boss, Role::Viewer, "Deniz")?;
    let person = deniz.me;
    let read_only = |visitor: &mut Visitor, color, length| -> Outcome {
        let (edit, text) = long(visitor, ids[0], color, length)?;
        visitor.text(text);
        let news = visitor.news()?;
        assert_eq!(refused(&news, edit), Some(&Refusal::ReadOnly));
        Ok(())
    };
    read_only(&mut deniz, RED, MAX_VIEWER_MESSAGE)?;
    let (_, text) = long(&deniz, ids[0], RED, MAX_VIEWER_MESSAGE + 1)?;
    deniz.text(text);
    assert_eq!(deniz.end()?, Some(Denial::Rejected));

    // A new role counts at once, and no visit has to start again for it.
    let mut deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
    let role = Role::Editor;
    boss.say(&Request::Role { person, role })?;
    boss.news()?;
    let (edit, text) = long(&deniz, ids[0], RED, 1 << 20)?;
    deniz.text(text);
    assert_eq!(refused(&deniz.news()?, edit), None);
    assert_eq!(deniz.object(ids[0])?.color, RED);
    // Someone who does not know yet that the owner took the role back did nothing wrong.
    let role = Role::Viewer;
    boss.say(&Request::Role { person, role })?;
    boss.news()?;
    read_only(&mut deniz, BLUE, 1 << 20)?;
    assert_eq!(boss.object(ids[0])?.color, RED);
    drop(deniz);
    let mut deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
    let (_, text) = long(&deniz, ids[0], BLUE, MAX_VIEWER_MESSAGE + 1)?;
    deniz.text(text);
    assert_eq!(deniz.end()?, Some(Denial::Rejected));
    Ok(())
}

#[test]
fn too_much_of_anything_ends_only_the_connection_of_its_sender() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let (first, own) = guest(&party, &mut boss, Role::Editor, "Mallory")?;
    drop(first);
    let ids = |count: usize| -> Vec<_> { (0..count).map(|_| EntityUid::generate()).collect() };
    let place = cube("Cube", 1.).transform;
    let moving = |count| ids(count).into_iter().map(|id| (id, place)).collect();
    let picture = |with: &dyn Fn(&mut Presence)| {
        let mut picture = looking();
        with(&mut picture);
        Request::Presence(picture)
    };
    let mut nowhere = place;
    nowhere.rotation = [0.; 4];
    let bad = [
        ("held objects", Request::Hold(ids(MAX_HELD + 1))),
        (
            "selected objects",
            picture(&|p| p.selection = ids(MAX_SELECTION + 1)),
        ),
        (
            "moving objects",
            picture(&|p| p.moving = moving(MAX_MOVING + 1)),
        ),
        ("a distance", picture(&|p| p.eye[1] = 1e9)),
        ("a cursor", picture(&|p| p.cursor = Some([0., 0., -1e9]))),
        (
            "no direction",
            picture(&|p| p.moving = vec![(EntityUid::generate(), nowhere)]),
        ),
        ("a scene name", picture(&|p| p.scene = "x".repeat(49))),
        ("a subject", picture(&|p| p.subject = Some("x".repeat(65)))),
        (
            "a hidden sign",
            picture(&|p| p.subject = Some("Hut\u{202e}tuH".into())),
        ),
    ];
    let shown = |e: &Event| match e {
        Event::Presence { seen, .. } => seen.is_some(),
        Event::Held { objects, .. } => !objects.is_empty(),
        _ => false,
    };
    boss.news()?;
    for (what, request) in bad {
        let mut mallory = Visitor::enter(&party.address, &own, None, "Mallory")?;
        mallory.say(&request)?;
        assert_eq!(mallory.end()?, Some(Denial::Rejected), "{what}");
        assert!(!boss.news()?.iter().any(shown), "{what}");
    }
    // Everything up to the limits arrives.
    let mut mallory = Visitor::enter(&party.address, &own, None, "Mallory")?;
    let who = mallory.me;
    let mut full = looking();
    full.selection = ids(MAX_SELECTION);
    full.moving = moving(MAX_MOVING);
    full.scene = "x".repeat(48);
    full.subject = Some("x".repeat(64));
    let mut objects = ids(MAX_HELD);
    objects.sort_unstable();
    mallory.say(&Request::Presence(full.clone()))?;
    mallory.say(&Request::Hold(objects.clone()))?;
    mallory.news()?;
    boss.ever("the objects", |e| {
        *e == Event::Held {
            who,
            objects: objects.clone(),
        }
    })?;
    let seen = Some(full);
    boss.ever("the picture", |e| {
        *e == Event::Presence {
            who,
            seen: seen.clone(),
        }
    })?;
    Ok(())
}

#[test]
fn a_full_project_still_fits_into_the_file_of_everybody() -> Outcome {
    let length = |project: &ProjectSnapshot| -> Outcome<usize> {
        Ok(serde_json::to_vec_pretty(project)?.len())
    };
    // A long name, several components and many digits need the most space.
    let heavy = |n: usize| {
        let mut data = cube(&"\u{1f3e0}".repeat(64), 1000.5 + n as f32 / 8.);
        data.components.collider = true;
        data.color = [0.123_456_79; 3];
        data
    };
    let mut project = ProjectSnapshot::default();
    let empty = length(&project)?;
    let entity = EntityUid::generate();
    let data = heavy(0);
    project.edit(&[SceneOp::SpawnEntity { entity, data }])?;
    let one = length(&project)? - empty;
    // The file also has names, lights and a list of models, so the room stops a bit earlier.
    let start = PROJECT_FILE - (1 << 20) - 100_000;
    let more: Vec<_> = (1..start / one)
        .map(|n| SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: heavy(n),
        })
        .collect();
    project.edit(&more)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    boss.patience = LARGE;
    let group = |count: usize| -> Vec<_> { (0..count).map(|n| spawn(heavy(n))).collect() };
    let mut groups = 0;
    loop {
        match boss.attempt(group(30))? {
            None => groups += 1,
            Some(why) => {
                assert_eq!(why, Refusal::Limit);
                break;
            }
        }
        assert!(groups < 40, "no limit");
    }
    assert!(groups > 0);
    assert!(length(&boss.project)? <= PROJECT_FILE);

    // Moving things around needs no more space, however often it happens.
    let some = boss.project.entities().keys().copied().take(1000);
    let some: Vec<_> = some.collect();
    for round in 0..3 {
        let mut changes = vec![];
        for id in &some {
            changes.push(boss.moved(*id, 2000.5 + round as f32)?);
        }
        assert_eq!(boss.attempt(changes)?, None, "round {round}");
    }
    // Neither does something that goes away and comes back.
    let mut gone = vec![];
    for id in &some[..100] {
        gone.push(Change::Object {
            scene: "Ana".into(),
            id: *id,
            before: Some(Box::new(boss.object(*id)?.clone())),
            after: None,
        });
    }
    let back: Vec<_> = gone.iter().cloned().map(Change::inverse).collect();
    for round in 0..2 {
        assert_eq!(boss.attempt(gone.clone())?, None, "round {round}");
        assert_eq!(boss.attempt(back.clone())?, None, "round {round}");
    }
    assert_eq!(boss.attempt(group(60))?, Some(Refusal::Limit));
    assert!(length(&boss.project)? <= PROJECT_FILE);
    Ok(())
}

#[test]
fn a_room_has_only_as_many_models_as_a_project_file() -> Outcome {
    let party = Party::open(&ProjectSnapshot::default())?;
    let mut boss = visitor::boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let models: Vec<_> = (0..MAX_RESOURCES).map(|_| EntityUid::generate()).collect();
    let place = |models: &[EntityUid]| -> Vec<_> {
        let objects = models.iter().map(|id| spawn(fox(*id)));
        objects.collect()
    };
    // Each of them alone stays far below the limit.
    let (half, rest) = models.split_at(MAX_RESOURCES / 2);
    assert_eq!(boss.attempt(place(half))?, None);
    assert_eq!(deniz.attempt(place(rest))?, None);
    let more = EntityUid::generate();
    assert_eq!(deniz.attempt(place(&[more]))?, Some(Refusal::Limit));
    // Another object with a model that is there already is fine.
    assert_eq!(deniz.attempt(place(&models[14..18]))?, None);

    // Imported models are in the catalog, which has a limit of its own.
    let imported: Vec<_> = (0..MAX_RESOURCES).map(|_| EntityUid::generate()).collect();
    let files = imported.iter().enumerate();
    let files = files.map(|(n, id)| listed(*id, Kind::Model, &format!("model {n}.glb")));
    assert_eq!(boss.attempt(files.collect())?, None);
    assert_eq!(boss.attempt(place(&imported))?, None);
    let extra = listed(EntityUid::generate(), Kind::Texture, "one more.png");
    assert_eq!(boss.attempt(vec![extra])?, Some(Refusal::Limit));

    // A new model can follow after the last object with one of the others is gone.
    deniz.news()?;
    let objects = deniz.project.entities().iter();
    let old = objects.filter(|(_, data)| data.shape == Shape::Mesh(models[14]));
    let old: Vec<_> = old
        .map(|(id, data)| Change::Object {
            scene: "Ana".into(),
            id: *id,
            before: Some(Box::new(data.clone())),
            after: None,
        })
        .collect();
    assert_eq!(old.len(), 2);
    assert_eq!(deniz.attempt(old[..1].to_vec())?, None);
    assert_eq!(deniz.attempt(place(&[more]))?, Some(Refusal::Limit));
    assert_eq!(deniz.attempt(old[1..].to_vec())?, None);
    assert_eq!(deniz.attempt(place(&[more]))?, None);
    assert_eq!(boss.attempt(place(&[models[14]]))?, Some(Refusal::Limit));
    Ok(())
}

#[test]
fn nobody_can_place_a_file_that_someone_else_just_deleted() -> Outcome {
    let mut party = Party::open(&ProjectSnapshot::default())?;
    let mut boss = visitor::boss(&party)?;
    let (mut deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (model, picture) = (EntityUid::generate(), EntityUid::generate());
    let files = vec![
        listed(model, Kind::Model, "fox.glb"),
        listed(picture, Kind::Texture, "bark.png"),
    ];
    let mut wall = cube("Wall", 3.);
    wall.components.texture = Some(picture);
    assert_eq!(boss.attempt(files.clone())?, None);
    // Nobody uses them yet, so they can go.
    let gone = files.iter().cloned().map(Change::inverse).collect();
    assert_eq!(boss.attempt(gone)?, None);
    let owner = boss.me;
    let too_late = |visitor: &mut Visitor| -> Outcome {
        for (id, data) in [(model, fox(model)), (picture, wall.clone())] {
            let conflict = Conflict {
                target: Target::Resource(id),
                clash: Clash::Gone,
                by: Some(owner),
            };
            let answer = visitor.attempt(vec![spawn(data)])?;
            assert_eq!(answer, Some(Refusal::Conflict(vec![conflict])));
        }
        Ok(())
    };
    too_late(&mut deniz)?;
    // A generated model never has an entry, and nobody deleted it.
    let generated = EntityUid::generate();
    assert_eq!(deniz.attempt(vec![spawn(fox(generated))])?, None);

    party.close()?;
    party.reopen()?;
    let mut deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
    too_late(&mut deniz)?;
    // After an undo both files are there again.
    let mut boss = visitor::boss(&party)?;
    assert_eq!(boss.attempt(files)?, None);
    let objects = vec![spawn(fox(model)), spawn(wall)];
    assert_eq!(deniz.attempt(objects)?, None);
    Ok(())
}

#[test]
fn a_conflict_about_thousands_of_objects_does_not_stop_the_room() -> Outcome {
    let (project, _) = sample(6_000)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (mut ece, _) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    for person in [&mut boss, &mut deniz, &mut ece] {
        person.patience = LARGE;
    }
    // The newest edit of the room is not the one that is in the way.
    let up = every(&boss.project, |data| data.transform.translation[1] = 5.);
    assert_eq!(boss.attempt(up)?, None);
    let red = every(&boss.project, |data| data.color = RED);
    assert_eq!(boss.attempt(red)?, None);
    deniz.news()?;
    ece.news()?;

    let down = every(&project, |data| data.transform.translation[1] = -5.);
    let late = deniz.submit(down)?;
    let began = Instant::now();
    let mut longest = Duration::ZERO;
    let why = loop {
        let asked = Instant::now();
        ece.news()?;
        longest = longest.max(asked.elapsed());
        deniz.listen()?;
        if let Some(why) = refused(&deniz.events, late) {
            break why.clone();
        }
        assert!(!deniz.over && began.elapsed() < LARGE);
        thread::sleep(Duration::from_millis(5));
    };
    let time = began.elapsed();
    let Refusal::Conflict(conflicts) = why else {
        return Err(format!("{why:?}").into());
    };
    assert_eq!(conflicts.len(), MAX_CONFLICTS);
    for conflict in conflicts {
        let fields = vec!["transform.translation".to_owned()];
        assert_eq!(conflict.clash, Clash::Fields(fields));
        assert_eq!(conflict.by, Some(boss.me));
    }
    // Looking through both edits again for each object would take minutes.
    assert!(time < Duration::from_secs(15), "{time:?}");
    assert!(longest < Duration::from_secs(10), "{longest:?}");
    eprintln!("answer after {time:?}, longest pause for the others {longest:?}");
    Ok(())
}

#[test]
fn a_proposal_that_nobody_could_draw_is_not_passed_on() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = visitor::boss(&party)?;
    boss.say(&Request::OpenPreviews(true))?;
    let (mallory, own) = guest(&party, &mut boss, Role::Editor, "Mallory")?;
    let (mut ece, _) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    drop(mallory);
    let hut = |with: fn(&mut SceneEntity)| {
        let mut data = cube("Hut", 4.);
        with(&mut data);
        vec![spawn(data)]
    };
    let sun = Lighting {
        illuminance_lux: 1e30,
        ..Lighting::default()
    };
    let light = Change::Light {
        scene: "Ana".into(),
        before: Lighting::default(),
        after: sun,
    };
    // The author claims to have seen this, and it is valid otherwise.
    let mut long = boss.painted(ids[0], RED)?;
    if let Change::Object {
        before: Some(before),
        ..
    } = &mut long
    {
        before.name = "x".repeat(MAX_PREVIEW_BYTES);
    }
    let many = (0..=MAX_PREVIEW).map(|_| spawn(cube("Hut", 4.))).collect();
    let bad = [
        ("no direction", hut(|d| d.transform.rotation = [0.; 4])),
        ("an endless size", hut(|d| d.transform.scale = [1e30; 3])),
        ("no size", hut(|d| d.transform.scale[1] = 0.)),
        ("a far place", hut(|d| d.transform.translation[1] = -1e9)),
        ("no such color", hut(|d| d.color = [7.; 3])),
        ("a long name", hut(|d| d.name = "x".repeat(5000))),
        ("two lines", hut(|d| d.name = "Hut\nHut".into())),
        ("a hot sun", vec![light]),
        (
            "another folder",
            vec![listed(EntityUid::generate(), Kind::Texture, "../wood.png")],
        ),
        ("much text", vec![long]),
        ("many objects", many),
    ];
    let shown = |news: &[Event]| -> Vec<_> {
        let previews = news.iter().filter_map(|e| match e {
            Event::Preview { changes, .. } => changes.clone(),
            _ => None,
        });
        previews.collect()
    };
    for (what, changes) in bad {
        let mut mallory = Visitor::enter(&party.address, &own, None, "Mallory")?;
        mallory.say(&Request::Preview(Some(changes)))?;
        assert_eq!(mallory.end()?, Some(Denial::Rejected), "{what}");
        for person in [&mut boss, &mut ece] {
            assert_eq!(shown(&person.news()?), Vec::<Vec<Change>>::new(), "{what}");
        }
    }
    // A mistake costs only one connection, and a good proposal still arrives.
    let mut mallory = Visitor::enter(&party.address, &own, None, "Mallory")?;
    let good = vec![mallory.painted(ids[0], BLUE)?, spawn(cube("Hut", 4.))];
    mallory.say(&Request::Preview(Some(good.clone())))?;
    mallory.news()?;
    for person in [&mut boss, &mut ece] {
        assert_eq!(shown(&person.news()?), std::slice::from_ref(&good));
    }
    Ok(())
}

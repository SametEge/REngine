//! Permissions, invitations, conflicts and privacy. The room decides all of it, so most
//! visitors here speak the protocol directly and send whatever they want.

mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::Path,
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::{Change, Clash, Conflict, Edit, Refusal, Target, diff, digest},
    client::{End, HEARTBEAT},
    link::{Address, Invite},
    message::{
        Activity, AiStage, Commit, Denial, Event, FileInfo, FileKind, Hello, Invitation, Key,
        Person, Presence, Request, Resume, Role, Welcome,
    },
    seat::{Blocked, News, Phase, Ticket},
    wire::{WireError, encode},
};
use rengine_core::{
    Components, EntityUid, Gameplay, Kind, Lighting, ProjectSnapshot, Resource, SceneCommand,
    SceneEntity, SceneOp, Shape, Transform,
};
use rengine_server::{Host, Setup, create};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{
    Friend, Network, Outcome, PATIENCE, Party, agree, cube, local, sample, saved,
    visitor::{BLUE, RED, Visitor, boss, change, guest, hello, looking, refused},
    wait,
};
use uuid::Uuid;

/// Edits of a person that did not become part of the project, with the reason.
fn refusals(friend: &Friend) -> Vec<(Edit, Refusal)> {
    let news = friend.news.iter();
    news.filter_map(|n| match n {
        News::Refused { edit, why } => Some((edit.clone(), why.clone())),
        _ => None,
    })
    .collect()
}

/// All requests that only the owner may send.
fn owner_requests(me: Uuid, owner: Uuid, other: Uuid, invitation: [u8; 16]) -> Vec<Request> {
    let everything = |role| Request::Role { person: me, role };
    vec![
        Request::Invite {
            role: Role::Editor,
            hours: 24,
            uses: 5,
        },
        Request::Revoke(invitation),
        everything(Role::Editor),
        everything(Role::Owner),
        Request::Role {
            person: owner,
            role: Role::Viewer,
        },
        Request::Remove(owner),
        Request::Remove(other),
        Request::OpenPreviews(true),
    ]
}

/// Send every request of the owner as somebody else. Each one ends the connection.
fn try_owner_requests(role: Role) -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut other, _) = guest(&party, &mut boss, Role::Editor, "Ece")?;
    let (first, own) = guest(&party, &mut boss, role, "Deniz")?;
    let me = first.me;
    drop(first);
    let open = boss.invite(Role::Viewer, 3)?;
    other.news()?;
    let invitations = boss.invitations();
    for request in owner_requests(me, boss.me, other.me, open.id) {
        let mut deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
        assert_eq!(deniz.person(me)?.role, role);
        deniz.say(&request)?;
        assert_eq!(deniz.end()?, Some(Denial::Rejected), "{request:?}");
    }
    let news = boss.news()?;
    assert_eq!(boss.invitations(), invitations);
    assert!(!news.iter().any(|e| matches!(e, Event::OpenPreviews(_))));
    assert_eq!(boss.person(boss.me)?.role, Role::Owner);
    assert_eq!(boss.person(me)?.role, role);
    assert_eq!(boss.person(other.me)?.role, Role::Editor);
    assert!(boss.person(other.me)?.online);
    // Nobody else noticed more than somebody coming and going.
    let calm = |e: &Event| matches!(e, Event::People(_) | Event::Presence { seen: None, .. });
    assert!(other.news()?.iter().all(calm));
    Ok(())
}

#[test]
fn a_viewer_cannot_use_requests_of_the_owner() -> Outcome {
    try_owner_requests(Role::Viewer)
}

#[test]
fn an_editor_cannot_use_requests_of_the_owner() -> Outcome {
    try_owner_requests(Role::Editor)
}

#[test]
fn a_viewer_cannot_change_anything_with_any_request() -> Outcome {
    let (project, ids) = sample(2)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut editor, _) = guest(&party, &mut boss, Role::Editor, "Ece")?;
    let (mut viewer, _) = guest(&party, &mut boss, Role::Viewer, "Deniz")?;
    editor.news()?;
    let content = b"a model of a viewer".to_vec();
    let info = FileInfo {
        id: EntityUid::generate(),
        digest: Sha256::digest(&content).into(),
        size: content.len() as u64,
        kind: FileKind::Source,
    };
    let paint = viewer.painted(ids[0], RED)?;
    let delete = Change::Object {
        scene: "Ana".into(),
        id: ids[1],
        before: project.entities().get(&ids[1]).cloned().map(Box::new),
        after: None,
    };
    let keys = Change::Keys {
        before: false,
        after: true,
    };
    let mut edits = vec![];
    for change in [paint.clone(), delete, keys] {
        edits.push(viewer.submit(vec![change])?);
    }
    viewer.say(&Request::Hold(ids.clone()))?;
    viewer.say(&Request::Preview(Some(vec![paint])))?;
    viewer.say(&Request::Offer(info))?;
    viewer.send_file(info.digest, 0, content);
    // The room answers the edits and nothing else, and the viewer may stay.
    let answers = viewer.news()?;
    assert_eq!(answers.len(), edits.len());
    for id in edits {
        assert_eq!(refused(&answers, id), Some(&Refusal::ReadOnly));
    }
    assert_eq!(editor.news()?, []);
    assert_eq!(boss.news()?, []);
    // Nothing is held, so the editor can change the same object.
    editor.submit(vec![editor.painted(ids[0], BLUE)?])?;
    editor.news()?;
    assert_eq!(editor.object(ids[0])?.color, BLUE);
    let (late, _) = guest(&party, &mut boss, Role::Viewer, "Late")?;
    assert_eq!(late.project.entities().len(), 2);
    assert_eq!(late.object(ids[0])?.color, BLUE);
    assert!(!late.project.alternate_keys());
    let files = |e: &Event| matches!(e, Event::Welcome(w) if w.files.is_empty());
    assert!(late.events.iter().any(files));
    let stored = std::fs::read_dir(party.folder().join("files"))?;
    assert_eq!(stored.count(), 0);
    Ok(())
}

#[test]
fn nobody_can_act_before_hello_or_say_it_twice() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Editor, 1)?;
    let (deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let paint = deniz.painted(ids[0], RED)?;
    drop(deniz);
    let early = [
        Request::Submit(Edit::new(vec![paint])),
        Request::Presence(looking()),
        Request::Hold(ids.clone()),
        Request::Preview(None),
        Request::Fetch {
            digest: [0; 32],
            offset: 0,
        },
        Request::Remove(boss.me),
        Request::Ping(7),
        Request::Leave,
    ];
    for (n, request) in early.iter().enumerate() {
        // A key alone is not enough, whether it is a person's own or an invitation.
        let key = if n % 2 == 0 { &own } else { &invite };
        let mut visitor = Visitor::knock(&party.address, key)?;
        visitor.say(request)?;
        assert_eq!(visitor.end()?, Some(Denial::Rejected), "{request:?}");
        assert!(visitor.learned_nothing(), "{:?}", visitor.events);
    }
    let mut twice = Visitor::enter(&party.address, &own, None, "Deniz")?;
    twice.say(&hello("Samet", Some(&party.owner_key)))?;
    assert_eq!(twice.end()?, Some(Denial::Rejected));
    boss.news()?;
    assert_eq!(boss.people.len(), 2);
    assert_eq!(boss.object(ids[0])?.color, [0.5; 3]);
    // The invitation was not used up by any of this.
    let new = Key::generate().ok_or("random")?;
    let ece = Visitor::enter(&party.address, &invite, Some(&new), "Ece")?;
    assert_eq!(ece.person(ece.me)?.role, Role::Editor);
    Ok(())
}

#[test]
fn the_role_of_the_invitation_counts_and_not_what_a_visitor_claims() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Viewer, 2)?;
    let own = Key::generate().ok_or("random")?;
    let mut claim = serde_json::to_value(hello("Deniz", Some(&own)))?;
    claim["hello"]["role"] = json!("owner");
    let mut liar = Visitor::knock(&party.address, &invite)?;
    liar.text(serde_json::to_vec(&claim)?);
    assert_eq!(liar.end()?, Some(Denial::Rejected));
    assert!(liar.learned_nothing());
    // The key of the owner or of the invitation is no key of one's own.
    let stolen = Key {
        id: party.owner_key.id,
        secret: own.secret,
    };
    for key in [&stolen, &invite] {
        let mut thief = Visitor::hello(&party.address, &invite, Some(key), "Samet")?;
        assert_eq!(thief.end()?, Some(Denial::Rejected));
        assert!(thief.learned_nothing());
    }
    let mut viewer = Visitor::enter(&party.address, &invite, Some(&own), "Deniz")?;
    assert_eq!(viewer.person(viewer.me)?.role, Role::Viewer);
    let edit = viewer.submit(vec![viewer.painted(ids[0], RED)?])?;
    assert_eq!(refused(&viewer.news()?, edit), Some(&Refusal::ReadOnly));
    let (editor, _) = guest(&party, &mut boss, Role::Editor, "Ece")?;
    assert_eq!(editor.person(editor.me)?.role, Role::Editor);
    editor.submit(vec![editor.painted(ids[0], RED)?])?;
    viewer.until("edit of the editor", |e| matches!(e, Event::Commit(_)))?;
    assert_eq!(viewer.object(ids[0])?.color, RED);
    Ok(())
}

#[test]
fn a_room_has_exactly_one_owner_forever() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let owner = |person| Request::Role {
        person,
        role: Role::Owner,
    };
    // Not even the owner can do this, by accident or on purpose.
    boss.say(&owner(deniz.me))?;
    boss.say(&Request::Role {
        person: boss.me,
        role: Role::Editor,
    })?;
    boss.say(&Request::Remove(boss.me))?;
    let before = boss.invitations();
    boss.say(&Request::Invite {
        role: Role::Owner,
        hours: 1,
        uses: 1,
    })?;
    boss.news()?;
    assert_eq!(boss.invitations(), before);
    let owners = |people: &[Person]| -> Vec<Uuid> {
        let owners = people.iter().filter(|p| p.role == Role::Owner);
        owners.map(|p| p.id).collect()
    };
    deniz.news()?;
    for visitor in [&boss, &deniz] {
        assert_eq!(owners(&visitor.people), [boss.me]);
        assert_eq!(visitor.people.len(), 2);
    }
    assert_eq!(deniz.person(deniz.me)?.role, Role::Editor);
    deniz.say(&owner(deniz.me))?;
    assert_eq!(deniz.end()?, Some(Denial::Rejected));
    let deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
    assert_eq!(owners(&deniz.people), [boss.me]);
    // The owner still has the controls.
    boss.invite(Role::Viewer, 1)?;
    Ok(())
}

#[test]
fn an_expired_invitation_lets_nobody_in() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut first = boss(&party)?;
    let invite = first.invite(Role::Editor, 5)?;
    let friend = Key::generate().ok_or("random")?;
    drop(Visitor::enter(
        &party.address,
        &invite,
        Some(&friend),
        "Ece",
    )?);
    drop(first);
    party.close()?;
    // An hour passes.
    let mut people = saved(&party.folder(), "people.json")?;
    let expires = &mut people["invites"][0]["expires"];
    let hour = expires.as_u64().ok_or("time")?;
    *expires = json!(hour - 3601);
    std::fs::write(
        party.folder().join("people.json"),
        serde_json::to_vec(&people)?,
    )?;
    party.reopen()?;
    let own = Key::generate().ok_or("random")?;
    let mut late = Visitor::hello(&party.address, &invite, Some(&own), "Late")?;
    assert_eq!(late.end()?, Some(Denial::Expired));
    assert!(late.learned_nothing());
    // The editor hears the same reason and stops trying.
    let link = Invite {
        address: party.address.clone(),
        key: invite,
    };
    let ticket = Ticket::new(link, "Late".into()).ok_or("random")?;
    let mut seat = Friend::enter(ticket, party.dir.path().join("late"))?;
    let expired = Phase::Ended(End::Denied(Denial::Expired));
    wait("the reason", &mut [&mut seat], |f| {
        f[0].seat.phase() == expired
    })?;
    assert!(seat.project.entities().is_empty());
    // Someone who used it in time does not need it anymore.
    let ece = Visitor::enter(&party.address, &friend, None, "Ece")?;
    assert_eq!(ece.people.len(), 2);
    Ok(())
}

#[test]
fn an_invitation_works_for_as_many_people_as_it_says() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Viewer, 2)?;
    let keys = [(); 3].map(|()| Key::generate());
    let [Some(a), Some(b), Some(c)] = keys else {
        return Err("random".into());
    };
    let first = Visitor::enter(&party.address, &invite, Some(&a), "A")?;
    drop(first);
    // The answer got lost and the same person tries the link again. That is no second use.
    let again = Visitor::enter(&party.address, &invite, Some(&a), "A")?;
    let second = Visitor::enter(&party.address, &invite, Some(&b), "B")?;
    let mut third = Visitor::hello(&party.address, &invite, Some(&c), "C")?;
    assert_eq!(third.end()?, Some(Denial::Used));
    assert!(third.learned_nothing());
    boss.news()?;
    let left: Vec<_> = boss.invitations().iter().map(|i| i.uses).collect();
    assert_eq!(left, [0]);
    let people: BTreeSet<_> = boss.people.iter().map(|p| p.id).collect();
    assert_eq!(people, [boss.me, again.me, second.me].into());
    Ok(())
}

#[test]
fn a_revoked_invitation_lets_nobody_in_but_keeps_those_who_joined() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Editor, 5)?;
    let own = Key::generate().ok_or("random")?;
    let deniz = Visitor::enter(&party.address, &invite, Some(&own), "Deniz")?;
    boss.say(&Request::Revoke(invite.id))?;
    boss.news()?;
    assert!(boss.invitations().iter().all(|i| i.revoked));
    let new = Key::generate().ok_or("random")?;
    let mut late = Visitor::hello(&party.address, &invite, Some(&new), "Late")?;
    assert_eq!(late.end()?, Some(Denial::Revoked));
    assert!(late.learned_nothing());
    deniz.submit(vec![deniz.painted(ids[0], RED)?])?;
    boss.until("edit of a friend", |e| matches!(e, Event::Commit(_)))?;
    drop(deniz);
    let deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
    assert_eq!(deniz.object(ids[0])?.color, RED);
    // A link of another room or a changed one gets no answer at all.
    let mut wrong = invite.clone();
    wrong.secret[0] ^= 1;
    let refused = Visitor::knock(&party.address, &wrong).err();
    assert_eq!(refused, Some(WireError::UnknownKey));
    Ok(())
}

#[test]
fn two_people_with_one_invitation_at_the_same_moment_become_one_member() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    for round in 1..=6 {
        let invite = boss.invite(Role::Editor, 1)?;
        let start = Barrier::new(2);
        let race = || -> Result<Option<Denial>, String> {
            let text = |e: Box<dyn Error>| e.to_string();
            let own = Key::generate().ok_or("random")?;
            let visitor = Visitor::knock(&party.address, &invite);
            // Wait in any case, or the other one would wait forever.
            start.wait();
            let mut visitor = visitor.map_err(|e| e.to_string())?;
            visitor.say(&hello("Twin", Some(&own))).map_err(text)?;
            let answer = visitor.until("answer", |e| {
                matches!(e, Event::Denied(_) | Event::Live { .. })
            });
            match answer.map_err(text)? {
                Event::Denied(why) => Ok(Some(why)),
                _ => Ok(None),
            }
        };
        let (a, b) = thread::scope(|scope| {
            let other = scope.spawn(race);
            (race(), other.join())
        });
        let answers = [a?, b.map_err(|_| "a visitor stopped")??];
        assert!(answers.contains(&None), "{answers:?}");
        assert!(answers.contains(&Some(Denial::Used)), "{answers:?}");
        boss.news()?;
        assert_eq!(boss.people.len(), 1 + round);
    }
    Ok(())
}

#[test]
fn a_removed_person_is_out_at_once_and_cannot_come_back() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 5)?;
    let mut seat = party.join(&invite, "Ece")?;
    let own = Key::generate().ok_or("random")?;
    let mut deniz = Visitor::enter(&party.address, &invite.key, Some(&own), "Deniz")?;
    deniz.say(&Request::Hold(vec![ids[0]]))?;
    deniz.news()?;
    for person in [deniz.me, seat.seat.me()] {
        owner.seat.manage(&Request::Remove(person));
    }
    assert_eq!(deniz.end()?, Some(Denial::Removed));
    deniz.submit(vec![deniz.painted(ids[1], RED)?])?;
    let removed = Phase::Ended(End::Denied(Denial::Removed));
    wait("both to be out", &mut [&mut owner, &mut seat], |f| {
        f[0].seat.people().len() == 1 && f[1].seat.phase() == removed
    })?;
    let knocks = |party: &Party| -> Outcome {
        let new = Key::generate().ok_or("random")?;
        let address = &party.address;
        let tries = [
            (&own, None, Denial::Removed),
            (&invite.key, Some(&own), Denial::Removed),
            // As somebody new. The link still had uses left, but not for this.
            (&invite.key, Some(&new), Denial::Revoked),
        ];
        for (key, own, why) in tries {
            let mut back = Visitor::hello(address, key, own, "Deniz")?;
            assert_eq!(back.end()?, Some(why));
            assert!(back.learned_nothing());
        }
        Ok(())
    };
    knocks(&party)?;
    // Their hold is gone too, and their last edit never counted.
    wait("the hold to end", &mut [&mut owner], |f| {
        f[0].seat.holder(ids[0]).is_none()
    })?;
    owner.paint(ids[0], BLUE)?;
    agree(&mut [&mut owner])?;
    assert_eq!(owner.object(ids[1])?.color, [0.5; 3]);
    // A restart does not forget it.
    party.close()?;
    party.reopen()?;
    knocks(&party)
}

#[test]
fn a_viewer_cannot_finish_an_edit_that_was_on_its_way_as_an_editor() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut invite = party.invite(&mut owner, Role::Editor, 1)?;
    invite.address.port = network.port;
    let mut deniz = party.join(&invite, "Deniz")?;
    let me = deniz.seat.me();
    let role = |owner: &Friend, role| owner.seat.manage(&Request::Role { person: me, role });
    deniz.news.clear();
    // The edit leaves the computer, and then the network stops.
    network.freeze(true);
    deniz.shift(ids[0], 42.)?;
    assert_eq!(deniz.seat.waiting(), 1);
    role(&owner, Role::Viewer);
    wait("the new role", &mut [&mut owner], |f| {
        f[0].person("Deniz").is_ok_and(|p| p.role == Role::Viewer)
    })?;
    network.freeze(false);
    wait("Deniz to notice", &mut [&mut owner, &mut deniz], |f| {
        f[1].seat.role() == Role::Viewer
    })?;
    // This picture follows the edit on the same connection.
    let mut mark = looking();
    mark.eye = [7.; 3];
    deniz.seat.present(&mark);
    wait("the last message", &mut [&mut owner, &mut deniz], |f| {
        f[0].seat
            .seen()
            .get(&me)
            .is_some_and(|s| s.presence.eye == [7.; 3])
    })?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.transform.translation[0], 0.);
    assert_eq!(deniz.object(ids[0])?.transform.translation[0], 0.);
    // The step back does not happen silently.
    let lost: Vec<_> = refusals(&deniz);
    let [(edit, Refusal::ReadOnly)] = &lost[..] else {
        return Err(format!("the lost edit must be reported once: {lost:?}").into());
    };
    let target = Target::Object("Ana".into(), ids[0]);
    assert!(edit.changes.iter().all(|c| c.target() == target));
    assert!(deniz.shift(ids[0], 43.).is_err());
    assert_eq!(deniz.object(ids[0])?.transform.translation[0], 0.);
    // The way back works at once as well.
    role(&owner, Role::Editor);
    wait("the old role", &mut [&mut owner, &mut deniz], |f| {
        f[1].seat.role() == Role::Editor
    })?;
    deniz.shift(ids[0], 44.)?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.transform.translation[0], 44.);
    Ok(())
}

#[test]
fn losing_the_editor_role_ends_holds_and_proposals() -> Outcome {
    let (project, ids) = sample(2)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let who = deniz.me;
    deniz.say(&Request::Hold(vec![ids[0]]))?;
    let changes = Some(vec![deniz.painted(ids[1], RED)?]);
    deniz.say(&Request::Preview(changes.clone()))?;
    deniz.news()?;
    let shown = boss.news()?;
    let objects = vec![ids[0]];
    assert!(shown.contains(&Event::Held { who, objects }));
    assert!(shown.contains(&Event::Preview { who, changes }));
    boss.say(&Request::Role {
        person: who,
        role: Role::Viewer,
    })?;
    let shown = boss.news()?;
    let objects = vec![];
    assert!(shown.contains(&Event::Held { who, objects }));
    let changes = None;
    assert!(shown.contains(&Event::Preview { who, changes }));
    // Without looking at the new role first, this person continues as before.
    let edit = deniz.submit(vec![deniz.painted(ids[0], RED)?])?;
    deniz.say(&Request::Hold(vec![ids[0]]))?;
    let answers = deniz.news()?;
    assert_eq!(refused(&answers, edit), Some(&Refusal::ReadOnly));
    assert_eq!(boss.news()?, []);
    assert_eq!(boss.object(ids[0])?.color, [0.5; 3]);
    Ok(())
}

#[test]
fn a_returning_person_keeps_identity_name_color_and_role() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let ece = party.friend(&mut owner, Role::Viewer, "Ece")?;
    let person = deniz.seat.me();
    let role = Role::Editor;
    owner.seat.manage(&Request::Role { person, role });
    wait("the new role", &mut [&mut owner], |f| {
        f[0].person("Deniz").is_ok_and(|p| p.role == role)
    })?;
    let before = owner.person("Deniz")?.clone();
    assert_ne!(before.color, owner.person("Ece")?.color);
    assert_ne!(before.color, owner.person("Samet")?.color);
    drop(ece);
    let (ticket, folder) = deniz.leave();
    wait("Deniz to leave", &mut [&mut owner], |f| {
        f[0].person("Deniz").is_ok_and(|p| !p.online)
    })?;
    // Back without a new invitation, also after the room was closed in between.
    let mut deniz = Friend::enter(ticket, folder)?;
    wait("Deniz to return", &mut [&mut owner, &mut deniz], |f| {
        f[1].live() && f[0].person("Deniz").is_ok_and(|p| p.online)
    })?;
    assert_eq!(*owner.person("Deniz")?, before);
    let (first, second) = (owner.leave(), deniz.leave());
    party.close()?;
    party.reopen()?;
    let mut owner = Friend::enter(first.0, first.1)?;
    let mut deniz = Friend::enter(second.0, second.1)?;
    let mut both = [&mut owner, &mut deniz];
    wait("everyone to return", &mut both, |f| {
        f.iter()
            .all(|p| p.live() && p.person("Deniz").is_ok_and(|d| d.online))
    })?;
    assert_eq!(*owner.person("Deniz")?, before);
    assert_eq!(owner.seat.people().len(), 3);
    assert_eq!(deniz.seat.me(), person);
    deniz.paint(ids[0], RED)?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.color, RED);
    Ok(())
}

#[test]
fn an_editor_that_is_busy_while_it_connects_still_enters() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 1)?;
    let ticket = Ticket::new(invite, "Deniz".into()).ok_or("random")?;
    let mut deniz = Friend::enter(ticket, party.dir.path().join("deniz"))?;
    // A large project or a file dialog keeps the editor from its next frame for a while.
    // That is longer than the pause between two signs of life, and shorter than the time
    // the room gives a new connection.
    thread::sleep(HEARTBEAT + Duration::from_millis(1500));
    wait("Deniz to enter", &mut [&mut owner, &mut deniz], |f| {
        f[1].live() || matches!(f[1].seat.phase(), Phase::Ended(_))
    })?;
    assert_eq!(deniz.seat.phase(), Phase::Live);
    Ok(())
}

#[test]
fn a_second_window_of_the_same_person_replaces_the_first() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut old, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let mut new = Visitor::enter(&party.address, &own, None, "Deniz")?;
    old.submit(vec![old.painted(ids[0], RED)?])?;
    assert_eq!(old.end()?, Some(Denial::Replaced));
    assert_eq!(new.me, old.me);
    new.news()?;
    boss.news()?;
    assert_eq!(boss.people.len(), 2);
    assert!(boss.person(new.me)?.online);
    assert_eq!(boss.object(ids[0])?.color, [0.5; 3]);
    Ok(())
}

#[test]
fn a_person_who_left_has_no_connection_anymore() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    deniz.say(&Request::Leave)?;
    boss.until(
        "goodbye",
        |e| matches!(e, Event::People(p) if p.iter().any(|p| p.id == deniz.me && !p.online)),
    )?;
    // A client that stays on the line must not keep a place of the room busy.
    let end = Instant::now() + Duration::from_secs(6);
    while !deniz.over && Instant::now() < end {
        deniz.say(&Request::Ping(1))?;
        deniz.listen()?;
    }
    assert!(deniz.over, "the room still listens to someone who left");
    Ok(())
}

#[test]
fn names_are_clean_and_nobody_has_the_same_one() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Viewer, 12)?;
    let long = "x".repeat(300);
    let wanted = [
        "  Deniz  ",
        "deniz",
        "DENIZ",
        "Samet",
        "",
        " \t ",
        "Ali\u{202e}\u{200b}",
        "Two\nlines",
        &long,
        &long,
    ];
    let mut names = vec![];
    let mut inside = vec![];
    for name in wanted {
        let own = Key::generate().ok_or("random")?;
        let visitor = Visitor::enter(&party.address, &invite, Some(&own), name)?;
        names.push(visitor.person(visitor.me)?.name.clone());
        inside.push(visitor);
    }
    assert_eq!(names[..4], ["Deniz", "deniz 2", "DENIZ 3", "Samet 2"]);
    for name in &names {
        assert!((1..=24).contains(&name.chars().count()), "{name:?}");
        assert_eq!(name.trim(), name);
        let hidden = |c: char| c.is_control() || matches!(c, '\u{202e}' | '\u{200b}');
        assert!(!name.chars().any(hidden), "{name:?}");
    }
    boss.news()?;
    let all: BTreeSet<_> = boss.people.iter().map(|p| p.name.to_lowercase()).collect();
    assert_eq!(all.len(), 1 + wanted.len());
    assert_eq!(boss.person(boss.me)?.name, "Samet");
    Ok(())
}

#[test]
fn someone_can_come_back_with_another_name() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (ece, other) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    let before = deniz.person(deniz.me)?.clone();
    let people = [deniz.me, ece.me];
    drop((deniz, ece));
    // The name of someone who is away still belongs to them.
    let ece = Visitor::enter(&party.address, &other, None, "deniz")?;
    assert_eq!(ece.person(people[1])?.name, "deniz 2");
    let deniz = Visitor::enter(&party.address, &own, None, " Deniz A. ")?;
    let mut expected = before;
    expected.name = "Deniz A.".into();
    assert_eq!(*deniz.person(people[0])?, expected);
    // The old one is free now, and nothing else about these people changed.
    let ece = Visitor::enter(&party.address, &other, None, "deniz")?;
    let names = |visitor: &Visitor| -> Outcome<[String; 2]> {
        let name = |id| visitor.person(id).map(|p| p.name.clone());
        Ok([name(people[0])?, name(people[1])?])
    };
    assert_eq!(names(&ece)?, ["Deniz A.", "deniz"]);
    assert_eq!(ece.person(ece.me)?.role, Role::Viewer);
    boss.news()?;
    assert_eq!(names(&boss)?, ["Deniz A.", "deniz"]);
    assert_eq!(boss.people.len(), 3);
    party.close()?;
    party.reopen()?;
    let boss = self::boss(&party)?;
    assert_eq!(names(&boss)?, ["Deniz A.", "deniz"]);
    Ok(())
}

#[test]
fn a_name_with_invisible_characters_does_not_imitate_someone() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let invite = boss.invite(Role::Viewer, 12)?;
    // Soft hyphen, joiners, an Arabic direction mark, Hangul fillers, a variation selector
    // and a tag. None of them leaves a mark on the screen.
    let invisible = [
        '\u{200b}',
        '\u{ad}',
        '\u{34f}',
        '\u{61c}',
        '\u{180e}',
        '\u{115f}',
        '\u{3164}',
        '\u{fe0f}',
        '\u{e0061}',
    ];
    let mut copies = vec![];
    for c in invisible {
        let own = Key::generate().ok_or("random")?;
        let wanted = format!("Sam{c}et");
        let visitor = Visitor::enter(&party.address, &invite, Some(&own), &wanted)?;
        let name = &visitor.person(visitor.me)?.name;
        if name.replace(invisible, "").to_lowercase() == "samet" {
            copies.push(format!("U+{:04X}", u32::from(c)));
        }
    }
    assert!(copies.is_empty(), "looks like the owner with {copies:?}");
    Ok(())
}

#[test]
fn one_of_two_edits_of_the_same_field_wins_and_the_other_is_explained() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let people = [owner.seat.me(), deniz.seat.me()];
    owner.paint(ids[0], RED)?;
    deniz.paint(ids[0], BLUE)?;
    let answered = |f: &Friend| {
        let refused = |n: &News| matches!(n, News::Refused { .. });
        f.settled() && f.news.iter().any(refused)
    };
    wait("a decision", &mut [&mut owner, &mut deniz], |f| {
        f.iter().any(|f| answered(f)) && f.iter().all(|f| f.settled())
    })?;
    agree(&mut [&mut owner, &mut deniz])?;
    let color = owner.object(ids[0])?.color;
    let winner = if color == RED { 0 } else { 1 };
    assert_eq!(color, [RED, BLUE][winner]);
    assert_eq!(deniz.object(ids[0])?.color, color);
    let (happy, sad) = if winner == 0 {
        (&owner, &mut deniz)
    } else {
        (&deniz, &mut owner)
    };
    assert_eq!(refusals(happy), []);
    let [(edit, why)] = &refusals(sad)[..] else {
        return Err("exactly one edit must be refused".into());
    };
    let conflict = Conflict {
        target: Target::Object("Ana".into(), ids[0]),
        clash: Clash::Fields(vec!["color".into()]),
        by: Some(people[winner]),
    };
    assert_eq!(*why, Refusal::Conflict(vec![conflict]));
    // The other person can still decide to use their own color.
    let replaced = sad.seat.insist(&mut sad.project, edit);
    assert_eq!(replaced, Ok(true));
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(ids[0])?.color, [BLUE, RED][winner]);
    Ok(())
}

#[test]
fn different_fields_of_one_object_can_change_at_the_same_moment() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    owner.paint(ids[0], RED)?;
    deniz.shift(ids[0], 9.)?;
    let mut transform = ece.object(ids[0])?.transform;
    transform.scale = [2.; 3];
    let entity = ids[0];
    ece.edit(SceneOp::UpdateTransform { entity, transform })?;
    let mut everyone = [&mut owner, &mut deniz, &mut ece];
    agree(&mut everyone)?;
    for person in everyone {
        let object = person.object(ids[0])?;
        assert_eq!(object.color, RED);
        assert_eq!(object.transform.translation, [9., 0.5, 0.]);
        assert_eq!(object.transform.scale, [2.; 3]);
        let refused = |n: &News| matches!(n, News::Refused { .. });
        assert!(!person.news.iter().any(refused));
    }
    Ok(())
}

#[test]
fn a_conflict_names_the_person_who_changed_the_field() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (mut ece, _) = guest(&party, &mut boss, Role::Editor, "Ece")?;
    // Deniz works on the state before the new color of Ece arrived.
    let (place, color) = (deniz.moved(ids[0], 9.)?, deniz.painted(ids[0], RED)?);
    ece.submit(vec![ece.painted(ids[0], BLUE)?])?;
    ece.news()?;
    let place = deniz.submit(vec![place])?;
    let color = deniz.submit(vec![color])?;
    let news = deniz.news()?;
    assert_eq!(refused(&news, place), None);
    let Some(Refusal::Conflict(conflicts)) = refused(&news, color) else {
        return Err("the color must be refused".into());
    };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].target, Target::Object("Ana".into(), ids[0]));
    assert_eq!(conflicts[0].clash, Clash::Fields(vec!["color".into()]));
    let name = |id: Option<Uuid>| match id {
        Some(id) => deniz.person(id).map(|p| p.name.clone()),
        None => Err("nobody is named".into()),
    };
    assert_eq!(name(conflicts[0].by)?, "Ece", "who changed the color");
    Ok(())
}

#[test]
fn nobody_else_can_edit_objects_that_someone_moves() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let invite = party.invite(&mut owner, Role::Editor, 2)?;
    let keys = [Key::generate(), Key::generate()];
    let [Some(first), Some(second)] = keys else {
        return Err("random".into());
    };
    let mut deniz = Visitor::enter(&party.address, &invite.key, Some(&first), "Deniz")?;
    let mut ece = Visitor::enter(&party.address, &invite.key, Some(&second), "Ece")?;
    let by = deniz.me;
    // Repeated before every step, as the editor does during a drag.
    let drag = |deniz: &mut Visitor| -> Outcome {
        deniz.say(&Request::Hold(vec![ids[0], ids[1]]))?;
        deniz.news().map(drop)
    };
    drag(&mut deniz)?;
    wait("the owner to see it", &mut [&mut owner], |f| {
        f[0].seat.holder(ids[1]) == Some(by)
    })?;
    // The editor of the owner stops the edit itself.
    owner
        .project
        .edit(&[SceneOp::DeleteEntity { entity: ids[0] }])?;
    let object = ids[0];
    let blocked = owner.seat.push(&mut owner.project);
    assert_eq!(blocked, Err(Blocked::Held { object, by }));
    assert!(owner.object(ids[0]).is_ok());
    // The room stops a client that does not, together with the rest of the edit.
    drag(&mut deniz)?;
    let both = vec![ece.painted(ids[2], RED)?, ece.painted(ids[0], RED)?];
    let edit = ece.submit(both)?;
    let news = ece.news()?;
    assert_eq!(refused(&news, edit), Some(&Refusal::Held { object, by }));
    drag(&mut deniz)?;
    ece.say(&Request::Hold(vec![ids[1], ids[2]]))?;
    assert!(ece.news()?.contains(&Event::HoldRefused { by }));
    // The person who moves them can edit, and everything else stays free for all.
    drag(&mut deniz)?;
    deniz.submit(vec![deniz.moved(ids[0], 5.)?])?;
    deniz.news()?;
    ece.submit(vec![ece.painted(ids[2], BLUE)?])?;
    ece.news()?;
    deniz.news()?;
    assert_eq!(ece.object(ids[0])?.transform.translation[0], 5.);
    assert_eq!(ece.object(ids[0])?.color, [0.5; 3]);
    assert_eq!(deniz.object(ids[2])?.color, BLUE);
    // Letting go.
    drag(&mut deniz)?;
    deniz.say(&Request::Hold(vec![]))?;
    deniz.news()?;
    ece.submit(vec![ece.painted(ids[0], RED)?])?;
    ece.news()?;
    assert_eq!(ece.object(ids[0])?.color, RED);
    // Losing the connection in the middle of a drag.
    drag(&mut deniz)?;
    let held = ece.until(
        "hold",
        |e| matches!(e, Event::Held { who, objects } if *who == by && !objects.is_empty()),
    );
    held?;
    let gone = Instant::now();
    drop(deniz);
    ece.until(
        "end of the hold",
        |e| matches!(e, Event::Held { who, objects } if *who == by && objects.is_empty()),
    )?;
    assert!(gone.elapsed() < Duration::from_secs(2));
    ece.submit(vec![ece.painted(ids[1], RED)?])?;
    ece.news()?;
    assert_eq!(ece.object(ids[1])?.color, RED);
    Ok(())
}

#[test]
fn a_hold_ends_three_seconds_after_its_last_renewal() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let ended = |e: &Event| matches!(e, Event::Held { objects, .. } if objects.is_empty());
    let mut last = Instant::now();
    for n in 0..6 {
        if n > 0 {
            thread::sleep(Duration::from_millis(900));
        }
        last = Instant::now();
        deniz.say(&Request::Hold(ids.clone()))?;
        deniz.news()?;
    }
    // Longer than one lease, and nobody saw it flicker.
    assert!(!boss.news()?.iter().any(ended));
    let edit = boss.submit(vec![boss.painted(ids[0], RED)?])?;
    let held = boss.news()?;
    assert!(matches!(refused(&held, edit), Some(Refusal::Held { .. })));
    boss.until("end of the hold", ended)?;
    let after = last.elapsed();
    let expected = Duration::from_millis(2990)..Duration::from_millis(5000);
    assert!(expected.contains(&after), "{after:?}");
    boss.submit(vec![boss.painted(ids[0], RED)?])?;
    boss.news()?;
    assert_eq!(boss.object(ids[0])?.color, RED);
    Ok(())
}

#[test]
fn others_see_what_a_person_does_until_that_person_leaves() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let who = deniz.seat.me();
    assert!(owner.seat.seen().is_empty());
    let mut picture = looking();
    picture.selection = vec![ids[0]];
    picture.moving = vec![(ids[0], cube("Cube", 3.).transform)];
    picture.activity = Activity::Playing;
    deniz.seat.present(&picture);
    wait("the picture", &mut [&mut owner, &mut deniz], |f| {
        f[0].seat.seen().contains_key(&who)
    })?;
    assert_eq!(owner.seat.seen()[&who].presence, picture);
    assert!(!deniz.seat.seen().contains_key(&who));
    // Showing a moving object to others is not the same as moving it.
    assert_eq!(owner.object(ids[0])?.transform.translation[0], 0.);
    // Someone who enters later sees it as well.
    let mut ece = party.friend(&mut owner, Role::Viewer, "Ece")?;
    wait("the picture", &mut [&mut ece], |f| {
        f[0].seat
            .seen()
            .get(&who)
            .is_some_and(|s| s.presence == picture)
    })?;
    drop(deniz);
    wait("the picture to go", &mut [&mut owner, &mut ece], |f| {
        f.iter()
            .all(|f| f.seat.seen().is_empty() && f.person("Deniz").is_ok_and(|d| !d.online))
    })?;
    Ok(())
}

#[test]
fn someone_who_only_looks_around_moves_nothing_for_the_others() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let who = deniz.me;
    let mut picture = looking();
    picture.selection = vec![ids[0]];
    picture.moving = vec![(ids[0], cube("Cube", 3.).transform)];
    let mut still = picture.clone();
    still.moving = vec![];
    let shown = |presence: &Presence| Event::Presence {
        who,
        seen: Some(presence.clone()),
    };
    deniz.say(&Request::Presence(picture.clone()))?;
    boss.until("the drag", |e| *e == shown(&picture))?;
    // The role changes in the middle of a drag, and the program of Deniz says nothing more.
    boss.say(&Request::Role {
        person: who,
        role: Role::Viewer,
    })?;
    boss.until("the end of the drag", |e| *e == shown(&still))?;
    // It does not accept the new role either.
    picture.eye = [9.; 3];
    still.eye = [9.; 3];
    deniz.say(&Request::Presence(picture))?;
    boss.until("the next picture", |e| *e == shown(&still))?;
    // Someone who enters later sees the same.
    let (mut ece, _) = guest(&party, &mut boss, Role::Editor, "Ece")?;
    ece.ever("the picture", |e| *e == shown(&still))?;
    let moved =
        |e: &&Event| matches!(e, Event::Presence { seen: Some(p), .. } if !p.moving.is_empty());
    assert_eq!(ece.events.iter().find(moved), None);
    Ok(())
}

#[test]
fn an_object_with_an_emoji_in_its_name_can_be_the_subject_of_an_ai_request() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let who = deniz.seat.me();
    // This picture consists of two others and an invisible joiner between them.
    let name = "Farmer \u{1f469}\u{200d}\u{1f33e}";
    let entity = EntityUid::generate();
    let data = cube(name, 2.);
    deniz.edit(SceneOp::SpawnEntity { entity, data })?;
    agree(&mut [&mut owner, &mut deniz])?;
    assert_eq!(owner.object(entity)?.name, name);
    let mut picture = looking();
    picture.activity = Activity::Ai(AiStage::Working);
    picture.subject = Some(name.into());
    deniz.seat.present(&picture);
    wait("an answer", &mut [&mut owner, &mut deniz], |f| {
        f[0].seat.seen().contains_key(&who) || !f[1].live()
    })?;
    assert_eq!(deniz.seat.phase(), Phase::Live);
    assert_eq!(owner.seat.seen()[&who].presence.activity, picture.activity);
    Ok(())
}

/// Red cube, a new place for it and a hut next to it, as an AI model would suggest them.
fn proposal(project: &ProjectSnapshot, id: EntityUid) -> Outcome<(Vec<SceneOp>, EntityUid)> {
    let hut = EntityUid::generate();
    let mut transform = project.entities().get(&id).ok_or("object")?.transform;
    transform.translation[2] = 6.;
    let color = RED;
    let ops = vec![
        SceneOp::SetMaterial { entity: id, color },
        SceneOp::UpdateTransform {
            entity: id,
            transform,
        },
        SceneOp::SpawnEntity {
            entity: hut,
            data: cube("Hut", 8.),
        },
    ];
    Ok((ops, hut))
}

fn suggested(project: &ProjectSnapshot, ops: &[SceneOp]) -> Outcome<Vec<Change>> {
    let mut next = project.clone();
    next.edit(ops)?;
    Ok(diff(project, &next))
}

#[test]
fn viewers_see_a_proposal_only_while_the_owner_allows_it() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    // Nobody has to remember to close them.
    let closed = |e: &Event| matches!(e, Event::Welcome(w) if !w.open_previews);
    assert!(boss.events.iter().any(closed));
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (mut can, _) = guest(&party, &mut boss, Role::Editor, "Can")?;
    let (mut ece, _) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    let who = deniz.me;
    let mut picture = looking();
    picture.activity = Activity::Ai(AiStage::Review);
    picture.subject = Some("Hut".into());
    let (ops, _) = proposal(&deniz.project, ids[0])?;
    let changes = Some(suggested(&deniz.project, &ops)?);
    deniz.say(&Request::Presence(picture.clone()))?;
    deniz.say(&Request::Preview(changes.clone()))?;
    deniz.news()?;
    let shown = Event::Preview {
        who,
        changes: changes.clone(),
    };
    let full = Event::Presence {
        who,
        seen: Some(picture.clone()),
    };
    let mut plain = picture.clone();
    plain.subject = None;
    let plain = Event::Presence {
        who,
        seen: Some(plain),
    };
    for editor in [&mut boss, &mut can] {
        editor.until("proposal", |e| *e == shown)?;
        editor.ever("picture", |e| *e == full)?;
    }
    // The viewer sees that something is going on, but not what.
    ece.ever("picture", |e| matches!(e, Event::Presence { .. }))?;
    ece.news()?;
    let secret = |e: &&Event| {
        matches!(e, Event::Preview { .. })
            || matches!(e, Event::Presence { seen: Some(p), .. } if p.subject.is_some())
    };
    assert_eq!(ece.events.iter().find(secret), None);
    assert!(ece.events.contains(&plain));
    // Someone who enters now gets the same view.
    let (late, _) = guest(&party, &mut boss, Role::Viewer, "Late")?;
    assert_eq!(late.events.iter().find(secret), None);
    assert!(late.events.contains(&plain));
    boss.say(&Request::OpenPreviews(true))?;
    boss.news()?;
    let news = ece.news()?;
    assert!(news.contains(&Event::OpenPreviews(true)));
    assert!(news.contains(&shown) && news.contains(&full));
    boss.say(&Request::OpenPreviews(false))?;
    boss.news()?;
    let news = ece.news()?;
    let changes = None;
    let gone = Event::Preview { who, changes };
    assert!(news.contains(&gone) && news.contains(&plain));
    // An editor who becomes a viewer loses the view as well.
    boss.say(&Request::Role {
        person: can.me,
        role: Role::Viewer,
    })?;
    boss.news()?;
    let news = can.news()?;
    assert!(news.contains(&gone) && news.contains(&plain));
    // All of this was only a suggestion.
    let (new, _) = guest(&party, &mut boss, Role::Viewer, "New")?;
    for visitor in [&boss, &deniz, &can, &ece, &new] {
        assert_eq!(digest(&visitor.project), digest(&project));
    }
    Ok(())
}

#[test]
fn a_slow_viewer_does_not_learn_the_subject_after_previews_were_closed() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    boss.say(&Request::OpenPreviews(true))?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (mut ece, _) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    // The reader finishes the message it already waits for, and stops after it. This is the
    // answer to a ping, so none of the edits below gets through.
    ece.deafen(true);
    ece.say(&Request::Ping(0))?;
    ece.until("answer to a ping", |e| matches!(e, Event::Pong(_)))?;
    // More than the network keeps for someone who does not read. Linux keeps up to 4 MB on
    // one computer. Edits always wait for their turn, while a newer picture or proposal can
    // replace an older one.
    let data = deniz.object(ids[0])?.clone();
    for _ in 0..12 {
        let many = (0..1500).map(|_| {
            let name = "x".repeat(64);
            let data = SceneEntity {
                name,
                ..data.clone()
            };
            change(&deniz.project, EntityUid::generate(), data)
        });
        deniz.submit(many.collect())?;
    }
    let mut picture = looking();
    picture.activity = Activity::Ai(AiStage::Working);
    picture.subject = Some("Hut".into());
    deniz.say(&Request::Presence(picture))?;
    deniz.news()?;
    boss.say(&Request::OpenPreviews(false))?;
    boss.news()?;
    ece.deafen(false);
    ece.until("end of the previews", |e| {
        matches!(e, Event::OpenPreviews(false))
    })?;
    let told =
        |e: &&Event| matches!(e, Event::Presence { seen: Some(p), .. } if p.subject.is_some());
    // Otherwise this test would prove nothing.
    let early = ece.events[..ece.next].iter().find(told);
    assert_eq!(early, None, "the connection was not slow enough");
    // Two round trips, because pictures of people wait behind all other messages.
    let mut news = ece.news()?;
    news.extend(ece.news()?);
    assert_eq!(news.iter().find(told), None);
    Ok(())
}

#[test]
fn a_proposal_disappears_when_its_author_leaves_and_changes_nothing() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    let who = deniz.seat.me();
    let before = agree(&mut [&mut owner, &mut deniz, &mut ece])?;
    let (ops, _) = proposal(&deniz.project, ids[0])?;
    let changes = suggested(&deniz.project, &ops)?;
    deniz.seat.preview(Some(changes.clone()));
    let mut everyone = [&mut owner, &mut deniz, &mut ece];
    wait("the proposal", &mut everyone, |f| {
        [0, 2]
            .iter()
            .all(|n| f[*n].seat.previews().get(&who) == Some(&changes))
    })?;
    assert_eq!(agree(&mut everyone)?, before);
    let (ticket, folder) = deniz.leave();
    wait("its end", &mut [&mut owner, &mut ece], |f| {
        f.iter().all(|f| f.seat.previews().is_empty())
    })?;
    // It does not come back with its author either.
    let mut deniz = Friend::enter(ticket, folder)?;
    wait("Deniz to return", &mut [&mut deniz], |f| f[0].live())?;
    let mut late = party.friend(&mut owner, Role::Editor, "Late")?;
    let mut everyone = [&mut owner, &mut deniz, &mut ece, &mut late];
    assert_eq!(agree(&mut everyone)?, before);
    assert!(everyone.iter().all(|f| f.seat.previews().is_empty()));
    Ok(())
}

#[test]
fn a_proposal_stays_visible_while_its_author_edits_something_else() -> Outcome {
    let (project, ids) = sample(2)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let who = deniz.me;
    let (ops, _) = proposal(&deniz.project, ids[0])?;
    let changes = suggested(&deniz.project, &ops)?;
    deniz.say(&Request::Preview(Some(changes.clone())))?;
    deniz.submit(vec![deniz.painted(ids[1], BLUE)?])?;
    deniz.news()?;
    let mut shown = None;
    for event in boss.news()? {
        if let Event::Preview { who: by, changes } = event {
            assert_eq!(by, who);
            shown = changes;
        }
    }
    assert_eq!(boss.object(ids[1])?.color, BLUE);
    assert_eq!(shown, Some(changes), "it still waits for the approval");
    Ok(())
}

#[test]
fn an_approved_proposal_reaches_everyone_and_undo_takes_only_that_back() -> Outcome {
    let (project, ids) = sample(2)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Viewer, "Ece")?;
    let who = deniz.seat.me();
    let (ops, hut) = proposal(&deniz.project, ids[0])?;
    let changes = suggested(&deniz.project, &ops)?;
    deniz.seat.preview(Some(changes));
    let mut everyone = [&mut owner, &mut deniz, &mut ece];
    wait("the proposal", &mut everyone, |f| {
        f[0].seat.previews().contains_key(&who)
    })?;
    deniz.project.edit(&ops)?;
    let sent = deniz.seat.push(&mut deniz.project);
    assert_eq!(sent, Ok(true));
    let mut everyone = [&mut owner, &mut deniz, &mut ece];
    agree(&mut everyone)?;
    wait("the end of the proposal", &mut everyone, |f| {
        f.iter().all(|f| f.seat.previews().is_empty())
    })?;
    for person in everyone {
        assert_eq!(person.object(ids[0])?.color, RED);
        assert_eq!(person.object(ids[0])?.transform.translation[2], 6.);
        assert_eq!(person.object(hut)?.name, "Hut");
    }
    // Others continue on top of it.
    owner.paint(ids[0], BLUE)?;
    owner.shift(ids[1], -4.)?;
    agree(&mut [&mut owner, &mut deniz, &mut ece])?;
    let undone = deniz.seat.step(&mut deniz.project, false);
    let Ok(Some(undone)) = undone else {
        return Err(format!("{undone:?}").into());
    };
    let kept = Conflict {
        target: Target::Object("Ana".into(), ids[0]),
        clash: Clash::Fields(vec!["color".into()]),
        by: None,
    };
    assert_eq!(undone.kept, [kept]);
    let mut everyone = [&mut owner, &mut deniz, &mut ece];
    agree(&mut everyone)?;
    for person in everyone {
        assert_eq!(person.object(ids[0])?.color, BLUE);
        assert_eq!(person.object(ids[0])?.transform.translation[2], 0.);
        assert_eq!(person.object(ids[1])?.transform.translation[0], -4.);
        assert!(person.object(hut).is_err());
    }
    Ok(())
}

// Privacy.

/// Collect the names of all fields. Identities and scene names are content.
fn fields(value: &Value, scene: &str, into: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                if name != scene && Uuid::try_parse(name).is_err() {
                    into.insert(name.clone());
                }
                fields(value, scene, into);
            }
        }
        Value::Array(list) => list.iter().for_each(|v| fields(v, scene, into)),
        _ => {}
    }
}

/// Every struct is written out completely, so a new field does not compile without a look
/// at this file.
struct Samples {
    id: EntityUid,
    who: Uuid,
    key: Key,
    object: SceneEntity,
    presence: Presence,
    info: FileInfo,
    person: Person,
    changes: Vec<Change>,
    project: ProjectSnapshot,
}

const OTHER_SCENE: &str = "Cave";

impl Samples {
    fn new() -> Outcome<Self> {
        let [id, image, sound] = [(); 3].map(|()| EntityUid::generate());
        let who = Uuid::new_v4();
        let transform = Transform {
            translation: [1.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        };
        let object = SceneEntity {
            components: Components {
                parent: Some(EntityUid::generate()),
                hidden: true,
                locked: true,
                empty: true,
                camera: true,
                light: true,
                collider: true,
                walkable: true,
                hud: true,
                texture: Some(image),
                sound: Some(sound),
            },
            gameplay: Some(Gameplay::Collectible { points: Some(3) }),
            name: "Tower".into(),
            shape: Shape::Mesh(EntityUid::generate()),
            transform,
            color: RED,
        };
        let light = Lighting {
            azimuth_degrees: 10.,
            elevation_degrees: 20.,
            illuminance_lux: 30.,
            color: [1.; 3],
        };
        let resource = |name: &str, kind| Resource {
            source: EntityUid::generate(),
            digest: [1; 32],
            name: name.into(),
            kind,
            scale: 1.,
            z_up: true,
            preserve_tint: true,
            looped: true,
            gain_db: -3,
        };
        let changes = vec![
            Change::Scene {
                name: "Ana".into(),
                exists: true,
            },
            Change::Object {
                scene: "Ana".into(),
                id,
                before: Some(Box::new(object.clone())),
                after: Some(Box::new(object.clone())),
            },
            Change::Light {
                scene: "Ana".into(),
                before: light,
                after: light,
            },
            Change::Resource {
                id,
                before: Some(resource("a.png", Kind::Texture)),
                after: Some(resource("a.png", Kind::Texture)),
            },
            Change::Startup {
                before: "Ana".into(),
                after: "Ana".into(),
            },
            Change::Keys {
                before: false,
                after: true,
            },
        ];
        let mut project = ProjectSnapshot::default();
        let mut parent = object.clone();
        parent.components.parent = None;
        parent.shape = Shape::Cube;
        for (id, value) in [
            (image, resource("a.png", Kind::Texture)),
            (sound, resource("a.wav", Kind::Audio)),
        ] {
            let value = Some(value);
            project.edit(&[SceneOp::Resource { id, value }])?;
        }
        let (entity, data) = (id, parent);
        project.edit(&[SceneOp::SpawnEntity { entity, data }])?;
        let command = SceneCommand::New(OTHER_SCENE.into());
        project.edit(&[SceneOp::Scene { command }])?;
        project.open_startup()?;
        Ok(Self {
            id,
            who,
            key: Key {
                id: [1; 16],
                secret: [2; 32],
            },
            object,
            presence: Presence {
                scene: "Ana".into(),
                eye: [0.; 3],
                target: [0.; 3],
                cursor: Some([0.; 3]),
                selection: vec![id],
                moving: vec![(id, transform)],
                activity: Activity::Ai(AiStage::Working),
                subject: Some("Tower".into()),
            },
            info: FileInfo {
                id,
                digest: [1; 32],
                size: 5,
                kind: FileKind::Model,
            },
            person: Person {
                id: who,
                name: "Deniz".into(),
                color: 1,
                role: Role::Editor,
                online: true,
            },
            changes,
            project,
        })
    }

    fn edit(&self) -> Edit {
        Edit {
            id: self.who,
            changes: self.changes.clone(),
        }
    }

    fn requests(&self) -> Vec<Request> {
        vec![
            Request::Hello(Hello {
                name: "Deniz".into(),
                key: Some(self.key.clone()),
                resume: Some(Resume {
                    epoch: self.who,
                    seq: 1,
                    waiting: vec![self.who],
                }),
            }),
            Request::Submit(self.edit()),
            Request::Presence(self.presence.clone()),
            Request::Hold(vec![self.id]),
            Request::Preview(Some(self.changes.clone())),
            Request::Offer(self.info),
            Request::Fetch {
                digest: [1; 32],
                offset: 1,
            },
            Request::Invite {
                role: Role::Editor,
                hours: 1,
                uses: 1,
            },
            Request::Revoke([1; 16]),
            Request::Role {
                person: self.who,
                role: Role::Editor,
            },
            Request::Remove(self.who),
            Request::OpenPreviews(true),
            Request::Ping(1),
            Request::Leave,
        ]
    }

    fn refusals(&self) -> Vec<Refusal> {
        let scene = || "Ana".to_owned();
        let targets = [
            Target::Scene(scene()),
            Target::Object(scene(), self.id),
            Target::Light(scene()),
            Target::Resource(self.id),
            Target::Startup,
            Target::Keys,
        ];
        let clashes = [
            Clash::Fields(vec!["color".into()]),
            Clash::Gone,
            Clash::Exists,
            Clash::InUse,
            Clash::Locked,
            Clash::Gone,
        ];
        let conflicts = targets.into_iter().zip(clashes);
        let conflicts = conflicts.map(|(target, clash)| Conflict {
            target,
            clash,
            by: Some(self.who),
        });
        vec![
            Refusal::Conflict(conflicts.collect()),
            Refusal::Held {
                object: self.id,
                by: self.who,
            },
            Refusal::ReadOnly,
            Refusal::Limit,
            Refusal::Storage,
            Refusal::Invalid,
        ]
    }

    fn events(&self) -> Vec<Event> {
        let who = self.who;
        let mut events = vec![
            Event::Denied(Denial::Removed),
            Event::Welcome(Box::new(Welcome {
                you: who,
                name: "Forest".into(),
                epoch: who,
                people: vec![self.person.clone()],
                files: vec![self.info],
                flames: vec![self.id],
                open_previews: true,
            })),
            Event::Snapshot {
                seq: 1,
                project: Box::new(self.project.clone()),
                settled: vec![who],
            },
            Event::Commit(Commit {
                seq: 1,
                author: who,
                edit: self.edit(),
            }),
            Event::Live {
                seq: 1,
                digest: [1; 32],
            },
            Event::People(vec![self.person.clone()]),
            Event::Presence {
                who,
                seen: Some(self.presence.clone()),
            },
            Event::Held {
                who,
                objects: vec![self.id],
            },
            Event::HoldRefused { by: who },
            Event::Preview {
                who,
                changes: Some(self.changes.clone()),
            },
            Event::OpenPreviews(true),
            Event::File(self.info),
            Event::Files(vec![self.info]),
            Event::Missing([1; 32]),
            Event::Want {
                digest: [1; 32],
                offset: 1,
            },
            Event::Stored(self.info),
            Event::NoSpace(self.info),
            Event::Invitations(vec![Invitation {
                key: self.key.clone(),
                role: Role::Editor,
                expires: 1,
                uses: 1,
                revoked: false,
            }]),
            Event::Pong(1),
        ];
        let refusals = self.refusals().into_iter();
        events.extend(refusals.map(|why| Event::Refused { id: who, why }));
        events
    }
}

/// Name of a request. A new one does not compile until someone adds it here, and the test
/// fails until there is a sample of it.
fn request_name(request: &Request) -> &'static str {
    match request {
        Request::Hello(_) => "hello",
        Request::Submit(_) => "submit",
        Request::Presence(_) => "presence",
        Request::Hold(_) => "hold",
        Request::Preview(_) => "preview",
        Request::Offer(_) => "offer",
        Request::Fetch { .. } => "fetch",
        Request::Invite { .. } => "invite",
        Request::Revoke(_) => "revoke",
        Request::Role { .. } => "role",
        Request::Remove(_) => "remove",
        Request::OpenPreviews(_) => "open_previews",
        Request::Ping(_) => "ping",
        Request::Leave => "leave",
    }
}

fn event_name(event: &Event) -> &'static str {
    match event {
        Event::Denied(_) => "denied",
        Event::Welcome(_) => "welcome",
        Event::Snapshot { .. } => "snapshot",
        Event::Commit(_) => "commit",
        Event::Live { .. } => "live",
        Event::Refused { .. } => "refused",
        Event::People(_) => "people",
        Event::Presence { .. } => "presence",
        Event::Held { .. } => "held",
        Event::HoldRefused { .. } => "hold_refused",
        Event::Preview { .. } => "preview",
        Event::OpenPreviews(_) => "open_previews",
        Event::File(_) => "file",
        Event::Files(_) => "files",
        Event::Missing(_) => "missing",
        Event::Want { .. } => "want",
        Event::Stored(_) => "stored",
        Event::NoSpace(_) => "no_space",
        Event::Invitations(_) => "invitations",
        Event::Pong(_) => "pong",
    }
}

/// Fields of an object, of its components and of the change around it.
const CHANGE: &str = "after azimuth_degrees before camera collider color components \
    digest elevation_degrees empty exists gain_db gameplay hidden hud id illuminance_lux keys kind \
    light locked looped mesh name object parent points preserve_tint resource role rotation scale \
    scene shape sound source startup texture transform translation walkable z_up";

/// Fields of every request, by name. A longer list needs a decision about privacy.
const REQUESTS: [(&str, &str); 14] = [
    ("hello", "epoch id key name resume secret seq waiting"),
    ("submit", "changes id +change"),
    (
        "presence",
        "activity ai cursor eye moving rotation scale scene selection subject target translation",
    ),
    ("hold", ""),
    ("preview", "+change"),
    ("offer", "digest id kind size"),
    ("fetch", "digest offset"),
    ("invite", "hours role uses"),
    ("revoke", ""),
    ("role", "person role"),
    ("remove", ""),
    ("open_previews", ""),
    ("ping", ""),
    ("leave", ""),
];

/// Fields of every event, by name.
const EVENTS: [(&str, &str); 20] = [
    ("denied", ""),
    (
        "welcome",
        "color digest epoch files flames id kind name online open_previews people role size you",
    ),
    (
        "snapshot",
        "active alternate_keys entities inactive lighting project resources revision scenes seq \
         settled +content",
    ),
    ("commit", "author changes edit id seq +change"),
    ("live", "digest seq"),
    (
        "refused",
        "by clash conflict fields held id light object resource scene target why",
    ),
    ("people", "color id name online role"),
    (
        "presence",
        "activity ai cursor eye moving rotation scale scene seen selection subject target \
         translation who",
    ),
    ("held", "objects who"),
    ("hold_refused", "by"),
    ("preview", "changes who +change"),
    ("open_previews", ""),
    ("file", "digest id kind size"),
    ("files", "digest id kind size"),
    ("missing", ""),
    ("want", "digest offset"),
    ("stored", "digest id kind size"),
    ("no_space", "digest id kind size"),
    ("invitations", "expires id key revoked role secret uses"),
    ("pong", ""),
];

/// Words of a list. Two short forms stand for the content of a project.
fn words(list: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for word in list.split_whitespace() {
        match word {
            "+change" => out.extend(words(CHANGE)),
            // A whole project has no before and after.
            "+content" => out.extend(words(CHANGE).into_iter().filter(|w| {
                !matches!(
                    w.as_str(),
                    "after"
                        | "before"
                        | "exists"
                        | "id"
                        | "keys"
                        | "mesh"
                        | "object"
                        | "resource"
                        | "scene"
                )
            })),
            word => {
                out.insert(word.to_owned());
            }
        }
    }
    out
}

type Named = BTreeMap<String, BTreeSet<String>>;

fn collect<T: serde::Serialize>(
    samples: &[T],
    name: impl Fn(&T) -> &'static str,
) -> Outcome<Named> {
    let mut out = Named::new();
    for sample in samples {
        let data = encode(sample).ok_or("encode")?;
        let value: Value = serde_json::from_slice(&data)?;
        let name = name(sample);
        let list = out.entry(name.into()).or_default();
        match &value {
            // The outer name is the kind of the message itself.
            Value::Object(map) => {
                let inner = map.get(name).ok_or("a message has another name")?;
                fields(inner, OTHER_SCENE, list);
            }
            other => assert_eq!(other, name),
        }
    }
    Ok(out)
}

fn listed(list: &[(&str, &str)]) -> Named {
    let list = list.iter();
    list.map(|(name, fields)| ((*name).to_owned(), words(fields)))
        .collect()
}

#[test]
fn every_transmitted_field_is_on_the_list() -> Outcome {
    let samples = Samples::new()?;
    assert!(samples.presence.valid());
    let (sent, received) = (samples.requests(), samples.events());
    // The samples are what really travels, so both sides understand them.
    for request in &sent {
        let data = encode(request).ok_or("encode")?;
        assert_eq!(serde_json::from_slice::<Request>(&data)?, *request);
    }
    for event in &received {
        let data = encode(event).ok_or("encode")?;
        assert_eq!(serde_json::from_slice::<Event>(&data)?, *event);
    }
    assert_eq!(collect(&sent, request_name)?, listed(&REQUESTS));
    let received = collect(&received, event_name)?;
    assert_eq!(received, listed(&EVENTS));
    // Keys only travel to the room, and invitations only to the owner.
    for (name, fields) in &received {
        let secret = fields.contains("key") || fields.contains("secret");
        assert_eq!(secret, name == "invitations", "{name}");
    }
    let forbidden = [
        "account", "address", "api", "balance", "chat", "credit", "dir", "email", "folder", "host",
        "login", "message", "model", "password", "path", "port", "prompt", "provider", "text",
        "token", "user",
    ];
    let all: BTreeSet<_> = [listed(&REQUESTS), received]
        .into_iter()
        .flat_map(|named| named.into_values().flatten())
        .collect();
    for field in all.iter().filter(|f| *f != "texture") {
        let word = forbidden.iter().find(|word| field.contains(*word));
        assert_eq!(word, None, "{field} could carry something private");
    }
    // Nothing unknown can travel along with a known message either.
    for (request, place) in [
        (hello("Deniz", None), "hello"),
        (Request::Presence(samples.presence.clone()), "presence"),
        (Request::Submit(samples.edit()), "submit"),
        (Request::Offer(samples.info), "offer"),
    ] {
        let mut value = serde_json::to_value(request)?;
        value[place]["prompt"] = json!("make a hut");
        assert!(serde_json::from_value::<Request>(value).is_err(), "{place}");
    }
    Ok(())
}

#[test]
fn an_unknown_field_inside_shared_content_is_not_passed_on() -> Outcome {
    let (project, ids) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (deniz, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let samples = Samples::new()?;
    let object = change(&deniz.project, ids[0], samples.object.clone());
    let mut changes = samples.changes.iter();
    let resource = changes.find(|c| matches!(c, Change::Resource { .. }));
    let mut resource = resource.cloned().ok_or("resource")?;
    if let Change::Resource { before, .. } = &mut resource {
        *before = None;
    }
    drop(deniz);
    for (change, kind) in [(object, "object"), (resource, "resource")] {
        let mut deniz = Visitor::enter(&party.address, &own, None, "Deniz")?;
        let mut value = serde_json::to_value(Request::Preview(Some(vec![change])))?;
        let data = value["preview"][0][kind]["after"].as_object_mut();
        data.ok_or("content")?
            .insert("note".into(), json!("private-note-5512"));
        deniz.text(serde_json::to_vec(&value)?);
        // The room either refuses it or drops the field.
        let end = Instant::now() + PATIENCE;
        deniz.say(&Request::Ping(9))?;
        while !deniz.over && !deniz.events.contains(&Event::Pong(9)) {
            assert!(Instant::now() < end, "no answer");
            deniz.listen()?;
        }
    }
    boss.news()?;
    let heard = boss.heard.concat();
    assert!(!contains(&heard, b"private-note-5512"));
    Ok(())
}

fn contains(data: &[u8], wanted: &[u8]) -> bool {
    data.windows(wanted.len()).any(|w| w == wanted)
}

/// Everything about the computer and the keys of a room that must stay there.
fn private(folder: &Path, room: &Path) -> Outcome<Vec<(String, String)>> {
    let secret = saved(room, "room.json")?["identity"]["private"].take();
    assert_eq!(secret.as_array().map(Vec::len), Some(32));
    let people = saved(room, "people.json")?;
    let path = folder.to_string_lossy().into_owned();
    let escaped = serde_json::to_string(&path)?;
    let mut out = vec![
        ("a path".into(), path.replace('\\', "/")),
        ("a path".into(), escaped.trim_matches('"').to_owned()),
        ("a path".into(), path),
        ("the key of the room".into(), secret.to_string()),
    ];
    for (list, what) in [("members", "a person"), ("invites", "an invitation")] {
        let entries = people[list].as_array().ok_or("list")?;
        assert!(!entries.is_empty());
        for entry in entries {
            let secret = &entry["key"]["secret"];
            assert_eq!(secret.as_array().map(Vec::len), Some(32));
            out.push((format!("the secret of {what}"), secret.to_string()));
            out.push((
                format!("the key name of {what}"),
                entry["key"]["id"].to_string(),
            ));
        }
    }
    Ok(out)
}

#[test]
fn a_second_person_receives_nothing_private_during_an_ai_session() -> Outcome {
    const MARK: &str = "zq-private-7391";
    let dir = tempfile::tempdir()?;
    let (project, ids) = sample(2)?;
    let owner_key = Key::generate().ok_or("random")?;
    let id = Uuid::new_v4();
    let folder = dir.path().join(format!("{MARK} room"));
    let setup = Setup {
        id,
        name: "Forest".into(),
        project: project.clone(),
        flames: vec![ids[1]],
        owner: "Samet".into(),
        key: owner_key.clone(),
        files: vec![],
    };
    let identity = create(&folder, setup)?;
    let host = Host::start(&folder, local(0))?;
    let address = Address {
        room: id,
        identity,
        hosts: vec!["127.0.0.1".into()],
        port: host.address().port(),
    };
    let (name, title) = ("Samet".into(), "Forest".into());
    let ticket = Ticket::owner(address.clone(), owner_key, name, title, project);
    let mut owner = Friend::enter(ticket, dir.path().join(format!("{MARK} ticket")))?;
    wait("the owner", &mut [&mut owner], |f| f[0].live())?;
    owner.seat.manage(&Request::OpenPreviews(true));
    // One person who edits and one who only looks. Both write down every byte.
    let mut others = vec![];
    for (n, role) in [Role::Editor, Role::Viewer].into_iter().enumerate() {
        let (hours, uses) = (2, 3);
        owner.seat.manage(&Request::Invite { role, hours, uses });
        wait("an invitation", &mut [&mut owner], |f| {
            f[0].seat.invitations().len() == n + 1
        })?;
        let invite = owner.seat.invitations()[n].key.clone();
        let own = Key::generate().ok_or("random")?;
        let name = ["Deniz", "Ece"][n];
        others.push(Visitor::enter(&address, &invite, Some(&own), name)?);
    }
    // The owner asks an AI model, looks at the proposal and applies it.
    let mut picture = looking();
    picture.activity = Activity::Ai(AiStage::Working);
    picture.subject = Some("Hut".into());
    owner.seat.present(&picture);
    let content = b"glTF of a generated hut".repeat(100);
    let info = FileInfo {
        id: EntityUid::generate(),
        digest: Sha256::digest(&content).into(),
        size: content.len() as u64,
        kind: FileKind::Model,
    };
    owner.seat.provide(info, Arc::new(content.clone()));
    let (ops, hut) = proposal(&owner.project, ids[0])?;
    owner.seat.preview(Some(suggested(&owner.project, &ops)?));
    for other in &mut others {
        other.until("proposal", |e| {
            matches!(
                e,
                Event::Preview {
                    changes: Some(_),
                    ..
                }
            )
        })?;
        other.ever("picture", |e| matches!(e, Event::Presence { .. }))?;
    }
    owner.project.edit(&ops)?;
    let sent = owner.seat.push(&mut owner.project);
    assert_eq!(sent, Ok(true));
    // Also what follows a mistake: a conflict, a held object, a refused hold and an undo.
    let stale = others[0].painted(ids[0], BLUE)?;
    for other in &mut others {
        other.until("commit", |e| matches!(e, Event::Commit(_)))?;
        assert_eq!(other.object(hut)?.name, "Hut");
    }
    others[0].submit(vec![stale])?;
    let conflict = others[0].until("conflict", |e| matches!(e, Event::Refused { .. }))?;
    assert!(matches!(
        conflict,
        Event::Refused {
            why: Refusal::Conflict(_),
            ..
        }
    ));
    owner.seat.hold([ids[1]].into(), Instant::now());
    others[0].until("hold", |e| matches!(e, Event::Held { .. }))?;
    others[0].submit(vec![others[0].painted(ids[1], BLUE)?])?;
    others[0].say(&Request::Hold(vec![ids[1]]))?;
    others[0].until("refused hold", |e| matches!(e, Event::HoldRefused { .. }))?;
    wait("the upload", &mut [&mut owner], |f| {
        f[0].settled() && f[0].seat.files().contains(&info)
    })?;
    let undone = owner.seat.step(&mut owner.project, false);
    assert!(matches!(undone, Ok(Some(_))), "{undone:?}");
    for other in &mut others {
        other.until("undo", |e| matches!(e, Event::Commit(_)))?;
        let (digest, offset) = (info.digest, 0);
        other.say(&Request::Fetch { digest, offset })?;
        let end = Instant::now() + PATIENCE;
        while !other.heard.contains(&content) && Instant::now() < end {
            other.listen()?;
        }
        assert!(other.heard.contains(&content), "the file did not arrive");
    }
    owner.seat.manage(&Request::Remove(others[1].me));
    assert_eq!(others[1].end()?, Some(Denial::Removed));
    drop(owner.leave());
    others[0].until(
        "goodbye",
        |e| matches!(e, Event::People(p) if p.iter().any(|p| p.role == Role::Owner && !p.online)),
    )?;
    host.close()?;
    assert_eq!(others[0].end()?, Some(Denial::Closed));

    let mut secrets = private(dir.path(), &folder)?;
    secrets.push(("the marker".into(), MARK.into()));
    for (n, other) in others.iter().enumerate() {
        let heard = other.heard.concat();
        // The search works on this data at all.
        for shared in ["Forest", "Samet", "Hut", "Cube 01", "working"] {
            assert!(contains(&heard, shared.as_bytes()), "{shared}");
        }
        for (what, secret) in &secrets {
            assert!(!contains(&heard, secret.as_bytes()), "{n} received {what}");
        }
        let owner_only = |e: &Event| matches!(e, Event::Invitations(_));
        assert!(!other.events.iter().any(owner_only));
    }
    Ok(())
}

#[test]
fn only_the_owner_receives_invitations() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut editor, own) = guest(&party, &mut boss, Role::Editor, "Deniz")?;
    let (mut viewer, _) = guest(&party, &mut boss, Role::Viewer, "Ece")?;
    let secret = boss.invite(Role::Editor, 4)?;
    boss.say(&Request::Revoke(secret.id))?;
    boss.news()?;
    let text = serde_json::to_string(&secret.secret)?;
    assert!(contains(&boss.heard.concat(), text.as_bytes()));
    // The key of a person is not even shown to the owner.
    let key = serde_json::to_string(&own.secret)?;
    assert!(!contains(&boss.heard.concat(), key.as_bytes()));
    editor.news()?;
    viewer.news()?;
    // Entering again is another chance to receive too much.
    let again = Visitor::enter(&party.address, &own, None, "Deniz")?;
    for visitor in [&editor, &viewer, &again] {
        let heard = visitor.heard.concat();
        for text in [&text, &key] {
            assert!(!contains(&heard, text.as_bytes()));
        }
        let invitations = |e: &Event| matches!(e, Event::Invitations(_));
        assert!(!visitor.events.iter().any(invitations));
    }
    Ok(())
}

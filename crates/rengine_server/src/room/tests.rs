//! Rules of a room that need no network.

use std::{
    fs,
    pin::pin,
    task::{Context, Poll, Waker},
};

use rengine_collab::{
    change::Conflict,
    message::{FileInfo, FileKind, MAX_FILE_COUNT},
    outbox::Next,
};
use rengine_core::{Kind, Lighting, ProjectSnapshot, Resource, SceneEntity, Shape};
use sha2::{Digest, Sha256};

use super::*;
use crate::{
    Setup, create,
    sample::{Outcome, cube, listed, scene, spawn},
};

/// One side of a connection without a network.
struct Someone {
    me: Visitor,
    link: Arc<Link>,
    key: Key,
}

impl Someone {
    fn id(&self) -> Uuid {
        self.me.person
    }

    /// Everything the room said since the last time.
    fn heard(&self) -> Outcome<Vec<Event>> {
        let mut heard = vec![];
        loop {
            let next = pin!(self.link.outbox.next());
            let next = next.poll(&mut Context::from_waker(Waker::noop()));
            let Poll::Ready(Next::Message(data)) = next else {
                return Ok(heard);
            };
            heard.push(serde_json::from_slice(&data)?);
        }
    }
}

/// Come in with an invitation, or without one if the key is known.
fn enter(room: &mut Room, invite: &Key, own: Key, name: &str) -> Result<Someone, Denial> {
    let link = Arc::new(Link::default());
    let hello = Hello {
        name: name.into(),
        key: Some(own.clone()),
        resume: None,
    };
    let me = room.enter(&invite.id, &hello, link.clone(), Instant::now(), clock())?;
    Ok(Someone { me, link, key: own })
}

struct Stage {
    dir: tempfile::TempDir,
    room: Room,
}

impl Stage {
    fn new(project: ProjectSnapshot) -> Outcome<(Self, Someone)> {
        let dir = tempfile::tempdir()?;
        let key = Key::generate().ok_or("random")?;
        let setup = Setup {
            id: Uuid::new_v4(),
            name: "Forest".into(),
            project,
            flames: vec![],
            owner: "Samet".into(),
            key: key.clone(),
            files: vec![],
        };
        create(dir.path(), setup)?;
        let mut room = Room::open(dir.path())?;
        let owner =
            enter(&mut room, &key.clone(), key, "Samet").map_err(|why| format!("{why:?}"))?;
        Ok((Self { dir, room }, owner))
    }

    fn say(&mut self, who: &Someone, request: Request) -> Outcome {
        let result = self.room.message(who.me, request, Instant::now());
        result.map_err(|why| format!("{why:?}").into())
    }

    /// Another editor.
    fn join(&mut self, owner: &Someone, name: &str) -> Outcome<Someone> {
        let role = Role::Editor;
        let (hours, uses) = (1, 1);
        self.say(owner, Request::Invite { role, hours, uses })?;
        let invite = self.room.people.invites.last().ok_or("invitation")?;
        let (invite, own) = (invite.key.clone(), Key::generate().ok_or("random")?);
        enter(&mut self.room, &invite, own, name).map_err(|why| format!("{why:?}").into())
    }

    /// Returns why the room refused.
    fn submit(&mut self, who: &Someone, changes: Vec<Change>) -> Outcome<Option<Refusal>> {
        who.heard()?;
        self.say(who, Request::Submit(Edit::new(changes)))?;
        let refusal = who.heard()?.into_iter().find_map(|event| match event {
            Event::Refused { why, .. } => Some(why),
            _ => None,
        });
        Ok(refusal)
    }

    /// Returns whether the room took the file.
    fn upload(&mut self, who: &Someone, info: FileInfo, data: &[u8]) -> Outcome<bool> {
        who.heard()?;
        self.say(who, Request::Offer(info))?;
        let mut heard = who.heard()?;
        let (digest, offset) = (info.digest, 0);
        if heard.contains(&Event::Want { digest, offset }) {
            assert!(self.room.part(who.me, &digest, offset, data));
            heard = who.heard()?;
        }
        Ok(heard.contains(&Event::Stored(info)))
    }
}

/// Change an object that looks as it did when it was created.
fn edited(created: &Change, edit: impl Fn(&mut SceneEntity)) -> Outcome<Change> {
    let Change::Object {
        scene, id, after, ..
    } = created
    else {
        return Err("no object".into());
    };
    let mut next = after.clone();
    edit(next.as_deref_mut().ok_or("deleted")?);
    Ok(Change::Object {
        scene: scene.clone(),
        id: *id,
        before: after.clone(),
        after: next,
    })
}

fn conflicts(refusal: Option<Refusal>) -> Outcome<Vec<Conflict>> {
    match refusal {
        Some(Refusal::Conflict(conflicts)) => Ok(conflicts),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn every_conflict_names_the_person_behind_it() -> Outcome {
    let trees: Vec<_> = (0..2000).map(|_| spawn("Ana", cube("Tree"))).collect();
    let lamp = spawn("Cave", cube("Lamp"));
    let mut project = ProjectSnapshot::default();
    change::write(&mut project, &trees)?;
    change::write(&mut project, &[scene("Cave", true), lamp.clone()])?;
    let (mut stage, owner) = Stage::new(project)?;
    let ada = stage.join(&owner, "Ada")?;
    let bora = stage.join(&owner, "Bora")?;

    // Ada paints everything, then Bora gives the first tree a name.
    let paint = |color: f32| -> Outcome<Vec<_>> {
        let paint = |tree| edited(tree, |data| data.color = [color; 3]);
        trees.iter().map(paint).collect()
    };
    assert_eq!(stage.submit(&ada, paint(0.25)?)?, None);
    let name = |name: &str| edited(&trees[0], |data| data.name = name.into());
    assert_eq!(stage.submit(&bora, vec![name("Oak")?])?, None);

    // The owner did not see any of it. The newer name is not in the way of a color.
    let list = conflicts(stage.submit(&owner, paint(0.75)?)?)?;
    assert_eq!(list.len(), MAX_CONFLICTS);
    for conflict in list {
        assert_eq!(conflict.clash, Clash::Fields(vec!["color".into()]));
        assert_eq!(conflict.by, Some(ada.id()));
    }
    let both = edited(&trees[0], |data| {
        data.color = [0.75; 3];
        data.name = "Pine".into();
    })?;
    let list = conflicts(stage.submit(&owner, vec![both])?)?;
    assert_eq!((list.len(), list[0].by), (1, Some(bora.id())));

    // Nothing in a deleted scene exists for an edit of the scene itself.
    let empty = vec![lamp.clone().inverse(), scene("Cave", false)];
    assert_eq!(stage.submit(&bora, empty)?, None);
    let sun = |scene: &str| Change::Light {
        scene: scene.into(),
        before: Default::default(),
        after: Lighting {
            illuminance_lux: 20_000.,
            ..Default::default()
        },
    };
    let late = vec![spawn("Cave", cube("Bat")), sun("Cave")];
    let list = conflicts(stage.submit(&owner, late)?)?;
    assert_eq!(list.len(), 2);
    for conflict in list {
        assert_eq!(
            (conflict.clash, conflict.by),
            (Clash::Gone, Some(bora.id()))
        );
    }
    // It is nobody's fault that a scene never existed.
    let nowhere = conflicts(stage.submit(&owner, vec![sun("Moon")])?)?;
    assert_eq!(nowhere[0].by, None);
    Ok(())
}

#[test]
fn an_edit_that_breaks_the_project_leaves_no_trace() -> Outcome {
    let (mut stage, owner) = Stage::new(ProjectSnapshot::default())?;
    let hut = spawn("Ana", cube("Hut"));
    assert_eq!(stage.submit(&owner, vec![hut.clone()])?, None);
    let path = stage.dir.path().join("journal.jsonl");
    let journal = fs::read(&path)?;
    let mut flat = cube("Flat");
    flat.transform.scale = [0.; 3];
    let bad = vec![spawn("Ana", cube("Well")), spawn("Ana", flat)];
    assert_eq!(stage.submit(&owner, bad)?, Some(Refusal::Invalid));
    assert_eq!(fs::read(&path)?, journal);
    let paint = edited(&hut, |data| data.color = [0.25; 3])?;
    assert_eq!(stage.submit(&owner, vec![paint])?, None);
    assert_eq!(stage.room.size, Size::of(&stage.room.record.project));
    let digest = change::digest(&stage.room.record.project);
    // The program ends without a word.
    let Stage { dir, room } = stage;
    drop(room);
    let again = Room::open(dir.path())?;
    assert_eq!(again.record.seq, 2);
    assert_eq!(change::digest(&again.record.project), digest);
    Ok(())
}

#[test]
fn a_file_that_nobody_uses_makes_space_when_it_is_old() -> Outcome {
    let (mut stage, owner) = Stage::new(ProjectSnapshot::default())?;
    let file = |n: usize| {
        let data = format!("model {n}").into_bytes();
        let info = FileInfo {
            id: EntityUid::generate(),
            digest: Sha256::digest(&data).into(),
            size: data.len() as u64,
            kind: FileKind::Model,
        };
        (info, data)
    };
    let mut files: Vec<_> = (1..MAX_FILE_COUNT).map(file).collect();
    // The same content under another name.
    let (first, data) = files[0].clone();
    let id = EntityUid::generate();
    files.push((FileInfo { id, ..first }, data));
    for (info, data) in &files {
        assert!(stage.upload(&owner, *info, data)?);
    }
    let (imported, generated) = (files[0].0, files[1].0);
    let entry = Resource {
        source: imported.id,
        digest: imported.digest,
        ..listed("fox.glb", Kind::Model)
    };
    let add = Change::Resource {
        id: EntityUid::generate(),
        before: None,
        after: Some(entry),
    };
    let shape = Shape::Mesh(generated.id);
    let object = spawn(
        "Ana",
        SceneEntity {
            shape,
            ..cube("Hut")
        },
    );
    assert_eq!(stage.submit(&owner, vec![add, object])?, None);

    // The edits that use the others can still be on their way.
    let (info, data) = file(1000);
    assert!(!stage.upload(&owner, info, &data)?);
    assert_eq!(stage.room.people.files.len(), MAX_FILE_COUNT);
    stage.room.fresh.clear();
    let ada = stage.join(&owner, "Ada")?;
    ada.heard()?;
    assert!(stage.upload(&owner, info, &data)?);
    let left = vec![imported, generated, info];
    assert_eq!(stage.room.people.files, left);
    assert_eq!(fs::read_dir(stage.dir.path().join(FILES))?.count(), 3);
    assert!(ada.heard()?.contains(&Event::Files(left[..2].to_vec())));
    Ok(())
}

#[test]
fn a_checkpoint_follows_some_time_after_an_edit() -> Outcome {
    let (mut stage, owner) = Stage::new(ProjectSnapshot::default())?;
    let now = Instant::now();
    assert!(stage.room.tick(now).is_none());
    assert_eq!(stage.submit(&owner, vec![spawn("Ana", cube("Hut"))])?, None);
    let path = stage.dir.path().join("room.json");
    let before = fs::read(&path)?;
    let work = stage.room.tick(now).ok_or("the journal waits")?;
    stage.room.done(&work.run());
    assert_eq!(fs::read(&path)?, before);
    assert!(stage.room.tick(now).is_none());
    // The disk refuses, and the room does not ask again in every moment.
    let next = stage.dir.path().join("room.next");
    fs::create_dir(&next)?;
    let work = stage.room.tick(now + CHECKPOINT).ok_or("a checkpoint")?;
    stage.room.done(&work.run());
    assert!(stage.room.tick(now + CHECKPOINT).is_none());
    fs::remove_dir(&next)?;
    let work = stage.room.tick(now + 2 * CHECKPOINT).ok_or("once more")?;
    stage.room.done(&work.run());
    assert_ne!(fs::read(&path)?, before);
    assert!(stage.room.tick(now + 3 * CHECKPOINT).is_none());
    Ok(())
}

#[test]
fn nobody_comes_into_a_closed_room() -> Outcome {
    let (mut stage, owner) = Stage::new(ProjectSnapshot::default())?;
    stage.room.close()?;
    let last = Event::Denied(Denial::Closed);
    assert_eq!(owner.heard()?.last(), Some(&last));
    let key = owner.key.clone();
    let again = enter(&mut stage.room, &key.clone(), key, "Samet");
    assert_eq!(again.err(), Some(Denial::Closed));
    let late = stage
        .room
        .message(owner.me, Request::Ping(1), Instant::now());
    assert_eq!(late, Err(Denial::Replaced));
    Ok(())
}

//! Many people, a bad network and random work. Whatever happens on the way, everyone ends
//! with the same project, and every edit is either part of it once or was refused.
//!
//! A run depends on its seed only. `ROOM_SEED=17 cargo test -p rengine_collab --test
//! convergence` repeats a single one.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    ops::AddAssign,
    sync::atomic::{AtomicU64, Ordering},
    thread,
};

use rengine_collab::{
    change::{Change, Edit, Policy, Refusal, diff, digest, resolve, write},
    message::{Commit, Event, Hello, Request, Welcome},
    past::Past,
    replica::{Replica, Step},
};
use rengine_core::{
    Components, EntityUid, Gameplay, Kind, Lighting, ProjectSnapshot, Resource, SceneCommand,
    SceneEntity, SceneError, SceneOp, Shape, Transform,
};
use serde_json::Value;
use uuid::Uuid;

type Outcome = Result<(), Box<dyn Error>>;
type Attempt<T> = Result<T, Box<dyn Error>>;

const SEEDS: u64 = 100;
const WORKERS: usize = 4;
const PEOPLE: usize = 4;
const STEPS: usize = 350;
/// Edits the real room remembers to recognize a repeated one.
const SETTLED: usize = 8192;
const SCENES: [&str; 5] = ["Cave", "cave", "Forest", "Lake", "Night"];
const FILES: [&str; 6] = [
    "wood.png",
    "Wood.png",
    "stone.png",
    "wind.wav",
    "tree.glb",
    "a/b.glb",
];

/// Small generator (SplitMix64), so a seed always gives the same run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        let place = self.below(list.len());
        list.get(place).cloned()
    }
    fn uuid(&mut self) -> Uuid {
        let bits = u128::from(self.next()) << 64 | u128::from(self.next());
        uuid::Builder::from_random_bytes(bits.to_be_bytes()).into_uuid()
    }
    fn id(&mut self) -> Attempt<EntityUid> {
        Ok(EntityUid::try_from(self.uuid().to_string())?)
    }
    /// Numbers with and without an exact decimal form.
    fn number(&mut self) -> f32 {
        let whole = self.below(9) as f32;
        if self.chance(50) { whole } else { whole / 7. }
    }
    fn color(&mut self) -> [f32; 3] {
        std::array::from_fn(|_| self.number() / 9.)
    }
}

/// Every single value of an item under its full name.
type Fields = BTreeMap<String, Value>;

fn flatten(name: &str, value: Value, into: &mut Fields) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                flatten(&format!("{name}/{key}"), value, into);
            }
        }
        value => {
            into.insert(name.into(), value);
        }
    }
}

fn fields(value: &impl serde::Serialize) -> Attempt<Fields> {
    let mut fields = Fields::new();
    flatten("", serde_json::to_value(value)?, &mut fields);
    Ok(fields)
}

fn object_fields(data: &SceneEntity) -> Attempt<Fields> {
    let mut all = fields(data)?;
    flatten(
        "/components",
        serde_json::to_value(data.components)?,
        &mut all,
    );
    Ok(all)
}

/// Second opinion about the project, kept by writing down each accepted value. It shares no
/// code with the merge, so a lost or repeated edit shows up as a difference.
#[derive(Debug, Default, PartialEq)]
struct Notes {
    objects: BTreeMap<(String, EntityUid), Fields>,
    lights: BTreeMap<String, Fields>,
    resources: BTreeMap<EntityUid, Fields>,
    start: String,
    keys: bool,
}

/// Write the values that an edit changes. Values of others may not disappear unseen.
fn note<K: Ord + std::fmt::Debug>(
    map: &mut BTreeMap<K, Fields>,
    key: K,
    before: Option<Fields>,
    after: Option<Fields>,
) -> Outcome {
    let now = map.get(&key);
    match (before, after) {
        (Some(before), Some(after)) => {
            let now = map
                .get_mut(&key)
                .ok_or_else(|| format!("{key:?} was edited after it was deleted"))?;
            let names: BTreeSet<_> = before.keys().chain(after.keys()).collect();
            for name in names {
                let (old, new) = (before.get(name), after.get(name));
                if old == new {
                    continue;
                }
                if now.get(name) != old && now.get(name) != new {
                    return Err(format!("{key:?} lost {name} of someone else").into());
                }
                match new {
                    Some(value) => now.insert(name.clone(), value.clone()),
                    None => now.remove(name),
                };
            }
        }
        (Some(before), None) => {
            if now.is_some_and(|now| *now != before) {
                return Err(format!("{key:?} was deleted with newer work in it").into());
            }
            map.remove(&key);
        }
        (None, Some(after)) => {
            if now.is_some_and(|now| *now != after) {
                return Err(format!("{key:?} was created twice").into());
            }
            map.insert(key, after);
        }
        (None, None) => {}
    }
    Ok(())
}

impl Notes {
    fn of(project: &ProjectSnapshot) -> Attempt<Self> {
        let mut notes = Self {
            start: project.startup_scene().into(),
            keys: project.alternate_keys(),
            ..Self::default()
        };
        for scene in project.scene_names() {
            let light = project.lighting_in(scene).ok_or("no sun")?;
            notes.lights.insert(scene.into(), fields(&light)?);
            for (id, data) in project.objects_in(scene).into_iter().flatten() {
                let key = (scene.into(), *id);
                notes.objects.insert(key, object_fields(data)?);
            }
        }
        for (id, resource) in project.resources() {
            notes.resources.insert(*id, fields(resource)?);
        }
        Ok(notes)
    }

    fn take(&mut self, changes: &[Change]) -> Outcome {
        for change in changes {
            if let Change::Scene { name, exists: true } = change {
                let blank = fields(&Lighting::default())?;
                if self.lights.insert(name.clone(), blank).is_some() {
                    return Err(format!("the scene {name} was created twice").into());
                }
            }
        }
        for change in changes {
            match change {
                Change::Scene { .. } => {}
                Change::Object {
                    scene,
                    id,
                    before,
                    after,
                } => {
                    let read =
                        |d: &Option<Box<SceneEntity>>| d.as_deref().map(object_fields).transpose();
                    let key = (scene.clone(), *id);
                    note(&mut self.objects, key, read(before)?, read(after)?)?;
                }
                Change::Light {
                    scene,
                    before,
                    after,
                } => {
                    let (before, after) = (fields(before)?, fields(after)?);
                    let key = scene.clone();
                    note(&mut self.lights, key, Some(before), Some(after))?;
                }
                Change::Resource { id, before, after } => {
                    let read = |r: &Option<Resource>| r.as_ref().map(fields).transpose();
                    note(&mut self.resources, *id, read(before)?, read(after)?)?;
                }
                Change::Startup { before, after } => {
                    if self.start != *before && self.start != *after {
                        return Err("the start scene of someone else was replaced".into());
                    }
                    self.start.clone_from(after);
                }
                Change::Keys { after, .. } => self.keys = *after,
            }
        }
        for change in changes {
            if let Change::Scene {
                name,
                exists: false,
            } = change
            {
                self.lights.remove(name);
                if self.objects.keys().any(|(scene, _)| scene == name) {
                    return Err(format!("{name} was removed with objects in it").into());
                }
            }
        }
        Ok(())
    }
}

/// What happened, to be sure that a run was not just a calm one.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    accepted: usize,
    conflicts: usize,
    held: usize,
    invalid: usize,
    undone: usize,
    redone: usize,
    cuts: usize,
    tails: usize,
    snapshots: usize,
    /// Accepted edits whose author did not hear about it before the connection broke.
    unheard: usize,
    unheard_in_snapshot: usize,
    repeated: usize,
    restarts: usize,
    merged: usize,
}

impl AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.accepted += other.accepted;
        self.conflicts += other.conflicts;
        self.held += other.held;
        self.invalid += other.invalid;
        self.undone += other.undone;
        self.redone += other.redone;
        self.cuts += other.cuts;
        self.tails += other.tails;
        self.snapshots += other.snapshots;
        self.unheard += other.unheard;
        self.unheard_in_snapshot += other.unheard_in_snapshot;
        self.repeated += other.repeated;
        self.restarts += other.restarts;
        self.merged += other.merged;
    }
}

/// One direction of a connection. The number tells the connections of one person apart.
type Pipe = VecDeque<(u64, Vec<u8>)>;

/// The two ends of the network at one person.
#[derive(Default)]
struct Line {
    turn: u64,
    /// The person notices a broken connection before the room does.
    open: bool,
    up: Pipe,
    down: Pipe,
}

struct Guest {
    turn: u64,
    held: BTreeSet<EntityUid>,
}

/// The rules of the real room, without people management, files, sizes and disks.
struct Room {
    epoch: Uuid,
    seq: u64,
    project: ProjectSnapshot,
    log: VecDeque<Commit>,
    /// Commits that can be sent again. The real room keeps thousands.
    memory: usize,
    settled: VecDeque<Uuid>,
    guests: BTreeMap<usize, Guest>,
    people: Vec<Uuid>,
    notes: Notes,
    /// Every accepted edit in order, only for the checks at the end.
    history: Vec<(Uuid, Uuid)>,
}

impl Room {
    fn new(dice: &mut Dice, project: ProjectSnapshot) -> Attempt<Self> {
        Ok(Self {
            epoch: dice.uuid(),
            seq: 0,
            notes: Notes::of(&project)?,
            project,
            log: VecDeque::new(),
            memory: 3 + dice.below(40),
            settled: VecDeque::new(),
            guests: BTreeMap::new(),
            people: (0..PEOPLE).map(|_| dice.uuid()).collect(),
            history: vec![],
        })
    }

    fn push(&self, lines: &mut [Line], to: usize, data: Vec<u8>) {
        let Some(guest) = self.guests.get(&to) else {
            return;
        };
        let line = &mut lines[to];
        // Nobody reads the other end of a broken connection.
        if line.open && line.turn == guest.turn {
            line.down.push_back((guest.turn, data));
        }
    }

    fn send(&self, lines: &mut [Line], to: usize, event: &Event) -> Outcome {
        self.push(lines, to, serde_json::to_vec(event)?);
        Ok(())
    }

    fn publish(&self, lines: &mut [Line], event: &Event) -> Outcome {
        let data = serde_json::to_vec(event)?;
        for &to in self.guests.keys() {
            self.push(lines, to, data.clone());
        }
        Ok(())
    }

    fn enter(
        &mut self,
        lines: &mut [Line],
        who: usize,
        turn: u64,
        hello: &Hello,
        tally: &mut Tally,
    ) -> Outcome {
        let held = BTreeSet::new();
        self.guests.insert(who, Guest { turn, held });
        let welcome = Welcome {
            you: self.people[who],
            name: "Game".into(),
            epoch: self.epoch,
            people: vec![],
            files: vec![],
            flames: vec![],
            open_previews: false,
        };
        self.send(lines, who, &Event::Welcome(Box::new(welcome)))?;
        let resume = hello.resume.as_ref();
        let waiting = resume.map_or(&[][..], |r| &r.waiting);
        let settled: Vec<_> = waiting
            .iter()
            .copied()
            .filter(|id| self.settled.contains(id))
            .collect();
        let start = resume.filter(|r| r.epoch == self.epoch).and_then(|r| {
            let missing = usize::try_from(self.seq.checked_sub(r.seq)?).ok()?;
            self.log.len().checked_sub(missing)
        });
        match start {
            Some(start) => {
                tally.tails += 1;
                tally.unheard += settled.len();
                for commit in self.log.range(start..) {
                    self.send(lines, who, &Event::Commit(commit.clone()))?;
                }
            }
            None => {
                tally.snapshots += 1;
                tally.unheard_in_snapshot += settled.len();
                let snapshot = Event::Snapshot {
                    seq: self.seq,
                    project: Box::new(self.project.clone()),
                    settled,
                };
                self.send(lines, who, &snapshot)?;
            }
        }
        let live = Event::Live {
            seq: self.seq,
            digest: digest(&self.project),
        };
        self.send(lines, who, &live)
    }

    fn message(
        &mut self,
        lines: &mut [Line],
        who: usize,
        turn: u64,
        request: Request,
        tally: &mut Tally,
    ) -> Outcome {
        if let Request::Hello(hello) = &request {
            return self.enter(lines, who, turn, hello, tally);
        }
        if self.guests.get(&who).is_none_or(|g| g.turn != turn) {
            return Ok(());
        }
        match request {
            Request::Hold(objects) => {
                let objects: BTreeSet<_> = objects.into_iter().collect();
                let mut others = self.guests.iter().filter(|(guest, _)| **guest != who);
                if let Some((&by, _)) = others.find(|(_, g)| !g.held.is_disjoint(&objects)) {
                    let by = self.people[by];
                    return self.send(lines, who, &Event::HoldRefused { by });
                }
                if let Some(guest) = self.guests.get_mut(&who) {
                    guest.held = objects;
                }
                Ok(())
            }
            Request::Submit(edit) => {
                if self.settled.contains(&edit.id) {
                    tally.repeated += 1;
                    return Ok(());
                }
                let id = edit.id;
                match self.accept(who, &edit) {
                    Err(why) => {
                        match why {
                            Refusal::Conflict(_) => tally.conflicts += 1,
                            Refusal::Held { .. } => tally.held += 1,
                            _ => tally.invalid += 1,
                        }
                        self.send(lines, who, &Event::Refused { id, why })
                    }
                    Ok(changes) => {
                        tally.accepted += 1;
                        tally.merged += usize::from(changes != edit.changes);
                        self.notes.take(&edit.changes)?;
                        self.commit(lines, who, edit)
                    }
                }
            }
            _ => Ok(()),
        }
    }

    fn accept(&mut self, who: usize, edit: &Edit) -> Result<Vec<Change>, Refusal> {
        if edit.changes.is_empty() {
            return Err(Refusal::Invalid);
        }
        for (by, guest) in self.guests.iter().filter(|(guest, _)| **guest != who) {
            for change in &edit.changes {
                if let Change::Object { id, .. } = change
                    && guest.held.contains(id)
                {
                    let by = self.people[*by];
                    return Err(Refusal::Held { object: *id, by });
                }
            }
        }
        let changes = resolve(&self.project, &edit.changes, Policy::Strict)?.changes;
        write(&mut self.project, &changes).map_err(|_| Refusal::Invalid)?;
        Ok(changes)
    }

    fn commit(&mut self, lines: &mut [Line], who: usize, edit: Edit) -> Outcome {
        self.seq += 1;
        self.history.push((edit.id, self.people[who]));
        self.settled.push_back(edit.id);
        if self.settled.len() > SETTLED {
            self.settled.pop_front();
        }
        let commit = Commit {
            seq: self.seq,
            author: self.people[who],
            edit,
        };
        self.log.push_back(commit.clone());
        if self.log.len() > self.memory {
            self.log.pop_front();
        }
        self.publish(lines, &Event::Commit(commit))
    }

    /// The program ends and starts again from its files.
    fn restart(&mut self, dice: &mut Dice, lines: &mut [Line]) -> Outcome {
        self.guests.clear();
        for line in lines {
            line.up.clear();
            line.cut();
        }
        self.project = serde_json::from_slice(&serde_json::to_vec(&self.project)?)?;
        if dice.chance(40) {
            // The journal had a damaged end.
            self.epoch = dice.uuid();
            self.log.clear();
        }
        Ok(())
    }
}

impl Line {
    fn cut(&mut self) {
        self.open = false;
        self.down.clear();
    }
}

/// One person with the same steps as a real seat.
struct Person {
    replica: Replica,
    past: Past,
    /// Project in the editor.
    shown: ProjectSnapshot,
    made: Vec<Uuid>,
    refused: Vec<Uuid>,
}

impl Person {
    fn new(replica: Replica) -> Self {
        Self {
            shown: replica.view(),
            replica,
            past: Past::default(),
            made: vec![],
            refused: vec![],
        }
    }

    /// The editor and the replica must never disagree about what is visible.
    fn compare(&self, when: &str) -> Outcome {
        let wrong = diff(&self.shown, &self.replica.view());
        if wrong.is_empty() {
            return Ok(());
        }
        Err(format!("the visible project is wrong after {when}: {wrong:?}").into())
    }

    fn rebuild(&mut self) -> Outcome {
        Ok(self.shown.adopt(self.replica.view())?)
    }

    fn connect(&mut self, line: &mut Line) -> Outcome {
        self.replica.lost();
        line.turn += 1;
        line.open = true;
        let hello = Hello {
            name: "Person".into(),
            key: None,
            resume: self.replica.resume(),
        };
        post(line, &Request::Hello(hello))
    }

    fn submit(&mut self, line: &mut Line, edit: Edit) -> Outcome {
        self.made.push(edit.id);
        if let Some(edit) = self.replica.record(edit) {
            post(line, &Request::Submit(edit))?;
        }
        Ok(())
    }

    fn work(&mut self, dice: &mut Dice, line: &mut Line) -> Outcome {
        let mut next = self.shown.clone();
        tinker(dice, &mut next)?;
        let changes = diff(&self.shown, &next);
        self.shown = next;
        if changes.is_empty() {
            return Ok(());
        }
        let id = dice.uuid();
        let edit = Edit { id, changes };
        self.past.record(&edit);
        self.submit(line, edit)?;
        self.compare("an own edit")
    }

    fn step(&mut self, line: &mut Line, redo: bool) -> Attempt<bool> {
        let stepped = self.past.step(&mut self.shown, redo);
        let Some(edit) = stepped.and_then(|stepped| stepped.edit) else {
            return Ok(false);
        };
        self.submit(line, edit)?;
        self.compare(if redo { "redo" } else { "undo" })?;
        Ok(true)
    }

    fn receive(&mut self, line: &mut Line, event: &Event) -> Outcome {
        let quiet = self.replica.waiting() == 0;
        match self.replica.take(event) {
            Step::Nothing => {
                if matches!(event, Event::Commit(_)) {
                    self.compare("the confirmation of an own edit")?;
                }
            }
            Step::Changed { by, changes } => {
                if quiet && by != self.replica.me {
                    write(&mut self.shown, &changes)?;
                    self.compare("an edit of someone else")?;
                } else {
                    self.rebuild()?;
                }
            }
            Step::Rebuilt => self.rebuild()?,
            Step::Live(waiting) => {
                for edit in waiting {
                    post(line, &Request::Submit(edit))?;
                }
            }
            Step::Refused { edit, .. } => {
                self.past.refused(edit.id);
                self.refused.push(edit.id);
                self.rebuild()?;
            }
            Step::Broken => return Err(format!("a copy broke at {event:?}").into()),
        }
        Ok(())
    }

    /// The editor closes and opens again. Only the saved copy survives.
    fn restart(&mut self) -> Outcome {
        self.replica = serde_json::from_slice(&serde_json::to_vec(&self.replica)?)?;
        self.past = Past::default();
        self.shown = self.replica.view();
        if self.replica.live() {
            return Err("a saved copy believes that it is connected".into());
        }
        Ok(())
    }
}

fn post(line: &mut Line, request: &Request) -> Outcome {
    line.up.push_back((line.turn, serde_json::to_vec(request)?));
    Ok(())
}

fn new_object(dice: &mut Dice, project: &ProjectSnapshot) -> SceneEntity {
    let mut data = SceneEntity {
        components: Components::default(),
        gameplay: None,
        name: "Object".into(),
        shape: Shape::Cube,
        transform: Transform {
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [0.5; 3],
    };
    for _ in 0..dice.below(4) {
        dress(dice, project, &mut data);
    }
    data
}

/// Change one field.
fn dress(dice: &mut Dice, project: &ProjectSnapshot, data: &mut SceneEntity) {
    let of = |kind| -> Vec<_> {
        let list = project.resources().iter();
        list.filter(|(_, r)| r.kind == kind)
            .map(|(id, _)| *id)
            .collect()
    };
    match dice.below(12) {
        0 | 1 => data.color = dice.color(),
        2 | 3 => data.transform.translation = std::array::from_fn(|_| dice.number() - 4.),
        4 => data.transform.scale = [dice.number() + 0.5; 3],
        5 => {
            data.transform.rotation = if dice.chance(50) {
                [0., 1., 0., 0.]
            } else {
                [0.6, 0., 0., 0.8]
            }
        }
        6 => data.name = format!("Object {}", dice.below(5)),
        7 => data.components.collider ^= true,
        8 => {
            data.gameplay = match dice.below(4) {
                0 => None,
                1 => Some(Gameplay::Player),
                2 => Some(Gameplay::Finish),
                _ => Some(Gameplay::Collectible {
                    points: Some(1 + dice.below(5) as u8),
                }),
            }
        }
        9 => data.components.texture = dice.pick(&of(Kind::Texture)),
        10 => data.components.sound = dice.pick(&of(Kind::Audio)),
        _ => {
            data.shape = match dice.pick(&of(Kind::Model)) {
                Some(id) if dice.chance(60) => Shape::Mesh(id),
                _ => Shape::Sphere,
            }
        }
    }
}

/// An object with everything below it.
fn family(objects: &BTreeMap<EntityUid, SceneEntity>, top: EntityUid) -> BTreeSet<EntityUid> {
    let mut all = BTreeSet::from([top]);
    loop {
        let more: Vec<_> = objects
            .iter()
            .filter(|(id, d)| {
                !all.contains(id) && d.components.parent.is_some_and(|p| all.contains(&p))
            })
            .map(|(id, _)| *id)
            .collect();
        if more.is_empty() {
            return all;
        }
        all.extend(more);
    }
}

/// Something a person does in the editor. What the editor does not allow has no effect.
fn tinker(dice: &mut Dice, project: &mut ProjectSnapshot) -> Outcome {
    if dice.chance(5) {
        // A lock is an action of its own, because locked objects refuse everything else.
        let scene = scene(dice, project)?;
        let objects = project.objects_in(&scene).ok_or("no scene")?;
        let ids: Vec<_> = objects.keys().copied().collect();
        if let Some(entity) = dice.pick(&ids) {
            let mut data = objects.get(&entity).ok_or("no object")?.clone();
            data.components.locked ^= true;
            project.edit_in(&scene, &[SceneOp::Replace { entity, data }])?;
        }
        return Ok(());
    }
    let count = 1 + if dice.chance(30) { dice.below(4) } else { 0 };
    // The catalog changes by one entry at a time, as every import and every setting does.
    let mut catalog = false;
    for _ in 0..count {
        let kind = dice.below(100);
        if (80..90).contains(&kind) && std::mem::replace(&mut catalog, true) {
            continue;
        }
        let mut next = project.clone();
        if act(dice, &mut next, kind)?.is_ok() {
            *project = next;
        }
    }
    Ok(())
}

fn scene(dice: &mut Dice, project: &ProjectSnapshot) -> Attempt<String> {
    let names: Vec<_> = project.scene_names().map(String::from).collect();
    Ok(dice.pick(&names).ok_or("no scenes")?)
}

fn act(
    dice: &mut Dice,
    project: &mut ProjectSnapshot,
    kind: usize,
) -> Attempt<Result<(), SceneError>> {
    let scene = scene(dice, project)?;
    let objects = project.objects_in(&scene).ok_or("no scene")?.clone();
    let all: Vec<_> = objects.keys().copied().collect();
    let free: Vec<_> = objects
        .iter()
        .filter(|(_, d)| !d.components.locked)
        .map(|(id, _)| *id)
        .collect();
    let command = |command| [SceneOp::Scene { command }];
    let result = match (kind, dice.pick(&free)) {
        (0..45, Some(entity)) => {
            let mut data = objects.get(&entity).ok_or("no object")?.clone();
            dress(dice, project, &mut data);
            project.edit_in(&scene, &[SceneOp::Replace { entity, data }])
        }
        (45..60, _) if all.len() < 14 => {
            let mut data = new_object(dice, project);
            if dice.chance(50) {
                data.components.parent = dice.pick(&all);
            }
            let entity = dice.id()?;
            project.edit_in(&scene, &[SceneOp::SpawnEntity { entity, data }])
        }
        (60..67, Some(top)) => {
            let family = family(&objects, top);
            if !family.iter().all(|id| free.contains(id)) {
                return Ok(Err(SceneError::Locked));
            }
            let ops: Vec<_> = family
                .into_iter()
                .map(|entity| SceneOp::DeleteEntity { entity })
                .collect();
            project.edit_in(&scene, &ops)
        }
        (67..75, Some(entity)) => {
            let mut data = objects.get(&entity).ok_or("no object")?.clone();
            let parent = dice.pick(&all).filter(|_| dice.chance(70));
            data.components.parent = parent;
            project.edit_in(&scene, &[SceneOp::Replace { entity, data }])
        }
        (75..80, _) => {
            let mut lighting = project.lighting_in(&scene).ok_or("no sun")?;
            match dice.below(4) {
                0 => lighting.azimuth_degrees = dice.number() * 30.,
                1 => lighting.elevation_degrees = dice.number() * 9.,
                2 => lighting.color = dice.color(),
                _ => lighting = Lighting::default(),
            }
            project.edit_in(&scene, &[SceneOp::SetLighting { lighting }])
        }
        (80..90, _) => {
            let known: Vec<_> = project.resources().keys().copied().collect();
            let op = match (dice.pick(&known), dice.below(5)) {
                (Some(id), 0) => SceneOp::Resource { id, value: None },
                (Some(id), 1 | 2) => {
                    let old = project.resources().get(&id).ok_or("no file")?;
                    let mut value = old.clone();
                    match dice.below(4) {
                        0 => value.name = dice.pick(&FILES).ok_or("no name")?.into(),
                        1 => value.gain_db = -(dice.below(9) as i8),
                        2 => value.scale = 1. + dice.number(),
                        _ => {
                            value.source = dice.id()?;
                            value.digest = [dice.below(200) as u8; 32];
                        }
                    }
                    let value = Some(value);
                    SceneOp::Resource { id, value }
                }
                _ => {
                    let kinds = [Kind::Texture, Kind::Audio, Kind::Model];
                    let value = Some(Resource {
                        source: dice.id()?,
                        digest: [dice.below(200) as u8; 32],
                        name: dice.pick(&FILES).ok_or("no name")?.into(),
                        kind: dice.pick(&kinds).ok_or("no kind")?,
                        scale: 1.,
                        z_up: dice.chance(50),
                        preserve_tint: false,
                        looped: false,
                        gain_db: 0,
                    });
                    let id = dice.id()?;
                    SceneOp::Resource { id, value }
                }
            };
            project.edit(&[op])
        }
        (90..92, _) => {
            let name = dice.pick(&SCENES).ok_or("no name")?;
            return Ok(project.add_scene(name));
        }
        (92..94, _) if project.all_objects().count() < 40 => {
            let name = dice.pick(&SCENES).ok_or("no name")?;
            project.edit(&command(SceneCommand::Copy(name.into())))
        }
        (94..96, _) if free.len() == all.len() && scene != project.startup_scene() => {
            let lighting = Lighting::default();
            let mut ops = vec![SceneOp::SetLighting { lighting }];
            ops.extend(
                all.into_iter()
                    .map(|entity| SceneOp::DeleteEntity { entity }),
            );
            if let Err(error) = project.edit_in(&scene, &ops) {
                return Ok(Err(error));
            }
            return Ok(project.remove_scene(&scene));
        }
        (96..97, _) => project.edit(&command(SceneCommand::Startup(scene))),
        (97..98, _) => {
            let on = !project.alternate_keys();
            project.edit(&command(SceneCommand::AlternateKeys(on)))
        }
        // Looking at another scene is nothing to tell anyone.
        (98.., _) => project.edit(&command(SceneCommand::Open(scene))),
        _ => return Ok(Ok(())),
    };
    Ok(result.map(drop))
}

/// Project that opens the room.
fn first_project(dice: &mut Dice) -> Attempt<ProjectSnapshot> {
    let mut project = ProjectSnapshot::default();
    for _ in 0..12 {
        tinker(dice, &mut project)?;
    }
    Ok(project)
}

struct World {
    dice: Dice,
    room: Room,
    lines: Vec<Line>,
    people: Vec<Person>,
    tally: Tally,
}

impl World {
    fn new(seed: u64) -> Attempt<Self> {
        let mut dice = Dice(seed);
        let project = first_project(&mut dice)?;
        let mut people = vec![Person::new(Replica::new(project.clone()))];
        people.extend((1..PEOPLE).map(|_| Person::new(Replica::empty())));
        Ok(Self {
            room: Room::new(&mut dice, project)?,
            lines: (0..PEOPLE).map(|_| Line::default()).collect(),
            people,
            tally: Tally::default(),
            dice,
        })
    }

    /// The next message of someone reaches the room.
    fn arrive(&mut self, who: usize) -> Attempt<bool> {
        let Some((turn, data)) = self.lines[who].up.pop_front() else {
            return Ok(false);
        };
        let request = serde_json::from_slice(&data)?;
        self.room
            .message(&mut self.lines, who, turn, request, &mut self.tally)?;
        Ok(true)
    }

    /// The next message of the room reaches someone.
    fn deliver(&mut self, who: usize) -> Attempt<bool> {
        let Some((_, data)) = self.lines[who].down.pop_front() else {
            return Ok(false);
        };
        let event = serde_json::from_slice(&data)?;
        self.people[who].receive(&mut self.lines[who], &event)?;
        Ok(true)
    }

    fn cut(&mut self, who: usize) {
        let line = &mut self.lines[who];
        if line.open {
            self.tally.cuts += 1;
            line.cut();
            // A part of what was sent still reaches the room, but no answer comes back.
            let kept = self.dice.below(line.up.len() + 1);
            line.up.truncate(kept);
            self.people[who].replica.lost();
        }
    }

    fn turn(&mut self) -> Outcome {
        let who = self.dice.below(PEOPLE);
        let filled = self.people[who].replica.filled();
        match self.dice.below(1000) {
            0..330 => {
                self.arrive(who)?;
            }
            330..660 => {
                for _ in 0..=self.dice.below(4) {
                    self.deliver(who)?;
                }
            }
            660..850 if filled => {
                self.people[who].work(&mut self.dice, &mut self.lines[who])?;
            }
            850..905 if filled => {
                // Often several quick steps in a row.
                for _ in 0..=self.dice.below(3) {
                    let done = self.people[who].step(&mut self.lines[who], false)?;
                    self.tally.undone += usize::from(done);
                }
            }
            905..935 if filled => {
                let done = self.people[who].step(&mut self.lines[who], true)?;
                self.tally.redone += usize::from(done);
            }
            935..950 => self.cut(who),
            950..960 => {
                // Someone drags an object, or lets go.
                let project = &self.people[who].shown;
                let ids: Vec<_> = project.entities().keys().copied().collect();
                let object = self.dice.pick(&ids).filter(|_| self.dice.chance(60));
                if self.people[who].replica.live() {
                    let hold = Request::Hold(object.into_iter().collect());
                    post(&mut self.lines[who], &hold)?;
                }
            }
            960..975 => {
                // Holds end by themselves when nobody repeats them.
                for guest in self.room.guests.values_mut() {
                    guest.held.clear();
                }
            }
            975..985 => {
                // Send something again that is part of the project already.
                let me = self.people[who].replica.me;
                let mut log = self.room.log.iter().rev();
                if self.lines[who].open
                    && let Some(commit) = log.find(|commit| commit.author == me)
                {
                    let edit = commit.edit.clone();
                    post(&mut self.lines[who], &Request::Submit(edit))?;
                }
            }
            985..988 => {
                self.cut(who);
                self.people[who].restart()?;
            }
            988..990 => {
                self.tally.restarts += 1;
                self.room.restart(&mut self.dice, &mut self.lines)?;
                for person in &mut self.people {
                    person.replica.lost();
                }
            }
            _ => {}
        }
        if !self.lines[who].open && self.dice.chance(8) {
            self.people[who].connect(&mut self.lines[who])?;
        }
        Ok(())
    }

    /// Everybody connects, nobody works, and all messages arrive.
    fn settle(&mut self) -> Outcome {
        for guest in self.room.guests.values_mut() {
            guest.held.clear();
        }
        for (person, line) in self.people.iter_mut().zip(&mut self.lines) {
            if !line.open {
                person.connect(line)?;
            }
        }
        for _ in 0..200_000 {
            let mut busy = false;
            for who in 0..PEOPLE {
                busy |= self.arrive(who)? | self.deliver(who)?;
            }
            if !busy {
                return Ok(());
            }
        }
        Err("the messages never end".into())
    }

    fn check(&self) -> Outcome {
        let room = digest(&self.room.project);
        if Notes::of(&self.room.project)? != self.room.notes {
            return Err("the project is not the sum of the accepted edits".into());
        }
        let accepted: BTreeMap<_, _> = self.room.history.iter().copied().collect();
        if accepted.len() != self.room.history.len() {
            return Err("an edit was applied twice".into());
        }
        let mut made = 0;
        for (n, person) in self.people.iter().enumerate() {
            let replica = &person.replica;
            if !replica.live() || replica.waiting() > 0 {
                return Err(format!("person {n} still waits").into());
            }
            if digest(replica.confirmed()) != room {
                let wrong = diff(replica.confirmed(), &self.room.project);
                return Err(format!("the copy of person {n} differs: {wrong:?}").into());
            }
            person.compare("everything")?;
            if replica.resume().is_none_or(|r| r.seq != self.room.seq) {
                return Err(format!("person {n} is at another position").into());
            }
            let refused: BTreeSet<_> = person.refused.iter().collect();
            if refused.len() != person.refused.len() {
                return Err(format!("person {n} heard of one refusal twice").into());
            }
            made += person.made.len();
            for id in &person.made {
                let mine = accepted.get(id) == Some(&replica.me);
                if mine == refused.contains(id) {
                    let fate = if mine { "both" } else { "neither" };
                    let text = format!("{id} of person {n} was {fate} accepted and refused");
                    return Err(text.into());
                }
            }
        }
        let refused: usize = self.people.iter().map(|p| p.refused.len()).sum();
        if made != accepted.len() + refused {
            return Err("the room accepted an edit that nobody made".into());
        }
        Ok(())
    }
}

fn run(seed: u64) -> Attempt<Tally> {
    let mut world = World::new(seed)?;
    for step in 0..STEPS {
        world.turn().map_err(|why| format!("step {step}: {why}"))?;
    }
    world.settle().map_err(|why| format!("at the end: {why}"))?;
    world.check()?;
    Ok(world.tally)
}

#[test]
fn everyone_ends_with_the_same_project_whatever_the_network_does() -> Outcome {
    let one = std::env::var("ROOM_SEED").ok();
    let one = one.map(|text| text.parse::<u64>()).transpose()?;
    let seeds = one.map_or(0..SEEDS, |seed| seed..seed + 1);
    let next = AtomicU64::new(seeds.start);
    let work = || {
        let mut tally = Tally::default();
        loop {
            let seed = next.fetch_add(1, Ordering::Relaxed);
            if seed >= seeds.end {
                return Ok(tally);
            }
            tally += run(seed).map_err(|why| format!("ROOM_SEED={seed}: {why}"))?;
        }
    };
    let results: Vec<Result<Tally, String>> = thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(work)).collect();
        let lost = |_| Err("a run ended without a result".into());
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or_else(lost))
            .collect()
    });
    let failed: Vec<_> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(failed.is_empty(), "{failed:#?}");
    let mut total = Tally::default();
    for tally in results.into_iter().flatten() {
        total += tally;
    }
    println!("{total:?}");
    if one.is_none() {
        // Every way through the protocol was taken, many times.
        for (what, count) in [
            ("accepted", total.accepted),
            ("merged with work of others", total.merged),
            ("conflicts", total.conflicts),
            ("refused during a drag", total.held),
            ("invalid", total.invalid),
            ("undone", total.undone),
            ("redone", total.redone),
            ("interruptions", total.cuts),
            ("catching up by missing edits", total.tails),
            ("catching up by a snapshot", total.snapshots),
            ("lost answers in missing edits", total.unheard),
            ("lost answers in a snapshot", total.unheard_in_snapshot),
            ("repeated edits", total.repeated),
            ("restarts of the room", total.restarts),
        ] {
            assert!(count >= 20, "only {count} times: {what}");
        }
    }
    Ok(())
}

/// A person who is live in a small room with one object, and the commits to send them.
struct Pair {
    replica: Replica,
    room: ProjectSnapshot,
    epoch: Uuid,
    seq: u64,
    other: Uuid,
    object: EntityUid,
}

impl Pair {
    fn new() -> Attempt<Self> {
        let object = EntityUid::generate();
        let mut room = ProjectSnapshot::default();
        let data = new_object(&mut Dice(0), &room);
        let entity = object;
        room.edit(&[SceneOp::SpawnEntity { entity, data }])?;
        let mut pair = Self {
            replica: Replica::empty(),
            room,
            epoch: Uuid::new_v4(),
            seq: 7,
            other: Uuid::new_v4(),
            object,
        };
        assert!(!pair.replica.filled() && pair.replica.resume().is_none());
        pair.welcome(Uuid::new_v4());
        assert_eq!(pair.snapshot(vec![]), Step::Rebuilt);
        assert_eq!(pair.live(), Step::Live(vec![]));
        assert!(pair.replica.filled() && pair.replica.live());
        Ok(pair)
    }
    fn welcome(&mut self, you: Uuid) {
        let welcome = Welcome {
            you,
            name: "Game".into(),
            epoch: self.epoch,
            people: vec![],
            files: vec![],
            flames: vec![],
            open_previews: false,
        };
        let step = self.replica.take(&Event::Welcome(Box::new(welcome)));
        assert_eq!(step, Step::Nothing);
    }
    fn snapshot(&mut self, settled: Vec<Uuid>) -> Step {
        self.replica.take(&Event::Snapshot {
            seq: self.seq,
            project: Box::new(self.room.clone()),
            settled,
        })
    }
    fn live(&mut self) -> Step {
        self.replica.take(&Event::Live {
            seq: self.seq,
            digest: digest(&self.room),
        })
    }
    /// The room accepts an edit.
    fn commit(&mut self, author: Uuid, edit: &Edit) -> Attempt<Step> {
        write(&mut self.room, &edit.changes)?;
        self.seq += 1;
        let edit = edit.clone();
        let seq = self.seq;
        Ok(self
            .replica
            .take(&Event::Commit(Commit { seq, author, edit })))
    }
    fn paint(&self, project: &ProjectSnapshot, color: [f32; 3]) -> Attempt<Edit> {
        let mut next = project.clone();
        let entity = self.object;
        next.edit(&[SceneOp::SetMaterial { entity, color }])?;
        Ok(Edit::new(diff(project, &next)))
    }
    fn color(&self) -> Attempt<[f32; 3]> {
        let view = self.replica.view();
        Ok(view.entities().get(&self.object).ok_or("gone")?.color)
    }
}

const RED: [f32; 3] = [1., 0., 0.];
const BLUE: [f32; 3] = [0., 0., 1.];

#[test]
fn an_own_edit_is_visible_at_once_and_its_answer_changes_nothing() -> Outcome {
    let mut pair = Pair::new()?;
    let me = pair.replica.me;
    let edit = pair.paint(&pair.room, RED)?;
    assert_eq!(pair.replica.record(edit.clone()), Some(edit.clone()));
    assert_eq!(pair.color()?, RED);
    assert_eq!(digest(pair.replica.confirmed()), digest(&pair.room));
    assert_eq!(pair.commit(me, &edit)?, Step::Nothing);
    assert_eq!((pair.color()?, pair.replica.waiting()), (RED, 0));
    Ok(())
}

#[test]
fn work_without_a_connection_is_sent_later_in_its_order() -> Outcome {
    let mut pair = Pair::new()?;
    let me = pair.replica.me;
    pair.replica.lost();
    let first = pair.paint(&pair.room, RED)?;
    assert_eq!(pair.replica.record(first.clone()), None);
    let second = pair.paint(&pair.replica.view(), BLUE)?;
    assert_eq!(pair.replica.record(second.clone()), None);
    // The editor closes in between.
    pair.replica = serde_json::from_slice(&serde_json::to_vec(&pair.replica)?)?;
    assert_eq!(pair.color()?, BLUE);
    let resume = pair.replica.resume().ok_or("no position")?;
    assert_eq!((resume.epoch, resume.seq), (pair.epoch, pair.seq));
    assert_eq!(resume.waiting, vec![first.id, second.id]);
    pair.welcome(me);
    assert_eq!(pair.live(), Step::Live(vec![first, second]));
    Ok(())
}

#[test]
fn an_edit_with_a_lost_answer_is_not_sent_again() -> Outcome {
    // The answer is among the missing edits.
    let mut pair = Pair::new()?;
    let me = pair.replica.me;
    let first = pair.paint(&pair.room, RED)?;
    pair.replica.record(first.clone());
    let second = pair.paint(&pair.replica.view(), BLUE)?;
    pair.replica.record(second.clone());
    pair.replica.lost();
    pair.welcome(me);
    pair.commit(me, &first)?;
    assert_eq!(pair.live(), Step::Live(vec![second]));
    assert_eq!(pair.color()?, BLUE);

    // The answer is part of a whole project.
    let mut pair = Pair::new()?;
    let me = pair.replica.me;
    let first = pair.paint(&pair.room, RED)?;
    pair.replica.record(first.clone());
    let second = pair.paint(&pair.replica.view(), BLUE)?;
    pair.replica.record(second.clone());
    pair.replica.lost();
    write(&mut pair.room, &first.changes)?;
    pair.seq += 5000;
    pair.welcome(me);
    assert_eq!(pair.snapshot(vec![first.id]), Step::Rebuilt);
    assert_eq!(pair.live(), Step::Live(vec![second]));
    assert_eq!(pair.color()?, BLUE);
    Ok(())
}

#[test]
fn a_waiting_edit_disappears_when_the_room_will_refuse_it() -> Outcome {
    let mut pair = Pair::new()?;
    let mine = pair.paint(&pair.room, RED)?;
    pair.replica.record(mine.clone());
    let theirs = pair.paint(&pair.room, BLUE)?;
    let by = pair.other;
    let step = pair.commit(by, &theirs)?;
    let changes = theirs.changes.clone();
    assert_eq!(step, Step::Changed { by, changes });
    assert_eq!(pair.color()?, BLUE);
    assert_eq!(pair.replica.waiting(), 1);
    let refusal = Event::Refused {
        id: mine.id,
        why: Refusal::ReadOnly,
    };
    let want = Step::Refused {
        edit: mine,
        why: Refusal::ReadOnly,
    };
    assert_eq!(pair.replica.take(&refusal), want);
    assert_eq!(pair.replica.waiting(), 0);
    // A second answer has no meaning.
    assert_eq!(pair.replica.take(&refusal), Step::Nothing);
    Ok(())
}

#[test]
fn a_copy_that_cannot_follow_asks_for_the_whole_project_and_keeps_its_work() -> Outcome {
    for case in 0..3 {
        let mut pair = Pair::new()?;
        let me = pair.replica.me;
        let mut mine = pair.room.clone();
        mine.edit(&[SceneOp::Scene {
            command: SceneCommand::AlternateKeys(true),
        }])?;
        let mine = Edit::new(diff(&pair.room, &mine));
        pair.replica.record(mine.clone());
        let theirs = pair.paint(&pair.room, BLUE)?;
        let author = pair.other;
        let step = match case {
            // A commit is missing.
            0 => {
                pair.seq += 1;
                pair.commit(author, &theirs)?
            }
            // A commit does not fit.
            1 => {
                let mut elsewhere = pair.room.clone();
                write(&mut elsewhere, &pair.paint(&pair.room, RED)?.changes)?;
                let edit = pair.paint(&elsewhere, BLUE)?;
                let seq = pair.seq + 1;
                let commit = Commit { seq, author, edit };
                pair.replica.take(&Event::Commit(commit))
            }
            // The contents differ without an error.
            _ => pair.replica.take(&Event::Live {
                seq: pair.seq,
                digest: [0; 32],
            }),
        };
        assert_eq!(step, Step::Broken, "case {case}");
        assert!(!pair.replica.live());
        let resume = pair.replica.resume().ok_or("no position")?;
        assert_ne!(resume.epoch, pair.epoch);
        assert_eq!(resume.waiting, vec![mine.id]);
        // Commits do not help anymore, not even one with the next number.
        pair.welcome(me);
        let again = pair.paint(&pair.room, RED)?;
        assert_eq!(pair.commit(author, &again)?, Step::Broken);
        pair.welcome(me);
        assert_eq!(pair.snapshot(vec![]), Step::Rebuilt);
        assert_eq!(pair.live(), Step::Live(vec![mine]));
        assert!(pair.replica.view().alternate_keys());
        assert_eq!(pair.color()?, RED);
    }
    Ok(())
}

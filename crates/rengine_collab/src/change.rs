//! Edits as before and after values. Two people can edit different fields of one object,
//! and an edit that no longer fits says exactly which field someone else changed.

use std::collections::{BTreeMap, BTreeSet};

use rengine_core::{
    Components, EntityUid, Lighting, ProjectSnapshot, Resource, SceneEntity, SceneError, SceneOp,
    Shape,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// One value of the document. A missing side means that the item is created or deleted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    /// A blank scene appears or disappears.
    Scene {
        /// Unique name.
        name: String,
        /// State after the edit.
        exists: bool,
    },
    /// Fields of one object.
    Object {
        /// Scene that contains the object. A copied scene repeats the identities.
        scene: String,
        /// Stable identity.
        id: EntityUid,
        /// State the author saw.
        before: Option<Box<SceneEntity>>,
        /// State the author wants.
        after: Option<Box<SceneEntity>>,
    },
    /// Sun of one scene.
    Light {
        /// Scene name.
        scene: String,
        /// State the author saw.
        before: Lighting,
        /// State the author wants.
        after: Lighting,
    },
    /// Entry of the shared file catalog.
    Resource {
        /// Stable identity.
        id: EntityUid,
        /// State the author saw.
        before: Option<Resource>,
        /// State the author wants.
        after: Option<Resource>,
    },
    /// Scene that opens with the project.
    Startup {
        /// Name the author saw.
        before: String,
        /// Name the author wants.
        after: String,
    },
    /// Keyboard layout of the game controls.
    Keys {
        /// Setting the author saw.
        before: bool,
        /// Setting the author wants.
        after: bool,
    },
}

/// What a change is about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    /// Named scene.
    Scene(String),
    /// Object within a scene.
    Object(String, EntityUid),
    /// Sun of a scene.
    Light(String),
    /// Shared file.
    Resource(EntityUid),
    /// Start scene.
    Startup,
    /// Keyboard layout.
    Keys,
}

impl Change {
    /// Item that this change is about.
    pub fn target(&self) -> Target {
        match self {
            Self::Scene { name, .. } => Target::Scene(name.clone()),
            Self::Object { scene, id, .. } => Target::Object(scene.clone(), *id),
            Self::Light { scene, .. } => Target::Light(scene.clone()),
            Self::Resource { id, .. } => Target::Resource(*id),
            Self::Startup { .. } => Target::Startup,
            Self::Keys { .. } => Target::Keys,
        }
    }

    /// The same step backwards.
    pub fn inverse(mut self) -> Self {
        match &mut self {
            Self::Scene { exists, .. } => *exists = !*exists,
            Self::Object { before, after, .. } => std::mem::swap(before, after),
            Self::Light { before, after, .. } => std::mem::swap(before, after),
            Self::Resource { before, after, .. } => std::mem::swap(before, after),
            Self::Startup { before, after } => std::mem::swap(before, after),
            Self::Keys { before, after } => std::mem::swap(before, after),
        }
        self
    }

    /// Whether it sets one of these fields, named as in [`Clash::Fields`]. Creating or
    /// deleting an item touches all of them.
    pub fn touches(&self, fields: &[String]) -> bool {
        fn any<T: Record>(before: Option<&T>, after: Option<&T>, fields: &[String]) -> bool {
            match (before, after) {
                (Some(before), Some(after)) => {
                    let changed = differing(before, after);
                    changed.iter().any(|field| fields.contains(field))
                }
                _ => true,
            }
        }
        match self {
            Self::Object { before, after, .. } => any(before.as_deref(), after.as_deref(), fields),
            Self::Light { before, after, .. } => any(Some(before), Some(after), fields),
            Self::Resource { before, after, .. } => any(before.as_ref(), after.as_ref(), fields),
            Self::Scene { .. } | Self::Startup { .. } | Self::Keys { .. } => true,
        }
    }
}

/// Changes that take effect together or not at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// Repeating an edit with the same identity never applies it twice.
    pub id: Uuid,
    /// At most one change per target.
    pub changes: Vec<Change>,
}

impl Edit {
    /// Give new changes an identity.
    pub fn new(changes: Vec<Change>) -> Self {
        Self {
            id: Uuid::new_v4(),
            changes,
        }
    }
}

/// Why one item does not accept a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Clash {
    /// Someone else changed these fields.
    Fields(Vec<String>),
    /// Someone else deleted the item.
    Gone,
    /// Someone else created an item with this identity.
    Exists,
    /// Someone else uses the item, for example as a parent.
    InUse,
    /// The object is locked.
    Locked,
}

/// One item that does not accept a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conflict {
    /// Affected item.
    pub target: Target,
    /// Reason.
    pub clash: Clash,
    /// Person behind the newest change that is in the way, filled in by the room.
    pub by: Option<Uuid>,
}

/// Why a whole edit was not applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Refusal {
    /// Newer changes of others are in the way.
    Conflict(Vec<Conflict>),
    /// Someone is moving one of the objects right now.
    Held {
        /// Object in motion.
        object: EntityUid,
        /// Person who holds it.
        by: Uuid,
    },
    /// Viewers cannot edit.
    ReadOnly,
    /// The project would grow beyond a limit.
    Limit,
    /// The room could not save the edit, for example because its disk is full.
    Storage,
    /// The result would not be a valid project.
    Invalid,
}

/// What to do with fields that someone else changed in the meantime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Refuse the whole edit.
    Strict,
    /// Keep the work of others and apply the rest, as undo does.
    Yield,
    /// Replace the work of others, only after the author asked for it.
    Force,
}

trait Record: Serialize + DeserializeOwned + PartialEq + Clone {
    /// Groups whose members count as separate fields.
    const GROUPS: &'static [&'static str] = &[];

    fn value(&self) -> Option<Value> {
        serde_json::to_value(self).ok()
    }
    fn fields(&self) -> Option<BTreeMap<String, Value>> {
        let Some(Value::Object(map)) = self.value() else {
            return None;
        };
        let mut fields = BTreeMap::new();
        for (key, value) in map {
            match value {
                Value::Object(group) if Self::GROUPS.contains(&key.as_str()) => {
                    fields.extend(group.into_iter().map(|(k, v)| (format!("{key}.{k}"), v)));
                }
                value => {
                    fields.insert(key, value);
                }
            }
        }
        Some(fields)
    }
    fn build(fields: BTreeMap<String, Value>) -> Option<Self> {
        let mut map = Map::new();
        for (key, value) in fields {
            match key.split_once('.') {
                Some((group, name)) => {
                    let group = map.entry(group).or_insert_with(|| Map::new().into());
                    group.as_object_mut()?.insert(name.into(), value);
                }
                None => {
                    map.insert(key, value);
                }
            }
        }
        serde_json::from_value(Value::Object(map)).ok()
    }
}
impl Record for SceneEntity {
    const GROUPS: &'static [&'static str] = &["components", "transform"];

    fn value(&self) -> Option<Value> {
        let mut value = serde_json::to_value(self).ok()?;
        // Unused components are left out of files, but every field is needed to compare.
        let components = serde_json::to_value::<Components>(self.components).ok()?;
        value
            .as_object_mut()?
            .insert("components".into(), components);
        Some(value)
    }
}
impl Record for Lighting {}
impl Record for Resource {}

fn differing(a: &impl Record, b: &impl Record) -> Vec<String> {
    let (Some(a), Some(b)) = (a.fields(), b.fields()) else {
        return vec![];
    };
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        .filter(|key| a.get(*key) != b.get(*key))
        .cloned()
        .collect()
}

/// Value of an item after a change, and what stood in the way.
fn settle<T: Record>(
    before: Option<&T>,
    after: Option<&T>,
    current: Option<&T>,
    policy: Policy,
) -> Result<(Option<T>, Option<Clash>), Refusal> {
    if current == before || current == after {
        return Ok((after.cloned(), None));
    }
    let force = policy == Policy::Force;
    let pick = |wanted: Option<&T>| if force { wanted } else { current }.cloned();
    Ok(match (before, after, current) {
        (Some(before), None, Some(now)) => {
            (pick(None), Some(Clash::Fields(differing(before, now))))
        }
        (None, after, _) => (pick(after), Some(Clash::Exists)),
        (_, after, None) => (pick(after), Some(Clash::Gone)),
        (Some(before), Some(after), Some(now)) => {
            let fields = || Some((before.fields()?, after.fields()?, now.fields()?));
            let (old, new, mut now) = fields().ok_or(Refusal::Invalid)?;
            let mut taken = vec![];
            for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
                let (old, new) = (old.get(key), new.get(key));
                if old == new || now.get(key) == new {
                    continue;
                }
                if now.get(key) != old {
                    taken.push(key.clone());
                    if !force {
                        continue;
                    }
                }
                match new {
                    Some(value) => now.insert(key.clone(), value.clone()),
                    None => now.remove(key),
                };
            }
            let clash = (!taken.is_empty()).then_some(Clash::Fields(taken));
            (Some(T::build(now).ok_or(Refusal::Invalid)?), clash)
        }
    })
}

/// The part of an edit that takes effect on a project, and what stood in the way of the rest.
#[derive(Debug, Default, PartialEq)]
pub struct Resolved {
    /// Changes from the present state of the project.
    pub changes: Vec<Change>,
    /// Always empty for [`Policy::Strict`].
    pub conflicts: Vec<Conflict>,
}

/// Objects of one scene with their present and their next state.
type Edits<'a> = BTreeMap<EntityUid, (Option<&'a SceneEntity>, Option<SceneEntity>)>;

/// Compare an edit with the present state without changing anything.
pub fn resolve(
    project: &ProjectSnapshot,
    changes: &[Change],
    policy: Policy,
) -> Result<Resolved, Refusal> {
    let mut targets = BTreeSet::new();
    if !changes.iter().all(|c| targets.insert(c.target())) {
        return Err(Refusal::Invalid);
    }
    let mut out = Resolved::default();
    let mut clash = |target, clash| {
        out.conflicts.push(Conflict {
            target,
            clash,
            by: None,
        });
    };
    let exists = |name: &str| project.objects_in(name).is_some();
    // Scenes that this edit creates, and scenes that cannot take any part of it.
    let (mut fresh, mut barred) = (BTreeSet::new(), BTreeSet::new());
    for change in changes {
        if let Change::Scene { name, exists: true } = change {
            if exists(name) {
                clash(change.target(), Clash::Exists);
                barred.insert(name.as_str());
            } else {
                fresh.insert(name.as_str());
                out.changes.push(change.clone());
            }
        }
    }
    let mut objects: BTreeMap<&str, Edits> = BTreeMap::new();
    let mut resources = vec![];
    for change in changes {
        match change {
            Change::Scene { .. } => {}
            Change::Object {
                scene,
                id,
                before,
                after,
            } => {
                if barred.contains(scene.as_str()) {
                    continue;
                }
                let present = project.objects_in(scene);
                if present.is_none() && !fresh.contains(scene.as_str()) {
                    if after.is_some() {
                        clash(change.target(), Clash::Gone);
                    }
                    continue;
                }
                let now = present.and_then(|objects| objects.get(id));
                let (next, reason) = settle(before.as_deref(), after.as_deref(), now, policy)?;
                if let Some(reason) = reason {
                    clash(change.target(), reason);
                }
                if next.as_ref() == now {
                    continue;
                }
                let unlocks = before.as_ref().is_some_and(|d| d.components.locked)
                    && next.as_ref().is_some_and(|d| !d.components.locked);
                if now.is_some_and(|d| d.components.locked) && !unlocks {
                    clash(change.target(), Clash::Locked);
                    continue;
                }
                objects.entry(scene).or_default().insert(*id, (now, next));
            }
            Change::Light {
                scene,
                before,
                after,
            } => {
                if barred.contains(scene.as_str()) {
                    continue;
                }
                let blank = || fresh.contains(scene.as_str()).then(Lighting::default);
                let Some(now) = project.lighting_in(scene).or_else(blank) else {
                    clash(change.target(), Clash::Gone);
                    continue;
                };
                let (next, reason) = settle(Some(before), Some(after), Some(&now), policy)?;
                if let Some(reason) = reason {
                    clash(change.target(), reason);
                }
                if let Some(after) = next.filter(|next| *next != now) {
                    out.changes.push(Change::Light {
                        scene: scene.clone(),
                        before: now,
                        after,
                    });
                }
            }
            Change::Resource { id, before, after } => {
                let now = project.resources().get(id);
                let (next, reason) = settle(before.as_ref(), after.as_ref(), now, policy)?;
                if let Some(reason) = reason {
                    clash(change.target(), reason);
                }
                if next.as_ref() != now {
                    resources.push((*id, now, next));
                }
            }
            Change::Startup { before, after } => {
                let now = project.startup_scene();
                if !exists(after) && !fresh.contains(after.as_str()) {
                    clash(change.target(), Clash::Gone);
                } else if now != before && now != after && policy != Policy::Force {
                    clash(change.target(), Clash::Fields(vec!["startup".into()]));
                } else if now != after {
                    out.changes.push(Change::Startup {
                        before: now.into(),
                        after: after.clone(),
                    });
                }
            }
            Change::Keys { after, .. } => {
                let now = project.alternate_keys();
                if now != *after {
                    out.changes.push(Change::Keys {
                        before: now,
                        after: *after,
                    });
                }
            }
        }
    }
    for (&scene, edits) in &mut objects {
        family(project, scene, edits, policy, &mut clash);
    }
    // An object can come back after someone removed its picture or its sound.
    let added = resources.iter().filter(|(_, _, next)| next.is_some());
    let added: BTreeSet<_> = added.map(|(id, _, _)| *id).collect();
    let available = |id| project.resources().contains_key(&id) || added.contains(&id);
    let mut lost = BTreeSet::new();
    for (_, next) in objects.values_mut().flat_map(BTreeMap::values_mut) {
        let Some(data) = next else { continue };
        for slot in [&mut data.components.texture, &mut data.components.sound] {
            if let Some(id) = *slot
                && !available(id)
            {
                lost.insert(id);
                if policy != Policy::Strict {
                    *slot = None;
                }
            }
        }
    }
    for id in lost {
        clash(Target::Resource(id), Clash::Gone);
    }
    let survivors = |scene: &str| {
        let edits = objects.get(scene);
        let present = project.objects_in(scene).into_iter().flatten();
        let kept = present
            .filter(|(id, _)| !edits.is_some_and(|e| e.contains_key(id)))
            .map(|(_, data)| data);
        let next = edits.into_iter().flatten();
        kept.chain(next.filter_map(|(_, (_, next))| next.as_ref()))
            .collect::<Vec<_>>()
    };
    for (id, now, next) in resources {
        let names = project.scene_names().chain(fresh.iter().copied());
        let uses = |d: &&SceneEntity| {
            d.shape == Shape::Mesh(id)
                || [d.components.texture, d.components.sound].contains(&Some(id))
        };
        if next.is_none() && names.flat_map(survivors).any(|d| uses(&d)) {
            clash(Target::Resource(id), Clash::InUse);
            continue;
        }
        out.changes.push(Change::Resource {
            id,
            before: now.cloned(),
            after: next,
        });
    }
    let start = |changes: &[Change]| {
        changes.iter().find_map(|c| match c {
            Change::Startup { after, .. } => Some(after.clone()),
            _ => None,
        })
    };
    let start = start(&out.changes).unwrap_or_else(|| project.startup_scene().into());
    for change in changes {
        let Change::Scene {
            name,
            exists: false,
        } = change
        else {
            continue;
        };
        if !exists(name) {
            continue;
        }
        let sun = out.changes.iter().find_map(|c| match c {
            Change::Light { scene, after, .. } if scene == name => Some(*after),
            _ => None,
        });
        let sun = sun.or_else(|| project.lighting_in(name));
        let blank = survivors(name).is_empty() && sun == Some(Lighting::default());
        if start == *name || !blank {
            clash(change.target(), Clash::InUse);
        } else {
            out.changes.push(change.clone());
        }
    }
    for (scene, edits) in objects {
        for (id, (now, next)) in edits {
            if next.as_ref() != now {
                out.changes.push(Change::Object {
                    scene: scene.into(),
                    id,
                    before: now.cloned().map(Box::new),
                    after: next.map(Box::new),
                });
            }
        }
    }
    if policy == Policy::Strict && !out.conflicts.is_empty() {
        return Err(Refusal::Conflict(out.conflicts));
    }
    Ok(out)
}

/// Levels of parents in a project.
const DEPTH: usize = 24;

fn parent(data: Option<&SceneEntity>) -> Option<EntityUid> {
    data.and_then(|d| d.components.parent)
}

/// Objects stay below an existing parent, whoever created, moved or deleted the parent.
fn family(
    project: &ProjectSnapshot,
    scene: &str,
    edits: &mut Edits,
    policy: Policy,
    clash: &mut impl FnMut(Target, Clash),
) {
    let empty = BTreeMap::new();
    let present = project.objects_in(scene).unwrap_or(&empty);
    loop {
        // Someone else's object below a deleted parent keeps the parent in the scene. Deeper
        // parents follow, because the kept one can have a deleted parent of its own.
        while edits.values().any(|(_, next)| next.is_none()) {
            let mut kept = BTreeSet::new();
            for (id, data) in present {
                let above = match edits.get(id) {
                    Some((_, next)) => parent(next.as_ref()),
                    None => parent(Some(data)),
                };
                let deleted = |p: &EntityUid| edits.get(p).is_some_and(|(_, next)| next.is_none());
                kept.extend(above.filter(deleted));
            }
            if kept.is_empty() {
                break;
            }
            for id in kept {
                clash(Target::Object(scene.into(), id), Clash::InUse);
                edits.remove(&id);
            }
        }
        let known: BTreeSet<_> = edits
            .iter()
            .filter_map(|(id, (_, next))| next.is_some().then_some(*id))
            .collect();
        for (_, next) in edits.values_mut() {
            let Some(data) = next else { continue };
            let Some(parent) = data.components.parent else {
                continue;
            };
            if !known.contains(&parent) && !present.contains_key(&parent) {
                if policy == Policy::Strict {
                    clash(Target::Object(scene.into(), parent), Clash::Gone);
                } else {
                    data.components.parent = None;
                }
            }
        }
        if policy == Policy::Strict {
            return;
        }
        // Someone else can have put the wanted parent below the object. The object stays
        // where it is then, which can need a parent that this edit deletes.
        let Some(id) = tangled(present, edits) else {
            return;
        };
        if let Some((now, Some(next))) = edits.get_mut(&id) {
            next.components.parent = parent(*now);
        }
        let fields = vec!["components.parent".into()];
        clash(Target::Object(scene.into(), id), Clash::Fields(fields));
    }
}

/// An object with a new parent that would close a loop or nest the objects too deep.
fn tangled(present: &BTreeMap<EntityUid, SceneEntity>, edits: &Edits) -> Option<EntityUid> {
    let above = |id: EntityUid| match edits.get(&id) {
        Some((_, next)) => parent(next.as_ref()),
        None => parent(present.get(&id)),
    };
    let moved = |id: EntityUid| {
        let edit = edits.get(&id).filter(|(_, next)| next.is_some());
        edit.is_some_and(|(now, next)| parent(next.as_ref()) != parent(*now))
    };
    if !edits.keys().any(|id| moved(*id)) {
        return None;
    }
    // Loops first: an object that only hangs below one is not the reason for it.
    for deep in [false, true] {
        for &id in present.keys().chain(edits.keys()) {
            let mut cause = moved(id).then_some(id);
            let (mut at, mut depth) = (id, 0);
            while let Some(next) = above(at) {
                depth += 1;
                if next == id || (deep && depth > DEPTH) {
                    return cause;
                }
                if depth > DEPTH {
                    break;
                }
                cause = cause.or_else(|| moved(next).then_some(next));
                at = next;
            }
        }
    }
    None
}

/// The object without some files. None if it uses none of them.
fn without(data: &SceneEntity, files: &BTreeSet<EntityUid>) -> Option<SceneEntity> {
    let mut data = data.clone();
    let mut found = false;
    for slot in [&mut data.components.texture, &mut data.components.sound] {
        if slot.is_some_and(|id| files.contains(&id)) {
            *slot = None;
            found = true;
        }
    }
    if let Shape::Mesh(id) = data.shape
        && files.contains(&id)
    {
        data.shape = Shape::Cube;
        found = true;
    }
    found.then_some(data)
}

/// Write resolved changes. The project stays as it was when the result is not valid.
pub fn write(project: &mut ProjectSnapshot, changes: &[Change]) -> Result<(), SceneError> {
    let mut scenes: BTreeMap<&str, Vec<SceneOp>> = BTreeMap::new();
    let (mut added, mut removed) = (vec![], vec![]);
    let mut special = false;
    for change in changes {
        match change {
            Change::Object {
                scene,
                id,
                before,
                after,
            } => {
                let entity = *id;
                let op = match (before, after.as_deref().cloned()) {
                    (None, Some(data)) => SceneOp::SpawnEntity { entity, data },
                    (Some(_), Some(data)) => SceneOp::Replace { entity, data },
                    (_, None) => SceneOp::DeleteEntity { entity },
                };
                scenes.entry(scene).or_default().push(op);
            }
            Change::Light { scene, after, .. } => {
                let op = SceneOp::SetLighting { lighting: *after };
                scenes.entry(scene).or_default().push(op);
            }
            Change::Resource { id, after, .. } => {
                let list = if after.is_some() {
                    &mut added
                } else {
                    &mut removed
                };
                list.push(SceneOp::Resource {
                    id: *id,
                    value: after.clone(),
                });
            }
            _ => special = true,
        }
    }
    if !special && scenes.len() <= 1 {
        // The usual edit of one scene is atomic on its own.
        let open = project.active_scene().to_owned();
        let (scene, ops) = scenes.pop_first().unwrap_or((&open, vec![]));
        // Removing first lets a new file take over the name of an old one.
        removed.extend(added);
        removed.extend(ops);
        if removed.is_empty() {
            return Ok(());
        }
        return project.edit_in(scene, &removed).map(drop);
    }
    let mut next = project.clone();
    for change in changes {
        if let Change::Scene { name, exists: true } = change {
            next.add_scene(name)?;
        }
    }
    // A file can only go when no scene uses it anymore, and only then another one can take
    // over its name. So everything that changes lets go of these files first.
    let gone: BTreeSet<_> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Resource {
                id, after: None, ..
            } => Some(*id),
            _ => None,
        })
        .collect();
    let mut freed: BTreeMap<&str, Vec<SceneOp>> = BTreeMap::new();
    for change in changes.iter().filter(|_| !gone.is_empty()) {
        if let Change::Object {
            scene,
            id,
            before: Some(data),
            ..
        } = change
            && let Some(data) = without(data, &gone)
        {
            let op = SceneOp::Replace { entity: *id, data };
            freed.entry(scene).or_default().push(op);
        }
    }
    for (scene, ops) in freed {
        next.edit_in(scene, &ops)?;
    }
    removed.extend(added);
    if !removed.is_empty() {
        next.edit(&removed)?;
    }
    for (scene, ops) in scenes {
        next.edit_in(scene, &ops)?;
    }
    for change in changes {
        use rengine_core::SceneCommand::{AlternateKeys, Startup};
        let command = match change {
            Change::Startup { after, .. } => Startup(after.clone()),
            Change::Keys { after, .. } => AlternateKeys(*after),
            _ => continue,
        };
        next.edit(&[SceneOp::Scene { command }])?;
    }
    for change in changes {
        if let Change::Scene {
            name,
            exists: false,
        } = change
        {
            next.remove_scene(name)?;
        }
    }
    *project = next;
    Ok(())
}

/// Apply an edit completely or not at all. The room and every replica run this same code,
/// so the same edits in the same order always lead to the same project.
pub fn apply(project: &mut ProjectSnapshot, changes: &[Change]) -> Result<Vec<Change>, Refusal> {
    let resolved = resolve(project, changes, Policy::Strict)?;
    write(project, &resolved.changes).map_err(|_| Refusal::Invalid)?;
    Ok(resolved.changes)
}

/// Whether the content of a proposal is within the limits of a project, so everybody can
/// draw it. It may still not fit the present project.
pub fn drawable(changes: &[Change]) -> bool {
    let mut ops = vec![];
    for change in changes {
        ops.push(match change {
            Change::Object {
                after: Some(data), ..
            } => {
                let mut data = (**data).clone();
                data.components.parent = None;
                data.components.texture = None;
                data.components.sound = None;
                let entity = EntityUid::generate();
                SceneOp::SpawnEntity { entity, data }
            }
            Change::Light { after, .. } => SceneOp::SetLighting { lighting: *after },
            Change::Resource { id, after, .. } if after.is_some() => SceneOp::Resource {
                id: *id,
                value: after.clone(),
            },
            _ => continue,
        });
    }
    ops.is_empty() || ProjectSnapshot::default().edit(&ops).is_ok()
}

/// Everything that differs between two states of a project. The open scene does not count.
pub fn diff(before: &ProjectSnapshot, after: &ProjectSnapshot) -> Vec<Change> {
    let mut out = vec![];
    let names: BTreeSet<_> = before.scene_names().chain(after.scene_names()).collect();
    let empty = BTreeMap::new();
    for name in names {
        let (old, new) = (before.objects_in(name), after.objects_in(name));
        if old.is_some() != new.is_some() {
            out.push(Change::Scene {
                name: name.into(),
                exists: new.is_some(),
            });
        }
        let light = |project: &ProjectSnapshot| project.lighting_in(name).unwrap_or_default();
        if light(before) != light(after) {
            out.push(Change::Light {
                scene: name.into(),
                before: light(before),
                after: light(after),
            });
        }
        let (old, new) = (old.unwrap_or(&empty), new.unwrap_or(&empty));
        let mut push =
            |id: EntityUid, before: Option<&SceneEntity>, after: Option<&SceneEntity>| {
                if before != after {
                    out.push(Change::Object {
                        scene: name.into(),
                        id,
                        before: before.cloned().map(Box::new),
                        after: after.cloned().map(Box::new),
                    });
                }
            };
        for (id, data) in old {
            push(*id, Some(data), new.get(id));
        }
        for (id, data) in new {
            if !old.contains_key(id) {
                push(*id, None, Some(data));
            }
        }
    }
    let (old, new) = (before.resources(), after.resources());
    for id in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        if old.get(id) != new.get(id) {
            out.push(Change::Resource {
                id: *id,
                before: old.get(id).cloned(),
                after: new.get(id).cloned(),
            });
        }
    }
    if before.startup_scene() != after.startup_scene() {
        out.push(Change::Startup {
            before: before.startup_scene().into(),
            after: after.startup_scene().into(),
        });
    }
    if before.alternate_keys() != after.alternate_keys() {
        out.push(Change::Keys {
            before: before.alternate_keys(),
            after: after.alternate_keys(),
        });
    }
    out
}

struct Hasher(Sha256);
impl std::io::Write for Hasher {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Checksum of the document. It does not depend on the open scene or on the revision.
pub fn digest(project: &ProjectSnapshot) -> [u8; 32] {
    let scenes: BTreeMap<_, _> = project
        .scene_names()
        .map(|name| (name, (project.lighting_in(name), project.objects_in(name))))
        .collect();
    let content = (
        scenes,
        project.resources(),
        project.startup_scene(),
        project.alternate_keys(),
    );
    let mut hasher = std::io::BufWriter::new(Hasher(Sha256::new()));
    // Writing to a hasher cannot fail, and every map in the document has text keys.
    let _ = serde_json::to_writer(&mut hasher, &content);
    match hasher.into_inner() {
        Ok(hasher) => hasher.0.finalize().into(),
        Err(_) => [0; 32],
    }
}

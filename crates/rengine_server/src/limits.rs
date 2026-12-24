//! What fits into a room. The project has to stay small enough for the project file of
//! everybody in the room, or they could no longer save what they see.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use rengine_collab::{
    change::{Change, Clash, Conflict, Refusal, Target},
    message::{FileInfo, MAX_FILE_COUNT, MAX_FILES, MAX_OBJECTS, MAX_RESOURCES},
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneEntity, Shape};
use serde::Serialize;

/// Largest project as the text of its file. Editors accept 16 MB, and the rest is for the
/// scene names, the lights and the list of models.
const MAX_PROJECT: usize = 15 << 20;
/// Steps that the fields of a catalog entry are indented.
const LISTED: usize = 2;

/// Text that nobody needs, only its size.
#[derive(Default)]
struct Count {
    bytes: usize,
    lines: usize,
}

impl io::Write for Count {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.bytes += data.len();
        self.lines += data.iter().filter(|b| **b == b'\n').count();
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Bytes of a value in a message.
pub(crate) fn length(value: &impl Serialize) -> usize {
    let mut count = Count::default();
    // Counting cannot fail, and every key in these values is text.
    let _ = serde_json::to_writer(&mut count, value);
    count.bytes
}

/// Bytes of one entry in a project file, with its name and its punctuation.
fn entry(value: &impl Serialize, depth: usize) -> usize {
    let mut count = Count::default();
    let _ = serde_json::to_writer_pretty(&mut count, value);
    // A line break, the identity in quotation marks, a colon with a space and a comma.
    count.bytes + 2 * depth * (count.lines + 1) + 42
}

/// Steps that the fields of an object are indented. Everybody can have another scene open,
/// and the objects of the others are deeper in the file.
fn depth(scenes: usize) -> usize {
    if scenes > 1 { 5 } else { LISTED }
}

/// Size of a project in its file. It follows every edit without reading everything again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    bytes: usize,
    depth: usize,
}

impl Size {
    pub fn of(project: &ProjectSnapshot) -> Self {
        Self::at(project, depth(project.scene_names().count()))
    }

    fn at(project: &ProjectSnapshot, depth: usize) -> Self {
        let objects = project.all_objects().map(|data| entry(data, depth));
        let listed = project.resources().values().map(|r| entry(r, LISTED));
        Self {
            bytes: objects.chain(listed).sum(),
            depth,
        }
    }

    /// Size after an edit from the present state. A limit only stops what makes it worse, so
    /// a project that is too large already can still be changed and tidied up.
    pub fn after(self, project: &ProjectSnapshot, changes: &[Change]) -> Result<Self, Refusal> {
        let scenes = |wanted: bool| {
            let scene =
                |c: &&Change| matches!(c, Change::Scene { exists, .. } if *exists == wanted);
            changes.iter().filter(scene).count()
        };
        let depth = depth(project.scene_names().count() + scenes(true) - scenes(false));
        let mut size = if depth == self.depth {
            self
        } else {
            Self::at(project, depth)
        };
        let (mut objects, mut resources) = (0, 0);
        for change in changes {
            let (count, before, after) = match change {
                Change::Object { before, after, .. } => {
                    let measure = |data: &SceneEntity| entry(data, depth);
                    let before = before.as_deref().map(measure);
                    (&mut objects, before, after.as_deref().map(measure))
                }
                Change::Resource { before, after, .. } => {
                    let before = before.as_ref().map(|r| entry(r, LISTED));
                    let after = after.as_ref().map(|r| entry(r, LISTED));
                    (&mut resources, before, after)
                }
                _ => continue,
            };
            *count += isize::from(after.is_some()) - isize::from(before.is_some());
            size.bytes = (size.bytes + after.unwrap_or(0)).saturating_sub(before.unwrap_or(0));
        }
        let present = project.scene_names().filter_map(|s| project.objects_in(s));
        let present = present.map(BTreeMap::len).sum();
        let beyond = |now: usize, more: isize, limit: usize| {
            more > 0 && now.saturating_add_signed(more) > limit
        };
        if beyond(present, objects, MAX_OBJECTS)
            || beyond(project.resources().len(), resources, MAX_RESOURCES)
            || size.bytes > MAX_PROJECT && size.bytes > self.bytes
        {
            return Err(Refusal::Limit);
        }
        Ok(size)
    }
}

/// Model of an object. The catalog may have it, otherwise it was generated.
fn mesh(data: &SceneEntity) -> Option<EntityUid> {
    match data.shape {
        Shape::Mesh(id) => Some(id),
        _ => None,
    }
}

/// Check the models that an edit brings into the project. One that is not in the catalog
/// counts as a generated one, so an entry that someone deleted in the meantime would become
/// a model that nobody has.
pub(crate) fn models(
    project: &ProjectSnapshot,
    changes: &[Change],
    retired: &BTreeSet<EntityUid>,
) -> Result<(), Refusal> {
    let mut listed = BTreeMap::new();
    let mut objects = BTreeMap::new();
    for change in changes {
        match change {
            Change::Resource { id, after, .. } => {
                listed.insert(*id, after.is_some());
            }
            Change::Object {
                scene,
                id,
                before,
                after,
            } => {
                let used = [before, after].map(|data| data.as_deref().and_then(mesh));
                objects.insert((scene.as_str(), *id), used);
            }
            _ => {}
        }
    }
    let present = |id: &EntityUid| project.resources().contains_key(id);
    let generated = |id: &EntityUid| !listed.get(id).copied().unwrap_or_else(|| present(id));
    let next = objects.values().filter_map(|[_, after]| *after);
    let next: BTreeSet<_> = next.filter(generated).collect();
    let fresh = objects.values().filter(|[before, after]| before != after);
    let fresh = fresh.filter_map(|[_, after]| *after).filter(generated);
    let fresh: BTreeSet<_> = fresh.collect();
    if fresh.is_empty() {
        return Ok(());
    }
    let gone: Vec<_> = fresh
        .intersection(retired)
        .map(|id| Conflict {
            target: Target::Resource(*id),
            clash: Clash::Gone,
            by: None,
        })
        .collect();
    if !gone.is_empty() {
        return Err(Refusal::Conflict(gone));
    }
    let (mut before, mut after) = (BTreeSet::new(), next);
    for scene in project.scene_names() {
        for (id, data) in project.objects_in(scene).into_iter().flatten() {
            let Some(model) = mesh(data) else { continue };
            if !present(&model) {
                before.insert(model);
            }
            if !objects.contains_key(&(scene, *id)) && generated(&model) {
                after.insert(model);
            }
        }
    }
    if after.len() > MAX_RESOURCES && after.len() > before.len() {
        return Err(Refusal::Limit);
    }
    Ok(())
}

/// Identities of the files that a project needs.
pub(crate) fn used_files(project: &ProjectSnapshot) -> BTreeSet<EntityUid> {
    let sources = project.resources().values().map(|r| r.source);
    project
        .all_objects()
        .filter_map(mesh)
        .chain(sources)
        .collect()
}

/// Whether a room can keep all of these files. Equal content under two names is on the disk
/// only once.
pub(crate) fn fits(files: impl Iterator<Item = FileInfo>) -> bool {
    let mut count = 0;
    let mut contents = BTreeMap::new();
    for file in files {
        count += 1;
        contents.insert(file.digest, file.size);
    }
    count <= MAX_FILE_COUNT && contents.into_values().sum::<u64>() <= MAX_FILES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{Outcome, cube, listed, scene, spawn};
    use rengine_collab::change::{self, Policy};
    use rengine_core::{Kind, SceneOp};

    /// Everything of a project file that the size does not count.
    fn frame(project: &ProjectSnapshot) -> Outcome<usize> {
        let mut empty = ProjectSnapshot::default();
        for name in project.scene_names().filter(|name| *name != "Ana") {
            change::write(&mut empty, &[scene(name, true)])?;
        }
        Ok(serde_json::to_vec_pretty(&empty)?.len())
    }

    #[test]
    fn the_size_is_that_of_the_project_file_after_any_number_of_edits() -> Outcome {
        let mut project = ProjectSnapshot::default();
        let mut size = Size::of(&project);
        assert_eq!(size.bytes, 0);
        let mut apply = |project: &mut ProjectSnapshot, changes: Vec<Change>| -> Outcome {
            let resolved = change::resolve(project, &changes, Policy::Strict);
            let changes = resolved.map_err(|why| format!("{why:?}"))?.changes;
            size = size
                .after(project, &changes)
                .map_err(|why| format!("{why:?}"))?;
            change::write(project, &changes)?;
            assert_eq!(size, Size::of(project));
            Ok(())
        };
        let start: Vec<_> = (0..40)
            .map(|n| spawn("Ana", cube(&format!("Ağaç {n}"))))
            .collect();
        apply(&mut project, start)?;
        let id = EntityUid::generate();
        let (before, after) = (None, Some(listed("bark.png", Kind::Texture)));
        apply(&mut project, vec![Change::Resource { id, before, after }])?;
        for n in 0..200 {
            let (id, data) = project
                .entities()
                .iter()
                .nth(n % 40)
                .map(|(id, data)| (*id, data.clone()))
                .ok_or("object")?;
            let mut next = data.clone();
            next.transform.translation[0] = n as f32 / 7.;
            next.color = [n as f32 / 200.; 3];
            let object = Change::Object {
                scene: "Ana".into(),
                id,
                before: Some(Box::new(data)),
                after: Some(Box::new(next)),
            };
            apply(&mut project, vec![object])?;
        }
        // The file of someone who has the only scene open.
        let file = serde_json::to_vec_pretty(&project)?.len();
        let counted = Size::of(&project).bytes + frame(&project)?;
        assert!(counted.abs_diff(file) < 40, "{counted} instead of {file}");

        // Another scene makes the first one deeper for the person who opens it.
        apply(
            &mut project,
            vec![scene("Cave", true), spawn("Cave", cube("Lamp"))],
        )?;
        let mut other = project.clone();
        let command = rengine_core::SceneCommand::Open("Cave".into());
        other.edit(&[SceneOp::Scene { command }])?;
        let file = serde_json::to_vec_pretty(&other)?.len();
        let counted = Size::of(&project).bytes + frame(&project)?;
        assert!(
            counted >= file && counted < file + 200,
            "{counted} for {file}"
        );
        let lamp = project.objects_in("Cave").and_then(|all| all.iter().next());
        let (id, data) = lamp.ok_or("lamp")?;
        let gone = Change::Object {
            scene: "Cave".into(),
            id: *id,
            before: Some(Box::new(data.clone())),
            after: None,
        };
        apply(&mut project, vec![gone, scene("Cave", false)])?;
        assert_eq!(depth(1), size.depth);
        Ok(())
    }

    #[test]
    fn a_limit_only_stops_what_makes_a_project_larger() -> Outcome {
        let mut project = ProjectSnapshot::default();
        let many = |count: usize| -> Vec<_> {
            (0..count)
                .map(|_| spawn("Ana", cube(&"x".repeat(64))))
                .collect()
        };
        let one = entry(&cube(&"x".repeat(64)), 2);
        let full = MAX_PROJECT / one;
        change::write(&mut project, &many(full))?;
        let size = Size::of(&project);
        assert!(size.bytes <= MAX_PROJECT);
        assert_eq!(size.after(&project, &many(1)), Err(Refusal::Limit));
        // The same objects need more space in the file as soon as there are two scenes.
        let another = [scene("Cave", true)];
        assert_eq!(size.after(&project, &another), Err(Refusal::Limit));
        let mut small = cube("x");
        let (id, data) = project.entities().iter().next().ok_or("object")?;
        let replace = |after: SceneEntity| Change::Object {
            scene: "Ana".into(),
            id: *id,
            before: Some(Box::new(data.clone())),
            after: Some(Box::new(after)),
        };
        assert!(size.after(&project, &[replace(small.clone())]).is_ok());
        // Beyond the limit from the start, for example because it was made without a room.
        let beyond = Size {
            bytes: size.bytes + MAX_PROJECT,
            ..size
        };
        assert!(beyond.after(&project, &[replace(small.clone())]).is_ok());
        small.name = "x".repeat(64);
        small.color = [0.123_456_7; 3];
        assert_eq!(
            beyond.after(&project, &[replace(small)]),
            Err(Refusal::Limit)
        );
        Ok(())
    }

    #[test]
    fn a_project_has_a_limited_number_of_generated_models() -> Outcome {
        let mut project = ProjectSnapshot::default();
        let nothing = BTreeSet::new();
        let model = |id| {
            let shape = Shape::Mesh(id);
            spawn(
                "Ana",
                SceneEntity {
                    shape,
                    ..cube("Fox")
                },
            )
        };
        let ids: Vec<_> = (0..MAX_RESOURCES).map(|_| EntityUid::generate()).collect();
        let all: Vec<_> = ids.iter().map(|id| model(*id)).collect();
        assert_eq!(models(&project, &all, &nothing), Ok(()));
        let more = [&all[..], &[model(EntityUid::generate())]].concat();
        assert_eq!(models(&project, &more, &nothing), Err(Refusal::Limit));
        change::write(&mut project, &all)?;
        let extra = [model(EntityUid::generate())];
        assert_eq!(models(&project, &extra, &nothing), Err(Refusal::Limit));
        // A second object with a known model is no new model.
        assert_eq!(models(&project, &[model(ids[3])], &nothing), Ok(()));
        // Neither is one from the catalog, even when it arrives together with its object.
        let id = EntityUid::generate();
        let after = Some(listed("fox.glb", Kind::Model));
        let entry = Change::Resource {
            id,
            before: None,
            after,
        };
        assert_eq!(models(&project, &[entry, model(id)], &nothing), Ok(()));
        // One model can take the place of another one.
        let [Change::Object { id, after, .. }, ..] = &all[..] else {
            return Err("object".into());
        };
        let gone = Change::Object {
            scene: "Ana".into(),
            id: *id,
            before: after.clone(),
            after: None,
        };
        let swap = [gone, model(EntityUid::generate())];
        assert_eq!(models(&project, &swap, &nothing), Ok(()));
        Ok(())
    }

    #[test]
    fn a_model_that_left_the_catalog_does_not_come_back_as_a_generated_one() {
        let project = ProjectSnapshot::default();
        let id = EntityUid::generate();
        let shape = Shape::Mesh(id);
        let object = spawn(
            "Ana",
            SceneEntity {
                shape,
                ..cube("Fox")
            },
        );
        let retired = BTreeSet::from([id]);
        let conflict = Conflict {
            target: Target::Resource(id),
            clash: Clash::Gone,
            by: None,
        };
        assert_eq!(
            models(&project, std::slice::from_ref(&object), &retired),
            Err(Refusal::Conflict(vec![conflict]))
        );
        // Undo brings the entry back in the same step.
        let after = Some(listed("fox.glb", Kind::Model));
        let entry = Change::Resource {
            id,
            before: None,
            after,
        };
        assert_eq!(models(&project, &[entry, object], &retired), Ok(()));
    }

    #[test]
    fn equal_content_counts_once() {
        let file = |n: u8, size| FileInfo {
            id: EntityUid::generate(),
            digest: [n; 32],
            size,
            kind: rengine_collab::message::FileKind::Model,
        };
        let half = MAX_FILES / 2;
        assert!(fits([file(1, half), file(2, half)].into_iter()));
        assert!(fits(
            [file(1, half), file(2, half), file(2, half)].into_iter()
        ));
        assert!(!fits(
            [file(1, half), file(2, half), file(3, 1)].into_iter()
        ));
        assert!(fits((0..MAX_FILE_COUNT).map(|_| file(1, 5))));
        assert!(!fits((0..=MAX_FILE_COUNT).map(|_| file(1, 5))));
    }
}

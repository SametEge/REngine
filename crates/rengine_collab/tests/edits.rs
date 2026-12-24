//! What happens to a project when several people edit it: merging, conflicts and undo.

use std::{error::Error, sync::mpsc, thread, time::Duration};

use rengine_collab::{
    change::{Change, Clash, Conflict, Edit, Policy, Refusal, Target, apply, diff, digest},
    change::{Resolved, resolve, write},
    message::{Commit, Event, MAX_OBJECTS, Presence},
    past::{Past, Stepped},
    replica::{Replica, Step},
};
use rengine_core::{
    Components, EntityUid, Gameplay, Kind, Lighting, ProjectSnapshot, Resource, SceneCommand,
    SceneEntity, SceneOp, Shape, Transform,
};

type Outcome = Result<(), Box<dyn Error>>;
type Attempt<T> = Result<T, Box<dyn Error>>;

/// Scene of a new project.
const MAIN: &str = "Ana";
const RED: [f32; 3] = [1., 0., 0.];
const GREEN: [f32; 3] = [0., 1., 0.];
const BLUE: [f32; 3] = [0., 0., 1.];

fn cube(name: &str) -> SceneEntity {
    SceneEntity {
        components: Components::default(),
        gameplay: None,
        name: name.into(),
        shape: Shape::Cube,
        transform: Transform {
            translation: [1., 0.5, -2.],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [0.5; 3],
    }
}

fn below(name: &str, parent: EntityUid) -> SceneEntity {
    let mut data = cube(name);
    data.components.parent = Some(parent);
    data
}

fn textured(name: &str, texture: EntityUid) -> SceneEntity {
    let mut data = cube(name);
    data.components.texture = Some(texture);
    data
}

fn file(name: &str, kind: Kind) -> Resource {
    Resource {
        source: EntityUid::generate(),
        digest: [7; 32],
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    }
}

fn spawn(entity: EntityUid, data: SceneEntity) -> SceneOp {
    SceneOp::SpawnEntity { entity, data }
}

fn publish(id: EntityUid, value: Resource) -> SceneOp {
    let value = Some(value);
    SceneOp::Resource { id, value }
}

fn command(command: SceneCommand) -> [SceneOp; 1] {
    [SceneOp::Scene { command }]
}

/// Project with some objects in its first scene.
fn project(objects: Vec<(EntityUid, SceneEntity)>) -> Attempt<ProjectSnapshot> {
    let mut project = ProjectSnapshot::default();
    let ops: Vec<_> = objects.into_iter().map(|(id, d)| spawn(id, d)).collect();
    project.edit(&ops)?;
    Ok(project)
}

fn one(name: &str) -> Attempt<(ProjectSnapshot, EntityUid)> {
    let id = EntityUid::generate();
    Ok((project(vec![(id, cube(name))])?, id))
}

/// Changes that someone makes in the editor while they look at `project`.
fn edited(
    project: &ProjectSnapshot,
    work: impl FnOnce(&mut ProjectSnapshot) -> Outcome,
) -> Attempt<Vec<Change>> {
    let mut next = project.clone();
    work(&mut next)?;
    Ok(diff(project, &next))
}

fn ops(project: &ProjectSnapshot, ops: &[SceneOp]) -> Attempt<Vec<Change>> {
    edited(project, |p| {
        p.edit(ops)?;
        Ok(())
    })
}

/// Change the fields of one object of the first scene.
fn alter(
    project: &ProjectSnapshot,
    id: EntityUid,
    work: impl FnOnce(&mut SceneEntity),
) -> Attempt<Vec<Change>> {
    let mut data = object(project, id)?.clone();
    work(&mut data);
    ops(project, &[SceneOp::Replace { entity: id, data }])
}

fn delete(project: &ProjectSnapshot, ids: &[EntityUid]) -> Attempt<Vec<Change>> {
    let list: Vec<_> = ids
        .iter()
        .map(|&entity| SceneOp::DeleteEntity { entity })
        .collect();
    ops(project, &list)
}

fn object(project: &ProjectSnapshot, id: EntityUid) -> Attempt<&SceneEntity> {
    let objects = project.objects_in(MAIN).ok_or("no first scene")?;
    Ok(objects.get(&id).ok_or("the object is gone")?)
}

fn has(project: &ProjectSnapshot, id: EntityUid) -> bool {
    object(project, id).is_ok()
}

fn accept(project: &mut ProjectSnapshot, changes: &[Change]) -> Attempt<Vec<Change>> {
    apply(project, changes).map_err(|why| format!("refused: {why:?}").into())
}

fn conflict(target: Target, clash: Clash) -> Conflict {
    Conflict {
        target,
        clash,
        by: None,
    }
}

fn on(id: EntityUid, clash: Clash) -> Conflict {
    conflict(Target::Object(MAIN.into(), id), clash)
}

fn fields(names: &[&str]) -> Clash {
    Clash::Fields(names.iter().map(|&name| name.into()).collect())
}

/// The edit is refused for exactly these reasons, and nothing of it takes effect.
#[track_caller]
fn refused(project: &ProjectSnapshot, changes: &[Change], conflicts: Vec<Conflict>) {
    let mut copy = project.clone();
    let answer = apply(&mut copy, changes);
    assert_eq!(answer, Err(Refusal::Conflict(conflicts)));
    assert_eq!(&copy, project);
}

/// Resolve and write like undo and "replace anyway" do.
fn settle(
    project: &mut ProjectSnapshot,
    changes: &[Change],
    policy: Policy,
) -> Attempt<Vec<Conflict>> {
    let Resolved { changes, conflicts } =
        resolve(project, changes, policy).map_err(|why| format!("refused: {why:?}"))?;
    write(project, &changes)?;
    Ok(conflicts)
}

/// Make an own edit and remember it for undo.
fn act(project: &mut ProjectSnapshot, past: &mut Past, changes: Vec<Change>) -> Attempt<Edit> {
    accept(project, &changes)?;
    let edit = Edit::new(changes);
    past.record(&edit);
    Ok(edit)
}

fn step(past: &mut Past, project: &mut ProjectSnapshot, redo: bool) -> Attempt<Stepped> {
    Ok(past.step(project, redo).ok_or("nothing to step to")?)
}

#[test]
fn different_fields_of_one_object_merge_in_any_order() -> Outcome {
    let (base, id) = one("Hut")?;
    let first = alter(&base, id, |d| {
        d.color = RED;
        d.transform.translation = [4., 5., 6.];
        d.gameplay = Some(Gameplay::Finish);
    })?;
    let second = alter(&base, id, |d| {
        d.name = "Cabin".into();
        d.transform.scale = [2., 3., 4.];
        d.components.collider = true;
    })?;
    let mut results = vec![];
    for order in [[&first, &second], [&second, &first]] {
        let mut project = base.clone();
        for changes in order {
            accept(&mut project, changes)?;
        }
        let data = object(&project, id)?;
        assert_eq!(data.color, RED);
        assert_eq!(data.transform.translation, [4., 5., 6.]);
        assert_eq!(data.gameplay, Some(Gameplay::Finish));
        assert_eq!(data.name, "Cabin");
        assert_eq!(data.transform.scale, [2., 3., 4.]);
        assert!(data.components.collider);
        // Nobody touched the rest.
        assert_eq!(data.transform.rotation, [0., 0., 0., 1.]);
        assert_eq!(data.shape, Shape::Cube);
        results.push(digest(&project));
    }
    assert_eq!(results[0], results[1]);
    Ok(())
}

#[test]
fn a_field_that_someone_else_changed_refuses_the_whole_edit_and_is_named() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let theirs = alter(&base, id, |d| {
        d.color = RED;
        d.name = "Red hut".into();
        d.transform.scale = [2.; 3];
    })?;
    accept(&mut project, &theirs)?;
    let one_field = alter(&base, id, |d| {
        d.color = BLUE;
        d.transform.translation = [9.; 3];
    })?;
    refused(&project, &one_field, vec![on(id, fields(&["color"]))]);
    let several = alter(&base, id, |d| {
        d.transform.scale = [3.; 3];
        d.name = "Blue hut".into();
        d.color = BLUE;
        d.shape = Shape::Cone;
    })?;
    let names = fields(&["color", "name", "transform.scale"]);
    refused(&project, &several, vec![on(id, names)]);
    Ok(())
}

#[test]
fn two_people_who_want_the_same_value_do_not_disturb_each_other() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    accept(&mut project, &alter(&base, id, |d| d.color = RED)?)?;
    let same = alter(&base, id, |d| {
        d.color = RED;
        d.name = "Red hut".into();
    })?;
    accept(&mut project, &same)?;
    assert_eq!(object(&project, id)?.color, RED);
    assert_eq!(object(&project, id)?.name, "Red hut");
    Ok(())
}

#[test]
fn an_object_that_someone_deleted_cannot_be_edited_but_can_be_deleted_again() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    accept(&mut project, &delete(&base, &[id])?)?;
    let paint = alter(&base, id, |d| d.color = RED)?;
    refused(&project, &paint, vec![on(id, Clash::Gone)]);
    // Both wanted it gone, so nobody has to hear about it.
    assert_eq!(accept(&mut project, &delete(&base, &[id])?)?, vec![]);
    assert!(!has(&project, id));
    Ok(())
}

#[test]
fn deleting_an_object_does_not_discard_the_new_work_of_someone_else() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let theirs = alter(&base, id, |d| {
        d.components.hidden = true;
        d.transform.rotation = [0., 1., 0., 0.];
    })?;
    accept(&mut project, &theirs)?;
    let names = fields(&["components.hidden", "transform.rotation"]);
    refused(&project, &delete(&base, &[id])?, vec![on(id, names)]);
    Ok(())
}

#[test]
fn an_identity_that_exists_already_is_not_overwritten() -> Outcome {
    let (base, _) = one("Hut")?;
    let id = EntityUid::generate();
    let mut project = base.clone();
    accept(&mut project, &ops(&base, &[spawn(id, cube("Theirs"))])?)?;
    let mine = ops(&base, &[spawn(id, cube("Mine"))])?;
    refused(&project, &mine, vec![on(id, Clash::Exists)]);
    assert_eq!(object(&project, id)?.name, "Theirs");
    Ok(())
}

#[test]
fn a_parent_is_not_deleted_while_someone_adds_a_child() -> Outcome {
    let (base, parent) = one("Table")?;
    let cup = EntityUid::generate();
    let add = ops(&base, &[spawn(cup, below("Cup", parent))])?;
    let remove = delete(&base, &[parent])?;

    let mut project = base.clone();
    accept(&mut project, &add)?;
    refused(&project, &remove, vec![on(parent, Clash::InUse)]);

    // The other way round the child has no place anymore.
    let mut project = base.clone();
    accept(&mut project, &remove)?;
    refused(&project, &add, vec![on(parent, Clash::Gone)]);
    assert!(!has(&project, cup));
    Ok(())
}

#[test]
fn a_group_stays_as_far_as_the_object_of_someone_else_needs_it() -> Outcome {
    let [house, room, shelf, book] = std::array::from_fn(|_| EntityUid::generate());
    let base = project(vec![
        (house, cube("House")),
        (room, below("Room", house)),
        (shelf, below("Shelf", room)),
    ])?;
    let mut project = base.clone();
    let theirs = ops(&base, &[spawn(book, below("Book", room))])?;
    accept(&mut project, &theirs)?;
    let remove = delete(&base, &[house, room, shelf])?;
    assert!(apply(&mut project.clone(), &remove).is_err());
    let kept = settle(&mut project, &remove, Policy::Yield)?;
    // The room stays for the book, and the house stays for the room.
    let want = vec![on(room, Clash::InUse), on(house, Clash::InUse)];
    assert_eq!(kept, want);
    assert!(has(&project, house) && has(&project, room) && has(&project, book));
    assert!(!has(&project, shelf));
    assert_eq!(object(&project, book)?.components.parent, Some(room));
    Ok(())
}

#[test]
fn two_people_cannot_put_two_objects_below_each_other() -> Outcome {
    let [a, b] = std::array::from_fn(|_| EntityUid::generate());
    let base = project(vec![(a, cube("A")), (b, cube("B"))])?;
    let mut project = base.clone();
    accept(
        &mut project,
        &alter(&base, a, |d| d.components.parent = Some(b))?,
    )?;
    let before = project.clone();
    let mine = alter(&base, b, |d| {
        d.components.parent = Some(a);
        d.color = RED;
    })?;
    assert!(apply(&mut project, &mine).is_err());
    assert_eq!(project, before);
    Ok(())
}

#[test]
fn a_locked_object_only_accepts_the_edit_that_unlocks_it() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    accept(
        &mut project,
        &alter(&base, id, |d| d.components.locked = true)?,
    )?;
    // Made before the lock arrived, and made in spite of it.
    let early = alter(&base, id, |d| d.color = RED)?;
    refused(&project, &early, vec![on(id, Clash::Locked)]);
    let late = alter(&project, id, |d| d.color = RED)?;
    refused(&project, &late, vec![on(id, Clash::Locked)]);
    let remove = delete(&project, &[id])?;
    refused(&project, &remove, vec![on(id, Clash::Locked)]);
    let unlock = alter(&project, id, |d| {
        d.components.locked = false;
        d.color = BLUE;
    })?;
    accept(&mut project, &unlock)?;
    assert!(!object(&project, id)?.components.locked);
    assert_eq!(object(&project, id)?.color, BLUE);
    let again = alter(&project, id, |d| d.color = RED)?;
    accept(&mut project, &again)?;
    assert_eq!(object(&project, id)?.color, RED);
    Ok(())
}

#[test]
fn a_file_in_use_stays_in_the_catalog() -> Outcome {
    let [wood, stone, sound, model] = std::array::from_fn(|_| EntityUid::generate());
    let mut base = ProjectSnapshot::default();
    base.edit(&[
        publish(wood, file("wood.png", Kind::Texture)),
        publish(stone, file("stone.png", Kind::Texture)),
        publish(sound, file("wind.wav", Kind::Audio)),
        publish(model, file("tree.glb", Kind::Model)),
    ])?;
    base.add_scene("Cave")?;
    let unlink = |project: &ProjectSnapshot, id| {
        let value = None;
        ops(project, &[SceneOp::Resource { id, value }])
    };
    // Someone uses the files in a scene that is not open.
    let mut project = base.clone();
    let mut tree = textured("Tree", wood);
    tree.components.sound = Some(sound);
    tree.shape = Shape::Mesh(model);
    let id = EntityUid::generate();
    let theirs = edited(&base, |p| {
        p.edit_in("Cave", &[spawn(id, tree)])?;
        Ok(())
    })?;
    accept(&mut project, &theirs)?;
    for used in [wood, sound, model] {
        let want = conflict(Target::Resource(used), Clash::InUse);
        refused(&project, &unlink(&base, used)?, vec![want]);
    }
    accept(&mut project, &unlink(&base, stone)?)?;
    assert!(!project.resources().contains_key(&stone));
    // The last use and the file can go in one edit.
    let both = edited(&project, |p| {
        p.edit_in("Cave", &[SceneOp::DeleteEntity { entity: id }])?;
        p.edit(&[SceneOp::Resource {
            id: wood,
            value: None,
        }])?;
        Ok(())
    })?;
    accept(&mut project, &both)?;
    assert!(!project.resources().contains_key(&wood));
    Ok(())
}

#[test]
fn a_texture_that_someone_removed_cannot_be_applied_anymore() -> Outcome {
    let (mut base, id) = one("Hut")?;
    let wood = EntityUid::generate();
    base.edit(&[publish(wood, file("wood.png", Kind::Texture))])?;
    let mut project = base.clone();
    let remove = SceneOp::Resource {
        id: wood,
        value: None,
    };
    accept(&mut project, &ops(&base, &[remove])?)?;
    let before = project.clone();
    let mine = alter(&base, id, |d| d.components.texture = Some(wood))?;
    assert!(apply(&mut project, &mine).is_err());
    assert_eq!(project, before);
    Ok(())
}

#[test]
fn settings_of_one_file_merge_by_field() -> Outcome {
    let sound = EntityUid::generate();
    let mut base = ProjectSnapshot::default();
    let old = file("wind.wav", Kind::Audio);
    base.edit(&[publish(sound, old.clone())])?;
    let with = |work: fn(&mut Resource)| {
        let mut value = old.clone();
        work(&mut value);
        ops(&base, &[publish(sound, value)])
    };
    let mut project = base.clone();
    accept(&mut project, &with(|r| r.gain_db = -6)?)?;
    accept(&mut project, &with(|r| r.looped = true)?)?;
    let now = project.resources().get(&sound).ok_or("no sound")?;
    assert_eq!((now.gain_db, now.looped), (-6, true));
    let want = conflict(Target::Resource(sound), fields(&["gain_db"]));
    refused(&project, &with(|r| r.gain_db = -20)?, vec![want]);
    Ok(())
}

#[test]
fn the_sun_merges_by_field_and_names_a_conflict() -> Outcome {
    let base = ProjectSnapshot::default();
    let sun = |work: fn(&mut Lighting)| {
        let mut lighting = base.lighting();
        work(&mut lighting);
        ops(&base, &[SceneOp::SetLighting { lighting }])
    };
    let mut project = base.clone();
    accept(&mut project, &sun(|l| l.azimuth_degrees = 10.)?)?;
    accept(&mut project, &sun(|l| l.color = RED)?)?;
    assert_eq!(project.lighting().azimuth_degrees, 10.);
    assert_eq!(project.lighting().color, RED);
    let want = conflict(Target::Light(MAIN.into()), fields(&["azimuth_degrees"]));
    let mine = sun(|l| {
        l.azimuth_degrees = 20.;
        l.illuminance_lux = 5.;
    })?;
    refused(&project, &mine, vec![want]);
    Ok(())
}

#[test]
fn scenes_and_the_start_scene_report_what_others_did() -> Outcome {
    let mut base = ProjectSnapshot::default();
    base.add_scene("Cave")?;
    base.add_scene("Forest")?;
    let start = |name: &str| ops(&base, &command(SceneCommand::Startup(name.into())));
    let add = |name: &str| {
        edited(&base, |p| {
            p.add_scene(name)?;
            Ok(())
        })
    };
    let remove = edited(&base, |p| {
        p.remove_scene("Cave")?;
        Ok(())
    })?;
    let cave = || Target::Scene("Cave".into());

    // Two people create a scene with one name.
    let mut project = base.clone();
    accept(&mut project, &add("Lake")?)?;
    let want = conflict(Target::Scene("Lake".into()), Clash::Exists);
    refused(&project, &add("Lake")?, vec![want]);

    // Someone else starts the game in the scene, or builds in it.
    let mut project = base.clone();
    accept(&mut project, &start("Cave")?)?;
    refused(&project, &remove, vec![conflict(cave(), Clash::InUse)]);
    let want = conflict(Target::Startup, fields(&["startup"]));
    refused(&project, &start("Forest")?, vec![want]);
    let mut project = base.clone();
    let id = EntityUid::generate();
    let build = edited(&base, |p| {
        p.edit_in("Cave", &[spawn(id, cube("Bat"))])?;
        Ok(())
    })?;
    accept(&mut project, &build)?;
    refused(&project, &remove, vec![conflict(cave(), Clash::InUse)]);

    // The scene is gone.
    let mut project = base.clone();
    accept(&mut project, &remove)?;
    assert_eq!(project.objects_in("Cave"), None);
    let want = conflict(Target::Startup, Clash::Gone);
    refused(&project, &start("Cave")?, vec![want]);
    let want = conflict(Target::Object("Cave".into(), id), Clash::Gone);
    refused(&project, &build, vec![want]);
    Ok(())
}

#[test]
fn an_edit_with_two_changes_of_one_item_is_invalid() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut twice = alter(&base, id, |d| d.color = RED)?;
    twice.extend(alter(&base, id, |d| d.name = "Red hut".into())?);
    let mut project = base.clone();
    assert_eq!(apply(&mut project, &twice), Err(Refusal::Invalid));
    assert_eq!(project, base);
    Ok(())
}

#[test]
fn each_policy_treats_the_work_of_others_differently() -> Outcome {
    let [hut, tree, rock] = std::array::from_fn(|_| EntityUid::generate());
    let base = project(vec![
        (hut, cube("Hut")),
        (tree, cube("Tree")),
        (rock, cube("Rock")),
    ])?;
    let mine = edited(&base, |p| {
        for id in [hut, tree, rock] {
            let mut data = p.entities().get(&id).ok_or("missing")?.clone();
            data.color = BLUE;
            data.transform.translation = [7.; 3];
            p.edit(&[SceneOp::Replace { entity: id, data }])?;
        }
        Ok(())
    })?;
    let mut room = base.clone();
    let paint = alter(&base, hut, |d| {
        d.color = RED;
        d.name = "Red hut".into();
    })?;
    accept(&mut room, &paint)?;
    accept(&mut room, &delete(&base, &[rock])?)?;
    let mut conflicts = vec![on(hut, fields(&["color"])), on(rock, Clash::Gone)];
    // Conflicts follow the order of the identities, like the edit itself.
    conflicts.sort_by(|a, b| a.target.cmp(&b.target));
    refused(&room, &mine, conflicts.clone());

    let mut project = room.clone();
    let kept = settle(&mut project, &mine, Policy::Yield)?;
    assert_eq!(kept, conflicts);
    assert_eq!(object(&project, hut)?.color, RED);
    assert_eq!(object(&project, hut)?.transform.translation, [7.; 3]);
    assert_eq!(object(&project, tree)?.color, BLUE);
    assert!(!has(&project, rock));

    let mut project = room.clone();
    let replaced = settle(&mut project, &mine, Policy::Force)?;
    assert_eq!(replaced, conflicts);
    assert_eq!(object(&project, hut)?.color, BLUE);
    assert_eq!(object(&project, hut)?.transform.translation, [7.; 3]);
    assert_eq!(object(&project, rock)?.color, BLUE);
    // Only the contested field is replaced, not everything else they did.
    assert_eq!(object(&project, hut)?.name, "Red hut");
    Ok(())
}

#[test]
fn even_force_respects_locks_and_the_children_of_others() -> Outcome {
    let [hut, table, cup] = std::array::from_fn(|_| EntityUid::generate());
    let base = project(vec![(hut, cube("Hut")), (table, cube("Table"))])?;
    let mut room = base.clone();
    accept(
        &mut room,
        &alter(&base, hut, |d| d.components.locked = true)?,
    )?;
    accept(&mut room, &ops(&base, &[spawn(cup, below("Cup", table))])?)?;
    let mut project = room.clone();
    let paint = alter(&base, hut, |d| d.color = RED)?;
    let left = settle(&mut project, &paint, Policy::Force)?;
    assert_eq!(left, vec![on(hut, Clash::Locked)]);
    let left = settle(&mut project, &delete(&base, &[table])?, Policy::Force)?;
    assert_eq!(left, vec![on(table, Clash::InUse)]);
    assert_eq!(digest(&project), digest(&room));
    Ok(())
}

/// A project that uses everything a document can contain, and a very different version.
fn versions() -> Attempt<(ProjectSnapshot, ProjectSnapshot)> {
    let [wood, wind, tree] = std::array::from_fn(|_| EntityUid::generate());
    let [hut, door, bell, bat, moss] = std::array::from_fn(|_| EntityUid::generate());
    let mut old = ProjectSnapshot::default();
    old.edit(&[
        publish(wood, file("wood.png", Kind::Texture)),
        publish(wind, file("wind.wav", Kind::Audio)),
        spawn(hut, textured("Hut", wood)),
        spawn(door, below("Door", hut)),
        spawn(bell, cube("Bell")),
    ])?;
    old.add_scene("Cave")?;
    old.add_scene("Attic")?;
    old.edit_in(
        "Cave",
        &[spawn(bat, cube("Bat")), spawn(moss, cube("Moss"))],
    )?;

    let mut new = old.clone();
    let mut data = cube("Main door");
    data.transform.translation = [0.1, -3.3, 1e-7];
    data.gameplay = Some(Gameplay::Collectible { points: Some(3) });
    let mut louder = file("storm.wav", Kind::Audio);
    louder.gain_db = -3;
    new.edit(&[
        publish(tree, file("tree.glb", Kind::Model)),
        publish(wind, louder),
        SceneOp::Replace { entity: door, data },
        SceneOp::DeleteEntity { entity: hut },
        SceneOp::Resource {
            id: wood,
            value: None,
        },
        SceneOp::SetLighting {
            lighting: Lighting {
                elevation_degrees: 12.3,
                ..Lighting::default()
            },
        },
    ])?;
    // The scene that nobody has open changes as well.
    let mut model = below("Tree", bat);
    model.shape = Shape::Mesh(tree);
    model.components.sound = Some(wind);
    new.edit_in(
        "Cave",
        &[
            spawn(EntityUid::generate(), model),
            SceneOp::SetMaterial {
                entity: bat,
                color: [0.1, 0.2, 0.3],
            },
            SceneOp::DeleteEntity { entity: moss },
            SceneOp::SetLighting {
                lighting: Lighting {
                    illuminance_lux: 3.,
                    ..Lighting::default()
                },
            },
        ],
    )?;
    new.remove_scene("Attic")?;
    // A copy repeats the identities of its objects.
    new.edit(&command(SceneCommand::Copy("Night".into())))?;
    new.edit(&[SceneOp::SetMaterial {
        entity: bell,
        color: BLUE,
    }])?;
    new.edit(&command(SceneCommand::Startup("Night".into())))?;
    new.edit(&command(SceneCommand::AlternateKeys(true)))?;
    new.edit(&command(SceneCommand::Open(MAIN.into())))?;
    Ok((old, new))
}

#[test]
fn the_difference_of_two_projects_turns_one_into_the_other_and_back() -> Outcome {
    let (old, new) = versions()?;
    let changes = diff(&old, &new);
    for wanted in [
        Target::Startup,
        Target::Keys,
        Target::Light(MAIN.into()),
        Target::Light("Cave".into()),
        Target::Scene("Night".into()),
        Target::Scene("Attic".into()),
    ] {
        assert!(changes.iter().any(|c| c.target() == wanted), "{wanted:?}");
    }
    let mut project = old.clone();
    accept(&mut project, &changes)?;
    assert!(project.same_content(&new));
    assert_eq!(digest(&project), digest(&new));
    assert_eq!(diff(&project, &new), vec![]);
    assert_ne!(digest(&old), digest(&new));

    let back: Vec<_> = changes.into_iter().map(Change::inverse).collect();
    accept(&mut project, &back)?;
    assert!(project.same_content(&old));
    assert_eq!(digest(&project), digest(&old));
    Ok(())
}

#[test]
fn an_edit_means_the_same_after_a_trip_over_the_network() -> Outcome {
    let (old, new) = versions()?;
    let edit = Edit::new(diff(&old, &new));
    let arrived: Edit = serde_json::from_slice(&serde_json::to_vec(&edit)?)?;
    assert_eq!(arrived, edit);
    let mut copy: ProjectSnapshot = serde_json::from_slice(&serde_json::to_vec(&old)?)?;
    assert_eq!(digest(&copy), digest(&old));
    accept(&mut copy, &arrived.changes)?;
    assert_eq!(digest(&copy), digest(&new));
    Ok(())
}

#[test]
fn an_inverse_swaps_both_sides_and_keeps_the_target() -> Outcome {
    let (old, new) = versions()?;
    let forth = diff(&old, &new);
    let back = diff(&new, &old);
    assert_eq!(forth.len(), back.len());
    for change in forth {
        let inverse = change.clone().inverse();
        assert_eq!(inverse.target(), change.target());
        assert!(back.contains(&inverse), "{inverse:?}");
        assert_eq!(inverse.inverse(), change);
    }
    Ok(())
}

#[test]
fn the_open_scene_is_a_private_matter() -> Outcome {
    let (_, project) = versions()?;
    let mut other = project.clone();
    other.edit(&command(SceneCommand::Open("Cave".into())))?;
    assert_ne!(other.active_scene(), project.active_scene());
    assert_eq!(diff(&project, &other), vec![]);
    assert_eq!(digest(&project), digest(&other));

    // One edit gives the same document for both, and nobody gets another scene to look at.
    let id = EntityUid::generate();
    let edit = edited(&project, |p| {
        p.edit(&[spawn(id, cube("Lamp"))])?;
        p.edit_in("Cave", &[spawn(id, cube("Torch"))])?;
        Ok(())
    })?;
    let mut project = project;
    accept(&mut project, &edit)?;
    accept(&mut other, &edit)?;
    assert_eq!(digest(&project), digest(&other));
    assert_eq!(project.active_scene(), MAIN);
    assert_eq!(other.active_scene(), "Cave");
    assert_eq!(object(&other, id)?.name, "Lamp");
    assert_eq!(other.entities().get(&id).ok_or("no torch")?.name, "Torch");
    Ok(())
}

#[test]
fn a_new_file_takes_over_a_name_even_when_two_scenes_use_it() -> Outcome {
    let [old_wood, new_wood] = std::array::from_fn(|_| EntityUid::generate());
    let [hut, cave_hut] = std::array::from_fn(|_| EntityUid::generate());
    let mut base = ProjectSnapshot::default();
    base.edit(&[
        publish(old_wood, file("wood.png", Kind::Texture)),
        spawn(hut, textured("Hut", old_wood)),
    ])?;
    base.add_scene("Cave")?;
    base.edit_in("Cave", &[spawn(cave_hut, textured("Hut", old_wood))])?;
    let mut free = base.clone();
    let bare = |entity| SceneOp::Replace {
        entity,
        data: cube("Hut"),
    };
    free.edit(&[bare(hut)])?;
    free.edit_in("Cave", &[bare(cave_hut)])?;
    free.edit(&[
        SceneOp::Resource {
            id: old_wood,
            value: None,
        },
        publish(new_wood, file("wood.png", Kind::Texture)),
    ])?;
    let new = |entity| SceneOp::Replace {
        entity,
        data: textured("Hut", new_wood),
    };
    free.edit(&[new(hut)])?;
    free.edit_in("Cave", &[new(cave_hut)])?;

    let mut project = base.clone();
    accept(&mut project, &diff(&base, &free))?;
    assert_eq!(digest(&project), digest(&free));
    Ok(())
}

#[test]
fn undo_takes_back_own_fields_and_names_what_it_kept() -> Outcome {
    let (mut project, id) = one("Hut")?;
    let mut past = Past::default();
    let mine = alter(&project, id, |d| {
        d.color = RED;
        d.transform.translation = [9.; 3];
    })?;
    act(&mut project, &mut past, mine)?;
    let theirs = alter(&project, id, |d| {
        d.color = GREEN;
        d.name = "Green hut".into();
    })?;
    accept(&mut project, &theirs)?;

    let before = project.clone();
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(undone.kept, vec![on(id, fields(&["color"]))]);
    let data = object(&project, id)?;
    assert_eq!(data.transform.translation, [1., 0.5, -2.]);
    assert_eq!((data.color, data.name.as_str()), (GREEN, "Green hut"));
    // The room gets exactly what the person sees.
    let edit = undone.edit.ok_or("nothing to send")?;
    let mut room = before;
    accept(&mut room, &edit.changes)?;
    assert_eq!(digest(&room), digest(&project));

    // Repeating it brings back the position, but not the replaced color.
    assert_eq!(past.available(), [false, true]);
    let redone = step(&mut past, &mut project, true)?;
    assert_eq!(redone.kept, vec![]);
    let data = object(&project, id)?;
    assert_eq!(data.transform.translation, [9.; 3]);
    assert_eq!((data.color, data.name.as_str()), (GREEN, "Green hut"));
    Ok(())
}

#[test]
fn undo_walks_back_step_by_step_and_a_new_edit_ends_redo() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    assert_eq!(past.available(), [false, false]);
    assert_eq!(past.step(&mut project, false), None);
    let mut states = vec![digest(&project)];
    for color in [RED, GREEN, BLUE] {
        let paint = alter(&project, id, |d| d.color = color)?;
        act(&mut project, &mut past, paint)?;
        states.push(digest(&project));
    }
    for want in states.iter().rev().skip(1) {
        step(&mut past, &mut project, false)?;
        assert_eq!(digest(&project), *want);
    }
    assert_eq!(past.available(), [false, true]);
    for want in &states[1..3] {
        step(&mut past, &mut project, true)?;
        assert_eq!(digest(&project), *want);
    }
    assert_eq!(past.available(), [true, true]);
    let rename = alter(&project, id, |d| d.name = "Green hut".into())?;
    act(&mut project, &mut past, rename)?;
    assert_eq!(past.available(), [true, false]);
    assert_eq!(past.step(&mut project, true), None);
    for want in [states[2], states[1], states[0]] {
        step(&mut past, &mut project, false)?;
        assert_eq!(digest(&project), want);
    }
    Ok(())
}

#[test]
fn undo_sends_nothing_when_others_replaced_everything() -> Outcome {
    let (mut project, id) = one("Hut")?;
    let mut past = Past::default();
    let mine = alter(&project, id, |d| d.color = RED)?;
    act(&mut project, &mut past, mine)?;
    let theirs = alter(&project, id, |d| d.color = GREEN)?;
    accept(&mut project, &theirs)?;
    let before = project.clone();
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(undone.edit, None);
    assert_eq!(undone.kept, vec![on(id, fields(&["color"]))]);
    assert_eq!(project, before);
    Ok(())
}

#[test]
fn undo_of_a_new_object_keeps_it_when_someone_works_with_it() -> Outcome {
    let mut project = ProjectSnapshot::default();
    let [table, lamp, cup] = std::array::from_fn(|_| EntityUid::generate());
    let mut past = Past::default();
    let add = ops(
        &project,
        &[spawn(table, cube("Table")), spawn(lamp, cube("Lamp"))],
    )?;
    act(&mut project, &mut past, add)?;
    let theirs = ops(&project, &[spawn(cup, below("Cup", table))])?;
    accept(&mut project, &theirs)?;
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(undone.kept, vec![on(table, Clash::InUse)]);
    assert!(has(&project, table) && has(&project, cup));
    assert!(!has(&project, lamp));
    Ok(())
}

#[test]
fn undo_of_a_deletion_brings_the_object_back_without_a_missing_parent() -> Outcome {
    let [table, cup] = std::array::from_fn(|_| EntityUid::generate());
    let mut project = project(vec![(table, cube("Table")), (cup, below("Cup", table))])?;
    let mut past = Past::default();
    let mine = delete(&project, &[cup])?;
    act(&mut project, &mut past, mine)?;
    let theirs = delete(&project, &[table])?;
    accept(&mut project, &theirs)?;
    let undone = step(&mut past, &mut project, false)?;
    assert!(undone.edit.is_some());
    assert_eq!(object(&project, cup)?.name, "Cup");
    assert_eq!(object(&project, cup)?.components.parent, None);
    Ok(())
}

#[test]
fn undo_of_a_deletion_brings_the_object_back_without_a_missing_texture() -> Outcome {
    let wood = EntityUid::generate();
    let [hut, rock] = std::array::from_fn(|_| EntityUid::generate());
    let mut project = ProjectSnapshot::default();
    project.edit(&[
        publish(wood, file("wood.png", Kind::Texture)),
        spawn(hut, textured("Hut", wood)),
        spawn(rock, cube("Rock")),
    ])?;
    let mut past = Past::default();
    let mine = delete(&project, &[hut, rock])?;
    act(&mut project, &mut past, mine)?;
    // Nothing uses the picture anymore, so someone else cleans up.
    let theirs = ops(
        &project,
        &[SceneOp::Resource {
            id: wood,
            value: None,
        }],
    )?;
    accept(&mut project, &theirs)?;
    let undone = step(&mut past, &mut project, false)?;
    assert!(has(&project, rock), "nothing came back: {undone:?}");
    assert_eq!(object(&project, hut)?.name, "Hut");
    assert_eq!(object(&project, hut)?.components.texture, None);
    Ok(())
}

#[test]
fn undo_that_would_close_a_loop_of_parents_still_takes_back_the_rest() -> Outcome {
    let [table, cup] = std::array::from_fn(|_| EntityUid::generate());
    let mut project = project(vec![(table, cube("Table")), (cup, below("Cup", table))])?;
    let mut past = Past::default();
    let mine = alter(&project, cup, |d| {
        d.components.parent = None;
        d.color = RED;
    })?;
    act(&mut project, &mut past, mine)?;
    let theirs = alter(&project, table, |d| d.components.parent = Some(cup))?;
    accept(&mut project, &theirs)?;
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(object(&project, table)?.components.parent, Some(cup));
    assert_eq!(object(&project, cup)?.components.parent, None);
    assert_eq!(object(&project, cup)?.color, [0.5; 3], "{undone:?}");
    Ok(())
}

#[test]
fn undo_of_a_new_scene_names_the_scene_when_someone_changed_its_sun() -> Outcome {
    let mut project = ProjectSnapshot::default();
    let mut past = Past::default();
    let mine = edited(&project, |p| {
        p.add_scene("Cave")?;
        Ok(())
    })?;
    act(&mut project, &mut past, mine)?;
    let theirs = edited(&project, |p| {
        let lighting = Lighting {
            illuminance_lux: 3.,
            ..Lighting::default()
        };
        p.edit_in("Cave", &[SceneOp::SetLighting { lighting }])?;
        Ok(())
    })?;
    accept(&mut project, &theirs)?;
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(undone.edit, None);
    let sun = project.lighting_in("Cave").ok_or("the scene is gone")?;
    assert_eq!(sun.illuminance_lux, 3.);
    let want = conflict(Target::Scene("Cave".into()), Clash::InUse);
    assert_eq!(undone.kept, vec![want]);
    Ok(())
}

#[test]
fn a_refused_step_returns_to_the_stack_it_came_from() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    let paint = alter(&project, id, |d| d.color = RED)?;
    act(&mut project, &mut past, paint)?;
    let painted = project.clone();

    // The room refuses the undo, so the paint is back and can be undone later.
    let undo = step(&mut past, &mut project, false)?;
    assert_eq!(past.available(), [false, true]);
    past.refused(undo.edit.ok_or("no undo")?.id);
    project = painted.clone();
    assert_eq!(past.available(), [true, false]);
    step(&mut past, &mut project, false)?;
    assert_eq!(digest(&project), digest(&base));

    // The same for a redo.
    let redo = step(&mut past, &mut project, true)?;
    assert_eq!(past.available(), [true, false]);
    past.refused(redo.edit.ok_or("no redo")?.id);
    project = base.clone();
    assert_eq!(past.available(), [false, true]);
    step(&mut past, &mut project, true)?;
    assert_eq!(digest(&project), digest(&painted));
    Ok(())
}

#[test]
fn a_refused_edit_leaves_the_history() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    let paint = alter(&project, id, |d| d.color = RED)?;
    act(&mut project, &mut past, paint)?;
    let painted = project.clone();
    let rename = alter(&project, id, |d| d.name = "Red hut".into())?;
    let rename = act(&mut project, &mut past, rename)?;
    past.refused(rename.id);
    project = painted;
    step(&mut past, &mut project, false)?;
    assert_eq!(digest(&project), digest(&base));
    assert_eq!(past.available(), [false, true]);
    Ok(())
}

#[test]
fn several_refused_steps_return_in_the_order_they_were_made() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    for color in [RED, GREEN] {
        let paint = alter(&project, id, |d| d.color = color)?;
        act(&mut project, &mut past, paint)?;
    }
    let green = project.clone();
    // Two quick undo steps, while someone else starts to drag the object. The room answers
    // them in the order they were sent.
    let first = step(&mut past, &mut project, false)?;
    let second = step(&mut past, &mut project, false)?;
    past.refused(first.edit.ok_or("no first step")?.id);
    past.refused(second.edit.ok_or("no second step")?.id);
    project = green;
    // After the drag the newest own edit is the first one to go again.
    let undone = step(&mut past, &mut project, false)?;
    assert_eq!(undone.kept, vec![]);
    assert_eq!(object(&project, id)?.color, RED);
    step(&mut past, &mut project, false)?;
    assert_eq!(digest(&project), digest(&base));
    Ok(())
}

#[test]
fn a_refused_undo_returns_even_when_newer_work_ended_redo() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    let paint = alter(&project, id, |d| d.color = RED)?;
    let paint = act(&mut project, &mut past, paint)?;
    past.accepted(paint.id);
    let undo = step(&mut past, &mut project, false)?;
    // The next edit ends redo, while the answer for the undo is still on its way.
    let rename = alter(&project, id, |d| d.name = "Red hut".into())?;
    let rename = act(&mut project, &mut past, rename)?;
    assert_eq!(past.available(), [true, false]);
    past.refused(undo.edit.ok_or("no undo")?.id);
    // So the room has both edits, and the newest one is the first to go.
    project = base.clone();
    accept(&mut project, &paint.changes)?;
    accept(&mut project, &rename.changes)?;
    step(&mut past, &mut project, false)?;
    let hut = object(&project, id)?;
    assert_eq!((hut.name.as_str(), hut.color), ("Hut", RED));
    step(&mut past, &mut project, false)?;
    assert_eq!(digest(&project), digest(&base));
    assert_eq!(past.available(), [false, true]);
    Ok(())
}

#[test]
fn an_accepted_undo_is_final() -> Outcome {
    let (mut project, id) = one("Hut")?;
    let mut past = Past::default();
    let wood = file("wood.png", Kind::Texture);
    let import = ops(&project, &[publish(EntityUid::generate(), wood.clone())])?;
    act(&mut project, &mut past, import)?;
    let undo = step(&mut past, &mut project, false)?;
    let undo = undo.edit.ok_or("no undo")?.id;
    let paint = alter(&project, id, |d| d.color = RED)?;
    act(&mut project, &mut past, paint)?;
    // The room can still refuse the undo, and then the file is needed again.
    assert!(past.references(wood.source));
    past.accepted(undo);
    assert!(!past.references(wood.source));
    past.refused(undo);
    assert_eq!(past.available(), [true, false]);
    Ok(())
}

#[test]
fn a_step_back_from_a_refused_edit_does_not_bring_it_back() -> Outcome {
    let (mut project, id) = one("Hut")?;
    let mut past = Past::default();
    let paint = alter(&project, id, |d| d.color = RED)?;
    let paint = act(&mut project, &mut past, paint)?;
    let undo = step(&mut past, &mut project, false)?;
    past.refused(paint.id);
    past.refused(undo.edit.ok_or("no undo")?.id);
    assert_eq!(past.available(), [false, false]);
    Ok(())
}

#[test]
fn an_undo_that_is_refused_twice_makes_way_for_older_work() -> Outcome {
    let (base, id) = one("Hut")?;
    let mut project = base.clone();
    let mut past = Past::default();
    let paint = alter(&project, id, |d| d.color = RED)?;
    act(&mut project, &mut past, paint)?;
    let rename = alter(&project, id, |d| d.name = "Red hut".into())?;
    act(&mut project, &mut past, rename)?;
    let all = project.clone();
    for _ in 0..2 {
        let undo = step(&mut past, &mut project, false)?;
        assert_eq!(object(&project, id)?.name, "Hut");
        past.refused(undo.edit.ok_or("no undo")?.id);
        project = all.clone();
    }
    step(&mut past, &mut project, false)?;
    let hut = object(&project, id)?;
    assert_eq!(
        (hut.name.as_str(), hut.color),
        ("Red hut", object(&base, id)?.color)
    );
    assert_eq!(past.available(), [false, true]);
    Ok(())
}

#[test]
fn history_knows_which_files_a_step_could_need_again() -> Outcome {
    let [tree, id, key] = std::array::from_fn(|_| EntityUid::generate());
    let mut project = ProjectSnapshot::default();
    let mut past = Past::default();
    let mut data = cube("Tree");
    data.shape = Shape::Mesh(tree);
    let add = ops(&project, &[spawn(id, data)])?;
    act(&mut project, &mut past, add)?;
    let picture = file("wood.png", Kind::Texture);
    let import = ops(&project, &[publish(key, picture.clone())])?;
    act(&mut project, &mut past, import)?;
    assert!(past.references(tree) && past.references(picture.source));
    assert!(!past.references(EntityUid::generate()));
    // Undone work can come back, so it still counts.
    step(&mut past, &mut project, false)?;
    step(&mut past, &mut project, false)?;
    assert!(!has(&project, id));
    assert!(past.references(tree) && past.references(picture.source));
    past.clear();
    assert!(!past.references(tree) && !past.references(picture.source));
    assert_eq!(past.available(), [false, false]);
    Ok(())
}

#[test]
fn the_documented_picture_of_a_person_is_valid_and_complete() -> Outcome {
    let text = include_str!("../../../docs/examples/presence.json");
    let presence: Presence = serde_json::from_str(text)?;
    assert!(presence.valid());
    assert_eq!(presence.scene, MAIN);
    assert_eq!(presence.selection.len(), 1);
    assert_eq!(presence.subject.as_deref(), Some("Kulübe"));

    let mut value: serde_json::Value = serde_json::from_str(text)?;
    let map = value.as_object_mut().ok_or("not an object")?;
    for extra in ["role", "prompt", "account", "path"] {
        let mut with = map.clone();
        with.insert(extra.into(), "x".into());
        assert!(serde_json::from_value::<Presence>(with.into()).is_err());
    }
    Ok(())
}

#[test]
fn a_picture_with_impossible_contents_is_not_valid() -> Outcome {
    let text = include_str!("../../../docs/examples/presence.json");
    let good: Presence = serde_json::from_str(text)?;
    let bad = |work: fn(&mut Presence)| {
        let mut presence = good.clone();
        work(&mut presence);
        !presence.valid()
    };
    assert!(bad(|p| p.eye[0] = f32::NAN));
    assert!(bad(|p| p.target[1] = f32::INFINITY));
    assert!(bad(|p| p.cursor = Some([0., 1e9, 0.])));
    assert!(bad(|p| p.scene = "x".repeat(49)));
    assert!(bad(|p| p.selection = vec![EntityUid::generate(); 33]));
    assert!(bad(|p| p.subject = Some("Hut\u{202e}".into())));
    assert!(bad(|p| {
        let mut pose = cube("Hut").transform;
        pose.scale = [0.; 3];
        p.moving = vec![(EntityUid::generate(), pose)];
    }));
    Ok(())
}

#[test]
fn a_huge_edit_does_not_make_the_room_wait() -> Outcome {
    // One message can publish this many files, and ask for another one with every object.
    const MANY: usize = 45_000;
    let mut stone = textured("Taş", EntityUid::generate());
    stone.components.sound = Some(EntityUid::generate());
    let mut changes = vec![];
    for _ in 0..MANY {
        changes.push(Change::Resource {
            id: EntityUid::generate(),
            before: None,
            after: Some(file("Taş", Kind::Model)),
        });
        changes.push(Change::Object {
            scene: MAIN.into(),
            id: EntityUid::generate(),
            before: None,
            after: Some(Box::new(stone.clone())),
        });
    }
    let (tell, done) = mpsc::channel();
    thread::spawn(move || {
        let _ = tell.send(resolve(
            &ProjectSnapshot::default(),
            &changes,
            Policy::Strict,
        ));
    });
    // The room answers nobody else in the meantime.
    let late = |_| "the comparison takes too long";
    let _ = done.recv_timeout(Duration::from_secs(12)).map_err(late)?;
    Ok(())
}

#[test]
fn a_copy_is_never_larger_than_a_room_can_be() -> Outcome {
    let stones = |count: usize| {
        let stone = || (EntityUid::generate(), cube("Taş"));
        project((0..count).map(|_| stone()).collect())
    };
    let whole = |project| Event::Snapshot {
        seq: 1,
        project: Box::new(project),
        settled: vec![],
    };
    let mut copy = Replica::empty();
    assert_eq!(copy.take(&whole(stones(MAX_OBJECTS)?)), Step::Rebuilt);
    let one = Change::Object {
        scene: MAIN.into(),
        id: EntityUid::generate(),
        before: None,
        after: Some(Box::new(cube("Taş"))),
    };
    let commit = Event::Commit(Commit {
        seq: 2,
        author: uuid::Uuid::from_u128(9),
        edit: Edit::new(vec![one]),
    });
    assert_eq!(copy.take(&commit), Step::Broken);
    let large = whole(stones(MAX_OBJECTS + 1)?);
    assert_eq!(Replica::empty().take(&large), Step::Broken);
    Ok(())
}

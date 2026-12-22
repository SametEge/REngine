use super::*;

fn selected(session: &EditorSession) -> Result<EntityUid, SceneError> {
    session.selected.ok_or(SceneError::MissingEntity)
}

fn pose(session: &EditorSession, id: EntityUid) -> Result<Transform, SceneError> {
    let mut objects = Vec::new();
    session.extract(None, &mut objects);
    let index = session
        .project
        .entities()
        .keys()
        .position(|key| *key == id)
        .ok_or(SceneError::MissingEntity)?;
    objects
        .get(index)
        .map(|o| o.transform)
        .ok_or(SceneError::MissingEntity)
}

#[test]
fn play_is_isolated_and_restores_the_edit_camera() -> Result<(), EditorError> {
    let mut session = EditorSession::starter()?;
    let id = selected(&session)?;
    let original = session.project.clone();
    let camera = session.camera.view_projection(1.5);
    let authored = pose(&session, id)?;
    session.action(Action::TogglePlay)?;
    session.action(Action::Delete(id))?;
    session.action(Action::Spawn(Shape::Cylinder))?;
    session.action(Action::Color(id, [1., 0., 0.]))?;
    session.action(Action::Focus(id))?;
    session.advance(Duration::from_millis(250), Vec3::X)?;
    let moved = pose(&session, id)?;
    assert!((moved.translation[0] - authored.translation[0] - 0.6).abs() < 0.0001);
    assert_ne!(session.camera.view_projection(1.5), camera);
    assert_eq!(session.project, original);
    session.action(Action::TogglePlay)?;
    assert_eq!(session.camera.view_projection(1.5), camera);
    assert_eq!(pose(&session, id)?, authored);
    assert_eq!(selected(&session)?, id);
    Ok(())
}

#[test]
fn a_short_tap_survives_frames_without_a_simulation_tick() -> Result<(), EditorError> {
    let mut session = EditorSession::starter()?;
    let id = selected(&session)?;
    let start = pose(&session, id)?;
    session.action(Action::TogglePlay)?;
    session.advance(Duration::from_millis(1), Vec3::X)?;
    assert_eq!(pose(&session, id)?, start);
    session.advance(Duration::from_millis(16), Vec3::ZERO)?;
    let moved = pose(&session, id)?;
    assert!(moved.translation[0] > start.translation[0]);
    session.advance(Duration::from_millis(100), Vec3::ZERO)?;
    assert_eq!(pose(&session, id)?, moved);
    Ok(())
}

#[test]
fn simulation_at_scene_limits_keeps_renderable_transforms() -> Result<(), EditorError> {
    let mut session = EditorSession::starter()?;
    let id = selected(&session)?;
    let mut t = pose(&session, id)?;
    t.translation = [100_000.; 3];
    session.action(Action::Transform(id, t))?;
    for (index, flame) in session.flames.clone().into_iter().enumerate() {
        t.scale[1] = if index == 0 { 0.001 } else { 1000. };
        session.action(Action::Transform(flame, t))?;
    }
    session.action(Action::TogglePlay)?;
    let mut objects = Vec::new();
    for _ in 0..60 {
        session.advance(Duration::from_millis(17), Vec3::X)?;
        session.extract(None, &mut objects);
        for draw in &objects {
            draw.transform.validate()?;
        }
    }
    Ok(())
}

#[test]
fn adding_recoloring_and_deleting_a_primitive_uses_the_project_reducer() -> Result<(), EditorError>
{
    let mut session = EditorSession::starter()?;
    let before = session.project.clone();
    session.action(Action::Spawn(Shape::Cone))?;
    let id = selected(&session)?;
    let color = [0.12, 0.76, 0.5];
    session.action(Action::Color(id, color))?;
    let item = session
        .project
        .entities()
        .get(&id)
        .ok_or(SceneError::MissingEntity)?;
    assert_eq!(item.color, color);
    assert_eq!(item.shape, Shape::Cone);
    assert!(session.action(Action::Color(id, [f32::NAN; 3])).is_err());
    assert_eq!(session.project.revision(), before.revision() + 2);
    session.action(Action::Delete(id))?;
    assert_eq!(session.selected, None);
    assert_eq!(session.project.entities(), before.entities());
    Ok(())
}

#[test]
fn collider_stops_movement_and_undo_restores_passage() -> Result<(), EditorError> {
    let mut e = EditorSession::starter()?;
    e.project = ProjectSnapshot::default();
    e.selected = None;
    e.action(Action::Spawn(Shape::Cube))?;
    let pawn = selected(&e)?;
    let start = pose(&e, pawn)?.translation[0];
    e.action(Action::Duplicate(pawn))?;
    let wall = selected(&e)?;
    let mut data = e.project.entities()[&wall].clone();
    data.transform.translation[0] = start + 1.5;
    e.action(Action::Edit(wall, data.clone()))?;
    data.components.collider = true;
    e.action(Action::Edit(wall, data))?;
    for solid in [true, false] {
        e.action(Action::Select(Some(pawn)))?;
        e.action(Action::TogglePlay)?;
        for _ in 0..8 {
            e.advance(Duration::from_millis(150), Vec3::X)?;
        }
        let distance = pose(&e, pawn)?.translation[0] - start;
        if solid {
            assert!((0.65..=0.701).contains(&distance), "{distance}");
        } else {
            assert!(distance > 2.5);
        }
        e.action(Action::TogglePlay)?;
        assert_eq!(pose(&e, pawn)?.translation[0], start);
        if solid {
            e.action(Action::Undo)?;
        }
    }
    Ok(())
}

#[test]
fn course_player_respects_solid_wall_and_disabled_collider() -> Result<(), EditorError> {
    let mut e = EditorSession::starter()?;
    e.project = crate::game::build(2, false)?;
    e.selected = None;
    e.action(Action::Spawn(Shape::Cube))?;
    let wall = selected(&e)?;
    let mut data = e.project.entities()[&wall].clone();
    data.transform.translation = [0., 0.5, 2.7];
    data.transform.scale = [4., 1., 0.2];
    for solid in [true, false] {
        data.components.collider = solid;
        e.action(Action::Edit(wall, data.clone()))?;
        e.action(Action::TogglePlay)?;
        for _ in 0..5 {
            e.advance(Duration::from_millis(150), Vec3::NEG_Z)?;
        }
        let z = e.round().ok_or(SceneError::MissingEntity)?.position.z;
        if solid {
            assert!((3.29..3.37).contains(&z), "{z}");
        } else {
            assert!(z < 2.);
        }
        e.action(Action::TogglePlay)?;
    }
    Ok(())
}
#[test]
fn subtree_copy_reparents_and_multi_edit_is_atomic() -> Result<(), EditorError> {
    let mut e = EditorSession::starter()?;
    let parent = selected(&e)?;
    e.action(Action::Create(Host::Empty))?;
    let child = selected(&e)?;
    let mut data = e.project.entities()[&child].clone();
    data.components.parent = Some(parent);
    e.action(Action::Edit(child, data))?;
    e.action(Action::Select(Some(parent)))?;
    e.action(Action::Duplicate(parent))?;
    let copy = selected(&e)?;
    let copied_child = e
        .project
        .entities()
        .iter()
        .find(|(_, d)| d.components.parent == Some(copy))
        .map(|(&id, _)| id)
        .ok_or(SceneError::MissingEntity)?;
    assert_ne!(copied_child, child);
    e.action(Action::Extend(parent))?;
    let snapshot = e.project.clone();
    let mut t = snapshot.entities()[&parent].transform;
    t.translation[1] += 2.;
    e.action(Action::Transform(parent, t))?;
    for id in [parent, copy, child, copied_child] {
        assert!(
            (e.project.entities()[&id].transform.translation[1]
                - snapshot.entities()[&id].transform.translation[1]
                - 2.)
                .abs()
                < 0.001
        );
    }
    e.action(Action::Undo)?;
    assert_eq!(snapshot.entities(), e.project.entities());
    Ok(())
}

fn names(e: &EditorSession) -> Vec<&str> {
    let mut names: Vec<_> = e
        .project
        .entities()
        .values()
        .map(|d| d.name.as_str())
        .collect();
    names.sort_unstable();
    names
}

fn empty() -> Result<EditorSession, SceneError> {
    let mut e = EditorSession::starter()?;
    e.project = ProjectSnapshot::default();
    e.selected = None;
    Ok(e)
}

#[test]
fn new_objects_get_free_names_and_free_places() -> Result<(), EditorError> {
    let mut e = empty()?;
    for _ in 0..12 {
        e.action(Action::Spawn(Shape::Cube))?;
    }
    assert_eq!(names(&e)[0], "Objects / Cube 01");
    assert_eq!(names(&e)[11], "Objects / Cube 12");
    let places: Vec<Vec3> = e
        .project
        .entities()
        .values()
        .map(|d| d.transform.translation.into())
        .collect();
    for (i, a) in places.iter().enumerate() {
        assert!(places.iter().skip(i + 1).all(|b| a.distance(*b) >= 0.85));
    }
    // A reopened project starts with the next free number instead of a second "Cube 01".
    let cube = selected(&e)?;
    e.action(Action::Delete(cube))?;
    let deleted = Notice::info("Deleted Cube 12. Undo brings it back.");
    assert_eq!(e.message, Some(deleted));
    e.action(Action::Spawn(Shape::Cube))?;
    assert_eq!(e.project.entities()[&selected(&e)?].name.len(), 17);
    assert_eq!(e.project.entities().len(), 12);
    e.studio.view.settings.user.turkish = true;
    e.action(Action::Spawn(Shape::Sphere))?;
    e.action(Action::Create(Host::Light))?;
    e.action(Action::Create(Host::Light))?;
    let light = &e.project.entities()[&selected(&e)?];
    assert_eq!(light.name, "Işık 2");
    assert!(names(&e).contains(&"Nesneler / Küre 01"));
    let taken = |name: &str| name.starts_with('a') && name.len() < 64;
    let long = "a".repeat(80);
    assert_eq!(next_name(&long, taken).chars().count(), 64);
    assert_eq!(next_name("Kapı 09", |n| n != "Kapı 11"), "Kapı 11");
    assert_eq!(next_name("Kapı", |n| n == "Kapı"), "Kapı 2");
    assert_eq!(next_name("7", |n| n == "7"), "7 2");
    Ok(())
}

#[test]
fn viewport_menu_puts_the_object_on_the_clicked_surface() -> Result<(), EditorError> {
    let mut e = empty()?;
    let point = Vec3::new(3., 1.25, -2.);
    e.menu_point = Some(point);
    e.action(Action::Spawn(Shape::Cylinder))?;
    let place = Vec3::from(pose(&e, selected(&e)?)?.translation);
    assert!((place - point - Vec3::Y * 0.4).length() < 1e-5);
    assert!(e.menu_point.is_none(), "used once");
    e.menu_point = Some(point);
    e.action(Action::Create(Host::Player))?;
    let place = Vec3::from(pose(&e, selected(&e)?)?.translation);
    assert!((place - point - Vec3::Y * 0.5).length() < 1e-5);
    // Pasted objects stand on the clicked point as well.
    let player = selected(&e)?;
    e.action(Action::Copy(player))?;
    e.menu_point = Some(Vec3::X * 8.);
    e.action(Action::Paste)?;
    assert_eq!(pose(&e, selected(&e)?)?.translation, [8., 0.5, 0.]);
    Ok(())
}

#[test]
fn group_unparent_and_locked_selection_are_single_undoable_edits() -> Result<(), EditorError> {
    let mut e = empty()?;
    let mut ids = vec![];
    for _ in 0..3 {
        e.action(Action::Spawn(Shape::Cube))?;
        ids.push(selected(&e)?);
    }
    e.action(Action::Select(Some(ids[0])))?;
    e.action(Action::Toggle(ids[1]))?;
    e.action(Action::Toggle(ids[2]))?;
    e.action(Action::Toggle(ids[2]))?;
    assert!(e.selected.is_some_and(|id| ids[..2].contains(&id)));
    e.action(Action::Extend(ids[1]))?;
    assert_eq!(e.files.view.extra.iter().collect::<Vec<_>>(), [&ids[0]]);
    let before = e.project.clone();
    e.action(Action::Group(ids[1]))?;
    let group = selected(&e)?;
    let data = e.project.entities()[&group].clone();
    assert!(data.components.empty && data.name == "Group");
    let middle = |i: usize, j: usize| {
        let place = |i: usize| before.entities()[&ids[i]].transform.translation;
        (Vec3::from(place(i)) + Vec3::from(place(j))) * 0.5
    };
    assert!((Vec3::from(data.transform.translation) - middle(0, 1)).length() < 1e-5);
    let parent = |e: &EditorSession, i: usize| e.project.entities()[&ids[i]].components.parent;
    assert_eq!(
        [0, 1, 2].map(|i| parent(&e, i)),
        [Some(group), Some(group), None]
    );
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities(), before.entities());
    assert_eq!(e.message, Some(Notice::info("Edit undone.")));
    e.action(Action::Redo)?;
    // Moving the group moves both children, and the preview shows the same poses.
    let mut t = e.project.entities()[&group].transform;
    t.translation[2] += 3.;
    let mut shown = vec![];
    e.extract(Some((group, t)), &mut shown);
    e.action(Action::Transform(group, t))?;
    let mut applied = vec![];
    e.extract(None, &mut applied);
    let poses = |draws: &[Instance]| draws.iter().map(|d| d.transform).collect::<Vec<_>>();
    assert_eq!(poses(&shown), poses(&applied));
    let moved = e.project.entities()[&ids[0]].transform.translation[2];
    assert!((moved - before.entities()[&ids[0]].transform.translation[2] - 3.).abs() < 1e-5);
    // Both children leave the group in one step.
    e.action(Action::Select(Some(ids[0])))?;
    e.action(Action::Extend(ids[1]))?;
    let grouped = e.project.clone();
    e.action(Action::Parent(ids[1], None))?;
    assert_eq!([0, 1].map(|i| parent(&e, i)), [None, None]);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities(), grouped.entities());
    e.action(Action::Select(Some(group)))?;
    let looped = e.action(Action::Parent(group, Some(ids[0])));
    assert!(matches!(
        looped,
        Err(EditorError::Scene(SceneError::InvalidParent))
    ));
    // One locked object refuses the whole edit with a reason the user can act on.
    let mut data = e.project.entities()[&ids[0]].clone();
    data.components.locked = true;
    e.action(Action::Edit(ids[0], data))?;
    let locked = e.project.clone();
    for action in [Action::Delete(group), Action::Transform(group, t)] {
        let refused = e.action(action);
        assert!(matches!(
            refused,
            Err(EditorError::Scene(SceneError::Locked))
        ));
        assert_eq!(e.project, locked);
    }
    e.action(Action::Lock(ids[0], false))?;
    let before = e.project.entities().len();
    e.action(Action::Delete(group))?;
    let gone = before - e.project.entities().len();
    let text = format!("Deleted {gone} objects. Undo brings them back.");
    assert_eq!(e.message, Some(Notice::info(text)));
    Ok(())
}

#[test]
fn a_group_hides_locks_and_dissolves_like_one_object() -> Result<(), EditorError> {
    let mut e = empty()?;
    let mut ids = vec![];
    for _ in 0..3 {
        e.action(Action::Spawn(Shape::Cube))?;
        ids.push(selected(&e)?);
    }
    e.action(Action::Select(Some(ids[0])))?;
    e.action(Action::Extend(ids[1]))?;
    e.action(Action::Group(ids[1]))?;
    let inner = selected(&e)?;
    e.action(Action::Extend(ids[2]))?;
    e.action(Action::Group(ids[2]))?;
    let outer = selected(&e)?;
    let drawn = |e: &EditorSession| {
        let mut out = vec![];
        e.extract(None, &mut out);
        out
    };
    let visible = drawn(&e);
    assert_eq!(visible.len(), 3);
    e.action(Action::Hide(outer, true))?;
    assert!(drawn(&e).is_empty());
    e.action(Action::Undo)?;
    assert_eq!(drawn(&e).len(), 3);

    let locked = |e: &EditorSession| {
        let all = e.project.entities().values();
        all.filter(|d| d.components.locked).count()
    };
    e.action(Action::Lock(outer, true))?;
    assert_eq!(locked(&e), 5);
    let pose = e.project.entities()[&ids[0]].transform;
    let refused = e.action(Action::Transform(ids[0], pose));
    assert!(matches!(
        refused,
        Err(EditorError::Scene(SceneError::Locked))
    ));
    e.action(Action::Lock(outer, false))?;
    assert_eq!(locked(&e), 0);

    // A color applies to everything that is selected, in one step.
    let plain = e.project.clone();
    e.action(Action::Select(Some(ids[0])))?;
    e.action(Action::Extend(ids[1]))?;
    e.action(Action::Color(ids[1], [1., 0., 0.]))?;
    let red = |i: usize| e.project.entities()[&ids[i]].color == [1., 0., 0.];
    assert_eq!([0, 1, 2].map(red), [true, true, false]);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities(), plain.entities());

    e.action(Action::Select(Some(inner)))?;
    e.action(Action::Ungroup(inner))?;
    assert!(!e.project.entities().contains_key(&inner));
    let parent = |i: usize| e.project.entities()[&ids[i]].components.parent;
    assert_eq!([0, 1, 2].map(parent), [Some(outer); 3]);
    let places = |draws: &[Instance]| draws.iter().map(|d| d.transform).collect::<Vec<_>>();
    assert_eq!(places(&drawn(&e)), places(&visible));
    let chosen: BTreeSet<_> = e
        .selected
        .into_iter()
        .chain(e.files.view.extra.clone())
        .collect();
    assert_eq!(chosen, BTreeSet::from([ids[0], ids[1]]));
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities(), plain.entities());
    // An object that is not a group stays as it is.
    let revision = e.project.revision();
    e.action(Action::Ungroup(ids[0]))?;
    assert_eq!(e.project.revision(), revision);
    Ok(())
}

#[test]
fn duplicating_a_selection_selects_the_copies_with_their_children() -> Result<(), EditorError> {
    let mut e = empty()?;
    e.action(Action::Spawn(Shape::Cube))?;
    let first = selected(&e)?;
    e.action(Action::Create(Host::Empty))?;
    let parent = selected(&e)?;
    e.action(Action::Spawn(Shape::Cone))?;
    let child = selected(&e)?;
    e.action(Action::Parent(child, Some(parent)))?;
    e.action(Action::Select(Some(parent)))?;
    e.action(Action::Toggle(first))?;
    e.action(Action::Duplicate(first))?;
    assert_eq!(e.project.entities().len(), 6);
    let mut copies = vec![selected(&e)?];
    copies.extend(&e.files.view.extra);
    assert_eq!(copies.len(), 2, "the copied child follows its parent");
    assert!(copies.iter().all(|id| ![first, parent, child].contains(id)));
    let all = names(&e);
    let mut unique = all.clone();
    unique.dedup();
    assert_eq!(all, unique);
    assert!(all.contains(&"Objects / Cube 02") && all.contains(&"Empty object 2"));
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities().len(), 3);
    Ok(())
}

#[test]
fn large_selections_move_duplicate_and_delete_in_one_step() -> Result<(), EditorError> {
    let mut e = EditorSession::starter()?;
    let before = e.project.clone();
    let total = before.entities().len();
    assert!(total > 64);
    e.action(Action::Select(None))?;
    for id in before.entities().keys() {
        e.action(Action::Extend(*id))?;
    }
    let main = selected(&e)?;
    let mut t = before.entities()[&main].transform;
    t.translation[0] += 5.;
    e.action(Action::Transform(main, t))?;
    let shift = |id| e.project.entities()[id].transform.translation[0];
    for (id, d) in before.entities() {
        assert!((shift(id) - d.transform.translation[0] - 5.).abs() < 0.001);
    }
    e.action(Action::Undo)?;
    e.action(Action::Select(None))?;
    for id in before.entities().keys() {
        e.action(Action::Extend(*id))?;
    }
    e.action(Action::Duplicate(main))?;
    assert_eq!(e.project.entities().len(), total * 2);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities(), before.entities());
    Ok(())
}

#[test]
fn camera_reset_keeps_the_chosen_tool() -> Result<(), EditorError> {
    let mut e = EditorSession::starter()?;
    let view = e.camera.view_projection(1.5);
    e.action(Action::Tool(2, true, true))?;
    e.action(Action::Focus(selected(&e)?))?;
    assert_ne!(e.camera.view_projection(1.5), view);
    e.action(Action::ResetCamera)?;
    assert_eq!(e.camera.view_projection(1.5), view);
    assert_eq!(
        (e.camera.tool, e.camera.local, e.camera.snap),
        (2, true, true)
    );
    Ok(())
}

#[test]
fn a_character_finds_open_ground_stops_at_the_crate_and_lands_on_it() -> Result<(), SceneError> {
    use rengine_assets::Motion;
    let scene = starter::build()?.project;
    let mut t = Transform {
        translation: [2.04, starter::GROUND + 0.875, 0.87],
        rotation: [0., 0., 0., 1.],
        scale: [0.6, 1.75, 0.4],
    };
    let (id, mesh) = (EntityUid::generate(), EntityUid::generate());
    // The first place is inside the crate, so the character starts next to it.
    let blocked = Player::bind(&scene, id, mesh, t);
    let spot = blocked.spawn().ok_or(SceneError::MissingEntity)?;
    assert_ne!(spot, blocked.position);
    let free = Transform {
        translation: spot.to_array(),
        ..t
    };
    assert_eq!(Player::bind(&scene, id, mesh, free).spawn(), Some(spot));
    t.translation[2] = 2.4;
    let mut player = Player::bind(&scene, id, mesh, t);
    for _ in 0..120 {
        player.step(1. / 60., Vec3::NEG_Z, true, false, &mut t);
    }
    assert!(t.translation[2] > 1.5 && t.translation[2] < 1.8);
    assert_eq!(player.animation.motion(), Motion::Idle);
    for i in 0..90 {
        player.step(
            1. / 60.,
            if i < 33 { Vec3::NEG_Z } else { Vec3::ZERO },
            false,
            i == 0,
            &mut t,
        );
    }
    // Standing on the crate: at rest above its lid, not falling.
    assert!((player.position.y - starter::GROUND - 0.875 - 0.74).abs() < 0.001);
    assert_eq!(player.animation.motion(), Motion::Idle);
    Ok(())
}

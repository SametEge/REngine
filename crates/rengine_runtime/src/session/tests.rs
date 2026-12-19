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

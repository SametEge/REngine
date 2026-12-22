use super::*;
use glam::Vec3;
use rengine_assets::Motion;
use rengine_ui::Action;

type Test = std::result::Result<(), Box<dyn std::error::Error>>;
const BOT: &[u8] = include_bytes!("../../../../rengine_assets/tests/fixtures/trail-bot.glb");

fn player_transform(editor: &EditorSession, mesh: EntityUid) -> Result<Transform> {
    let mut instances = Vec::new();
    editor.extract(None, &mut instances);
    instances
        .iter()
        .find(|i| i.shape == Shape::Mesh(mesh))
        .map(|i| i.transform)
        .ok_or(Failure::Missing)
}

#[test]
fn playable_request_resumes_each_review_and_keeps_ids_private() -> Test {
    let dir = tempfile::tempdir()?;
    let mut editor = EditorSession::starter()?;
    editor.studio.character_dir = Some(dir.path().into());
    editor.studio.view.meshy = Some("local fixture".into());
    let base = editor.project.revision();
    let proposal = Proposal::Character {
        prompt: "trail robot".into(),
    };
    editor.receive(Reply::Proposed(base, None, proposal))?;
    let Some(Pending::Character(mut job)) = editor.studio.pending.take() else {
        return Err(Failure::Missing.into());
    };
    assert!(!dir.path().join(format!("{}.json", job.id)).exists());
    assert_eq!(job.step, Step::Geometry);
    for (name, step) in [
        ("private-geometry", Step::Texture),
        ("private-texture", Step::Rig),
        ("private-rig", Step::Download),
    ] {
        let request = job.request;
        job.store(dir.path())?;
        assert_eq!(Build::load(dir.path(), job.id)?.request, request);
        job.tracking = Some(name.into());
        job.store(dir.path())?;
        assert_eq!(
            Build::load(dir.path(), job.id)?.tracking.as_deref(),
            Some(name)
        );
        let Reply::Character(next) = job.progress(dir.path(), Task::Ready)? else {
            return Err(Failure::Missing.into());
        };
        job = next;
        assert_ne!(job.request, request);
        job.store(dir.path())?;
        editor.studio.remember(&job);
        editor.dispatch(Request::Character(0, false))?;
        let review = editor.studio.view.review.as_ref().ok_or(Failure::Missing)?;
        assert!(!review.detail.contains("private-"));
        assert!(editor.studio.job.is_none());
        let Some(Pending::Character(next)) = editor.studio.pending.take() else {
            return Err(Failure::Missing.into());
        };
        assert_eq!(next.step, step);
        assert_eq!(next.input()?, name);
        job = next;
    }
    editor.dispatch(Request::Character(0, true))?;
    let Some(Pending::Character(local)) = &editor.studio.pending else {
        return Err(Failure::Missing.into());
    };
    assert_eq!(local.input()?, "private-texture");
    editor.dispatch(Request::Cancel)?;
    assert_eq!(Build::load(dir.path(), job.id)?.input()?, "private-rig");
    assert_eq!(base, editor.project.revision());
    Ok(())
}

#[test]
fn failed_rig_preserves_completed_geometry_and_texture_and_never_reuses_a_failed_request() -> Test {
    let dir = tempfile::tempdir()?;
    let mut job = Box::new(Build::new("robot".into())?);
    job.complete("original-shape".into())?;
    job.complete("original-texture".into())?;
    let request = job.request;
    job.tracking = Some("accepted-rig".into());
    job.store(dir.path())?;
    let Reply::Character(tracked) = job.progress(dir.path(), Task::Running("Queued".into()))?
    else {
        return Err(Failure::Missing.into());
    };
    assert_eq!(
        Build::load(dir.path(), tracked.id)?.tracking.as_deref(),
        Some("accepted-rig")
    );
    let Reply::CharacterFailed(stopped) = tracked.progress(dir.path(), Task::Failed)? else {
        return Err(Failure::Missing.into());
    };
    let retry = Build::load(dir.path(), stopped.id)?;
    assert!(retry.can_fallback());
    assert_eq!(retry.step, Step::Rig);
    assert_eq!(retry.geometry.as_deref(), Some("original-shape"));
    assert_eq!(retry.input()?, "original-texture");
    assert_ne!(retry.request, request);
    assert!(retry.tracking.is_none());
    Ok(())
}

#[test]
fn saved_textured_player_previews_undoes_and_animates_in_play_mode() -> Test {
    let dir = tempfile::tempdir()?;
    let mut job = Build::new("trail robot".into())?;
    for task in ["geometry", "texture", "rig"] {
        job.complete(task.into())?;
    }
    // Interrupt after the GLB was saved but before binding was checkpointed.
    save(dir.path(), job.file(), BOT)?;
    job.store(dir.path())?;
    let mut editor = EditorSession::starter()?;
    let original = editor.project.clone();
    editor.studio.character_dir = Some(dir.path().into());
    editor.studio.start()?;
    assert_eq!(editor.studio.jobs, [job.id]);
    editor.dispatch(Request::Character(0, false))?;
    assert!(editor.studio.view.review.is_none());
    let start = std::time::Instant::now();
    while editor.studio.view.busy && start.elapsed() < Duration::from_secs(5) {
        editor.poll_studio();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!editor.studio.view.error, "{}", editor.studio.view.message);
    let mesh = job.asset;
    assert_eq!(editor.project, original);
    assert_eq!(editor.visible_selection(), Some(job.entity));
    assert_eq!(Build::load(dir.path(), job.id)?.step, Step::Preview);
    let model = Arc::clone(editor.studio.models.get(&mesh).ok_or(Failure::Missing)?);
    assert_eq!(model.textures().len(), 1);
    assert!((model.size()[1] - 1.75).abs() < 0.0001);
    editor.dispatch(Request::Accept)?;
    assert_eq!(Build::load(dir.path(), job.id)?.step, Step::Applied);
    editor.action(Action::Undo)?;
    assert_eq!(editor.project.entities(), original.entities());
    editor.action(Action::Redo)?;
    let authored = editor.project.clone();
    let initial = player_transform(&editor, mesh)?;
    let camera = editor.camera.view_projection(1.5);
    editor.action(Action::TogglePlay)?;
    let mut last = Vec::new();
    for (clip, dir, run, jump, ticks) in [
        (Motion::Idle, Vec3::ZERO, false, false, 14),
        (Motion::Walk, Vec3::NEG_X, false, false, 14),
        (Motion::Run, Vec3::NEG_X, true, false, 12),
        (Motion::Jump, Vec3::ZERO, false, true, 12),
        (Motion::Idle, Vec3::ZERO, false, false, 60),
    ] {
        let before = player_transform(&editor, mesh)?;
        for tick in 0..ticks {
            editor.player_input(run, jump && tick == 0);
            editor.advance(Duration::from_secs_f64(1. / 60.), dir)?;
        }
        let after = player_transform(&editor, mesh)?;
        let (id, pose) = editor.player_pose().ok_or(Failure::Missing)?;
        assert_eq!(id, mesh);
        assert_eq!(pose.motion(), clip);
        let mut vertices = Vec::new();
        model.animate(pose, &mut vertices);
        assert_eq!(model.vertices().len(), vertices.len());
        let points: Vec<_> = vertices.iter().map(|v| v.position).collect();
        assert_ne!(last, points);
        last = points;
        let moved = Vec3::from(before.translation).distance(Vec3::from(after.translation));
        match clip {
            Motion::Walk => assert!((0.25..0.45).contains(&moved)),
            Motion::Run => assert!(moved > 0.52),
            Motion::Jump => assert!(after.translation[1] > initial.translation[1] + 0.3),
            Motion::Idle => assert_eq!(initial.translation[1], after.translation[1]),
        }
    }
    assert_ne!(camera, editor.camera.view_projection(1.5));
    editor.action(Action::TogglePlay)?;
    assert_eq!(camera, editor.camera.view_projection(1.5));
    assert_eq!(authored, editor.project);
    assert_eq!(initial, player_transform(&editor, mesh)?);
    Ok(())
}

#[test]
fn changing_grants_cannot_poll_or_restart_an_existing_paid_step() -> Test {
    let dir = tempfile::tempdir()?;
    let mut s = Studio::default();
    s.character_dir = Some(dir.path().into());
    s.meshy_owner = Some(Uuid::new_v4());
    let mut b = Build::new("Robot".into())?;
    b.owner = Some(Uuid::new_v4());
    b.tracking = Some("private-handle".into());
    b.store(dir.path())?;
    s.jobs.push(b.id);
    assert!(s.resume_character(0, false, 0).is_err());
    assert!(s.job.is_none() && s.pending.is_none());
    let stored = Build::load(dir.path(), b.id)?;
    assert_eq!(stored.tracking, b.tracking);
    assert_eq!(stored.request, b.request);
    assert_eq!(stored.owner, b.owner);
    Ok(())
}

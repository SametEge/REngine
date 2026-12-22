use super::*;
use rengine_core::Lighting;
use rengine_ui::Action;

type Test = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
#[ignore = "requires local Blender with the glTF exporter"]
fn delayed_model_retains_local_bytes_until_a_new_preview_is_approved() -> Test {
    let mut editor = EditorSession::starter()?;
    let base = editor.project.revision();
    editor.action(Action::Spawn(Shape::Cylinder))?;
    let scene = editor.project.clone();
    let asset = Imported::decode(
        "Local fixture".into(),
        blender::process(None, "crate", 1.2, 1.)?,
    )?;
    let bytes = Arc::clone(&asset.bytes);
    editor.receive(Reply::Model(base, asset))?;
    assert!(matches!(editor.studio.pending, Some(Pending::Restage(_))));
    assert_eq!(Arc::strong_count(&bytes), 2);
    editor.dispatch(Request::Accept)?;
    assert!(matches!(editor.studio.pending, Some(Pending::Apply(_))));
    assert_eq!(editor.project, scene);
    editor.dispatch(Request::Cancel)?;
    assert_eq!(Arc::strong_count(&bytes), 1);
    Ok(())
}

fn scene_proposal(editor: &EditorSession) -> Result<Reply> {
    let selected = editor.selected.ok_or(Failure::Selection)?;
    let base = editor.project.revision();
    let batch = OpBatch {
        batch_id: Uuid::new_v4(),
        base_revision: base,
        ops: vec![
            SceneOp::SetMaterial {
                entity: selected,
                color: [0.1, 0.3, 0.2],
            },
            SceneOp::SetLighting {
                lighting: Lighting {
                    elevation_degrees: 12.,
                    color: [1., 0.5, 0.3],
                    ..Lighting::default()
                },
            },
            SceneOp::SetMaterial {
                entity: selected,
                color: [1., 0., 0.],
            },
        ],
    };
    Ok(Reply::Proposed(
        base,
        Some(selected),
        Proposal::Scene(batch),
    ))
}

#[test]
fn chat_review_follows_ordered_changes_and_records_apply_and_undo() -> Test {
    let mut editor = EditorSession::starter()?;
    editor.studio.view.active = Some((Provider::Ollama, "local".into()));
    let original = editor.project.clone();
    let Reply::Proposed(base, selected, proposal) = scene_proposal(&editor)? else {
        return Err(Failure::Missing.into());
    };
    editor.receive(Reply::Answer(
        base,
        selected,
        provider::chat::Answer {
            text: "Review these changes.".into(),
            proposal: Some(proposal),
        },
    ))?;
    let chat = &editor.studio.view.chat;
    assert_eq!(editor.project, original);
    assert_eq!(chat[0].text, "Review these changes.");
    assert!(chat[1].title.starts_with("Preview"));
    assert!(chat[1].text.contains("Elevation 12.0°"));
    assert!(
        chat[1]
            .text
            .contains("[0.100, 0.300, 0.200] › [1.000, 0.000, 0.000]")
    );
    editor.dispatch(Request::Accept)?;
    assert_ne!(editor.project.entities(), original.entities());
    let applied = &editor.studio.view.chat[2];
    assert_eq!(applied.title, "Applied to scene");
    assert_eq!(Some(applied.objects[0].0), selected);
    editor.action(Action::Undo)?;
    assert_eq!(editor.project.entities(), original.entities());
    assert_eq!(editor.project.lighting(), original.lighting());
    assert_eq!(editor.studio.view.chat[3].text, "Edit undone.");
    Ok(())
}

#[test]
fn preview_is_inert_until_approval_and_history_replays_one_revision() -> Test {
    let mut editor = EditorSession::starter()?;
    let original = editor.project.clone();
    editor.receive(scene_proposal(&editor)?)?;
    let preview = editor.visible_scene().clone();
    assert_ne!(preview.lighting(), original.lighting());
    assert_ne!(preview.entities(), original.entities());
    editor.action(Action::Spawn(Shape::Cube))?;
    editor.action(Action::TogglePlay)?;
    assert_eq!(editor.project, original);
    assert!(editor.play.is_none());
    editor.dispatch(Request::Accept)?;
    assert_eq!(editor.project, preview);
    assert_eq!(editor.history.available(), [true, false]);
    editor.action(Action::Undo)?;
    assert_eq!(editor.project.entities(), original.entities());
    assert_eq!(editor.project.lighting(), original.lighting());
    assert_eq!(editor.project.revision(), original.revision() + 2);
    assert_eq!(editor.history.available(), [false, true]);
    editor.action(Action::Redo)?;
    assert_eq!(editor.project.entities(), preview.entities());
    assert_eq!(editor.project.lighting(), preview.lighting());
    assert_eq!(editor.project.revision(), original.revision() + 3);
    Ok(())
}

#[test]
fn discard_failure_and_outdated_replies_never_apply() -> Test {
    let mut editor = EditorSession::starter()?;
    let initial = editor.project.clone();
    editor.receive(scene_proposal(&editor)?)?;
    editor.dispatch(Request::Cancel)?;
    assert_eq!(editor.project, initial);
    assert_eq!(editor.history.available(), [false, false]);
    let reply = scene_proposal(&editor)?;
    editor.action(Action::Spawn(Shape::Cube))?;
    assert!(matches!(editor.receive(reply), Err(Failure::Stale)));
    let snapshot = editor.project.clone();
    let entity = editor.selected.ok_or(Failure::Selection)?;
    let invalid = OpBatch {
        batch_id: Uuid::new_v4(),
        base_revision: snapshot.revision(),
        ops: vec![
            SceneOp::DeleteEntity { entity },
            SceneOp::SetLighting {
                lighting: Lighting {
                    illuminance_lux: f32::NAN,
                    ..Lighting::default()
                },
            },
        ],
    };
    assert!(editor.stage(invalid, None).is_err());
    assert_eq!(snapshot, editor.project);
    editor.action(Action::Undo)?;
    assert_eq!(editor.project.entities(), initial.entities());
    editor.action(Action::Spawn(Shape::Cylinder))?;
    assert_eq!(editor.history.available(), [true, false]);
    Ok(())
}

#[test]
fn meshy_and_blender_proposals_require_local_approval_before_execution() -> Test {
    let mut editor = EditorSession::starter()?;
    let revision = editor.project.revision();
    let id = editor.selected;
    assert!(matches!(
        editor.dispatch(Request::Generate("crate".into())),
        Err(Failure::Meshy(MeshyError::SignIn))
    ));
    editor.studio.view.meshy = Some("Test balance".into());
    for proposal in [
        Proposal::Meshy {
            prompt: "A red torch".into(),
        },
        Proposal::Blender {
            shape: "torus".into(),
            height: 2.,
            ratio: 1.,
        },
    ] {
        editor.receive(Reply::Proposed(revision, id, proposal))?;
        assert!(editor.studio.view.review.is_some());
        assert!(editor.studio.job.is_none());
        editor.dispatch(Request::Cancel)?;
        assert!(!editor.studio.active());
    }
    editor.receive(Reply::Library(vec![(
        "private-handle".into(),
        "Lantern".into(),
    )]))?;
    editor.dispatch(Request::Import(0))?;
    let review = editor.studio.view.review.as_ref().ok_or(Failure::Missing)?;
    assert!(review.detail.contains("Lantern"));
    assert!(!review.detail.contains("private-handle"));
    assert!(editor.studio.job.is_none());
    editor.dispatch(Request::Cancel)?;
    assert_eq!(editor.project.revision(), revision);
    Ok(())
}

#[test]
fn late_worker_response_is_ignored_after_cancellation() -> Test {
    let mut editor = EditorSession::starter()?;
    editor.studio.start()?;
    editor.studio.launch("Testing…", async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        Ok(Reply::Balance(Uuid::new_v4(), "stale".into()))
    })?;
    editor.dispatch(Request::Cancel)?;
    editor.poll_studio();
    assert!(!editor.studio.view.busy && editor.studio.view.meshy.is_none());
    Ok(())
}

#[test]
#[ignore = "requires local Blender with the glTF exporter"]
fn blender_worker_previews_and_undoes_a_real_model_without_regeneration() -> Test {
    let mut editor = EditorSession::starter()?;
    editor.studio.start()?;
    let original = editor.project.clone();
    editor.dispatch(Request::Blender("barrel".into(), 1.2, 0.8))?;
    let start = std::time::Instant::now();
    while editor.studio.view.busy && start.elapsed() < Duration::from_secs(100) {
        editor.poll_studio();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!editor.studio.view.error, "{}", editor.studio.view.message);
    assert_eq!(editor.project, original);
    assert_eq!(
        editor.visible_scene().entities().len(),
        original.entities().len() + 1
    );
    editor.dispatch(Request::Accept)?;
    let id = editor.selected.ok_or(Failure::Selection)?;
    let committed = editor.project.clone();
    editor.action(Action::Undo)?;
    assert_eq!(editor.project.entities(), original.entities());
    assert_eq!(editor.studio.models.len(), 1);
    editor.action(Action::Redo)?;
    assert_eq!(editor.selected, Some(id));
    assert_eq!(committed.entities(), editor.project.entities());
    editor.action(Action::Undo)?;
    editor.action(Action::Spawn(Shape::Sphere))?;
    assert!(editor.studio.models.is_empty() && editor.studio.blobs.is_empty());
    Ok(())
}

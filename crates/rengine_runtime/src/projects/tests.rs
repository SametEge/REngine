use super::*;
use glam::Vec3;
use rengine_ui::{Action, Host};
use std::time::Duration;

mod outside;

type Check<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn session(dir: &Path) -> Check<EditorSession> {
    let mut e = EditorSession::starter()?;
    e.studio.character_dir = Some(dir.join("characters"));
    e.studio.start()?;
    e.start_projects();
    Ok(e)
}

fn course(dir: &Path) -> Check<EditorSession> {
    let mut e = session(dir)?;
    assert!(e.files.view.screen == Screen::Welcome);
    e.transition(Command::Continue)?;
    e.transition(Command::Create(
        "Üç".into(),
        dir.to_owned(),
        Template::Course,
        3,
    ))?;
    Ok(e)
}

#[test]
fn the_first_scene_has_a_name_in_the_language_of_the_author() -> Check {
    for (turkish, name) in [(false, "Main"), (true, "Ana")] {
        for template in [Template::Empty, Template::Course, Template::Pine] {
            let dir = tempfile::tempdir()?;
            let mut e = session(dir.path())?;
            e.studio.view.settings.user.turkish = turkish;
            e.create("Oyun", dir.path().into(), template, 3)?;
            assert_eq!(e.project.active_scene(), name);
            assert_eq!(e.project.startup_scene(), name);
            assert!(!e.unsaved());
        }
    }
    Ok(())
}

#[test]
fn undoing_every_edit_leaves_nothing_to_save() -> Check {
    let dir = tempfile::tempdir()?;
    let mut e = course(dir.path())?;
    assert!(!e.unsaved());
    e.action(Action::AddPickup)?;
    assert!(e.unsaved());
    assert!(!e.request_exit());
    e.transition(Command::Cancel)?;
    e.action(Action::Undo)?;
    assert!(!e.unsaved() && !e.files.view.dirty);
    assert!(e.request_exit());
    e.action(Action::Redo)?;
    assert!(e.unsaved());
    // Going back behind the saved state is a change again.
    e.transition(Command::Save)?;
    assert!(!e.unsaved());
    e.action(Action::Undo)?;
    assert!(e.unsaved());
    e.action(Action::Redo)?;
    e.transition(Command::Center)?;
    assert!(e.files.view.screen == Screen::Center);
    Ok(())
}

#[test]
fn skip_rule_undo_win_stop_save_and_reopen_recent() -> Check {
    let dir = tempfile::tempdir()?;
    let mut e = course(dir.path())?;
    e.action(Action::AddPickup)?;
    let coin = e.selected.ok_or("coin")?;
    e.action(Action::Pickup(coin, Some(2)))?;
    e.action(Action::Undo)?;
    assert_eq!(
        e.project.entities()[&coin].gameplay,
        Some(Gameplay::Collectible { points: None })
    );
    e.action(Action::Redo)?;
    let saved = e.project.clone();
    e.action(Action::TogglePlay)?;
    for _ in 0..210 {
        e.advance(Duration::from_millis(17), Vec3::NEG_Z)?;
    }
    let g = e.round().ok_or("round")?;
    assert_eq!((g.finished, g.score, g.goal), (true, 5, 5));
    e.action(Action::TogglePlay)?;
    assert_eq!(e.project, saved);
    e.transition(Command::Save)?;
    let id = e.files.id;
    drop(e);
    let mut e = session(dir.path())?;
    assert!(e.files.view.screen == Screen::Center);
    let row = e.files.view.recent.first().ok_or("shortcut")?.clone();
    assert_eq!(row.id, id);
    e.transition(Command::Open(row.folder, Some(row.id)))?;
    assert_eq!(e.project, saved);
    e.action(Action::TogglePlay)?;
    assert_eq!(e.round().ok_or("restart")?.score, 0);
    Ok(())
}

#[test]
fn relocate_only_matching_project_and_forget_shortcut_without_deleting() -> Check {
    let dir = tempfile::tempdir()?;
    let mut e = course(dir.path())?;
    let id = e.files.id;
    let moved = dir.path().join("Yeni");
    fs::rename(&e.files.folder, &moved)?;
    e.transition(Command::Center)?;
    assert!(e.files.view.recent[0].missing);
    e.transition(Command::Create(
        "Boş".into(),
        dir.path().into(),
        Template::Empty,
        1,
    ))?;
    assert!(e.project.entities().is_empty());
    e.transition(Command::Center)?;
    assert!(
        e.transition(Command::Open(e.files.folder.clone(), Some(id)))
            .is_err()
    );
    e.transition(Command::Open(moved.clone(), Some(id)))?;
    assert_eq!(e.files.view.recent[0].folder, moved);
    let path = moved.join("scene.json");
    let before = fs::read(&path)?;
    e.transition(Command::Center)?;
    e.transition(Command::Remove(id))?;
    drop(e);
    assert_eq!(fs::read(path)?, before);
    assert!(
        session(dir.path())?
            .files
            .view
            .recent
            .iter()
            .all(|r| r.id != id)
    );
    Ok(())
}

#[test]
fn return_cancel_discard_save_and_detect_external_edits() -> Check {
    let dir = tempfile::tempdir()?;
    let mut e = course(dir.path())?;
    let path = e.files.folder.join("scene.json");
    let initial = e.project.clone();
    e.action(Action::AddPickup)?;
    let updated = e.project.clone();
    e.transition(Command::Center)?;
    assert!(e.files.view.screen == Screen::Confirm);
    e.transition(Command::Cancel)?;
    assert_eq!(e.project, updated);
    e.transition(Command::Center)?;
    e.transition(Command::Leave(false))?;
    e.transition(Command::Open(path.clone(), None))?;
    assert_eq!(e.project, initial);
    e.action(Action::AddPickup)?;
    let second = e.project.clone();
    e.transition(Command::Center)?;
    e.transition(Command::Leave(true))?;
    e.transition(Command::Open(path.clone(), None))?;
    assert_eq!(e.project, second);
    e.action(Action::AddPickup)?;
    assert!(!e.request_exit());
    fs::write(&path, b"other editor")?;
    assert!(e.transition(Command::Leave(true)).is_err());
    assert!(!e.files.exit && e.files.view.screen == Screen::Confirm);
    assert_eq!(fs::read(path)?, b"other editor");
    e.transition(Command::Cancel)?;
    assert!(!e.request_exit());
    e.transition(Command::Leave(false))?;
    assert!(e.files.exit);
    Ok(())
}

#[test]
fn previous_workspace_keeps_local_preferences_and_is_not_recreated_after_removal() -> Check {
    let dir = tempfile::tempdir()?;
    let prefs = dir.path().join("settings/projects");
    fs::create_dir_all(&prefs)?;
    let settings = rengine_ui::ProjectSettings {
        grid: false,
        ..Default::default()
    };
    fs::write(
        prefs.join("pine-ridge.json"),
        serde_json::to_vec(&settings)?,
    )?;
    let mut e = session(dir.path())?;
    let row = e.files.view.recent.first().ok_or("Pine Ridge")?.clone();
    e.transition(Command::Open(row.folder, Some(row.id)))?;
    assert!(!e.grid);
    assert_eq!(e.project.entities().len(), 83);
    e.transition(Command::Center)?;
    e.transition(Command::Remove(row.id))?;
    drop(e);
    assert!(session(dir.path())?.files.view.recent.is_empty());
    Ok(())
}

#[test]
fn old_flat_scene_loads_and_missing_character_keeps_reference_in_both_modes() -> Check {
    let dir = tempfile::tempdir()?;
    let mut e = session(dir.path())?;
    e.transition(Command::Continue)?;
    let path = dir.path().join("scene.json");
    let old = e.project.clone();
    fs::write(&path, serde_json::to_vec(&old)?)?;
    e.transition(Command::Open(path.clone(), None))?;
    assert_eq!(e.project, old);
    let asset = EntityUid::generate();
    let bytes = include_bytes!("../../../rengine_assets/tests/fixtures/trail-bot.glb").to_vec();
    e.project.apply(&rengine_core::OpBatch {
        batch_id: Uuid::new_v4(),
        base_revision: e.project.revision(),
        ops: vec![rengine_core::SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: rengine_core::SceneEntity {
                components: Default::default(),
                gameplay: None,
                name: "Bot".into(),
                shape: Shape::Mesh(asset),
                transform: rengine_core::Transform {
                    translation: [0., 1., 0.],
                    rotation: [0., 0., 0., 1.],
                    scale: [1.; 3],
                },
                color: [1.; 3],
            },
        }],
    })?;
    e.studio
        .models
        .insert(asset, Arc::new(Model::character_from_glb(&bytes)?));
    e.studio.blobs.insert(asset, Arc::new(bytes));
    e.transition(Command::Save)?;
    let saved = e.project.clone();
    drop(e);
    let mut e = session(dir.path())?;
    e.transition(Command::Open(path.clone(), None))?;
    assert!(e.studio.models[&asset].playable());
    assert_eq!(e.project, saved);
    e.transition(Command::Center)?;
    fs::rename(model_path(dir.path(), asset), dir.path().join("moved.glb"))?;
    e.transition(Command::Open(path.clone(), None))?;
    assert_eq!(e.files.view.missing, vec![asset]);
    assert_eq!(e.project, saved);
    for _ in 0..2 {
        let mut objects = vec![];
        e.extract(None, &mut objects);
        assert!(
            objects
                .iter()
                .any(|i| i.shape == Shape::Cube && i.color == [1., 0.18, 0.35])
        );
        e.action(Action::TogglePlay)?;
    }
    e.transition(Command::Save)?;
    e.transition(Command::Center)?;
    let mut invalid: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    invalid["entities"]
        .as_object_mut()
        .ok_or("entities")?
        .values_mut()
        .next()
        .ok_or("entity")?["transform"]["scale"] = serde_json::json!([0, 0, 0]);
    fs::write(&path, serde_json::to_vec(&invalid)?)?;
    assert!(e.transition(Command::Open(path, None)).is_err());
    assert_eq!(e.project, saved);
    Ok(())
}

fn import_demo(
    e: &mut EditorSession,
    path: &Path,
    target: crate::library::Target,
    replace: Option<EntityUid>,
) -> Check {
    e.begin_import(Some(path.to_owned()), target, replace);
    for _ in 0..500 {
        e.poll_import();
        if !e.files.view.importing {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Err("import timeout".into())
}
#[test]
fn library_targets_history_reimport_and_offline_preview() -> Check {
    use crate::library::Target;
    let dir = tempfile::tempdir()?;
    let mut e = session(dir.path())?;
    e.create("Kristal", dir.path().into(), Template::Empty, 0)?;
    let source = dir.path().join("Kristal.gltf");
    let demo = include_str!("../../tests/fixtures/Kristal.gltf");
    fs::write(&source, demo)?;
    import_demo(&mut e, &source, Target::Files, None)?;
    assert_eq!(e.project.resources().len(), 1, "{:?}", e.message);
    assert!(e.project.entities().is_empty());
    let id = *e.project.resources().keys().next().ok_or("id")?;
    import_demo(&mut e, &source, Target::Scene([1., 0., 2.], None), None)?;
    assert_eq!(e.project.entities().len(), 1);
    let first = e.selected.ok_or("first")?;
    let mut pose = e.project.entities()[&first].transform;
    pose.scale = [0.8; 3];
    e.action(Action::Transform(first, pose))?;
    e.use_resource(id, Target::Scene([-1., 0., 0.], None));
    assert_eq!(e.project.entities().len(), 2);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities().len(), 1);
    e.action(Action::Redo)?;
    for host in [Host::Light, Host::Camera, Host::Hud] {
        e.action(Action::Create(host))?;
    }
    let mut data = e.project.entities()[&first].clone();
    data.components.collider = true;
    e.action(Action::Edit(first, data))?;
    let original = e.project.clone();
    e.action(Action::TogglePlay)?;
    e.advance(Duration::from_millis(100), Vec3::X)?;
    e.action(Action::TogglePlay)?;
    assert_eq!(e.project, original);
    fs::write(&source, format!("{demo} "))?;
    import_demo(&mut e, &source, Target::Files, Some(id))?;
    assert_ne!(
        original.resources()[&id].source,
        e.project.resources()[&id].source
    );
    assert_eq!(e.project.entities()[&first].transform, pose);
    fs::write(&source, format!("{demo}  "))?;
    import_demo(&mut e, &source, Target::Files, None)?;
    assert_eq!(e.project.resources().len(), 2);
    assert_ne!(
        e.project.resources().values().next().ok_or("first")?.name,
        e.project.resources().values().last().ok_or("second")?.name
    );
    e.save_project()?;
    let mut reopened = session(dir.path())?;
    reopened.open_project(e.files.folder.clone(), None)?;
    assert_eq!(e.project, reopened.project);
    assert!(reopened.files.view.missing.is_empty());
    reopened.use_resource(id, Target::Chat);
    assert!(!reopened.studio.active());
    reopened.local_intent("Bu modeli yere koy");
    assert_eq!(
        reopened.visible_scene().entities().len(),
        6,
        "{:?}",
        reopened.message
    );
    assert_eq!(reopened.project.entities().len(), 5);
    reopened.request(rengine_ui::Request::Accept);
    assert_eq!(reopened.project.entities().len(), 6);
    reopened.action(Action::Undo)?;
    assert_eq!(e.project.entities(), reopened.project.entities());
    Ok(())
}
#[test]
fn play_selection_lock_tree_cycles_and_restore() -> Check {
    let mut e = EditorSession::starter()?;
    let flame = *e.flames.get(2).ok_or("flame")?;
    let other = e.selected.ok_or("other")?;
    e.action(Action::Select(Some(flame)))?;
    e.action(Action::TogglePlay)?;
    e.action(Action::Select(Some(other)))?;
    let mut instances = vec![];
    e.extract(None, &mut instances);
    assert_eq!(instances.iter().filter(|i| i.selected).count(), 1);
    e.action(Action::Select(Some(flame)))?;
    e.action(Action::TogglePlay)?;
    assert_eq!(e.visible_selection(), Some(flame));
    let mut d = e.project.entities()[&flame].clone();
    d.components.parent = Some(other);
    e.action(Action::Edit(flame, d))?;
    let mut d = e.project.entities()[&other].clone();
    d.components.parent = Some(flame);
    assert!(e.action(Action::Edit(other, d)).is_err());
    e.action(Action::Select(Some(other)))?;
    let old = e.project.clone();
    e.action(Action::Delete(other))?;
    assert!(!e.project.entities().contains_key(&flame));
    e.action(Action::Undo)?;
    assert_eq!(old.entities(), e.project.entities());
    Ok(())
}

#[test]
fn named_scenes_share_catalog_preserve_unsaved_edits_and_load_startup() -> Check {
    use crate::library::Target;
    use rengine_core::SceneCommand as C;
    let dir = tempfile::tempdir()?;
    let mut e = session(dir.path())?;
    e.studio.view.settings.user.turkish = true;
    e.create("Scenes", dir.path().into(), Template::Empty, 0)?;
    let source = dir.path().join("Kristal.gltf");
    fs::write(&source, include_str!("../../tests/fixtures/Kristal.gltf"))?;
    import_demo(&mut e, &source, Target::Scene([0.; 3], None), None)?;
    let model = e.selected.ok_or("missing model")?;
    e.action(Action::Undo)?;
    assert!(e.project.resources().is_empty() && e.project.entities().is_empty());
    e.action(Action::Redo)?;
    let original = e.project.entities()[&model].clone();
    e.action(Action::Scene(C::Copy("Yedek".into())))?;
    e.action(Action::Undo)?;
    assert_eq!(e.project.scene_names().count(), 1);
    e.action(Action::Redo)?;
    assert_eq!(e.project.active_scene(), "Yedek");
    e.action(Action::Color(model, [0.; 3]))?;
    e.action(Action::Scene(C::Startup("Yedek".into())))?;
    e.action(Action::Scene(C::New("Boş".into())))?;
    assert!(e.project.entities().is_empty());
    assert!(e.action(Action::Scene(C::New("ana".into()))).is_err());
    e.action(Action::Scene(C::AlternateKeys(true)))?;
    e.save_project()?;
    let mut opened = session(dir.path())?;
    opened.open_project(e.files.folder.clone(), None)?;
    assert_eq!(opened.project.active_scene(), "Yedek");
    assert!(opened.project.alternate_keys());
    assert_eq!(opened.project.entities()[&model].color, [0.; 3]);
    opened.action(Action::Scene(C::Open("Ana".into())))?;
    assert_eq!(opened.project.entities()[&model], original);
    assert!(opened.files.view.missing.is_empty());
    Ok(())
}

#[test]
fn attached_texture_and_model_edits_are_local_reversible_and_locked() -> Check {
    use crate::library::Target;
    let dir = tempfile::tempdir()?;
    let mut e = session(dir.path())?;
    e.create("Local", dir.path().into(), Template::Empty, 0)?;
    let source = dir.path().join("Kristal.gltf");
    fs::write(&source, include_str!("../../tests/fixtures/Kristal.gltf"))?;
    import_demo(&mut e, &source, Target::Scene([0.; 3], None), None)?;
    let object = e.selected.ok_or("object")?;
    let item = e.project.entities()[&object].clone();
    let Shape::Mesh(id) = item.shape else {
        return Err("mesh".into());
    };
    let mut res = e.project.resources()[&id].clone();
    res.name = "Örnekler/Taş.gltf".into();
    res.scale = 2.;
    res.z_up = true;
    e.action(Action::Resource(id, res))?;
    assert_eq!(e.project.entities()[&object], item);
    e.use_resource(id, Target::Chat);
    e.local_intent("Küçült");
    assert_eq!(
        e.visible_scene().entities()[&object].transform.scale,
        item.transform.scale.map(|s| s * 0.5)
    );
    assert_eq!(e.project.entities()[&object], item);
    e.request(rengine_ui::Request::Accept);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities()[&object], item);
    let png = dir.path().join("Kanat.png");
    fs::write(&png, include_bytes!("../../../rengine_ui/assets/kanat.png"))?;
    import_demo(&mut e, &png, Target::Chat, None)?;
    let texture = e.files.view.attachment.ok_or("texture")?;
    e.local_intent("Bu nesneye doku uygula");
    assert_eq!(
        e.visible_scene().entities()[&object].components.texture,
        Some(texture)
    );
    assert_eq!(e.project.entities()[&object], item);
    e.request(rengine_ui::Request::Accept);
    e.action(Action::Undo)?;
    assert_eq!(e.project.entities()[&object], item);
    e.action(Action::Redo)?;
    e.save_project()?;
    let mut restored = session(dir.path())?;
    restored.open_project(e.files.folder.clone(), None)?;
    assert_eq!(restored.project, e.project);
    let mut d = restored.project.entities()[&object].clone();
    d.components.locked = true;
    restored.action(Action::Edit(object, d))?;
    assert!(restored.action(Action::Color(object, [0.; 3])).is_err());
    assert!(
        restored
            .local_preview(
                vec![rengine_core::SceneOp::DeleteEntity { entity: object }],
                "sil".into()
            )
            .is_err()
    );
    restored.action(Action::Undo)?;
    assert!(!restored.project.entities()[&object].components.locked);
    Ok(())
}

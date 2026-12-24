//! Scenes that are edited while another one is open, as in a shared room.

use std::error::Error;

use rengine_core::{EntityUid, ProjectSnapshot, SceneCommand, SceneEntity, SceneError, SceneOp};

fn cube(name: &str) -> Result<SceneEntity, Box<dyn Error>> {
    Ok(serde_json::from_value(serde_json::json!({
        "name": name, "shape": "cube",
        "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}
    }))?)
}
fn spawn(name: &str) -> Result<SceneOp, Box<dyn Error>> {
    Ok(SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: cube(name)?,
    })
}

#[test]
fn a_closed_scene_accepts_edits_without_opening() -> Result<(), Box<dyn Error>> {
    let mut project = ProjectSnapshot::default();
    project.add_scene("Mağara")?;
    assert_eq!(project.active_scene(), "Ana");
    let before = project.revision();
    let inverse = project.edit_in("Mağara", &[spawn("Kaya")?])?;
    assert_eq!(project.revision(), before + 1);
    assert!(project.entities().is_empty());
    assert_eq!(project.objects_in("Mağara").map(|o| o.len()), Some(1));
    // A refused edit leaves the open scene and the closed one as they were.
    let same = project.clone();
    let missing = SceneOp::DeleteEntity {
        entity: EntityUid::generate(),
    };
    let refused = project.edit_in("Mağara", &[spawn("Kaya")?, missing]);
    assert_eq!(refused, Err(SceneError::MissingEntity));
    assert_eq!(project, same);
    let open = SceneOp::Scene {
        command: SceneCommand::Open("Mağara".into()),
    };
    assert_eq!(
        project.edit_in("Mağara", &[open]),
        Err(SceneError::InvalidBatch)
    );
    assert!(project.edit_in("Yok", &[spawn("Kaya")?]).is_err());
    project.edit_in("Mağara", &inverse)?;
    project.remove_scene("Mağara")?;
    assert_eq!(project.scene_names().count(), 1);
    Ok(())
}

#[test]
fn only_blank_scenes_other_than_the_start_scene_are_removed() -> Result<(), Box<dyn Error>> {
    let mut project = ProjectSnapshot::default();
    project.add_scene("Bölüm 2")?;
    project.edit_in("Bölüm 2", &[spawn("Kapı")?])?;
    assert!(project.remove_scene("Bölüm 2").is_err());
    assert!(project.remove_scene("Ana").is_err());
    assert!(project.remove_scene("Yok").is_err());
    let kapi = *project
        .objects_in("Bölüm 2")
        .and_then(|o| o.keys().next())
        .ok_or("kapı")?;
    project.edit_in("Bölüm 2", &[SceneOp::DeleteEntity { entity: kapi }])?;
    // The open scene closes when it is removed.
    let open = SceneCommand::Open("Bölüm 2".into());
    project.edit(&[SceneOp::Scene { command: open }])?;
    project.remove_scene("Bölüm 2")?;
    assert_eq!(project.active_scene(), "Ana");
    Ok(())
}

#[test]
fn only_a_document_with_one_scene_can_still_name_it() -> Result<(), Box<dyn Error>> {
    let mut project = ProjectSnapshot::default();
    project.name_only_scene("Main")?;
    assert_eq!(project.active_scene(), "Main");
    assert_eq!(project.startup_scene(), "Main");
    assert_eq!(project.revision(), 0);
    let bad = [" Main", ""].map(|name| project.name_only_scene(name));
    assert_eq!(bad, [const { Err(SceneError::InvalidName) }; 2]);
    project.add_scene("Level 2")?;
    let late = project.name_only_scene("First");
    assert_eq!(late, Err(SceneError::InvalidName));
    assert_eq!(project.active_scene(), "Main");
    Ok(())
}

#[test]
fn another_version_keeps_the_open_scene_and_advances_the_revision() -> Result<(), Box<dyn Error>> {
    let mut mine = ProjectSnapshot::default();
    mine.add_scene("Mağara")?;
    let mut theirs = mine.clone();
    theirs.edit_in("Mağara", &[spawn("Kaya")?])?;
    let open = SceneCommand::Open("Mağara".into());
    mine.edit(&[SceneOp::Scene { command: open }])?;
    let before = mine.revision();
    mine.adopt(theirs.clone())?;
    assert_eq!(mine.revision(), before + 1);
    assert_eq!((mine.active_scene(), mine.entities().len()), ("Mağara", 1));
    // The open scene is gone in the other version, so its own open scene takes over.
    mine.adopt(ProjectSnapshot::default())?;
    assert_eq!((mine.active_scene(), mine.entities().len()), ("Ana", 0));
    assert_eq!(mine.revision(), before + 2);
    Ok(())
}

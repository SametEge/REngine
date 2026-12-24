use std::fs;

use rengine_core::{Resource, SceneCommand, SceneOp};
use rengine_game::course;

use super::*;
use crate::Level;

type Check = Result<(), Box<dyn std::error::Error>>;

const CRYSTAL: &[u8] = include_bytes!("../../../rengine_runtime/tests/fixtures/Kristal.gltf");
/// The player, the finish, three coins, 17 parts of the island and the crystal.
const OBJECTS: usize = 23;

/// A project folder with the template of three coins and one imported crystal as the fourth.
struct Bench {
    dir: tempfile::TempDir,
    doc: Document,
    source: EntityUid,
}

fn resource(source: EntityUid, name: &str, bytes: &[u8], kind: Kind) -> Resource {
    Resource {
        source,
        digest: project::digest(bytes),
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    }
}

impl Bench {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let (key, source) = (EntityUid::generate(), EntityUid::generate());
        let mut crystal = course::coin(3, Some(1), true);
        crystal.name = "Dördüncü altın".into();
        crystal.shape = Shape::Mesh(key);
        let mut scene = course::build(3, true)?;
        scene.edit(&[
            SceneOp::Resource {
                id: key,
                value: Some(resource(
                    source,
                    "Işıklı Kristal.gltf",
                    CRYSTAL,
                    Kind::Model,
                )),
            },
            SceneOp::SpawnEntity {
                entity: EntityUid::generate(),
                data: crystal,
            },
        ])?;
        fs::create_dir(dir.path().join("assets"))?;
        fs::write(project::source_path(dir.path(), source), CRYSTAL)?;
        let doc = Document {
            version: 1,
            id: Some(uuid()?),
            name: "Kristal Avı".into(),
            assets: BTreeMap::new(),
            flames: vec![],
            scene,
        };
        let bench = Self { dir, doc, source };
        bench.save()?;
        Ok(bench)
    }

    fn save(&self) -> Check {
        let bytes = serde_json::to_vec_pretty(&self.doc)?;
        Ok(fs::write(self.dir.path().join(project::SCENE), bytes)?)
    }

    fn edit(&mut self, ops: &[SceneOp]) -> Check {
        self.doc.scene.edit(ops)?;
        self.save()
    }

    fn look(&self, settings: &Settings) -> Result<(Option<Scene>, Vec<Issue>), Cancelled> {
        let mut issues = vec![];
        let game = scene(self.dir.path(), settings, &Progress::default(), &mut issues)?;
        Ok((game, issues))
    }

    fn issues(&self) -> Result<Vec<Issue>, Cancelled> {
        let settings = Settings::default();
        self.look(&settings).map(|(_, issues)| issues)
    }
}

/// The identifier type of a document, without another dependency.
fn uuid<T: serde::de::DeserializeOwned>() -> serde_json::Result<T> {
    serde_json::from_str("\"6f0c3f0e-1d53-4f0e-9d0a-2b7f5f0e9d11\"")
}

fn has(issues: &[Issue], wanted: impl Fn(&Issue) -> bool) -> bool {
    issues.iter().any(wanted)
}

#[test]
fn a_complete_project_becomes_a_small_game() -> Check {
    let mut bench = Bench::new()?;
    // Files and entries that the scene does not use.
    let assets = bench.dir.path().join("assets");
    fs::write(bench.dir.path().join("günlük.txt"), "özel")?;
    let unused = EntityUid::generate();
    fs::write(project::source_path(bench.dir.path(), unused), CRYSTAL)?;
    fs::write(assets.join("taslak.blend"), "BLENDER")?;
    bench.edit(&[SceneOp::Resource {
        id: EntityUid::generate(),
        value: Some(resource(unused, "Kullanılmayan.gltf", CRYSTAL, Kind::Model)),
    }])?;
    let settings = Settings {
        turkish: true,
        ..Settings::default()
    };
    let (game, issues) = bench.look(&settings)?;
    let game = game.ok_or("no game")?;
    assert_eq!(
        issues,
        [
            Issue::StartScene("Ana".into(), OBJECTS),
            Issue::Links,
            Issue::Assets(1, CRYSTAL.len() as u64),
            Issue::Finished(4, 4, game.trial.seconds),
            Issue::NoSecrets,
        ]
    );
    assert_eq!(game.title, "Kristal Avı");
    let file = format!("{}.gltf", bench.source);
    assert_eq!(game.assets.len(), 1);
    assert_eq!((&game.assets[0].0, &game.assets[0].1[..]), (&file, CRYSTAL));
    let manifest = serde_json::to_string(&game.manifest)?;
    assert!(manifest.contains("Işıklı Kristal.gltf"));
    for outside in ["Kullanılmayan", "Dördüncü", &unused.to_string()] {
        assert!(!manifest.contains(outside), "{outside}");
    }
    Ok(())
}

#[test]
fn a_missing_or_changed_file_names_itself_and_its_objects() -> Check {
    let bench = Bench::new()?;
    let path = project::source_path(bench.dir.path(), bench.source);
    let names = || {
        (
            "Işıklı Kristal.gltf".to_owned(),
            vec!["Dördüncü altın".to_owned()],
        )
    };
    fs::write(&path, b"{}")?;
    let (game, issues) = bench.look(&Settings::default())?;
    assert!(game.is_none());
    let (name, users) = names();
    assert!(issues.contains(&Issue::AssetChanged(name, users)));
    fs::remove_file(&path)?;
    let (game, issues) = bench.look(&Settings::default())?;
    assert!(game.is_none());
    let (name, users) = names();
    assert!(issues.contains(&Issue::AssetMissing(name, users)));
    assert!(!has(&issues, |i| matches!(i, Issue::Assets(..))));
    // A folder in the place of the file is no file either.
    fs::create_dir(&path)?;
    assert!(has(&bench.issues()?, |i| i.level() == Level::Blocker));
    Ok(())
}

#[test]
fn lost_references_are_named_even_when_the_editor_refuses_the_project() -> Check {
    let mut bench = Bench::new()?;
    let mut data = course::coin(1, None, true);
    data.gameplay = None;
    data.name = "Kayıp heykel".into();
    data.shape = Shape::Mesh(EntityUid::generate());
    let statue = EntityUid::generate();
    bench.edit(&[SceneOp::SpawnEntity {
        entity: statue,
        data,
    }])?;
    let lost = Issue::BrokenLink(Kind::Model, vec!["Kayıp heykel".into()]);
    assert!(bench.issues()?.contains(&lost));
    bench.edit(&[SceneOp::DeleteEntity { entity: statue }])?;
    assert!(bench.issues()?.contains(&Issue::Links));

    let path = bench.dir.path().join(project::SCENE);
    let text = fs::read_to_string(&path)?;
    let mut doc: Value = serde_json::from_str(&text)?;
    let objects = doc["entities"].as_object_mut().ok_or("no objects")?;
    let player = objects
        .values_mut()
        .find(|d| d["name"] == "Oyuncu")
        .ok_or("no player")?;
    player["components"] = serde_json::json!({
        "texture": EntityUid::generate(), "sound": EntityUid::generate()
    });
    fs::write(&path, serde_json::to_vec(&doc)?)?;
    assert_eq!(
        bench.issues()?,
        [
            Issue::BrokenLink(Kind::Texture, vec!["Oyuncu".into()]),
            Issue::BrokenLink(Kind::Audio, vec!["Oyuncu".into()]),
        ]
    );
    fs::write(&path, &text[..text.len() / 2])?;
    assert_eq!(bench.issues()?, [Issue::ProjectDamaged]);
    fs::remove_file(&path)?;
    assert_eq!(bench.issues()?, [Issue::ProjectMissing]);
    Ok(())
}

#[test]
fn only_the_start_scene_counts() -> Check {
    let mut bench = Bench::new()?;
    let scene = |command| [SceneOp::Scene { command }];
    // The author worked in another scene when the project was saved.
    bench.edit(&scene(SceneCommand::New("Kış".into())))?;
    let issues = bench.issues()?;
    assert!(issues.contains(&Issue::StartScene("Ana".into(), OBJECTS)));
    assert!(issues.contains(&Issue::OtherScenes(vec!["Kış".into()])));
    bench.edit(&scene(SceneCommand::Startup("Kış".into())))?;
    let (game, issues) = bench.look(&Settings::default())?;
    assert!(game.is_none());
    assert!(issues.contains(&Issue::EmptyStart("Kış".into())));
    // A camera alone shows nothing.
    let mut camera = course::coin(0, None, true);
    camera.gameplay = None;
    camera.components.camera = true;
    bench.edit(&[SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: camera,
    }])?;
    assert!(bench.issues()?.contains(&Issue::EmptyStart("Kış".into())));
    Ok(())
}

#[test]
fn the_play_test_explains_what_a_person_would_run_into() -> Check {
    let mut bench = Bench::new()?;
    let mut high = course::coin(1, Some(5), true);
    high.name = "Yüksek altın".into();
    high.transform.translation[1] = 30.;
    let coin = EntityUid::generate();
    bench.edit(&[SceneOp::SpawnEntity {
        entity: coin,
        data: high,
    }])?;
    let missed = vec!["Yüksek altın".to_owned()];
    assert!(bench.issues()?.contains(&Issue::Unfinished(4, 9, missed)));
    bench.edit(&[SceneOp::DeleteEntity { entity: coin }])?;

    let objects = bench.doc.scene.entities();
    let role = |wanted: fn(&Gameplay) -> bool| {
        let found = objects
            .iter()
            .find(|(_, d)| d.gameplay.as_ref().is_some_and(wanted));
        found
            .map(|(id, d)| (*id, d.clone()))
            .ok_or("no such object")
    };
    let (player, data) = role(|r| *r == Gameplay::Player)?;
    bench.edit(&[SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data,
    }])?;
    assert!(
        bench
            .issues()?
            .contains(&Issue::SeveralPlayers("Oyuncu".into(), 2))
    );
    let everyone: Vec<_> = bench
        .doc
        .scene
        .entities()
        .iter()
        .filter(|(_, d)| d.gameplay == Some(Gameplay::Player))
        .map(|(id, _)| SceneOp::DeleteEntity { entity: *id })
        .collect();
    assert!(everyone.len() == 2 && bench.doc.scene.entities().contains_key(&player));
    bench.edit(&everyone)?;
    assert!(bench.issues()?.contains(&Issue::NobodyToControl));
    Ok(())
}

#[test]
fn private_details_in_visible_texts_are_reported_without_their_value() -> Check {
    let mut bench = Bench::new()?;
    let mut label = course::coin(1, None, true);
    label.gameplay = None;
    label.components.hud = true;
    label.name = ["sk-", "a1B2c3D4e5F6g7H8i9J0k1L2m3"].concat();
    let secret = label.name.clone();
    let entity = EntityUid::generate();
    bench.edit(&[SceneOp::SpawnEntity {
        entity,
        data: label.clone(),
    }])?;
    let issues = bench.issues()?;
    let found = Issue::Secret("Ana".into(), crate::Secret::Service);
    assert!(issues.contains(&found) && !issues.contains(&Issue::NoSecrets));
    assert!(issues.iter().all(|i| !i.to_string().contains(&secret)));
    // The same text as an ordinary object name never leaves the computer.
    label.components.hud = false;
    bench.edit(&[SceneOp::Replace {
        entity,
        data: label,
    }])?;
    assert!(bench.issues()?.contains(&Issue::NoSecrets));
    Ok(())
}

#[test]
fn a_missing_player_program_and_wrong_store_numbers_block_together() -> Check {
    let bench = Bench::new()?;
    let settings = Settings {
        target: Target::Steam,
        steam_app: "abc".into(),
        steam_depot: "481".into(),
        ..Settings::default()
    };
    let nowhere = bench.dir.path().join("rengine_player.exe");
    let (report, content) = examine(bench.dir.path(), &nowhere, &settings, &Progress::default())?;
    assert!(content.is_none() && report.blocked());
    let blockers: Vec<_> = report.of(Level::Blocker).cloned().collect();
    assert_eq!(blockers, [Issue::ProgramMissing, Issue::SteamApp]);
    let result = crate::export(bench.dir.path(), &nowhere, &settings, &Progress::default());
    assert!(matches!(result, Err(crate::ExportError::Folder)));
    let folder = tempfile::tempdir()?;
    let settings = Settings {
        folder: folder.path().to_owned(),
        ..settings
    };
    let result = crate::export(bench.dir.path(), &nowhere, &settings, &Progress::default());
    assert!(matches!(result, Err(crate::ExportError::Blocked(found)) if found == report));
    assert_eq!(
        fs::read_dir(folder.path())?.count(),
        0,
        "nothing was written"
    );
    Ok(())
}

#[test]
fn the_settings_of_a_store_are_checked_without_any_file() {
    let mut settings = Settings {
        steam_app: "480".into(),
        steam_depot: "abc".into(),
        ..Settings::default()
    };
    assert!(
        store_issues(&settings).is_empty(),
        "a friend needs no number"
    );
    settings.target = Target::Steam;
    assert_eq!(store_issues(&settings), [Issue::SteamDepot]);
    settings.steam_depot = "481".into();
    assert_eq!(store_issues(&settings), [Issue::Store]);
    settings.target = Target::Epic;
    assert!(matches!(store_issues(&settings)[..], [Issue::EpicLater(_)]));
}

#[test]
fn a_stopped_check_ends_without_a_result() -> Check {
    let bench = Bench::new()?;
    let progress = Progress::default();
    progress.cancel();
    let settings = Settings::default();
    let result = check(bench.dir.path(), Path::new("x"), &settings, &progress);
    assert_eq!(result, Err(Cancelled));
    Ok(())
}

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped")
    }
}
impl std::error::Error for Cancelled {}

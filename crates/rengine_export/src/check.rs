//! Looks for problems before anything is written.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_core::{EntityUid, Gameplay, Kind, ProjectSnapshot, SceneEntity, Shape};
use rengine_game::{
    MAX_GLB_BYTES, Model,
    media::{self, Media},
    package::{self, Manifest, Package, Packed},
    project::{self, Document},
    trial::{self, Outcome, Trial},
};
use serde_json::Value;

use crate::{Cancelled, Progress, Settings, Step, Target, epic, issue, program, secrets, steam};
use issue::{Issue, Report};

/// Longest automatic Play test.
const TRIAL: Duration = Duration::from_secs(20);

/// A checked game in memory.
pub(crate) struct Content {
    pub title: String,
    pub manifest: Manifest,
    /// Asset files by their name below `data/assets`.
    pub assets: Vec<(String, Vec<u8>)>,
    pub trial: Trial,
    pub program: Vec<u8>,
}

struct Scene {
    title: String,
    manifest: Manifest,
    assets: Vec<(String, Vec<u8>)>,
    trial: Trial,
}

/// Results for the settings of the store alone. No file is read, so a window can show them
/// while the author types. For a friend there is nothing to set.
pub fn store_issues(settings: &Settings) -> Vec<Issue> {
    let mut issues = vec![];
    match settings.target {
        Target::Friend => {}
        Target::Steam => steam::check(settings, &mut issues),
        Target::Epic => epic::check(settings, &mut issues),
    }
    issues
}

/// Check a saved project without writing anything.
pub fn check(
    project: &Path,
    program: &Path,
    settings: &Settings,
    progress: &Progress,
) -> Result<Report, Cancelled> {
    examine(project, program, settings, progress).map(|(report, _)| report)
}

/// The report, and the game itself if nothing blocks it.
pub(crate) fn examine(
    project: &Path,
    program: &Path,
    settings: &Settings,
    progress: &Progress,
) -> Result<(Report, Option<Content>), Cancelled> {
    progress.enter(Step::Check)?;
    let mut issues = store_issues(settings);
    let shared = settings.target == Target::Friend;
    let program = program::inspect(program, shared, progress, &mut issues);
    let scene = scene(project, settings, progress, &mut issues)?;
    let report = Report::new(issues);
    let content = match (scene, program) {
        (Some(scene), Some(program)) if !report.blocked() => Some(Content {
            title: scene.title,
            manifest: scene.manifest,
            assets: scene.assets,
            trial: scene.trial,
            program,
        }),
        _ => None,
    };
    progress.advance(1, 1)?;
    Ok((report, content))
}

fn read(folder: &Path, issues: &mut Vec<Issue>) -> Option<Document> {
    let bytes = match project::read(&folder.join(project::SCENE), project::MAX_SCENE) {
        Ok(bytes) => bytes,
        Err(reason) => {
            issues.push(if reason == project::MISSING {
                Issue::ProjectMissing
            } else {
                Issue::ProjectDamaged
            });
            return None;
        }
    };
    let document = Document::parse(&bytes).ok();
    if document.is_none() {
        let broken = broken_links(&bytes);
        if broken.is_empty() {
            issues.push(Issue::ProjectDamaged);
        }
        issues.extend(broken);
    }
    document
}

/// The document reader refuses a whole project for one lost reference. Find the objects, so
/// that the author knows what to repair.
fn broken_links(bytes: &[u8]) -> Vec<Issue> {
    let Ok(doc) = serde_json::from_slice::<Value>(bytes) else {
        return vec![];
    };
    let kind = |id: &str| doc["resources"][id]["kind"].as_str();
    let other_scenes = doc["scenes"]["inactive"].as_object();
    let scenes = std::iter::once(&doc["entities"]).chain(
        other_scenes
            .into_iter()
            .flatten()
            .map(|(_, s)| &s["entities"]),
    );
    let mut broken = [
        (Kind::Model, vec![]),
        (Kind::Texture, vec![]),
        (Kind::Audio, vec![]),
    ];
    for (_, data) in scenes.filter_map(Value::as_object).flatten() {
        let name = data["name"].as_str().unwrap_or("?");
        // A mesh outside the catalog is a generated model, which is checked by its file.
        let mesh = data["shape"]["mesh"].as_str();
        let model = mesh.is_some_and(|id| kind(id).is_some_and(|k| k != "Model"));
        let lost = |field: &str, wanted: &str| {
            let id = data["components"][field].as_str();
            id.is_some_and(|id| kind(id) != Some(wanted))
        };
        let wrong = [model, lost("texture", "Texture"), lost("sound", "Audio")];
        for (_, objects) in broken
            .iter_mut()
            .zip(wrong)
            .filter(|(_, w)| *w)
            .map(|(b, _)| b)
        {
            objects.push(name.to_owned());
        }
    }
    let found = broken
        .into_iter()
        .filter(|(_, objects)| !objects.is_empty());
    found
        .map(|(kind, objects)| Issue::BrokenLink(kind, objects))
        .collect()
}

/// One used file.
struct Need {
    name: String,
    path: PathBuf,
    digest: Option<[u8; 32]>,
    /// None for a generated model, which has no catalog entry.
    kind: Option<Kind>,
    character: bool,
    users: Vec<String>,
}

fn needed_files(
    folder: &Path,
    doc: &Document,
    issues: &mut Vec<Issue>,
) -> BTreeMap<EntityUid, Need> {
    let mut needs: BTreeMap<EntityUid, Need> = BTreeMap::new();
    let mut lost = vec![];
    for data in doc.scene.entities().values() {
        for id in package::needs(data) {
            let resource = doc.scene.resources().get(&id);
            let source = resource.map_or(id, |r| r.source);
            let need = needs.entry(source).or_insert_with(|| match resource {
                Some(r) => Need {
                    name: r.name.clone(),
                    path: project::source_path(folder, source),
                    digest: Some(r.digest),
                    kind: Some(r.kind),
                    character: false,
                    users: vec![],
                },
                None => {
                    let asset = doc.assets.get(&id);
                    Need {
                        name: data.name.clone(),
                        path: project::model_path(folder, id),
                        digest: asset.map(|a| a.digest),
                        kind: None,
                        character: asset.is_some_and(|a| a.character),
                        users: vec![],
                    }
                }
            });
            if !need.users.contains(&data.name) {
                need.users.push(data.name.clone());
            }
        }
    }
    // Neither the catalog nor the list of generated models knows the file, and it is gone.
    needs.retain(|_, need| {
        let known = need.kind.is_some() || need.digest.is_some() || need.path.exists();
        if !known {
            lost.append(&mut need.users);
        }
        known
    });
    if lost.is_empty() {
        issues.push(Issue::Links);
    } else {
        issues.push(Issue::BrokenLink(Kind::Model, lost));
    }
    needs
}

/// Decoded models, and the files with their entries for `game.json`.
#[derive(Default)]
struct Files {
    models: BTreeMap<EntityUid, Arc<Model>>,
    packed: BTreeMap<EntityUid, Packed>,
    bytes: Vec<(String, Vec<u8>)>,
}

fn load(
    needs: &BTreeMap<EntityUid, Need>,
    progress: &Progress,
    issues: &mut Vec<Issue>,
) -> Result<Option<Files>, Cancelled> {
    let mut files = Files::default();
    let mut total = 0;
    for (n, (&source, need)) in needs.iter().enumerate() {
        progress.advance(1 + n, needs.len() + 4)?;
        let bytes = match project::read(&need.path, MAX_GLB_BYTES) {
            Ok(bytes) => bytes,
            Err(reason) => {
                let (name, users) = (need.name.clone(), need.users.clone());
                issues.push(if reason == project::MISSING {
                    Issue::AssetMissing(name, users)
                } else {
                    Issue::AssetChanged(name, users)
                });
                continue;
            }
        };
        let digest = project::digest(&bytes);
        let same = need.digest.is_none_or(|expected| expected == digest);
        let decoded = same.then(|| decode(&bytes, need)).flatten();
        let Some(model) = decoded else {
            issues.push(Issue::AssetChanged(need.name.clone(), need.users.clone()));
            continue;
        };
        if let Some(model) = model {
            files.models.insert(source, Arc::new(model));
        }
        let file = format!("{source}.{}", media::extension(&bytes));
        let packed = Packed {
            file: file.clone(),
            sha256: package::hex(&digest),
            // Object names stay private, so a generated model is named by its file.
            name: need.kind.map_or(file.clone(), |_| need.name.clone()),
            character: need.character,
        };
        total += bytes.len() as u64;
        files.packed.insert(source, packed);
        files.bytes.push((file, bytes));
    }
    if files.packed.len() < needs.len() {
        return Ok(None);
    }
    issues.push(Issue::Assets(needs.len(), total));
    Ok(Some(files))
}

/// The model of a readable file, or nothing inside for a texture or sound.
fn decode(bytes: &[u8], need: &Need) -> Option<Option<Model>> {
    if need.character {
        return Model::character_from_glb(bytes).ok().map(Some);
    }
    let media = media::decode(bytes).ok()?;
    if media.kind() != need.kind.unwrap_or(Kind::Model) {
        return None;
    }
    Some(match media {
        Media::Model(model) => Some(model),
        _ => None,
    })
}

fn visible(scene: &ProjectSnapshot) -> impl Iterator<Item = (&EntityUid, &SceneEntity)> {
    let entities = scene.entities().iter();
    entities.filter(|(_, d)| !d.components.hidden)
}

fn scene(
    folder: &Path,
    settings: &Settings,
    progress: &Progress,
    issues: &mut Vec<Issue>,
) -> Result<Option<Scene>, Cancelled> {
    let Some(doc) = read(folder, issues) else {
        return Ok(None);
    };
    let start = doc.scene.active_scene().to_owned();
    let shapes = visible(&doc.scene).filter(|(_, d)| !d.components.marker());
    let shapes = shapes.count();
    issues.push(if shapes == 0 {
        Issue::EmptyStart(start.clone())
    } else {
        Issue::StartScene(start.clone(), shapes)
    });
    let others: Vec<_> = doc.scene.scene_names().map(str::to_owned).collect();
    let others: Vec<_> = others.into_iter().filter(|name| *name != start).collect();
    if !others.is_empty() {
        issues.push(Issue::OtherScenes(others));
    }
    let needs = needed_files(folder, &doc, issues);
    let files = load(&needs, progress, issues)?;
    let Some(files) = files.filter(|_| shapes > 0) else {
        return Ok(None);
    };
    let copy = match package::portable(&doc.scene) {
        Ok(copy) => copy,
        Err(error) => {
            issues.push(Issue::CannotStart(error.to_string()));
            return Ok(None);
        }
    };
    let title = match doc.name.as_str() {
        "" => folder.file_name().unwrap_or_default().to_string_lossy(),
        name => name.into(),
    }
    .into_owned();
    let kept: BTreeSet<_> = copy.entities().keys().copied().collect();
    let flames = doc.flames.iter().copied().filter(|id| kept.contains(id));
    let game = Package {
        title: title.clone(),
        turkish: settings.turkish,
        scene: copy,
        flames: flames.collect(),
        models: files.models,
        images: BTreeMap::new(),
        clips: BTreeMap::new(),
    };
    progress.advance(needs.len() + 2, needs.len() + 4)?;
    let trial = play(&game, &doc.scene, progress, issues)?;
    progress.advance(needs.len() + 3, needs.len() + 4)?;
    let manifest = Manifest {
        format: package::FORMAT,
        title: title.clone(),
        turkish: settings.turkish,
        flames: game.flames,
        assets: files.packed,
        scene: game.scene,
    };
    private(&start, &manifest, &files.bytes, progress, issues)?;
    Ok(trial.map(|trial| Scene {
        title,
        manifest,
        assets: files.bytes,
        trial,
    }))
}

/// Let the scripted player try the same scene that will be packed.
fn play(
    game: &Package,
    original: &ProjectSnapshot,
    progress: &Progress,
    issues: &mut Vec<Issue>,
) -> Result<Option<Trial>, Cancelled> {
    let name = |id: &EntityUid| original.entities().get(id).map(|d| d.name.clone());
    let begin = Instant::now();
    let stop = || progress.cancelled() || begin.elapsed() > TRIAL;
    let result = game
        .start()
        .and_then(|run| trial::run(run, &game.scene, stop));
    if progress.cancelled() {
        return Err(Cancelled);
    }
    let trial = match result {
        Ok(trial) => trial,
        Err(error) => {
            issues.push(Issue::CannotStart(error.to_string()));
            return Ok(None);
        }
    };
    let (score, goal) = (trial.score, trial.goal);
    issues.push(match trial.outcome {
        Outcome::Finished => Issue::Finished(score, goal, trial.seconds),
        Outcome::Unfinished => {
            let missed = trial.missed.iter().filter_map(name).collect();
            Issue::Unfinished(score, goal, missed)
        }
        Outcome::Goalless => Issue::Goalless,
        Outcome::Walks => Issue::CharacterWalks,
        Outcome::Stuck => Issue::CharacterStuck,
        Outcome::Nobody => Issue::NobodyToControl,
        Outcome::Stopped => Issue::TrialStopped,
    });
    // The first player or the last character has the keys.
    let players = visible(original).filter(|(_, d)| d.gameplay == Some(Gameplay::Player));
    let mut heroes: Vec<_> = players.map(|(id, _)| id).collect();
    if heroes.is_empty() {
        let playable = |mesh| game.models.get(&mesh).is_some_and(|m| m.playable());
        let characters = visible(original).filter(|(_, d)| match d.shape {
            Shape::Mesh(mesh) => playable(mesh),
            _ => false,
        });
        heroes = characters.map(|(id, _)| id).collect();
        heroes.reverse();
    }
    if let [first, _, ..] = heroes[..] {
        let count = heroes.len();
        issues.extend(name(first).map(|name| Issue::SeveralPlayers(name, count)));
    }
    Ok(Some(trial))
}

/// Look for keys and personal details in everything that leaves the computer.
fn private(
    start: &str,
    manifest: &Manifest,
    files: &[(String, Vec<u8>)],
    progress: &Progress,
    issues: &mut Vec<Issue>,
) -> Result<(), Cancelled> {
    let before = issues.len();
    let mut inspect = |name: &str, bytes: &[u8]| {
        issues.extend(secrets::find(bytes).map(|kind| Issue::Secret(name.to_owned(), kind)));
        if secrets::local_path(bytes) {
            issues.push(Issue::LocalPath(name.to_owned()));
        }
        if secrets::photo_place(bytes) {
            issues.push(Issue::PhotoPlace(name.to_owned()));
        }
    };
    inspect(start, &serde_json::to_vec(manifest).unwrap_or_default());
    for ((_, bytes), packed) in files.iter().zip(manifest.assets.values()) {
        progress.advance(1, 1)?;
        inspect(&packed.name, bytes);
    }
    if issues.len() == before {
        issues.push(Issue::NoSecrets);
    }
    Ok(())
}

#[cfg(test)]
mod tests;

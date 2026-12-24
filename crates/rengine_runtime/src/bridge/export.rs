//! Problems before an export, for programs.
//!
//! [`examine`] is the only place that knows how a project is checked. It reads the saved files
//! and lets the scripted player try the start scene. The export itself also looks at the game
//! program, at private data and at the rules of the stores, and its check belongs here as soon
//! as the editor has it.

use std::{collections::BTreeMap, path::Path};

use rengine_core::Shape;
use rengine_game::{
    MAX_GLB_BYTES,
    project::{self, Document},
};
use rengine_mcp::tools::{
    Answer, Store,
    answer::{Export, Issue, Level, Outcome},
};

use super::{Done, Next, play::attempt};
use crate::EditorSession;

impl EditorSession {
    /// Check the saved project on the thread of the program. Nothing is written.
    pub(super) fn check_export_for(&mut self, target: Store) -> Next {
        let folder = self.files.folder.clone();
        let unsaved = self.unsaved();
        Next::Work(Box::new(move |closed| {
            let mut issues = examine(&folder, target, closed);
            issues.sort_by_key(|issue| issue.level);
            Done::Answer(Ok(Answer::Export(Export {
                blocked: issues.iter().any(|issue| issue.level == Level::Blocker),
                unsaved,
                issues,
            })))
        }))
    }
}

/// Every text names files and objects of the project, but no folder.
fn examine(folder: &Path, _target: Store, closed: &dyn Fn() -> bool) -> Vec<Issue> {
    let mut issues = vec![];
    let mut note = |level, area: &str, text: String| {
        issues.push(Issue {
            level,
            area: area.into(),
            text,
        });
    };
    note(
        Level::Warning,
        "export",
        "The game program, private data and the rules of the store are not part of this check. The user sees them in the export window of REngine.".into(),
    );
    let document = project::read(&folder.join(project::SCENE), project::MAX_SCENE)
        .and_then(|bytes| Document::parse(&bytes));
    let Ok(document) = document else {
        note(
            Level::Blocker,
            "project",
            "The saved project cannot be read. Ask the user to save it again.".into(),
        );
        return issues;
    };
    let scene = &document.scene;
    let start = scene.active_scene();
    let visible = || {
        scene
            .entities()
            .values()
            .filter(|data| !data.components.hidden)
    };
    match visible().filter(|data| !data.components.marker()).count() {
        0 => note(
            Level::Blocker,
            "start_scene",
            format!("The start scene “{start}” shows nothing."),
        ),
        n => note(
            Level::Passed,
            "start_scene",
            format!("The start scene “{start}” shows {n} objects."),
        ),
    }
    let mut files = BTreeMap::new();
    for data in visible() {
        let mesh = match data.shape {
            Shape::Mesh(id) => Some(id),
            _ => None,
        };
        let parts = [mesh, data.components.texture, data.components.sound];
        for id in parts.into_iter().flatten() {
            let (path, name, digest) = match scene.resources().get(&id) {
                Some(file) => {
                    let path = project::source_path(folder, file.source);
                    (path, &file.name, Some(file.digest))
                }
                None => {
                    let digest = document.assets.get(&id).map(|asset| asset.digest);
                    (project::model_path(folder, id), &data.name, digest)
                }
            };
            files.insert(path, (name, digest));
        }
    }
    let mut good = 0;
    for (path, (name, digest)) in &files {
        if closed() {
            return issues;
        }
        match project::read(path, MAX_GLB_BYTES) {
            Ok(bytes) if digest.is_none_or(|digest| digest == project::digest(&bytes)) => good += 1,
            Ok(_) => note(
                Level::Blocker,
                "assets",
                format!("The file of “{name}” was changed outside of REngine. Import it again."),
            ),
            Err(_) => note(
                Level::Blocker,
                "assets",
                format!("The file of “{name}” is missing. Import it again."),
            ),
        }
    }
    if good == files.len() && good > 0 {
        note(
            Level::Passed,
            "assets",
            format!("All {good} files of the start scene are in place."),
        );
    }
    let playable = |id| {
        let asset = document.assets.get(&id);
        asset.is_some_and(|asset| asset.character)
    };
    match attempt(scene, &document.flames, playable, closed) {
        Err(error) => note(Level::Blocker, "play", error.to_string()),
        Ok(trial) => {
            let (level, text) = match trial.outcome {
                Outcome::Finished => (
                    Level::Passed,
                    format!("The automatic player won with {} points.", trial.score),
                ),
                Outcome::Walks => (Level::Passed, "The character walks.".into()),
                Outcome::Unfinished => (
                    Level::Warning,
                    format!(
                        "The automatic player found no way to: {}.",
                        trial
                            .missed
                            .iter()
                            .map(|missed| missed.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ),
                Outcome::Goalless => (
                    Level::Warning,
                    "There is a player, but nothing to collect and no finish.".into(),
                ),
                Outcome::Stuck => (
                    Level::Warning,
                    "The character cannot leave its place.".into(),
                ),
                Outcome::Nobody => (Level::Warning, "The scene has nobody to control.".into()),
                Outcome::Stopped => (
                    Level::Warning,
                    "The automatic player took too long, so that the game is not proved.".into(),
                ),
            };
            note(level, "play", text);
        }
    }
    issues
}

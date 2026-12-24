//! Problems before an export, for programs.
//!
//! This is the check of the export window, with the same player program and the same numbers
//! for the stores. A program never tells the person something else than the window does.

use std::{thread, time::Duration};

use rengine_export::{Area, Progress, Target};
use rengine_mcp::tools::{
    Answer, Refusal, Store,
    answer::{Export, Issue, Level},
};

use super::{Done, Next};
use crate::EditorSession;

/// Pause before the next look whether the person closed the connection.
const PAUSE: Duration = Duration::from_millis(10);

impl EditorSession {
    /// Check the saved project on the thread of the program. Nothing is written.
    pub(super) fn check_export_for(&mut self, store: Store) -> Next {
        let folder = self.files.folder.clone();
        let unsaved = self.unsaved();
        let (program, settings) = self.export.check_for(match store {
            Store::Friend => Target::Friend,
            Store::Steam => Target::Steam,
            Store::Epic => Target::Epic,
        });
        Next::Work(Box::new(move |closed| {
            let progress = Progress::default();
            let report = thread::scope(|scope| {
                let check =
                    scope.spawn(|| rengine_export::check(&folder, &program, &settings, &progress));
                while !check.is_finished() {
                    if closed() {
                        progress.cancel();
                    }
                    thread::sleep(PAUSE);
                }
                check.join()
            });
            // Without a connection nobody waits for the answer any more.
            let Ok(Ok(report)) = report else {
                return Done::Answer(Err(Refusal::Failed(
                    "The check stopped before its end. Try again.".into(),
                )));
            };
            Done::Answer(Ok(Answer::Export(Export {
                blocked: report.blocked(),
                unsaved,
                issues: report.issues.iter().map(entry).collect(),
            })))
        }))
    }
}

/// Every text names files and objects of the project, but no folder.
fn entry(issue: &rengine_export::Issue) -> Issue {
    let area = match issue.area() {
        Area::Project => "project",
        Area::StartScene => "start_scene",
        Area::Assets => "assets",
        Area::Links => "links",
        Area::Play => "play",
        Area::Program => "program",
        Area::Secrets => "secrets",
        Area::Store => "store",
    };
    Issue {
        level: match issue.level() {
            rengine_export::Level::Blocker => Level::Blocker,
            rengine_export::Level::Warning => Level::Warning,
            rengine_export::Level::Passed => Level::Passed,
        },
        area: area.into(),
        text: issue.to_string(),
    }
}

//! Checks a project and turns it into a game that runs without REngine.
//!
//! The crate works offline and knows neither windows nor accounts. It only reads the saved
//! project, writes below the folder that the author chose, and never uploads anything.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
};

use serde::{Deserialize, Serialize};

mod archive;
mod check;
mod epic;
mod issue;
mod make;
mod names;
mod notes;
mod program;
mod secrets;
mod steam;

pub use check::{check, store_issues};
pub use issue::{Area, Issue, Level, Report, Secret, listed, size};
pub use make::{ExportError, Finished, export};
pub use program::beside_editor;
pub use rengine_game::{package::SelfTest, trial};

/// Where the finished game goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// One ZIP file for another person.
    #[default]
    Friend,
    /// Files and scripts for SteamPipe.
    Steam,
    /// Files and settings for the Epic BuildPatch Tool.
    Epic,
}

/// Identifiers from the Epic Developer Portal. None of them is a password.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Epic {
    /// Organization ID.
    pub organization: String,
    /// Product ID.
    pub product: String,
    /// Artifact ID.
    pub artifact: String,
    /// Client ID of the upload credentials.
    pub client: String,
}

/// Choices of the author.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where the finished game goes.
    pub target: Target,
    /// Existing folder that receives the result.
    pub folder: PathBuf,
    /// Language of the menu, the score and the note for a friend.
    pub turkish: bool,
    /// Language of the instructions for the author.
    #[serde(skip)]
    pub instructions_turkish: bool,
    /// Version of the game for a store.
    pub version: String,
    /// Steam App ID as typed.
    pub steam_app: String,
    /// Steam Depot ID as typed.
    pub steam_depot: String,
    /// Identifiers for the Epic Games Store.
    pub epic: Epic,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            target: Target::Friend,
            folder: PathBuf::new(),
            turkish: false,
            instructions_turkish: false,
            version: "1.0.0".into(),
            steam_app: String::new(),
            steam_depot: String::new(),
            epic: Epic::default(),
        }
    }
}

/// Part of a running export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Read the project and look for problems.
    #[default]
    Check,
    /// Write the files of the game.
    Copy,
    /// Let the finished game play itself.
    Test,
    /// Compress the files.
    Pack,
    /// Read the result back and compare it.
    Verify,
}

impl Step {
    const ALL: [(Self, f32); 5] = [
        (Self::Check, 0.),
        (Self::Copy, 0.3),
        (Self::Test, 0.45),
        (Self::Pack, 0.65),
        (Self::Verify, 0.9),
    ];
}

/// The author stopped the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// Shared between the working thread and the window.
#[derive(Debug, Default)]
pub struct Progress {
    step: AtomicU8,
    /// Thousandths of the step.
    part: AtomicU32,
    cancelled: AtomicBool,
}

impl Progress {
    /// Stop at the next safe point and remove unfinished files.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether the author stopped the work.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn current(&self) -> usize {
        usize::from(self.step.load(Ordering::Relaxed)).min(Step::ALL.len() - 1)
    }

    /// What is being done.
    pub fn step(&self) -> Step {
        Step::ALL[self.current()].0
    }

    /// Finished share of the whole export, from zero to one.
    pub fn fraction(&self) -> f32 {
        let index = self.current();
        let start = Step::ALL[index].1;
        let end = Step::ALL.get(index + 1).map_or(1., |next| next.1);
        let part = self.part.load(Ordering::Relaxed).min(1000) as f32 / 1000.;
        start + (end - start) * part
    }

    pub(crate) fn enter(&self, step: Step) -> Result<(), Cancelled> {
        let index = Step::ALL.iter().position(|(s, _)| *s == step);
        self.part.store(0, Ordering::Relaxed);
        self.step
            .store(index.unwrap_or_default() as u8, Ordering::Relaxed);
        self.advance(0, 1)
    }

    pub(crate) fn advance(&self, done: usize, total: usize) -> Result<(), Cancelled> {
        let part = (done * 1000 / total.max(1)).min(1000);
        self.part.store(part as u32, Ordering::Relaxed);
        if self.cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_only_grows_and_reports_a_stop() -> Result<(), Cancelled> {
        let progress = Progress::default();
        let mut last = -1.;
        for (step, _) in Step::ALL {
            progress.enter(step)?;
            for done in 0..=4 {
                progress.advance(done, 4)?;
                assert_eq!(progress.step(), step);
                assert!(progress.fraction() >= last);
                last = progress.fraction();
            }
        }
        assert_eq!(last, 1.);
        progress.cancel();
        assert_eq!(progress.advance(0, 1), Err(Cancelled));
        assert_eq!(progress.enter(Step::Copy), Err(Cancelled));
        Ok(())
    }
}

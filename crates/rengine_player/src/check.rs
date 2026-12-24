//! Answers for the exporter. They need no window, GPU or sound device.

use std::{
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use rengine_game::{
    package::{About, Package, SelfTest},
    trial,
};

use crate::PlayerError;

/// Longest search for a route during the self test.
const LIMIT: Duration = Duration::from_secs(20);

fn answer(value: &impl serde::Serialize) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => {
            println!("{text}");
            true
        }
        Err(_) => false,
    }
}

/// Tell the exporter which data this program reads.
pub fn about() -> ExitCode {
    if answer(&About::current()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn test(folder: PathBuf) -> Result<SelfTest, PlayerError> {
    let package = Package::open(&folder)?;
    let start = Instant::now();
    let trial = trial::run(package.start()?, &package.scene, || start.elapsed() > LIMIT)?;
    Ok(SelfTest {
        error: None,
        title: package.title,
        objects: package.scene.entities().len(),
        models: package.models.len(),
        textures: package.images.len(),
        sounds: package.clips.len(),
        trial: Some(trial),
    })
}

/// Read every file of a finished package and play it from start to end.
pub fn run(folder: Result<PathBuf, PlayerError>) -> ExitCode {
    let result = folder.and_then(test);
    let works = result.is_ok();
    let report = result.unwrap_or_else(|error| SelfTest {
        error: Some(error.to_string()),
        ..SelfTest::default()
    });
    if answer(&report) && works {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

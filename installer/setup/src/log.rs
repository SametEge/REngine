//! A list of everything that Setup did, for scripts and for error reports.

use std::{
    fmt::Display,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use crate::progress::Step;

/// The file of `--log`, or nothing. The window and the working thread write into the same one.
#[derive(Clone, Default)]
pub struct Log(Option<Arc<Mutex<State>>>);

struct State {
    file: File,
    start: Instant,
    step: Option<Step>,
}

impl Log {
    /// Add to a file. What is already in it stays.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let this = Self(Some(Arc::new(Mutex::new(State {
            file,
            start: Instant::now(),
            step: None,
        }))));
        this.line(concat!("REngine Setup ", env!("CARGO_PKG_VERSION")));
        Ok(this)
    }

    /// Write a line with the seconds since the start. A full drive must not stop the work.
    pub fn line(&self, text: impl Display) {
        if let Some(state) = &self.0 {
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            let seconds = state.start.elapsed().as_secs_f32();
            let _ = writeln!(state.file, "{seconds:>8.3}  {text}");
        }
    }

    /// Write a step once, although its progress arrives many times.
    pub(crate) fn step(&self, step: Step) {
        if let Some(state) = &self.0 {
            let before = {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                state.step.replace(step)
            };
            if before != Some(step) {
                self.line(format_args!("{step:?}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_is_written_once_and_an_older_list_stays() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("kayıt.txt");
        std::fs::write(&path, "older\n")?;
        let log = Log::open(&path)?;
        for step in [
            Step::Preparing,
            Step::Unpacking,
            Step::Unpacking,
            Step::Files,
        ] {
            log.clone().step(step);
        }
        log.line("exit code 0");
        let text = std::fs::read_to_string(&path)?;
        let lines: Vec<_> = text
            .lines()
            .map(|l| l.trim_start_matches([' ', '.', '0']))
            .collect();
        assert_eq!(lines[0], "older");
        assert!(lines[1].ends_with(concat!("REngine Setup ", env!("CARGO_PKG_VERSION"))));
        let rest: Vec<_> = lines[2..]
            .iter()
            .filter_map(|l| l.split("  ").last())
            .collect();
        assert_eq!(rest, ["Preparing", "Unpacking", "Files", "exit code 0"]);
        // Without a file nothing happens.
        Log::default().line("nowhere");
        assert!(Log::open(folder.path()).is_err());
        Ok(())
    }
}

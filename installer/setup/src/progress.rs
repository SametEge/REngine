//! How far the work is, and the request to stop it.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicU8, Ordering},
};

use crate::error::SetupError;

/// What Setup is doing right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Look at the folder and at the version in it.
    Preparing,
    /// Write the new files beside the old ones.
    Unpacking,
    /// Ask the new editor whether this computer can draw it.
    Checking,
    /// Exchange or delete the program files.
    Files,
    /// Shortcuts and the entry in Windows.
    Registering,
    /// Remove what is no longer needed.
    Cleaning,
    /// Delete settings or projects after a separate choice.
    Deleting,
}

const RUNNING: u8 = 0;
const STOPPED: u8 = 1;
const COMMITTED: u8 = 2;

/// Shared by the window and the thread that works.
pub struct Progress {
    now: Mutex<(Step, f32)>,
    state: AtomicU8,
    notify: Box<dyn Fn(Step) + Send + Sync>,
}

impl Default for Progress {
    fn default() -> Self {
        Self::new(|_| ())
    }
}

impl Progress {
    /// Progress that calls `notify` with the present step after every change.
    pub fn new(notify: impl Fn(Step) + Send + Sync + 'static) -> Self {
        Self {
            now: Mutex::new((Step::Preparing, 0.)),
            state: AtomicU8::new(RUNNING),
            notify: Box::new(notify),
        }
    }

    /// The present step and its finished part between 0 and 1.
    pub fn now(&self) -> (Step, f32) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ask for a stop. False means that it is too late, because files are already exchanged.
    pub fn stop(&self) -> bool {
        self.change(STOPPED) != COMMITTED
    }

    /// Whether a stop was asked for in time.
    pub fn stopping(&self) -> bool {
        self.state.load(Ordering::Acquire) == STOPPED
    }

    /// Whether a stop is still possible.
    pub fn can_stop(&self) -> bool {
        self.state.load(Ordering::Acquire) == RUNNING
    }

    /// Show a step.
    pub(crate) fn at(&self, step: Step, part: f32) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = (step, part);
        (self.notify)(step);
    }

    /// Leave the work when a stop was asked for.
    pub(crate) fn check(&self) -> Result<(), SetupError> {
        if self.stopping() {
            Err(SetupError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// From here on the work is finished or taken back, but no longer stopped.
    pub(crate) fn commit(&self) -> Result<(), SetupError> {
        self.change(COMMITTED);
        (self.notify)(self.now().0);
        self.check()
    }

    /// Leave the running state once, and return the state that is valid afterwards.
    fn change(&self, state: u8) -> u8 {
        self.state
            .compare_exchange(RUNNING, state, Ordering::AcqRel, Ordering::Acquire)
            .map_or_else(|other| other, |_| state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_counts_only_before_files_are_exchanged() -> Result<(), SetupError> {
        let early = Progress::default();
        early.check()?;
        assert!(early.can_stop());
        assert!(early.stop());
        assert!(early.stop(), "asking twice changes nothing");
        assert!(!early.can_stop());
        assert!(matches!(early.check(), Err(SetupError::Cancelled)));
        assert!(matches!(early.commit(), Err(SetupError::Cancelled)));

        let late = Progress::default();
        late.commit()?;
        assert!(!late.can_stop());
        assert!(!late.stop());
        assert!(!late.stopping());
        late.check()
    }
}

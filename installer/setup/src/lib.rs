//! Setup of REngine: install, update, repair and remove the program for one Windows user.
//!
//! The engine of Setup sees Windows only through [`system::System`], so its tests change no real
//! entry. The packaging command (`installer/package`) uses [`package::Manifest`] too, so that both
//! agree about the format of the package.

pub mod arguments;
pub mod error;
pub mod files;
pub mod install;
pub mod log;
pub mod package;
pub mod paint;
pub mod places;
#[cfg(windows)]
mod program;
pub mod progress;
pub mod quiet;
pub mod remove;
pub mod session;
pub mod system;
pub mod text;
pub mod view;
#[cfg(windows)]
pub mod window;
#[cfg(windows)]
pub mod windows;

/// Run Setup with the arguments of this process and return its exit code.
pub fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    return program::main();
    #[cfg(not(windows))]
    {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "REngine Setup runs on Windows only.");
        std::process::ExitCode::FAILURE
    }
}

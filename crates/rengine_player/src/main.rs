//! Standalone player for games exported from REngine.
//!
//! The program reads the `data` folder next to it, writes nothing and never connects to a
//! network. Launcher arguments of a store are ignored.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod check;
mod display;
mod screen;
mod text;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use rengine_game::{SimulationError, package::PackageError};
use rengine_render::{RenderError, wgpu};
use thiserror::Error;

/// Reasons to end the program with a message.
#[derive(Debug, Error)]
pub enum PlayerError {
    /// The game files cannot be used.
    #[error(transparent)]
    Package(#[from] PackageError),
    /// The rules stopped working.
    #[error(transparent)]
    Simulation(#[from] SimulationError),
    /// The program could not start a worker or find its own folder.
    #[error("startup failure: {0}")]
    Startup(#[from] std::io::Error),
    /// Could not start the native event loop.
    #[error("event loop failure: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    /// The platform failed to create a window.
    #[error("window creation failed: {0}")]
    Window(#[from] winit::error::OsError),
    /// No usable graphics device for this window.
    #[error("graphics adapter unavailable: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    /// Device initialization failed.
    #[error("GPU initialization failed: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// Failed to bind the native window.
    #[error("surface creation failed: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),
    /// The window and device share no supported format.
    #[error("the window has no compatible presentation format")]
    IncompatibleSurface,
    /// Acquisition failure that cannot be retried.
    #[error("presentation failed: {0}")]
    Surface(#[from] wgpu::SurfaceError),
    /// GPU validation or device error.
    #[error("GPU failure: {0}")]
    Gpu(#[from] wgpu::Error),
    /// A scene resource failed.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// A part of the program stopped in the middle of its work.
    #[error("unexpected stop")]
    Crashed,
}

/// Folder that holds this program and its data.
fn home() -> Result<PathBuf, PlayerError> {
    let program = std::env::current_exe()?;
    Ok(program.parent().unwrap_or(Path::new(".")).to_owned())
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let first = arguments.next().unwrap_or_default();
    if first == "--about" {
        return check::about();
    }
    if first == "--check" {
        let folder = arguments.next().map(PathBuf::from);
        return check::run(folder.map_or_else(home, Ok));
    }
    // Without a console nobody would see the reason of a crash.
    let result = std::panic::catch_unwind(|| home().and_then(app::run));
    match result.unwrap_or(Err(PlayerError::Crashed)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message = text::problem(&error);
            eprintln!("{message}");
            #[cfg(windows)]
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(app::program_name())
                .set_description(message)
                .show();
            ExitCode::FAILURE
        }
    }
}

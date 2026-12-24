//! Native desktop composition, local authoring and isolated playtests.

mod application;
mod bridge;
mod export;
mod frame;
mod graphics;
mod history;
mod interaction;
mod library;
mod projects;
mod room;
mod session;
mod skills;
mod starter;
mod startup;
mod studio;

use rengine_game::course as game;

pub use application::run;
pub use rengine_core::PROTOCOL_VERSION;
pub use rengine_ecs::FIXED_HZ;
pub use rengine_render::VIEWPORT_FORMAT;
pub use session::{EditorSession, PlaySession};
pub use startup::{Handle, PERSONAL, profile};

use rengine_render::RenderError;
use thiserror::Error;

/// Recoverable startup, frame and authoring failures.
#[derive(Debug, Error)]
pub enum EditorError {
    /// Failed to create the asynchronous worker pool.
    #[error("could not start the editor worker pool")]
    Worker(#[source] std::io::Error),
    /// Could not start the native event loop.
    #[error("event loop failure: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    /// The platform failed to create a window.
    #[error("window creation failed: {0}")]
    Window(#[from] winit::error::OsError),
    /// Neither a graphics card nor the processor could draw the window. Holds the reason of
    /// every attempt.
    #[error("no graphics device works: {0}")]
    Graphics(String),
    /// A viewport resource failed.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// Rejected change to an authored project.
    #[error(transparent)]
    Scene(#[from] rengine_core::SceneError),
    /// Asset storage failed.
    #[error(transparent)]
    Assets(#[from] rengine_assets::AssetError),
    /// The disposable simulation cannot continue.
    #[error(transparent)]
    Simulation(#[from] rengine_ecs::SimulationError),
}

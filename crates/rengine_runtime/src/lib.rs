//! Native desktop composition, local authoring and isolated playtests.

mod application;
mod frame;
mod game;
mod history;
mod interaction;
mod library;
mod projects;
mod session;
mod starter;
mod studio;

pub use application::run;
pub use rengine_core::PROTOCOL_VERSION;
pub use rengine_ecs::FIXED_HZ;
pub use rengine_render::VIEWPORT_FORMAT;
pub use session::{EditorSession, PlaySession};

use rengine_render::{RenderError, wgpu};
use thiserror::Error;

/// Recoverable startup, frame and authoring failures.
#[derive(Debug, Error)]
pub enum EditorError {
    /// Failed to create the asynchronous worker pool.
    #[error("could not start the editor worker pool")]
    Worker(#[source] std::io::Error),
    /// Platform resources for the graphics startup worker were unavailable.
    #[error("could not start graphics worker: {0}")]
    Startup(std::io::Error),
    /// Could not start the native event loop.
    #[error("event loop failure: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    /// The platform failed to create a window.
    #[error("window creation failed: {0}")]
    Window(#[from] winit::error::OsError),
    /// No usable graphics device for this surface.
    #[error("graphics adapter unavailable: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    /// Device initialization failed.
    #[error("GPU initialization failed: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// Failed to bind the native window.
    #[error("surface creation failed: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),
    /// The surface and device share no supported format.
    #[error("the window has no compatible presentation format")]
    IncompatibleSurface,
    /// Acquisition failure that cannot be retried.
    #[error("presentation failed: {0}")]
    Surface(#[from] wgpu::SurfaceError),
    /// GPU validation or device error.
    #[error("GPU failure: {0}")]
    Gpu(#[from] wgpu::Error),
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
    /// A required simulation resource is missing.
    #[error("playtest input is unavailable")]
    MissingInput,
}

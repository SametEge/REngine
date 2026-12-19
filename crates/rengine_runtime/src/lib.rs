//! Desktop composition boundary. Project and session state outlive individual windows.

use std::sync::Arc;

use rengine_ai::ProposalReceiver;
use rengine_assets::AssetPool;
use rengine_audio::ClipPool;
use rengine_collab::CollabTransport;
use rengine_core::ProjectSnapshot;
use rengine_ecs::Simulation;
use rengine_physics::PhysicsWorld;
use rengine_render::{Mesh, wgpu};
use rengine_ui::EditorUi;
use winit::window::Window;

pub use rengine_core::PROTOCOL_VERSION;
pub use rengine_ecs::FIXED_HZ;
pub use rengine_render::VIEWPORT_FORMAT;

/// Ownership boundary for a native surface. Dropping this state releases its GPU assets.
pub struct ActiveWindow {
    /// Window passed by shared ownership to surface creation.
    pub window: Arc<Window>,
    /// Surface with an owned window handle.
    pub surface: wgpu::Surface<'static>,
    /// GPU-backed assets recreated on device loss.
    pub meshes: AssetPool<Mesh>,
    /// Platform input and UI renderer.
    pub ui: EditorUi,
}

/// Window lifecycle is independent of Edit and Play mode.
pub enum WindowState {
    /// No live surface or platform window.
    Suspended,
    /// Created only from the native resume event.
    Active(Box<ActiveWindow>),
}

/// Runtime-only resources discarded together when a playtest stops.
pub struct PlaySession {
    /// Fixed-step ECS instantiated from an authored revision.
    pub simulation: Simulation,
    /// Physics storage for the simulation.
    pub physics: PhysicsWorld,
    /// Locally decoded clips.
    pub clips: ClipPool,
}

/// A single authoring project and its optional local services.
pub struct EditorSession {
    /// Committed scene, including updates received during Play.
    pub project: ProjectSnapshot,
    /// Absent in Edit mode.
    pub play: Option<PlaySession>,
    /// Absent for local-only projects.
    pub room: Option<Box<dyn CollabTransport>>,
    /// Pending response, polled without blocking the event loop.
    pub proposal: Option<ProposalReceiver>,
}

//! GPU resources shared between scene rendering and viewport composition.

use rengine_assets::Handle;
use rengine_core::{EntityUid, Transform};
pub use wgpu;

/// The off-screen color target sampled by egui.
pub const VIEWPORT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// GPU buffers for a triangle mesh with 32-bit indices.
pub struct Mesh {
    /// Vertex attributes.
    pub vertices: wgpu::Buffer,
    /// Triangle indices.
    pub indices: wgpu::Buffer,
    /// Number of valid indices in the buffer.
    pub index_count: u32,
}

/// One frame's render input, detached from the simulation world.
#[derive(Clone, Copy)]
pub struct MeshInstance {
    /// Stable selection target for picking.
    pub entity: EntityUid,
    /// Mesh in the renderer's asset pool.
    pub mesh: Handle<Mesh>,
    /// World pose for this frame.
    pub transform: Transform,
}

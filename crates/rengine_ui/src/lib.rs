//! Editor presentation state. GPU texture IDs and selections are local to this view.

use egui_wgpu::wgpu;
use rengine_core::EntityUid;

/// Native UI resources bound to one window and GPU device.
pub struct EditorUi {
    /// Input and platform output integration.
    pub input: egui_winit::State,
    /// Renderer that owns the texture registration.
    pub renderer: egui_wgpu::Renderer,
    /// Current local selection.
    pub selected: Option<EntityUid>,
}

impl EditorUi {
    /// Register the resolved Rgba8Unorm scene target for the central panel.
    /// The caller must free the returned ID when retiring the target.
    pub fn register_viewport(
        &mut self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
    ) -> egui::TextureId {
        self.renderer
            .register_native_texture(device, view, wgpu::FilterMode::Linear)
    }
}

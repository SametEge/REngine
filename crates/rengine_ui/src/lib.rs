//! Editor presentation state. GPU texture IDs and selections are local to this view.

mod assistant;
mod controls;
mod inspector;
mod panels;
mod project;
#[cfg(test)]
mod tests;

pub use assistant::{AssistantView, Request, Review};
pub use egui;
pub use egui_wgpu;
pub use egui_winit;
pub use panels::{Action, PanelModel, PanelOutput, Panels};

use egui_wgpu::wgpu;

/// Native UI resources bound to one window and GPU device.
pub struct EditorUi {
    /// Input and platform output integration.
    pub input: egui_winit::State,
    /// Renderer that owns the texture registration.
    pub renderer: egui_wgpu::Renderer,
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

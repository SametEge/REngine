//! Editor presentation state. GPU texture IDs and selections are local to this view.

pub mod accounts;
mod assistant;
pub mod connect;
mod controls;
pub mod export;
pub mod graphics;
pub mod hub;
mod locale;
mod preferences;
pub mod settings;
pub use preferences::ChatChoice;
pub use settings::{ProjectSettings, Settings, UserSettings, safe_model_id};
mod inspector;
mod panels;
mod project;
pub mod room;
pub mod skills;
/// Height shared by the file list and its native drop target.
pub fn file_height(h: f32) -> f32 {
    (h * 0.32).clamp(176., 310.)
}
#[cfg(test)]
mod tests;

pub use assistant::{AssistantView, Attachments, Meter, Request, Review};
pub use controls::{RED as DANGER, command_click};
pub use egui;
pub use egui_wgpu;
pub use egui_winit;
pub use locale::localize;
pub use panels::{
    Action, Host, MARKER, Notice, PanelModel, PanelOutput, Panels, drop_hint, marker,
};

use egui_wgpu::wgpu;

/// Transparent Kanat artwork shared by the editor header and native window.
pub fn app_icon() -> Option<image::RgbaImage> {
    image::load_from_memory_with_format(
        include_bytes!("../assets/kanat.png"),
        image::ImageFormat::Png,
    )
    .ok()
    .map(|image| image.into_rgba8())
}

/// Panels of one graphics device. The input state lives longer and belongs to the window.
pub struct EditorUi {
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

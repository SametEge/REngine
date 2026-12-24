//! The panels before a graphics device draws them.
//!
//! A driver needs a moment for its first picture, and many seconds while another program keeps
//! the card busy. Until then the processor paints the panels, so a person sees and uses them at
//! once. Only the scene has to wait.

/// Paints into the window until the first device takes it over. Windows does not give the
/// window back after that.
#[cfg(windows)]
pub(crate) struct Sketch {
    surface: softbuffer::Surface<winit::event_loop::OwnedDisplayHandle, Arc<Window>>,
    painter: Painter,
    canvas: Canvas,
}

/// Other systems show the panels with the first device.
#[cfg(not(windows))]
pub(crate) enum Sketch {}

#[cfg(windows)]
use {
    egui::{ClippedPrimitive, TexturesDelta},
    rengine_canvas::{Canvas, Painter},
    std::{num::NonZeroU32, sync::Arc},
    winit::{dpi::PhysicalSize, event_loop::ActiveEventLoop, window::Window},
};

#[cfg(windows)]
impl Sketch {
    /// None if the system does not let the processor paint this window.
    pub fn new(events: &ActiveEventLoop, window: &Arc<Window>) -> Option<Self> {
        let display = softbuffer::Context::new(events.owned_display_handle()).ok()?;
        Some(Self {
            surface: softbuffer::Surface::new(&display, Arc::clone(window)).ok()?,
            painter: Painter::default(),
            canvas: Canvas::default(),
        })
    }

    /// Paint a frame and show it. Images of a graphics device are left out.
    pub fn show(
        &mut self,
        size: PhysicalSize<u32>,
        panels: &[ClippedPrimitive],
        pixels_per_point: f32,
        images: &TexturesDelta,
    ) -> Result<(), softbuffer::SoftBufferError> {
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        self.canvas.reset(size.width as usize, size.height as usize);
        self.painter
            .paint(&mut self.canvas, images, panels, pixels_per_point);
        self.surface.resize(width, height)?;
        let mut buffer = self.surface.buffer_mut()?;
        for (to, from) in buffer.iter_mut().zip(&self.canvas.pixels) {
            *to = u32::from_be_bytes([0, from.r(), from.g(), from.b()]);
        }
        buffer.present()
    }
}

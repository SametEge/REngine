//! Graphics device of the game window.

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use rengine_core::Shape;
use rengine_render::{Instance, SceneRenderer, wgpu};
use winit::{dpi::PhysicalSize, window::Window};

use crate::{PlayerError, screen::Screen};

/// Draws the picture: the scene below, the score and the menu above.
struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: SceneRenderer,
    menu: egui_wgpu::Renderer,
    texture: egui::TextureId,
    size: [u32; 2],
    instances: Vec<Instance>,
}

impl Painter {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Result<Self, PlayerError> {
        let renderer = SceneRenderer::new(&device, 1, 1)?;
        let mut menu = egui_wgpu::Renderer::new(&device, format, Default::default());
        let texture =
            menu.register_native_texture(&device, renderer.view(), wgpu::FilterMode::Linear);
        Ok(Self {
            device,
            queue,
            renderer,
            menu,
            texture,
            size: [1, 1],
            instances: vec![],
        })
    }

    /// Give the scene as many pixels as the window has.
    fn fit(&mut self, size: [u32; 2]) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.renderer.resize(&self.device, size[0], size[1]);
        self.menu.update_egui_texture_from_wgpu_texture(
            &self.device,
            self.renderer.view(),
            wgpu::FilterMode::Linear,
            self.texture,
        );
    }

    /// Advance the game and draw it. Without a game yet, show that it is loading.
    fn paint(
        &mut self,
        context: &egui::Context,
        raw: egui::RawInput,
        game: Option<&mut Screen>,
        elapsed: Duration,
        target: &wgpu::TextureView,
    ) -> Result<egui::PlatformOutput, PlayerError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Game frame"),
            });
        let output = if let Some(screen) = game {
            let output = screen.frame(context, raw, self.texture, elapsed)?;
            screen.instances(&mut self.instances);
            let package = screen.package();
            self.renderer.set_lighting(package.scene.lighting());
            self.renderer
                .sync_models(&self.device, &self.queue, &package.models)?;
            self.renderer
                .sync_images(&self.device, &self.queue, &package.images);
            let player = screen.game().player();
            for (&id, model) in &package.models {
                let shown = || self.instances.iter().any(|i| i.shape == Shape::Mesh(id));
                if model.playable() && shown() {
                    let pose = player
                        .filter(|p| p.mesh == id)
                        .map(|p| p.animation)
                        .unwrap_or_default();
                    self.renderer.animate(&self.queue, id, pose)?;
                }
            }
            let aspect = self.size[0] as f32 / self.size[1] as f32;
            self.renderer.render(
                &self.device,
                &self.queue,
                &mut encoder,
                screen.view().view_projection(aspect),
                &self.instances,
                false,
            )?;
            output
        } else {
            context.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.centered_and_justified(|ui| ui.spinner());
                });
            })
        };
        let jobs = context.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.size,
            pixels_per_point: output.pixels_per_point,
        };
        for (id, image) in &output.textures_delta.set {
            self.menu
                .update_texture(&self.device, &self.queue, *id, image);
        }
        let commands =
            self.menu
                .update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Game picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.menu
                .render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        self.queue
            .submit(commands.into_iter().chain([encoder.finish()]));
        for id in &output.textures_delta.free {
            self.menu.free_texture(id);
        }
        Ok(output.platform_output)
    }
}

/// Device and pipelines, created on a worker because drivers can take seconds.
pub struct Gpu {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    painter: Painter,
    errors: mpsc::Receiver<wgpu::Error>,
}

impl Gpu {
    /// Choose the fastest device that can draw into the window.
    pub async fn new(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
    ) -> Result<Self, PlayerError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("REngine game"),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let (sender, errors) = mpsc::sync_channel(1);
        device.on_uncaptured_error(Arc::new(move |error| {
            let _ = sender.try_send(error);
        }));
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or(PlayerError::IncompatibleSurface)?;
        let formats = surface.get_capabilities(&adapter).formats;
        let plain = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ];
        if let Some(format) = formats.into_iter().find(|f| plain.contains(f)) {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        let painter = Painter::new(device, queue, config.format)?;
        if let Ok(error) = errors.try_recv() {
            return Err(error.into());
        }
        Ok(Self {
            surface,
            config,
            painter,
            errors,
        })
    }
}

/// The game window with its keyboard, mouse and picture.
pub struct Display {
    gpu: Gpu,
    /// Window events for the menu and the controls.
    pub input: egui_winit::State,
    drawable: bool,
    last: Instant,
}

impl Display {
    /// Connect a device to its window.
    pub fn new(window: &Window, gpu: Gpu) -> Self {
        let context = egui::Context::default();
        context.set_visuals(egui::Visuals::dark());
        // The game has its own size. Ctrl with plus or minus would push the menu off the window.
        context.options_mut(|options| options.zoom_with_keyboard = false);
        let limits = gpu.painter.device.limits();
        let input = egui_winit::State::new(
            context,
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(limits.max_texture_dimension_2d as usize),
        );
        let mut display = Self {
            gpu,
            input,
            drawable: false,
            last: Instant::now(),
        };
        display.resize(window.inner_size());
        display
    }

    /// The window has a size to draw into.
    pub fn drawable(&self) -> bool {
        self.drawable
    }

    /// Follow the size of the window.
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        let Gpu {
            surface,
            config,
            painter,
            ..
        } = &mut self.gpu;
        if self.drawable && (size.width, size.height) == (config.width, config.height) {
            return;
        }
        self.last = Instant::now();
        self.drawable = size.width > 0 && size.height > 0;
        if self.drawable {
            let max = painter.device.limits().max_texture_dimension_2d;
            config.width = size.width.min(max);
            config.height = size.height.min(max);
            surface.configure(&painter.device, config);
            painter.fit([config.width, config.height]);
        }
    }

    /// Advance the game and show it. Without a game yet, show that it is loading.
    pub fn draw(&mut self, window: &Window, game: Option<&mut Screen>) -> Result<(), PlayerError> {
        if let Ok(error) = self.gpu.errors.try_recv() {
            return Err(error.into());
        }
        let frame = match self.gpu.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Outdated) => {
                self.drawable = false;
                self.resize(window.inner_size());
                window.request_redraw();
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        // The window can receive the keyboard before this input state exists.
        let mut raw = self.input.take_egui_input(window);
        raw.focused = window.has_focus();
        let context = self.input.egui_ctx().clone();
        let target = frame.texture.create_view(&Default::default());
        let painter = &mut self.gpu.painter;
        let output = painter.paint(&context, raw, game, elapsed, &target)?;
        self.input.handle_platform_output(window, output);
        window.pre_present_notify();
        frame.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests;

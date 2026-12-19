use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use glam::Vec3;
use rengine_render::{Instance, SceneRenderer, wgpu};
use rengine_ui::{Action, EditorUi, PanelModel, Panels, egui_wgpu, egui_winit};
use winit::{dpi::PhysicalSize, window::Window};

use crate::{EditorError, EditorSession};

pub(super) struct Gpu {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: SceneRenderer,
    errors: mpsc::Receiver<wgpu::Error>,
}

impl Gpu {
    pub(super) async fn new(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
    ) -> Result<Self, EditorError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("REngine desktop"),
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
            .ok_or(EditorError::IncompatibleSurface)?;
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
        {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        let renderer = SceneRenderer::new(&device, 1, 1)?;
        if let Ok(error) = errors.try_recv() {
            return Err(error.into());
        }
        Ok(Self {
            surface,
            config,
            device,
            queue,
            renderer,
            errors,
        })
    }
}

pub(super) struct Frame {
    gpu: Gpu,
    pub(super) ui: EditorUi,
    texture: egui::TextureId,
    target: [u32; 2],
    instances: Vec<Instance>,
    drawable: bool,
    last: Instant,
}

impl Frame {
    pub(super) fn new(window: &Window, gpu: Gpu) -> Result<Self, EditorError> {
        let context = egui::Context::default();
        let mut ui = EditorUi {
            input: egui_winit::State::new(
                context,
                egui::ViewportId::ROOT,
                window,
                Some(window.scale_factor() as f32),
                window.theme(),
                Some(gpu.device.limits().max_texture_dimension_2d as usize),
            ),
            renderer: egui_wgpu::Renderer::new(&gpu.device, gpu.config.format, Default::default()),
        };
        let texture = ui.register_viewport(&gpu.device, gpu.renderer.view());
        let mut frame = Self {
            gpu,
            ui,
            texture,
            target: [1, 1],
            instances: Vec::new(),
            drawable: false,
            last: Instant::now(),
        };
        frame.resize(window.inner_size());
        if let Ok(error) = frame.gpu.errors.try_recv() {
            return Err(error.into());
        }
        Ok(frame)
    }

    pub(super) fn drawable(&self) -> bool {
        self.drawable
    }

    pub(super) fn reset_time(&mut self) {
        self.last = Instant::now();
    }

    pub(super) fn resize(&mut self, size: PhysicalSize<u32>) {
        if self.drawable
            && size.width == self.gpu.config.width
            && size.height == self.gpu.config.height
        {
            return;
        }
        self.reset_time();
        self.drawable = size.width > 0 && size.height > 0;
        if self.drawable {
            let max = self.gpu.device.limits().max_texture_dimension_2d;
            self.gpu.config.width = size.width.min(max);
            self.gpu.config.height = size.height.min(max);
            self.gpu
                .surface
                .configure(&self.gpu.device, &self.gpu.config);
        }
    }

    fn layout(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
        dt: Duration,
    ) -> egui::FullOutput {
        session.poll_studio();
        let raw = self.ui.input.take_egui_input(window);
        let context = self.ui.input.egui_ctx().clone();
        let mut size = egui::Vec2::splat(1.);
        let mut actions = Vec::new();
        let mut preview = None;
        let mut direction = Vec3::ZERO;
        let playing = session.play.is_some();
        let output = context.run(raw, |ctx| {
            let panel = panels.show(
                ctx,
                PanelModel {
                    project: session.visible_scene(),
                    selected: session.visible_selection(),
                    assistant: &session.studio.view,
                    history: session.history.available(),
                    playing,
                    texture: self.texture,
                    grid: session.grid,
                    status: session.message.as_deref(),
                },
            );
            if ctx.will_discard() {
                return;
            }
            size = panel.viewport.rect.size();
            actions = panel.actions;
            let interaction = session.camera.update(
                &panel.viewport,
                &session.project,
                session.selected,
                playing || session.studio.preview().is_some(),
                dt.as_secs_f32(),
            );
            actions.extend(interaction.actions);
            preview = interaction.preview;
            if playing
                && (panel.viewport.has_focus() || !ctx.wants_keyboard_input())
                && ctx.memory(|memory| memory.top_modal_layer().is_none())
            {
                ctx.input(|input| {
                    use egui::Key;
                    if input.key_pressed(Key::Escape) && !actions.contains(&Action::TogglePlay) {
                        actions.push(Action::TogglePlay);
                    }
                    let held = |key| {
                        u8::from(input.focused && (input.key_down(key) || input.key_pressed(key)))
                            as f32
                    };
                    direction = Vec3::new(
                        held(Key::ArrowRight) - held(Key::ArrowLeft),
                        0.,
                        held(Key::ArrowDown) - held(Key::ArrowUp),
                    );
                });
            }
        });
        if let Some(request) = panels.take_request() {
            session.request(request);
        }
        for action in actions {
            if let Err(error) = session.action(action) {
                session.message = Some(error.to_string());
            }
        }
        if let Err(error) = session.advance(dt, direction) {
            if session.play.is_some() {
                let _ = session.action(Action::TogglePlay);
            }
            session.message = Some(error.to_string());
        }
        session.extract(preview, &mut self.instances);
        let extent = [size.x, size.y].map(|points| {
            ((points * output.pixels_per_point).round() as u32)
                .clamp(1, self.gpu.device.limits().max_texture_dimension_2d)
        });
        if extent != self.target {
            self.target = extent;
            self.gpu
                .renderer
                .resize(&self.gpu.device, extent[0], extent[1]);
            self.ui.renderer.update_egui_texture_from_wgpu_texture(
                &self.gpu.device,
                self.gpu.renderer.view(),
                wgpu::FilterMode::Linear,
                self.texture,
            );
        }
        output
    }

    pub(super) fn draw(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
    ) -> Result<(), EditorError> {
        if let Ok(error) = self.gpu.errors.try_recv() {
            return Err(error.into());
        }
        let frame = match self.gpu.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Outdated) => {
                self.drawable = false;
                self.resize(window.inner_size());
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        let output = self.layout(window, session, panels, elapsed);
        self.ui
            .input
            .handle_platform_output(window, output.platform_output);
        let jobs = self
            .ui
            .input
            .egui_ctx()
            .tessellate(output.shapes, output.pixels_per_point);
        let gpu = &mut self.gpu;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gpu.config.width, gpu.config.height],
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Editor frame"),
            });
        let aspect = self.target[0] as f32 / self.target[1] as f32;
        gpu.renderer
            .set_lighting(session.visible_scene().lighting());
        gpu.renderer
            .sync_models(&gpu.device, &gpu.queue, &session.studio.models)?;
        gpu.renderer.render(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            session.camera.view_projection(aspect),
            &self.instances,
            session.grid,
        )?;
        for (id, image) in &output.textures_delta.set {
            self.ui
                .renderer
                .update_texture(&gpu.device, &gpu.queue, *id, image);
        }
        let commands =
            self.ui
                .renderer
                .update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Editor panels"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.ui
                .renderer
                .render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        gpu.queue
            .submit(commands.into_iter().chain([encoder.finish()]));
        window.pre_present_notify();
        frame.present();
        for id in &output.textures_delta.free {
            self.ui.renderer.free_texture(id);
        }
        Ok(())
    }
}

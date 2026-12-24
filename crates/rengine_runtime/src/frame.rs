use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use glam::Vec3;
use rengine_render::{Instance, SceneRenderer, wgpu};
use rengine_ui::{
    Action, EditorUi, Notice, PanelModel, Panels, egui::layers::ShapeIdx, egui_wgpu, egui_winit,
};
use winit::{dpi::PhysicalSize, window::Window};

use crate::{EditorError, EditorSession};

mod cargo;
use cargo::{Delivery, External};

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
        let raw = follow_focus(self.ui.input.take_egui_input(window), window.has_focus());
        // Windows sends no pointer events while another application drags a file.
        #[cfg(windows)]
        let native = External::read(&raw)
            .present()
            .then(|| {
                use device_query::{DeviceQuery, DeviceState};
                let (x, y) = DeviceState::new().get_mouse().coords;
                let origin = window.inner_position().ok()?;
                let scale = self.ui.input.egui_ctx().pixels_per_point();
                Some(egui::pos2(
                    (x - origin.x) as f32 / scale,
                    (y - origin.y) as f32 / scale,
                ))
            })
            .flatten();
        #[cfg(not(windows))]
        let native: Option<egui::Pos2> = None;
        let (output, viewport) = editor_pass(
            session,
            panels,
            dt,
            self.ui.input.egui_ctx(),
            self.texture,
            (raw, native),
            &mut self.instances,
        );
        let extent = [viewport.width(), viewport.height()].map(|points| {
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
        gpu.renderer
            .sync_images(&gpu.device, &gpu.queue, &session.library.images);
        let player = session.player_pose();
        for (&id, model) in &session.studio.models {
            if model.playable()
                && self
                    .instances
                    .iter()
                    .any(|i| i.shape == rengine_core::Shape::Mesh(id))
            {
                let pose = player
                    .filter(|(mesh, _)| *mesh == id)
                    .map(|(_, p)| p)
                    .unwrap_or_default();
                gpu.renderer.animate(&gpu.queue, id, pose)?;
            }
        }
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

/// The window usually receives the focus while the graphics device is still starting, or
/// before a lost surface is rebuilt. That event never reaches the new egui input state,
/// which starts without the focus, so take it from the window in every frame.
fn follow_focus(mut raw: egui::RawInput, focused: bool) -> egui::RawInput {
    raw.focused = focused;
    raw
}

/// Production event pass, separable from the native surface for input regressions.
fn editor_pass(
    session: &mut EditorSession,
    panels: &mut Panels,
    dt: Duration,
    context: &egui::Context,
    texture_id: egui::TextureId,
    (raw, native): (egui::RawInput, Option<egui::Pos2>),
    instances: &mut Vec<Instance>,
) -> (egui::FullOutput, egui::Rect) {
    session.poll_import();
    session.sync_files();
    session.poll_studio();
    session.poll_export(panels);
    panels.sync_preferences(&session.studio.view.settings);
    if let Some(prompt) = session.studio.unsent.take() {
        panels.restore_prompt(prompt);
    }
    let (draft, attachments) = panels.context_input();
    session.refresh_context(draft, attachments);
    let external = External::read(&raw);
    let mut delivery = None;
    let mut size = egui::Rect::ZERO;
    let mut actions = Vec::new();
    let mut preview = None;
    let mut direction = Vec3::ZERO;
    let playing = session.play.is_some();
    let character = session.player_pose().is_some() || session.round().is_some();
    let mut run = false;
    let mut jump = false;
    // Captured mouse movement belongs exclusively to the scene camera. A click
    // returns the pointer without activating the control under the hidden cursor.
    let mut raw = raw;
    let mut release_click = false;
    if session.camera.fly {
        raw.events.retain(|event| match event {
            egui::Event::PointerButton {
                button, pressed, ..
            } => {
                release_click |= *pressed && *button == egui::PointerButton::Primary;
                false
            }
            egui::Event::PointerMoved(_) | egui::Event::MouseWheel { .. } => false,
            _ => true,
        });
        raw.events.push(egui::Event::PointerGone);
    }
    let mut output = context.run(raw, |ctx| {
        let panel = panels.show(
            ctx,
            PanelModel {
                home: &session.files.view,
                project: session.visible_scene(),
                selected: session.visible_selection(),
                assistant: &session.studio.view,
                history: session.history.available(),
                playing,
                texture: texture_id,
                grid: session.grid,
                status: session.message.as_ref(),
            },
        );
        if ctx.will_discard() {
            return;
        }
        let view = panel.viewport.rect;
        delivery = cargo::deliver(ctx, session, view, &external, native);
        if session.files.view.screen != rengine_ui::hub::Screen::Editor {
            return;
        }
        size = view;
        actions = panel.actions;
        let was_flying = session.camera.fly;
        if was_flying
            && (release_click
                || external.present()
                || !ctx.input(|i| i.focused)
                || ctx.wants_keyboard_input() && !panel.viewport.has_focus()
                || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || ctx.memory(|m| m.top_modal_layer().is_some()))
        {
            session.camera.fly = false;
        }
        if playing
            && !was_flying
            && panel.viewport.clicked()
            && let Some(pos) = panel.viewport.interact_pointer_pos()
        {
            let hit = session.play_pick(panel.viewport.rect, pos);
            actions.push(Action::Select(hit));
            if panel.viewport.double_clicked()
                && let Some(id) = hit
            {
                actions.push(Action::Focus(id));
            }
        }
        if !playing
            && !was_flying
            && panel.viewport.secondary_clicked()
            && let Some(pos) = panel.viewport.interact_pointer_pos()
        {
            let hit = session.camera.surface(view, pos, &session.project);
            session.menu_point = hit.map(|(_, point)| point);
            let id = session
                .camera
                .marker_at(view, pos, &session.project)
                .or_else(|| hit.and_then(|(id, _)| id));
            // The menu of a selected object acts on the whole selection.
            actions.push(match id {
                Some(id) if session.files.view.extra.contains(&id) => Action::Extend(id),
                Some(id) if session.selected == Some(id) => Action::Extend(id),
                id => Action::Select(id),
            });
        } else if !panel.viewport.context_menu_opened()
            && !actions.iter().any(|a| {
                matches!(
                    a,
                    Action::Spawn(_)
                        | Action::Create(_)
                        | Action::AddPickup
                        | Action::Place(_)
                        | Action::Paste
                )
            })
        {
            session.menu_point = None;
        }
        let layer = panel.viewport.layer_id;
        let painted = || ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
        let first = painted();
        let interaction = if was_flying && !session.camera.fly {
            Default::default()
        } else {
            session.camera.update(
                &panel.viewport,
                &session.project,
                (session.selected, &session.files.view.extra),
                playing || session.studio.preview().is_some(),
                if character && !was_flying {
                    0.
                } else {
                    dt.as_secs_f32()
                },
            )
        };
        actions.extend(interaction.actions);
        preview = interaction.preview;
        let handles = painted();
        if !playing {
            // The released drag is applied after this pass, but this image already shows it.
            let released = actions.iter().rev().find_map(|action| match action {
                Action::Transform(id, transform) => Some((*id, *transform)),
                _ => None,
            });
            let painter = ctx.layer_painter(layer).with_clip_rect(view);
            session.draw_markers(&painter, view, preview.or(released));
        }
        if let Some(place) = panel.overlay {
            ctx.graphics_mut(|g| {
                let list = g.entry(layer);
                let mut shapes = vec![];
                // Handles stay above the symbols, and both stay below the toolbar.
                for index in (handles..list.next_idx().0).chain(first..handles) {
                    list.mutate_shape(ShapeIdx(index), |s| {
                        shapes.push(std::mem::replace(&mut s.shape, egui::Shape::Noop));
                    });
                }
                list.set(place, view, egui::Shape::Vec(shapes));
            });
        }
        if playing
            && !was_flying
            && !actions.contains(&Action::Fly)
            && (panel.viewport.has_focus() || !ctx.wants_keyboard_input())
            && ctx.memory(|memory| memory.top_modal_layer().is_none())
        {
            if let Some(feet) = session.round().map(|r| r.feet)
                && !panel.viewport.double_clicked()
                && let Some(point) = session.camera.ground_target(&panel.viewport, feet)
            {
                session.navigate_to(point);
            }
            ctx.input(|input| {
                use egui::Key;
                if input.focused
                    && !input.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key {
                                key: Key::Escape,
                                repeat: true,
                                ..
                            }
                        )
                    })
                    && input.key_pressed(Key::Escape)
                    && !actions.contains(&Action::TogglePlay)
                {
                    actions.push(Action::TogglePlay);
                }
                let held = |key| {
                    u8::from(input.focused && (input.key_down(key) || input.key_pressed(key)))
                        as f32
                };
                if character {
                    let (forward, left) = if session.project.alternate_keys() {
                        (Key::Z, Key::Q)
                    } else {
                        (Key::W, Key::A)
                    };
                    run = input.modifiers.shift;
                    jump = input.focused && input.key_pressed(Key::Space);
                    direction = Vec3::new(
                        held(Key::ArrowRight).max(held(Key::D))
                            - held(Key::ArrowLeft).max(held(left)),
                        0.,
                        held(Key::ArrowDown).max(held(Key::S))
                            - held(Key::ArrowUp).max(held(forward)),
                    );
                    return;
                }
                direction = Vec3::new(
                    held(Key::ArrowRight) - held(Key::ArrowLeft),
                    0.,
                    held(Key::ArrowDown) - held(Key::ArrowUp),
                );
            });
        }
    });
    match delivery {
        Some(Delivery::Import(paths, target)) => {
            session.message = None;
            for path in paths {
                session.begin_import(Some(path), target, None);
            }
        }
        Some(Delivery::Use(id, target)) => session.use_resource(id, target),
        Some(Delivery::Refused(reason))
            if session.files.view.screen != rengine_ui::hub::Screen::Editor =>
        {
            session.files.view.notice = Some(reason.into());
        }
        Some(Delivery::Refused(reason)) => session.message = Some(Notice::error(reason)),
        None => {}
    }
    if let Some(command) = panels.take_project_command() {
        session.project_command(command, panels);
        actions.clear();
        preview = None;
    }
    if let Some(command) = panels.take_export_command() {
        session.export_command(command);
    }
    if let Some(request) = panels.take_request() {
        let draft = match &request {
            rengine_ui::Request::Ask(prompt, _) => Some(prompt.clone()),
            _ => None,
        };
        let applied = session.local_review && matches!(request, rengine_ui::Request::Accept);
        session.request(request);
        session.local_review &= session.studio.preview().is_some();
        if applied && !session.studio.view.error {
            panels.finish_draft();
        }
        if session.studio.view.error
            && let Some(prompt) = draft
        {
            panels.restore_prompt(prompt);
        }
    }
    for action in actions {
        if let Err(error) = session.action(action) {
            session.message = Some(Notice::error(error.to_string()));
        }
    }
    if session.files.view.screen != rengine_ui::hub::Screen::Editor || !context.input(|i| i.focused)
    {
        session.camera.fly = false;
    }
    if session.camera.fly {
        output.platform_output.cursor_icon = egui::CursorIcon::None;
    }
    session.player_input(run, jump);
    if let Err(error) = session.advance(dt, direction) {
        if session.play.is_some() {
            let _ = session.action(Action::TogglePlay);
        }
        session.message = Some(Notice::error(error.to_string()));
    }
    session.extract(preview, instances);
    session.dragged = preview;

    (output, size)
}

#[cfg(test)]
mod tests;

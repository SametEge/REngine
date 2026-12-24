use std::time::{Duration, Instant};

use glam::Vec3;
use rengine_render::{
    Instance,
    gpu::{Fault, Next},
};
use rengine_ui::{
    Action, Notice, PanelModel, Panels, egui::layers::ShapeIdx, egui_winit, graphics::Command,
    hub::Screen as Page,
};
use winit::{dpi::PhysicalSize, window::Window};

use crate::{
    EditorSession,
    graphics::{self, Content, Graphics, Images, Retired, Screen, Shown, Sketch},
};

mod cargo;
use cargo::{Delivery, External};

/// The processor paints fewer frames than a device. It has to open that device as well.
#[cfg(windows)]
const STEP: Duration = Duration::from_millis(40);
/// Stands for the scene until a device draws it.
#[cfg(windows)]
const NO_SCENE: egui::TextureId = egui::TextureId::User(u64::MAX);

/// What the window keeps while graphics devices come and go.
pub(super) struct Frame {
    /// None while no device draws.
    screen: Option<Screen>,
    /// Another device waits for the window, so this one draws nothing more.
    leaving: bool,
    /// Paints the panels until the first device has shown a picture.
    sketch: Option<Sketch>,
    /// Time between two frames that the painter needs, whatever the limit says.
    pause: Duration,
    /// Size of the window that the device does not know yet.
    wanted: Option<PhysicalSize<u32>>,
    pub(super) input: egui_winit::State,
    images: Images,
    instances: Vec<Instance>,
    drawable: bool,
    last: Instant,
}

/// One pass of the panels, ready for whatever paints it.
struct Pass {
    panels: Vec<egui::ClippedPrimitive>,
    images: egui::TexturesDelta,
    pixels_per_point: f32,
    /// Pixels of the viewport.
    extent: [u32; 2],
}

impl Frame {
    pub(super) fn new(window: &Window, sketch: Option<Sketch>) -> Self {
        let size = window.inner_size();
        let scale = window.scale_factor() as f32;
        let root = egui::ViewportId::ROOT;
        let context = egui::Context::default();
        Self {
            screen: None,
            leaving: false,
            sketch,
            pause: Duration::ZERO,
            wanted: None,
            input: egui_winit::State::new(context, root, window, Some(scale), window.theme(), None),
            images: Images::default(),
            instances: Vec::new(),
            drawable: size.width > 0 && size.height > 0,
            last: Instant::now(),
        }
    }

    /// Whether anything can paint into the window.
    pub(super) fn shows(&self) -> bool {
        self.screen.is_some() || self.sketch.is_some()
    }

    pub(super) fn drawable(&self) -> bool {
        self.drawable && self.shows()
    }

    /// Time that has to pass between two frames.
    pub(super) fn pause(&self) -> Duration {
        self.pause
    }

    pub(super) fn reset_time(&mut self) {
        self.last = Instant::now();
    }

    /// Let another device draw into the window. Returns what is left of the previous one.
    pub(super) fn attach(
        &mut self,
        window: &Window,
        mut screen: Screen,
    ) -> (Option<Retired>, Result<(), Fault>) {
        self.rest();
        let previous = self.detach();
        let size = window.inner_size();
        let attached = screen.attach(size, &self.images);
        self.drawable = size.width > 0 && size.height > 0;
        self.input.set_max_texture_side(screen.longest_side());
        self.screen = Some(screen);
        (self.pause, self.wanted) = (Duration::ZERO, None);
        self.reset_time();
        (previous, attached)
    }

    /// Do not collect input for a picture that is still to come.
    pub(super) fn rest(&mut self) {
        if !self.shows() {
            forget_presses(&mut self.input.egui_input_mut().events);
        }
    }

    /// End the device. The window, the panels and the project stay as they are.
    pub(super) fn detach(&mut self) -> Option<Retired> {
        self.leave().map(Screen::retire)
    }

    /// Take the device out as it is. Ending it can take longer than anybody wants to wait.
    pub(super) fn leave(&mut self) -> Option<Screen> {
        self.leaving = false;
        self.screen.take()
    }

    /// Draw nothing more with this device. Returns whether its last pictures are finished, so
    /// that another device can take the window.
    pub(super) fn yields(&mut self) -> bool {
        self.leaving = self.screen.is_some();
        self.screen.as_mut().is_none_or(Screen::rests)
    }

    /// Nobody waits for the window any more.
    pub(super) fn stays(&mut self) {
        self.leaving = false;
    }

    pub(super) fn resize(&mut self, size: PhysicalSize<u32>) {
        let visible = size.width > 0 && size.height > 0;
        let before = std::mem::replace(&mut self.drawable, visible);
        let known =
            (self.screen.as_ref()).is_none_or(|screen| screen.size() == [size.width, size.height]);
        if before && known {
            self.wanted = None;
            return;
        }
        self.last = Instant::now();
        if visible {
            // The next frame tells the device, as soon as that does not have to wait for it.
            self.wanted = Some(size);
        }
    }

    fn layout(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
        dt: Duration,
        texture: egui::TextureId,
    ) -> (egui::FullOutput, [u32; 2]) {
        let raw = follow_focus(self.input.take_egui_input(window), window.has_focus());
        // Windows sends no pointer events while another application drags a file.
        #[cfg(windows)]
        let native = External::read(&raw)
            .present()
            .then(|| {
                use device_query::{DeviceQuery, DeviceState};
                let (x, y) = DeviceState::new().get_mouse().coords;
                let origin = window.inner_position().ok()?;
                let scale = self.input.egui_ctx().pixels_per_point();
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
            self.input.egui_ctx(),
            texture,
            (raw, native),
            &mut self.instances,
        );
        let extent = [viewport.width(), viewport.height()]
            .map(|points| ((points * output.pixels_per_point).round() as u32).max(1));
        (output, extent)
    }

    /// Let the panels work once. Nothing in here needs a device, so no fault can lose an image or
    /// a change of the session.
    fn pass(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
        graphics: &mut Graphics,
        now: Instant,
        texture: egui::TextureId,
    ) -> Pass {
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        present_settings(session, graphics, now);
        let (output, extent) = self.layout(window, session, panels, elapsed, texture);
        if let Some(command) = panels.take_graphics_command() {
            obey(command, session, graphics);
        }
        self.images.store(&output.textures_delta);
        self.images.free(&output.textures_delta);
        self.input
            .handle_platform_output(window, output.platform_output);
        let context = self.input.egui_ctx();
        Pass {
            panels: context.tessellate(output.shapes, output.pixels_per_point),
            images: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
            extent,
        }
    }

    /// Show the panels while the first device still opens. Only the scene is missing.
    #[cfg(windows)]
    fn paint(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
        graphics: &mut Graphics,
    ) {
        let now = Instant::now();
        let pass = self.pass(window, session, panels, graphics, now, NO_SCENE);
        let (size, scale) = (window.inner_size(), pass.pixels_per_point);
        if let Some(sketch) = &mut self.sketch
            && (sketch.show(size, &pass.panels, scale, &pass.images)).is_err()
        {
            // From now on the window waits for the device, as on other systems.
            self.sketch = None;
        }
        self.pause = STEP.max(now.elapsed() * 2);
    }

    /// Draw a frame that was due at `due`. A fault means that the device has to be replaced.
    pub(super) fn draw(
        &mut self,
        window: &Window,
        session: &mut EditorSession,
        panels: &mut Panels,
        graphics: &mut Graphics,
        due: Instant,
    ) -> Result<(), Fault> {
        #[cfg(windows)]
        if self.screen.is_none() && self.sketch.is_some() {
            self.paint(window, session, panels, graphics);
            return Ok(());
        }
        let Some(screen) = &mut self.screen else {
            return Ok(());
        };
        // Waiting inside the driver would keep the window from its events, and nobody could even
        // close it.
        if self.leaving || !screen.keeps_up() {
            return Ok(());
        }
        if let Some(size) = self.wanted {
            if !screen.rests() {
                return Ok(());
            }
            self.wanted = None;
            screen.resize(size)?;
        }
        let start = Instant::now();
        let picture = match screen.acquire(graphics.settings().vsync)? {
            Next::Draw(picture) => picture,
            Next::Reconfigure => {
                self.drawable = false;
                self.resize(window.inner_size());
                return Ok(());
            }
            Next::Skip => return Ok(()),
        };
        let texture = screen.texture();
        let now = Instant::now();
        let pass = self.pass(window, session, panels, graphics, now, texture);
        let content = Content {
            session,
            instances: &self.instances,
            plain: graphics.plain(),
            extent: pass.extent,
            panels: &pass.panels,
            pixels_per_point: pass.pixels_per_point,
            images: &pass.images,
            quality: graphics.quality(),
        };
        let Some(screen) = &mut self.screen else {
            return Ok(());
        };
        let drawn = screen.show(window, picture, &content)?;
        // The window belongs to the device now.
        self.sketch = None;
        let end = Instant::now();
        let [inner, outer] = screen.pixels();
        graphics.drawn_with(screen.quality());
        let shown = Shown {
            due,
            start,
            end,
            processor: drawn.submitted.saturating_duration_since(now),
            work: screen.timing().map(graphics::work),
            inner,
            outer,
        };
        graphics.shown(&shown, screen.allocated());
        if let Err(error) = drawn.scene {
            // The panels still work, so the person can undo or save.
            session.message = Some(Notice::error(error.to_string()));
        }
        Ok(())
    }
}

/// Tell the panels about the graphics and, once, what a person has to know about them.
fn present_settings(session: &mut EditorSession, graphics: &mut Graphics, now: Instant) {
    let view = &mut session.files.view;
    view.graphics = graphics.view(now);
    if let Some(notice) = graphics.take_message() {
        if view.screen != Page::Editor && view.notice.is_none() {
            view.notice = Some(notice.text.to_string());
        }
        session.message = Some(notice);
    }
}

/// Pass on what a person chose. The search for cards starts on its own.
fn obey(command: Command, session: &mut EditorSession, graphics: &mut Graphics) {
    if command != Command::Search {
        // What was said about the card before does not hold any more.
        session.message = None;
    }
    graphics.command(command);
}

/// Without a picture nobody can see what a click or a key would do. Releases stay, so that no
/// key is held down for ever.
fn forget_presses(events: &mut Vec<egui::Event>) {
    use egui::{Event, ImeEvent};
    events.retain(|event| {
        matches!(
            event,
            Event::Key { pressed: false, .. }
                | Event::PointerButton { pressed: false, .. }
                | Event::PointerGone
                | Event::WindowFocused(_)
                | Event::Ime(ImeEvent::Enabled | ImeEvent::Disabled)
        )
    });
}

/// The window usually receives the focus while no graphics device draws yet. An event about it
/// can end in a frame that nobody ever sees, so take the state from the window every time.
fn follow_focus(mut raw: egui::RawInput, focused: bool) -> egui::RawInput {
    raw.focused = focused;
    raw
}

/// Production event pass, separable from the native surface for input regressions.
pub(super) fn editor_pass(
    session: &mut EditorSession,
    panels: &mut Panels,
    dt: Duration,
    context: &egui::Context,
    texture_id: egui::TextureId,
    (raw, native): (egui::RawInput, Option<egui::Pos2>),
    instances: &mut Vec<Instance>,
) -> (egui::FullOutput, egui::Rect) {
    session.poll_room(dt.as_secs_f32());
    session.settle_panels(panels);
    session.poll_import();
    session.sync_files();
    session.poll_studio();
    session.poll_export(panels);
    session.poll_skills();
    session.show_skills(panels.skill_drop().is_some());
    if raw.focused && !context.input(|i| i.focused) {
        session.refresh_skills();
    }
    session.poll_bridge(panels);
    panels.sync_preferences(&session.studio.view.settings);
    if let Some(prompt) = session.studio.unsent.take() {
        panels.restore_prompt(prompt);
    }
    let (draft, attachments) = panels.context_input();
    session.refresh_context(draft, attachments);
    let mut external = External::read(&raw);
    external.look(session, panels.skill_drop());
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
                history: (session.room.history()).unwrap_or(session.history.available()),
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
            session.draw_room(&painter, view, panel.viewport.hover_pos());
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
        Some(Delivery::Import(..) | Delivery::Use(..)) if session.room.view_only() => {
            session.message = Some(Notice::error(crate::room::VIEWER));
        }
        Some(Delivery::Import(paths, target)) => {
            session.message = None;
            for path in paths {
                session.begin_import(Some(path), target, None);
            }
        }
        Some(Delivery::Use(id, target)) => session.use_resource(id, target),
        Some(Delivery::Skill(path)) => {
            session.message = None;
            panels.open_skills();
            session.check_package(path);
        }
        Some(Delivery::Refused(reason))
            if session.files.view.screen != rengine_ui::hub::Screen::Editor =>
        {
            session.files.view.notice = Some(reason.into());
        }
        // The status line lies behind the open window.
        Some(Delivery::Refused(reason)) if panels.skill_drop().is_some() => {
            session.files.view.skills.notice = Some(Notice::error(reason));
        }
        Some(Delivery::Refused(reason)) => session.message = Some(Notice::error(reason)),
        None => {}
    }
    if let Some(command) = panels.take_project_command() {
        session.project_command(command, panels);
        actions.clear();
        preview = None;
    }
    if let Some(command) = panels.take_room_command() {
        session.room_command(command);
        if session.settle_panels(panels) {
            actions.clear();
            preview = None;
        }
    }
    if let Some(command) = panels.take_export_command() {
        session.export_command(command);
    }
    if let Some(command) = panels.take_skill_command() {
        session.skill_command(command);
    }
    if let Some(command) = panels.take_connect_command() {
        session.connect_command(command);
    }
    session.proposal_drawn();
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
    session.sync_room(preview);
    session.extract(preview, instances);
    session.dragged = preview;

    (output, size)
}

#[cfg(test)]
mod tests;

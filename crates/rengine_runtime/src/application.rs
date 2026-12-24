//! Native surface lifetime. Only the event loop owns the live window.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_ui::{Notice, Panels};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{UserAttentionType, Window, WindowId},
};

use crate::{
    EditorError, EditorSession,
    frame::Frame,
    graphics::{Graphics, Sketch, pace, start},
    startup::{Arrival, Handle},
};

mod capture;
mod devices;
use capture::{Capture, Motion, Pointer};

/// Keep drawing briefly after input so that hover and drop feedback can settle
/// while another application owns the keyboard.
const LINGER: Duration = Duration::from_millis(400);
/// Refresh interval for remote work in a background window.
const BACKGROUND: Duration = Duration::from_millis(100);

/// When to draw again without another input event.
fn next_draw(next_frame: Instant, animated: bool, waiting: bool) -> Option<Instant> {
    if animated {
        Some(next_frame)
    } else {
        waiting.then(|| next_frame + BACKGROUND)
    }
}

enum WindowState {
    Suspended,
    Active {
        window: Arc<Window>,
        frame: Box<Frame>,
        occluded: bool,
    },
}

/// Everything that other threads tell the window.
pub(super) enum UserEvent {
    /// A graphics worker has news.
    Graphics(start::Event),
    /// A later start, or the project named at the first one.
    Arrive(Arrival),
    /// An external program asked something. It gets its answer also from a hidden window.
    Bridge,
}

struct Desktop {
    capture: Capture<Window>,
    motion: Motion<DeviceId>,
    pointer: Pointer,
    state: WindowState,
    session: EditorSession,
    panels: Panels,
    graphics: Graphics,
    watch: devices::Watch,
    proxy: EventLoopProxy<UserEvent>,
    error: Option<EditorError>,
    title: String,
    next_frame: Instant,
    awake_until: Instant,
}

impl Desktop {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), EditorError> {
        let mut attributes = Window::default_attributes()
            .with_title("REngine")
            .with_theme(Some(winit::window::Theme::Dark))
            .with_inner_size(LogicalSize::new(1360., 800.))
            .with_min_inner_size(LogicalSize::new(900., 540.))
            // It appears with its first picture.
            .with_visible(false);
        #[cfg(target_os = "windows")]
        {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            let scale = events.primary_monitor().map_or(1., |m| m.scale_factor());
            let icon = |size: f64| {
                let pixels = LogicalSize::new(size, size).to_physical(scale);
                winit::window::Icon::from_resource(1, Some(pixels)).ok()
            };
            attributes = attributes
                .with_window_icon(icon(16.))
                .with_taskbar_icon(icon(32.));
        }
        #[cfg(not(target_os = "windows"))]
        if let Some(image) = rengine_ui::app_icon() {
            let (width, height) = image.dimensions();
            let icon = winit::window::Icon::from_rgba(image.into_raw(), width, height);
            attributes = attributes.with_window_icon(icon.ok());
        }
        if let Some(monitor) = events.primary_monitor() {
            let scale = monitor.scale_factor();
            let screen = monitor.size().to_logical::<f64>(scale);
            let size = LogicalSize::new(
                (screen.width * 0.89).clamp(900., 1560.),
                (screen.height * 0.85).clamp(540., 970.),
            );
            // Center the editor and leave extra room below for desktop task bars.
            let origin = monitor.position();
            let position = PhysicalPosition::new(
                origin.x + ((screen.width - size.width).max(0.) * scale * 0.5) as i32,
                origin.y + ((screen.height - size.height).max(0.) * scale * 0.25) as i32,
            );
            attributes = attributes.with_inner_size(size).with_position(position);
        }
        let window = Arc::new(events.create_window(attributes)?);
        #[cfg(windows)]
        {
            self.session.window = Some(window.clone());
        }
        #[cfg(windows)]
        let sketch = Sketch::new(events, &window);
        #[cfg(not(windows))]
        let sketch: Option<Sketch> = None;
        let mut frame = Box::new(Frame::new(&window, sketch));
        self.graphics.painted(frame.shows());
        self.graphics.begin();
        // The driver loads on its own thread while this one paints the panels.
        self.open_devices(events, None);
        let _ = frame.draw(
            &window,
            &mut self.session,
            &mut self.panels,
            &mut self.graphics,
            Instant::now(),
        );
        window.set_visible(true);
        window.request_redraw();
        self.state = WindowState::Active {
            frame,
            window,
            occluded: false,
        };
        Ok(())
    }

    /// Answer another start first, because a large project takes longer to load.
    fn arrive(&mut self, arrival: Arrival) {
        let window = match &self.state {
            WindowState::Active { window, .. } => Some(window),
            WindowState::Suspended => None,
        };
        if let Some(shown) = arrival.shown {
            if let Some(window) = window {
                window.set_minimized(false);
                window.focus_window();
                // Windows may keep the focus where it is. The taskbar shows the place then.
                window.request_user_attention(Some(UserAttentionType::Informational));
            }
            let _ = shown.send(());
        }
        if let Some(project) = arrival.project {
            self.session.open_outside(&project, &mut self.panels);
        }
        if let Some(window) = window {
            self.awake_until = Instant::now() + LINGER;
            window.request_redraw();
        }
    }

    fn fail(&mut self, events: &ActiveEventLoop, error: EditorError) {
        self.capture.release();
        self.error = Some(error);
        events.exit();
    }
}

impl ApplicationHandler<UserEvent> for Desktop {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if matches!(self.state, WindowState::Suspended)
            && let Err(error) = self.open(events)
        {
            self.fail(events, error);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        let DeviceEvent::MouseMotion { delta } = event else {
            return;
        };
        if !self.capture.active() {
            self.motion.clear();
            return;
        }
        if let WindowState::Active {
            window,
            frame,
            occluded: false,
        } = &mut self.state
            && window.has_focus()
            && let Some(delta) = self.motion.relative(device, delta, || {
                window
                    .current_monitor()
                    .map_or((1920., 1080.), |m| m.size().into())
            })
        {
            frame.input.on_mouse_motion(delta);
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.capture.release();
        self.session.camera.fly = false;
        #[cfg(windows)]
        {
            self.session.window = None;
        }
        self.graphics.end();
        self.state = WindowState::Suspended;
        events.set_control_flow(ControlFlow::Wait);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Graphics(event) => self.receive(events, event),
            UserEvent::Arrive(arrival) => self.arrive(arrival),
            UserEvent::Bridge => {
                if self.session.poll_bridge(&mut self.panels)
                    && let WindowState::Active { window, .. } = &self.state
                {
                    self.awake_until = Instant::now() + LINGER;
                    window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let WindowState::Active {
            window,
            frame,
            occluded,
        } = &mut self.state
        else {
            return;
        };
        if window.id() != id {
            return;
        }
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Occluded(true)
                | WindowEvent::CloseRequested
                | WindowEvent::Destroyed
                | WindowEvent::HoveredFile(_)
                | WindowEvent::DroppedFile(_)
        ) || matches!(&event,WindowEvent::Resized(size) if size.width==0||size.height==0)
        {
            // Focus loss or minimization need not be followed by another frame.
            self.session.camera.fly = false;
            self.capture.release();
        }
        // These transitions must run even during setup or when a widget owns keyboard focus.
        match event {
            // Without a picture nobody could answer the question about unsaved work.
            WindowEvent::CloseRequested if !frame.shows() => {
                if self.close_blind() {
                    events.exit();
                }
                return;
            }
            WindowEvent::CloseRequested if !self.session.request_exit() => {
                window.request_redraw();
                return;
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                events.exit();
                return;
            }
            WindowEvent::Occluded(value) => *occluded = value,
            // Without the focus Ctrl+Z would still undo the last file operation in Explorer.
            WindowEvent::DroppedFile(_) => window.focus_window(),
            _ => {}
        }
        if let Some(moved) = self.pointer.missing_move(&event) {
            let _ = frame.input.on_window_event(window, &moved);
        }
        let response = frame.input.on_window_event(window, &event);
        match event {
            WindowEvent::Resized(size) => frame.resize(size),
            WindowEvent::ScaleFactorChanged { .. } => frame.resize(window.inner_size()),
            WindowEvent::Occluded(false) => frame.reset_time(),
            WindowEvent::RedrawRequested if !*occluded && frame.drawable() => {
                let (due, start) = (self.next_frame, Instant::now());
                let (session, panels) = (&mut self.session, &mut self.panels);
                match frame.draw(window, session, panels, &mut self.graphics, due) {
                    Ok(()) => {
                        let wanted = self.session.camera.fly
                            && window.has_focus()
                            && self.session.files.view.screen == rengine_ui::hub::Screen::Editor;
                        if !wanted {
                            self.capture.release();
                            self.session.camera.fly = false;
                        } else if !self.capture.acquire(window) {
                            self.session.camera.fly = false;
                            self.session.message =
                                Some(Notice::error("Could not capture the mouse. Fly is off."));
                        }
                        if self.session.files.exit {
                            self.capture.release();
                            events.exit();
                            return;
                        }
                        let v = &self.session.files.view;
                        let turkish = self.session.turkish();
                        let title = match v.screen {
                            rengine_ui::hub::Screen::Welcome if turkish => {
                                "REngine · Hoş geldiniz".into()
                            }
                            rengine_ui::hub::Screen::Welcome => "REngine · Welcome".into(),
                            rengine_ui::hub::Screen::Center if turkish => {
                                "REngine · Proje Merkezi".into()
                            }
                            rengine_ui::hub::Screen::Center => "REngine · Project Center".into(),
                            _ => {
                                format!("{}{} · REngine", v.name(), if v.dirty { " *" } else { "" })
                            }
                        };
                        if self.title != title {
                            window.set_title(&title);
                            self.title = title;
                        }
                    }
                    Err(fault) => {
                        self.lose_device(events, &fault);
                        return;
                    }
                }
                let period = pace::period(self.graphics.settings().limit).max(frame.pause());
                self.next_frame = pace::after(due, start, period);
            }
            WindowEvent::RedrawRequested => {}
            // The next frame follows as soon as the frame limit allows it.
            _ if response.repaint && !*occluded => self.awake_until = Instant::now() + LINGER,
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.keep_time(events);
        let mut due = None;
        if let WindowState::Active {
            window,
            frame,
            occluded: false,
        } = &self.state
            && frame.drawable()
        {
            let now = Instant::now();
            let context = frame.input.egui_ctx();
            let animated = window.has_focus()
                || now < self.awake_until
                || self.graphics.proving()
                || self.session.play.is_some()
                || self.session.files.view.importing
                || self.session.room.lively()
                || !context.input(|i| i.raw.hovered_files.is_empty());
            let studio = &self.session.studio;
            let waiting = studio.view.busy
                || studio.skills.busy()
                || self.session.export.busy()
                || self.session.room.active();
            due = next_draw(self.next_frame, animated, waiting);
            if due.is_some_and(|at| now >= at) {
                window.request_redraw();
                due = None;
            }
        } else if self.session.room.active() {
            // A minimized editor stays a member of the room.
            let now = Instant::now();
            if now >= self.next_frame {
                self.session.poll_room(BACKGROUND.as_secs_f32());
                self.session.sync_room(None);
                self.next_frame = now + BACKGROUND;
            }
            due = Some(self.next_frame);
        }
        let due = due.into_iter().chain(self.graphics.wake()).min();
        events.set_control_flow(if self.hands_over() {
            // Looking after the previous device takes a moment, so this is no busy loop.
            ControlFlow::Poll
        } else {
            due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
    }
}

/// Run the native editor on the platform's main thread until the window closes.
///
/// `project` names a folder or its scene file to open first. `ready` receives the way in for
/// later starts, before the window appears.
pub fn run(project: Option<PathBuf>, ready: impl FnOnce(Handle)) -> Result<(), EditorError> {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    ready(Handle(events.create_proxy()));
    let mut desktop = Desktop {
        capture: Capture::default(),
        motion: Motion::default(),
        pointer: Pointer::default(),
        state: WindowState::Suspended,
        session: EditorSession::starter()?,
        panels: Panels::default(),
        graphics: Graphics::open(None),
        watch: Default::default(),
        proxy: events.create_proxy(),
        error: None,
        title: String::new(),
        next_frame: Instant::now(),
        awake_until: Instant::now(),
    };
    desktop.session.studio.locale = sys_locale::get_locale();
    desktop.session.studio.start()?;
    desktop.session.start_projects();
    let characters = desktop.session.studio.character_dir.as_deref();
    desktop.graphics = Graphics::open(characters.and_then(Path::parent));
    let proxy = std::sync::Mutex::new(events.create_proxy());
    desktop.session.start_bridge(Arc::new(move || {
        if let Ok(proxy) = proxy.lock() {
            // The user may already have closed the application.
            let _ = proxy.send_event(UserEvent::Bridge);
        }
    }));
    desktop.session.grid = desktop.session.studio.view.settings.project.grid;
    if project.is_some() {
        // The window comes first, so that a large project does not delay it.
        let first = Arrival {
            project,
            shown: None,
        };
        let _ = desktop.proxy.send_event(UserEvent::Arrive(first));
    }
    let result = events.run_app(&mut desktop);
    let device = desktop.end_device();
    let error = desktop.error.take();
    // The files of the person are finished while the device ends.
    drop(desktop);
    if let Some(device) = device {
        device.wait();
    }
    result?;
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_window_draws_for_local_work_and_rests_otherwise() {
        let next = Instant::now();
        assert_eq!(next_draw(next, true, false), Some(next));
        assert_eq!(next_draw(next, true, true), Some(next));
        assert_eq!(next_draw(next, false, true), Some(next + BACKGROUND));
        assert_eq!(next_draw(next, false, false), None);
    }
}

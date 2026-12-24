//! Native surface lifetime. Only the event loop owns the live window.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_render::wgpu;
use rengine_ui::{Notice, Panels};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

use crate::{
    EditorError, EditorSession,
    frame::{Frame, Gpu},
};

mod capture;
use capture::{Capture, Motion, Pointer};

const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);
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
        frame: Option<Box<Frame>>,
        occluded: bool,
    },
}

enum UserEvent {
    Ready(WindowId, Box<Result<Gpu, EditorError>>),
}

struct Desktop {
    capture: Capture<Window>,
    motion: Motion<DeviceId>,
    pointer: Pointer,
    state: WindowState,
    session: EditorSession,
    panels: Panels,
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
            .with_min_inner_size(LogicalSize::new(900., 540.));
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
        Self::start_graphics(&window, self.proxy.clone())?;
        #[cfg(windows)]
        {
            self.session.window = Some(window.clone());
        }
        self.state = WindowState::Active {
            window,
            frame: None,
            occluded: false,
        };
        Ok(())
    }

    fn start_graphics(
        window: &Arc<Window>,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<(), EditorError> {
        let id = window.id();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(Arc::clone(window))?;
        std::thread::Builder::new()
            .name("rengine-gpu-startup".into())
            .spawn(move || {
                let gpu = pollster::block_on(Gpu::new(instance, surface));
                // The user may already have closed the application.
                let _ = proxy.send_event(UserEvent::Ready(id, Box::new(gpu)));
            })
            .map_err(EditorError::Startup)?;
        Ok(())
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
            frame: Some(frame),
            occluded: false,
        } = &mut self.state
            && window.has_focus()
            && let Some(delta) = self.motion.relative(device, delta, || {
                window
                    .current_monitor()
                    .map_or((1920., 1080.), |m| m.size().into())
            })
        {
            frame.ui.input.on_mouse_motion(delta);
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.capture.release();
        self.session.camera.fly = false;
        #[cfg(windows)]
        {
            self.session.window = None;
        }
        self.state = WindowState::Suspended;
        events.set_control_flow(ControlFlow::Wait);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Ready(id, result) = event;
        let WindowState::Active { window, frame, .. } = &mut self.state else {
            return;
        };
        if window.id() != id || frame.is_some() {
            return;
        }
        match (*result).and_then(|gpu| Frame::new(window, gpu)) {
            Ok(active) => {
                *frame = Some(Box::new(active));
                self.next_frame = Instant::now();
                window.request_redraw();
            }
            Err(error) => self.fail(events, error),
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
        let missing = self.pointer.missing_move(&event);
        let Some(active) = frame.as_mut() else { return };
        if let Some(moved) = missing {
            let _ = active.ui.input.on_window_event(window, &moved);
        }
        let response = active.ui.input.on_window_event(window, &event);
        match event {
            WindowEvent::Resized(size) => active.resize(size),
            WindowEvent::ScaleFactorChanged { .. } => active.resize(window.inner_size()),
            WindowEvent::Occluded(false) => active.reset_time(),
            WindowEvent::RedrawRequested if !*occluded && active.drawable() => {
                let start = Instant::now();
                match active.draw(window, &mut self.session, &mut self.panels) {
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
                                "REngine · Hoş geldin".into()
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
                    Err(EditorError::Surface(wgpu::SurfaceError::Lost)) => {
                        // A new surface may require a different adapter, format and egui pipeline.
                        self.capture.release();
                        self.session.camera.fly = false;
                        *frame = None;
                        if let Err(error) = Self::start_graphics(window, self.proxy.clone()) {
                            self.fail(events, error);
                        }
                        return;
                    }
                    Err(error) => {
                        self.fail(events, error);
                        return;
                    }
                }
                self.next_frame = start + FRAME;
            }
            WindowEvent::RedrawRequested => {}
            _ if response.repaint && !*occluded => {
                self.awake_until = Instant::now() + LINGER;
                window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let mut due = None;
        if let WindowState::Active {
            window,
            frame: Some(frame),
            occluded: false,
        } = &self.state
            && frame.drawable()
        {
            let now = Instant::now();
            let context = frame.ui.input.egui_ctx();
            let animated = window.has_focus()
                || now < self.awake_until
                || self.session.play.is_some()
                || self.session.files.view.importing
                || !context.input(|i| i.raw.hovered_files.is_empty());
            let waiting = self.session.studio.view.busy || self.session.export.busy();
            due = next_draw(self.next_frame, animated, waiting);
            if due.is_some_and(|at| now >= at) {
                window.request_redraw();
                due = None;
            }
        }
        events.set_control_flow(due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

/// Run the native editor on the platform's main thread until the window closes.
pub fn run() -> Result<(), EditorError> {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    let mut desktop = Desktop {
        capture: Capture::default(),
        motion: Motion::default(),
        pointer: Pointer::default(),
        state: WindowState::Suspended,
        session: EditorSession::starter()?,
        panels: Panels::default(),
        proxy: events.create_proxy(),
        error: None,
        title: String::new(),
        next_frame: Instant::now(),
        awake_until: Instant::now(),
    };
    desktop.session.studio.start()?;
    desktop.session.start_projects();
    desktop.session.grid = desktop.session.studio.view.settings.project.grid;
    events.run_app(&mut desktop)?;
    desktop.error.map_or(Ok(()), Err)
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

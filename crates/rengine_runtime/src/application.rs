//! Native surface lifetime. Only the event loop owns the live window.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_render::wgpu;
use rengine_ui::Panels;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

use crate::{
    EditorError, EditorSession,
    frame::{Frame, Gpu},
};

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
    state: WindowState,
    session: EditorSession,
    panels: Panels,
    proxy: EventLoopProxy<UserEvent>,
    error: Option<EditorError>,
    next_frame: Instant,
}

impl Desktop {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), EditorError> {
        let mut attributes = Window::default_attributes()
            .with_title("Pine Ridge  ·  REngine")
            .with_inner_size(LogicalSize::new(1360., 800.))
            .with_min_inner_size(LogicalSize::new(900., 540.));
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

    fn suspended(&mut self, events: &ActiveEventLoop) {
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
        // These transitions must run even during setup or when a widget owns keyboard focus.
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                events.exit();
                return;
            }
            WindowEvent::Occluded(value) => *occluded = value,
            _ => {}
        }
        let Some(active) = frame.as_mut() else { return };
        let response = active.ui.input.on_window_event(window, &event);
        match event {
            WindowEvent::Resized(size) => active.resize(size),
            WindowEvent::ScaleFactorChanged { .. } => active.resize(window.inner_size()),
            WindowEvent::Occluded(false) => active.reset_time(),
            WindowEvent::RedrawRequested if !*occluded && active.drawable() => {
                let start = Instant::now();
                match active.draw(window, &mut self.session, &mut self.panels) {
                    Ok(()) => {}
                    Err(EditorError::Surface(wgpu::SurfaceError::Lost)) => {
                        // A new surface may require a different adapter, format and egui pipeline.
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
                self.next_frame = start + Duration::from_nanos(1_000_000_000 / 60);
            }
            _ if response.repaint && !*occluded => window.request_redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let WindowState::Active {
            window,
            frame: Some(frame),
            occluded: false,
        } = &self.state
            && frame.drawable()
            && (window.has_focus() || self.session.play.is_some())
        {
            if Instant::now() >= self.next_frame {
                window.request_redraw();
                events.set_control_flow(ControlFlow::Wait);
            } else {
                events.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
            }
        } else {
            events.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// Run the native editor on the platform's main thread until the window closes.
pub fn run() -> Result<(), EditorError> {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    let mut desktop = Desktop {
        state: WindowState::Suspended,
        session: EditorSession::starter()?,
        panels: Panels::default(),
        proxy: events.create_proxy(),
        error: None,
        next_frame: Instant::now(),
    };
    desktop.session.studio.start()?;
    events.run_app(&mut desktop)?;
    desktop.error.map_or(Ok(()), Err)
}

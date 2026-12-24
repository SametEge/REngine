//! Window of the game. Only the event loop owns it.

use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_game::package::Package;
use rengine_render::{
    gpu::{Attempt, Wish, attempts},
    wgpu,
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Fullscreen, Window, WindowId},
};

use crate::{
    PlayerError,
    display::{Display, Gpu},
    screen::Screen,
};

const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// A graphics device that fails again this soon does not come back.
const RETRY: Duration = Duration::from_secs(10);

enum Ready {
    Graphics(Box<Result<Gpu, PlayerError>>),
    Game(Box<Result<Package, PlayerError>>),
}

struct App {
    folder: PathBuf,
    proxy: EventLoopProxy<Ready>,
    window: Option<Arc<Window>>,
    display: Option<Box<Display>>,
    screen: Option<Screen>,
    pointer: Pointer,
    occluded: bool,
    next_frame: Instant,
    ways: Ways,
    error: Option<PlayerError>,
}

/// Ways to draw that are left, in the order in which the editor tries them.
struct Ways {
    left: VecDeque<Attempt>,
    /// Last time that the graphics device was replaced.
    replaced: Option<Instant>,
}

impl Ways {
    fn all() -> VecDeque<Attempt> {
        attempts(&Wish::default(), &[]).into()
    }

    /// An open device failed. A driver that was updated or restarted works again, but one that
    /// fails again this soon does not come back, so the next way follows.
    fn replace(&mut self, now: Instant) {
        if self.replaced.is_none_or(|before| now - before > RETRY) {
            self.left = Self::all();
        }
        self.replaced = Some(now);
    }
}

/// Last place of the pointer inside the window.
///
/// The window library reports no move when the pointer comes back to the very same pixel, for
/// example after Alt+Tab. Without a position the menu would ignore the next click.
#[derive(Default)]
struct Pointer(Option<PhysicalPosition<f64>>);

impl Pointer {
    /// The move to handle before `event`.
    fn missing_move(&mut self, event: &WindowEvent) -> Option<WindowEvent> {
        match *event {
            WindowEvent::CursorMoved { position, .. } => {
                self.0 = Some(position);
                None
            }
            WindowEvent::CursorEntered { device_id } => {
                let position = self.0?;
                Some(WindowEvent::CursorMoved {
                    device_id,
                    position,
                })
            }
            _ => None,
        }
    }
}

/// Do slow work beside the window. A crash there becomes an error like any other.
fn work<T: 'static>(
    name: &str,
    proxy: EventLoopProxy<Ready>,
    job: impl FnOnce() -> Result<T, PlayerError> + Send + 'static,
    ready: fn(Box<Result<T, PlayerError>>) -> Ready,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(job)).unwrap_or(Err(PlayerError::Crashed));
            // The window may already be closed.
            let _ = proxy.send_event(ready(Box::new(result)));
        })?;
    Ok(())
}

/// Name of the started file, which is the name of the game.
pub fn program_name() -> String {
    let program = std::env::current_exe().ok();
    let stem = program.as_deref().and_then(|p| p.file_stem());
    stem.map_or_else(
        || "REngine".into(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), PlayerError> {
        let mut attributes = Window::default_attributes()
            .with_title(program_name())
            .with_theme(Some(winit::window::Theme::Dark))
            .with_min_inner_size(LogicalSize::new(640., 400.))
            .with_inner_size(LogicalSize::new(1280., 720.));
        #[cfg(windows)]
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
        if let Some(monitor) = events.primary_monitor() {
            let scale = monitor.scale_factor();
            let screen = monitor.size().to_logical::<f64>(scale);
            let width = (screen.width * 0.75).clamp(640., 1600.);
            let height = (width * 9. / 16.).min(screen.height * 0.82).max(400.);
            let origin = monitor.position();
            let left = (screen.width - width).max(0.) * scale * 0.5;
            let top = (screen.height - height).max(0.) * scale * 0.4;
            attributes = attributes
                .with_inner_size(LogicalSize::new(width, height))
                .with_position(PhysicalPosition::new(
                    origin.x + left as i32,
                    origin.y + top as i32,
                ));
        }
        let window = Arc::new(events.create_window(attributes)?);
        self.ways.left = Ways::all();
        self.start_graphics(&window, PlayerError::Crashed)?;
        self.window = Some(window);
        if self.screen.is_none() {
            let folder = self.folder.clone();
            let job = move || Ok(Package::open(&folder)?);
            work("game-files", self.proxy.clone(), job, Ready::Game)?;
        }
        Ok(())
    }

    /// Open the next way to draw. Without one, the game ends with the error of the last.
    fn start_graphics(
        &mut self,
        window: &Arc<Window>,
        mut last: PlayerError,
    ) -> Result<(), PlayerError> {
        while let Some(way) = self.ways.left.pop_front() {
            match way.connect(Arc::clone(window)) {
                Ok(connection) => {
                    let job = move || pollster::block_on(Gpu::open(connection, way.software));
                    return Ok(work("graphics", self.proxy.clone(), job, Ready::Graphics)?);
                }
                Err(error) => last = error.into(),
            }
        }
        Err(last)
    }

    fn fail(&mut self, events: &ActiveEventLoop, error: PlayerError) {
        // Take the window away first, so that it does not cover the message. The graphics
        // worker can still hold it.
        self.display = None;
        if let Some(window) = self.window.take() {
            window.set_visible(false);
        }
        self.error = Some(error);
        events.exit();
    }

    fn draw(&mut self, events: &ActiveEventLoop) {
        let (Some(window), Some(display)) = (self.window.clone(), &mut self.display) else {
            return;
        };
        let start = Instant::now();
        let before = self.screen.as_ref().is_some_and(|s| s.fullscreen);
        // The graphics library reports a device that disappears in the middle of a picture
        // only by a panic.
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            display.draw(&window, self.screen.as_mut())
        }))
        .unwrap_or(Err(PlayerError::Crashed));
        match drawn {
            Ok(()) => {}
            // A driver update or a restarted driver takes the device away. The game goes on
            // with a new one.
            Err(
                error @ (PlayerError::Crashed
                | PlayerError::Gpu(_)
                | PlayerError::Surface(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Other)),
            ) => {
                self.ways.replace(start);
                self.display = None;
                if let Err(error) = self.start_graphics(&window, error) {
                    self.fail(events, error);
                }
                return;
            }
            Err(error) => return self.fail(events, error),
        }
        if let Some(screen) = &self.screen {
            if screen.quit {
                events.exit();
            }
            if screen.fullscreen != before {
                let mode = screen.fullscreen.then_some(Fullscreen::Borderless(None));
                window.set_fullscreen(mode);
            }
        }
        self.next_frame = start + FRAME;
    }
}

impl ApplicationHandler<Ready> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_none()
            && self.error.is_none()
            && let Err(error) = self.open(events)
        {
            self.fail(events, error);
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.display = None;
        self.window = None;
        events.set_control_flow(ControlFlow::Wait);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Ready) {
        let Some(window) = self.window.clone() else {
            return;
        };
        match event {
            Ready::Graphics(result) => match *result {
                Ok(gpu) => self.display = Some(Box::new(Display::new(&window, gpu))),
                Err(error) => {
                    if let Err(error) = self.start_graphics(&window, error) {
                        self.fail(events, error);
                    }
                    return;
                }
            },
            Ready::Game(result) => match (*result).and_then(|package| Ok(Screen::new(package)?)) {
                Ok(screen) => {
                    window.set_title(screen.title());
                    self.screen = Some(screen);
                }
                Err(error) => return self.fail(events, error),
            },
        }
        window.request_redraw();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        let mut hidden = false;
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => return events.exit(),
            WindowEvent::Occluded(value) => {
                self.occluded = value;
                hidden = value;
            }
            WindowEvent::Focused(focused) => hidden = !focused,
            WindowEvent::Resized(size) => hidden = size.width == 0 || size.height == 0,
            _ => {}
        }
        if hidden && let Some(screen) = &mut self.screen {
            screen.pause();
        }
        let missing = self.pointer.missing_move(&event);
        let Some(display) = &mut self.display else {
            return;
        };
        if let Some(event) = missing {
            let _ = display.input.on_window_event(&window, &event);
        }
        let response = display.input.on_window_event(&window, &event);
        match event {
            WindowEvent::Resized(size) => display.resize(size),
            WindowEvent::ScaleFactorChanged { .. } => display.resize(window.inner_size()),
            WindowEvent::RedrawRequested if display.drawable() => return self.draw(events),
            WindowEvent::RedrawRequested => return,
            // Show the menu that has just opened.
            WindowEvent::Focused(_) => {}
            _ if response.repaint => {}
            _ => return,
        }
        window.request_redraw();
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let mut due = None;
        if let (Some(window), Some(display)) = (&self.window, &self.display)
            && display.drawable()
            && !self.occluded
            && self
                .screen
                .as_ref()
                .is_none_or(|s| s.moving() || window.has_focus())
        {
            due = Some(self.next_frame);
            if Instant::now() >= self.next_frame {
                window.request_redraw();
                due = None;
            }
        }
        events.set_control_flow(due.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

/// Show the game in `folder` until its window closes.
pub fn run(folder: PathBuf) -> Result<(), PlayerError> {
    let events = EventLoop::<Ready>::with_user_event().build()?;
    let mut app = App {
        folder,
        proxy: events.create_proxy(),
        window: None,
        display: None,
        screen: None,
        pointer: Pointer::default(),
        occluded: false,
        next_frame: Instant::now(),
        ways: Ways {
            left: VecDeque::new(),
            replaced: None,
        },
        error: None,
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_driver_leads_to_the_next_way_to_draw() {
        let all = Ways::all();
        // On every system at least one interface and the processor.
        assert!(all.len() > 1 && all.back().is_some_and(|way| way.software));
        let mut ways = Ways {
            left: all.clone(),
            replaced: None,
        };
        let start = Instant::now();
        assert_eq!(ways.left.pop_front().as_ref(), all.front());
        // The driver was updated, so the best way works again.
        ways.replace(start);
        assert_eq!(ways.left.pop_front().as_ref(), all.front());
        // It fails again at once. Every further failure leads one step on, until none is left.
        for (second, way) in (1..).zip(all.iter().skip(1)) {
            ways.replace(start + Duration::from_secs(second));
            assert_eq!(ways.left.pop_front().as_ref(), Some(way));
        }
        ways.replace(start + Duration::from_secs(9));
        assert!(ways.left.is_empty());
        ways.replace(start + Duration::from_secs(60));
        assert_eq!(ways.left.front(), all.front());
    }
}

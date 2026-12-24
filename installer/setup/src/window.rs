//! The window around the pages. The processor draws it, so it opens without a graphics driver.

use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use egui::ViewportId;
use rengine_canvas::{Canvas, Painter};
use softbuffer::Surface;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    platform::windows::IconExtWindows,
    window::{Icon, Theme, Window, WindowButtons, WindowId},
};

use crate::{
    error::SetupError,
    session::{Action, Notify, Page, Session},
    text::Language,
    view::{SIZE, View},
};

/// Nobody sees more frames, and an endless animation must not keep a whole processor busy.
const FRAME: Duration = Duration::from_millis(16);
/// Title bar, task bar and some air around the window in points.
const AROUND: (f64, f64) = (24., 96.);

struct Open {
    window: Rc<Window>,
    surface: Surface<OwnedDisplayHandle, Rc<Window>>,
    state: egui_winit::State,
}

struct App {
    session: Session,
    view: View,
    ctx: egui::Context,
    painter: Painter,
    canvas: Canvas,
    open: Option<Open>,
    /// Answer of the folder dialog.
    chosen: Option<Receiver<Option<PathBuf>>>,
    wake: Notify,
    language: Language,
    /// The user closed the window while files were unpacked.
    closing: bool,
    failure: Option<String>,
}

/// Show the window until it closes, and return the exit code. An error means that Windows opened
/// no window at all.
pub fn run(make: impl FnOnce(Notify) -> Session) -> Result<u8, String> {
    let event_loop = EventLoop::<()>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let proxy = Mutex::new(event_loop.create_proxy());
    let wake: Notify = Arc::new(move || {
        let proxy = proxy.lock().unwrap_or_else(PoisonError::into_inner);
        // The window may be closed already.
        let _ = proxy.send_event(());
    });
    let session = make(wake.clone());
    let ctx = egui::Context::default();
    let mut app = App {
        language: session.language,
        session,
        view: View::new(&ctx),
        ctx,
        painter: Painter::default(),
        canvas: Canvas::default(),
        open: None,
        chosen: None,
        wake,
        closing: false,
        failure: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.failure.map_or(Ok(app.session.code()), Err)
}

fn title(language: Language) -> &'static str {
    language.pick("REngine Setup", "REngine Kurulumu")
}

/// The folder in which a dialog starts, because the program folder does not exist yet.
fn existing(folder: &Path) -> &Path {
    folder.ancestors().find(|f| f.is_dir()).unwrap_or(folder)
}

impl App {
    fn open(&self, event_loop: &ActiveEventLoop) -> Result<Open, String> {
        let error = |e: &dyn std::fmt::Display| e.to_string();
        let attributes = Window::default_attributes()
            .with_title(title(self.language))
            .with_inner_size(LogicalSize::new(SIZE.x, SIZE.y))
            .with_resizable(false)
            .with_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MINIMIZE)
            .with_theme(Some(Theme::Dark))
            .with_window_icon(Icon::from_resource(1, None).ok())
            // It appears with its first picture.
            .with_visible(false);
        let window = event_loop
            .create_window(attributes)
            .map_err(|e| error(&e))?;
        if let Some(screen) = window.current_monitor() {
            let room = screen.size().to_logical::<f64>(screen.scale_factor());
            let fit = ((room.width - AROUND.0) / f64::from(SIZE.x))
                .min((room.height - AROUND.1) / f64::from(SIZE.y));
            if fit < 1. {
                // Very large text on a small screen. Everything stays visible, but smaller.
                self.ctx.set_zoom_factor(fit as f32);
                let size = LogicalSize::new(f64::from(SIZE.x) * fit, f64::from(SIZE.y) * fit);
                let _ = window.request_inner_size(size);
            }
            let (all, own) = (screen.size(), window.outer_size());
            let middle = |all: u32, own: u32| (all.saturating_sub(own) / 2).cast_signed();
            window.set_outer_position(PhysicalPosition::new(
                screen.position().x + middle(all.width, own.width),
                screen.position().y + middle(all.height, own.height),
            ));
        }
        let window = Rc::new(window);
        let display = softbuffer::Context::new(event_loop.owned_display_handle());
        let display = display.map_err(|e| error(&e))?;
        let surface = Surface::new(&display, window.clone()).map_err(|e| error(&e))?;
        let state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            Some(Theme::Dark),
            None,
        );
        Ok(Open {
            window,
            surface,
            state,
        })
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        self.session.poll();
        if self.closing && self.session.progress().is_none() {
            event_loop.exit();
            return;
        }
        if let Some(Ok(answer)) = self.chosen.as_ref().map(Receiver::try_recv) {
            self.chosen = None;
            if let Some(folder) = answer {
                self.session.choose(&folder);
            }
        }
        let Some(open) = &mut self.open else {
            return;
        };
        let size = open.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            // A minimized window has no pixels.
            return;
        };
        let mut input = open.state.take_egui_input(&open.window);
        self.view.listen(&self.ctx, &self.session, &mut input);
        let mut action = None;
        let output = self.ctx.run(input, |ctx| {
            let answer = self.view.show(ctx, &mut self.session);
            action = action.take().or(answer);
        });
        open.state
            .handle_platform_output(&open.window, output.platform_output);
        let scale = output.pixels_per_point;
        let primitives = self.ctx.tessellate(output.shapes, scale);
        self.canvas.reset(size.width as usize, size.height as usize);
        self.painter
            .paint(&mut self.canvas, &output.textures_delta, &primitives, scale);
        let shown = open.surface.resize(width, height).and_then(|()| {
            let mut buffer = open.surface.buffer_mut()?;
            for (to, from) in buffer.iter_mut().zip(&self.canvas.pixels) {
                *to = u32::from_be_bytes([0, from.r(), from.g(), from.b()]);
            }
            buffer.present()
        });
        if let Err(error) = shown {
            self.failure = Some(error.to_string());
            event_loop.exit();
            return;
        }
        if self.language != self.session.language {
            self.language = self.session.language;
            open.window.set_title(title(self.language));
        }
        let again = output.viewport_output.get(&ViewportId::ROOT);
        let delay = again.map_or(Duration::MAX, |v| v.repaint_delay).max(FRAME);
        event_loop.set_control_flow(match Instant::now().checked_add(delay) {
            Some(time) => ControlFlow::WaitUntil(time),
            None => ControlFlow::Wait,
        });
        match action {
            Some(Action::Close) => event_loop.exit(),
            Some(Action::Browse) => self.browse(),
            Some(Action::Open) => self.start(event_loop),
            None => {}
        }
    }

    /// Let the user choose a folder. The dialog of Windows runs beside the window.
    fn browse(&mut self) {
        let Some(open) = &self.open else {
            return;
        };
        let (english, turkish) = ("Folder for REngine", "REngine klasörü");
        let dialog = rfd::FileDialog::new()
            .set_parent(&*open.window)
            .set_title(self.language.pick(english, turkish))
            .set_directory(existing(&self.session.folder));
        let (sender, chosen) = channel();
        let wake = self.wake.clone();
        self.chosen = Some(chosen);
        thread::spawn(move || {
            let _ = sender.send(dialog.pick_folder());
            wake();
        });
    }

    /// Start the editor and end Setup.
    fn start(&mut self, event_loop: &ActiveEventLoop) {
        let Some(editor) = self.session.editor() else {
            return;
        };
        match Command::new(&editor).current_dir(existing(&editor)).spawn() {
            Ok(_) => event_loop.exit(),
            Err(error) => {
                self.session.page = Page::Problem(SetupError::Start(editor, error));
                self.redraw();
            }
        }
    }

    fn redraw(&self) {
        if let Some(open) = &self.open {
            open.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.redraw();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(open) => {
                let window = open.window.clone();
                self.open = Some(open);
                self.draw(event_loop);
                window.set_visible(true);
                window.focus_window();
                self.draw(event_loop);
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else {
            return;
        };
        if open.state.on_window_event(&open.window, &event).repaint {
            open.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => match self.session.progress() {
                None => event_loop.exit(),
                // Files that are already being exchanged get their proper end first.
                Some(progress) => {
                    self.closing = progress.stop();
                    self.redraw();
                }
            },
            WindowEvent::RedrawRequested => self.draw(event_loop),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            _ => {}
        }
    }
}

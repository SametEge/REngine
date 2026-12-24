//! Devices come and go while the window, its input and the project stay.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_render::gpu::Fault;
use winit::event_loop::ActiveEventLoop;

use super::{Desktop, UserEvent, WindowState};
use crate::{
    EditorError, EditorSession,
    graphics::{
        Retired,
        start::{self, Event, Farewell},
    },
};

/// Time between two looks at the screen that shows the window.
const LOOK: Duration = Duration::from_secs(1);

const WAITING: &str = "Waiting for the graphics driver";
const AGAIN: &str = "Close again to save and quit";

/// What the event loop remembers about the screen and about a missing picture.
#[derive(Default)]
pub(super) struct Watch {
    /// When the rate of the screen was read.
    looked: Option<Instant>,
    /// The title has asked whether to save and quit.
    asked: bool,
}

impl Desktop {
    /// Open what the graphics need next. `rest` is what a device left behind.
    pub(super) fn open_devices(&mut self, events: &ActiveEventLoop, mut rest: Option<Retired>) {
        while let Some(job) = self.graphics.next(Instant::now()) {
            let number = job.number;
            match start::load(job, rest.take(), self.graphics.guard(), self.sender()) {
                Ok(()) => return,
                Err(error) => self.graphics.failed(number, error.to_string()),
            }
        }
        if let Some(rest) = rest {
            start::dispose(rest);
        }
        if let Some(reason) = self.graphics.take_fatal() {
            self.fail(events, EditorError::Graphics(reason));
        }
    }

    /// Go on with what a worker finished.
    pub(super) fn receive(&mut self, events: &ActiveEventLoop, event: Event) {
        let mut rest = None;
        match event {
            Event::Cards(cards) => self.graphics.found(cards),
            Event::Failed(number, error) => self.graphics.failed(number, error),
            Event::Busy(number) => {
                self.graphics.busy(number);
                if let WindowState::Active { window, .. } = &self.state {
                    window.request_redraw();
                }
            }
            Event::Loaded(job, driver) => {
                let number = job.number;
                let window = match &self.state {
                    WindowState::Active { window, .. } if self.graphics.expects(number) => {
                        Arc::clone(window)
                    }
                    // Nobody waits for it any more.
                    _ => return start::dispose(Box::new(driver)),
                };
                let place = self.graphics.ticket();
                let place = place.map(|ticket| (window.inner_size(), ticket));
                let bound = driver.bind(window).map_err(|error| error.to_string());
                let opening = bound.and_then(|connection| {
                    let started = start::open(job, connection, place, self.sender());
                    started.map_err(|error| error.to_string())
                });
                if let Err(error) = opening {
                    self.graphics.failed(number, error);
                }
            }
            Event::Opened(number, screen) => {
                let WindowState::Active { window, frame, .. } = &mut self.state else {
                    return start::dispose(screen.retire());
                };
                if self
                    .graphics
                    .opened(number, screen.active(), Instant::now())
                {
                    self.watch.asked = false;
                    self.session.proposal_hidden();
                    let (previous, attached) = frame.attach(window, *screen);
                    // The window may be in the background, where nothing else draws.
                    window.request_redraw();
                    rest = previous;
                    if let Err(fault) = attached {
                        rest.into_iter().for_each(start::dispose);
                        return self.lose_device(events, &fault);
                    }
                } else {
                    rest = Some(screen.retire());
                }
            }
        }
        self.open_devices(events, rest);
    }

    /// Replace a device that failed. The project, the panels and their input stay.
    pub(super) fn lose_device(&mut self, events: &ActiveEventLoop, fault: &Fault) {
        self.capture.release();
        self.session.camera.fly = false;
        self.session.proposal_hidden();
        let rest = match &mut self.state {
            WindowState::Active { frame, .. } => frame.detach(),
            WindowState::Suspended => None,
        };
        self.graphics.fault(fault, Instant::now());
        self.tell(WAITING);
        self.open_devices(events, rest);
    }

    /// Let the graphics react to the time that has passed.
    pub(super) fn keep_time(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        if let WindowState::Active { window, frame, .. } = &mut self.state {
            frame.rest();
            if self.watch.looked.is_none_or(|then| now >= then + LOOK) {
                self.watch.looked = Some(now);
                let monitor = window.current_monitor();
                let rate = monitor.and_then(|monitor| monitor.refresh_rate_millihertz());
                self.graphics.on_screen(rate);
            }
        }
        self.graphics.tick(now);
        if let Some(skip) = self.graphics.take_search(now)
            && start::search(skip, self.graphics.guard(), self.sender()).is_err()
        {
            self.graphics.found(vec![]);
        }
        self.open_devices(events, None);
    }

    /// Close a window without a picture. Returns whether the editor may end.
    pub(super) fn close_blind(&mut self) -> bool {
        let left = leave(&mut self.session, &mut self.watch.asked);
        if let Err(title) = left {
            self.tell(title);
        }
        left.is_ok()
    }

    /// End the device before its window. A driver that does not answer any more must neither
    /// keep the window on the screen nor turn the end of the editor into a crash.
    pub(super) fn end_device(&mut self) -> Option<Farewell> {
        let WindowState::Active { window, frame, .. } = &mut self.state else {
            return None;
        };
        window.set_visible(false);
        let screen = frame.leave()?;
        Some(start::end(move || drop(screen.retire())))
    }

    /// Say something in the title, which is all that a window without a picture still has.
    fn tell(&mut self, english: &str) {
        self.title = rengine_ui::localize(english, self.session.turkish()).into_owned();
        if let WindowState::Active { window, .. } = &self.state {
            window.set_title(&self.title);
        }
    }

    fn sender(&self) -> impl Fn(Event) + Send + 'static {
        let proxy = self.proxy.clone();
        move |event| {
            // Without an event loop the event ends here, together with its device.
            let _ = proxy.send_event(UserEvent::Graphics(event));
        }
    }
}

/// Leave a project that nobody can see. A question about unsaved work would not be visible
/// either, so the title asks it, and the next attempt saves. An error is the new title.
fn leave(session: &mut EditorSession, asked: &mut bool) -> Result<(), &'static str> {
    if session.request_exit() {
        return Ok(());
    }
    if !std::mem::replace(asked, true) {
        return Err(AGAIN);
    }
    session.save_project()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_ui::{
        Action, Panels,
        hub::{Command, Template},
    };
    use std::{fs, path::Path};
    type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A project in a folder of its own, opened in the usual way.
    fn project(dir: &Path) -> Test<EditorSession> {
        let mut session = EditorSession::starter()?;
        session.studio.character_dir = Some(dir.join("characters"));
        session.studio.start()?;
        session.start_projects();
        let mut panels = Panels::default();
        session.project_command(Command::Continue, &mut panels);
        let create = Command::Create("Kule".into(), dir.to_owned(), Template::Course, 3);
        session.project_command(create, &mut panels);
        Ok(session)
    }

    #[test]
    fn a_window_without_a_picture_asks_in_its_title_before_it_saves_and_closes() -> Test {
        let dir = tempfile::tempdir()?;
        let mut session = project(dir.path())?;
        assert_eq!(leave(&mut session, &mut false), Ok(()), "nothing to lose");
        let scene = session.files.folder.join("scene.json");
        let before = fs::read(&scene)?;
        session.action(Action::AddPickup)?;
        let mut asked = false;
        assert_eq!(leave(&mut session, &mut asked), Err(AGAIN));
        assert_eq!(fs::read(&scene)?, before, "saved without a yes");
        // The work of another program is not overwritten, so the window stays.
        fs::write(&scene, "{}")?;
        let refused = leave(&mut session, &mut asked);
        assert!(refused.is_err_and(|title| title != AGAIN));
        fs::write(&scene, &before)?;
        assert_eq!(leave(&mut session, &mut asked), Ok(()));
        assert_ne!(fs::read(&scene)?, before);
        Ok(())
    }

    #[test]
    fn every_title_has_a_turkish_text() {
        for title in [WAITING, AGAIN] {
            assert_ne!(rengine_ui::localize(title, true), title);
            assert_eq!(rengine_ui::localize(title, false), title);
        }
    }
}

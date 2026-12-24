//! Which device draws, how the picture looks and what that costs.
//!
//! [`Graphics`] decides and remembers, but it never touches a window or a device. The event
//! loop asks it for the next [`Job`], hands that to a worker and reports what became of it.
//! A person can change everything while a scene is open. The old device draws until the new
//! one has proven itself, and the project never depends on either of them.

mod convert;
mod guard;
mod memory;
mod numbers;
pub(crate) mod pace;
mod screen;
mod sketch;
pub(crate) mod start;
mod store;
mod textures;

use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use rengine_render::{
    self as render,
    gpu::{self, Attempt, Fault},
};
use rengine_ui::{
    Notice,
    graphics::{
        Active, Api, Card, CardId, Command, Kind, Level, Memory, Quality, Settings, Shadows,
        Support, Upscaler, View, Waiting,
    },
};

pub(crate) use convert::work;
pub(crate) use numbers::Shown;
#[cfg(test)]
pub(crate) use screen::{Canvas, Viewport, prepare};
pub(crate) use screen::{Content, Retired, Screen};
pub(crate) use sketch::Sketch;
pub(crate) use textures::Images;

use guard::Guard;
use numbers::Meter;
use store::{Choice, Store};

/// Time to confirm another card or interface.
const TRIAL: Duration = Duration::from_secs(15);
/// A driver that needs longer to open a card is given up.
const PATIENCE: Duration = Duration::from_secs(30);
/// Pause before everything is tried again when nothing or only the processor draws.
const PAUSE: Duration = Duration::from_secs(5);
/// Searches for the card that failed while a slower one draws. Each pause is three times as
/// long as the one before.
const RECOVERIES: u32 = 4;
/// An interface that fails so often within [`LAPSE`] only draws if nothing else does.
const LOSSES: usize = 3;
const LAPSE: Duration = Duration::from_secs(120);
/// Pictures after which the start of a device is over.
const PROOF: u8 = 3;

const UNREADABLE: &str = "Could not read the graphics settings. The defaults are in use.";
const UNSAVED: &str = "Could not save the graphics settings. Check the local settings directory.";
const RESTARTED: &str =
    "The graphics driver stopped and was started again. Your work is unchanged.";
const LOWERED: &str = "The graphics card ran out of memory. The picture quality was lowered.";
const RETURNED: &str = "The previous card and interface are in use again.";
const FAILED: &str = "The new card or interface failed, so the previous one is in use again.";
const PROCESSOR: &str =
    "No graphics card works, so the processor draws. Lower the quality if editing is slow.";
const PLAIN: &str = "The scene cannot be drawn on this computer. You can still save your project.";
const SILENT: &str = "The graphics driver did not answer in time.";

/// Card and interface that a person asked for. None leaves the decision to REngine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Wish {
    api: Option<Api>,
    card: Option<CardId>,
}

impl Wish {
    fn native(&self) -> gpu::Wish {
        gpu::Wish {
            api: self.api.map(convert::native_api),
            card: self.card.as_ref().map(convert::native_card_id),
        }
    }
}

/// Order for a worker to open a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub number: u32,
    pub attempt: Attempt,
    /// Quality for the first pictures, so that its shaders are ready.
    pub quality: render::Quality,
}

/// Why a device is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// The window has never shown a picture.
    Start,
    /// The device failed, so nothing draws.
    Loss,
    /// A person chose something else. The old device draws meanwhile.
    Choice,
    /// A person did not confirm the new device, which draws meanwhile.
    Return,
    /// Something slower draws after a failure, but the card may be back.
    Recovery,
}

/// Attempts that remain on the way to one goal.
struct Series {
    cause: Cause,
    left: VecDeque<Attempt>,
    /// Words of the drivers, the wanted one first.
    failures: Vec<String>,
}

/// The attempt that a worker is busy with. No two of them run at once.
struct Flight {
    number: u32,
    api: Api,
    wish: Wish,
    since: Instant,
    /// The goal changed in the meantime.
    stale: bool,
    /// The driver works, but the card has other work in front of ours.
    busy: bool,
}

/// Tells a worker whether its job still counts, because only one device can be in the window.
pub(crate) struct Ticket {
    number: u32,
    current: Arc<AtomicU32>,
}

impl Ticket {
    pub fn valid(&self) -> bool {
        self.current.load(Ordering::Acquire) == self.number
    }
}

/// The device that draws.
struct Device {
    active: Active,
    /// What it was opened for. It may do something else if that did not work.
    wish: Wish,
    pictures: u8,
}

/// State of the graphics from the first start to the end of the program.
pub(crate) struct Graphics {
    /// Lasting part of the view. See [`Self::view`] for the rest.
    view: View,
    /// What a person confirmed. It is on disk or on its way there.
    choice: Choice,
    store: Store,
    guard: Guard,
    wish: Wish,
    device: Option<Device>,
    series: Option<Series>,
    flight: Option<Flight>,
    number: u32,
    /// Number of the job that may take the window, or zero.
    current: Arc<AtomicU32>,
    /// The processor paints the panels until a device does. So nothing has to end without one.
    painted: bool,
    /// End of the time to confirm the device.
    trial: Option<Instant>,
    /// Best quality that the computer can bear after a failure.
    cap: Option<Quality>,
    /// Interfaces that failed too often since the program started.
    avoid: Vec<Api>,
    losses: Vec<(Api, Instant)>,
    /// Card that failed, until it or something as fast draws again.
    lost: Option<(CardId, Kind)>,
    /// When to search again although nobody asked.
    again: Option<Instant>,
    recoveries: u32,
    /// Every interface failed with the scene, so only the panels are drawn.
    plain: bool,
    /// The window has shown a picture.
    seen: bool,
    /// The window belongs to Direct3D or Vulkan now. Windows does not give it to OpenGL again.
    taken: bool,
    /// What to tell as soon as something draws again.
    news: Option<Notice>,
    /// Why the device on trial failed, until the previous one is back.
    excuse: Option<String>,
    message: Option<Notice>,
    fatal: Option<String>,
    search: Search,
    meter: Meter,
    memory: memory::Reader,
    attempts: fn(&gpu::Wish, &[gpu::Api]) -> Vec<Attempt>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    Idle,
    Wanted,
    Running(Instant),
}

impl Graphics {
    /// Read the settings of this profile. Without a folder nothing is remembered.
    pub fn open(root: Option<&Path>) -> Self {
        let choice = root.map_or_else(|| Ok(Choice::default()), store::load);
        let damaged = choice.is_err();
        let choice = choice.unwrap_or_default();
        let guard = Guard::open(root);
        let mut graphics = Self {
            view: View {
                skipped: guard.skipped(),
                ..View::default()
            },
            wish: Wish {
                api: choice.api,
                card: choice.card.clone(),
            },
            choice,
            store: Store::new(root),
            guard,
            device: None,
            series: None,
            flight: None,
            number: 0,
            current: Arc::default(),
            painted: false,
            trial: None,
            cap: None,
            avoid: vec![],
            losses: vec![],
            lost: None,
            again: None,
            recoveries: 0,
            plain: false,
            seen: false,
            taken: false,
            news: None,
            excuse: None,
            message: None,
            fatal: None,
            search: Search::Idle,
            meter: Meter::default(),
            memory: memory::Reader::default(),
            attempts: gpu::attempts,
        };
        if damaged {
            graphics.say(Notice::error(UNREADABLE));
        }
        graphics.settle();
        graphics
    }

    /// The program has a window and needs a device for it.
    pub fn begin(&mut self) {
        self.series = Some(self.series(Cause::Start));
    }

    /// Whether a person sees the panels without a device, and can work with them.
    pub fn painted(&mut self, painted: bool) {
        self.painted = painted;
    }

    /// The system took the window away. Whatever a worker opens now belongs to the old one.
    pub fn end(&mut self) {
        self.remove();
        self.series = None;
        self.abandon();
        self.trial = None;
        self.again = None;
        (self.seen, self.taken) = (false, false);
    }

    /// Settings in use, apart from the limits of the device.
    pub fn settings(&self) -> &Settings {
        &self.view.settings
    }

    /// Picture that the renderer shall draw.
    pub fn quality(&self) -> render::Quality {
        convert::native_quality(self.view.settings.quality)
    }

    /// State for the interface.
    pub fn view(&self, now: Instant) -> View {
        View {
            active: self.device.as_ref().map(|device| device.active.clone()),
            busy: self.series.is_some() || self.flight.is_some(),
            trial: self.trial.map(|end| {
                let left = end.saturating_duration_since(now).as_secs_f32().ceil();
                (left as u8).max(1)
            }),
            waiting: (self.painted && self.device.is_none()).then(|| match &self.flight {
                Some(flight) if flight.busy => Waiting::Busy,
                _ if self.view.reason.is_some() => Waiting::Failed,
                _ => Waiting::Opening,
            }),
            ..self.view.clone()
        }
    }

    /// Feedback that has to reach a person on any page. It is told once.
    pub fn take_message(&mut self) -> Option<Notice> {
        self.message.take()
    }

    /// Why there will be no picture at all. The program cannot start.
    pub fn take_fatal(&mut self) -> Option<String> {
        self.fatal.take()
    }

    /// Whether nothing draws at the moment.
    pub fn blind(&self) -> bool {
        self.device.is_none()
    }

    /// Whether to leave the scene out, so that at least the panels work.
    pub fn plain(&self) -> bool {
        self.plain
    }

    pub fn guard(&self) -> Guard {
        self.guard.clone()
    }

    /// The next device to open, if there is one. Ask again after every report.
    pub fn next(&mut self, now: Instant) -> Option<Job> {
        if self.flight.is_some() {
            return None;
        }
        let Some(attempt) = self.series.as_mut()?.left.pop_front() else {
            self.exhausted(now);
            self.settle();
            return None;
        };
        self.number = self.number.wrapping_add(1).max(1);
        self.current.store(self.number, Ordering::Release);
        self.flight = Some(Flight {
            number: self.number,
            api: convert::api(attempt.api),
            wish: self.wish.clone(),
            since: now,
            stale: false,
            busy: false,
        });
        Some(Job {
            number: self.number,
            attempt,
            quality: self.quality(),
        })
    }

    /// Whether a new device still has to show that it can draw several pictures. Until then the
    /// end of the program would count against its driver.
    pub fn proving(&self) -> bool {
        (self.device.as_ref()).is_some_and(|device| device.pictures < PROOF)
    }

    /// Whether somebody still waits for this job.
    pub fn expects(&self, number: u32) -> bool {
        self.flight.as_ref().is_some_and(|f| f.number == number)
    }

    /// The right of the current job to take the window. None if a device is there already.
    pub fn ticket(&self) -> Option<Ticket> {
        let flight = self.flight.as_ref().filter(|_| self.blind())?;
        Some(Ticket {
            number: flight.number,
            current: Arc::clone(&self.current),
        })
    }

    /// The driver of this job works, but the card has other work in front of the first picture.
    pub fn busy(&mut self, number: u32) {
        let Some(flight) = self.flight.as_mut().filter(|f| f.number == number) else {
            return;
        };
        flight.busy = true;
        if flight.stale {
            self.abandon();
        }
    }

    /// Nobody waits for the current job any more. Another one can start beside it.
    fn abandon(&mut self) {
        self.current.store(0, Ordering::Release);
        if let Some(flight) = self.flight.take() {
            self.finish(flight.api);
        }
    }

    /// A worker opened a device. Returns whether that shall draw from now on.
    pub fn opened(&mut self, number: u32, active: Active, now: Instant) -> bool {
        let Some(flight) = self.flight.take_if(|flight| flight.number == number) else {
            return false;
        };
        if flight.stale && self.device.is_some() {
            self.finish(flight.api);
            return false;
        }
        self.remove();
        let series = self.series.take();
        let cause = series.as_ref().map(|series| series.cause);
        let processor = active.kind == Kind::Software
            && (flight.wish.card.as_ref()).is_none_or(|card| !card.matches(&active.card));
        let slower = (self.lost.as_ref())
            .is_some_and(|(_, lost)| cause == Some(Cause::Loss) && rank(active.kind) > rank(*lost));
        self.taken |= active.support.api != Api::Gl;
        let known = flight.wish == self.confirmed();
        self.device = Some(Device {
            active,
            wish: flight.wish,
            pictures: 0,
        });
        let before = self.view.reason.take();
        self.recoveries = 0;
        self.again = slower.then(|| now + PAUSE);
        if !slower {
            self.lost = None;
        }
        if processor {
            self.cap = Some(Level::Low.quality());
        } else if matches!(cause, Some(Cause::Choice | Cause::Return | Cause::Recovery)) {
            // The limit belonged to another device.
            self.cap = None;
        }
        match (self.served(), flight.stale) {
            (true, true) => self.rename(known),
            (true, false) => self.view.reason = self.excuse.take(),
            // Better than nothing, but somebody asked for something else since.
            (false, true) => self.series = Some(self.series(Cause::Choice)),
            (false, false) => {
                let first = series.and_then(|all| all.failures.into_iter().next());
                self.view.reason = first.or(before);
            }
        }
        self.trial = self.unconfirmed().then(|| now + TRIAL);
        let news = self.news.take();
        if self.plain {
            self.say(Notice::error(PLAIN));
        } else if processor {
            self.say(Notice::error(PROCESSOR));
        } else if let Some(news) = news {
            self.say(news);
        }
        self.settle();
        true
    }

    /// A worker could not open a device.
    pub fn failed(&mut self, number: u32, error: String) {
        let Some(flight) = self.flight.take_if(|flight| flight.number == number) else {
            return;
        };
        self.current.store(0, Ordering::Release);
        self.finish(flight.api);
        if let Some(series) = self.series.as_mut().filter(|_| !flight.stale) {
            series.failures.push(error);
        }
    }

    /// The device in use failed. Drop it before the next job starts.
    pub fn fault(&mut self, fault: &Fault, now: Instant) {
        let Some(Active {
            card,
            kind,
            support: Support { api, .. },
            ..
        }) = self.remove()
        else {
            return;
        };
        if let Some(flight) = &mut self.flight {
            flight.stale = true;
        }
        self.series = None;
        self.again = None;
        self.news = Some(Notice::info(RESTARTED));
        if kind == Kind::Software {
            // The limit was for the processor.
            self.cap = None;
        }
        let best = self
            .lost
            .take()
            .filter(|(_, best)| rank(*best) < rank(kind));
        self.lost = Some(best.unwrap_or((card, kind)));
        if self.trial.take().is_some() {
            // The device did not survive the time to confirm it.
            self.wish = self.confirmed();
            self.lost = None;
            self.news = Some(Notice::error(FAILED));
            self.excuse = Some(fault.to_string());
        } else if let (Fault::Memory, Some(lower)) = (fault, cheaper(self.view.settings.quality)) {
            // The same picture would not fit again.
            self.cap = Some(lower);
            self.news = Some(Notice::error(LOWERED));
        } else if !self.avoid.contains(&api) {
            self.losses
                .retain(|(_, then)| now.saturating_duration_since(*then) < LAPSE);
            self.losses.push((api, now));
            if self.losses.iter().filter(|(a, _)| *a == api).count() >= LOSSES {
                self.avoid.push(api);
                self.view.reason = Some(fault.to_string());
            }
        } else if !self.seen && !self.painted {
            self.fatal = Some(fault.to_string());
            return;
        } else if !self.plain {
            // Every interface failed again and again. The scene is what they have in common.
            self.plain = true;
        } else {
            // Do not open and lose devices in a busy circle.
            self.again = Some(now + PAUSE);
            self.settle();
            return;
        }
        self.series = Some(self.series(self.unasked()));
        self.settle();
    }

    /// Why a device is needed when nothing draws.
    fn unasked(&self) -> Cause {
        if self.seen { Cause::Loss } else { Cause::Start }
    }

    /// Obey a person.
    pub fn command(&mut self, command: Command) {
        if command == Command::Search {
            if self.search == Search::Idle {
                self.search = Search::Wanted;
                self.view.cards = None;
            }
            return;
        }
        self.view.notice = None;
        // A person changes something, so the scene gets another chance.
        self.plain = false;
        match command {
            Command::Apply(settings) => self.apply(&settings.repaired()),
            Command::Keep if self.trial.is_some() => self.keep(),
            Command::Back if self.trial.is_some() => self.back(),
            Command::Reset => self.reset(),
            Command::Keep | Command::Back | Command::Search => {}
        }
        self.settle();
    }

    /// Let time pass. Call this before the event loop goes to sleep.
    pub fn tick(&mut self, now: Instant) {
        if self.trial.is_some_and(|end| now >= end) {
            self.back();
        }
        let hangs = |flight: &&Flight| !flight.busy && now >= flight.since + PATIENCE;
        if let Some((number, api)) = (self.flight.as_ref())
            .filter(hangs)
            .map(|flight| (flight.number, flight.api))
        {
            // Nobody can stop the thread, but its result does not count any more.
            if !self.view.skipped.contains(&api) {
                self.view.skipped.push(api);
            }
            if let Some(series) = &mut self.series {
                // The same driver would not answer about another card either.
                let left = series.left.make_contiguous();
                left.sort_by_key(|attempt| convert::api(attempt.api) == api);
            }
            let guard = self.guard.clone();
            self.store.run(move || guard.skip(api));
            self.failed(number, SILENT.into());
        }
        if self.again.is_some_and(|at| now >= at) && self.series.is_none() && self.flight.is_none()
        {
            self.again = None;
            let cause = if self.device.is_some() {
                self.news = Some(Notice::info(RESTARTED));
                Cause::Recovery
            } else {
                Cause::Loss
            };
            self.series = Some(self.series(cause));
        }
        if matches!(self.search, Search::Running(since) if now >= since + PATIENCE) {
            // A driver hangs, but the device that draws is known without it.
            self.found(vec![]);
        }
        if self.store.failed() {
            self.say(Notice::error(UNSAVED));
        }
        self.settle();
    }

    /// When [`Self::tick`] has something to do without another event.
    pub fn wake(&self) -> Option<Instant> {
        let flight = self.flight.as_ref().filter(|flight| !flight.busy);
        let flight = flight.map(|flight| flight.since + PATIENCE);
        let search = match self.search {
            Search::Running(since) => Some(since + PATIENCE),
            Search::Idle | Search::Wanted => None,
        };
        let times = [self.trial, self.again, flight, search];
        times.into_iter().flatten().min()
    }

    /// The device handed a picture to the window.
    pub fn shown(&mut self, shown: &Shown, allocated: Option<u64>) {
        let Some(device) = &mut self.device else {
            return;
        };
        self.seen = true;
        device.pictures = device.pictures.saturating_add(1);
        let api = (device.pictures == PROOF).then_some(device.active.support.api);
        if let Some(numbers) = self.meter.add(shown) {
            let card = convert::native_card_id(&device.active.card);
            let usage = self.memory.usage(&card, shown.end);
            let memory = Memory {
                used: allocated,
                all: usage.map(|usage| usage.used),
                total: usage.map(|usage| usage.total),
            };
            self.view.memory = (memory != Memory::default()).then_some(memory);
            self.view.numbers = Some(numbers);
        }
        if let Some(numbers) = &mut self.view.numbers {
            (numbers.inner, numbers.outer) = (shown.inner, shown.outer);
        }
        if let Some(api) = api {
            self.finish(api);
        }
    }

    /// The device draws with this quality, which can be lower than the settings.
    pub fn drawn_with(&mut self, quality: render::Quality) {
        if let Some(device) = &mut self.device {
            device.active.quality = convert::quality(quality);
        }
    }

    /// Pictures per second of the screen with the window.
    pub fn on_screen(&mut self, millihertz: Option<u32>) {
        let rate = millihertz.map(|rate| rate.saturating_add(500) / 1000);
        let rate = rate.filter(|rate| *rate > 0);
        if self.view.screen != rate {
            self.view.screen = rate;
            self.settle();
        }
    }

    /// Whether to look for graphics cards now, and which drivers must not load for that.
    pub fn take_search(&mut self, now: Instant) -> Option<Vec<gpu::Api>> {
        if self.search != Search::Wanted {
            return None;
        }
        self.search = Search::Running(now);
        let used = self.device.as_ref().map(|d| d.active.support.api);
        let skipped = self.view.skipped.iter().copied();
        Some(
            skipped
                .filter(|api| Some(*api) != used)
                .map(convert::native_api)
                .collect(),
        )
    }

    /// The search is over.
    pub fn found(&mut self, mut cards: Vec<Card>) {
        self.search = Search::Idle;
        // The search leaves OpenGL and skipped interfaces out, but one of them may draw.
        if let Some(Device { active, .. }) = &self.device {
            let used = active.support.clone();
            match cards.iter_mut().find(|card| card.id.matches(&active.card)) {
                Some(card) if card.apis.iter().any(|support| support.api == used.api) => {}
                Some(card) => card.apis.push(used),
                None => cards.push(Card {
                    id: active.card.clone(),
                    kind: active.kind,
                    apis: vec![used],
                }),
            }
        }
        self.view.cards = Some(cards);
    }

    fn say(&mut self, notice: Notice) {
        self.view.notice = Some(notice.clone());
        self.message = Some(notice);
    }

    fn series(&self, cause: Cause) -> Series {
        let mut wish = self.wish.native();
        if cause == Cause::Recovery
            && let Some((card, _)) = &self.lost
        {
            wish.card
                .get_or_insert_with(|| convert::native_card_id(card));
        }
        let mut left = (self.attempts)(&wish, &self.avoided());
        if cfg!(windows) && self.taken {
            left.retain(|attempt| attempt.api != gpu::Api::Gl);
        }
        left.retain(|attempt| match cause {
            Cause::Start | Cause::Loss | Cause::Return => true,
            // Something draws, so only what was asked for is an improvement. Only a person who
            // names the processor wants it to draw.
            Cause::Choice => {
                wish.api.is_none_or(|api| attempt.api == api)
                    && attempt.card == wish.card
                    && (wish.card.is_some() || !attempt.software)
            }
            Cause::Recovery => attempt.card.is_some(),
        });
        Series {
            cause,
            left: left.into(),
            failures: vec![],
        }
    }

    fn avoided(&self) -> Vec<gpu::Api> {
        let all = self.view.skipped.iter().chain(&self.avoid);
        all.copied().map(convert::native_api).collect()
    }

    /// No attempt worked.
    fn exhausted(&mut self, now: Instant) {
        let Some(series) = self.series.take() else {
            return;
        };
        let first = series.failures.first().cloned();
        match series.cause {
            Cause::Start if self.painted => {
                // The person can already have work in the panels. The card may only be busy.
                self.view.reason = first.or_else(|| Some(SILENT.into()));
                self.again = Some(now + PAUSE);
                self.say(Notice::error(PLAIN));
            }
            Cause::Start => {
                self.fatal = Some(if series.failures.is_empty() {
                    SILENT.into()
                } else {
                    series.failures.join("; ")
                });
            }
            Cause::Loss => self.again = Some(now + PAUSE),
            Cause::Choice | Cause::Return => {
                self.view.reason = first;
                self.news = None;
                // Ask once more about the device that has to go on.
                self.trial = self.unconfirmed().then(|| now + TRIAL);
            }
            Cause::Recovery => {
                self.news = None;
                self.recoveries += 1;
                if self.recoveries < RECOVERIES {
                    self.again = Some(now + PAUSE * 3_u32.pow(self.recoveries));
                }
            }
        }
    }

    /// The driver of a job did not take the program down.
    fn finish(&mut self, api: Api) {
        let guard = self.guard.clone();
        self.store.run(move || guard.clear(api));
    }

    /// Forget the device and everything measured on it.
    fn remove(&mut self) -> Option<Active> {
        self.meter = Meter::default();
        self.memory.forget();
        (self.view.numbers, self.view.memory) = (None, None);
        let device = self.device.take()?;
        if device.pictures < PROOF {
            self.finish(device.active.support.api);
        }
        Some(device.active)
    }

    fn confirmed(&self) -> Wish {
        Wish {
            api: self.choice.api,
            card: self.choice.card.clone(),
        }
    }

    /// Whether the device does what `wish` asks for.
    fn serves(&self, wish: &Wish) -> bool {
        let Some(Device {
            active,
            wish: origin,
            ..
        }) = &self.device
        else {
            return false;
        };
        let api = wish.api.map_or_else(
            || {
                let preferred = || (self.attempts)(&wish.native(), &self.avoided());
                origin.api.is_none()
                    || (preferred().first())
                        .is_some_and(|first| convert::api(first.api) == active.support.api)
            },
            |api| api == active.support.api,
        );
        let card = wish.card.as_ref().map_or_else(
            || {
                let fastest = self.view.cards.as_ref().and_then(|cards| cards.first());
                origin.card.is_none() || fastest.is_some_and(|card| card.id.matches(&active.card))
            },
            |card| card.matches(&active.card),
        );
        api && card
    }

    fn served(&self) -> bool {
        self.serves(&self.wish)
    }

    /// Whether a person still has to say that the device draws a correct picture.
    fn unconfirmed(&self) -> bool {
        (self.device.as_ref())
            .is_some_and(|device| device.wish != self.confirmed() && self.serves(&device.wish))
    }

    fn apply(&mut self, new: &Settings) {
        let old = self.view.settings.clone();
        let mut choice = self.choice.clone();
        choice.note(&old, new);
        self.remember(choice);
        if new.quality != old.quality {
            // A person who sees the picture knows better.
            self.cap = None;
        }
        let wish = Wish {
            api: new.api,
            card: new.card.clone(),
        };
        // The same settings again are the wish for another attempt.
        if wish != self.wish || *new == old && !self.served() {
            self.want(wish);
        }
    }

    fn reset(&mut self) {
        self.cap = None;
        self.remember(Choice {
            card: self.choice.card.clone(),
            api: self.choice.api,
            ..Choice::default()
        });
        if self.wish != Wish::default() {
            self.want(Wish::default());
        }
    }

    /// Remember what draws, because a person confirmed it.
    fn keep(&mut self) {
        self.trial = None;
        let Some(device) = &self.device else {
            return;
        };
        self.wish = device.wish.clone();
        self.view.reason = None;
        self.remember(Choice {
            card: self.wish.card.clone(),
            api: self.wish.api,
            ..self.choice.clone()
        });
    }

    /// Return to the last confirmed card and interface.
    fn back(&mut self) {
        self.want(self.confirmed());
        if self.series.is_some() {
            self.news = Some(Notice::info(RETURNED));
        }
    }

    fn remember(&mut self, choice: Choice) {
        if self.choice != choice {
            self.choice = choice.clone();
            self.store.save(choice);
        }
    }

    /// Let another card or interface draw.
    fn want(&mut self, wish: Wish) {
        self.wish = wish;
        if let Some(api) = self.wish.api {
            self.avoid.retain(|other| *other != api);
            if self.view.skipped.contains(&api) {
                self.view.skipped.retain(|other| *other != api);
                let guard = self.guard.clone();
                self.store.run(move || guard.forgive(api));
            }
        }
        match &mut self.flight {
            Some(flight) if flight.busy => self.abandon(),
            Some(flight) => flight.stale = true,
            None => {}
        }
        self.series = None;
        self.lost = None;
        self.again = None;
        self.news = None;
        self.excuse = None;
        self.view.reason = None;
        if self.served() {
            return self.rename(self.trial.is_none());
        }
        let returns = self.trial.take().is_some() && self.wish == self.confirmed();
        self.series = Some(self.series(if self.device.is_none() {
            // The choice came in the last picture of a device that failed. If it does not
            // start, anything else has to.
            self.unasked()
        } else if returns {
            Cause::Return
        } else {
            Cause::Choice
        }));
    }

    /// The device already does what is wanted now, for example because a person chose the
    /// fastest card by its name. `known` says whether somebody confirmed its picture.
    fn rename(&mut self, known: bool) {
        if let Some(device) = &mut self.device {
            device.wish = self.wish.clone();
        }
        if known || !self.unconfirmed() {
            self.keep();
        }
    }

    /// Combine the choice of a person with what suits the computer.
    fn settle(&mut self) {
        let kind = self.device.as_ref().map(|device| device.active.kind);
        self.view.suggested = match kind {
            // Before the first device the usual picture is the best guess.
            None | Some(Kind::Discrete) => Level::High,
            Some(Kind::Integrated | Kind::Other) => Level::Medium,
            Some(Kind::Software) => Level::Low,
        };
        let usual = Settings::default();
        let quality = (self.choice.quality).unwrap_or_else(|| self.view.suggested.quality());
        // Continuous motion at the speed of the screen is worth its power only on a fast card.
        let rate = (self.view.screen)
            .filter(|_| kind == Some(Kind::Discrete))
            .map(|rate| u16::try_from(rate.clamp(60, 1000)).unwrap_or(60));
        self.view.settings = Settings {
            card: self.wish.card.clone(),
            api: self.wish.api,
            quality: self.cap.map_or(quality, |cap| least(quality, cap)),
            limit: self.choice.limit.unwrap_or(rate.or(usual.limit)),
            vsync: self.choice.vsync.unwrap_or(usual.vsync),
            overlay: self.choice.overlay.unwrap_or(usual.overlay),
        }
        .repaired();
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        // Somebody who closes the window because a driver hangs must not wait for it again.
        let hangs = |flight: &Flight| !flight.busy && flight.since.elapsed() > PATIENCE / 3;
        if !self.flight.as_ref().is_some_and(hangs) {
            self.guard.close();
        }
    }
}

/// Position from the fastest kind of card to the slowest.
fn rank(kind: Kind) -> u8 {
    match kind {
        Kind::Discrete => 0,
        Kind::Integrated => 1,
        Kind::Other => 2,
        Kind::Software => 3,
    }
}

/// The cheaper option of both everywhere.
fn least(a: Quality, b: Quality) -> Quality {
    let side = |shadows| {
        let quality = Quality { shadows, ..a };
        convert::native_quality(quality).shadows.side()
    };
    Quality {
        scale: a.scale.min(b.scale),
        upscaler: if b.upscaler == Upscaler::Bilinear {
            b.upscaler
        } else {
            a.upscaler
        },
        samples: a.samples.min(b.samples),
        shadows: if side(b.shadows) < side(a.shadows) {
            b.shadows
        } else {
            a.shadows
        },
        ..a
    }
}

/// The next picture that needs less memory, or none below the simplest one.
fn cheaper(quality: Quality) -> Option<Quality> {
    let simplest = Quality {
        scale: 50,
        samples: 1,
        shadows: Shadows::Off,
        ..quality
    };
    [Level::Low.quality(), simplest]
        .into_iter()
        .map(|limit| least(quality, limit))
        .find(|lower| *lower != quality)
}

#[cfg(test)]
mod tests;

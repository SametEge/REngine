//! A computer made of data: its cards, what their drivers refuse and a person in front of it.

use std::{fs, sync::mpsc};

use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;

const MS: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);

struct Model {
    name: &'static str,
    kind: Kind,
    apis: &'static [Api],
}

/// The fastest one first, which is what a driver answers without another wish.
const MODELS: [Model; 3] = [
    Model {
        name: "RTX",
        kind: Kind::Discrete,
        apis: &[Api::Vulkan, Api::Dx12],
    },
    Model {
        name: "Radeon",
        kind: Kind::Integrated,
        apis: &[Api::Vulkan, Api::Dx12],
    },
    Model {
        name: "WARP",
        kind: Kind::Software,
        apis: &[Api::Dx12],
    },
];

fn id(name: &str) -> CardId {
    CardId {
        name: name.into(),
        ..CardId::default()
    }
}

fn support(api: Api) -> Support {
    Support {
        api,
        driver: "1.0".into(),
        samples: vec![1, 4],
        timing: true,
        rays: false,
    }
}

/// The order of attempts on Windows, so that every platform tests the same.
fn windows(wish: &gpu::Wish, avoid: &[gpu::Api]) -> Vec<Attempt> {
    let mut apis = [gpu::Api::Vulkan, gpu::Api::Dx12, gpu::Api::Gl];
    apis.sort_by_key(|api| (avoid.contains(api), wish.api != Some(*api)));
    let attempt = |api, card: Option<&gpu::CardId>, software| Attempt {
        api,
        card: card.cloned(),
        software,
    };
    let mut all = vec![];
    if let Some(card) = &wish.card {
        let native = apis.iter().filter(|api| **api != gpu::Api::Gl);
        all.extend(native.map(|&api| attempt(api, Some(card), true)));
    }
    all.extend(apis.map(|api| attempt(api, None, false)));
    all.extend(apis.map(|api| attempt(api, None, true)));
    all
}

struct Computer {
    graphics: Graphics,
    now: Instant,
    /// Cards that do not start with an interface at the moment.
    broken: Vec<(&'static str, Api)>,
    /// What workers tried. OpenGL is left out, because no card here offers it.
    tried: Vec<(Api, Option<String>)>,
}

impl Computer {
    fn new(root: Option<&Path>) -> Self {
        let mut graphics = Graphics::open(root);
        graphics.attempts = windows;
        Self {
            graphics,
            now: Instant::now(),
            broken: vec![],
            tried: vec![],
        }
    }

    /// Open the editor and let it draw until the start is over.
    fn start(root: Option<&Path>) -> Self {
        let mut pc = Self::new(root);
        pc.graphics.begin();
        pc.run();
        pc.draw(3);
        pc
    }

    /// Nothing starts with these cards any more.
    fn break_cards(&mut self, names: &[&'static str]) {
        for &name in names {
            self.broken.extend([(name, Api::Vulkan), (name, Api::Dx12)]);
        }
    }

    /// Do the work of one worker. Returns whether its device draws from now on.
    fn work(&mut self, job: Job) -> bool {
        let api = convert::api(job.attempt.api);
        let wanted = job.attempt.card.as_ref().map(convert::card_id);
        if api != Api::Gl {
            let name = wanted.as_ref().map(|card| card.name.clone());
            self.tried.push((api, name));
        }
        self.graphics.guard().arm(api);
        let model = MODELS.iter().find(|model| {
            model.apis.contains(&api)
                && !self.broken.contains(&(model.name, api))
                && match &wanted {
                    Some(card) => id(model.name).matches(card),
                    None => job.attempt.software || model.kind != Kind::Software,
                }
        });
        if let Some(model) = model {
            let active = Active {
                card: id(model.name),
                kind: model.kind,
                support: support(api),
                quality: convert::quality(job.quality),
            };
            self.graphics.opened(job.number, active, self.now)
        } else {
            let error = format!("{} refused", api.label());
            self.graphics.failed(job.number, error);
            false
        }
    }

    /// Do the work of the event loop until nothing is left to open.
    fn run(&mut self) {
        while let Some(job) = self.graphics.next(self.now) {
            self.work(job);
        }
    }

    fn draw(&mut self, pictures: u32) {
        for _ in 0..pictures {
            let start = self.now;
            self.now += MS * 10;
            let shown = Shown {
                due: start,
                start,
                end: self.now,
                processor: MS * 2,
                work: None,
                inner: [770, 580],
                outer: [1000, 750],
            };
            self.graphics.shown(&shown, Some(1 << 20));
        }
    }

    fn wait(&mut self, time: Duration) {
        self.now += time;
        self.graphics.tick(self.now);
        self.run();
    }

    fn fail(&mut self, fault: &Fault) {
        self.graphics.fault(fault, self.now);
        self.run();
    }

    /// Change the settings like the page does and wait for the result.
    fn change(&mut self, edit: impl FnOnce(&mut Settings)) {
        self.click(edit);
        self.run();
    }

    fn click(&mut self, edit: impl FnOnce(&mut Settings)) {
        let mut settings = self.graphics.settings().clone();
        edit(&mut settings);
        self.graphics.command(Command::Apply(settings));
    }

    fn view(&self) -> View {
        self.graphics.view(self.now)
    }

    fn drawing(&self) -> Option<(String, Api)> {
        let active = self.view().active?;
        Some((active.card.name, active.support.api))
    }

    #[track_caller]
    fn draws(&self, name: &str, api: Api) {
        assert_eq!(self.drawing(), Some((name.into(), api)));
        assert!(!self.view().busy);
    }

    fn told(&mut self) -> Option<String> {
        let notice = self.graphics.take_message()?;
        Some(notice.text.into_owned())
    }

    /// Wait for the thread that writes files.
    fn flush(&mut self) -> Test {
        let (sender, done) = mpsc::channel();
        self.graphics.store.run(move || {
            let _ = sender.send(());
        });
        Ok(done.recv()?)
    }
}

fn lost() -> Fault {
    Fault::Lost("removed".into())
}

fn saved(root: &Path) -> Result<String, std::io::Error> {
    fs::read_to_string(root.join("settings/graphics.json"))
}

fn note(root: &Path) -> Result<String, std::io::Error> {
    fs::read_to_string(root.join("settings/graphics-start.json"))
}

#[cfg(windows)]
#[test]
fn the_attempts_of_these_tests_are_those_of_the_renderer() {
    let card = Some(convert::native_card_id(&id("RTX")));
    for api in [None, Some(gpu::Api::Vulkan), Some(gpu::Api::Dx12)] {
        for card in [&None, &card] {
            for avoid in [&[][..], &[gpu::Api::Vulkan], &[gpu::Api::Dx12]] {
                let card = card.clone();
                let wish = gpu::Wish { api, card };
                assert_eq!(windows(&wish, avoid), gpu::attempts(&wish, avoid));
            }
        }
    }
}

#[test]
fn a_profile_without_settings_starts_with_the_fastest_card_and_writes_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::new(Some(dir.path()));
    // An editor from before these settings drew exactly this.
    assert_eq!(*pc.graphics.settings(), Settings::default());
    pc.graphics.begin();
    assert!(pc.view().busy && pc.graphics.blind());
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.tried, [(Api::Vulkan, None)]);
    assert_eq!(pc.view().suggested, Level::High);
    assert_eq!(*pc.graphics.settings(), Settings::default());
    assert_eq!((pc.view().trial, pc.told()), (None, None));
    drop(pc);
    assert!(saved(dir.path()).is_err());
    Ok(())
}

#[test]
fn a_start_goes_on_until_something_draws() {
    let mut pc = Computer::new(None);
    pc.broken = vec![("RTX", Api::Vulkan), ("Radeon", Api::Vulkan)];
    pc.graphics.begin();
    pc.run();
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.told(), None);

    // Without a driver for any card the processor draws, and a lighter picture suits it.
    let mut pc = Computer::new(None);
    pc.break_cards(&["RTX", "Radeon"]);
    pc.graphics.begin();
    pc.run();
    pc.draws("WARP", Api::Dx12);
    assert_eq!(pc.told().as_deref(), Some(PROCESSOR));
    assert_eq!(pc.view().suggested, Level::Low);
    assert_eq!(pc.graphics.settings().quality, Level::Low.quality());
    // It never drew before, so there is nothing to wait for.
    pc.draw(10);
    pc.wait(SECOND * 600);
    pc.draws("WARP", Api::Dx12);
    assert_eq!(pc.graphics.wake(), None);

    // Then the editor says why it cannot start.
    let mut pc = Computer::new(None);
    pc.break_cards(&["RTX", "Radeon", "WARP"]);
    pc.graphics.begin();
    pc.run();
    assert_eq!(pc.drawing(), None);
    let fatal = pc.graphics.take_fatal();
    let text = "Vulkan refused; Direct3D 12 refused; OpenGL refused";
    assert!(fatal.is_some_and(|reasons| reasons.starts_with(text)));
    assert_eq!(pc.graphics.take_fatal(), None);
}

#[test]
fn another_interface_starts_beside_the_old_one_and_is_saved_after_a_yes() -> Test {
    let dir = tempfile::tempdir()?;
    let root = Some(dir.path());
    let mut pc = Computer::start(root);
    pc.click(|s| s.api = Some(Api::Dx12));
    let job = pc.graphics.next(pc.now).ok_or("no job")?;
    assert_eq!(job.attempt.api, gpu::Api::Dx12);
    // The old device draws until the new one has drawn its first picture.
    assert_eq!(pc.drawing(), Some(("RTX".into(), Api::Vulkan)));
    assert!(pc.view().busy && !pc.graphics.blind());
    assert_eq!(pc.graphics.next(pc.now), None, "one at a time");
    assert!(pc.work(job));
    pc.run();
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.view().trial, Some(15));
    pc.wait(SECOND * 9 + MS * 500);
    assert_eq!(pc.view().trial, Some(6));
    pc.flush()?;
    assert!(saved(dir.path()).is_err(), "saved before the answer");
    pc.graphics.command(Command::Keep);
    assert_eq!(pc.view().trial, None);
    pc.wait(SECOND * 600);
    pc.draws("RTX", Api::Dx12);
    drop(pc);
    assert_eq!(saved(dir.path())?, r#"{"api":"dx12"}"#);

    // The next start does not ask again.
    let mut pc = Computer::start(root);
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.tried, [(Api::Dx12, None)]);
    assert_eq!((pc.view().trial, pc.told()), (None, None));
    Ok(())
}

#[test]
fn without_a_yes_the_previous_card_returns() -> Test {
    let dir = tempfile::tempdir()?;
    for early in [true, false] {
        let mut pc = Computer::start(Some(dir.path()));
        pc.change(|s| s.card = Some(id("Radeon")));
        pc.draws("Radeon", Api::Vulkan);
        assert_eq!(pc.view().suggested, Level::Medium);
        pc.draw(5);
        if early {
            pc.graphics.command(Command::Back);
            pc.run();
        } else {
            assert_eq!(pc.graphics.wake(), Some(pc.now - MS * 50 + TRIAL));
            // Somebody who cannot see the picture just waits.
            pc.wait(TRIAL);
        }
        pc.draws("RTX", Api::Vulkan);
        assert_eq!(pc.told().as_deref(), Some(RETURNED));
        assert_eq!(pc.graphics.settings().card, None);
        assert_eq!((pc.view().trial, pc.graphics.wake()), (None, None));
        drop(pc);
        assert!(saved(dir.path()).is_err());
    }
    Ok(())
}

#[test]
fn a_device_that_fails_before_the_yes_gives_way_to_the_previous_one() {
    for fault in [lost(), Fault::Memory] {
        let mut pc = Computer::start(None);
        pc.change(|s| s.api = Some(Api::Dx12));
        assert!(pc.view().trial.is_some());
        pc.fail(&fault);
        pc.draws("RTX", Api::Vulkan);
        // Nobody may think that only the answer was missing.
        assert_eq!(pc.told().as_deref(), Some(FAILED));
        assert_eq!(pc.view().reason, Some(fault.to_string()));
        assert_eq!(pc.graphics.settings().api, None);
        // The picture stays, because it always worked with this device.
        assert_eq!(pc.graphics.settings().quality, Level::High.quality());
        assert_eq!(pc.view().trial, None);
        pc.change(|s| s.api = Some(Api::Dx12));
        assert_eq!(pc.view().reason, None, "the next attempt starts afresh");
    }
}

#[test]
fn a_previous_device_that_does_not_return_leaves_the_new_one_with_the_question() {
    let mut pc = Computer::start(None);
    pc.change(|s| s.api = Some(Api::Dx12));
    pc.broken = vec![("RTX", Api::Vulkan), ("Radeon", Api::Vulkan)];
    pc.broken.push(("RTX", Api::Dx12));
    pc.broken.push(("Radeon", Api::Dx12));
    pc.broken.push(("WARP", Api::Dx12));
    pc.graphics.command(Command::Back);
    pc.run();
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.view().trial, Some(15));
    pc.graphics.command(Command::Keep);
    assert_eq!(pc.graphics.settings().api, Some(Api::Dx12));
    pc.wait(SECOND * 60);
    pc.draws("RTX", Api::Dx12);
}

#[test]
fn a_choice_that_does_not_start_changes_nothing_but_the_explanation() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.break_cards(&["Radeon"]);
    pc.tried.clear();
    pc.change(|s| s.card = Some(id("Radeon")));
    pc.draws("RTX", Api::Vulkan);
    // Only what was asked for was tried, with both interfaces.
    let radeon = Some("Radeon".to_owned());
    assert_eq!(
        pc.tried,
        [(Api::Vulkan, radeon.clone()), (Api::Dx12, radeon)]
    );
    let view = pc.view();
    assert_eq!(view.settings.card, Some(id("Radeon")));
    assert_eq!(view.reason.as_deref(), Some("Vulkan refused"));
    assert_eq!((view.trial, pc.graphics.wake()), (None, None));
    pc.flush()?;
    assert!(saved(dir.path()).is_err());

    // A change of something else does not start it again.
    pc.tried.clear();
    pc.change(|s| s.overlay = true);
    assert!(pc.tried.is_empty() && pc.view().reason.is_some());
    // "Try again" sends the same settings.
    pc.change(|_| ());
    assert_eq!(pc.tried.len(), 2);
    pc.broken.clear();
    pc.change(|_| ());
    pc.draws("Radeon", Api::Vulkan);
    assert_eq!((pc.view().reason, pc.view().trial), (None, Some(15)));
    pc.graphics.command(Command::Keep);
    drop(pc);
    let text = saved(dir.path())?;
    assert!(text.contains("Radeon") && text.contains(r#""overlay":true"#));
    assert!(!text.contains("quality") && !text.contains("limit"));
    Ok(())
}

#[test]
fn a_saved_card_that_is_gone_is_kept_for_its_return() -> Test {
    let dir = tempfile::tempdir()?;
    let root = Some(dir.path());
    let mut pc = Computer::start(root);
    pc.change(|s| s.card = Some(id("Radeon")));
    pc.graphics.command(Command::Keep);
    drop(pc);
    let mut pc = Computer::new(root);
    pc.break_cards(&["Radeon"]);
    pc.graphics.begin();
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.view().settings.card, Some(id("Radeon")));
    assert_eq!(pc.view().reason.as_deref(), Some("Vulkan refused"));
    // Nobody asked for this device, so there is nothing to confirm.
    assert_eq!(pc.view().trial, None);
    pc.change(|s| s.overlay = true);
    drop(pc);
    Computer::start(root).draws("Radeon", Api::Vulkan);
    Ok(())
}

#[test]
fn everything_but_the_device_applies_to_the_running_one() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.tried.clear();
    let quality = Quality {
        scale: 67,
        samples: 1,
        ..Quality::default()
    };
    pc.change(|s| s.quality = quality);
    pc.change(|s| s.limit = None);
    pc.change(|s| s.vsync = false);
    assert_eq!(pc.tried, []);
    assert_eq!(pc.graphics.quality(), convert::native_quality(quality));
    let settings = pc.graphics.settings();
    assert_eq!((settings.limit, settings.vsync), (None, false));
    // Another person at the same computer finds them again.
    drop(pc);
    let pc = Computer::start(Some(dir.path()));
    let settings = pc.graphics.settings();
    assert_eq!(settings.quality, quality);
    assert_eq!((settings.limit, settings.vsync), (None, false));
    assert!(!settings.overlay);
    Ok(())
}

#[test]
fn a_named_card_that_already_draws_is_saved_without_a_restart() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.tried.clear();
    pc.change(|s| s.card = Some(id("RTX")));
    pc.change(|s| s.api = Some(Api::Vulkan));
    pc.draws("RTX", Api::Vulkan);
    assert_eq!((pc.view().trial, pc.tried.len()), (None, 0));
    pc.flush()?;
    let text = saved(dir.path())?;
    assert!(text.contains("RTX") && text.contains("vulkan"));
    // The way back needs the list of cards to know that this is the fastest one.
    pc.change(|s| s.api = None);
    pc.graphics.found(vec![Card {
        id: id("RTX"),
        kind: Kind::Discrete,
        apis: vec![support(Api::Vulkan)],
    }]);
    pc.change(|s| s.card = None);
    pc.draws("RTX", Api::Vulkan);
    assert_eq!((pc.view().trial, pc.tried.len()), (None, 0));
    drop(pc);
    assert_eq!(saved(dir.path())?, "{}");
    Ok(())
}

#[test]
fn a_lost_device_is_replaced_and_the_numbers_start_again() {
    let mut pc = Computer::start(None);
    pc.draw(150);
    assert!(pc.view().numbers.is_some() && pc.view().memory.is_some());
    pc.graphics.fault(&lost(), pc.now);
    assert!(pc.graphics.blind() && pc.view().busy);
    assert_eq!(pc.told(), None, "nobody could read it");
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.told().as_deref(), Some(RESTARTED));
    let view = pc.view();
    assert_eq!((view.numbers, view.memory, view.trial), (None, None, None));
    // A second report about the same device does nothing.
    let mut pc = Computer::new(None);
    pc.graphics.fault(&lost(), pc.now);
    assert_eq!(pc.graphics.next(pc.now), None);
}

#[test]
fn a_slower_card_only_draws_until_the_fast_one_is_back() {
    let card = |pc: &Computer| pc.drawing().map(|(name, _)| name);
    for (gone, stand_in) in [(&["RTX"][..], "Radeon"), (&["RTX", "Radeon"], "WARP")] {
        let mut pc = Computer::start(None);
        pc.change(|s| s.quality = Level::Ultra.quality());
        // Its driver is being updated.
        pc.break_cards(gone);
        pc.fail(&lost());
        assert_eq!(card(&pc).as_deref(), Some(stand_in));
        let slow = stand_in == "WARP";
        let (level, text) = if slow {
            (Level::Low, PROCESSOR)
        } else {
            (Level::Ultra, RESTARTED)
        };
        assert_eq!(pc.told().as_deref(), Some(text));
        assert_eq!(pc.graphics.settings().quality, level.quality());
        pc.draw(10);
        // The first search is too early.
        pc.tried.clear();
        pc.wait(PAUSE);
        let rtx = Some("RTX".to_owned());
        assert_eq!(pc.tried, [(Api::Vulkan, rtx.clone()), (Api::Dx12, rtx)]);
        assert_eq!(card(&pc).as_deref(), Some(stand_in));
        assert_eq!(pc.told(), None, "a search in the background is not news");
        pc.broken.clear();
        pc.wait(PAUSE * 2);
        assert_eq!(card(&pc).as_deref(), Some(stand_in));
        pc.wait(PAUSE);
        pc.draws("RTX", Api::Vulkan);
        assert_eq!(pc.told().as_deref(), Some(RESTARTED));
        // The person chose the finest picture, and this card can draw it.
        assert_eq!(pc.graphics.settings().quality, Level::Ultra.quality());
        assert_eq!((pc.graphics.wake(), pc.view().trial), (None, None));
    }
}

#[test]
fn a_card_that_never_comes_back_is_not_searched_for_ever() {
    let mut pc = Computer::start(None);
    pc.break_cards(&["RTX"]);
    pc.fail(&lost());
    pc.tried.clear();
    for _ in 0..200 {
        pc.wait(SECOND * 5);
    }
    assert_eq!(pc.tried.len(), 2 * RECOVERIES as usize);
    pc.draws("Radeon", Api::Vulkan);
    // A person can still ask for it.
    pc.broken.clear();
    pc.change(|s| s.card = Some(id("RTX")));
    pc.draws("RTX", Api::Vulkan);
}

#[test]
fn a_full_memory_lowers_the_picture_and_not_the_saved_choice() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.change(|s| s.quality = Level::Ultra.quality());
    pc.fail(&Fault::Memory);
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.told().as_deref(), Some(LOWERED));
    let ultra = Level::Ultra.quality();
    assert_eq!(
        pc.graphics.settings().quality,
        least(ultra, Level::Low.quality())
    );
    // The sharper way of enlarging needs another picture on the card.
    assert_eq!(pc.graphics.settings().quality.upscaler, Upscaler::Bilinear);
    pc.fail(&Fault::Memory);
    let least = pc.graphics.settings().quality;
    assert_eq!((least.scale, least.samples), (50, 1));
    assert_eq!(least.shadows, Shadows::Off);
    // Nothing is left to save, so it counts as a device that fails.
    pc.told();
    pc.fail(&Fault::Memory);
    assert_eq!(pc.told().as_deref(), Some(RESTARTED));
    // The next start tries the choice of the person again.
    pc.flush()?;
    let again = Computer::start(Some(dir.path()));
    assert_eq!(again.graphics.settings().quality, ultra);
    // So does the person who chooses a picture now.
    pc.change(|s| s.quality = Level::Medium.quality());
    assert_eq!(pc.graphics.settings().quality, Level::Medium.quality());
    Ok(())
}

#[test]
fn a_full_memory_before_the_first_picture_ends_too() {
    let mut pc = Computer::new(None);
    pc.graphics.begin();
    pc.run();
    let mut faults = 0;
    while !pc.graphics.blind() && faults < 50 {
        pc.fail(&Fault::Memory);
        faults += 1;
    }
    // Two lighter pictures, three losses of each interface and the last resort.
    assert_eq!(faults, 9);
    assert_eq!(pc.graphics.take_fatal(), Some(Fault::Memory.to_string()));
}

#[test]
fn a_scene_that_no_device_survives_leaves_the_panels() {
    let mut pc = Computer::start(None);
    let rejected = Fault::Rejected("bad buffer".into());
    let mut order = vec![];
    while !pc.graphics.plain() {
        assert!(order.len() < 20, "{order:?}");
        pc.fail(&rejected);
        order.extend(pc.drawing().map(|(_, api)| api));
        pc.draw(2);
    }
    // Three losses of each interface, and one more with the preferred one.
    let (v, d) = (Api::Vulkan, Api::Dx12);
    assert_eq!(order, [v, v, d, d, d, v, v]);
    assert_eq!(pc.told().as_deref(), Some(PLAIN));
    pc.draw(500);
    // If not even the panels survive, the pauses keep the computer usable.
    pc.fail(&rejected);
    assert!(pc.graphics.blind() && !pc.view().busy);
    assert_eq!(pc.graphics.wake(), Some(pc.now + PAUSE));
    pc.wait(PAUSE - MS);
    assert!(pc.graphics.blind());
    pc.wait(MS);
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.told().as_deref(), Some(PLAIN));
    // Any change of the settings gives the scene another chance.
    pc.change(|s| s.quality = Level::Low.quality());
    assert!(!pc.graphics.plain());
}

#[test]
fn losses_hours_apart_say_nothing_about_an_interface() {
    let mut pc = Computer::start(None);
    for _ in 0..10 {
        pc.wait(LAPSE);
        pc.fail(&lost());
        pc.draws("RTX", Api::Vulkan);
    }
}

#[test]
fn a_silent_driver_is_given_up_and_skipped_until_somebody_chooses_it() -> Test {
    let dir = tempfile::tempdir()?;
    let root = Some(dir.path());
    let mut pc = Computer::new(root);
    pc.graphics.begin();
    let silent = pc.graphics.next(pc.now).ok_or("no job")?;
    assert_eq!(pc.graphics.wake(), Some(pc.now + PATIENCE));
    pc.wait(PATIENCE - MS);
    assert!(pc.graphics.expects(silent.number) && pc.graphics.blind());
    pc.wait(MS);
    pc.draws("RTX", Api::Dx12);
    pc.draw(3);
    assert_eq!(pc.view().skipped, [Api::Vulkan]);
    // Its answer comes too late.
    assert!(!pc.graphics.expects(silent.number));
    assert!(!pc.work(silent));
    pc.draws("RTX", Api::Dx12);
    drop(pc);

    let mut pc = Computer::start(root);
    assert_eq!(pc.view().skipped, [Api::Vulkan]);
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.tried, [(Api::Dx12, None)]);
    // Defaults do not bring it back, because it could take unsaved work with it.
    pc.graphics.command(Command::Reset);
    pc.run();
    pc.draws("RTX", Api::Dx12);
    pc.change(|s| s.api = Some(Api::Vulkan));
    pc.draws("RTX", Api::Vulkan);
    pc.graphics.command(Command::Keep);
    pc.draw(3);
    assert_eq!(pc.view().skipped, []);
    drop(pc);
    assert_eq!(note(dir.path())?, r#"{"starting":[],"skipped":[]}"#);
    Computer::start(root).draws("RTX", Api::Vulkan);
    Ok(())
}

#[test]
fn a_driver_that_took_the_editor_down_is_not_loaded_by_the_next_start() -> Test {
    let dir = tempfile::tempdir()?;
    let root = Some(dir.path());
    // The process ended in the middle of its start.
    Guard::open(root).arm(Api::Vulkan);
    let mut pc = Computer::start(root);
    pc.draws("RTX", Api::Dx12);
    assert_eq!((pc.view().skipped, pc.told()), (vec![Api::Vulkan], None));
    // The search for cards leaves it alone as well.
    pc.graphics.command(Command::Search);
    assert_eq!(
        pc.graphics.take_search(pc.now),
        Some(vec![gpu::Api::Vulkan])
    );
    assert_eq!(pc.graphics.take_search(pc.now), None);
    Ok(())
}

#[test]
fn a_start_is_over_after_three_pictures() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::new(Some(dir.path()));
    pc.graphics.begin();
    pc.run();
    pc.draw(2);
    pc.flush()?;
    // Another editor could not read a locked file, and this one has not finished its start.
    let half = Guard::open(Some(dir.path()));
    assert_eq!(half.skipped(), []);
    assert!(note(dir.path()).map_or(true, |text| text.contains("vulkan")));
    pc.draw(1);
    pc.flush()?;
    assert_eq!(note(dir.path())?, r#"{"starting":[],"skipped":[]}"#);
    // A crash from now on is not the fault of the start.
    std::mem::forget(pc);
    assert_eq!(Guard::open(Some(dir.path())).skipped(), []);
    Ok(())
}

#[test]
fn a_window_that_closes_during_the_start_blames_only_a_silent_driver() -> Test {
    for (age, skipped) in [(MS * 100, &[][..]), (PATIENCE / 2, &[Api::Vulkan])] {
        let dir = tempfile::tempdir()?;
        let mut pc = Computer::new(Some(dir.path()));
        pc.graphics.begin();
        let begin = Instant::now()
            .checked_sub(age)
            .ok_or("the system just booted")?;
        assert!(pc.graphics.next(begin).is_some());
        pc.graphics.guard().arm(Api::Vulkan);
        drop(pc);
        assert_eq!(Guard::open(Some(dir.path())).skipped(), skipped);
    }
    Ok(())
}

#[test]
fn a_change_of_mind_does_not_wait_for_the_device_that_is_opening() -> Test {
    let mut pc = Computer::start(None);
    pc.click(|s| s.api = Some(Api::Dx12));
    let first = pc.graphics.next(pc.now).ok_or("no job")?;
    // The person goes back to the device that still draws.
    pc.click(|s| s.api = None);
    assert!(pc.view().busy);
    assert!(!pc.work(first), "a device that nobody wants");
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!((pc.view().trial, pc.told()), (None, None));
    // Or to a third one.
    pc.click(|s| s.api = Some(Api::Dx12));
    let second = pc.graphics.next(pc.now).ok_or("no job")?;
    pc.click(|s| s.card = Some(id("Radeon")));
    assert!(!pc.work(second));
    pc.run();
    pc.draws("Radeon", Api::Dx12);
    Ok(())
}

#[test]
fn a_device_that_opens_while_the_old_one_fails_is_welcome() -> Test {
    let mut pc = Computer::start(None);
    pc.click(|s| s.api = Some(Api::Dx12));
    let job = pc.graphics.next(pc.now).ok_or("no job")?;
    pc.graphics.fault(&lost(), pc.now);
    // The remains of the old device must not wait for the new one.
    assert_eq!(pc.graphics.next(pc.now), None);
    assert!(pc.work(job));
    pc.run();
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.told().as_deref(), Some(RESTARTED));
    assert_eq!(pc.view().trial, Some(15));
    Ok(())
}

#[test]
fn defaults_return_everything_and_ask_only_about_another_device() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.change(|s| s.api = Some(Api::Dx12));
    pc.graphics.command(Command::Keep);
    pc.change(|s| {
        s.quality = Level::Low.quality();
        s.limit = Some(30);
        s.overlay = true;
    });
    pc.graphics.command(Command::Reset);
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(*pc.graphics.settings(), Settings::default());
    assert_eq!(pc.view().trial, Some(15));
    pc.flush()?;
    // Until the answer the old device stays the saved one.
    assert_eq!(saved(dir.path())?, r#"{"api":"dx12"}"#);
    pc.graphics.command(Command::Keep);
    drop(pc);
    assert_eq!(saved(dir.path())?, "{}");
    let mut pc = Computer::start(Some(dir.path()));
    pc.tried.clear();
    pc.graphics.command(Command::Reset);
    pc.run();
    assert_eq!((pc.view().trial, pc.tried.len()), (None, 0));
    Ok(())
}

#[test]
fn the_usual_limit_follows_the_screen_of_a_fast_card() {
    let mut pc = Computer::start(None);
    let limit = |pc: &Computer| pc.graphics.settings().limit;
    assert_eq!((limit(&pc), pc.view().screen), (Some(60), None));
    pc.graphics.on_screen(Some(143_981));
    assert_eq!((limit(&pc), pc.view().screen), (Some(144), Some(144)));
    // The window moved to another screen, or the computer shares a screen of 24 Hz.
    pc.graphics.on_screen(Some(59_940));
    assert_eq!(limit(&pc), Some(60));
    pc.graphics.on_screen(Some(23_976));
    assert_eq!((limit(&pc), pc.view().screen), (Some(60), Some(24)));
    pc.graphics.on_screen(Some(0));
    assert_eq!((limit(&pc), pc.view().screen), (Some(60), None));
    pc.graphics.on_screen(Some(240_000));
    // Built-in graphics should not work four times as much for the same picture.
    pc.change(|s| s.card = Some(id("Radeon")));
    assert_eq!(limit(&pc), Some(60));
    pc.graphics.command(Command::Back);
    pc.run();
    assert_eq!(limit(&pc), Some(240));
    pc.change(|s| s.limit = Some(90));
    pc.graphics.on_screen(Some(60_000));
    assert_eq!(limit(&pc), Some(90));
}

#[test]
fn a_damaged_file_starts_with_the_defaults_and_says_so() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings/graphics.json");
    fs::create_dir_all(dir.path().join("settings"))?;
    fs::write(&path, "{\"api\":")?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.told().as_deref(), Some(UNREADABLE));
    let notice = pc.view().notice;
    assert!(notice.is_some_and(|notice| notice.failed));
    // The page keeps the message until the person does something.
    pc.change(|s| s.overlay = true);
    assert_eq!(pc.view().notice, None);
    drop(pc);
    assert_eq!(saved(dir.path())?, r#"{"overlay":true}"#);

    // Values from a hand-edited file come back into the offered ranges.
    fs::write(&path, r#"{"quality":{"scale":5,"samples":3},"limit":1}"#)?;
    let pc = Computer::start(Some(dir.path()));
    let settings = pc.graphics.settings();
    assert_eq!((settings.quality.scale, settings.quality.samples), (50, 2));
    assert_eq!(settings.limit, Some(30));
    Ok(())
}

#[test]
fn a_change_that_cannot_be_saved_still_applies() -> Test {
    let dir = tempfile::tempdir()?;
    // A folder in the place of the file.
    fs::create_dir_all(dir.path().join("settings/graphics.json"))?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.told();
    pc.change(|s| s.overlay = true);
    pc.flush()?;
    pc.wait(MS);
    assert_eq!(pc.told().as_deref(), Some(UNSAVED));
    assert!(pc.graphics.settings().overlay);
    pc.wait(MS);
    assert_eq!(pc.told(), None);
    Ok(())
}

#[test]
fn a_search_runs_once_and_knows_the_device_that_draws() {
    let mut pc = Computer::start(None);
    assert_eq!(pc.graphics.take_search(pc.now), None);
    // The page asks in every pass until it has an answer.
    pc.graphics.command(Command::Search);
    pc.graphics.command(Command::Search);
    assert_eq!(pc.graphics.take_search(pc.now), Some(vec![]));
    pc.graphics.command(Command::Search);
    assert_eq!(
        (pc.graphics.take_search(pc.now), pc.view().cards),
        (None, None)
    );
    let rtx = |apis: &[Api]| Card {
        id: id("RTX"),
        kind: Kind::Discrete,
        apis: apis.iter().copied().map(support).collect(),
    };
    // A driver that did not answer the search draws nevertheless.
    pc.graphics.found(vec![rtx(&[Api::Dx12])]);
    let expected = [rtx(&[Api::Dx12, Api::Vulkan])];
    assert_eq!(pc.view().cards.as_deref(), Some(&expected[..]));
    pc.graphics.command(Command::Search);
    assert_eq!(pc.graphics.take_search(pc.now), Some(vec![]));
    pc.graphics.found(vec![]);
    let expected = [rtx(&[Api::Vulkan])];
    assert_eq!(pc.view().cards.as_deref(), Some(&expected[..]));
}

#[test]
fn a_search_that_hangs_ends_with_the_card_that_draws() {
    let mut pc = Computer::start(None);
    pc.graphics.command(Command::Search);
    assert!(pc.graphics.take_search(pc.now).is_some());
    assert_eq!(pc.graphics.wake(), Some(pc.now + PATIENCE));
    pc.wait(PATIENCE - MS);
    assert_eq!(pc.view().cards, None);
    pc.wait(MS);
    let cards = pc.view().cards.unwrap_or_default();
    assert_eq!(
        cards.iter().map(|card| &card.id).collect::<Vec<_>>(),
        [&id("RTX")]
    );
    assert_eq!(pc.graphics.wake(), None);
    // A person can search again.
    pc.graphics.command(Command::Search);
    assert!(pc.graphics.take_search(pc.now).is_some());
}

#[test]
fn numbers_belong_to_the_picture_on_the_screen() {
    let mut pc = Computer::start(None);
    pc.draw(150);
    let numbers = pc.view().numbers.unwrap_or_default();
    assert!((numbers.fps - 100.).abs() < 0.5, "{numbers:?}");
    assert_eq!(numbers.processor, Some(2.));
    assert_eq!(numbers.work, None, "this driver has no clock");
    // Nothing that the driver does not tell is made up.
    let memory = pc.view().memory;
    assert_eq!(memory.and_then(|memory| memory.used), Some(1 << 20));
    let shown = Shown {
        due: pc.now,
        start: pc.now,
        end: pc.now + MS,
        processor: MS,
        work: None,
        inner: [500, 375],
        outer: [1000, 750],
    };
    pc.graphics.shown(&shown, None);
    let numbers = pc.view().numbers.unwrap_or_default();
    assert_eq!((numbers.inner, numbers.outer), ([500, 375], [1000, 750]));
    let lower = render::Quality {
        samples: 1,
        ..pc.graphics.quality()
    };
    pc.graphics.drawn_with(lower);
    let active = pc.view().active;
    assert_eq!(active.map(|active| active.quality.samples), Some(1));
}

#[test]
fn a_window_that_the_system_takes_away_starts_like_a_new_one() -> Test {
    let mut pc = Computer::start(None);
    pc.click(|s| s.api = Some(Api::Dx12));
    let job = pc.graphics.next(pc.now).ok_or("no job")?;
    pc.graphics.end();
    assert!(!pc.graphics.expects(job.number) && !pc.work(job));
    assert_eq!((pc.drawing(), pc.graphics.wake()), (None, None));
    assert_eq!(pc.graphics.next(pc.now), None);
    pc.graphics.begin();
    pc.run();
    pc.draws("RTX", Api::Dx12);
    Ok(())
}

#[test]
fn a_choice_that_comes_with_the_failure_of_the_device_does_not_end_the_picture() {
    let mut pc = Computer::start(None);
    pc.break_cards(&["Radeon"]);
    pc.graphics.fault(&lost(), pc.now);
    pc.change(|s| s.card = Some(id("Radeon")));
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.view().reason.as_deref(), Some("Vulkan refused"));
}

#[test]
fn defaults_during_a_restart_are_saved_without_a_question() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.change(|s| s.api = Some(Api::Vulkan));
    pc.graphics.fault(&lost(), pc.now);
    let job = pc.graphics.next(pc.now).ok_or("no job")?;
    pc.graphics.command(Command::Reset);
    assert!(pc.work(job));
    pc.run();
    pc.draws("RTX", Api::Vulkan);
    assert_eq!((pc.view().settings.api, pc.view().trial), (None, None));
    drop(pc);
    assert_eq!(saved(dir.path())?, "{}");
    Ok(())
}

#[test]
fn the_page_can_say_why_a_chosen_interface_was_given_up() {
    let mut pc = Computer::start(None);
    pc.change(|s| s.api = Some(Api::Vulkan));
    for _ in 0..LOSSES {
        assert_eq!(pc.view().reason, None);
        pc.fail(&lost());
    }
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.view().reason, Some(lost().to_string()));
    // Another failure of the other one does not change that.
    pc.fail(&Fault::Rejected("bad buffer".into()));
    pc.draws("RTX", Api::Dx12);
    assert_eq!(pc.view().reason, Some(lost().to_string()));
    pc.change(|_| ());
    pc.draws("RTX", Api::Vulkan);
    assert_eq!(pc.view().reason, None);
}

#[test]
fn a_silent_driver_is_asked_last_about_another_card() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::start(Some(dir.path()));
    pc.change(|s| s.card = Some(id("RTX")));
    drop(pc);
    let mut pc = Computer::new(Some(dir.path()));
    pc.broken = vec![("RTX", Api::Dx12)];
    pc.graphics.begin();
    let silent = pc.graphics.next(pc.now).ok_or("no job")?;
    assert_eq!(silent.attempt.api, gpu::Api::Vulkan);
    pc.wait(PATIENCE);
    // Vulkan is not asked again, which could take as long as the first time.
    assert_eq!(
        pc.tried,
        [(Api::Dx12, Some("RTX".into())), (Api::Dx12, None)]
    );
    pc.draws("Radeon", Api::Dx12);
    Ok(())
}

/// Numbers without order that are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.roll(values.len() as u64) as usize]
    }
}

/// People, drivers and time in any order. Returns the rule that this order broke.
fn play(dice: &mut Dice, root: &Path, story: &mut Vec<String>) -> Result<(), &'static str> {
    let ensure = |holds: bool, rule| if holds { Ok(()) } else { Err(rule) };
    let mut pc = Computer::new(Some(root));
    let (mut opening, mut drew, mut full) = (None::<Job>, false, false);
    pc.graphics.begin();
    for _ in 0..70 {
        let event = dice.roll(17);
        let mut detail = String::new();
        match event {
            0 => pc.click(|s| {
                s.api = dice.pick(&[None, Some(Api::Vulkan), Some(Api::Dx12)]);
                detail = format!("{:?}", s.api);
            }),
            1 => pc.click(|s| {
                let card = dice.pick(&[None, Some("RTX"), Some("Radeon")]);
                detail = format!("{card:?}");
                s.card = card.map(id);
            }),
            2 => pc.click(|s| s.quality = dice.pick(&[Level::Low, Level::Ultra]).quality()),
            3 => pc.graphics.command(Command::Keep),
            4 => pc.graphics.command(Command::Back),
            5 => pc.graphics.command(Command::Reset),
            6 => pc.graphics.fault(&lost(), pc.now),
            7 => {
                full = true;
                pc.graphics.fault(&Fault::Memory, pc.now);
            }
            8 => pc.graphics.fault(&Fault::Rejected("bad".into()), pc.now),
            9 => {
                let card = dice.pick(&["RTX", "Radeon", "WARP"]);
                let driver = (card, dice.pick(&[Api::Vulkan, Api::Dx12]));
                detail = format!("{driver:?}");
                if let Some(place) = pc.broken.iter().position(|broken| *broken == driver) {
                    pc.broken.swap_remove(place);
                } else {
                    pc.broken.push(driver);
                }
            }
            10 | 11 => {
                let time = dice.pick(&[1, 900, 5_000, 15_000, 31_000]);
                detail = format!("{time} ms");
                pc.now += MS * time;
                pc.graphics.tick(pc.now);
            }
            13 | 14 if opening.is_none() => opening = pc.graphics.next(pc.now),
            _ => {
                if let Some(job) = opening.take() {
                    detail = format!("{:?}", job.attempt);
                    pc.work(job);
                }
                if !pc.graphics.blind() {
                    pc.draw(3);
                    drew = true;
                }
            }
        }
        story.push(format!("{event} {detail} -> {:?}", pc.drawing()));
        let view = pc.view();
        let draws = view.active.is_some();
        ensure(
            draws != pc.graphics.blind(),
            "the view knows whether something draws",
        )?;
        ensure(
            draws || view.trial.is_none(),
            "nobody confirms a device that is gone",
        )?;
        if pc.graphics.take_fatal().is_some() {
            return ensure(!drew, "the editor does not end with somebody's work");
        }
        let goes_on = view.busy || pc.graphics.wake().is_some();
        ensure(
            draws || goes_on,
            "something is under way as long as nothing draws",
        )?;
    }
    // All drivers work again and somebody just watches.
    pc.broken.clear();
    if let Some(job) = opening {
        pc.work(job);
    }
    for _ in 0..60 {
        pc.now += SECOND * 5;
        pc.graphics.tick(pc.now);
        let mut jobs = 0;
        while let Some(job) = pc.graphics.next(pc.now) {
            pc.work(job);
            jobs += 1;
            ensure(jobs < 20, "there is a pause between two rounds of attempts")?;
        }
        if !pc.graphics.blind() {
            pc.draw(3);
        }
    }
    let view = pc.view();
    story.push(format!(
        "end: {:?}, {:?}, {:?}",
        pc.drawing(),
        view.reason,
        view.settings
    ));
    ensure(
        view.active.is_some() && !view.busy,
        "a computer that works again draws",
    )?;
    ensure(view.trial.is_none(), "a question ends")?;
    let shown = pc.graphics.settings().clone();
    drop(pc);
    // Only a choice that did not start is on the page and not in the file. The page says why.
    let skipped = shown.api.is_some_and(|api| view.skipped.contains(&api));
    if view.reason.is_none() && !skipped {
        let next = Computer::start(Some(root));
        let mut saved = next.graphics.settings().clone();
        story.push(format!("saved: {saved:?}"));
        if full {
            saved.quality = shown.quality;
        }
        ensure(saved == shown, "the next start uses what the page showed")?;
        ensure(
            next.view().trial.is_none(),
            "a start has nothing to confirm",
        )?;
    }
    Ok(())
}

#[test]
fn no_order_of_events_leaves_the_editor_without_a_picture() -> Test {
    let dir = tempfile::tempdir()?;
    let mut broken = vec![];
    // The first 1500 were tried once. Each needs some files, so a few have to do.
    for seed in 1..=80_u64 {
        let root = dir.path().join(seed.to_string());
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut story = vec![];
        if let Err(rule) = play(&mut dice, &root, &mut story) {
            broken.push((rule, story.len(), seed, story));
        }
    }
    // One example of each broken rule is enough to read.
    broken.sort();
    broken.dedup_by_key(|(rule, ..)| *rule);
    assert!(broken.is_empty(), "{broken:#?}");
    Ok(())
}

#[test]
fn a_start_without_a_card_keeps_the_painted_panels_and_goes_on_trying() {
    let mut pc = Computer::new(None);
    pc.graphics.painted(true);
    pc.break_cards(&["RTX", "Radeon", "WARP"]);
    pc.graphics.begin();
    assert_eq!(pc.view().waiting, Some(Waiting::Opening));
    pc.run();
    // The person can have unsaved work in the panels by now.
    assert_eq!(pc.graphics.take_fatal(), None);
    assert_eq!(pc.told().as_deref(), Some(PLAIN));
    let refused = |view: View| view.reason.is_some_and(|text| text.contains("refused"));
    assert!(refused(pc.view()));
    assert_eq!(pc.view().waiting, Some(Waiting::Failed));
    pc.wait(PAUSE);
    assert_eq!((pc.drawing(), pc.told()), (None, None), "told once");
    assert_eq!(pc.view().waiting, Some(Waiting::Failed));
    pc.broken.clear();
    pc.wait(PAUSE);
    pc.draws("RTX", Api::Vulkan);
    assert_eq!((pc.view().waiting, pc.view().reason), (None, None));
}

#[test]
fn a_device_that_fails_in_front_of_painted_panels_ends_nothing() {
    let mut pc = Computer::new(None);
    pc.graphics.painted(true);
    pc.graphics.begin();
    assert!(!pc.graphics.proving());
    pc.run();
    // The window draws the next pictures without anybody touching it.
    assert!(pc.graphics.proving());
    pc.draw(PROOF.into());
    assert!(!pc.graphics.proving());
    for _ in 0..50 {
        pc.fail(&Fault::Memory);
    }
    assert_eq!(pc.graphics.take_fatal(), None);
    pc.wait(PAUSE);
    pc.draws("RTX", Api::Vulkan);
}

#[test]
fn a_busy_card_is_neither_given_up_nor_blamed() -> Test {
    let dir = tempfile::tempdir()?;
    let mut pc = Computer::new(Some(dir.path()));
    pc.graphics.painted(true);
    pc.graphics.begin();
    let job = pc.graphics.next(pc.now).ok_or("no job")?;
    pc.graphics.guard().arm(Api::Vulkan);
    pc.graphics.busy(job.number);
    assert_eq!(pc.view().waiting, Some(Waiting::Busy));
    assert_eq!(pc.graphics.wake(), None);
    pc.wait(PATIENCE * 2);
    assert!(pc.graphics.expects(job.number));
    assert!(pc.work(job));
    pc.draws("RTX", Api::Vulkan);
    pc.draw(3);
    assert_eq!((pc.view().waiting, pc.view().skipped), (None, vec![]));
    drop(pc);

    // Somebody who does not want to wait closes the window.
    let mut pc = Computer::new(Some(dir.path()));
    pc.graphics.begin();
    let begin = Instant::now().checked_sub(PATIENCE / 2);
    let job = pc.graphics.next(begin.ok_or("the system just booted")?);
    pc.graphics.guard().arm(Api::Vulkan);
    pc.graphics.busy(job.ok_or("no job")?.number);
    drop(pc);
    assert_eq!(Guard::open(Some(dir.path())).skipped(), []);
    Ok(())
}

#[test]
fn another_card_does_not_wait_for_a_busy_one() -> Test {
    for busy_first in [true, false] {
        let mut pc = Computer::new(None);
        pc.graphics.painted(true);
        pc.graphics.begin();
        let slow = pc.graphics.next(pc.now).ok_or("no job")?;
        let ticket = pc.graphics.ticket().ok_or("nothing draws yet")?;
        assert!(ticket.valid());
        if busy_first {
            pc.graphics.busy(slow.number);
        }
        pc.click(|s| s.card = Some(id("Radeon")));
        // The worker finds out about the other card or about the busy one first.
        if !busy_first {
            assert!(pc.graphics.next(pc.now).is_none());
            pc.graphics.busy(slow.number);
        }
        pc.run();
        pc.draws("Radeon", Api::Vulkan);
        assert!(!ticket.valid(), "only one device can be in the window");
        assert!(pc.graphics.ticket().is_none());
        assert!(!pc.work(slow));
        pc.draws("Radeon", Api::Vulkan);
    }
    Ok(())
}

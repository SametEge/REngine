//! The pages without a window: every text has its room, and every button does what it says.

use std::{
    collections::BTreeSet,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

use egui::{Modifiers, PointerButton, Pos2, Shape, ViewportId, epaint::ClippedShape};
use rengine_canvas::{Canvas, Painter};
use semver::Version;

use super::*;
use crate::{
    error::{FolderProblem, Note},
    install::tests::{Desk, version_1},
    session::tests::{busy, finish, session},
    system::EDITOR,
};

type Test = Result<(), Box<dyn Error>>;

/// One text on the window.
struct Word {
    text: String,
    place: Rect,
    /// The part of the window in which it can be seen.
    clip: Rect,
    /// It ends with three dots.
    cut: bool,
}

/// A Setup window in memory and a person in front of it.
struct Screen {
    ctx: Context,
    view: View,
    scale: f32,
    time: f64,
    shapes: Vec<ClippedShape>,
    words: Vec<Word>,
    painter: Painter,
    canvas: Canvas,
}

fn collect(shape: &Shape, clip: Rect, words: &mut Vec<Word>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, clip, words)),
        Shape::Text(text) if !text.galley.text().trim().is_empty() => words.push(Word {
            text: text.galley.text().into(),
            place: text.visual_bounding_rect(),
            clip,
            cut: text.galley.elided,
        }),
        _ => {}
    }
}

impl Screen {
    fn new(scale: f32) -> Self {
        let ctx = Context::default();
        Self {
            view: View::new(&ctx),
            ctx,
            scale,
            time: 0.,
            shapes: vec![],
            words: vec![],
            painter: Painter::default(),
            canvas: Canvas::default(),
        }
    }

    /// One frame, in the same way as in the window.
    fn frame(&mut self, session: &mut Session, events: Vec<Event>) -> Option<Action> {
        self.time += 0.05;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        if let Some(window) = input.viewports.get_mut(&ViewportId::ROOT) {
            window.native_pixels_per_point = Some(self.scale);
        }
        self.view.listen(&self.ctx, session, &mut input);
        let mut action = None;
        let output = self.ctx.run(input, |ctx| {
            let answer = self.view.show(ctx, session);
            action = action.take().or(answer);
        });
        self.painter
            .paint(&mut self.canvas, &output.textures_delta, &[], self.scale);
        self.words.clear();
        for ClippedShape { clip_rect, shape } in &output.shapes {
            collect(shape, *clip_rect, &mut self.words);
        }
        self.shapes = output.shapes;
        action
    }

    /// Give the page time to appear and the person time to read it.
    fn read(&mut self, session: &mut Session) {
        self.frame(session, vec![]);
        self.time += 1.;
        self.frame(session, vec![]);
    }

    fn place(&self, text: &str) -> Result<Pos2, String> {
        let word = self.words.iter().find(|w| w.text == text);
        word.map(|w| w.place.center())
            .ok_or_else(|| format!("{text:?} is not on the page"))
    }

    /// Press and release the mouse once.
    fn press(&mut self, session: &mut Session, at: Pos2) -> Option<Action> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(session, vec![Event::PointerMoved(at)]);
        let down = self.frame(session, vec![button(true)]);
        let up = self.frame(session, vec![button(false)]);
        down.or(up)
    }

    /// Read the page and click a text.
    fn click(&mut self, session: &mut Session, text: &str) -> Result<Option<Action>, String> {
        self.read(session);
        let place = self.place(text)?;
        Ok(self.press(session, place))
    }

    /// Read the page and press a key.
    fn key(&mut self, session: &mut Session, key: Key) -> Option<Action> {
        self.read(session);
        let down = self.frame(session, vec![stroke(key, true)]);
        let up = self.frame(session, vec![stroke(key, false)]);
        down.or(up)
    }

    /// The present page as a picture.
    fn picture(&mut self) -> &Canvas {
        let [width, height] = [SIZE.x, SIZE.y].map(|side| (side * self.scale) as usize);
        self.canvas.reset(width, height);
        let shapes = self.ctx.tessellate(self.shapes.clone(), self.scale);
        let nothing = egui::TexturesDelta::default();
        self.painter
            .paint(&mut self.canvas, &nothing, &shapes, self.scale);
        &self.canvas
    }
}

fn stroke(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// A folder with a long name of a user.
fn long() -> PathBuf {
    Path::new(r"C:\Users\Müzeyyen Abdurrahmanoğlu\AppData\Local\Programs").join("REngine")
}

fn problems() -> Vec<SetupError> {
    let refused = || io::Error::from_raw_os_error(5);
    let file = || long().join(EDITOR);
    vec![
        SetupError::Cancelled,
        SetupError::Argument("--sessiz".into()),
        SetupError::InUse(vec![EDITOR.into()]),
        SetupError::InUse(vec!["rengine_player.exe".into(), "rengine_mcp.exe".into()]),
        SetupError::Busy,
        SetupError::Newer(Version::new(1, 2, 3)),
        SetupError::Empty,
        SetupError::Damaged("size".into()),
        SetupError::Folder(FolderProblem::Occupied, long()),
        SetupError::Space(123 << 20),
        SetupError::Denied(file()),
        SetupError::Foreign(long().join("edputil.dll")),
        SetupError::Old(9600),
        SetupError::Graphics,
        SetupError::Missing,
        SetupError::File(file(), refused()),
        SetupError::Entry(refused()),
        SetupError::Start(file(), refused()),
        SetupError::Half(
            Box::new(SetupError::File(file(), refused())),
            long().join(".setup-old-1a2b3c"),
        ),
    ]
}

/// A page with everything that it needs on the drive.
struct Example {
    name: String,
    /// A long list may be longer than the page.
    scrolls: bool,
    session: Session,
    _desk: Desk,
}

/// Every page with its longest texts.
fn examples(language: &str) -> Result<Vec<Example>, Box<dyn Error>> {
    let mut all = vec![];
    let mut add = |name: String, desk: Desk, session: Session| {
        all.push(Example {
            scrolls: name.starts_with("many"),
            name,
            session,
            _desk: desk,
        });
    };
    let words = ["--language", language];
    let installed = || -> Result<Desk, Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        Ok(desk)
    };
    let projects = |count: usize| -> Result<Desk, Box<dyn Error>> {
        let desk = installed()?;
        fs::create_dir_all(desk.places.data().join("settings"))?;
        for n in 1..=count {
            let folder = desk.places.projects().join(format!("Oyunum {n}"));
            fs::create_dir_all(&folder)?;
            fs::write(folder.join("scene.json"), "{}")?;
        }
        Ok(desk)
    };

    let desk = Desk::new()?;
    let page = session(&desk, &words, Some("1.0.0"))?;
    add("install".into(), desk, page);
    for problem in [
        FolderProblem::Place,
        FolderProblem::Windows,
        FolderProblem::Data,
        FolderProblem::Occupied,
    ] {
        let desk = Desk::new()?;
        let mut page = session(&desk, &words, Some("1.0.0"))?;
        page.folder = long();
        page.folder_problem = Some(SetupError::Folder(problem, long()));
        add(format!("install-{problem:?}"), desk, page);
    }
    let desk = installed()?;
    let page = session(&desk, &words, Some("2.0.0"))?;
    add("update".into(), desk, page);
    let desk = installed()?;
    let page = session(&desk, &words, Some("1.0.0"))?;
    add("maintain".into(), desk, page);
    let desk = installed()?;
    let page = session(&desk, &words, None)?;
    add("maintain-only".into(), desk, page);
    let desk = installed()?;
    for name in ["setup.json", EDITOR] {
        fs::remove_file(desk.folder.join(name))?;
    }
    let page = session(&desk, &words, Some("1.0.0"))?;
    add("maintain-damaged".into(), desk, page);

    let desk = installed()?;
    let mut page = session(&desk, &words, None)?;
    page.removal();
    add("remove".into(), desk, page);
    for (name, count) in [("remove-data", 3), ("confirm", 3), ("many", 40)] {
        let desk = projects(count)?;
        let mut page = session(&desk, &words, None)?;
        page.removal();
        (page.settings, page.projects) = (true, true);
        if name != "remove-data" {
            page.remove(false);
        }
        add(name.into(), desk, page);
    }

    for (kind, step) in [
        (Kind::Install, Step::Preparing),
        (Kind::Install, Step::Unpacking),
        (Kind::Install, Step::Checking),
        (Kind::Update, Step::Files),
        (Kind::Repair, Step::Registering),
        (Kind::Repair, Step::Cleaning),
        (Kind::Remove, Step::Deleting),
        (Kind::Remove, Step::Files),
        (Kind::Remove, Step::Registering),
    ] {
        let desk = Desk::new()?;
        let mut page = session(&desk, &words, Some("1.0.0"))?;
        busy(&mut page, kind).at(step, 0.5);
        add(format!("working-{kind:?}-{step:?}"), desk, page);
    }
    let desk = Desk::new()?;
    let mut page = session(&desk, &words, Some("1.0.0"))?;
    busy(&mut page, Kind::Install).stop();
    add("working-stopping".into(), desk, page);

    for (name, kind, notes) in [
        ("done-install", Kind::Install, vec![]),
        (
            "done-install-notes",
            Kind::Install,
            vec![
                Note::UnknownGraphics,
                Note::StartMenu,
                Note::Desktop,
                Note::FolderMenu,
            ],
        ),
        ("done-update-slow", Kind::Update, vec![Note::SlowGraphics]),
        ("done-remove", Kind::Remove, vec![]),
        (
            "done-remove-notes",
            Kind::Remove,
            vec![
                Note::KeysLeft,
                Note::SettingsLeft(long()),
                Note::ProjectsLeft(vec![long().join("Oyunum 1")]),
                Note::FilesLeft(long()),
            ],
        ),
        (
            "many-notes",
            Kind::Remove,
            vec![Note::ProjectsLeft(vec![long().join("Oyunum"); 12])],
        ),
    ] {
        let desk = installed()?;
        let mut page = session(&desk, &words, Some("1.0.0"))?;
        page.page = Page::Done(kind, notes);
        add(name.into(), desk, page);
    }
    for (n, problem) in problems().into_iter().enumerate() {
        let desk = Desk::new()?;
        let mut page = session(&desk, &words, Some("1.0.0"))?;
        busy(&mut page, Kind::Install);
        page.page = Page::Problem(problem);
        add(format!("problem-{n:02}"), desk, page);
    }
    Ok(all)
}

/// A name, a number or a path needs no translation.
fn untranslated(text: &str) -> bool {
    let name = ["REngine", "Türkçe", "English"].contains(&text);
    let number = text.chars().all(|c| !c.is_alphabetic());
    name || number || text.contains(['\\', '/'])
}

#[test]
fn every_text_has_its_room_in_both_languages() -> Test {
    let window = Rect::from_min_size(Pos2::ZERO, SIZE);
    let mut faults = vec![];
    let mut texts = vec![];
    for language in ["en", "tr"] {
        for mut example in examples(language)? {
            let mut screen = Screen::new(1.);
            screen.read(&mut example.session);
            let name = format!("{language} {}", example.name);
            for (n, word) in screen.words.iter().enumerate() {
                let (text, place) = (&word.text, word.place);
                // A long path shows its full text under the mouse.
                if word.cut && !text.contains(['\\', '/']) {
                    faults.push(format!("{name}: {text:?} is cut"));
                }
                let mut room = word.clip.intersect(window);
                if place.left() > RAIL {
                    room.max.x = room.max.x.min(SIZE.x - 30. - f32::from(AROUND));
                }
                // The ink of “/” or “j” starts one pixel before the place of the letter.
                if !example.scrolls && !room.expand(1.).contains_rect(place) {
                    faults.push(format!("{name}: {text:?} at {place} leaves {room}"));
                }
                for other in &screen.words[n + 1..] {
                    let visible = |w: &Word| w.place.intersect(w.clip);
                    let both = visible(word).intersect(visible(other));
                    if both.width() > 1. && both.height() > 1. {
                        faults.push(format!("{name}: {text:?} lies on {:?}", other.text));
                    }
                }
            }
            let words: BTreeSet<_> = screen.words.into_iter().map(|w| w.text).collect();
            texts.push((example.name, words));
        }
    }
    let (english, turkish) = texts.split_at(texts.len() / 2);
    for ((name, english), (same, turkish)) in english.iter().zip(turkish) {
        assert_eq!(name, same);
        assert!(english.len() > 4, "{name} is empty: {english:?}");
        for text in english.intersection(turkish) {
            if !untranslated(text) {
                faults.push(format!("{name}: {text:?} has no translation"));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    Ok(())
}

#[test]
fn a_person_installs_in_turkish_and_opens_the_editor() -> Test {
    let desk = Desk::new()?;
    let mut session = session(&desk, &["--language", "en"], Some("1.0.0"))?;
    let mut screen = Screen::new(1.);
    assert_eq!(screen.click(&mut session, "Türkçe")?, None);
    assert_eq!(session.language, Language::Turkish);
    let desktop = "Masaüstüne kısayol ekle";
    screen.click(&mut session, desktop)?;
    assert!(!session.desktop);
    screen.click(
        &mut session,
        "Klasörlerin sağ tık menüsüne “REngine ile aç” ekle",
    )?;
    assert!(session.folder_menu);
    let browse = screen.click(&mut session, "Değiştir…")?;
    assert_eq!(browse, Some(Action::Browse));
    assert_eq!(
        screen.click(&mut session, "İptal")?,
        Some(Action::Close),
        "nothing was done yet"
    );
    assert!(!desk.folder.exists());
    assert_eq!(screen.click(&mut session, "Kur")?, None);
    assert!(matches!(session.page, Page::Working(Kind::Install)));
    finish(&mut session);
    assert!(matches!(session.page, Page::Done(Kind::Install, _)));
    let open = screen.click(&mut session, "REngine'i aç")?;
    assert_eq!(open, Some(Action::Open));
    assert_eq!(desk.link(&desk.places.desktop), None);
    Ok(())
}

#[test]
fn the_keyboard_is_enough() -> Test {
    let desk = Desk::new()?;
    let mut first = session(&desk, &["--language", "en"], Some("1.0.0"))?;
    let mut screen = Screen::new(1.);
    assert_eq!(screen.key(&mut first, Key::Escape), Some(Action::Close));
    let mut screen = Screen::new(1.);
    assert_eq!(screen.key(&mut first, Key::Enter), None);
    assert!(matches!(first.page, Page::Working(_)));
    finish(&mut first);
    assert_eq!(screen.key(&mut first, Key::Enter), Some(Action::Open));
    // The next button closes the window.
    screen.key(&mut first, Key::Tab);
    assert_eq!(screen.key(&mut first, Key::Enter), Some(Action::Close));

    let mut second = session(&desk, &["--language", "en"], Some("2.0.0"))?;
    let mut screen = Screen::new(1.);
    screen.key(&mut second, Key::Enter);
    finish(&mut second);
    assert!(matches!(second.page, Page::Done(Kind::Update, _)));
    Ok(())
}

#[test]
fn repair_and_removal_start_from_their_rows() -> Test {
    let desk = Desk::new()?;
    desk.install(&version_1()?)?;
    fs::write(desk.folder.join("rengine_player.exe"), "broken")?;
    let mut session = session(&desk, &["--language", "tr"], Some("1.0.0"))?;
    let mut screen = Screen::new(1.);
    screen.click(&mut session, "Onar")?;
    finish(&mut session);
    assert!(matches!(session.page, Page::Done(Kind::Repair, _)));
    let player = fs::read_to_string(desk.folder.join("rengine_player.exe"))?;
    assert_eq!(player, "player");

    session.page = Page::Maintain;
    screen.click(&mut session, "Kaldır…")?;
    assert!(matches!(session.page, Page::Remove));
    assert_eq!(screen.key(&mut session, Key::Escape), None);
    assert!(matches!(session.page, Page::Maintain));
    screen.click(&mut session, "Kaldır…")?;
    screen.click(&mut session, "Kaldır")?;
    finish(&mut session);
    assert!(matches!(session.page, Page::Done(Kind::Remove, _)));
    assert!(!desk.folder.exists());
    assert_eq!(screen.click(&mut session, "Kapat")?, Some(Action::Close));
    Ok(())
}

/// A user with one project who removes the program together with the projects.
fn deleting() -> Result<(Desk, PathBuf, Session, Screen), Box<dyn Error>> {
    let desk = Desk::new()?;
    desk.install(&version_1()?)?;
    let project = desk.places.projects().join("Araba");
    fs::create_dir_all(&project)?;
    fs::write(project.join("scene.json"), "{}")?;
    let mut session = session(&desk, &["--uninstall", "--language", "en"], None)?;
    let mut screen = Screen::new(1.);
    screen.click(&mut session, "1 project in the REngine folder")?;
    assert!(session.projects);
    Ok((desk, project, session, screen))
}

#[test]
fn a_double_click_never_answers_the_question_about_personal_data() -> Test {
    let (_desk, project, mut session, mut screen) = deleting()?;
    screen.read(&mut session);
    let remove = screen.place("Remove")?;
    for _ in 0..3 {
        screen.press(&mut session, remove);
    }
    assert!(matches!(session.page, Page::Confirm));
    // Even much later the same place only leads back.
    screen.read(&mut session);
    screen.press(&mut session, remove);
    assert!(matches!(session.page, Page::Remove));
    assert!(project.exists());
    // The clear answer still works.
    screen.click(&mut session, "Remove")?;
    screen.click(&mut session, "Delete for good and remove")?;
    finish(&mut session);
    assert!(matches!(session.page, Page::Done(Kind::Remove, _)));
    assert!(!project.exists());
    Ok(())
}

#[test]
fn a_held_or_repeated_key_never_deletes_personal_data() -> Test {
    let (_desk, project, mut session, mut screen) = deleting()?;
    session.remove(false);
    assert!(matches!(session.page, Page::Confirm));
    // The keyboard starts on the way back.
    screen.key(&mut session, Key::Enter);
    assert!(matches!(session.page, Page::Remove));
    // A held key goes one page on and no further.
    screen.read(&mut session);
    for _ in 0..40 {
        screen.frame(&mut session, vec![stroke(Key::Enter, true)]);
    }
    assert!(matches!(session.page, Page::Confirm));
    assert!(project.exists());
    screen.frame(&mut session, vec![stroke(Key::Enter, false)]);
    screen.key(&mut session, Key::Tab);
    screen.key(&mut session, Key::Enter);
    finish(&mut session);
    assert!(!project.exists());
    Ok(())
}

#[test]
fn a_double_click_does_not_stop_what_it_has_started() -> Test {
    let desk = Desk::new()?;
    let mut session = session(&desk, &["--language", "en"], Some("1.0.0"))?;
    let mut screen = Screen::new(1.);
    let progress = busy(&mut session, Kind::Install);
    screen.frame(&mut session, vec![]);
    let stop = screen.place("Stop")?;
    screen.press(&mut session, stop);
    assert!(progress.can_stop());
    screen.click(&mut session, "Stop")?;
    assert!(progress.stopping());
    // The button is gone, and so is the one for an exchange that has begun.
    screen.read(&mut session);
    assert!(screen.place("Stop").is_err());
    busy(&mut session, Kind::Install).commit()?;
    screen.read(&mut session);
    assert!(screen.place("Stop").is_err());
    Ok(())
}

#[test]
fn a_problem_offers_what_can_help() -> Test {
    let desk = Desk::new()?;
    let mut screen = Screen::new(1.);
    for problem in problems() {
        let mut session = session(&desk, &["--language", "en"], Some("1.0.0"))?;
        busy(&mut session, Kind::Install);
        let again = !matches!(
            problem,
            SetupError::Newer(_)
                | SetupError::Empty
                | SetupError::Damaged(_)
                | SetupError::Missing
                | SetupError::Start(..)
                | SetupError::Old(_)
        );
        let insist = matches!(problem, SetupError::Graphics);
        session.page = Page::Problem(problem);
        screen.read(&mut session);
        assert_eq!(screen.place("Try again").is_ok(), again);
        assert_eq!(screen.place("Install anyway").is_ok(), insist);
        assert_eq!(screen.click(&mut session, "Close")?, Some(Action::Close));
    }
    let mut session = session(&desk, &["--language", "en"], Some("1.0.0"))?;
    desk.system.state().answers.insert("--check", 11);
    screen.click(&mut session, "Install")?;
    finish(&mut session);
    screen.click(&mut session, "Install anyway")?;
    finish(&mut session);
    assert!(matches!(session.page, Page::Done(Kind::Install, _)));
    Ok(())
}

/// Every page as the processor paints it. `RENGINE_SETUP_PICTURES` names a folder for the files.
#[test]
fn every_page_is_painted_at_the_usual_sizes() -> Test {
    let folder = std::env::var_os("RENGINE_SETUP_PICTURES").map(PathBuf::from);
    let scales = if folder.is_some() {
        &[1., 1.5][..]
    } else {
        &[1.25][..]
    };
    for language in ["en", "tr"] {
        for mut example in examples(language)? {
            for scale in scales {
                let mut screen = Screen::new(*scale);
                screen.read(&mut example.session);
                let picture = screen.picture();
                let (width, pixels) = (picture.width, &picture.pixels);
                assert_eq!(width, (SIZE.x * scale) as usize);
                let has = |color| pixels.contains(&color);
                assert!(has(BACKGROUND) && has(SURFACE), "{}", example.name);
                assert!(!has(Color32::BLACK), "{} leaves a hole", example.name);
                if let Some(folder) = &folder {
                    fs::create_dir_all(folder)?;
                    let name = format!("{language}-{}-{scale}.png", example.name);
                    let bytes: Vec<_> = pixels.iter().flat_map(Color32::to_array).collect();
                    let height = pixels.len() / width;
                    let kind = image::ColorType::Rgba8;
                    let (width, height) = (u32::try_from(width)?, u32::try_from(height)?);
                    image::save_buffer(folder.join(name), &bytes, width, height, kind)?;
                }
            }
        }
    }
    Ok(())
}

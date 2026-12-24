//! A skill arrives by drag and drop. Nothing is installed before a click on its preview.
use super::*;
use crate::skills::tests::{add, notice, open, write};

const HINT: &str = "Check this skill · Nothing is installed yet";

impl App {
    /// An editor that keeps its profile in this folder.
    fn with_profile(dir: &Path) -> Test<Self> {
        let mut a = App::new()?;
        a.e = open(dir, "one")?;
        // The first start speaks Turkish. The tests look for the texts in the code.
        a.e.studio.view.settings.user.turkish = false;
        a.settle();
        Ok(a)
    }

    /// Hover until the disk has answered and this explanation appears, then let go.
    fn drop_after(&mut self, hint: &str, paths: &[&Path], point: Pos2) -> Test {
        for _ in 0..500 {
            self.hover(paths, point);
            if self.locate(hint).is_ok() {
                self.release(paths, point);
                return self.rest();
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        self.locate(hint).map(drop)
    }

    /// Draw until the skill worker is done.
    fn rest(&mut self) -> Test {
        for _ in 0..500 {
            self.events(vec![]);
            if !self.e.studio.skills.busy() {
                self.settle();
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        Err("the skill worker stalled".into())
    }

    fn escape(&mut self) {
        self.events(vec![key(Key::Escape, true)]);
        self.events(vec![key(Key::Escape, false)]);
        self.settle();
    }

    fn skills(&self) -> Vec<&str> {
        let skills = self.e.files.view.skills.skills.iter();
        skills.map(|skill| skill.name.as_str()).collect()
    }
}

#[test]
fn a_dropped_skill_opens_its_preview_and_one_click_installs_it() -> Test {
    let dir = tempfile::tempdir()?;
    let mut a = App::with_profile(dir.path())?;
    let project = a.e.project.clone();
    let file = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    let folder = file.parent().ok_or("folder")?;
    let zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evening-light.zip");
    let files = pos2(90., 845.);
    let chat = a.viewport.center_bottom() + vec2(0., 60.);
    for (path, point) in [
        (file.as_path(), chat),
        (folder, files),
        (zip.as_path(), a.viewport.center()),
    ] {
        a.drop_after(HINT, &[path], point)?;
        assert!(a.panels.skill_drop().is_some());
        assert!(a.e.files.view.skills.offer.is_some());
        a.locate("Nothing is installed yet.")?;
        // Closing the window is an answer as well.
        a.escape();
        assert!(a.panels.skill_drop().is_none());
        assert!(a.e.files.view.skills.offer.is_none());
    }
    assert!(!dir.path().join("skills").exists());

    a.drop_after(HINT, &[&file], chat)?;
    a.click(a.locate("Add skill")?);
    a.rest()?;
    assert_eq!(a.skills(), ["dusk"]);
    // The open window takes the next one.
    let window = a.panels.skill_drop().ok_or("the window has closed")?;
    a.drop_after(HINT, &[&zip], window.center())?;
    a.click(a.locate("Add skill")?);
    a.rest()?;
    assert_eq!(a.skills(), ["dusk", "evening-light"]);
    // A skill is neither a file of the project nor an edit of the scene.
    assert_eq!(a.e.project, project);
    assert!(!a.e.files.view.importing && a.e.files.view.attachment.is_none());
    assert!(a.e.studio.view.chat.is_empty());
    Ok(())
}

#[test]
fn the_skill_window_explains_what_it_does_not_take() -> Test {
    let dir = tempfile::tempdir()?;
    let mut a = App::with_profile(dir.path())?;
    let file = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let (model, zip) = (
        fixtures.join("Kristal.gltf"),
        fixtures.join("evening-light.zip"),
    );
    a.panels.open_skills();
    a.settle();
    let inside = a.panels.skill_drop().ok_or("closed")?.center();
    let outside = pos2(6., 6.);
    let kind = "Use a SKILL.md file, a skill folder or a ZIP archive.";
    for (paths, point, reason) in [
        (vec![model.as_path()], inside, kind),
        (vec![dir.path()], inside, kind),
        (
            vec![file.as_path(), zip.as_path()],
            inside,
            "Drop one skill at a time.",
        ),
        (
            vec![file.as_path()],
            outside,
            "Close the open window before adding files.",
        ),
    ] {
        a.drop_after(reason, &paths, point)?;
        // The status line lies behind the window, so the reason is shown inside of it.
        assert_eq!(notice(&a.e), Some((reason, true)));
        a.locate(reason)?;
        assert!(a.e.files.view.skills.offer.is_none());
        assert_ne!(rengine_ui::localize(reason, true), reason);
    }
    assert!(a.e.project.resources().is_empty() && a.skills().is_empty());
    // A file with a wrong header is refused by the check, not by the drop.
    std::fs::write(&file, "# Only a heading\n")?;
    a.drop_after(HINT, &[&file], inside)?;
    let header = rengine_skills::Error::Header.to_string();
    assert_eq!(notice(&a.e), Some((header.as_str(), true)));
    Ok(())
}

#[test]
fn a_typed_command_reaches_the_review_with_its_skill() -> Test {
    let dir = tempfile::tempdir()?;
    let file = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    for text in ["/dusk Make it evening", "/dask Make it evening"] {
        let mut a = App::with_profile(dir.path())?;
        if a.skills().is_empty() {
            add(&mut a.e, &file)?;
        }
        let model = "local".to_owned();
        a.e.studio.view.active = Some((rengine_ai::provider::Provider::Ollama, model));
        a.settle();
        a.click(pos2(a.viewport.center().x, 862.));
        a.events(vec![Event::Text(text.into())]);
        a.events(vec![key(Key::Enter, true), key(Key::Enter, false)]);
        a.settle();
        let view = &a.e.studio.view;
        if text.starts_with("/dusk") {
            // Nothing has left yet. The author sees which skill would go along.
            let review = view.review.as_ref().ok_or("no review")?;
            assert!(review.detail.ends_with("Skill: /dusk 1.0"));
            assert!(view.chat.is_empty() && !view.error);
            a.e.request(rengine_ui::Request::Cancel);
            a.settle();
        } else {
            assert!(view.error && view.message.contains("no skill called /dask"));
            assert!(view.review.is_none() && !a.e.studio.active());
        }
        // The text comes back to the author either way.
        assert_eq!(a.panels.context_input().0, text);
    }
    Ok(())
}

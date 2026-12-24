//! The example skill of the guide takes the same way as a skill from someone else: it is
//! opened, checked, installed and called in the chat. The guide itself is compared with the
//! limits of the loader.

use std::{
    collections::BTreeSet,
    error::Error,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use rengine_skills::{
    Candidate, Change, MAX_ARCHIVE, MAX_ENTRIES, MAX_SKILL, MAX_SKILLS, MAX_TEXT, MAX_TOTAL,
    MAX_UNPACKED, MAX_VERSIONS, Store, Tool, chat, is_reserved, looks_like_skill,
};
use zip::{ZipWriter, write::SimpleFileOptions};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const NAME: &str = "cozy-camp";
const GUIDES: [&str; 2] = ["skills.md", "skills.tr.md"];

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

fn example() -> PathBuf {
    docs().join("examples/skill/SKILL.md")
}

/// Open a package as the preview does. Nothing in it may need a second look.
fn clean(path: &Path) -> Outcome<Candidate> {
    assert!(looks_like_skill(path), "{}", path.display());
    let candidate = Candidate::open(path)?;
    let (warnings, left_out) = (&candidate.warnings, &candidate.left_out);
    assert!(warnings.is_empty(), "{}: {warnings:?}", path.display());
    assert!(left_out.is_empty(), "{}: {left_out:?}", path.display());
    Ok(candidate)
}

/// Put the text into a folder with the name of the skill, as the guide advises.
fn folder(place: &Path, name: &str, text: &str) -> Outcome<PathBuf> {
    let folder = place.join(name);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), text)?;
    Ok(folder)
}

#[test]
fn the_example_opens_without_a_warning_as_file_folder_and_archive() -> Outcome {
    let text = fs::read_to_string(example())?;
    let place = tempfile::tempdir()?;
    let folder = folder(place.path(), NAME, &text)?;
    let archive = place.path().join("cozy-camp.zip");
    let mut zip = ZipWriter::new(File::create(&archive)?);
    zip.start_file(format!("{NAME}/SKILL.md"), SimpleFileOptions::default())?;
    zip.write_all(text.as_bytes())?;
    zip.finish()?;

    let file = clean(&example())?;
    for path in [folder, archive] {
        let same = clean(&path)?;
        assert_eq!(same.package.digest(), file.package.digest());
    }
    let manifest = file.package.manifest();
    assert_eq!(manifest.name, NAME);
    assert_eq!(manifest.version.as_deref(), Some("1.0"));
    assert!(manifest.explicit && manifest.blocked.is_empty());
    // The whole text goes along with a message.
    assert_eq!(chat::prompt(&file.package).body, file.package.body());
    Ok(())
}

#[test]
fn the_example_is_installed_and_found_by_its_command() -> Outcome {
    let place = tempfile::tempdir()?;
    let dir = place.path().join("skills");
    let candidate = clean(&example())?;
    let (mut store, problem) = Store::open(dir.clone());
    assert_eq!(problem, None);
    assert_eq!(store.change(&candidate), Change::Install);
    store.install(&candidate, None)?;
    assert_eq!(store.change(&candidate), Change::Same);

    // The next start of the editor reads the same skill from the disk.
    let (store, problem) = Store::open(dir);
    assert_eq!(problem, None);
    let command = chat::command("/cozy-camp Build it next to the lake").ok_or("no command")?;
    assert_eq!(command.request, "Build it next to the lake");
    let skill = store.get(command.name).ok_or("not installed")?;
    assert!(skill.ready());
    assert_eq!(skill.tools(), BTreeSet::from(Tool::BASIC));

    let about = &skill.manifest().ok_or("no header")?.description;
    for draft in [
        "I want a campfire with trees around it",
        "Akşam ışığında bir ateş ve etrafında ağaçlar olsun",
    ] {
        let found = chat::suggest(draft, [(NAME, about.as_str())]);
        assert_eq!(found, Some(NAME), "{draft}");
    }
    Ok(())
}

#[test]
fn the_skill_printed_in_the_guide_can_be_copied() -> Outcome {
    let mut names = Vec::new();
    for guide in GUIDES {
        let text = fs::read_to_string(docs().join("guide").join(guide))?.replace("\r\n", "\n");
        let (_, rest) = text.split_once("```markdown\n").ok_or("no example")?;
        let (skill, _) = rest.split_once("```").ok_or("the example has no end")?;
        let line = skill.lines().find_map(|line| line.strip_prefix("name: "));
        let name = line.ok_or("no name")?;
        let place = tempfile::tempdir()?;
        let candidate = clean(&folder(place.path(), name, skill)?)?;
        assert!(candidate.package.manifest().explicit, "{guide}");
        names.push(name.to_owned());
    }
    assert_eq!(names.first(), names.last());
    Ok(())
}

#[test]
fn the_guide_names_the_limits_and_tools_of_the_loader() -> Outcome {
    let sizes = [MAX_SKILL as u64, MAX_TEXT as u64].map(|size| format!("{} KB", size >> 10));
    let large = [MAX_ARCHIVE, MAX_UNPACKED, MAX_TOTAL as u64].map(|size| size >> 20);
    let large = large.map(|size| format!("{size} MB"));
    let counts = [MAX_ENTRIES, MAX_SKILLS, MAX_VERSIONS].map(|count| format!(" {count} "));
    for guide in GUIDES {
        let text = fs::read_to_string(docs().join("guide").join(guide))?;
        for number in sizes.iter().chain(&large).chain(&counts) {
            assert!(text.contains(number), "{guide} does not say {number}");
        }
        for tool in Tool::ALL {
            let name = tool.name();
            assert!(text.contains(name), "{guide} does not explain {name}");
        }
    }
    for name in [
        "help",
        "settings",
        "scene",
        "meshy",
        "blender",
        "rengine-camp",
    ] {
        assert!(is_reserved(name), "{name}");
    }
    assert!(!is_reserved(NAME));
    Ok(())
}

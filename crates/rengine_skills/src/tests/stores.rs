//! Approved skills on the disk: changes, crashes, damage and two windows at once.

use std::{path::PathBuf, sync::Arc};

use super::*;
use crate::diff::{Line, compare};

fn version(name: &str, label: &str, body: &str) -> Result<Candidate> {
    single(&format!(
        "---\nname: {name}\ndescription: Places trees.\n\
         metadata:\n  version: \"{label}\"\n  author: Ada\n\
         allowed-tools: spawn_entity delete_entity\n---\n{body}\n"
    ))
}

/// A project folder that does not exist yet.
fn place(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("skills/project")
}

fn sound(dir: &Path) -> std::result::Result<Store, Box<dyn std::error::Error>> {
    match Store::open(dir.to_path_buf()) {
        (store, None) => Ok(store),
        (_, Some(error)) => Err(error.into()),
    }
}

fn digest(store: &Store, name: &str) -> String {
    store
        .get(name)
        .map(|skill| skill.current.clone())
        .unwrap_or_default()
}

#[test]
fn a_skill_is_installed_updated_and_taken_back() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    assert!(store.skills().is_empty() && !place(&dir).exists());

    let first = version("forest", "1.0", "Place oaks.\nLeave gaps.")?;
    assert_eq!(store.change(&first), Change::Install);
    store.install(&first, None)?;
    assert_eq!(store.change(&first), Change::Same);
    let skill = store.get("FOREST").ok_or("missing")?;
    assert!(skill.ready() && skill.denied.is_empty());
    assert_eq!(skill.tools(), [Tool::Spawn, Tool::Delete].into());
    let entry = skill.version().ok_or("no version")?;
    assert_eq!(entry.label.as_deref(), Some("1.0"));
    assert_eq!(entry.source, first.source);
    assert!(entry.added > 1_700_000_000);

    // The choices of the author survive an update.
    store.permit("forest", Tool::Delete, false)?;
    store.enable("forest", false)?;
    let second = version("forest", "1.1", "Place pines.\nLeave gaps.")?;
    assert_eq!(store.change(&second), Change::Update);
    store.install(&second, Some(first.package.digest()))?;
    let skill = store.get("forest").ok_or("missing")?;
    assert!(!skill.enabled && skill.denied == [Tool::Delete].into());
    assert_eq!(skill.tools(), [Tool::Spawn].into());
    let digests: Vec<_> = skill.versions.iter().map(|v| v.digest.as_str()).collect();
    assert_eq!(digests, [second.package.digest(), first.package.digest()]);

    let old = store.package("forest", first.package.digest())?;
    assert_eq!(old, first.package);
    let changes = compare(&second.package, &old);
    assert_eq!(changes.changed, ["SKILL.md"]);
    let lines = &changes.lines[0].1;
    assert!(lines.contains(&Line::Removed("Place pines.".into())));
    assert!(lines.contains(&Line::Added("Place oaks.".into())));

    store.roll_back("forest", first.package.digest(), second.package.digest())?;
    assert_eq!(digest(&store, "forest"), first.package.digest());
    assert_eq!(
        store.get("forest").map(|skill| skill.versions.len()),
        Some(2)
    );

    // Everything is still there after a restart.
    let mut again = sound(&place(&dir))?;
    let skill = again.get("forest").ok_or("missing")?;
    assert_eq!(skill.current, first.package.digest());
    assert!(!skill.enabled && skill.denied == [Tool::Delete].into());
    again.enable("forest", true)?;
    again.permit("forest", Tool::Delete, true)?;
    assert_eq!(
        again.get("forest").map(Skill::tools),
        Some([Tool::Spawn, Tool::Delete].into())
    );

    again.remove("forest")?;
    assert!(again.skills().is_empty());
    assert_eq!(listing(&place(&dir))?, ["index.json", "skills.lock"]);
    Ok(())
}

#[test]
fn a_permission_can_only_be_taken_away() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    store.install(&version("forest", "1", "Text")?, None)?;
    for tool in Tool::ALL {
        store.permit("forest", tool, true)?;
    }
    let tools = store.get("forest").map(Skill::tools);
    assert_eq!(tools, Some([Tool::Spawn, Tool::Delete].into()));
    for tool in Tool::ALL {
        store.permit("forest", tool, false)?;
    }
    assert_eq!(store.get("forest").map(Skill::tools), Some([].into()));
    // An update cannot bring back what was switched off, even if it asks again.
    let current = digest(&store, "forest");
    store.install(&version("forest", "2", "More text")?, Some(&current))?;
    assert_eq!(store.get("forest").map(Skill::tools), Some([].into()));
    Ok(())
}

#[test]
fn only_checked_texts_reach_the_disk() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let candidate = open(&[
        Entry::new("SKILL.md", skill("forest", "Run scripts/run.bat")),
        Entry::new("scripts/run.bat", "calc.exe"),
        Entry::new("references/a.md", "text"),
        Entry::new("tool.exe", "MZ"),
    ])?;
    store.install(&candidate, None)?;
    let package = format!("packages/{}.json", candidate.package.digest());
    assert_eq!(
        listing(&place(&dir))?,
        ["index.json", &package, "skills.lock"]
    );
    let stored = fs::read_to_string(place(&dir).join(package))?;
    assert!(!stored.contains("calc.exe") && !stored.contains("MZ"));
    Ok(())
}

#[test]
fn another_author_under_the_same_name_is_pointed_out() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let by = |author: &str| {
        single(&format!(
            "---\nname: forest\ndescription: {}.\n{author}\n---\nText\n",
            author.len()
        ))
    };
    store.install(&by("author: Ada")?, None)?;
    assert_eq!(store.change(&by("author: ADA")?), Change::Update);
    assert_eq!(store.change(&by("author: Eve")?), Change::Replace);
    assert_eq!(store.change(&by("license: MIT")?), Change::Replace);
    // A skill without an author has nothing to compare.
    let current = digest(&store, "forest");
    store.install(&by("license: MIT")?, Some(&current))?;
    assert_eq!(store.change(&by("author: Eve")?), Change::Update);
    Ok(())
}

#[test]
fn old_versions_and_their_files_are_limited() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let mut current = None;
    for i in 0..MAX_VERSIONS + 3 {
        let next = version("forest", &i.to_string(), &format!("Text {i}"))?;
        store.install(&next, current.as_deref())?;
        current = Some(next.package.digest().to_owned());
    }
    let skill = store.get("forest").ok_or("missing")?;
    assert_eq!(skill.versions.len(), MAX_VERSIONS);
    assert_eq!(skill.versions[0].label.as_deref(), Some("12"));
    assert_eq!(listing(&place(&dir).join("packages"))?.len(), MAX_VERSIONS);

    // Installing an old version again moves it to the front instead of adding it twice.
    let old = version("forest", "5", "Text 5")?;
    store.install(&old, current.as_deref())?;
    let skill = store.get("forest").ok_or("missing")?;
    assert_eq!(skill.versions.len(), MAX_VERSIONS);
    assert_eq!(skill.versions[0].digest, old.package.digest());
    Ok(())
}

#[test]
fn the_number_of_skills_is_limited() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    for i in 0..MAX_SKILLS {
        store.install(&version(&format!("skill-{i}"), "1", "Text")?, None)?;
    }
    assert_eq!(
        store.install(&version("one-more", "1", "Text")?, None),
        Err(Error::Full)
    );
    assert_eq!(store.skills().len(), MAX_SKILLS);
    let current = digest(&store, "skill-0");
    store.install(&version("skill-0", "2", "New text")?, Some(&current))?;
    store.remove("skill-1")?;
    store.install(&version("one-more", "1", "Text")?, None)?;
    Ok(())
}

#[test]
fn an_old_preview_is_never_applied() -> Test {
    let dir = tempfile::tempdir()?;
    let mut left = sound(&place(&dir))?;
    let mut right = sound(&place(&dir))?;
    let first = version("forest", "1", "Text")?;
    let second = version("forest", "2", "Other text")?;
    left.install(&first, None)?;
    // The other window still believes that the name is free.
    assert_eq!(right.install(&second, None), Err(Error::Stale));
    assert_eq!(digest(&right, "forest"), first.package.digest());
    assert_eq!(right.refresh(), Ok(false));

    let current = first.package.digest();
    right.install(&second, Some(current))?;
    assert_eq!(left.refresh(), Ok(true));
    assert_eq!(digest(&left, "forest"), second.package.digest());
    assert_eq!(
        left.roll_back("forest", current, current),
        Err(Error::Stale)
    );

    left.remove("forest")?;
    assert_eq!(right.enable("forest", false), Err(Error::Gone));
    assert!(right.skills().is_empty());
    assert_eq!(right.permit("forest", Tool::Spawn, false), Err(Error::Gone));
    assert_eq!(right.remove("forest"), Err(Error::Gone));
    assert_eq!(right.package("forest", current), Err(Error::Gone));
    assert_eq!(right.install(&second, Some(current)), Err(Error::Stale));
    Ok(())
}

#[test]
fn a_worker_changes_its_own_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let forest = version("forest", "1", "Text")?;
    let mut copy = store.clone();
    let copy = std::thread::spawn(move || copy.install(&forest, None).map(|()| copy))
        .join()
        .map_err(|_| "worker failed")??;
    assert!(store.skills().is_empty());
    assert_eq!(store.refresh(), Ok(true));
    // Texts are shared, not read or copied again.
    let before = store
        .get("forest")
        .and_then(|s| s.package.clone())
        .ok_or("missing")?;
    store.enable("forest", false)?;
    let after = store
        .get("forest")
        .and_then(|s| s.package.clone())
        .ok_or("missing")?;
    assert!(Arc::ptr_eq(&before, &after));
    assert!(copy.get("forest").is_some_and(|skill| skill.enabled));
    Ok(())
}

#[test]
fn a_busy_folder_is_left_alone() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let first = version("forest", "1", "Text")?;
    store.install(&first, None)?;
    let lock = fs::File::options()
        .write(true)
        .open(place(&dir).join("skills.lock"))?;
    lock.try_lock()?;
    assert_eq!(store.remove("forest"), Err(Error::Busy));
    assert!(store.get("forest").is_some());
    // Reading needs no lock.
    assert!(sound(&place(&dir))?.get("forest").is_some());
    drop(lock);
    store.remove("forest")?;
    Ok(())
}

#[test]
fn an_interrupted_installation_leaves_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    store.install(&version("forest", "1", "Text")?, None)?;
    let before = listing(&place(&dir))?;

    // The program ended after the package and before the index, or in the middle of a file.
    let castle = version("castle", "1", "Text")?;
    let packages = place(&dir).join("packages");
    let orphan = packages.join(format!("{}.json", castle.package.digest()));
    fs::write(&orphan, castle.package.encode()?)?;
    fs::write(packages.join(".tmpA1b2C3"), "{\"format\":1,\"fi")?;
    fs::write(place(&dir).join(".tmpD4e5F6"), "{")?;
    // Files that somebody else put there stay.
    fs::write(packages.join("notes.txt"), "mine")?;

    let store = sound(&place(&dir))?;
    assert_eq!(store.skills().len(), 1);
    let mut after = listing(&place(&dir))?;
    after.retain(|name| name != "packages/notes.txt");
    assert_eq!(after, before);
    assert!(packages.join("notes.txt").exists());

    // The same for the very first skill of a project. Its list is already there.
    let first = dir.path().join("first");
    let mut store = sound(&first)?;
    let folder = first.join("packages");
    fs::create_dir(&first)?;
    fs::write(&folder, "not a folder")?;
    assert_eq!(store.install(&castle, None), Err(Error::Storage));
    assert_eq!(
        fs::read_to_string(first.join("index.json"))?
            .matches("castle")
            .count(),
        0
    );
    fs::remove_file(&folder)?;
    fs::create_dir(&folder)?;
    fs::write(
        folder.join(format!("{}.json", castle.package.digest())),
        castle.package.encode()?,
    )?;
    assert!(sound(&first)?.skills().is_empty());
    assert_eq!(listing(&first)?, ["index.json", "skills.lock"]);
    Ok(())
}

#[test]
fn a_lost_list_does_not_lose_the_skills() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let first = version("forest", "1", "Text")?;
    store.install(&first, None)?;
    store.install(
        &version("forest", "2", "Text 2")?,
        Some(first.package.digest()),
    )?;
    store.install(&version("castle", "1", "Text")?, None)?;
    let before = listing(&place(&dir).join("packages"))?;

    fs::remove_file(place(&dir).join("index.json"))?;
    let (rebuilt, problem) = Store::open(place(&dir));
    assert_eq!(problem, Some(Error::Recovered));
    let forest = rebuilt.get("forest").ok_or("missing")?;
    assert!(!forest.enabled && forest.versions.len() == 2);
    assert_eq!(rebuilt.skills().len(), 2);
    assert_eq!(listing(&place(&dir).join("packages"))?, before);
    let files = listing(&place(&dir))?;
    assert!(!files.iter().any(|name| name.starts_with("index.damaged")));

    // A change in a window that is still open does not remove them either.
    fs::remove_file(place(&dir).join("index.json"))?;
    assert_eq!(store.remove("castle"), Err(Error::Recovered));
    assert_eq!(listing(&place(&dir).join("packages"))?, before);
    Ok(())
}

#[cfg(windows)]
#[test]
fn a_failed_save_changes_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let first = version("forest", "1", "Text")?;
    store.install(&first, None)?;
    let before = listing(&place(&dir))?;
    let index = place(&dir).join("index.json");
    let mut rights = fs::metadata(&index)?.permissions();
    rights.set_readonly(true);
    fs::set_permissions(&index, rights.clone())?;

    let second = version("forest", "2", "Other text")?;
    let result = store.install(&second, Some(first.package.digest()));
    assert_eq!(result, Err(Error::Storage));
    assert_eq!(digest(&store, "forest"), first.package.digest());
    assert_eq!(listing(&place(&dir))?, before);
    assert_eq!(store.remove("forest"), Err(Error::Storage));
    assert!(store.get("forest").is_some_and(Skill::ready));

    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "Windows has one owner bit"
    )]
    rights.set_readonly(false);
    fs::set_permissions(&index, rights)?;
    store.install(&second, Some(first.package.digest()))?;
    Ok(())
}

#[test]
fn a_damaged_list_is_rebuilt_and_turned_off() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let first = version("forest", "1", "Text")?;
    store.install(&first, None)?;
    store.install(&version("castle", "1", "Text")?, None)?;
    let index = place(&dir).join("index.json");
    let damaged = "{\"format\":1,\"skills\":{\"forest\":{\"ena";
    fs::write(&index, damaged)?;

    let (rebuilt, problem) = Store::open(place(&dir));
    assert_eq!(problem, Some(Error::Recovered));
    assert_eq!(rebuilt.skills().len(), 2);
    for skill in rebuilt.skills() {
        assert!(!skill.enabled && skill.package.is_some());
        let origin = skill.version().map(|v| v.source.origin);
        assert_eq!(origin, Some(Origin::Recovered));
    }
    assert!(sound(&place(&dir))?.get("forest").is_some());
    // Nothing was thrown away.
    let kept: Vec<_> = listing(&place(&dir))?
        .into_iter()
        .filter(|name| name.starts_with("index.damaged-"))
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read_to_string(place(&dir).join(&kept[0]))?, damaged);

    // The same while the editor runs, when it follows another window or saves.
    fs::write(&index, "")?;
    assert_eq!(store.refresh(), Err(Error::Recovered));
    assert!(store.get("forest").is_some_and(|skill| !skill.enabled));
    fs::write(&index, "[]")?;
    assert_eq!(store.enable("forest", true), Err(Error::Recovered));
    store.enable("forest", true)?;
    Ok(())
}

#[test]
fn an_index_cannot_point_elsewhere() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let forest = version("forest", "1", "Text")?;
    let castle = version("castle", "1", "Text")?;
    store.install(&forest, None)?;
    store.install(&castle, None)?;
    let index = place(&dir).join("index.json");
    let good = fs::read_to_string(&index)?;
    let digest = forest.package.digest();
    fs::write(dir.path().join("outside.json"), "secret")?;

    for bad in [
        good.replace(digest, "../../outside"),
        good.replace(digest, &digest.to_uppercase()),
        good.replace("\"forest\"", "\"../forest\""),
        good.replace("\"forest\"", "\"Forest\""),
        good.replacen(digest, &"0".repeat(64), 1),
    ] {
        assert_ne!(bad, good);
        fs::write(&index, bad)?;
        let (store, problem) = Store::open(place(&dir));
        assert_eq!(problem, Some(Error::Recovered));
        assert_eq!(store.skills().len(), 2);
    }

    // A real version of another skill does not become this one.
    fs::write(&index, good.replace(digest, castle.package.digest()))?;
    let mut store = sound(&place(&dir))?;
    assert!(
        store
            .get("forest")
            .is_some_and(|skill| skill.package.is_none())
    );
    assert_eq!(
        store.enable("forest", true),
        Err(Error::Broken("forest".into()))
    );
    Ok(())
}

#[test]
fn a_changed_version_is_not_used() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let forest = version("forest", "1", "Place oaks.")?;
    store.install(&forest, None)?;
    let file = place(&dir).join(format!("packages/{}.json", forest.package.digest()));
    let good = fs::read_to_string(&file)?;
    fs::write(&file, good.replace("oaks", "bots"))?;

    let mut store = sound(&place(&dir))?;
    let skill = store.get("forest").ok_or("missing")?;
    assert!(skill.enabled && !skill.ready() && skill.tools().is_empty());
    let broken = Error::Broken("forest".into());
    assert_eq!(
        store.package("forest", forest.package.digest()),
        Err(broken.clone())
    );
    assert_eq!(store.enable("forest", true), Err(broken));
    // It can still be turned off, and the same skill repairs it.
    store.enable("forest", false)?;
    assert_eq!(store.change(&forest), Change::Update);
    store.install(&forest, Some(forest.package.digest()))?;
    store.enable("forest", true)?;
    assert!(store.get("forest").is_some_and(Skill::ready));
    assert_eq!(fs::read_to_string(&file)?, good);

    fs::remove_file(&file)?;
    let mut store = sound(&place(&dir))?;
    assert!(store.get("forest").is_some_and(|skill| !skill.ready()));
    store.remove("forest")?;
    Ok(())
}

#[test]
fn a_newer_list_is_not_touched() -> Test {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(place(&dir))?;
    let index = place(&dir).join("index.json");
    let newer = "{\"format\":2,\"skills\":[{\"id\":7}]}";
    fs::write(&index, newer)?;
    let (mut store, problem) = Store::open(place(&dir));
    assert_eq!(problem, Some(Error::Newer));
    let forest = version("forest", "1", "Text")?;
    assert_eq!(store.install(&forest, None), Err(Error::Newer));
    assert_eq!(fs::read_to_string(&index)?, newer);
    assert_eq!(listing(&place(&dir))?, ["index.json", "skills.lock"]);
    Ok(())
}

#[test]
fn an_older_and_a_later_list_open() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let forest = version("forest", "1", "Text")?;
    store.install(&forest, None)?;
    let digest = forest.package.digest();
    let index = place(&dir).join("index.json");

    // Only what the first version cannot do without.
    fs::write(
        &index,
        format!(
            "{{\"format\":1,\"skills\":{{\"forest\":{{\"current\":\"{digest}\",\"versions\":\
             [{{\"digest\":\"{digest}\",\"source\":{{\"origin\":\"file\"}}}}]}}}}}}"
        ),
    )?;
    let skill = sound(&place(&dir))?
        .get("forest")
        .cloned()
        .ok_or("missing")?;
    assert!(!skill.enabled && skill.denied.is_empty() && skill.package.is_some());
    fs::write(&index, "{\"format\":1}")?;
    assert!(sound(&place(&dir))?.skills().is_empty());

    // Later fields and tools do not turn a list into a damaged one.
    fs::write(
        place(&dir).join(format!("packages/{digest}.json")),
        forest.package.encode()?,
    )?;
    fs::write(
        &index,
        format!(
            "{{\"format\":1,\"note\":1,\"skills\":{{\"forest\":{{\"enabled\":true,\"pinned\":true,\
             \"denied\":[\"sculpt_terrain\",\"spawn_entity\"],\"current\":\"{digest}\",\"versions\":\
             [{{\"digest\":\"{digest}\",\"stars\":5,\
             \"source\":{{\"origin\":\"archive\",\"name\":\"a.zip\",\"hub\":1}}}}]}}}}}}"
        ),
    )?;
    let mut store = sound(&place(&dir))?;
    let skill = store.get("forest").ok_or("missing")?;
    assert!(skill.ready() && skill.denied == [Tool::Spawn].into());
    // A permission of a tool that is unknown here stays switched off.
    store.permit("forest", Tool::Spawn, true)?;
    assert!(fs::read_to_string(&index)?.contains("sculpt_terrain"));
    Ok(())
}

#[test]
fn a_reserved_name_is_refused_even_without_a_source() -> Test {
    let dir = tempfile::tempdir()?;
    let mut store = sound(&place(&dir))?;
    let mut candidate = version("forest", "1", "Text")?;
    let texts = [("SKILL.md".into(), skill("compact", "Text"))].into();
    candidate.package = Arc::new(Package::new(texts)?);
    let result = store.install(&candidate, None);
    assert_eq!(result, Err(Error::Reserved("compact".into())));
    assert!(!place(&dir).exists());
    Ok(())
}

#[test]
fn an_unusable_folder_is_reported() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("file");
    fs::write(&file, "x")?;
    let (mut store, _) = Store::open(file.join("skills"));
    assert_eq!(
        store.install(&version("forest", "1", "Text")?, None),
        Err(Error::Storage)
    );
    fs::create_dir_all(place(&dir).join("index.json"))?;
    let (mut store, problem) = Store::open(place(&dir));
    assert_eq!(problem, Some(Error::Storage));
    assert_eq!(
        store.install(&version("forest", "1", "Text")?, None),
        Err(Error::Storage)
    );
    Ok(())
}

#[test]
fn the_same_texts_always_have_the_same_digest() -> Test {
    // A digest in the project of a user must stay valid in every later version.
    let candidate = open(&[
        Entry::new("references/b.md", "B\r\n"),
        Entry::new("SKILL.md", skill("forest", "Ağaç \"dik\".")),
        Entry::new("references/a.md", "A"),
    ])?;
    // Calculated with another program from the documented form of a stored version.
    let digest = "026b22b634938f67d8f5330835f505962cc0cbc83b850325a3163d3c9fb50adf";
    assert_eq!(candidate.package.digest(), digest);
    let stored = Package::decode(&candidate.package.encode()?, digest)?;
    assert_eq!(stored, *candidate.package);
    Ok(())
}

#[test]
fn a_stored_package_is_checked_like_a_new_one() -> Test {
    let encode = |path: &str, text: &str| {
        serde_json::to_vec(&serde_json::json!({
            "format": 1,
            "files": {"SKILL.md": skill("forest", "Text"), path: text}
        }))
    };
    assert!(Package::decode(&encode("references/a.md", "x")?, "").is_ok());
    for path in ["../a.md", "C:/a.md", "nul", "a\\b.md", "./a.md", "a/"] {
        let result = Package::decode(&encode(path, "x")?, "");
        assert!(matches!(result, Err(Error::Path(_))), "{path}: {result:?}");
    }
    let hidden = Package::decode(&encode("a.md", "a\u{202E}b")?, "");
    assert_eq!(hidden, Err(Error::Hidden("a.md".into())));
    let long = Package::decode(&encode("a.md", &"a".repeat(MAX_TOTAL))?, "");
    assert_eq!(long, Err(Error::Text));
    let newer = b"{\"format\":2,\"files\":{}}";
    assert_eq!(Package::decode(newer, ""), Err(Error::Newer));
    for bytes in [
        &b""[..],
        b"{}",
        b"[]",
        b"{\"format\":1,\"files\":{},\"run\":\"calc\"}",
    ] {
        assert_eq!(
            Package::decode(bytes, ""),
            Err(Error::Broken(String::new()))
        );
    }
    Ok(())
}

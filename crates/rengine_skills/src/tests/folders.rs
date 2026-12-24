//! Sources on the disk: files, folders and links.

use super::*;

fn save(root: &Path, files: &[(&str, &str)]) -> io::Result<()> {
    for (path, text) in files {
        let path = root.join(path);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, text)?;
    }
    Ok(())
}

/// A link to a folder. Windows needs no special rights for a junction.
#[cfg(windows)]
fn link(link: &Path, target: &Path) -> io::Result<()> {
    let done = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()?;
    if done.status.success() {
        Ok(())
    } else {
        Err(io::Error::other("no junction"))
    }
}

#[cfg(unix)]
fn link(link: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[test]
fn a_folder_opens() -> Test {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("orman-kur");
    let text = skill("orman-kur", "Oku: [boylar](references/ağaç boyu.md)");
    save(
        &root,
        &[
            ("SKILL.md", &text),
            ("references/ağaç boyu.md", "Meşe 20 m."),
            ("scripts/run.sh", "echo"),
            (".git/config", "[core]"),
        ],
    )?;
    let candidate = Candidate::open(&root)?;
    check(&candidate);
    let paths: Vec<_> = candidate.package.files().keys().collect();
    assert_eq!(paths, ["SKILL.md", "references/ağaç boyu.md"]);
    assert_eq!(candidate.source.origin, Origin::Folder);
    assert_eq!(candidate.source.name, "orman-kur");
    assert_eq!(candidate.left_out.len(), 1);
    assert!(candidate.warnings.is_empty());
    // Reading leaves no trace in the source.
    assert_eq!(listing(&root)?.len(), 4);

    let other = dir.path().join("Other Name");
    fs::rename(&root, &other)?;
    let candidate = Candidate::open(&other)?;
    assert_eq!(candidate.warnings, [Warning::FolderName]);
    Ok(())
}

#[test]
fn a_file_and_an_archive_open() -> Test {
    let dir = tempfile::tempdir()?;
    let text = skill("forest", "See references/sizes.md");
    let file = dir.path().join("SKILL (2).md");
    fs::write(&file, format!("\u{FEFF}{}", text.replace('\n', "\r\n")))?;
    let single = Candidate::open(&file)?;
    assert_eq!(single.source.origin, Origin::File);
    assert_eq!(single.source.name, "SKILL (2).md");
    assert_eq!(single.package.files()["SKILL.md"], text);
    // The instructions count on a file that a single SKILL.md cannot bring.
    assert_eq!(single.left_out.len(), 1);
    assert_eq!(single.left_out[0].why, Why::Missing);

    let bytes = zip(&[Entry::new("forest/SKILL.md", &text)]);
    for name in ["forest.zip", "forest.ZIP", "forest.skill"] {
        let file = dir.path().join(name);
        fs::write(&file, &bytes)?;
        let packed = Candidate::open(&file)?;
        assert_eq!(packed.source.origin, Origin::Archive);
        // The same texts are the same version, whatever they were packed in.
        assert_eq!(packed.package, single.package);
        fs::remove_file(file)?;
    }
    Ok(())
}

#[test]
fn links_are_never_followed() -> Test {
    let dir = tempfile::tempdir()?;
    let secret = dir.path().join("private");
    save(
        &secret,
        &[
            ("notes.md", "secret"),
            ("SKILL.md", &skill("forest", "Text")),
        ],
    )?;
    let root = dir.path().join("forest");
    save(&root, &[("SKILL.md", &skill("forest", "Text"))])?;
    assert!(Candidate::open(&root).is_ok());

    link(&root.join("references"), &secret)?;
    assert!(root.join("references/notes.md").exists());
    let result = Candidate::open(&root);
    assert_eq!(result.err(), Some(Error::Link("references".into())));

    let direct = dir.path().join("direct");
    link(&direct, &secret)?;
    assert_eq!(
        Candidate::open(&direct).err(),
        Some(Error::Link("direct".into()))
    );
    Ok(())
}

#[test]
fn wrong_sources_are_named() -> Test {
    let dir = tempfile::tempdir()?;
    let at = |name: &str| dir.path().join(name);
    assert_eq!(Candidate::open(&at("nothing.md")).err(), Some(Error::Read));
    for name in ["a.txt", "a", "a.exe", "a.7z"] {
        fs::write(at(name), "x")?;
        assert_eq!(
            Candidate::open(&at(name)).err(),
            Some(Error::Kind),
            "{name}"
        );
    }
    fs::write(at("a.md"), "# Notes")?;
    assert_eq!(Candidate::open(&at("a.md")).err(), Some(Error::Header));
    fs::write(at("a.zip"), "text")?;
    assert_eq!(Candidate::open(&at("a.zip")).err(), Some(Error::Damaged));

    let empty = at("empty");
    fs::create_dir(&empty)?;
    assert_eq!(Candidate::open(&empty).err(), Some(Error::Missing));
    // UTF-16, as some Windows editors save it.
    let wide: Vec<u8> = skill("forest", "Text")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(empty.join("SKILL.md"), [vec![0xFF, 0xFE], wide].concat())?;
    assert_eq!(Candidate::open(&empty).err(), Some(Error::Encoding));
    fs::write(empty.join("SKILL.md"), vec![b'a'; MAX_SKILL + 1])?;
    assert_eq!(Candidate::open(&empty).err(), Some(Error::Text));
    Ok(())
}

#[test]
fn huge_sources_stop_early() -> Test {
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("a.zip");
    fs::File::create(&archive)?.set_len(MAX_ARCHIVE + 1)?;
    assert_eq!(Candidate::open(&archive).err(), Some(Error::Size));

    let root = dir.path().join("forest");
    save(&root, &[("SKILL.md", &skill("forest", "Text"))])?;
    // Space that is only reserved. Nothing reads it.
    let video = root.join("video.mp4");
    fs::File::create(&video)?.set_len(MAX_UNPACKED)?;
    assert_eq!(Candidate::open(&root).err(), Some(Error::Size));
    fs::remove_file(video)?;

    for i in 0..600 {
        fs::create_dir_all(root.join(format!(".git/{i}")))?;
    }
    assert!(Candidate::open(&root).is_ok());
    for i in 0..MAX_ENTRIES {
        fs::write(root.join(format!("{i}.txt")), "")?;
    }
    assert_eq!(Candidate::open(&root).err(), Some(Error::Count));
    Ok(())
}

#[test]
fn a_drop_is_recognized_quickly() -> Test {
    let dir = tempfile::tempdir()?;
    let at = |name: &str| dir.path().join(name);
    for name in ["SKILL.md", "any.MD", "pack.zip", "pack.skill"] {
        assert!(looks_like_skill(&at(name)), "{name}");
    }
    for name in ["tree.glb", "picture.png", "md", "nothing"] {
        assert!(!looks_like_skill(&at(name)), "{name}");
    }
    save(
        dir.path(),
        &[("forest/SKILL.md", "x"), ("unpacked/forest/skill.md", "x")],
    )?;
    save(
        dir.path(),
        &[("project/a/b/SKILL.md", "x"), ("project/notes.md", "x")],
    )?;
    assert!(looks_like_skill(&at("forest")) && looks_like_skill(&at("unpacked")));
    assert!(!looks_like_skill(&at("project")));
    Ok(())
}

//! Build the Windows Setup, the portable archive and their checksums with one command.
//!
//! ```text
//! cargo run --release --locked -p rengine_package
//! ```
//!
//! | Argument | Effect |
//! |---|---|
//! | none | build and check everything |
//! | `--trial` | then install, repair, update and remove the finished Setup in a temporary folder |
//! | `--incomplete` | go on without a program that this workspace does not have yet |
//!
//! The finished files lie in `target/installer`. Nothing is signed, uploaded or installed.

mod archive;
mod error;
mod licenses;
mod pe;
mod programs;
mod scan;
mod spdx;
#[cfg(windows)]
mod trial;
mod workspace;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

#[cfg(windows)]
use rengine_setup::system::EDITOR;
use rengine_setup::{
    files,
    package::{FOLDER, Manifest},
};
use semver::Version;

use crate::{
    error::PackageError,
    programs::{PROGRAMS, Program, SETUP},
    scan::{Scanner, private_values},
    workspace::Workspace,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Wishes from the command line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Wishes {
    trial: bool,
    incomplete: bool,
}

impl Wishes {
    fn read(words: impl Iterator<Item = String>) -> Result<Self, PackageError> {
        let mut this = Self::default();
        for word in words {
            match word.as_str() {
                "--trial" => this.trial = true,
                "--incomplete" => this.incomplete = true,
                _ => return Err(PackageError::Argument(word)),
            }
        }
        Ok(this)
    }
}

fn main() -> ExitCode {
    let words = env::args_os().skip(1);
    let words = words.map(|w| w.to_string_lossy().into_owned());
    match Wishes::read(words).and_then(|wishes| run(&wishes)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rengine_package: {error}");
            ExitCode::FAILURE
        }
    }
}

fn say(label: &str, text: &str) {
    println!("{label:>10}  {text}");
}

fn write(place: &Path, content: impl AsRef<[u8]>) -> Result<(), PackageError> {
    if let Some(folder) = place.parent() {
        fs::create_dir_all(folder).map_err(PackageError::file(folder))?;
    }
    fs::write(place, content).map_err(PackageError::file(place))
}

fn copy(from: &Path, to: &Path) -> Result<(), PackageError> {
    write(to, fs::read(from).map_err(PackageError::file(from))?)
}

/// A text that every editor of Windows shows correctly.
fn text(text: &str) -> String {
    let text = text.replace('\r', "").replace('\n', "\r\n");
    format!("\u{feff}{text}")
}

fn run(wishes: &Wishes) -> Result<(), PackageError> {
    if !cfg!(windows) {
        return Err(PackageError::System);
    }
    let version = Version::parse(VERSION)?;
    let workspace = Workspace::read()?;
    // After a failure nobody should take an older package for the new one.
    let output = workspace.target.join("installer");
    match fs::remove_dir_all(&output) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(PackageError::File(output, e));
        }
        _ => fs::create_dir_all(&output).map_err(PackageError::file(&output))?,
    }

    let mut programs = vec![];
    for program in &PROGRAMS {
        if workspace.has(program.name) {
            programs.push(program);
        } else if wishes.incomplete {
            say("missing", program.name);
        } else {
            return Err(PackageError::Missing(program.name));
        }
    }
    // Only finished files leave this folder, so a failure cannot look like a package.
    let work = output.join("unfinished");
    let stage = work.join("files");
    texts(&workspace, &programs, &stage)?;
    for program in &programs {
        say("building", program.name);
        let file = workspace.build(program.name, None)?;
        let header = program.check(&file, VERSION)?;
        say(
            "checked",
            &format!("needs only {}", header.libraries.join(", ")),
        );
        copy(&file, &stage.join(program.file()))?;
    }

    let scanner = scanner(&workspace);
    let mut private = vec![];
    let names = archive::names(&stage)?;
    for name in &names {
        let place = stage.join(name);
        let bytes = fs::read(&place).map_err(PackageError::file(&place))?;
        private.extend(
            scanner
                .find(&bytes)
                .iter()
                .map(|what| format!("{name}: {what}")),
        );
    }
    if !private.is_empty() {
        return Err(PackageError::Private(private));
    }
    say(
        "scanned",
        &format!(
            "{} files, no key and no folder of this computer",
            names.len()
        ),
    );

    let label = if programs.len() == PROGRAMS.len() {
        ""
    } else {
        "-incomplete"
    };
    // The names stay the same in every release, so that a link to the latest one never breaks.
    let start = format!("{FOLDER}{label}");
    let names = ["Setup.exe", "Portable.zip"].map(|end| format!("{start}-{end}"));
    let [setup, portable] = [&names[0], &names[1]].map(|name| work.join(name));
    let (zip, manifest) = archive::pack(&stage, version, workspace.date())?;
    write(&portable, &zip)?;
    carry(
        &workspace,
        &scanner,
        &work.join("package"),
        &zip,
        &manifest,
        &setup,
    )?;
    #[cfg(windows)]
    if wishes.trial {
        try_out(
            &workspace,
            &scanner,
            &work,
            &manifest,
            [&portable, &setup],
            &programs,
        )?;
    }

    let mut sums = String::new();
    for name in &names {
        let place = output.join(name);
        fs::rename(work.join(name), &place).map_err(PackageError::file(&place))?;
        let file = files::describe(&place, name)?;
        sums += &format!("{}  {name}\n", file.sha256);
        say(
            "finished",
            &format!("{} ({:.1} MB)", place.display(), megabytes(file.size)),
        );
    }
    write(&output.join("SHA256SUMS"), &sums)?;
    fs::remove_dir_all(&work).map_err(PackageError::file(&work))?;
    print!("\n{sums}\n");
    println!(
        "Not signed. Windows shows \"Windows protected your PC\" for the download, and the \
         publisher is unknown."
    );
    Ok(())
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

fn scanner(workspace: &Workspace) -> Scanner {
    let variables = env::vars_os();
    let variables =
        variables.filter_map(|(n, v)| Some((n.into_string().ok()?, v.into_string().ok()?)));
    Scanner::new(&workspace.places(), &private_values(variables))
}

/// The texts of the package. They are collected first, because an unclear license stops all.
fn texts(workspace: &Workspace, programs: &[&Program], stage: &Path) -> Result<(), PackageError> {
    let names: Vec<_> = programs
        .iter()
        .map(|p| p.name)
        .chain([SETUP.name])
        .collect();
    let licenses = licenses::collect(&workspace.linked(&names))?;
    say(
        "licenses",
        &format!("{} packages, {} texts", licenses.packages, licenses.texts),
    );
    let folder = stage.join("licenses");
    write(
        &folder.join("Third-party licenses.txt"),
        text(&licenses.text),
    )?;
    for name in ["LICENSE-MIT", "LICENSE-APACHE"] {
        let place = workspace.root.join(name);
        let content = fs::read_to_string(&place).map_err(PackageError::file(&place))?;
        write(&folder.join(format!("{name}.txt")), text(&content))?;
    }
    copy(
        &standard_library()?,
        &folder.join("Rust standard library.html"),
    )?;
    for (name, content) in [
        ("Read me.txt", include_str!("../texts/Read me.txt")),
        ("Beni oku.txt", include_str!("../texts/Beni oku.txt")),
    ] {
        write(&stage.join(name), text(&read_me(content)))?;
    }
    Ok(())
}

fn read_me(content: &str) -> String {
    content
        .replace("{version}", VERSION)
        .replace("{repository}", env!("CARGO_PKG_REPOSITORY"))
}

/// The license texts of the standard library, which is part of every program.
fn standard_library() -> Result<PathBuf, PackageError> {
    let output = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|e| PackageError::Start("rustc".into(), e))?;
    let root = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    Ok(root.join("share/doc/rust/COPYRIGHT-library.html"))
}

/// Build Setup around an archive and check it.
fn carry(
    workspace: &Workspace,
    scanner: &Scanner,
    package: &Path,
    zip: &[u8],
    manifest: &Manifest,
    setup: &Path,
) -> Result<(), PackageError> {
    // The same code that people run later has to accept the archive.
    archive::unpack(zip, manifest, &package.join("unpacked"))?;
    write(&package.join("package.zip"), zip)?;
    write(&package.join("package.json"), serde_json::to_vec(manifest)?)?;
    say("building", &format!("Setup {}", manifest.version));
    let file = workspace.build(SETUP.name, Some(("RENGINE_PACKAGE", package)))?;
    let header = SETUP.check(&file, VERSION)?;
    let wrong = |what: &str| PackageError::Program(SETUP.name.into(), what.into());
    if !header.system_only {
        return Err(wrong("takes libraries from the folder of downloads"));
    }
    if header.signed {
        return Err(wrong(
            "has a signature, so the texts about the missing one are wrong",
        ));
    }
    let bytes = fs::read(&file).map_err(PackageError::file(&file))?;
    if !bytes.windows(zip.len()).any(|part| part == zip) {
        return Err(wrong("carries another archive"));
    }
    let private = scanner.find(&bytes);
    if !private.is_empty() {
        let named = private.iter().map(|what| format!("Setup: {what}"));
        return Err(PackageError::Private(named.collect()));
    }
    say(
        "checked",
        &format!("needs only {}", header.libraries.join(", ")),
    );
    write(setup, bytes)
}

/// Install, repair, update and remove the finished Setup. A second one with a higher version and
/// other files is built only for this.
#[cfg(windows)]
fn try_out(
    workspace: &Workspace,
    scanner: &Scanner,
    work: &Path,
    manifest: &Manifest,
    [portable, setup]: [&Path; 2],
    programs: &[&Program],
) -> Result<(), PackageError> {
    let stage = work.join("files");
    let unwanted = stage.join("Read me.txt");
    fs::remove_file(&unwanted).map_err(PackageError::file(&unwanted))?;
    write(
        &stage.join("trial").join("New in this version.txt"),
        "Only for the trial",
    )?;
    // Windows ignores bytes after the end of a program, so this one still works.
    let editor = stage.join(EDITOR);
    let mut bytes = fs::read(&editor).map_err(PackageError::file(&editor))?;
    bytes.extend(b"other version");
    write(&editor, bytes)?;
    let version = Version::new(
        manifest.version.major,
        manifest.version.minor,
        manifest.version.patch + 1,
    );
    let (zip, newer) = archive::pack(&stage, version, workspace.date())?;
    let folder = work.join("trial");
    let second = folder.join("REngine-Setup.exe");
    carry(
        workspace,
        scanner,
        &folder.join("package"),
        &zip,
        &newer,
        &second,
    )?;
    let first = trial::Edition { setup, manifest };
    let second = trial::Edition {
        setup: &second,
        manifest: &newer,
    };
    trial::run(&first, &second, portable, programs, work)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Result<Wishes, PackageError> {
        Wishes::read(words.iter().map(|w| (*w).to_owned()))
    }

    #[test]
    fn a_wrong_word_is_named() -> Result<(), PackageError> {
        assert_eq!(read(&[])?, Wishes::default());
        let all = read(&["--incomplete", "--trial"])?;
        assert!(all.trial && all.incomplete);
        let wrong = read(&["--sign"]);
        assert!(matches!(wrong, Err(PackageError::Argument(w)) if w == "--sign"));
        Ok(())
    }

    #[test]
    fn both_read_me_texts_say_the_same() {
        let english = read_me(include_str!("../texts/Read me.txt"));
        let turkish = read_me(include_str!("../texts/Beni oku.txt"));
        for text in [&english, &turkish] {
            assert!(!text.contains(['{', '}']), "an unknown name is left");
            for word in [
                VERSION,
                "rengine_editor.exe",
                "SHA256SUMS",
                "1809",
                r"%LOCALAPPDATA%\REngine",
                env!("CARGO_PKG_REPOSITORY"),
            ] {
                assert!(text.contains(word), "{word}");
            }
            assert!(text.lines().all(|line| line.chars().count() <= 100));
        }
        // Nobody may think that the program is signed.
        assert!(english.contains("REngine has no digital signature yet"));
        assert!(turkish.contains("REngine'in henüz dijital imzası yok"));
        let headings = |text: &str| {
            let heading = |line: &&str| !line.is_empty() && !line.starts_with([' ', '=']);
            text.lines().filter(heading).count()
        };
        assert_eq!(headings(&english), headings(&turkish));
    }

    #[test]
    fn texts_get_the_line_ends_of_windows_once() {
        assert_eq!(text("a\nş\r\n"), "\u{feff}a\r\nş\r\n");
    }
}

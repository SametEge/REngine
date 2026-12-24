//! The program file as Windows, Setup and a second start use it. No test opens a window.
#![cfg(windows)]

use std::{
    ffi::OsStr,
    fs, io,
    path::Path,
    process::{Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

use rengine_editor::instance::Seat;

type Check<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PROGRAM: &str = env!("CARGO_BIN_EXE_rengine_editor");

/// A program file, the local data of a user and the folder in which the program is started.
struct Start<'a> {
    program: &'a Path,
    data: &'a Path,
    from: &'a Path,
}

impl Start<'_> {
    /// Run the program to its end. It is stopped if it does not come to one.
    fn with<A: AsRef<OsStr>>(&self, arguments: &[A]) -> Check<Output> {
        let mut child = Command::new(self.program)
            .args(arguments)
            .current_dir(self.from)
            .env("LOCALAPPDATA", self.data)
            .env("RENGINE_QUIET", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let limit = Instant::now() + Duration::from_secs(120);
        while child.try_wait()?.is_none() {
            if Instant::now() > limit {
                child.kill()?;
                return Err(format!("no end: {:?}", child.wait_with_output()?).into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(child.wait_with_output()?)
    }
    fn code<A: AsRef<OsStr>>(&self, arguments: &[A]) -> Check<Option<i32>> {
        Ok(self.with(arguments)?.status.code())
    }
}

#[test]
fn the_version_is_told_without_touching_the_profile() -> Check {
    let data = tempfile::tempdir()?;
    let start = Start {
        program: Path::new(PROGRAM),
        data: data.path(),
        from: data.path(),
    };
    let told = start.with(&["--version"])?;
    assert_eq!(told.status.code(), Some(0));
    let version = concat!("REngine ", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8(told.stdout)?.trim_end(), version);
    assert_eq!(start.code(&["--running"])?, Some(0));
    assert_eq!(fs::read_dir(data.path())?.count(), 0);
    Ok(())
}

#[test]
fn a_second_start_from_any_folder_hands_its_project_over() -> Check {
    let dir = tempfile::tempdir()?;
    // The folder of an installation, a USB stick or a download can have any name.
    let folder = dir.path().join("Program Dosyaları (şğıİ) & Co, 100%");
    let games = dir.path().join("Oyunlarım · 2");
    let data = dir.path().join("Veri");
    for path in [&folder, &games, &data] {
        fs::create_dir(path)?;
    }
    let program = folder.join("rengine_editor.exe");
    fs::copy(PROGRAM, &program)?;
    let start = Start {
        program: &program,
        data: &data,
        from: &games,
    };
    let seat = Seat::take(&data.join("REngine"))?.ok_or("the place is taken")?;
    let (sender, arrived) = mpsc::channel();
    seat.listen(move |project| {
        let sent = sender.send(project).is_ok();
        async move { sent }
    })?;
    // This also proves that the program looks at the profile of this test and opens no window.
    assert_eq!(start.code(&["--running"])?, Some(20));
    let game = games.join("Kale");
    let absolute = game.to_str().ok_or("path")?.to_owned();
    for (argument, project) in [
        ("Kale", game.clone()),
        (r".\Kale\scene.json", game.join("scene.json")),
        (absolute.as_str(), game.clone()),
    ] {
        assert_eq!(start.code(&["--unknown", argument])?, Some(0), "{argument}");
        assert_eq!(arrived.try_recv()?, Some(project));
    }
    assert_eq!(start.code::<&str>(&[])?, Some(0));
    assert_eq!(arrived.try_recv()?, None);
    drop(seat);
    assert_eq!(start.code(&["--running"])?, Some(0));
    // Nothing was written beside the program or in the folder of the start.
    let names = |path: &Path| -> io::Result<Vec<_>> {
        fs::read_dir(path)?.map(|e| Ok(e?.file_name())).collect()
    };
    assert_eq!(names(&folder)?, ["rengine_editor.exe"]);
    assert!(names(&games)?.is_empty());
    Ok(())
}

#[test]
fn setup_deletes_settings_but_no_project() -> Check {
    let data = tempfile::tempdir()?;
    let profile = data.path().join("REngine");
    let scene = profile.join("Projeler").join("Kale").join("scene.json");
    let settings = profile.join("settings").join("user.json");
    for file in [&scene, &settings] {
        fs::create_dir_all(file.parent().ok_or("folder")?)?;
        fs::write(file, b"{}")?;
    }
    let start = Start {
        program: Path::new(PROGRAM),
        data: data.path(),
        from: data.path(),
    };
    let forget = [OsStr::new("--forget-settings"), profile.as_os_str()];
    let seat = Seat::take(&profile)?.ok_or("the place is taken")?;
    assert_eq!(start.code(&forget)?, Some(20));
    drop(seat);
    assert!(settings.exists());
    assert_eq!(start.code(&["--forget-settings"])?, Some(1));
    assert_eq!(start.code(&["--forget-accounts"])?, Some(1));
    assert!(settings.exists());
    assert_eq!(start.code(&forget)?, Some(0));
    assert!(scene.exists() && !settings.exists());
    Ok(())
}

#[test]
#[ignore = "needs a graphics device"]
fn setup_learns_the_name_of_the_graphics_card() -> Check {
    let data = tempfile::tempdir()?;
    let start = Start {
        program: Path::new(PROGRAM),
        data: data.path(),
        from: data.path(),
    };
    let told = start.with(&["--check"])?;
    assert_eq!(told.status.code(), Some(0), "{told:?}");
    let name = String::from_utf8(told.stdout)?;
    assert!(name.contains(", "), "{name}");
    assert_eq!(fs::read_dir(data.path())?.count(), 0);
    Ok(())
}

/// Little-endian numbers and the parts of a program file.
struct Image(Vec<u8>);

impl Image {
    fn open(path: &str) -> io::Result<Self> {
        fs::read(path).map(Self)
    }
    fn number(&self, at: usize, bytes: usize) -> Check<usize> {
        let part = self.0.get(at..at + bytes).ok_or("the file is too short")?;
        Ok(part.iter().rev().fold(0, |n, b| (n << 8) | usize::from(*b)))
    }
    fn header(&self) -> Check<usize> {
        let at = self.number(0x3c, 4)?;
        assert_eq!(self.0.get(at..at + 4), Some(&b"PE\0\0"[..]));
        Ok(at)
    }
    fn section(&self, name: &[u8]) -> Check<&[u8]> {
        let header = self.header()?;
        let table = header + 24 + self.number(header + 20, 2)?;
        for at in (0..self.number(header + 6, 2)?).map(|n| table + 40 * n) {
            if self.0.get(at..at + 8).ok_or("section")?.starts_with(name) {
                let (size, start) = (self.number(at + 16, 4)?, self.number(at + 20, 4)?);
                return Ok(self.0.get(start..start + size).ok_or("section")?);
            }
        }
        Err("no such section".into())
    }
}

fn position(data: &[u8], wanted: &[u8]) -> Option<usize> {
    data.windows(wanted.len()).position(|part| part == wanted)
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

#[test]
fn explorer_finds_icon_version_and_manifest() -> Check {
    let image = Image::open(PROGRAM)?;
    let resources = image.section(b".rsrc")?;
    let icon = Image(include_bytes!("../kanat.ico").to_vec());
    let sizes = icon.number(4, 2)?;
    assert!(sizes >= 4, "only {sizes} sizes");
    for entry in (0..sizes).map(|n| 6 + 16 * n) {
        let (size, start) = (icon.number(entry + 8, 4)?, icon.number(entry + 12, 4)?);
        let picture = icon.0.get(start..start + size).ok_or("picture")?;
        assert!(position(resources, picture).is_some(), "size {size}");
    }
    let version = env!("CARGO_PKG_VERSION");
    for (name, value) in [
        ("ProductName", "REngine"),
        ("FileDescription", "REngine"),
        ("CompanyName", "Samet Ege"),
        ("OriginalFilename", "rengine_editor.exe"),
        ("ProductVersion", version),
        ("FileVersion", version),
    ] {
        let name_bytes = wide(name);
        let at = position(resources, &name_bytes).ok_or(name)? + name_bytes.len();
        let padding = resources[at..].iter().take_while(|b| **b == 0).count();
        let found = &resources[at + padding..];
        assert!(found.starts_with(&wide(value)), "{name}");
    }
    let numbers = position(resources, &0xfeef_04bd_u32.to_le_bytes()).ok_or("numbers")?;
    let part = |at: usize| usize::from(u16::from_le_bytes([resources[at], resources[at + 1]]));
    let found = [10, 8, 14]
        .map(|at| part(numbers + at).to_string())
        .join(".");
    assert_eq!(found, version.split(['-', '+']).next().unwrap_or_default());
    for setting in [
        "asInvoker",
        "PerMonitorV2",
        "longPathAware",
        "Microsoft.Windows.Common-Controls",
    ] {
        let found = position(resources, setting.as_bytes());
        assert!(found.is_some(), "{setting}");
    }
    Ok(())
}

#[test]
fn a_new_windows_can_load_the_program() -> Check {
    let image = Image::open(PROGRAM)?;
    // These files belong to a separate download.
    let missing = ["vcruntime140", "msvcp140"];
    for part in image.0.split(|b| *b == 0) {
        if let Ok(name) = str::from_utf8(part)
            && name.len() < 40
        {
            let name = name.to_ascii_lowercase();
            assert!(!missing.iter().any(|m| name.starts_with(m)), "{name}");
        }
    }
    // Only a program for developers has a console.
    let console = if cfg!(debug_assertions) { 3 } else { 2 };
    assert_eq!(image.number(image.header()? + 24 + 68, 2)?, console);
    // The program names its debug file, but not the folder of the builder.
    let entries = image.0.windows(4).enumerate();
    let named: Vec<_> = entries
        .filter(|(_, mark)| *mark == b"RSDS")
        .filter_map(|(at, _)| image.0.get(at + 24..)?.split(|b| *b == 0).next())
        .filter_map(|name| str::from_utf8(name).ok())
        .filter(|name| name.ends_with(".pdb"))
        .collect();
    assert_eq!(named, ["rengine_editor.pdb"]);
    Ok(())
}

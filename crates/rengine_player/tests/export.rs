//! Exports a project with the real player program, and starts the finished game like another
//! computer would: from another folder, without the project and without REngine.
#![cfg(windows)]

use std::{
    collections::BTreeMap,
    error::Error,
    fs, io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use rengine_core::{EntityUid, Kind, ProjectSnapshot, Resource, SceneCommand, SceneOp, Shape};
use rengine_export::{
    ExportError, Finished, Issue, Level, Progress, SelfTest, Settings, Step, Target, trial::Outcome,
};
use rengine_game::{
    course,
    project::{self, Document},
};
use tempfile::TempDir;

type Check = Result<(), Box<dyn Error>>;

const PLAYER: &str = env!("CARGO_BIN_EXE_rengine_player");
const ICON: &[u8] = include_bytes!("../oyun.ico");
const CRYSTAL: &[u8] = include_bytes!("../../rengine_runtime/tests/fixtures/Kristal.gltf");
/// Four blue pixels.
const SKY: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0\
    \x72\xb6\x0d\x24\0\0\0\x11IDAT\x78\xda\x63\x88\x5a\xf0\xec\x3f\x08\x33\xc0\x18\0\x63\
    \x04\x0b\x7d\xc3\x39\x84\xda\0\0\0\0IEND\xae\x42\x60\x82";

const TITLE: &str = "Şövalye'nin Kristal Avı";
const PLAIN: &str = "Sovalyenin-Kristal-Avi";
/// The player, the finish, three coins, 17 parts of the island and the crystal.
const VISIBLE: usize = 23;

/// A tenth of a second of sound.
fn bell() -> Vec<u8> {
    let samples: Vec<u8> = (0..800_i16)
        .flat_map(|n| ((n % 40 - 20) * 200).to_le_bytes())
        .collect();
    let size = samples.len() as u32;
    [
        b"RIFF".as_slice(),
        &(size + 36).to_le_bytes(),
        b"WAVEfmt ",
        &16_u32.to_le_bytes(),
        &[1, 0, 1, 0],
        &8000_u32.to_le_bytes(),
        &16000_u32.to_le_bytes(),
        &[2, 0, 16, 0],
        b"data",
        &size.to_le_bytes(),
        &samples,
    ]
    .concat()
}

fn folder(name: &str) -> io::Result<TempDir> {
    tempfile::Builder::new().prefix(name).tempdir()
}

/// Content of every file around the game that no player may receive.
const AROUND: &str = "nur-hier-91c4";

/// A project as the editor saves it. The game starts in its second scene.
struct Sample {
    dir: TempDir,
    /// Files that the start scene uses, by their name in the finished game.
    used: Vec<String>,
}

/// Put a file into the project and its catalog. Returns the catalog entry and the file.
fn import(
    dir: &Path,
    scene: &mut ProjectSnapshot,
    name: &str,
    bytes: &[u8],
    kind: Kind,
) -> Result<(EntityUid, EntityUid), Box<dyn Error>> {
    let (id, source) = (EntityUid::generate(), EntityUid::generate());
    fs::write(project::source_path(dir, source), bytes)?;
    let value = Resource {
        source,
        digest: project::digest(bytes),
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: -12,
    };
    scene.edit(&[SceneOp::Resource {
        id,
        value: Some(value),
    }])?;
    Ok((id, source))
}

impl Sample {
    fn new() -> Result<Self, Box<dyn Error>> {
        let dir = folder("Elif'in projeleri ")?;
        let root = dir.path();
        fs::create_dir(root.join("assets"))?;
        let mut scene = ProjectSnapshot::default();
        let add =
            |scene: &mut ProjectSnapshot, name, bytes, kind| import(root, scene, name, bytes, kind);
        let (statue, _) = add(&mut scene, "Yalnız Ana.gltf", CRYSTAL, Kind::Model)?;
        let (secret, _) = add(&mut scene, "Gizli Sandık.png", SKY, Kind::Texture)?;
        add(&mut scene, "Kullanılmayan.gltf", CRYSTAL, Kind::Model)?;
        let (crystal, a) = add(&mut scene, "Işıklı Kristal.gltf", CRYSTAL, Kind::Model)?;
        let (sky, b) = add(&mut scene, "Gökyüzü.png", SKY, Kind::Texture)?;
        let (chime, c) = add(&mut scene, "Çıngırak.wav", &bell(), Kind::Audio)?;
        let spawn = |scene: &mut ProjectSnapshot, data| {
            scene.edit(&[SceneOp::SpawnEntity {
                entity: EntityUid::generate(),
                data,
            }])
        };

        // The first scene only holds a statue and does not belong to the game.
        let mut data = course::coin(0, None, true);
        data.gameplay = None;
        data.name = "Bitmemiş heykel".into();
        data.shape = Shape::Mesh(statue);
        spawn(&mut scene, data)?;

        // The template with three coins, and a fourth one with an imported model.
        scene.edit(&[SceneOp::Scene {
            command: SceneCommand::New("Buz Ülkesi".into()),
        }])?;
        for mut data in course::build(3, true)?.entities().values().cloned() {
            match data.name.as_str() {
                "Parkur / Ada" => data.components.texture = Some(sky),
                "Bitiş" => data.components.sound = Some(chime),
                _ => {}
            }
            spawn(&mut scene, data)?;
        }
        let mut coin = course::coin(3, Some(1), true);
        coin.name = "Dördüncü altın".into();
        coin.shape = Shape::Mesh(crystal);
        spawn(&mut scene, coin.clone())?;
        coin.name = "Gizli sandık".into();
        coin.shape = Shape::Cube;
        coin.components.hidden = true;
        coin.components.texture = Some(secret);
        spawn(&mut scene, coin)?;

        // The author worked in the other scene when the project was saved.
        for command in [
            SceneCommand::Startup("Buz Ülkesi".into()),
            SceneCommand::Open("Ana".into()),
        ] {
            scene.edit(&[SceneOp::Scene { command }])?;
        }
        let doc = Document {
            version: 1,
            id: Some(serde_json::from_str(
                "\"6f0c3f0e-1d53-4f0e-9d0a-2b7f5f0e9d11\"",
            )?),
            name: TITLE.into(),
            assets: BTreeMap::new(),
            flames: vec![],
            scene,
        };
        fs::write(root.join(project::SCENE), serde_json::to_vec_pretty(&doc)?)?;
        // Other files that people keep in a project folder.
        fs::write(root.join("gizli günlük.txt"), "Sevgili günlük")?;
        fs::write(root.join(".env"), "MESHY_API_KEY=not-a-real-one")?;
        fs::write(root.join("assets/taslak.blend"), "BLENDER")?;
        // What external AI programs, skills and rooms put there, or a person copied there.
        for name in [
            ".mcp.json",
            ".claude/skills/rengine/SKILL.md",
            ".codex/config.toml",
            ".cursor/mcp.json",
            ".agents/skills/rengine/SKILL.md",
            "incoming/Taslak.gltf",
            "rooms/6f0c3f0e/key.json",
            "skills/boss/SKILL.md",
        ] {
            let file = root.join(name);
            fs::create_dir_all(file.parent().ok_or("no folder")?)?;
            fs::write(file, AROUND)?;
        }
        let used = vec![format!("{a}.gltf"), format!("{b}.png"), format!("{c}.wav")];
        Ok(Self { dir, used })
    }

    fn export(&self, settings: &Settings, progress: &Progress) -> Result<Finished, ExportError> {
        rengine_export::export(self.dir.path(), Path::new(PLAYER), settings, progress)
    }

    /// Paths that the players of this game receive.
    fn files(&self, program: &str, more: &[&str]) -> Vec<String> {
        let assets = self.used.iter().map(|name| format!("data/assets/{name}"));
        let mut files: Vec<_> = ["data/game.json", "Licenses.txt", program]
            .iter()
            .chain(more)
            .map(|name| (*name).to_owned())
            .chain(assets)
            .collect();
        files.sort();
        files
    }
}

/// All files below a folder.
fn listing(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = vec![];
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root)?.to_string_lossy();
                found.push(name.replace('\\', "/"));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Names directly inside a folder.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = fs::read_dir(folder)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null());
    command
}

/// Extract with Windows itself instead of the library that wrote the archive.
fn extract(zip: &Path, folder: &Path) -> Check {
    let output = quiet("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$ErrorActionPreference = 'Stop'; \
             Add-Type -AssemblyName System.IO.Compression.FileSystem; \
             [IO.Compression.ZipFile]::ExtractToDirectory($env:GAME_ZIP, $env:GAME_FOLDER)",
        ])
        .env("GAME_ZIP", zip)
        .env("GAME_FOLDER", folder)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into())
    }
}

/// Let a finished game play itself. It gets no window and nothing of this computer's
/// environment, and it ends on its own.
fn play(program: &Path) -> Result<(SelfTest, bool), Box<dyn Error>> {
    let output = quiet(program)
        .arg("--check")
        .env_clear()
        .env(
            "SystemRoot",
            std::env::var_os("SystemRoot").unwrap_or_default(),
        )
        .current_dir(std::env::temp_dir())
        .output()?;
    Ok((
        serde_json::from_slice(&output.stdout)?,
        output.status.success(),
    ))
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

/// Kind of window that a program asks for, and its resources such as the icon.
fn window_and_resources(program: &[u8]) -> Option<(u16, &[u8])> {
    let short = |at: usize| {
        Some(u16::from_le_bytes(
            program.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    let word = |at: usize| {
        let bytes = program.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(bytes)).ok()
    };
    let header = word(0x3c)?;
    let table = header + 24 + usize::from(short(header + 20)?);
    let resources = (0..usize::from(short(header + 6)?)).find_map(|n| {
        let at = table + n * 40;
        if !program.get(at..)?.starts_with(b".rsrc\0") {
            return None;
        }
        program.get(word(at + 20)?..)?.get(..word(at + 16)?)
    })?;
    Some((short(header + 24 + 68)?, resources))
}

#[test]
fn a_friend_receives_only_the_game_and_plays_it_to_the_end() -> Check {
    let sample = Sample::new()?;
    let out = folder("Çıktı klasörü ")?;
    let settings = Settings {
        folder: out.path().into(),
        turkish: true,
        ..Settings::default()
    };
    let done = sample.export(&settings, &Progress::default())?;
    let zip = format!("{TITLE}.zip");
    assert_eq!(done.path, out.path().join(&zip));
    assert_eq!(names(out.path())?, [zip], "no working files are left");
    assert_eq!(done.bytes, fs::metadata(&done.path)?.len());

    let assets = (CRYSTAL.len() + SKY.len() + bell().len()) as u64;
    let passed: Vec<_> = done.report.of(Level::Passed).cloned().collect();
    let seconds = done.test.trial.as_ref().map_or(0, |t| t.seconds);
    assert_eq!(
        passed,
        [
            Issue::StartScene("Buz Ülkesi".into(), VISIBLE),
            Issue::Assets(3, assets),
            Issue::Links,
            Issue::Finished(4, 4, seconds),
            Issue::Program,
            Issue::NoSecrets,
        ]
    );
    let mut warnings = vec![Issue::OtherScenes(vec!["Ana".into()])];
    if cfg!(debug_assertions) {
        warnings.push(Issue::DevelopmentProgram);
    }
    warnings.push(Issue::Unsigned);
    let found: Vec<_> = done.report.of(Level::Warning).cloned().collect();
    assert_eq!(found, warnings);

    // Everything after this happens without the project.
    let program = format!("{TITLE}.exe");
    let expected = sample.files(&program, &["Beni oku.txt"]);
    drop(sample);
    let other = folder("İndirilenler (yeni) ")?;
    extract(&done.path, other.path())?;
    assert_eq!(
        names(other.path())?,
        [TITLE],
        "one folder, nothing scattered"
    );
    let game = other.path().join(TITLE);
    assert_eq!(listing(&game)?, expected);
    for file in &expected {
        let bytes = fs::read(game.join(file))?;
        assert!(!contains(&bytes, AROUND.as_bytes()), "{file}");
    }
    let manifest = fs::read_to_string(game.join("data/game.json"))?;
    assert!(manifest.contains("Işıklı Kristal.gltf") && manifest.contains(TITLE));
    for private in [
        "Gizli",
        "Yalnız",
        "Bitmemiş",
        "Kullanılmayan",
        "Dördüncü",
        "Buz",
    ] {
        assert!(!manifest.contains(private), "{private}");
    }
    let note = fs::read_to_string(game.join("Beni oku.txt"))?;
    assert!(note.contains(&program) && note.contains("WASD"));
    assert!(fs::metadata(game.join("Licenses.txt"))?.len() > 10_000);

    let (answer, success) = play(&game.join(&program))?;
    assert!(success, "{answer:?}");
    assert_eq!((&answer.error, &answer), (&None, &done.test));
    assert_eq!((answer.models, answer.textures, answer.sounds), (1, 1, 1));
    let trial = answer.trial.ok_or("no Play test")?;
    assert_eq!((trial.score, trial.goal), (4, 4));
    assert_eq!(trial.outcome, Outcome::Finished);
    assert_eq!(listing(&game)?, expected, "playing writes nothing");

    // The folder can move, but it has to stay complete.
    let moved = other.path().join("Masaüstü");
    fs::rename(&game, &moved)?;
    assert!(play(&moved.join(&program))?.1);
    let asset = expected
        .iter()
        .find(|n| n.ends_with(".gltf"))
        .ok_or("no model")?;
    fs::remove_file(moved.join(asset))?;
    let (answer, success) = play(&moved.join(&program))?;
    assert!(!success);
    let error = answer.error.unwrap_or_default();
    assert!(
        error.contains("“Işıklı Kristal.gltf” is missing"),
        "{error}"
    );
    // Started from inside the archive, Windows extracts only the program.
    let alone = other.path().join(&program);
    fs::copy(moved.join(&program), &alone)?;
    let (answer, success) = play(&alone)?;
    assert!(!success);
    let error = answer.error.unwrap_or_default();
    assert!(error.contains("Extract the whole ZIP file"), "{error}");

    let bytes = fs::read(alone)?;
    let (window, resources) = window_and_resources(&bytes).ok_or("no resources")?;
    // A finished program opens no console next to its window.
    assert_eq!(window, if cfg!(debug_assertions) { 3 } else { 2 });
    let images = ICON[6..].chunks(16).take(usize::from(ICON[4]));
    for entry in images {
        let number = |at: usize| {
            entry[at..at + 4]
                .iter()
                .rev()
                .fold(0, |n, b| (n << 8) | usize::from(*b))
        };
        let (size, start) = (number(8), number(12));
        assert!(
            contains(resources, &ICON[start..start + size]),
            "icon {}",
            entry[0]
        );
    }
    let wide = |text: &str| {
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    assert!(contains(resources, &wide("REngine game")));
    let person = std::env::var("USERNAME").unwrap_or_default();
    if !person.is_empty() {
        let home = format!("\\Users\\{person}\\");
        assert!(!contains(&bytes, home.as_bytes()), "the builder's name");
    }
    // The program does not even know the parts of Windows that connect or keep passwords.
    let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
    assert!(text.contains("kernel32.dll"));
    for library in [
        "ws2_32", "winhttp", "wininet", "secur32", "crypt32", "ncrypt", "vaultcli",
    ] {
        let wide: String = library.chars().flat_map(|c| [c, '\0']).collect();
        assert!(
            !text.contains(library) && !text.contains(&wide),
            "{library}"
        );
    }
    Ok(())
}

#[test]
fn a_missing_file_stops_the_export_and_names_its_object() -> Check {
    let sample = Sample::new()?;
    let out = folder("Çıktı ")?;
    let model = sample.used[0].replace(".gltf", ".source");
    fs::remove_file(sample.dir.path().join("assets").join(model))?;
    for target in [Target::Friend, Target::Epic] {
        let settings = Settings {
            target,
            folder: out.path().into(),
            ..Settings::default()
        };
        let Err(ExportError::Blocked(report)) = sample.export(&settings, &Progress::default())
        else {
            return Err("the export was not blocked".into());
        };
        let blockers: Vec<_> = report.of(Level::Blocker).collect();
        let (name, objects) = ("Işıklı Kristal.gltf".into(), vec!["Dördüncü altın".into()]);
        assert_eq!(blockers, [&Issue::AssetMissing(name, objects)]);
        assert_eq!(
            blockers[0].to_string(),
            "The file of “Işıklı Kristal.gltf” is missing from the project folder. Import it \
             again. Used by: Dördüncü altın."
        );
        assert!(names(out.path())?.is_empty(), "nothing was written");
    }
    Ok(())
}

#[test]
fn a_folder_with_a_very_long_path_works() -> Check {
    let sample = Sample::new()?;
    let out = folder("Çıktı ")?;
    let deep = out.path().join("Oyunlarım ".repeat(10).trim_end());
    let deep = deep.join("Kış masalı ".repeat(8).trim_end());
    fs::create_dir_all(&deep)?;
    let settings = Settings {
        target: Target::Epic,
        folder: deep.clone(),
        ..Settings::default()
    };
    let done = sample.export(&settings, &Progress::default())?;
    let program = done.path.join("build").join(format!("{PLAIN}.exe"));
    // Windows starts such a program only in this spelling.
    assert!(program.to_string_lossy().encode_utf16().count() > 260);
    let (answer, success) = play(&program.canonicalize()?)?;
    assert!(success && answer == done.test, "{answer:?}");
    assert_eq!(names(&deep)?, [format!("{PLAIN}-Epic")]);
    Ok(())
}

#[test]
fn a_stop_in_any_step_leaves_nothing_behind() -> Check {
    let sample = Sample::new()?;
    let out = folder("Çıktı ")?;
    // A file of the author with a similar name stays as it is.
    fs::write(out.path().join("Kristal.zip"), "eski")?;
    let settings = Settings {
        folder: out.path().into(),
        ..Settings::default()
    };
    for step in [
        Step::Check,
        Step::Copy,
        Step::Test,
        Step::Pack,
        Step::Verify,
    ] {
        let mut stopped = false;
        // A busy computer can sleep through a whole step. Then the game is complete, and the
        // stop needs another attempt.
        for _ in 0..30 {
            let progress = Progress::default();
            let result = thread::scope(|scope| {
                let work = scope.spawn(|| sample.export(&settings, &progress));
                while progress.step() != step && !work.is_finished() {
                    thread::sleep(Duration::from_millis(1));
                }
                progress.cancel();
                work.join()
            });
            match result.map_err(|_| "the export crashed")? {
                Ok(done) => fs::remove_file(done.path)?,
                Err(ExportError::Cancelled) => stopped = true,
                Err(error) => return Err(format!("{step:?}: {error:?}").into()),
            }
            assert_eq!(names(out.path())?, ["Kristal.zip"], "{step:?}");
            if stopped {
                break;
            }
        }
        assert!(stopped, "{step:?}");
    }
    assert_eq!(fs::read_to_string(out.path().join("Kristal.zip"))?, "eski");
    Ok(())
}

#[test]
fn stores_receive_a_folder_with_scripts_and_instructions() -> Check {
    let sample = Sample::new()?;
    let out = folder("Mağaza ")?;
    let program = format!("{PLAIN}.exe");
    let mut settings = Settings {
        target: Target::Steam,
        folder: out.path().into(),
        instructions_turkish: true,
        version: "1.2.0".into(),
        steam_app: "480".into(),
        steam_depot: "481".into(),
        ..Settings::default()
    };
    settings.epic.artifact = "KristalAvi".into();
    let root = |name: &str| out.path().join(name);

    let done = sample.export(&settings, &Progress::default())?;
    assert_eq!(done.path, root(&format!("{PLAIN}-Steam")));
    assert_eq!(
        names(&done.path)?,
        ["OKU - Steam.txt", "content", "output", "scripts"]
    );
    let game = done.path.join("content");
    assert_eq!(listing(&game)?, sample.files(&program, &[]));
    assert!(names(&done.path.join("output"))?.is_empty());
    let scripts = done.path.join("scripts");
    assert_eq!(
        names(&scripts)?,
        [
            "app_build_480.vdf",
            "app_build_480_preview.vdf",
            "depot_build_481.vdf"
        ]
    );
    // The folders in the script are relative to the script.
    let script = fs::read_to_string(scripts.join("app_build_480.vdf"))?;
    let content = script
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"ContentRoot\" "));
    let content = content.ok_or("no content folder")?.trim_matches('"');
    assert_eq!(scripts.join(content).canonicalize()?, game.canonicalize()?);
    let note = fs::read_to_string(done.path.join("OKU - Steam.txt"))?;
    let command = scripts.join("app_build_480.vdf");
    assert!(note.contains(&command.display().to_string()) && note.contains(&program));
    let (answer, success) = play(&game.join(&program))?;
    assert!(success && answer == done.test, "{answer:?}");

    // A second export stands next to the first one.
    let again = sample.export(&settings, &Progress::default())?;
    assert_eq!(again.path, root(&format!("{PLAIN}-Steam-2")));
    assert_eq!(listing(&game)?, sample.files(&program, &[]));

    settings.target = Target::Epic;
    let done = sample.export(&settings, &Progress::default())?;
    assert_eq!(done.path, root(&format!("{PLAIN}-Epic")));
    assert_eq!(names(&done.path)?, ["OKU - Epic.txt", "build", "cloud"]);
    assert_eq!(
        listing(&done.path.join("build"))?,
        sample.files(&program, &[])
    );
    assert!(names(&done.path.join("cloud"))?.is_empty());
    let note = fs::read_to_string(done.path.join("OKU - Epic.txt"))?;
    let build = done
        .path
        .join("build")
        .display()
        .to_string()
        .replace('\\', "/");
    for part in [
        format!("-BuildRoot=\"{build}\""),
        "-ArtifactId=\"KristalAvi\"".into(),
        "-BuildVersion=\"1.2.0\"".into(),
        format!("-AppLaunch=\"{program}\""),
        "[Client ID]".into(),
    ] {
        assert!(note.contains(&part), "{part}");
    }
    assert!(play(&done.path.join("build").join(&program))?.1);
    assert_eq!(names(out.path())?.len(), 3, "no working files are left");
    Ok(())
}

//! The player program that becomes the game's own program.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use rengine_game::{package, project};
use serde::de::DeserializeOwned;

use crate::{Progress, issue::Issue};

/// Largest accepted program. A development build is many times larger than a finished one.
const MAX: usize = 512 << 20;
/// Longest wait for an answer. A busy computer or a virus scanner can hold up the start of a
/// program for a long time, and the author can end the wait at any moment.
const PATIENCE: Duration = Duration::from_secs(120);

/// Where the player program is installed: next to the running editor.
pub fn beside_editor() -> PathBuf {
    let name = format!("rengine_player{}", std::env::consts::EXE_SUFFIX);
    let editor = std::env::current_exe().unwrap_or_default();
    editor.with_file_name(name)
}

/// What the header of a Windows program tells.
#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    /// Libraries that must exist on the computer, in lower case.
    pub libraries: Vec<String>,
    /// The file carries a signature.
    pub signed: bool,
}

/// Read the header of a 64-bit Windows program.
pub fn header(bytes: &[u8]) -> Option<Header> {
    let short = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let word = |at: usize| {
        let value = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
        usize::try_from(value).ok()
    };
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let pe = word(0x3c)?;
    let optional = pe + 24;
    // x86-64 code with a 64-bit optional header.
    if bytes.get(pe..pe + 4)? != b"PE\0\0" || short(pe + 4)? != 0x8664 || short(optional)? != 0x20b
    {
        return None;
    }
    let sections = usize::from(short(pe + 6)?);
    let table = optional + usize::from(short(pe + 20)?);
    let offset = |address: usize| {
        (0..sections).find_map(|n| {
            let section = table + n * 40;
            let start = word(section + 12)?;
            let size = word(section + 8)?.max(word(section + 16)?);
            (start..start + size)
                .contains(&address)
                .then(|| Some(address - start + word(section + 20)?))?
        })
    };
    let mut libraries = vec![];
    // Normal and delayed imports: directory entry, size of a row, place of the name.
    for (entry, row, name) in [(1, 20, 12), (13, 32, 4)] {
        let directory = word(optional + 112 + entry * 8)?;
        if directory == 0 {
            continue;
        }
        let mut at = offset(directory)?;
        loop {
            let place = word(at + name)?;
            if place == 0 {
                break;
            }
            let text = bytes.get(offset(place)?..)?;
            let length = text.iter().take(260).position(|b| *b == 0)?;
            let library = std::str::from_utf8(&text[..length]).ok()?;
            libraries.push(library.to_ascii_lowercase());
            at += row;
        }
    }
    Some(Header {
        libraries,
        signed: word(optional + 112 + 4 * 8 + 4)? > 0,
    })
}

/// Libraries that every 64-bit Windows 10 and 11 has.
fn part_of_windows(library: &str) -> bool {
    const SYSTEM: &[&str] = &[
        "advapi32",
        "avrt",
        "bcrypt",
        "bcryptprimitives",
        "cfgmgr32",
        "combase",
        "comctl32",
        "comdlg32",
        "crypt32",
        "d3d11",
        "d3d12",
        "d3dcompiler_47",
        "dcomp",
        "dwmapi",
        "dwrite",
        "dxgi",
        "gdi32",
        "hid",
        "imm32",
        "kernel32",
        "kernelbase",
        "mmdevapi",
        "ntdll",
        "ole32",
        "oleaut32",
        "opengl32",
        "powrprof",
        "propsys",
        "psapi",
        "rpcrt4",
        "secur32",
        "setupapi",
        "shcore",
        "shell32",
        "shlwapi",
        "user32",
        "userenv",
        "uxtheme",
        "version",
        "winmm",
        "ws2_32",
    ];
    let stem = library.strip_suffix(".dll").unwrap_or(library);
    stem.starts_with("api-ms-win-") || SYSTEM.contains(&stem)
}

/// The spelling that starts a program. Windows refuses a path of more than 260 characters
/// unless it begins with `\\?\`.
fn spelling(program: &Path) -> PathBuf {
    let long = program.as_os_str().len() >= 240;
    let exact = long.then(|| program.canonicalize().ok()).flatten();
    exact.unwrap_or_else(|| program.to_owned())
}

/// Start a program without a window and wait for its answer.
pub(crate) fn ask<T: DeserializeOwned>(
    program: &Path,
    argument: &str,
    progress: &Progress,
) -> Option<T> {
    let mut command = Command::new(spelling(program));
    command
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let output = child.stdout.take()?;
    // Read along, so that a long answer cannot block the program.
    let reader = std::thread::spawn(move || {
        let mut text = vec![];
        let _ = output.take(4 << 20).read_to_end(&mut text);
        text
    });
    let start = Instant::now();
    let finished = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if start.elapsed() < PATIENCE && !progress.cancelled() => {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let text = reader.join().ok()?;
    if !finished {
        return None;
    }
    serde_json::from_slice(&text).ok()
}

/// Overwrite the user name in folder paths that the compiler left inside a program. The
/// length stays the same, so nothing else in the file moves.
fn anonymize(bytes: &mut [u8]) {
    const HOMES: [&[u8]; 2] = [b":\\Users\\", b":/Users/"];
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let Some(home) = HOMES.iter().find(|home| rest.starts_with(home)) else {
            at += 1;
            continue;
        };
        at += home.len();
        let name = bytes[at..].iter().take(64);
        let end = name
            .take_while(|b| !b.is_ascii_control())
            .position(|b| matches!(b, b'\\' | b'/'));
        if let Some(end) = end {
            bytes[at..at + end].fill(b'x');
        }
    }
}

/// Read and check the player program. Without a blocking result its bytes are returned.
pub(crate) fn inspect(
    path: &Path,
    shared: bool,
    progress: &Progress,
    issues: &mut Vec<Issue>,
) -> Option<Vec<u8>> {
    let Ok(mut bytes) = project::read(path, MAX) else {
        issues.push(Issue::ProgramMissing);
        return None;
    };
    let Some(header) = header(&bytes) else {
        issues.push(Issue::ProgramUnusable);
        return None;
    };
    let foreign = header.libraries.iter().find(|l| !part_of_windows(l));
    if let Some(library) = foreign {
        issues.push(Issue::ForeignLibrary(library.clone()));
        return None;
    }
    let about: Option<package::About> = ask(path, "--about", progress);
    let expected = package::About::current();
    let Some(about) = about.filter(|a| {
        (&a.program, a.format, &a.version)
            == (&expected.program, expected.format, &expected.version)
    }) else {
        issues.push(Issue::ProgramUnusable);
        return None;
    };
    issues.push(Issue::Program);
    if about.development {
        issues.push(Issue::DevelopmentProgram);
    }
    if shared && !header.signed {
        issues.push(Issue::Unsigned);
    }
    if !header.signed {
        anonymize(&mut bytes);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_64_bit_windows_program_has_a_header() {
        assert_eq!(header(b""), None);
        assert_eq!(header(b"MZ"), None);
        assert_eq!(header(&[b"\x7fELF".as_slice(), &[0; 200]].concat()), None);
        // A header that points outside the file.
        let mut broken = vec![0; 0x40];
        broken[..2].copy_from_slice(b"MZ");
        broken[0x3c..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(header(&broken), None);
    }

    #[cfg(windows)]
    #[test]
    fn this_test_program_names_its_libraries() -> Result<(), Box<dyn std::error::Error>> {
        let bytes = std::fs::read(std::env::current_exe()?)?;
        let header = header(&bytes).ok_or("no header")?;
        assert!(header.libraries.iter().any(|l| l == "kernel32.dll"));
        assert!(!header.signed);
        // Tests use the separate Visual C++ runtime, which a game must not need.
        assert!(!part_of_windows("vcruntime140.dll"));
        assert!(part_of_windows("api-ms-win-crt-heap-l1-1-0.dll"));
        assert!(part_of_windows("kernel32.dll") && !part_of_windows("steam_api64.dll"));
        Ok(())
    }

    #[test]
    fn the_name_of_the_person_who_built_the_program_is_overwritten() {
        let mut bytes = r"\0at C:\Users\Ayşe Nur\.cargo\src\lib.rs C:/Users/ada/x Users\b"
            .as_bytes()
            .to_vec();
        let length = bytes.len();
        anonymize(&mut bytes);
        assert_eq!(bytes.len(), length);
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            r"\0at C:\Users\xxxxxxxxx\.cargo\src\lib.rs C:/Users/xxx/x Users\b"
        );
        // Nothing ends the name here, so it is not a folder.
        let mut other = [b":\\Users\\".as_slice(), &[b'a'; 80], b"\\"].concat();
        let before = other.clone();
        anonymize(&mut other);
        assert_eq!(other, before);
    }

    #[test]
    fn a_missing_program_is_a_blocking_result() {
        let mut issues = vec![];
        let path = Path::new("no-such-folder/rengine_player.exe");
        assert!(inspect(path, true, &Progress::default(), &mut issues).is_none());
        assert_eq!(issues, [Issue::ProgramMissing]);
    }
}

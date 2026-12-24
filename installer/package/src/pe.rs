//! The header of a Windows program: what it needs, and how it starts.

/// What the header tells.
#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    /// Libraries that have to exist on the computer, in lower case.
    pub libraries: Vec<String>,
    /// It opens windows itself, so Windows gives it no console.
    pub window: bool,
    /// It takes libraries only from the folder of Windows, not from the one beside it.
    pub system_only: bool,
    /// It carries a digital signature.
    pub signed: bool,
}

/// Search flag of Windows for `System32`.
const SYSTEM32: usize = 0x800;

struct File<'a>(&'a [u8]);

impl File<'_> {
    fn number(&self, at: usize, length: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(length)?)?;
        Some(bytes.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b)))
    }

    fn text(&self, at: usize) -> Option<String> {
        let bytes = self.0.get(at..)?.iter().take(260);
        let text: Vec<_> = bytes.copied().take_while(|b| *b != 0).collect();
        String::from_utf8(text).ok()
    }
}

/// Read the header of a 64-bit program for x86 processors. Everything else has none.
pub fn header(bytes: &[u8]) -> Option<Header> {
    let file = File(bytes);
    let start = file.number(0x3c, 4)?;
    let optional = start + 24;
    let known = bytes.starts_with(b"MZ")
        && bytes.get(start..start + 4)? == b"PE\0\0"
        && file.number(start + 4, 2)? == 0x8664
        && file.number(optional, 2)? == 0x20b;
    if !known {
        return None;
    }
    let sections = file.number(start + 6, 2)?;
    let table = optional + file.number(start + 20, 2)?;
    // Place in the file of an address in memory.
    let place = |address: usize| {
        (0..sections).find_map(|n| {
            let section = table + n * 40;
            let from = file.number(section + 12, 4)?;
            let size = file
                .number(section + 8, 4)?
                .max(file.number(section + 16, 4)?);
            let inside = (from..from + size).contains(&address);
            inside.then_some(address - from + file.number(section + 20, 4)?)
        })
    };
    let directory = |n: usize| file.number(optional + 112 + n * 8, 4);
    let mut libraries = vec![];
    // Usual and delayed imports: number of the directory, length of a row, place of the name.
    for (number, row, name) in [(1, 20, 12), (13, 32, 4)] {
        let first = directory(number)?;
        if first == 0 {
            continue;
        }
        let first = place(first)?;
        for n in 0.. {
            let text = file.number(first + n * row + name, 4)?;
            if text == 0 {
                break;
            }
            libraries.push(file.text(place(text)?)?.to_ascii_lowercase());
        }
    }
    libraries.sort();
    libraries.dedup();
    let load = Some(directory(10)?).filter(|at| *at != 0).and_then(place);
    let search = load.and_then(|at| file.number(at + 0x4e, 2));
    Some(Header {
        libraries,
        window: file.number(optional + 68, 2)? == 2,
        system_only: search == Some(SYSTEM32),
        signed: file.number(optional + 112 + 4 * 8 + 4, 4)? > 0,
    })
}

/// Whether every 64-bit Windows 10 and 11 has a library. Anything else would have to come with
/// the program or from a separate download.
pub fn part_of_windows(library: &str) -> bool {
    const KNOWN: [&str; 42] = [
        "advapi32",
        "avrt",
        "bcrypt",
        "bcryptprimitives",
        "cfgmgr32",
        "combase",
        "comctl32",
        "comdlg32",
        "crypt32",
        "cryptbase",
        "cryptprotect",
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
        "winmm",
        "ws2_32",
    ];
    let name = library.strip_suffix(".dll").unwrap_or(library);
    name.starts_with("api-ms-win-") || KNOWN.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_64_bit_windows_program_has_a_header() {
        assert_eq!(header(b""), None);
        assert_eq!(header(b"MZ"), None);
        assert_eq!(header(&[b"\x7fELF".as_slice(), &[0; 300]].concat()), None);
        // The header lies outside the file.
        let mut broken = vec![0; 0x40];
        broken[..2].copy_from_slice(b"MZ");
        broken[0x3c..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(header(&broken), None);
    }

    #[cfg(windows)]
    #[test]
    fn this_test_program_tells_what_it_needs() -> Result<(), Box<dyn std::error::Error>> {
        let bytes = std::fs::read(std::env::current_exe()?)?;
        let own = header(&bytes).ok_or("no header")?;
        assert!(own.libraries.iter().any(|l| l == "kernel32.dll"));
        assert!(!own.window && !own.signed && !own.system_only);
        // A program of Windows itself has a signature or a catalog, and a window.
        let windows = std::env::var_os("SystemRoot").ok_or("no Windows")?;
        let notepad = std::path::Path::new(&windows).join("explorer.exe");
        let explorer = header(&std::fs::read(notepad)?).ok_or("no header")?;
        assert!(explorer.window && explorer.signed);
        // Cut anywhere, it is refused or read, but never leads outside.
        for length in (0..bytes.len().min(4096)).step_by(7) {
            let _ = header(&bytes[..length]);
        }
        Ok(())
    }

    #[test]
    fn a_library_of_a_separate_download_is_foreign() {
        for library in [
            "kernel32.dll",
            "api-ms-win-crt-heap-l1-1-0.dll",
            "d3d12.dll",
        ] {
            assert!(part_of_windows(library), "{library}");
        }
        for library in [
            "vcruntime140.dll",
            "msvcp140.dll",
            "steam_api64.dll",
            "libgcc.dll",
        ] {
            assert!(!part_of_windows(library), "{library}");
        }
    }
}

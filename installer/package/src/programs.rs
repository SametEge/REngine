//! The programs of the package.
//!
//! This list is the only place that knows them. A program is a crate of this workspace with the
//! same name. It lies beside the editor, both in the portable archive and in the program folder,
//! because the editor looks for the others in its own folder.

use std::{fs, path::Path, process::Command};

use crate::{
    error::PackageError,
    pe::{self, Header, part_of_windows},
};

/// One program of the package.
pub struct Program {
    /// Name of the crate and of the file.
    pub name: &'static str,
    /// It opens a window and so must not get a console beside it.
    pub window: bool,
    /// The argument that makes it write its version and end.
    pub question: &'static str,
}

/// Every program that people get.
pub const PROGRAMS: [Program; 4] = [
    // The editor itself.
    Program {
        name: "rengine_editor",
        window: true,
        question: "--version",
    },
    // Copied into every exported game. It is no part of Setup's own work.
    Program {
        name: "rengine_player",
        window: true,
        question: "--about",
    },
    // Started by a coding agent, which reads its output.
    Program {
        name: "rengine_mcp",
        window: false,
        question: "--version",
    },
    // Keeps a shared room open on a computer that stays switched on. The editor does without it.
    Program {
        name: "rengine_server",
        window: false,
        question: "--version",
    },
];

/// Setup itself. It carries the others and is no part of the archive.
pub const SETUP: Program = Program {
    name: "rengine_setup",
    window: true,
    question: "--version",
};

impl Program {
    /// Name of the file.
    pub fn file(&self) -> String {
        format!("{}.exe", self.name)
    }

    /// Refuse a program that would not start on a new Windows or that is another one.
    pub fn check(&self, file: &Path, version: &str) -> Result<Header, PackageError> {
        let wrong = |what: String| PackageError::Program(self.name.into(), what);
        let bytes = fs::read(file).map_err(PackageError::file(file))?;
        let header = pe::header(&bytes).ok_or_else(|| wrong("no 64-bit Windows program".into()))?;
        let foreign = header.libraries.iter().filter(|l| !part_of_windows(l));
        let foreign: Vec<_> = foreign.map(String::as_str).collect();
        if !foreign.is_empty() {
            return Err(wrong(format!(
                "a new Windows does not have {}",
                foreign.join(", ")
            )));
        }
        if header.window != self.window {
            return Err(wrong(
                "opens in the wrong way, see windows_subsystem".into(),
            ));
        }
        // A program that is built for other people says so without opening a window.
        let output = Command::new(file)
            .arg(self.question)
            .env("RENGINE_QUIET", "1")
            .output()
            .map_err(|e| PackageError::Start(self.name.into(), e))?;
        let text = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() || !text.contains(version) {
            let answer = format!(
                "{} answers {:?}, {}",
                self.question,
                text.trim(),
                output.status
            );
            return Err(wrong(answer));
        }
        Ok(header)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing is missing from a package only because a crate has another name.
    #[test]
    fn every_program_is_a_crate_with_the_right_kind_of_window()
    -> Result<(), Box<dyn std::error::Error>> {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
        for Program { name, window, .. } in &PROGRAMS {
            let text = fs::read_to_string(crates.join(name).join("src/main.rs"))?;
            assert_eq!(text.contains("windows_subsystem"), *window, "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_file_that_is_no_program_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join(SETUP.file());
        assert!(matches!(
            SETUP.check(&file, "1.0.0"),
            Err(PackageError::File(..))
        ));
        fs::write(&file, "MZ but nothing more")?;
        assert!(matches!(
            SETUP.check(&file, "1.0.0"),
            Err(PackageError::Program(..))
        ));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_program_with_the_wrong_answer_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        // This test program has a console and answers questions about itself.
        let own = std::env::current_exe()?;
        let program = |window, question| Program {
            name: "rengine_test",
            window,
            question,
        };
        let refused = |program: Program, version| match program.check(&own, version) {
            Err(PackageError::Program(_, what)) => what,
            result => format!("{result:?}"),
        };
        let runtime = refused(program(false, "--help"), "--nocapture");
        // A plain build needs the Visual C++ runtime, unless the flags of the package are set.
        if runtime.contains("vcruntime140.dll") {
            return Ok(());
        }
        assert!(program(false, "--help").check(&own, "--nocapture").is_ok());
        assert!(refused(program(true, "--help"), "--nocapture").contains("wrong way"));
        assert!(refused(program(false, "--help"), "no such text").contains("--help answers"));
        assert!(refused(program(false, "--wrong"), "").contains("--wrong answers"));
        Ok(())
    }
}

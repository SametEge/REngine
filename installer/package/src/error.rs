//! Everything that stops the packaging command. It never leaves a half finished package behind.

use std::{io, path::PathBuf};

use rengine_setup::error::SetupError;

/// Why no package was made.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// Setup needs Windows for its icon, its linker and its trial.
    #[error("the Windows package can only be built on Windows")]
    System,
    /// Unknown words on the command line.
    #[error("unknown argument {0:?}. Use none, --trial or --incomplete")]
    Argument(String),
    /// A file could not be read or written.
    #[error("{place}: {1}", place = .0.display())]
    File(PathBuf, #[source] io::Error),
    /// Cargo or git could not be started.
    #[error("{0} did not start: {1}")]
    Start(String, #[source] io::Error),
    /// Cargo ended with an error, which it has already explained.
    #[error("cargo {0} failed")]
    Cargo(String),
    /// Cargo described the workspace in another way than expected.
    #[error("the answer of cargo metadata is not readable: {0}")]
    Metadata(#[from] serde_json::Error),
    /// The version of the workspace cannot be compared with another one.
    #[error("the version of the workspace: {0}")]
    Version(#[from] semver::Error),
    /// A crate that has to be part of the package does not exist.
    #[error("the crate {0} is missing in this workspace. --incomplete goes on without it")]
    Missing(&'static str),
    /// A program would not start on a new Windows, or it is not what it should be.
    #[error("{0}: {1}")]
    Program(String, String),
    /// The license of a crate is not on the list of accepted ones.
    #[error(
        "{package}: the license {license:?} is not accepted. Read it, and add it to \
         installer/package/src/spdx.rs if REngine may be shared under its terms"
    )]
    License {
        /// Name and version of the crate.
        package: String,
        /// Its license expression.
        license: String,
    },
    /// A crate came without the text of its license.
    #[error("{0}: no license text. Add one to installer/package/src/licenses.rs")]
    Text(String),
    /// The finished files contain something private.
    #[error("private data in the package:\n  {}", .0.join("\n  "))]
    Private(Vec<String>),
    /// The archive could not be written.
    #[error("archive: {0}")]
    Archive(#[from] zip::result::ZipError),
    /// The finished package was refused by the code of Setup.
    #[error("the finished package is not usable: {0}")]
    Unusable(#[from] SetupError),
    /// Setup behaved differently than it has to.
    #[cfg(windows)]
    #[error("trial: {0}")]
    Trial(String),
}

impl PackageError {
    /// Name the file of an error.
    pub fn file(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        |error| Self::File(path, error)
    }
}

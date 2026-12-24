//! Starts the editor for the user, never as a part of the agent.

use std::{
    env, io,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
};

/// The editor is installed next to this program. No other place is searched, so that nothing
/// in a project folder or on the search path can take its role.
fn program() -> io::Result<PathBuf> {
    let name = format!("rengine_editor{}", env::consts::EXE_SUFFIX);
    let path = env::current_exe()?.with_file_name(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// Start the editor without waiting for it.
///
/// An agent ends the whole process tree of its servers, and the editor would lose unsaved work
/// with it. A child would also keep the pipe of the agent open. Therefore the Windows shell
/// starts the editor like after a double click, with the environment of the user.
#[cfg(windows)]
pub(crate) fn editor() -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let windows = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    // Without quotes the Explorer splits a path at a comma. A path never contains quotes.
    let program = format!("\"{}\"", program()?.display());
    spawn(Command::new(windows.join("explorer.exe")).raw_arg(program))
}

/// Start the editor in its own group, so that a signal for the agent does not reach it.
#[cfg(unix)]
pub(crate) fn editor() -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    spawn(Command::new(program()?).process_group(0))
}

fn spawn(command: &mut Command) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // The Windows shell hands the work over and ends with a code that says nothing.
    thread::Builder::new()
        .name("start".to_owned())
        .spawn(move || child.wait())
        .map(drop)
}

//! `REngine-Setup.exe`. See the library of this crate, and `--help` for its arguments.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    rengine_setup::main()
}

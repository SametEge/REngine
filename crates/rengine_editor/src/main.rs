//! The program file of the editor. See the library of this crate for its arguments.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    rengine_editor::main()
}

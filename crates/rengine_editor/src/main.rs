//! Native desktop editor for REngine.

use std::process::ExitCode;

fn main() -> ExitCode {
    match rengine_runtime::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("REngine: {error}");
            ExitCode::FAILURE
        }
    }
}

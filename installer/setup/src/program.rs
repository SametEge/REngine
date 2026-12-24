//! The program file: its arguments, one Setup at a time, and the window or the quiet run.

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
    sync::{Arc, mpsc::channel},
};

use crate::{
    arguments::{Arguments, HELP},
    error::SetupError,
    log::Log,
    package::Package,
    quiet,
    session::{Notify, Outside, Page, Session},
    text::Language,
    window,
    windows::{Windows, check_version, enter, places},
};

const NAME: &str = concat!("REngine Setup ", env!("CARGO_PKG_VERSION"));

/// Do what the arguments of this process ask for.
pub(crate) fn main() -> ExitCode {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let quiet = words.iter().any(|w| w == "--quiet");
    let arguments = match Arguments::read(words) {
        Ok(arguments) => arguments,
        Err(error) => {
            let text = error.message(Language::of_windows());
            tell(&format!("{text}\n\n{HELP}"), quiet);
            return error.code().into();
        }
    };
    if arguments.version {
        let _ = writeln!(io::stdout(), "{NAME}");
        return ExitCode::SUCCESS;
    }
    if arguments.help {
        tell(HELP, quiet);
        return ExitCode::SUCCESS;
    }
    let log = match arguments.log.as_deref().map(Log::open).transpose() {
        Ok(log) => log.unwrap_or_default(),
        Err(error) => {
            tell(&format!("--log: {error}"), quiet);
            return 2.into();
        }
    };
    // Windows cannot delete a folder in which a program was started.
    let _ = env::set_current_dir(env::temp_dir());
    let code = start(&arguments, &log);
    log.line(format_args!("exit code {code}"));
    code.into()
}

fn start(arguments: &Arguments, log: &Log) -> u8 {
    let (places, setup) = (places(), env::current_exe().unwrap_or_default());
    // Before the window opens, because the window needs more libraries of Windows.
    if !arguments.uninstall
        && let Some(library) = places.foreign_library(&setup)
    {
        let error = SetupError::Foreign(library);
        log.line(&error);
        let language = arguments.language.unwrap_or_else(Language::of_windows);
        tell(&error.message(language), arguments.quiet);
        return error.code();
    }
    let (_seat, refusal) = match enter(&arguments.product) {
        // What is installed can also be removed from an old Windows.
        Ok(seat) if arguments.uninstall => (Some(seat), None),
        Ok(seat) => (Some(seat), check_version().err()),
        Err(error) => (None, Some(error)),
    };
    let make = |notify: Notify| {
        let outside = Outside {
            system: Arc::new(Windows),
            places,
            package: Package::carried(),
            setup,
            refusal,
            notify,
            log: log.clone(),
        };
        Session::new(arguments, outside)
    };
    if arguments.quiet {
        let (sender, woken) = channel();
        let mut session = make(Arc::new(move || {
            let _ = sender.send(());
        }));
        let code = quiet::run(&mut session, &woken);
        if let Page::Problem(error) = &session.page {
            let _ = writeln!(io::stderr(), "{error}");
        }
        return code;
    }
    window::run(make).unwrap_or_else(|error| {
        log.line(&error);
        let text = Language::of_windows().pick(
            "Windows could not open the Setup window. You can install REngine without it: start \
             this file with the argument --quiet.",
            "Windows kurulum penceresini açamadı. REngine'i pencere olmadan da kurabilirsin: bu \
             dosyayı --quiet parametresiyle çalıştır.",
        );
        tell(&format!("{text}\n\n{error}"), false);
        1
    })
}

/// Write a text for a terminal, and show it when nobody reads there.
fn tell(text: &str, quiet: bool) {
    let _ = writeln!(io::stderr(), "{text}");
    if !quiet {
        rfd::MessageDialog::new()
            .set_title(NAME)
            .set_description(text)
            .show();
    }
}

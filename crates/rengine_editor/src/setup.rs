//! Answers for the Windows Setup program. They open no window and change no project.
//!
//! The library of this crate lists the arguments and the exit codes.

#[cfg(windows)]
mod profile;

use std::{
    ffi::OsString,
    io::{self, Write},
    process::ExitCode,
    sync::mpsc,
    time::Duration,
};

use rengine_render::gpu::{Attempt, GpuError, Kind, Proof, Wish, attempts};

/// A driver that needs longer than this does not hold up the installation.
const PATIENCE: Duration = Duration::from_secs(20);

/// What the computer offers for drawing. The numbers are the exit codes that Setup reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Graphics {
    /// A graphics card with everything that the editor needs.
    Card = 0,
    /// Windows can only draw in software. The editor opens, but slowly.
    Software = 10,
    /// Nothing here can draw the editor.
    Missing = 11,
    /// The driver gave no answer in time.
    Silent = 12,
}

fn rate(kind: Kind) -> Graphics {
    match kind {
        Kind::Software => Graphics::Software,
        Kind::Discrete | Kind::Integrated | Kind::Other => Graphics::Card,
    }
}

/// Go through the same ways to start drawing as the editor window, but without a window.
fn probe() -> (Graphics, String) {
    first(|way| pollster::block_on(way.prove()))
}

/// The first way that works, or the reason of the last one.
fn first(mut prove: impl FnMut(&Attempt) -> Result<Proof, GpuError>) -> (Graphics, String) {
    let mut why = String::new();
    for attempt in attempts(&Wish::default(), &[]) {
        match prove(&attempt) {
            Ok(Proof { api, card, kind }) => {
                return (rate(kind), format!("{}, {}", card.name, api.label()));
            }
            Err(error) => why = error.to_string(),
        }
    }
    (Graphics::Missing, why)
}

fn check() -> ExitCode {
    let (sender, answer) = mpsc::channel();
    std::thread::spawn(move || sender.send(probe()));
    let (graphics, name) = answer
        .recv_timeout(PATIENCE)
        .unwrap_or((Graphics::Silent, "no answer".into()));
    say(&name);
    ExitCode::from(graphics as u8)
}

/// Without a console or a pipe there is nobody to read this line.
fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

fn finished(done: bool) -> ExitCode {
    if done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Whether a saved key belongs to this product. Names look like `account.service`.
fn owned(target: &str, product: &str) -> bool {
    target == format!("meshy.oauth.{product}")
        || target
            .split_once(".io.github.SametEge.")
            .and_then(|(_, service)| service.strip_prefix(product))
            .is_some_and(|rest| rest.starts_with('.'))
}

/// Remove every key of the product. A product without a name owns nothing.
fn forget_accounts(product: &str) -> bool {
    let names = r"\.SametEge\.|^meshy\.oauth\.";
    !product.is_empty() && forget(names, |target| owned(target, product)).is_ok()
}

/// Remove the keys that `mine` accepts and count them. `names` is a pattern for the search that
/// leaves the entries of other programs alone.
#[cfg(windows)]
fn forget(names: &str, mine: impl Fn(&str) -> bool) -> keyring_core::Result<usize> {
    if let Err(error) = keyring::Entry::store_status() {
        return Err(keyring_core::Error::Invalid(
            "store".into(),
            error.to_string(),
        ));
    }
    let mut removed = 0;
    let names = std::collections::HashMap::from([("pattern", names)]);
    for entry in keyring_core::Entry::search(&names)? {
        let details = entry.get_attributes()?;
        if details.get("target_name").is_some_and(|name| mine(name)) {
            entry.delete_credential()?;
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(not(windows))]
fn forget(_: &str, _: impl Fn(&str) -> bool) -> io::Result<usize> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The answer to an argument of Setup. Every other argument opens the editor.
pub(crate) fn answer(mut arguments: impl Iterator<Item = OsString>) -> Option<ExitCode> {
    let question = arguments.next()?;
    let value = arguments.next().unwrap_or_default();
    Some(match question.to_str()? {
        "--version" => {
            say(crate::PRODUCT);
            ExitCode::SUCCESS
        }
        "--check" => check(),
        "--forget-accounts" => finished(value.to_str().is_some_and(forget_accounts)),
        #[cfg(windows)]
        "--forget-settings" => profile::forget(value.as_ref()),
        #[cfg(windows)]
        "--running" => profile::running(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use rengine_render::gpu::{Api, CardId};

    use super::*;

    fn ask(arguments: &[&str]) -> Option<ExitCode> {
        answer(arguments.iter().map(OsString::from))
    }

    #[test]
    fn setup_reads_different_numbers_for_different_computers() {
        let drawn = |kind| first(|way| Ok(proof(way, kind))).0 as u8;
        assert_eq!(drawn(Kind::Discrete), 0);
        assert_eq!(drawn(Kind::Integrated), 0);
        assert_eq!(drawn(Kind::Other), 0);
        assert_eq!(drawn(Kind::Software), 10);
        let (nothing, why) = first(|way| Err(GpuError::NoCard(way.api)));
        assert_eq!((nothing as u8, why.contains("OpenGL")), (11, true), "{why}");
        assert_eq!(Graphics::Silent as u8, 12);
    }

    fn proof(way: &Attempt, kind: Kind) -> Proof {
        let card = CardId {
            name: "Card".into(),
            ..CardId::default()
        };
        let api = way.api;
        Proof { api, card, kind }
    }

    /// The editor window goes on to the next interface, so Setup must not warn before it.
    #[test]
    fn a_broken_first_interface_is_no_reason_for_a_warning() {
        let broken = Api::NATIVE[0];
        let mut asked = vec![];
        let (graphics, name) = first(|way| {
            asked.push((way.api, way.software));
            if way.api == broken {
                Err(GpuError::NoCard(broken))
            } else {
                Ok(proof(way, Kind::Integrated))
            }
        });
        assert_eq!(graphics, Graphics::Card);
        assert_eq!(asked[0], (broken, false));
        assert!(asked.len() == 2 && asked[1].0 != broken && !asked[1].1);
        assert_eq!(name, format!("Card, {}", asked[1].0.label()));
        // Drawing on the processor comes only after every card.
        let (graphics, _) = first(|way| {
            if way.software {
                Ok(proof(way, Kind::Software))
            } else {
                Err(GpuError::Silent)
            }
        });
        assert_eq!(graphics, Graphics::Software);
    }

    #[test]
    fn only_the_keys_of_the_same_product_are_owned() {
        let id = "0b4e7f7e-7f0e-4c53-9a53-6d5f0a2f6f11";
        for name in [
            "openai.io.github.SametEge.REngine.ai.v1".to_owned(),
            format!("anthropic-{id}.io.github.SametEge.REngine.ai.v1"),
            format!("compatible-{id}.io.github.SametEge.REngine.ai.v2"),
            "meshy.oauth.REngine".into(),
        ] {
            assert!(owned(&name, "REngine"), "{name}");
            assert!(!owned(&name, "REngine-Deneme"), "{name}");
            assert!(!owned(&name, ""), "{name}");
        }
        for name in [
            "meshy.oauth.REngine-Deneme",
            "openai.io.github.SametEge.REngine-Deneme.ai.v1",
            "openai.io.github.SametEge.REngine",
            "git:https://github.com",
            "cli|0123456789abcdef.Codex Auth",
            "REngine",
            "",
        ] {
            assert!(!owned(name, "REngine"), "{name}");
        }
    }

    #[test]
    fn other_arguments_open_the_editor() {
        for arguments in [
            &[][..],
            &["D:/Oyunlar"],
            &["--unknown"],
            &["D:/x", "--check"],
        ] {
            assert_eq!(ask(arguments), None, "{arguments:?}");
        }
        assert_eq!(ask(&["--version"]), Some(ExitCode::SUCCESS));
        // Without a product name nothing may be removed.
        for nothing in [&["--forget-accounts"][..], &["--forget-accounts", ""]] {
            assert_eq!(ask(nothing), Some(ExitCode::FAILURE));
        }
    }

    #[test]
    #[ignore = "needs a graphics device"]
    fn native_gpu_passes_the_setup_check() {
        assert_eq!(probe().0, Graphics::Card);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "writes entries of its own to Windows Credential Manager"]
    fn forgetting_removes_only_the_named_product() -> keyring_core::Result<()> {
        let mine = format!("Test-{}", std::process::id());
        let other = format!("Other-{}", std::process::id());
        let entry = |p: &str| {
            keyring::Entry::new(&format!("io.github.SametEge.{p}.ai.v1"), "openai-example")
        };
        for product in [&mine, &other] {
            entry(product)?.set_secret(b"not a real key")?;
        }
        assert!(forget_accounts(&mine));
        assert!(entry(&mine)?.get_secret().is_err());
        assert_eq!(entry(&other)?.get_secret()?, b"not a real key");
        let names = r"\.SametEge\.";
        assert_eq!(forget(names, |target| owned(target, &other))?, 1);
        assert_eq!(forget(names, |target| owned(target, &other))?, 0);
        Ok(())
    }
}

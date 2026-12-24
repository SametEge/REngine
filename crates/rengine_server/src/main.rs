//! Host a room without the editor, for example on a computer that stays switched on.

use std::{
    error::Error,
    io::{self, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::ExitCode,
};

use rengine_collab::{
    PROTOCOL_VERSION,
    link::{Address, Invite, MAX_HOSTS, valid_host},
    message::{Key, label},
};
use rengine_server::{Host, PORT, RoomError, create, project};

const HELP: &str = "\
Usage:
  rengine_server new <room folder> <project folder> [--owner NAME] [--host NAME] [--port PORT]
      Create a room from a saved project and print the private link of its owner.
      --host is an address of this computer that the owner can reach. Repeat it for more.
  rengine_server run <room folder> [--listen ADDRESS] [--port PORT]
      Open the room until Ctrl+C. Only this computer can connect unless --listen names
      another address, such as 0.0.0.0 for every network of this computer.";

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Values of the options that may follow the two folders.
#[derive(Default)]
struct Options {
    folders: Vec<PathBuf>,
    owner: Option<String>,
    hosts: Vec<String>,
    listen: Option<IpAddr>,
    port: Option<u16>,
}

fn options(args: impl Iterator<Item = String>) -> Outcome<Options> {
    let mut args = args;
    let mut out = Options::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value."));
        match arg.as_str() {
            "--owner" => out.owner = Some(value()?),
            "--host" => out.hosts.push(value()?),
            "--listen" => out.listen = Some(value()?.parse()?),
            "--port" => out.port = Some(value()?.parse()?),
            _ if arg.starts_with('-') => return Err(format!("Unknown option {arg}.").into()),
            _ => out.folders.push(arg.into()),
        }
    }
    Ok(out)
}

/// Create a room. Returns the link of its owner.
fn new_room(options: Options) -> Outcome<String> {
    let [room, saved] = options.folders.as_slice() else {
        return Err("Name the room folder and the project folder.".into());
    };
    let owner = options.owner.as_deref().unwrap_or("Owner");
    let owner = label(owner, 24).ok_or("The owner needs a readable name.")?;
    let mut hosts = options.hosts;
    if hosts.is_empty() {
        hosts.push(Ipv4Addr::LOCALHOST.to_string());
    }
    if hosts.len() > MAX_HOSTS || !hosts.iter().all(|host| valid_host(host)) {
        return Err("Use up to four host names or IP addresses.".into());
    }
    let key = Key::generate().ok_or("The system has no random source.")?;
    let setup = project::read(saved, owner, key.clone())?;
    let id = setup.id;
    let identity = create(room, setup).map_err(|error| match error {
        RoomError::InUse => "This folder already contains a room.".into(),
        error => error.to_string(),
    })?;
    let address = Address {
        room: id,
        identity,
        hosts,
        port: options.port.unwrap_or(PORT),
    };
    Ok(Invite { address, key }.text())
}

/// Wait until someone or the system ends the program.
#[cfg(windows)]
async fn ending() -> io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    let (mut key, mut other_key) = (ctrl_c()?, ctrl_break()?);
    // Windows waits a few seconds after these, which is enough to save.
    let (mut window, mut logoff, mut shutdown) = (ctrl_close()?, ctrl_logoff()?, ctrl_shutdown()?);
    tokio::select! {
        _ = key.recv() => {}
        _ = other_key.recv() => {}
        _ = window.recv() => {}
        _ = logoff.recv() => {}
        _ = shutdown.recv() => {}
    }
    Ok(())
}

/// Wait until someone ends the program.
#[cfg(not(windows))]
async fn ending() -> io::Result<()> {
    tokio::signal::ctrl_c().await
}

fn run_room(folder: &Path, listen: SocketAddr) -> Outcome {
    let host = Host::start(folder, listen)?;
    // The room stays open when nobody reads this, for example without a console.
    let mut out = io::stdout();
    let _ = writeln!(out, "Room {} is open on {}.", host.room(), host.address());
    let _ = writeln!(out, "Press Ctrl+C to close it for everyone.");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(ending())?;
    let saved = host.close();
    saved.map_err(|error| format!("The room could not be saved completely: {error}"))?;
    let _ = writeln!(out, "The room is closed and saved.");
    Ok(())
}

fn start() -> Outcome {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("new") => {
            println!("{}", new_room(options(args)?)?);
            eprintln!("This link is the key of the owner. Do not share it.");
            eprintln!("The owner creates invitations for everyone else in the editor.");
        }
        Some("run") => {
            let options = options(args)?;
            let [folder] = options.folders.as_slice() else {
                return Err("Name the room folder.".into());
            };
            let listen = options.listen.unwrap_or(Ipv4Addr::LOCALHOST.into());
            run_room(folder, (listen, options.port.unwrap_or(PORT)).into())?;
        }
        _ => println!(
            "REngine room server {}, protocol {PROTOCOL_VERSION}\n\n{HELP}",
            env!("CARGO_PKG_VERSION")
        ),
    }
    Ok(())
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

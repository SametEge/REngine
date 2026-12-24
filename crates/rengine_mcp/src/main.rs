//! Program that a coding agent starts. It speaks the Model Context Protocol on standard input
//! and output, and passes the tools on to the running REngine editor.

use std::{io, process::ExitCode, sync::Arc};

use rengine_mcp::{Agent, link, protocol, remote::Remote};
use uuid::Uuid;

const USAGE: &str = "\
Local MCP server of REngine. An agent starts it with the settings that REngine adds to a project.

Usage: rengine_mcp --agent <claude-code|codex|cursor|antigravity> --project <id>
       rengine_mcp --version
       rengine_mcp --help";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Task {
    Serve(Agent, Uuid),
    Version,
    Help,
}

/// Every argument is known and appears once. Anything else is a damaged setting.
fn read(arguments: impl IntoIterator<Item = String>) -> Option<Task> {
    let mut arguments = arguments.into_iter();
    let (mut agent, mut project) = (None, None);
    while let Some(name) = arguments.next() {
        match name.as_str() {
            "--version" | "-V" => return Some(Task::Version),
            "--help" | "-h" => return Some(Task::Help),
            "--agent" if agent.is_none() => agent = Some(Agent::parse(&arguments.next()?)?),
            "--project" if project.is_none() => {
                project = Some(Uuid::try_parse(&arguments.next()?).ok()?);
            }
            _ => return None,
        }
    }
    Some(Task::Serve(agent?, project.filter(|id| !id.is_nil())?))
}

fn main() -> ExitCode {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned());
    let (agent, project) = match read(arguments) {
        Some(Task::Serve(agent, project)) => (agent, project),
        Some(Task::Version) => {
            println!("rengine_mcp {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(Task::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        None => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Some(root) = link::root() else {
        eprintln!("rengine_mcp: the profile folder of the user was not found");
        return ExitCode::FAILURE;
    };
    let remote = Arc::new(Remote::new(agent, project, root));
    // Without this thread the tools still work. The editor only shows the agent as away.
    let _ = remote.attend();
    match protocol::serve(io::stdin().lock(), io::stdout(), remote) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rengine_mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Option<Task> {
        read(text.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn the_editor_and_the_program_agree_about_the_arguments() {
        let project = Uuid::new_v4();
        for agent in Agent::ALL {
            assert_eq!(
                read(rengine_mcp::arguments(agent, project)),
                Some(Task::Serve(agent, project))
            );
        }
        assert_eq!(
            words(&format!("--project {project} --agent codex")),
            Some(Task::Serve(Agent::Codex, project))
        );
        assert_eq!(words("--version"), Some(Task::Version));
        assert_eq!(words("--help"), Some(Task::Help));
    }

    #[test]
    fn damaged_arguments_are_refused() {
        let id = Uuid::new_v4();
        for text in [
            String::new(),
            "--agent".to_owned(),
            "--agent codex".to_owned(),
            format!("--project {id}"),
            format!("--agent other --project {id}"),
            format!("--agent codex --project {}", Uuid::nil()),
            "--agent codex --project ../../secret".to_owned(),
            format!("--agent codex --agent cursor --project {id}"),
            format!("--agent codex --project {id} --shell"),
            format!("--agent codex --project {id} extra"),
        ] {
            assert_eq!(words(&text), None, "{text}");
        }
    }
}

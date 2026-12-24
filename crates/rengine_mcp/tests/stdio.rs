//! The built program in the hands of an agent: a real process with real pipes, and an editor
//! without a window at the other end.

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use rengine_mcp::{
    Agent, Permissions,
    access::Access,
    arguments,
    link::{Closer, Listener, Reply, Request, Status},
    tools::{Answer, Call, answer::Scene},
};
use serde_json::{Value, json};
use uuid::Uuid;

type Test = Result<(), Box<dyn std::error::Error>>;

/// The tests run beside each other, and each one starts its own copy of the program. On Linux a
/// process that is just starting still holds the files that this one is writing, and a program
/// that somebody is writing cannot start. So nobody copies while somebody starts.
static STARTING: Mutex<()> = Mutex::new(());

fn spawn(command: &mut Command) -> std::io::Result<Child> {
    let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// A user profile, and the program in a folder of its own. Next to the built program there may
/// be a real editor, and a test must never open its window.
struct Home {
    folder: tempfile::TempDir,
    program: PathBuf,
    project: Uuid,
}

impl Home {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let built = Path::new(env!("CARGO_BIN_EXE_rengine_mcp"));
        let place = folder.path().join("Program Files (Çam)");
        fs::create_dir(&place)?;
        let program = place.join(built.file_name().ok_or("no name")?);
        {
            let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
            fs::copy(built, &program)?;
        }
        Ok(Self {
            folder,
            program,
            project: Uuid::new_v4(),
        })
    }
    /// The usual place below the home folder.
    fn root(&self) -> PathBuf {
        let usual = if cfg!(windows) {
            "AppData/Local"
        } else {
            ".local/share"
        };
        self.folder.path().join(usual).join("REngine")
    }
    /// An agent may hand over almost no environment.
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .env("USERPROFILE", self.folder.path())
            .env("HOME", self.folder.path())
            .current_dir(self.folder.path());
        if let Some(windows) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", windows);
        }
        command
    }
    /// The program from its start to its end, without any input.
    fn run(&self, arguments: &[&str]) -> std::io::Result<Output> {
        spawn(self.command().args(arguments).stdin(Stdio::null()))?.wait_with_output()
    }
    fn allow(&self, permissions: Permissions) -> std::io::Result<Access> {
        Access::change(&self.root(), |access| {
            access.enabled = true;
            access.allow(Agent::ClaudeCode, self.project, permissions);
        })
    }
    fn start(&self) -> Result<Program, Box<dyn std::error::Error>> {
        let mut child = spawn(
            self.command()
                .args(arguments(Agent::ClaudeCode, self.project))
                .stdin(Stdio::piped()),
        )?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().ok_or("no output")?);
        let (sender, out) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Program { child, input, out })
    }
    /// Every file of the profile with its content.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(folder: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push((path.clone(), fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = vec![];
        walk(self.folder.path(), &mut out);
        out.sort();
        out
    }
}

struct Program {
    child: Child,
    input: Option<ChildStdin>,
    out: Receiver<String>,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Program {
    fn send(&mut self, message: &Value) -> std::io::Result<()> {
        match &mut self.input {
            Some(input) => writeln!(input, "{message}"),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }
    fn next(&self) -> Result<Value, Box<dyn std::error::Error>> {
        let line = self.out.recv_timeout(Duration::from_secs(20))?;
        Ok(serde_json::from_str(&line)?)
    }
    fn ask(
        &mut self,
        id: i64,
        method: &str,
        params: Value,
    ) -> Result<Value, Box<dyn std::error::Error>> {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let answer = self.next()?;
        assert_eq!(answer["id"], id, "{answer}");
        Ok(answer["result"].clone())
    }
    fn tool(&mut self, id: i64, name: &str) -> Result<Value, Box<dyn std::error::Error>> {
        self.ask(id, "tools/call", json!({"name": name, "arguments": {}}))
    }
    fn greet(&mut self) -> Result<Value, Box<dyn std::error::Error>> {
        let hello = self.ask(
            0,
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "test-agent", "version": "1"}}),
        )?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(hello)
    }
    /// Close the input like an agent that ends, and wait for the program.
    fn end(&mut self) -> Result<(ExitStatus, String), Box<dyn std::error::Error>> {
        self.input = None;
        let start = Instant::now();
        let status = loop {
            match self.child.try_wait()? {
                Some(status) => break status,
                None if start.elapsed() > Duration::from_secs(5) => {
                    return Err("the program is still running".into());
                }
                None => thread::sleep(Duration::from_millis(5)),
            }
        };
        let mut errors = String::new();
        if let Some(mut output) = self.child.stderr.take() {
            output.read_to_string(&mut errors)?;
        }
        Ok((status, errors))
    }
}

/// The side of the editor, with the real connection and no window.
struct Editor {
    closer: Closer,
    names: Arc<Mutex<Vec<String>>>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.closer.close();
    }
}

fn editor(root: &Path) -> std::io::Result<Editor> {
    let listener = Listener::open(root)?;
    let closer = listener.closer();
    let names = Arc::<Mutex<Vec<String>>>::default();
    let all = names.clone();
    thread::spawn(move || {
        while let Ok(guest) = listener.accept() {
            let all = all.clone();
            thread::spawn(move || -> std::io::Result<()> {
                let (hello, link) = guest.check()?;
                loop {
                    let status = Status {
                        project: Some(hello.project),
                        name: "Çam Köyü".to_owned(),
                        ..Status::default()
                    };
                    link.answer(&match link.next()? {
                        Request::Tool(Call::ReadScene(question)) => {
                            Reply::Done(Answer::Scene(Box::new(Scene {
                                scene: "Main".to_owned(),
                                total: question.limit,
                                ..Scene::default()
                            })))
                        }
                        Request::Tool(_) => Reply::Refused(rengine_mcp::tools::Refusal::Playing),
                        Request::Attend(name) => {
                            all.lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(name);
                            Reply::Status(status)
                        }
                        Request::Status | Request::Open => Reply::Status(status),
                    })?;
                }
            });
        }
    });
    Ok(Editor { closer, names })
}

#[test]
fn an_agent_works_with_the_editor() -> Test {
    let home = Home::new()?;
    home.allow(Permissions::reviewed())?;
    let editor = editor(&home.root())?;
    let before = home.files();
    let mut program = home.start()?;
    let hello = program.greet()?;
    assert_eq!(hello["serverInfo"]["name"], "rengine");
    let list = program.ask(1, "tools/list", json!({}))?;
    assert_eq!(list["tools"].as_array().map(Vec::len), Some(13));
    let status = program.tool(2, "editor_status")?;
    assert_eq!(status["structuredContent"]["project"], "Çam Köyü");
    let scene = program.tool(3, "read_scene")?;
    assert_eq!(scene["structuredContent"]["scene"], "Main");
    assert_eq!(scene["structuredContent"]["total"], 80);
    let play = program.tool(4, "undo_change")?;
    assert_eq!(play["isError"], true);

    // The editor sees the name of the agent within a few seconds.
    let end = Instant::now() + Duration::from_secs(10);
    let known = || {
        let names = editor.names.lock().unwrap_or_else(PoisonError::into_inner);
        names.iter().any(|name| name == "test-agent")
    };
    while !known() && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(known(), "the agent never appeared in the editor");

    // A program from the Microsoft Store would write to another place, so this one never does.
    assert_eq!(home.files(), before);

    // Taking the connection back works at once, while the program is running.
    Access::change(&home.root(), |access| {
        access.refuse(Agent::ClaudeCode, home.project);
    })?;
    let refused = program.tool(5, "read_scene")?;
    let text = refused["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        refused["isError"] == true && text.contains("has not connected Claude Code"),
        "{text}"
    );

    let (status, errors) = program.end()?;
    assert!(status.success(), "{status}");
    assert_eq!(errors, "");
    Ok(())
}

#[test]
fn a_missing_editor_is_explained() -> Test {
    let home = Home::new()?;
    home.allow(Permissions::reviewed())?;
    let mut program = home.start()?;
    program.greet()?;
    let status = program.tool(1, "editor_status")?;
    assert_eq!(status["structuredContent"]["editor"], "closed");
    let scene = program.tool(2, "read_scene")?;
    let text = scene["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("could not be started"), "{text}");
    assert!(program.end()?.0.success());
    Ok(())
}

#[test]
fn everything_in_one_go_like_from_a_shell() -> Test {
    let home = Home::new()?;
    let mut program = home.start()?;
    // The input ends right after the last request, and all answers still arrive.
    program.send(&json!("nonsense"))?;
    for id in 1..=20 {
        program.send(
            &json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {
            "name": "editor_status", "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {}}}}),
        )?;
    }
    let (status, errors) = program.end()?;
    assert!(status.success() && errors.is_empty(), "{status} {errors}");
    let answers: Vec<_> = (0..21).map(|_| program.next()).collect::<Result<_, _>>()?;
    let connected = answers
        .iter()
        .filter(|answer| answer["result"]["structuredContent"]["connected"] == false)
        .count();
    assert_eq!(connected, 20);
    Ok(())
}

#[test]
fn a_damaged_setting_ends_with_an_explanation() -> Test {
    let home = Home::new()?;
    let id = home.project.to_string();
    for arguments in [
        vec![],
        vec!["--agent", "codex"],
        vec!["--agent", "shell", "--project", &id],
        vec!["--agent", "codex", "--project", "C:/"],
        vec!["--agent", "codex", "--project", &id, "--root", "C:/"],
    ] {
        let output = home.run(&arguments)?;
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        // Standard output belongs to the protocol.
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("Usage"));
    }
    for (argument, part) in [
        ("--version", env!("CARGO_PKG_VERSION")),
        ("--help", "Usage"),
    ] {
        let output = home.run(&[argument])?;
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(part));
    }
    Ok(())
}

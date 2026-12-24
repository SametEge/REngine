use std::{
    io::{BufReader, Cursor, Read},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
};

use uuid::Uuid;

use super::*;
use crate::{
    Agent, Permissions,
    tools::answer::{Decision, Editor, Scene, State},
};

type Test = Result<(), Box<dyn std::error::Error>>;

/// An editor that knows a few tools by heart.
#[derive(Default)]
struct Fake {
    clients: Mutex<Vec<String>>,
    /// Calls of `start_play` wait here until the number is reached.
    gate: Mutex<usize>,
    opened: Condvar,
    waiting: Mutex<usize>,
    cancelled: Mutex<usize>,
}

impl Fake {
    fn open(&self, count: usize) {
        *lock(&self.gate) += count;
        self.opened.notify_all();
    }
}

impl Backend for Fake {
    fn meet(&self, client: &str) {
        lock(&self.clients).push(client.to_owned());
    }
    fn status(&self, _: &Step) -> Overview {
        Overview {
            editor: Editor::Closed,
            connected: true,
            allowed: Permissions::reviewed(),
            project: None,
            unsaved: None,
            playing: None,
            review: None,
            next: "Use read_scene.".to_owned(),
        }
    }
    fn open(&self, _: &Step) -> Result<Overview, Refusal> {
        Err(Refusal::NotConnected(Agent::Codex))
    }
    fn call(&self, call: Call, step: &Step) -> Result<Answer, Refusal> {
        match call {
            Call::ReadScene(question) => Ok(Answer::Scene(Box::new(Scene {
                project: "Köy \"1\"\nline".to_owned(),
                total: question.limit,
                ..Scene::default()
            }))),
            Call::ApplyPreview(wish) => {
                for n in 0..5 {
                    step.report(&format!("Waiting {n}"));
                }
                Ok(Answer::Decision(Decision {
                    preview: wish.preview,
                    state: State::Waiting,
                    revision: 1,
                }))
            }
            Call::StartPlay(_) => {
                *lock(&self.waiting) += 1;
                let mut gate = lock(&self.gate);
                while *gate == 0 {
                    if step.cancelled() {
                        *lock(&self.cancelled) += 1;
                        step.report("Nobody listens");
                        return Err(Refusal::NotOpen);
                    }
                    gate = self
                        .opened
                        .wait_timeout(gate, Duration::from_millis(5))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
                *gate -= 1;
                Err(Refusal::Playing)
            }
            // A mistake in a tool. This does not print anything, unlike a real panic.
            Call::TestPlay(_) => std::panic::resume_unwind(Box::new("broken")),
            _ => Err(Refusal::NotOpen),
        }
    }
}

/// Whole lines that the server writes.
struct Lines(Sender<Vec<u8>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // One write per message, so that two threads cannot mix their lines.
        self.0
            .send(bytes.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn answers(out: &Receiver<Vec<u8>>) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    out.iter().map(|line| message(&line)).collect()
}

/// Every write is one JSON text in one line, whatever the project contains.
fn message(line: &[u8]) -> Result<Value, Box<dyn std::error::Error>> {
    let text = line.strip_suffix(b"\n").ok_or("no line end")?;
    assert!(!text.contains(&b'\n') && !text.contains(&b'\r'));
    let value: Value = serde_json::from_slice(text)?;
    for message in value.as_array().unwrap_or(&vec![value.clone()]) {
        assert_eq!(message["jsonrpc"], "2.0", "{message}");
    }
    Ok(value)
}

/// Send everything at once, close the input, and collect the answers.
fn talk(input: &[u8]) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let (sender, out) = mpsc::channel();
    serve(Cursor::new(input), Lines(sender), Arc::<Fake>::default())?;
    answers(&out)
}

fn ask(messages: &[Value]) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let mut input = String::new();
    for message in messages {
        input.push_str(&message.to_string());
        input.push('\n');
    }
    let mut out = talk(input.as_bytes())?;
    // Calls run at the same time, so that their answers come in any order.
    out.sort_by_key(|message| message["id"].as_i64());
    Ok(out)
}

/// A client that waits for answers before it goes on.
struct Client {
    input: Option<Sender<Vec<u8>>>,
    out: Receiver<Vec<u8>>,
    editor: Arc<Fake>,
    server: thread::JoinHandle<io::Result<()>>,
}

struct Pipe(Receiver<Vec<u8>>, Cursor<Vec<u8>>);

impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let count = self.1.read(buffer)?;
            if count > 0 {
                return Ok(count);
            }
            match self.0.recv() {
                Ok(bytes) => self.1 = Cursor::new(bytes),
                Err(_) => return Ok(0),
            }
        }
    }
}

impl Client {
    fn new() -> Self {
        let (input, pipe) = mpsc::channel();
        let (sender, out) = mpsc::channel();
        let editor = Arc::<Fake>::default();
        let backend = editor.clone();
        let server = thread::spawn(move || {
            let input = BufReader::new(Pipe(pipe, Cursor::default()));
            serve(input, Lines(sender), backend)
        });
        Self {
            input: Some(input),
            out,
            editor,
            server,
        }
    }
    fn send(&self, message: &Value) -> Test {
        let input = self.input.as_ref().ok_or("closed")?;
        input.send(format!("{message}\n").into_bytes())?;
        Ok(())
    }
    fn next(&self) -> Result<Value, Box<dyn std::error::Error>> {
        message(&self.out.recv_timeout(Duration::from_secs(10))?)
    }
    fn nothing(&self) -> bool {
        let wait = Duration::from_millis(150);
        self.out.recv_timeout(wait) == Err(RecvTimeoutError::Timeout)
    }
    fn wait(&self, count: usize) {
        while *lock(&self.editor.waiting) < count {
            thread::sleep(Duration::from_millis(2));
        }
    }
    fn close(mut self) -> Test {
        self.input = None;
        self.server.join().map_err(|_| "the server failed")??;
        Ok(())
    }
}

fn request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// A request in the way of revision 2026-07-28.
fn modern(id: i64, method: &str, mut params: Value) -> Value {
    params["_meta"][REVISION] = json!(MODERN);
    params["_meta"][CAPABILITIES] = json!({});
    params["_meta"][CLIENT] = json!({"name": "New agent", "version": "9"});
    request(id, method, params)
}

fn greeting(revision: &str) -> Value {
    request(
        0,
        "initialize",
        json!({"protocolVersion": revision, "capabilities": {},
            "clientInfo": {"name": "Old agent", "version": "1"}}),
    )
}

fn code(message: &Value) -> i64 {
    message["error"]["code"].as_i64().unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------

#[test]
fn a_modern_agent_needs_no_greeting() -> Test {
    let out = ask(&[
        modern(1, "server/discover", json!({})),
        modern(2, "tools/list", json!({})),
        modern(
            3,
            "tools/call",
            json!({"name": "read_scene", "arguments": {"limit": 7}}),
        ),
        modern(4, "tools/call", json!({"name": "editor_status"})),
    ])?;
    assert_eq!(out.len(), 4);
    for message in &out {
        let result = &message["result"];
        assert_eq!(result["resultType"], "complete", "{message}");
        assert_eq!(result["_meta"][SERVER_INFO]["name"], "rengine");
        assert!(result["_meta"][SERVER_INFO]["version"].is_string());
    }
    let discover = &out[0]["result"];
    assert_eq!(discover["supportedVersions"][0], MODERN);
    assert_eq!(
        discover["supportedVersions"].as_array().map(Vec::len),
        Some(5)
    );
    assert!(discover["capabilities"]["tools"].is_object());
    assert!(
        discover["instructions"]
            .as_str()
            .is_some_and(|t| t.len() < 2048)
    );
    for result in [discover, &out[1]["result"]] {
        assert!(result["ttlMs"].is_u64());
        assert_eq!(result["cacheScope"], "public");
    }
    let list = out[1]["result"]["tools"].as_array().ok_or("no list")?;
    assert_eq!(list.len(), tools::list().len());
    let call = &out[2]["result"];
    assert_eq!(call["isError"], false);
    assert_eq!(call["structuredContent"]["total"], 7);
    let text = call["content"][0]["text"].as_str().ok_or("no text")?;
    assert_eq!(
        serde_json::from_str::<Value>(text)?,
        call["structuredContent"]
    );
    assert_eq!(out[3]["result"]["structuredContent"]["editor"], "closed");
    Ok(())
}

#[test]
fn a_modern_request_must_be_complete() -> Test {
    let with = |meta: Value| request(1, "tools/list", json!({"_meta": meta}));
    for (message, expected) in [
        (with(json!({REVISION: MODERN})), PARAMS),
        (with(json!({REVISION: MODERN, CAPABILITIES: true})), PARAMS),
        (
            with(json!({REVISION: 20_260_728, CAPABILITIES: {}})),
            PARAMS,
        ),
        (with(json!("2026-07-28")), PARAMS),
        (
            with(json!({REVISION: "2030-01-01", CAPABILITIES: {}})),
            UNSUPPORTED,
        ),
        // Older revisions always begin with a greeting.
        (
            with(json!({REVISION: LEGACY[0], CAPABILITIES: {}})),
            UNSUPPORTED,
        ),
        // What the new revision removed.
        (
            modern(1, "initialize", json!({"protocolVersion": MODERN})),
            METHOD,
        ),
        (modern(1, "ping", json!({})), METHOD),
        (
            modern(1, "logging/setLevel", json!({"level": "debug"})),
            METHOD,
        ),
        (modern(1, "resources/list", json!({})), METHOD),
    ] {
        let out = ask(std::slice::from_ref(&message))?;
        assert_eq!(out.len(), 1);
        assert_eq!(
            code(&out[0]),
            i64::from(expected),
            "{message} gave {}",
            out[0]
        );
        assert_eq!(out[0]["id"], 1);
        if expected == UNSUPPORTED {
            let data = &out[0]["error"]["data"];
            assert_eq!(data["supported"], json!(revisions()));
            assert!(data["requested"].is_string());
        }
    }
    Ok(())
}

#[test]
fn an_older_agent_gets_only_what_its_revision_knows() -> Test {
    for revision in LEGACY {
        let out = ask(&[
            greeting(revision),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            request(1, "tools/list", json!({})),
            request(
                2,
                "tools/call",
                json!({"name": "read_scene", "arguments": {}}),
            ),
            request(3, "ping", json!({})),
            request(4, "server/discover", json!({})),
        ])?;
        assert_eq!(out.len(), 5, "{revision}");
        let hello = &out[0]["result"];
        assert_eq!(hello["protocolVersion"], revision);
        assert_eq!(hello["serverInfo"]["name"], "rengine");
        assert_eq!(hello["capabilities"], json!({"tools": {}}));
        let (hints, structured) = (revision >= "2025-03-26", revision >= "2025-06-18");
        assert_eq!(hello["serverInfo"].get("title").is_some(), structured);
        let tools = out[1]["result"]["tools"].as_array().ok_or("no list")?;
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool.get("annotations").is_some(), hints, "{revision}");
            assert_eq!(tool.get("title").is_some(), structured);
            assert_eq!(tool.get("outputSchema").is_some(), structured);
        }
        let call = &out[2]["result"];
        assert!(call["content"][0]["text"].is_string());
        assert_eq!(call.get("structuredContent").is_some(), structured);
        assert_eq!(out[3]["result"], json!({}));
        assert_eq!(code(&out[4]), i64::from(METHOD));
        // Nothing of the new revision is mixed in.
        for message in &out[..4] {
            for key in ["resultType", "ttlMs", "cacheScope", "_meta"] {
                assert!(message["result"].get(key).is_none(), "{revision}: {key}");
            }
        }
    }
    Ok(())
}

#[test]
fn an_unknown_revision_gets_the_newest_older_one() -> Test {
    for revision in [
        "2024-10-07",
        "2026-07-28",
        "9999-99-99",
        "",
        "DRAFT-2026-v1",
    ] {
        let out = ask(&[greeting(revision)])?;
        assert_eq!(out[0]["result"]["protocolVersion"], LEGACY[0], "{revision}");
    }
    for bad in [
        json!({}),
        json!({"protocolVersion": 5}),
        json!({"protocolVersion": LEGACY[0], "capabilities": []}),
        json!({"protocolVersion": LEGACY[0], "clientInfo": "me"}),
    ] {
        let out = ask(&[request(1, "initialize", bad)])?;
        assert_eq!(code(&out[0]), i64::from(PARAMS));
    }
    Ok(())
}

#[test]
fn a_careless_agent_is_told_what_is_missing() -> Test {
    let out = ask(&[
        request(1, "tools/list", json!({})),
        request(2, "tools/call", json!({"name": "read_scene"})),
        request(3, "ping", json!({})),
    ])?;
    for message in &out[..2] {
        assert_eq!(code(message), i64::from(PARAMS));
        let text = message["error"]["message"].as_str().unwrap_or_default();
        assert!(
            text.contains("initialize") && text.contains(REVISION),
            "{text}"
        );
    }
    assert_eq!(out[2]["result"], json!({}));
    // Both generations on one connection do not disturb each other.
    let out = ask(&[
        modern(1, "tools/list", json!({})),
        greeting("2024-11-05"),
        request(2, "tools/list", json!({})),
        modern(3, "tools/list", json!({})),
    ])?;
    let last = |n: usize| out[n]["result"].get("resultType").is_some();
    assert_eq!([last(1), last(2), last(3)], [true, false, true]);
    // A newer greeting on the same connection counts from then on.
    let out = ask(&[
        greeting("2024-11-05"),
        greeting("2025-11-25"),
        request(1, "tools/list", json!({})),
    ])?;
    assert!(out[2]["result"]["tools"][0]["title"].is_string());
    Ok(())
}

#[test]
fn batches_exist_in_one_revision() -> Test {
    let batch = |messages: &[Value]| Value::Array(messages.to_vec());
    let (list, ping) = (
        request(1, "tools/list", json!({})),
        request(2, "ping", json!({})),
    );
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    for revision in LEGACY {
        let out = ask(&[
            greeting(revision),
            batch(&[list.clone(), note.clone(), ping.clone()]),
        ])?;
        // An error without an identity comes first.
        let answer = out.iter().find(|m| m["id"] != 0).ok_or("no answer")?;
        if revision == "2025-03-26" {
            assert_eq!(answer.as_array().map(Vec::len), Some(2));
            assert_eq!((&answer[0]["id"], &answer[1]["id"]), (&json!(1), &json!(2)));
        } else {
            assert_eq!(code(answer), i64::from(REQUEST), "{revision}");
        }
    }
    let after = |message: Value| -> Result<Vec<Value>, Box<dyn std::error::Error>> {
        let mut out = ask(&[greeting("2025-03-26"), message])?;
        out.retain(|m| m["id"] != 0);
        Ok(out)
    };
    assert!(after(batch(&[note.clone(), note]))?.is_empty());
    assert_eq!(code(&after(batch(&[]))?[0]), i64::from(REQUEST));
    let many: Vec<_> = (1..=33).map(|n| request(n, "ping", json!({}))).collect();
    assert_eq!(code(&after(batch(&many))?[0]), i64::from(REQUEST));
    // Tools, faults and nonsense in one line.
    let out = after(batch(&[
        request(1, "tools/call", json!({"name": "read_scene"})),
        request(2, "initialize", json!({"protocolVersion": "2025-11-25"})),
        json!(5),
        batch(&[ping]),
        request(3, "tools/call", json!({"name": "shell"})),
        request(4, "tools/call", json!({"name": "test_play"})),
    ]))?;
    let codes: Vec<_> = out[0]
        .as_array()
        .ok_or("no batch")?
        .iter()
        .map(code)
        .collect();
    let expected = [0, REQUEST, REQUEST, REQUEST, PARAMS, INTERNAL].map(i64::from);
    assert_eq!(codes, expected);
    Ok(())
}

#[test]
fn garbage_is_answered_and_forgotten() -> Test {
    let deep = format!("{}1{}\n", "[".repeat(100_000), "]".repeat(100_000));
    let ping = format!("{}\n", request(7, "ping", json!({})));
    for (garbage, expected) in [
        ("{\n", PARSE),
        ("hello\n", PARSE),
        ("{\"a\":1}{\"a\":2}\n", PARSE),
        ("\0\0\0\n", PARSE),
        ("{'jsonrpc': '2.0'}\n", PARSE),
        ("Content-Length: 40\r\n", PARSE),
        ("{\"id\": 1e999}\n", PARSE),
        (deep.as_str(), PARSE),
        ("null\n", REQUEST),
        ("5\n", REQUEST),
        ("\"ping\"\n", REQUEST),
        ("{}\n", REQUEST),
        ("[]\n", REQUEST),
        ("{\"jsonrpc\":\"2.0\"}\n", REQUEST),
        (
            "{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}\n",
            REQUEST,
        ),
        ("{\"id\":1,\"method\":\"ping\"}\n", REQUEST),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":[\"ping\"]}\n",
            REQUEST,
        ),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}\n",
            REQUEST,
        ),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":1.5,\"method\":\"ping\"}\n",
            REQUEST,
        ),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":{\"a\":1},\"method\":\"ping\"}\n",
            REQUEST,
        ),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":[1]}\n",
            PARAMS,
        ),
    ] {
        let out = talk(format!("{garbage}{ping}").as_bytes())?;
        let short: String = garbage.chars().take(60).collect();
        assert_eq!(out.len(), 2, "{short}");
        assert_eq!(
            code(&out[0]),
            i64::from(expected),
            "{short} gave {}",
            out[0]
        );
        // The server goes on as if nothing had happened.
        assert_eq!(out[1]["result"], json!({}));
        assert!(out[0].to_string().len() < 400);
    }
    let null = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":null}";
    assert_eq!(talk(null.as_bytes())?[0]["result"], json!({}));
    // Bytes that are no text at all.
    let mut bytes = vec![0xff, 0xfe, 0x80, b'\n'];
    bytes.extend_from_slice(ping.as_bytes());
    let out = talk(&bytes)?;
    assert_eq!((code(&out[0]), out.len()), (i64::from(PARSE), 2));
    Ok(())
}

#[test]
fn lines_have_a_limit_and_many_endings() -> Test {
    let ping = request(1, "ping", json!({})).to_string();
    let long = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"x\":\"{}\"}}",
        "x".repeat(3 * MAX_LINE)
    );
    let out = talk(format!("{long}\n{ping}\n").as_bytes())?;
    assert_eq!(out.len(), 2);
    assert_eq!(code(&out[0]), i64::from(REQUEST));
    assert!(out[0].get("id").is_none());
    assert_eq!(out[1]["id"], 1);
    // The limit itself is still accepted.
    let mut exact = ping.clone();
    exact.extend(std::iter::repeat_n(' ', MAX_LINE - ping.len()));
    assert_eq!(
        talk(format!("{exact}\n").as_bytes())?[0]["result"],
        json!({})
    );
    assert_eq!(
        code(&talk(format!("{exact} \n").as_bytes())?[0]),
        i64::from(REQUEST)
    );
    // A long line without an end does not hang and does not fill the memory.
    assert_eq!(talk(long.as_bytes())?.len(), 1);

    for text in [
        ping.clone(),
        format!("{ping}\r\n"),
        format!("\n\r\n  \n{ping}\n\n"),
        format!("\u{feff}{ping}\n"),
    ] {
        let out = talk(text.as_bytes())?;
        assert_eq!(out.len(), 1, "{text:?}");
        assert_eq!(out[0]["result"], json!({}));
    }
    assert!(talk(b"")?.is_empty());
    // The size of the pieces that the pipe delivers does not matter.
    let text = format!("{ping}\n{ping}\n");
    let (sender, out) = mpsc::channel();
    let slow = BufReader::with_capacity(1, Cursor::new(text.into_bytes()));
    serve(slow, Lines(sender), Arc::<Fake>::default())?;
    assert_eq!(answers(&out)?.len(), 2);
    Ok(())
}

#[test]
fn notifications_and_answers_stay_without_an_answer() -> Test {
    let out = ask(&[
        greeting(LEGACY[0]),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "read_scene"}}),
        json!({"jsonrpc": "2.0", "method": "initialize"}),
        json!({"jsonrpc": "2.0", "method": "notifications/unknown", "params": [1]}),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled"}),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 99}}),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": {"a": 1}}}),
        json!({"jsonrpc": "2.0", "id": 5, "result": {}}),
        json!({"jsonrpc": "2.0", "id": 6, "error": {"code": 1, "message": "x"}}),
    ])?;
    assert_eq!(out.len(), 1, "{out:?}");
    Ok(())
}

#[test]
fn a_wrong_call_can_be_corrected_by_the_model() -> Test {
    let call = |id, params| request(id, "tools/call", params);
    let out = ask(&[
        greeting(LEGACY[0]),
        call(1, json!({"name": "read_scene", "arguments": {"limit": 0}})),
        call(2, json!({"name": "undo_change", "arguments": {"steps": 2}})),
        call(
            3,
            json!({"name": "open_project", "arguments": {"path": "C:/"}}),
        ),
        call(4, json!({"name": "editor_status", "arguments": {"x": 1}})),
        call(5, json!({"name": "open_project"})),
        call(6, json!({"name": "undo_change", "arguments": null})),
    ])?;
    for (message, part) in out[1..].iter().zip([
        "`limit` must be between 1 and 150.",
        "This tool has no value `steps`.",
        "This tool has no value `path`.",
        "This tool has no value `x`.",
        "The user has not connected Codex",
        "The project is not open in REngine.",
    ]) {
        let result = &message["result"];
        assert_eq!(result["isError"], true, "{message}");
        assert!(result.get("structuredContent").is_none());
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(text.starts_with(part), "{text}");
    }
    // These mistakes belong to the program and not to the model.
    let out = ask(&[
        greeting(LEGACY[0]),
        call(1, json!({"name": "shell", "arguments": {"command": "dir"}})),
        call(2, json!({"name": "rengine__read_scene"})),
        call(3, json!({"name": ["read_scene"]})),
        call(4, json!({})),
        call(5, json!({"name": "read_scene", "arguments": [1]})),
        call(6, json!({"name": "read_scene", "arguments": "{}"})),
        call(
            7,
            json!({"name": "read_scene", "_meta": {"progressToken": {"a": 1}}}),
        ),
        call(8, json!({"name": "read_scene", "_meta": 5})),
        request(9, "tools/list", json!({"cursor": "next"})),
    ])?;
    for message in &out[1..] {
        assert_eq!(code(message), i64::from(PARAMS), "{message}");
    }
    assert_eq!(out[1]["error"]["message"], "Unknown tool: shell");
    Ok(())
}

#[test]
fn a_failure_inside_a_tool_does_not_end_the_server() -> Test {
    let client = Client::new();
    client.send(&greeting(LEGACY[0]))?;
    client.next()?;
    for id in 1..=3 {
        client.send(&request(id, "tools/call", json!({"name": "test_play"})))?;
        let answer = client.next()?;
        assert_eq!(
            (code(&answer), &answer["id"]),
            (i64::from(INTERNAL), &json!(id))
        );
        // The identity is free again.
        client.send(&request(id, "tools/call", json!({"name": "read_scene"})))?;
        assert_eq!(client.next()?["result"]["isError"], false);
    }
    client.close()
}

#[test]
fn a_cancelled_call_ends_without_an_answer() -> Test {
    let client = Client::new();
    client.send(&greeting(LEGACY[0]))?;
    client.next()?;
    let cancel = |id: Value| json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}});
    client.send(&json!({"jsonrpc": "2.0", "id": "1", "method": "tools/call",
        "params": {"name": "start_play", "_meta": {"progressToken": "p"}}}))?;
    client.wait(1);
    // A number is another identity than a text.
    client.send(&cancel(json!(1)))?;
    assert!(client.nothing());
    assert_eq!(*lock(&client.editor.cancelled), 0);
    client.send(&cancel(json!("1")))?;
    assert!(client.nothing(), "neither an answer nor a progress message");
    assert_eq!(*lock(&client.editor.cancelled), 1);
    // Cancelling again does nothing, and the connection is still useful.
    client.send(&cancel(json!("1")))?;
    client.send(&request(2, "ping", json!({})))?;
    assert_eq!(client.next()?["id"], 2);
    client.close()
}

#[test]
fn a_running_call_does_not_block_the_others() -> Test {
    let client = Client::new();
    client.send(&greeting(LEGACY[0]))?;
    client.next()?;
    let play = |id| request(id, "tools/call", json!({"name": "start_play"}));
    client.send(&play(1))?;
    client.wait(1);
    client.send(&request(2, "tools/call", json!({"name": "read_scene"})))?;
    assert_eq!(client.next()?["id"], 2);
    // The same identity while the first call is running.
    client.send(&play(1))?;
    let twice = client.next()?;
    assert_eq!(
        (code(&twice), &twice["id"]),
        (i64::from(REQUEST), &json!(1))
    );

    // A flood is refused, and what runs already goes on.
    let most = MAX_RUNNING as i64;
    for id in 10..10 + most - 1 {
        client.send(&play(id))?;
    }
    client.wait(MAX_RUNNING);
    for id in 100..150 {
        client.send(&play(id))?;
        let answer = client.next()?;
        assert_eq!(
            (code(&answer), &answer["id"]),
            (i64::from(BUSY), &json!(id))
        );
    }
    client.editor.open(MAX_RUNNING);
    let mut ended: Vec<_> = (0..MAX_RUNNING)
        .map(|_| client.next().map(|answer| answer["id"].as_i64()))
        .collect::<Result<_, _>>()?;
    ended.sort_unstable();
    let expected: Vec<_> = std::iter::once(1)
        .chain(10..10 + most - 1)
        .map(Some)
        .collect();
    assert_eq!(ended, expected);
    // Afterwards everything works again.
    client.editor.open(1);
    client.send(&play(200))?;
    assert_eq!(client.next()?["result"]["isError"], true);
    client.close()
}

#[test]
fn progress_is_only_for_those_who_asked() -> Test {
    let wish = |id, meta: Value| {
        request(
            id,
            "tools/call",
            json!({"name": "apply_preview", "arguments": {"preview": Uuid::new_v4()}, "_meta": meta}),
        )
    };
    let client = Client::new();
    client.send(&greeting(LEGACY[0]))?;
    client.next()?;
    for token in [json!("t"), json!(0)] {
        client.send(&wish(1, json!({"progressToken": token})))?;
        let progress = client.next()?;
        assert_eq!(progress["method"], "notifications/progress");
        assert!(progress.get("id").is_none());
        assert_eq!(progress["params"]["progressToken"], token);
        assert_eq!(progress["params"]["progress"], 1);
        assert_eq!(progress["params"]["message"], "Waiting 0");
        // Five reports at once are one message.
        assert_eq!(
            client.next()?["result"]["structuredContent"]["state"],
            "waiting"
        );
    }
    for meta in [json!({}), json!({"progressToken": null})] {
        client.send(&wish(2, meta))?;
        assert_eq!(client.next()?["id"], 2);
    }
    client.close()
}

#[test]
fn the_end_of_the_input_ends_the_server() -> Test {
    // Also while a call hangs. The agent ends the program by force soon after.
    let client = Client::new();
    client.send(&modern(1, "tools/call", json!({"name": "start_play"})))?;
    client.wait(1);
    let start = Instant::now();
    client.close()?;
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    // The answer to the last request is always written, also without a line end.
    for _ in 0..200 {
        let call = request(1, "tools/call", json!({"name": "read_scene"}));
        let out = talk(format!("{}\n{call}", greeting(LEGACY[0])).as_bytes())?;
        assert_eq!(out.len(), 2);
    }
    // An agent that stopped reading does not make the server fail.
    let (sender, out) = mpsc::channel();
    drop(out);
    let input = format!("{}\n", request(1, "ping", json!({}))).repeat(20);
    serve(Cursor::new(input), Lines(sender), Arc::<Fake>::default())?;
    Ok(())
}

#[test]
fn the_name_of_the_agent_is_only_a_short_text() -> Test {
    let client = Client::new();
    for name in [
        json!("Codex"),
        json!("\u{1b}[31m\n".repeat(400)),
        json!(5),
        Value::Null,
    ] {
        client.send(&request(
            1,
            "initialize",
            json!({"protocolVersion": LEGACY[0], "clientInfo": {"name": name}}),
        ))?;
        client.next()?;
    }
    client.send(&modern(2, "tools/list", json!({})))?;
    client.next()?;
    let names = lock(&client.editor.clients).clone();
    assert_eq!(names.len(), 3);
    assert_eq!(
        (names[0].as_str(), names[2].as_str()),
        ("Codex", "New agent")
    );
    assert!(names[1].chars().count() <= 65 && !names[1].chars().any(char::is_control));
    client.close()
}

#[test]
fn random_bytes_never_end_the_server() -> Test {
    // The same numbers in every run.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let good = [
        greeting(LEGACY[1]).to_string(),
        modern(
            3,
            "tools/call",
            json!({"name": "preview_changes", "arguments":
            {"title": "a", "add": [{"name": "a", "kind": "cube", "position": [0, 1, 0]}]}}),
        )
        .to_string(),
        request(
            4,
            "tools/call",
            json!({"name": "read_scene", "arguments": {"limit": 5}}),
        )
        .to_string(),
    ];
    let mut input = vec![];
    for round in 0..3000 {
        let mut line = good[round % good.len()].clone().into_bytes();
        for _ in 0..=random() % 4 {
            if line.len() < 2 {
                break;
            }
            let at = random() as usize % line.len();
            match random() % 4 {
                0 => line[at] = random() as u8,
                1 => drop(line.remove(at)),
                2 => line.insert(at, b"{}[]\",:0\\-e"[random() as usize % 11]),
                _ => line.truncate(at.max(1)),
            }
        }
        line.push(b'\n');
        input.extend(line);
    }
    input.extend_from_slice(format!("\n{}\n", request(-77, "ping", json!({}))).as_bytes());
    let out = talk(&input)?;
    assert!(out.len() > 1500, "{}", out.len());
    assert!(
        out.iter()
            .any(|m| m["id"] == -77 && m["result"] == json!({}))
    );
    Ok(())
}

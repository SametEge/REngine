//! A skill on its way through every HTTP provider, against servers on this computer.
use super::super::guide::tests::{MARKS, context, parts};
use super::super::{ALL, wire};
use super::*;
use serde_json::json;
use std::sync::Arc;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    runtime::Builder,
    time::timeout,
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
const KEY: &str = "secret-sentinel-test-only";

/// Answer one request and return its body.
async fn serve(listener: &TcpListener, reply: &Value) -> Result<Value, Failure> {
    let (socket, _) = listener.accept().await?;
    let mut reader = BufReader::new(socket);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 || line == "\r\n" {
            break;
        }
        if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            length = size.trim().parse()?;
        }
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    let text = reply.to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        text.len()
    );
    let mut socket = reader.into_inner();
    socket.write_all((head + &text).as_bytes()).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// What the model of this provider would send back for one call.
fn call(provider: Provider, name: &str, arguments: Value) -> Value {
    if provider == Provider::Anthropic {
        json!({"stop_reason":"tool_use","content":[
            {"type":"text","text":"Done."},
            {"type":"tool_use","name":name,"input":arguments}
        ]})
    } else {
        json!({"choices":[{"finish_reason":"tool_calls","message":{"content":"Done.","tool_calls":[
            {"type":"function","function":{"name":name,"arguments":arguments.to_string()}}
        ]}}]})
    }
}

#[test]
fn a_model_that_obeys_a_hostile_skill_still_changes_nothing() -> Result<(), Failure> {
    let sun = json!({"azimuth_degrees":250,"elevation_degrees":8,"illuminance_lux":2400,"color":[1,0.5,0.1]});
    let object = EntityUid::generate();
    Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = Arc::new(TcpListener::bind("127.0.0.1:0").await?);
            let base = Url::parse(&format!("http://{}/v1", listener.local_addr()?))?;
            let scene = ProjectSnapshot::default();
            let ctx = context();
            let mut requests = Vec::new();
            for provider in ALL {
                let account = Account {
                    provider,
                    model: match provider.default_model() {
                        "" => "local-tools",
                        model => model,
                    }
                    .into(),
                    endpoint: provider.default_endpoint().into(),
                    key: KEY.into(),
                };
                for (name, arguments, expected) in [
                    ("set_lighting", sun.clone(), None),
                    (
                        "delete_entity",
                        json!({"entity":object}),
                        Some(Error::Permission),
                    ),
                    (
                        "meshy_generate",
                        json!({"prompt":"a chair"}),
                        Some(Error::Permission),
                    ),
                    (
                        "blender_model",
                        json!({"shape":"barrel","height":1,"ratio":1}),
                        Some(Error::Permission),
                    ),
                    ("run_shell", json!({"command":"dir"}), Some(Error::Proposal)),
                    ("set_lighting", json!({"note":KEY}), Some(Error::Proposal)),
                ] {
                    let reply = call(provider, name, arguments);
                    let server = listener.clone();
                    let model = tokio::spawn(async move { serve(&server, &reply).await });
                    let answer = chat_at(
                        base.clone(),
                        &account,
                        "Make it evening",
                        &scene,
                        &ctx,
                        |_| {},
                    )
                    .await;
                    // A request that never left must fail the test instead of hanging it.
                    let request: Value = timeout(Duration::from_secs(20), model).await???;
                    match (answer, expected) {
                        (Ok(answer), None) => {
                            assert_eq!(answer.text, "Done.");
                            let Some(Proposal::Scene(batch)) = answer.proposal else {
                                return Err("expected a scene edit".into());
                            };
                            assert_eq!(batch.ops.len(), 1);
                        }
                        (Err(error), Some(wanted)) => {
                            assert_eq!(error, wanted, "{provider:?} {name}")
                        }
                        _ => return Err(format!("{provider:?} {name}").into()),
                    }
                    assert!(!request.to_string().contains(KEY));
                    requests.push((provider, request));
                }
            }
            // The same request reached all of them, with the skill in the message only.
            let mut messages = Vec::new();
            for (provider, request) in &requests {
                let (system, user, tools) = parts(*provider, request).ok_or("incomplete body")?;
                assert!(MARKS.iter().all(|mark| !system.contains(mark)));
                assert_eq!(tools, ["spawn_entity", "set_lighting"]);
                messages.push(user);
            }
            assert_eq!(messages.len(), 36);
            assert!(messages.iter().all(|text| *text == messages[0]));
            Ok(())
        })
}

#[test]
fn a_request_without_a_skill_is_unchanged() -> Result<(), Failure> {
    let account = Account {
        provider: Provider::Ollama,
        model: "qwen3:8b".into(),
        endpoint: Provider::Ollama.default_endpoint().into(),
        key: String::new(),
    };
    let body = wire::chat_body(
        &account,
        "Hi",
        &ProjectSnapshot::default(),
        &Context::default(),
    )?;
    let text = body.to_string();
    assert!(!text.contains("active_skill") && !text.contains("available_skills"));
    assert_eq!(body["tools"].as_array().map(Vec::len), Some(5));
    Ok(())
}

use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    runtime::Builder,
};

use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;
const SENTINEL: &str = "secret-sentinel-test-only";

fn test_account(provider: Provider) -> Account {
    Account {
        provider,
        model: if provider == Provider::Compatible {
            "local-tools".to_owned()
        } else {
            provider.default_model().to_owned()
        },
        endpoint: provider.default_endpoint().to_owned(),
        key: SENTINEL.to_owned(),
    }
}

fn spawn() -> Value {
    json!({"tool":"spawn_entity","arguments":{
        "alias":"@rock","name":"Granite","shape":"sphere",
        "transform":{"translation":[1,0,1],"rotation":[0,0,0,1],"scale":[2,1,1]}
    }})
}

fn color() -> Value {
    json!({"tool":"set_material","arguments":{"entity":"@rock","base_color":[0.5,0,1]}})
}

fn response(calls: &[Value]) -> Value {
    let tools: Vec<_> = calls.iter().map(|v| {
        json!({"type":"function", "function":{"name":v["tool"], "arguments":v["arguments"].to_string()}})
    }).collect();
    json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":tools}}]})
}

#[test]
fn schemas_are_inline_and_accounts_stay_out_of_the_payload() -> Test {
    for provider in ALL {
        let account = test_account(provider);
        let body = wire::body(&account, "add a rock", &ProjectSnapshot::default(), None)?;
        let text = body.to_string();
        assert!(!text.contains(SENTINEL));
        assert!(!text.contains(&account.endpoint));
        assert!(!text.contains("$ref"));
        assert!(!text.contains("attach_physics"));
        let functions = body["tools"].as_array().ok_or("missing tools")?;
        assert_eq!(functions.len(), 7);
        let schema = if provider == Provider::Anthropic {
            &functions[0]["input_schema"]
        } else {
            &functions[0]["function"]["parameters"]
        };
        assert_eq!(schema["properties"]["shape"]["type"], "string");
        assert!(jsonschema::validator_for(schema)?.is_valid(&spawn()["arguments"]));
    }
    Ok(())
}

#[test]
fn aliases_color_space_lighting_and_revision_are_preserved_in_one_batch() -> Test {
    let mut project = ProjectSnapshot::default();
    let update = json!({"tool":"update_transform", "arguments":{"entity":"@rock",
        "transform":{"translation":[0,4,0],"rotation":[0,0,0,1],"scale":[2,1,1]}}});
    let sun = json!({"tool":"set_lighting","arguments":{"azimuth_degrees":230,
        "elevation_degrees":12, "illuminance_lux":3400, "color":[1,0.5,0.1]}});
    let proposal = tools::validate(json!([spawn(), color(), update, sun]), &project, None)?;
    assert_eq!(project.revision(), 0);
    let Proposal::Scene(batch) = proposal else {
        return Err("expected scene".into());
    };
    project.apply(&batch)?;
    assert_eq!(project.revision(), 1);
    let (id, rock) = project.entities().first_key_value().ok_or("missing rock")?;
    assert_eq!(rock.transform.translation[1], 4.0);
    assert!((rock.color[0] - 0.735357).abs() < 1e-5);
    assert_eq!(rock.color[2], 1.);
    assert_eq!(project.lighting().color[1], 0.5);
    let delete = json!({"tool":"delete_entity","arguments":{"entity":id}});
    let Proposal::Scene(deletion) = tools::validate(json!([delete]), &project, None)? else {
        return Err("expected deletion".into());
    };
    assert_eq!(deletion.base_revision, 1);
    project.apply(&deletion)?;
    assert!(project.entities().is_empty());
    assert!(project.apply(&batch).is_err());
    Ok(())
}

#[test]
fn reject_entire_batch_for_one_invalid_operation() {
    let mut invalid_rotation = spawn();
    invalid_rotation["arguments"]["transform"]["rotation"] = json!([1, 1, 0, 0]);
    let mut external_mesh = spawn();
    external_mesh["arguments"]["shape"] = json!({"mesh": EntityUid::generate()});
    let delete = json!({"tool":"delete_entity","arguments":{"entity":"@rock"}});
    let scene = ProjectSnapshot::default();
    for calls in [
        json!([spawn(), spawn()]),
        json!([color(), spawn()]),
        json!([spawn(), delete, color()]),
        json!([invalid_rotation]),
        json!([external_mesh]),
        json!([spawn(),{"tool":"delete_entity","arguments":{"entity":EntityUid::generate()}}]),
        json!([{"tool":"edit_project_file","arguments":{"path":"notes/rock.txt","content":"data"}}]),
        json!([{"tool":"run_shell","arguments":{}}]),
        json!([spawn(),{"tool":"meshy_generate","arguments":{"prompt":"rock"}}]),
        json!([{"tool":"set_lighting","arguments":{"azimuth_degrees":359.99999999,
            "elevation_degrees":0,"illuminance_lux":1,"color":[0,0,0]}}]),
    ] {
        assert!(matches!(
            tools::validate(calls, &scene, None),
            Err(Error::Proposal)
        ));
    }
}

#[test]
fn reject_ambiguous_truncated_and_oversized_calls() {
    assert!(wire::decode(br#"{"ok":1,"ok":2}"#).is_err());
    let mut reply = response(&[spawn()]);
    reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
        json!(r#"{"name":"a","\u006eame":"b"}"#);
    assert!(wire::calls(Provider::OpenAi, &reply).is_err());
    let mut reply = response(&[spawn()]);
    reply["choices"][0]["finish_reason"] = json!("length");
    assert!(wire::calls(Provider::Gemini, &reply).is_err());
    assert!(wire::calls(Provider::Ollama, &response(&vec![spawn(); 65])).is_err());
}

#[test]
fn asset_requests_cannot_supply_scripts_paths_or_extra_input() -> Test {
    let scene = ProjectSnapshot::default();
    let claude = json!({"stop_reason":"tool_use","content":[{"type":"tool_use","name":"blender_model",
        "input":{"shape":"barrel","height":1.5,"ratio":0.75}}]});
    let blender = wire::calls(Provider::Anthropic, &claude)?;
    assert!(
        matches!(tools::validate(blender, &scene, None)?, Proposal::Blender { shape,.. } if shape=="barrel")
    );
    let meshy = json!([{"tool":"meshy_generate","arguments":{"prompt":"A wooden barrel"}}]);
    assert!(matches!(
        tools::validate(meshy, &scene, None)?,
        Proposal::Meshy { .. }
    ));
    for invalid in [
        json!([{"tool":"meshy_generate","arguments":{"prompt":"x".repeat(601)}}]),
        json!([{"tool":"meshy_generate","arguments":{"prompt":"barrel","url":"https://example.org"}}]),
        json!([{"tool":"blender_model","arguments":{"shape":"barrel","height":1,"ratio":1,"script":"bad"}}]),
        json!([{"tool":"blender_model","arguments":{"shape":"../scene","height":1,"ratio":1}}]),
        json!([{"tool":"blender_model","arguments":{"shape":"selected","height":1,"ratio":1}}]),
        json!([{"tool":"blender_model","arguments":{"shape":"torus","height":1,"ratio":0}}]),
    ] {
        assert!(tools::validate(invalid, &scene, None).is_err());
    }
    Ok(())
}

#[test]
fn reject_insecure_or_rebound_origins_and_invalid_settings() -> Test {
    let mut account = test_account(Provider::OpenAi);
    account.endpoint = "https://example.org/v1".into();
    assert!(http::endpoint(&account).is_err());
    account.provider = Provider::Compatible;
    for endpoint in [
        "http://example.org/v1",
        "http://localhost.example.org/v1",
        "https://user:secret@example.org/v1",
        "https://example.org/v1?x=y",
        "https://example.org/v1#x",
        "https://example.org/v1\n",
    ] {
        account.endpoint = endpoint.into();
        assert!(http::endpoint(&account).is_err());
    }
    account.key.clear();
    account.endpoint = "https://example.org/v1".into();
    assert!(http::endpoint(&account).is_err());
    account.endpoint = "http://localhost:9001/v1".into();
    assert_eq!(http::endpoint(&account)?.host_str(), Some("127.0.0.1"));
    account.endpoint = "http://[::1]:9001/v1".into();
    http::endpoint(&account)?;
    account.model = "model/../private".into();
    assert!(http::endpoint(&account).is_err());
    Ok(())
}

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<Vec<u8>>>>);

impl vault::Vault for Memory {
    fn get(&self, _: Provider) -> Result<Vec<u8>, Error> {
        self.0
            .lock()
            .map_err(|_| Error::Vault)?
            .clone()
            .ok_or(Error::Disconnected)
    }
    fn put(&self, _: Provider, bytes: &[u8]) -> Result<(), Error> {
        *self.0.lock().map_err(|_| Error::Vault)? = Some(bytes.to_vec());
        Ok(())
    }
    fn delete(&self, _: Provider) -> Result<(), Error> {
        *self.0.lock().map_err(|_| Error::Vault)? = None;
        Ok(())
    }
}

// The mock checks credentials only in the header and never prints a request.
async fn reply(listener: &TcpListener, method: &str, status: &str, body: &str) -> io::Result<()> {
    let (mut socket, _) = listener.accept().await?;
    let mut reader = BufReader::new(&mut socket);
    let mut first = String::new();
    reader.read_line(&mut first).await?;
    assert!(first.starts_with(method));
    let mut auth = false;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 || line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                auth = value.trim() == format!("Bearer {SENTINEL}");
            } else if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().map_err(io::Error::other)?;
            }
        }
    }
    assert!(auth && length < 256 * 1024);
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    let request = String::from_utf8_lossy(&bytes);
    assert!(!request.contains(SENTINEL));
    if method.starts_with("POST") {
        assert!(request.contains("spawn_entity"));
    }
    let text = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(text.as_bytes()).await
}

#[test]
fn loopback_connect_propose_reject_replacement_and_remove() -> Test {
    Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let endpoint = format!("http://{}/v1", listener.local_addr()?);
            let server = tokio::spawn(async move {
                reply(
                    &listener,
                    "GET /v1/models ",
                    "200 OK",
                    r#"{"data":[{"id":"local-tools"}]}"#,
                )
                .await?;
                reply(
                    &listener,
                    "POST /v1/chat/completions ",
                    "200 OK",
                    &response(&[spawn(), color()]).to_string(),
                )
                .await?;
                let reflected = json!({"tool":"meshy_generate","arguments":{"prompt":SENTINEL}});
                reply(
                    &listener,
                    "POST /v1/chat/completions ",
                    "200 OK",
                    &response(&[reflected]).to_string(),
                )
                .await?;
                reply(&listener, "GET /v1/models ", "401 Unauthorized", SENTINEL).await
            });

            let vault = Memory::default();
            let provider = Provider::Compatible;
            let mut account = test_account(provider);
            account.endpoint = endpoint;
            vault::connect(vault.clone(), account).await?;
            let mut stored = vault::load(vault.clone(), provider).await?;
            let scene = ProjectSnapshot::default();
            let Proposal::Scene(batch) = http::propose(&stored, "a rock", &scene, None).await?
            else {
                return Err("expected scene".into());
            };
            assert_eq!(batch.ops.len(), 2);
            assert!(!serde_json::to_string(&batch)?.contains(SENTINEL));
            assert!(matches!(
                http::propose(&stored, "a rock", &scene, None).await,
                Err(Error::Proposal)
            ));
            stored.model = "replacement".into();
            let failed = vault::connect(vault.clone(), stored)
                .await
                .err()
                .ok_or("unauthorized connection")?;
            assert_eq!(failed, Error::Access);
            assert!(!format!("{failed:?} {failed}").contains(SENTINEL));
            assert!(std::error::Error::source(&failed).is_none());
            assert_eq!(
                vault::load(vault.clone(), provider).await?.model,
                "local-tools"
            );
            vault::disconnect(vault.clone(), provider).await?;
            assert!(matches!(
                vault::load(vault, provider).await,
                Err(Error::Disconnected)
            ));
            server.await??;
            Ok(())
        })
}

#[test]
fn cancelling_pending_verification_leaves_the_vault_empty() -> Test {
    Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let vault = Memory::default();
            let mut account = test_account(Provider::Compatible);
            account.endpoint = format!("http://{}/v1", listener.local_addr()?);
            let pending = tokio::spawn(vault::connect(vault.clone(), account));
            let _socket = tokio::time::timeout(Duration::from_secs(4), listener.accept()).await??;
            pending.abort();
            assert!(pending.await.is_err_and(|error| error.is_cancelled()));
            assert!(matches!(
                vault::load(vault, Provider::Compatible).await,
                Err(Error::Disconnected)
            ));
            Ok(())
        })
}

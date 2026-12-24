//! The same skill through the local Codex protocol, with the server played by the test.
use super::super::guide::tests::{MARKS, context};
use super::*;
use rengine_core::EntityUid;
use tokio::io::{DuplexStream, ReadHalf, WriteHalf};

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Answer the three calls of one turn and return what they contained.
async fn play(
    read: ReadHalf<DuplexStream>,
    mut write: WriteHalf<DuplexStream>,
    reply: String,
) -> Result<(String, String), Failure> {
    let mut lines = BufReader::new(read).lines();
    let (mut rules, mut input) = (String::new(), String::new());
    while let Some(line) = lines.next_line().await? {
        let call: Value = serde_json::from_str(&line)?;
        let params = &call["params"];
        let mut events = Vec::new();
        let result = match call["method"].as_str() {
            Some("account/read") => json!({"account":{"type":"chatgpt"}}),
            Some("thread/start") => {
                rules = params["baseInstructions"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                json!({"thread":{"id":"a"}})
            }
            Some("turn/start") => {
                input = params["input"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                events.push(
                    json!({"method":"item/completed","params":{"threadId":"a","turnId":"b",
                    "item":{"type":"agentMessage","text":reply}}}),
                );
                events.push(json!({"method":"turn/completed","params":{"threadId":"a",
                    "turn":{"id":"b","status":"completed"}}}));
                json!({"turn":{"id":"b"}})
            }
            _ => return Err("unexpected call".into()),
        };
        events.insert(0, json!({"id":call["id"],"result":result}));
        for event in &events {
            write.write_all(format!("{event}\n").as_bytes()).await?;
        }
        if events.len() > 1 {
            break;
        }
    }
    Ok((rules, input))
}

#[test]
fn a_skill_behaves_the_same_through_codex() -> Result<(), Failure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let scene = ProjectSnapshot::default();
            let ctx = context();
            let account = Account {
                provider: Provider::Codex,
                model: "gpt-5.2-codex".into(),
                endpoint: String::new(),
                key: String::new(),
            };
            let sun = json!({"azimuth_degrees":250,"elevation_degrees":8,"illuminance_lux":2400,"color":[1,0.5,0.1]});
            for (name, arguments, expected) in [
                ("set_lighting", sun, None),
                ("delete_entity", json!({"entity":EntityUid::generate()}), Some(Error::Permission)),
                ("meshy_generate", json!({"prompt":"a chair"}), Some(Error::Permission)),
                ("run_shell", json!({"command":"dir"}), Some(Error::Proposal)),
            ] {
                let (client, server) = tokio::io::duplex(1 << 20);
                let (reader, writer) = tokio::io::split(client);
                let mut link = Server {
                    _child: None,
                    input: Box::new(writer),
                    out: BufReader::new(Box::new(reader)),
                    serial: 0,
                };
                let (read, write) = tokio::io::split(server);
                let reply = json!({"text":"Done.","calls":[{"tool":name,"arguments":arguments}]});
                let model = tokio::spawn(play(read, write, reply.to_string()));
                let body = wire::chat_body(&account, "Make it evening", &scene, &ctx)?;
                let text = run_turn(&mut link, &body, |_| {}, &mut Report::default()).await?;
                let (rules, input) = model.await??;
                assert!(rules.contains(FORMAT) && rules.contains("set_lighting"));
                assert!(!rules.contains("\"delete_entity\"") && !rules.contains("meshy_generate"));
                assert!(MARKS.iter().all(|mark| !rules.contains(mark)));
                assert!(MARKS.iter().all(|mark| input.contains(mark)));
                match (answer(text, &scene, &ctx), expected) {
                    (Ok(answer), None) => assert!(answer.proposal.is_some()),
                    (Err(error), Some(wanted)) => assert_eq!(error, wanted, "{name}"),
                    _ => return Err(name.into()),
                }
            }
            Ok(())
        })
}

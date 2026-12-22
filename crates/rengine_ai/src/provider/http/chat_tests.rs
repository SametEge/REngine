//! Exercise the direct-provider payloads against an in-process loopback fixture.

use super::*;
use crate::provider::reasoning::Effort;
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    runtime::Builder,
};

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn chat_sends_provider_effort_and_budget_and_rejects_unadvertised_calls() -> Test {
    Builder::new_current_thread().enable_all().build()?.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = Url::parse(&format!("http://{}/v1", listener.local_addr()?))?;
        let server = tokio::spawn(async move {
            for turn in 0..5 {
                let (socket, _) = listener.accept().await?;
                let mut reader = BufReader::new(socket);
                let mut first = String::new();
                reader.read_line(&mut first).await?;
                let route = if turn == 1 { "messages" } else { "chat/completions" };
                assert!(first.starts_with(&format!("POST /v1/{route} ")));
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await? == 0 || line == "\r\n" { break; }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                        length = n.trim().parse::<usize>().map_err(std::io::Error::other)?;
                    }
                }
                assert!((1..=MAX_RESPONSE).contains(&length));
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).await?;
                let body: Value = serde_json::from_slice(&bytes)?;
                assert_eq!(body["stream"], true);
                assert_eq!(body.get("tools").is_some(), turn != 2);
                let response = match turn {
                    0 => {
                        assert_eq!(body["model"], "gpt-5.2");
                        assert_eq!(body["reasoning_effort"], "xhigh");
                        assert_eq!(body["max_completion_tokens"], 1337);
                        assert!(body.get("max_tokens").is_none());
                        json!({"choices":[{"finish_reason":"stop","message":{"content":"OK"}}]})
                    }
                    4 => {
                        assert_eq!(body["model"],"gpt-5.1");
                        assert_eq!(body["reasoning_effort"],"low");
                        assert!(body.get("output_config").is_none());
                        json!({"choices":[{"finish_reason":"stop","message":{"content":"OK"}}]})
                    }
                    1 => {
                        assert_eq!(body["model"],"claude-sonnet-4-6");
                        assert_eq!(body["output_config"]["effort"], "max");
                        assert_eq!(body["max_tokens"], 1337);
                        assert!(body.get("reasoning_effort").is_none());
                        json!({"stop_reason":"end_turn","content":[{"type":"text","text":"OK"}]})
                    }
                    _ => {
                        assert!(body.get("tool_choice").is_none() || turn == 3);
                        assert!(body.get("reasoning_effort").is_none());
                        assert!(!body.to_string().contains("meshy_generate"));
                        let (name, args) = if turn == 2 {
                            ("set_lighting", json!({"azimuth_degrees":10,"elevation_degrees":12,
                                "illuminance_lux":3400,"color":[1,0.5,0.1]}))
                        } else {
                            ("meshy_generate", json!({"prompt":"a chair"}))
                        };
                        json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
                            {"type":"function","function":{"name":name,"arguments":args.to_string()}}
                        ]}}]})
                    }
                };
                let text = response.to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
                    text.len()
                );
                reader.into_inner().write_all(reply.as_bytes()).await?;
            }
            Ok::<(), std::io::Error>(())
        });
        for (turn, provider) in [Provider::OpenAi, Provider::Anthropic, Provider::OpenAi, Provider::OpenAi, Provider::OpenAi]
            .into_iter().enumerate()
        {
            let account = Account {
                provider,
                model: if turn==4 {"gpt-5.1"}else{provider.default_model()}.into(),
                endpoint: provider.default_endpoint().into(),
                key: String::new(),
            };
            let ctx = Context {
                reply: Some(1337),
                effort: match turn { 0|1=>Effort::Ultra, 4=>Effort::Low, _=>Effort::Auto },
                text_only: turn == 2,
                ..Context::default()
            };
            let answer = chat_at(base.clone(), &account, "Hi", &ProjectSnapshot::default(), &ctx, |_| {}).await;
            if turn < 2 || turn==4 {
                assert_eq!(answer?.text, "OK");
            } else {
                assert!(matches!(answer, Err(Error::Proposal)));
            }
        }
        server.await??;
        Ok(())
    })
}

#[test]
fn provider_errors_are_not_interchangeable() {
    let p = Provider::OpenAi;
    let quota = json!({"error":{"code":"project_spend_limit_exceeded"}});
    assert_eq!(classify(p, 429, &quota), Error::Quota);
    assert_eq!(classify(p, 429, &Value::Null), Error::Limit);
    assert_eq!(classify(p, 403, &quota), Error::Access);
    assert_eq!(
        classify(p, 400, &json!({"error":{"code":"context_length_exceeded"}})),
        Error::ContextFull
    );
    assert_eq!(
        classify(
            Provider::OpenRouter,
            402,
            &json!({"error":{"metadata":{"limit_source":"openrouter_in_flight_budget"}}})
        ),
        Error::Limit
    );
    assert_eq!(
        classify(
            Provider::OpenRouter,
            403,
            &json!({"error":{"metadata":{"limit_source":"openrouter_guardrail_budget"}}})
        ),
        Error::Quota
    );
    assert_eq!(
        classify(Provider::Anthropic, 402, &Value::Null),
        Error::Billing
    );
}

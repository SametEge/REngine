//! Offline protocol contract. No browser, system vault or Meshy account is used.
use std::{net::Ipv4Addr, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    runtime::Builder,
    time::timeout,
};
use uuid::Uuid;

use super::*;
use crate::meshy::tools;

type TestResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Exchange {
    headers: String,
    body: Value,
}

impl Exchange {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(field, value)| field.eq_ignore_ascii_case(name).then(|| value.trim()))
    }
}

fn http(status: &str, body: Value) -> String {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let extra = if status == "200 OK" && body.contains("protocolVersion") {
        "Mcp-Session-Id: session123\r\n"
    } else {
        ""
    };
    format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn ok(id: u64, result: Value) -> String {
    http("200 OK", json!({"jsonrpc":"2.0","id":id,"result":result}))
}

async fn serve(listener: TcpListener, replies: Vec<String>) -> TestResult<Vec<Exchange>> {
    let mut calls = Vec::new();
    for reply in replies {
        let (mut socket, _) = listener.accept().await?;
        let mut data = Vec::new();
        let mut chunk = [0; 2048];
        let call = loop {
            let count = socket.read(&mut chunk).await?;
            if count == 0 || data.len() > 16_384 {
                return Err("Invalid request".into());
            }
            data.extend_from_slice(&chunk[..count]);
            let Some(split) = data.windows(4).position(|part| part == b"\r\n\r\n") else {
                continue;
            };
            let mut request = Exchange {
                headers: String::from_utf8(data[..split].to_vec())?,
                body: Value::Null,
            };
            let len: usize = request.header("content-length").unwrap_or("0").parse()?;
            let Some(payload) = data.get(split + 4..split + 4 + len) else {
                continue;
            };
            if !payload.is_empty() {
                request.body = serde_json::from_slice(payload)?;
            }
            break request;
        };
        calls.push(call);
        socket.write_all(reply.as_bytes()).await?;
    }
    Ok(calls)
}

fn exchange(tool: Tool<'_>, replies: Vec<String>) -> TestResult<(Result<Value>, Vec<Exchange>)> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let endpoint = format!("http://{}/mcp", listener.local_addr()?);
        let worker = tokio::spawn(serve(listener, replies));
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()?;
        let response = match Session::negotiate(&client, "test-secret", &endpoint).await {
            Ok(session) => session.call(tool).await,
            Err(error) => Err(error),
        };
        let requests = timeout(Duration::from_secs(3), worker).await???;
        for request in &requests {
            assert_eq!(request.header("authorization"), Some("Bearer test-secret"));
            assert!(!request.body.to_string().contains("test-secret"));
        }
        Ok((response, requests))
    })
}

#[test]
fn modern_discovery_and_schema_lookup_precede_exactly_one_generation() -> TestResult<()> {
    let id = Uuid::from_u128(5);
    let prompt = "A blue barrel";
    let tool = Tool::Preview {
        request_id: id,
        prompt,
    };
    let (result, requests) = exchange(
        tool,
        vec![
            ok(
                0,
                json!({"supportedVersions":[VERSION],"resultType":"complete","capabilities":{"tools":{}}}),
            ),
            ok(2, json!({"tools":[],"nextCursor":"next"})),
            ok(
                3,
                json!({"tools":[{"name":"text_to_3d_preview","inputSchema":{"properties":{"prompt":{},"request_id":{}}}}]}),
            ),
            ok(
                6,
                json!({"structuredContent":{"task_id":"t1","task_type":"preview"}}),
            ),
        ],
    )?;
    assert_eq!(tools::handle(&result?).as_deref(), Some("preview:t1"));
    for (req, method) in
        requests
            .iter()
            .zip(["server/discover", "tools/list", "tools/list", "tools/call"])
    {
        assert_eq!(req.header("mcp-method"), Some(method));
        assert_eq!(req.header("mcp-protocol-version"), Some(VERSION));
        assert_eq!(req.body["method"], method);
        assert_eq!(
            req.body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
            VERSION
        );
        assert_eq!(req.header(SESSION), None);
    }
    assert_eq!(requests[2].body["params"]["cursor"], "next");
    assert_eq!(requests[3].header("mcp-name"), Some("text_to_3d_preview"));
    assert_eq!(
        requests[3].body["params"]["arguments"],
        json!({"request_id":id,"prompt":prompt})
    );
    Ok(())
}

#[test]
fn rigging_submits_one_approved_request_using_the_texture_handle() -> TestResult<()> {
    let request_id = Uuid::new_v4();
    let tool = Tool::Rig {
        model: tools::Model::parse("refine:texture-task")?,
        request_id,
    };
    let (result, requests) = exchange(
        tool,
        vec![
            ok(
                0,
                json!({"supportedVersions":[VERSION],"capabilities":{"tools":{}}}),
            ),
            ok(
                2,
                json!({"tools":[{"name":"rig_model","inputSchema":{"properties":{"input_task_id":{},"request_id":{}}}}]}),
            ),
            ok(
                6,
                json!({"structuredContent":{"task_id":"r1","task_type":"rigging"}}),
            ),
        ],
    )?;
    assert_eq!(tools::handle(&result?).as_deref(), Some("rigging:r1"));
    assert_eq!(requests[2].header("mcp-name"), Some("rig_model"));
    assert_eq!(
        requests[2].body["params"]["arguments"],
        json!({"input_task_id":"texture-task","request_id":request_id})
    );
    Ok(())
}

#[test]
fn legacy_server_uses_the_negotiated_version_then_closes_the_session() -> TestResult<()> {
    let (result, requests) = exchange(
        Tool::Balance,
        vec![
            http("400 Bad Request", json!({"error":{"code":-32601}})),
            ok(1, json!({"protocolVersion":"2025-06-18"})),
            http("202 Accepted", Value::Null),
            ok(
                6,
                json!({"content":[{"type":"text","text":"{\"credits\":15}"}]}),
            ),
            http("204 No Content", Value::Null),
        ],
    )?;
    assert_eq!(tools::balance(&result?)?, "Meshy connected · 15 credits");
    assert_eq!(requests[1].body["method"], "initialize");
    assert_eq!(requests[2].body["method"], "notifications/initialized");
    assert_eq!(
        requests[3].body["params"],
        json!({"name":"get_balance","arguments":{}})
    );
    assert!(requests[4].headers.starts_with("DELETE /mcp "));
    for request in &requests[2..] {
        assert_eq!(request.header(SESSION), Some("session123"));
        assert_eq!(request.header("mcp-protocol-version"), Some("2025-06-18"));
    }
    Ok(())
}

#[test]
fn auth_limits_and_modern_errors_never_trigger_legacy_retries() -> TestResult<()> {
    for (status, error) in [
        ("401 Unauthorized", MeshyError::SignIn),
        ("429 Too Many Requests", MeshyError::RateLimit),
        ("400 Bad Request", MeshyError::Protocol),
    ] {
        let (result, _) = exchange(
            Tool::Balance,
            vec![http(
                status,
                json!({"error":{"code":-32022,"message":"test-secret"}}),
            )],
        )?;
        assert_eq!(result, Err(error));
    }
    Ok(())
}

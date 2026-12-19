//! Minimal Streamable HTTP client. Only REngine's typed Meshy actions are
//! callable. Never dispatch a server-provided instruction or follow a resource.

use reqwest::{
    Client, RequestBuilder, Response, StatusCode,
    header::{ACCEPT, CONTENT_TYPE, HeaderValue},
};
use serde_json::{Value, json};

use super::{MAX_JSON, MeshyError, RESOURCE, Result, read_limited, success, tools::Tool};

const VERSION: &str = "2026-07-28";
const HANDSHAKE_VERSION: &str = "2025-11-25";
const SESSION: &str = "mcp-session-id";

pub(super) struct Session<'a> {
    client: &'a Client,
    access: &'a str,
    endpoint: &'a str,
    version: &'static str,
    id: Option<HeaderValue>,
}

impl<'a> Session<'a> {
    pub(super) async fn start(client: &'a Client, access: &'a str) -> Result<Self> {
        Self::negotiate(client, access, RESOURCE).await
    }

    // Only this module's loopback tests supply a different endpoint.
    async fn negotiate(client: &'a Client, access: &'a str, endpoint: &'a str) -> Result<Self> {
        let mut session = Self {
            client,
            access,
            endpoint,
            version: VERSION,
            id: None,
        };
        // Negotiate with a read-only probe. Never replay a quota-consuming
        // operation to determine the server's protocol generation.
        if session.discover().await? {
            return Ok(session);
        }
        session.version = HANDSHAKE_VERSION;
        let response = send(session.request().json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": HANDSHAKE_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "REngine", "version": env!("CARGO_PKG_VERSION")}
            }
        })))
        .await?;
        if let Some(value) = response.headers().get(SESSION) {
            let mut id = value.clone();
            id.set_sensitive(true);
            session.id = Some(id);
        }
        let result = reply(response, 1).await?;
        session.version = match result["protocolVersion"].as_str() {
            Some(HANDSHAKE_VERSION) => HANDSHAKE_VERSION,
            Some("2025-06-18") => "2025-06-18",
            Some("2025-03-26") => "2025-03-26",
            _ => return Err(MeshyError::Protocol),
        };
        send(session.request().json(&json!({
            "jsonrpc": "2.0", "method": "notifications/initialized"
        })))
        .await?;
        Ok(session)
    }

    async fn discover(&self) -> Result<bool> {
        let response = self
            .rpc_request(0, "server/discover", json!({}))
            .send()
            .await
            .map_err(|_| MeshyError::Network)?;
        match response.status() {
            StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => {
                let bytes = read_limited(response, MAX_JSON).await?;
                let code = serde_json::from_slice::<Value>(&bytes)
                    .ok()
                    .and_then(|v| v["error"]["code"].as_i64());
                // Header, capability and version errors identify a modern
                // server, even when it declined our requested version.
                if matches!(code, Some(-32022..=-32020)) {
                    return Err(MeshyError::Protocol);
                }
                Ok(false)
            }
            _ => match reply(success(response)?, 0).await {
                Ok(result) => result["supportedVersions"]
                    .as_array()
                    .map(|versions| versions.iter().any(|v| v == VERSION))
                    .ok_or(MeshyError::Protocol),
                // Some older servers return method-not-found inside HTTP 200.
                Err(MeshyError::Rejected) => Ok(false),
                Err(error) => Err(error),
            },
        }
    }

    fn request(&self) -> RequestBuilder {
        let mut request = self
            .client
            .post(self.endpoint)
            .bearer_auth(self.access)
            .header(ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", self.version);
        if let Some(id) = &self.id {
            request = request.header(SESSION, id);
        }
        request
    }

    fn rpc_request(&self, id: u64, method: &str, mut params: Value) -> RequestBuilder {
        let mut request = self.request();
        if self.version == VERSION {
            request = request.header("mcp-method", method);
            if let Some(name) = params["name"].as_str() {
                request = request.header("mcp-name", name);
            }
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": VERSION,
                "io.modelcontextprotocol/clientInfo": {"name":"REngine","version":env!("CARGO_PKG_VERSION")},
                "io.modelcontextprotocol/clientCapabilities": {}
            });
        }
        request.json(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params
        }))
    }

    async fn rpc(&self, id: u64, method: &str, params: Value) -> Result<Value> {
        let response = send(self.rpc_request(id, method, params)).await?;
        reply(response, id).await
    }

    async fn schema(&self, name: &str) -> Result<Value> {
        let mut params = json!({});
        for id in 2..=5 {
            let result = self.rpc(id, "tools/list", params).await?;
            let tools = result["tools"].as_array().ok_or(MeshyError::Protocol)?;
            if let Some(tool) = tools.iter().find(|item| item["name"] == name) {
                return Ok(tool["inputSchema"].clone());
            }
            let Some(cursor) = result["nextCursor"].as_str() else {
                break;
            };
            params = json!({ "cursor": cursor });
        }
        Err(MeshyError::Protocol)
    }

    pub(super) async fn call(self, tool: Tool<'_>) -> Result<Value> {
        let result = self.invoke(tool).await;
        if let Some(id) = self.id {
            // Sessionful servers may support explicit cleanup, stateless servers
            // omit this header. Cleanup cannot change the outcome of a paid call.
            let _ = self
                .client
                .delete(self.endpoint)
                .bearer_auth(self.access)
                .header(SESSION, id)
                .header("mcp-protocol-version", self.version)
                .timeout(std::time::Duration::from_secs(2))
                .send()
                .await;
        }
        result
    }

    async fn invoke(&self, tool: Tool<'_>) -> Result<Value> {
        let name = tool.name();
        let arguments = if matches!(tool, Tool::Balance | Tool::List) {
            json!({})
        } else {
            tool.arguments(&self.schema(name).await?)?
        };
        let result = self
            .rpc(
                6,
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await?;
        payload(result)
    }
}

async fn send(request: RequestBuilder) -> Result<Response> {
    success(request.send().await.map_err(|_| MeshyError::Network)?)
}

fn payload(mut result: Value) -> Result<Value> {
    if result.get("isError").is_some_and(|flag| flag != false) {
        return Err(MeshyError::Rejected);
    }
    let data = if result["structuredContent"].is_object() {
        result["structuredContent"].take()
    } else {
        let content = result["content"].as_array().ok_or(MeshyError::Protocol)?;
        content
            .iter()
            .filter(|item| item["type"] == "text")
            .filter_map(|item| item["text"].as_str())
            .find_map(|text| serde_json::from_str::<Value>(text).ok())
            .ok_or(MeshyError::Protocol)?
    };
    if !data["error"].is_null() || data["success"] == false {
        return Err(MeshyError::Rejected);
    }
    Ok(data)
}

fn parse(bytes: &[u8], id: u64) -> Result<Option<Value>> {
    let mut message: Value = serde_json::from_slice(bytes).map_err(|_| MeshyError::Protocol)?;
    if message["jsonrpc"] != "2.0" {
        return Err(MeshyError::Protocol);
    }
    if message["id"].is_null() && message["method"].is_string() {
        return Ok(None);
    }
    if message["id"] != id {
        return Err(MeshyError::Protocol);
    }
    if message.get("error").is_some() {
        return Err(MeshyError::Rejected);
    }
    if message["result"]
        .get("resultType")
        .is_some_and(|kind| kind != "complete")
    {
        // Elicitation, sampling and requests to run other tools are not part
        // of the explicit Meshy operation approved in the editor.
        return Err(MeshyError::Protocol);
    }
    message
        .get_mut("result")
        .map(|value| Some(value.take()))
        .ok_or(MeshyError::Protocol)
}

async fn reply(mut response: Response, id: u64) -> Result<Value> {
    let event_stream = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    if !event_stream {
        let bytes = read_limited(response, MAX_JSON).await?;
        return parse(&bytes, id)?.ok_or(MeshyError::Protocol);
    }
    let mut stream = Events::default();
    while let Some(chunk) = response.chunk().await.map_err(|_| MeshyError::Network)? {
        if let Some(result) = stream.push(&chunk, id)? {
            return Ok(result);
        }
    }
    Err(MeshyError::Protocol)
}

// Parse fragmented SSE incrementally. Return the requested response immediately,
// even when the server keeps the stream open for unrelated notifications.
#[derive(Default)]
struct Events {
    received: usize,
    line: Vec<u8>,
    data: Vec<u8>,
}

impl Events {
    fn push(&mut self, bytes: &[u8], id: u64) -> Result<Option<Value>> {
        if bytes.len() > MAX_JSON - self.received {
            return Err(MeshyError::Protocol);
        }
        self.received += bytes.len();
        for &byte in bytes {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
            if line.is_empty() && !self.data.is_empty() {
                if let Some(result) = parse(&self.data, id)? {
                    return Ok(Some(result));
                }
                self.data.clear();
            } else if let Some(data) = line.strip_prefix(b"data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
            }
            self.line.clear();
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_events_skip_heartbeats_and_match_the_rpc_id() -> Result<()> {
        let mut stream = Events::default();
        let bytes = b": keep-alive\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\nevent: message\r\ndata: {\"jsonrpc\":\"2.0\",\r\ndata: \"id\":6,\"result\":{\"structuredContent\":{\"balance\":75}}}\r\n\r\n";
        let mut reply = None;
        for bytes in bytes.chunks(3) {
            reply = stream.push(bytes, 6)?;
        }
        let result = payload(reply.ok_or(MeshyError::Protocol)?)?;
        assert_eq!(result, json!({ "balance": 75 }));
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":8,"result":{}}"#, 6),
            Err(MeshyError::Protocol)
        );
        assert_eq!(
            stream.push(&vec![0; MAX_JSON], 6),
            Err(MeshyError::Protocol)
        );
        Ok(())
    }

    #[test]
    fn text_payload_supports_json_and_drops_sensitive_server_errors() -> Result<()> {
        let text = json!({"type": "text", "text": r#"{"task_id":"task-1"}"#});
        assert_eq!(
            payload(json!({ "content":[text] }))?,
            json!({"task_id":"task-1"})
        );
        let error = payload(json!({
            "isError":true, "content":[{"type":"text","text":"test-sentinel"}]
        }));
        assert_eq!(error, Err(MeshyError::Rejected));
        assert!(!format!("{error:?}").contains("test-sentinel"));
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":6,"result":{"resultType":"input_required","structuredContent":{"balance":1}}}"#,6),
            Err(MeshyError::Protocol)
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod transport_tests;

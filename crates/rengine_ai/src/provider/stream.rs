//! Incremental SSE decoder. Deltas are display-only. No tool can leave this
//! module before the stream has a complete terminal event and valid arguments.
use super::{Error, Provider, wire};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
struct Call {
    name: String,
    arguments: String,
}

#[derive(Default)]
pub(super) struct Stream {
    pub(super) tokens: Option<u64>,
    input_tokens: Option<u64>,
    pending: Vec<u8>,
    text: String,
    sent: usize,
    calls: BTreeMap<usize, Call>,
    finish: Option<String>,
    done: bool,
    started: bool,
    block: Option<usize>,
}

impl Stream {
    pub(super) fn feed(
        &mut self,
        provider: Provider,
        chunk: &[u8],
        key: &str,
        mut emit: impl FnMut(&str),
    ) -> Result<(), Error> {
        for line in chunk.split_inclusive(|c| *c == b'\n') {
            self.pending.extend_from_slice(line);
            if !line.ends_with(b"\n") {
                continue;
            }
            let buffer = std::mem::take(&mut self.pending);
            let raw = std::str::from_utf8(&buffer)
                .map_err(|_| Error::Request)?
                .trim();
            let Some(data) = raw.strip_prefix("data:").map(str::trim) else {
                continue;
            };
            let claude = provider == Provider::Anthropic;
            if self.done {
                return Err(Error::Proposal);
            }
            if !claude && data == "[DONE]" {
                self.done = true;
                continue;
            }
            let event = wire::decode(data.as_bytes())?;
            if !event["error"].is_null() {
                return Err(Error::Request);
            }
            if let Some(total) = event["usage"]["total_tokens"].as_u64() {
                self.tokens = Some(total);
            }
            if claude {
                if let Some(input) = event["message"]["usage"]["input_tokens"].as_u64() {
                    self.input_tokens = Some(input);
                }
                if let (Some(input), Some(output)) =
                    (self.input_tokens, event["usage"]["output_tokens"].as_u64())
                {
                    self.tokens = input.checked_add(output);
                }
                self.anthropic(&event)?
            } else {
                self.openai(&event)?
            }
            // Do not expose a key even when it straddles several events.
            if self.text.len() > 65536 {
                return Err(Error::Proposal);
            }
            let pending = &self.text[self.sent..];
            let mut safe = pending.len();
            if key.len() >= 8 {
                if pending.contains(key) {
                    return Err(Error::Proposal);
                }
                for n in (1..=pending.len().min(key.len() - 1)).rev() {
                    if pending.as_bytes().ends_with(&key.as_bytes()[..n]) {
                        safe -= n;
                        break;
                    }
                }
            }
            if safe > 0 {
                emit(&pending[..safe]);
                self.sent += safe;
            }
        }
        Ok(())
    }

    fn openai(&mut self, event: &Value) -> Result<(), Error> {
        let choices = event["choices"].as_array().ok_or(Error::Proposal)?;
        if choices.is_empty() {
            return Ok(());
        }
        let [choice] = choices.as_slice() else {
            return Err(Error::Proposal);
        };
        if self.finish.is_some() || choice["index"].as_u64().unwrap_or(0) != 0 {
            return Err(Error::Proposal);
        }
        let delta = &choice["delta"];
        if !delta["refusal"].is_null() {
            return Err(Error::Proposal);
        }
        if let Some(text) = delta["content"].as_str() {
            self.text.push_str(text)
        }
        if !delta["tool_calls"].is_null() {
            for tool in delta["tool_calls"].as_array().ok_or(Error::Proposal)? {
                let i = index(tool)?;
                if (!tool["type"].is_null() && tool["type"] != "function") || i > self.calls.len() {
                    return Err(Error::Proposal);
                }
                let call = self.calls.entry(i).or_default();
                let f = &tool["function"];
                if let Some(name) = f["name"].as_str() {
                    call.name.push_str(name)
                }
                if let Some(args) = f["arguments"].as_str() {
                    call.arguments.push_str(args)
                }
            }
        }
        self.finish = choice["finish_reason"].as_str().map(str::to_owned);
        Ok(())
    }

    fn anthropic(&mut self, e: &Value) -> Result<(), Error> {
        let delta = &e["delta"];
        match e["type"].as_str() {
            Some("ping") => {}
            Some("message_start") if !self.started => self.started = true,
            _ if !self.started => return Err(Error::Proposal),
            Some("content_block_start") if self.block.is_none() && self.finish.is_none() => {
                let i = index(e)?;
                self.block = Some(i);
                let b = &e["content_block"];
                match b["type"].as_str() {
                    Some("text") => self.text.push_str(b["text"].as_str().unwrap_or_default()),
                    Some("tool_use") => {
                        if self.calls.contains_key(&i) {
                            return Err(Error::Proposal);
                        }
                        self.calls.insert(
                            i,
                            Call {
                                name: b["name"].as_str().ok_or(Error::Proposal)?.into(),
                                arguments: String::new(),
                            },
                        );
                    }
                    Some("thinking" | "redacted_thinking") => {}
                    _ => return Err(Error::Proposal),
                }
            }
            Some("content_block_delta") if self.block == Some(index(e)?) => {
                match delta["type"].as_str() {
                    Some("text_delta") => self
                        .text
                        .push_str(delta["text"].as_str().ok_or(Error::Proposal)?),
                    Some("input_json_delta") => self
                        .calls
                        .get_mut(&index(e)?)
                        .ok_or(Error::Proposal)?
                        .arguments
                        .push_str(delta["partial_json"].as_str().ok_or(Error::Proposal)?),
                    Some("thinking_delta" | "signature_delta") => {}
                    _ => return Err(Error::Proposal),
                }
            }
            Some("content_block_stop") if self.block == Some(index(e)?) => self.block = None,
            Some("message_delta") if self.block.is_none() => {
                self.finish = delta["stop_reason"].as_str().map(str::to_owned)
            }
            Some("message_stop") if self.block.is_none() => self.done = true,
            _ => return Err(Error::Proposal),
        }
        Ok(())
    }

    pub(super) fn finish(self, provider: Provider) -> Result<Value, Error> {
        if !self.done || !self.pending.is_empty() || self.text.len() > 65536 {
            return Err(Error::Proposal);
        }
        let reason = self.finish.ok_or(Error::Proposal)?;
        if provider == Provider::Anthropic {
            let mut blocks = vec![json!({"type":"text","text":self.text})];
            for call in self.calls.into_values() {
                blocks.push(json!({"type":"tool_use","name":call.name,"input":wire::decode(call.arguments.as_bytes())?}));
            }
            Ok(json!({"stop_reason":reason,"content":blocks}))
        } else {
            let calls:Vec<_>=self.calls.into_values().map(|call|
                json!({"type":"function","function":{"name":call.name,"arguments":call.arguments}})
            ).collect();
            Ok(
                json!({"choices":[{"finish_reason":reason,"message":{"content":self.text,"tool_calls":calls}}]}),
            )
        }
    }
}

fn index(value: &Value) -> Result<usize, Error> {
    value["index"]
        .as_u64()
        .filter(|i| *i < 64)
        .map(|v| v as usize)
        .ok_or(Error::Proposal)
}

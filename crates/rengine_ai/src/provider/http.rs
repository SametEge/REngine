//! Fixed cloud origins and explicitly selected local or compatible endpoints.

use std::{net::IpAddr, time::Duration};

use rengine_core::{EntityUid, ProjectSnapshot};
use reqwest::{Client, RequestBuilder, Url, header::HeaderValue};
use serde_json::Value;
use zeroize::Zeroizing;

use super::{
    Account, Error, Proposal, Provider,
    chat::{Answer, Context},
    stream::Stream,
    tools, wire,
};

use super::profiles::Report;
mod catalog;
mod router;
pub(super) use catalog::models;
pub(super) use router::router_login;
const MAX_RESPONSE: usize = 256 * 1024;

pub(super) fn endpoint(account: &Account) -> Result<Url, Error> {
    let provider = account.provider;
    if provider == Provider::Codex {
        return Err(Error::Settings);
    }
    let configurable = matches!(provider, Provider::Ollama | Provider::Compatible);
    let base = account.endpoint.trim_end_matches('/');
    if (!configurable && base != provider.default_endpoint())
        || account.endpoint.len() > 512
        || !account
            .endpoint
            .bytes()
            .all(|c| c.is_ascii_graphic() && c != b'\\')
        || !super::valid_model_id(&account.model)
        || account.key.len() > 1536
        || !account.key.bytes().all(|c| c.is_ascii_graphic())
    {
        return Err(Error::Settings);
    }
    let mut url = Url::parse(base).map_err(|_| Error::Settings)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Settings);
    }
    let host = url.host_str().ok_or(Error::Settings)?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(url.scheme() == "https" || (local && url.scheme() == "http"))
        || (!local && account.key.is_empty())
        || (account.key.len() >= 8
            && (account.endpoint.contains(&account.key) || account.model.contains(&account.key)))
    {
        return Err(Error::Settings);
    }
    if local && host == "localhost" && url.scheme() == "http" {
        url.set_host(Some("127.0.0.1"))
            .map_err(|_| Error::Settings)?;
    }
    Ok(url)
}

fn client() -> Result<Client, Error> {
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(90))
        .build()?)
}

fn authenticate(request: RequestBuilder, account: &Account) -> Result<RequestBuilder, Error> {
    if account.key.is_empty() {
        return Ok(request);
    }
    let (name, text) = if account.provider == Provider::Anthropic {
        ("x-api-key", Zeroizing::new(account.key.clone()))
    } else {
        (
            "authorization",
            Zeroizing::new(format!("Bearer {}", account.key)),
        )
    };
    let mut value = HeaderValue::from_str(&text).map_err(|_| Error::Settings)?;
    value.set_sensitive(true);
    let request = request.header(name, value);
    Ok(if account.provider == Provider::Anthropic {
        request.header("anthropic-version", "2023-06-01")
    } else {
        request
    })
}

async fn send(request: RequestBuilder, account: &Account) -> Result<Value, Error> {
    let response = checked(request, account).await?;
    json_body(response).await
}

async fn checked(request: RequestBuilder, account: &Account) -> Result<reqwest::Response, Error> {
    observed(request, account, &mut Report::default()).await
}
fn classify(provider: Provider, status: u16, v: &Value) -> Error {
    let code = v["error"]["code"].as_str().unwrap_or_default();
    let kind = v["error"]["type"].as_str().unwrap_or_default();
    let message = v["error"]["message"].as_str().unwrap_or_default();
    match status {
        400 | 413
            if matches!(code, "context_length_exceeded" | "context_window_exceeded")
                || message.contains("prompt is too long")
                || message.contains("maximum context length") =>
        {
            Error::ContextFull
        }
        429 if provider == Provider::OpenAi
            && (kind == "insufficient_quota"
                || matches!(
                    code,
                    "insufficient_quota"
                        | "organization_spend_limit_exceeded"
                        | "project_spend_limit_exceeded"
                        | "api_key_spend_limit_exceeded"
                        | "organization_usage_limit_exceeded"
                )) =>
        {
            Error::Quota
        }
        403 if provider == Provider::OpenRouter
            && matches!(
                v["error"]["metadata"]["limit_source"].as_str(),
                Some(
                    "openrouter_guardrail_budget"
                        | "openrouter_workspace_budget"
                        | "openrouter_key_limit"
                )
            ) =>
        {
            Error::Quota
        }
        402 if provider == Provider::OpenRouter
            && v["error"]["metadata"]["limit_source"] == "openrouter_in_flight_budget" =>
        {
            Error::Limit
        }
        402 => Error::Billing,
        401 | 403 => Error::Access,
        429 => Error::Limit,
        404 => Error::Model,
        _ => Error::Request,
    }
}
async fn observed(
    request: RequestBuilder,
    account: &Account,
    report: &mut Report,
) -> Result<reqwest::Response, Error> {
    let response = authenticate(request, account)?.send().await?;
    report.headers(account.provider, response.headers());
    match response.status().as_u16() {
        200 => {}
        status => {
            let v = raw_body(response).await.unwrap_or_default();
            let err = classify(account.provider, status, &v);
            if err == Error::Quota && account.provider == Provider::OpenRouter {
                report.rejected_budget(&v["error"]["metadata"]);
            }
            return Err(err);
        }
    }
    Ok(response)
}

async fn raw_body(response: reqwest::Response) -> Result<Value, Error> {
    bounded(response, MAX_RESPONSE)
        .await
        .map(|(value, _)| value)
}
async fn bounded(mut response: reqwest::Response, limit: usize) -> Result<(Value, usize), Error> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(Error::Request);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::Request);
        }
        bytes.extend_from_slice(&chunk);
    }
    let message = wire::decode(&bytes).map_err(|_| Error::Request)?;
    Ok((message, bytes.len()))
}
async fn json_body(response: reqwest::Response) -> Result<Value, Error> {
    let message = raw_body(response).await?;
    if message.get("error").is_some_and(|e| !e.is_null()) {
        return Err(Error::Request);
    }
    Ok(message)
}

/// Use a read-only endpoint. OpenRouter model metadata alone is public.
pub(super) async fn probe(account: &Account) -> Result<(), Error> {
    inspect(account).await.map(|_| ())
}
pub(super) async fn inspect(account: &Account) -> Result<Report, Error> {
    let mut report = Report {
        updated: super::profiles::now(),
        ..Default::default()
    };
    let url = endpoint(account)?;
    let client = client()?;
    let get = |path: &str| {
        let mut target = url.clone();
        target.set_path(&format!("{}/{path}", url.path().trim_end_matches('/')));
        send(client.get(target).timeout(Duration::from_secs(15)), account)
    };

    let model = &account.model;
    let found = match account.provider {
        Provider::Codex => return Err(Error::Settings),
        Provider::Ollama | Provider::Compatible => models(account).await?.iter().any(|id| {
            id == model
                || (account.provider == Provider::Ollama
                    && id.strip_suffix(":latest") == Some(model))
        }),
        Provider::OpenRouter => {
            let key = get("key").await?;
            if !key["data"]["usage"].is_number() {
                return Err(Error::Access);
            }
            report.router(&key["data"]);
            if let Ok(credits) = get("credits").await {
                report.credits(&credits["data"]);
            }
            models(account).await?.contains(model)
        }
        Provider::OpenAi | Provider::Gemini | Provider::Anthropic => {
            let mut target = url.clone();
            target.set_path(&format!(
                "{}/models/{model}",
                url.path().trim_end_matches('/')
            ));
            let response = json_body(
                observed(
                    client.get(target).timeout(Duration::from_secs(15)),
                    account,
                    &mut report,
                )
                .await?,
            )
            .await?;
            // Model aliases can resolve to a specific dated identifier.
            response["id"].as_str().is_some_and(|id| !id.is_empty())
        }
    };
    if found { Ok(report) } else { Err(Error::Model) }
}

pub(super) async fn propose(
    account: &Account,
    prompt: &str,
    project: &ProjectSnapshot,
    selected: Option<EntityUid>,
) -> Result<Proposal, Error> {
    let mut url = endpoint(account)?;
    let path = match account.provider {
        Provider::Anthropic => "messages",
        _ => "chat/completions",
    };
    url.set_path(&format!("{}/{path}", url.path().trim_end_matches('/')));
    let payload = wire::body(account, prompt, project, selected)?;
    let response = send(client()?.post(url).json(&payload), account).await?;
    let calls = wire::calls(account.provider, &response)?;
    // Credentials reflected by a misconfigured server must not become project fields.
    if account.key.len() >= 8 && contains_key(&calls, &account.key) {
        return Err(Error::Proposal);
    }
    tools::validate(calls, project, selected)
}

pub(super) async fn chat(
    account: &Account,
    prompt: &str,
    scene: &ProjectSnapshot,
    context: &Context,
    emit: impl FnMut(&str),
) -> Result<Answer, Error> {
    chat_at(endpoint(account)?, account, prompt, scene, context, emit).await
}

async fn chat_at(
    url: Url,
    account: &Account,
    prompt: &str,
    scene: &ProjectSnapshot,
    context: &Context,
    emit: impl FnMut(&str),
) -> Result<Answer, Error> {
    measured(
        url,
        account,
        prompt,
        scene,
        context,
        emit,
        &mut Report::default(),
    )
    .await
}
pub(super) async fn measured(
    mut url: Url,
    account: &Account,
    prompt: &str,
    scene: &ProjectSnapshot,
    context: &Context,
    mut emit: impl FnMut(&str),
    report: &mut Report,
) -> Result<Answer, Error> {
    let claude = account.provider == Provider::Anthropic;
    let path = if claude {
        "messages"
    } else {
        "chat/completions"
    };
    url.set_path(&format!("{}/{path}", url.path().trim_end_matches('/')));
    let mut body = wire::chat_body(account, prompt, scene, context)?;
    body["stream"] = true.into();
    if account.provider == Provider::OpenAi {
        body["stream_options"] = serde_json::json!({"include_usage":true});
    }
    let mut response = observed(client()?.post(url).json(&body), account, report).await?;
    let streamed = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    let value = if streamed {
        let mut stream = Stream::default();
        let mut remaining = 2 * 1024 * 1024usize;
        while let Some(bytes) = response.chunk().await? {
            remaining = remaining.checked_sub(bytes.len()).ok_or(Error::Request)?;
            stream.feed(account.provider, &bytes, &account.key, &mut emit)?;
        }
        report.tokens = stream.tokens;
        stream.finish(account.provider)?
    } else {
        let v = json_body(response).await?;
        let u = &v["usage"];
        report.tokens = u["total_tokens"].as_u64().or_else(|| {
            u["input_tokens"]
                .as_u64()?
                .checked_add(u["output_tokens"].as_u64()?)
        });
        v
    };
    if account.key.len() >= 8 && contains_key(&value, &account.key) {
        return Err(Error::Proposal);
    }
    let (text, has_tools) = if claude {
        let blocks = value["content"].as_array().ok_or(Error::Proposal)?;
        let has_tools = blocks.iter().any(|b| b["type"] == "tool_use");
        if !has_tools && value["stop_reason"] != "end_turn" {
            return Err(Error::Proposal);
        }
        let text = blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<String>();
        (text, has_tools)
    } else {
        let [choice] = value["choices"]
            .as_array()
            .ok_or(Error::Proposal)?
            .as_slice()
        else {
            return Err(Error::Proposal);
        };
        let message = &choice["message"];
        let calls = &message["tool_calls"];
        let has_tools = !calls.is_null() && !calls.as_array().is_some_and(Vec::is_empty);
        if !message["refusal"].is_null() || (!has_tools && choice["finish_reason"] != "stop") {
            return Err(Error::Proposal);
        }
        (
            message["content"].as_str().unwrap_or_default().to_owned(),
            has_tools,
        )
    };
    if text.len() > 65536 || (text.trim().is_empty() && !has_tools) {
        return Err(Error::Proposal);
    }
    let proposal = if has_tools {
        if context.text_only {
            return Err(Error::Proposal);
        }
        let calls = wire::calls(account.provider, &value)?;
        if account.key.len() >= 8 && contains_key(&calls, &account.key) {
            return Err(Error::Proposal);
        }
        match tools::validate(calls, scene, context.selected)? {
            Proposal::Meshy { .. } | Proposal::Character { .. } if !context.meshy => {
                return Err(Error::Proposal);
            }
            Proposal::Blender { .. } if !context.blender => return Err(Error::Proposal),
            proposal => Some(proposal),
        }
    } else {
        None
    };
    Ok(Answer { text, proposal })
}

fn contains_key(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => s.contains(key),
        Value::Array(values) => values.iter().any(|v| contains_key(v, key)),
        Value::Object(map) => map.values().any(|v| contains_key(v, key)),
        _ => false,
    }
}

#[cfg(test)]
mod chat_tests;

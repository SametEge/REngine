//! Fixed cloud origins and explicitly selected local or compatible endpoints.

use std::{net::IpAddr, time::Duration};

use rengine_core::{EntityUid, ProjectSnapshot};
use reqwest::{Client, RequestBuilder, Url, header::HeaderValue};
use serde_json::Value;
use zeroize::Zeroizing;

use super::{Account, Error, Proposal, Provider, tools, wire};

const MAX_RESPONSE: usize = 256 * 1024;

pub(super) fn endpoint(account: &Account) -> Result<Url, Error> {
    let provider = account.provider;
    let configurable = matches!(provider, Provider::Ollama | Provider::Compatible);
    let base = account.endpoint.trim_end_matches('/');
    if (!configurable && base != provider.default_endpoint())
        || account.endpoint.len() > 512
        || !account
            .endpoint
            .bytes()
            .all(|c| c.is_ascii_graphic() && c != b'\\')
        || account.model.is_empty()
        || account.model.len() > 160
        || account
            .model
            .split('/')
            .any(|s| matches!(s, "" | "." | ".."))
        || !account
            .model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/+".contains(&b))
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
    let mut response = authenticate(request, account)?.send().await?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return Err(Error::Access),
        402 | 429 => return Err(Error::Limit),
        404 => return Err(Error::Model),
        _ => return Err(Error::Request),
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RESPONSE as u64)
    {
        return Err(Error::Request);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > MAX_RESPONSE - bytes.len() {
            return Err(Error::Request);
        }
        bytes.extend_from_slice(&chunk);
    }
    let message = wire::decode(&bytes).map_err(|_| Error::Request)?;
    if message.get("error").is_some_and(|e| !e.is_null()) {
        return Err(Error::Request);
    }
    Ok(message)
}

/// Use a read-only endpoint. OpenRouter model metadata alone is public.
pub(super) async fn probe(account: &Account) -> Result<(), Error> {
    let url = endpoint(account)?;
    let client = client()?;
    let get = |path: &str| {
        let mut target = url.clone();
        target.set_path(&format!("{}/{path}", url.path().trim_end_matches('/')));
        send(client.get(target).timeout(Duration::from_secs(15)), account)
    };

    let model = &account.model;
    let found = match account.provider {
        Provider::Ollama | Provider::Compatible => {
            let response = get("models").await?;
            response["data"].as_array().is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry["id"].as_str().is_some_and(|id| {
                        id == model
                            || (account.provider == Provider::Ollama
                                && id.strip_suffix(":latest") == Some(model))
                    })
                })
            })
        }
        Provider::OpenRouter => {
            let key = get("key").await?;
            if !key["data"]["usage"].is_number() {
                return Err(Error::Access);
            }
            if !model.contains('/') {
                return Err(Error::Model);
            }
            let response = get(&format!("model/{model}")).await?;
            response["data"]["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        }
        Provider::OpenAi | Provider::Gemini | Provider::Anthropic => {
            let response = get(&format!("models/{model}")).await?;
            // Model aliases can resolve to a specific dated identifier.
            response["id"].as_str().is_some_and(|id| !id.is_empty())
        }
    };
    if found { Ok(()) } else { Err(Error::Model) }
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

fn contains_key(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => s.contains(key),
        Value::Array(values) => values.iter().any(|v| contains_key(v, key)),
        Value::Object(map) => map.values().any(|v| contains_key(v, key)),
        _ => false,
    }
}

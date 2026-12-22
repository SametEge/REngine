//! Public native client with a fresh loopback redirect and PKCE for every login.

use std::{
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use keyring::Entry;
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::spawn_blocking,
    time::timeout,
};
use zeroize::Zeroizing;

use super::{MeshyError, RESOURCE, Result, http, read_limited, success};

const ISSUER: &str = "https://api.meshy.ai";
const AUTHORIZE: &str = "https://www.meshy.ai/oauth/authorize";
const REGISTER: &str = "https://api.meshy.ai/openapi/oauth/register";
const TOKEN: &str = "https://api.meshy.ai/openapi/oauth/token";
const REVOKE: &str = "https://api.meshy.ai/openapi/oauth/revoke";
const RESOURCE_DOC: &str = "https://mcp.meshy.ai/.well-known/oauth-protected-resource/mcp";
const ISSUER_DOC: &str = "https://api.meshy.ai/.well-known/oauth-authorization-server";

pub(super) struct Grant {
    pub(super) owner: uuid::Uuid,
    client_id: String,
    pub(super) access: Zeroizing<String>,
    refresh_token: Zeroizing<String>,
    expires: u64,
}

#[derive(Deserialize)]
struct Tokens {
    token_type: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn entry() -> Result<Entry> {
    Entry::new("REngine", "meshy.oauth").map_err(|_| MeshyError::Vault)
}

impl Grant {
    fn update(&mut self, tokens: Tokens) -> Result<()> {
        if !tokens.token_type.eq_ignore_ascii_case("bearer") || tokens.access_token.is_empty() {
            return Err(MeshyError::Protocol);
        }
        self.access = Zeroizing::new(tokens.access_token);
        if let Some(token) = tokens.refresh_token.filter(|token| !token.is_empty()) {
            self.refresh_token = Zeroizing::new(token);
        }
        self.expires = now().saturating_add(tokens.expires_in.unwrap_or(900));
        Ok(())
    }

    pub(super) fn expiring(&self) -> bool {
        !self.refresh_token.is_empty() && self.expires <= now().saturating_add(30)
    }

    pub(super) async fn refresh(&mut self, client: &Client) -> Result<()> {
        if self.refresh_token.is_empty() {
            return Err(MeshyError::SignIn);
        }
        let tokens = request(client.post(TOKEN).form(&[
            ("grant_type", "refresh_token"),
            ("client_id", self.client_id.as_str()),
            ("refresh_token", self.refresh_token.as_str()),
            ("resource", RESOURCE),
        ]))
        .await
        .map_err(|error| match error {
            MeshyError::Rejected => MeshyError::SignIn,
            other => other,
        })?;
        self.update(tokens)?;
        self.save().await
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (client_id, access, refresh, expires, owner): (
            String,
            String,
            String,
            u64,
            uuid::Uuid,
        ) = serde_json::from_slice(bytes)
            .or_else(|_| {
                serde_json::from_slice::<(String, String, String, u64)>(bytes)
                    .map(|(a, b, c, d)| (a, b, c, d, uuid::Uuid::nil()))
            })
            .map_err(|_| MeshyError::Vault)?;
        if client_id.is_empty() || access.is_empty() {
            return Err(MeshyError::Vault);
        }
        Ok(Self {
            client_id,
            access: Zeroizing::new(access),
            refresh_token: Zeroizing::new(refresh),
            expires,
            owner,
        })
    }

    pub(super) async fn load() -> Result<Self> {
        spawn_blocking(|| {
            let bytes = entry()?.get_secret().map_err(|error| match error {
                keyring::Error::NoEntry => MeshyError::SignIn,
                _ => MeshyError::Vault,
            })?;
            Self::decode(&Zeroizing::new(bytes))
        })
        .await
        .map_err(|_| MeshyError::Vault)?
    }

    pub(super) async fn save(&self) -> Result<()> {
        // Deliberately keep Grant free of Debug and Serialize. Only this vault
        // boundary may encode credentials, in a single atomic store update.
        let bytes = Zeroizing::new(
            serde_json::to_vec(&(
                &self.client_id,
                self.access.as_str(),
                self.refresh_token.as_str(),
                self.expires,
                self.owner,
            ))
            .map_err(|_| MeshyError::Vault)?,
        );
        spawn_blocking(move || entry()?.set_secret(&bytes).map_err(|_| MeshyError::Vault))
            .await
            .map_err(|_| MeshyError::Vault)?
    }
}

pub(super) async fn disconnect() -> Result<()> {
    // Forget even an unreadable record, and never leave local access active just
    // because the network or the remote revocation service was unavailable.
    let saved = Grant::load().await;
    spawn_blocking(|| match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(MeshyError::Vault),
    })
    .await
    .map_err(|_| MeshyError::Vault)??;
    let grant = match saved {
        Ok(grant) => grant,
        Err(MeshyError::SignIn) => return Ok(()),
        Err(_) => return Err(MeshyError::Revoke),
    };
    let client = http().map_err(|_| MeshyError::Revoke)?;
    let mut revoked = true;
    for (hint, token) in [
        ("refresh_token", &grant.refresh_token),
        ("access_token", &grant.access),
    ] {
        if !token.is_empty() {
            revoked &= client
                .post(REVOKE)
                .timeout(Duration::from_secs(8))
                .form(&[
                    ("client_id", grant.client_id.as_str()),
                    ("token", token.as_str()),
                    ("token_type_hint", hint),
                ])
                .send()
                .await
                .is_ok_and(|reply| reply.status().is_success());
        }
    }
    if revoked {
        Ok(())
    } else {
        Err(MeshyError::Revoke)
    }
}

async fn request<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let response = success(request.send().await.map_err(|_| MeshyError::Network)?)?;
    let bytes = Zeroizing::new(read_limited(response, 32 * 1024).await?);
    serde_json::from_slice(&bytes).map_err(|_| MeshyError::Protocol)
}

fn random_token() -> Result<String> {
    let mut entropy = Zeroizing::new([0u8; 32]);
    getrandom::fill(entropy.as_mut()).map_err(|_| MeshyError::Browser)?;
    Ok(URL_SAFE_NO_PAD.encode(entropy.as_ref()))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

async fn register(client: &Client, redirect: &str) -> Result<String> {
    // Only accept the known Meshy issuer and endpoints. A redirect or a changed
    // provider document must never send a code or token to an arbitrary origin.
    let resource: Value = request(client.get(RESOURCE_DOC)).await?;
    let issuer: Value = request(client.get(ISSUER_DOC)).await?;
    if resource["resource"] != RESOURCE
        || resource["authorization_servers"][0] != ISSUER
        || issuer["issuer"] != ISSUER
        || issuer["authorization_endpoint"] != AUTHORIZE
        || issuer["token_endpoint"] != TOKEN
        || issuer["registration_endpoint"] != REGISTER
        || issuer["revocation_endpoint"] != REVOKE
        || !issuer["code_challenge_methods_supported"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|method| method == "S256"))
    {
        return Err(MeshyError::Protocol);
    }
    let registration: Value = request(client.post(REGISTER).json(&json!({
        "client_name": "REngine",
        "application_type": "native",
        "redirect_uris": [redirect],
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"]
    })))
    .await?;
    registration["client_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 512)
        .map(str::to_owned)
        .ok_or(MeshyError::Protocol)
}

pub(super) async fn authorize(client: &Client) -> Result<Grant> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| MeshyError::Browser)?;
    let address = listener.local_addr().map_err(|_| MeshyError::Browser)?;
    let redirect = format!("http://{address}/callback");
    let client_id = register(client, &redirect).await?;
    let verifier = Zeroizing::new(random_token()?);
    let state = random_token()?;
    let mut url = Url::parse(AUTHORIZE).map_err(|_| MeshyError::Protocol)?;
    url.query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect)
        .append_pair("resource", RESOURCE)
        .append_pair("code_challenge", &challenge(&verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);
    spawn_blocking(move || webbrowser::open(url.as_str()))
        .await
        .map_err(|_| MeshyError::Browser)?
        .map_err(|_| MeshyError::Browser)?;
    let code = Zeroizing::new(
        timeout(Duration::from_secs(300), receive(listener, address, &state))
            .await
            .map_err(|_| MeshyError::Timeout)??,
    );
    let tokens = request(client.post(TOKEN).form(&[
        ("grant_type", "authorization_code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("resource", RESOURCE),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
    ]))
    .await?;
    let mut grant = Grant {
        owner: uuid::Uuid::new_v4(),
        client_id,
        access: Zeroizing::default(),
        refresh_token: Zeroizing::default(),
        expires: 0,
    };
    grant.update(tokens)?;
    Ok(grant)
}

async fn receive(listener: TcpListener, address: SocketAddr, state: &str) -> Result<String> {
    loop {
        let (mut stream, peer) = listener.accept().await.map_err(|_| MeshyError::Browser)?;
        if !peer.ip().is_loopback() {
            continue;
        }
        if let Ok(Some(outcome)) = timeout(
            Duration::from_secs(3),
            callback(&mut stream, address, state),
        )
        .await
        {
            return outcome;
        }
    }
}

async fn callback(
    stream: &mut TcpStream,
    address: SocketAddr,
    state: &str,
) -> Option<Result<String>> {
    let mut request = [0u8; 8192];
    let mut size = 0;
    loop {
        let count = stream.read(&mut request[size..]).await.ok()?;
        if count == 0 {
            return None;
        }
        size += count;
        if request[..size].windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            break;
        }
    }
    let outcome = parse_callback(std::str::from_utf8(&request[..size]).ok()?, address, state);
    let status = if outcome.is_some() {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    let body = match &outcome {
        Some(Ok(_)) => "Authorization received. Return to REngine to check the connection.",
        _ => "This sign-in was not completed. Return to REngine.",
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\n\r\n{body}"
    );
    let _ = stream.write_all(response.as_bytes()).await;
    outcome
}

fn parse_callback(request: &str, address: SocketAddr, state: &str) -> Option<Result<String>> {
    let mut lines = request.lines();
    let query = lines
        .next()?
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1")?;
    let mut hosts = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"));
    if hosts.next()?.1.trim() != address.to_string()
        || hosts.next().is_some()
        || query.contains('#')
    {
        return None;
    }
    let mut url = Url::parse(AUTHORIZE).ok()?;
    url.set_query(Some(query));
    let mut seen_state = false;
    let mut issuer = false;
    let mut code = None;
    let mut denied = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "state" if !seen_state && value == state => seen_state = true,
            "iss" if !issuer && value == ISSUER => issuer = true,
            "code" if code.is_none() && !value.is_empty() => code = Some(value.into_owned()),
            "error" => denied = true,
            "state" | "iss" | "code" => return None,
            _ => {}
        }
    }
    if !seen_state || !issuer {
        return None;
    }
    if denied {
        Some(Err(MeshyError::Denied))
    } else {
        code.map(Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_the_rfc_7636_example() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn callback_binds_state_issuer_path_and_host() {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 51234));
        let request = format!(
            "GET /callback?code=A%2BB&state=unique&iss=https%3A%2F%2Fapi.meshy.ai HTTP/1.1\r\nHost: {address}\r\n\r\n"
        );
        let parse = |raw: &str| parse_callback(raw, address, "unique");
        assert_eq!(parse(&request), Some(Ok("A+B".to_owned())));
        assert_eq!(
            parse(&request.replace("code=A%2BB", "error=access_denied")),
            Some(Err(MeshyError::Denied))
        );
        for bad in [
            request.replace("unique", "wrong"),
            request.replace("unique", "unique&state=unique"),
            request.replace("unique", "unique&code=wrong"),
            request.replace("api.meshy.ai", "attacker.example"),
            request.replace("127.0.0.1", "localhost"),
            request.replace("/callback", "/elsewhere"),
            request.replace("GET", "POST"),
        ] {
            assert!(parse(&bad).is_none());
        }
    }

    #[test]
    fn loopback_ignores_an_unrelated_request_and_never_echoes_the_code()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let address = listener.local_addr()?;
            let worker = tokio::spawn(receive(listener, address, "local-state"));
            let client = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()?;
            let url = format!("http://{address}/callback?iss={ISSUER}&code=test-sentinel&state=");
            assert_eq!(
                client.get(format!("{url}unrelated")).send().await?.status(),
                400
            );
            let response = client.get(format!("{url}local-state")).send().await?;
            assert_eq!(response.status(), 200);
            assert!(!response.text().await?.contains("test-sentinel"));
            assert_eq!(
                timeout(Duration::from_secs(3), worker).await???,
                "test-sentinel"
            );
            Ok(())
        })
    }

    #[test]
    fn refresh_rotates_only_the_credentials_returned_by_the_issuer() -> Result<()> {
        let mut grant = Grant::decode(br#"["client","expired","first",0]"#)?;
        assert!(grant.expiring());
        for (token, expected) in [(None, "first"), (Some("new".to_owned()), "new")] {
            grant.update(Tokens {
                token_type: "Bearer".into(),
                access_token: "current".into(),
                refresh_token: token,
                expires_in: Some(900),
            })?;
            assert!(!grant.expiring());
            assert_eq!(grant.refresh_token.as_str(), expected);
        }
        Ok(())
    }
}

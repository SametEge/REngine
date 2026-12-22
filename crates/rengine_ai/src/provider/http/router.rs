//! OpenRouter native PKCE with a one-use, unguessable loopback callback.
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

fn callback(request: &str, host: &str, path: &str) -> Option<String> {
    let mut lines = request.lines();
    let query = lines
        .next()?
        .strip_prefix("GET ")?
        .strip_prefix(path)?
        .strip_prefix('?')?
        .strip_suffix(" HTTP/1.1")?;
    let mut hosts = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case("host"));
    if hosts.next()?.1.trim() != host || hosts.next().is_some() || query.contains('#') {
        return None;
    }
    let mut codes = reqwest::Url::parse(&format!("http://localhost/?{query}"))
        .ok()?
        .query_pairs()
        .filter(|(k, _)| k == "code")
        .map(|(_, c)| c.into_owned())
        .collect::<Vec<_>>();
    if codes.len() != 1 {
        return None;
    }
    codes
        .pop()
        .filter(|c| !c.is_empty() && c.len() <= 1024 && c.bytes().all(|b| b.is_ascii_graphic()))
}
async fn receive(listener: TcpListener, host: &str, path: &str) -> Result<String, Error> {
    loop {
        let (mut stream, peer) = listener.accept().await.map_err(|_| Error::Request)?;
        if !peer.ip().is_loopback() {
            continue;
        }
        const RESPONSE:&[u8]=b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\r\nReturn to REngine to check your OpenRouter profile.";
        let result = timeout(Duration::from_secs(3), async {
            let mut buf = [0; 8192];
            let mut size = 0;
            while size < buf.len() {
                let n = stream.read(&mut buf[size..]).await.ok()?;
                if n == 0 {
                    return None;
                }
                size += n;
                if buf[..size].windows(4).any(|b| b == b"\r\n\r\n") {
                    break;
                }
            }
            if !buf[..size].windows(4).any(|b| b == b"\r\n\r\n") {
                return None;
            }
            let code = callback(std::str::from_utf8(&buf[..size]).ok()?, host, path)?;
            let _ = stream.write_all(RESPONSE).await;
            Some(code)
        })
        .await;
        if let Ok(Some(code)) = result {
            return Ok(code);
        }
    }
}
pub(in crate::provider) async fn router_login() -> Result<Account, Error> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| Error::Request)?;
    let host = format!(
        "localhost:{}",
        listener.local_addr().map_err(|_| Error::Request)?.port()
    );
    let path = format!("/callback/{}", uuid::Uuid::new_v4());
    let mut secret = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *secret).map_err(|_| Error::Request)?;
    let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(secret.as_slice()));
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse("https://openrouter.ai/auth").map_err(|_| Error::Settings)?;
    url.query_pairs_mut()
        .append_pair("callback_url", &format!("http://{host}{path}"))
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    tokio::task::spawn_blocking(move || webbrowser::open(url.as_str()))
        .await
        .map_err(|_| Error::Request)?
        .map_err(|_| Error::Request)?;
    let code = Zeroizing::new(
        timeout(Duration::from_secs(300), receive(listener, &host, &path))
            .await
            .map_err(|_| Error::Request)??,
    );
    let body = serde_json::json!({"code":code.as_str(),"code_verifier":verifier.as_str(),"code_challenge_method":"S256"});
    let response = client()?
        .post("https://openrouter.ai/api/v1/auth/keys")
        .json(&body)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(Error::Access);
    }
    let mut body = json_body(response).await?;
    let Value::String(key) = body["key"].take() else {
        return Err(Error::Access);
    };
    Ok(Account {
        provider: Provider::OpenRouter,
        model: "catalog".into(),
        endpoint: Provider::OpenRouter.default_endpoint().into(),
        key,
    })
}

#[test]
fn reject_duplicate_codes_wrong_path_or_callback_host() {
    let good = "GET /callback/nonce?code=one HTTP/1.1\r\nHost: localhost:1234\r\n\r\n";
    let parse = |s: &str| callback(s, "localhost:1234", "/callback/nonce");
    assert_eq!(parse(good).as_deref(), Some("one"));
    for s in [
        good.replace("one", "one&code=two"),
        good.replace("nonce", "other"),
        good.replace("localhost", "remote.test"),
    ] {
        assert!(parse(&s).is_none());
    }
}

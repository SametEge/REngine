//! Read-only discovery. Never follow a URL returned by a provider.
use super::*;
use std::collections::HashSet;

pub(in crate::provider) async fn models(account: &Account) -> Result<Vec<String>, Error> {
    let mut url = endpoint(account)?;
    let path = if account.provider == Provider::OpenRouter {
        "models/user"
    } else {
        "models"
    };
    url.set_path(&format!("{}/{path}", url.path().trim_end_matches('/')));
    let client = client()?;
    let mut entries = Vec::new();
    let mut cursors = HashSet::new();
    let mut remaining = 16 * 1024 * 1024;
    for _ in 0..32 {
        let response = checked(
            client.get(url.clone()).timeout(Duration::from_secs(20)),
            account,
        )
        .await?;
        let (page, size) = bounded(response, remaining).await?;
        remaining -= size;
        let Some(after) = collect(&page, &mut entries, account)? else {
            entries.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
            let mut seen = HashSet::new();
            let ids: Vec<_> = entries
                .into_iter()
                .map(|(_, id)| id)
                .filter(|id| seen.insert(id.clone()))
                .collect();
            return if ids.is_empty() {
                Err(Error::Model)
            } else {
                Ok(ids)
            };
        };
        if !cursors.insert(after.clone()) {
            return Err(Error::Request);
        }
        url.query_pairs_mut()
            .clear()
            .append_pair("after_id", &after);
    }
    Err(Error::Request)
}

fn collect(
    page: &Value,
    entries: &mut Vec<(u64, String)>,
    account: &Account,
) -> Result<Option<String>, Error> {
    let rows = page["data"].as_array().ok_or(Error::Request)?;
    if !page["error"].is_null() || rows.len() + entries.len() > 8192 {
        return Err(Error::Request);
    }
    for row in rows {
        let Some(id) = row["id"]
            .as_str()
            .filter(|s| super::super::valid_model_id(s))
        else {
            continue;
        };
        if !account.key.is_empty() && id.contains(&account.key) {
            continue;
        }
        if let Some(outputs) = row["architecture"]["output_modalities"].as_array()
            && !outputs.iter().any(|v| v == "text")
        {
            continue;
        }
        entries.push((row["created"].as_u64().unwrap_or_default(), id.to_owned()));
    }
    if page["has_more"] == true {
        if account.provider != Provider::Anthropic {
            return Err(Error::Request);
        }
        return page["last_id"]
            .as_str()
            .filter(|id| super::super::valid_model_id(id))
            .map(|s| Some(s.into()))
            .ok_or(Error::Request);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn claude_page_only_accepts_a_safe_cursor_and_never_echoes_the_key() -> Result<(), Error> {
        let a = Account {
            provider: Provider::Anthropic,
            model: "x".into(),
            key: "sample-secret".into(),
            endpoint: String::new(),
        };
        let mut rows = vec![];
        let mut page = json!({"data":[{"id":"unknown-new-model"},{"id":"echo-sample-secret"},{"id":"../bad"}],"has_more":true,"last_id":"cursor-2"});
        assert_eq!(collect(&page, &mut rows, &a)?.as_deref(), Some("cursor-2"));
        assert_eq!(rows, vec![(0, "unknown-new-model".to_owned())]);
        page["last_id"] = json!("https://invalid.example/");
        assert!(collect(&page, &mut rows, &a).is_err());
        Ok(())
    }
}

#[test]
fn unsaved_connection_lists_newest_first_with_no_generation()
-> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async{
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let endpoint=format!("http://{}/v1",listener.local_addr()?);
        let server=tokio::spawn(async move{
            let (mut stream,_)=listener.accept().await?;
            let mut reader=BufReader::new(&mut stream).lines();
            assert_eq!(reader.next_line().await?.as_deref(),Some("GET /v1/models HTTP/1.1"));
            while let Some(line)=reader.next_line().await?{
                if line.is_empty(){break}
            }
            let body=serde_json::json!({"data":[{"id":"a","created":1},{"id":"b","created":3},{"id":"b","created":2},{"id":"my-secret"}]}).to_string();
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await
        });
        let ids=crate::provider::discover(Account{provider:Provider::Compatible,model:String::new(),key:"my-secret".into(),endpoint}).await?;
        server.await??;
        assert_eq!(ids,["b","a"]);
        Ok(())
    })
}

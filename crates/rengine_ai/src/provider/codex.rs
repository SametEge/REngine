//! The official local Codex app-server owns OAuth, refresh and logout.
//! A profile never shares the user's normal Codex home or receives its tokens.
use super::{
    Account, Error, Provider,
    chat::{Answer, Context},
    profiles::{Profile, Report, Window, now},
    tools, wire,
};
use rengine_core::ProjectSnapshot;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use uuid::Uuid;

const TIME: Duration = Duration::from_secs(45);

/// Everything of the program that reaches beyond an answer in words. A message can contain a
/// skill that someone else wrote, and no text may open files, use connected apps, drive a
/// browser or start programs. The program ignores names that its version does not know.
const OFF: [&str; 24] = [
    "shell_tool",
    "unified_exec",
    "shell_snapshot",
    "code_mode",
    "js_repl",
    "hooks",
    "view_image",
    "image_generation",
    "apps",
    "plugins",
    "remote_plugin",
    "tool_suggest",
    "skill_mcp_dependency_install",
    "workspace_dependencies",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "in_app_browser",
    "computer_use",
    "multi_agent",
    "multi_agent_v2",
    "goals",
    "sleep_tool",
    "memories",
];

/// The second half keeps out what the program would add to every message by itself: the
/// skills that other programs have on this computer, and its folders with the user's name.
const SETTINGS: [&str; 10] = [
    "cli_auth_credentials_store=\"keyring\"",
    "web_search=\"disabled\"",
    "analytics.enabled=false",
    "model_provider=\"openai\"",
    "skills.include_instructions=false",
    "skills.bundled.enabled=false",
    "include_environment_context=false",
    "include_permissions_instructions=false",
    "include_apps_instructions=false",
    "include_collaboration_mode_instructions=false",
];

struct Server {
    _child: Option<Child>,
    input: Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
    out: BufReader<Box<dyn tokio::io::AsyncRead + Unpin + Send>>,
    serial: u32,
}

fn directory(id: Uuid) -> Result<PathBuf, Error> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .filter(|p| p.is_absolute())
        .map(|p| p.join("REngine/accounts/codex").join(id.to_string()))
        .ok_or(Error::Vault)
}
fn binary() -> Result<PathBuf, Error> {
    let file = if cfg!(windows) { "codex.exe" } else { "codex" };
    let installed = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Programs/OpenAI/Codex/bin"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    installed
        .into_iter()
        .chain(std::env::split_paths(&path))
        .filter(|d| d.is_absolute())
        .map(|d| d.join(file))
        .find(|f| f.is_file())
        .ok_or(Error::CodexUnavailable)
}
fn arguments(more: &[String]) -> Vec<String> {
    let mut out = ["app-server", "--listen", "stdio://"]
        .map(String::from)
        .to_vec();
    let settings = SETTINGS.map(String::from).into_iter();
    let off = OFF.map(|name| format!("features.{name}=false"));
    for setting in settings.chain(off).chain(more.iter().cloned()) {
        out.extend(["-c".into(), setting]);
    }
    out
}

/// Whether an item of a turn only carries words. Anything else means that the program acts.
fn silent(item: &Value) -> bool {
    matches!(
        item["type"].as_str(),
        Some("userMessage" | "agentMessage" | "reasoning" | "plan" | "contextCompaction")
    )
}

impl Server {
    async fn open(id: Uuid) -> Result<Self, Error> {
        Self::start(directory(id)?, &[]).await
    }
    /// `more` is empty outside of tests. Later settings replace earlier ones.
    async fn start(home: PathBuf, more: &[String]) -> Result<Self, Error> {
        let work = home.join("empty");
        std::fs::create_dir_all(&work).map_err(|_| Error::Vault)?;
        let mut cmd = Command::new(binary()?);
        cmd.current_dir(work)
            .env("CODEX_HOME", home)
            .args(arguments(more))
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for k in [
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "OPENAI_BASE_URL",
            "OPENAI_ORG_ID",
            "OPENAI_PROJECT_ID",
            "CODEX_ACCESS_TOKEN",
            "CODEX_THREAD_ID",
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
        ] {
            cmd.env_remove(k);
        }
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = cmd.spawn().map_err(|_| Error::CodexUnavailable)?;
        let input = Box::new(child.stdin.take().ok_or(Error::CodexUnavailable)?);
        let out = Box::new(child.stdout.take().ok_or(Error::CodexUnavailable)?);
        let mut s = Self {
            _child: Some(child),
            input,
            out: BufReader::new(out),
            serial: 0,
        };
        s.initialize().await?;
        Ok(s)
    }
    async fn initialize(&mut self) -> Result<(), Error> {
        let params = json!({"clientInfo":{"name":"rengine","title":"REngine","version":env!("CARGO_PKG_VERSION")}});
        self.call("initialize", params).await?;
        self.write(json!({"method":"initialized"})).await
    }
    async fn write(&mut self, msg: Value) -> Result<(), Error> {
        let mut bytes = serde_json::to_vec(&msg).map_err(|_| Error::Request)?;
        bytes.push(b'\n');
        self.input
            .write_all(&bytes)
            .await
            .map_err(|_| Error::Request)
    }
    async fn read(&mut self) -> Result<Value, Error> {
        let mut bytes = Vec::new();
        (&mut self.out)
            .take(4 * 1024 * 1024)
            .read_until(b'\n', &mut bytes)
            .await
            .map_err(|_| Error::Request)?;
        if bytes.last() != Some(&b'\n') {
            return Err(Error::Request);
        }
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Request)?;
        // No approvals, local tools or credentials can be requested through this bridge.
        if v.get("method").is_some() && v.get("id").is_some() {
            let tool = v["method"].as_str().is_some_and(|m| m.starts_with("item/"));
            return Err(if tool { Error::Tool } else { Error::Access });
        }
        Ok(v)
    }
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        self.serial += 1;
        self.write(json!({"method":method,"id":self.serial,"params":params}))
            .await?;
        loop {
            let mut msg = self.read().await?;
            if msg["id"] == self.serial {
                if !msg["error"].is_null() || msg.get("result").is_none() {
                    return Err(Error::Request);
                }
                return Ok(msg["result"].take());
            }
        }
    }
    async fn verify(&mut self) -> Result<(), Error> {
        let v = self
            .call("account/read", json!({"refreshToken":false}))
            .await?;
        if v["account"]["type"] != "chatgpt" {
            return Err(Error::SignIn);
        }
        Ok(())
    }
    async fn list(&mut self) -> Result<Vec<String>, Error> {
        let mut cursor = Value::Null;
        let mut ids = vec![];
        for _ in 0..32 {
            let page = self
                .call(
                    "model/list",
                    json!({"limit":100,"cursor":cursor,"includeHidden":false}),
                )
                .await?;
            append_models(&mut ids, &page)?;
            if page["nextCursor"].is_null() {
                return if ids.is_empty() {
                    Err(Error::Model)
                } else {
                    Ok(ids)
                };
            }
            if !page["nextCursor"].is_string() || page["nextCursor"] == cursor {
                return Err(Error::Request);
            }
            cursor = page["nextCursor"].clone();
        }
        Err(Error::Request)
    }
    async fn limits(&mut self) -> Report {
        let v = self
            .call("account/rateLimits/read", Value::Null)
            .await
            .unwrap_or_default();
        limits(&v)
    }
}

fn append_models(ids: &mut Vec<String>, page: &Value) -> Result<(), Error> {
    for entry in page["data"].as_array().ok_or(Error::Request)? {
        if entry["hidden"] == true {
            continue;
        }
        let Some(id) = entry["model"].as_str().filter(|m| super::valid_model_id(m)) else {
            continue;
        };
        if ids.iter().any(|s| s == id) {
            continue;
        }
        if ids.len() >= 4096 {
            return Err(Error::Request);
        }
        if entry["isDefault"] == true {
            ids.insert(0, id.into())
        } else {
            ids.push(id.into())
        }
    }
    Ok(())
}
fn limits(v: &Value) -> Report {
    let mut r = Report {
        updated: now(),
        ..Default::default()
    };
    let bucket = v["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&v["rateLimits"]);
    for k in ["primary", "secondary"] {
        let w = &bucket[k];
        if let Some(used) = w["usedPercent"]
            .as_f64()
            .filter(|n| (0.0..=100.).contains(n))
        {
            let duration = match w["windowDurationMins"].as_u64() {
                Some(n) if n > 0 && n % 1440 == 0 => format!("{}d", n / 1440),
                Some(n) if n > 0 && n % 60 == 0 => format!("{}h", n / 60),
                Some(n) if n > 0 => format!("{n}m"),
                _ => k.to_string(),
            };
            r.windows.push(Window {
                label: format!("Codex · {duration} (%)"),
                used: Some(used),
                remaining: Some(100. - used),
                reset: w["resetsAt"].as_i64().filter(|t| *t > 0),
                budget: true,
            });
        }
    }
    r
}
fn login_url(v: &Value) -> Result<reqwest::Url, Error> {
    let url = reqwest::Url::parse(v["authUrl"].as_str().ok_or(Error::SignIn)?)
        .map_err(|_| Error::SignIn)?;
    if v["type"] != "chatgpt"
        || url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("auth.openai.com" | "chatgpt.com" | "auth.chatgpt.com")
        )
        || url.port().is_some()
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err(Error::SignIn);
    }
    Ok(url)
}
pub(super) async fn login(id: Uuid) -> Result<(Vec<String>, Report), Error> {
    timeout(Duration::from_secs(300), async {
        let mut s = Server::open(id).await?;
        authenticate(&mut s, |url| async move {
            tokio::task::spawn_blocking(move || webbrowser::open(url.as_str()))
                .await
                .map_err(|_| Error::SignIn)?
                .map_err(|_| Error::SignIn)
        })
        .await
    })
    .await
    .map_err(|_| Error::SignIn)?
}
async fn authenticate<F: Future<Output = Result<(), Error>>>(
    s: &mut Server,
    open: impl FnOnce(reqwest::Url) -> F,
) -> Result<(Vec<String>, Report), Error> {
    let v = s
        .call("account/login/start", json!({"type":"chatgpt"}))
        .await?;
    let login_id = v["loginId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(Error::SignIn)?;
    let url = login_url(&v)?;
    open(url).await?;
    loop {
        let msg = s.read().await?;
        if msg["method"] == "account/login/completed" && msg["params"]["loginId"] == login_id {
            if msg["params"]["success"] != true {
                return Err(Error::SignIn);
            }
            break;
        }
    }
    s.verify().await?;
    Ok((s.list().await?, s.limits().await))
}
pub(super) async fn logout(id: Uuid) -> Result<(), Error> {
    timeout(TIME, async {
        Server::open(id)
            .await?
            .call("account/logout", Value::Null)
            .await
            .map(|_| ())
    })
    .await
    .map_err(|_| Error::Request)?
}
pub(super) async fn models(id: Uuid) -> Result<Vec<String>, Error> {
    timeout(TIME, async {
        let mut s = Server::open(id).await?;
        s.verify().await?;
        s.list().await
    })
    .await
    .map_err(|_| Error::Request)?
}
pub(super) async fn check(row: &Profile) -> Result<Report, Error> {
    timeout(TIME, async {
        let mut s = Server::open(row.id).await?;
        s.verify().await?;
        if !s.list().await?.contains(&row.model) {
            return Err(Error::Model);
        }
        Ok(s.limits().await)
    })
    .await
    .map_err(|_| Error::Request)?
}

const FORMAT: &str = "Operate only as the editor assistant. Never run commands, search, read files or use external tools. Input is the editor's JSON. Answer normally for text. For a proposed edit reply only with a JSON object (no fences) of the form {\"text\":\"short explanation\",\"calls\":[{\"tool\":\"function name\",\"arguments\":{}}]} using the supplied schemas. Proposals are inert until reviewed.";
fn answer(text: String, scene: &ProjectSnapshot, ctx: &Context) -> Result<Answer, Error> {
    if text.trim().is_empty() || text.len() > 65536 {
        return Err(Error::Proposal);
    }
    if !ctx.text_only && text.trim_start().starts_with('{') {
        let mut value = wire::decode(text.as_bytes())?;
        if value.get("calls").is_some() {
            let proposal = tools::accept(value["calls"].take(), scene, ctx)?;
            return Ok(Answer {
                text: value["text"].as_str().unwrap_or_default().into(),
                proposal: Some(proposal),
            });
        }
    }
    Ok(Answer {
        text,
        proposal: None,
    })
}

pub(super) async fn send(
    row: &Profile,
    prompt: &str,
    scene: &ProjectSnapshot,
    ctx: &Context,
    emit: impl FnMut(&str),
    report: &mut Report,
) -> Result<Answer, Error> {
    let account = Account {
        provider: Provider::Codex,
        model: row.model.clone(),
        endpoint: String::new(),
        key: String::new(),
    };
    let body = wire::chat_body(&account, prompt, scene, ctx)?;
    timeout(Duration::from_secs(300), async {
        let mut s = Server::open(row.id).await?;
        let text = run_turn(&mut s, &body, emit, report).await?;
        answer(text, scene, ctx)
    })
    .await
    .map_err(|_| Error::Request)?
}

async fn run_turn(
    s: &mut Server,
    body: &Value,
    mut emit: impl FnMut(&str),
    report: &mut Report,
) -> Result<String, Error> {
    s.verify().await?;
    let model = body["model"].as_str().ok_or(Error::Model)?;
    let system = body["messages"][0]["content"]
        .as_str()
        .ok_or(Error::Request)?;
    let instructions = if body["tools"].is_null() {
        system.to_owned()
    } else {
        format!("{system}\n{FORMAT}\n{}", body["tools"])
    };
    let params = json!({"model":model,"modelProvider":"openai","ephemeral":true,"approvalPolicy":"never","sandbox":"read-only","baseInstructions":instructions});
    let thread = s.call("thread/start", params).await?;
    let id = thread["thread"]["id"].as_str().ok_or(Error::Request)?;
    if thread["model"].as_str().is_some_and(|m| m != model) {
        return Err(Error::Model);
    }
    // The program answers `$name` in a message with the text of a skill that another program
    // keeps on this computer. The message is JSON, which can spell the sign differently.
    let content = body["messages"][1]["content"]
        .as_str()
        .ok_or(Error::Request)?
        .replace('$', "\\u0024");
    let input = json!([{"type":"text","text":content,"text_elements":[]}]);
    let turn = s
        .call(
            "turn/start",
            json!({"threadId":id,"model":model,"input":input}),
        )
        .await?;
    let tid = turn["turn"]["id"].as_str().ok_or(Error::Request)?;
    let mut text = String::new();
    let mut streamed = 0;
    loop {
        let msg = s.read().await?;
        let p = &msg["params"];
        if msg["method"] == "account/rateLimits/updated" {
            report.windows = limits(p).windows;
            report.updated = now();
            continue;
        }
        if p["threadId"] != id || (p["turnId"].is_string() && p["turnId"] != tid) {
            continue;
        }
        match msg["method"].as_str() {
            Some("item/started" | "item/completed") if !silent(&p["item"]) => {
                return Err(Error::Tool);
            }
            Some("item/agentMessage/delta") => {
                if let Some(delta) = p["delta"].as_str() {
                    streamed += delta.len();
                    if streamed > 65536 {
                        return Err(Error::Proposal);
                    }
                    emit(delta);
                }
            }
            Some("item/completed") if p["item"]["type"] == "agentMessage" => {
                text = p["item"]["text"].as_str().unwrap_or_default().into();
            }
            Some("thread/tokenUsage/updated") => {
                report.tokens = p["tokenUsage"]["last"]["totalTokens"].as_u64();
                report.updated = now();
            }
            Some("turn/completed") if p["turn"]["id"] == tid => {
                if p["turn"]["status"] == "completed" {
                    return Ok(text);
                }
                let info = &p["turn"]["error"]["codexErrorInfo"];
                if info == "contextWindowExceeded" {
                    return Err(Error::ContextFull);
                }
                if info == "usageLimitExceeded" || info.get("usageLimitExceeded").is_some() {
                    *report = s.limits().await;
                    return Err(Error::Quota);
                }
                return Err(Error::Request);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod guide_tests;
#[cfg(test)]
mod program_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_catalog_default_order_and_independent_real_windows() -> Result<(), Error> {
        let mut ids = vec![];
        append_models(
            &mut ids,
            &json!({"data":[{"model":"a"},{"model":"b","isDefault":true},{"model":"hidden","hidden":true},{"model":"a"}]}),
        )?;
        assert_eq!(ids, ["b", "a"]);
        let r = limits(
            &json!({"rateLimits":{"primary":{"usedPercent":10,"windowDurationMins":300},"secondary":{"usedPercent":100,"resetsAt":555}}}),
        );
        assert_eq!(r.windows[0].remaining, Some(90.));
        assert_eq!(r.reset(), Some(555));
        assert!(limits(&Value::Null).windows.is_empty());
        Ok(())
    }
    #[test]
    fn rejects_external_sign_in_redirects_and_disallowed_tool_calls() {
        for url in [
            "https://chatgpt.com.example.org",
            "http://auth.openai.com",
            "https://fake@chatgpt.com",
        ] {
            assert!(login_url(&json!({"authUrl":url,"type":"chatgpt"})).is_err());
        }
        let tools = json!({"calls":[{"tool":"meshy_generate","arguments":{"prompt":"box","playable":true}}]});
        let scene = ProjectSnapshot::default();
        assert!(answer(tools.to_string(), &scene, &Context::default()).is_err());
        let ctx = Context {
            meshy: true,
            ..Context::default()
        };
        assert!(matches!(
            answer(tools.to_string(), &scene, &ctx),
            Ok(Answer {
                proposal: Some(super::super::Proposal::Character { .. }),
                ..
            })
        ));
    }
}

#[test]
fn simulated_browser_login_and_chat_use_only_the_profile_model()
-> Result<(), Box<dyn std::error::Error>> {
    // When the CLI schema is available, check the actual wire requests against it.
    let schema = std::env::var_os("RENGINE_CODEX_SCHEMA")
        .map(std::fs::read)
        .transpose()?
        .map(|bytes| serde_json::from_slice::<Value>(&bytes))
        .transpose()?;
    let validator = schema.as_ref().map(jsonschema::validator_for).transpose()?;
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async{
        let (client,server)=tokio::io::duplex(65536);
        let (reader,writer)=tokio::io::split(client);
        let mut s=Server{_child:None,input:Box::new(writer),out:BufReader::new(Box::new(reader)),serial:0};
        let (read,mut write)=tokio::io::split(server);
        let mut lines=BufReader::new(read).lines();
        let fixture=tokio::spawn(async move{
            let mut methods=vec![];
            while let Ok(Some(line))=lines.next_line().await{
                let v:Value=serde_json::from_str(&line).map_err(|_|Error::Request)?;
                let method=v["method"].as_str().ok_or(Error::Request)?;
                if method!="initialized" && let Some(validator)=&validator{
                    assert!(validator.is_valid(&v),"invalid CLI request for {method}");
                }
                methods.push(method.to_owned());
                let params=&v["params"];
                let mut events=vec![];
                let response=match method{
                    "initialize"=>json!({}),
                    "initialized"=>continue,
                    "account/login/start"=>{
                        assert_eq!(params["type"],"chatgpt");
                        events.push(json!({"method":"account/login/completed","params":{"loginId":"different","success":false}}));
                        events.push(json!({"method":"account/login/completed","params":{"loginId":"mine","success":true}}));
                        json!({"type":"chatgpt","loginId":"mine","authUrl":"https://auth.openai.com/mock"})
                    }
                    "account/read"=>json!({"account":{"type":"chatgpt"}}),
                    "model/list" if params["cursor"].is_null()=>json!({"data":[{"model":"old"}],"nextCursor":"page2"}),
                    "model/list"=>json!({"data":[{"model":"new","isDefault":true}]}),
                    "account/rateLimits/read"=>json!({"rateLimits":{"primary":{"usedPercent":12}}}),
                    "thread/start"=>{
                        assert_eq!(params["sandbox"],"read-only");
                        assert_eq!(params["ephemeral"],true);
                        assert_eq!(params["model"],"new");
                        json!({"thread":{"id":"a"},"model":"new"})
                    }
                    "turn/start"=>{
                        assert_eq!(params["threadId"],"a");
                        assert_eq!(params["input"][0]["text"],"hello");
                        events.push(json!({"method":"item/agentMessage/delta","params":{"threadId":"a","turnId":"b","delta":"ok"}}));
                        events.push(json!({"method":"item/completed","params":{"threadId":"a","turnId":"b","item":{"type":"agentMessage","text":"ok"}}}));
                        events.push(json!({"method":"turn/completed","params":{"threadId":"a","turn":{"id":"b","status":"completed"}}}));
                        json!({"turn":{"id":"b"}})
                    }
                    _=>return Err(Error::Request)
                };
                events.insert(0,json!({"id":v["id"],"result":response}));
                for event in events{
                    write.write_all(format!("{event}\n").as_bytes()).await.map_err(|_|Error::Request)?;
                }
                if method=="turn/start"{break}
            }
            Ok(methods)
        });
        s.initialize().await?;
        let (ids,r)=authenticate(&mut s,|url|async move{
            assert_eq!(url.as_str(),"https://auth.openai.com/mock");
            Ok(())
        }).await?;
        assert_eq!(ids,["new","old"]);
        assert_eq!(r.windows[0].remaining,Some(88.));
        let mut parts=String::new();
        let body=json!({"model":ids[0],"messages":[{"content":"editor"},{"content":"hello"}]});
        let text=run_turn(&mut s,&body,|p|parts.push_str(p),&mut Report::default()).await?;
        assert_eq!(text,"ok");
        assert_eq!(parts,"ok");
        let methods=fixture.await??;
        assert_eq!(methods.iter().filter(|m|*m=="turn/start").count(),1);
        Ok(())
    })
}

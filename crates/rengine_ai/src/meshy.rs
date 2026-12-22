//! Meshy's hosted MCP server, accessed only from the initiating editor.
//!
//! Browser sign-in and the read-only balance check never start a model. Generation
//! consumes credits and downloading can consume quota. The UI must confirm each
//! of those actions separately. Dropping a future stops local work, but cannot
//! cancel a job that Meshy has already accepted.

mod mcp;
mod oauth;
mod tools;

use std::time::Duration;

use reqwest::{Client, Response, StatusCode, redirect::Policy};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

use self::tools::Tool;

const RESOURCE: &str = "https://mcp.meshy.ai/mcp";
const MAX_JSON: usize = 1024 * 1024;
const MAX_GLB: usize = 64 * 1024 * 1024;

// Prevent concurrent token rotation, sign-in and removal in this editor process.
tokio::task_local! { static EXPECTED: Uuid; }
/// Bind an entire remote job to its original local grant, including status polls.
pub async fn bound<T>(owner: Option<Uuid>, work: impl std::future::Future<Output = T>) -> T {
    if let Some(id) = owner {
        EXPECTED.scope(id, work).await
    } else {
        work.await
    }
}
static ACCOUNT: Mutex<()> = Mutex::const_new(());

/// Diagnostics contain only static messages. In particular, response text, OAuth
/// codes, local prompts and signed asset links must stay out of the error chain.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MeshyError {
    /// No local credential, or an expired or revoked grant.
    #[error("Sign in to Meshy to continue.")]
    SignIn,
    /// The protected store could not retrieve or persist an account.
    #[error("The system credential store is unavailable.")]
    Vault,
    /// The browser handshake could not be started.
    #[error("Could not open Meshy sign-in on this computer.")]
    Browser,
    /// A valid redirect was not received within the sign-in window.
    #[error("Meshy sign-in timed out. Please try again.")]
    Timeout,
    /// The user or provider declined the authorization request.
    #[error("Meshy did not authorize this connection.")]
    Denied,
    /// The local account is gone, but server-side revocation was not confirmed.
    #[error("Disconnected locally. Revoke REngine in Meshy Authorized Apps.")]
    Revoke,
    /// Networking failed or the service is unavailable.
    #[error("Meshy is unreachable. Check your connection and try again.")]
    Network,
    /// Server-side rate limiting.
    #[error("Meshy is busy. Wait before retrying.")]
    RateLimit,
    /// A local request parameter failed validation.
    #[error("Invalid Meshy prompt or model selection.")]
    Input,
    /// The server rejected the requested operation.
    #[error("Meshy declined the request. Check your plan, credits and download allowance.")]
    Rejected,
    /// The server returned an unrecognized, oversized or malformed reply.
    #[error("Could not verify the Meshy response.")]
    Protocol,
    /// The returned file did not meet download requirements.
    #[error("Expected a Meshy GLB file up to 64 MiB.")]
    Asset,
}

type Result<T> = std::result::Result<T, MeshyError>;

/// A remote preview's state. The running label contains sanitized progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Queued or generating.
    Running(String),
    /// Generation is complete. The plan still determines download eligibility.
    Ready,
    /// The provider reported a terminal failure or cancellation.
    Failed,
}

/// Open the system browser and verify a new account before saving its grant.
pub async fn connect() -> Result<String> {
    connect_owned().await.map(|v| v.1)
}
/// Return a non-secret local grant ID alongside the balance.
pub async fn connect_owned() -> Result<(Uuid, String)> {
    let _guard = ACCOUNT.lock().await;
    let client = http()?;
    let grant = oauth::authorize(&client).await?;
    let balance = mcp::Session::start(&client, &grant.access)
        .await?
        .call(Tool::Balance)
        .await?;
    let summary = tools::balance(&balance)?;
    grant.save().await?;
    Ok((grant.owner, summary))
}

/// Refresh the saved account when necessary and run a credit-free balance check.
pub async fn check() -> Result<String> {
    check_owned().await.map(|v| v.1)
}
/// Read balance and identity under the same account lock.
pub async fn check_owned() -> Result<(Uuid, String)> {
    let (owner, data) = owned(Tool::Balance).await?;
    Ok((owner, tools::balance(&data)?))
}

/// Remove the local credential and attempt to revoke access at Meshy.
pub async fn disconnect() -> Result<()> {
    let _guard = ACCOUNT.lock().await;
    oauth::disconnect().await
}

/// Request one untextured preview. Reuse the same UUID only for a retry of the
/// exact same approved request. The returned task handle is opaque and local.
pub async fn generate(prompt: &str, request_id: Uuid) -> Result<String> {
    let prompt = prompt.trim();
    if prompt.is_empty() || prompt.chars().count() > 600 || request_id.is_nil() {
        return Err(MeshyError::Input);
    }
    let result = call(Tool::Preview { prompt, request_id }).await?;
    tools::handle(&result).ok_or(MeshyError::Protocol)
}

/// Spend credits to texture a completed text preview. This is a separate
/// approval and task, with its own UUID for idempotent retries.
pub async fn refine(task: &str, request_id: Uuid) -> Result<String> {
    if request_id.is_nil() {
        return Err(MeshyError::Input);
    }
    let model = tools::Model::parse(task)?;
    let result = call(Tool::Refine { model, request_id }).await?;
    tools::handle(&result).ok_or(MeshyError::Protocol)
}

/// Request a biped rig on a completed textured model after credit approval.
pub async fn rig(task: &str, request_id: Uuid) -> Result<String> {
    if request_id.is_nil() {
        return Err(MeshyError::Input);
    }
    let model = tools::Model::parse(task)?;
    let result = call(Tool::Rig { model, request_id }).await?;
    tools::handle(&result).ok_or(MeshyError::Protocol)
}

/// Check a preview without starting a new one.
pub async fn status(task: &str) -> Result<Task> {
    let result = call(Tool::Status(tools::Model::parse(task)?)).await?;
    tools::status(&result)
}

/// Return a bounded first page of completed models as opaque handles and labels.
pub async fn list() -> Result<Vec<(String, String)>> {
    tools::models(&call(Tool::List).await?)
}

/// Request one GLB download and retrieve the signed file without any OAuth header.
/// The asset importer must validate geometry and references before using it.
pub async fn download(task: &str) -> Result<Vec<u8>> {
    let result = call(Tool::Download(tools::Model::parse(task)?)).await?;
    let url = tools::asset_url(&result)?;
    let response = http()?
        .get(url)
        .timeout(Duration::from_secs(90))
        .send()
        .await
        .map_err(|_| MeshyError::Network)?;
    let file = read_limited(success(response)?, MAX_GLB).await?;
    tools::check_glb(&file)?;
    Ok(file)
}

async fn call(tool: Tool<'_>) -> Result<Value> {
    owned(tool).await.map(|v| v.1)
}
async fn owned(tool: Tool<'_>) -> Result<(Uuid, Value)> {
    let _guard = ACCOUNT.lock().await;
    let client = http()?;
    let mut grant = oauth::Grant::load().await?;
    if grant.owner.is_nil() {
        grant.owner = Uuid::new_v4();
        grant.save().await?;
    }
    if EXPECTED.try_with(|id| *id != grant.owner).unwrap_or(false) {
        return Err(MeshyError::SignIn);
    }
    if grant.expiring() {
        grant.refresh(&client).await?;
    }
    // Retry only the handshake. A download may count toward the account quota.
    let session = match mcp::Session::start(&client, &grant.access).await {
        Err(MeshyError::SignIn) => {
            grant.refresh(&client).await?;
            mcp::Session::start(&client, &grant.access).await?
        }
        other => other?,
    };
    Ok((grant.owner, session.call(tool).await?))
}

fn http() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .retry(reqwest::retry::never())
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .user_agent(concat!("REngine/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| MeshyError::Network)
}

fn success(response: Response) -> Result<Response> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(MeshyError::SignIn),
        StatusCode::TOO_MANY_REQUESTS => Err(MeshyError::RateLimit),
        status if status.is_server_error() => Err(MeshyError::Network),
        _ => Err(MeshyError::Rejected),
    }
}

async fn read_limited(mut response: Response, max: usize) -> Result<Vec<u8>> {
    let too_large = if max == MAX_GLB {
        MeshyError::Asset
    } else {
        MeshyError::Protocol
    };
    if response
        .content_length()
        .is_some_and(|size| size > max as u64)
    {
        return Err(too_large);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| MeshyError::Network)? {
        if chunk.len() > max - bytes.len() {
            return Err(too_large);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

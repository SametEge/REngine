//! Personal text-model connections. All requests originate on the editing device.
//!
//! Run these futures on a Tokio worker. A proposal is inert until the author
//! reviews it. Credentials never cross the boundary into a proposal.

pub mod chat;
mod codex;
pub mod context;
mod guide;
mod http;
pub mod profiles;
pub mod reasoning;
mod stream;
mod tools;
pub(crate) mod vault;
mod wire;

#[cfg(test)]
mod tests;

use rengine_core::{EntityUid, OpBatch, ProjectSnapshot};
use thiserror::Error;
use zeroize::Zeroize;

/// Protocol and trusted origin for a single personal connection.
#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Provider {
    /// OpenAI Chat Completions.
    OpenAi,
    /// Anthropic Messages.
    Anthropic,
    /// Gemini through Google's OpenAI compatibility endpoint.
    Gemini,
    /// OpenRouter Chat Completions.
    OpenRouter,
    /// A user-managed Ollama instance.
    Ollama,
    /// A user-selected OpenAI-compatible server.
    Compatible,
    /// ChatGPT via the official Codex app server, with an isolated sign-in per profile.
    Codex,
}

/// HTTP providers supported by the API key form.
pub const ALL: [Provider; 6] = [
    Provider::OpenAi,
    Provider::Anthropic,
    Provider::Gemini,
    Provider::OpenRouter,
    Provider::Ollama,
    Provider::Compatible,
];

impl Provider {
    /// Human-readable provider name.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Gemini",
            Self::OpenRouter => "OpenRouter",
            Self::Ollama => "Ollama",
            Self::Compatible => "OpenAI-compatible",
            Self::Codex => "ChatGPT (Codex)",
        }
    }

    /// Editable starting point. The connection probe checks model availability.
    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-5.2",
            Self::Anthropic => "claude-sonnet-4-6",
            Self::Gemini => "gemini-helium",
            Self::OpenRouter => "openai/gpt-5-mini",
            Self::Ollama => "qwen3:8b",
            Self::Compatible | Self::Codex => "",
        }
    }

    /// API base URL, including the version prefix.
    pub fn default_endpoint(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Ollama => "http://127.0.0.1:11434/v1",
            Self::Compatible => "http://127.0.0.1:1234/v1",
            Self::Codex => "",
        }
    }
}

/// Check the model ID syntax used both for local preferences and the provider URL.
pub fn valid_model_id(model: &str) -> bool {
    (1..=160).contains(&model.len())
        && !model.split('/').any(|s| matches!(s, "" | "." | ".."))
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/+".contains(&b))
}

/// Local settings owned by the worker. Deliberately lacks Debug and Serialize.
pub struct Account {
    /// Determines the protocol and credential slot.
    pub provider: Provider,
    /// Exact model identifier from the provider.
    pub model: String,
    /// Full API base URL. Only local and compatible providers are configurable.
    pub endpoint: String,
    /// Personal API key. May be empty for a loopback service.
    pub key: String,
}

impl Drop for Account {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

/// An ordered scene edit or one separately reviewable asset request.
pub enum Proposal {
    /// Fully validated changes tied to the captured project revision.
    Scene(OpBatch),
    /// A request for a separately authorized Meshy preview.
    Meshy {
        /// Exact text for the approval dialog.
        prompt: String,
    },
    /// A humanoid with textures, rigging and player controls.
    Character {
        /// Appearance only. The editor supplies the pose requirements.
        prompt: String,
    },
    /// A constrained operation in REngine's dedicated Blender workspace.
    Blender {
        /// An allowlisted primitive name or `selected` for a selected mesh.
        shape: String,
        /// Output height in meters.
        height: f32,
        /// Fraction of the original triangles to retain.
        ratio: f32,
    },
}

/// Safe to display. Provider, vault and parser errors are intentionally erased.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    /// A model, endpoint or key failed local validation.
    #[error("Check the model, API base URL and key. Remote servers require HTTPS.")]
    Settings,
    /// The official app server could not be started.
    #[error("Install or update Codex CLI and restart REngine.")]
    CodexUnavailable,
    /// Sign-in never completed or this isolated account has expired.
    #[error("ChatGPT sign-in failed or expired. Sign in again with Codex.")]
    SignIn,
    /// No personal settings exist in this provider's slot.
    #[error("Connect this provider under AI Account first.")]
    Disconnected,
    /// The native store was locked, absent or returned invalid data.
    #[error("Could not access the operating system credential store.")]
    Vault,
    /// The provider declined access.
    #[error("Access denied. Check your API key and model permissions.")]
    Access,
    /// The requested model was unavailable.
    #[error("Model unavailable. Check the model ID and API base URL.")]
    Model,
    /// Confirmed billing, credit or budget rejection.
    #[error("Provider credit or spending limit reached. No automatic resubmission.")]
    Quota,
    /// Payment issue without proof of a depleted account.
    #[error("Billing issue. Check account balance and request cost.")]
    Billing,
    /// A temporary request or token rate limit.
    #[error("Temporary provider rate limit. Wait before retrying.")]
    Limit,
    /// Network, timeout and unexpected protocol failures.
    #[error("Request failed. Check the connection and provider tool support.")]
    Request,
    /// Local input plus the reserved response would exceed the model budget.
    #[error(
        "Context full. Shorten the draft, detach the scene or start another chat. Nothing sent."
    )]
    ContextFull,
    /// The prompt is empty or too long.
    #[error("Enter a request of 1 to 4096 characters.")]
    Prompt,
    /// The model did not return one complete, applicable tool proposal.
    #[error("Invalid or incomplete tool calls. Try a smaller edit or another tool-capable model.")]
    Proposal,
    /// The model called a tool that the skill in use may not use.
    #[error(
        "The reply used a tool that this skill may not use. Nothing changed. See its permissions under Skills."
    )]
    Permission,
    /// The local Codex program began something other than an answer.
    #[error("Codex tried to use a tool of its own. REngine stopped it. Nothing changed.")]
    Tool,
}

impl From<reqwest::Error> for Error {
    fn from(_: reqwest::Error) -> Self {
        Self::Request
    }
}

/// Fetch model identifiers before saving an API profile. Does not perform inference.
pub async fn discover(mut account: Account) -> Result<Vec<String>, Error> {
    // Endpoint validation also checks the model field, which is not part of this request.
    account.model = "catalog".into();
    http::models(&account).await
}

/// Verify a connection without generating content. Save only on success.
pub async fn connect(account: Account) -> Result<(), Error> {
    vault::connect(vault::Native, account).await
}

/// Recheck the stored settings and return the validated model identifier.
pub async fn check(provider: Provider) -> Result<String, Error> {
    let account = vault::load(vault::Native, provider).await?;
    http::probe(&account).await?;
    Ok(account.model.clone())
}

/// Remove a personal connection from the native credential store.
pub async fn disconnect(provider: Provider) -> Result<(), Error> {
    vault::disconnect(vault::Native, provider).await
}

/// Request and validate tools for the project state captured by the caller.
/// Dropping the future stops waiting for a provider response.
pub async fn propose(
    provider: Provider,
    prompt: &str,
    project: &ProjectSnapshot,
    selected: Option<EntityUid>,
) -> Result<Proposal, Error> {
    let account = vault::load(vault::Native, provider).await?;
    http::propose(&account, prompt, project, selected).await
}

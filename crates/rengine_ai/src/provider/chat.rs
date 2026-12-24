//! Personal chat data. Credentials and remote task handles stay outside this type.
pub use super::guide::{Guide, Used, shortlist};
use super::{Error, Proposal, Provider, http, tools, vault};
use rengine_core::{EntityUid, ProjectSnapshot};
use serde::{Deserialize, Serialize};

/// Display and context role of one conversation entry.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// A submitted prompt.
    User,
    /// A complete text response.
    Assistant,
    /// A reviewed skill step or a local result.
    Tool,
    /// A local diagnostic, never part of model context.
    Notice,
}

/// One bounded entry in the project transcript.
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    /// The connection that received this turn.
    pub provider: Provider,
    /// Which participant produced the entry.
    pub role: Role,
    /// Display name of model or action.
    pub title: String,
    /// Message text or expandable details.
    pub text: String,
    /// Object identities captured at the time of the turn.
    pub objects: Vec<(EntityUid, String)>,
    /// Skill whose instructions went out with this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<Used>,
}

/// Input attached to this message, resolved against a fresh project snapshot.
#[derive(Clone, Default)]
pub struct Context {
    /// Include the full bounded scene projection.
    pub scene: bool,
    /// Active selection, when shared.
    pub selected: Option<EntityUid>,
    /// Explicitly attached objects and assets.
    pub pins: Vec<EntityUid>,
    /// Additional local asset metadata, without file paths or bytes.
    pub assets: Vec<(EntityUid, usize, bool)>,
    /// Local compacted prefix, never a substitute for approval.
    pub summary: Option<super::context::Summary>,
    /// User-supplied context size for an unknown model.
    pub limit: Option<usize>,
    /// Explicit response token budget, subject to the active context limit.
    pub reply: Option<usize>,
    /// Provider-specific reasoning level, checked before sending.
    pub effort: super::reasoning::Effort,
    /// Omit tool definitions and accept only plain assistant replies.
    pub text_only: bool,
    /// Completed turns following the summary.
    pub history: Vec<Entry>,
    /// Whether the local author has connected Meshy.
    pub meshy: bool,
    /// Whether a local Blender installation was verified.
    pub blender: bool,
    /// Skill in use for this message.
    pub guide: Option<Guide>,
    /// Other installed skills the reply may recommend: name and description.
    pub catalog: Vec<(String, String)>,
}

impl Context {
    /// Whether this request offers a tool. A skill can only narrow the choice.
    pub(super) fn offers(&self, tool: &str) -> bool {
        let ready = match tool {
            "meshy_generate" => self.meshy,
            "blender_model" => self.blender,
            _ => true,
        };
        ready
            && self
                .guide
                .as_ref()
                .is_none_or(|guide| guide.tools.contains(&tool))
    }

    /// No tool is left to offer. Providers reject an empty list, so the chat answers in text.
    pub(super) fn plain(&self) -> bool {
        self.text_only || !tools::any(|name| self.offers(name))
    }
}

/// The text and optional validated operation returned in one turn.
pub struct Answer {
    /// Complete assistant text, possibly empty for a tool-only response.
    pub text: String,
    /// Inert until the editor stages it for review.
    pub proposal: Option<Proposal>,
}

/// Probe another model with an existing profile. This is a per-window override.
pub async fn check_model(provider: Provider, model: String) -> Result<String, Error> {
    let mut account = vault::load(vault::Native, provider).await?;
    account.model = model;
    http::probe(&account).await?;
    Ok(account.model.clone())
}

/// Stream plain text while holding back tool arguments until final validation.
pub async fn send(
    provider: Provider,
    model: String,
    prompt: &str,
    scene: &ProjectSnapshot,
    context: &Context,
    on_text: impl FnMut(&str),
) -> Result<Answer, Error> {
    let mut account = vault::load(vault::Native, provider).await?;
    account.model = model;
    http::chat(&account, prompt, scene, context, on_text).await
}

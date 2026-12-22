//! Local context accounting. No provider request or account quota is involved.
use super::{Error, Provider, chat::Context, wire};
use rengine_core::{EntityUid, ProjectSnapshot};
use serde::{Deserialize, Serialize};

/// Per-model request budget. Unknown endpoint limits can be specified locally.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    /// Maximum input plus reserved response.
    pub total: usize,
    /// Also sent as the output cap in the provider request.
    pub reply: usize,
    /// No published limit matched this exact provider and ID.
    pub custom: bool,
}

impl Window {
    /// Known direct model IDs only. Routed and local deployments may impose lower limits.
    pub fn for_model(provider: Provider, model: &str, configured: Option<usize>) -> Self {
        let known = super::reasoning::budget(provider, model);
        let total = known
            .or(configured)
            .unwrap_or(32_768)
            .clamp(1024, 2_000_000);
        Self {
            total,
            reply: (total / 5).min(8192),
            custom: known.is_none(),
        }
    }

    /// Override the response budget while leaving at least half the window for input.
    /// Passing None keeps the model's existing reserve.
    pub fn with_reply(mut self, reply: Option<usize>) -> Self {
        if let Some(reply) = reply {
            self.reply = reply.clamp(256, 8192).min(self.total / 2);
        }
        self
    }

    /// Maximum estimated input size.
    pub fn capacity(self) -> usize {
        self.total - self.reply
    }

    /// A percentage of the entire context, limited to leave the requested response space.
    pub fn max_percent(self) -> u8 {
        (self.capacity() * 100 / self.total).min(99) as u8
    }
}

/// Per-project preferences. Model overrides apply to one exact provider/model pair.
#[derive(Clone, Serialize, Deserialize)]
pub struct Preferences {
    /// Try a local fold before sending when the threshold is reached.
    pub automatic: bool,
    /// Requested percentage of the total window.
    pub percent: u8,
    /// Explicit limits for unrecognized model identifiers.
    pub limits: Vec<(Provider, String, usize)>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            automatic: true,
            percent: 80,
            limits: vec![],
        }
    }
}
impl Preferences {
    /// Optional custom limit for the selected model.
    pub fn limit(&self, provider: Provider, model: &str) -> Option<usize> {
        self.limits
            .iter()
            .find(|(p, m, _)| *p == provider && m == model)
            .map(|x| x.2)
    }
    /// Validated threshold in tokens.
    pub fn trigger(&self, window: Window) -> usize {
        window.total * usize::from(self.percent.clamp(1, window.max_percent())) / 100
    }
}

/// Estimated tokens for the actual serialized input components.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Usage {
    /// User, assistant and draft.
    pub messages: usize,
    /// System prompt.
    pub system: usize,
    /// Instructions for loaded skills.
    pub skills: usize,
    /// Only schemas actually offered in this request.
    pub schemas: usize,
    /// Number of loaded schemas.
    pub loaded: usize,
    /// Tool observations and review cards.
    pub results: usize,
    /// Live scene and conversation summary.
    pub project: usize,
}
impl Usage {
    /// Estimated input, excluding the reply buffer.
    pub fn used(self) -> usize {
        self.messages + self.system + self.skills + self.schemas + self.results + self.project
    }
}

/// Deterministic approximation for mixed JSON and multilingual text.
pub(super) fn tokens(text: &str) -> usize {
    text.len().div_ceil(3)
}

/// Project-local summary, independent of the preserved transcript.
#[derive(Clone, Serialize, Deserialize)]
pub struct Summary {
    /// Scope for both prior turns and model requests.
    pub provider: Provider,
    /// Number of non-notice entries for this provider in the summarized prefix.
    pub covered: usize,
    /// Extractive summary. Does not authorize calls.
    pub text: String,
    /// Historical IDs and names for fresh resolution against the current revision.
    pub objects: Vec<(EntityUid, String)>,
    /// Time of the successful local fold, in seconds since the Unix epoch.
    pub timestamp: u64,
    /// Whether the threshold triggered the fold.
    pub automatic: bool,
    /// Input space left when this summary was created.
    pub remaining: usize,
}

/// Measure a draft using the same projection and schemas as the next send.
pub fn estimate(
    provider: Provider,
    model: &str,
    draft: &str,
    project: &ProjectSnapshot,
    ctx: &Context,
) -> Result<Usage, Error> {
    wire::project_input(provider, model, draft, project, ctx).map(|(_, _, usage)| usage)
}

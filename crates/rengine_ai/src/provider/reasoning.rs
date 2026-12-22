//! Reasoning controls for the editor's direct Chat Completions and Messages endpoints.
//! A routed deployment may change capabilities even when it uses a familiar ID.

use super::Provider;
use serde::{Deserialize, Serialize};

/// User-facing effort. Auto leaves the provider's parameter unset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    /// Use the provider's default.
    #[default]
    Auto,
    /// Favor speed.
    Low,
    /// Balance speed and reasoning.
    Medium,
    /// Spend more time on hard tasks.
    High,
    /// Request extra reasoning on supported models.
    Ultra,
}

impl Effort {
    /// English label used in the model picker.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    pub(super) fn parameter(self, provider: Provider) -> Option<&'static str> {
        Some(match self {
            Self::Auto => return None,
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra if provider == Provider::Anthropic => "max",
            Self::Ultra => "xhigh",
        })
    }
}

#[derive(PartialEq)]
enum Tools {
    Available,
    AutoOnly,
    TextOnly,
}

struct Model {
    budget: usize,
    levels: &'static [Effort],
    tools: Tools,
}

// GPT-5.4 defaults to no reasoning. Later models may reason by default.
// See developers.openai.com/api/docs/guides/migrate-to-responses and
// platform.claude.com/docs/en/build-with-claude/effort for endpoint limits.
fn profile(provider: Provider, model: &str) -> Option<Model> {
    use Effort::*;
    use Tools::*;
    const FULL: &[Effort] = &[Auto, Low, Medium, High, Ultra];
    let (budget, levels, tools): (_, &'static [Effort], _) = match (provider, model) {
        (Provider::OpenAi, "gpt-4o" | "gpt-4o-mini") => (128_000, &[Auto], Available),
        (Provider::OpenAi, "gpt-5-mini" | "gpt-5-mini-2025-08-07") => (400_000, &[Auto], Available),
        (Provider::OpenAi, "gpt-5.1" | "gpt-5.1-2025-11-13") => {
            (400_000, &[Auto, Low, Medium, High], Available)
        }
        (Provider::OpenAi, "gpt-5.2" | "gpt-5.2-2025-12-11") => (400_000, FULL, Available),
        (Provider::OpenAi, "gpt-5.4" | "gpt-5.4-2026-03-05") => (1_050_000, FULL, AutoOnly),
        (
            Provider::OpenAi,
            "gpt-5.4-mini" | "gpt-5.4-mini-2026-03-17" | "gpt-5.4-nano" | "gpt-5.4-nano-2026-03-17",
        ) => (400_000, FULL, AutoOnly),
        (
            Provider::OpenAi,
            "gpt-5.5" | "gpt-5.5-2026-04-23" | "gpt-6-astra" | "gpt-6.1-sol" | "gpt-6.1-terra",
        ) => (1_050_000, FULL, TextOnly),
        // Keep the budget under the separate input ceiling, even with a small reply reserve.
        (Provider::OpenAi, "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.3-astra") => {
            (922_000, FULL, TextOnly)
        }
        (Provider::Anthropic, "claude-sonnet-4-6" | "claude-opus-4-6") => {
            (1_000_000, FULL, Available)
        }
        _ => return None,
    };
    Some(Model {
        budget,
        levels,
        tools,
    })
}

pub(super) fn budget(provider: Provider, model: &str) -> Option<usize> {
    profile(provider, model).map(|p| p.budget)
}

/// Known effort levels for this exact direct model, including the provider default.
pub fn supported(provider: Provider, model: &str) -> &'static [Effort] {
    profile(provider, model).map_or(&[Effort::Auto], |p| p.levels)
}

/// These models need Responses for tools at every level exposed here, including Auto.
pub fn text_only(provider: Provider, model: &str) -> bool {
    requires_text_only(provider, model, Effort::Auto)
}

/// Whether this effort and model must use a conversation without tools.
pub fn requires_text_only(provider: Provider, model: &str, effort: Effort) -> bool {
    profile(provider, model).is_some_and(|p| {
        p.tools == Tools::TextOnly || (p.tools == Tools::AutoOnly && effort != Effort::Auto)
    })
}

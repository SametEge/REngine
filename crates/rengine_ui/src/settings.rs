//! Local editor preferences. Credentials and connection endpoints belong to the account vault.

use rengine_ai::provider::{
    Provider,
    context::Window,
    reasoning::{self, Effort},
    valid_model_id,
};
use serde::{Deserialize, Serialize};

/// One editable copy of the user and project preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Preferences shared by all projects on this device.
    pub user: UserSettings,
    /// Defaults for the current project only.
    pub project: ProjectSettings,
}

/// Personal presentation and tool preferences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserSettings {
    /// Use Turkish for localized controls.
    pub turkish: bool,
    /// Increase contrast in the editor.
    pub high_contrast: bool,
    /// Enable keyboard shortcuts for undo and redo.
    pub shortcuts: bool,
    /// Use compact spacing for chat entries.
    pub compact_chat: bool,
    /// Offer the Meshy skill when connected.
    pub meshy: bool,
    /// Offer the Blender skill when available.
    pub blender: bool,
    /// Allow the assistant to propose tool calls. Approval is still separate.
    pub allow_tools: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            turkish: false,
            high_contrast: false,
            shortcuts: true,
            compact_chat: false,
            meshy: true,
            blender: true,
            allow_tools: true,
        }
    }
}

/// Local project defaults, independent of the scene and chat transcript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectSettings {
    /// Preferred provider. This does not authenticate a connection.
    pub provider: Provider,
    /// Exact model ID for the preferred provider.
    pub model: String,
    /// Requested reasoning level for this model.
    pub effort: Effort,
    /// Automatically compact long conversations.
    pub auto: bool,
    /// Threshold as a percentage of the model's total context window.
    pub percent: u8,
    /// Reserved response tokens. None uses the model's default budget.
    pub reply: Option<usize>,
    /// Show the viewport ground grid.
    pub grid: bool,
    /// Include the scene in chat by default.
    pub attach_scene: bool,
    /// Include the current selection in chat by default.
    pub follow_selection: bool,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        let provider = Provider::OpenAi;
        Self {
            provider,
            model: provider.default_model().into(),
            effort: Effort::Auto,
            auto: true,
            percent: 80,
            reply: None,
            grid: true,
            attach_scene: true,
            follow_selection: true,
        }
    }
}

/// Accept transport-safe model identifiers and reject common pasted API key prefixes.
pub fn safe_model_id(id: &str) -> bool {
    valid_model_id(id)
        && !id.split(['/', ':']).any(|part| {
            ["sk-", "AIza", "msy_", "hf_"]
                .iter()
                .any(|key| part.starts_with(key))
        })
}

impl Settings {
    /// Validate a draft against the preferred model's custom context limit, if any.
    pub fn validate(&self, limit: Option<usize>) -> Result<(), &'static str> {
        let p = &self.project;
        let tr = |en, tr| if self.user.turkish { tr } else { en };
        if !safe_model_id(&p.model) {
            return Err(tr(
                "Enter a valid model ID. Keep API keys in AI Account.",
                "Geçerli bir model kimliği girin. API anahtarlarını yapay zekâ hesabında saklayın.",
            ));
        }
        if !reasoning::supported(p.provider, &p.model).contains(&p.effort) {
            return Err(tr(
                "Select a reasoning level supported by this model.",
                "Bu modelin desteklediği bir düşünme düzeyi seçin.",
            ));
        }
        if self.user.allow_tools
            && !reasoning::text_only(p.provider, &p.model)
            && reasoning::requires_text_only(p.provider, &p.model, p.effort)
        {
            return Err(tr(
                "Choose Auto reasoning to use tools with this model.",
                "Bu modelle araç kullanmak için otomatik düşünmeyi seçin.",
            ));
        }
        let window = Window::for_model(p.provider, &p.model, limit).with_reply(p.reply);
        if p.reply.is_some_and(|n| n != window.reply) {
            return Err(tr(
                "Reserve 256 to 8192 tokens, up to half of the model window.",
                "Yanıt için bağlam penceresinin yarısını aşmadan 256 ile 8192 arasında token ayırın.",
            ));
        }
        if !(1..=window.max_percent()).contains(&p.percent) {
            return Err(tr(
                "Choose a compaction threshold that leaves space for the reply.",
                "Yanıta yer bırakacak bir sıkıştırma eşiği seçin.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_fields_keep_editor_defaults() -> Result<(), serde_json::Error> {
        let settings: Settings = serde_json::from_str(r#"{"user":{"shortcuts":false}}"#)?;
        assert!(!settings.user.shortcuts);
        assert!(settings.user.allow_tools && settings.user.meshy && settings.user.blender);
        assert_eq!(settings.project, ProjectSettings::default());
        assert_eq!(settings.validate(None), Ok(()));
        assert!(serde_json::from_str::<Settings>(r#"{"project":{"key":"test"}}"#).is_err());
        Ok(())
    }

    #[test]
    fn model_id_is_checked_before_persistence() {
        let mut settings = Settings::default();
        for id in [
            "",
            "a/../b",
            "bad id",
            "org/sk-example",
            "https://example.org",
        ] {
            settings.project.model = id.into();
            assert!(settings.validate(None).is_err());
        }
        settings.project.provider = Provider::Ollama;
        settings.project.model = "qwen3:8b".into();
        assert_eq!(settings.validate(None), Ok(()));
    }

    #[test]
    fn effort_must_match_the_model_and_tool_policy() {
        let mut settings = Settings::default();
        settings.project.model = "gpt-5.4".into();
        settings.project.effort = Effort::High;
        assert!(settings.validate(None).is_err());
        settings.user.allow_tools = false;
        assert_eq!(settings.validate(None), Ok(()));
        settings.project.provider = Provider::Compatible;
        assert!(settings.validate(None).is_err());
    }

    #[test]
    fn custom_window_reserves_the_entire_reply_before_compaction() {
        let mut settings = Settings::default();
        settings.project.provider = Provider::Compatible;
        settings.project.model = "local".into();
        settings.project.percent = 50;
        for n in [255, 513, 8193, usize::MAX] {
            settings.project.reply = Some(n);
            assert!(settings.validate(Some(1024)).is_err());
        }
        settings.project.reply = Some(512);
        assert_eq!(settings.validate(Some(1024)), Ok(()));
        settings.project.percent = 51;
        assert!(settings.validate(Some(1024)).is_err());
        settings.project.reply = Some(256);
        assert_eq!(settings.validate(Some(1024)), Ok(()));
        settings.project.percent = 0;
        assert!(settings.validate(Some(1024)).is_err());
    }
}

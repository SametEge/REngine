//! Apply local settings without authorizing requests or changing a running job.
use super::*;
use provider::reasoning::{self, Effort};
use rengine_ui::{Attachments, ChatChoice, Notice, Settings};

const PROJECT: &str = "pine-ridge";

pub(super) struct Share {
    pub(super) prompt: String,
    attachments: Attachments,
    target: (Provider, String),
    base: u64,
    selected: Option<EntityUid>,
    skill: Option<provider::chat::Used>,
}

impl Studio {
    fn key(&self) -> &str {
        if self.project_key.is_empty() {
            PROJECT
        } else {
            &self.project_key
        }
    }
    pub(super) fn load_preferences(&mut self) {
        let Some(root) = self.character_dir.as_deref().and_then(|d| d.parent()) else {
            return;
        };
        let (mut prefs, warning) = settings::load(root, self.key());
        if !root.join("settings/user.json").exists() && !root.join("chat/pine-ridge.json").exists()
        {
            prefs.user.turkish = crate::startup::turkish(self.locale.as_deref());
        }
        self.view.settings_warning = warning;
        let p = &mut prefs.project;
        if !settings::project_exists(root, self.key()) {
            p.auto = self.view.preferences.automatic;
            p.percent = self.view.preferences.percent;
        }
        let limit = self.view.preferences.limit(p.provider, &p.model);
        let window =
            provider::context::Window::for_model(p.provider, &p.model, limit).with_reply(p.reply);
        if p.reply.is_some_and(|n| n != window.reply)
            || !(1..=window.max_percent()).contains(&p.percent)
        {
            self.view.settings_warning =
                Some("Context defaults adjusted for the configured window.".into());
            if p.reply.is_some() {
                p.reply = Some(window.reply);
            }
            p.percent = p.percent.clamp(1, window.max_percent());
        }
        self.view.preferences.automatic = p.auto;
        self.view.preferences.percent = p.percent;
        self.view.settings = prefs;
        self.restore_choice();
    }

    pub(super) fn write_preferences(&mut self, prefs: &Settings) -> Result<()> {
        let Some(root) = self.character_dir.as_deref().and_then(|d| d.parent()) else {
            self.view.settings_warning = Some("Settings storage unavailable.".into());
            return Err(Failure::Context("Settings storage unavailable."));
        };
        if let Err(message) = settings::save(root, self.key(), prefs) {
            self.view.settings_warning = Some(message);
            return Err(Failure::Context(
                "Could not save local settings. Check file permissions.",
            ));
        }
        self.view.settings_warning = None;
        Ok(())
    }

    /// The project center offers this before the first project exists. Do not create
    /// project settings there, and keep the choice for this session if saving fails.
    pub(super) fn set_language(&mut self, turkish: bool) {
        self.view.settings.user.turkish = turkish;
        let saved = self
            .character_dir
            .as_deref()
            .and_then(|d| d.parent())
            .is_some_and(|root| settings::save_user(root, &self.view.settings.user).is_ok());
        self.view.settings_warning =
            (!saved).then(|| "Could not save local settings. Check file permissions.".into());
    }

    pub(super) fn restore_choice(&mut self) {
        let settings = &self.view.settings;
        if let Some(c) = &mut self.view.choice {
            if !rengine_ui::safe_model_id(&c.model) {
                self.view.choice = None;
            } else if !c.supports(c.effort, settings.user.allow_tools) {
                c.effort = Effort::Auto;
            }
        }
        self.view.active = None;
        let c = self.view.desired();
        self.view.active = self
            .verified
            .iter()
            .find(|(p, m)| *p == c.provider && *m == c.model)
            .cloned();
        if self
            .view
            .accounts
            .selected()
            .is_some_and(|p| p.provider != c.provider || p.model != c.model)
        {
            self.view.accounts.active = None;
            self.verified.clear();
            self.view.active = None;
            self.view.shared.clear();
        }
        self.view.connection_reason = if self.view.choice.is_some() {
            "Conversation override"
        } else {
            "Project default"
        }
        .into();
        self.conversation.cache = None;
    }

    pub(super) fn verified_model(&mut self, p: Provider, m: String) -> Result<()> {
        if !rengine_ui::safe_model_id(&m) {
            return Err(provider::Error::Settings.into());
        }
        if !self.verified.contains(&(p, m.clone())) {
            self.verified.push((p, m.clone()));
        }
        let prev = self.view.desired();
        let default = ChatChoice::from_project(&self.view.settings.project);
        if (prev.provider, &prev.model) != (p, &m) {
            self.view.choice = if (p, &m) == (default.provider, &default.model) {
                None
            } else {
                Some(ChatChoice {
                    provider: p,
                    model: m.clone(),
                    effort: Effort::Auto,
                })
            };
        }
        self.view.active = Some((p, m));
        self.save_chat();
        Ok(())
    }

    pub(super) fn select_effort(&mut self, effort: Effort) -> Result<()> {
        let mut choice = self.view.desired();
        if !choice.supports(effort, self.view.settings.user.allow_tools) {
            return Err(provider::Error::Settings.into());
        }
        choice.effort = effort;
        self.view.choice = Some(choice);
        self.save_chat();
        Ok(())
    }

    pub(super) fn check_skill(&self, request: &Request) -> Result<()> {
        let user = &self.view.settings.user;
        match request {
            Request::Generate(_)
            | Request::Refine
            | Request::Retry
            | Request::Download
            | Request::Track
            | Request::Import(_)
            | Request::Character(..)
            | Request::Library
                if !user.meshy =>
            {
                Err(Failure::Context("Meshy is disabled in Settings."))
            }
            Request::Blender(..) if !user.blender => {
                Err(Failure::Context("Blender is disabled in Settings."))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn check_proposal(&self, proposal: &Proposal) -> Result<()> {
        self.skills.check(proposal)?;
        let user = &self.view.settings.user;
        let choice = self.view.desired();
        if !user.allow_tools
            || reasoning::text_only(choice.provider, &choice.model)
            || matches!(
                proposal,
                Proposal::Character { .. } | Proposal::Meshy { .. }
            ) && !user.meshy
            || matches!(proposal, Proposal::Blender { .. }) && !user.blender
        {
            return Err(Failure::Context(
                "This tool is disabled for the current model or settings.",
            ));
        }
        Ok(())
    }
}

impl EditorSession {
    pub(super) fn apply_preferences(&mut self, settings: Settings) -> Result<()> {
        let s = &mut self.studio;
        let p = &settings.project;
        let limit = s.view.preferences.limit(p.provider, &p.model);
        settings.validate(limit).map_err(Failure::Context)?;
        s.write_preferences(&settings)?;
        if s.view.settings.project.grid != p.grid {
            self.grid = p.grid;
        }
        s.view.preferences.automatic = p.auto;
        s.view.preferences.percent = p.percent;
        s.view.settings = settings;
        s.restore_choice();
        s.save_chat();
        // The chat would grow over the scene for a message of its own.
        self.message = Some(Notice::info("Settings saved."));
        Ok(())
    }

    pub(super) fn review_share(
        &mut self,
        prompt: String,
        attachments: Attachments,
        target: (Provider, String),
    ) {
        let title = if self.studio.view.settings.user.turkish {
            "Proje verilerini paylaş?"
        } else {
            "Share project context?"
        };
        let (provider, model) = &target;
        let profile = self
            .studio
            .view
            .accounts
            .selected()
            .map(|p| format!("{} · {}", p.name, provider.label()))
            .unwrap_or_else(|| provider.label().into());
        let skill = self.studio.skills.plan(&prompt).ok().and_then(|p| p.0);
        let guide = crate::skills::label(skill.as_ref(), self.turkish());
        let detail = if self.studio.view.settings.user.turkish {
            format!(
                "{} / {model}\n\nBu projede iletiler, eklenen sahne ve nesne bilgileri, beceri metinleri, bu sağlayıcıya ait geçmiş ve araç sonuçları gönderilebilir. Diğer sağlayıcıların geçmişi yerel kalır. Onaylarsan bu mesaj hemen gönderilir ve kullanım ücreti doğabilir.{guide}",
                profile
            )
        } else {
            format!(
                "{} / {model}\n\nAllow messages, attached scene and object data, skill texts, this provider’s history and tool results for the current project during this session. Other providers’ history stays local. Approving sends this message now and may incur usage charges.{guide}",
                profile
            )
        };
        let pending = Share {
            prompt,
            attachments,
            target,
            base: self.project.revision(),
            selected: self.selected,
            skill,
        };
        self.studio.pending = Some(Pending::Share(pending));
        self.studio.view.review = Some(Review {
            title: title.into(),
            detail,
            confirm: if self.studio.view.settings.user.turkish {
                "İzin ver ve gönder"
            } else {
                "Allow and send"
            },
            preview: false,
        });
    }

    pub(super) fn approve_share(&mut self, share: Share) -> Result<()> {
        let s = &mut self.studio;
        if (self.room)
            .rebased(share.base, self.project.revision())
            .is_none()
            || share.selected != self.selected
            || s.view.active.as_ref() != Some(&share.target)
            || s.skills.plan(&share.prompt).ok().and_then(|p| p.0) != share.skill
        {
            s.unsent = Some(share.prompt);
            return Err(Failure::Stale);
        }
        s.view.shared.push(share.target.0);
        let result = self.ask(share.prompt.clone(), share.attachments);
        if result.is_err() {
            self.studio.unsent = Some(share.prompt);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = std::result::Result<(), Box<dyn std::error::Error>>;

    fn open(root: &std::path::Path) -> Result<EditorSession> {
        let mut e = EditorSession::starter()?;
        e.studio.character_dir = Some(root.join("characters"));
        e.studio.init_chat(PROJECT);
        e.studio.load_preferences();
        Ok(e)
    }

    #[test]
    fn language_choice_is_personal_and_survives_a_restart() -> Test {
        let temp = tempfile::tempdir()?;
        let mut e = open(temp.path())?;
        assert!(e.studio.view.settings.user.turkish, "first run");
        e.dispatch(Request::Language(false))?;
        assert!(!e.studio.view.settings.user.turkish);
        assert!(e.studio.view.settings_warning.is_none());
        // Project files would make the next start look like an old workspace.
        assert!(!temp.path().join("settings/projects").exists());
        drop(e);
        assert!(!open(temp.path())?.studio.view.settings.user.turkish);
        Ok(())
    }

    #[test]
    fn a_new_profile_starts_in_the_language_of_the_system() -> Test {
        let temp = tempfile::tempdir()?;
        let start = |locale: &str| -> Result<EditorSession> {
            let mut e = EditorSession::starter()?;
            e.studio.character_dir = Some(temp.path().join("characters"));
            e.studio.locale = Some(locale.into());
            e.studio.load_preferences();
            Ok(e)
        };
        assert!(start("tr-TR")?.studio.view.settings.user.turkish);
        let mut e = start("de-DE")?;
        assert!(!e.studio.view.settings.user.turkish);
        // The own choice counts from now on, also on a computer in another language.
        e.dispatch(Request::Language(true))?;
        assert!(start("en-US")?.studio.view.settings.user.turkish);
        Ok(())
    }

    #[test]
    fn reopen_project_restores_user_project_and_thread_separately() -> Test {
        let temp = tempfile::tempdir()?;
        let mut e = open(temp.path())?;
        let mut prefs = e.studio.view.settings.clone();
        prefs.project.model = "gpt-5.2".into();
        prefs.project.effort = Effort::Medium;
        prefs.project.percent = 27;
        prefs.project.auto = false;
        prefs.project.reply = Some(1024);
        prefs.project.grid = false;
        prefs.user.turkish = true;
        prefs.user.compact_chat = true;
        prefs.user.high_contrast = true;
        e.dispatch(Request::SaveSettings(prefs.clone()))?;
        assert!(!e.grid);
        // Said once below the scene. A line in the chat would take a third of the scene.
        let said = e.message.as_ref().map(|notice| notice.text.as_ref());
        assert_eq!(said, Some("Settings saved."));
        assert_eq!(e.studio.view.message, "");
        e.studio
            .verified_model(Provider::OpenAi, "gpt-5.2".into())?;
        e.studio.record_answer("Retain the door.".into());
        e.dispatch(Request::Effort(Effort::Ultra))?;
        e.studio.view.shared.push(Provider::OpenAi);
        drop(e);

        let mut e = open(temp.path())?;
        let v = &e.studio.view;
        assert_eq!(v.settings, prefs);
        assert!(v.active.is_none() && v.shared.is_empty());
        assert_eq!(v.desired().effort, Effort::Ultra);
        assert_eq!(v.preferences.percent, 27);
        assert!(!v.preferences.automatic);
        e.refresh_context("", &Attachments::default());
        assert_eq!(
            e.studio.view.meter.as_ref().ok_or("meter")?.window.reply,
            1024
        );
        e.dispatch(Request::Conversation(None))?;
        assert_eq!(e.studio.view.desired().effort, Effort::Medium);
        e.dispatch(Request::Conversation(Some(0)))?;
        assert_eq!(e.studio.view.desired().effort, Effort::Ultra);
        assert_eq!(e.studio.view.chat[0].text, "Retain the door.");
        e.dispatch(Request::FollowProject)?;
        assert_eq!(e.studio.view.desired().effort, Effort::Medium);
        e.dispatch(Request::SaveSettings(Settings::default()))?;
        drop(e);
        assert_eq!(open(temp.path())?.studio.view.settings, Settings::default());
        Ok(())
    }

    #[test]
    fn model_switch_keeps_turns_filters_effort_and_does_not_interrupt_work() -> Test {
        let mut e = EditorSession::starter()?;
        let p = Provider::OpenAi;
        for id in ["gpt-5.4-mini", "gpt-5.2"] {
            e.studio.verified_model(p, id.into())?;
        }
        e.studio.record_answer("Keep the supply crate.".into());
        let a = Attachments::default();
        e.dispatch(Request::Effort(Effort::Ultra))?;
        let first = e.prepare_context("first", &a, false)?;
        assert_eq!(first.effort, Effort::Ultra);
        e.dispatch(Request::SelectModel(p, "gpt-5.4-mini".into()))?;
        assert!(e.dispatch(Request::Effort(Effort::Ultra)).is_err());
        let next = e.prepare_context("second", &a, false)?;
        assert_eq!(next.effort, Effort::Auto);
        assert_eq!(next.history[0].text, "Keep the supply crate.");
        assert_eq!(e.studio.view.desired().model, "gpt-5.4-mini");
        e.dispatch(Request::SelectModel(p, "gpt-5.2".into()))?;
        e.dispatch(Request::Effort(Effort::Low))?;
        assert_eq!(e.prepare_context("third", &a, false)?.effort, Effort::Low);
        assert_eq!(first.effort, Effort::Ultra);

        e.studio.runtime = Some(tokio::runtime::Builder::new_current_thread().build()?);
        e.studio.launch("pending", std::future::pending())?;
        assert!(e.dispatch(Request::Effort(Effort::High)).is_err());
        assert!(
            e.dispatch(Request::SelectModel(p, "gpt-5.4-mini".into()))
                .is_err()
        );
        assert!(e.studio.job.is_some());
        assert_eq!(e.studio.view.desired().effort, Effort::Low);
        e.dispatch(Request::Cancel)?;
        Ok(())
    }

    #[test]
    fn new_destination_requires_consent_and_cancel_recovers_unsent_prompt() -> Test {
        let mut e = EditorSession::starter()?;
        let a = Attachments::default();
        e.studio
            .verified_model(Provider::OpenAi, "gpt-5.2".into())?;
        e.studio.record_answer("Keep private.".into());
        e.studio.view.shared.push(Provider::OpenAi);
        e.studio
            .verified_model(Provider::Anthropic, "claude-sonnet-4-6".into())?;
        e.dispatch(Request::Ask("First prompt".into(), a.clone()))?;
        assert!(matches!(e.studio.pending, Some(Pending::Share(_))));
        assert!(
            e.studio
                .view
                .review
                .as_ref()
                .ok_or("no review")?
                .detail
                .contains("Anthropic")
        );
        assert!(e.studio.job.is_none());
        assert_eq!(e.studio.view.chat.len(), 1);
        assert!(e.prepare_context("Second", &a, false)?.history.is_empty());
        e.dispatch(Request::Cancel)?;
        assert_eq!(e.studio.unsent.take().as_deref(), Some("First prompt"));
        assert_eq!(e.studio.view.shared, [Provider::OpenAi]);
        e.dispatch(Request::Ask("Review again".into(), a.clone()))?;
        e.selected = None;
        assert!(matches!(e.dispatch(Request::Accept), Err(Failure::Stale)));
        assert_eq!(e.studio.view.shared, [Provider::OpenAi]);
        e.dispatch(Request::RevokeShare(Provider::OpenAi))?;
        assert!(e.studio.view.shared.is_empty());
        e.dispatch(Request::Ask("Approved".into(), a))?;
        // No worker or external connection exists in this session.
        assert!(matches!(e.dispatch(Request::Accept), Err(Failure::Worker)));
        assert_eq!(e.studio.view.shared, [Provider::Anthropic]);
        assert_eq!(e.studio.unsent.as_deref(), Some("Approved"));
        assert_eq!(e.studio.view.chat[0].text, "Keep private.");
        Ok(())
    }

    #[test]
    fn disabled_tools_and_invalid_settings_are_blocked_before_io() -> Test {
        let temp = tempfile::tempdir()?;
        let mut e = open(temp.path())?;
        let mut prefs = Settings::default();
        prefs.user.meshy = false;
        prefs.user.blender = false;
        prefs.user.allow_tools = false;
        e.dispatch(Request::SaveSettings(prefs.clone()))?;
        assert!(e.dispatch(Request::Generate("crate".into())).is_err());
        assert!(
            e.dispatch(Request::Blender("crate".into(), 1., 1.))
                .is_err()
        );
        let ctx = e.prepare_context("question", &Attachments::default(), false)?;
        assert!(ctx.text_only && !ctx.meshy && !ctx.blender);
        assert!(e.studio.job.is_none() && e.studio.pending.is_none());
        let mut invalid = prefs.clone();
        invalid.project.model = "sk-test-fake".into();
        assert!(e.dispatch(Request::SaveSettings(invalid)).is_err());
        assert_eq!(open(temp.path())?.studio.view.settings, prefs);
        Ok(())
    }
}

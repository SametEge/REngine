//! Preflight only. Folding never launches a worker, accepts a proposal or touches a remote job.
use super::*;
use provider::{
    chat::{Context, Entry, Role},
    context::{Summary, Window, estimate},
};
use rengine_ui::{Attachments, Meter};
use std::time::{SystemTime, UNIX_EPOCH};

const RECENT: usize = 4;
const NO_GAIN: Failure = Failure::Context(
    "No smaller safe summary. Keep chatting or start another conversation. History unchanged.",
);
const BAD_COMMAND: Failure =
    Failure::Context("Use /compact or /autocompact [on|off|1-99%]. Commands run locally.");

#[derive(PartialEq)]
pub(super) struct Inputs {
    model: (Provider, String),
    revision: u64,
    selection: Option<EntityUid>,
    attachments: Attachments,
    draft: String,
    tools: (bool, bool),
    skills: u64,
}

// Use complete user turns and editor records. Shorten only narrative text from
// old replies. Keep decisions/constraints even if buried between paragraphs.
fn digest(entries: &[&Entry], provider: Provider, automatic: bool, tight: bool) -> Summary {
    use std::fmt::Write;
    let mut text = String::new();
    let mut objects = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        for (id, name) in &e.objects {
            objects.insert(*id, name.clone());
        }
        let label = match e.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::Tool => &e.title,
            Role::Notice => continue,
        };
        let _ = write!(text, "{} {label} ", i + 1);
        for (id, _) in &e.objects {
            let _ = write!(text, "[{}] ", serde_json::json!(id));
        }
        if e.role == Role::Assistant {
            let mut budget = if tight { 60 } else { 220 };
            for line in e.text.split_inclusive(['.', '!', '?', '\n']) {
                let lower = line.to_lowercase();
                let important = [
                    "decid",
                    "decision",
                    "chose",
                    "agreed",
                    "approv",
                    "must",
                    "require",
                    "never",
                    "do not",
                    "keep",
                    "checkpoint",
                    "step",
                    "asset",
                    "scene",
                    "karar",
                    "seç",
                    "onay",
                    "gerek",
                    "koru",
                    "yapma",
                    "silme",
                    "adım",
                    "sahne",
                    "devam",
                ]
                .iter()
                .any(|word| lower.contains(word))
                    || line.contains("://")
                    || line
                        .as_bytes()
                        .windows(36)
                        .any(|x| x[8] == b'-' && x[13] == b'-' && x[18] == b'-' && x[23] == b'-');
                if important || line.len() <= budget {
                    text.push_str(line);
                } else if budget > 0 {
                    text.extend(line.chars().take(budget));
                    text.push_str("… ");
                }
                budget = budget.saturating_sub(line.len());
            }
        } else {
            text.push_str(&e.text);
        }
        text.push('\n');
    }
    Summary {
        provider,
        covered: entries.len(),
        text,
        objects: objects.into_iter().collect(),
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        remaining: 0,
        automatic,
    }
}

impl EditorSession {
    fn context_model(&self) -> (Provider, String) {
        let c = self.studio.view.desired();
        (c.provider, c.model)
    }

    pub(super) fn payload(
        &self,
        attachments: &Attachments,
        provider: Provider,
        model: &str,
    ) -> Result<Context> {
        let view = &self.studio.view;
        let summary = view
            .summaries
            .iter()
            .find(|s| s.provider == provider)
            .cloned();
        let covered = summary.as_ref().map_or(0, |s| s.covered);
        let turns = view
            .chat
            .iter()
            .filter(|e| e.provider == provider && e.role != Role::Notice);
        if covered > turns.clone().count() {
            return Err(Failure::Context(
                "Summary and transcript disagree. Open a new conversation. Nothing sent.",
            ));
        }
        let history = turns.skip(covered).cloned().collect();
        let entities = self.project.entities();
        let assets = entities
            .iter()
            .filter_map(|(&id, item)| {
                let Shape::Mesh(mesh) = item.shape else {
                    return None;
                };
                let source = self
                    .project
                    .resources()
                    .get(&mesh)
                    .map_or(mesh, |r| r.source);
                let model = self.studio.models.get(&source)?;
                Some((id, model.triangles(), model.playable()))
            })
            .collect();
        Ok(Context {
            scene: attachments.scene,
            selected: self.selected.filter(|_| attachments.selection),
            pins: attachments
                .pins
                .iter()
                .filter(|id| entities.contains_key(id))
                .copied()
                .take(8)
                .collect(),
            assets,
            history,
            summary,
            limit: view.preferences.limit(provider, model),
            reply: view.settings.project.reply,
            effort: view.desired().effort,
            text_only: self.room.view_only()
                || !view.settings.user.allow_tools
                || provider::reasoning::text_only(provider, model),
            meshy: view.settings.user.meshy && view.meshy.is_some(),
            blender: view.settings.user.blender && view.blender.is_some(),
            guide: None,
            catalog: Vec::new(),
        })
    }

    /// Measure a request. Further texts of its skill stay behind if there is no room.
    fn fit_skill(
        &self,
        ctx: &mut Context,
        (p, model): (Provider, &str),
        request: &str,
    ) -> Result<provider::context::Usage> {
        let window = Window::for_model(p, model, ctx.limit).with_reply(ctx.reply);
        let usage = estimate(p, model, request, &self.project, ctx)?;
        let excess = usage.used().saturating_sub(window.capacity());
        let Some(guide) = ctx.guide.as_mut().filter(|_| excess > 0) else {
            return Ok(usage);
        };
        guide.fit(guide.tokens().saturating_sub(excess));
        Ok(estimate(p, model, request, &self.project, ctx)?)
    }

    pub(crate) fn refresh_context(&mut self, draft: &str, attachments: &Attachments) {
        let v = &self.studio.view;
        let key = Inputs {
            model: self.context_model(),
            revision: self.project.revision(),
            selection: self.selected,
            attachments: attachments.clone(),
            draft: draft.trim().to_owned(),
            tools: (v.meshy.is_some(), v.blender.is_some()),
            skills: self.studio.skills.stamp,
        };
        if self.studio.conversation.cache.as_ref() == Some(&key) {
            return;
        }
        let (p, model) = &key.model;
        let meter = self.payload(attachments, *p, model).and_then(|mut ctx| {
            let window = Window::for_model(*p, model, ctx.limit).with_reply(ctx.reply);
            let skills = &self.studio.skills;
            let request = skills.equip(&mut ctx, &key.draft, window, false)?;
            let usage = self.fit_skill(&mut ctx, (*p, model), request)?;
            Ok(Meter {
                provider: *p,
                model: model.clone(),
                window,
                usage,
            })
        });
        self.studio.view.meter = meter.ok();
        self.studio.conversation.cache = Some(key);
    }

    pub(super) fn set_policy(
        &mut self,
        auto: bool,
        percent: u8,
        limit: Option<usize>,
    ) -> Result<()> {
        let (p, m) = self.context_model();
        if limit.is_some_and(|n| !(1024..=2_000_000).contains(&n)) {
            return Err(BAD_COMMAND);
        }
        let window =
            Window::for_model(p, &m, limit).with_reply(self.studio.view.settings.project.reply);
        if !(1..=window.max_percent()).contains(&percent) {
            return Err(Failure::Context(
                "Threshold would consume the reply buffer. Check Context for the valid range.",
            ));
        }
        let mut config = self.studio.view.settings.clone();
        config.project.auto = auto;
        let default = &config.project;
        let default_limit = if p == default.provider && m == default.model {
            limit
        } else {
            self.studio
                .view
                .preferences
                .limit(default.provider, &default.model)
        };
        config.project.percent = percent.min(
            Window::for_model(default.provider, &default.model, default_limit)
                .with_reply(default.reply)
                .max_percent(),
        );
        config.validate(default_limit).map_err(Failure::Context)?;
        if self.studio.character_dir.is_some() {
            self.studio.write_preferences(&config)?;
        }
        self.studio.view.settings = config;
        let prefs = &mut self.studio.view.preferences;
        prefs.automatic = auto;
        prefs.percent = self.studio.view.settings.project.percent;
        if window.custom {
            prefs
                .limits
                .retain(|(other, id, _)| *other != p || *id != m);
            if let Some(n) = limit {
                prefs.limits.push((p, m, n));
            }
        }
        self.studio.view.message = format!(
            "Auto-compact {} · {}% · local only",
            if auto { "on" } else { "off" },
            prefs.percent
        );
        self.studio.save_chat();
        Ok(())
    }

    pub(super) fn context_command(
        &mut self,
        text: &str,
        attachments: &Attachments,
    ) -> Result<bool> {
        let mut words = text.split_whitespace();
        match words.next() {
            Some("/compact") => {
                if words.next().is_some() {
                    return Err(BAD_COMMAND);
                }
                self.compact_now("", attachments)?;
            }
            Some("/autocompact" | "/autocombact") => {
                let (p, m) = self.context_model();
                let prefs = &self.studio.view.preferences;
                let limit = prefs.limit(p, &m);
                let max = Window::for_model(p, &m, limit)
                    .with_reply(self.studio.view.settings.project.reply)
                    .max_percent();
                let mut percent = prefs.percent.clamp(1, max);
                let auto = match words.next() {
                    None => !prefs.automatic,
                    Some("on") => true,
                    Some("off") => false,
                    Some(n) => {
                        percent = n.trim_end_matches('%').parse().map_err(|_| BAD_COMMAND)?;
                        true
                    }
                };
                if words.next().is_some() {
                    return Err(BAD_COMMAND);
                }
                self.set_policy(auto, percent, limit)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn compact_now(&mut self, draft: &str, attachments: &Attachments) -> Result<()> {
        self.prepare_context(draft, attachments, true).map(|_| ())
    }

    pub(super) fn prepare_context(
        &mut self,
        draft: &str,
        attachments: &Attachments,
        manual: bool,
    ) -> Result<Context> {
        let (p, m) = self.context_model();
        let mut ctx = self.payload(attachments, p, &m)?;
        let window = Window::for_model(p, &m, ctx.limit).with_reply(ctx.reply);
        let skills = &self.studio.skills;
        let draft = skills.equip(&mut ctx, draft, window, !manual)?;
        let initial = estimate(p, &m, draft, &self.project, &ctx)?.used();
        let full = |ctx: &Context| {
            crate::skills::too_long(ctx, window)
                .map_or(provider::Error::ContextFull.into(), Failure::from)
        };
        let view = &self.studio.view;
        let trigger = view.preferences.trigger(window);
        let enough = ctx.history.len() > RECENT;
        if !manual && !(view.preferences.automatic && initial >= trigger && enough) {
            if self.fit_skill(&mut ctx, (p, &m), draft)?.used() > window.capacity() {
                return Err(full(&ctx));
            }
            return Ok(ctx);
        }
        if !enough {
            return Err(Failure::Context(
                "The four latest entries stay intact. No older turns to compact.",
            ));
        }
        let turns: Vec<_> = view
            .chat
            .iter()
            .filter(|e| e.provider == p && e.role != Role::Notice)
            .collect();
        let prefix = &turns[..turns.len() - RECENT];
        // A skill can fill the space of a short chat, and then a summary saves nothing. The
        // message still goes out as it is, if it fits.
        let whole = (!manual).then(|| ctx.clone());
        let recent = ctx.history.split_off(ctx.history.len() - RECENT);
        ctx.history = recent;
        for tight in [false, true] {
            let mut summary = digest(prefix, p, !manual, tight);
            ctx.summary = Some(summary.clone());
            let used = if tight {
                self.fit_skill(&mut ctx, (p, &m), draft)?.used()
            } else {
                estimate(p, &m, draft, &self.project, &ctx)?.used()
            };
            if used > window.capacity() || used >= initial {
                if !tight {
                    continue;
                }
                if let Some(mut whole) = whole
                    && self.fit_skill(&mut whole, (p, &m), draft)?.used() <= window.capacity()
                {
                    return Ok(whole);
                }
                if used > window.capacity() {
                    return Err(full(&ctx));
                }
                return Err(NO_GAIN);
            }
            summary.remaining = window.capacity() - used;
            let message = format!(
                "{} · {} earlier entries summarized locally · ~{} tokens available for input. Full history retained.",
                if manual { "Compact" } else { "Auto-compact" },
                summary.covered,
                summary.remaining
            );
            let studio = &mut self.studio;
            studio.view.summaries.retain(|s| s.provider != p);
            studio.view.summaries.push(summary.clone());
            ctx.summary = Some(summary);
            studio.view.message = message.clone();
            if studio.view.active.is_some() {
                studio.notice("Context", &message)
            } else {
                studio.save_chat()
            }
            return Ok(ctx);
        }
        Err(NO_GAIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_ui::Action;
    type Test = std::result::Result<(), Box<dyn std::error::Error>>;

    fn seed(n: usize) -> std::result::Result<EditorSession, Box<dyn std::error::Error>> {
        let mut e = EditorSession::starter()?;
        let gate = e.selected.ok_or("no selection")?;
        e.studio.view.settings.project.provider = Provider::Compatible;
        e.studio.view.settings.project.model = "local-test".into();
        e.studio
            .verified_model(Provider::Compatible, "local-test".into())?;
        let mut push = |role, title: &str, text: String, objects| {
            e.studio.view.chat.push(Entry {
                provider: Provider::Compatible,
                role,
                title: title.into(),
                text,
                objects,
                skill: None,
            })
        };
        push(
            Role::User,
            "You",
            "Kapıyı koru, yalnız rengini değiştir.".into(),
            vec![(gate, "Gate".into())],
        );
        push(
            Role::Tool,
            "Approved once",
            "Download approved once".into(),
            vec![],
        );
        push(
            Role::Tool,
            "Character checkpoint",
            "3/5 Rig · asset trail-bot.glb".into(),
            vec![],
        );
        for i in 0..n {
            push(Role::User, "You", format!("Constraint {i}"), vec![]);
            push(
                Role::Assistant,
                "Model",
                format!(
                    "{} Decision: keep the original handle {i}.",
                    "Background. ".repeat(68)
                ),
                vec![],
            );
        }
        e.selected = None;
        Ok(e)
    }

    fn detached() -> Attachments {
        Attachments {
            scene: false,
            selection: false,
            pins: vec![],
        }
    }

    #[test]
    fn long_chat_auto_compacts_and_continues_same_scene_without_replay() -> Test {
        let mut e = seed(62)?;
        let active = Attachments::default();
        let initial = e.project.clone();
        e.dispatch(Request::Ask("/autocombact 5%".into(), active.clone()))?;
        assert_eq!(e.studio.view.preferences.percent, 5);
        let prepared = e.prepare_context("Onu yeşil yap", &active, false)?;
        let memory = prepared.summary.ok_or("auto did not compact")?;
        assert!(memory.automatic && memory.remaining > 0);
        assert_eq!(memory.covered, 123);
        assert_eq!(prepared.history.len(), 4);
        assert_eq!(prepared.history[0].text, "Constraint 60");
        assert!(prepared.history[3].text.contains("handle 61."));
        for item in [
            "Kapıyı koru",
            "Constraint 0",
            "Decision: keep the original handle 0.",
            "Approved once",
            "3/5 Rig",
            "trail-bot.glb",
        ] {
            assert!(memory.text.contains(item), "{item}");
        }
        assert!(e.studio.job.is_none() && e.studio.pending.is_none());
        assert_eq!(
            e.studio.view.chat[0].text,
            "Kapıyı koru, yalnız rengini değiştir."
        );
        let entity = memory.objects[0].0;
        let base = e.project.revision();
        e.receive(Reply::Proposed(
            base,
            None,
            Proposal::Scene(OpBatch {
                batch_id: Uuid::new_v4(),
                base_revision: base,
                ops: vec![SceneOp::SetMaterial {
                    entity,
                    color: [0., 1., 0.],
                }],
            }),
        ))?;
        assert_eq!(e.project, initial);
        e.dispatch(Request::Accept)?;
        assert_eq!(e.project.entities()[&entity].color, [0., 1., 0.]);
        e.action(Action::Undo)?;
        assert_eq!(e.project.entities(), initial.entities());
        Ok(())
    }

    #[test]
    fn disabled_manual_restore_legacy_and_provider_scoping() -> Test {
        let mut e = seed(55)?;
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("chat");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("old.json"),
            serde_json::to_vec(&[&e.studio.view.chat])?,
        )?;
        e.studio.character_dir = Some(temp.path().join("characters"));
        e.studio.init_chat("old");
        let a = detached();
        e.dispatch(Request::Ask("/autocompact 1".into(), a.clone()))?;
        e.dispatch(Request::Ask("/autocombact off".into(), a.clone()))?;
        let uncompressed = e.prepare_context("new", &a, false)?;
        assert_eq!(uncompressed.history.len(), 113);
        assert!(uncompressed.summary.is_none());
        e.dispatch(Request::Ask("/compact".into(), a.clone()))?;
        assert!(!e.studio.view.summaries[0].automatic);
        e.dispatch(Request::Conversation(None))?;
        assert!(e.studio.view.summaries.is_empty());
        e.studio.init_chat("old");
        e.dispatch(Request::Conversation(Some(0)))?;
        assert!(!e.studio.view.preferences.automatic);
        let compact = e.prepare_context("continue", &a, false)?;
        assert_eq!(compact.history.len(), 4);
        assert!(compact.summary.is_some());
        assert_eq!(e.studio.view.chat.len(), 114);
        assert_eq!(e.studio.view.chat[0].objects.len(), 1);
        e.studio.view.active = Some((Provider::Anthropic, "claude-sonnet-4-6".into()));
        let isolated = e.prepare_context("continue", &a, false)?;
        assert!(isolated.history.is_empty() && isolated.summary.is_none());
        assert!(e.studio.job.is_none());
        Ok(())
    }

    #[test]
    fn failed_preflight_is_transactional_and_cannot_launch_a_job() -> Test {
        let mut e = seed(10)?;
        e.studio.view.shared.push(Provider::Compatible);
        let a = detached();
        e.dispatch(Request::Compact(String::new(), a.clone()))?;
        for i in 0..8 {
            e.studio
                .record_answer(format!("More {i} {}", "body ".repeat(200)));
        }
        let prev = serde_json::to_vec(&e.studio.view.summaries)?;
        let transcript = serde_json::to_vec(&e.studio.view.chat)?;
        e.set_policy(true, 5, Some(1024))?;
        assert!(matches!(
            e.dispatch(Request::Ask("try".into(), a.clone())),
            Err(Failure::Provider(provider::Error::ContextFull))
        ));
        assert!(
            e.dispatch(Request::Compact("try".into(), a.clone()))
                .is_err()
        );
        e.dispatch(Request::Ask("/autocompact off".into(), a.clone()))?;
        assert!(e.dispatch(Request::Ask("try".into(), a.clone())).is_err());
        assert!(
            e.dispatch(Request::Ask("/autocompact 81".into(), a))
                .is_err()
        );
        assert_eq!(serde_json::to_vec(&e.studio.view.chat)?, transcript);
        assert_eq!(serde_json::to_vec(&e.studio.view.summaries)?, prev);
        assert!(e.studio.job.is_none() && e.studio.pending.is_none());
        Ok(())
    }

    #[test]
    fn second_pass_keeps_decisions_when_first_summary_wont_fit() -> Test {
        let mut e = seed(30)?;
        let a = detached();
        let mut ctx = e.payload(&a, Provider::Compatible, "local-test")?;
        let refs = ctx.history[..ctx.history.len() - RECENT]
            .iter()
            .collect::<Vec<_>>();
        let loose = digest(&refs, Provider::Compatible, true, false);
        let tight = digest(&refs, Provider::Compatible, true, true);
        ctx.history = ctx.history.split_off(ctx.history.len() - RECENT);
        ctx.summary = Some(loose);
        let high = estimate(
            Provider::Compatible,
            "local-test",
            "continue",
            &e.project,
            &ctx,
        )?
        .used();
        ctx.summary = Some(tight.clone());
        let low = estimate(
            Provider::Compatible,
            "local-test",
            "continue",
            &e.project,
            &ctx,
        )?
        .used();
        assert!(low < high);
        let limit = (low + high) * 5 / 8;
        e.set_policy(true, 5, Some(limit))?;
        let prepared = e.prepare_context("continue", &a, false)?;
        assert_eq!(
            prepared.summary.ok_or("missing second pass")?.text,
            tight.text
        );
        assert!(tight.text.contains("Decision: keep the original handle 0."));
        assert!(e.studio.job.is_none());
        Ok(())
    }

    #[test]
    fn live_meter_follows_draft_selection_and_loaded_tools() -> Test {
        let mut e = seed(0)?;
        let a = detached();
        e.refresh_context("", &a);
        let first = e.studio.view.meter.as_ref().ok_or("no meter")?.usage;
        assert_eq!(first.loaded, 5);
        assert_eq!(first.skills, 0);
        e.studio.view.meshy = Some("connected".into());
        e.refresh_context(
            "Türkçe mesajı ".repeat(20).as_str(),
            &Attachments::default(),
        );
        let second = e.studio.view.meter.as_ref().ok_or("no meter")?.usage;
        assert!(second.messages > first.messages && second.project > first.project);
        assert_eq!(second.loaded, 6);
        assert!(second.schemas > first.schemas);
        assert!(second.results > 0 && second.skills > 0 && second.system > 0);
        Ok(())
    }
}

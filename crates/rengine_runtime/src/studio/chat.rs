//! Full project transcripts with a separate compacted prefix per provider. No account credentials or remote handles
//! are serialized. Only a provider's own recent entries are used on its next turn.
use super::*;
use provider::chat::{self, Entry, Role};
use provider::context::{Preferences, Summary};
use rengine_ui::Attachments;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc,
};
use tempfile::NamedTempFile;

// Reject oversized/corrupt files instead of trimming and overwriting old messages.
const MAX_BYTES: usize = 64 << 20;

#[derive(Serialize, Deserialize, Default)]
struct Thread {
    #[serde(default)]
    hold: Option<rengine_ui::accounts::Hold>,
    #[serde(default)]
    choice: Option<rengine_ui::ChatChoice>,
    /// Skill that guides this conversation, by name.
    #[serde(default)]
    skill: Option<String>,
    entries: Vec<Entry>,
    summaries: Vec<Summary>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Archive {
    Current {
        preferences: Preferences,
        threads: Vec<Thread>,
    },
    Legacy(Vec<Vec<Entry>>),
}

#[derive(Default)]
pub(super) struct Conversation {
    path: Option<PathBuf>,
    archived: Vec<Thread>,
    pub(super) receiver: Option<mpsc::Receiver<String>>,
    pub(super) cache: Option<super::context::Inputs>,
}

fn title(entries: &[Entry]) -> String {
    entries
        .iter()
        .find(|e| e.role == Role::User)
        .map(|e| {
            e.text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(58)
                .collect()
        })
        .unwrap_or_else(|| "Scene activity".into())
}

impl Studio {
    pub(super) fn init_chat(&mut self, project: &str) {
        self.project_key = project.into();
        self.conversation = Conversation::default();
        self.skills.active = None;
        self.view.chat.clear();
        self.view.choice = None;
        self.view.accounts.hold = None;
        self.view.shared.clear();
        self.view.summaries.clear();
        self.view.preferences = Preferences::default();
        self.view.meter = None;
        self.view.threads.clear();
        self.view.history_warning = false;
        let Some(parent) = self.character_dir.as_deref().and_then(|d| d.parent()) else {
            return;
        };
        let path = parent.join("chat").join(format!("{project}.json"));
        self.conversation.path = Some(path.clone());
        if !path.exists() {
            return;
        }
        let load = || -> std::io::Result<Archive> {
            let mut bytes = Vec::new();
            fs::File::open(&path)?
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > MAX_BYTES {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            Ok(serde_json::from_slice(&bytes)?)
        };
        let mut threads = match load() {
            Ok(Archive::Current {
                preferences,
                threads,
            }) => {
                self.view.preferences = preferences;
                threads
            }
            Ok(Archive::Legacy(rows)) => rows
                .into_iter()
                .map(|entries| Thread {
                    entries,
                    ..Default::default()
                })
                .collect(),
            Err(_) => {
                self.view.history_warning = true;
                self.conversation.path = None;
                return;
            }
        };
        if !threads.is_empty() {
            let active = threads.remove(0);
            self.view.accounts.hold = active.hold;
            self.view.choice = active.choice;
            self.skills.active = active.skill;
            self.view.chat = active.entries;
            self.view.summaries = active.summaries;
        }
        self.conversation.archived = threads;
        self.update_titles();
    }

    fn update_titles(&mut self) {
        self.view.threads = self
            .conversation
            .archived
            .iter()
            .map(|v| title(&v.entries))
            .collect();
    }

    pub(super) fn save_chat(&mut self) {
        self.conversation.cache = None;
        let Some(path) = self.conversation.path.clone() else {
            return;
        };
        let Some(dir) = path.parent() else { return };
        #[derive(Serialize)]
        struct Row<'a> {
            hold: &'a Option<rengine_ui::accounts::Hold>,
            choice: &'a Option<rengine_ui::ChatChoice>,
            #[serde(skip_serializing_if = "Option::is_none")]
            skill: Option<&'a str>,
            entries: &'a [Entry],
            summaries: &'a [Summary],
        }
        #[derive(Serialize)]
        struct Store<'a> {
            preferences: &'a Preferences,
            threads: Vec<Row<'a>>,
        }
        let active = Row {
            hold: &self.view.accounts.hold,
            choice: &self.view.choice,
            skill: self.skills.active.as_deref(),
            entries: &self.view.chat,
            summaries: &self.view.summaries,
        };
        let threads = std::iter::once(active)
            .chain(self.conversation.archived.iter().map(|t| Row {
                hold: &t.hold,
                choice: &t.choice,
                skill: t.skill.as_deref(),
                entries: &t.entries,
                summaries: &t.summaries,
            }))
            .collect();
        let save = || -> std::io::Result<()> {
            fs::create_dir_all(dir)?;
            let mut temp = NamedTempFile::new_in(dir)?;
            let mut writer = std::io::BufWriter::new(temp.as_file_mut());
            serde_json::to_writer(
                &mut writer,
                &Store {
                    preferences: &self.view.preferences,
                    threads,
                },
            )?;
            writer.flush()?;
            drop(writer);
            if temp.as_file().metadata()?.len() > MAX_BYTES as u64 {
                return Err(std::io::ErrorKind::FileTooLarge.into());
            }
            temp.persist(&path)?;
            Ok(())
        };
        self.view.history_warning = save().is_err();
    }

    pub(super) fn switch_conversation(&mut self, index: Option<usize>) -> Result<()> {
        let next = match index {
            Some(i) if i < self.conversation.archived.len() => self.conversation.archived.remove(i),
            Some(_) => return Err(Failure::Missing),
            None => Thread::default(),
        };
        let prev = Thread {
            hold: std::mem::replace(&mut self.view.accounts.hold, next.hold),
            choice: std::mem::replace(&mut self.view.choice, next.choice),
            skill: std::mem::replace(&mut self.skills.active, next.skill),
            entries: std::mem::replace(&mut self.view.chat, next.entries),
            summaries: std::mem::replace(&mut self.view.summaries, next.summaries),
        };
        if !prev.entries.is_empty() {
            self.conversation.archived.insert(0, prev);
        }
        self.restore_choice();
        self.restore_wait();
        self.view.message.clear();
        self.update_titles();
        self.save_chat();
        Ok(())
    }

    /// Choose the skill for the next messages of this conversation.
    pub(crate) fn set_skill(&mut self, name: Option<String>) {
        if self.skills.active != name {
            self.skills.active = name;
            self.save_chat();
        }
    }

    fn record(&mut self, role: Role, title: &str, text: &str, objects: Vec<(EntityUid, String)>) {
        self.record_with(role, title, text, objects, None);
    }

    fn record_with(
        &mut self,
        role: Role,
        title: &str,
        text: &str,
        objects: Vec<(EntityUid, String)>,
        skill: Option<chat::Used>,
    ) {
        let Some((provider, _)) = self.view.active else {
            return;
        };
        self.view.chat.push(Entry {
            provider,
            role,
            title: title.into(),
            text: text.into(),
            objects,
            skill,
        });
        self.save_chat();
    }

    pub(super) fn notice(&mut self, title: &str, text: &str) {
        self.record(Role::Notice, title, text, Vec::new());
    }
    pub(crate) fn record_tool(
        &mut self,
        title: &str,
        text: &str,
        objects: Vec<(EntityUid, String)>,
    ) {
        self.record(Role::Tool, title, text, objects);
    }
    pub(super) fn record_answer(&mut self, text: String) {
        if let Some((_, m)) = self.view.active.clone() {
            self.record(Role::Assistant, &m, &text, Vec::new());
        }
    }
}

impl EditorSession {
    pub(super) fn ask(&mut self, text: String, attachments: Attachments) -> Result<()> {
        if self.context_command(&text, &attachments)? {
            return Ok(());
        }
        if self.studio.view.accounts.hold.is_some() {
            self.studio.unsent = Some(text);
            return Err(Failure::Context(
                "Review the waiting message in Usage & accounts first.",
            ));
        }
        // The skill travels as data of its own, so the request goes without its name.
        let (skill, prompt) = self.studio.skills.plan(&text)?;
        if prompt.is_empty()
            && let Some(used) = skill
        {
            self.studio.view.message = format!(
                "The skill /{} is in use from the next message on.",
                used.name
            );
            self.studio.set_skill(Some(used.name));
            return Ok(());
        }
        let (provider, model) = self
            .studio
            .view
            .active
            .clone()
            .ok_or(provider::Error::Disconnected)?;
        if !self.studio.view.shared.contains(&provider) {
            self.review_share(text, attachments, (provider, model));
            return Ok(());
        }
        let context = self.prepare_context(&text, &attachments, false)?;
        let scene = self.project.clone();
        let selected = context.selected;
        let objects = selected
            .into_iter()
            .chain(
                context
                    .pins
                    .iter()
                    .copied()
                    .filter(|id| Some(*id) != selected),
            )
            .filter_map(|id| {
                scene
                    .entities()
                    .get(&id)
                    .map(|data| (id, data.name.clone()))
            })
            .collect();
        let s = &mut self.studio;
        let (tx, rx) = mpsc::channel();
        s.skills.sent(context.guide.as_ref());
        let profile = s.view.accounts.selected().cloned();
        let resumed = std::mem::take(&mut s.accounts.resuming);
        if let Some(row) = &profile
            && (row.provider != provider || row.model != model)
        {
            return Err(Failure::Stale);
        }
        #[cfg(test)]
        let fixture = s.accounts.fixture.clone();
        let checkpoint = attachments.clone();
        s.launch("Waiting for a response…", async move {
            if let Some(row) = profile {
                #[cfg(test)]
                if let Some(sender) = fixture {
                    sender.send((row.id, prompt)).map_err(|_| Failure::Worker)?;
                    return Ok(Reply::Answer(
                        scene.revision(),
                        selected,
                        chat::Answer {
                            text: "Fixture answer".into(),
                            proposal: None,
                        },
                    ));
                }
                let mut report = provider::profiles::Report::default();
                let mut result = row
                    .send(
                        &prompt,
                        &scene,
                        &context,
                        |part| {
                            let _ = tx.send(part.to_owned());
                        },
                        &mut report,
                    )
                    .await;
                if row.provider == Provider::OpenRouter
                    && matches!(
                        result,
                        Err(provider::Error::Billing | provider::Error::Quota)
                    )
                    && let Ok(fresh) = row.check().await
                    && fresh.spent()
                {
                    result = Err(provider::Error::Quota);
                    report = fresh;
                }
                return Ok(Reply::Measured(Box::new(super::accounts::Turn {
                    id: row.id,
                    base: scene.revision(),
                    selected,
                    attachments: checkpoint,
                    result,
                    report,
                    resumed,
                })));
            }
            let answer = chat::send(provider, model, &prompt, &scene, &context, |part| {
                let _ = tx.send(part.to_owned());
            })
            .await?;
            Ok(Reply::Answer(scene.revision(), selected, answer))
        })?;
        s.conversation.receiver = Some(rx);
        // A skill that was called by name stays for the conversation. A held message only
        // repeats what was decided before.
        if let Some(used) = &skill
            && s.skills.pinned.is_none()
        {
            s.skills.active = Some(used.name.clone());
        }
        s.record_with(
            Role::User,
            if attachments.scene {
                "You · Scene"
            } else {
                "You"
            },
            &text,
            objects,
            skill,
        );
        Ok(())
    }

    pub(super) fn changed_objects(&self, batch: &OpBatch) -> Vec<(EntityUid, String)> {
        let mut seen = std::collections::BTreeSet::new();
        batch
            .ops
            .iter()
            .filter_map(|op| {
                let id = match op {
                    SceneOp::SpawnEntity { entity, .. }
                    | SceneOp::SetMaterial { entity, .. }
                    | SceneOp::UpdateTransform { entity, .. } => *entity,
                    _ => return None,
                };
                let obj = self.project.entities().get(&id)?;
                seen.insert(id).then(|| (id, obj.name.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_restore_separate_transcripts_and_recent_chats()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let create = |project: &str| {
            let mut s = Studio::default();
            s.character_dir = Some(temp.path().join("characters"));
            s.view.settings.project.provider = Provider::Ollama;
            s.view.settings.project.model = "local".into();
            s.verified.push((Provider::Ollama, "local".into()));
            s.init_chat(project);
            s.restore_choice();
            s
        };
        let id = EntityUid::generate();
        let mut first = create("one");
        first.record(Role::User, "You", "Gate", vec![(id, "Gate".into())]);
        first.record_answer("Selected.".into());
        first.switch_conversation(None)?;
        first.record(Role::User, "You", "Next", vec![]);
        let mut restored = create("one");
        assert_eq!(restored.view.threads, ["Gate"]);
        assert_eq!(restored.view.chat[0].text, "Next");
        restored.switch_conversation(Some(0))?;
        assert_eq!(restored.view.chat[0].objects[0].0, id);
        assert_eq!(restored.view.chat[1].text, "Selected.");
        restored.init_chat("two");
        assert!(restored.view.chat.is_empty());
        assert!(restored.view.threads.is_empty());
        assert!(create("two").view.chat.is_empty());
        Ok(())
    }

    #[test]
    fn cancel_preserves_partial_text_but_drops_late_deltas()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut editor = EditorSession::starter()?;
        editor.studio.view.active = Some((Provider::Ollama, "local".into()));
        let (tx, rx) = mpsc::channel();
        editor.studio.conversation.receiver = Some(rx);
        tx.send("partial".into())?;
        editor.poll_studio();
        assert_eq!(editor.studio.view.stream, "partial");
        editor.request(Request::Cancel);
        assert!(editor.studio.view.stream.is_empty());
        assert!(tx.send("late".into()).is_err());
        assert!(matches!(editor.studio.view.chat[0].role, Role::Notice));
        Ok(())
    }
}

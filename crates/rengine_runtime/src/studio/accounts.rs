//! Profile metadata and a single-use chat continuation. Never replay a tool.
use super::*;
use provider::profiles::{Profile, Report, now};
use rengine_ui::{
    Attachments,
    accounts::{Command, Hold, valid_name},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};

const WAIT: Failure = Failure::Context("Waiting for an eligible profile. Open Usage & accounts.");
const STORAGE: Failure = Failure::Context(
    "Could not update local account metadata. Check storage or reopen the editor.",
);
#[derive(Default)]
pub(super) struct State {
    pub(super) resuming: bool,
    #[cfg(test)]
    pub(super) fixture: Option<std::sync::mpsc::Sender<(Uuid, String)>>,
    catalogs: BTreeMap<Uuid, oneshot::Receiver<Vec<String>>>,
    next_check: i64,
    checked: Option<Uuid>,
}
#[derive(Clone, Copy)]
pub(super) enum Intent {
    Select,
    Refresh,
    Backup(Uuid),
    Review(Uuid),
    Reset(Uuid),
}
pub(super) struct Checked {
    row: Profile,
    intent: Intent,
    result: std::result::Result<Report, provider::Error>,
    adding: bool,
}
pub(super) struct Turn {
    pub(super) id: Uuid,
    pub(super) base: u64,
    pub(super) selected: Option<EntityUid>,
    pub(super) attachments: Attachments,
    pub(super) result: std::result::Result<provider::chat::Answer, provider::Error>,
    pub(super) report: Report,
    pub(super) resumed: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    rows: Vec<Profile>,
    automatic: bool,
}
impl Book {
    fn read(dir: &std::path::Path) -> Result<Self> {
        let file = dir.join("profiles.json");
        if !file.try_exists().map_err(|_| STORAGE)? {
            return Ok(Self::default());
        }
        if file.metadata().map_err(|_| STORAGE)?.len() > 2_000_000 {
            return Err(STORAGE);
        }
        let book: Self =
            serde_json::from_slice(&fs::read(file).map_err(|_| STORAGE)?).map_err(|_| STORAGE)?;
        if book.rows.iter().enumerate().any(|(i, r)| {
            !valid_name(&r.name)
                || !rengine_ui::safe_model_id(&r.model)
                || r.id.is_nil()
                || book.rows[..i].iter().any(|x| x.id == r.id)
        }) {
            return Err(STORAGE);
        }
        Ok(book)
    }
    fn row(&mut self, id: Uuid) -> Result<&mut Profile> {
        self.rows
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(Failure::Missing)
    }
}
fn eligible(source: &Profile, target: &Profile) -> bool {
    // No account rotation within a service, via a proxy, or to an arbitrary origin.
    source.provider != target.provider
        && target.backup
        && matches!(
            target.provider,
            Provider::OpenAi | Provider::Anthropic | Provider::Gemini
        )
        && matches!(
            source.provider,
            Provider::OpenAi | Provider::OpenRouter | Provider::Anthropic | Provider::Gemini
        )
        && !target.report.spent()
        && target.report.rate_reset().is_none_or(|t| t <= now())
        && !matches!(target.state.as_str(), "Quota" | "Access denied" | "Billing")
}
fn status(error: &provider::Error) -> &'static str {
    match error {
        provider::Error::Quota => "Quota",
        provider::Error::Limit => "Rate limit",
        provider::Error::Access => "Access denied",
        provider::Error::ContextFull => "Context full",
        provider::Error::Billing => "Billing",
        _ => "Check failed",
    }
}
fn merge(row: &mut Profile, mut report: Report, state: &str, refresh: bool) {
    if report.updated > 0 {
        if refresh {
            report.tokens = row.report.tokens;
        }
        if matches!(row.provider, Provider::OpenRouter | Provider::Codex)
            && !refresh
            && report.windows.iter().all(|w| !w.budget)
        {
            // A generation response contains no key balance. Keep the time of the last balance check.
            row.report.tokens = report.tokens;
        } else {
            row.report = report;
        }
    }
    row.state = state.into();
}
impl Studio {
    fn dir(&self) -> Result<PathBuf> {
        self.character_dir
            .as_ref()
            .and_then(|d| d.parent())
            .map(|d| d.join("accounts"))
            .ok_or(STORAGE)
    }
    pub(super) fn save_mesh_task(&self) -> Result<()> {
        let Some(owner) = self.meshy_owner else {
            return Ok(());
        };
        let dir = self.dir()?;
        fs::create_dir_all(&dir).map_err(|_| STORAGE)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| STORAGE)?;
        serde_json::to_writer(&mut tmp, &(owner, &self.task, self.untextured))
            .map_err(|_| STORAGE)?;
        tmp.as_file().sync_all().map_err(|_| STORAGE)?;
        tmp.persist(dir.join(format!("meshy-{owner}.json")))
            .map_err(|_| STORAGE)?;
        Ok(())
    }
    pub(super) fn restore_mesh_task(&mut self, owner: Uuid) {
        let Ok(dir) = self.dir() else { return };
        let path = dir.join(format!("meshy-{owner}.json"));
        if !path.metadata().is_ok_and(|m| m.len() <= 16384) {
            return;
        }
        let Ok(bytes) = fs::read(path) else { return };
        if let Ok((id, Some(task), preview)) =
            serde_json::from_slice::<(Uuid, Option<String>, bool)>(&bytes)
            && id == owner
            && self.task.is_none()
        {
            self.task = Some(task);
            self.untextured = preview;
            self.view.resumable = true;
        }
    }
    fn adopt(&mut self, book: Book) {
        self.accounts
            .catalogs
            .retain(|id, _| book.rows.iter().any(|r| r.id == *id));
        self.view
            .accounts
            .catalogs
            .retain(|id, _| book.rows.iter().any(|r| r.id == *id));
        self.view.accounts.rows = book.rows;
        self.view.accounts.automatic = book.automatic;
        if self.view.accounts.active.is_some() && self.view.accounts.selected().is_none() {
            self.clear_profile();
        }
    }
    fn clear_profile(&mut self) {
        self.verified.clear();
        self.view.active = None;
        self.view.accounts.active = None;
        self.view.shared.clear();
    }
    pub(super) fn load_profiles(&mut self) {
        match self.dir().and_then(|dir| Book::read(&dir)) {
            Ok(book) => self.adopt(book),
            Err(e) => {
                self.view.error = true;
                self.view.message = e.to_string();
            }
        }
    }
    fn update(&mut self, change: impl FnOnce(&mut Book) -> Result<()>) -> Result<()> {
        let dir = self.dir()?;
        fs::create_dir_all(&dir).map_err(|_| STORAGE)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("edit.lock"))
            .map_err(|_| STORAGE)?;
        file.try_lock().map_err(|_| STORAGE)?;
        let mut book = Book::read(&dir)?;
        change(&mut book)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| STORAGE)?;
        tmp.write_all(&serde_json::to_vec(&book).map_err(|_| STORAGE)?)
            .map_err(|_| STORAGE)?;
        tmp.as_file().sync_all().map_err(|_| STORAGE)?;
        tmp.persist(dir.join("profiles.json"))
            .map_err(|_| STORAGE)?;
        self.adopt(book);
        Ok(())
    }
    fn row(&self, id: Uuid) -> Result<Profile> {
        self.view
            .accounts
            .rows
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or(Failure::Missing)
    }
    fn activate(&mut self, r: &Profile) -> Result<()> {
        if self.view.accounts.active != Some(r.id) {
            self.clear_profile();
        }
        self.view.accounts.active = Some(r.id);
        self.verified_model(r.provider, r.model.clone())?;
        self.view.connection_reason = format!("{} · {} / {}", r.name, r.provider.label(), r.model);
        self.view.message = self.view.connection_reason.clone();
        Ok(())
    }
    pub(super) fn fetch_models(&mut self, id: Uuid) {
        let (Some(runtime), Ok(row)) = (&self.runtime, self.row(id)) else {
            return;
        };
        if self.accounts.catalogs.contains_key(&id) {
            return;
        }
        let (tx, rx) = oneshot::channel();
        self.accounts.catalogs.insert(id, rx);
        self.view.accounts.catalogs.entry(id).or_default().loading = true;
        runtime.spawn(async move {
            let _ = tx.send(row.models().await.unwrap_or_default());
        });
    }
    fn store_models(&mut self, id: Uuid, mut ids: Vec<String>) {
        if !self.view.accounts.rows.iter().any(|p| p.id == id) {
            return;
        }
        ids.retain(|s| rengine_ui::safe_model_id(s));
        let cache = self.view.accounts.catalogs.entry(id).or_default();
        cache.loading = false;
        cache.failed = ids.is_empty();
        if !cache.failed {
            cache.ids = ids;
            cache.updated = now();
        }
    }
    pub(super) fn poll_models(&mut self) {
        let mut finished = vec![];
        self.accounts.catalogs.retain(|&id, rx| {
            let ids = match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return true,
                Ok(ids) => ids,
                Err(_) => vec![],
            };
            finished.push((id, ids));
            false
        });
        for (id, ids) in finished {
            self.store_models(id, ids)
        }
        if let Some(id) = self.view.accounts.active
            && !self.active()
            && self
                .view
                .accounts
                .catalogs
                .get(&id)
                .is_none_or(|c| !c.loading && !c.failed && now().saturating_sub(c.updated) >= 1800)
        {
            self.fetch_models(id)
        }
    }
    fn browser_login(&mut self, p: Provider, name: String) -> Result<()> {
        if !valid_name(&name)
            || self
                .view
                .accounts
                .rows
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&name))
        {
            return Err(Failure::Context("Choose a unique profile name."));
        }
        self.launch("Finish signing in in your browser…", async move {
            let (row, ids) = match p {
                Provider::Codex => Profile::sign_in(name).await?,
                Provider::OpenRouter => Profile::router(name).await?,
                _ => return Err(provider::Error::Settings.into()),
            };
            Ok(Reply::SignedIn(Box::new(row), ids))
        })
    }
    pub(super) fn add_profile(&mut self, name: String, account: provider::Account) -> Result<()> {
        if !valid_name(&name)
            || !rengine_ui::safe_model_id(&account.model)
            || self
                .view
                .accounts
                .rows
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&name))
        {
            return Err(Failure::Context(
                "Enter a unique profile name and a valid model ID.",
            ));
        }
        let row = Profile::new(name, account.provider, account.model.clone());
        self.launch("Testing profile…", async move {
            let row = row.add(account).await?;
            Ok(Reply::Profile(Box::new(Checked {
                result: Ok(row.report.clone()),
                row,
                intent: Intent::Select,
                adding: true,
            })))
        })
    }
    pub(super) fn original(&mut self, p: Provider) -> Result<()> {
        self.launch("Checking saved account…", async move {
            let model = provider::check(p).await?;
            let row = Profile::original(p, model);
            Ok(Reply::Profile(Box::new(Checked {
                result: row.check().await,
                row,
                intent: Intent::Select,
                adding: true,
            })))
        })
    }
    pub(super) fn forget_original(&mut self, p: Provider) -> Result<()> {
        let id = Profile::original(p, String::new()).id;
        self.launch("Removing original credential…", async move {
            provider::disconnect(p).await?;
            Ok(Reply::Removed(id))
        })
    }
    pub(super) fn remove_profile(&mut self, id: Uuid) -> Result<()> {
        self.update(|book| {
            book.rows.retain(|row| row.id != id);
            Ok(())
        })?;
        self.view.message = "Profile removed.".into();
        Ok(())
    }
    pub(super) fn use_saved(&mut self, p: Provider, m: String) -> Result<()> {
        let a = &self.view.accounts;
        let mut rows = a.rows.iter().filter(|r| r.provider == p);
        let mut row = if let Some(r) = a.selected().filter(|r| r.provider == p) {
            r.clone()
        } else if let Some(first) = rows.next() {
            if rows.next().is_some() {
                return Err(Failure::Context(
                    "Choose a profile in Usage & accounts first.",
                ));
            }
            first.clone()
        } else {
            Profile::original(p, m.clone())
        };
        row.model = m;
        self.probe(row, Intent::Select)
    }
    fn next_backup(&mut self, turn: Uuid, after: Option<Uuid>) -> Result<bool> {
        let Some(h) = self.view.accounts.hold.as_ref() else {
            return Ok(false);
        };
        if h.throttle || h.id != turn || !self.view.accounts.automatic || self.claimed(turn) {
            return Ok(false);
        }
        let source = self.row(h.source)?;
        let rows = &self.view.accounts.rows;
        let start = after
            .and_then(|id| rows.iter().position(|r| r.id == id))
            .map_or(0, |i| i + 1);
        if let Some(row) = rows[start..].iter().find(|r| eligible(&source, r)).cloned() {
            self.probe(row, Intent::Backup(turn))?;
            return Ok(true);
        }
        Ok(false)
    }
    fn probe(&mut self, row: Profile, intent: Intent) -> Result<()> {
        let adding = self.row(row.id).is_err();
        self.launch("Checking profile and usage…", async move {
            let result = row.check().await;
            Ok(Reply::Profile(Box::new(Checked {
                row,
                intent,
                result,
                adding,
            })))
        })
    }
    // A restored transcript can never authorize network spending by itself.
    fn permit_path(&self, id: Uuid) -> Result<PathBuf> {
        Ok(self.dir()?.join(format!("{id}.permit")))
    }
    fn permission(&self, h: &Hold) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(&(
            h.id,
            h.source,
            h.reset,
            h.throttle,
            &h.checkpoint,
            &h.model,
            &self.view.settings.project,
            self.view.settings.user.allow_tools,
            self.view.settings.user.meshy,
            self.view.settings.user.blender,
            self.view.desired().effort,
        ))
        .map_err(|_| STORAGE)?;
        let mut hash = Sha256::new_with_prefix(bytes);
        // More permissions for the skill need a fresh approval as well.
        if let Some(used) = self.view.chat.get(h.index).and_then(|e| e.skill.as_ref()) {
            hash.update(self.skills.tools(&used.name).join(" "));
        }
        Ok(hash.finalize().to_vec())
    }
    fn authorized(&self, h: &Hold) -> bool {
        let Ok(path) = self.permit_path(h.id) else {
            return false;
        };
        path.metadata().is_ok_and(|m| m.len() == 32)
            && fs::read(path)
                .ok()
                .zip(self.permission(h).ok())
                .is_some_and(|(actual, want)| actual == want)
    }
    fn allow_once(&mut self, on: bool) -> Result<()> {
        let h = self.view.accounts.hold.as_ref().ok_or(Failure::Missing)?;
        if h.reset.is_none() {
            return Err(WAIT);
        }
        let path = self.permit_path(h.id)?;
        if on {
            let mut tmp = tempfile::NamedTempFile::new_in(self.dir()?).map_err(|_| STORAGE)?;
            tmp.write_all(&self.permission(h)?).map_err(|_| STORAGE)?;
            tmp.as_file().sync_all().map_err(|_| STORAGE)?;
            tmp.persist(path).map_err(|_| STORAGE)?;
        } else if path.exists() {
            fs::remove_file(path).map_err(|_| STORAGE)?;
        }
        self.view
            .accounts
            .hold
            .as_mut()
            .ok_or(Failure::Missing)?
            .armed = on;
        self.save_chat();
        Ok(())
    }
    fn claim_path(&self, id: Uuid) -> Result<PathBuf> {
        Ok(self.dir()?.join(format!("{id}.used")))
    }
    fn claimed(&self, id: Uuid) -> bool {
        self.claim_path(id).is_ok_and(|file| file.exists())
    }
    fn claim(&self, id: Uuid) -> Result<()> {
        let path = self.claim_path(id)?;
        let file = fs::File::create_new(path).map_err(|_| Failure::Stale)?;
        file.sync_all().map_err(|_| STORAGE)
    }
    pub(super) fn restore_wait(&mut self) {
        if self
            .view
            .accounts
            .hold
            .as_ref()
            .is_some_and(|h| self.claimed(h.id))
        {
            self.view.accounts.hold = None;
        }
        self.accounts.next_check = 0;
    }
}

impl EditorSession {
    pub(super) fn profile_command(&mut self, cmd: Command) -> Result<()> {
        let s = &mut self.studio;
        match cmd {
            Command::Login(provider, name) => s.browser_login(provider, name),
            Command::Models(id) => {
                s.fetch_models(id);
                Ok(())
            }
            Command::ChooseModel(id, model) => {
                if !rengine_ui::safe_model_id(&model) {
                    return Err(provider::Error::Settings.into());
                }
                let mut row = s.row(id)?;
                row.model = model;
                s.probe(row, Intent::Select)
            }
            Command::Select(id) => s.probe(s.row(id)?, Intent::Select),
            Command::Disconnect => {
                if s.view.accounts.hold.as_ref().is_some_and(|hold| hold.armed) {
                    s.allow_once(false)?;
                }
                s.clear_profile();
                s.view.message = if s.view.settings.user.turkish {
                    "AI bağlantısı kesildi. Kayıtlı profil korundu."
                } else {
                    "AI disconnected. Saved profile retained."
                }
                .into();
                Ok(())
            }
            Command::Refresh(id) => s.probe(s.row(id)?, Intent::Refresh),
            Command::Remove(id) => {
                let row = s.row(id)?;
                s.launch("Removing saved profile…", async move {
                    row.forget().await?;
                    Ok(Reply::Removed(id))
                })
            }
            Command::Rename(id, name) => s.update(|b| {
                if !valid_name(&name)
                    || b.rows
                        .iter()
                        .any(|r| r.id != id && r.name.eq_ignore_ascii_case(&name))
                {
                    return Err(Failure::Context("Enter a unique profile name."));
                }
                b.row(id)?.name = name;
                Ok(())
            }),
            Command::Backup(id, on) => s.update(|b| {
                b.row(id)?.backup = on;
                Ok(())
            }),
            Command::Automatic(on) => s.update(|b| {
                b.automatic = on;
                Ok(())
            }),
            Command::Move(id, up) => s.update(|b| {
                let i = b
                    .rows
                    .iter()
                    .position(|r| r.id == id)
                    .ok_or(Failure::Missing)?;
                let j = if up {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(b.rows.len() - 1)
                };
                b.rows.swap(i, j);
                Ok(())
            }),
            Command::Dismiss => {
                let h = s.view.accounts.hold.as_ref().ok_or(Failure::Missing)?;
                if !s.claimed(h.id) {
                    s.claim(h.id)?;
                }
                s.view.accounts.hold = None;
                s.save_chat();
                s.view.message = "Wait canceled.".into();
                Ok(())
            }
            Command::Arm(on) => s.allow_once(on),
            Command::Resume => {
                let h = s.view.accounts.hold.as_ref().ok_or(Failure::Missing)?;
                let target = s.view.accounts.selected().ok_or(WAIT)?.clone();
                let original = s.row(h.source)?;
                if original.id != target.id && original.provider == target.provider {
                    return Err(WAIT);
                }
                s.probe(target, Intent::Review(h.id))
            }
        }
    }
    pub(super) fn signed_in(&mut self, row: Profile, ids: Vec<String>) -> Result<()> {
        let id = row.id;
        self.checked_profile(Checked {
            result: Ok(row.report.clone()),
            row,
            intent: Intent::Select,
            adding: true,
        })?;
        self.studio.store_models(id, ids);
        Ok(())
    }
    pub(super) fn checked_profile(&mut self, checked: Checked) -> Result<()> {
        let Checked {
            mut row,
            intent,
            result,
            adding,
        } = checked;
        let s = &mut self.studio;
        let id = row.id;
        let report = match result {
            Ok(v) => v,
            Err(err) => {
                if !adding {
                    s.update(|b| {
                        b.row(id)?.state = status(&err).into();
                        Ok(())
                    })?;
                }
                if err == provider::Error::Model
                    && !adding
                    && matches!(intent, Intent::Select | Intent::Refresh)
                {
                    s.fetch_models(id);
                    return Err(Failure::Context(
                        "Model unavailable. Open Models on this profile and choose another model.",
                    ));
                }
                if let Intent::Backup(turn) = intent
                    && s.next_backup(turn, Some(id))?
                {
                    return Ok(());
                }
                return Err(err.into());
            }
        };
        if !rengine_ui::safe_model_id(&row.model) {
            return Err(provider::Error::Settings.into());
        }
        let spent = report.spent();
        let limited = report.rate_reset().is_some_and(|t| t > now());
        let ready = if spent {
            "Quota"
        } else if limited {
            "Rate limit"
        } else {
            "Verified"
        };
        let positive = report
            .windows
            .iter()
            .any(|w| w.budget && w.remaining.is_some_and(|n| n > 0.));
        s.update(|b| {
            if adding && !b.rows.iter().any(|p| p.id == id) {
                b.rows.push(row.clone());
            }
            let r = b.row(id)?;
            if r.provider != row.provider {
                return Err(Failure::Stale);
            }
            if matches!(intent, Intent::Select) {
                r.model.clone_from(&row.model);
            } else if row.model != r.model {
                return Err(Failure::Stale);
            }
            merge(r, report, ready, true);
            Ok(())
        })?;
        row = s.row(id)?;
        match intent {
            Intent::Refresh => {
                s.fetch_models(id);
                s.view.message = format!("{} · {ready}", row.name);
                return Ok(());
            }
            Intent::Select => {
                if s.view.accounts.catalogs.get(&id).is_some_and(|c| c.failed) {
                    s.fetch_models(id);
                }
                return s.activate(&row);
            }
            _ => {}
        }
        let hold = s.view.accounts.hold.clone().ok_or(Failure::Stale)?;
        if spent || limited || s.claimed(hold.id) {
            if let Intent::Backup(turn) = intent
                && s.next_backup(turn, Some(id))?
            {
                return Ok(());
            }
            return Err(WAIT);
        }
        match intent {
            Intent::Backup(turn)
                if turn == hold.id
                    && s.view.accounts.automatic
                    && eligible(&s.row(hold.source)?, &row) =>
            {
                s.activate(&row)?;
                s.view.connection_reason = "Confirmed quota limit · approved backup".into();
                s.view.message = format!("{} · {}", row.name, s.view.connection_reason);
                self.review_resume(&hold, &row)
            }
            Intent::Review(turn) if turn == hold.id => self.review_resume(&hold, &row),
            Intent::Reset(turn)
                if turn == hold.id && id == hold.source && row.model == hold.model =>
            {
                if (!hold.throttle && !positive)
                    || hold.reset.is_none_or(|at| at > now())
                    || s.accounts.checked.take() != Some(turn)
                    || !s.authorized(&hold)
                {
                    return Err(WAIT);
                }
                fs::remove_file(s.permit_path(turn)?).map_err(|_| WAIT)?;
                s.activate(&row)?;
                self.resume_turn(turn, id)
            }
            _ => Err(Failure::Stale),
        }
    }
    fn review_resume(&mut self, h: &Hold, row: &Profile) -> Result<()> {
        let s = &mut self.studio;
        let entry = s.view.chat.get(h.index).ok_or(Failure::Stale)?;
        let prompt = &entry.text;
        let guide = crate::skills::label(entry.skill.as_ref(), s.view.settings.user.turkish);
        let intro = if s.view.settings.user.turkish {
            "Bu mesajı, seçilen sahne verilerini ve bu sağlayıcının geçmişini bir kez gönder. Ücret oluşabilir."
        } else {
            "Send this message, attached scene data and this provider’s history once. Usage charges may apply."
        };
        s.view.review = Some(Review {
            title: format!("{} · {} / {}", row.name, row.provider.label(), row.model),
            detail: format!("{intro}\n\n{prompt}{guide}"),
            preview: false,
            confirm: if s.view.settings.user.turkish {
                "Onayla ve sürdür"
            } else {
                "Approve and resume"
            },
        });
        s.pending = Some(Pending::Resume(h.id, row.id));
        Ok(())
    }
    fn checkpoint(&self, h: &Hold) -> Result<Vec<u8>> {
        let view = &self.studio.view;
        if h.index >= view.chat.len() {
            return Err(Failure::Stale);
        }
        let bytes = serde_json::to_vec(&(
            &self.project,
            self.selected.filter(|_| h.attachments.selection),
            &h.attachments,
            &view.chat[..=h.index],
            h.source,
            &h.model,
        ))
        .map_err(|_| STORAGE)?;
        Ok(Sha256::digest(bytes).to_vec())
    }
    pub(super) fn resume_turn(&mut self, id: Uuid, target: Uuid) -> Result<()> {
        let h = self
            .studio
            .view
            .accounts
            .hold
            .clone()
            .ok_or(Failure::Stale)?;
        let a = &self.studio.view.accounts;
        let row = a.selected().filter(|r| r.id == target).ok_or(WAIT)?.clone();
        let msg = self
            .studio
            .view
            .chat
            .get(h.index)
            .ok_or(Failure::Stale)?
            .clone();
        if id != h.id
            || msg.role != provider::chat::Role::User
            || self.checkpoint(&h)? != h.checkpoint
            || (target != h.source && row.provider == msg.provider)
            || self.studio.claimed(id)
        {
            return Err(Failure::Stale);
        }
        let s = &mut self.studio;
        // The rejected prompt already appears in the transcript. Avoid submitting it twice.
        let removed = s.view.chat.remove(h.index);
        s.skills.pinned = Some(msg.skill);
        if let Err(e) = self.prepare_context(&msg.text, &h.attachments, false) {
            self.studio.skills.pinned = None;
            self.studio.view.chat.insert(h.index, removed);
            self.studio.save_chat();
            return Err(e);
        }
        let s = &mut self.studio;
        if let Err(e) = s.claim(id) {
            s.skills.pinned = None;
            s.view.chat.insert(h.index, removed);
            return Err(e);
        }
        s.view.accounts.hold = None;
        let previous = std::mem::replace(&mut s.view.shared, vec![row.provider]);
        s.accounts.resuming = true;
        let result = self.ask(msg.text, h.attachments);
        let s = &mut self.studio;
        s.view.shared = previous;
        s.accounts.resuming = false;
        s.skills.pinned = None;
        if result.is_err() {
            s.view.chat.insert(h.index, removed);
            s.save_chat();
        }
        result
    }
    pub(super) fn check_clock(&mut self) {
        let s = &mut self.studio;
        if s.active()
            || self.play.is_some()
            || s.view.accounts.hold.is_none()
            || s.skills.settling()
            || now() < s.accounts.next_check
        {
            return;
        }
        s.restore_wait();
        s.accounts.next_check = now() + 1;
        let Some(h) = s.view.accounts.hold.as_mut() else {
            return;
        };
        if h.reset.is_none_or(|at| at > now()) || (h.checked && !h.armed) {
            return;
        }
        let send = h.armed;
        h.checked = true;
        h.armed = false;
        let (id, source) = (h.id, h.source);
        let snapshot = h.clone();
        s.save_chat();
        if !send {
            // A known reset grants permission to check availability only.
            if let Err(err) = s.row(source).and_then(|row| s.probe(row, Intent::Refresh)) {
                self.fail_request(err)
            }
            return;
        }
        if !s.authorized(&snapshot) {
            s.view.message = "Approval expired. Review the waiting message.".into();
            return;
        }
        s.accounts.checked = Some(id);
        if s.view.history_warning {
            return;
        }
        if let Err(err) = s
            .row(source)
            .and_then(|row| s.probe(row, Intent::Reset(id)))
        {
            self.fail_request(err);
        }
    }
    pub(super) fn measured_turn(&mut self, turn: Turn) -> Result<()> {
        let Turn {
            id,
            base,
            selected,
            attachments,
            result,
            report,
            resumed,
        } = turn;
        let state = result.as_ref().err().map(status).unwrap_or("Verified");
        let rate = matches!(result, Err(provider::Error::Limit));
        let quota = matches!(result, Err(provider::Error::Quota));
        let reset = if rate {
            report.rate_reset()
        } else {
            report.reset()
        };
        let s = &mut self.studio;
        let stored = s.update(|b| {
            merge(b.row(id)?, report, state, false);
            Ok(())
        });
        if let Ok(answer) = result {
            self.receive(Reply::Answer(base, selected, answer))?;
            if stored.is_err() {
                self.studio.view.message = STORAGE.to_string();
            }
            return Ok(());
        }
        stored?;
        if s.view.accounts.hold.is_some() {
            return Err(WAIT);
        }
        if resumed || !(rate || quota) {
            return Err(result.err().ok_or(Failure::Missing)?.into());
        }
        let mut hold = Hold {
            id: Uuid::new_v4(),
            source: id,
            model: s.row(id)?.model,
            index: s.view.chat.len().checked_sub(1).ok_or(Failure::Missing)?,
            attachments,
            checkpoint: vec![],
            reset,
            armed: false,
            checked: false,
            throttle: rate,
        };
        if (self.room).rebased(base, self.project.revision()).is_none()
            || selected != self.selected.filter(|_| hold.attachments.selection)
        {
            return Err(Failure::Stale);
        }
        hold.checkpoint = self.checkpoint(&hold)?;
        let s = &mut self.studio;
        let turn = hold.id;
        s.view.accounts.hold = Some(hold);
        s.save_chat();
        s.view.message = if rate {
            "Rate limit · waiting. Open Usage & accounts."
        } else {
            "Quota reached · waiting. Open Usage & accounts."
        }
        .into();
        if quota {
            s.next_backup(turn, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use provider::profiles::Window;
    type Test = std::result::Result<(), Box<dyn std::error::Error>>;
    fn editor(
        dir: &std::path::Path,
    ) -> std::result::Result<EditorSession, Box<dyn std::error::Error>> {
        let mut e = EditorSession::starter()?;
        let s = &mut e.studio;
        s.character_dir = Some(dir.join("characters"));
        s.init_chat("pine-ridge");
        s.load_preferences();
        s.load_profiles();
        s.restore_wait();
        // No block_on: worker futures cannot reach a keyring or network in these fixtures.
        s.runtime = Some(tokio::runtime::Builder::new_current_thread().build()?);
        Ok(e)
    }
    fn report(left: f64, reset: Option<i64>) -> Report {
        Report {
            updated: now(),
            windows: vec![Window {
                label: "Budget".into(),
                used: Some(10. - left),
                remaining: Some(left),
                reset,
                budget: true,
            }],
            ..Default::default()
        }
    }
    fn add(e: &mut EditorSession, p: Provider, name: &str) -> Result<Profile> {
        let row = Profile::new(name.into(), p, p.default_model().into());
        e.checked_profile(Checked {
            row: row.clone(),
            intent: Intent::Select,
            result: Ok(report(5., None)),
            adding: true,
        })?;
        Ok(row)
    }
    fn reject(e: &mut EditorSession, row: &Profile, reset: Option<i64>) -> Result<()> {
        e.studio.view.shared.push(row.provider);
        e.dispatch(Request::Ask(
            "Keep the door green.".into(),
            Attachments::default(),
        ))?;
        e.studio.stop_job();
        e.measured_turn(Turn {
            id: row.id,
            base: e.project.revision(),
            selected: e.selected,
            attachments: Attachments::default(),
            result: Err(provider::Error::Quota),
            report: report(0., reset),
            resumed: false,
        })
    }
    #[test]
    fn disconnect_revokes_resume_approval_but_keeps_the_saved_profile() -> Test {
        let dir = tempfile::tempdir()?;
        let mut e = editor(dir.path())?;
        let row = add(&mut e, Provider::Anthropic, "Claude")?;
        reject(&mut e, &row, Some(now() + 300))?;
        e.profile_command(Command::Arm(true))?;
        e.profile_command(Command::Disconnect)?;
        assert!(e.studio.view.active.is_none() && e.studio.view.shared.is_empty());
        assert!(e.studio.view.accounts.selected().is_none());
        let reopened = editor(dir.path())?;
        assert_eq!(reopened.studio.row(row.id)?.name, "Claude");
        let held = reopened.studio.view.accounts.hold.as_ref().ok_or("held")?;
        assert!(!held.armed && !reopened.studio.authorized(held));
        Ok(())
    }
    #[test]
    fn profile_catalog_refresh_is_isolated_and_never_replays_a_turn() -> Test {
        let dir = tempfile::tempdir()?;
        let mut e = editor(dir.path())?;
        let row = Profile::new("ChatGPT 1".into(), Provider::Codex, "dynamic".into());
        let id = row.id;
        e.signed_in(row, vec!["dynamic".into()])?;
        let a = &mut e.studio;
        a.poll_models();
        assert!(a.accounts.catalogs.is_empty());
        a.view
            .accounts
            .catalogs
            .get_mut(&id)
            .ok_or(Failure::Missing)?
            .updated -= 1801;
        a.poll_models();
        a.poll_models();
        assert_eq!(a.accounts.catalogs.len(), 1);
        assert!(!a.active());
        let second = add(&mut e, Provider::Anthropic, "Claude")?;
        let a = &mut e.studio;
        let (tx, rx) = oneshot::channel();
        a.accounts.catalogs.insert(id, rx);
        tx.send(vec!["future".into(), "sk-secret".into()])
            .map_err(|_| Failure::Worker)?;
        a.poll_models();
        assert_eq!(a.view.accounts.catalogs[&id].ids, ["future"]);
        assert_eq!(a.view.accounts.active, Some(second.id));
        a.store_models(id, vec![]);
        assert!(a.view.accounts.catalogs[&id].failed);
        assert_eq!(a.view.accounts.catalogs[&id].ids, ["future"]);
        a.remove_profile(id)?;
        a.store_models(id, vec!["late".into()]);
        assert!(!a.view.accounts.catalogs.contains_key(&id));
        assert!(a.view.chat.is_empty());
        Ok(())
    }
    #[test]
    fn two_windows_order_rename_and_select_without_cross_account_consent() -> Test {
        let d = tempfile::tempdir()?;
        let mut a = editor(d.path())?;
        let x = add(&mut a, Provider::OpenAi, "First")?;
        a.studio.view.shared.push(Provider::OpenAi);
        let mut b = editor(d.path())?;
        let y = add(&mut b, Provider::OpenAi, "Second")?;
        assert_ne!(x.id, y.id);
        a.profile_command(Command::Rename(x.id, "Studio".into()))?;
        b.profile_command(Command::Move(y.id, true))?;
        b.profile_command(Command::Backup(y.id, true))?;
        let c = editor(d.path())?;
        assert_eq!(c.studio.view.accounts.rows[0].id, y.id);
        assert_eq!(c.studio.view.accounts.rows[1].name, "Studio");
        assert!(!eligible(&x, &c.studio.row(y.id)?));
        assert_eq!(a.studio.view.accounts.active, Some(x.id));
        assert_eq!(b.studio.view.accounts.active, Some(y.id));
        a.checked_profile(Checked {
            row: y.clone(),
            intent: Intent::Select,
            result: Ok(Report::default()),
            adding: false,
        })?;
        assert!(a.studio.view.shared.is_empty());
        assert_eq!(a.studio.view.accounts.active, Some(y.id));
        a.dispatch(Request::Ask("Private".into(), Attachments::default()))?;
        assert!(matches!(a.studio.pending, Some(Pending::Share(_))));
        assert!(a.studio.job.is_none());
        let raw = fs::read_to_string(a.studio.dir()?.join("profiles.json"))?;
        assert!(!raw.contains("endpoint") && !raw.contains("Private") && !raw.contains("api_key"));
        Ok(())
    }
    #[test]
    fn unknown_reset_never_loops_and_cross_provider_requires_approval() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let y = add(&mut e, Provider::Anthropic, "Backup")?;
        let x = add(&mut e, Provider::OpenAi, "Primary")?;
        e.profile_command(Command::Backup(y.id, true))?;
        reject(&mut e, &x, None)?;
        assert!(e.profile_command(Command::Arm(true)).is_err());
        for _ in 0..8 {
            e.check_clock();
        }
        assert!(e.studio.job.is_none());
        let id = e.studio.view.accounts.hold.as_ref().ok_or("no wait")?.id;
        e.profile_command(Command::Automatic(true))?;
        e.checked_profile(Checked {
            row: y.clone(),
            intent: Intent::Backup(id),
            result: Ok(report(1., None)),
            adding: false,
        })?;
        assert!(matches!(e.studio.pending, Some(Pending::Resume(..))));
        assert!(e.studio.job.is_none() && e.studio.view.shared.is_empty());
        e.dispatch(Request::Accept)?;
        assert!(e.studio.job.is_some());
        assert!(!e.studio.view.shared.contains(&y.provider));
        assert!(e.dispatch(Request::Accept).is_err());
        assert!(e.studio.claimed(id));
        assert_eq!(e.studio.view.chat.len(), 1);
        Ok(())
    }
    #[test]
    fn reset_rechecks_and_claims_once_across_restart_and_duplicate_events() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let x = add(&mut e, Provider::OpenRouter, "Primary")?;
        reject(&mut e, &x, Some(now() - 1))?;
        e.profile_command(Command::Arm(true))?;
        drop(e);
        let mut a = editor(d.path())?;
        let mut b = editor(d.path())?;
        let id = a
            .studio
            .view
            .accounts
            .hold
            .as_ref()
            .ok_or("missing hold")?
            .id;
        a.check_clock();
        assert!(a.studio.job.is_some() && !a.studio.claimed(id));
        assert!(!a.studio.view.accounts.hold.as_ref().ok_or("waiting")?.armed);
        a.studio.stop_job();
        let verified = || Checked {
            row: x.clone(),
            intent: Intent::Reset(id),
            result: Ok(report(10., None)),
            adding: false,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        a.studio.accounts.fixture = Some(tx);
        a.checked_profile(verified())?;
        assert!(a.studio.job.is_some() && a.studio.claimed(id));
        assert_eq!(a.studio.view.chat.len(), 1);
        assert!(a.studio.view.accounts.hold.is_none());
        assert!(b.checked_profile(verified()).is_err());
        assert!(b.studio.job.is_none());
        a.studio
            .runtime
            .as_ref()
            .ok_or("runtime")?
            .block_on(tokio::task::yield_now());
        a.poll_studio();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            vec![(x.id, "Keep the door green.".into())]
        );
        assert_eq!(
            a.studio.view.chat.last().ok_or("answer")?.text,
            "Fixture answer"
        );
        assert!(a.checked_profile(verified()).is_err());
        assert!(a.studio.job.is_none());
        assert!(editor(d.path())?.studio.view.accounts.hold.is_none());
        Ok(())
    }
    #[test]
    fn changed_scene_or_failed_recheck_keeps_the_request_paused() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let x = add(&mut e, Provider::OpenRouter, "Primary")?;
        reject(&mut e, &x, Some(now() - 1))?;
        let id = e
            .studio
            .view
            .accounts
            .hold
            .as_ref()
            .ok_or("missing hold")?
            .id;
        e.profile_command(Command::Arm(true))?;
        e.check_clock();
        e.studio.stop_job();
        assert!(
            e.checked_profile(Checked {
                row: x.clone(),
                intent: Intent::Reset(id),
                result: Ok(Report::default()),
                adding: false
            })
            .is_err()
        );
        e.check_clock();
        assert!(e.studio.job.is_none() && !e.studio.claimed(id));
        e.selected = None;
        assert!(e.resume_turn(id, x.id).is_err());
        assert!(!e.studio.claimed(id));
        e.profile_command(Command::Dismiss)?;
        assert!(e.studio.view.accounts.hold.is_none());
        Ok(())
    }

    #[test]
    fn unarmed_known_reset_only_checks_once_and_never_sends() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let x = add(&mut e, Provider::OpenRouter, "Primary")?;
        reject(&mut e, &x, Some(now() - 1))?;
        e.check_clock();
        assert!(e.studio.job.is_some() && e.studio.accounts.checked.is_none());
        e.studio.stop_job();
        e.checked_profile(Checked {
            row: x,
            intent: Intent::Refresh,
            result: Ok(report(9., None)),
            adding: false,
        })?;
        let mut restored = editor(d.path())?;
        restored.check_clock();
        assert!(restored.studio.job.is_none());
        let h = restored.studio.view.accounts.hold.as_ref().ok_or("hold")?;
        assert!(h.checked && !h.armed && !restored.studio.claimed(h.id));
        Ok(())
    }

    #[test]
    fn phase_gate_rejects_unapproved_data_and_leaves_paid_meshy_work_inert() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let row = add(&mut e, Provider::OpenRouter, "Design")?;
        let owner = Uuid::new_v4();
        e.receive(Reply::Balance(owner, "fixture".into()))?;
        e.studio.task = Some("opaque-fixture-id".into());
        e.studio.untextured = true;
        e.studio.save_mesh_task()?;
        reject(&mut e, &row, Some(now() - 1))?;
        e.profile_command(Command::Arm(true))?;
        let mut second = editor(d.path())?;
        second.profile_command(Command::Arm(false))?;
        e.check_clock();
        assert!(e.studio.job.is_none());
        assert_eq!(e.studio.task.as_deref(), Some("opaque-fixture-id"));
        e.profile_command(Command::Dismiss)?;
        let other = add(&mut e, Provider::Anthropic, "Other")?;
        assert_eq!(e.studio.task.as_deref(), Some("opaque-fixture-id"));
        e.dispatch(Request::Ask("Test".into(), Attachments::default()))?;
        assert!(matches!(e.studio.pending, Some(Pending::Share(_))));
        e.dispatch(Request::Cancel)?;
        assert!(e.studio.job.is_none());
        assert!(!e.studio.view.shared.contains(&other.provider));
        second.receive(Reply::Balance(Uuid::new_v4(), "different".into()))?;
        assert!(second.studio.task.is_none());
        second.receive(Reply::Balance(owner, "fixture".into()))?;
        assert!(second.studio.view.resumable && second.studio.job.is_none());
        assert_eq!(second.studio.task.as_deref(), Some("opaque-fixture-id"));
        second.dispatch(Request::Generate("sample".into()))?;
        assert!(matches!(second.studio.pending, Some(Pending::Charge(..))));
        assert!(
            second
                .dispatch(Request::Profiles(Command::Select(row.id)))
                .is_err()
        );
        second.dispatch(Request::Cancel)?;
        assert!(second.studio.job.is_none() && !second.studio.view.retry);
        Ok(())
    }
    #[test]
    fn a_held_message_goes_out_with_its_own_skill_or_not_at_all() -> Test {
        use crate::skills::tests as skills;
        use rengine_ui::skills::Command as Skill;
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        e.load_skills("pine-ridge");
        let tools = "set_lighting delete_entity";
        let path = skills::write(d.path(), "dusk", "1.0", tools, "Lower the sun.")?;
        skills::add(&mut e, &path)?;
        let x = add(&mut e, Provider::OpenRouter, "Primary")?;
        e.studio.set_skill(Some("dusk".into()));
        reject(&mut e, &x, Some(now() - 1))?;
        let used = e.studio.view.chat[0].skill.clone().ok_or("no skill")?;
        e.profile_command(Command::Arm(true))?;
        let hold = e.studio.view.accounts.hold.clone().ok_or("no wait")?;
        assert!(e.studio.authorized(&hold));
        // The approval covers what the skill was allowed to do at that time.
        let allow = |on| Skill::Permit("dusk".into(), rengine_skills::Tool::Delete, on);
        e.skill_command(allow(false));
        // While a permission changes, the clock does not decide about the message.
        e.check_clock();
        assert!(
            e.studio
                .view
                .accounts
                .hold
                .as_ref()
                .is_some_and(|h| h.armed)
        );
        skills::settle(&mut e)?;
        assert!(!e.studio.authorized(&hold));

        // The chat has moved on without a skill, but the message was written with one.
        e.studio.set_skill(None);
        let (tx, rx) = std::sync::mpsc::channel();
        e.studio.accounts.fixture = Some(tx);
        e.resume_turn(hold.id, x.id)?;
        let runtime = e.studio.runtime.as_ref().ok_or("runtime")?;
        runtime.block_on(tokio::task::yield_now());
        e.poll_studio();
        assert_eq!(rx.try_recv()?.1, "Keep the door green.");
        assert_eq!(e.studio.view.chat[0].skill, Some(used));
        assert!(e.studio.skills.active.is_none() && e.studio.skills.pinned.is_none());

        // And the other way round: written without a skill, sent without one.
        reject(&mut e, &x, None)?;
        e.studio.set_skill(Some("dusk".into()));
        let id = e.studio.view.accounts.hold.as_ref().ok_or("no wait")?.id;
        e.resume_turn(id, x.id)?;
        e.studio.stop_job();
        assert!(e.studio.view.chat.last().ok_or("empty")?.skill.is_none());
        assert_eq!(e.studio.skills.active.as_deref(), Some("dusk"));

        // Another version is another message.
        reject(&mut e, &x, None)?;
        skills::write(d.path(), "dusk", "1.1", tools, "Raise the sun.")?;
        skills::add(&mut e, &path)?;
        let id = e.studio.view.accounts.hold.as_ref().ok_or("no wait")?.id;
        let count = e.studio.view.chat.len();
        let error = e.resume_turn(id, x.id).err().ok_or("it was sent")?;
        assert!(
            error
                .to_string()
                .starts_with("The skill /dusk changed after")
        );
        assert!(e.studio.job.is_none() && !e.studio.claimed(id));
        assert!(e.studio.skills.pinned.is_none());
        assert_eq!(e.studio.view.chat.len(), count);
        assert!(e.studio.view.accounts.hold.is_some());
        Ok(())
    }
    #[test]
    fn non_quota_errors_do_not_advance_to_another_profile() -> Test {
        let d = tempfile::tempdir()?;
        let mut e = editor(d.path())?;
        let backup = add(&mut e, Provider::Anthropic, "Backup")?;
        let x = add(&mut e, Provider::OpenAi, "Source")?;
        e.profile_command(Command::Automatic(true))?;
        e.profile_command(Command::Backup(backup.id, true))?;
        for error in [
            provider::Error::ContextFull,
            provider::Error::Access,
            provider::Error::Request,
            provider::Error::Billing,
        ] {
            let turn = Turn {
                id: x.id,
                base: e.project.revision(),
                selected: e.selected,
                attachments: Attachments::default(),
                result: Err(error),
                report: Report::default(),
                resumed: false,
            };
            assert!(e.measured_turn(turn).is_err());
            assert!(e.studio.job.is_none() && e.studio.view.accounts.hold.is_none());
            assert_eq!(e.studio.view.accounts.active, Some(x.id));
        }
        reject(&mut e, &x, None)?;
        assert!(e.studio.job.is_some());
        e.studio.stop_job();
        assert_eq!(e.studio.view.accounts.active, Some(x.id));
        Ok(())
    }
}

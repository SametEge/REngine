//! One durable character job per approved description. Only the current step
//! can be submitted. A known task is polled, never resubmitted.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[cfg(test)]
mod tests;

const POSE: &str = "Single full-body biped humanoid, upright relaxed A-pose, separated arms and legs, facing +Z, no base. ";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
enum Step {
    Geometry,
    Texture,
    Rig,
    Download,
    Bind,
    Preview,
    Applied,
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Build {
    #[serde(default)]
    owner: Option<Uuid>,
    id: Uuid,
    prompt: String,
    asset: EntityUid,
    entity: EntityUid,
    step: Step,
    request: Uuid,
    tracking: Option<String>,
    geometry: Option<String>,
    texture: Option<String>,
    rig: Option<String>,
    local: bool,
}

fn root() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|p| p.join("REngine/characters"))
}

fn save(dir: &Path, name: String, bytes: &[u8]) -> Result<()> {
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut tmp = NamedTempFile::new_in(dir)?;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join(name))?;
        Ok(())
    };
    write().map_err(|_| Failure::Storage)
}

fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| Failure::Storage)?;
    if bytes.len() > max {
        return Err(Failure::Storage);
    }
    Ok(bytes)
}

impl Build {
    fn new(prompt: String) -> Result<Self> {
        let prompt = prompt.trim();
        if prompt.is_empty() || prompt.chars().count() > 600 || prompt.chars().any(char::is_control)
        {
            return Err(Failure::Prompt);
        }
        // Keep the full appearance description on long requests. The final text
        // is always shown in the local credit review before transmission.
        let prompt = if prompt.chars().count() + POSE.len() <= 600 {
            format!("{POSE}{prompt}")
        } else {
            prompt.to_owned()
        };
        Ok(Self {
            owner: None,
            id: Uuid::new_v4(),
            asset: EntityUid::generate(),
            entity: EntityUid::generate(),
            prompt,
            step: Step::Geometry,
            request: Uuid::new_v4(),
            tracking: None,
            geometry: None,
            texture: None,
            rig: None,
            local: false,
        })
    }

    fn store(&self, dir: &Path) -> Result<()> {
        save(
            dir,
            format!("{}.json", self.id),
            &serde_json::to_vec(self).map_err(|_| Failure::Storage)?,
        )
    }

    fn load(dir: &Path, id: Uuid) -> Result<Self> {
        let data = read(&dir.join(format!("{id}.json")), 16384)?;
        let job: Self = serde_json::from_slice(&data).map_err(|_| Failure::Storage)?;
        if id != job.id
            || job.request.is_nil()
            || job.prompt.chars().count() > 600
            || job.prompt.chars().any(char::is_control)
        {
            return Err(Failure::Storage);
        }
        Ok(job)
    }

    fn file(&self) -> String {
        format!(
            "{}-{}.glb",
            self.id,
            if self.local { "textured" } else { "rigged" }
        )
    }

    fn input(&self) -> Result<&str> {
        match self.step {
            Step::Texture => &self.geometry,
            Step::Rig => &self.texture,
            Step::Download if self.local => &self.texture,
            Step::Download => &self.rig,
            _ => return Err(Failure::Missing),
        }
        .as_deref()
        .ok_or(Failure::Storage)
    }

    fn complete(&mut self, task: String) -> Result<()> {
        self.step = match self.step {
            Step::Geometry => {
                self.geometry = Some(task);
                Step::Texture
            }
            Step::Texture => {
                self.texture = Some(task);
                Step::Rig
            }
            Step::Rig => {
                self.rig = Some(task);
                Step::Download
            }
            _ => return Err(Failure::Missing),
        };
        self.request = Uuid::new_v4();
        Ok(())
    }

    fn description(&self) -> &'static str {
        match self.step {
            Step::Geometry => "1/5 · Generate humanoid",
            Step::Texture => "2/5 · Texture character",
            Step::Rig => "3/5 · Rig biped with Meshy",
            Step::Download if self.local => "4/5 · Download textured GLB for local auto-rig",
            Step::Download => "4/5 · Download rigged GLB",
            Step::Bind => "5/5 · Validate skin and retarget locomotion",
            Step::Preview | Step::Applied => "5/5 · Preview saved player",
        }
    }

    fn progress(mut self: Box<Self>, dir: &Path, status: Task) -> Result<Reply> {
        match status {
            Task::Running(_) => return Ok(Reply::Character(self)),
            Task::Ready => {
                let task = self.tracking.take().ok_or(Failure::Missing)?;
                self.complete(task)?;
            }
            Task::Failed => {
                self.tracking = None;
                self.request = Uuid::new_v4();
                self.store(dir)?;
                return Ok(Reply::CharacterFailed(self));
            }
        }
        self.store(dir)?;
        Ok(Reply::Character(self))
    }

    async fn run(mut self: Box<Self>, dir: PathBuf, revision: u64) -> Result<Reply> {
        if let Some(task) = self.tracking.as_deref() {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let status = meshy::status(task).await?;
            return self.progress(&dir, status);
        } else if self.step == Step::Download {
            if !dir.join(self.file()).is_file() {
                let bytes = meshy::download(self.input()?).await?;
                let path = dir.clone();
                let name = self.file();
                tokio::task::spawn_blocking(move || save(&path, name, &bytes))
                    .await
                    .map_err(|_| Failure::Worker)??;
            }
            self.step = Step::Bind;
        } else if matches!(self.step, Step::Bind | Step::Preview | Step::Applied) {
            return tokio::task::spawn_blocking(move || {
                let asset = self.import(&dir)?;
                Ok(Reply::Model(revision, asset))
            })
            .await
            .map_err(|_| Failure::Worker)?;
        } else {
            let id = self.request;
            self.tracking = Some(match self.step {
                Step::Geometry => meshy::generate(&self.prompt, id).await?,
                Step::Texture => meshy::refine(self.input()?, id).await?,
                Step::Rig => meshy::rig(self.input()?, id).await?,
                _ => return Err(Failure::Missing),
            });
        }
        self.store(&dir)?;
        Ok(Reply::Character(self))
    }

    fn import(mut self: Box<Self>, dir: &Path) -> Result<Imported> {
        let bytes = read(&dir.join(self.file()), rengine_assets::MAX_GLB_BYTES)?;
        let model = Arc::new(Model::character_from_glb(&bytes)?);
        if self.step != Step::Applied {
            self.step = Step::Preview;
            self.store(dir)?;
        }
        Ok(Imported {
            name: "Characters / Player".into(),
            model,
            bytes: Arc::new(bytes),
            character: Some(self),
        })
    }
}

impl Studio {
    pub(super) fn init_characters(&mut self) {
        if self.character_dir.is_none() {
            self.character_dir = root();
        }
        let Some(dir) = &self.character_dir else {
            return;
        };
        let Ok(files) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = files
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()? != "json" {
                    return None;
                }
                let id = Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
                Some((entry.metadata().ok()?.modified().ok()?, id))
            })
            .collect();
        entries.sort_unstable_by(|a, b| b.cmp(a));
        for (_, id) in entries {
            if let Ok(job) = Build::load(dir, id) {
                self.jobs.push(id);
                self.view.characters.push(job.label());
            }
        }
    }

    pub(super) fn remember(&mut self, job: &Build) {
        // Record only local scene/asset identities. Remote handles stay in the job file.
        let step = if job.step == Step::Applied {
            "Player applied"
        } else {
            job.description()
        };
        let checkpoint = format!(
            "{} · asset {} · entity {} · {}",
            step,
            serde_json::json!(job.asset),
            serde_json::json!(job.entity),
            if job.tracking.is_some() {
                "Tracking submitted job"
            } else {
                "Local checkpoint"
            }
        );
        if !self
            .view
            .chat
            .iter()
            .rev()
            .find(|e| e.title == "Character checkpoint")
            .is_some_and(|e| e.text == checkpoint)
        {
            self.record_tool("Character checkpoint", &checkpoint, Vec::new());
        }
        if let Some(i) = self.jobs.iter().position(|id| *id == job.id) {
            self.view.characters[i] = job.label();
        } else {
            self.jobs.insert(0, job.id);
            self.view.characters.insert(0, job.label());
        }
    }

    pub(super) fn start_character(&mut self, prompt: String, revision: u64) -> Result<()> {
        let mut job = Build::new(prompt)?;
        job.owner = self.meshy_owner;
        self.next_character(Box::new(job), revision)
    }

    pub(super) fn resume_character(
        &mut self,
        index: usize,
        local: bool,
        revision: u64,
    ) -> Result<()> {
        let dir = self.character_dir.as_ref().ok_or(Failure::Storage)?;
        let mut job = Build::load(dir, *self.jobs.get(index).ok_or(Failure::Missing)?)?;
        if self.models.contains_key(&job.asset) {
            return Err(Failure::Duplicate);
        }
        if job.step == Step::Download && !local && dir.join(job.file()).is_file() {
            job.step = Step::Bind;
        }
        if local {
            if !job.can_fallback() {
                return Err(Failure::Missing);
            }
            job.local = true;
            job.step = Step::Download;
        }
        self.next_character(Box::new(job), revision)
    }

    pub(super) fn next_character(&mut self, job: Box<Build>, revision: u64) -> Result<()> {
        if !matches!(job.step, Step::Bind | Step::Preview | Step::Applied)
            && job.owner != self.meshy_owner
        {
            return Err(Failure::Context(
                "This checkpoint belongs to another or unverified Meshy grant. No task started.",
            ));
        }
        if self.jobs.contains(&job.id) {
            self.remember(&job);
        }
        if job.tracking.is_some() || matches!(job.step, Step::Bind | Step::Preview | Step::Applied)
        {
            return self.run_character(job, revision);
        }
        self.ensure_meshy()?;
        let (notice, confirm) = if job.step == Step::Download {
            (
                "Downloading one GLB may use your plan allowance. The editor will save the file locally, bind Idle, Walk, Run and Jump, then show a preview.",
                "Download GLB",
            )
        } else {
            (
                "This step spends Meshy credits. The description and job IDs will be saved locally for resume. Each later charge requires separate approval.",
                "Spend credits",
            )
        };
        let detail = format!(
            "{notice}\n\n{}\n\nResume under AI Account › Meshy.",
            job.prompt
        );
        let title = job.description();
        self.review(Pending::Character(job), title, detail, confirm);
        Ok(())
    }

    pub(super) fn run_character(&mut self, job: Box<Build>, revision: u64) -> Result<()> {
        let remote = !matches!(job.step, Step::Bind | Step::Preview | Step::Applied);
        if remote {
            self.ensure_meshy()?;
        }
        let dir = self.character_dir.clone().ok_or(Failure::Storage)?;
        // Persist a new paid request ID before submission. A poll has a
        // durable handle already, so it needs no synchronous writes.
        if remote && job.tracking.is_none() {
            job.store(&dir)?;
        }
        self.remember(&job);
        self.launch(job.description(), job.run(dir, revision))?;
        self.view.tracking = remote;
        Ok(())
    }

    pub(super) fn character_applied(&mut self, mut job: Box<Build>) -> Result<()> {
        job.step = Step::Applied;
        job.store(self.character_dir.as_ref().ok_or(Failure::Storage)?)?;
        self.remember(&job);
        Ok(())
    }
}

impl Build {
    fn can_fallback(&self) -> bool {
        self.texture.is_some()
            && !self.local
            && self.tracking.is_none()
            && matches!(self.step, Step::Rig | Step::Download | Step::Bind)
    }

    fn label(&self) -> (String, bool) {
        let name = self.prompt.strip_prefix(POSE).unwrap_or(&self.prompt);
        (
            format!(
                "{} · {}",
                self.description(),
                name.chars().take(36).collect::<String>()
            ),
            self.can_fallback(),
        )
    }

    pub(super) fn identities(&self) -> (EntityUid, EntityUid) {
        (self.asset, self.entity)
    }
}

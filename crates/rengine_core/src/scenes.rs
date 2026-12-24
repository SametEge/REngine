//! Named scenes share one resource catalog. Switching never discards edits.
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Stored {
    entities: BTreeMap<EntityUid, SceneEntity>,
    lighting: Lighting,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scenes {
    active: String,
    startup: String,
    inactive: BTreeMap<String, Stored>,
    alternate_keys: bool,
}

impl Default for Scenes {
    fn default() -> Self {
        Self {
            active: "Ana".into(),
            startup: "Ana".into(),
            inactive: BTreeMap::new(),
            alternate_keys: false,
        }
    }
}

/// Named scene transitions are recorded individually in editor history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneCommand {
    /// Create a blank scene.
    New(String),
    /// Reuse the current scene as a template.
    Copy(String),
    /// Activate a scene already in the document.
    Open(String),
    /// Change the scene opened on project load.
    Startup(String),
    /// Use ZQSD for game movement, leaving the editor camera unaffected.
    AlternateKeys(bool),
    /// Reverse a creation if the created scene is still pristine.
    UndoCreate(String, bool),
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 48
        && !name.chars().any(char::is_control)
}

impl Scenes {
    pub(super) fn inactive_objects(&self) -> impl Iterator<Item = &SceneEntity> {
        self.inactive.values().flat_map(|s| s.entities.values())
    }
    pub(super) fn validate(&self) -> Result<(), SceneError> {
        if !valid(&self.active)
            || self.inactive.len() >= 32
            || self.inactive.contains_key(&self.active)
            || self.active != self.startup && !self.inactive.contains_key(&self.startup)
        {
            return Err(SceneError::InvalidName);
        }
        for (name, stored) in &self.inactive {
            if !valid(name) {
                return Err(SceneError::InvalidName);
            }
            stored.lighting.validate()?;
            for item in stored.entities.values() {
                item.validate()?;
            }
            validate_tree(stored.entities.keys().copied(), |key| {
                stored.entities.get(&key)
            })?;
        }
        Ok(())
    }
}
impl ProjectSnapshot {
    /// Selected scene.
    pub fn active_scene(&self) -> &str {
        &self.scenes.active
    }
    /// Scene automatically activated at project load.
    pub fn startup_scene(&self) -> &str {
        &self.scenes.startup
    }
    /// Available scenes in this project.
    pub fn scene_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.active_scene()).chain(self.scenes.inactive.keys().map(String::as_str))
    }
    /// Objects referenced by any scene, including templates.
    pub fn all_objects(&self) -> impl Iterator<Item = &SceneEntity> {
        self.entities.values().chain(
            self.scenes
                .inactive
                .values()
                .flat_map(|s| s.entities.values()),
        )
    }
    /// AZERTY game controls.
    pub fn alternate_keys(&self) -> bool {
        self.scenes.alternate_keys
    }
    /// Restore the configured entry scene after document validation.
    pub fn open_startup(&mut self) -> Result<(), SceneError> {
        if self.scenes.active != self.scenes.startup {
            self.switch_scene(self.scenes.startup.clone(), false)?;
        }
        Ok(())
    }
    /// Name the only scene of a new document. Without it, that scene is called “Ana”.
    pub fn name_only_scene(&mut self, name: &str) -> Result<(), SceneError> {
        if !valid(name) || !self.scenes.inactive.is_empty() {
            return Err(SceneError::InvalidName);
        }
        self.scenes.active = name.into();
        self.scenes.startup = name.into();
        Ok(())
    }
    /// Objects of a named scene, open or not.
    pub fn objects_in(&self, scene: &str) -> Option<&BTreeMap<EntityUid, SceneEntity>> {
        if scene == self.scenes.active {
            return Some(&self.entities);
        }
        self.scenes.inactive.get(scene).map(|s| &s.entities)
    }
    /// Sun settings of a named scene, open or not.
    pub fn lighting_in(&self, scene: &str) -> Option<Lighting> {
        if scene == self.scenes.active {
            return Some(self.lighting);
        }
        self.scenes.inactive.get(scene).map(|s| s.lighting)
    }
    /// Edit a named scene while another one stays open. Atomic like [`Self::edit`].
    pub fn edit_in(&mut self, scene: &str, ops: &[SceneOp]) -> Result<Vec<SceneOp>, SceneError> {
        if ops.iter().any(|op| matches!(op, SceneOp::Scene { .. })) {
            return Err(SceneError::InvalidBatch);
        }
        if scene == self.scenes.active {
            return self.edit(ops);
        }
        let open = self.scenes.active.clone();
        self.switch_scene(scene.into(), false)?;
        let result = self.edit(ops);
        self.switch_scene(open, false)?;
        result
    }
    /// Add a blank scene without opening it.
    pub fn add_scene(&mut self, name: &str) -> Result<(), SceneError> {
        let open = self.scenes.active.clone();
        let command = SceneCommand::New(name.into());
        self.edit(&[SceneOp::Scene { command }])?;
        self.switch_scene(open, false)
    }
    /// Remove a blank scene other than the start scene. An open one closes first.
    pub fn remove_scene(&mut self, name: &str) -> Result<(), SceneError> {
        let blank = self
            .objects_in(name)
            .ok_or(SceneError::InvalidName)?
            .is_empty()
            && self.lighting_in(name) == Some(Lighting::default());
        if !blank || name == self.scenes.startup {
            return Err(SceneError::InvalidBatch);
        }
        let next = self.revision.checked_add(1);
        self.revision = next.ok_or(SceneError::RevisionExhausted)?;
        if name == self.scenes.active {
            return self.switch_scene(self.scenes.startup.clone(), true);
        }
        self.scenes.inactive.remove(name);
        Ok(())
    }
    /// Continue with another version of the same document as one more revision. The scene
    /// that is open stays open while it exists.
    pub fn adopt(&mut self, mut content: Self) -> Result<(), SceneError> {
        let next = self.revision.checked_add(1);
        content.revision = next.ok_or(SceneError::RevisionExhausted)?;
        if content.scenes.inactive.contains_key(&self.scenes.active) {
            content.switch_scene(self.scenes.active.clone(), false)?;
        }
        *self = content;
        Ok(())
    }
    fn switch_scene(&mut self, name: String, discard: bool) -> Result<(), SceneError> {
        let stored = self
            .scenes
            .inactive
            .remove(&name)
            .ok_or(SceneError::InvalidName)?;
        let old = std::mem::replace(&mut self.scenes.active, name);
        let current = Stored {
            entities: std::mem::replace(&mut self.entities, stored.entities),
            lighting: std::mem::replace(&mut self.lighting, stored.lighting),
        };
        if !discard {
            self.scenes.inactive.insert(old, current);
        }
        Ok(())
    }
    pub(super) fn transition(
        &mut self,
        command: &SceneCommand,
    ) -> Result<SceneCommand, SceneError> {
        use SceneCommand::*;
        let previous = self.scenes.active.clone();
        match command {
            New(name) | Copy(name) => {
                if !valid(name)
                    || self.scenes.inactive.len() >= 31
                    || self
                        .scene_names()
                        .any(|s| s.to_lowercase() == name.to_lowercase())
                {
                    return Err(SceneError::InvalidName);
                }
                let copy = matches!(command, Copy(_));
                let init = if copy {
                    Stored {
                        entities: self.entities.clone(),
                        lighting: self.lighting,
                    }
                } else {
                    Stored::default()
                };
                self.scenes.inactive.insert(name.clone(), init);
                self.switch_scene(name.clone(), false)?;
                Ok(UndoCreate(previous, copy))
            }
            UndoCreate(name, copy) => {
                let source = self
                    .scenes
                    .inactive
                    .get(name)
                    .ok_or(SceneError::InvalidName)?;
                let clean = if *copy {
                    self.entities == source.entities && self.lighting == source.lighting
                } else {
                    self.entities.is_empty() && self.lighting == Lighting::default()
                };
                if previous == self.scenes.startup || !clean {
                    return Err(SceneError::InvalidBatch);
                }
                self.switch_scene(name.clone(), true)?;
                Ok(if *copy { Copy(previous) } else { New(previous) })
            }
            Open(name) => {
                self.switch_scene(name.clone(), false)?;
                Ok(Open(previous))
            }
            Startup(name) => {
                if !self.scene_names().any(|s| s == name) {
                    return Err(SceneError::InvalidName);
                }
                Ok(Startup(std::mem::replace(
                    &mut self.scenes.startup,
                    name.clone(),
                )))
            }
            AlternateKeys(on) => Ok(AlternateKeys(std::mem::replace(
                &mut self.scenes.alternate_keys,
                *on,
            ))),
        }
    }
}

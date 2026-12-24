//! Files that a program leaves in the `incoming` folder of the project.
//!
//! A file is read and decoded on the thread of the program, exactly like a file that a person
//! imports. It stays in memory until the person approves a preview that uses it.

use std::{path::Path, sync::atomic::AtomicU8};

use rengine_core::{EntityUid, Resource};
use rengine_mcp::{
    Agent,
    tools::{Answer, Refusal, answer::Imported, incoming},
};

use super::{Done, Next};
use crate::{
    EditorSession,
    library::{Decoded, decode, read_source},
};

/// Files that one project can hold.
const FILES: usize = 32;
/// Longest name of a file in the project, in bytes.
const NAME: usize = 192;

/// A decoded file that is not part of the project yet.
pub(super) struct Staged {
    pub agent: Agent,
    pub resource: Resource,
}

/// Result of the thread.
pub(super) struct Loaded {
    name: String,
    file: Decoded,
}

fn load(folder: &Path, name: &str) -> Result<Decoded, Refusal> {
    let path = incoming(folder, name)?;
    read_source(&path, &AtomicU8::new(0))
        .and_then(decode)
        .map_err(|reason| Refusal::Input(reason.to_owned()))
}

impl EditorSession {
    pub(super) fn read_incoming(&self, name: String) -> Result<Next, Refusal> {
        self.may_edit()?;
        self.room_for_file()?;
        let folder = self.files.folder.clone();
        Ok(Next::Work(Box::new(move |_| match load(&folder, &name) {
            Ok(file) => Done::File(Box::new(Loaded { name, file })),
            Err(refusal) => Done::Answer(Err(refusal)),
        })))
    }

    fn room_for_file(&self) -> Result<(), Refusal> {
        if self.project.resources().len() + self.bridge.staged.len() < FILES {
            Ok(())
        } else {
            Err(Refusal::Input(format!(
                "A project can hold {FILES} files. Use the files that are already there, or ask the user to remove one."
            )))
        }
    }

    /// Keep a decoded file for the next preview.
    pub(super) fn stage_file(&mut self, agent: Agent, loaded: Loaded) -> Result<Next, Refusal> {
        self.may_edit()?;
        let Loaded { name, file } = loaded;
        let size = file.model.as_ref().map(|model| model.size());
        let triangles = file.model.as_ref().map(|model| model.triangles());
        let answer = |id, resource: &Resource, in_project| {
            Ok(Next::Answer(Answer::File(Imported {
                id,
                name: resource.name.clone(),
                kind: resource.kind.into(),
                size,
                triangles,
                in_project,
            })))
        };
        let catalog = self.project.resources();
        if let Some((&id, known)) = catalog.iter().find(|(_, r)| r.digest == file.digest) {
            return answer(id, known, true);
        }
        let own = |staged: &Staged| staged.agent == agent && staged.resource.digest == file.digest;
        if let Some((&id, staged)) = self.bridge.staged.iter().find(|(_, s)| own(s)) {
            return answer(id, &staged.resource, false);
        }
        self.room_for_file()?;
        let taken = |name: &str| {
            let staged = self.bridge.staged.values().map(|staged| &staged.resource);
            catalog
                .values()
                .chain(staged)
                .any(|r| r.name.to_lowercase() == name.to_lowercase())
        };
        let mut unique = name.clone();
        let mut n = 1;
        while taken(&unique) {
            n += 1;
            unique = format!("{n} · {name}");
        }
        let name = unique;
        if name.len() > NAME {
            return Err(Refusal::Input("The file name is too long.".into()));
        }
        let (id, source) = (EntityUid::generate(), EntityUid::generate());
        let resource = Resource {
            source,
            digest: file.digest,
            name,
            kind: file.kind,
            scale: 1.,
            z_up: false,
            preserve_tint: false,
            looped: false,
            gain_db: 0,
        };
        self.library
            .insert(source, file, &mut self.studio.models)
            .map_err(|reason| Refusal::Input(reason.to_owned()))?;
        let result = answer(id, &resource, false);
        self.bridge.staged.insert(id, Staged { agent, resource });
        result
    }

    /// Files of an approved preview belong to the project now.
    pub(super) fn join_staged(&mut self) {
        let project = &self.project;
        let before = self.bridge.staged.len();
        self.bridge
            .staged
            .retain(|id, _| !project.resources().contains_key(id));
        if self.bridge.staged.len() < before {
            self.files.view.thumbs = self.library.thumbs.clone();
        }
    }

    /// Forget files that no approved preview used, of one program or of all.
    pub(super) fn drop_staged(&mut self, agent: Option<Agent>) {
        let (library, models) = (&mut self.library, &mut self.studio.models);
        self.bridge.staged.retain(|_, staged| {
            let kept = agent.is_some_and(|agent| staged.agent != agent);
            if !kept {
                library.remove(staged.resource.source);
                models.remove(&staged.resource.source);
            }
            kept
        });
    }
}

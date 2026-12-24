//! The closed set of editor tools and the permissions a skill can ask for.

use std::collections::BTreeSet;

use crate::text;

/// Most names of foreign tools that a preview lists.
const MAX_BLOCKED: usize = 64;

/// One proposal the chat can make. Every proposal still needs the author's review.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    /// Add a primitive to the scene.
    Spawn,
    /// Move, rotate or scale an object.
    Transform,
    /// Change the color of an object.
    Material,
    /// Change the sun.
    Lighting,
    /// Remove an object.
    Delete,
    /// Request a Meshy model, which spends credits.
    Meshy,
    /// Request a local Blender model.
    Blender,
}

impl Tool {
    /// Every tool in display order.
    pub const ALL: [Self; 7] = [
        Self::Spawn,
        Self::Transform,
        Self::Material,
        Self::Lighting,
        Self::Delete,
        Self::Meshy,
        Self::Blender,
    ];

    /// What a skill gets without naming an editor tool. Deleting, credits and local
    /// programs always need an explicit request.
    pub const BASIC: [Self; 4] = [Self::Spawn, Self::Transform, Self::Material, Self::Lighting];

    /// Name in tool calls and in `allowed-tools`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spawn => "spawn_entity",
            Self::Transform => "update_transform",
            Self::Material => "set_material",
            Self::Lighting => "set_lighting",
            Self::Delete => "delete_entity",
            Self::Meshy => "meshy_generate",
            Self::Blender => "blender_model",
        }
    }

    /// Exact match only. `delete_entity(x)` is a restriction the editor cannot honor.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.name() == name)
    }
}

/// Split `Bash(git:*) Read, Write` into its entries. Spaces inside parentheses stay.
pub(crate) fn split(text: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    text.split(move |c: char| {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && (c == ',' || c.is_whitespace())
    })
    .filter(|part| !part.is_empty())
}

/// Editor tools among the requested ones, and the names REngine does not offer.
pub(crate) fn sort<'a>(
    requested: impl IntoIterator<Item = &'a str>,
) -> (BTreeSet<Tool>, Vec<String>) {
    let mut tools = BTreeSet::new();
    let mut blocked = Vec::new();
    for name in requested {
        if let Some(tool) = Tool::from_name(name) {
            tools.insert(tool);
        } else if blocked.len() < MAX_BLOCKED {
            let name = text::line(name, 60);
            if !name.is_empty() && !blocked.contains(&name) {
                blocked.push(name);
            }
        }
    }
    (tools, blocked)
}

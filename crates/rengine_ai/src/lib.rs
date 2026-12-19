//! Personal provider connections and local-only proposals for author review.

pub mod meshy;
pub mod provider;

/// Portable scene operations. The editor exposes the implemented subset.
pub const SCENE_TOOLS_SCHEMA: &str = include_str!("../../../docs/scene-tools.schema.json");

/// Mutually exclusive local asset requests, separate from replayable edits.
pub const ASSET_TOOLS_SCHEMA: &str = include_str!("../../../docs/asset-tools.schema.json");

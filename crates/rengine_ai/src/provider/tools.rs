//! Translate a closed set of calls into a single atomic edit or an asset request.

use std::{collections::BTreeMap, sync::OnceLock};

use rengine_core::{EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneOp, Shape, Transform};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Error, Proposal, chat::Context};
use crate::{ASSET_TOOLS_SCHEMA, SCENE_TOOLS_SCHEMA};

const TOOLS: [(&str, &str); 7] = [
    (
        "spawn_entity",
        "Create a primitive. Give it a unique @alias for later calls in this proposal.",
    ),
    (
        "update_transform",
        "Set the complete absolute transform of an entity or alias.",
    ),
    ("set_material", "Set linear RGB on an entity or alias."),
    (
        "set_lighting",
        "Adjust the sun. Supply its direction, lux and linear RGB.",
    ),
    (
        "delete_entity",
        "Remove one existing object only when explicitly asked.",
    ),
    (
        "meshy_generate",
        "Request approval for Meshy text-to-3D. For a playable character set playable=true. Use alone.",
    ),
    (
        "blender_model",
        "Request a local Blender model or optimize the selected mesh. Use alone.",
    ),
];

// Providers differ in JSON Schema coverage. Advertise portable inline schemas
// and enforce the complete contract locally, even for untrusted local models.
pub(super) fn definitions(anthropic: bool) -> Result<Vec<Value>, Error> {
    let schema: Value = serde_json::from_str(SCENE_TOOLS_SCHEMA).map_err(|_| Error::Proposal)?;
    let assets: Value = serde_json::from_str(ASSET_TOOLS_SCHEMA).map_err(|_| Error::Proposal)?;
    let defs = &schema["$defs"];
    let mut tools = Vec::with_capacity(TOOLS.len());
    for (name, description) in TOOLS {
        let parameters = match name {
            "meshy_generate" | "blender_model" => inline(&assets["$defs"][name], &assets["$defs"]),
            _ => inline(&defs[name], defs),
        };
        let tool = if anthropic {
            json!({"name":name, "description":description, "input_schema":parameters})
        } else {
            json!({"type":"function","function":{"name":name,"description":description,"parameters":parameters}})
        };
        tools.push(tool);
    }
    Ok(tools)
}

// Only follows the editor's bundled schema, which has no recursive references.
fn inline(value: &Value, defs: &Value) -> Value {
    if let Some(key) = value["$ref"]
        .as_str()
        .and_then(|s| s.strip_prefix("#/$defs/"))
    {
        return match key {
            "entity" => {
                json!({"type":"string", "description":"An existing entity UUID or a prior @alias."})
            }
            "alias" => {
                json!({"type":"string", "description":"@ followed by a lowercase letter and up to 31 lowercase letters, digits or underscores."})
            }
            _ => inline(&defs[key], defs),
        };
    }
    let Some(map) = value.as_object() else {
        return value.clone();
    };
    let mut result = serde_json::Map::new();
    for (key, child) in map {
        if !matches!(
            key.as_str(),
            "not" | "additionalProperties" | "pattern" | "exclusiveMaximum"
        ) {
            result.insert(key.clone(), inline(child, defs));
        }
    }
    if map.contains_key("enum") {
        result.insert("type".into(), json!("string"));
    }
    Value::Object(result)
}

/// Whether at least one tool passes the test.
pub(super) fn any(test: impl Fn(&str) -> bool) -> bool {
    TOOLS.iter().any(|(name, _)| test(name))
}

/// Accept only tools that this request has offered, then check the complete contract.
pub(super) fn accept(
    calls: Value,
    project: &ProjectSnapshot,
    ctx: &Context,
) -> Result<Proposal, Error> {
    for item in calls.as_array().ok_or(Error::Proposal)? {
        let name = item["tool"].as_str().ok_or(Error::Proposal)?;
        if !ctx.offers(name) {
            let refused = any(|known| known == name)
                && ctx.guide.as_ref().is_some_and(|g| !g.tools.contains(&name));
            return Err(if refused {
                Error::Permission
            } else {
                Error::Proposal
            });
        }
    }
    validate(calls, project, ctx.selected)
}

pub(super) fn validate(
    calls: Value,
    project: &ProjectSnapshot,
    selected: Option<EntityUid>,
) -> Result<Proposal, Error> {
    let list = calls.as_array().ok_or(Error::Proposal)?;
    if let [item] = list.as_slice()
        && matches!(
            item["tool"].as_str(),
            Some("meshy_generate" | "blender_model")
        )
    {
        static ASSETS: OnceLock<Option<jsonschema::Validator>> = OnceLock::new();
        let validator = ASSETS
            .get_or_init(|| {
                let schema = serde_json::from_str(ASSET_TOOLS_SCHEMA).ok()?;
                jsonschema::validator_for(&schema).ok()
            })
            .as_ref()
            .ok_or(Error::Proposal)?;
        if !validator.is_valid(item) {
            return Err(Error::Proposal);
        }
        match item["tool"].as_str() {
            Some("meshy_generate") => {
                let prompt = item["arguments"]["prompt"]
                    .as_str()
                    .ok_or(Error::Proposal)?;
                if prompt.trim().is_empty()
                    || prompt.chars().count() > 600
                    || prompt.chars().any(char::is_control)
                {
                    return Err(Error::Proposal);
                }
                if item["arguments"]["playable"] == true {
                    return Ok(Proposal::Character {
                        prompt: prompt.to_owned(),
                    });
                }
                return Ok(Proposal::Meshy {
                    prompt: prompt.to_owned(),
                });
            }
            Some("blender_model") => {
                let args = &item["arguments"];
                let shape = args["shape"].as_str().ok_or(Error::Proposal)?;
                let height = args["height"].as_f64().ok_or(Error::Proposal)?;
                let ratio = args["ratio"].as_f64().ok_or(Error::Proposal)?;
                let mesh_selected = selected
                    .and_then(|id| project.entities().get(&id))
                    .is_some_and(|e| matches!(e.shape, Shape::Mesh(_)));
                if shape == "selected" && !mesh_selected {
                    return Err(Error::Proposal);
                }
                return Ok(Proposal::Blender {
                    shape: shape.to_owned(),
                    height: height as f32,
                    ratio: ratio as f32,
                });
            }
            _ => {}
        }
    }

    static VALIDATOR: OnceLock<Option<jsonschema::Validator>> = OnceLock::new();
    let validator = VALIDATOR
        .get_or_init(|| {
            let schema = serde_json::from_str(SCENE_TOOLS_SCHEMA).ok()?;
            jsonschema::validator_for(&schema).ok()
        })
        .as_ref()
        .ok_or(Error::Proposal)?;
    let mut envelope = json!({});
    envelope["calls"] = calls;
    if !validator.is_valid(&envelope) {
        return Err(Error::Proposal);
    }

    let mut aliases = BTreeMap::new();
    let mut ops = Vec::new();
    for item in envelope["calls"].as_array().ok_or(Error::Proposal)? {
        let args = &item["arguments"];
        let entity = || {
            let id = args["entity"].as_str().ok_or(Error::Proposal)?;
            if id.starts_with('@') {
                aliases.get(id).copied().ok_or(Error::Proposal)
            } else {
                let id = EntityUid::try_from(id.to_owned()).map_err(|_| Error::Proposal)?;
                project
                    .entities()
                    .contains_key(&id)
                    .then_some(id)
                    .ok_or(Error::Proposal)
            }
        };
        ops.push(match item["tool"].as_str() {
            Some("spawn_entity") => {
                let alias = args["alias"].as_str().ok_or(Error::Proposal)?;
                let entity = EntityUid::generate();
                if aliases.insert(alias, entity).is_some() {
                    return Err(Error::Proposal);
                }
                let data = SceneEntity {
                    components: Default::default(),
                    gameplay: None,
                    name: parse(&args["name"])?,
                    transform: transform(&args["transform"])?,
                    shape: parse(&args["shape"])?,
                    color: [0.64, 0.74, 0.84],
                };
                SceneOp::SpawnEntity { entity, data }
            }
            Some("update_transform") => SceneOp::UpdateTransform {
                entity: entity()?,
                transform: transform(&args["transform"])?,
            },
            Some("set_material") => SceneOp::SetMaterial {
                entity: entity()?,
                color: parse::<[f32; 3]>(&args["base_color"])?.map(srgb),
            },
            Some("set_lighting") => SceneOp::SetLighting {
                lighting: parse(args)?,
            },
            Some("delete_entity") => SceneOp::DeleteEntity { entity: entity()? },
            _ => return Err(Error::Proposal),
        });
    }
    let batch = OpBatch {
        batch_id: Uuid::new_v4(),
        base_revision: project.revision(),
        ops,
    };
    // Exercise the same reducer as a manual edit, including all semantic checks.
    project.clone().apply(&batch).map_err(|_| Error::Proposal)?;
    Ok(Proposal::Scene(batch))
}

fn parse<T: DeserializeOwned>(value: &Value) -> Result<T, Error> {
    serde_json::from_value(value.clone()).map_err(|_| Error::Proposal)
}

/// An AI writes a rotation with few decimals, so its length is not exactly one any more.
/// Only a length that rounding explains is corrected, the project refuses all others.
fn transform(value: &Value) -> Result<Transform, Error> {
    let mut transform: Transform = parse(value)?;
    let rotation = transform.rotation.map(f64::from);
    let length = rotation.iter().map(|v| v * v).sum::<f64>().sqrt();
    if (0.98..=1.02).contains(&length) {
        transform.rotation = rotation.map(|v| (v / length).clamp(-1., 1.) as f32);
    }
    Ok(transform)
}

fn srgb(value: f32) -> f32 {
    if value <= 0.0031308 {
        12.92 * value
    } else if value == 1.0 {
        1.0
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

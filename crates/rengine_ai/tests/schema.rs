//! Offline contract tests. Neither credentials nor an AI account are needed.

use rengine_ai::SCENE_TOOLS_SCHEMA;
use serde_json::{Value, json};
use std::error::Error;

#[test]
fn documented_example_covers_every_declared_tool() -> Result<(), Box<dyn Error>> {
    let schema: Value = serde_json::from_str(SCENE_TOOLS_SCHEMA)?;
    let validator = jsonschema::validator_for(&schema)?;
    let example: Value =
        serde_json::from_str(include_str!("../../../docs/examples/scene-tools.json"))?;
    validator
        .validate(&example)
        .map_err(|error| error.to_string())?;

    let variants = schema["properties"]["calls"]["items"]["oneOf"]
        .as_array()
        .ok_or("missing tool variants")?;
    let calls = example["calls"].as_array().ok_or("missing example calls")?;
    for variant in variants {
        let tool = &variant["properties"]["tool"]["const"];
        assert!(
            calls.iter().any(|call| &call["tool"] == tool),
            "missing {tool}"
        );
    }
    Ok(())
}

#[test]
fn reject_unsafe_tools_extra_fields_and_oversized_proposals() -> Result<(), Box<dyn Error>> {
    let schema: Value = serde_json::from_str(SCENE_TOOLS_SCHEMA)?;
    let validator = jsonschema::validator_for(&schema)?;
    let note =
        json!({"tool":"edit_project_file","arguments":{"path":"notes/door.txt","content":"Open"}});
    assert!(validator.is_valid(&json!({"calls":[note]})));
    for invalid in [
        json!({"calls":[]}),
        json!({"calls":vec![&note;65]}),
        json!({"calls":[note],"key":"private"}),
        json!({"calls":[{"tool":"run_shell","arguments":{}}]}),
        json!({"calls":[{"tool":"edit_project_file","arguments":{"path":"../main.rs","content":""}}]}),
        json!({"calls":[{"tool":"delete_entity","arguments":{"entity":"@gate","script":""}}]}),
        json!({"calls":[{"tool":"set_material","arguments":{"entity":"@gate","base_color":[2,0,0]}}]}),
    ] {
        assert!(
            !validator.is_valid(&invalid),
            "accepted invalid proposal: {invalid}"
        );
    }
    Ok(())
}

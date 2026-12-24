//! Checks arguments against the part of JSON Schema that the tools use.
//!
//! Agents get the same schema that is checked here, and an error names the place and the rule,
//! so that a model can correct its call. Only a few keywords are in use, because the agents
//! hand the schema on to models that do not know all of them.

use serde_json::{Map, Value};

use super::change::{Color, Target, is_alias};

/// Meaning of a string that JSON Schema cannot express in every agent. It is not published.
pub(super) const FORM: &str = "x-form";

/// Remove every key that only this module understands.
pub(super) fn published(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| *key != FORM)
                .map(|(key, value)| (key.clone(), published(value)))
                .collect(),
        ),
        Value::Array(items) => items.iter().map(published).collect(),
        other => other.clone(),
    }
}

/// Models write `null` for a value that they leave out.
pub(super) fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, value| !value.is_null());
            map.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

/// A name from outside, safe to repeat in a message.
pub(super) fn short(text: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| if printable(c) { c } else { '?' })
        .take(64)
        .collect();
    if text.chars().nth(64).is_some() {
        out.push('…');
    }
    out
}

/// Control characters, line breaks and invisible marks that change the direction of a text
/// have no place in a name. The user could not see what is really there.
///
/// The two joiners U+200C and U+200D stay, because Persian, Hindi and some emoji need them.
fn printable(c: char) -> bool {
    !c.is_control() && !rengine_core::unseen(c)
}

/// Place inside the arguments, such as `add[2].size[0]`.
#[derive(Clone, Copy)]
enum Path<'a> {
    Root,
    Key(&'a Path<'a>, &'a str),
    Index(&'a Path<'a>, usize),
}

impl std::fmt::Display for Path<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Root => Ok(()),
            Self::Key(Self::Root, key) => f.write_str(key),
            Self::Key(parent, key) => write!(f, "{parent}.{key}"),
            Self::Index(parent, index) => write!(f, "{parent}[{index}]"),
        }
    }
}

/// Check the arguments of a tool. Whole numbers that were written as `5.0` become integers.
pub(super) fn check(schema: &Value, arguments: &mut Value) -> Result<(), String> {
    visit(schema, arguments, Path::Root)
}

fn limit(schema: &Value, key: &str) -> Option<usize> {
    schema[key].as_u64().and_then(|n| usize::try_from(n).ok())
}

fn visit(schema: &Value, value: &mut Value, path: Path<'_>) -> Result<(), String> {
    let place = || match path {
        Path::Root => "The arguments".to_owned(),
        _ => format!("`{path}`"),
    };
    match schema["type"].as_str().unwrap_or_default() {
        "object" => {
            let Value::Object(map) = value else {
                return Err(format!("{} must be an object.", place()));
            };
            object(schema, map, path)
        }
        "array" => {
            let Value::Array(items) = value else {
                return Err(format!("{} must be a list.", place()));
            };
            let (least, most) = (limit(schema, "minItems"), limit(schema, "maxItems"));
            if least.is_some_and(|n| items.len() < n) || most.is_some_and(|n| items.len() > n) {
                let size = match (least.unwrap_or(0), most) {
                    (least, Some(most)) if least == most => format!("exactly {most}"),
                    (least, Some(most)) => format!("{least} to {most}"),
                    (least, None) => format!("at least {least}"),
                };
                return Err(format!(
                    "{} must have {size} entries, not {}.",
                    place(),
                    items.len()
                ));
            }
            for (index, item) in items.iter_mut().enumerate() {
                visit(&schema["items"], item, Path::Index(&path, index))?;
            }
            Ok(())
        }
        "string" => {
            let Some(text) = value.as_str() else {
                return Err(format!("{} must be a text.", place()));
            };
            string(schema, text).map_err(|rule| format!("{} {rule}", place()))
        }
        "boolean" if value.is_boolean() => Ok(()),
        "boolean" => Err(format!("{} must be true or false.", place())),
        kind @ ("number" | "integer") => {
            number(schema, value, kind == "integer").map_err(|rule| format!("{} {rule}", place()))
        }
        // The tests keep unknown types out of the list of tools.
        _ => Err(format!("{} cannot be used.", place())),
    }
}

fn object(schema: &Value, map: &mut Map<String, Value>, path: Path<'_>) -> Result<(), String> {
    let known = schema["properties"].as_object();
    let inside = |path: Path<'_>| match path {
        Path::Root => String::new(),
        _ => format!(" in `{path}`"),
    };
    for key in map.keys() {
        if !known.is_some_and(|known| known.contains_key(key)) {
            let names: Vec<_> = known
                .into_iter()
                .flatten()
                .map(|(k, _)| k.as_str())
                .collect();
            return Err(match names.as_slice() {
                [] => format!("This tool has no value `{}`.", short(key)),
                names => format!(
                    "There is no value `{}`{}. Possible: {}.",
                    short(key),
                    inside(path),
                    names.join(", ")
                ),
            });
        }
    }
    for key in schema["required"].as_array().into_iter().flatten() {
        if let Some(key) = key.as_str()
            && !map.contains_key(key)
        {
            return Err(format!("`{}` is missing.", Path::Key(&path, key)));
        }
    }
    for (key, value) in map.iter_mut() {
        visit(&schema["properties"][key], value, Path::Key(&path, key))?;
    }
    Ok(())
}

fn string(schema: &Value, text: &str) -> Result<(), String> {
    if let Some(choices) = schema["enum"].as_array() {
        if choices.iter().any(|choice| choice == text) {
            return Ok(());
        }
        let names: Vec<_> = choices.iter().filter_map(Value::as_str).collect();
        return Err(format!("must be one of: {}.", names.join(", ")));
    }
    let length = text.chars().count();
    let (least, most) = (limit(schema, "minLength"), limit(schema, "maxLength"));
    if least.is_some_and(|n| text.trim().chars().count() < n) {
        return Err("must not be empty.".to_owned());
    }
    if let Some(most) = most.filter(|&most| length > most) {
        return Err(format!("is too long. The limit is {most} characters."));
    }
    if !text.chars().all(printable) {
        return Err("has line breaks or invisible characters. Use plain text.".to_owned());
    }
    let formed = match schema[FORM].as_str() {
        None => Ok(()),
        Some("color") => Color::try_from(text.to_owned()).map(drop),
        Some("target") => Target::try_from(text.to_owned()).map(drop),
        Some("alias") if is_alias(text) => Ok(()),
        Some("alias") => Err(super::change::ALIAS),
        Some("id") => match Target::try_from(text.to_owned()) {
            Ok(Target::Object(_)) => Ok(()),
            _ => Err("Use an id from an answer of REngine."),
        },
        Some(_) => Err("This value cannot be used."),
    };
    formed.map_err(|rule| format!("is not valid. {rule}"))
}

fn number(schema: &Value, value: &mut Value, whole: bool) -> Result<(), String> {
    let Some(number) = value.as_f64().filter(|n| n.is_finite()) else {
        return Err("must be a number.".to_owned());
    };
    if whole && number.fract() != 0. {
        return Err("must be a whole number.".to_owned());
    }
    let (least, most) = (schema["minimum"].as_f64(), schema["maximum"].as_f64());
    if least.is_some_and(|n| number < n) || most.is_some_and(|n| number > n) {
        return Err(match (least, most) {
            (Some(least), Some(most)) => format!("must be between {least} and {most}."),
            (Some(least), None) => format!("must be at least {least}."),
            (None, Some(most)) => format!("must be at most {most}."),
            (None, None) => "is out of range.".to_owned(),
        });
    }
    // Serde does not read 5.0 as an integer. Inside the limits the conversion is exact.
    if whole && !value.is_i64() && !value.is_u64() {
        *value = Value::from(number as i64);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn problem(schema: &Value, mut value: Value) -> String {
        check(schema, &mut value).err().unwrap_or_default()
    }

    #[test]
    fn problems_name_the_place_and_the_rule() {
        let schema = json!({"type": "object", "additionalProperties": false, "required": ["add"],
            "properties": {
                "add": {"type": "array", "maxItems": 2, "items": {
                    "type": "object", "additionalProperties": false, "required": ["name"],
                    "properties": {
                        "name": {"type": "string", "minLength": 1, "maxLength": 4},
                        "size": {"type": "array", "minItems": 3, "maxItems": 3,
                            "items": {"type": "number", "minimum": 0.001, "maximum": 1000}},
                        "kind": {"type": "string", "enum": ["cube", "cone"]},
                        "on": {"type": "boolean"},
                        "points": {"type": "integer", "minimum": 1},
                        "color": {"type": "string", "x-form": "color"}}}}}});
        for (value, text) in [
            (json!([]), "The arguments must be an object."),
            (json!({}), "`add` is missing."),
            (json!({"add": 1}), "`add` must be a list."),
            (
                json!({"add": [], "x": 1}),
                "There is no value `x`. Possible: add.",
            ),
            (json!({"add": [{}]}), "`add[0].name` is missing."),
            (
                json!({"add": [{"name": 5}]}),
                "`add[0].name` must be a text.",
            ),
            (
                json!({"add": [{"name": "  "}]}),
                "`add[0].name` must not be empty.",
            ),
            (
                json!({"add": [{"name": "abcde"}]}),
                "`add[0].name` is too long. The limit is 4 characters.",
            ),
            (
                json!({"add": [{"name": "a\nb"}]}),
                "`add[0].name` has line breaks or invisible characters. Use plain text.",
            ),
            (
                json!({"add": [{"name": "a\u{202e}b"}]}),
                "`add[0].name` has line breaks or invisible characters. Use plain text.",
            ),
            (
                json!({"add": [{"name": "a\u{e0041}b"}]}),
                "`add[0].name` has line breaks or invisible characters. Use plain text.",
            ),
            (
                json!({"add": [{"name": "a"}, {"name": "b", "size": [1, 0, 1]}]}),
                "`add[1].size[1]` must be between 0.001 and 1000.",
            ),
            (
                json!({"add": [{"name": "a", "size": [1, 2]}]}),
                "`add[0].size` must have exactly 3 entries, not 2.",
            ),
            (
                json!({"add": [{}, {}, {}]}),
                "`add` must have 0 to 2 entries, not 3.",
            ),
            (
                json!({"add": [{"name": "a", "kind": "ball"}]}),
                "`add[0].kind` must be one of: cube, cone.",
            ),
            (
                json!({"add": [{"name": "a", "on": "yes"}]}),
                "`add[0].on` must be true or false.",
            ),
            (
                json!({"add": [{"name": "a", "points": 1.5}]}),
                "`add[0].points` must be a whole number.",
            ),
            (
                json!({"add": [{"name": "a", "points": 0}]}),
                "`add[0].points` must be at least 1.",
            ),
            (
                json!({"add": [{"name": "a", "color": "red"}]}),
                "`add[0].color` is not valid. Write a color as #rrggbb, for example #3fa34d.",
            ),
            (
                json!({"add": [{"name": "a", "shell": "x"}]}),
                "There is no value `shell` in `add[0]`. Possible: color, kind, name, on, points, size.",
            ),
        ] {
            assert_eq!(problem(&schema, value), text);
        }
        assert_eq!(
            problem(
                &schema,
                json!({"add": [{"name": "ağaç", "color": "#A0b1C2"}]})
            ),
            ""
        );
        // A family emoji is several people held together by joiners.
        assert_eq!(
            problem(&schema, json!({"add": [{"name": "👨\u{200d}👧"}]})),
            ""
        );
    }

    #[test]
    fn a_long_or_strange_key_is_not_repeated_as_it_is() {
        let schema = json!({"type": "object", "properties": {}, "additionalProperties": false});
        let text = problem(&schema, json!({"\u{1b}[31m".repeat(400): 1}));
        assert!(text.chars().count() < 120, "{text}");
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn whole_numbers_and_missing_values_are_understood() {
        let schema = json!({"type": "object", "properties": {
            "limit": {"type": "integer", "minimum": 0, "maximum": 50}}});
        let mut value = json!({"limit": 5.0});
        assert_eq!(check(&schema, &mut value), Ok(()));
        assert_eq!(value, json!({"limit": 5}));
        let mut value = json!({"limit": null, "deep": [{"a": null, "b": 1}, null]});
        drop_nulls(&mut value);
        assert_eq!(value, json!({"deep": [{"b": 1}, null]}));
    }
}

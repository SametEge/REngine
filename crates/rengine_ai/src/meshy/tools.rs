//! Map typed operations to the hosted server's advertised input fields.

use reqwest::Url;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{MeshyError, Result, Task};

pub(super) enum Tool<'a> {
    Balance,
    List,
    Preview { prompt: &'a str, request_id: Uuid },
    Rig { model: Model<'a>, request_id: Uuid },
    Refine { model: Model<'a>, request_id: Uuid },
    Status(Model<'a>),
    Download(Model<'a>),
}

impl Tool<'_> {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Balance => "get_balance",
            Self::List => "list_tasks",
            Self::Preview { .. } => "text_to_3d_preview",
            Self::Rig { .. } => "rig_model",
            Self::Refine { .. } => "text_to_3d_refine",
            Self::Status(_) => "get_task",
            Self::Download(_) => "download_model",
        }
    }

    pub(super) fn arguments(&self, schema: &Value) -> Result<Value> {
        let properties = schema["properties"]
            .as_object()
            .ok_or(MeshyError::Protocol)?;
        let mut args = json!({});
        if let Self::Preview { prompt, .. } = self {
            args["prompt"] = json!(prompt);
        }
        if let Self::Preview { request_id, .. }
        | Self::Rig { request_id, .. }
        | Self::Refine { request_id, .. } = self
        {
            args["request_id"] = json!(request_id);
        }
        if let Self::Rig { model, .. } = self {
            let key = ["input_task_id", "task_id", "model_id"]
                .into_iter()
                .find(|k| properties.contains_key(*k))
                .ok_or(MeshyError::Protocol)?;
            args[key] = json!(model.id);
            if properties.contains_key("height_meters") {
                args["height_meters"] = json!(1.75);
            }
            if properties.contains_key("skeleton_template") {
                args["skeleton_template"] = json!("mixamo");
            }
        }
        if let Self::Status(model) | Self::Download(model) | Self::Refine { model, .. } = self {
            let key = [
                "preview_task_id",
                "task_id",
                "input_task_id",
                "model_id",
                "id",
            ]
            .into_iter()
            .find(|key| properties.contains_key(*key))
            .ok_or(MeshyError::Protocol)?;
            args[key] = json!(model.id);
            if let Some(kind) = model.kind
                && properties.contains_key("task_type")
            {
                args["task_type"] = json!(kind);
            }
        }
        if let Self::Download(_) = self {
            let key = ["format", "target_format", "file_format"]
                .into_iter()
                .find(|key| properties.contains_key(*key))
                .ok_or(MeshyError::Protocol)?;
            let format = if let Some(formats) = properties[key]["enum"].as_array() {
                formats
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|name| name.eq_ignore_ascii_case("glb"))
                    .ok_or(MeshyError::Protocol)?
            } else {
                "glb"
            };
            args[key] = json!(format);
        }
        // Fail closed if the server changes its contract. In particular, never
        // silently drop request_id or substitute an unreviewed paid option.
        if args.as_object().is_none_or(|fields| {
            fields.keys().any(|key| {
                // Only send reviewed data in the request body. Reject schema
                // changes that would mirror prompt or model details into headers.
                properties
                    .get(key)
                    .is_none_or(|field| field.get("x-mcp-header").is_some())
            })
        }) || schema.get("required").is_some_and(|keys| {
            keys.as_array().is_none_or(|list| {
                list.iter()
                    .any(|key| key.as_str().is_none_or(|name| args.get(name).is_none()))
            })
        }) {
            return Err(MeshyError::Protocol);
        }
        Ok(args)
    }
}

pub(super) struct Model<'a> {
    id: &'a str,
    kind: Option<&'a str>,
}

fn identifier(value: &str) -> bool {
    (1..=160).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

impl<'a> Model<'a> {
    pub(super) fn parse(value: &'a str) -> Result<Self> {
        let (id, kind) = match value.split_once(':') {
            Some((kind, id)) => (id, Some(kind)),
            None => (value, None),
        };
        if !identifier(id) || !kind.is_none_or(identifier) {
            return Err(MeshyError::Input);
        }
        Ok(Self { id, kind })
    }
}

fn body(value: &Value) -> &Value {
    ["task", "data", "result"]
        .into_iter()
        .filter_map(|name| value.get(name))
        .find(|inner| inner.is_object() || inner.is_array())
        .unwrap_or(value)
}

pub(super) fn handle(value: &Value) -> Option<String> {
    let data = body(value);
    let id = ["task_id", "id", "result"]
        .into_iter()
        .find_map(|name| data[name].as_str())
        .filter(|value| identifier(value))?;
    if let Some(kind) = data["task_type"]
        .as_str()
        .or_else(|| data["type"].as_str())
        .filter(|v| identifier(v))
    {
        Some(format!("{kind}:{id}"))
    } else {
        Some(id.to_owned())
    }
}

pub(super) fn balance(value: &Value) -> Result<String> {
    let data = body(value);
    let credits = [
        "/balance",
        "/credits",
        "/credit_balance",
        "/available_credits",
        "/balance/credits",
        "/credits/balance",
        "/credits/remaining",
    ]
    .into_iter()
    .filter_map(|key| data.pointer(key))
    .find_map(|value| {
        value
            .as_f64()
            .or_else(|| value.as_str()?.parse::<f64>().ok())
    })
    .filter(|value| value.is_finite() && value.abs() < 1e12);
    let credits = credits.ok_or(MeshyError::Protocol)?;
    let remaining = [
        "/downloads/remaining",
        "/downloads_remaining",
        "/remaining_downloads",
    ]
    .into_iter()
    .find_map(|key| data.pointer(key)?.as_u64());
    let allowance = remaining
        .map(|n| format!(" · {n} downloads left"))
        .unwrap_or_default();
    Ok(format!("Meshy connected · {credits} credits{allowance}"))
}

pub(super) fn status(value: &Value) -> Result<Task> {
    let data = body(value);
    let state = data["status"].as_str().ok_or(MeshyError::Protocol)?;
    match state.to_ascii_uppercase().as_str() {
        "SUCCEEDED" | "COMPLETED" | "SUCCESS" => Ok(Task::Ready),
        "FAILED" | "CANCELED" | "CANCELLED" | "EXPIRED" => Ok(Task::Failed),
        "PENDING" | "QUEUED" => Ok(Task::Running("Queued".into())),
        "IN_PROGRESS" | "PROCESSING" | "RUNNING" => {
            let label = match data["progress"].as_u64() {
                Some(progress @ 0..=100) => format!("Generating · {progress}%"),
                _ => "Generating".into(),
            };
            Ok(Task::Running(label))
        }
        _ => Err(MeshyError::Protocol),
    }
}

pub(super) fn models(value: &Value) -> Result<Vec<(String, String)>> {
    let data = body(value);
    let entries = data
        .as_array()
        .or_else(|| {
            ["tasks", "items", "models", "results", "list"]
                .into_iter()
                .find_map(|name| data[name].as_array())
        })
        .ok_or(MeshyError::Protocol)?;
    let mut models = Vec::new();
    for entry in entries
        .iter()
        .filter(|entry| status(entry) == Ok(Task::Ready))
        .filter(|entry| {
            // The library also contains pictures. Never offer a paid GLB
            // download when this task explicitly reports incompatible output.
            let data = body(entry);
            let kind = data["task_type"]
                .as_str()
                .or_else(|| data["type"].as_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .replace('_', "-");
            if matches!(
                kind.as_str(),
                "text-to-image" | "image-to-image" | "image" | "picture"
            ) {
                return false;
            }
            data["download_formats"].as_array().is_none_or(|formats| {
                formats
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|f| f.eq_ignore_ascii_case("glb"))
            })
        })
        .take(24)
    {
        if let Some(task) = handle(entry) {
            let mut name: String = ["name", "title", "model_name"]
                .into_iter()
                .find_map(|key| entry[key].as_str())
                .unwrap_or_default()
                .trim()
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
                .take(48)
                .collect();
            if name.trim().is_empty() {
                name = format!("Meshy model {}", models.len() + 1);
            }
            models.push((task, name));
        }
    }
    Ok(models)
}

pub(super) fn asset_url(value: &Value) -> Result<Url> {
    let data = body(value);
    let link = [
        "/download_url",
        "/url",
        "/model_url",
        "/link",
        "/model_urls/glb",
        "/rigged_character_glb_url",
        "/result/rigged_character_glb_url",
        "/glb",
        "/download/url",
    ]
    .into_iter()
    .find_map(|key| data.pointer(key)?.as_str())
    .ok_or(MeshyError::Asset)?;
    let url = Url::parse(link).map_err(|_| MeshyError::Asset)?;
    if url.scheme() != "https"
        || url.host_str() != Some("assets.meshy.ai")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return Err(MeshyError::Asset);
    }
    Ok(url)
}

pub(super) fn check_glb(bytes: &[u8]) -> Result<()> {
    let size = u32::try_from(bytes.len()).map_err(|_| MeshyError::Asset)?;
    if bytes.len() < 20
        || !bytes.starts_with(b"glTF\x02\0\0\0")
        || bytes[8..12] != size.to_le_bytes()
        || &bytes[16..20] != b"JSON"
    {
        return Err(MeshyError::Asset);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paid_calls_require_the_confirmed_idempotency_key_and_closed_inputs() -> Result<()> {
        let request_id = Uuid::from_u128(9);
        let preview = Tool::Preview {
            prompt: "camping stove",
            request_id,
        };
        assert_eq!(preview.name(), "text_to_3d_preview");
        let mut schema = json!({"properties":{"prompt":{}, "request_id":{}}});
        assert_eq!(
            preview.arguments(&schema)?,
            json!({"prompt":"camping stove","request_id":request_id})
        );
        schema["required"] = json!(["unknown"]);
        assert_eq!(preview.arguments(&schema), Err(MeshyError::Protocol));
        assert_eq!(
            preview.arguments(&json!({"properties":{"prompt":{}}})),
            Err(MeshyError::Protocol)
        );
        assert_eq!(
            preview.arguments(
                &json!({"properties":{"prompt":{"x-mcp-header":"prompt"},"request_id":{}}})
            ),
            Err(MeshyError::Protocol)
        );
        let refine = Tool::Refine {
            model: Model::parse("preview:task-1")?,
            request_id,
        };
        let args =
            refine.arguments(&json!({"properties":{"preview_task_id":{},"request_id":{}}}))?;
        assert_eq!(
            args,
            json!({"preview_task_id":"task-1","request_id":request_id})
        );
        Ok(())
    }

    #[test]
    fn rigging_binds_only_the_confirmed_textured_task_and_retry_id() -> Result<()> {
        let request_id = Uuid::new_v4();
        let rig = Tool::Rig {
            model: Model::parse("refine:my-task")?,
            request_id,
        };
        assert_eq!(rig.name(), "rig_model");
        let schema = json!({"properties":{"input_task_id":{},"request_id":{},"skeleton_template":{},"height_meters":{}}});
        assert_eq!(
            rig.arguments(&schema)?,
            json!({"input_task_id":"my-task","request_id":request_id,"skeleton_template":"mixamo","height_meters":1.75})
        );
        assert_eq!(
            rig.arguments(&json!({"properties":{"input_task_id":{}}})),
            Err(MeshyError::Protocol)
        );
        assert_eq!(
            rig.arguments(
                &json!({"properties":{"input_task_id":{"x-mcp-header":"bad"},"request_id":{}}})
            ),
            Err(MeshyError::Protocol)
        );
        Ok(())
    }

    #[test]
    fn model_list_filters_jobs_and_binds_download_to_the_selected_model() -> Result<()> {
        let items = models(&json!({"tasks":[
            {"task_id":"1","status":"FAILED"},
            {"task_id":"2","task_type":"text-to-3d","status":"SUCCEEDED","name":"Stove\n\u{202e}A"},
            {"task_id":"3","status":"PENDING"},
            {"task_id":"4","task_type":"text_to_image","status":"SUCCEEDED"},
            {"task_id":"5","status":"SUCCEEDED","download_formats":["STL"]},
            {"task_id":"https://example.org","status":"SUCCEEDED"}
        ]}))?;
        assert_eq!(
            items,
            vec![("text-to-3d:2".to_owned(), "StoveA".to_owned())]
        );
        let download = Tool::Download(Model::parse(&items[0].0)?);
        let args = download.arguments(
            &json!({"properties":{"task_id":{},"task_type":{},"format":{"enum":["GLB","FBX"]}}}),
        )?;
        assert_eq!(
            args,
            json!({"task_id":"2","task_type":"text-to-3d","format":"GLB"})
        );
        Ok(())
    }

    #[test]
    fn only_trusted_https_asset_links_and_glb_headers_pass() -> Result<()> {
        let allowed = json!({"download_url":"https://assets.meshy.ai/model.glb?token=test"});
        assert_eq!(asset_url(&allowed)?.host_str(), Some("assets.meshy.ai"));
        for link in [
            "https://assets.meshy.ai.bad.example/model.glb",
            "https://private@assets.meshy.ai/model.glb",
            "http://assets.meshy.ai/model.glb",
            "https://assets.meshy.ai:8443/model.glb",
            "https://127.0.0.1/model.glb",
        ] {
            assert_eq!(asset_url(&json!({"url": link})), Err(MeshyError::Asset));
        }
        let header = b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ";
        assert_eq!(check_glb(header), Ok(()));
        assert_eq!(check_glb(&header[..21]), Err(MeshyError::Asset));
        assert_eq!(check_glb(b"glTF"), Err(MeshyError::Asset));
        Ok(())
    }

    #[test]
    fn balance_and_progress_are_derived_from_typed_data_only() -> Result<()> {
        assert_eq!(
            balance(&json!({"balance": 0, "note":"test-sentinel"}))?,
            "Meshy connected · 0 credits"
        );
        assert_eq!(
            balance(&json!({"credits":"test-sentinel"})),
            Err(MeshyError::Protocol)
        );
        assert_eq!(
            balance(&json!({"downloads":null,"other_prices":null})),
            Err(MeshyError::Protocol)
        );
        assert_eq!(
            balance(&json!({"balance":120,"downloads":{"remaining":3}}))?,
            "Meshy connected · 120 credits · 3 downloads left"
        );
        assert_eq!(
            status(&json!({"status":"IN_PROGRESS", "progress":55}))?,
            Task::Running("Generating · 55%".into())
        );
        assert_eq!(status(&json!({"status":"SUCCEEDED"}))?, Task::Ready);
        assert_eq!(status(&json!({"status":"CANCELED"}))?, Task::Failed);
        assert_eq!(
            status(&json!({"status":"unknown"})),
            Err(MeshyError::Protocol)
        );
        Ok(())
    }
}

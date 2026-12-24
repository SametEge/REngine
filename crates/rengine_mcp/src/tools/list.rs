//! The list of tools as an agent sees it.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{CallError, schema};

/// Largest JSON text of the arguments of one call.
const MAX_ARGUMENTS: usize = 256 << 10;

/// One tool as an agent sees it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// Name in a call.
    pub name: String,
    /// Name for people.
    pub title: String,
    /// Explanation for the model.
    pub description: String,
    /// It does not change the project or the editor.
    pub read_only: bool,
    /// Calling it twice has the same effect as calling it once.
    pub idempotent: bool,
    input: Value,
    output: Value,
}

/// `tools.json` is the only place that describes the tools. The tests compare it with the types.
static TOOLS: LazyLock<Vec<Tool>> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).unwrap_or_default());

/// Every tool, always in the same order.
pub fn list() -> &'static [Tool] {
    &TOOLS
}

impl Tool {
    /// Schema of the arguments.
    pub fn input(&self) -> Value {
        schema::published(&self.input)
    }

    /// Schema of the result.
    pub fn output(&self) -> &Value {
        &self.output
    }

    /// Hints for the agent. Nothing here ever reaches the network. A preview needs the consent
    /// of the user before it changes something, therefore no tool is destructive by itself.
    pub fn annotations(&self) -> Value {
        json!({
            "title": self.title,
            "readOnlyHint": self.read_only,
            "destructiveHint": false,
            "idempotentHint": self.idempotent,
            "openWorldHint": false,
        })
    }

    /// Check the arguments of a call and bring them into the form that the types expect.
    pub fn check(&self, arguments: Option<Value>) -> Result<Value, CallError> {
        let mut arguments = arguments.unwrap_or(Value::Null);
        if arguments.is_null() {
            arguments = json!({});
        }
        let mut size = Counter(0);
        if serde_json::to_writer(&mut size, &arguments).is_err() {
            return Err(CallError::Input(
                "The call is too large. Split the work into several calls.".to_owned(),
            ));
        }
        schema::drop_nulls(&mut arguments);
        schema::check(&self.input, &mut arguments).map_err(CallError::Input)?;
        Ok(arguments)
    }
}

/// Counts instead of storing, and stops at the limit.
struct Counter(usize);

impl std::io::Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        if self.0 > MAX_ARGUMENTS {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

//! Changes the list of servers in the settings of Codex and keeps every other byte, comments
//! included.

use serde_json::{Map, Value};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, value};

use super::{Format, SERVER, rest};

const SERVERS: &str = "mcp_servers";

pub(super) struct Toml;

impl Format for Toml {
    fn get(&self, text: &str) -> Result<Option<Value>, ()> {
        match read(&Text::new(text).body)?.get(SERVERS) {
            None => Ok(None),
            Some(Value::Object(all)) => Ok(all.get(SERVER).cloned()),
            Some(_) => Err(()),
        }
    }

    fn set(&self, text: &str, entry: &Map<String, Value>) -> Result<String, ()> {
        let text = Text::new(text);
        let before = read(&text.body)?;
        let mut document = text.document()?;
        let servers = document.get_mut(SERVERS);
        let inline = servers.as_ref().is_some_and(|item| item.is_inline_table());
        let servers = match servers {
            Some(item) => Some(item.as_table_like_mut().ok_or(())?),
            None => None,
        };
        let new = match servers {
            Some(servers) if inline || servers.contains_key(SERVER) => {
                if let Some(old) = servers.get_mut(SERVER) {
                    let old = old.as_table_like_mut().ok_or(())?;
                    let gone = old.iter().map(|(key, _)| key.to_owned());
                    let gone: Vec<_> = gone.filter(|key| !entry.contains_key(key)).collect();
                    for key in gone {
                        old.remove(&key);
                    }
                    fill(old, entry, &before[SERVERS][SERVER])?;
                } else {
                    let mut new = InlineTable::new();
                    fill(&mut new, entry, &Value::Null)?;
                    servers.insert(SERVER, value(new));
                }
                document.to_string()
            }
            // A table at the end of the file is always possible and moves nothing.
            _ => {
                let mut new = Table::new();
                fill(&mut new, entry, &Value::Null)?;
                let space = if text.body.is_empty() { "" } else { "\n" };
                format!("{}{space}[{SERVERS}.{SERVER}]\n{new}", text.body)
            }
        };
        let after = read(&new)?;
        if after[SERVERS][SERVER] != Value::Object(entry.clone())
            || rest(after, SERVERS) != rest(before, SERVERS)
        {
            return Err(());
        }
        Ok(text.finish(&new))
    }

    fn unset(&self, text: &str) -> Result<String, ()> {
        let text = Text::new(text);
        let before = read(&text.body)?;
        let mut document = text.document()?;
        let old = document
            .get_mut(SERVERS)
            .and_then(Item::as_table_like_mut)
            .and_then(|servers| servers.remove(SERVER))
            .ok_or(())?;
        // Comments and blank lines above a table belong to it. Those of the user stay, and only
        // the blank line from REngine goes. They were at the end of the file before.
        let above = old
            .as_table()
            .and_then(|table| table.decor().prefix()?.as_str())
            .map(|above| above.strip_suffix('\n').unwrap_or(above))
            .unwrap_or_default();
        let new = format!("{document}{above}");
        let after = read(&new)?;
        if after[SERVERS].get(SERVER).is_some() || rest(after, SERVERS) != rest(before, SERVERS) {
            return Err(());
        }
        Ok(text.finish(&new))
    }

    fn blank(&self, text: &str) -> bool {
        Text::new(text).body.trim().is_empty()
    }
}

/// The parser works with plain line breaks. The ones of the user come back at the end.
struct Text<'a> {
    mark: &'a str,
    body: String,
    windows: bool,
}

impl<'a> Text<'a> {
    fn new(text: &'a str) -> Self {
        let (mark, body) = text.split_at(if text.starts_with('\u{feff}') { 3 } else { 0 });
        let windows = body.contains("\r\n");
        let mut body = body.replace("\r\n", "\n");
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        Self {
            mark,
            body,
            windows,
        }
    }

    /// The document writes back exactly what it has read, otherwise it is not changed.
    fn document(&self) -> Result<DocumentMut, ()> {
        let document: DocumentMut = self.body.parse().map_err(drop)?;
        (document.to_string() == self.body)
            .then_some(document)
            .ok_or(())
    }

    fn finish(&self, new: &str) -> String {
        if self.windows {
            format!("{}{}", self.mark, new.replace('\n', "\r\n"))
        } else {
            format!("{}{new}", self.mark)
        }
    }
}

/// The content without its layout.
fn read(text: &str) -> Result<Value, ()> {
    toml_edit::de::from_str(text).map_err(drop)
}

/// Write the values and leave equal ones alone, together with their spelling and comments.
fn fill(table: &mut dyn TableLike, entry: &Map<String, Value>, old: &Value) -> Result<(), ()> {
    for (key, new) in entry {
        if old.get(key) != Some(new) {
            table.insert(key, Item::Value(plain(new)?));
        }
    }
    Ok(())
}

fn plain(new: &Value) -> Result<toml_edit::Value, ()> {
    Ok(match new {
        Value::String(text) => text.as_str().into(),
        Value::Bool(on) => (*on).into(),
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(whole), _) => whole.into(),
            (None, Some(number)) => number.into(),
            (None, None) => return Err(()),
        },
        Value::Array(items) => items
            .iter()
            .map(plain)
            .collect::<Result<Array, ()>>()?
            .into(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| Ok((key.as_str(), plain(value)?)))
            .collect::<Result<InlineTable, ()>>()?
            .into(),
        Value::Null => return Err(()),
    })
}

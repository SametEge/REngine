//! Changes the list of servers in a JSON file and keeps every other byte.
//!
//! Writing the parsed file again would sort its keys and lose the layout of the user. Instead
//! the place of the entry is found in the text, and the result is parsed once more to prove
//! that nothing else has changed.

use std::ops::Range;

use serde::Serialize;
use serde_json::{Map, Value, json, ser::PrettyFormatter};

use super::{Format, SERVER, rest};

const SERVERS: &str = "mcpServers";

pub(super) struct Json;

impl Format for Json {
    fn get(&self, text: &str) -> Result<Option<Value>, ()> {
        match parse(split(text).1)?.get(SERVERS) {
            None => Ok(None),
            Some(Value::Object(all)) => Ok(all.get(SERVER).cloned()),
            Some(_) => Err(()),
        }
    }

    fn set(&self, text: &str, entry: &Map<String, Value>) -> Result<String, ()> {
        let entry = Value::Object(entry.clone());
        let (mark, body) = split(text);
        let before = parse(body)?;
        if body.trim().is_empty() {
            let settings = json!({SERVERS: {SERVER: entry}});
            return Ok(format!("{mark}{}\n", pretty(&settings, "  ", "\n")?));
        }
        let root = Object::read(body, 0)?;
        let new = match root.member(SERVERS) {
            None => root.with(body, SERVERS, &json!({SERVER: entry}))?,
            Some(servers) => {
                let servers = Object::read(body, servers.value.start)?;
                match servers.member(SERVER) {
                    None => servers.with(body, SERVER, &entry)?,
                    Some(old) => {
                        let value = if body[old.value.clone()].contains('\n') {
                            let lines = format!("{}{}", newline(body), margin(body, old.key.start));
                            pretty(&entry, unit(body), &lines)?
                        } else {
                            entry.to_string()
                        };
                        spliced(body, old.value.clone(), &value)
                    }
                }
            }
        };
        let after = parse(&new)?;
        if after[SERVERS][SERVER] != entry || rest(after, SERVERS) != rest(before, SERVERS) {
            return Err(());
        }
        Ok(format!("{mark}{new}"))
    }

    fn unset(&self, text: &str) -> Result<String, ()> {
        let (mark, body) = split(text);
        let before = parse(body)?;
        let root = Object::read(body, 0)?;
        let servers = root.member(SERVERS).ok_or(())?;
        let servers = Object::read(body, servers.value.start)?;
        let all = &servers.members;
        let at = all.iter().position(|m| m.name == SERVER).ok_or(())?;
        // The comma goes together with the entry.
        let cut = match (
            at.checked_sub(1).and_then(|at| all.get(at)),
            all.get(at + 1),
        ) {
            (Some(previous), _) => previous.value.end..all[at].value.end,
            (None, Some(next)) => all[at].key.start..next.key.start,
            (None, None) => servers.open + 1..servers.close,
        };
        let new = spliced(body, cut, "");
        let after = parse(&new)?;
        if after[SERVERS].get(SERVER).is_some() || rest(after, SERVERS) != rest(before, SERVERS) {
            return Err(());
        }
        Ok(format!("{mark}{new}"))
    }

    fn blank(&self, text: &str) -> bool {
        parse(split(text).1).is_ok_and(|settings| rest(settings, SERVERS) == json!({}))
    }
}

/// Some editors on Windows begin a file with a byte order mark.
fn split(text: &str) -> (&str, &str) {
    text.split_at(if text.starts_with('\u{feff}') { 3 } else { 0 })
}

/// An empty file counts as empty settings.
fn parse(text: &str) -> Result<Value, ()> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str(text) {
        Ok(settings @ Value::Object(_)) => Ok(settings),
        _ => Err(()),
    }
}

fn spliced(text: &str, range: Range<usize>, new: &str) -> String {
    [&text[..range.start], new, &text[range.end..]].concat()
}

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// White space at the beginning of the line around a position.
fn margin(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |at| at + 1)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// One step of indentation, as the first indented line has it.
fn unit(text: &str) -> &str {
    text.lines()
        .map(|line| margin(line, 0))
        .find(|margin| !margin.is_empty() && margin.len() <= 8)
        .unwrap_or("  ")
}

/// JSON over several lines. Every line break is followed by the indentation of the place.
fn pretty(value: &Value, unit: &str, lines: &str) -> Result<String, ()> {
    let mut out = Vec::new();
    let format = PrettyFormatter::with_indent(unit.as_bytes());
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut out, format,
        ))
        .map_err(drop)?;
    // A line break inside a string is written as an escape and stays.
    Ok(String::from_utf8(out).map_err(drop)?.replace('\n', lines))
}

struct Member {
    name: String,
    key: Range<usize>,
    value: Range<usize>,
}

/// Places of the members of one object in a text that is known to be valid.
struct Object {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

impl Object {
    fn read(text: &str, at: usize) -> Result<Self, ()> {
        let bytes = text.as_bytes();
        let open = space(bytes, at);
        if bytes.get(open) != Some(&b'{') {
            return Err(());
        }
        let mut at = open + 1;
        let mut members = Vec::new();
        loop {
            at = space(bytes, at);
            match bytes.get(at) {
                Some(b'}') => {
                    return Ok(Self {
                        open,
                        close: at,
                        members,
                    });
                }
                Some(b',') => at += 1,
                Some(b'"') => {
                    let key = at..string(bytes, at)?;
                    at = space(bytes, key.end);
                    if bytes.get(at) != Some(&b':') {
                        return Err(());
                    }
                    let start = space(bytes, at + 1);
                    let value = start..value(bytes, start)?;
                    at = value.end;
                    members.push(Member {
                        name: serde_json::from_str(&text[key.clone()]).map_err(drop)?,
                        key,
                        value,
                    });
                }
                _ => return Err(()),
            }
        }
    }

    fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|member| member.name == name)
    }

    /// The text with one more member at the end of this object.
    fn with(&self, text: &str, name: &str, value: &Value) -> Result<String, ()> {
        let newline = newline(text);
        let (Some(first), Some(last)) = (self.members.first(), self.members.last()) else {
            let outer = margin(text, self.open);
            let inner = format!("{newline}{outer}{}", unit(text));
            let value = pretty(value, unit(text), &inner)?;
            let member = format!("{inner}\"{name}\": {value}{newline}{outer}");
            return Ok(spliced(text, self.open + 1..self.close, &member));
        };
        let end = last.value.end..last.value.end;
        if !text[self.open..first.key.start].contains('\n') {
            return Ok(spliced(text, end, &format!(", \"{name}\": {value}")));
        }
        let lines = format!("{newline}{}", margin(text, first.key.start));
        let value = pretty(value, unit(text), &lines)?;
        Ok(spliced(text, end, &format!(",{lines}\"{name}\": {value}")))
    }
}

fn space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Position behind the string that begins here.
fn string(bytes: &[u8], mut at: usize) -> Result<usize, ()> {
    loop {
        at += 1;
        match bytes.get(at) {
            Some(b'"') => return Ok(at + 1),
            Some(b'\\') => at += 1,
            Some(_) => {}
            None => return Err(()),
        }
    }
}

/// Position behind the value that begins here.
fn value(bytes: &[u8], mut at: usize) -> Result<usize, ()> {
    let mut depth = 0_usize;
    loop {
        match bytes.get(at) {
            Some(b'"') => at = string(bytes, at)?,
            Some(b'{' | b'[') => {
                depth += 1;
                at += 1;
            }
            Some(b'}' | b']') => {
                depth = depth.checked_sub(1).ok_or(())?;
                at += 1;
            }
            // A number, true, false or null ends where something else begins.
            Some(_) => {
                at += 1;
                let plain = |b: &u8| !b.is_ascii_whitespace() && !b",]}[{\":".contains(b);
                if depth == 0 {
                    while bytes.get(at).is_some_and(plain) {
                        at += 1;
                    }
                }
            }
            None => return Err(()),
        }
        if depth == 0 {
            return Ok(at);
        }
    }
}

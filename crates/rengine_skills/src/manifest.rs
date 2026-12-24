//! The YAML header of `SKILL.md`.

use std::{collections::BTreeSet, fmt};

use serde::{Deserializer, de};

use crate::{Error, Result, Tool, name, text, tools};

const MAX_HEADER: usize = 16 << 10;

/// Checked header of a skill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Command name, unique in a project.
    pub name: String,
    /// What the skill does and when to use it, on one line.
    pub description: String,
    /// Version label chosen by its author, if any.
    pub version: Option<String>,
    /// Name given as the author. Nobody has verified it.
    pub author: Option<String>,
    /// License name or file.
    pub license: Option<String>,
    /// Environment the skill was written for.
    pub compatibility: Option<String>,
    /// Editor tools the skill may use in proposals. It never gets more than these.
    pub tools: BTreeSet<Tool>,
    /// Whether the header names at least one editor tool itself.
    pub explicit: bool,
    /// Requested tools of other programs. REngine does not have them.
    pub blocked: Vec<String>,
}

/// Separate the header from the instructions.
pub(crate) fn split(text: &str) -> Result<(&str, &str)> {
    let rest = text.strip_prefix("---\n").ok_or(Error::Header)?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Ok((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
        if at > MAX_HEADER {
            break;
        }
    }
    Err(Error::Header)
}

impl Manifest {
    pub(crate) fn parse(header: &str) -> Result<Self> {
        let raw = decode(header)?;
        // Escapes in quoted values can produce characters that the file itself does not show.
        let visible = |value: &str| {
            if text::hides(value) {
                Err(Error::Hidden("SKILL.md".into()))
            } else {
                Ok(())
            }
        };
        let name = raw.name.ok_or(Error::Header)?;
        visible(&name)?;
        let name = name.trim();
        if !name::is_valid(name) {
            return Err(Error::Name(text::line(name, 48)));
        }
        let description = raw.description.ok_or(Error::Header)?;
        visible(&description)?;
        let description = text::line(&description, usize::MAX);
        if !(1..=1024).contains(&description.chars().count()) {
            return Err(Error::Description);
        }
        let label = |value: Option<String>, limit| -> Result<Option<String>> {
            let Some(value) = value else { return Ok(None) };
            visible(&value)?;
            let value = text::line(&value, limit);
            Ok((!value.is_empty()).then_some(value))
        };
        for entry in &raw.tools {
            visible(entry)?;
        }
        let requested = raw.tools.iter().flat_map(|entry| tools::split(entry));
        let (mut tools, blocked) = tools::sort(requested);
        let explicit = !tools.is_empty();
        if !explicit {
            tools.extend(Tool::BASIC);
        }
        Ok(Self {
            name: name.into(),
            description,
            version: label(raw.version, 32)?,
            author: label(raw.author, 60)?,
            license: label(raw.license, 120)?,
            compatibility: label(raw.compatibility, 500)?,
            tools,
            explicit,
            blocked,
        })
    }
}

/// Values as they stand in the file.
#[derive(Default)]
struct Raw {
    name: Option<String>,
    description: Option<String>,
    license: Option<String>,
    compatibility: Option<String>,
    version: Option<String>,
    author: Option<String>,
    tools: Vec<String>,
}

/// Published skills often forget the quotes around a sentence with a colon, or give an
/// optional label another shape. Neither changes what the skill does, so both are accepted.
/// The error names the line of the first attempt.
fn decode(header: &str) -> Result<Raw> {
    read(header, true).or_else(|line| {
        let fixed = quoted(header);
        read(&fixed, true)
            .or_else(|_| read(header, false))
            .or_else(|_| read(&fixed, false))
            .map_err(|_| Error::Yaml(line))
    })
}

/// The limits are far above any real header. Aliases have no use here, so expansion stays
/// tiny. Without `labels`, only the name, the description and the tools are read.
fn read(header: &str, labels: bool) -> std::result::Result<Raw, u64> {
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_events: 4096,
            max_nodes: 2048,
            max_depth: 16,
            max_aliases: 16,
            max_anchors: 16,
            max_documents: 1,
            max_merge_keys: 0,
            max_total_scalar_bytes: MAX_HEADER * 2,
            max_inclusion_depth: 0,
        },
        alias_limits: serde_saphyr::alias_limits! {
            max_total_replayed_events: 256,
            max_replay_stack_depth: 4,
            max_alias_expansions_per_anchor: 16,
        },
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        with_snippet: false,
    };
    serde_saphyr::with_deserializer_from_str_with_options(header, options, |yaml| {
        yaml.deserialize_map(Header { labels })
    })
    .map_err(|error| {
        // The opening line of the header comes first in the file.
        error.location().map_or(1, |at| at.line()) + 1
    })
}

/// Put quotes around plain values that stand on one line. Values of other programs are never
/// used, so their lists become text as well.
fn quoted(header: &str) -> String {
    let mut out = String::with_capacity(header.len() + 64);
    let mut lines = header.lines().peekable();
    while let Some(line) = lines.next() {
        let alone = !lines
            .peek()
            .is_some_and(|next| next.starts_with([' ', '\t']));
        let pair = line.split_once(": ").filter(|(key, value)| {
            let value = value.trim_start();
            let word = !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
            let list =
                matches!(*key, "allowed-tools" | "metadata") && value.starts_with(['[', '{']);
            alone
                && word
                && !list
                && !value.is_empty()
                && !value.starts_with(['"', '\'', '|', '>', '&', '*', '!', '#'])
        });
        match pair {
            Some((key, value)) => {
                // A comment ends the value in both forms.
                let value = value.split(" #").next().unwrap_or(value).trim();
                out.push_str(&format!("{key}: '{}'", value.replace('\'', "''")));
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

struct Header {
    labels: bool,
}

impl<'de> de::Visitor<'de> for Header {
    type Value = Raw;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a skill header")
    }

    fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<Raw, A::Error> {
        let mut raw = Raw::default();
        // Not part of the format, but common. The labels under metadata win.
        let (mut version, mut author) = (None, None);
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "name" => raw.name = map.next_value()?,
                "description" => raw.description = map.next_value()?,
                "allowed-tools" => raw.tools = map.next_value::<Requests>()?.0,
                "license" if self.labels => raw.license = map.next_value()?,
                "compatibility" if self.labels => raw.compatibility = map.next_value()?,
                "version" if self.labels => version = map.next_value()?,
                "author" if self.labels => author = map.next_value()?,
                "metadata" if self.labels => {
                    let labels = map.next_value::<Option<Labels>>()?.unwrap_or_default();
                    raw.version = labels.version;
                    raw.author = labels.author;
                }
                _ => {
                    map.next_value::<de::IgnoredAny>()?;
                }
            }
        }
        raw.version = raw.version.or(version);
        raw.author = raw.author.or(author);
        Ok(raw)
    }
}

/// The two labels worth showing. The rest of `metadata` belongs to other programs.
#[derive(Default, serde::Deserialize)]
struct Labels {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    author: Option<String>,
}

/// The format asks for one string. Lists are common in published skills.
struct Requests(Vec<String>);

impl<'de> de::Deserialize<'de> for Requests {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Names;
        impl<'de> de::Visitor<'de> for Names {
            type Value = Requests;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("tool names")
            }

            fn visit_str<E>(self, value: &str) -> std::result::Result<Requests, E> {
                Ok(Requests(vec![value.into()]))
            }

            fn visit_unit<E>(self) -> std::result::Result<Requests, E> {
                Ok(Requests(Vec::new()))
            }

            fn visit_seq<A: de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Requests, A::Error> {
                let mut out = Vec::new();
                while let Some(value) = seq.next_element()? {
                    out.push(value);
                }
                Ok(Requests(out))
            }
        }
        deserializer.deserialize_any(Names)
    }
}

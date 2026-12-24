//! Search the finished files for keys and for places of the computer that built them.
//!
//! Only known shapes and known values are found. A clean result means that none of them is there.

use std::{collections::BTreeSet, path::PathBuf};

/// Starts of keys of the services that REngine works with, and how many characters follow.
const KEYS: [(&str, usize); 14] = [
    ("sk-", 20),
    ("AIza", 35),
    ("msy_", 20),
    ("gsk_", 30),
    ("xai-", 30),
    ("hf_", 30),
    ("AKIA", 16),
    ("ghp_", 30),
    ("gho_", 30),
    ("ghs_", 30),
    ("github_pat_", 30),
    ("glpat-", 18),
    ("xoxb-", 20),
    ("xoxp-", 20),
];
const PRIVATE_KEY: &[u8] = b"PRIVATE KEY-----";

/// A text that no finished file may contain.
struct Needle {
    /// Name for the message. The text itself is never printed.
    name: String,
    /// The text in lower case.
    bytes: Vec<u8>,
}

/// Everything that is searched.
pub struct Scanner {
    needles: Vec<Needle>,
    /// Needles by their first byte.
    starts: Vec<Vec<usize>>,
}

impl Scanner {
    /// Search for folders of this computer and for private values, each with its name.
    pub fn new(places: &[(&str, PathBuf)], values: &[(String, String)]) -> Self {
        let mut needles = vec![];
        let mut add = |name: &str, text: &str| {
            let text = text.to_ascii_lowercase();
            // Windows itself stores two bytes for each character.
            let wide = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for bytes in [text.clone().into_bytes(), wide] {
                needles.push(Needle {
                    name: name.into(),
                    bytes,
                });
            }
        };
        for (name, place) in places {
            let text = place.to_string_lossy();
            for form in [
                text.replace('/', r"\"),
                text.replace('\\', "/"),
                text.replace(['/', '\\'], r"\\"),
            ] {
                add(name, &form);
            }
        }
        for (name, value) in values {
            add(name, value);
        }
        let mut starts = vec![vec![]; 256];
        for (n, needle) in needles.iter().enumerate() {
            starts[usize::from(needle.bytes[0])].push(n);
        }
        Self { needles, starts }
    }

    /// Names of everything private in a file.
    pub fn find(&self, bytes: &[u8]) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for (at, byte) in bytes.iter().enumerate() {
            for n in &self.starts[usize::from(byte.to_ascii_lowercase())] {
                let needle = &self.needles[*n];
                let text = bytes.get(at..at + needle.bytes.len());
                if text.is_some_and(|t| t.eq_ignore_ascii_case(&needle.bytes)) {
                    found.insert(needle.name.clone());
                }
            }
        }
        if let Some(start) = key(bytes) {
            found.insert(format!("a key that starts with {start}"));
        }
        if private_key(bytes) {
            found.insert("a private key".into());
        }
        found
    }
}

/// A private key has data on the line after its header. The header alone is what a search looks for:
/// the editor carries it for the check before an export.
fn private_key(bytes: &[u8]) -> bool {
    let headers = bytes.windows(PRIVATE_KEY.len()).enumerate();
    headers.filter(|(_, w)| *w == PRIVATE_KEY).any(|(at, _)| {
        let mut rest = &bytes[at + PRIVATE_KEY.len()..];
        let mut lines = 0;
        while let [b'\r' | b'\n', next @ ..] | [b'\\', b'r' | b'n', next @ ..] = rest {
            rest = next;
            lines += 1;
        }
        lines > 0 && rest.len() >= 4 && rest[..4].iter().all(u8::is_ascii_alphanumeric)
    })
}

/// Start of the first text that looks like a key.
fn key(bytes: &[u8]) -> Option<&'static str> {
    let part = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
    let mut at = 0;
    while let Some(start) = bytes[at..].iter().position(part) {
        at += start;
        let length = bytes[at..].iter().take_while(|b| part(b)).count();
        let word = &bytes[at..at + length];
        at += length;
        // Longer runs are embedded data, where every short sequence appears by chance.
        if !(16..=256).contains(&length) {
            continue;
        }
        for (start, rest) in KEYS {
            let found = word.windows(start.len()).enumerate().any(|(n, w)| {
                let tail = &word[n + w.len()..];
                w == start.as_bytes()
                    && (n == 0 || !word[n - 1].is_ascii_alphanumeric())
                    && tail.len() >= rest
                    && tail.iter().any(u8::is_ascii_digit)
                    && tail.iter().any(u8::is_ascii_alphabetic)
            });
            if found {
                return Some(start);
            }
        }
    }
    None
}

/// Private values of this process, by the names of their variables. Short ones appear by chance.
pub fn private_values(variables: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    const PRIVATE: [&str; 5] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"];
    variables
        .filter(|(name, value)| {
            let upper = name.to_ascii_uppercase();
            let value = value.trim();
            let private = PRIVATE.iter().any(|word| upper.contains(word));
            // A name such as WORKSTATION is also a word.
            let computer = upper == "COMPUTERNAME"
                && value.len() >= 6
                && value.contains(|c: char| c.is_ascii_digit() || c == '-');
            computer || (private && value.len() >= 12)
        })
        .map(|(name, value)| (format!("the value of {name}"), value.trim().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assembled here, so that no scanner takes this file for a leak.
    fn fake(start: &str) -> String {
        format!("{start}{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8")
    }

    fn scanner() -> Scanner {
        let place = PathBuf::from(r"C:\Users\Ayşe Nur");
        let value = (
            "the value of MESHY_API_KEY".to_owned(),
            "Abc-123-xyz-789".to_owned(),
        );
        Scanner::new(&[("home folder", place)], &[value])
    }

    #[test]
    fn a_folder_is_found_in_every_spelling() {
        let scanner = scanner();
        let wide: Vec<_> = r"c:\users\Ayşe Nur\x"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for text in [
            r"at C:\Users\Ayşe Nur\.cargo\lib.rs".as_bytes(),
            "file:///C:/Users/Ayşe Nur/oyun".as_bytes(),
            r#"{"a":"c:\\users\\Ayşe Nur\\b"}"#.as_bytes(),
            &wide,
        ] {
            assert_eq!(
                scanner.find(text),
                BTreeSet::from(["home folder".to_owned()])
            );
        }
        for text in ["Users / Ayşe Nur", r"C:\Users\Ayşe", "Ayşe Nur", ""] {
            assert!(scanner.find(text.as_bytes()).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_value_is_named_but_never_repeated() {
        let found = scanner().find(b"\0token=Abc-123-xyz-789\0");
        assert_eq!(
            found,
            BTreeSet::from(["the value of MESHY_API_KEY".to_owned()])
        );
        let variables = [
            ("MESHY_API_KEY", " Abc-123-xyz-789 "),
            ("Github_Token", "0123456789abcdef"),
            ("DB_PASSWORD", "short"),
            ("COMPUTERNAME", "DESKTOP-1A2B3C"),
            ("PATH", r"C:\Windows;C:\Windows\System32"),
            ("KEYBOARD", "tr"),
        ];
        let variables = variables.map(|(a, b)| (a.to_owned(), b.to_owned()));
        let values = private_values(variables.into_iter());
        let names: Vec<_> = values.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "the value of MESHY_API_KEY",
                "the value of Github_Token",
                "the value of COMPUTERNAME"
            ]
        );
        assert_eq!(values[0].1, "Abc-123-xyz-789");
    }

    #[test]
    fn keys_are_found_and_words_are_not() {
        let scanner = scanner();
        for start in [
            "sk-",
            "sk-ant-api03-",
            "AIza",
            "msy_",
            "ghp_",
            "github_pat_",
        ] {
            for text in [
                format!("\"{}\"", fake(start)),
                format!("key={}\n", fake(start)),
            ] {
                assert_eq!(scanner.find(text.as_bytes()).len(), 1, "{start}");
            }
        }
        let header = ["-----BEGIN RSA ", "PRIVATE ", "KEY-----"].concat();
        for data in ["\nMIIB", "\r\nMIIB", "\\nMIIB", "\nProc-Type: 4,ENCRYPTED"] {
            let pem = format!("{header}{data}");
            assert_eq!(scanner.find(pem.as_bytes()).len(), 1, "{data:?}");
        }
        for other in ["", "\n", "a file name", "\0\nMIIB"] {
            let pattern = format!("{header}{other}");
            assert!(scanner.find(pattern.as_bytes()).is_empty(), "{other:?}");
        }
        for text in [
            "Task-force-of-the-long-winter-evening-2026",
            "sk-short",
            "risk-0123456789012345678901234567890a",
            "sk-ant-… paste your key here",
            "-----BEGIN CERTIFICATE-----",
        ] {
            assert!(scanner.find(text.as_bytes()).is_empty(), "{text}");
        }
        // The middle of a long encoded picture can look like anything.
        let data = format!("{}-{}", "Zm9v".repeat(80), fake("AIza"));
        assert!(scanner.find(data.as_bytes()).is_empty());
    }
}

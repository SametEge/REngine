//! Search for keys and private details in the files of a game.
//!
//! Only well-known shapes are recognized. A clean result means that none of them was found.

use crate::issue::Secret;

/// Longest run of letters and digits that can still be a key. Longer ones are embedded data,
/// where every short sequence appears by chance.
const LONGEST: usize = 256;

struct Shape {
    start: &'static [u8],
    /// Characters after the start.
    length: usize,
    kind: Secret,
}

const fn shape(start: &'static [u8], length: usize, kind: Secret) -> Shape {
    Shape {
        start,
        length,
        kind,
    }
}

const SHAPES: &[Shape] = &[
    shape(b"sk-", 20, Secret::Service),
    shape(b"AIza", 35, Secret::Service),
    shape(b"msy_", 20, Secret::Service),
    shape(b"gsk_", 30, Secret::Service),
    shape(b"xai-", 30, Secret::Service),
    shape(b"hf_", 30, Secret::Service),
    shape(b"AKIA", 16, Secret::Service),
    shape(b"ghp_", 30, Secret::Token),
    shape(b"gho_", 30, Secret::Token),
    shape(b"ghs_", 30, Secret::Token),
    shape(b"github_pat_", 30, Secret::Token),
    shape(b"glpat-", 18, Secret::Token),
    shape(b"xoxb-", 20, Secret::Token),
    shape(b"xoxp-", 20, Secret::Token),
];

fn part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_-+/=".contains(&byte)
}

/// The first key-like text in a file.
pub(crate) fn find(bytes: &[u8]) -> Option<Secret> {
    let mut at = 0;
    while at < bytes.len() {
        if !part(bytes[at]) {
            at += 1;
            continue;
        }
        let length = bytes[at..].iter().take_while(|b| part(**b)).count();
        let word = &bytes[at..at + length];
        at += length;
        if (16..=LONGEST).contains(&length) {
            if let Some(kind) = key(word) {
                return Some(kind);
            }
            // A token of three dotted parts starts with an encoded "{" twice.
            if word.starts_with(b"eyJ") && bytes[at..].starts_with(b".eyJ") {
                return Some(Secret::Token);
            }
        }
        if word.starts_with(b"-----BEGIN") {
            let line = &bytes[at..bytes.len().min(at + 40)];
            if line
                .windows(b"PRIVATE KEY-----".len())
                .any(|w| w == b"PRIVATE KEY-----")
            {
                return Some(Secret::Private);
            }
        }
    }
    None
}

fn key(word: &[u8]) -> Option<Secret> {
    // A key can follow "key=" in one run, but not the middle of another word such as "task-".
    let starts = (0..word.len()).filter(|i| *i == 0 || !word[i - 1].is_ascii_alphanumeric());
    for at in starts {
        for shape in SHAPES {
            let Some(rest) = word[at..].strip_prefix(shape.start) else {
                continue;
            };
            let tail = rest
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || b"_-".contains(b))
                .count();
            // Real keys mix letters with digits, while object names rarely do.
            let mixed = rest[..tail].iter().any(u8::is_ascii_digit)
                && rest[..tail].iter().any(u8::is_ascii_alphabetic);
            if tail >= shape.length && mixed {
                return Some(shape.kind);
            }
        }
    }
    None
}

/// Whether a file mentions a personal folder.
pub(crate) fn local_path(bytes: &[u8]) -> bool {
    const FOLDERS: [&[u8]; 6] = [
        b":\\Users\\",
        b":\\\\Users\\\\",
        b":/Users/",
        b"\"/Users/",
        b"\"/home/",
        b"file:///",
    ];
    let first = |b: &u8| matches!(b, b':' | b'"' | b'f');
    bytes
        .iter()
        .enumerate()
        .filter(|(_, b)| first(b))
        .any(|(at, _)| FOLDERS.iter().any(|f| bytes[at..].starts_with(f)))
}

/// Whether a picture holds coordinates in its camera details.
pub(crate) fn photo_place(bytes: &[u8]) -> bool {
    const PLACE: u16 = 0x8825;
    [&b"Exif\0\0"[..], b"eXIf"].iter().any(|start| {
        // Camera details stand in front of the picture itself.
        let head = &bytes[..bytes.len().min(1 << 20)];
        let Some(at) = head.windows(start.len()).position(|w| w == *start) else {
            return false;
        };
        tags(&bytes[at + start.len()..]).is_some_and(|tags| tags.contains(&PLACE))
    })
}

/// Tag numbers of the first directory in a TIFF block.
fn tags(tiff: &[u8]) -> Option<Vec<u16>> {
    let little = tiff.starts_with(b"II*\0");
    if !little && !tiff.starts_with(b"MM\0*") {
        return None;
    }
    let short = |at: usize| {
        let pair = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let word = tiff.get(4..8)?.try_into().ok()?;
    let directory = if little {
        u32::from_le_bytes(word)
    } else {
        u32::from_be_bytes(word)
    } as usize;
    let count = usize::from(short(directory)?).min(200);
    (0..count).map(|n| short(directory + 2 + n * 12)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assembled here, so that no scanner takes this file for a leak.
    fn fake(start: &str) -> String {
        format!("{start}{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8")
    }

    #[test]
    fn keys_are_found_between_other_text() {
        for (start, kind) in [
            ("sk-", Secret::Service),
            ("sk-ant-api03-", Secret::Service),
            ("AIza", Secret::Service),
            ("msy_", Secret::Service),
            ("ghp_", Secret::Token),
            ("github_pat_", Secret::Token),
        ] {
            let key = fake(start);
            for text in [
                format!("{{\"name\":\"{key}\"}}"),
                format!("api_key={key}\n"),
                key.clone(),
            ] {
                assert_eq!(find(text.as_bytes()), Some(kind), "{start}");
            }
        }
        let pem = ["-----BEGIN", " RSA ", "PRIVATE KEY-----\nMIIB"].concat();
        assert_eq!(find(pem.as_bytes()), Some(Secret::Private));
        let token = format!("{}.{}.sig", fake("eyJ"), fake("eyJ"));
        assert_eq!(find(token.as_bytes()), Some(Secret::Token));
    }

    #[test]
    fn names_and_embedded_data_are_not_keys() {
        for text in [
            "Task-force-of-the-long-winter-evening",
            "sk-short",
            "risk-0123456789012345678901234567890",
            "Desk-lamp / Masa lambası 01",
            "-----BEGIN CERTIFICATE-----",
        ] {
            assert_eq!(find(text.as_bytes()), None, "{text}");
        }
        // The middle of a long encoded texture can look like anything.
        let data = format!(
            "{}/{}/{}",
            "Zm9v".repeat(80),
            fake("AIza"),
            "YmFy".repeat(80)
        );
        assert_eq!(find(data.as_bytes()), None);
    }

    #[test]
    fn personal_folders_and_photo_places_are_noticed() {
        assert!(local_path(
            r#"{"source":"C:\\Users\\Ada\\taş.blend"}"#.as_bytes()
        ));
        assert!(local_path(b"\"/home/ada/rock.blend\""));
        assert!(!local_path("Kullanıcılar: Users / Ada".as_bytes()));
        let mut photo = b"\xff\xd8\xff\xe1\0\x40Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        photo.extend([0x0f, 0x01, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!photo_place(&photo), "the second entry is cut off");
        photo.extend([0x25, 0x88, 4, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(photo_place(&photo));
        assert!(!photo_place(b"\xff\xd8\xff\xe0JFIF"));
    }
}

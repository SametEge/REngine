//! File names that Windows, archive tools and the stores accept.

/// Names that Windows keeps for devices, with any extension.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let port = ["COM", "LPT"]
        .iter()
        .find_map(|kind| stem.strip_prefix(kind));
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || port.is_some_and(|number| {
        // Windows also counts the small digits.
        let mut digits = number.chars();
        matches!(digits.next(), Some('1'..='9' | '¹' | '²' | '³')) && digits.next().is_none()
    })
}

/// Marks that show the rest of a name in another order or not at all.
fn hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// The title as a file name. Letters of every language stay as they are.
pub fn file(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_control() || hidden(c) || r#"\/:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    // Windows drops dots and spaces at the end, in any mixture.
    let clean = clean
        .trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    match clean {
        "" => "Game".into(),
        name if reserved(name) => format!("Game {name}"),
        name => name.into(),
    }
}

/// The title in plain ASCII for build tools: “Kristal Avı” becomes “Kristal-Avi”.
pub fn plain(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        let letters = match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' => {
                out.push(c);
                continue;
            }
            'ç' | 'ć' | 'č' => "c",
            'Ç' | 'Ć' | 'Č' => "C",
            'ğ' => "g",
            'Ğ' => "G",
            'ı' | 'î' | 'í' | 'ì' | 'ï' => "i",
            'İ' | 'Î' | 'Í' | 'Ì' | 'Ï' => "I",
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => "o",
            'Ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ø' => "O",
            'ş' | 'š' | 'ś' => "s",
            'Ş' | 'Š' | 'Ś' => "S",
            'ü' | 'ú' | 'ù' | 'û' => "u",
            'Ü' | 'Ú' | 'Ù' | 'Û' => "U",
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => "a",
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => "A",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'É' | 'È' | 'Ê' | 'Ë' => "E",
            'ñ' | 'ń' => "n",
            'Ñ' | 'Ń' => "N",
            'ý' | 'ÿ' => "y",
            'ž' | 'ź' | 'ż' => "z",
            'Ž' | 'Ź' | 'Ż' => "Z",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            // Drop marks inside a word, and turn everything else into one separator.
            '\'' | '’' => continue,
            _ => "-",
        };
        if letters != "-" || !out.is_empty() && !out.ends_with('-') {
            out.push_str(letters);
        }
    }
    out.truncate(64);
    let name = out.trim_end_matches('-');
    if name.is_empty() {
        "Game".into()
    } else if reserved(name) {
        format!("Game-{name}")
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_titles_stay_readable_in_both_forms() {
        for (title, full, ascii) in [
            ("Kristal Avı", "Kristal Avı", "Kristal-Avi"),
            (
                "Şövalye'nin Işığı 2",
                "Şövalye'nin Işığı 2",
                "Sovalyenin-Isigi-2",
            ),
            ("İĞÜŞÖÇ ığüşöç", "İĞÜŞÖÇ ığüşöç", "IGUSOC-igusoc"),
            ("  a / b : c.  ", "a - b - c", "a-b-c"),
            ("NUL", "Game NUL", "Game-NUL"),
            ("com3.exe", "Game com3.exe", "com3-exe"),
            ("LPT²", "Game LPT²", "LPT"),
            ("com0", "com0", "com0"),
            ("conout$", "Game conout$", "conout"),
            ("Console", "Console", "Console"),
            ("Orman . . ", "Orman", "Orman"),
            ("Oyun\u{202e}txt", "Oyun-txt", "Oyun-txt"),
            ("水晶", "水晶", "Game"),
            ("...", "Game", "Game"),
        ] {
            assert_eq!(file(title), full);
            assert_eq!(plain(title), ascii);
        }
        assert!(plain(&"ş".repeat(200)).len() <= 64);
    }
}

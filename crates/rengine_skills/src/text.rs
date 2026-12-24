//! What the author sees in the preview must be what the model receives.

/// Blank characters kept in a row. More would push text out of sight.
const MAX_BLANKS: usize = 80;
/// Empty lines kept in a row, for the same reason.
const MAX_EMPTY: usize = 2;
/// Invisible characters in a row that can still be an accident. Hidden messages need more.
const MAX_RUN: usize = 8;

/// Characters that reorder or hide text: controls, bidirectional overrides and the second,
/// invisible alphabet of Unicode tags. None of them belongs in guidance.
fn is_hidden(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(
            c,
            '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Every other character that Unicode calls ignorable. Nobody can see it.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2060}'..='\u{2065}'
            | '\u{206A}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
    )
}

/// The empty Braille cell looks like a space without being one.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{2800}'
}

/// Emoji and several scripts need one of these after a visible sign. Everywhere else they
/// carry nothing that a reader could notice.
fn joins(before: Option<char>, c: char) -> bool {
    let sign = |b: char| !b.is_ascii() && !is_invisible(b) && !is_blank(b);
    before.is_some_and(|before| match c {
        '\u{200C}' | '\u{200D}' => before == '\u{FE0F}' || sign(before),
        '\u{FE0E}' | '\u{FE0F}' => sign(before) || matches!(before, '0'..='9' | '#' | '*'),
        _ => false,
    })
}

/// Drop what nobody can see. None if the text hides something on purpose.
fn visible(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut last, mut run) = (None, 0);
    for c in text.chars() {
        if is_hidden(c) {
            return None;
        }
        if is_invisible(c) {
            run += 1;
            if run > MAX_RUN {
                return None;
            }
            if !joins(last, c) {
                continue;
            }
        } else {
            run = 0;
        }
        out.push(c);
        last = Some(c);
    }
    Some(out)
}

/// Whether any character could mislead a reader.
pub(crate) fn hides(text: &str) -> bool {
    visible(text).is_none()
}

/// Whether a name consists of nothing but visible characters.
pub(crate) fn is_plain(name: &str) -> bool {
    visible(name).is_some_and(|seen| seen == name)
}

/// Unify line ends, drop invisible characters and close gaps that could hide the rest of a
/// text. None if something is hidden on purpose. Cleaning a clean text changes nothing.
pub(crate) fn clean(text: &str) -> Option<String> {
    // Old licenses separate their pages with form feeds.
    let breaks = ['\r', '\u{B}', '\u{C}', '\u{85}', '\u{2028}', '\u{2029}'];
    let text = visible(&text.replace("\r\n", "\n").replace(breaks, "\n"))?;
    let mut out = String::with_capacity(text.len() + 1);
    let mut empty = 0;
    for line in text.split('\n') {
        let line = line.trim_end_matches(is_blank);
        empty = if line.is_empty() { empty + 1 } else { 0 };
        if empty > MAX_EMPTY {
            continue;
        }
        let mut blanks = 0;
        out.extend(line.chars().filter(|c| {
            blanks = if is_blank(*c) { blanks + 1 } else { 0 };
            blanks <= MAX_BLANKS
        }));
        out.push('\n');
    }
    out.truncate(out.trim_end_matches('\n').len());
    out.push('\n');
    Some(out)
}

/// One line for a label: single spaces, nothing invisible, at most `limit` characters.
/// Accepts every text, so that a message can quote a hostile name.
pub(crate) fn line(text: &str, limit: usize) -> String {
    let mut seen = String::new();
    let mut last = None;
    for c in text.chars() {
        let c = if is_blank(c) { ' ' } else { c };
        if is_hidden(c) || (is_invisible(c) && !joins(last, c)) {
            continue;
        }
        seen.push(c);
        last = Some(c);
    }
    let mut out: Vec<char> = Vec::new();
    for word in seen.split(' ').filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars());
        if out.len() > limit {
            out.truncate(limit.saturating_sub(1));
            while out.last() == Some(&' ') {
                out.pop();
            }
            out.push('…');
            break;
        }
    }
    out.into_iter().collect()
}

/// Lower case without Turkish marks, so that "Işık" and "isik" are one word.
pub(crate) fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ü' | 'û' => 'u',
            'ö' => 'o',
            'ç' => 'c',
            'â' => 'a',
            'î' => 'i',
            c => c,
        })
        .collect()
}

/// Folded text with one blank between words. A phrase is found wherever its lines break.
pub(crate) fn flat(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in fold(text).split_whitespace() {
        out.push_str(word);
        out.push(' ');
    }
    out
}

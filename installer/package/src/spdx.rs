//! License expressions such as `(MIT OR Apache-2.0) AND OFL-1.1`.

/// Licenses under which a crate or a font may be part of REngine, with words from their texts. All
/// of them allow to share the programs when these texts come along. MPL-2.0 also wants a place for
/// the source code, which `licenses.rs` names.
const ACCEPTED: [(&str, &str); 16] = [
    (
        "0BSD",
        "permission to use, copy, modify, and/or distribute this software",
    ),
    ("Apache-2.0", "apache license"),
    ("Apache-2.0 WITH LLVM-exception", "llvm exceptions"),
    (
        "BSD-2-Clause",
        "redistribution and use in source and binary forms",
    ),
    (
        "BSD-3-Clause",
        "redistribution and use in source and binary forms",
    ),
    ("BSL-1.0", "boost software license"),
    ("CC0-1.0", "cc0 1.0 universal"),
    ("ISC", "permission to use, copy, modify, and"),
    (
        "MIT",
        "permission is hereby granted, free of charge, to any person obtaining a copy",
    ),
    (
        "MIT-0",
        "permission is hereby granted, free of charge, to any person obtaining a copy",
    ),
    ("MPL-2.0", "mozilla public license version 2.0"),
    ("OFL-1.1", "sil open font license"),
    ("Ubuntu-font-1.0", "ubuntu font licence"),
    ("Unicode-3.0", "unicode license v3"),
    ("Unlicense", "this is free and unencumbered software"),
    ("Zlib", "altered source versions must be plainly marked"),
];

/// Whether a crate with this expression may be shared. An expression that cannot be read is
/// refused.
pub fn accepted(expression: &str) -> bool {
    let known = |license: &str| ACCEPTED.iter().any(|(name, _)| *name == license);
    satisfied(expression, &known) == Some(true)
}

/// Whether these texts are enough for an expression. A choice needs the text of one license.
pub fn covered(expression: &str, texts: &[String]) -> bool {
    let plain = |text: &String| {
        let words: Vec<_> = text.split_whitespace().collect();
        words.join(" ").to_lowercase()
    };
    let texts: Vec<_> = texts.iter().map(plain).collect();
    let have = |license: &str| {
        let words = ACCEPTED.iter().find(|(name, _)| *name == license);
        words.is_some_and(|(_, words)| texts.iter().any(|text| text.contains(words)))
    };
    satisfied(expression, &have) == Some(true)
}

/// Whether the licenses for which `have` is true are enough.
fn satisfied(expression: &str, have: &dyn Fn(&str) -> bool) -> Option<bool> {
    // Old crates write "MIT/Apache-2.0" for a choice.
    let text = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let mut words: Vec<_> = text.split_whitespace().rev().collect();
    let answer = choice(&mut words, have)?;
    words.is_empty().then_some(answer)
}

fn choice(words: &mut Vec<&str>, have: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut answer = all(words, have)?;
    while words.last() == Some(&"OR") {
        words.pop();
        answer |= all(words, have)?;
    }
    Some(answer)
}

fn all(words: &mut Vec<&str>, have: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut answer = one(words, have)?;
    while words.last() == Some(&"AND") {
        words.pop();
        answer &= one(words, have)?;
    }
    Some(answer)
}

fn one(words: &mut Vec<&str>, have: &dyn Fn(&str) -> bool) -> Option<bool> {
    match words.pop()? {
        "(" => {
            let answer = choice(words, have)?;
            (words.pop()? == ")").then_some(answer)
        }
        ")" | "OR" | "AND" | "WITH" => None,
        license if words.last() == Some(&"WITH") => {
            words.pop();
            Some(have(&format!("{license} WITH {}", words.pop()?)))
        }
        license => Some(have(license)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_expression_is_read() {
        for good in [
            "MIT",
            "MIT OR Apache-2.0",
            "MIT/Apache-2.0",
            "Apache-2.0/MIT",
            "MIT OR GPL-3.0-only",
            "(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0",
            "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
            "GPL-3.0-only OR (MIT AND (Zlib OR GPL-2.0-only))",
        ] {
            assert!(accepted(good), "{good}");
        }
        for bad in [
            "GPL-3.0-only",
            "MIT AND GPL-3.0-only",
            "(MIT OR Apache-2.0) AND LicenseRef-Closed",
            "GPL-2.0-only WITH Classpath-exception-2.0",
            "MIT OR Apache-2.0 AND GPL-3.0-only AND",
            "",
            "MIT Apache-2.0",
            "(MIT",
            "MIT)",
            "OR MIT",
            "MIT WITH",
        ] {
            assert!(!accepted(bad), "{bad}");
        }
    }

    #[test]
    fn a_choice_needs_only_one_text() {
        let apache = "  Apache License\n  Version 2.0".to_owned();
        let font = "SIL OPEN\nFONT LICENSE Version 1.1".to_owned();
        let enough = |expression, texts: &[&String]| {
            let texts: Vec<_> = texts.iter().map(|t| (*t).clone()).collect();
            covered(expression, &texts)
        };
        assert!(enough("MIT OR Apache-2.0", &[&apache]));
        assert!(!enough("MIT AND Apache-2.0", &[&apache]));
        assert!(!enough("(MIT OR Apache-2.0) AND OFL-1.1", &[&apache]));
        assert!(enough("(MIT OR Apache-2.0) AND OFL-1.1", &[&apache, &font]));
        assert!(!enough("MIT", &[&apache]));
        assert!(!enough("MIT", &[]));
        assert!(!enough("(MIT", &[&apache]));
    }
}

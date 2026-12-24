//! The license texts of everything that is part of the programs.
//!
//! Nearly every crate comes with its texts. Some leave them out of their archive. For those the
//! standard text of their license takes its place, with the authors that the crate names.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

use crate::{archive, error::PackageError, spdx, workspace::Package};

const MIT: &str = "Permission is hereby granted, free of charge, to any person obtaining a copy \
of this software and associated documentation files (the \"Software\"), to deal in the Software \
without restriction, including without limitation the rights to use, copy, modify, merge, publish, \
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the \
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or \
substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING \
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND \
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, \
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, \
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.";

/// Standard texts for packages without their own.
const STANDARD: [(&str, &str); 4] = [
    ("Apache-2.0", include_str!("../../../LICENSE-APACHE")),
    ("MIT", MIT),
    ("BSL-1.0", include_str!("../licenses/BSL-1.0.txt")),
    ("CC0-1.0", include_str!("../licenses/CC0-1.0.txt")),
];

const HEAD: &str = "\
REngine contains code and fonts of other people. This file names all of them.

The first part lists every package with its version, its license, the place of its source code and
the numbers of its texts. The second part holds these texts. A text that several packages share
appears once.

REngine itself is offered under the MIT License or the Apache License 2.0, as you prefer. See
LICENSE-MIT.txt and LICENSE-APACHE.txt. The texts of the Rust standard library are in
\"Rust standard library.html\".
";

/// The finished file and its numbers for the message.
#[derive(Debug, PartialEq, Eq)]
pub struct Licenses {
    /// The file for people.
    pub text: String,
    /// How many packages it names.
    pub packages: usize,
    /// How many different texts it holds.
    pub texts: usize,
}

/// Collect the texts of these packages. A license that is not accepted or a missing text stops.
pub fn collect(packages: &[&Package]) -> Result<Licenses, PackageError> {
    // A text and its number, found again although its lines are broken elsewhere.
    let mut known = BTreeMap::new();
    let mut texts: Vec<String> = vec![];
    let mut number = |text: String| {
        let key: Vec<_> = text.split_whitespace().map(str::to_owned).collect();
        *known.entry(key).or_insert_with(|| {
            texts.push(text);
            texts.len()
        })
    };
    let mut list = String::new();
    let mut count = 0;
    for package in packages {
        let own = package.source.is_none();
        let license = package.license.clone().unwrap_or_default();
        if !spdx::accepted(&license) {
            return Err(PackageError::License {
                package: package.title(),
                license,
            });
        }
        let mut found = included(package.folder(), own)?;
        // A crate of this workspace is named only for the fonts and pictures of others in it.
        if own && found.is_empty() {
            continue;
        }
        let mut standard = "";
        if !own && !spdx::covered(&license, &found) {
            found.push(replaced(package, &license, &found)?);
            standard = " (with the standard text, because the package comes without it)";
        }
        count += 1;
        let title = package.title();
        let found: BTreeSet<_> = found.into_iter().map(&mut number).collect();
        let numbers: Vec<_> = found.iter().map(usize::to_string).collect();
        let numbers = numbers.join(", ");
        // Writing into a text cannot fail.
        let _ = if own {
            writeln!(
                list,
                "{title}: fonts and pictures of others\n  Texts: {numbers}\n"
            )
        } else {
            let name = &package.name;
            let version = &package.version;
            writeln!(
                list,
                "{title}\n  License: {license}\n  Source: https://crates.io/crates/{name}/{version}\n  \
                 Texts: {numbers}{standard}\n"
            )
        };
    }
    let line = "=".repeat(80);
    let mut text = format!("{HEAD}\n{line}\nPackages: {count}\n{line}\n\n{list}");
    for (n, content) in texts.iter().enumerate() {
        let _ = write!(
            text,
            "{line}\nText {}\n{line}\n\n{}\n\n",
            n + 1,
            content.trim_end()
        );
    }
    Ok(Licenses {
        text,
        packages: count,
        texts: texts.len(),
    })
}

/// The texts that lie in the folder of a package.
fn included(folder: &Path, own: bool) -> Result<Vec<String>, PackageError> {
    let mut texts = vec![];
    let names = archive::names(folder)?;
    for name in &names {
        // The player keeps a list of all its licenses for exported games. This file is that list
        // for the whole package.
        if own && name == "licenses.txt" {
            continue;
        }
        if holds_a_license(name) {
            let place = folder.join(name);
            let bytes = fs::read(&place).map_err(PackageError::file(&place))?;
            // Two old crates write the name of an author in Latin-1.
            let text = String::from_utf8(bytes)
                .unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
            texts.push(text.trim_start_matches('\u{feff}').replace("\r\n", "\n"));
        }
        let font = name.ends_with(".ttf") || name.ends_with(".otf");
        let beside = name.rsplit_once('/').map_or("", |(folder, _)| folder);
        let explained = |n: &String| n.starts_with(beside) && holds_a_license(n);
        if own && font && !names.iter().any(explained) {
            return Err(PackageError::Text(format!("{}/{name}", folder.display())));
        }
    }
    Ok(texts)
}

/// Whether a file of a package is one of its license texts.
fn holds_a_license(name: &str) -> bool {
    const STARTS: [&str; 8] = [
        "license",
        "licence",
        "copying",
        "notice",
        "copyright",
        "unlicense",
        "ofl",
        "ufl",
    ];
    // Code and pages about licenses are no texts of a license.
    const OTHER: [&str; 7] = ["rs", "yml", "yaml", "toml", "json", "py", "sh"];
    let name = name.to_ascii_lowercase();
    let mut parts = name.rsplit('/');
    let file = parts.next().unwrap_or_default();
    let folder = parts.next().unwrap_or_default();
    let ending = file.rsplit_once('.').map_or("", |(_, ending)| ending);
    let named = |part: &str| STARTS.iter().any(|start| part.starts_with(start));
    !OTHER.contains(&ending)
        && (named(file) || folder == "licenses" || (folder == "fonts" && ending == "txt"))
        // Files for the tests of a crate are not in the program.
        && !name.starts_with("tests/")
}

/// The standard text that is missing beside the found ones.
fn replaced(package: &Package, license: &str, found: &[String]) -> Result<String, PackageError> {
    let enough = |(_, text): &&(&str, &str)| {
        spdx::covered(license, &[found, &[(*text).to_owned()]].concat())
    };
    let (name, text) = STANDARD
        .iter()
        .find(enough)
        .ok_or_else(|| PackageError::Text(package.title()))?;
    if *name != "MIT" {
        return Ok((*text).to_owned());
    }
    let authors = package.authors.iter();
    let authors = authors.map(|a| a.split('<').next().unwrap_or(a).trim());
    let mut holder = authors.collect::<Vec<_>>().join(", ");
    if holder.is_empty() {
        holder = format!("the authors of {}", package.name);
    }
    Ok(format!("MIT License\n\nCopyright (c) {holder}\n\n{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn package(folder: &Path, name: &str, license: &str) -> Result<Package, Box<dyn Error>> {
        let place = folder.join(name);
        fs::create_dir_all(&place)?;
        Ok(serde_json::from_value(serde_json::json!({
            "id": name,
            "name": name,
            "version": "1.0.0",
            "license": license,
            "authors": ["Ada Lovelace <ada@example.com>", "Dmitry"],
            "source": "registry",
            "manifest_path": place.join("Cargo.toml"),
        }))?)
    }

    #[test]
    fn every_text_appears_once() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let a = package(root, "a", "MIT")?;
        let b = package(root, "b", "MIT OR Apache-2.0")?;
        fs::write(root.join("a/LICENSE"), format!("One text\r\n{MIT}\r\n"))?;
        fs::write(root.join("b/LICENSE-MIT.md"), format!("One   text {MIT}"))?;
        fs::write(root.join("b/COPYING"), [b'J', 0xf6, b'r', b'g'])?;
        let licenses = collect(&[&a, &b])?;
        assert_eq!((licenses.packages, licenses.texts), (2, 2));
        let text = licenses.text;
        assert!(text.contains(
            "a 1.0.0\n  License: MIT\n  Source: https://crates.io/crates/a/1.0.0\n  Texts: 1\n"
        ));
        assert!(text.contains("b 1.0.0\n  License: MIT OR Apache-2.0\n"));
        assert!(text.contains("  Texts: 1, 2\n"));
        assert_eq!(text.matches("One text").count(), 1);
        assert!(text.contains("Jörg"));
        Ok(())
    }

    #[test]
    fn a_package_without_a_text_gets_the_standard_one() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        for (license, expected) in [
            ("MIT", "Copyright (c) Ada Lovelace, Dmitry"),
            ("MIT OR Apache-2.0", "http://www.apache.org/licenses/"),
            ("BSL-1.0", "Boost Software License"),
            ("CC0-1.0", "Creative Commons Legal Code"),
        ] {
            let package = package(folder.path(), "a", license)?;
            let text = collect(&[&package])?.text;
            assert!(text.contains(expected), "{license}");
            assert!(
                text.contains("(with the standard text, because"),
                "{license}"
            );
            assert!(!text.contains("ada@example.com"));
        }
        let mut nobody = package(folder.path(), "a", "MIT")?;
        nobody.authors.clear();
        assert!(
            collect(&[&nobody])?
                .text
                .contains("Copyright (c) the authors of a")
        );
        // A text of another license is not enough.
        let both = package(folder.path(), "b", "MIT AND BSL-1.0")?;
        fs::write(
            folder.path().join("b/LICENSE_1_0.txt"),
            "Boost Software License",
        )?;
        assert_eq!(collect(&[&both])?.texts, 2);
        // Nobody guesses a text that is not known here.
        let unknown = package(folder.path(), "b", "MIT AND ISC")?;
        assert!(matches!(collect(&[&unknown]), Err(PackageError::Text(_))));
        let closed = package(folder.path(), "a", "GPL-3.0-only")?;
        assert!(matches!(
            collect(&[&closed]),
            Err(PackageError::License { .. })
        ));
        Ok(())
    }

    #[test]
    fn a_font_of_our_own_crates_needs_its_text() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let mut own = package(root, "ui", "MIT")?;
        own.source = None;
        assert_eq!(collect(&[&own])?.packages, 0, "nothing of others inside");
        fs::create_dir(root.join("ui/assets"))?;
        fs::write(root.join("ui/assets/Ubuntu.ttf"), "font")?;
        assert!(matches!(collect(&[&own]), Err(PackageError::Text(_))));
        fs::write(root.join("ui/assets/UFL.txt"), "UBUNTU FONT LICENCE")?;
        let text = collect(&[&own])?.text;
        assert!(text.contains("ui 1.0.0: fonts and pictures of others\n  Texts: 1\n"));
        Ok(())
    }

    #[test]
    fn only_texts_count_as_texts() {
        for name in [
            "LICENSE",
            "license-apache",
            "LICENCE.md",
            "COPYING",
            "NOTICE.txt",
            "UNLICENSE",
            "fonts/OFL.txt",
            "fonts/Hack-Regular.txt",
            "LICENSES/MIT.txt",
            "src/unicode_tables/LICENSE-UNICODE",
        ] {
            assert!(holds_a_license(name), "{name}");
        }
        for name in [
            "src/lib.rs",
            "README.md",
            "src/Windows/Win32/Security/LicenseProtection/mod.rs",
            "src/licenses.rs",
            ".github/workflows/copyrights.yml",
            "tests/COPYRIGHT",
            "fonts/Hack-Regular.ttf",
        ] {
            assert!(!holds_a_license(name), "{name}");
        }
    }
}

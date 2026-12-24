//! The public documents, checked against the repository and the texts of the editor.
//!
//! In README, `docs/guide` and `docs/release` bold means: a name on the screen, exactly as it stands
//! there, in the language of the file. Keys, links and whole sentences can be bold too.
//!
//! Internal notes are no part of the published tree. They are skipped where they exist, and no
//! public document may lead to them.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

type Done = Result<(), Box<dyn Error>>;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The files of a release. A download link with another name leads nowhere.
const DOWNLOADS: [&str; 3] = ["REngine-Setup.exe", "REngine-Portable.zip", "SHA256SUMS"];

/// Names that a guide needs although REngine does not draw them, in English and Turkish.
const OTHER_SCREENS: &[(&str, &str)] = &[
    // Windows
    ("More info", "Ek bilgi"),
    ("Run anyway", "Yine de çalıştır"),
    ("Installed apps", "Yüklü uygulamalar"),
    ("Uninstall", "Kaldır"),
];

const PICTURES: [&str; 5] = ["jpg", "jpeg", "png", "gif", "svg"];

/// Widest picture in pixels and largest file in bytes.
const PICTURE: (u32, u64) = (1600, 250 << 10);

fn root() -> PathBuf {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    own.ancestors().nth(2).unwrap_or(own).into()
}

/// Notes of the development that stay out of the published tree.
fn internal(path: &str) -> bool {
    path == "docs/CONTINUATION.md"
        || path.starts_with("docs/PHASE-")
        || path.starts_with("docs/branding")
}

// ---------------------------------------------------------------- Markdown

#[derive(Debug, PartialEq, Eq)]
struct Link {
    line: usize,
    text: String,
    target: String,
    picture: bool,
}

/// What the checks need from one document.
#[derive(Default)]
struct Page {
    /// Line, level and text.
    headings: Vec<(usize, usize, String)>,
    anchors: HashSet<String>,
    links: Vec<Link>,
    /// Line and text of everything bold, except links.
    bold: Vec<(usize, String)>,
    /// Lines where `**` begins and never ends.
    unfinished: Vec<usize>,
}

/// The same lines, but code blocks and comments are empty.
fn prose(text: &str) -> String {
    let mut fence: Option<String> = None;
    let mut prose = String::new();
    for line in text.lines() {
        let start = line.trim_start();
        let end = start.find(|c| c != '`' && c != '~').unwrap_or(start.len());
        let (mark, rest) = start.split_at(end);
        match &fence {
            Some(open) if mark.starts_with(open.as_str()) && rest.trim().is_empty() => fence = None,
            Some(_) => {}
            None if mark.len() >= 3 => fence = Some(mark.into()),
            None => prose += line,
        }
        prose.push('\n');
    }
    while let Some(start) = prose.find("<!--") {
        let end = prose[start..].find("-->").map(|end| start + end + 3);
        let end = end.unwrap_or(prose.len());
        let lines = "\n".repeat(prose[start..end].matches('\n').count());
        prose.replace_range(start..end, &lines);
    }
    prose
}

/// The anchor that GitHub gives a heading.
fn slug(heading: &str) -> String {
    let lower = heading.trim().to_lowercase();
    let kept = lower.chars().filter_map(|c| match c {
        ' ' => Some('-'),
        // The lower case of "İ" is an "i" with a separate dot.
        '-' | '_' | '\u{300}'..='\u{36f}' => Some(c),
        _ => c.is_alphanumeric().then_some(c),
    });
    kept.collect()
}

/// `name="value"` of an HTML tag.
fn attributes(tag: &str) -> Vec<(&str, &str)> {
    let mut parts = tag.split('"');
    let mut found = vec![];
    while let (Some(name), Some(value)) = (parts.next(), parts.next()) {
        let name = name.trim().trim_end_matches('=');
        found.push((name.rsplit(' ').next().unwrap_or(name), value));
    }
    found
}

impl Page {
    fn read(text: &str) -> Self {
        let mut page = Self::default();
        let text: Vec<char> = prose(text).chars().collect();
        let string = |part: &[char]| part.iter().collect::<String>();
        // What a reader sees of the present line, and of the bold text with its first line.
        let mut seen = String::new();
        let mut bold: Option<(usize, String)> = None;
        let mut linked = false;
        let mut open: Vec<(usize, usize, bool)> = vec![];
        let (mut i, mut line) = (0, 1);
        while i < text.len() {
            let mut shown = String::new();
            match &text[i..] {
                ['\n', rest @ ..] => {
                    page.heading(line, &seen);
                    seen.clear();
                    line += 1;
                    i += 1;
                    let next = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
                    if string(&rest[..next]).trim().is_empty() {
                        page.unfinished.extend(bold.take().map(|(line, _)| line));
                        open.clear();
                    } else if let Some((_, text)) = &mut bold {
                        text.push(' ');
                    }
                    continue;
                }
                ['\\', c, ..] if c.is_ascii_punctuation() => {
                    shown.push(*c);
                    i += 2;
                }
                rest @ ['`', ..] => {
                    let ticks = rest.iter().take_while(|c| **c == '`').count();
                    let inside = &rest[ticks..];
                    // Without an end in its paragraph it is only a sign.
                    let paragraph = inside.windows(2).position(|w| w == ['\n', '\n']);
                    let inside = &inside[..paragraph.unwrap_or(inside.len())];
                    let ends = inside
                        .windows(ticks)
                        .position(|w| w.iter().all(|c| *c == '`'));
                    let length = ends.unwrap_or(0);
                    shown = string(&inside[..length]).replace('\n', " ");
                    line += inside[..length].iter().filter(|c| **c == '\n').count();
                    i += ticks + ends.map_or(0, |end| end + ticks);
                }
                ['*', '*', ..] => {
                    match bold.take() {
                        Some(done) if !linked => page.bold.push(done),
                        Some(_) => {}
                        None => bold = Some((line, String::new())),
                    }
                    linked = false;
                    i += 2;
                }
                ['!', '[', ..] => {
                    open.push((i + 2, line, true));
                    i += 2;
                }
                ['[', ..] => {
                    open.push((i + 1, line, false));
                    i += 1;
                }
                [']', '(', rest @ ..] => {
                    let mut depth = 1;
                    let ends = rest.iter().position(|c| {
                        depth += i32::from(*c == '(') - i32::from(*c == ')');
                        depth == 0
                    });
                    if let (Some((start, line, picture)), Some(end)) = (open.pop(), ends) {
                        let target = string(&rest[..end]);
                        page.links.push(Link {
                            line,
                            text: string(&text[start..i]),
                            target: target.split_whitespace().next().unwrap_or("").into(),
                            picture,
                        });
                        linked = true;
                        i += end + 3;
                    } else {
                        i += 1;
                    }
                }
                [']', ':', rest @ ..]
                    if open.len() == 1 && open[0].0 + column(&text, i) == i + 1 =>
                {
                    // A definition: `[name]: target` at the start of a line.
                    let end = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
                    let target = string(&rest[..end]);
                    page.links.push(Link {
                        line,
                        text: string(&text[open[0].0..i]),
                        target: target.split_whitespace().next().unwrap_or("").into(),
                        picture: false,
                    });
                    open.clear();
                    i += end + 2;
                }
                [']', ..] => {
                    open.pop();
                    i += 1;
                }
                ['<', c, rest @ ..] if c.is_alphabetic() || *c == '/' => {
                    let end = rest.iter().position(|c| *c == '>').unwrap_or(rest.len());
                    let tag = string(&text[i + 1..i + 2 + end]);
                    let name = tag.split(|c: char| !c.is_alphanumeric() && c != '/').next();
                    let values = attributes(&tag);
                    let value = |wanted: &str| {
                        let found = values.iter().find(|(name, _)| *name == wanted);
                        found.map(|(_, value)| (*value).to_owned())
                    };
                    page.anchors.extend(value("id").or_else(|| value("name")));
                    let target = match name {
                        Some("a") => value("href"),
                        Some("img") => value("src"),
                        Some("source") => value("srcset"),
                        _ => None,
                    };
                    if let Some(target) = target {
                        linked = true;
                        page.links.push(Link {
                            line,
                            text: value("alt").unwrap_or_else(|| "a tag".into()),
                            target,
                            picture: name != Some("a"),
                        });
                    }
                    line += tag.matches('\n').count();
                    i += end + 3;
                }
                rest => {
                    shown.extend(rest.first());
                    i += 1;
                }
            }
            seen += &shown;
            if let Some((_, text)) = &mut bold {
                *text += &shown;
            }
        }
        page
    }

    fn heading(&mut self, line: usize, seen: &str) {
        let level = seen.len() - seen.trim_start_matches('#').len();
        let Some(text) = seen[level..]
            .strip_prefix(' ')
            .filter(|_| (1..=6).contains(&level))
        else {
            return;
        };
        let first = slug(text);
        let mut anchor = first.clone();
        let mut again = 0;
        while !self.anchors.insert(anchor) {
            again += 1;
            anchor = format!("{first}-{again}");
        }
        self.headings.push((line, level, text.trim().into()));
    }
}

/// Characters between the start of the line and `i`.
fn column(text: &[char], i: usize) -> usize {
    text[..i].iter().rev().take_while(|c| **c != '\n').count()
}

// ---------------------------------------------------------------- the published tree

struct Document {
    /// From the root of the repository, with `/`.
    path: String,
    text: String,
    page: Page,
}

impl Document {
    fn turkish(&self) -> bool {
        self.path.ends_with(".tr.md")
    }

    /// A text for people who use REngine. The others are for developers.
    fn guide(&self) -> bool {
        self.path.starts_with("README")
            || self.path.starts_with("docs/guide/")
            || self.path.starts_with("docs/release/")
    }
}

struct Tree {
    root: PathBuf,
    documents: Vec<Document>,
    /// Other texts that people read: forms of the website and files of the package.
    texts: Vec<(String, String)>,
}

/// All files below a folder, or only those directly in it. A missing folder has none.
fn files(root: &Path, folder: &str, deep: bool) -> io::Result<Vec<String>> {
    let mut found = vec![];
    let entries = match fs::read_dir(root.join(folder)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if folder.is_empty() {
            name
        } else {
            format!("{folder}/{name}")
        };
        if entry.file_type()?.is_file() {
            found.push(path);
        } else if deep {
            found.extend(files(root, &path, true)?);
        }
    }
    found.sort();
    Ok(found)
}

impl Tree {
    fn read(root: &Path) -> io::Result<Self> {
        let mut paths = files(root, "", false)?;
        for folder in ["docs", ".github", "installer/package/texts"] {
            paths.extend(files(root, folder, true)?);
        }
        let mut tree = Self {
            root: root.into(),
            documents: vec![],
            texts: vec![],
        };
        for path in paths.into_iter().filter(|path| !internal(path)) {
            let markdown = path.ends_with(".md");
            if markdown || path.ends_with(".yml") || path.starts_with("installer/") {
                let text = fs::read_to_string(root.join(&path))?;
                if markdown {
                    let page = Page::read(&text);
                    tree.documents.push(Document { path, text, page });
                } else {
                    tree.texts
                        .push((path, text.replace("{repository}", REPOSITORY)));
                }
            }
        }
        Ok(tree)
    }

    fn document(&self, path: &str) -> Option<&Document> {
        self.documents.iter().find(|d| d.path == path)
    }

    /// Every text with its path.
    fn all(&self) -> impl Iterator<Item = (&str, &str)> {
        let documents = self
            .documents
            .iter()
            .map(|d| (d.path.as_str(), d.text.as_str()));
        documents.chain(
            self.texts
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str())),
        )
    }

    /// GitHub tells capital letters apart, the disk of a Windows computer does not.
    fn has(&self, path: &str) -> bool {
        let mut place = self.root.clone();
        path.split('/').filter(|part| !part.is_empty()).all(|part| {
            let entries = fs::read_dir(&place).into_iter().flatten().flatten();
            let mut names = entries.map(|entry| entry.file_name());
            let found = names.any(|name| name.to_str() == Some(part));
            place.push(part);
            found
        })
    }

    /// Why a path of the repository, with or without an anchor, leads nowhere.
    fn missing(&self, target: &str) -> Option<String> {
        let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
        if internal(path) {
            return Some("is an internal document".into());
        }
        if path.starts_with("target/") || path.starts_with(".claude/") || !self.has(path) {
            return Some("does not exist".into());
        }
        let document = self.document(path)?;
        let known = anchor.is_empty() || document.page.anchors.contains(anchor);
        (!known).then(|| "has no such heading".into())
    }
}

/// A relative address as a path of the repository. `None` when it leaves the repository.
fn resolve(from: &str, target: &str) -> Option<String> {
    let (path, anchor) = target
        .split_once('#')
        .map_or((target, None), |(p, a)| (p, Some(a)));
    let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    if path.is_empty() {
        parts = from.split('/').collect();
    } else if path.starts_with('/') {
        parts.clear();
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    let anchor = anchor.map(|a| format!("#{a}")).unwrap_or_default();
    Some(decoded(&format!("{}{anchor}", parts.join("/"))))
}

/// `%20` and other bytes of an address.
fn decoded(address: &str) -> String {
    let mut bytes = vec![];
    let mut rest = address;
    while let Some((before, after)) = rest.split_once('%') {
        bytes.extend(before.bytes());
        match after
            .get(..2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(b'%');
                rest = after;
            }
        }
    }
    bytes.extend(rest.bytes());
    String::from_utf8_lossy(&bytes).into_owned()
}

// ---------------------------------------------------------------- the checks

/// Every link inside the repository leads to a file and a heading that exist.
fn links(tree: &Tree) -> Vec<String> {
    let mut problems = vec![];
    for document in &tree.documents {
        for link in document.page.links.iter().filter(|link| !link.picture) {
            let Link { line, target, .. } = link;
            let why = match resolve(&document.path, target) {
                _ if target.contains("://") || target.starts_with("mailto:") => None,
                _ if target.is_empty() => Some("the target is empty".into()),
                Some(path) => tree.missing(&path),
                None => Some("leaves the repository, write the whole address".into()),
            };
            let place = format!("{}:{line}", document.path);
            problems.extend(why.map(|why| format!("{place}: link to {target}: {why}")));
        }
    }
    for (path, text) in tree.all() {
        for (line, address) in addresses(text) {
            let why = match address.strip_prefix("releases/latest/download/") {
                Some(name) if !DOWNLOADS.contains(&name) => {
                    Some(format!("a release only has {}", DOWNLOADS.join(", ")))
                }
                Some(_) => None,
                None => stored(address).and_then(|file| tree.missing(&file)),
            };
            problems.extend(why.map(|why| format!("{path}:{line}: link to {address}: {why}")));
        }
    }
    problems
}

/// The file of the repository that the website shows at `blob/<version>/<path>`. Pictures belong to
/// another check and are left out.
fn stored(address: &str) -> Option<String> {
    let (kind, rest) = address.split_once('/')?;
    let (_version, path) = rest.split_once('/')?;
    let picture = path
        .rsplit_once('.')
        .is_some_and(|(_, end)| PICTURES.contains(&end));
    (["blob", "tree"].contains(&kind) || kind == "raw" && !picture).then(|| decoded(path))
}

/// Pages of this repository on the website: line and address behind the name of the repository.
fn addresses(text: &str) -> Vec<(usize, &str)> {
    let mut found = vec![];
    for (line, text) in text.lines().enumerate() {
        for part in text.split(REPOSITORY).skip(1) {
            let end = part.find(|c: char| c.is_whitespace() || "()<>\"'`|".contains(c));
            let address = part[..end.unwrap_or(part.len())].trim_end_matches(['.', ',', ';', ':']);
            found.extend(address.strip_prefix('/').map(|address| (line + 1, address)));
        }
    }
    found
}

/// No document mentions the internal notes, a person's computer or a key.
fn private(tree: &Tree) -> Vec<String> {
    const NOTES: [&str; 3] = ["CONTINUATION.md", "PHASE-", "docs/branding"];
    const KEYS: [&str; 7] = [
        "sk-ant-",
        "sk-proj-",
        "sk-or-",
        "ghp_",
        "github_pat_",
        "AIza",
        "-----BEGIN",
    ];
    const AUTHORS: [&str; 2] = ["co-authored-by", "generated with ["];
    let mut problems = vec![];
    for (path, text) in tree.all() {
        for (number, line) in text.lines().enumerate() {
            let has = |words: &[&str]| words.iter().any(|word| line.contains(word));
            let chars: Vec<char> = line.chars().collect();
            let disk = |w: &[char]| w[0].is_ascii_alphabetic() && w[1] == ':' && w[2] == '\\';
            let mail = line.split(|c: char| c.is_whitespace() || "()<>\"'`|,".contains(c));
            let mail = mail.filter_map(|word| word.trim_end_matches('.').split_once('@'));
            let mut mail = mail.filter(|(name, _)| !name.is_empty() && *name != "git");
            let end = |host: &str| {
                host.rsplit_once('.')
                    .is_some_and(|(_, end)| letters(end) > 1)
            };
            let what = if has(&NOTES) {
                "an internal document"
            } else if has(&KEYS) {
                "a key"
            } else if AUTHORS.iter().any(|a| line.to_lowercase().contains(a)) {
                "a program as author"
            } else if chars.windows(3).any(disk) || has(&["/Users/", "/home/"]) {
                "a folder of one computer"
            } else if mail.any(|(_, host)| end(host)) {
                "an e-mail address"
            } else {
                continue;
            };
            problems.push(format!("{path}:{}: names {what}", number + 1));
        }
    }
    problems
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

/// Both languages of a guide have the same headings and the same pictures in the same order.
fn languages(tree: &Tree) -> Vec<String> {
    let mut problems = vec![];
    for document in &tree.documents {
        let path = &document.path;
        let partner = match path.strip_suffix(".tr.md") {
            Some(start) => format!("{start}.md"),
            None if path == "README.md" || path.starts_with("docs/guide/") => {
                format!("{}.tr.md", path.trim_end_matches(".md"))
            }
            None => continue,
        };
        let Some(other) = tree.document(&partner) else {
            problems.push(format!("{path}: {partner} is missing"));
            continue;
        };
        if document.turkish() {
            continue;
        }
        let (own, others) = (&document.page.headings, &other.page.headings);
        let different = (0..own.len().max(others.len()))
            .find(|i| own.get(*i).map(|h| h.1) != others.get(*i).map(|h| h.1));
        if let Some(i) = different {
            let show = |path: &str, headings: &[(usize, usize, String)]| match headings.get(i) {
                Some((line, level, text)) => {
                    format!("{path}:{line}: {} {text}", "#".repeat(*level))
                }
                None => format!("{path}: no more headings"),
            };
            let (own, others) = (show(path, own), show(&partner, others));
            problems.push(format!("the headings differ: {own} / {others}"));
        }
        let pictures = |document: &Document| -> Vec<String> {
            let pictures = document.page.links.iter().filter(|link| link.picture);
            let name = |link: &Link| link.target.rsplit('/').next().unwrap_or("").to_owned();
            let stem = |name: String| name.split('.').next().unwrap_or("").to_owned();
            pictures.map(|link| stem(name(link))).collect()
        };
        let (own, others) = (pictures(document), pictures(other));
        // `first-game-1-template` is `first-game-1` in Turkish.
        let same = |(own, other): (&String, &String)| {
            own.strip_prefix(other.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        };
        if own.len() != others.len() || !own.iter().zip(&others).all(same) {
            problems.push(format!(
                "{path} shows {own:?}, but {partner} shows {others:?}"
            ));
        }
    }
    problems
}

/// Every picture of the repository has a text for people who cannot see it. An empty one marks a
/// decoration.
fn descriptions(tree: &Tree) -> Vec<String> {
    let mut problems = vec![];
    for document in &tree.documents {
        let pictures = document
            .page
            .links
            .iter()
            .filter(|link| link.picture && !link.target.contains("://"));
        for link in pictures.filter(|link| !link.text.is_empty() && letters(&link.text) < 10) {
            let place = format!("{}:{}", document.path, link.line);
            problems.push(format!("{place}: {} needs a description", link.target));
        }
    }
    problems
}

/// Every picture of the repository exists and is small enough for a web page.
fn pictures(tree: &Tree) -> Vec<String> {
    let mut problems = BTreeSet::new();
    let (widest, largest) = PICTURE;
    for document in &tree.documents {
        let pictures = document.page.links.iter().filter(|link| link.picture);
        for link in pictures {
            // A release note has no folder, so it shows a picture by its whole address.
            let own = link
                .target
                .strip_prefix(REPOSITORY)
                .and_then(|a| a.strip_prefix("/raw/"));
            let path = match own.and_then(|address| address.split_once('/')) {
                Some((_version, path)) => decoded(path),
                None if link.target.contains("://") => continue,
                None => resolve(&document.path, &link.target).unwrap_or_default(),
            };
            let file = tree.root.join(&path);
            let size = fs::metadata(&file).map_or(0, |m| m.len());
            if let Some(why) = tree.missing(&path) {
                problems.insert(format!("{path} {why}, see {}:{}", document.path, link.line));
            } else if size > largest {
                problems.insert(format!(
                    "{path} has {} KB, {} are enough",
                    size >> 10,
                    largest >> 10
                ));
            }
            if path.ends_with(".svg") || size == 0 {
                continue;
            }
            match image::image_dimensions(&file) {
                Ok((width, _)) if width > widest => {
                    problems.insert(format!(
                        "{path} is {width} pixels wide, {widest} are enough"
                    ));
                }
                Ok(_) => {}
                Err(error) => drop(problems.insert(format!("{path}: {error}"))),
            }
        }
    }
    problems.into_iter().collect()
}

/// Every package of the workspace has its place in the description of the architecture.
fn packages(tree: &Tree) -> Vec<String> {
    let mut problems = vec![];
    let architecture = tree
        .document("docs/ARCHITECTURE.md")
        .map_or("", |d| &d.text);
    for folder in ["crates", "installer"] {
        let entries = fs::read_dir(tree.root.join(folder))
            .into_iter()
            .flatten()
            .flatten();
        for entry in entries {
            let manifest = fs::read_to_string(entry.path().join("Cargo.toml")).unwrap_or_default();
            let name = manifest
                .lines()
                .find_map(|line| line.strip_prefix("name = \""));
            let name = name
                .and_then(|line| line.strip_suffix('"'))
                .unwrap_or_default();
            let mut words = architecture.split(|c: char| !c.is_alphanumeric() && c != '_');
            if !name.is_empty() && !words.any(|word| word == name) {
                problems.push(format!("docs/ARCHITECTURE.md does not name {name}"));
            }
        }
    }
    problems
}

// ---------------------------------------------------------------- names on the screen

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Text(String),
    Word(String),
    Sign(char),
}

/// The words, signs and texts of a source file, without comments.
fn tokens(source: &str) -> Vec<Token> {
    let source: Vec<char> = source.chars().collect();
    let mut tokens = vec![];
    let mut i = 0;
    while i < source.len() {
        match &source[i..] {
            ['/', '/', rest @ ..] => {
                i += 2 + rest.iter().take_while(|c| **c != '\n').count();
            }
            ['/', '*', rest @ ..] => {
                let end = rest.windows(2).position(|w| w == ['*', '/']);
                i += 4 + end.unwrap_or(rest.len());
            }
            ['"', rest @ ..] => {
                let (text, length) = quoted(rest);
                tokens.push(Token::Text(text));
                i += length + 2;
            }
            ['\'', '\\', _, rest @ ..] => {
                i += 4 + rest.iter().take_while(|c| **c != '\'').count();
            }
            ['\'', _, '\'', ..] => i += 3,
            [c, ..] if c.is_alphabetic() || *c == '_' => {
                let rest = &source[i..];
                let word = rest
                    .iter()
                    .take_while(|c| c.is_alphanumeric() || **c == '_');
                let word: String = word.collect();
                i += word.chars().count();
                let after = &source[i..];
                let marks = after.iter().take_while(|c| **c == '#').count();
                if matches!(word.as_str(), "r" | "br") && after.get(marks) == Some(&'"') {
                    let inside = &after[marks + 1..];
                    let end = inside
                        .windows(marks + 1)
                        .position(|w| w[0] == '"' && w[1..].iter().all(|c| *c == '#'));
                    let end = end.unwrap_or(inside.len());
                    tokens.push(Token::Text(inside[..end].iter().collect()));
                    i += end + 2 * marks + 2;
                } else {
                    tokens.push(Token::Word(word));
                }
            }
            [c, ..] => {
                if !c.is_whitespace() {
                    tokens.push(Token::Sign(*c));
                }
                i += 1;
            }
            [] => break,
        }
    }
    tokens
}

/// A text behind its first quotation mark, and how many characters of the source it takes.
fn quoted(source: &[char]) -> (String, usize) {
    let mut text = String::new();
    let mut i = 0;
    while i < source.len() && source[i] != '"' {
        if source[i] != '\\' {
            text.push(source[i]);
            i += 1;
            continue;
        }
        let rest = &source[i + 1..];
        match rest {
            ['\n', ..] => i += 1 + rest.iter().take_while(|c| c.is_whitespace()).count(),
            ['u', '{', rest @ ..] => {
                let code: String = rest.iter().take_while(|c| **c != '}').collect();
                text.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                i += 4 + code.len();
            }
            _ => {
                text.push(match rest.first() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    other => other.copied().unwrap_or(' '),
                });
                i += 2;
            }
        }
    }
    (text, i)
}

/// Drop `#[cfg(test)] mod name { … }`.
fn without_tests(tokens: Vec<Token>) -> Vec<Token> {
    let mut kept = vec![];
    let mut tokens = tokens.into_iter().peekable();
    // How far the tokens match the start of such a module, and the open braces inside it.
    let (mut step, mut depth) = (0, 0);
    let word = |token: &Token, wanted: &str| matches!(token, Token::Word(w) if w == wanted);
    while let Some(token) = tokens.next() {
        if depth > 0 {
            match token {
                Token::Sign('{') => depth += 1,
                Token::Sign('}') => depth -= 1,
                _ => {}
            }
            continue;
        }
        step = match step {
            0 if word(&token, "cfg") => 1,
            1 if token == Token::Sign('(') => 2,
            2 if word(&token, "test") => 3,
            3 if token == Token::Sign(')') => 4,
            4 if token == Token::Sign(']') => 5,
            5 if word(&token, "mod") => 6,
            6 if tokens.peek() == Some(&Token::Sign('{')) => 7,
            7 => {
                depth = 1;
                0
            }
            _ => 0,
        };
        if depth == 0 {
            kept.push(token);
        }
    }
    kept
}

/// Texts of the editor, the game menu and Setup.
#[derive(Default)]
struct Screen {
    /// English texts with their translation, and the other way round.
    turkish: HashMap<String, String>,
    english: HashMap<String, String>,
    /// Texts without a translation are the same in both languages.
    plain: HashSet<String>,
}

/// Several blanks separate a name from its key. A straight apostrophe is as good as a curved one.
fn name(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").replace('’', "'")
}

impl Screen {
    fn read(root: &Path) -> io::Result<Self> {
        let mut screen = Self::default();
        for folder in ["crates", "installer/setup"] {
            for path in files(root, folder, true)? {
                let test = path.contains("/tests/") || path.ends_with("tests.rs");
                if path.ends_with(".rs") && path.contains("/src/") && !test {
                    let source = fs::read_to_string(root.join(&path))?;
                    screen.add(&source, path.contains("/locale"));
                }
            }
        }
        Ok(screen)
    }

    /// Collect the texts of a source file. In the files with translations `"a" => "b"` is a pair.
    fn add(&mut self, source: &str, translations: bool) {
        use Token::{Sign, Text, Word};
        let tokens = without_tests(tokens(source));
        let mut translated = HashSet::new();
        for (i, token) in tokens.iter().enumerate() {
            let Text(text) = token else {
                continue;
            };
            if translated.contains(&i) {
                continue;
            }
            let call = i.checked_sub(2).map(|i| &tokens[i]);
            let second = match &tokens[i + 1..] {
                [Sign(','), Text(second), ..] if i > 0 && tokens[i - 1] == Sign('(') => {
                    let known =
                        matches!(call, Some(Word(w)) if ["tr", "t", "pick"].contains(&w.as_str()));
                    let foreign = second.chars().any(|c| "çğıöşüÇĞİÖŞÜ".contains(c));
                    let tuple = !matches!(call, Some(Word(_)));
                    (known || tuple && foreign).then_some((i + 2, second))
                }
                rest if translations => {
                    // `"a" | "b" => "c"` translates both.
                    let more = rest
                        .chunks(2)
                        .take_while(|c| matches!(c, [Sign('|'), Text(_)]));
                    let more = 2 * more.count();
                    match &rest[more..] {
                        [Sign('='), Sign('>'), Text(second), ..] => Some((i + more + 3, second)),
                        [Sign('='), Sign('>'), Sign('{'), Text(second), Sign('}'), ..] => {
                            Some((i + more + 4, second))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            match second {
                Some((place, second)) => {
                    translated.insert(place);
                    // "Group    Ctrl+G": the name alone is on the screen too.
                    let parts = text.split("  ").zip(second.split("  "));
                    for (own, other) in parts.chain([(text.as_str(), second.as_str())]) {
                        self.turkish.insert(name(own), name(other));
                        self.english.insert(name(other), name(own));
                    }
                }
                None => {
                    let parts = text.split("  ").chain([text.as_str()]);
                    self.plain.extend(parts.map(name));
                }
            }
        }
    }

    /// Whether a name is on the screen in this language.
    fn shows(&self, wanted: &str, turkish: bool) -> bool {
        let (own, other) = if turkish {
            (&self.english, &self.turkish)
        } else {
            (&self.turkish, &self.english)
        };
        // Other texts of the source are names of fields, files and formats.
        let plain = self.plain.iter().filter(|text| {
            let first = text.chars().next();
            let label = |c: char| c.is_uppercase() || c.is_ascii_digit() || "+/“★".contains(c);
            first.is_some_and(label) && !other.contains_key(*text)
        });
        own.contains_key(wanted)
            || own
                .keys()
                .chain(plain)
                .any(|text| text == wanted || fits(text, wanted))
    }

    /// What is wrong with a bold text, if something is.
    fn problem(&self, text: &str, turkish: bool) -> Option<String> {
        let text = name(text);
        let known = |part: &str| {
            let mut others = OTHER_SCREENS
                .iter()
                .map(|(en, tr)| if turkish { *tr } else { *en });
            self.shows(part, turkish) || keys(part) || others.any(|other| part == other)
        };
        let sentence = text.ends_with(['.', ':', '!', '?']);
        if known(&text) || sentence || text.split(['›', '→']).all(|part| known(part.trim())) {
            return None;
        }
        let other = if turkish {
            &self.turkish
        } else {
            &self.english
        };
        Some(match other.get(&text) {
            Some(here) => {
                format!("“{text}” is the name in the other language, here it is “{here}”")
            }
            None => format!("“{text}” is not on the screen"),
        })
    }
}

/// `Copy {name}` on the screen is any name in the document.
fn fits(text: &str, wanted: &str) -> bool {
    if !text.contains('{') {
        return false;
    }
    let mut fixed = vec![];
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        fixed.push(before);
        rest = after.split_once('}').map_or("", |(_, after)| after);
    }
    fixed.push(rest);
    if fixed.iter().map(|part| letters(part)).sum::<usize>() < 4 {
        return false;
    }
    let mut place = 0;
    for (i, part) in fixed.iter().enumerate() {
        match wanted[place..].find(*part) {
            Some(0) if i == 0 => place = part.len(),
            Some(at) if i > 0 && (at > 0 || part.is_empty()) => place += at + part.len(),
            _ => return false,
        }
    }
    fixed.last().is_some_and(|last| wanted.ends_with(*last))
}

/// `Ctrl+Shift+Z`, `W`, `F11`.
fn keys(text: &str) -> bool {
    const KEYS: [&str; 14] = [
        "Ctrl", "Shift", "Alt", "Esc", "Enter", "Space", "Boşluk", "Tab", "Delete", "Win", "Home",
        "End", "WASD", "ZQSD",
    ];
    let key = |key: &str| {
        let function = key.strip_prefix('F').and_then(|n| n.parse::<u8>().ok());
        KEYS.contains(&key)
            || key.chars().count() == 1
            || function.is_some_and(|n| (1..=12).contains(&n))
    };
    text.split(['+', ' ', '/'])
        .filter(|part| !part.is_empty())
        .all(key)
}

/// Everything bold in a guide is a name on the screen in the language of the file.
fn names(tree: &Tree, screen: &Screen) -> Vec<String> {
    let mut problems = vec![];
    for document in tree.documents.iter().filter(|document| document.guide()) {
        for (line, text) in &document.page.bold {
            if let Some(why) = screen.problem(text, document.turkish()) {
                problems.push(format!("{}:{line}: {why}", document.path));
            }
        }
        for line in &document.page.unfinished {
            problems.push(format!("{}:{line}: ** never ends", document.path));
        }
    }
    problems
}

// ---------------------------------------------------------------- the documents of this repository

fn nothing(problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{} problems\n{}\n",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn links_and_headings_exist() -> Done {
    nothing(links(&Tree::read(&root())?));
    Ok(())
}

#[test]
fn nothing_internal_or_private_is_named() -> Done {
    nothing(private(&Tree::read(&root())?));
    Ok(())
}

#[test]
fn bold_names_are_on_the_screen() -> Done {
    nothing(names(&Tree::read(&root())?, &Screen::read(&root())?));
    Ok(())
}

#[test]
fn both_languages_have_the_same_headings_and_pictures() -> Done {
    nothing(languages(&Tree::read(&root())?));
    Ok(())
}

#[test]
fn every_package_is_in_the_architecture() -> Done {
    nothing(packages(&Tree::read(&root())?));
    Ok(())
}

#[test]
fn pictures_have_a_description() -> Done {
    nothing(descriptions(&Tree::read(&root())?));
    Ok(())
}

#[test]
fn pictures_exist_and_are_small() -> Done {
    nothing(pictures(&Tree::read(&root())?));
    Ok(())
}

// ---------------------------------------------------------------- the checks themselves

/// A small repository in a temporary folder.
fn sample(files: &[(&str, &str)]) -> io::Result<(tempfile::TempDir, Tree)> {
    let folder = tempfile::tempdir()?;
    for (path, text) in files {
        let place = folder.path().join(path);
        fs::create_dir_all(place.parent().unwrap_or(folder.path()))?;
        fs::write(place, text)?;
    }
    let tree = Tree::read(folder.path())?;
    Ok((folder, tree))
}

#[test]
fn a_broken_link_is_noticed() -> Done {
    let start = format!(
        "# One\n\n[a](docs/a.md) [b](docs/a.md#two-words) ![c](docs/no.png)\n\
         [d](docs/A.md) [e](docs/a.md#three) [f](docs/gone.md)\n\n```\n[g](code.md)\n```\n\
         `[h](code.md)` [i](https://example.org/x) [j](#one) [k](#two)\n[l](docs/PHASE-1.md)\n\
         <a href=\"docs/no.md\">m</a> [n](../issues)\n\n[o]: docs/lost.md\n\
         {REPOSITORY}/blob/main/docs/a.md#two-words and {REPOSITORY}/blob/v1/docs/b.md.\n\
         {REPOSITORY}/releases/latest/download/REngine-setup.exe\n"
    );
    let (_folder, tree) = sample(&[
        ("README.md", &start),
        (
            "docs/a.md",
            "## Two *words*\n[up](../README.md#one) [same](b%20c.md)\n",
        ),
        ("docs/b c.md", ""),
        ("docs/PHASE-1.md", "[anywhere](nowhere.md)"),
    ])?;
    let found = links(&tree);
    let expected = [
        "README.md:4: link to docs/A.md: does not exist",
        "README.md:4: link to docs/a.md#three: has no such heading",
        "README.md:4: link to docs/gone.md: does not exist",
        "README.md:9: link to #two: has no such heading",
        "README.md:10: link to docs/PHASE-1.md: is an internal document",
        "README.md:11: link to docs/no.md: does not exist",
        "README.md:11: link to ../issues: leaves the repository, write the whole address",
        "README.md:13: link to docs/lost.md: does not exist",
        "README.md:14: link to blob/v1/docs/b.md: does not exist",
        "README.md:15: link to releases/latest/download/REngine-setup.exe: a release only has \
         REngine-Setup.exe, REngine-Portable.zip, SHA256SUMS",
    ];
    assert_eq!(found, expected);
    Ok(())
}

#[test]
fn anchors_are_those_of_the_website() {
    let page = Page::read(
        "# What **you** need\n## Bilinen sınırlar\n## İlk `Oyun`: 1 & 2?\n### [A](b) file_name\n\
         ## A file_name\n\n<a id=\"own\"></a>\n",
    );
    for anchor in [
        "what-you-need",
        "bilinen-sınırlar",
        "i\u{307}lk-oyun-1--2",
        "a-file_name",
        "a-file_name-1",
        "own",
    ] {
        assert!(
            page.anchors.contains(anchor),
            "{anchor} is not in {:?}",
            page.anchors
        );
    }
    assert_eq!(page.headings[2], (3, 2, "İlk Oyun: 1 & 2?".into()));
}

#[test]
fn a_wrong_name_is_noticed() -> Done {
    let mut screen = Screen::default();
    screen.add(
        r##"
        // tr("Comment", "Yorum")
        fn draw(ui: &mut Ui) {
            ui.button(tr("Create project", "Proje oluştur"));
            ui.button(tr("Group    Ctrl+G", "Grupla    Ctrl+G"));
            ui.button(tr("Connect {n}", "{n} bağla").replace('"', "Quote"));
            let (one, two) = ("Low", "Düşük");
            ui.label("Pine Ridge").on_hover_text(r#"Raw "text""#);
        }
        #[cfg(test)]
        mod tests {
            fn a() { if true { tr("Only a test", "Yalnız test"); } }
        }
        fn after() -> &'static str { "After" }
        "##,
        false,
    );
    screen.add(
        r#"match t { "Saved." | "Stored" => { "Kaydedildi." } _ => "x" }"#,
        true,
    );
    let english = "**Create project**, **Group**, **Connect Cursor**, **Low**, **Pine Ridge**, \
        **After**, **Stored**, **Ctrl+Shift+Z**, **Low** › **After**, **Low › After**, **F11**, \
        **More info**, **A whole sentence.** **[Any link](README.md)** `**code**` \
        **Raw \"text\"**";
    let wrong = "**Proje oluştur** **Create a\nproject** **Comment** **Only a test** **Düşük** \
        **Pine**\n\n**open\n\nend";
    let turkish = "**Proje oluştur** **Cursor bağla** **Kaydedildi.** **Pine Ridge** \
        **Ek bilgi** **Boşluk** **Create project** **Low**";
    let (_folder, tree) = sample(&[
        ("README.md", english),
        ("docs/guide/a.md", wrong),
        ("docs/guide/a.tr.md", turkish),
        ("CONTRIBUTING.md", "**Anything** is fine for developers."),
    ])?;
    let expected = [
        "docs/guide/a.md:1: “Proje oluştur” is the name in the other language, here it is \
         “Create project”",
        "docs/guide/a.md:1: “Create a project” is not on the screen",
        "docs/guide/a.md:2: “Comment” is not on the screen",
        "docs/guide/a.md:2: “Only a test” is not on the screen",
        "docs/guide/a.md:2: “Düşük” is the name in the other language, here it is “Low”",
        "docs/guide/a.md:2: “Pine” is not on the screen",
        "docs/guide/a.md:4: ** never ends",
        "docs/guide/a.tr.md:1: “Create project” is the name in the other language, here it is \
         “Proje oluştur”",
        "docs/guide/a.tr.md:1: “Low” is the name in the other language, here it is “Düşük”",
    ];
    assert_eq!(names(&tree, &screen), expected);
    Ok(())
}

#[test]
fn a_missing_heading_picture_or_translation_is_noticed() -> Done {
    let same = "# A\n![A rather long text](../images/first-game-1-template.jpg)\n## B\n";
    let (_folder, tree) = sample(&[
        ("docs/guide/same.md", same),
        (
            "docs/guide/same.tr.md",
            "# Ä\n![Uzun bir metin](../images/tr/first-game-1.jpg)\n## C\n",
        ),
        ("docs/guide/other.md", "# A\n## B\n![Short](x.jpg)\n"),
        ("docs/guide/other.tr.md", "# A\n### B\n## C\n"),
        ("docs/guide/alone.md", "# A\n"),
        ("docs/guide/lost.tr.md", "# A\n"),
    ])?;
    let expected = [
        "docs/guide/alone.md: docs/guide/alone.tr.md is missing",
        "docs/guide/lost.tr.md: docs/guide/lost.md is missing",
        "the headings differ: docs/guide/other.md:2: ## B / docs/guide/other.tr.md:2: ### B",
        "docs/guide/other.md shows [\"x\"], but docs/guide/other.tr.md shows []",
    ];
    assert_eq!(languages(&tree), expected);
    assert_eq!(
        descriptions(&tree),
        ["docs/guide/other.md:3: x.jpg needs a description"]
    );
    Ok(())
}

#[test]
fn large_and_missing_pictures_are_noticed() -> Done {
    let text = "![A small picture](a.png) ![A wide picture](b.png) ![A lost picture](c.png) \
        ![A heavy picture](d.svg) ![Another website](https://example.org/e.png)";
    let text = &format!("{text} ![By its address]({REPOSITORY}/raw/v1/f.png)");
    let (folder, _) = sample(&[("README.md", text), ("d.svg", &" ".repeat(300 << 10))])?;
    image::RgbImage::new(1600, 4).save(folder.path().join("a.png"))?;
    image::RgbImage::new(1601, 4).save(folder.path().join("b.png"))?;
    let expected = [
        "b.png is 1601 pixels wide, 1600 are enough",
        "c.png does not exist, see README.md:1",
        "d.svg has 300 KB, 250 are enough",
        "f.png does not exist, see README.md:1",
    ];
    assert_eq!(pictures(&Tree::read(folder.path())?), expected);
    Ok(())
}

#[test]
fn private_and_internal_words_are_noticed() -> Done {
    let text = "%LOCALAPPDATA%\\REngine, git@github.com:a/b.git, checkout@v6.1.0: fine\n\
        docs/PHASE-1\nC:\\Users\\somebody\nsome.body@example.org\nghp_0123\nCo-authored-by: X\n";
    let (_folder, tree) = sample(&[
        ("README.md", text),
        ("docs/CONTINUATION.md", "C:\\secret"),
        ("installer/package/texts/Read me.txt", "/home/somebody"),
    ])?;
    let expected = [
        "README.md:2: names an internal document",
        "README.md:3: names a folder of one computer",
        "README.md:4: names an e-mail address",
        "README.md:5: names a key",
        "README.md:6: names a program as author",
        "installer/package/texts/Read me.txt:1: names a folder of one computer",
    ];
    assert_eq!(private(&tree), expected);
    Ok(())
}

#[test]
fn a_package_without_a_description_is_noticed() -> Done {
    let (_folder, tree) = sample(&[
        ("docs/ARCHITECTURE.md", "`rengine_a` and rengine_bc"),
        ("crates/a/Cargo.toml", "[package]\nname = \"rengine_a\"\n"),
        (
            "installer/b/Cargo.toml",
            "[package]\nname = \"rengine_b\"\n",
        ),
    ])?;
    assert_eq!(
        packages(&tree),
        ["docs/ARCHITECTURE.md does not name rengine_b"]
    );
    Ok(())
}

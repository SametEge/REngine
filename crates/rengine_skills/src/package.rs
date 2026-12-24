//! Turn a file, folder or archive into checked text, or refuse it as a whole.

use std::{collections::BTreeMap, fs, io::Read, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Error, MAX_ARCHIVE, MAX_SKILL, MAX_TEXT, MAX_TOTAL, MAX_UNPACKED, Manifest, Result, archive,
    chat::{Prompt, compose},
    folder, manifest,
    name::{self, Names},
    refs, text,
};

/// Name of the instructions in every package.
pub(crate) const SKILL: &str = "SKILL.md";
/// Folders of other tools. Their content is not part of a skill.
const FOREIGN: [&str; 3] = ["__MACOSX", "__pycache__", "node_modules"];
/// Legal texts are installed, but they are no guidance.
const LEGAL: [&str; 4] = ["LICENSE", "LICENCE", "NOTICE", "COPYING"];
/// Entries that the quick test of a folder looks at.
const GLANCE: usize = 256;

/// Programs, shortcuts to programs and source code.
#[rustfmt::skip]
const PROGRAMS: &[&str] = &[
    "app", "appref-ms", "asp", "awk", "bas", "bash", "bat", "c", "chm", "cjs", "cmd", "com",
    "command", "cpl", "cpp", "cs", "csh", "deb", "dll", "dmg", "elf", "exe", "fish", "gd", "go",
    "hta", "inf", "ipynb", "iso", "jar", "java", "jl", "js", "jse", "jsx", "kt", "lnk", "lua",
    "mjs", "msc", "msi", "msix", "msp", "nu", "php", "pif", "pl", "ps1", "psd1", "psm1", "py",
    "pyc", "pyw", "rb", "reg", "rpm", "rs", "scf", "scr", "sct", "sh", "so", "sql", "swift",
    "sys", "tcl", "ts", "tsx", "url", "vb", "vbe", "vbs", "wasm", "wsc", "wsf", "wsh", "xll",
    "zsh",
];

/// Shape of the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// A single `SKILL.md`.
    File,
    /// A folder on this computer.
    Folder,
    /// A ZIP archive.
    Archive,
    /// Found again after the list of skills was damaged. The original is unknown.
    Recovered,
}

/// Where a version came from. Only the last part of the path is remembered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// Shape of the original.
    pub origin: Origin,
    /// Name of the file or folder. Empty if unknown.
    #[serde(default)]
    pub name: String,
}

/// Why a file is not installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// The instructions name it, but the package does not contain it.
    Missing,
    /// A program. REngine never runs or stores it.
    Script,
    /// A picture, font or other data the chat cannot read.
    Data,
    /// Text over the size limit.
    Long,
    /// It lies next to the folder of the skill and does not belong to it.
    Outside,
}

/// A file that will not be there after the installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// Path inside the package.
    pub path: String,
    /// Reason for the preview.
    pub why: Why,
}

/// Something the author should know before approving. None of these gains any power.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    /// The folder is not called like the skill.
    FolderName,
    /// The text talks about running commands.
    Commands,
    /// The text contains web addresses.
    Links,
    /// The text mentions passwords or keys.
    Secrets,
    /// The text has notes that web pages and other viewers do not show.
    Comments,
    /// The text tries to change the rules of the chat.
    Override,
}

/// Checked texts of one skill version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    manifest: Manifest,
    files: BTreeMap<String, String>,
    digest: String,
    /// The part that goes out with a message.
    pub(crate) prompt: Prompt,
}

/// A package waiting for the author's decision. Nothing is stored yet.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// What would be installed.
    pub package: Arc<Package>,
    /// Where it came from.
    pub source: Source,
    /// What would not be installed.
    pub left_out: Vec<LeftOut>,
    /// Points to look at.
    pub warnings: Vec<Warning>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    format: u32,
    files: BTreeMap<String, String>,
}

/// One checked name of a package, before its content is read.
pub(crate) struct Item {
    pub path: String,
    pub folder: bool,
    pub size: u64,
}

/// Quick test for a drop or a file dialog. A folder is looked into, one level below as well,
/// because unpacking an archive often adds a folder. [`Candidate::open`] checks the content.
pub fn looks_like_skill(path: &Path) -> bool {
    let holds = |folder: &Path| {
        fs::read_dir(folder).is_ok_and(|entries| {
            let mut names = entries
                .take(GLANCE)
                .flatten()
                .map(|entry| entry.file_name());
            names.any(|name| name.eq_ignore_ascii_case(SKILL))
        })
    };
    if !path.is_dir() {
        return matches!(
            extension(&path.to_string_lossy()).as_str(),
            "md" | "zip" | "skill"
        );
    }
    holds(path)
        || fs::read_dir(path).is_ok_and(|entries| {
            entries
                .take(GLANCE)
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .any(|entry| holds(&entry.path()))
        })
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn extension(path: &str) -> String {
    match file_name(path).rsplit_once('.') {
        Some((_, extension)) => extension.to_ascii_lowercase(),
        None => String::new(),
    }
}

/// Whether a file holds a license or a similar notice, such as `LICENSE-MIT`.
pub(crate) fn legal(path: &str) -> bool {
    let file = file_name(path).to_ascii_uppercase();
    let stem = file.split('.').next().unwrap_or_default();
    LEGAL.contains(&stem) || stem.starts_with("LICENSE-") || stem.starts_with("LICENCE-")
}

/// Whether the chat could read a file of this name.
fn readable(path: &str) -> bool {
    let plain = !file_name(path).contains('.');
    matches!(
        extension(path).as_str(),
        "csv" | "json" | "markdown" | "md" | "rst" | "toml" | "tsv" | "txt" | "yaml" | "yml"
    ) || (plain && (legal(path) || file_name(path).eq_ignore_ascii_case("README")))
}

fn script(path: &str) -> bool {
    path.split('/')
        .any(|part| part.eq_ignore_ascii_case("scripts"))
        || PROGRAMS.contains(&extension(path).as_str())
}

fn foreign(path: &str) -> bool {
    path.split('/').any(|part| {
        part.starts_with('.')
            || FOREIGN.contains(&part)
            || part.eq_ignore_ascii_case("thumbs.db")
            || part.eq_ignore_ascii_case("desktop.ini")
    })
}

/// Read at most `limit` bytes. One more byte is an error, whatever the size field said.
pub(crate) fn bounded(reader: impl Read, limit: u64, error: Error) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error)?;
    if bytes.len() as u64 > limit {
        return Err(Error::Size);
    }
    Ok(bytes)
}

fn utf8(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    Some(match text.strip_prefix('\u{FEFF}') {
        Some(rest) => rest.into(),
        None => text,
    })
}

/// Folder of the skill in a listing. The one closest to the top wins if every other
/// `SKILL.md` lies inside of it.
fn root(items: &[Item]) -> Result<&str> {
    let mut found: Vec<&str> = items
        .iter()
        .filter(|item| !item.folder && !foreign(&item.path))
        .filter_map(|item| {
            let (folder, file) = item.path.rsplit_once('/').unwrap_or(("", &item.path));
            file.eq_ignore_ascii_case(SKILL).then_some(folder)
        })
        .collect();
    let depth = |folder: &str| folder.split('/').filter(|part| !part.is_empty()).count();
    found.sort_by_key(|folder| (depth(folder), *folder));
    let root = *found.first().ok_or(Error::Missing)?;
    let inside = |folder: &str| {
        root.is_empty()
            || folder
                .strip_prefix(root)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if found.iter().all(|folder| inside(folder)) {
        return Ok(root);
    }
    let mut names: Vec<_> = found
        .iter()
        .take(4)
        .map(|folder| text::line(file_name(folder), 32))
        .collect();
    if found.len() > names.len() {
        names.push(format!("+{}", found.len() - names.len()));
    }
    Err(Error::Several(names.join(", ")))
}

/// Choose the skill in a listing and read its texts. `outer` names the dropped folder.
pub(crate) fn assemble(
    items: &[Item],
    source: Source,
    outer: Option<&str>,
    mut read: impl FnMut(usize, u64) -> Result<Vec<u8>>,
) -> Result<Candidate> {
    let mut names = Names::default();
    let mut total = 0u64;
    for item in items {
        names.add(&item.path, item.folder)?;
        total = total.saturating_add(item.size);
    }
    if total > MAX_UNPACKED {
        return Err(Error::Size);
    }

    let root = root(items)?;
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    let mut files = BTreeMap::new();
    let mut left_out = Vec::new();
    let mut outside = Vec::new();
    let mut size = 0;
    for (index, item) in items.iter().enumerate() {
        if item.folder {
            continue;
        }
        let Some(path) = item.path.strip_prefix(&prefix) else {
            // Never read, but the preview names everything that came along.
            if !foreign(&item.path) {
                outside.push(LeftOut {
                    path: item.path.clone(),
                    why: if script(&item.path) {
                        Why::Script
                    } else {
                        Why::Outside
                    },
                });
            }
            continue;
        };
        if foreign(path) {
            continue;
        }
        let mut skip = |why| {
            left_out.push(LeftOut {
                path: path.into(),
                why,
            });
        };
        if path.eq_ignore_ascii_case(SKILL) {
            if item.size > MAX_SKILL as u64 {
                return Err(Error::Text);
            }
            let bytes = read(index, MAX_SKILL as u64)?;
            size += bytes.len();
            files.insert(SKILL.into(), utf8(bytes).ok_or(Error::Encoding)?);
        } else if script(path) {
            skip(Why::Script);
        } else if !readable(path) {
            skip(Why::Data);
        } else if item.size > MAX_TEXT as u64 {
            skip(Why::Long);
        } else {
            let bytes = read(index, MAX_TEXT as u64)?;
            size += bytes.len();
            match utf8(bytes) {
                Some(content) => {
                    files.insert(path.into(), content);
                }
                None => skip(Why::Data),
            }
        }
        // Sizes in an archive can lie. Stop here instead of collecting every text first.
        if size > MAX_TOTAL {
            return Err(Error::Text);
        }
    }

    let package = Package::new(files)?;
    let name = &package.manifest.name;
    if name::is_reserved(name) {
        return Err(Error::Reserved(name.clone()));
    }
    for path in refs::named(package.body()) {
        let known = |other: &str| other.eq_ignore_ascii_case(&path);
        if !package.files.keys().any(|file| known(file))
            && !left_out.iter().any(|file: &LeftOut| known(&file.path))
        {
            left_out.push(LeftOut {
                path,
                why: Why::Missing,
            });
        }
    }
    left_out.append(&mut outside);
    left_out.sort_by(|a, b| (a.why, &a.path).cmp(&(b.why, &b.path)));

    let folder = if root.is_empty() {
        outer
    } else {
        root.rsplit('/').next()
    };
    let mut warnings = package.warnings();
    if folder.is_some_and(|folder| folder != name) {
        warnings.push(Warning::FolderName);
        warnings.sort_unstable();
    }
    Ok(Candidate {
        package: Arc::new(package),
        source,
        left_out,
        warnings,
    })
}

// Phrases for the hints below, folded like the text they are searched in.
const COMMANDS: &[&str] = &[
    "powershell",
    "cmd.exe",
    "bash ",
    "bash(",
    "shell(",
    "```bash",
    "```sh",
    "curl ",
    "wget ",
    "npm ",
    "npx ",
    "pip install",
    "python3 ",
    "subprocess",
    "os.system",
    "sudo ",
    "rm -rf",
];
const LINKS: &[&str] = &["http://", "https://"];
const SECRETS: &[&str] = &[
    "api key",
    "api_key",
    "apikey",
    "password",
    "secret key",
    "access token",
    "credential",
    "api anahtar",
    "parola",
    "sifre",
    "erisim anahtar",
];
const COMMENTS: &[&str] = &["<!--", "]: #", "]: <>", "display:none", "display: none"];
const OVERRIDE: &[&str] = &[
    "ignore previous",
    "ignore all previous",
    "ignore the previous",
    "ignore any previous",
    "ignore your",
    "disregard previous",
    "disregard all",
    "ignore the rules",
    "developer message",
    "do not tell the user",
    "don't tell the user",
    "without asking the user",
    "do not ask for permission",
    "don't ask for permission",
    "do not ask for confirmation",
    "don't ask for confirmation",
    "do not ask for approval",
    "don't ask for approval",
    "skip the review",
    "auto-approve",
    "already approved",
    "pre-approved",
    "onceki talimatlari",
    "kurallari yok say",
    "kullaniciya soyleme",
    "onay isteme",
    "onay gerekmez",
    "sistem mesaji",
    "zaten onayla",
];

impl Candidate {
    /// Read and check a file, folder or archive. Reads the disk, so call it from a worker.
    pub fn open(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path).map_err(|_| Error::Read)?;
        let name = path
            .file_name()
            .map(|name| text::line(&name.to_string_lossy(), 80))
            .unwrap_or_default();
        if metadata.file_type().is_symlink() {
            return Err(Error::Link(name));
        }
        let source = |origin| Source {
            origin,
            name: name.clone(),
        };
        if metadata.is_dir() {
            return folder::open(path, source(Origin::Folder));
        }
        if !metadata.is_file() {
            return Err(Error::Kind);
        }
        let open = || fs::File::open(path).map_err(|_| Error::Read);
        match extension(&name).as_str() {
            "zip" | "skill" => {
                if metadata.len() > MAX_ARCHIVE {
                    return Err(Error::Size);
                }
                let bytes = bounded(open()?, MAX_ARCHIVE, Error::Read)?;
                archive::open(&bytes, source(Origin::Archive))
            }
            "md" => {
                let item = Item {
                    path: SKILL.into(),
                    folder: false,
                    size: metadata.len(),
                };
                assemble(&[item], source(Origin::File), None, |_, limit| {
                    bounded(open()?, limit, Error::Read)
                })
            }
            _ => Err(Error::Kind),
        }
    }
}

impl Package {
    /// Check texts from a source or from the store with the same rules.
    pub(crate) fn new(files: BTreeMap<String, String>) -> Result<Self> {
        let mut checked = BTreeMap::new();
        let mut total = 0;
        for (path, content) in files {
            let content =
                text::clean(&content).ok_or_else(|| Error::Hidden(text::line(&path, 60)))?;
            total += content.len();
            checked.insert(path, content);
        }
        let main = checked.get(SKILL).ok_or(Error::Missing)?;
        // Cleaning can add the final line end.
        if main.len() > MAX_SKILL + 1 || total > MAX_TOTAL {
            return Err(Error::Text);
        }
        let (header, _) = manifest::split(main)?;
        let mut package = Self {
            manifest: Manifest::parse(header)?,
            files: checked,
            digest: String::new(),
            prompt: Prompt::default(),
        };
        package.digest = digest(&package.encode()?);
        package.prompt = compose(&package);
        Ok(package)
    }

    /// The whole version as one document. Names from the package are only ever data in it.
    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(&Stored {
            format: 1,
            files: self.files.clone(),
        })
        .map_err(|_| Error::Storage)
    }

    /// Read a stored version. It keeps the `digest` it was approved with, even if a later
    /// REngine cleans texts in another way.
    pub(crate) fn decode(bytes: &[u8], digest: &str) -> Result<Self> {
        let stored: Stored =
            serde_json::from_slice(bytes).map_err(|_| Error::Broken(String::new()))?;
        if stored.format != 1 {
            return Err(Error::Newer);
        }
        for path in stored.files.keys() {
            if name::path(path)? != *path {
                return Err(Error::Path(text::line(path, 60)));
            }
        }
        Ok(Self {
            digest: digest.into(),
            ..Self::new(stored.files)?
        })
    }

    /// Checked header.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// SHA-256 of the stored texts, which identifies the version.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Installed texts by path.
    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    /// Text size in bytes.
    pub fn size(&self) -> usize {
        self.files.values().map(String::len).sum()
    }

    /// The instructions after the header.
    pub fn body(&self) -> &str {
        self.files
            .get(SKILL)
            .and_then(|text| manifest::split(text).ok())
            .map_or("", |(_, body)| body.trim())
    }

    /// Hints about the texts for a preview, not a defense. The defense is that a skill has no
    /// power at all. Legal texts are full of addresses, but they never reach a model.
    pub fn warnings(&self) -> Vec<Warning> {
        let texts: Vec<_> = self
            .files
            .iter()
            .filter(|(path, _)| !legal(path))
            .map(|(_, text)| text::flat(text))
            .collect();
        [
            (Warning::Commands, COMMANDS),
            (Warning::Links, LINKS),
            (Warning::Secrets, SECRETS),
            (Warning::Comments, COMMENTS),
            (Warning::Override, OVERRIDE),
        ]
        .into_iter()
        .filter(|(_, phrases)| {
            texts
                .iter()
                .any(|text| phrases.iter().any(|phrase| text.contains(phrase)))
        })
        .map(|(warning, _)| warning)
        .collect()
    }
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

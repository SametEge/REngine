//! What is and what is not inside the program that players receive.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

type Check = Result<(), Box<dyn Error>>;

const MANIFEST: &str = env!("CARGO_MANIFEST_DIR");
const TARGET: &str = "x86_64-pc-windows-msvc";
/// Parts of the editor, and libraries that connect to a network or keep keys.
const FORBIDDEN: [&str; 32] = [
    "arboard",
    "h2",
    "hyper",
    "interprocess",
    "jsonschema",
    "keyring",
    "keyring-core",
    "mio",
    "native-tls",
    "nvml-wrapper",
    "openssl",
    "openssl-sys",
    "rengine_ai",
    "rengine_collab",
    "rengine_editor",
    "rengine_export",
    "rengine_mcp",
    "rengine_physics",
    "rengine_runtime",
    "rengine_server",
    "rengine_skills",
    "rengine_ui",
    "reqwest",
    "rustls",
    "schannel",
    "snow",
    "socket2",
    "tokio",
    "tungstenite",
    "ureq",
    "webbrowser",
    "zip",
];

fn cargo(arguments: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new(env!("CARGO"))
        .args(arguments)
        .args(["--locked", "--offline", "--manifest-path"])
        .arg(Path::new(MANIFEST).join("Cargo.toml"))
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// Name and version of every library that is linked into the program for Windows.
fn linked() -> Result<BTreeSet<(String, String)>, Box<dyn Error>> {
    let tree = cargo(&[
        "tree",
        "--package=rengine_player",
        "--edges=normal,no-proc-macro",
        "--target",
        TARGET,
        "--prefix=none",
        "--format={p}",
    ])?;
    let package = |line: &str| {
        let mut words = line.split_whitespace();
        let name = words.next()?.to_owned();
        let version = words.next()?.trim_start_matches('v').to_owned();
        Some((name, version))
    };
    Ok(tree.lines().filter_map(package).collect())
}

#[test]
fn the_player_has_no_account_network_or_editor_code() -> Check {
    let linked = linked()?;
    assert!(linked.len() > 50, "{}", linked.len());
    let found: Vec<_> = linked
        .iter()
        .filter(|(name, _)| FORBIDDEN.contains(&name.as_str()))
        .collect();
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn the_notices_name_every_library() -> Check {
    let notices = fs::read_to_string(Path::new(MANIFEST).join("licenses.txt"))?;
    let named: BTreeSet<_> = notices
        .lines()
        .skip_while(|line| *line != LIST)
        .skip(2)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.to_owned(), words.next()?.to_owned()))
        })
        .collect();
    let mut linked = linked()?;
    linked.retain(|(name, _)| !name.starts_with("rengine_"));
    assert_eq!(
        named, linked,
        "run: cargo test -p rengine_player --test dependencies -- --ignored"
    );
    for part in [
        "Mozilla Public License Version 2.0",
        "SIL OPEN FONT LICENSE",
        "UBUNTU FONT LICENCE",
        "Bitstream Vera",
        "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION",
    ] {
        assert!(notices.contains(part), "{part}");
    }
    let personal = std::env::var("USERNAME").unwrap_or_default();
    assert!(personal.is_empty() || !notices.contains(&format!("\\{personal}")));
    Ok(())
}

const LIST: &str = "PACKAGES";
const INTRO: &str = "\
OPEN SOURCE SOFTWARE IN THIS GAME

Bu oyun REngine ile yapıldı. Programı aşağıdaki açık kaynak paketlerini içerir.
This game was made with REngine. Its program contains the open source packages below.

The source code of each package is available, without charge, at
https://crates.io/crates/<name>/<version>";

struct Package {
    folder: PathBuf,
    license: String,
}

/// License files that apply to the use of a package in the program.
fn texts(package: &Package) -> Result<Vec<String>, Box<dyn Error>> {
    const NAMES: [&str; 6] = [
        "license",
        "licence",
        "copying",
        "notice",
        "unlicense",
        "copyright",
    ];
    let mut files = vec![];
    for entry in fs::read_dir(&package.folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type()?.is_file() && NAMES.iter().any(|start| name.starts_with(start)) {
            files.push((name, fs::read_to_string(entry.path())?));
        }
    }
    files.sort();
    // One of several offered licenses is enough. MIT is the shortest.
    let choice = !package.license.contains("AND") && package.license.contains("MIT");
    let mit = |text: &str| text.contains("Permission is hereby granted, free of charge");
    if choice && files.iter().any(|(_, text)| mit(text)) {
        files.retain(|(name, text)| mit(text) || name.contains("notice") || name.contains("third"));
    }
    let fonts = package.folder.join("fonts");
    if fonts.is_dir() {
        let mut found = vec![];
        for entry in fs::read_dir(fonts)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "txt") {
                found.push((String::new(), fs::read_to_string(path)?));
            }
        }
        found.sort();
        files.extend(found);
    }
    Ok(files.into_iter().map(|(_, text)| text).collect())
}

/// Collect the notices again after a change of the dependencies.
#[test]
#[ignore = "writes licenses.txt"]
fn write_the_notices() -> Check {
    let metadata: Value = serde_json::from_str(&cargo(&[
        "metadata",
        "--format-version=1",
        "--filter-platform",
        TARGET,
    ])?)?;
    let mut packages = BTreeMap::new();
    for p in metadata["packages"].as_array().ok_or("no packages")? {
        let text = |field: &str| p[field].as_str().unwrap_or_default().to_owned();
        let manifest = PathBuf::from(text("manifest_path"));
        let package = Package {
            folder: manifest.parent().ok_or("no folder")?.to_owned(),
            license: text("license"),
        };
        packages.insert((text("name"), text("version")), package);
    }
    let mut list = vec![];
    // Text without its line breaks, the text itself and the packages that use it.
    let mut groups: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut apache = vec!["The Rust standard library".to_owned()];
    for key in linked()? {
        let (name, version) = &key;
        if name.starts_with("rengine_") {
            continue;
        }
        let package = packages
            .get(&key)
            .ok_or(format!("unknown package {name}"))?;
        let label = format!("{name} {version}");
        list.push(format!("{label}  {}", package.license));
        let texts = texts(package)?;
        let bundled = name != "epaint_default_fonts";
        if (texts.is_empty() || !bundled) && package.license.contains("Apache-2.0") {
            apache.push(label.clone());
        } else if texts.is_empty() && package.license != "CC0-1.0" {
            return Err(format!("{label} has no license text").into());
        }
        for text in texts {
            let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let group = groups.entry(words).or_insert_with(|| (text, vec![]));
            if !group.1.contains(&label) {
                group.1.push(label.clone());
            }
        }
    }
    let standard = groups
        .iter_mut()
        .filter(|(words, _)| words.starts_with("Apache License Version 2.0"))
        .max_by_key(|(_, (_, users))| users.len())
        .ok_or("no Apache license")?;
    standard.1.1.extend(apache);
    let mut out = format!("{INTRO}\n\n{LIST}\n\n{}\n", list.join("\n"));
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.1.cmp(&b.1)));
    for (text, mut users) in groups {
        users.sort();
        let line = "-".repeat(78);
        let text: Vec<_> = text.trim().lines().map(str::trim_end).collect();
        out += &format!(
            "\n{line}\nUsed by: {}\n{line}\n\n{}\n",
            users.join(", "),
            text.join("\n")
        );
    }
    fs::write(Path::new(MANIFEST).join("licenses.txt"), out)?;
    Ok(())
}

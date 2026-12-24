//! The workspace as cargo sees it, and the way in which its programs are built for others.

use std::{
    collections::{BTreeMap, HashMap},
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Deserialize;

use crate::error::PackageError;

/// The only kind of computer that the package is for.
const TARGET: &str = "x86_64-pc-windows-msvc";

/// One crate with the facts for the list of licenses.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Package {
    id: String,
    /// Name of the crate.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its license expression.
    pub license: Option<String>,
    /// Its authors, often nobody.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Where it comes from. Crates of this workspace have no source.
    pub source: Option<String>,
    manifest_path: PathBuf,
    #[serde(default)]
    targets: Vec<Target>,
}

impl Package {
    /// The folder of the crate.
    pub fn folder(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(&self.manifest_path)
    }

    /// Name and version.
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }

    /// A procedural macro runs while cargo builds and never becomes part of a program.
    fn tool(&self) -> bool {
        self.targets
            .iter()
            .any(|t| t.kind.iter().any(|k| k == "proc-macro"))
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Target {
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Link>,
}

#[derive(Deserialize)]
struct Link {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

/// The workspace with all its crates.
pub struct Workspace {
    /// Folder of the workspace.
    pub root: PathBuf,
    /// Folder of everything that cargo builds.
    pub target: PathBuf,
    packages: HashMap<String, Package>,
    members: Vec<String>,
    links: HashMap<String, Vec<String>>,
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Run a program and return what it wrote.
fn answer(mut command: Command, name: &str) -> Result<Vec<u8>, PackageError> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| PackageError::Start(name.into(), e))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(PackageError::Cargo(name.into()))
    }
}

impl Workspace {
    /// Ask cargo about the workspace of this crate.
    pub fn read() -> Result<Self, PackageError> {
        let mut command = cargo();
        command
            .args(["metadata", "--locked", "--format-version", "1"])
            .args(["--filter-platform", TARGET])
            .current_dir(env!("CARGO_MANIFEST_DIR"));
        Self::from_json(&answer(command, "metadata")?)
    }

    fn from_json(text: &[u8]) -> Result<Self, PackageError> {
        let all: Metadata = serde_json::from_slice(text)?;
        let linked = |link: &Link| link.dep_kinds.iter().any(|k| k.kind.is_none());
        let links = all.resolve.nodes.into_iter().map(|node| {
            let links = node.deps.into_iter().filter(linked).map(|l| l.pkg);
            (node.id, links.collect())
        });
        Ok(Self {
            root: all.workspace_root,
            target: all.target_directory,
            links: links.collect(),
            members: all.workspace_members,
            packages: all
                .packages
                .into_iter()
                .map(|p| (p.id.clone(), p))
                .collect(),
        })
    }

    /// Whether a crate belongs to this workspace.
    pub fn has(&self, name: &str) -> bool {
        self.member(name).is_some()
    }

    fn member(&self, name: &str) -> Option<&Package> {
        let mut members = self.members.iter().filter_map(|id| self.packages.get(id));
        members.find(|p| p.name == name)
    }

    /// Every crate whose code becomes part of these programs, by name and version.
    pub fn linked(&self, programs: &[&str]) -> Vec<&Package> {
        let start = programs.iter().filter_map(|name| self.member(name));
        let mut waiting: Vec<_> = start.collect();
        let mut found = BTreeMap::new();
        while let Some(package) = waiting.pop() {
            let key = (&package.name, &package.version, &package.id);
            if package.tool() || found.insert(key, package).is_some() {
                continue;
            }
            let links = self.links.get(&package.id).into_iter().flatten();
            waiting.extend(links.filter_map(|id| self.packages.get(id)));
        }
        found.into_values().collect()
    }

    /// Folders of this computer that no finished file may name, with a word for each.
    pub fn places(&self) -> Vec<(&'static str, PathBuf)> {
        let home = env::home_dir();
        let set = |name: &str, usual: &str| {
            let named = env::var_os(name).map(PathBuf::from);
            named.or_else(|| Some(home.as_ref()?.join(usual)))
        };
        [
            ("workspace", Some(self.root.clone())),
            ("target folder", Some(self.target.clone())),
            ("cargo folder", set("CARGO_HOME", ".cargo")),
            ("rustup folder", set("RUSTUP_HOME", ".rustup")),
            ("home folder", home.clone()),
        ]
        .into_iter()
        .filter_map(|(name, place)| Some((name, place?)))
        .collect()
    }

    /// Compiler flags for programs that other people get.
    ///
    /// They need no other download, name no folder of this computer, and the same source gives
    /// the same file. Cargo separates them by a character that no path contains.
    fn flags(&self) -> OsString {
        let mut flags: Vec<OsString> = [
            // The linker of .cargo/config.toml. These flags replace the ones of that file.
            "-Clinker-flavor=lld-link",
            // A clean Windows has no Visual C++ runtime.
            "-Ctarget-feature=+crt-static",
            // The header gets a hash of the content instead of the time.
            "-Clink-arg=/Brepro",
        ]
        .map(Into::into)
        .to_vec();
        // The last fitting flag wins, so the folders inside others come last.
        for (name, place) in self.places().into_iter().rev() {
            let mut flag = OsString::from("--remap-path-prefix=");
            flag.push(place);
            flag.push("=");
            flag.push(name.split(' ').next().unwrap_or_default());
            flags.push(flag);
        }
        flags.join(OsStr::new("\u{1f}"))
    }

    /// Build one program for other people and return its file. Every program is built alone, so
    /// that none of them gets the features of another one.
    pub fn build(
        &self,
        name: &'static str,
        variable: Option<(&str, &Path)>,
    ) -> Result<PathBuf, PackageError> {
        let mut command = cargo();
        command
            .args(["build", "--locked", "--profile", "dist", "--target", TARGET])
            .args(["--package", name])
            .current_dir(&self.root)
            .env("CARGO_ENCODED_RUSTFLAGS", self.flags())
            .env("CARGO_TARGET_DIR", &self.target)
            .env_remove("RENGINE_PACKAGE")
            .envs(variable);
        answer(command, &format!("build --package {name}"))?;
        let folder = self.target.join(TARGET).join("dist");
        Ok(folder.join(format!("{name}.exe")))
    }

    /// Date of the last commit as six numbers from the year to the second. The same source gives
    /// the same date, whenever it is built.
    pub fn date(&self) -> Option<[u16; 6]> {
        let output = Command::new("git")
            .args(["log", "-1", "--format=%cd"])
            .arg("--date=format-local:%Y %m %d %H %M %S")
            .env("TZ", "UTC")
            .current_dir(&self.root)
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let numbers: Vec<_> = text
            .split_whitespace()
            .map_while(|n| n.parse().ok())
            .collect();
        numbers.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"{
        "packages": [
            {"id": "e", "name": "editor", "version": "0.1.0", "license": "MIT",
             "source": null, "manifest_path": "w/editor/Cargo.toml"},
            {"id": "a", "name": "a", "version": "1.0.0", "license": "MIT", "authors": ["Ada"],
             "source": "registry", "manifest_path": "r/a/Cargo.toml",
             "targets": [{"kind": ["lib"]}]},
            {"id": "b", "name": "b", "version": "2.0.0", "license": null,
             "source": "registry", "manifest_path": "r/b/Cargo.toml"},
            {"id": "m", "name": "macro", "version": "1.0.0", "license": "MIT",
             "source": "registry", "manifest_path": "r/m/Cargo.toml",
             "targets": [{"kind": ["proc-macro"]}]},
            {"id": "t", "name": "only-in-tests", "version": "1.0.0", "license": "MIT",
             "source": "registry", "manifest_path": "r/t/Cargo.toml"}
        ],
        "workspace_members": ["e"],
        "workspace_root": "w",
        "target_directory": "w/target",
        "resolve": {"nodes": [
            {"id": "e", "deps": [
                {"pkg": "a", "dep_kinds": [{"kind": null}]},
                {"pkg": "m", "dep_kinds": [{"kind": null}]},
                {"pkg": "t", "dep_kinds": [{"kind": "dev"}]}]},
            {"id": "a", "deps": [
                {"pkg": "b", "dep_kinds": [{"kind": "build"}, {"kind": null}]},
                {"pkg": "a", "dep_kinds": [{"kind": null}]}]},
            {"id": "b", "deps": []},
            {"id": "m", "deps": [{"pkg": "t", "dep_kinds": [{"kind": null}]}]},
            {"id": "t", "deps": []}
        ]}
    }"#;

    #[test]
    fn only_code_inside_the_program_is_listed() -> Result<(), PackageError> {
        let workspace = Workspace::from_json(SMALL.as_bytes())?;
        assert!(workspace.has("editor") && !workspace.has("a") && !workspace.has("player"));
        let linked = workspace.linked(&["editor", "player"]);
        let names: Vec<_> = linked.iter().map(|p| p.title()).collect();
        assert_eq!(names, ["a 1.0.0", "b 2.0.0", "editor 0.1.0"]);
        assert_eq!(linked[0].folder(), Path::new("r/a"));
        assert_eq!(linked[0].authors, ["Ada"]);
        assert!(matches!(
            Workspace::from_json(b"{}"),
            Err(PackageError::Metadata(_))
        ));
        Ok(())
    }

    #[test]
    fn no_folder_of_this_computer_stays_in_a_program() -> Result<(), PackageError> {
        let mut workspace = Workspace::from_json(SMALL.as_bytes())?;
        let home = env::home_dir().unwrap_or_default();
        workspace.root = home.join("Oyun Motoru");
        let flags = workspace.flags().to_string_lossy().into_owned();
        let flags: Vec<_> = flags.split('\u{1f}').collect();
        let at = |place: PathBuf| {
            let start = format!("--remap-path-prefix={}=", place.display());
            flags.iter().position(|f| f.starts_with(&start))
        };
        let (inner, outer) = (at(workspace.root.clone()), at(home));
        assert!(
            outer.is_some() && inner > outer,
            "the inner folder wins: {flags:?}"
        );
        assert!(flags.contains(&"-Clink-arg=/Brepro"));
        Ok(())
    }
}

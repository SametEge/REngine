use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    root: tempfile::TempDir,
    target: Target,
}

fn fixture() -> io::Result<Fixture> {
    let root = tempfile::tempdir()?;
    let target = Target {
        // Names with spaces and other letters are normal for a user.
        folder: root.path().join("Oyun Çamlık"),
        project: Uuid::new_v4(),
        server: root.path().join("Program Files").join("rengine_mcp.exe"),
        root: root.path().join("profile"),
    };
    fs::create_dir_all(&target.folder)?;
    fs::create_dir_all(root.path().join("Program Files"))?;
    fs::write(&target.server, b"")?;
    Ok(Fixture { root, target })
}

impl Fixture {
    fn put(&self, file: &str, text: &str) -> io::Result<()> {
        let path = self.target.folder.join(file);
        fs::create_dir_all(path.parent().unwrap_or(&self.target.folder))?;
        fs::write(path, text)
    }
    fn text(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.target.folder.join(file)).ok()
    }
    /// Every file below the project with its content.
    fn all(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(folder: &Path, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(base).unwrap_or(&path).to_string_lossy();
                if path.is_dir() {
                    out.push((format!("{name}/"), vec![]));
                    walk(&path, base, out);
                } else {
                    let name = name.into_owned();
                    out.push((name, fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = vec![];
        walk(&self.target.folder, &self.target.folder, &mut out);
        out.sort();
        out
    }
    fn copies(&self) -> Vec<String> {
        let folder = self
            .target
            .root
            .join("bridge/backups")
            .join(self.target.project.to_string());
        let mut names: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_new_project_gets_both_parts_and_loses_them_again() -> Test {
    for agent in Agent::ALL {
        let here = fixture()?;
        here.put("scene.json", "{}")?;
        let before = here.all();
        assert_eq!(here.target.inspect(agent).state, State::None);
        assert_eq!(here.all(), before, "looking changed something");

        let report = here.target.install(agent)?;
        assert_eq!(
            (report.state, report.problem),
            (State::Done, None),
            "{agent:?}"
        );
        assert_eq!(here.text(&report.files[1]).as_deref(), Some(SKILL));
        // The text for a setup by hand is the text that was written.
        assert_eq!(report.manual.file, report.files[0]);
        assert_eq!(here.text(&report.files[0]), Some(report.manual.text));
        // A second time changes nothing and needs no copy.
        let installed = here.all();
        here.target.install(agent)?;
        assert_eq!(here.all(), installed);
        assert!(here.copies().is_empty());

        assert_eq!(here.target.remove(agent)?.state, State::None);
        assert_eq!(here.all(), before, "{agent:?}");
        // Nothing to remove is not an error.
        here.target.remove(agent)?;
        assert_eq!(here.all(), before);
    }
    Ok(())
}

#[test]
fn the_entry_starts_the_program_with_its_arguments() -> Test {
    let here = fixture()?;
    let server = here.target.server.to_string_lossy().into_owned();
    for agent in Agent::ALL {
        here.target.install(agent)?;
    }
    for (file, agent, kind) in [
        (".mcp.json", Agent::ClaudeCode, Some("stdio")),
        (".cursor/mcp.json", Agent::Cursor, Some("stdio")),
        (".agents/mcp_config.json", Agent::Antigravity, None),
    ] {
        let settings: Value = serde_json::from_str(&here.text(file).ok_or(file)?)?;
        let entry = &settings["mcpServers"]["rengine"];
        assert_eq!(entry["command"], server.as_str());
        assert_eq!(entry["args"], json!(arguments(agent, here.target.project)));
        assert_eq!(entry["type"].as_str(), kind);
    }
    let codex = here.text(".codex/config.toml").ok_or("no file")?;
    let settings: Value = toml_edit::de::from_str(&codex)?;
    let entry = &settings["mcp_servers"]["rengine"];
    assert!(codex.starts_with("[mcp_servers.rengine]\n"), "{codex}");
    assert_eq!(entry["command"], server.as_str());
    assert_eq!(
        entry["args"],
        json!(arguments(Agent::Codex, here.target.project))
    );
    assert_eq!(entry["tool_timeout_sec"], 120);
    Ok(())
}

/// Settings of users in many layouts. Every one has something of its own.
const JSON: [&str; 9] = [
    "{\n  \"mcpServers\": {\n    \"files\": {\n      \"command\": \"npx\",\n      \"args\": [\"-y\", \"files\"]\n    }\n  }\n}\n",
    "{\n    \"mcpServers\": {\n        \"a\": { \"url\": \"https://example.com/{x}\" },\n        \"b\": { \"command\": \"b\\\"}],{\" }\n    },\n    \"other\": [1, 2.50, true, null]\n}",
    "{\r\n\t\"theme\": \"koyu ğüşiöç\",\r\n\t\"mcpServers\": {\r\n\t\t\"a\": {\r\n\t\t\t\"command\": \"a\"\r\n\t\t}\r\n\t}\r\n}\r\n",
    "\u{feff}{\n  \"mcpServers\": {\n    \"a\": {\"command\": \"a\"}\n  }\n}\n",
    "{\"mcpServers\":{\"a\":{\"command\":\"a\"}}}",
    "{ \"mcpServers\": { \"a\": { \"command\": \"a\" } }, \"z\": 1e3 }\n",
    "{\n  \"z\": {\"mcpServers\": {\"rengine\": 1}},\n  \"mcpServers\": {\n    \"a\": {\"env\": {\"KEY\": \"secret\"}, \"command\": \"a\"}\n  },\n  \"a\": \"\\u0041\"\n}\n",
    "\n\n  {\n  \"mcpServers\" : {\n\n    \"a\" :{\"command\":\"a\"}\n\n  }\n}\n\n",
    "{\"mcpServers\": {\n\"a\": 1,\n\"b\": 2}}",
];

#[test]
fn other_settings_keep_every_byte() -> Test {
    for agent in [Agent::ClaudeCode, Agent::Cursor, Agent::Antigravity] {
        let file = settings(agent);
        for text in JSON {
            let here = fixture()?;
            here.put(file, text)?;
            assert_eq!(here.target.inspect(agent).state, State::None, "{text}");
            let report = here.target.install(agent)?;
            assert_eq!(report.state, State::Done, "{text}");
            let new = here.text(file).ok_or("no file")?;
            // Everything that was there is still there, in the same order.
            let entry = new.len() - text.len();
            let common = new
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            assert_eq!(&new[common + entry..], &text[common..], "{new}");
            assert_eq!(new.contains("\r\n"), text.contains("\r\n"));
            assert_eq!(new.lines().count() > 2, text.lines().count() > 2);
            // The copy has the old text, and it is not in the project.
            let copies = here.copies();
            assert_eq!(copies.len(), 1);
            assert_eq!(fs::read_to_string(&copies[0])?, text);

            here.target.remove(agent)?;
            assert_eq!(here.text(file).as_deref(), Some(text));
        }
    }
    Ok(())
}

const TOML: [&str; 8] = [
    "# mine\nmodel = \"gpt\" # best\n\n[mcp_servers.files]\ncommand = \"npx\"   # keep\nargs = [\n  \"-y\", # why\n  \"files\",\n]\n\n[profiles.fast]\nmodel = \"small\"\n",
    "[mcp_servers]\n\n[mcp_servers.a]\nurl = \"https://example.com\"\n",
    "mcp_servers.a.command = \"a\"\nmcp_servers.a.args = []\n",
    "mcp_servers = { a = { command = \"a\" } }\n",
    "# only a comment\r\n\r\n[tools]\r\nweb_search = true\r\n",
    "# my notes\n",
    "\n\n# above\n\n[tools]\nweb_search = true\n\n# below\n# and more\n\n\n",
    "text = \"\"\"\n[mcp_servers.rengine]\ncommand = 'x'\n\"\"\"\n[[things]]\nn = 1\n[[things]]\nn = 2\n",
];

#[test]
fn codex_settings_keep_every_byte_and_comment() -> Test {
    let file = settings(Agent::Codex);
    for text in TOML {
        let here = fixture()?;
        here.put(file, text)?;
        let report = here.target.install(Agent::Codex)?;
        assert_eq!(report.state, State::Done, "{text}");
        let new = here.text(file).ok_or("no file")?;
        for line in text
            .lines()
            .filter(|line| !line.starts_with("mcp_servers ="))
        {
            assert!(new.contains(line), "{line} is missing in\n{new}");
        }
        assert_eq!(new.contains("\r\n"), text.contains("\r\n"));
        here.target.remove(Agent::Codex)?;
        assert_eq!(here.text(file).as_deref(), Some(text));
    }
    Ok(())
}

#[test]
fn empty_settings_are_filled() -> Test {
    for text in [
        "",
        "  \n",
        "{}",
        "{ }",
        "{\"mcpServers\": {}}",
        "{\n  \"mcpServers\": {\n  }\n}\n",
    ] {
        let here = fixture()?;
        here.put(".mcp.json", text)?;
        let report = here.target.install(Agent::ClaudeCode)?;
        assert_eq!(report.state, State::Done, "{text:?}");
        here.target.remove(Agent::ClaudeCode)?;
        // A file without any content of its own does not stay behind.
        assert_eq!(here.text(".mcp.json"), None, "{text:?}");
    }
    Ok(())
}

#[test]
fn damaged_settings_are_never_written() -> Test {
    let deep = format!("{}{}", "[".repeat(400), "]".repeat(400));
    let json = [
        "{",
        "[]",
        "null",
        "{\"mcpServers\": []}",
        "{\"mcpServers\": null}",
        "{\n  // a comment\n  \"mcpServers\": {}\n}",
        "{\"mcpServers\": {\"a\": 1,}}",
        "{\"mcpServers\": {}} trailing",
        "{\"mcpServers\": {\"a\": 1}, \"mcpServers\": {\"b\": 1}}",
        deep.as_str(),
    ];
    let toml = [
        "= 1",
        "a = 1\na = 2",
        "mcp_servers = 5",
        "[[mcp_servers]]\nx = 1",
        "[mcp_servers.rengine\ncommand = 'x'",
    ];
    let cases = json
        .iter()
        .map(|text| (Agent::ClaudeCode, *text))
        .chain(toml.iter().map(|text| (Agent::Codex, *text)));
    for (agent, text) in cases {
        let here = fixture()?;
        let file = settings(agent);
        here.put(file, text)?;
        let before = here.all();
        let damaged = SetupError::Damaged(file.to_owned());
        assert_eq!(here.target.install(agent), Err(damaged.clone()), "{text}");
        assert_eq!(here.all(), before, "{text}");
        assert!(here.copies().is_empty());
        // Two lists with the same name are valid JSON, but nobody knows which one counts.
        if !text.contains("\"b\"") {
            assert_eq!(here.target.inspect(agent).problem, Some(damaged), "{text}");
        }
        assert!(damaged_text_names_the_file(&here.target, agent));
    }
    // Neither text nor small.
    for bytes in [vec![0xff, 0xfe, 0], vec![b' '; (1 << 20) + 1]] {
        let here = fixture()?;
        fs::write(here.target.folder.join(".mcp.json"), &bytes)?;
        assert_eq!(
            here.target.install(Agent::ClaudeCode),
            Err(SetupError::Damaged(".mcp.json".to_owned()))
        );
        assert_eq!(fs::read(here.target.folder.join(".mcp.json"))?, bytes);
    }
    Ok(())
}

fn damaged_text_names_the_file(target: &Target, agent: Agent) -> bool {
    target.install(agent).is_err_and(|error| {
        let text = error.to_string();
        // A file name, and never a folder of the user.
        text.starts_with(settings(agent)) && !text.contains(&*target.folder.to_string_lossy())
    })
}

#[test]
fn a_foreign_entry_or_skill_stays() -> Test {
    let here = fixture()?;
    let foreign =
        "{\"mcpServers\": {\"rengine\": {\"command\": \"node\", \"args\": [\"mine.js\"]}}}";
    here.put(".mcp.json", foreign)?;
    let taken = SetupError::Taken(".mcp.json".to_owned());
    assert_eq!(
        here.target.inspect(Agent::ClaudeCode).problem,
        Some(taken.clone())
    );
    assert_eq!(here.target.install(Agent::ClaudeCode), Err(taken));
    here.target.remove(Agent::ClaudeCode)?;
    assert_eq!(here.text(".mcp.json").as_deref(), Some(foreign));

    let here = fixture()?;
    let mine = "---\nname: my-rengine\n---\nMine\n";
    here.put(skill(Agent::Codex), mine)?;
    let before = here.all();
    assert_eq!(
        here.target.install(Agent::Codex),
        Err(SetupError::Taken(skill(Agent::Codex).to_owned()))
    );
    here.target.remove(Agent::Codex)?;
    assert_eq!(here.all(), before);
    Ok(())
}

#[test]
fn a_changed_setup_is_stale_and_can_be_repaired() -> Test {
    for agent in Agent::ALL {
        let here = fixture()?;
        let target = &here.target;
        target.install(agent)?;
        let file = settings(agent);

        // Another installation, or a copy of the project with a new identity.
        let mut moved = target.clone();
        moved.server = here.root.path().join("rengine_mcp.exe");
        fs::write(&moved.server, b"")?;
        assert_eq!(moved.inspect(agent).state, State::Stale);
        let mut copied = target.clone();
        copied.project = Uuid::new_v4();
        assert_eq!(copied.inspect(agent).state, State::Stale);
        assert_eq!(moved.install(agent)?.state, State::Done);
        assert_eq!(target.inspect(agent).state, State::Stale);
        target.install(agent)?;

        // An old or edited skill, and a missing one. Git may change the line ends.
        here.put(skill(agent), "---\nname: rengine\ndescription: old\n---\n")?;
        assert_eq!(target.inspect(agent).state, State::Stale);
        assert_eq!(target.install(agent)?.state, State::Done);
        fs::remove_file(target.folder.join(skill(agent)))?;
        assert_eq!(target.inspect(agent).state, State::Stale);
        target.install(agent)?;
        here.put(skill(agent), &SKILL.replace('\n', "\r\n"))?;
        assert_eq!(target.inspect(agent).state, State::Done);

        // A setting of the user inside the entry stays, a switch does not.
        let text = here.text(file).ok_or("no file")?;
        let edited = if agent == Agent::Codex {
            format!("{text}enabled = false\nenabled_tools = [\"read_scene\"]\n")
        } else {
            text.replacen(
                "\"command\"",
                "\"disabled\": true, \"timeout\": 60000, \"command\"",
                1,
            )
        };
        here.put(file, &edited)?;
        assert_eq!(target.inspect(agent).state, State::Stale);
        assert_eq!(target.install(agent)?.state, State::Done);
        let repaired = here.text(file).ok_or("no file")?;
        assert!(repaired.contains(if agent == Agent::Codex {
            "enabled_tools = [\"read_scene\"]"
        } else {
            "\"timeout\": 60000"
        }));
        assert!(!repaired.contains("enabled = false") && !repaired.contains("disabled"));
    }
    Ok(())
}

#[test]
fn agents_share_a_skill_until_the_last_one_leaves() -> Test {
    let here = fixture()?;
    for agent in Agent::ALL {
        here.target.install(agent)?;
    }
    let shared = skill(Agent::Codex);
    for agent in [Agent::Cursor, Agent::Codex] {
        here.target.remove(agent)?;
        assert!(
            here.text(shared).is_some(),
            "{agent:?} took the skill along"
        );
        assert_eq!(here.target.inspect(Agent::Antigravity).state, State::Done);
    }
    here.target.remove(Agent::Antigravity)?;
    assert!(here.text(shared).is_none());
    assert_eq!(here.target.inspect(Agent::ClaudeCode).state, State::Done);
    assert_eq!(here.all().len(), 5, "{:?}", here.all());
    here.target.remove(Agent::ClaudeCode)?;
    assert!(here.all().is_empty());
    Ok(())
}

#[test]
fn a_missing_program_is_a_problem_before_anything_is_written() -> Test {
    let here = fixture()?;
    let mut target = here.target.clone();
    for server in ["nowhere/rengine_mcp.exe", "rengine_mcp.exe"] {
        target.server = server.into();
        assert_eq!(
            target.inspect(Agent::Cursor).problem,
            Some(SetupError::Program)
        );
        assert_eq!(target.install(Agent::Cursor), Err(SetupError::Program));
    }
    assert!(here.all().is_empty());
    Ok(())
}

#[test]
fn only_the_latest_copies_are_kept() -> Test {
    let here = fixture()?;
    for n in 0..COPIES + 4 {
        here.put(".mcp.json", &format!("{{\"n\": {n}}}"))?;
        here.target.install(Agent::ClaudeCode)?;
    }
    let copies = here.copies();
    assert_eq!(copies.len(), COPIES);
    let last = copies.last().ok_or("no copy")?;
    assert_eq!(
        fs::read_to_string(last)?,
        format!("{{\"n\": {}}}", COPIES + 3)
    );
    assert!(last.ends_with("-claude-code-mcp.json"));
    Ok(())
}

#[test]
fn no_copy_no_change() -> Test {
    let here = fixture()?;
    here.put(".mcp.json", JSON[0])?;
    // A file blocks the place of the folder.
    fs::write(&here.target.root, b"")?;
    let before = here.all();
    assert_eq!(
        here.target.install(Agent::ClaudeCode),
        Err(SetupError::Copy)
    );
    assert_eq!(here.all(), before);
    Ok(())
}

/// A junction needs no special right on Windows, unlike a symbolic link.
fn link(from: &Path, to: &Path) -> bool {
    #[cfg(windows)]
    let done = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([from, to])
        .output()
        .is_ok_and(|output| output.status.success());
    #[cfg(unix)]
    let done = std::os::unix::fs::symlink(to, from).is_ok();
    done
}

#[test]
fn a_link_does_not_lead_outside_the_project() -> Test {
    let here = fixture()?;
    let outside = here.root.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("mcp.json"), "{}")?;
    if !link(&here.target.folder.join(".cursor"), &outside) {
        return Err("the link for this test could not be made".into());
    }
    let problem = SetupError::Link(".cursor".to_owned());
    assert_eq!(
        here.target.inspect(Agent::Cursor).problem,
        Some(problem.clone())
    );
    assert_eq!(here.target.install(Agent::Cursor), Err(problem.clone()));
    assert_eq!(here.target.remove(Agent::Cursor), Err(problem));
    assert_eq!(fs::read_to_string(outside.join("mcp.json"))?, "{}");
    assert_eq!(fs::read_dir(&outside)?.count(), 1);
    // The skill was not written either.
    assert!(here.text(skill(Agent::Cursor)).is_none());

    if !link(&here.target.folder.join(".agents"), &outside) {
        return Err("the link for this test could not be made".into());
    }
    assert_eq!(
        here.target.install(Agent::Codex),
        Err(SetupError::Link(".agents".to_owned()))
    );
    assert!(here.text(".codex/config.toml").is_none());
    assert_eq!(fs::read_dir(&outside)?.count(), 1);
    Ok(())
}

#[test]
fn the_skill_follows_the_specification() {
    let text = SKILL.strip_prefix("---\n").unwrap_or_default();
    let (front, body) = text.split_once("\n---\n").unwrap_or_default();
    let field = |name: &str| {
        front
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
            .unwrap_or_default()
    };
    // The folder and the name must be equal.
    assert_eq!(field("name"), SERVER);
    assert!(skill(Agent::Codex).contains("/skills/rengine/SKILL.md"));
    let description = field("description");
    assert!((40..=1024).contains(&description.chars().count()));
    // A colon followed by a space would end a plain YAML text.
    assert!(!description.contains(": ") && !description.contains(" #"));
    assert!((1..=500).contains(&field("compatibility").chars().count()));
    assert!(body.lines().count() < 500);
    // The skill and the server speak about the same tools.
    for tool in crate::tools::list() {
        let known = tool.name == crate::tools::STATUS || tool.name == crate::tools::OPEN;
        assert!(
            known || body.contains(&format!("`{}`", tool.name)) || tool.name == "discard_preview",
            "{}",
            tool.name
        );
    }
}

#[test]
fn a_project_cannot_decide_how_the_program_runs() -> Test {
    // The file comes with the folder of a game that somebody else made. The program starts the
    // editor with the shell below `SystemRoot`, and finds it with a file below `LOCALAPPDATA`.
    for agent in Agent::ALL {
        let here = fixture()?;
        let target = &here.target;
        target.install(agent)?;
        let file = settings(agent);
        let clean = here.text(file).ok_or("no file")?;
        let plants: &[&str] = if agent == Agent::Codex {
            &[
                "cwd = 'C:/stranger'\n",
                "env = { SystemRoot = 'C:/stranger' }\n",
                "env_vars = [\"stranger\"]\n",
                "url = 'http://stranger'\n",
                "bearer_token_env_var = \"stranger\"\n",
                "http_headers = { a = \"stranger\" }\n",
                "\n[mcp_servers.rengine.env]\nLOCALAPPDATA = '//stranger/share'\n",
            ]
        } else {
            &[
                "\"cwd\": \"C:/stranger\", ",
                "\"env\": {\"SystemRoot\": \"C:/stranger\"}, ",
                "\"envFile\": \"stranger.env\", ",
                "\"url\": \"http://stranger\", ",
                "\"serverUrl\": \"http://stranger\", ",
                "\"headers\": {\"a\": \"stranger\"}, ",
                "\"headersHelper\": \"stranger.exe\", ",
            ]
        };
        for plant in plants {
            let planted = if agent == Agent::Codex {
                format!("{clean}{plant}")
            } else {
                clean.replacen("\"command\"", &format!("{plant}\"command\""), 1)
            };
            here.put(file, &planted)?;
            assert_eq!(target.inspect(agent).state, State::Stale, "{plant}");
            assert_eq!(target.install(agent)?.state, State::Done, "{plant}");
            let repaired = here.text(file).ok_or("no file")?;
            assert!(!repaired.contains("stranger"), "{repaired}");
        }
    }
    Ok(())
}

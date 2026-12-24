//! Headers as they are published, and headers made to break the parser.

use super::*;

fn header(more: &str) -> Result<Manifest> {
    Manifest::parse(&format!("name: forest\ndescription: Places trees.\n{more}"))
}

fn described(value: &str) -> Result<String> {
    Manifest::parse(&format!("name: forest\ndescription: {value}\n")).map(|m| m.description)
}

#[test]
fn a_complete_header_is_read() -> Test {
    let manifest = Manifest::parse(
        "name: pdf-processing\n\
         description: >\n  Extracts text from PDF files,\n  and fills forms.\n\
         license: Apache-2.0\n\
         compatibility: Requires git, docker and access to the internet\n\
         metadata:\n  author: example-org\n  version: \"1.0\"\n  short: [a, b]\n\
         allowed-tools: Bash(git:*) Bash(jq:*) Read spawn_entity delete_entity\n\
         unknown:\n  - any: value\n",
    )?;
    assert_eq!(manifest.name, "pdf-processing");
    assert_eq!(
        manifest.description,
        "Extracts text from PDF files, and fills forms."
    );
    assert_eq!(manifest.version.as_deref(), Some("1.0"));
    assert_eq!(manifest.author.as_deref(), Some("example-org"));
    assert_eq!(manifest.license.as_deref(), Some("Apache-2.0"));
    assert!(
        manifest
            .compatibility
            .is_some_and(|c| c.starts_with("Requires git"))
    );
    assert!(manifest.explicit);
    assert_eq!(manifest.tools, [Tool::Spawn, Tool::Delete].into());
    assert_eq!(manifest.blocked, ["Bash(git:*)", "Bash(jq:*)", "Read"]);
    Ok(())
}

#[test]
fn a_short_header_gets_only_the_basic_tools() -> Test {
    let manifest = header("")?;
    assert_eq!(manifest.tools, Tool::BASIC.into());
    assert!(!manifest.explicit && manifest.blocked.is_empty());
    assert_eq!((manifest.version, manifest.author), (None, None));
    // Deleting, credits and local programs are never given by default.
    for tool in [Tool::Delete, Tool::Meshy, Tool::Blender] {
        assert!(!Tool::BASIC.contains(&tool));
    }
    Ok(())
}

#[test]
fn tools_come_as_text_or_list() -> Test {
    for tools in [
        "allowed-tools: set_material, Read",
        "allowed-tools: set_material Read",
        "allowed-tools: [set_material, Read]",
        "allowed-tools:\n  - set_material\n  - Read",
        "allowed-tools:\n- set_material\n- Read",
    ] {
        let manifest = header(tools)?;
        assert_eq!(manifest.tools, [Tool::Material].into(), "{tools}");
        assert_eq!(manifest.blocked, ["Read"], "{tools}");
    }
    for nothing in ["allowed-tools:", "allowed-tools: []", "allowed-tools: \"\""] {
        assert_eq!(header(nothing)?.tools, Tool::BASIC.into(), "{nothing}");
    }
    // Close is not equal.
    for other in [
        "Set_Material",
        "set_material(*)",
        "set-material",
        "mcp__rengine__set_material",
        "all",
        "'*'",
    ] {
        let manifest = header(&format!("allowed-tools: {other}"))?;
        assert!(!manifest.explicit && manifest.blocked.len() == 1, "{other}");
    }
    let many: Vec<_> = (0..500).map(|i| format!("Tool{i}")).collect();
    let manifest = header(&format!("allowed-tools: {}", many.join(" ")))?;
    assert_eq!(manifest.blocked.len(), 64);
    Ok(())
}

#[test]
fn labels_of_any_shape_never_stop_a_skill() -> Test {
    for (label, version) in [
        ("version: 1.10", Some("1.10")),
        ("version: 2", Some("2")),
        ("metadata: {version: 1.10}", Some("1.10")),
        ("version: 1\nmetadata: {version: 2}", Some("2")),
        ("version: null", None),
        ("metadata: some text", None),
        ("metadata: [a, b]", None),
        ("metadata: {version: {major: 1}}", None),
        ("license: [MIT, Apache-2.0]", None),
        ("argument-hint: [name] [size]", None),
        ("argument-hint: <name>: <size>", None),
        ("disable-model-invocation: true", None),
    ] {
        let manifest = header(label).map_err(|error| format!("{label}: {error}"))?;
        assert_eq!(manifest.version.as_deref(), version, "{label}");
        assert_eq!(manifest.name, "forest");
    }
    let long = format!("version: {}\nauthor: {}", "1".repeat(99), "a b ".repeat(99));
    let manifest = header(&long)?;
    assert_eq!(manifest.version.map(|v| v.chars().count()), Some(32));
    assert!(
        manifest
            .author
            .is_some_and(|a| a.chars().count() <= 60 && a.ends_with('…'))
    );
    Ok(())
}

#[test]
fn a_forgotten_quote_is_repaired() -> Test {
    for (value, seen) in [
        ("Trees: oak and pine", "Trees: oak and pine"),
        (
            "Use when: the author's scene is empty",
            "Use when: the author's scene is empty",
        ),
        ("Trees: oak # not part of it", "Trees: oak"),
        ("Color #22aa44: green", "Color"),
        ("\"Trees: oak\"", "Trees: oak"),
        ("'Trees: oak'", "Trees: oak"),
        ("|\n  Trees: oak\n  and pine", "Trees: oak and pine"),
        ("Trees\n  and rocks", "Trees and rocks"),
        ("@trees and `rocks`", "@trees and `rocks`"),
        ("[draft] Trees", "[draft] Trees"),
        ("Ağaç diker: çam, meşe", "Ağaç diker: çam, meşe"),
    ] {
        assert_eq!(described(value).as_deref(), Ok(seen), "{value}");
    }
    // The repair reaches the tools as well, but never invents one.
    let manifest = Manifest::parse(
        "name: forest\ndescription: Trees: oak\nallowed-tools: [spawn_entity, Read]\n",
    )?;
    assert_eq!(manifest.tools, [Tool::Spawn].into());
    Ok(())
}

#[test]
fn mistakes_name_their_line() -> Test {
    for (more, line) in [
        ("name: castle", 4),
        ("allowed-tools: [a, b", 4),
        ("license: MIT\n\tversion: 1", 5),
        ("a: b\nc: 'open", 5),
    ] {
        match header(more) {
            Err(Error::Yaml(at)) => assert!(at.abs_diff(line) <= 1, "{more:?}: {at}, not {line}"),
            other => return Err(format!("{more:?}: {other:?}").into()),
        }
    }
    Ok(())
}

#[test]
fn a_header_is_required() {
    for text in [
        "",
        "# Forest\nPlace trees.",
        "name: forest\ndescription: Trees",
        "---\nname: forest\ndescription: Trees\n",
        "----\nname: forest\ndescription: Trees\n---\n",
        "\n\n---\nname: forest\ndescription: Trees\n---\n",
    ] {
        assert_eq!(single(text).err(), Some(Error::Header), "{text:?}");
    }
    let long = format!(
        "---\nname: forest\ndescription: Trees\n#{}\n---\n",
        "a".repeat(17 << 10)
    );
    assert_eq!(single(&long).err(), Some(Error::Header));
    for text in [
        "name: forest",
        "description: Trees",
        "name:\ndescription: Trees",
    ] {
        assert_eq!(Manifest::parse(text).err(), Some(Error::Header), "{text}");
    }
    for text in ["", "text", "- name", "[]", "null"] {
        assert!(Manifest::parse(text).is_err(), "{text}");
    }
}

#[test]
fn names_follow_the_specification() {
    for name in ["a", "0", "forest-2", "123", &"a".repeat(64)] {
        assert!(single(&skill(name, "Text")).is_ok(), "{name}");
    }
    for name in [
        "Forest",
        "-forest",
        "forest-",
        "forest--2",
        "forest_2",
        "forest 2",
        "forest.md",
        "../forest",
        "a/b",
        "orman-ağacı",
        "ｆorest",
        &"a".repeat(65),
    ] {
        let result = single(&skill(name, "Text"));
        assert!(matches!(result, Err(Error::Name(_))), "{name}: {result:?}");
    }
    let long = single(&skill(&"A".repeat(5000), "Text")).err();
    assert!(long.is_some_and(|error| error.to_string().chars().count() < 120));
}

#[test]
fn a_skill_cannot_take_the_name_of_the_editor() {
    for name in [
        "compact",
        "autocompact",
        "autocombact",
        "meshy",
        "blender",
        "rengine",
        "rengine-tools",
        "help",
        "con",
        "nul",
        "com1",
        "lpt9",
    ] {
        let result = single(&skill(name, "Text"));
        assert_eq!(result.err(), Some(Error::Reserved(name.into())));
        // An installed skill does not vanish when a later version reserves its name.
        assert!(Package::new([("SKILL.md".into(), skill(name, "Text"))].into()).is_ok());
    }
    for name in ["compact-houses", "blender-tips", "com10", "console"] {
        assert!(single(&skill(name, "Text")).is_ok(), "{name}");
    }
}

#[test]
fn descriptions_follow_the_specification() {
    assert_eq!(
        described(&"ş".repeat(1024)).map(|d| d.chars().count()),
        Ok(1024)
    );
    assert_eq!(described(&"a".repeat(1025)), Err(Error::Description));
    for empty in ["\"\"", "\"  \"", "\"\\u200B\""] {
        assert_eq!(described(empty), Err(Error::Description), "{empty}");
    }
}

#[test]
fn escapes_cannot_smuggle_hidden_text() {
    for value in [
        "\"Trees \\u202E and rocks\"",
        "\"Trees \\U000E0041\\U000E0042\"",
        "\"Trees \\e[2J\"",
        "\"Trees \\0\"",
    ] {
        let hidden = Some(Error::Hidden("SKILL.md".into()));
        assert_eq!(described(value).err(), hidden, "{value}");
        for label in [
            "license",
            "compatibility",
            "author",
            "version",
            "allowed-tools",
        ] {
            assert_eq!(
                header(&format!("{label}: {value}")).err(),
                hidden,
                "{label}"
            );
        }
    }
}

#[test]
fn a_yaml_bomb_stops_at_once() {
    let start = std::time::Instant::now();
    let mut laughs = String::from("a: &a [x, x, x, x, x, x, x, x, x]\n");
    for i in 1..9 {
        let before = if i == 1 {
            "a".to_owned()
        } else {
            format!("a{}", i - 1)
        };
        let list = vec![format!("*{before}"); 9].join(", ");
        laughs.push_str(&format!("a{i}: &a{i} [{list}]\n"));
    }
    assert!(matches!(header(&laughs), Err(Error::Yaml(_))));

    let deep = format!("metadata: {}{}", "[".repeat(3000), "]".repeat(3000));
    assert!(matches!(header(&deep), Err(Error::Yaml(_))));
    let deep: String = (0..80).map(|i| format!("{}a:\n", " ".repeat(i))).collect();
    assert!(matches!(header(&deep), Err(Error::Yaml(_))));
    let wide: String = (0..2500).map(|i| format!("a{i}: b\n")).collect();
    assert!(matches!(header(&wide), Err(Error::Yaml(_))));
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn a_changed_header_never_breaks_a_rule() {
    let text = "name: forest\ndescription: \"Places trees: \\u015F\"\nversion: 1.2\n\
                metadata:\n  author: &a someone\n  other: *a\nallowed-tools: [Read, spawn_entity]\n";
    let signs: Vec<char> = ":-#&*!|>'\"%@`{}[],\\ \n\t~?ş\u{202E}\u{200B}0a"
        .chars()
        .collect();
    let mut random = Random(0xFACE);
    for _ in 0..4000 {
        let mut changed: Vec<char> = text.chars().collect();
        for _ in 0..=random.below(5) {
            let at = random.below(changed.len());
            let sign = signs[random.below(signs.len())];
            match random.below(3) {
                0 => changed[at] = sign,
                1 => changed.insert(at, sign),
                _ => {
                    changed.remove(at);
                }
            }
        }
        let changed: String = changed.into_iter().collect();
        if let Ok(manifest) = Manifest::parse(&changed) {
            assert!(is_valid_name(&manifest.name), "{changed}");
            assert!((1..=1024).contains(&manifest.description.chars().count()));
            for label in [
                Some(manifest.description),
                manifest.author,
                manifest.version,
            ] {
                let label = label.unwrap_or_default();
                assert!(
                    !text::hides(&label) && !label.contains(['\n', '\t']),
                    "{changed}"
                );
            }
            // Nothing but the exact word gives a permission.
            for tool in manifest.tools {
                assert!(changed.contains(tool.name()) || Tool::BASIC.contains(&tool));
            }
        }
    }
}

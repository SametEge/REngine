//! Commands, bounded prompts and suggestions.

use super::*;
use crate::chat::{catalog, command, mentioned, prompt, suggest};

#[test]
fn a_command_starts_the_message() {
    for (text, name, request) in [
        ("/forest", "forest", ""),
        ("/forest plant ten trees", "forest", "plant ten trees"),
        (
            "  /Orman-Kur  göl kenarına\n10 çam dik ",
            "Orman-Kur",
            "göl kenarına\n10 çam dik",
        ),
        ("/2d\tmap", "2d", "map"),
    ] {
        let found = command(text).map(|c| (c.name, c.request));
        assert_eq!(found, Some((name, request)), "{text}");
    }
    for text in [
        "",
        "/",
        "forest",
        "use /forest",
        "/ forest",
        "//forest",
        "/forest/oak.md",
        "/etc/passwd",
        "/forest: ten trees",
        "/ağaç",
        "/-a",
        "\\forest",
    ] {
        assert_eq!(command(text), None, "{text}");
    }
    assert_eq!(command(&format!("/{}", "a".repeat(65))), None);
}

#[test]
fn named_texts_follow_in_order() -> Test {
    let body = "First references/sizes.md, then [colors](references/colors.md) and COMMON.md.";
    let candidate = open(&[
        Entry::new("SKILL.md", skill("forest", body)),
        Entry::new("references/colors.md", "green"),
        Entry::new("references/sizes.md", "20 m"),
        Entry::new("references/history.md", "unused"),
        Entry::new("shared/COMMON.md", "common"),
        Entry::new("LICENSE.txt", "MIT"),
        Entry::new("NOTICE", "Notice"),
    ])?;
    let prompt = prompt(&candidate.package);
    assert_eq!(prompt.body, body);
    let files: Vec<_> = prompt
        .files
        .iter()
        .map(|(path, text)| (path.as_str(), text.trim()))
        .collect();
    assert_eq!(
        files,
        [
            ("references/sizes.md", "20 m"),
            ("references/colors.md", "green"),
            ("shared/COMMON.md", "common")
        ]
    );
    // The model may know that more exists. Legal texts are no guidance.
    assert_eq!(prompt.waiting, ["references/history.md"]);
    Ok(())
}

#[test]
fn a_file_is_named_by_its_whole_name() -> Test {
    let body = "Read data.md, my-notes.md and [the plan](references/tree%20plan.md).";
    let candidate = open(&[
        Entry::new("SKILL.md", skill("forest", body)),
        Entry::new("a.md", "other"),
        Entry::new("notes.md", "other"),
        Entry::new("references/data.md", "data"),
        Entry::new("references/tree plan.md", "plan"),
    ])?;
    let prompt = prompt(&candidate.package);
    let files: Vec<_> = prompt.files.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(files, ["references/data.md", "references/tree plan.md"]);
    assert_eq!(prompt.waiting, ["a.md", "notes.md"]);
    assert!(candidate.left_out.is_empty());
    Ok(())
}

#[test]
fn a_prompt_has_a_limit() -> Test {
    let names: Vec<_> = (0..9).map(|i| format!("references/{i}.md")).collect();
    let body = format!("{}\n{}", names.join("\n"), "a".repeat(40_000));
    let mut entries = vec![Entry::new("SKILL.md", skill("forest", &body))];
    let sizes = [30_000, 30_000, 10_000, 30_000, 10_000, 10, 10, 10, 10];
    for (name, size) in names.iter().zip(sizes) {
        entries.push(Entry::new(name, "b".repeat(size)));
    }
    let candidate = open(&entries)?;
    let prompt = prompt(&candidate.package);
    assert_eq!(prompt.body, body);
    let size = prompt.body.len()
        + prompt
            .files
            .iter()
            .map(|(_, text)| text.len())
            .sum::<usize>();
    assert!(size <= chat::MAX_PROMPT, "{size}");
    // A text that does not fit is left out as a whole, never cut. Smaller ones still follow.
    assert_eq!(prompt.waiting, ["references/1.md", "references/3.md"]);
    assert_eq!(prompt.files.len(), 7);
    Ok(())
}

#[test]
fn a_prompt_is_ready_for_every_key() -> Test {
    let body = "word ".repeat(12_000);
    let mut entries = vec![Entry::new("SKILL.md", skill("forest", &body))];
    entries.extend((0..500).map(|i| Entry::new(&format!("references/{i}.md"), "text")));
    let candidate = open(&entries)?;
    let start = std::time::Instant::now();
    for _ in 0..200 {
        assert_eq!(prompt(&candidate.package).waiting.len(), 500);
    }
    // Searching the names again each time would take minutes.
    assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
    Ok(())
}

#[test]
fn only_usable_skills_are_offered() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut store, _) = Store::open(dir.path().join("skills"));
    let long = format!(
        "---\nname: castle\ndescription: {}\n---\nText\n",
        "kale ".repeat(200)
    );
    store.install(&single(&skill("forest", "Text"))?, None)?;
    store.install(&single(&long)?, None)?;
    store.install(&single(&skill("river", "Text"))?, None)?;
    store.enable("river", false)?;
    let catalog = catalog(store.skills());
    let names: Vec<_> = catalog.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["castle", "forest"]);
    assert!(catalog[0].1.chars().count() <= 240 && catalog[0].1.ends_with('…'));
    assert_eq!(catalog[1].1, "Places trees and rocks.");
    Ok(())
}

const SKILLS: [(&str, &str); 6] = [
    (
        "forest-builder",
        "Places trees, rocks and paths at believable sizes. Use for woodland scenes.",
    ),
    (
        "castle-kit",
        "Builds medieval castles with walls, towers and gates from simple shapes.",
    ),
    (
        "night-lighting",
        "Sets the sun, shadows and colors for evenings and nights.",
    ),
    (
        "oda-duzeni",
        "Odaları mobilya ile döşer: masa, sandalye, lamba. İç mekan sahneleri için.",
    ),
    (
        "platform-levels",
        "Designs jump courses with coins, gaps and moving platforms.",
    ),
    (
        "tidy-names",
        "Renames things consistently and explains the scheme.",
    ),
];

#[test]
fn a_fitting_skill_is_suggested_in_both_languages() {
    for (draft, skill) in [
        ("Build a small forest with a path", "forest-builder"),
        ("Sahneye küçük bir orman yap", "forest-builder"),
        ("Göl kenarına ağaçlar ve kayalar koy", "forest-builder"),
        ("IŞIKLARI AKŞAMA GÖRE AYARLA, GECE OLSUN", "night-lighting"),
        ("make it night", "night-lighting"),
        ("gölgeleri ve güneşi değiştir", "night-lighting"),
        ("taş duvarlı bir kale istiyorum", "castle-kit"),
        ("a tower with a gate", "castle-kit"),
        ("Odaya masa ve sandalye koy", "oda-duzeni"),
        ("put a table and a chair into the room", "oda-duzeni"),
        ("Zıplama parkuru: altınlar ve boşluklar", "platform-levels"),
    ] {
        assert_eq!(suggest(draft, SKILLS), Some(skill), "{draft}");
    }
}

#[test]
fn nothing_is_suggested_without_a_reason() {
    for draft in [
        "",
        "   ",
        "merhaba",
        "Bunu biraz daha büyük yap",
        "make it bigger please",
        "karar veremedim, sen seç",
        "what can you do?",
        "teşekkürler",
        "Küpü sola kaydır",
        "create a new object in the scene",
        "???",
    ] {
        assert_eq!(suggest(draft, SKILLS), None, "{draft}");
    }
    assert_eq!(suggest("forest", []), None);
}

#[test]
fn everyday_words_are_not_mistaken_for_things() {
    let skills = [
        ("stone-walls", "Walls."),
        ("snow-scenes", "Snow."),
        ("treasure-hunt", "Treasure."),
        ("village-maker", "Villages."),
        ("winter-land", "Winter."),
        ("night-lighting", "Night."),
        ("planet-kit", "Planets."),
        ("pencil-style", "Kalem."),
    ];
    for draft in [
        "Küpü sola taşı",
        "Küpleri kare şeklinde diz, kareler eşit olsun",
        "Kara bir küp yap",
        "Topu masanın altında tut",
        "Buraya bir küre koy",
        "Koyu yeşil yap",
        "İki kişi yan yana dursun",
        "Geçen seferki gibi olsun",
        "Karanlık olmasın",
        "Evet, uygula",
        "add an airplane",
    ] {
        assert_eq!(suggest(draft, skills), None, "{draft}");
    }
    // The same stems with their real meaning.
    for (draft, skill) in [
        ("karlı bir tepe", "snow-scenes"),
        ("taşlar diz", "stone-walls"),
        ("altınları sakla", "treasure-hunt"),
        ("kışın çekilmiş gibi", "winter-land"),
        ("geceleri ışığı azalt", "night-lighting"),
        ("a small town", "village-maker"),
    ] {
        assert_eq!(suggest(draft, skills), Some(skill), "{draft}");
    }
}

#[test]
fn a_long_draft_is_compared_quickly() {
    // The chat compares after every key. This is the most it can meet.
    let draft: String = (0..4000).map(|i| format!("kelime{i} ")).collect();
    let text: String = (0..200).map(|i| format!("w{i} ")).collect();
    let skills: Vec<_> = (0..MAX_SKILLS)
        .map(|_| ("some-name", text.as_str()))
        .collect();
    let start = std::time::Instant::now();
    for _ in 0..20 {
        assert_eq!(suggest(&draft, skills.iter().copied()), None);
    }
    let each = start.elapsed() / 20;
    println!("one comparison: {each:?}");
    // A debug build on a busy machine. A release build needs a small part of it.
    assert!(each.as_millis() < 500, "{each:?}");
}

#[test]
fn a_mention_is_a_word_of_its_own() {
    let names = ["forest", "forest-builder", "castle"];
    for (reply, name) in [
        ("Try /forest for this.", Some("forest")),
        ("Bunun için /forest-builder uygun.", Some("forest-builder")),
        ("/castle", Some("castle")),
        ("`/castle` or /forest", Some("castle")),
        ("Kullan: /forest.", Some("forest")),
        ("(/forest)", Some("forest")),
        ("forest", None),
        ("assets/forest", None),
        ("https://example.com/forest", None),
        ("/forest.md", None),
        ("/forest/oak", None),
        ("/forests", None),
        ("/ormanlar", None),
        ("", None),
    ] {
        assert_eq!(mentioned(reply, names), name, "{reply}");
    }
}

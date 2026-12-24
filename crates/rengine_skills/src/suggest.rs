//! Find the skill that fits a draft by comparing words on this computer.

use std::sync::OnceLock;

use crate::text::fold;

/// Most words of a draft and of a description that are compared.
const MAX_DRAFT: usize = 48;
const MAX_TEXT: usize = 192;

/// Words without a subject, in both languages, after folding. Several of them would also be
/// read as something else: "taşı" as a stone, "koy" as a village, "altında" as gold.
#[rustfmt::skip]
const COMMON: &[&str] = &[
    "about", "add", "altina", "altinda", "altindaki", "altindan", "and", "are", "bana", "ben",
    "bir", "bunu", "buraya", "can", "cok", "daha", "for", "from", "gibi", "her", "icin", "ile",
    "into", "kisi", "kisiler", "kisilik", "koy", "kur", "new", "olan", "some", "tasi", "that",
    "the", "their", "this", "use", "var", "want", "when", "with", "yap", "your",
];
/// The same for every word that starts like one of these.
#[rustfmt::skip]
const STARTS: &[&str] = &[
    "ayar", "becer", "change", "create", "degis", "duzen", "editor", "ekle", "game", "guide",
    "hazir", "help", "kendi", "kullan", "lutfen", "make", "model", "nasil", "nesne", "object",
    "olarak", "olustur", "oyun", "please", "proje", "rengine", "sahne", "scene", "skill",
    "user", "uygun", "yeni",
];

/// The same thing in Turkish and English, after folding. Most published skills are English,
/// while many authors write in Turkish.
#[rustfmt::skip]
const PAIRS: &[(&[&str], &[&str])] = &[
    (&["orman"], &["forest", "wood", "woodland"]),
    (&["agac"], &["tree"]),
    (&["cicek", "ciceg"], &["flower"]),
    (&["cim", "cimen", "cayir"], &["grass", "meadow"]),
    (&["bitki"], &["plant", "vegetation"]),
    (&["kaya", "tas"], &["rock", "stone", "boulder"]),
    (&["dag"], &["mountain"]),
    (&["tepe"], &["hill"]),
    (&["arazi"], &["terrain", "landscape"]),
    (&["nehir", "irmak", "irmag", "dere"], &["river", "stream"]),
    (&["selale"], &["waterfall"]),
    (&["gol", "gole"], &["lake", "pond"]),
    (&["deniz", "okyanus"], &["sea", "ocean"]),
    (&["kumsal", "plaj", "sahil"], &["beach", "coast", "shore"]),
    (&["ada"], &["island"]),
    (&["col"], &["desert"]),
    (&["kar"], &["snow"]),
    (&["buz"], &["ice"]),
    (&["yagmur"], &["rain"]),
    (&["gokyuzu"], &["sky"]),
    (&["bulut"], &["cloud"]),
    (&["gunes"], &["sun", "sunlight"]),
    (&["gece"], &["night"]),
    (&["aksam"], &["evening", "dusk", "sunset"]),
    (&["isik", "isig", "aydinlat"], &["light", "lighting"]),
    (&["golge"], &["shadow"]),
    (&["renk", "reng"], &["color", "colour", "palette"]),
    (&["doku"], &["texture"]),
    (&["malzeme"], &["material"]),
    (&["ev", "eve"], &["house", "home"]),
    (&["kulube"], &["cabin", "hut", "cottage"]),
    (&["kale", "sato"], &["castle", "fortress"]),
    (&["kule"], &["tower"]),
    (&["duvar"], &["wall"]),
    (&["kapi"], &["door", "gate"]),
    (&["pencere"], &["window"]),
    (&["cati"], &["roof"]),
    (&["merdiven"], &["stairs", "stair", "ladder"]),
    (&["kopru"], &["bridge"]),
    (&["yol", "patika"], &["road", "path", "trail"]),
    (&["cit"], &["fence"]),
    (&["sehir", "sehr", "kent", "kasaba"], &["city", "cities", "town", "village"]),
    (&["sokak", "sokag", "cadde"], &["street"]),
    (&["bina", "yapi"], &["building", "architecture"]),
    (&["oda", "mekan"], &["room", "interior"]),
    (&["mobilya", "esya"], &["furniture", "prop"]),
    (&["masa"], &["table", "desk"]),
    (&["sandalye"], &["chair"]),
    (&["lamba", "fener"], &["lamp", "lantern"]),
    (&["ates", "mesale"], &["fire", "torch", "campfire"]),
    (&["bahce"], &["garden"]),
    (&["ciftlik", "ciftlig"], &["farm"]),
    (&["liman"], &["harbor", "harbour", "dock"]),
    (&["mezar"], &["graveyard", "cemetery", "tomb"]),
    (&["zindan"], &["dungeon"]),
    (&["magara"], &["cave"]),
    (&["labirent"], &["maze", "labyrinth"]),
    (&["harita"], &["map"]),
    (&["bolum", "seviye"], &["level", "stage"]),
    (&["parkur", "engel"], &["course", "obstacle", "parkour"]),
    (&["zipla"], &["jump"]),
    (&["yaris"], &["race", "racing", "track"]),
    (&["bulmaca"], &["puzzle"]),
    (&["altin", "hazine"], &["gold", "coin", "treasure"]),
    (&["anahtar"], &["key"]),
    (&["araba", "arac"], &["car", "vehicle"]),
    (&["gemi", "tekne"], &["ship", "boat"]),
    (&["ucak", "ucag"], &["airplane", "aircraft"]),
    (&["uzay"], &["space", "spaceship"]),
    (&["karakter", "kahraman"], &["character", "hero"]),
    (&["dusman", "canavar"], &["enemy", "enemies", "monster", "creature"]),
    (&["hayvan"], &["animal"]),
    (&["silah", "kilic"], &["weapon", "sword"]),
    (&["ortacag"], &["medieval"]),
    (&["korku"], &["horror", "spooky"]),
    (&["kis"], &["winter"]),
    (&["yaz"], &["summer"]),
    (&["sonbahar"], &["autumn"]),
    (&["ilkbahar", "bahar"], &["spring"]),
    (&["sis"], &["fog", "mist"]),
    (&["olcek", "olceg", "boyut"], &["scale", "size", "proportion"]),
    (&["yerlesim"], &["layout", "arrangement", "composition"]),
];

/// Endings of Turkish nouns after folding. They follow each other: orman-lar-in-da. The plain
/// "a" and "e" are missing, because "kar" would also find "kara" and "kare".
#[rustfmt::skip]
const TURKISH: &[&str] = &[
    "ci", "cu", "da", "dan", "de", "den", "i", "im", "imiz", "in", "ina", "ine", "ki", "la",
    "lar", "lara", "le", "ler", "lere", "li", "lig", "lik", "lu", "lug", "luk", "miz", "muz",
    "na", "nda", "ndan", "nde", "nden", "ne", "ni", "nin", "nu", "nun", "si", "siz", "su",
    "suz", "ta", "tan", "te", "ten", "u", "um", "umuz", "un", "una", "une", "ya", "ye", "yi",
    "yla", "yle", "yu",
];
const ENGLISH: &[&str] = &["s", "es", "ed", "en", "ing", "y"];
/// Longest chain of endings. It also bounds the recursion below.
const MAX_ENDING: usize = 12;

/// Two forms of a word that the table does not know: mantar, mantarlar.
fn alike(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let shared = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let (short, long) = (a.len().min(b.len()), a.len().max(b.len()));
    shared >= 4 && shared + 1 >= short && long <= short + 6
}

fn turkish(word: &str, stem: &str) -> bool {
    fn ends(rest: &str) -> bool {
        rest.is_empty()
            || TURKISH
                .iter()
                .any(|end| rest.strip_prefix(end).is_some_and(ends))
    }
    word.strip_prefix(stem).is_some_and(|rest| {
        // After a longer stem, a plain "a" is hardly another word: ormana, denize.
        (stem.len() > 3 && matches!(rest, "a" | "e")) || (rest.len() <= MAX_ENDING && ends(rest))
    })
}

fn english(word: &str, stem: &str) -> bool {
    word.strip_prefix(stem)
        .is_some_and(|rest| rest.is_empty() || ENGLISH.contains(&rest))
}

/// One entry of the tables above.
enum Stem {
    Common(&'static str),
    Start(&'static str),
    Turkish(&'static str, usize),
    English(&'static str, usize),
}

/// The tables by first letter. A draft is compared after every key, with every skill.
fn stems(word: &str) -> &'static [Stem] {
    static INDEX: OnceLock<[Vec<Stem>; 26]> = OnceLock::new();
    fn letter(word: &str) -> Option<usize> {
        let first = word.bytes().next()?.checked_sub(b'a')?;
        (first < 26).then_some(first.into())
    }
    let index = INDEX.get_or_init(|| {
        let mut index = [const { Vec::new() }; 26];
        let mut add = |stem: &str, entry| {
            if let Some(at) = letter(stem) {
                index[at].push(entry);
            }
        };
        for word in COMMON {
            add(word, Stem::Common(word));
        }
        for word in STARTS {
            add(word, Stem::Start(word));
        }
        for (row, (ours, theirs)) in PAIRS.iter().enumerate() {
            for stem in *ours {
                add(stem, Stem::Turkish(stem, row));
            }
            for stem in *theirs {
                add(stem, Stem::English(stem, row));
            }
        }
        index
    });
    letter(word).map_or(&[], |at| &index[at])
}

/// A word, together with the row of the table that translates it.
struct Word {
    text: String,
    row: Option<usize>,
}

fn words(text: &str, limit: usize) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    'next: for word in fold(text).split(|c: char| !c.is_alphanumeric()) {
        if out.len() >= limit {
            break;
        }
        let mut row = None;
        for stem in stems(word) {
            let found = match stem {
                Stem::Common(stem) if word == *stem => continue 'next,
                Stem::Start(stem) if word.starts_with(stem) => continue 'next,
                Stem::Common(_) | Stem::Start(_) => continue,
                Stem::Turkish(stem, row) => turkish(word, stem).then_some(*row),
                Stem::English(stem, row) => english(word, stem).then_some(*row),
            };
            if found.is_some() {
                row = found;
                break;
            }
        }
        // "ev" is a word of its own, other short words say nothing.
        if (row.is_some() || word.chars().count() > 2) && !out.iter().any(|w| w.text == word) {
            out.push(Word {
                text: word.into(),
                row,
            });
        }
    }
    out
}

/// The skill that fits a draft best, or none. One word of the name or two of the description
/// are enough. Costs no request. Call it when the draft changes, not in every frame.
pub fn suggest<'a>(
    draft: &str,
    skills: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<&'a str> {
    let draft = words(draft, MAX_DRAFT);
    if draft.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    for (name, description) in skills {
        let (title, text) = (words(name, MAX_TEXT), words(description, MAX_TEXT));
        let score: usize = draft
            .iter()
            .map(|word| {
                let hit = |other: &Word| match (word.row, other.row) {
                    (Some(a), Some(b)) => a == b,
                    _ => alike(&word.text, &other.text),
                };
                2 * usize::from(title.iter().any(hit)) + usize::from(text.iter().any(hit))
            })
            .sum();
        if score >= 2 && best.is_none_or(|(top, _)| score > top) {
            best = Some((score, name));
        }
    }
    best.map(|(_, name)| name)
}

//! The two languages of Setup.

/// Language of the window, the shortcuts and the menu entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// English, for every Windows that is not Turkish.
    #[default]
    English,
    /// Turkish.
    Turkish,
}

impl Language {
    /// The language of Windows.
    pub fn of_windows() -> Self {
        sys_locale::get_locale().map_or(Self::English, |tag| Self::from_tag(&tag))
    }

    /// The language of a tag such as `tr-TR` or `en`.
    pub fn from_tag(tag: &str) -> Self {
        let name = tag.split(['-', '_']).next().unwrap_or_default();
        if name.eq_ignore_ascii_case("tr") {
            Self::Turkish
        } else {
            Self::English
        }
    }

    /// One of two texts that say the same.
    pub fn pick<'a>(self, english: &'a str, turkish: &'a str) -> &'a str {
        match self {
            Self::English => english,
            Self::Turkish => turkish,
        }
    }
}

/// A file size for people, such as `48 MB`.
pub fn size(bytes: u64) -> String {
    let megabytes = bytes.div_ceil(1 << 20);
    format!("{} MB", megabytes.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_turkish_tags_choose_turkish() {
        for tag in ["tr", "tr-TR", "TR_tr", "tr-CY"] {
            assert_eq!(Language::from_tag(tag), Language::Turkish, "{tag}");
        }
        for tag in ["en-US", "de-DE", "trv-TW", "", "-", "az-Latn-AZ"] {
            assert_eq!(Language::from_tag(tag), Language::English, "{tag}");
        }
    }

    #[test]
    fn sizes_are_rounded_up_to_whole_megabytes() {
        assert_eq!(size(0), "1 MB");
        assert_eq!(size(1 << 20), "1 MB");
        assert_eq!(size((1 << 20) + 1), "2 MB");
        assert_eq!(size(48_000_000), "46 MB");
    }
}

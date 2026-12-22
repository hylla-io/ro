//! Who a device is to its person: a lasting id, a name the person chooses,
//! a kind and, for later, a role.
//!
//! The id is the random one the sidecar makes once (`Sidecar::mac_id` on a
//! computer, the id a pairing gives a phone); nothing here makes another.
//! A name is the person's: two devices may share one, and the id tells them
//! apart, the kind too where a list shows both. A device with no name of its
//! own shows a default read at the time (the system's computer name, or the
//! device model), and keeps a name only once its person edits it.

/// Characters a chosen name holds at most.
pub const MAX_NAME_CHARS: usize = 40;
/// Characters a name read from another device may hold: wider than
/// [`MAX_NAME_CHARS`], so a later build may allow longer names and an
/// earlier one still reads its messages.
pub const MAX_READ_NAME_CHARS: usize = crate::sidecar::MAX_DEVICE_NAME_CHARS;
/// Longest kind or role word a message carries.
const MAX_WORD_CHARS: usize = 16;

/// Why a name cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("a name needs at least one character")]
    Empty,
    #[error("a name has at most 40 characters")]
    TooLong,
    #[error("a name is one line of visible characters")]
    Hidden,
}

impl NameError {
    /// The rule's word, as the apps name a refusal.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong => "too_long",
            Self::Hidden => "hidden",
        }
    }
}

/// A character a name may not hold: a control character (a line break, a
/// tab), a line or paragraph separator, or a mark that turns the direction
/// of the text around it, which could make one name read as another.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// The name as kept: trimmed, 1 to [`MAX_NAME_CHARS`] characters, one line
/// of visible text. Any script may be used.
pub fn chosen_name(raw: &str) -> Result<String, NameError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().any(hidden) {
        return Err(NameError::Hidden);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(NameError::TooLong);
    }
    Ok(name.to_owned())
}

/// Whether a name another device sent can be shown: trimmed already, 1 to
/// [`MAX_READ_NAME_CHARS`] characters, one line of visible text.
pub fn readable_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_READ_NAME_CHARS
        && !name.chars().any(hidden)
}

/// Whether a kind or role word another device sent is well formed. A word
/// this build does not know is kept out of the person's sight, not refused.
pub(crate) fn valid_word(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= MAX_WORD_CHARS
        && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Mac,
    Windows,
    Linux,
    Iphone,
    Ipad,
}

impl DeviceKind {
    pub const ALL: [Self; 5] = [
        Self::Mac,
        Self::Windows,
        Self::Linux,
        Self::Iphone,
        Self::Ipad,
    ];

    /// The word a message carries.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Iphone => "iphone",
            Self::Ipad => "ipad",
        }
    }

    /// A kind from its word, or from the model a phone names itself by
    /// ("iPhone", "iPad") and the kind a Mac lists itself as ("Mac"). Any
    /// other text is no kind this build knows.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(text))
    }

    /// Whether a phone or tablet: it syncs through a computer and runs no
    /// hub.
    pub fn is_handheld(self) -> bool {
        matches!(self, Self::Iphone | Self::Ipad)
    }

    /// The kind of the computer this build runs on; None on a phone.
    pub fn this_computer() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Mac)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else {
            None
        }
    }
}

/// The part a device plays. Today every computer that serves sync is the
/// main one, and every phone and tablet is a leaf of it; a member (another
/// computer that syncs through the main) is not built yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceRole {
    /// Keeps the rooms and orders every edit.
    Main,
    /// Another computer that syncs through the main.
    Member,
    /// A phone or tablet that syncs through the main.
    Leaf,
}

impl DeviceRole {
    pub const ALL: [Self; 3] = [Self::Main, Self::Member, Self::Leaf];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Member => "member",
            Self::Leaf => "leaf",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == text)
    }
}

/// The name a device shows: the one its person chose, or else `default`,
/// read now from the system.
pub fn shown_name(chosen: Option<&str>, default: &str) -> String {
    chosen
        .filter(|name| !name.is_empty())
        .unwrap_or(default)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_name_is_one_trimmed_line_of_1_to_40_characters() {
        let forty = "a".repeat(MAX_NAME_CHARS);
        let cases: [(&str, &str, Result<&str, NameError>); 18] = [
            ("plain", "Studio", Ok("Studio")),
            ("outer spaces go", "  Studio  ", Ok("Studio")),
            ("inner spaces stay", "Air  13", Ok("Air  13")),
            ("one character", "A", Ok("A")),
            ("forty characters", &forty, Ok(&forty)),
            ("accents", "Bärbar dator", Ok("Bärbar dator")),
            ("another script", "書斎のMac", Ok("書斎のMac")),
            ("emoji", "Kitchen 🍳", Ok("Kitchen 🍳")),
            ("empty", "", Err(NameError::Empty)),
            ("only spaces", "   ", Err(NameError::Empty)),
            ("only a line break", "\n", Err(NameError::Empty)),
            (
                "forty-one",
                "Studio Studio Studio Studio Studio Studio",
                Err(NameError::TooLong),
            ),
            ("line break inside", "Stu\ndio", Err(NameError::Hidden)),
            ("carriage return", "Stu\rdio", Err(NameError::Hidden)),
            ("tab", "Stu\tdio", Err(NameError::Hidden)),
            ("line separator", "Stu\u{2028}dio", Err(NameError::Hidden)),
            (
                "direction override",
                "Stu\u{202E}oid",
                Err(NameError::Hidden),
            ),
            ("delete", "Stu\u{7f}dio", Err(NameError::Hidden)),
        ];
        for (name, raw, expected) in cases {
            assert_eq!(
                chosen_name(raw).as_deref().map_err(|e| *e),
                expected,
                "{name}"
            );
        }
        // Characters, not bytes: forty three-byte characters fit.
        assert!(chosen_name(&"å".repeat(MAX_NAME_CHARS)).is_ok());
        assert_eq!(
            chosen_name(&"å".repeat(MAX_NAME_CHARS + 1)),
            Err(NameError::TooLong)
        );
    }

    #[test]
    fn each_refusal_has_one_word() {
        let words =
            [NameError::Empty, NameError::TooLong, NameError::Hidden].map(NameError::as_str);
        assert_eq!(words, ["empty", "too_long", "hidden"]);
    }

    #[test]
    fn two_devices_may_share_a_name() {
        // Nothing here knows other devices: a name is never "taken".
        assert_eq!(chosen_name("iPhone"), chosen_name("iPhone"));
    }

    #[test]
    fn a_name_read_from_another_device_is_shown_only_when_safe() {
        let cases = [
            ("chosen here", "Studio", true),
            (
                "longer than here allows",
                &"a".repeat(MAX_READ_NAME_CHARS)[..],
                true,
            ),
            (
                "too long for any build",
                &"a".repeat(MAX_READ_NAME_CHARS + 1)[..],
                false,
            ),
            ("empty", "", false),
            ("not trimmed", " Studio", false),
            ("line break", "Stu\ndio", false),
        ];
        for (name, text, expected) in cases {
            assert_eq!(readable_name(text), expected, "{name}");
        }
    }

    #[test]
    fn kinds_and_roles_read_their_words_and_the_older_spellings() {
        for kind in DeviceKind::ALL {
            assert_eq!(DeviceKind::parse(kind.as_str()), Some(kind));
            assert!(valid_word(kind.as_str()));
        }
        for role in DeviceRole::ALL {
            assert_eq!(DeviceRole::parse(role.as_str()), Some(role));
            assert!(valid_word(role.as_str()));
        }
        let older = [
            ("iPhone", Some(DeviceKind::Iphone)),
            ("iPad", Some(DeviceKind::Ipad)),
            ("Mac", Some(DeviceKind::Mac)),
            ("Phone", None),
            ("android", None),
            ("", None),
        ];
        for (text, expected) in older {
            assert_eq!(DeviceKind::parse(text), expected, "{text}");
        }
        assert_eq!(DeviceRole::parse("Main"), None, "roles are one spelling");
        assert!(DeviceKind::Iphone.is_handheld() && !DeviceKind::Mac.is_handheld());
        for bad in ["", "Mac", "a b", "x".repeat(MAX_WORD_CHARS + 1).as_str()] {
            assert!(!valid_word(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_device_with_no_name_of_its_own_shows_the_default() {
        assert_eq!(shown_name(None, "MacBook Air"), "MacBook Air");
        assert_eq!(shown_name(Some(""), "MacBook Air"), "MacBook Air");
        assert_eq!(shown_name(Some("Air"), "MacBook Air"), "Air");
    }

    #[test]
    fn this_build_knows_its_own_kind() {
        let kind = DeviceKind::this_computer();
        #[cfg(target_os = "macos")]
        assert_eq!(kind, Some(DeviceKind::Mac));
        #[cfg(target_os = "ios")]
        assert_eq!(kind, None);
        let _ = kind;
    }
}

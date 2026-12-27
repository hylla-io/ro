//! The text of a run's result, on both ends of its way. Neither form of it shows
//! its text in a log or an error, and both wipe their memory when they go.

use std::fmt;

use zeroize::Zeroizing;

/// A result as the computer that made it kept it, for the one that asked.
#[derive(Clone, PartialEq, Eq)]
pub struct ResultText(Zeroizing<Vec<u8>>);

impl ResultText {
    pub(super) fn new(bytes: Zeroizing<Vec<u8>>) -> Self {
        Self(bytes)
    }

    /// Its bytes, to be sent to the computer that asked, and nowhere else.
    // Only a Mac answers, so only a Mac sends them.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for ResultText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResultText(..)")
    }
}

/// What another computer found, as this one keeps it. Its words come from web
/// pages and a model, so they are never a request, a command or markup:
/// [`FoundText::plain`] is the one way to read them, for a person's eyes.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundText(Zeroizing<String>);

impl FoundText {
    pub(super) fn new(text: Zeroizing<String>) -> Self {
        Self(text)
    }

    /// The text to show, as inert text: without control characters other than
    /// line breaks and tabs, without marks that turn the text around them, and
    /// without the ones that show nothing and could carry a hidden text (tags,
    /// variation selectors past the first sixteen). Marks that a script or a
    /// picture needs stay: joiners, and the ones that say which way a word reads.
    pub fn plain(&self) -> Zeroizing<String> {
        let shown = |letter: char| match letter {
            '\n' | '\t' => Some(letter),
            // The line and the paragraph separator.
            '\u{2028}' | '\u{2029}' => Some('\n'),
            '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E0FFF}' => None,
            _ => (!letter.is_control()).then_some(letter),
        };
        // Its room is made at once, so no part of it stays behind in memory.
        let mut plain = Zeroizing::new(String::with_capacity(self.0.len()));
        plain.extend(self.0.chars().filter_map(shown));
        plain
    }
}

impl fmt::Debug for FoundText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FoundText(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_text_shows_no_control_characters() {
        let plain = |text: &str| FoundText::new(Zeroizing::new(text.into())).plain();
        for (text, shown) in [
            ("two\n\tlines", "two\n\tlines"),
            ("one\r\ntwo", "one\ntwo"),
            ("\u{1b}[31mred\u{7}\0", "[31mred"),
            ("\u{9b}31m", "31m"),
            ("a\u{202e}gpj.exe\u{202c}", "agpj.exe"),
            ("\u{2066}in\u{2069}", "in"),
            // Text that shows nothing, and could tell a model something.
            ("a\u{e0001}\u{e0068}\u{e0069}\u{e007f}b", "ab"),
            ("a\u{e0100}\u{e01ef}b", "ab"),
            ("a\u{2060}\u{2063}\u{206f}\u{feff}\u{fff9}b", "ab"),
            ("one\u{2028}two\u{2029}three", "one\ntwo\nthree"),
            // Marks that a language needs stay.
            (
                "\u{5d0}\u{200f}! \u{627}\u{61c}1\u{200e}",
                "\u{5d0}\u{200f}! \u{627}\u{61c}1\u{200e}",
            ),
            (
                "\u{2764}\u{fe0f} \u{1f469}\u{200d}\u{1f4bb}",
                "\u{2764}\u{fe0f} \u{1f469}\u{200d}\u{1f4bb}",
            ),
            ("می\u{200c}خواهم é 😀", "می\u{200c}خواهم é 😀"),
        ] {
            assert_eq!(plain(text).as_str(), shown, "{text:?}");
        }
    }

    #[test]
    fn a_result_shows_in_no_debug_output() {
        let text = "Vendor B is the cheapest";
        let found = FoundText::new(Zeroizing::new(text.into()));
        let kept = ResultText::new(Zeroizing::new(text.into()));
        let shown = format!("{found:?} {kept:?}");
        assert!(!shown.contains("Vendor"), "{shown}");
    }
}

//! What "Add device info" adds to a fault report on iPhone and iPad, and
//! nothing more: the release, the system and the model. ro sends none of it:
//! the chrome shows the person every character, and only their press of
//! "Open GitHub" opens a tab at GitHub's new-issue page with the text in its
//! address.

use serde::Serialize;

/// The device facts, read on this device when the report sheet asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDevice {
    pub version: String,
    /// The system's name and version, such as "iOS 26.1".
    pub system: String,
    /// The model identifier, such as "iPhone17,1", when the system gives one.
    pub model: Option<String>,
}

/// A model identifier as the system gives it ("iPhone17,1", maybe
/// NUL-terminated): letters, digits and commas only, or nothing.
pub fn model_identifier(raw: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(raw).ok()?.trim_end_matches('\0');
    let plain = !text.is_empty()
        && text.len() <= 32
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b',');
    plain.then(|| text.to_owned())
}

/// "iOS 26.1" from the system's own name and version, or nothing when
/// either is not a short plain word.
pub fn system_line(name: &str, version: &str) -> Option<String> {
    let name_plain = !name.is_empty()
        && name.len() <= 16
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ');
    let version_plain = !version.is_empty()
        && version.len() <= 16
        && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    (name_plain && version_plain).then(|| format!("{name} {version}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_a_plain_identifier_or_nothing() {
        assert_eq!(
            model_identifier(b"iPhone17,1\0").as_deref(),
            Some("iPhone17,1")
        );
        assert_eq!(model_identifier(b"iPad16,3").as_deref(), Some("iPad16,3"));
        assert_eq!(model_identifier(b""), None);
        assert_eq!(model_identifier(b"Jane's iPhone"), None);
        assert_eq!(model_identifier(&[0xff]), None);
        assert_eq!(model_identifier(&[b'i'; 33]), None);
    }

    #[test]
    fn the_system_reads_as_its_name_and_version() {
        assert_eq!(system_line("iOS", "26.1").as_deref(), Some("iOS 26.1"));
        assert_eq!(
            system_line("iPadOS", "26.0.1").as_deref(),
            Some("iPadOS 26.0.1")
        );
        assert_eq!(system_line("", "26.1"), None);
        assert_eq!(system_line("iOS", "26.1 (beta)"), None);
        assert_eq!(system_line("iOS\n", "26.1"), None);
    }

    #[test]
    fn the_wire_names_are_camel_case_and_hold_only_three_facts() {
        let device = ReportDevice {
            version: "1.0.0".into(),
            system: "iOS 26.1".into(),
            model: Some("iPhone17,1".into()),
        };
        let json = serde_json::to_value(&device).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert_eq!(json["version"], "1.0.0");
        assert_eq!(json["system"], "iOS 26.1");
        assert_eq!(json["model"], "iPhone17,1");
    }
}

//! The application name page views add to WebKit's user agent, so a page
//! sees the same string Safari on the same device sends.
//!
//! WebKit builds the start of the string itself: the device, the system
//! version as Safari reports it (iOS 26 and later report a frozen one) and
//! `AppleWebKit/605.1.15 (KHTML, like Gecko)`. It then adds this name. On
//! an iPad in desktop mode, WebKit starts with Safari's Mac string instead.
//!
//! Safari's names, from its own strings:
//! - iPhone: `Version/26.2 Mobile/15E148 Safari/604.1`
//! - iPad, desktop website (the default on iPad): `Version/26.2 Safari/605.1.15`
//!
//! `Version` is Safari's version: the system's major and minor numbers,
//! without the patch number. Measured on 21 December 2026 on an iPhone with
//! system 27.2.1: Safari sent `Version/27.2`, and so did Safari on a Mac with
//! macOS 27.2.1. An earlier version of this file kept the patch number, and
//! Cover Your Tracks found that string in about five browsers of 316,000:
//! a name no real Safari sends singles a person out. Apple has shipped a
//! Safari with a patch number of its own now and then; an app cannot read
//! Safari's version, and `major.minor` is then the string of every Safari
//! one update behind, which is still a crowd. A bare major version gets `.0`.
//! WebKit's public API takes one application name for both of a view's
//! content modes, so an iPad page shown in mobile mode (an iPad mini, a
//! narrow window, or a site WebKit knows needs it) gets the desktop name.

/// Safari's application name for a system version such as `"26.2"` or
/// `"26.0.1"` (both give a `major.minor` version); `None` for a version that is not plain numbers.
pub fn safari_application_name(system_version: &str, ipad: bool) -> Option<String> {
    let mut parts = system_version.split('.');
    let major = number(parts.next()?)?;
    let minor = match parts.next() {
        Some(minor) => number(minor)?,
        None => 0,
    };
    // The patch number is checked, then left out: Safari does not send it.
    if let Some(patch) = parts.next() {
        number(patch)?;
    }
    let version = format!("{major}.{minor}");
    if parts.next().is_some() {
        return None;
    }
    Some(if ipad {
        format!("Version/{version} Safari/605.1.15")
    } else {
        format!("Version/{version} Mobile/15E148 Safari/604.1")
    })
}

fn number(part: &str) -> Option<u32> {
    if part.is_empty() || part.len() > 3 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_follows_the_system_version_and_the_device() {
        let iphone = |version: &str| format!("Version/{version} Mobile/15E148 Safari/604.1");
        let ipad = |version: &str| format!("Version/{version} Safari/605.1.15");
        // (system version, iPad, expected)
        let cases: &[(&str, bool, Option<String>)] = &[
            ("26.2", false, Some(iphone("26.2"))),
            ("26.2", true, Some(ipad("26.2"))),
            ("26.0.1", false, Some(iphone("26.0"))),
            // The measured case: system 27.2.1, Safari sends 27.2.
            ("27.2.1", false, Some(iphone("27.2"))),
            ("27.2.1", true, Some(ipad("27.2"))),
            ("26.0.1", true, Some(ipad("26.0"))),
            ("18.1.1", false, Some(iphone("18.1"))),
            ("27", false, Some(iphone("27.0"))),
            ("27", true, Some(ipad("27.0"))),
            ("18.7", false, Some(iphone("18.7"))),
            ("17.5.1", true, Some(ipad("17.5"))),
            ("26.0.0", false, Some(iphone("26.0"))),
            ("26.10", false, Some(iphone("26.10"))),
            ("", false, None),
            ("26.", false, None),
            (".2", true, None),
            ("26.x", false, None),
            ("26.2.1.4", false, None),
            ("26.2.x", false, None),
            ("26 2", false, None),
            ("-26.2", false, None),
            ("2600.2", false, None),
            ("26.2\n", true, None),
        ];
        for (version, is_ipad, expected) in cases {
            assert_eq!(
                safari_application_name(version, *is_ipad),
                *expected,
                "{version:?} ipad={is_ipad}"
            );
        }
    }

    #[test]
    fn the_full_strings_match_safari_once_webkit_adds_its_prefix() {
        // WebKit's prefixes, as WebCore's standardUserAgentWithApplicationName
        // writes them, and Safari's published strings.
        let phone = format!(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) {}",
            safari_application_name("26.2", false).unwrap()
        );
        assert_eq!(
            phone,
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.2 Mobile/15E148 Safari/604.1"
        );
        let desktop = format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) {}",
            safari_application_name("26.2", true).unwrap()
        );
        assert_eq!(
            desktop,
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.2 Safari/605.1.15"
        );
    }
}

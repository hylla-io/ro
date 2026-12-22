//! Copy Link without tracking codes. Chrome asks here before it copies an
//! address from ro's own menus, the launcher, a bookmark or the address
//! field, so the frame holds no copy of the rule. Only
//! [`zephium_core::link_privacy::clean_copied_link`] decides, on any site:
//! copying is not navigation. The person turns it off with
//! [`zephium_core::preferences::COPY_CLEAN_LINKS_KEY`]; it is on unless saved
//! as "false".

use super::*;

/// The address to copy, and whether tracking codes were taken out of it.
/// `changed` false means `clean` is the address as it was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub(crate) struct LinkClean {
    pub(crate) clean: String,
    pub(crate) changed: bool,
}

/// `url` without its tracking codes when `enabled`; otherwise, and when it
/// has none, `url` unchanged.
pub(crate) fn clean(url: &str, enabled: bool) -> LinkClean {
    let stripped = enabled
        .then(|| zephium_core::link_privacy::clean_copied_link(url))
        .flatten();
    match stripped {
        Some(clean) => LinkClean {
            clean,
            changed: true,
        },
        None => LinkClean {
            clean: url.to_owned(),
            changed: false,
        },
    }
}

/// The address chrome should copy for `url`, by the person's setting. Pure:
/// it reads one setting and touches no page, clipboard or network.
#[tauri::command]
#[specta::specta]
pub(crate) fn link_clean(caller: WebviewWindow, url: String) -> LinkClean {
    let enabled = authorize(&caller, CallerPolicy::AnyChrome, "link_clean")
        && zephium_core::preferences::copy_clean_links(
            app_setting(zephium_core::preferences::COPY_CLEAN_LINKS_KEY).as_deref(),
        );
    clean(&url, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_clean_takes_out_tracking_codes_only_while_the_setting_is_on() {
        // (address, setting on, copied address, changed)
        let cases: &[(&str, bool, &str, bool)] = &[
            (
                "https://shop.example/b?utm_source=x&id=7",
                true,
                "https://shop.example/b?id=7",
                true,
            ),
            (
                "https://shop.example/b?utm_source=x&id=7",
                false,
                "https://shop.example/b?utm_source=x&id=7",
                false,
            ),
            (
                "https://news.example/a?fbclid=abc#part",
                true,
                "https://news.example/a#part",
                true,
            ),
            // Nothing to take out: the address as it is.
            (
                "https://shop.example/b?id=7",
                true,
                "https://shop.example/b?id=7",
                false,
            ),
            (
                "https://shop.example/",
                true,
                "https://shop.example/",
                false,
            ),
            // Not a web address, or a query the rule leaves alone.
            (
                "file:///tmp/a?utm_source=x",
                true,
                "file:///tmp/a?utm_source=x",
                false,
            ),
            (
                "https://shop.example/b?utm_source=x;id=7",
                true,
                "https://shop.example/b?utm_source=x;id=7",
                false,
            ),
            ("", true, "", false),
        ];
        // A link longer than a navigation's cleaner reads is cleaned too.
        let long = format!("https://shop.example/b?q={}&fbclid=y", "a".repeat(9 * 1024));
        assert_eq!(
            clean(&long, true),
            LinkClean {
                clean: format!("https://shop.example/b?q={}", "a".repeat(9 * 1024)),
                changed: true,
            }
        );
        for &(url, enabled, copied, changed) in cases {
            assert_eq!(
                clean(url, enabled),
                LinkClean {
                    clean: copied.to_owned(),
                    changed,
                },
                "{url} with the setting {enabled}"
            );
        }
    }

    #[test]
    fn link_clean_asks_only_the_shared_rule_and_the_stored_setting() {
        let source = include_str!("link_clean.rs");
        let command = source
            .split("fn link_clean(")
            .nth(1)
            .and_then(|rest| rest.split("\n}\n").next())
            .expect("link_clean command");
        assert!(command.contains("CallerPolicy::AnyChrome, \"link_clean\""));
        assert!(command.contains("preferences::copy_clean_links("));
        assert!(command.contains("COPY_CLEAN_LINKS_KEY"));
        let rule = source
            .split("pub(crate) fn clean(")
            .nth(1)
            .and_then(|rest| rest.split("\n}\n").next())
            .expect("clean");
        assert!(rule.contains("link_privacy::clean_copied_link(url)"));
    }
}

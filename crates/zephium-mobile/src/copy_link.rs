//! Copy Link and Share on iPhone and iPad hand on the address without its
//! tracking codes (`Settings::copy_clean_links`, on unless turned off). Only
//! [`zephium_core::link_privacy::clean_copied_link`] decides, on any
//! site: copying is not navigation. The chrome asks through the
//! `link_clean` command; Share and a link's long-press menu use the same
//! answer natively.

use crate::contract::LinkClean;
use crate::model::NEW_TAB_URL;

/// `url` without its tracking codes when `enabled`; otherwise, and when it
/// has none, `url` unchanged.
pub fn link_clean(url: &str, enabled: bool) -> LinkClean {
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

/// The address the share sheet gets for a tab showing `url`, or `None` for a
/// new tab, which has nothing to share.
pub fn share_address(url: &str, enabled: bool) -> Option<String> {
    (url != NEW_TAB_URL && !url.is_empty()).then(|| link_clean(url, enabled).clean)
}

/// `UIAction.identifier` of WebKit's suggested Copy (a link's address, or a
/// picture) in a link's context menu. WebKit sets these on its own actions
/// (`_WKElementAction.mm`, `elementActionTypeToUIActionIdentifier`); reading
/// and comparing the public `identifier` property is public API.
pub const WEBKIT_COPY: &str = "WKElementActionTypeCopy";
/// WebKit's suggested Share.
pub const WEBKIT_SHARE: &str = "WKElementActionTypeShare";
/// WebKit's suggested Save to Photos: only a linked picture has it.
pub const WEBKIT_SAVE_IMAGE: &str = "WKElementActionTypeSaveImage";

/// How a link's context menu combines ro's items with WebKit's suggested
/// ones, by their identifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkMenuPlan {
    /// One per suggested item, in order: whether it stays.
    pub keep: Vec<bool>,
    /// ro adds its own Copy Link, which copies the clean address.
    pub own_copy: bool,
    /// ro adds its own Share…, which shares the clean address.
    pub own_share: bool,
}

/// ro replaces WebKit's Copy and Share with its own only where it finds
/// them by identifier, so an identifier that changes in a later iOS keeps
/// WebKit's items and never shows two of each. On a linked picture
/// WebKit's Copy copies the picture and its Share shares it: both stay, and
/// ro adds only Copy Link.
pub fn link_menu_plan(identifiers: &[Option<&str>]) -> LinkMenuPlan {
    let has = |wanted: &str| identifiers.contains(&Some(wanted));
    let picture = has(WEBKIT_SAVE_IMAGE);
    let own_copy = has(WEBKIT_COPY);
    let own_share = has(WEBKIT_SHARE) && !picture;
    let keep = identifiers
        .iter()
        .map(|id| match *id {
            Some(WEBKIT_COPY) => picture,
            Some(WEBKIT_SHARE) => !own_share,
            _ => true,
        })
        .collect();
    LinkMenuPlan {
        keep,
        own_copy,
        own_share,
    }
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
            (
                "https://shop.example/b?id=7",
                true,
                "https://shop.example/b?id=7",
                false,
            ),
            ("about:blank", true, "about:blank", false),
            (
                "https://shop.example/b?utm_source=x;id=7",
                true,
                "https://shop.example/b?utm_source=x;id=7",
                false,
            ),
        ];
        for &(url, enabled, copied, changed) in cases {
            assert_eq!(
                link_clean(url, enabled),
                LinkClean {
                    clean: copied.to_owned(),
                    changed,
                },
                "{url} with the setting {enabled}"
            );
        }
        // A link longer than a navigation's cleaner reads is cleaned too.
        let long = format!("https://shop.example/b?q={}&fbclid=y", "a".repeat(9 * 1024));
        assert_eq!(
            link_clean(&long, true),
            LinkClean {
                clean: format!("https://shop.example/b?q={}", "a".repeat(9 * 1024)),
                changed: true,
            }
        );
    }

    #[test]
    fn share_hands_the_sheet_the_clean_address() {
        // (tab address, setting on, shared address)
        let cases: &[(&str, bool, Option<&str>)] = &[
            (
                "https://shop.example/b?utm_source=x&id=7",
                true,
                Some("https://shop.example/b?id=7"),
            ),
            (
                "https://shop.example/b?utm_source=x&id=7",
                false,
                Some("https://shop.example/b?utm_source=x&id=7"),
            ),
            (
                "https://shop.example/b?id=7",
                true,
                Some("https://shop.example/b?id=7"),
            ),
            (NEW_TAB_URL, true, None),
            ("", true, None),
        ];
        for &(url, enabled, shared) in cases {
            assert_eq!(
                share_address(url, enabled).as_deref(),
                shared,
                "{url} with the setting {enabled}"
            );
        }
    }

    #[test]
    fn the_link_menu_swaps_webkits_copy_and_share_only_where_it_finds_them() {
        let open = Some("WKElementActionTypeOpen");
        let copy = Some(WEBKIT_COPY);
        let share = Some(WEBKIT_SHARE);
        let save = Some(WEBKIT_SAVE_IMAGE);
        // (suggested identifiers, kept, own copy, own share)
        type Case = (Vec<Option<&'static str>>, Vec<bool>, bool, bool);
        let cases: Vec<Case> = vec![
            // A link: ro's own Copy Link and Share… take their place.
            (
                vec![open, copy, share],
                vec![true, false, false],
                true,
                true,
            ),
            // A linked picture: WebKit's Copy and Share act on the picture.
            (
                vec![open, copy, share, save],
                vec![true, true, true, true],
                true,
                false,
            ),
            // Identifiers WebKit no longer sets: its items stay, ro adds none.
            (vec![open, None, None], vec![true, true, true], false, false),
            (vec![], vec![], false, false),
            // Only one of the two found: only that one is swapped.
            (vec![open, share], vec![true, false], false, true),
            // A case change is a different identifier.
            (
                vec![Some("wkelementactiontypecopy")],
                vec![true],
                false,
                false,
            ),
        ];
        for (identifiers, keep, own_copy, own_share) in cases {
            assert_eq!(
                link_menu_plan(&identifiers),
                LinkMenuPlan {
                    keep,
                    own_copy,
                    own_share,
                },
                "{identifiers:?}"
            );
        }
    }
}

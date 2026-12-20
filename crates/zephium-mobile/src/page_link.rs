//! A pairing link a page shows: `ro-sync://pair?...` for the Mac's
//! history sync, `ro-applet://pair?...` for an applet's server (or either
//! in its old `zephium-` scheme). A
//! person who taps one in a page goes to the same pairing question as a link
//! iOS opens or one pasted in Settings; nothing pairs until they confirm.
//! A page cannot ask on its own: only a link activation in the main frame,
//! aimed at the main frame, right after the person's finger left the page
//! (`TOUCH_WINDOW_SECS`), asks. A script's `a.click()` counts as a link
//! activation to WebKit, so the touch is what tells a tap apart. A tab asks
//! once until the person types an address or closes it, so a page that
//! reloads cannot bring the question back each time it is dismissed. With
//! VoiceOver or Switch Control on, a link is activated without a touch: then
//! the activation alone counts.

/// How a page view's navigation came about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Navigation {
    /// WebKit names the cause a link activation.
    pub link_activated: bool,
    /// The frame it loads in is the main frame; `None`: a new window.
    pub target_main_frame: Option<bool>,
    /// The frame that asked is the main frame; `None`: WebKit names none.
    pub source_main_frame: Option<bool>,
    /// This tab already showed the pairing question once.
    pub asked_in_tab: bool,
    /// The person's finger left this page view this many seconds ago;
    /// `None`: no touch seen.
    pub touch_ended_secs_ago: Option<f64>,
    /// VoiceOver or Switch Control is on: it activates links with no touch.
    pub assistive: bool,
}

/// How soon after the finger leaves the page a link activation counts as
/// the person's tap.
pub const TOUCH_WINDOW_SECS: f64 = 1.0;

impl Navigation {
    /// The person acted on the page just now.
    fn person_acted(self) -> bool {
        self.assistive
            || self
                .touch_ended_secs_ago
                .is_some_and(|ago| (0.0..=TOUCH_WINDOW_SECS).contains(&ago))
    }
}

/// What a page view does with a navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLink {
    /// Not a pairing link: the usual rules decide.
    NotOurs,
    /// Show the pairing question, as for a link iOS opened.
    Ask,
    /// A pairing link the page may not ask with: do nothing.
    Refuse,
}

/// Whether `url` has one of the pairing schemes, new or old, in any letter case.
pub fn is_pairing_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        crate::pairing::is_pairing_scheme(scheme) || crate::applet::link::is_pair_scheme(scheme)
    })
}

/// What a page view does with a navigation to `url`.
pub fn decide(url: &str, navigation: Navigation) -> PageLink {
    if !is_pairing_link(url) {
        return PageLink::NotOurs;
    }
    let tapped = navigation.link_activated
        && navigation.target_main_frame == Some(true)
        && navigation.source_main_frame == Some(true)
        && !navigation.asked_in_tab
        && navigation.person_acted();
    if tapped {
        PageLink::Ask
    } else {
        PageLink::Refuse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNC: &str = "ro-sync://pair?v=1&mac=m1&device=d1&host=mac.tail1.ts.net&port=47821&secret=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const APPLET: &str = "ro-applet://pair?v=1&name=notes&base=https://notes.tail1.ts.net&device=AAAAAAAAAAAAAAAAAAAAAA&secret=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    /// A person's tap on a link in the main frame, the first in its tab.
    const TAP: Navigation = Navigation {
        link_activated: true,
        target_main_frame: Some(true),
        source_main_frame: Some(true),
        asked_in_tab: false,
        touch_ended_secs_ago: Some(0.1),
        assistive: false,
    };

    #[test]
    fn a_tapped_pairing_link_in_the_main_frame_asks() {
        for url in [SYNC, APPLET] {
            assert_eq!(decide(url, TAP), PageLink::Ask, "{url}");
            for form in [
                url.replacen("ro-", "RO-", 1),
                url.replacen("ro-", "zephium-", 1),
                url.replacen("ro-", "Zephium-", 1),
            ] {
                assert_eq!(decide(&form, TAP), PageLink::Ask, "{form}");
            }
        }
        // A malformed link still asks: the dialog says why it cannot pair.
        assert_eq!(decide("ro-sync://pair?v=1", TAP), PageLink::Ask);
        assert_eq!(decide("zephium-sync://pair?v=1", TAP), PageLink::Ask);
        // Right at the edge of the touch window, and with VoiceOver on and
        // no touch at all.
        let edge = Navigation {
            touch_ended_secs_ago: Some(TOUCH_WINDOW_SECS),
            ..TAP
        };
        assert_eq!(decide(SYNC, edge), PageLink::Ask);
        let spoken = Navigation {
            touch_ended_secs_ago: None,
            assistive: true,
            ..TAP
        };
        assert_eq!(decide(APPLET, spoken), PageLink::Ask);
    }

    #[test]
    fn other_addresses_are_not_ours() {
        for url in [
            "https://example.com/",
            "mailto:a@b.c",
            "applet://notes/",
            "ro-syncx://pair",
            "ro://pair",
            "zephium-syncx://pair",
            "zephium://pair",
            "",
            "no scheme",
        ] {
            assert_eq!(decide(url, TAP), PageLink::NotOurs, "{url}");
        }
    }

    #[test]
    fn a_pairing_link_without_a_tap_in_the_main_frame_is_refused() {
        let cases = [
            (
                "script or redirect, no link tap",
                Navigation {
                    link_activated: false,
                    ..TAP
                },
            ),
            (
                "a link in a subframe",
                Navigation {
                    source_main_frame: Some(false),
                    ..TAP
                },
            ),
            (
                "no source frame named",
                Navigation {
                    source_main_frame: None,
                    ..TAP
                },
            ),
            (
                "aimed at a subframe",
                Navigation {
                    target_main_frame: Some(false),
                    ..TAP
                },
            ),
            (
                "a new window",
                Navigation {
                    target_main_frame: None,
                    ..TAP
                },
            ),
            (
                "the tab already asked once",
                Navigation {
                    asked_in_tab: true,
                    ..TAP
                },
            ),
            (
                "a script's a.click() with no touch",
                Navigation {
                    touch_ended_secs_ago: None,
                    ..TAP
                },
            ),
            (
                "a script's a.click() long after the last touch",
                Navigation {
                    touch_ended_secs_ago: Some(TOUCH_WINDOW_SECS + 0.01),
                    ..TAP
                },
            ),
            (
                "a clock that went back",
                Navigation {
                    touch_ended_secs_ago: Some(-0.5),
                    ..TAP
                },
            ),
            (
                "VoiceOver on, but the tab asked once already",
                Navigation {
                    touch_ended_secs_ago: None,
                    assistive: true,
                    asked_in_tab: true,
                    ..TAP
                },
            ),
            (
                "VoiceOver on, but a script redirect",
                Navigation {
                    touch_ended_secs_ago: None,
                    assistive: true,
                    link_activated: false,
                    ..TAP
                },
            ),
        ];
        for (name, navigation) in cases {
            for url in [SYNC, APPLET] {
                assert_eq!(decide(url, navigation), PageLink::Refuse, "{name}: {url}");
            }
        }
    }
}

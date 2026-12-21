//! Removing tracking codes from a page view's navigation on iPhone and
//! iPad: which navigations a tab's view stops and reloads without them. Off
//! unless the person turns it on (`Settings::remove_tracking_codes`).

use std::time::Instant;

use zephium_core::link_privacy::{NavigationFacts, TrackingCodeState};

/// The clean address a tab's view loads instead of `facts.target`, or
/// `None` to let the navigation go as it is. Only an http(s) target; the
/// rest is [`TrackingCodeState::replacement`]. iPhone and iPad have no
/// per-site pause.
pub fn replacement(
    state: &mut TrackingCodeState,
    facts: &NavigationFacts<'_>,
    enabled: bool,
    now: Instant,
) -> Option<String> {
    let (scheme, _) = facts.target.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    state.replacement(facts, enabled, || false, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use zephium_core::link_privacy::NavigationKind::{self, *};

    fn facts<'a>(
        target: &'a str,
        main_frame: Option<bool>,
        is_get: bool,
        kind: NavigationKind,
        source: Option<(&'a str, &'a str)>,
    ) -> NavigationFacts<'a> {
        NavigationFacts {
            target,
            source,
            main_frame,
            is_get,
            kind,
        }
    }

    #[test]
    fn a_page_view_loads_the_clean_address_only_for_a_cross_site_main_frame_get() {
        let link = "https://shop.example/p?utm_source=news&k=v";
        let clean = Some("https://shop.example/p?k=v");
        let news = Some(("https", "news.example"));
        // (target, main frame, GET, kind, source, on, expected)
        type Case<'a> = (
            &'a str,
            Option<bool>,
            bool,
            NavigationKind,
            Option<(&'a str, &'a str)>,
            bool,
            Option<&'a str>,
        );
        let cases: &[Case] = &[
            (link, Some(true), true, Link, news, true, clean),
            (link, Some(true), true, Other, news, true, clean),
            // Typed, or from another app: no web page started it.
            (link, Some(true), true, Other, None, true, clean),
            (link, Some(true), true, Link, news, false, None),
            (
                link,
                Some(true),
                true,
                Link,
                Some(("https", "www.shop.example")),
                true,
                None,
            ),
            (link, Some(true), false, Link, news, true, None),
            (link, Some(false), true, Link, news, true, None),
            (link, None, true, Link, news, true, None),
            (link, Some(true), true, FormSubmitted, news, true, None),
            (link, Some(true), true, FormResubmitted, news, true, None),
            (link, Some(true), true, BackForward, news, true, None),
            (link, Some(true), true, Reload, news, true, None),
            (
                "https://shop.example/p?k=v",
                Some(true),
                true,
                Link,
                news,
                true,
                None,
            ),
            (
                "https://shop.example/?utm_source=x;lang=sv",
                Some(true),
                true,
                Link,
                news,
                true,
                None,
            ),
            (
                "applet://notes/?utm_source=x",
                Some(true),
                true,
                Link,
                news,
                true,
                None,
            ),
            (
                "data:text/html,?utm_source=x",
                Some(true),
                true,
                Link,
                news,
                true,
                None,
            ),
            (
                "about:blank?utm_source=x",
                Some(true),
                true,
                Other,
                None,
                true,
                None,
            ),
        ];
        for (target, main_frame, is_get, kind, source, on, expected) in cases {
            let mut state = TrackingCodeState::default();
            assert_eq!(
                replacement(
                    &mut state,
                    &facts(target, *main_frame, *is_get, *kind, *source),
                    *on,
                    Instant::now(),
                )
                .as_deref(),
                *expected,
                "{target} {main_frame:?} get={is_get} {kind:?} {source:?} on={on}"
            );
        }
    }

    #[test]
    fn a_tab_replaces_at_most_three_navigations_in_ten_seconds() {
        let mut state = TrackingCodeState::default();
        let start = Instant::now();
        let link = "https://shop.example/?utm_source=x";
        let news = Some(("https", "news.example"));
        let mut at = |seconds: u64| {
            replacement(
                &mut state,
                &facts(link, Some(true), true, Link, news),
                true,
                start + Duration::from_secs(seconds),
            )
        };
        assert!(at(0).is_some());
        assert!(at(1).is_some(), "a second click within the window");
        assert!(at(2).is_some());
        assert_eq!(at(3), None, "past the cap the navigation goes as it is");
        assert!(at(10).is_some());
    }
}

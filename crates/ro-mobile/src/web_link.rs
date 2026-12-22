//! Web links the system opens. With ro chosen as the default browser, iOS
//! opens the app with the `http` and `https` addresses another app hands
//! it. Each opens in a new tab in front, by the same path as an address
//! typed in the address field ([`crate::input::resolve`]): what that path
//! refuses or changes, it refuses or changes here too. Any app can open such
//! a link, so the count and the length are capped.

use crate::input::MAX_INPUT;

/// Most web links one opening may add as tabs; more are not opened.
pub const MAX_LINKS: usize = 8;

/// Longest web link opened, in bytes: the address field's own limit. A
/// longer link is not opened, since cutting it would load another address.
pub const MAX_LINK_BYTES: usize = MAX_INPUT;

/// Where an address the system opened goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// A history-sync pairing link (`ro-sync`, `zephium-sync`).
    Pairing,
    /// An applet pairing link (`ro-applet`, `zephium-applet`).
    AppletPairing,
    /// An `http` or `https` address: a new tab.
    Web,
    /// Any other scheme: not ours, nothing happens.
    Other,
}

/// `http` or `https`, in any letter case.
pub fn is_web_scheme(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// Where `url` goes, by its scheme alone.
pub fn route(url: &str) -> Route {
    let Some((scheme, _)) = url.split_once(':') else {
        return Route::Other;
    };
    if crate::pairing::is_pairing_scheme(scheme) {
        Route::Pairing
    } else if crate::applet::link::is_pair_scheme(scheme) {
        Route::AppletPairing
    } else if is_web_scheme(scheme) {
        Route::Web
    } else {
        Route::Other
    }
}

/// The web links of one opening.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebLinks {
    /// To open, oldest first, at most [`MAX_LINKS`].
    pub open: Vec<String>,
    /// Web links not opened: too long, naming a user before the host, or
    /// past [`MAX_LINKS`].
    pub refused: usize,
}

impl WebLinks {
    pub fn is_empty(&self) -> bool {
        self.open.is_empty() && self.refused == 0
    }

    /// Adds `other` after these, keeping the cap.
    pub fn extend(&mut self, other: Self) {
        self.refused += other.refused;
        for url in other.open {
            if self.open.len() < MAX_LINKS {
                self.open.push(url);
            } else {
                self.refused += 1;
            }
        }
    }
}

/// Whether a web address names a user before its host (`user@host`,
/// `user:pass@host`). Another app can use that to make a link read like one
/// site and load another (`https://bank.example@evil.example/`), so such a
/// link is not opened.
pub fn has_userinfo(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    authority.contains('@')
}

/// The web links among `urls`, in order; other schemes are not counted.
pub fn read_opened<'a>(urls: impl IntoIterator<Item = &'a str>) -> WebLinks {
    let mut links = WebLinks::default();
    for url in urls.into_iter().filter(|url| route(url) == Route::Web) {
        if url.len() > MAX_LINK_BYTES || has_userinfo(url) || links.open.len() >= MAX_LINKS {
            links.refused += 1;
        } else {
            links.open.push(url.to_owned());
        }
    }
    links
}

/// The chrome's notice when links were not opened; `None` when all were.
pub fn refused_notice(refused: usize) -> Option<String> {
    match refused {
        0 => None,
        1 => Some(
            "ro did not open a link: it was too long, hid its real site, or too many came at once."
                .to_owned(),
        ),
        n => Some(format!(
            "ro did not open {n} links: they were too long, hid their real site, or too many came at once."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNC: &str = "ro-sync://pair?v=1&mac=m1";
    const APPLET: &str = "ro-applet://pair?v=1&name=notes";

    #[test]
    fn each_address_is_routed_by_its_scheme() {
        let cases = [
            ("https://example.com/", Route::Web),
            ("http://192.168.1.1/admin", Route::Web),
            ("HTTPS://EXAMPLE.COM/", Route::Web),
            ("Http://example.com/", Route::Web),
            ("https://user:pass@example.com/", Route::Web),
            (SYNC, Route::Pairing),
            ("ZEPHIUM-SYNC://pair", Route::Pairing),
            (APPLET, Route::AppletPairing),
            ("zephium-applet://pair", Route::AppletPairing),
            ("file:///etc/passwd", Route::Other),
            ("javascript:alert(1)", Route::Other),
            ("JavaScript:alert(1)", Route::Other),
            ("data:text/html,<p>hi</p>", Route::Other),
            ("ftp://example.com/", Route::Other),
            ("blob:https://example.com/x", Route::Other),
            ("about:blank", Route::Other),
            ("httpx://example.com/", Route::Other),
            ("http", Route::Other),
            ("mailto:a@b.c", Route::Other),
            ("", Route::Other),
            ("example.com", Route::Other),
        ];
        for (url, want) in cases {
            assert_eq!(route(url), want, "{url}");
        }
    }

    #[test]
    fn web_links_are_read_in_order_and_others_skipped() {
        let got = read_opened([
            "https://a.example/",
            SYNC,
            "javascript:alert(1)",
            "HTTP://b.example/",
            "file:///etc/passwd",
            "data:text/html,x",
            "ftp://c.example/",
            APPLET,
        ]);
        assert_eq!(
            got,
            WebLinks {
                open: vec!["https://a.example/".into(), "HTTP://b.example/".into()],
                refused: 0,
            }
        );
        assert!(read_opened([SYNC, "mailto:a@b.c"]).is_empty());
        assert!(read_opened([]).is_empty());
    }

    #[test]
    fn a_link_naming_a_user_before_the_host_is_refused() {
        for url in [
            "https://bank.example@evil.example/",
            "https://user:pass@example.com/",
            "http://a@b.example",
        ] {
            let got = read_opened([url]);
            assert!(got.open.is_empty(), "{url}");
            assert_eq!(got.refused, 1, "{url}");
        }
        for url in [
            "https://example.com/@user",
            "https://example.com/?to=a@b.c",
            "https://example.com/#a@b",
        ] {
            assert_eq!(read_opened([url]).open, vec![url.to_owned()], "{url}");
        }
    }

    #[test]
    fn an_over_long_link_is_refused_not_cut() {
        let base = "https://example.com/?q=";
        let fits = format!("{base}{}", "a".repeat(MAX_LINK_BYTES - base.len()));
        let long = format!("{fits}a");
        let got = read_opened([long.as_str(), fits.as_str()]);
        assert_eq!(got.open, vec![fits.clone()]);
        assert_eq!(got.refused, 1);
    }

    #[test]
    fn at_most_max_links_open_at_once() {
        let urls: Vec<String> = (0..MAX_LINKS + 3)
            .map(|i| format!("https://example.com/{i}"))
            .collect();
        let got = read_opened(urls.iter().map(String::as_str));
        assert_eq!(got.open, urls[..MAX_LINKS]);
        assert_eq!(got.refused, 3);
    }

    #[test]
    fn links_that_wait_keep_the_cap() {
        let mut waiting = read_opened(["https://example.com/0"]);
        let urls: Vec<String> = (1..=MAX_LINKS)
            .map(|i| format!("https://example.com/{i}"))
            .collect();
        waiting.extend(read_opened(urls.iter().map(String::as_str)));
        assert_eq!(waiting.open.len(), MAX_LINKS);
        assert_eq!(waiting.open[0], "https://example.com/0");
        assert_eq!(waiting.refused, 1);
    }

    #[test]
    fn the_notice_counts_what_was_not_opened() {
        assert_eq!(refused_notice(0), None);
        assert_eq!(
            refused_notice(1).as_deref(),
            Some(
                "ro did not open a link: it was too long, hid its real site, or too many came at once."
            )
        );
        assert_eq!(
            refused_notice(3).as_deref(),
            Some(
                "ro did not open 3 links: they were too long, hid their real site, or too many came at once."
            )
        );
    }

    #[test]
    fn an_opened_link_resolves_as_a_typed_address() {
        use crate::contract::SearchEngine;
        use crate::input::resolve;
        // The tab loads what the address field would load for the same text.
        for url in ["https://example.com/a?b=1", "HTTP://Example.COM/"] {
            let links = read_opened([url]);
            assert_eq!(links.open, vec![url.to_owned()]);
            let loaded = resolve(&links.open[0], SearchEngine::Duckduckgo);
            assert!(loaded.starts_with("http"), "{url} -> {loaded}");
        }
        assert_eq!(
            resolve("HTTP://Example.COM/", SearchEngine::Duckduckgo),
            "http://example.com/"
        );
    }
}

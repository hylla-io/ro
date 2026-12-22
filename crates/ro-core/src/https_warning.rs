//! The warning before a page without https, as plain data.
//!
//! With the warning on (an app setting each room can change, and part of
//! strict), a tab's top-level page never opens over plain http by itself.
//! The view stops the navigation before anything is requested ([`stops`]);
//! ro then tries the same address over https once, and where that cannot be
//! tried or does not work, the tab shows ro's notice in place of the page
//! ([`next_step`]). The person goes back, or opens it anyway: that host is
//! then allowed in that room until ro quits. Nothing of it is stored or
//! synced.
//!
//! Addresses on the person's own network never warn ([`exempt_host`]):
//! loopback, private and link-local addresses, single-label names and local
//! suffixes such as `.local` ([`crate::certificates::is_local_host`]), and
//! a tailnet: 100.64.0.0/10, which that covers too, and names under
//! `ts.net`. ro's own sync and applets, and developers' servers, live there.
//! Frames and a page's own loads are WebKit's business (mixed content).

use url::Url;

/// Tailscale's MagicDNS names end in it: `<machine>.<tailnet>.ts.net`.
const TAILNET_SUFFIX: &str = ".ts.net";

/// Whether `host` (as a URL gives it) is on the person's own network or
/// tailnet, where a page without https is never warned about.
pub fn exempt_host(host: &str) -> bool {
    if crate::certificates::is_local_host(host) {
        return true;
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host.strip_suffix(TAILNET_SUFFIX)
        .is_some_and(|name| !name.is_empty() && !name.starts_with('.'))
}

/// Whether a page at `url` would load without https from beyond the
/// person's own network: plain http to a host that is not exempt.
pub fn lacks_https(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str().is_some_and(|host| !exempt_host(host))
}

/// Whether a view stops a navigation to `target` before anything is
/// requested: only with the warning `on`, only the top-level page
/// (`main_frame`), only a page without https, and never at a host the person
/// opened anyway in this room (`allowed`, given the host in lower case). A
/// redirect is judged as any navigation is, so an https page that sends the
/// tab to http stops too.
pub fn stops(target: &str, main_frame: bool, on: bool, allowed: impl Fn(&str) -> bool) -> bool {
    if !on || !main_frame {
        return false;
    }
    let Ok(url) = Url::parse(target) else {
        return false;
    };
    lacks_https(&url)
        && !url
            .host_str()
            .is_some_and(|host| allowed(&host.to_ascii_lowercase()))
}

/// What ro does after a view stopped a page without https.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NextStep {
    /// Opens the same address over https in its place.
    TryHttps(Url),
    /// Shows the notice for the address asked for.
    Warn,
}

/// What follows a stop at `asked`. ro tries https once, as Chrome's HTTPS
/// upgrades do ([`crate::navigation::https_upgrade`]: a public name on the
/// default port). It warns instead when the address cannot be tried (an IP
/// address, another port), when the tab's own try is what led back here
/// (`tried`: a site that sends https to http), or when https already failed
/// for this host since ro started (`failed_before`).
pub fn next_step(asked: &Url, tried: bool, failed_before: bool) -> NextStep {
    if tried || failed_before {
        return NextStep::Warn;
    }
    crate::navigation::https_upgrade(asked).map_or(NextStep::Warn, NextStep::TryHttps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_http_beyond_the_own_network_and_tailnet_lacks_https() {
        for (address, lacks) in [
            ("http://example.com/", true),
            ("http://www.example.co.uk/a?b#c", true),
            ("http://example.com:8080/", true),
            ("http://93.184.216.34/", true),
            ("http://[2001:db8::1]/", true),
            ("http://EXAMPLE.com./", true),
            ("https://example.com/", false),
            ("https://93.184.216.34/", false),
            // Loopback and localhost.
            ("http://localhost:5173/", false),
            ("http://app.localhost/", false),
            ("http://127.0.0.1:8080/", false),
            ("http://[::1]/", false),
            ("http://[::ffff:127.0.0.1]/", false),
            // Private and link-local addresses.
            ("http://10.0.0.1/", false),
            ("http://172.16.4.2/", false),
            ("http://192.168.1.1/", false),
            ("http://169.254.10.10/", false),
            ("http://[fd12:3456::1]/", false),
            ("http://[fe80::1]/", false),
            // Local names.
            ("http://nas.local/", false),
            ("http://NAS.LOCAL./", false),
            ("http://router.lan/", false),
            ("http://intranet/", false),
            ("http://build.internal/", false),
            ("http://printer.home.arpa/", false),
            ("http://site.test/", false),
            ("http://example.local.com/", true),
            // A tailnet: its addresses and its names.
            ("http://100.64.0.1/", false),
            ("http://100.101.102.103:8384/", false),
            ("http://100.127.255.254/", false),
            ("http://100.63.255.255/", true),
            ("http://100.128.0.1/", true),
            ("http://mac.tail1234.ts.net/", false),
            ("http://MAC.tail1234.ts.net./", false),
            ("http://ts.net/", true),
            ("http://ts.net.example.com/", true),
            ("http://notts.net/", true),
            // Not web pages at all.
            ("about:blank", false),
            ("data:text/html,hi", false),
            ("file:///tmp/a.html", false),
            ("ro-applet://notes/", false),
        ] {
            let url = Url::parse(address).unwrap();
            assert_eq!(lacks_https(&url), lacks, "{address}");
        }
    }

    /// A target, whether it is the main frame, whether the warning is on,
    /// the hosts opened anyway, and whether the view stops it.
    type StopCase<'a> = (&'a str, bool, bool, &'a dyn Fn(&str) -> bool, bool);

    #[test]
    fn a_view_stops_only_a_top_level_page_without_https_with_the_warning_on() {
        let none = |_: &str| false;
        let opened = |host: &str| host == "old.example";
        let cases: [StopCase; 14] = [
            ("http://example.com/", true, true, &none, true),
            ("http://example.com/", true, false, &none, false),
            // A frame is WebKit's (mixed content).
            ("http://example.com/", false, true, &none, false),
            ("https://example.com/", true, true, &none, false),
            ("http://127.0.0.1:8000/", true, true, &none, false),
            ("http://nas.local/", true, true, &none, false),
            ("http://mac.tail1234.ts.net/", true, true, &none, false),
            ("http://100.100.100.100/", true, true, &none, false),
            ("http://93.184.216.34/", true, true, &none, true),
            ("http://example.com:8080/x", true, true, &none, true),
            // Opened anyway in this room: the host, any path.
            ("http://old.example/other", true, true, &opened, false),
            ("http://OLD.example/", true, true, &opened, false),
            ("http://new.example/", true, true, &opened, true),
            ("not an address", true, true, &none, false),
        ];
        for (target, main_frame, on, allowed, want) in cases {
            assert_eq!(
                stops(target, main_frame, on, allowed),
                want,
                "{target} main {main_frame} on {on}"
            );
        }
    }

    #[test]
    fn a_stopped_page_is_tried_over_https_once_and_otherwise_warned_about() {
        use NextStep::{TryHttps, Warn};
        let https = |address: &str| TryHttps(Url::parse(address).unwrap());
        // (asked, the tab's try led here, https failed before) -> next
        for (asked, tried, failed_before, want) in [
            (
                "http://example.com/a?b#c",
                false,
                false,
                https("https://example.com/a?b#c"),
            ),
            // A site whose https sends the tab back to http.
            ("http://example.com/a", true, false, Warn),
            // https did not work for this host before.
            ("http://example.com/a", false, true, Warn),
            // Addresses that are never tried over https.
            ("http://93.184.216.34/", false, false, Warn),
            ("http://[2001:db8::1]/", false, false, Warn),
            ("http://example.com:8080/", false, false, Warn),
        ] {
            let url = Url::parse(asked).unwrap();
            assert_eq!(
                next_step(&url, tried, failed_before),
                want,
                "{asked} tried {tried} failed {failed_before}"
            );
        }
    }
}

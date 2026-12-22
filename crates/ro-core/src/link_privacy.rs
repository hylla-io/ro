//! What ro does to keep a page visit from being tied to the person: the
//! Global Privacy Control signal and removing tracking codes from addresses.
//!
//! Tracking codes are query parameters a site, an advertiser or a mailing
//! tool adds to a link only to recognise who clicked it. Removing them
//! changes nothing the page needs. The list is kept short on purpose: a
//! parameter is here only when its one known purpose is tracking, and a name
//! that sites also use for their own work (`ref`, `id`, `source`, `si`) is
//! never on it. This file is the one list: copying, sharing, navigation on
//! Mac, iPhone and iPad, and the map's page keys all ask it, and the frame
//! holds no copy.

use std::time::{Duration, Instant};

/// Every exact parameter name removed, with who sets it. Each one was
/// checked against one question: does any page need it to work? None does:
/// each is read only by the advertiser's or mailer's own measuring script,
/// never by the page it lands on to show anything.
///
/// - `gclid`, `dclid`, `gbraid`, `wbraid`: Google Ads and Campaign Manager
///   auto-tagging (Google Ads Help, "About auto-tagging"; "About gbraid and
///   wbraid"). Conversion tags read them; the landing page does not.
/// - `srsltid`: Google Merchant Center auto-tagging of free listings
///   (Merchant Center Help, "About auto-tagging"). Read by Analytics only.
/// - `fbclid`: Meta click identifier, added by Facebook and Instagram to
///   outbound links (Meta Business Help, "About the fbclid parameter").
/// - `igshid`: Instagram share identifier on shared links. Instagram opens
///   the same post without it.
/// - `msclkid`: Microsoft Advertising auto-tagging (Microsoft Advertising
///   Help, "What is auto-tagging of Click ID?").
/// - `twclid`: X (Twitter) Ads click identifier (X Business, "Click ID").
/// - `ref_src`: X (Twitter) embed and share attribution; the post opens the
///   same without it.
/// - `ttclid`: TikTok Ads click identifier (TikTok Business Help, "About
///   TikTok Click ID").
/// - `li_fat_id`: LinkedIn Ads first-party click identifier (LinkedIn
///   Marketing Help, "Insight Tag first-party cookie").
/// - `yclid`: Yandex Direct click identifier (Yandex Direct Help).
/// - `mc_cid`, `mc_eid`: Mailchimp campaign and subscriber identifiers
///   (Mailchimp Help, "Integrate Mailchimp with Google Analytics"). Mailchimp's
///   own preference and unsubscribe pages use `u`, `id` and `e` instead.
/// - `_hsenc`, `_hsmi`: HubSpot email click tracking (HubSpot Knowledge
///   Base, "Track email links"). HubSpot's preference pages carry their own
///   `d` and `v` parameters.
/// - `__hstc`, `__hssc`, `__hsfp`: HubSpot's visitor, session and browser
///   cookies copied into links for cross-domain analytics (Brave issue
///   9019). `hsCtaTracking`: HubSpot call-to-action click tracking, written
///   in that case by HubSpot.
/// - `__s`: Drip subscriber identifier on email links.
/// - `_openstat`: Yandex Openstat campaign marking.
/// - `oly_anon_id`, `oly_enc_id`: Omeda anonymous and known customer
///   identifiers on email links.
/// - `vero_id`, `vero_conv`: Vero email subscriber and conversion tracking.
/// - `wickedid`: Wicked Reports e-commerce click attribution.
/// - `rb_clickid`: a click identifier of unknown owner, read by no page.
/// - `s_cid`: Adobe Analytics (SiteCatalyst) campaign tracking code, read
///   only by Adobe's own measuring script.
/// - `ml_subscriber`, `ml_subscriber_hash`: MailerLite subscriber
///   identifiers on email links.
///
/// The names after `_hsmi` are the PrivacyTests.org tracking query
/// parameters (live/results.js), each with a Brave issue. Brave strips every
/// one of them on every site (brave/adblock-lists,
/// brave-lists/query-filter.json). Firefox's own list (remote settings
/// collection `query-stripping`) has all of them but `vero_conv`,
/// `rb_clickid`, `s_cid` and the two MailerLite names.
///
/// Not on the list, because a page needs it: any name sites use for their
/// own work (`ref`, `id`, `source`, `si`). `mkt_tok` is in
/// [`CONDITIONAL_TRACKING_PARAMETERS`] instead: it is removed only from an
/// address that is not an unsubscribe page.
///
/// Names compare exactly, case and all, as each owner writes them.
pub const TRACKING_PARAMETERS: &[(&str, &str)] = &[
    ("gclid", "Google Ads click identifier"),
    (
        "dclid",
        "Google Campaign Manager and Display & Video 360 click identifier",
    ),
    (
        "gbraid",
        "Google Ads click identifier for iOS app-to-web campaigns",
    ),
    (
        "wbraid",
        "Google Ads click identifier for iOS web-to-app campaigns",
    ),
    ("srsltid", "Google Merchant Center auto-tagging identifier"),
    ("fbclid", "Meta (Facebook and Instagram) click identifier"),
    ("igshid", "Instagram share identifier"),
    ("msclkid", "Microsoft Advertising click identifier"),
    ("twclid", "X (Twitter) Ads click identifier"),
    ("ref_src", "X (Twitter) embed and share attribution"),
    ("ttclid", "TikTok Ads click identifier"),
    ("li_fat_id", "LinkedIn Ads first-party tracking identifier"),
    ("yclid", "Yandex Direct click identifier"),
    ("mc_cid", "Mailchimp campaign identifier"),
    ("mc_eid", "Mailchimp subscriber identifier"),
    ("_hsenc", "HubSpot email tracking"),
    ("_hsmi", "HubSpot email tracking"),
    ("__hstc", "HubSpot cross-domain visitor tracking"),
    ("__hssc", "HubSpot cross-domain session tracking"),
    ("__hsfp", "HubSpot cross-domain browser fingerprint"),
    ("hsCtaTracking", "HubSpot call-to-action click tracking"),
    ("__s", "Drip email subscriber identifier"),
    ("_openstat", "Yandex Openstat campaign tracking"),
    ("oly_anon_id", "Omeda anonymous customer identifier"),
    ("oly_enc_id", "Omeda known customer identifier"),
    ("vero_id", "Vero email subscriber identifier"),
    ("vero_conv", "Vero email conversion tracking"),
    ("wickedid", "Wicked Reports click attribution"),
    ("rb_clickid", "Click identifier of unknown owner"),
    ("s_cid", "Adobe Analytics campaign tracking code"),
    ("ml_subscriber", "MailerLite subscriber identifier"),
    ("ml_subscriber_hash", "MailerLite subscriber identifier"),
];

/// Names removed only when the whole address holds none of the words that
/// mark a page that needs them. Scoped as Brave scopes them
/// (brave-core, components/query_filter/browser/utils.cc,
/// `kConditionalQueryStringTrackers`): the words compare exactly, case and
/// all, anywhere in the address.
///
/// - `mkt_tok`: Adobe Marketo email click token. Marketo's unsubscribe page
///   and its email web view read it to know who you are, so an address with
///   `unsubscribe`, `Unsubscribe` or `emailWebview` keeps it.
pub const CONDITIONAL_TRACKING_PARAMETERS: &[(&str, &str, &[&str])] = &[(
    "mkt_tok",
    "Adobe Marketo email click token",
    &["unsubscribe", "Unsubscribe", "emailWebview"],
)];

/// Name prefixes removed: Google Analytics campaign parameters
/// (`utm_source`, `utm_medium`, `utm_campaign`, `utm_term`,
/// `utm_content`, `utm_id` and the rest of the `utm_` family; Google
/// Analytics Help, "URL builders: collect campaign data"). Only analytics
/// reads them; a page works the same without them.
pub const TRACKING_PREFIXES: &[&str] = &["utm_"];

/// Longest address a navigation's cleaner reads; a longer one is left as it
/// is. It runs inside each navigation's policy decision, so its work there
/// stays small.
pub const MAX_CLEANED_URL_BYTES: usize = 8 * 1024;

/// Longest address a copied or shared link is cleaned up to: the longest
/// address ro opens at all (`crate::navigation::MAX_URL_BYTES`). Copying is
/// one command of the person's, not part of a navigation, and the cleaner's
/// work is one pass over the address. A longer address is no page ro can
/// show and is copied as it is.
pub const MAX_COPIED_URL_BYTES: usize = crate::navigation::MAX_URL_BYTES;

/// Whether `name`, already decoded, is a tracking code on any address.
/// Exact and case-sensitive. A name of [`CONDITIONAL_TRACKING_PARAMETERS`]
/// is not: whether it goes depends on the address.
pub fn is_tracking_parameter(name: &str) -> bool {
    TRACKING_PARAMETERS.iter().any(|(known, _)| *known == name)
        || TRACKING_PREFIXES
            .iter()
            .any(|prefix| name.len() > prefix.len() && name.starts_with(prefix))
}

/// [`is_tracking_parameter`] with the case of letters ignored, for a caller
/// that folds case itself, such as a page's identity in the map.
pub fn is_tracking_parameter_in_any_case(name: &str) -> bool {
    TRACKING_PARAMETERS
        .iter()
        .any(|(known, _)| known.eq_ignore_ascii_case(name))
        || TRACKING_PREFIXES.iter().any(|prefix| {
            name.len() > prefix.len()
                && name
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
}

/// Whether `name`, already decoded, is a tracking code on the address
/// `url`: one of [`is_tracking_parameter`], or a name of
/// [`CONDITIONAL_TRACKING_PARAMETERS`] while `url` has none of its words.
fn is_tracking_parameter_on(name: &str, url: &str) -> bool {
    is_tracking_parameter(name)
        || CONDITIONAL_TRACKING_PARAMETERS
            .iter()
            .any(|(known, _, keep_when)| {
                *known == name && !keep_when.iter().any(|word| url.contains(word))
            })
}

/// The person's page privacy choices. The signal and the fraudulent-website
/// warning are on unless turned off; removing tracking codes is off unless
/// turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePrivacy {
    /// Pages are sent the Global Privacy Control signal (`Sec-GPC: 1` and
    /// `navigator.globalPrivacyControl`).
    pub global_privacy_control: bool,
    /// Tracking codes are removed from addresses opened from another site.
    /// Off until the person turns it on: its cancel-and-reopen path has not
    /// yet been proven in a running app.
    pub remove_tracking_codes: bool,
    /// Apple's web engine warns before a site known for scams or malware
    /// (`WKPreferences.fraudulentWebsiteWarningEnabled`, Apple's default).
    /// On unless turned off. Read where a Mac page view is made.
    pub fraud_warnings: bool,
}

impl Default for PagePrivacy {
    fn default() -> Self {
        Self {
            global_privacy_control: true,
            remove_tracking_codes: false,
            fraud_warnings: true,
        }
    }
}

/// The preference key of the Global Privacy Control choice.
pub const GLOBAL_PRIVACY_CONTROL_KEY: &str = "privacy.global-privacy-control";
/// The preference key of the tracking-code choice.
pub const REMOVE_TRACKING_CODES_KEY: &str = "privacy.remove-tracking-codes";
/// The preference key of the fraudulent-website warning.
pub const FRAUD_WARNINGS_KEY: &str = "privacy.fraudulent-website-warning";

impl PagePrivacy {
    /// Reads both stored values. Only an explicit `"false"` turns the signal
    /// off, and only an explicit `"true"` turns code removal on, so a missing
    /// or malformed value keeps each at its default.
    pub fn from_settings(gpc: Option<&str>, tracking: Option<&str>) -> Self {
        Self {
            global_privacy_control: gpc != Some("false"),
            remove_tracking_codes: tracking == Some("true"),
            fraud_warnings: true,
        }
    }

    /// With the stored fraudulent-website warning: only an explicit
    /// `"false"` turns it off.
    pub fn with_fraud_warnings(self, stored: Option<&str>) -> Self {
        Self {
            fraud_warnings: stored != Some("false"),
            ..self
        }
    }

    /// Applies one validated preference; returns whether it was one of these.
    pub fn apply(&mut self, key: &str, value: &str) -> bool {
        match key {
            GLOBAL_PRIVACY_CONTROL_KEY => self.global_privacy_control = value != "false",
            REMOVE_TRACKING_CODES_KEY => self.remove_tracking_codes = value == "true",
            FRAUD_WARNINGS_KEY => self.fraud_warnings = value != "false",
            _ => return false,
        }
        true
    }
}

/// `url` without its tracking codes, or `None` when it has none, is not an
/// http(s) address, is too long, or its query has a `;` (some servers
/// separate pairs with it, so what a pair is there is theirs to say). Everything else is kept byte for byte:
/// the other parameters, their order, their encoding, empty pairs and the
/// fragment. A parameter's name is decoded before it is compared, as the
/// server reading it would.
pub fn strip_tracking_parameters(url: &str) -> Option<String> {
    strip_within(url, MAX_CLEANED_URL_BYTES)
}

/// [`strip_tracking_parameters`] for a link the person copies or shares:
/// the same rule, read up to [`MAX_COPIED_URL_BYTES`].
pub fn clean_copied_link(url: &str) -> Option<String> {
    strip_within(url, MAX_COPIED_URL_BYTES)
}

fn strip_within(url: &str, limit: usize) -> Option<String> {
    if url.len() > limit || !web_scheme(url) {
        return None;
    }
    let (before_fragment, fragment) = match url.find('#') {
        Some(index) => (&url[..index], &url[index..]),
        None => (url, ""),
    };
    let (base, query) = before_fragment.split_once('?')?;
    if query.contains(';') {
        return None;
    }
    let mut removed = false;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let tracking = tracking_pair(pair, url);
            removed |= tracking;
            !tracking
        })
        .collect();
    if !removed {
        return None;
    }
    let mut cleaned = String::with_capacity(url.len());
    cleaned.push_str(base);
    if kept.iter().any(|pair| !pair.is_empty()) {
        cleaned.push('?');
        cleaned.push_str(&kept.join("&"));
    }
    cleaned.push_str(fragment);
    Some(cleaned)
}

fn web_scheme(url: &str) -> bool {
    let lower = |prefix: &str| {
        url.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    lower("http://") || lower("https://")
}

fn tracking_pair(pair: &str, url: &str) -> bool {
    let name = pair.split_once('=').map_or(pair, |(name, _)| name);
    if name.is_empty() {
        return false;
    }
    url::form_urlencoded::parse(name.as_bytes())
        .next()
        .is_some_and(|(decoded, _)| is_tracking_parameter_on(&decoded, url))
}

/// A host's site: its registrable domain by the public suffix list (whose
/// default rule makes an unlisted last label a suffix), else the host itself
/// (an IP address, `localhost`, a one-label intranet name). Lower case, in
/// its ASCII form, without a final dot.
pub fn site_of_host(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return None;
    }
    // Parsing gives the ASCII (punycode) form of a Unicode name.
    let parsed = url::Url::parse(&format!("http://{host}/")).ok()?;
    let ascii = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if ascii.is_empty() {
        return None;
    }
    if !matches!(parsed.host(), Some(url::Host::Domain(_))) {
        return Some(ascii);
    }
    let site = psl::domain(ascii.as_bytes()).and_then(|domain| {
        std::str::from_utf8(domain.as_bytes())
            .ok()
            .map(str::to_owned)
    });
    Some(site.unwrap_or(ascii))
}

/// The address a top-level navigation should go to instead, without its
/// tracking codes, or `None` to let it go as it is. `source` is the
/// scheme and host of the page that started it, when the engine names one.
///
/// Only a move to another site is cleaned: a page's links within its own
/// site keep everything. A navigation no web page started (an address the
/// person typed, a link from another app) is not same-site, so it is
/// cleaned too. The caller decides the rest: main frame only, `GET` only,
/// never a reload or a step through history.
pub fn cleaned_navigation(target: &str, source: Option<(&str, &str)>) -> Option<String> {
    let cleaned = strip_tracking_parameters(target)?;
    let target_site = url::Url::parse(target)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .and_then(|url| url.host_str().and_then(site_of_host))?;
    if let Some((scheme, host)) = source {
        let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
        if web && site_of_host(host).as_deref() == Some(target_site.as_str()) {
            return None;
        }
    }
    Some(cleaned)
}

/// An address as the URL standard writes it, so the shell's form of an
/// address and the engine's compare equal; the text itself when it does not
/// parse.
fn comparable(url: &str) -> String {
    url::Url::parse(url).map_or_else(|_| url.to_owned(), String::from)
}

/// How a top-level navigation started, as the engine names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationKind {
    /// The person activated a link.
    Link,
    /// Anything else the engine does not name: a redirect, an address the
    /// person typed, a page's script setting its location.
    Other,
    FormSubmitted,
    FormResubmitted,
    BackForward,
    Reload,
}

/// What the engine says about one navigation before it starts.
#[derive(Clone, Copy, Debug)]
pub struct NavigationFacts<'a> {
    pub target: &'a str,
    /// The scheme and host of the frame that started it, when named.
    pub source: Option<(&'a str, &'a str)>,
    /// `Some(true)`: the main frame; `Some(false)`: a frame inside the
    /// page; `None`: a new window, judged where it opens.
    pub main_frame: Option<bool>,
    pub is_get: bool,
    pub kind: NavigationKind,
}

/// One view's tracking-code state: the replacements it made lately, an
/// address it must let through once, and whether its first request is a
/// popup's own.
///
/// A site that puts codes back on the clean address, or bounces between
/// addresses, cannot make a loop: at most [`Self::MAX_REPLACEMENTS`] in any
/// [`Self::WINDOW`]; past that, navigations go through untouched until the
/// window has room again. Below the cap every navigation is cleaned, so a
/// second click on the same link keeps no codes.
#[derive(Debug, Default)]
pub struct TrackingCodeState {
    replaced_at: std::collections::VecDeque<Instant>,
    pass: Option<String>,
    keep_first_request: bool,
}

impl TrackingCodeState {
    pub const MAX_REPLACEMENTS: usize = 3;
    pub const WINDOW: Duration = Duration::from_secs(10);

    /// A view opened by a page as a new window: its first request is the
    /// opener's own (with its referrer, opener and any body) and is never
    /// replaced; only what it does after is.
    pub fn for_popup() -> Self {
        Self {
            keep_first_request: true,
            ..Self::default()
        }
    }

    /// The next navigation to exactly `url` goes through untouched, once:
    /// the browser opens a stopped address as it was when it will not open
    /// the clean one.
    pub fn let_through_once(&mut self, url: &str) {
        self.pass = Some(comparable(url));
    }

    /// The address to open instead of this navigation, or `None` to let it
    /// go as it is. A replacement is counted against the cap.
    ///
    /// Only a main-frame `GET` the person's link or an unnamed cause
    /// started, while the choice is on and protection is not paused for the
    /// target site (`paused` is asked only then), to another site
    /// ([`cleaned_navigation`]). Never a form, a reload, a step through
    /// history, a frame or a new window.
    pub fn replacement(
        &mut self,
        facts: &NavigationFacts<'_>,
        enabled: bool,
        paused: impl FnOnce() -> bool,
        now: Instant,
    ) -> Option<String> {
        if facts.main_frame != Some(true) {
            return None;
        }
        if std::mem::take(&mut self.keep_first_request) {
            return None;
        }
        if self
            .pass
            .as_ref()
            .is_some_and(|pass| *pass == comparable(facts.target))
        {
            self.pass = None;
            return None;
        }
        if !enabled
            || !facts.is_get
            || !matches!(facts.kind, NavigationKind::Link | NavigationKind::Other)
        {
            return None;
        }
        let clean = cleaned_navigation(facts.target, facts.source)?;
        if paused() {
            return None;
        }
        while self
            .replaced_at
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= Self::WINDOW)
        {
            self.replaced_at.pop_front();
        }
        if self.replaced_at.len() >= Self::MAX_REPLACEMENTS {
            return None;
        }
        self.replaced_at.push_back(now);
        Some(clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraud_warnings_are_on_unless_turned_off() {
        // (case, stored value, warnings on)
        let cases = [
            ("never stored", None, true),
            ("stored on", Some("true"), true),
            ("stored off", Some("false"), false),
            ("not a yes or no", Some("off"), true),
        ];
        for (case, stored, on) in cases {
            let privacy = PagePrivacy::from_settings(None, None).with_fraud_warnings(stored);
            assert_eq!(privacy.fraud_warnings, on, "{case}");
        }
        assert!(PagePrivacy::default().fraud_warnings);
        let mut privacy = PagePrivacy::default();
        assert!(privacy.apply(FRAUD_WARNINGS_KEY, "false"));
        assert!(!privacy.fraud_warnings);
        assert!(privacy.global_privacy_control);
        assert!(privacy.apply(FRAUD_WARNINGS_KEY, "true"));
        assert!(privacy.fraud_warnings);
    }

    #[test]
    fn the_list_is_exact_documented_and_has_no_generic_names() {
        let mut seen = std::collections::BTreeSet::new();
        let conditional = CONDITIONAL_TRACKING_PARAMETERS
            .iter()
            .map(|(name, source, _)| (name, source));
        for (name, source) in TRACKING_PARAMETERS
            .iter()
            .map(|(n, s)| (n, s))
            .chain(conditional)
        {
            assert!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "{name}"
            );
            assert!(!source.is_empty(), "{name}");
            assert!(seen.insert(name.to_ascii_lowercase()), "{name} twice");
        }
        for (name, _, keep_when) in CONDITIONAL_TRACKING_PARAMETERS {
            assert!(!keep_when.is_empty(), "{name}");
            assert!(!is_tracking_parameter(name), "{name}");
        }
        for generic in [
            "ref",
            "id",
            "source",
            "si",
            "s",
            "q",
            "page",
            "utm",
            "utm_",
            "gclid_",
            "mkt_tok",
            "_s",
            "__",
            "cid",
            "hs",
            "subscriber",
            "ml",
            "vero",
            "oly_id",
        ] {
            assert!(!is_tracking_parameter(generic), "{generic}");
            assert!(!is_tracking_parameter_in_any_case(generic), "{generic}");
        }
        assert!(is_tracking_parameter("utm_source"));
        assert!(is_tracking_parameter("utm_anything"));
    }

    /// (address, cleaned address or None when it must stay as it is)
    const CASES: &[(&str, Option<&str>)] = &[
        (
            "https://shop.example/p?utm_source=news",
            Some("https://shop.example/p"),
        ),
        (
            "https://shop.example/p?id=7&utm_source=news&utm_medium=mail",
            Some("https://shop.example/p?id=7"),
        ),
        (
            "https://shop.example/p?gclid=abc&b=2&a=1",
            Some("https://shop.example/p?b=2&a=1"),
        ),
        (
            "https://shop.example/p?fbclid=x#reviews",
            Some("https://shop.example/p#reviews"),
        ),
        (
            "https://shop.example/p?a=1&msclkid=x&b=2#top",
            Some("https://shop.example/p?a=1&b=2#top"),
        ),
        (
            "https://shop.example/?q=caf%C3%A9&utm_campaign=x",
            Some("https://shop.example/?q=caf%C3%A9"),
        ),
        (
            "https://shop.example/?q=a+b%26c&gclid=1",
            Some("https://shop.example/?q=a+b%26c"),
        ),
        (
            "https://shop.example/?utm_source=a&utm_source=b&x=1",
            Some("https://shop.example/?x=1"),
        ),
        (
            "https://shop.example/?utm_source=&x=",
            Some("https://shop.example/?x="),
        ),
        (
            "https://shop.example/?utm_source",
            Some("https://shop.example/"),
        ),
        (
            "https://shop.example/?&utm_source=x&b=1",
            Some("https://shop.example/?&b=1"),
        ),
        (
            "https://shop.example/?utm%5Fsource=x&b=1",
            Some("https://shop.example/?b=1"),
        ),
        (
            "HTTPS://shop.example/?gclid=1",
            Some("HTTPS://shop.example/"),
        ),
        (
            "http://shop.example/?mc_eid=1&mc_cid=2",
            Some("http://shop.example/"),
        ),
        (
            "https://xn--caf-dma.example/?utm_term=x&k=v",
            Some("https://xn--caf-dma.example/?k=v"),
        ),
        ("https://shop.example/p#frag?utm_source=x", None),
        // A query that separates its pairs with ";" is left alone: what a
        // pair is there is the server's to say.
        ("https://shop.example/?utm_source=x;lang=sv", None),
        ("https://shop.example/?a=1;b=2&utm_source=x", None),
        ("https://shop.example/?q=a;b&gclid=1", None),
        // A ";" outside the query is not a separator of it.
        (
            "https://shop.example/p;v=1?utm_source=x",
            Some("https://shop.example/p;v=1"),
        ),
        (
            "https://shop.example/p?utm_source=x#a;b",
            Some("https://shop.example/p#a;b"),
        ),
        // Marketo's token also opens its unsubscribe page and its email web
        // view; there it is kept, as Brave keeps it. Elsewhere it goes.
        (
            "https://shop.example/UnsubscribePage.html?mkt_unsubscribe=1&mkt_tok=abc",
            None,
        ),
        (
            "https://go.shop.example/unsubscribe?mkt_tok=abc&utm_source=x",
            Some("https://go.shop.example/unsubscribe?mkt_tok=abc"),
        ),
        ("https://go.shop.example/emailWebview?mkt_tok=abc", None),
        (
            "https://shop.example/p?mkt_tok=abc&id=7",
            Some("https://shop.example/p?id=7"),
        ),
        ("https://shop.example/p?id=7&mkt_tok=abc#unsubscribe", None),
        // The words compare exactly, as Brave compares them.
        (
            "https://shop.example/UNSUBSCRIBE?mkt_tok=abc",
            Some("https://shop.example/UNSUBSCRIBE"),
        ),
        // The PrivacyTests.org names, each beside a parameter that stays.
        (
            "https://shop.example/p?__hstc=1&k=v&__hssc=2&__hsfp=3&hsCtaTracking=4",
            Some("https://shop.example/p?k=v"),
        ),
        (
            "https://shop.example/p?__s=1&_openstat=2&s=keep",
            Some("https://shop.example/p?s=keep"),
        ),
        (
            "https://shop.example/p?oly_anon_id=1&oly_enc_id=2&vero_id=3&vero_conv=4#top",
            Some("https://shop.example/p#top"),
        ),
        (
            "https://shop.example/p?wickedid=1&rb_clickid=2&s_cid=3&cid=keep",
            Some("https://shop.example/p?cid=keep"),
        ),
        (
            "https://shop.example/p?ml_subscriber=1&ml_subscriber_hash=2&ml=keep",
            Some("https://shop.example/p?ml=keep"),
        ),
        // A name with no value goes too, and an encoded name is read decoded.
        (
            "https://shop.example/p?__hstc&k=v&hs%43taTracking=1",
            Some("https://shop.example/p?k=v"),
        ),
        // Names compare in their owner's case; another case stays.
        (
            "https://shop.example/p?hsctatracking=1&HSCTATRACKING=2&S_CID=3&_S=4",
            None,
        ),
        // Names that only look alike stay.
        (
            "https://shop.example/p?__s2=1&_s=2&___s=3&__hstc_x=4&s_cid2=5&ml_subscriber_id=6",
            None,
        ),
        (
            "https://shop.example/p?ref=home&id=4&source=nav&si=abc",
            None,
        ),
        ("https://shop.example/p?utm=1&utm_=2&xutm_source=3", None),
        ("https://shop.example/p?GCLID=1&Fbclid=2", None),
        (
            "https://shop.example/p?gclid_extra=1&my_fbclid=2&fbclid2=3",
            None,
        ),
        ("https://shop.example/p?q=utm_source%3Dx", None),
        (
            "https://shop.example/p?redirect=https%3A%2F%2Fa.example%2F%3Futm_source%3Dx",
            None,
        ),
        ("https://shop.example/p", None),
        ("https://shop.example/p?", None),
        ("ftp://shop.example/p?utm_source=x", None),
        ("mailto:a@shop.example?utm_source=x", None),
        ("javascript:void(0)?utm_source=x", None),
        ("data:text/html,?utm_source=x", None),
        ("about:blank?utm_source=x", None),
    ];

    #[test]
    fn tracking_codes_are_removed_and_everything_else_is_kept_byte_for_byte() {
        for (url, expected) in CASES {
            assert_eq!(
                strip_tracking_parameters(url).as_deref(),
                *expected,
                "{url}"
            );
        }
    }

    /// The 23 names PrivacyTests.org puts on one cross-site link
    /// (live/results.js, `TRACKING_QUERY_PARAMETERS`). Each must go, and
    /// its control parameter must stay.
    const PRIVACY_TESTS_NAMES: [&str; 23] = [
        "fbclid",
        "gclid",
        "msclkid",
        "mc_eid",
        "dclid",
        "oly_anon_id",
        "oly_enc_id",
        "_openstat",
        "vero_conv",
        "vero_id",
        "wickedid",
        "yclid",
        "__s",
        "rb_clickid",
        "s_cid",
        "ml_subscriber",
        "ml_subscriber_hash",
        "_hsenc",
        "__hssc",
        "__hstc",
        "__hsfp",
        "hsCtaTracking",
        "mkt_tok",
    ];

    #[test]
    fn every_privacytests_org_tracking_name_is_removed_and_its_control_stays() {
        let base = "https://test-pages.privacytests.org/query.html";
        let mut url = format!("{base}?controlParam=controlValue");
        for name in PRIVACY_TESTS_NAMES {
            url.push_str(&format!("&{name}=8167342"));
            let one = format!("{base}?controlParam=controlValue&{name}=8167342");
            assert_eq!(
                strip_tracking_parameters(&one).as_deref(),
                Some(format!("{base}?controlParam=controlValue").as_str()),
                "{name}"
            );
        }
        assert_eq!(
            strip_tracking_parameters(&url),
            Some(format!("{base}?controlParam=controlValue"))
        );
        assert_eq!(
            cleaned_navigation(&url, Some(("https", "test-pages.privacytests2.org"))),
            Some(format!("{base}?controlParam=controlValue"))
        );
    }

    #[test]
    fn the_map_reads_the_same_list_with_case_folded() {
        for (name, _) in TRACKING_PARAMETERS {
            assert!(is_tracking_parameter(name), "{name}");
            assert!(is_tracking_parameter_in_any_case(name), "{name}");
            assert!(
                is_tracking_parameter_in_any_case(&name.to_ascii_uppercase()),
                "{name}"
            );
            assert!(
                is_tracking_parameter_in_any_case(&name.to_ascii_lowercase()),
                "{name}"
            );
        }
        assert!(is_tracking_parameter_in_any_case("UTM_Source"));
        assert!(!is_tracking_parameter("UTM_Source"));
        assert!(!is_tracking_parameter("hsctatracking"));
        assert!(!is_tracking_parameter_in_any_case("UTM_"));
    }

    #[test]
    fn an_overlong_address_is_left_alone() {
        let url = format!(
            "https://a.example/?x={}&utm_source=1",
            "a".repeat(MAX_CLEANED_URL_BYTES)
        );
        assert_eq!(strip_tracking_parameters(&url), None);
    }

    #[test]
    fn a_long_copied_link_is_cleaned_up_to_the_longest_address_ro_opens() {
        let long =
            |filler: usize| format!("https://a.example/?x={}&utm_source=1", "a".repeat(filler));
        let clean = |filler: usize| format!("https://a.example/?x={}", "a".repeat(filler));
        // Past the navigation's limit, a copied link still loses its codes.
        let url = long(MAX_CLEANED_URL_BYTES);
        assert_eq!(strip_tracking_parameters(&url), None);
        assert_eq!(clean_copied_link(&url), Some(clean(MAX_CLEANED_URL_BYTES)));
        // Up to the last byte ro opens ...
        let filler = MAX_COPIED_URL_BYTES - long(0).len();
        assert_eq!(long(filler).len(), MAX_COPIED_URL_BYTES);
        assert_eq!(clean_copied_link(&long(filler)), Some(clean(filler)));
        // ... and past it, as it is: no page ro shows has such an address.
        assert_eq!(clean_copied_link(&long(filler + 1)), None);
        // The same rule otherwise.
        for (url, expected) in CASES {
            assert_eq!(clean_copied_link(url).as_deref(), *expected, "{url}");
        }
    }

    #[test]
    fn only_a_move_to_another_site_is_cleaned() {
        let target = "https://shop.example/p?utm_source=news&k=v";
        let clean = Some("https://shop.example/p?k=v");
        type Source<'a> = Option<(&'a str, &'a str)>;
        // (source scheme and host, expected)
        let cases: &[(Source, Option<&str>)] = &[
            (Some(("https", "news.example")), clean),
            (Some(("https", "shop.example")), None),
            (Some(("https", "www.shop.example")), None),
            (Some(("http", "blog.shop.example")), None),
            (Some(("https", "SHOP.EXAMPLE.")), None),
            (Some(("https", "shop.example.evil.example")), clean),
            (Some(("https", "example")), clean),
            (Some(("about", "")), clean),
            (Some(("https", "")), clean),
            (Some(("file", "shop.example")), clean),
            (None, clean),
        ];
        for (source, expected) in cases {
            assert_eq!(
                cleaned_navigation(target, *source).as_deref(),
                *expected,
                "{source:?}"
            );
        }
    }

    #[test]
    fn sites_follow_the_public_suffix_list_and_idn_hosts_compare_in_ascii() {
        assert_eq!(
            site_of_host("a.b.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(
            site_of_host("café.example").as_deref(),
            Some("xn--caf-dma.example")
        );
        assert_eq!(site_of_host("127.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(site_of_host("[::1]").as_deref(), Some("[::1]"));
        assert_ne!(site_of_host("10.0.0.1"), site_of_host("10.0.0.2"));
        assert_eq!(
            site_of_host("www.shop.example").as_deref(),
            Some("shop.example")
        );
        assert_eq!(site_of_host("localhost").as_deref(), Some("localhost"));
        assert_eq!(site_of_host(""), None);
        // Two people's pages on a shared host are two sites.
        assert_ne!(
            site_of_host("alice.github.io"),
            site_of_host("bob.github.io")
        );
        let target = "https://xn--caf-dma.example/?utm_source=x";
        assert_eq!(
            cleaned_navigation(target, Some(("https", "www.café.example"))),
            None
        );
    }

    #[test]
    fn a_same_site_move_or_a_non_web_target_is_never_cleaned() {
        assert_eq!(
            cleaned_navigation("https://a.example/?k=v", Some(("https", "b.example"))),
            None
        );
        assert_eq!(
            cleaned_navigation("ftp://a.example/?utm_source=x", None),
            None
        );
    }

    fn facts(
        target: &str,
        main_frame: Option<bool>,
        is_get: bool,
        kind: NavigationKind,
    ) -> NavigationFacts<'_> {
        NavigationFacts {
            target,
            source: Some(("https", "news.example")),
            main_frame,
            is_get,
            kind,
        }
    }

    #[test]
    fn only_a_main_frame_get_link_or_other_move_is_replaced_while_on_and_not_paused() {
        use NavigationKind::*;
        let target = "https://shop.example/p?utm_source=news&k=v";
        let clean = Some("https://shop.example/p?k=v");
        // (main frame, GET, kind, on, paused, expected)
        type Case<'a> = (
            Option<bool>,
            bool,
            NavigationKind,
            bool,
            bool,
            Option<&'a str>,
        );
        let cases: &[Case] = &[
            (Some(true), true, Link, true, false, clean),
            (Some(true), true, Other, true, false, clean),
            (Some(true), true, Link, false, false, None),
            (Some(true), true, Link, true, true, None),
            (Some(true), false, Link, true, false, None),
            (Some(true), false, Other, true, false, None),
            (Some(false), true, Link, true, false, None),
            (None, true, Link, true, false, None),
            (Some(true), true, FormSubmitted, true, false, None),
            (Some(true), true, FormResubmitted, true, false, None),
            (Some(true), true, BackForward, true, false, None),
            (Some(true), true, Reload, true, false, None),
        ];
        for (main_frame, is_get, kind, on, paused, expected) in cases {
            let mut state = TrackingCodeState::default();
            assert_eq!(
                state
                    .replacement(
                        &facts(target, *main_frame, *is_get, *kind),
                        *on,
                        || *paused,
                        Instant::now(),
                    )
                    .as_deref(),
                *expected,
                "{main_frame:?} get={is_get} {kind:?} on={on} paused={paused}"
            );
        }
        // Same-site, or nothing to remove: no replacement, and the pause is
        // not even asked.
        let mut state = TrackingCodeState::default();
        let same_site = NavigationFacts {
            source: Some(("https", "www.shop.example")),
            ..facts(target, Some(true), true, Link)
        };
        let asked = std::cell::Cell::new(false);
        let paused = || {
            asked.set(true);
            false
        };
        assert_eq!(
            state.replacement(&same_site, true, paused, Instant::now()),
            None
        );
        assert!(!asked.get());
    }

    #[test]
    fn a_second_click_within_the_window_is_cleaned_too_until_the_cap() {
        let mut state = TrackingCodeState::default();
        let start = Instant::now();
        let link = "https://shop.example/?utm_source=x";
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let replace = |state: &mut TrackingCodeState, url: &str, seconds: u64| {
            state.replacement(
                &facts(url, Some(true), true, NavigationKind::Link),
                true,
                || false,
                at(seconds),
            )
        };
        assert_eq!(
            replace(&mut state, link, 0).as_deref(),
            Some("https://shop.example/")
        );
        // Back, then the same link again within ten seconds: still cleaned.
        assert_eq!(
            replace(&mut state, link, 2).as_deref(),
            Some("https://shop.example/")
        );
        // A site that keeps adding codes and a changing value.
        assert!(replace(&mut state, "https://shop.example/?utm_source=x&ts=3", 3).is_some());
        // The cap: a fourth within the window goes through untouched.
        assert_eq!(
            replace(&mut state, "https://shop.example/?utm_source=x&ts=4", 4),
            None
        );
        assert_eq!(replace(&mut state, link, 9), None);
        // Room again once the first replacement is ten seconds old.
        assert!(replace(&mut state, link, 10).is_some());
        assert_eq!(replace(&mut state, link, 11), None);
        assert!(replace(&mut state, link, 13).is_some());
    }

    #[test]
    fn an_address_let_through_once_keeps_its_codes_once() {
        let mut state = TrackingCodeState::default();
        let link = "https://shop.example/?utm_source=x";
        let go = |state: &mut TrackingCodeState, url: &str| {
            state.replacement(
                &facts(url, Some(true), true, NavigationKind::Other),
                true,
                || false,
                Instant::now(),
            )
        };
        // The shell's written form of the address counts as the same one.
        state.let_through_once("HTTPS://Shop.Example/?utm_source=x");
        // Another address is not let through by it.
        assert!(go(&mut state, "https://shop.example/?gclid=1").is_some());
        assert_eq!(go(&mut state, link), None);
        assert!(go(&mut state, link).is_some());
        // A frame does not use the pass up.
        state.let_through_once(link);
        assert_eq!(
            state.replacement(
                &facts(link, Some(false), true, NavigationKind::Other),
                true,
                || false,
                Instant::now(),
            ),
            None
        );
        assert_eq!(go(&mut state, link), None);
    }

    #[test]
    fn a_popups_first_request_is_its_openers_and_is_kept() {
        let mut state = TrackingCodeState::for_popup();
        let link = "https://shop.example/?utm_source=x";
        let go = |state: &mut TrackingCodeState| {
            state.replacement(
                &facts(link, Some(true), true, NavigationKind::Other),
                true,
                || false,
                Instant::now(),
            )
        };
        assert_eq!(go(&mut state), None);
        assert!(go(&mut state).is_some());
    }

    #[test]
    fn the_signal_is_on_and_code_removal_off_unless_each_is_set_otherwise() {
        let default = PagePrivacy::default();
        assert!(default.global_privacy_control && !default.remove_tracking_codes);
        // (stored signal, stored code removal, signal on, code removal on)
        let cases: &[(Option<&str>, Option<&str>, bool, bool)] = &[
            (None, None, true, false),
            (Some("off"), Some(""), true, false),
            (Some("true"), Some("yes"), true, false),
            (Some("false"), Some("false"), false, false),
            (Some("false"), Some("true"), false, true),
            (None, Some("true"), true, true),
            (None, Some("TRUE"), true, false),
        ];
        for (gpc, codes, gpc_on, codes_on) in cases {
            assert_eq!(
                PagePrivacy::from_settings(*gpc, *codes),
                PagePrivacy {
                    global_privacy_control: *gpc_on,
                    remove_tracking_codes: *codes_on,
                    fraud_warnings: true,
                },
                "{gpc:?} {codes:?}"
            );
        }
        let mut privacy = PagePrivacy::default();
        assert!(privacy.apply(REMOVE_TRACKING_CODES_KEY, "true"));
        assert!(privacy.remove_tracking_codes && privacy.global_privacy_control);
        assert!(privacy.apply(REMOVE_TRACKING_CODES_KEY, "false"));
        assert!(!privacy.remove_tracking_codes);
        assert!(privacy.apply(GLOBAL_PRIVACY_CONTROL_KEY, "false"));
        assert!(!privacy.global_privacy_control);
        assert!(!privacy.apply("privacy.smartscreen", "false"));
    }
}

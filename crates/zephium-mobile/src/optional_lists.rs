//! Optional rule lists on iPhone and iPad, such as the cookie-banner list,
//! as plain data: when to make one, and which page views carry it.
//!
//! The bundled ad and tracker list is what pages wait for at launch
//! ([`crate::blocker_gate`]). An optional list never joins that wait. It is
//! looked up or compiled only once some page's room turns it on, and only
//! after the launch wait is over with blocking on, so the first launch is
//! never slower for it. No load ever waits for it either: a page that
//! asks before it is ready gets it when it is ready, and later requests of
//! that page are filtered from then on. It is removed from a page whose
//! room turns it off, and from every page while blocking is off. Nothing
//! reloads for it.
//!
//! On iPhone and iPad the list stops network requests only: a consent
//! script it names is not loaded, so the banner that script would draw does
//! not come. A banner the page draws itself stays; hiding it needs cosmetic
//! rules, which only the Mac applies.

/// The cookie-banner list's identifier in WebKit's rule list store, as
/// `zephium-opt-cookie-<digest16>`.
pub const COOKIE_PREFIX: &str = "zephium-opt-cookie-";
/// Every optional list's identifiers start with this.
pub const OPTIONAL_PREFIX: &str = "zephium-opt-";
/// The bundled ad and tracker list's identifiers start with this.
pub const SEED_PREFIX: &str = "zephium-seed-";

/// Where an optional list stands in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    /// Not asked for yet.
    #[default]
    Absent,
    /// Being looked up or compiled.
    Making,
    /// Here: attached to each page whose room turns it on.
    Ready,
    /// Could not be made in this run: pages go on without it.
    Failed,
}

/// The cookie-banner list's state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionalLists {
    cookie: List,
}

impl OptionalLists {
    pub fn cookie(&self) -> List {
        self.cookie
    }

    /// Whether to start making the list now: some page's room wants it,
    /// blocking is on and attached (`blocking_active`, so the launch wait
    /// is over), and nothing made it, or is making it, yet. When this says
    /// yes, the list counts as being made.
    pub fn start(&mut self, blocking_active: bool, any_page_wants: bool) -> bool {
        if blocking_active && any_page_wants && self.cookie == List::Absent {
            self.cookie = List::Making;
            return true;
        }
        false
    }

    /// The list is here.
    pub fn ready(&mut self) {
        self.cookie = List::Ready;
    }

    /// The list cannot be made in this run.
    pub fn failed(&mut self) {
        self.cookie = List::Failed;
    }

    /// Whether a page whose room wants the list or not (`page_wants`)
    /// carries it now.
    pub fn carries(&self, blocking_active: bool, page_wants: bool) -> bool {
        self.cookie == List::Ready && blocking_active && page_wants
    }

    /// What each page view must do: `(id, attach)` for each page whose
    /// list changes; pages already right are left alone. `pages` gives
    /// each page's id, whether its room wants the list, and whether it
    /// carries it now.
    pub fn changes<'a>(
        &self,
        blocking_active: bool,
        pages: impl IntoIterator<Item = (&'a str, bool, bool)>,
    ) -> Vec<(String, bool)> {
        let mut changes: Vec<(String, bool)> = pages
            .into_iter()
            .filter_map(|(id, wants, carries)| {
                let should = self.carries(blocking_active, wants);
                (should != carries).then(|| (id.to_owned(), should))
            })
            .collect();
        changes.sort();
        changes
    }
}

/// The identifier the bundled cookie list is compiled under: its digest's
/// first 16 hex digits, or None when the digest file is not one.
pub fn cookie_identifier(digest_file: &str) -> Option<String> {
    let digest: String = digest_file.trim().chars().take(16).collect();
    (digest.len() == 16 && digest.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("{COOKIE_PREFIX}{digest}"))
}

/// Whether a compiled list in WebKit's store is one of ours an older build
/// left: a bundled list or an optional list under another digest than this
/// build's. Lists of others, and this build's own, stay.
pub fn is_stale(identifier: &str, seed: &str, cookie: Option<&str>) -> bool {
    if identifier.starts_with(SEED_PREFIX) {
        return identifier != seed;
    }
    if identifier.starts_with(COOKIE_PREFIX) {
        return Some(identifier) != cookie;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_made_once_only_after_the_launch_wait_and_only_when_a_page_wants_it() {
        // (state, blocking active, a page wants it) -> start, state after
        for (state, active, wants, start, after) in [
            // The launch wait (blocking not attached yet): never.
            (List::Absent, false, true, false, List::Absent),
            // Nobody wants it: never.
            (List::Absent, true, false, false, List::Absent),
            (List::Absent, true, true, true, List::Making),
            // Once.
            (List::Making, true, true, false, List::Making),
            (List::Ready, true, true, false, List::Ready),
            // A list that failed is not tried again in this run.
            (List::Failed, true, true, false, List::Failed),
        ] {
            let mut lists = OptionalLists { cookie: state };
            assert_eq!(
                lists.start(active, wants),
                start,
                "{state:?} {active} {wants}"
            );
            assert_eq!(lists.cookie(), after, "{state:?} {active} {wants}");
        }
    }

    #[test]
    fn a_page_carries_the_list_only_when_ready_blocking_is_on_and_its_room_wants_it() {
        for (state, active, wants, carries) in [
            (List::Ready, true, true, true),
            (List::Ready, false, true, false),
            (List::Ready, true, false, false),
            (List::Making, true, true, false),
            (List::Absent, true, true, false),
            (List::Failed, true, true, false),
        ] {
            let lists = OptionalLists { cookie: state };
            assert_eq!(
                lists.carries(active, wants),
                carries,
                "{state:?} {active} {wants}"
            );
        }
    }

    #[test]
    fn only_pages_whose_list_changes_are_touched() {
        let mut lists = OptionalLists::default();
        let pages = [("a", true, false), ("b", false, false), ("c", true, false)];
        // Not ready: nothing is attached, and no page waits for it.
        assert!(lists.changes(true, pages).is_empty());
        assert!(lists.start(true, true));
        lists.ready();
        // Ready: attached to the pages that want it.
        assert_eq!(
            lists.changes(true, pages),
            [("a".to_owned(), true), ("c".to_owned(), true)]
        );
        // A room turned it off for "a", and "b" on.
        assert_eq!(
            lists.changes(
                true,
                [("a", false, true), ("b", true, false), ("c", true, true)]
            ),
            [("a".to_owned(), false), ("b".to_owned(), true)]
        );
        // Blocking switched off: every page loses it.
        assert_eq!(
            lists.changes(false, [("a", true, true), ("b", false, false)]),
            [("a".to_owned(), false)]
        );
    }

    #[test]
    fn a_failed_list_leaves_pages_as_they_are() {
        let mut lists = OptionalLists::default();
        assert!(lists.start(true, true));
        lists.failed();
        assert!(lists.changes(true, [("a", true, false)]).is_empty());
        assert!(!lists.start(true, true));
    }

    #[test]
    fn the_identifier_names_the_bundled_digest() {
        for (file, want) in [
            (
                "0123456789abcdef0123456789abcdef\n",
                Some("zephium-opt-cookie-0123456789abcdef"),
            ),
            (
                "0123456789ABCDEF",
                Some("zephium-opt-cookie-0123456789ABCDEF"),
            ),
            ("0123", None),
            ("0123456789abcdeg0000", None),
            ("", None),
        ] {
            assert_eq!(cookie_identifier(file).as_deref(), want, "{file:?}");
        }
    }

    #[test]
    fn only_lists_an_older_build_left_are_stale() {
        let seed = "zephium-seed-1111111111111111";
        let cookie = Some("zephium-opt-cookie-2222222222222222");
        for (identifier, cookie, stale) in [
            ("zephium-seed-1111111111111111", cookie, false),
            ("zephium-seed-0000000000000000", cookie, true),
            ("zephium-opt-cookie-2222222222222222", cookie, false),
            ("zephium-opt-cookie-0000000000000000", cookie, true),
            // A build with no cookie list keeps no old one.
            ("zephium-opt-cookie-2222222222222222", None, true),
            // An optional list of a kind this build does not know stays.
            ("zephium-opt-other-3333333333333333", cookie, false),
            ("someone-else", cookie, false),
        ] {
            assert_eq!(is_stale(identifier, seed, cookie), stale, "{identifier}");
        }
    }
}

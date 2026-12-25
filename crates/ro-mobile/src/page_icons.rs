//! Site icons on iPhone and iPad, held by origin as the Mac holds them.
//!
//! A page view loads a site's icon itself: the app asks the page, from a
//! world of its own, which icon links its document declares, ranks them as
//! the Mac does, and has the page decode the best few into the fixed 32x32
//! RGBA raster (`ro_core::icon`). The chrome receives only that raster
//! and paints it as pixels; it never loads a page's image. Nothing is fetched
//! from any other service, and a private tab's icon is never asked for.
//!
//! A site listed here but never opened on this device (an Essential or kept
//! tab from the Mac, another device's open tab) gets its icon from the Mac
//! instead, at the next exchange: the phone names the origins it lacks
//! ([`wanted_origins`]) and takes the rasters the Mac holds
//! ([`SiteIcons::take_synced`]).

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use ro_core::icon::{self, IconKind};
use serde::{Deserialize, Serialize};

use ro_sync::wire::{SiteIcon, MAX_ICONS_PER_MESSAGE};

use crate::contract::PageIcon;
use crate::library_contract::LibraryState;

/// Sites whose icons are kept, the oldest used going first.
pub const CAPACITY: usize = 200;
/// Addresses a page is asked to decode, best first, before it gives up.
pub const TRIED_ADDRESSES: usize = 3;
/// How long a look for a site's icon may go unanswered (its page moved on
/// before the script answered) before the site may be asked again.
pub const CHECK_PATIENCE: Duration = Duration::from_secs(30);
/// How long after a look that found no icon the site is asked again, so a
/// short failure is not kept until the app restarts.
pub const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
/// Largest icons file read back: every icon at its fixed size, with room.
pub const MAX_ICONS_FILE_BYTES: u64 = (CAPACITY as u64) * 8 * 1024;

/// The origin a page's icon is kept under: what a URL parser serializes,
/// the same in the chrome's `new URL(url).origin`. Web pages only.
pub fn icon_origin(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

/// The addresses to have the page at `page_url` decode, best first, from its
/// report of its icon links. With no usable report, its `/favicon.ico`. A
/// mask icon is a single-colour shape meant to be tinted, never a site's
/// mark; a report made for another document names nothing.
pub fn addresses_to_try(page_url: &str, report: Option<&str>) -> Vec<String> {
    let Ok(page) = url::Url::parse(page_url) else {
        return Vec::new();
    };
    if icon_origin(page_url).is_none() {
        return Vec::new();
    }
    let declared = report
        .and_then(icon::parse_report)
        .filter(|report| same_document(&report.page_url, &page))
        .map(|report| report.candidates)
        .unwrap_or_default();
    icon::rank(&page, &declared)
        .into_iter()
        .filter(|candidate| candidate.kind != IconKind::Mask)
        .map(|candidate| candidate.url)
        .take(TRIED_ADDRESSES)
        .collect()
}

/// The origins of the pages the library lists whose icon this device
/// lacks, best first, at most what one exchange asks for: the current
/// space's Essentials and kept tabs, then the other spaces', then other
/// devices' open tabs. Each origin once.
pub fn wanted_origins(state: &LibraryState, lacks: impl Fn(&str) -> bool) -> Vec<String> {
    let current = state.current_space_id.as_deref();
    let spaces = state
        .spaces
        .iter()
        .filter(|space| Some(space.id.as_str()) == current)
        .chain(
            state
                .spaces
                .iter()
                .filter(|space| Some(space.id.as_str()) != current),
        );
    let kept = spaces.flat_map(|space| space.essentials.iter().chain(&space.pinned));
    let open = state.devices.iter().flat_map(|device| &device.tabs);
    let mut seen = std::collections::HashSet::new();
    kept.map(|item| item.url.as_str())
        .chain(open.map(|tab| tab.url.as_str()))
        .filter_map(icon_origin)
        .filter(|origin| seen.insert(origin.clone()) && lacks(origin))
        .take(MAX_ICONS_PER_MESSAGE)
        .collect()
}

fn same_document(reported: &str, page: &url::Url) -> bool {
    let Ok(mut reported) = url::Url::parse(reported) else {
        return false;
    };
    let mut page = page.clone();
    reported.set_fragment(None);
    page.set_fragment(None);
    reported == page
}

/// The icons kept on disk, oldest used first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedIcons {
    pub icons: Vec<PageIcon>,
}

/// Where the look for one site's icon stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// Asked at this time; no answer yet.
    Asked(Instant),
    /// Found no icon at this time.
    Failed(Instant),
    /// An icon was taken.
    Found,
}

/// The icons this device holds, at most [`CAPACITY`], by origin.
#[derive(Debug, Default)]
pub struct SiteIcons {
    held: HashMap<String, PageIcon>,
    /// Oldest used first.
    order: VecDeque<String>,
    /// Sites looked for since launch, and how that went. A site whose icon
    /// was found is asked again only at the next launch, so a changed icon
    /// is seen then; one that found none is asked again later.
    checked: HashMap<String, Check>,
    /// Icons taken since the last save.
    unsaved: usize,
}

impl SiteIcons {
    /// What a saved file held: only well-formed icons of web origins.
    pub fn restore(saved: SavedIcons) -> Self {
        let mut icons = Self::default();
        for kept in saved.icons {
            let Some(rgba) = icon::decode_rgba32(&kept.rgba) else {
                continue;
            };
            if icon_origin(&kept.origin).as_deref() != Some(kept.origin.as_str()) {
                continue;
            }
            icons.put(kept.origin, &rgba);
        }
        icons.unsaved = 0;
        icons
    }

    /// Whether the site at `origin` needs looking for at `now`; marks it
    /// asked when it does. Not while a look is under way, nor after one
    /// found its icon this launch; again [`CHECK_PATIENCE`] after a look
    /// that never answered, and [`RETRY_AFTER`] after one that found none.
    pub fn begin_check(&mut self, origin: &str, now: Instant) -> bool {
        let due = match self.checked.get(origin) {
            None => true,
            Some(Check::Found) => false,
            Some(Check::Asked(at)) => now.saturating_duration_since(*at) >= CHECK_PATIENCE,
            Some(Check::Failed(at)) => now.saturating_duration_since(*at) >= RETRY_AFTER,
        };
        if due {
            if self.checked.len() >= CAPACITY * 4 {
                self.checked.clear();
            }
            self.checked.insert(origin.to_owned(), Check::Asked(now));
        }
        due
    }

    /// The look for `origin`'s icon ended at `now` without one.
    pub fn check_failed(&mut self, origin: &str, now: Instant) {
        if let Some(check) = self.checked.get_mut(origin) {
            if *check != Check::Found {
                *check = Check::Failed(now);
            }
        }
    }

    /// Takes a raster the page decoded for `origin`. The icon the chrome must
    /// be sent, when it is new or changed; `None` for a malformed raster or
    /// one already held.
    pub fn offer(&mut self, origin: &str, rgba: &[u8]) -> Option<PageIcon> {
        icon::validated_rgba32(rgba)?;
        if icon_origin(origin).as_deref() != Some(origin) {
            return None;
        }
        if let Some(check) = self.checked.get_mut(origin) {
            *check = Check::Found;
        }
        let revision = icon::revision(rgba)?;
        if self
            .held
            .get(origin)
            .is_some_and(|held| held.revision == revision)
        {
            self.touch(origin);
            return None;
        }
        self.put(origin.to_owned(), rgba)
    }

    fn put(&mut self, origin: String, rgba: &[u8]) -> Option<PageIcon> {
        let made = PageIcon {
            origin: origin.clone(),
            revision: icon::revision(rgba)?,
            rgba: icon::encode_rgba32(rgba)?,
        };
        self.order.retain(|held| held != &origin);
        while self.order.len() >= CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.held.remove(&oldest);
            }
        }
        self.order.push_back(origin.clone());
        self.held.insert(origin, made.clone());
        self.unsaved += 1;
        Some(made)
    }

    fn touch(&mut self, origin: &str) {
        if let Some(at) = self.order.iter().position(|held| held == origin) {
            if let Some(found) = self.order.remove(at) {
                self.order.push_back(found);
            }
        }
    }

    /// Takes the icons the Mac sent; the ones the chrome must be sent, new
    /// or changed. A malformed one is dropped.
    pub fn take_synced(&mut self, icons: Vec<SiteIcon>) -> Vec<PageIcon> {
        icons
            .into_iter()
            .filter_map(|icon| {
                let rgba = icon::decode_rgba32(&icon.rgba)?;
                self.offer(&icon.origin, &rgba)
            })
            .collect()
    }

    /// Whether an icon for `origin` is held.
    pub fn holds(&self, origin: &str) -> bool {
        self.held.contains_key(origin)
    }

    /// Every icon held, oldest used first: what the chrome reads at launch.
    pub fn all(&self) -> Vec<PageIcon> {
        self.order
            .iter()
            .filter_map(|origin| self.held.get(origin).cloned())
            .collect()
    }

    /// Icons taken since the last save.
    pub fn unsaved(&self) -> usize {
        self.unsaved
    }

    /// What to write to disk; the count of unsaved icons starts over.
    pub fn take_saved(&mut self) -> SavedIcons {
        self.unsaved = 0;
        SavedIcons { icons: self.all() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(fill: u8) -> Vec<u8> {
        vec![fill; icon::RGBA32_BYTES]
    }

    #[test]
    fn icons_are_kept_by_the_origin_a_url_parser_names() {
        let cases = [
            (
                "https://Example.com/path?q=1#top",
                Some("https://example.com"),
            ),
            ("http://example.com:8080/", Some("http://example.com:8080")),
            (
                "https://bücher.example/",
                Some("https://xn--bcher-kva.example"),
            ),
            ("about:blank", None),
            ("file:///etc/hosts", None),
            ("applet://notes/", None),
            ("not a url", None),
        ];
        for (url, origin) in cases {
            assert_eq!(icon_origin(url).as_deref(), origin, "{url}");
        }
    }

    #[test]
    fn a_page_decodes_its_declared_icons_best_first_then_its_favicon_ico() {
        let report = r#"{"u":"https://a.example/x#frag","d":1,"k":"1a","c":[
            ["m","https://a.example/mask.svg","",""],
            ["t","https://a.example/touch.png","180x180",""],
            ["i","https://a.example/icon-32.png","32x32","image/png"]
        ]}"#;
        assert_eq!(
            addresses_to_try("https://a.example/x", Some(report)),
            [
                "https://a.example/icon-32.png",
                "https://a.example/touch.png",
                "https://a.example/favicon.ico",
            ]
            .map(String::from)
        );
    }

    #[test]
    fn without_a_report_for_this_document_only_the_favicon_ico_is_tried() {
        let other = r#"{"u":"https://b.example/","d":1,"k":"1a","c":[["i","https://b.example/i.png","",""]]}"#;
        for report in [None, Some("garbage"), Some(other)] {
            assert_eq!(
                addresses_to_try("https://a.example/page", report),
                ["https://a.example/favicon.ico".to_owned()],
                "{report:?}"
            );
        }
        assert!(addresses_to_try("about:blank", None).is_empty());
        assert!(addresses_to_try("applet://notes/", None).is_empty());
    }

    #[test]
    fn an_icon_is_sent_once_until_it_changes() {
        let mut icons = SiteIcons::default();
        let first = icons.offer("https://a.example", &raster(1)).expect("new");
        assert_eq!(first.origin, "https://a.example");
        assert_eq!(icon::decode_rgba32(&first.rgba), Some(raster(1)));
        assert_eq!(icons.offer("https://a.example", &raster(1)), None);
        let changed = icons
            .offer("https://a.example", &raster(2))
            .expect("changed");
        assert_ne!(changed.revision, first.revision);
        assert_eq!(icons.all(), [changed]);
    }

    #[test]
    fn malformed_rasters_and_origins_are_refused() {
        let mut icons = SiteIcons::default();
        assert_eq!(icons.offer("https://a.example", &[0; 10]), None);
        assert_eq!(icons.offer("https://a.example/page", &raster(1)), None);
        assert_eq!(icons.offer("file:///x", &raster(1)), None);
        assert!(icons.all().is_empty());
    }

    #[test]
    fn the_oldest_used_icon_goes_first_when_full() {
        let mut icons = SiteIcons::default();
        for n in 0..CAPACITY {
            icons.offer(&format!("https://s{n}.example"), &raster(1));
        }
        // Seen again: the first site is now the newest used.
        assert_eq!(icons.offer("https://s0.example", &raster(1)), None);
        icons.offer("https://new.example", &raster(3));
        assert_eq!(icons.all().len(), CAPACITY);
        assert!(icons.holds("https://s0.example"));
        assert!(!icons.holds("https://s1.example"));
        assert_eq!(
            icons.all().last().map(|icon| icon.origin.as_str()),
            Some("https://new.example")
        );
    }

    #[test]
    fn a_site_whose_icon_was_found_is_looked_for_once_a_launch() {
        let start = Instant::now();
        let mut icons = SiteIcons::default();
        assert!(icons.begin_check("https://a.example", start));
        assert!(!icons.begin_check("https://a.example", start));
        assert!(icons.begin_check("https://b.example", start));
        icons.offer("https://a.example", &raster(1));
        let much_later = start + RETRY_AFTER * 10;
        assert!(!icons.begin_check("https://a.example", much_later));
        // A failure reported late does not undo a found icon.
        icons.check_failed("https://a.example", much_later);
        assert!(!icons.begin_check("https://a.example", much_later + RETRY_AFTER));
    }

    #[test]
    fn a_look_that_failed_or_never_answered_is_tried_again_later() {
        let start = Instant::now();
        let mut icons = SiteIcons::default();
        let cases = [
            // (seconds after the failure or the ask, asked again)
            (Some(0), RETRY_AFTER.as_secs() - 1, false),
            (Some(0), RETRY_AFTER.as_secs(), true),
            (None, CHECK_PATIENCE.as_secs() - 1, false),
            (None, CHECK_PATIENCE.as_secs(), true),
        ];
        for (n, (failed, after, again)) in cases.into_iter().enumerate() {
            let origin = format!("https://s{n}.example");
            assert!(icons.begin_check(&origin, start), "{origin}");
            if failed.is_some() {
                icons.check_failed(&origin, start);
            }
            let then = start + Duration::from_secs(after);
            assert_eq!(icons.begin_check(&origin, then), again, "{origin}");
        }
    }

    #[test]
    fn icons_from_the_mac_are_taken_like_a_pages_own() {
        let mut icons = SiteIcons::default();
        let sent = |origin: &str, rgba: String| SiteIcon {
            origin: origin.into(),
            rgba,
        };
        let good = icon::encode_rgba32(&raster(5)).unwrap();
        let fresh = icons.take_synced(vec![
            sent("https://mail.example", good.clone()),
            sent("https://bad.example", "not pixels".into()),
            sent("https://mail.example/inbox", good.clone()),
        ]);
        assert_eq!(
            fresh
                .iter()
                .map(|icon| icon.origin.as_str())
                .collect::<Vec<_>>(),
            ["https://mail.example"]
        );
        assert!(icons.holds("https://mail.example"));
        assert!(!icons.holds("https://bad.example"));
        // Sent again unchanged: nothing new for the chrome.
        assert!(icons
            .take_synced(vec![sent("https://mail.example", good)])
            .is_empty());
    }

    #[test]
    fn the_mac_is_asked_for_icons_of_listed_sites_this_device_lacks() {
        use crate::library_contract::{DeviceTabs, ItemView, RemoteTab, SpaceView};
        let item = |url: &str| ItemView {
            id: url.into(),
            url: url.into(),
            title: String::new(),
            folder: None,
            pending: false,
        };
        let space = |id: &str, essentials: &[&str], pinned: &[&str]| SpaceView {
            id: id.into(),
            name: id.into(),
            look: Default::default(),
            essentials: essentials.iter().map(|url| item(url)).collect(),
            pinned: pinned.iter().map(|url| item(url)).collect(),
            tab_count: 0,
            login: None,
            protection: Default::default(),
            effective: Default::default(),
            held: Vec::new(),
            runs_on: None,
        };
        let state = LibraryState {
            spaces: vec![
                space("home", &["https://other.example/"], &[]),
                space(
                    "work",
                    &["https://mail.example/inbox", "https://held.example/"],
                    &["https://wiki.example/a", "https://mail.example/sent"],
                ),
            ],
            current_space_id: Some("work".into()),
            devices: vec![DeviceTabs {
                id: "mac".into(),
                name: "Mac".into(),
                calls_itself: true,
                kind: "Mac".into(),
                last_seen: None,
                tabs: vec![
                    RemoteTab {
                        url: "https://open.example/x".into(),
                        title: String::new(),
                        space_id: None,
                        active: true,
                    },
                    RemoteTab {
                        url: "about:blank".into(),
                        title: String::new(),
                        space_id: None,
                        active: false,
                    },
                ],
            }],
            ..LibraryState::default()
        };
        assert_eq!(
            wanted_origins(&state, |origin| origin != "https://held.example"),
            [
                "https://mail.example",
                "https://wiki.example",
                "https://other.example",
                "https://open.example",
            ]
            .map(String::from)
        );

        let many = LibraryState {
            spaces: vec![space(
                "work",
                &(0..MAX_ICONS_PER_MESSAGE + 5)
                    .map(|n| format!("https://s{n}.example/"))
                    .collect::<Vec<_>>()
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                &[],
            )],
            ..LibraryState::default()
        };
        assert_eq!(wanted_origins(&many, |_| true).len(), MAX_ICONS_PER_MESSAGE);
    }

    #[test]
    fn saved_icons_come_back_and_bad_ones_are_dropped() {
        let mut icons = SiteIcons::default();
        icons.offer("https://a.example", &raster(1));
        icons.offer("https://b.example", &raster(2));
        assert_eq!(icons.unsaved(), 2);
        let mut saved = icons.take_saved();
        assert_eq!(icons.unsaved(), 0);
        saved.icons.push(PageIcon {
            origin: "https://c.example".into(),
            revision: "x".into(),
            rgba: "not base64".into(),
        });
        saved.icons.push(PageIcon {
            origin: "https://d.example/path".into(),
            ..saved.icons[0].clone()
        });
        let json = serde_json::to_string(&saved).unwrap();
        let back = SiteIcons::restore(serde_json::from_str(&json).unwrap());
        assert_eq!(back.all(), icons.all());
        assert_eq!(back.unsaved(), 0);
    }
}

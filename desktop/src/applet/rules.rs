//! The applet host's plain rules, tested on any host: how large a command's
//! input may be before the hub looks at it, where an applet view may sit in
//! the window, and which applet view shows.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zephium_core::spaces::{SpaceIcon, SPACE_COLORS};
use zephium_ipc::SpaceIconView;

/// What a command from anywhere but the main window's chrome hears.
pub(super) const REFUSED: &str = "this window cannot change applets";
/// What a command hears when its work stopped for no reason it can name.
pub(super) const FAILED: &str = "that did not work; try again";

/// A pairing link, at most (`zephium_applet::link::MAX_LINK_BYTES`).
pub(super) const MAX_LINK_BYTES: usize = 2048;
/// An applet or connection name, at most (`link::MAX_NAME_CHARS`).
pub(super) const MAX_NAME_BYTES: usize = 32;
/// A connection base, at most (`connections::MAX_BASE_BYTES`).
pub(super) const MAX_BASE_BYTES: usize = 512;
/// A pasted key, at most (`connections::MAX_KEY_BYTES`), with room for the
/// space around it that the hub drops.
pub(super) const MAX_KEY_BYTES: usize = 4096;
const KEY_SPACE: usize = 256;

/// A link pasted in Settings is one line and not too long.
pub(super) fn check_link(link: &str) -> Result<(), String> {
    let link = link.trim();
    if link.is_empty() {
        return Err("paste the applet's link first".into());
    }
    if link.len() > MAX_LINK_BYTES || link.contains(['\n', '\r']) {
        return Err("this is not an applet link".into());
    }
    Ok(())
}

/// An applet name: a lower-case letter, then lower-case letters, digits or
/// hyphens, as `zephium_applet::link::is_applet_name`.
pub(super) fn check_name(name: &str) -> Result<(), String> {
    let mut bytes = name.bytes();
    let first = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
    let rest = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if first && rest && name.len() <= MAX_NAME_BYTES {
        Ok(())
    } else {
        Err("no applet has this name".into())
    }
}

/// A connection name to look up: short enough to compare.
pub(super) fn check_short(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err("no connection has this name".into());
    }
    Ok(())
}

/// A connection to save: every part bounded; the hub checks what they say.
pub(super) fn check_connection(
    applet: &str,
    name: &str,
    base: &str,
    key: Option<&str>,
) -> Result<(), String> {
    check_name(applet)?;
    check_short(name)?;
    if base.trim().is_empty() || base.len() > MAX_BASE_BYTES {
        return Err("the address must be an https address of at most 512 characters".into());
    }
    if key.is_some_and(|key| key.len() > MAX_KEY_BYTES + KEY_SPACE) {
        return Err("the key must be at most 4096 characters".into());
    }
    Ok(())
}

/// Where an applet view sits: CSS px from the main window's top left.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq)]
pub(crate) struct AppletRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl AppletRect {
    /// The part of `self` inside a window `width` by `height`, or `None`
    /// when a number is not finite or less than a point is left: an applet
    /// never draws outside its window, nor as a sliver no one can reach.
    pub(crate) fn inside(self, width: f64, height: f64) -> Option<Self> {
        let all = [self.x, self.y, self.width, self.height, width, height];
        if !all.iter().all(|n| n.is_finite()) || self.width < 0.0 || self.height < 0.0 {
            return None;
        }
        let left = self.x.clamp(0.0, width);
        let top = self.y.clamp(0.0, height);
        let right = (self.x + self.width).clamp(0.0, width);
        let bottom = (self.y + self.height).clamp(0.0, height);
        let inside = Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
        (inside.width >= 1.0 && inside.height >= 1.0).then_some(inside)
    }
}

/// The bar the chrome draws over an applet beside the pages, in points: the
/// applet's name and its stage controls. The view starts under it.
pub(super) const SIDE_BAR: f64 = 44.0;
/// The applet's share beside the pages when none was kept.
pub(super) const SIDE_RATIO: f64 = 0.4;

impl AppletRect {
    /// The applet's strip beside the pages split into the chrome's bar on
    /// top and the view under it; `None` when the strip is too short to hold
    /// both.
    pub(crate) fn under_bar(self) -> Option<(Self, Self)> {
        let all = [self.x, self.y, self.width, self.height];
        if !all.iter().all(|n| n.is_finite()) || self.width < 1.0 || self.height < SIDE_BAR + 1.0 {
            return None;
        }
        let bar = Self {
            height: SIDE_BAR,
            ..self
        };
        let view = Self {
            y: self.y + SIDE_BAR,
            height: self.height - SIDE_BAR,
            ..self
        };
        Some((bar, view))
    }
}

/// A daily cap as Settings sends it: left out keeps the present one; else
/// a whole number from 0 (no cap) up to `max`.
pub(super) fn check_cap(cap: Option<f64>, max: u64) -> Result<Option<u64>, String> {
    let Some(cap) = cap else {
        return Ok(None);
    };
    // `max` is far below 2^53, so the float holds it exactly.
    if !cap.is_finite() || cap < 0.0 || cap.fract() != 0.0 || cap > max as f64 {
        return Err(format!(
            "a daily cap must be a whole number from 0 (no cap) to {max}"
        ));
    }
    Ok(Some(cap as u64))
}

/// The applet scheme (`zephium_applet::APPLET_SCHEME`, a macOS-only
/// dependency).
const APPLET_SCHEME: &str = "applet";

/// The highest daily caps (`zephium_applet::connections::usage`).
pub(super) const MAX_TOKEN_CAP: u64 = 1_000_000_000_000;
pub(super) const MAX_REQUEST_CAP: u64 = 10_000_000;

/// Entries a file picker may hand an applet page, at most.
pub(super) const MAX_PICKED: usize = 1024;

/// Whether a file picker opened by a frame of `origin` belongs to applet
/// `name`'s view: only its own `applet://<name>` origin may ask.
pub(super) fn picker_belongs(scheme: &str, host: &str, name: &str) -> bool {
    scheme == APPLET_SCHEME && host == name && check_name(name).is_ok()
}

/// Pairing links opened from outside the chrome that wait for the window,
/// at most; more are dropped.
pub(super) const MAX_WAITING_LINKS: usize = 4;

/// Whether `url`, opened from another app, is an applet pairing link: it
/// never opens as a page, and the pairing question takes it instead.
pub(crate) fn is_pair_link(url: &str) -> bool {
    url.len() <= MAX_LINK_BYTES
        && url
            .split_once(':')
            .is_some_and(|(scheme, _)| zephium_applet::link::is_pair_scheme(scheme))
}

/// After a question about an opened link ends with no applet added, opened
/// links are dropped this long: an app cannot keep pulling ro forward.
pub(super) const OPENED_QUIET: Duration = Duration::from_secs(10);
/// The same opened link again is dropped this long after it was asked about.
pub(super) const SAME_LINK_QUIET: Duration = Duration::from_secs(60);

/// Which opened pairing links may ask. It keeps a fingerprint of the last
/// link, never the link: a link holds a secret.
#[derive(Debug)]
pub(super) struct OpenedGate {
    quiet_until: Option<Instant>,
    last: Option<(u64, Instant)>,
}

impl OpenedGate {
    pub(super) const fn new() -> Self {
        Self {
            quiet_until: None,
            last: None,
        }
    }

    /// Whether `link`, opened at `now`, may wait for its question.
    pub(super) fn admits(&self, link: &str, now: Instant) -> bool {
        let quiet = self.quiet_until.is_some_and(|until| now < until);
        let repeated = self.last.is_some_and(|(print, at)| {
            print == fingerprint(link) && now.saturating_duration_since(at) < SAME_LINK_QUIET
        });
        !quiet && !repeated
    }

    /// `link`'s question went up at `now`.
    pub(super) fn asked(&mut self, link: &str, now: Instant) {
        self.last = Some((fingerprint(link), now));
    }

    /// The question ended at `now` with no applet added.
    pub(super) fn not_added(&mut self, now: Instant) {
        self.quiet_until = Some(now + OPENED_QUIET);
    }
}

fn fingerprint(link: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    link.trim().hash(&mut hasher);
    hasher.finish()
}

/// Takes the question `ticket` about applet `name` off `asked`. True only
/// when it was still out: an answer that comes after the applet was
/// removed or moved is not kept.
pub(super) fn take_question<T: PartialEq>(
    asked: &mut Vec<(String, T)>,
    name: &str,
    ticket: &T,
) -> bool {
    let before = asked.len();
    asked.retain(|(asked, at)| !(asked == name && at == ticket));
    asked.len() != before
}

/// The capture device an applet's page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MediaAsk {
    Microphone,
    Camera,
    CameraAndMicrophone,
    Other,
}

/// What the applet's view does with such a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MediaAnswer {
    /// The person is asked, naming the applet.
    Ask,
    Allow,
    Deny,
}

/// Only the microphone, and only for applet `name`'s own page at
/// `scheme://host`: the person is asked once a run, and the answer stands
/// until Zephium quits (`kept`). A request while the question is out
/// (`asking`) is denied. The camera, both together and anything else stay
/// denied.
pub(super) fn media_answer(
    kind: MediaAsk,
    (scheme, host): (&str, &str),
    name: &str,
    kept: Option<bool>,
    asking: bool,
) -> MediaAnswer {
    if kind != MediaAsk::Microphone || !picker_belongs(scheme, host, name) {
        return MediaAnswer::Deny;
    }
    match kept {
        Some(true) => MediaAnswer::Allow,
        Some(false) => MediaAnswer::Deny,
        None if asking => MediaAnswer::Deny,
        None => MediaAnswer::Ask,
    }
}

/// Whether the person's pick may go back to the page: at least one entry,
/// one alone unless the input takes several, and never past the bound.
pub(super) fn pick_fits(count: usize, multiple: bool) -> bool {
    count > 0 && count <= MAX_PICKED && (multiple || count == 1)
}

/// Crashes of one view's page in a row, with no page finished between, after
/// which it is not loaded again until the person opens it again.
pub(super) const MAX_CRASHES: u8 = 3;

/// What the host must do to show an applet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Show {
    /// Make its view and load the applet.
    Make,
    /// Its page went away while hidden, or gave up after crashes: load it
    /// again in the view it has.
    Reload,
    /// Show the view as it is.
    Keep,
}

/// What the host must do when an applet's page process went away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Crash {
    /// It shows: load it again now.
    ReloadNow,
    /// It is hidden: load it again when it shows.
    ReloadLater,
    /// It crashed too often in a row: leave it until the person opens it.
    GiveUp,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Life {
    crashes: u8,
    /// Its page is gone and must load again before it shows.
    stale: bool,
}

/// Which applet views exist and which ones show: one over the whole
/// window, or up to [`MAX_PANES`] beside the pages.
#[derive(Debug, Default)]
pub(super) struct ViewBook {
    views: BTreeMap<String, Life>,
    shown: Vec<String>,
}

impl ViewBook {
    /// The applets that show, in the order they came.
    pub(super) fn shown(&self) -> &[String] {
        &self.shown
    }

    pub(super) fn shows(&self, name: &str) -> bool {
        self.shown.iter().any(|shown| shown == name)
    }

    /// Applet `name` is to show, beside any that show already. Returns
    /// what to do for it.
    pub(super) fn open(&mut self, name: &str) -> Show {
        if !self.shows(name) {
            self.shown.push(name.to_owned());
        }
        match self.views.get_mut(name) {
            None => {
                self.views.insert(name.to_owned(), Life::default());
                Show::Make
            }
            Some(life) if life.stale => {
                // The person opens it: it gets a fresh run of tries.
                *life = Life::default();
                Show::Reload
            }
            Some(_) => Show::Keep,
        }
    }

    /// Applet `name` no longer shows; its view stays. True when it showed.
    pub(super) fn hide(&mut self, name: &str) -> bool {
        let before = self.shown.len();
        self.shown.retain(|shown| shown != name);
        self.shown.len() != before
    }

    /// The view of `name` could not be made: it is not kept.
    pub(super) fn not_made(&mut self, name: &str) {
        self.views.remove(name);
        self.hide(name);
    }

    /// Nothing shows now. Returns the applets to hide.
    pub(super) fn leave(&mut self) -> Vec<String> {
        std::mem::take(&mut self.shown)
    }

    /// The page of `name` finished loading: its crash count starts over.
    pub(super) fn loaded(&mut self, name: &str) {
        if let Some(life) = self.views.get_mut(name) {
            life.crashes = 0;
        }
    }

    /// The page process of `name` went away.
    pub(super) fn crashed(&mut self, name: &str) -> Option<Crash> {
        let shows = self.shows(name);
        let life = self.views.get_mut(name)?;
        life.crashes = life.crashes.saturating_add(1);
        if life.crashes >= MAX_CRASHES {
            life.stale = true;
            return Some(Crash::GiveUp);
        }
        if shows {
            Some(Crash::ReloadNow)
        } else {
            life.stale = true;
            Some(Crash::ReloadLater)
        }
    }

    /// Applet `name` is removed: its view goes. True when it had one.
    pub(super) fn remove(&mut self, name: &str) -> bool {
        self.hide(name);
        self.views.remove(name).is_some()
    }
}

/// Applets standing beside the pages at once, at most (the shell's
/// `MAX_APPLET_PANES`).
pub(super) const MAX_PANES: usize = 3;

/// The edge of the page area an applet's pane stands on.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AppletEdge {
    Left,
    Right,
    Bottom,
}

impl AppletEdge {
    /// The name the shell knows the edge by.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    /// The edge the shell names, if it is one.
    pub(super) fn from_name(name: &str) -> Option<Self> {
        [Self::Left, Self::Right, Self::Bottom]
            .into_iter()
            .find(|edge| edge.name() == name)
    }
}

/// One applet standing beside the pages: its edge and its share of the
/// region its pane splits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct PaneSpec {
    pub(super) name: String,
    pub(super) edge: AppletEdge,
    pub(super) ratio: f64,
}

/// What the person asked the applets to take: nothing, the whole window
/// for one, or panes around the pages, the first outermost.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Layout {
    #[default]
    None,
    Whole(String),
    Panes(Vec<PaneSpec>),
}

/// What a pane is refused with when three stand already.
pub(super) const NO_MORE_PANES: &str = "three applets stand beside the page already";

impl Layout {
    /// The applets it shows.
    pub(super) fn names(&self) -> Vec<&str> {
        match self {
            Self::None => Vec::new(),
            Self::Whole(name) => vec![name.as_str()],
            Self::Panes(panes) => panes.iter().map(|pane| pane.name.as_str()).collect(),
        }
    }

    pub(super) fn is_panes(&self) -> bool {
        matches!(self, Self::Panes(_))
    }

    pub(super) fn pane(&self, name: &str) -> Option<&PaneSpec> {
        match self {
            Self::Panes(panes) => panes.iter().find(|pane| pane.name == name),
            _ => None,
        }
    }

    /// Applet `name` opens: over the whole window with no `edge`, which
    /// sends every other applet away; at `edge` beside the pages otherwise.
    /// A pane that stands already moves to `edge` and keeps its share; a
    /// new one stands innermost, next to the pages, at `ratio`, while
    /// fewer than [`MAX_PANES`] stand. Beside an applet that holds the whole
    /// window, the new pane stands alone.
    pub(super) fn open(
        &self,
        name: &str,
        edge: Option<AppletEdge>,
        ratio: f64,
    ) -> Result<Self, String> {
        let Some(edge) = edge else {
            return Ok(Self::Whole(name.to_owned()));
        };
        let mut panes = match self {
            Self::Panes(panes) => panes.clone(),
            Self::None | Self::Whole(_) => Vec::new(),
        };
        if let Some(pane) = panes.iter_mut().find(|pane| pane.name == name) {
            pane.edge = edge;
        } else if panes.len() >= MAX_PANES {
            return Err(NO_MORE_PANES.into());
        } else {
            panes.push(PaneSpec {
                name: name.to_owned(),
                edge,
                ratio,
            });
        }
        Ok(Self::Panes(panes))
    }

    /// Applet `name` closes; the last one leaves no stage.
    pub(super) fn close(&self, name: &str) -> Self {
        match self {
            Self::Whole(shown) if shown == name => Self::None,
            Self::Panes(panes) => {
                let rest: Vec<PaneSpec> =
                    panes.iter().filter(|p| p.name != name).cloned().collect();
                if rest.is_empty() {
                    Self::None
                } else {
                    Self::Panes(rest)
                }
            }
            other => other.clone(),
        }
    }

    /// The pane of `name` takes share `ratio`. True when it stands.
    pub(super) fn set_ratio(&mut self, name: &str, ratio: f64) -> bool {
        match self {
            Self::Panes(panes) => panes
                .iter_mut()
                .find(|p| p.name == name)
                .is_some_and(|pane| {
                    pane.ratio = ratio;
                    true
                }),
            _ => false,
        }
    }
}

/// A piece of main-thread work a command waits for, at most a while: it
/// runs only if the command still waits, and once the command has given up
/// it never runs late. So an open the command already called failed cannot
/// show its applet afterwards with no band.
#[derive(Debug, Default)]
pub(super) struct Claim(AtomicU8);

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const DROPPED: u8 = 2;

impl Claim {
    /// The work starts: true if it may run, false if the command gave up.
    pub(super) fn take(&self) -> bool {
        self.0
            .compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// The command stops waiting: true if the work will never run, false
    /// if it is running already (so its answer is still to come).
    pub(super) fn drop_unless_taken(&self) -> bool {
        self.0
            .compare_exchange(WAITING, DROPPED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || self.0.load(Ordering::Acquire) == DROPPED
    }
}

/// The mark the person chose for an applet on this Mac, in a space's own
/// shape: one of a space's marks or none, and one of a space's hues.
/// Absent, the applet wears its own icon, else its first letter.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AppletLook {
    pub(crate) icon: Option<SpaceIconView>,
    pub(crate) color: u8,
}

impl AppletLook {
    /// A look with no mark and the first hue chooses nothing: it is kept as
    /// no choice at all, so the applet's own icon shows again.
    pub(super) fn chooses(&self) -> bool {
        self.icon.is_some() || self.color != 0
    }
}

/// A look a space could wear: a known symbol or one short emoji, and one
/// of the avatar hues.
pub(super) fn check_look(look: &AppletLook) -> Result<(), String> {
    if look.color >= SPACE_COLORS {
        return Err("this colour is not one a space can wear".into());
    }
    let icon = look.icon.clone().map(|icon| match icon {
        SpaceIconView::Symbol { index } => SpaceIcon::Symbol(index),
        SpaceIconView::Emoji { text } => SpaceIcon::Emoji(text),
    });
    if icon.as_ref().is_some_and(|icon| !icon.valid()) {
        return Err("this icon is not one a space can wear".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zephium_core::spaces::SPACE_SYMBOLS;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> AppletRect {
        AppletRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_view_stays_inside_its_window() {
        let cases = [
            (
                "inside",
                rect(10.0, 28.0, 300.0, 200.0),
                Some(rect(10.0, 28.0, 300.0, 200.0)),
            ),
            (
                "whole window",
                rect(0.0, 0.0, 800.0, 600.0),
                Some(rect(0.0, 0.0, 800.0, 600.0)),
            ),
            (
                "past the right and bottom",
                rect(700.0, 500.0, 300.0, 300.0),
                Some(rect(700.0, 500.0, 100.0, 100.0)),
            ),
            (
                "past the left and top",
                rect(-50.0, -20.0, 100.0, 100.0),
                Some(rect(0.0, 0.0, 50.0, 80.0)),
            ),
            ("wholly outside", rect(900.0, 0.0, 100.0, 100.0), None),
            ("a sliver", rect(0.0, 0.0, 0.5, 600.0), None),
            ("negative size", rect(0.0, 0.0, -10.0, 100.0), None),
            ("not a number", rect(f64::NAN, 0.0, 100.0, 100.0), None),
            ("endless", rect(0.0, 0.0, f64::INFINITY, 100.0), None),
        ];
        for (what, given, want) in cases {
            assert_eq!(given.inside(800.0, 600.0), want, "{what}");
        }
        assert_eq!(rect(0.0, 0.0, 10.0, 10.0).inside(f64::NAN, 600.0), None);
    }

    #[test]
    fn inputs_are_bounded_before_the_hub_reads_them() {
        assert!(check_link("zephium-applet://pair?v=1").is_ok());
        assert!(check_link("  ").is_err());
        assert!(check_link(&"a".repeat(MAX_LINK_BYTES + 1)).is_err());
        assert!(check_link("zephium-applet://pair?v=1\nmore").is_err());

        for good in ["lara", "a", "lara-2", &"a".repeat(MAX_NAME_BYTES)] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "Lara",
            "-x",
            "1x",
            "la ra",
            "lära",
            "../x",
            &"a".repeat(MAX_NAME_BYTES + 1),
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }

        assert!(
            check_connection("lara", "openai", "https://api.openai.com/v1", Some("sk-1")).is_ok()
        );
        assert!(check_connection("lara", "openai", "https://api.openai.com/v1", None).is_ok());
        assert!(check_connection("Lara", "openai", "https://x", None).is_err());
        assert!(check_connection("lara", "", "https://x", None).is_err());
        assert!(check_connection("lara", "openai", " ", None).is_err());
        let long_base = format!("https://{}", "a".repeat(MAX_BASE_BYTES));
        assert!(check_connection("lara", "openai", &long_base, None).is_err());
        let long_key = "k".repeat(MAX_KEY_BYTES + KEY_SPACE + 1);
        assert!(check_connection("lara", "openai", "https://x", Some(&long_key)).is_err());
    }

    #[test]
    fn applets_show_together_and_a_hidden_one_keeps_its_view() {
        let mut book = ViewBook::default();
        assert_eq!(book.open("lara"), Show::Make);
        assert_eq!(book.shown(), ["lara"]);
        // Opening it again keeps the page as it is.
        assert_eq!(book.open("lara"), Show::Keep);
        assert_eq!(book.shown(), ["lara"], "never twice");
        assert_eq!(book.open("notes"), Show::Make);
        assert_eq!(book.shown(), ["lara", "notes"]);
        assert!(book.hide("lara"));
        assert!(!book.hide("lara"));
        assert!(!book.shows("lara"));
        assert_eq!(book.open("lara"), Show::Keep, "it kept its view");
        assert_eq!(book.leave(), vec!["notes".to_owned(), "lara".to_owned()]);
        assert!(book.shown().is_empty());
        assert!(book.leave().is_empty());
        assert_eq!(book.open("lara"), Show::Keep);
    }

    #[test]
    fn a_crashed_page_loads_again_and_gives_up_after_three_in_a_row() {
        let mut book = ViewBook::default();
        assert_eq!(book.crashed("lara"), None);
        book.open("lara");
        assert_eq!(book.crashed("lara"), Some(Crash::ReloadNow));
        book.loaded("lara");
        // Finished pages between crashes never add up.
        for _ in 0..5 {
            assert_eq!(book.crashed("lara"), Some(Crash::ReloadNow));
            book.loaded("lara");
        }
        assert_eq!(book.crashed("lara"), Some(Crash::ReloadNow));
        assert_eq!(book.crashed("lara"), Some(Crash::ReloadNow));
        assert_eq!(book.crashed("lara"), Some(Crash::GiveUp));
        // The person opens it again: it loads, with a fresh run of tries.
        book.leave();
        assert_eq!(book.open("lara"), Show::Reload);
        assert_eq!(book.crashed("lara"), Some(Crash::ReloadNow));
    }

    #[test]
    fn a_page_that_crashed_while_hidden_loads_when_it_shows() {
        let mut book = ViewBook::default();
        book.open("lara");
        book.open("notes");
        book.hide("lara");
        assert_eq!(book.crashed("lara"), Some(Crash::ReloadLater));
        assert_eq!(
            book.crashed("notes"),
            Some(Crash::ReloadNow),
            "it shows beside"
        );
        assert_eq!(book.open("lara"), Show::Reload);
        assert_eq!(book.open("lara"), Show::Keep);
    }

    #[test]
    fn a_removed_or_failed_view_is_forgotten() {
        let mut book = ViewBook::default();
        book.open("lara");
        book.open("notes");
        assert!(book.remove("lara"));
        assert_eq!(book.shown(), ["notes"]);
        assert!(!book.remove("lara"));
        assert_eq!(book.open("lara"), Show::Make);
        book.not_made("lara");
        assert_eq!(book.shown(), ["notes"]);
        assert_eq!(book.open("lara"), Show::Make);
    }

    fn pane(name: &str, edge: AppletEdge, ratio: f64) -> PaneSpec {
        PaneSpec {
            name: name.into(),
            edge,
            ratio,
        }
    }

    #[test]
    fn applets_open_beside_the_pages_up_to_three() {
        use AppletEdge::{Bottom, Left, Right};
        let one = Layout::None.open("lara", Some(Right), 0.4).unwrap();
        assert_eq!(one, Layout::Panes(vec![pane("lara", Right, 0.4)]));
        // A second stands innermost; the first keeps its place.
        let two = one.open("notes", Some(Left), 0.3).unwrap();
        assert_eq!(
            two,
            Layout::Panes(vec![pane("lara", Right, 0.4), pane("notes", Left, 0.3)])
        );
        let three = two.open("clock", Some(Bottom), 0.25).unwrap();
        assert_eq!(three.names(), ["lara", "notes", "clock"]);
        assert_eq!(
            three.open("more", Some(Left), 0.3),
            Err(NO_MORE_PANES.to_owned()),
            "a fourth is refused"
        );
        // One that stands already moves and keeps its share and place.
        let moved = three.open("lara", Some(Bottom), 0.9).unwrap();
        assert_eq!(moved.pane("lara"), Some(&pane("lara", Bottom, 0.4)));
        assert_eq!(moved.names(), ["lara", "notes", "clock"]);
        // The whole window sends every other applet away.
        assert_eq!(
            three.open("notes", None, 0.5).unwrap(),
            Layout::Whole("notes".into())
        );
        // Beside one that held the whole window, a pane stands alone.
        assert_eq!(
            Layout::Whole("lara".into())
                .open("notes", Some(Left), 0.3)
                .unwrap(),
            Layout::Panes(vec![pane("notes", Left, 0.3)])
        );
    }

    #[test]
    fn closing_a_pane_keeps_the_others_and_the_last_ends_the_stage() {
        use AppletEdge::{Left, Right};
        let two = Layout::Panes(vec![pane("lara", Right, 0.4), pane("notes", Left, 0.3)]);
        assert_eq!(
            two.close("lara"),
            Layout::Panes(vec![pane("notes", Left, 0.3)])
        );
        assert_eq!(two.close("other"), two, "one that does not stand");
        assert_eq!(two.close("lara").close("notes"), Layout::None);
        assert_eq!(Layout::Whole("lara".into()).close("lara"), Layout::None);
        assert_eq!(
            Layout::Whole("lara".into()).close("notes"),
            Layout::Whole("lara".into())
        );
        let mut layout = two.clone();
        assert!(layout.set_ratio("notes", 0.6));
        assert_eq!(layout.pane("notes").map(|p| p.ratio), Some(0.6));
        assert!(!layout.set_ratio("other", 0.6));
        assert!(!Layout::Whole("lara".into()).set_ratio("lara", 0.6));
    }

    #[test]
    fn an_edge_goes_to_the_shell_by_name_and_back() {
        for edge in [AppletEdge::Left, AppletEdge::Right, AppletEdge::Bottom] {
            assert_eq!(AppletEdge::from_name(edge.name()), Some(edge));
        }
        assert_eq!(AppletEdge::from_name("top"), None);
    }

    #[test]
    fn an_applet_beside_the_pages_keeps_a_bar_over_its_view() {
        let (bar, view) = rect(600.0, 8.0, 400.0, 700.0).under_bar().unwrap();
        assert_eq!(bar, rect(600.0, 8.0, 400.0, SIDE_BAR));
        assert_eq!(view, rect(600.0, 8.0 + SIDE_BAR, 400.0, 700.0 - SIDE_BAR));
        assert_eq!(
            rect(0.0, 0.0, 400.0, SIDE_BAR).under_bar(),
            None,
            "no room for the view"
        );
        assert_eq!(rect(0.0, 0.0, 0.5, 700.0).under_bar(), None);
        assert_eq!(rect(f64::NAN, 0.0, 400.0, 700.0).under_bar(), None);
    }

    #[test]
    fn a_daily_cap_is_a_whole_number_in_bounds_or_left_out() {
        assert_eq!(check_cap(None, 10), Ok(None));
        assert_eq!(check_cap(Some(0.0), 10), Ok(Some(0)));
        assert_eq!(check_cap(Some(10.0), 10), Ok(Some(10)));
        for bad in [-1.0, 1.5, 11.0, f64::NAN, f64::INFINITY] {
            assert!(check_cap(Some(bad), 10).is_err(), "{bad}");
        }
        let max = 1_000_000_000_000;
        assert_eq!(check_cap(Some(max as f64), max), Ok(Some(max)));
    }

    #[test]
    fn only_the_applets_own_page_may_open_a_file_picker() {
        assert!(picker_belongs("applet", "lara", "lara"));
        assert!(!picker_belongs("applet", "notes", "lara"), "another applet");
        assert!(!picker_belongs("https", "lara", "lara"), "a web page");
        assert!(
            !picker_belongs("applet", "Lara", "Lara"),
            "a name the rules refuse"
        );
        assert!(!picker_belongs("applet", "", ""));
    }

    #[test]
    fn a_pick_goes_back_only_when_it_fits_the_input() {
        assert!(pick_fits(1, false));
        assert!(pick_fits(3, true));
        assert!(!pick_fits(0, true), "nothing picked");
        assert!(!pick_fits(2, false), "one file input");
        assert!(!pick_fits(MAX_PICKED + 1, true));
    }

    #[test]
    fn work_the_command_gave_up_on_never_runs_late() {
        // In time: the work runs, and the command waits for its answer.
        let claim = Claim::default();
        assert!(claim.take());
        assert!(!claim.drop_unless_taken());
        // Late: the command gives up first; the work, when it comes, stops.
        let claim = Claim::default();
        assert!(claim.drop_unless_taken());
        assert!(!claim.take());
        assert!(claim.drop_unless_taken());
    }
    #[test]
    fn a_look_is_one_a_space_could_wear() {
        let look = |icon: Option<SpaceIconView>, color: u8| AppletLook { icon, color };
        let symbol = |index: u8| Some(SpaceIconView::Symbol { index });
        let emoji = |text: &str| Some(SpaceIconView::Emoji { text: text.into() });
        let cases = [
            ("no mark, first hue", look(None, 0), true),
            ("a symbol", look(symbol(4), 3), true),
            ("the last symbol", look(symbol(SPACE_SYMBOLS - 1), 0), true),
            ("an emoji", look(emoji("🚀"), 9), true),
            (
                "a symbol past the set",
                look(symbol(SPACE_SYMBOLS), 0),
                false,
            ),
            ("a hue past the set", look(None, SPACE_COLORS), false),
            ("letters for an emoji", look(emoji("abc"), 0), false),
            ("an empty emoji", look(emoji(""), 0), false),
            ("a long emoji", look(emoji(&"🚀".repeat(12)), 0), false),
        ];
        for (what, given, ok) in cases {
            assert_eq!(check_look(&given).is_ok(), ok, "{what}");
        }
        assert!(!look(None, 0).chooses());
        assert!(look(None, 2).chooses());
        assert!(look(symbol(0), 0).chooses());
    }

    /// The Mac checks a pick with the space rule and the registry keeps it
    /// with its own copy of that rule: the two must agree, or a pick the Mac
    /// lets through is then refused.
    #[test]
    fn the_space_and_applet_icon_rules_agree() {
        use zephium_applet::icon::{ChoiceIcon, ICON_COLORS, ICON_SYMBOLS};
        assert_eq!(ICON_SYMBOLS, SPACE_SYMBOLS);
        assert_eq!(ICON_COLORS, SPACE_COLORS);
        let long = "🚀".repeat(8);
        let longer = "🚀".repeat(9);
        let many = "\u{fe0f}".repeat(11);
        let emoji = [
            "🚀",
            "👩‍💻",
            "🇸🇪",
            "1\u{fe0f}\u{20e3}",
            "#\u{20e3}",
            long.as_str(),
            longer.as_str(),
            many.as_str(),
            "",
            "a",
            "abc",
            "🚀 🚀",
            "🚀\n",
            "\u{7}",
            "é",
        ];
        for text in emoji {
            assert_eq!(
                SpaceIcon::Emoji(text.into()).valid(),
                ChoiceIcon::Emoji(text.into()).valid(),
                "{text:?}"
            );
        }
        for index in [0, SPACE_SYMBOLS - 1, SPACE_SYMBOLS, u8::MAX] {
            assert_eq!(
                SpaceIcon::Symbol(index).valid(),
                ChoiceIcon::Symbol(index).valid(),
                "{index}"
            );
        }
    }

    #[test]
    fn only_applet_pairing_links_are_taken_from_opened_urls() {
        for link in [
            "ro-applet://pair?v=1&name=lara",
            "RO-APPLET://pair?v=1",
            "zephium-applet://pair?v=1&name=lara",
            "ZEPHIUM-APPLET://pair?v=1",
            "Zephium-Applet:anything",
        ] {
            assert!(is_pair_link(link), "{link}");
        }
        for url in [
            "https://example.com/zephium-applet://pair",
            "zephium-sync://pair?v=1",
            "ro-sync://pair?v=1",
            "zephium-applets://pair",
            "ro-applets://pair",
            "ro-applet",
            "zephium-applet",
            "",
            "http://zephium-applet:80/",
        ] {
            assert!(!is_pair_link(url), "{url}");
        }
        let long = format!("zephium-applet://pair?{}", "a".repeat(MAX_LINK_BYTES));
        assert!(!is_pair_link(&long));
    }

    #[test]
    fn a_link_the_engine_sends_from_a_page_is_one_the_pairing_question_takes() {
        // The engine judges a page's click by zephium_core; the host takes
        // only what is_pair_link takes. They must agree, or a clicked link
        // would be dropped.
        assert_eq!(
            MAX_LINK_BYTES,
            zephium_core::navigation::MAX_PAIRING_LINK_BYTES
        );
        assert_eq!(
            zephium_applet::link::MAX_LINK_BYTES,
            zephium_core::navigation::MAX_PAIRING_LINK_BYTES
        );
        // The same schemes, both ways, in any letter case.
        for scheme in zephium_core::navigation::PAIRING_SCHEMES {
            assert!(zephium_applet::link::is_pair_scheme(scheme), "{scheme}");
        }
        for scheme in [
            zephium_applet::link::PAIR_SCHEME,
            zephium_applet::link::OLD_PAIR_SCHEME,
        ] {
            assert!(
                zephium_core::navigation::PAIRING_SCHEMES
                    .iter()
                    .any(|kept| kept.eq_ignore_ascii_case(scheme)),
                "{scheme}"
            );
        }
        let long = format!("ro-applet://pair?{}", "a".repeat(MAX_LINK_BYTES));
        let at_limit = &long[..MAX_LINK_BYTES];
        for url in [
            "ro-applet://pair?v=1&name=lara",
            "RO-APPLET://pair?v=1",
            "zephium-applet://pair?v=1&name=lara",
            "Zephium-Applet:anything",
            "zephium-sync://pair?v=1",
            "ro-sync://pair?v=1",
            "ro-applets://pair",
            "ro-applet",
            "",
            "http://zephium-applet:80/",
            "https://example.com/",
            at_limit,
            &long,
        ] {
            assert_eq!(
                zephium_core::navigation::is_pairing_link(url),
                is_pair_link(url),
                "{url}"
            );
        }
    }

    #[test]
    fn opened_links_cannot_keep_pulling_zephium_forward() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let (a, b) = (
            "zephium-applet://pair?v=1&name=a",
            "zephium-applet://pair?v=1&name=b",
        );
        let mut gate = OpenedGate::new();
        assert!(gate.admits(a, at(0)));
        gate.asked(a, at(0));
        // The same link again is dropped for a while; another link is not.
        assert!(!gate.admits(a, at(1)));
        assert!(!gate.admits(&format!(" {a}\n"), at(1)));
        assert!(gate.admits(b, at(1)));
        assert!(gate.admits(a, at(0) + SAME_LINK_QUIET));
        // A Cancel or a refusal quiets every opened link for a while.
        gate.not_added(at(2));
        assert!(!gate.admits(b, at(3)));
        assert!(!gate.admits(b, at(2) + OPENED_QUIET - Duration::from_millis(1)));
        assert!(gate.admits(b, at(2) + OPENED_QUIET));
    }

    #[test]
    fn a_late_microphone_answer_counts_only_while_its_question_is_out() {
        let mut asked = vec![("lara".to_owned(), 1_u64), ("tutor".to_owned(), 2)];
        assert!(!take_question(&mut asked, "lara", &2));
        assert!(!take_question(&mut asked, "notes", &1));
        assert!(take_question(&mut asked, "lara", &1));
        assert!(!take_question(&mut asked, "lara", &1));
        assert_eq!(asked, vec![("tutor".to_owned(), 2)]);
    }

    #[test]
    fn only_the_applets_own_page_may_ask_for_the_microphone() {
        use MediaAnswer::{Allow, Ask, Deny};
        use MediaAsk::{Camera, CameraAndMicrophone, Microphone, Other};
        let own = ("applet", "lara");
        let cases = [
            (Microphone, own, None, false, Ask),
            (Microphone, own, None, true, Deny),
            (Microphone, own, Some(true), false, Allow),
            (Microphone, own, Some(true), true, Allow),
            (Microphone, own, Some(false), false, Deny),
            (Camera, own, None, false, Deny),
            (Camera, own, Some(true), false, Deny),
            (CameraAndMicrophone, own, None, false, Deny),
            (CameraAndMicrophone, own, Some(true), false, Deny),
            (Other, own, None, false, Deny),
            (Microphone, ("applet", "other"), None, false, Deny),
            (Microphone, ("https", "lara"), None, false, Deny),
            (Microphone, ("applet", ""), None, false, Deny),
        ];
        for (kind, origin, kept, asking, want) in cases {
            assert_eq!(
                media_answer(kind, origin, "lara", kept, asking),
                want,
                "{kind:?} {origin:?} {kept:?} {asking}"
            );
        }
        // A name that is not an applet name never asks.
        assert_eq!(
            media_answer(Microphone, ("applet", "Lara"), "Lara", None, false),
            Deny
        );
    }
}

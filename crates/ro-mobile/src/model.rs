//! The phone's tab list: the authority the chrome renders from.

use serde::{Deserialize, Serialize};

use crate::contract::{
    BlockerStatus, PaneRect, Settings, SplitRoom, SplitView, State, SyncStatus, Tab,
};
use crate::nav_button::ButtonPlaces;
use crate::split::{self, PaneSplit, Place, Removed, SavedPane};

/// URL a new tab opens when none is given.
pub const NEW_TAB_URL: &str = "about:blank";

/// Most tabs kept at once; opening past it is refused.
pub const MAX_TABS: usize = 500;

/// Most closed tabs kept for Reopen Closed Tab.
pub const MAX_CLOSED: usize = 20;

/// A closed tab that Reopen Closed Tab can bring back where it was.
#[derive(Debug, Clone, PartialEq)]
struct ClosedTab {
    url: String,
    title: String,
    private: bool,
    index: usize,
}

#[derive(Debug, Default)]
pub struct Model {
    tabs: Vec<Tab>,
    active_id: Option<String>,
    next_id: u64,
    pub settings: Settings,
    pub sync: SyncStatus,
    /// The person asked for the navigation in the whole-screen layout.
    pub navigation: bool,
    /// Where the floating navigation button rests; kept with the settings.
    pub button: ButtonPlaces,
    /// Closed tabs, newest last; never written to disk.
    closed: Vec<ClosedTab>,
    /// What this device is ("iPhone", "iPad"), read once at launch.
    pub device: Option<String>,
    /// The name the person chose for this device; kept with the settings.
    pub device_name: Option<String>,
    /// Where leaving the applet in front goes: what was in front before the
    /// first applet opened. Never written to disk.
    return_to: Option<ReturnTo>,
    /// Up to four tabs sharing the page area on an iPad. They show while one
    /// of them is in front, and the one in front is the focused pane.
    split: Option<PaneSplit>,
    /// The window's size on an iPad, which decides whether the panes fit;
    /// native sets it. `None` on an iPhone, which never splits.
    window: Option<(f64, f64)>,
    /// Where each pane shows, in window points, while the panes show;
    /// native sets it, and the chrome draws a start page or a failed load
    /// in its own pane.
    pane_rects: Vec<PaneRect>,
    /// Where ad and tracker blocking stands; native sets it.
    pub blocker: BlockerStatus,
}

/// What was in front before an applet took the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReturnTo {
    Tab(String),
    /// The start page: no tab was in front.
    Start,
}

/// Where leaving the applet in front went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leave {
    /// No applet is in front; nothing changed.
    NotInApplet,
    /// The tab that was in front before is in front again.
    Tab(String),
    /// The start page shows again, as before the applet opened.
    Start,
    /// What was before is not known (a relaunch) or is gone: no tab is in
    /// front, and the caller picks one.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    UnknownTab,
    TooManyTabs,
    NotAnApplet,
    /// "Open beside" needs another tab in front to go beside.
    NothingBeside,
    /// One more pane would not fit, or four show.
    NoRoom,
    /// A split waits behind the tab in front, which is not one of its
    /// panes: a new pair would throw its panes away.
    SplitWaits,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownTab => "unknown tab",
            Self::TooManyTabs => "too many tabs",
            Self::NotAnApplet => "not an applet",
            Self::NothingBeside => "no other page is in front to open it beside",
            Self::NoRoom => "there is no room for another pane",
            Self::SplitWaits => "close the panes first: a split waits behind this tab",
        })
    }
}

impl std::error::Error for ModelError {}

/// The tabs kept across a relaunch. Private tabs are never kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTabs {
    pub tabs: Vec<SavedTab>,
    /// Index into `tabs` of the tab that was active.
    pub active: Option<usize>,
    /// The panes; absent from files kept before splits. A split that does
    /// not parse reads as none, so a bad or newer one never costs the tabs.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_split"
    )]
    pub split: Option<SavedSplit>,
}

/// The kept split, or none when it is not one this build can read.
fn lenient_split<'de, D>(deserializer: D) -> Result<Option<SavedSplit>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = <serde_json::Value as Deserialize>::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// A split kept across a relaunch: indexes into [`SavedTabs::tabs`]. Files
/// kept while two panes were the most hold `left`, `right` and `ratio`;
/// newer ones hold the whole `tree`, and still the first two panes and the
/// outer ratio as `left`, `right` and `ratio`, so an older build can read
/// them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSplit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<SavedPane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTab {
    pub url: String,
    pub title: String,
}

/// What a page view reports about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct PageState {
    pub url: Option<String>,
    pub title: String,
    pub loading: bool,
    pub progress: f64,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

/// Longest saved URL or title, in bytes; longer ones are not restored.
const MAX_SAVED_TEXT: usize = 16 * 1024;

fn restorable(url: &str) -> bool {
    url == NEW_TAB_URL
        || url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        || crate::applet::is_applet_url(url)
}

impl Model {
    pub fn snapshot(&self) -> State {
        State {
            tabs: self.tabs.clone(),
            active_id: self.active_id.clone(),
            sync: self.sync.clone(),
            settings: self.settings,
            navigation: self.navigation,
            device: self.device.clone(),
            device_name: self.shown_name(),
            split: self.split.as_ref().map(|split| {
                let shown = self.split_shown();
                SplitView {
                    panes: split.tabs().into_iter().map(str::to_owned).collect(),
                    shown,
                    rects: if shown {
                        self.pane_rects.clone()
                    } else {
                        Vec::new()
                    },
                }
            }),
            split_room: self.split_room(),
            blocker: self.blocker,
        }
    }

    /// The name this device shows: the one its person chose, or else what
    /// it is; None while neither is known.
    pub fn shown_name(&self) -> Option<String> {
        match (&self.device_name, &self.device) {
            (Some(chosen), _) => Some(chosen.clone()),
            (None, Some(model)) => Some(ro_sync::identity::shown_name(None, model)),
            (None, None) => None,
        }
    }

    /// Where one more pane could go beside the tab in front: only on an
    /// iPad, while a tab is in front, and only where every pane keeps its
    /// least size.
    pub fn split_room(&self) -> SplitRoom {
        let Some(active) = self.active_id.as_deref().filter(|_| self.window.is_some()) else {
            return SplitRoom::default();
        };
        let room = |place: Place| match self.split.as_ref() {
            Some(split) if split.contains(active) => split.can_add(active, place, self.window),
            // A split waits behind a tab that is not its pane: a new pair
            // would throw it away.
            Some(_) => false,
            // A new pair: the tab in front and one more.
            None => PaneSplit::pair(active, "\u{0}", place, split::EVEN)
                .is_some_and(|pair| self.pair_fits(&pair)),
        };
        SplitRoom {
            beside: room(Place::Beside),
            below: room(Place::Below),
        }
    }

    fn pair_fits(&self, split: &PaneSplit) -> bool {
        self.window.is_none_or(|(w, h)| split.fits(w, h))
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: &str) -> Result<&mut Tab, ModelError> {
        self.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(ModelError::UnknownTab)
    }

    /// Opens a tab after the active one and makes it active.
    pub fn open(&mut self, url: &str, private: bool) -> Result<String, ModelError> {
        let at = self.active_index().map_or(self.tabs.len(), |i| i + 1);
        let id = self.insert(at, url, String::new(), private)?;
        self.active_id = Some(id.clone());
        Ok(id)
    }

    /// Opens a tab after the active one and leaves the active tab as it is,
    /// as a link opened in the background does. With no tab open, the new
    /// one is active.
    pub fn open_background(&mut self, url: &str, private: bool) -> Result<String, ModelError> {
        let at = self.active_index().map_or(self.tabs.len(), |i| i + 1);
        let id = self.insert(at, url, String::new(), private)?;
        if self.active_id.is_none() {
            self.active_id = Some(id.clone());
        }
        Ok(id)
    }

    /// Brings back the tab closed last, where it was, and makes it active.
    /// `None` when no closed tab is kept.
    pub fn reopen(&mut self) -> Result<Option<String>, ModelError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(ModelError::TooManyTabs);
        }
        let Some(closed) = self.closed.pop() else {
            return Ok(None);
        };
        let at = closed.index.min(self.tabs.len());
        let id = self.insert(at, &closed.url, closed.title, closed.private)?;
        self.active_id = Some(id.clone());
        Ok(Some(id))
    }

    fn insert(
        &mut self,
        at: usize,
        url: &str,
        title: String,
        private: bool,
    ) -> Result<String, ModelError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(ModelError::TooManyTabs);
        }
        self.next_id += 1;
        let id = format!("t{}", self.next_id);
        self.tabs.insert(
            at.min(self.tabs.len()),
            Tab {
                id: id.clone(),
                url: url.to_owned(),
                title,
                loading: url != NEW_TAB_URL,
                progress: 0.0,
                can_go_back: false,
                can_go_forward: false,
                private,
                error: None,
                not_private: None,
            },
        );
        Ok(id)
    }

    /// Where the active tab is in the list.
    pub fn active_index(&self) -> Option<usize> {
        let active = self.active_id.as_deref()?;
        self.tabs.iter().position(|t| t.id == active)
    }

    /// Whether Reopen Closed Tab has a tab to bring back.
    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// The id of the tab at `index`.
    pub fn id_at(&self, index: usize) -> Option<&str> {
        self.tabs.get(index).map(|t| t.id.as_str())
    }

    /// Closes a tab. When it was active, its right neighbour (else its left)
    /// becomes active.
    pub fn close(&mut self, id: &str) -> Result<(), ModelError> {
        let index = self
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or(ModelError::UnknownTab)?;
        let tab = self.tabs.remove(index);
        let was_applet = crate::applet::is_applet_url(&tab.url);
        // A pane closing gives its room to the part beside it, whose first
        // pane takes the focus if the closed one had it; the last two
        // panes' closing ends the split.
        let partner = self.take_pane(id);
        if tab.url != NEW_TAB_URL {
            if self.closed.len() >= MAX_CLOSED {
                self.closed.remove(0);
            }
            self.closed.push(ClosedTab {
                url: tab.url,
                title: tab.title,
                private: tab.private,
                index,
            });
        }
        if self.active_id.as_deref() == Some(id) {
            // A closed applet goes back to what was before it; any other
            // tab's neighbour comes forward, never an applet.
            let back = if was_applet && partner.is_none() {
                self.return_target()
            } else {
                None
            };
            self.active_id = match (partner, back) {
                (Some(partner), _) => Some(partner),
                (None, Some(ReturnTo::Tab(id))) => Some(id),
                (None, Some(ReturnTo::Start)) => None,
                (None, None) => self.browsing_neighbour(index),
            };
        }
        Ok(())
    }

    /// The tab nearest `index` that is not an applet: right, then left.
    fn browsing_neighbour(&self, index: usize) -> Option<String> {
        let browsing = |t: &&Tab| !crate::applet::is_applet_url(&t.url);
        self.tabs
            .iter()
            .skip(index)
            .find(browsing)
            .or_else(|| self.tabs.iter().take(index).rev().find(browsing))
            .map(|t| t.id.clone())
    }

    /// Whether tab `id` shows an applet.
    pub fn is_applet_tab(&self, id: &str) -> bool {
        self.tab(id)
            .is_some_and(|t| crate::applet::is_applet_url(&t.url))
    }

    /// Whether the tab in front shows an applet.
    pub fn applet_in_front(&self) -> bool {
        self.active_id().is_some_and(|id| self.is_applet_tab(id))
    }

    /// Whether the applet in front fills the screen: it is not a pane of a
    /// split that shows. Only then has it the Back button and its keys.
    pub fn applet_alone(&self) -> bool {
        self.applet_in_front() && !self.split_shown()
    }

    /// The panes, shown or not.
    pub fn split(&self) -> Option<&PaneSplit> {
        self.split.as_ref()
    }

    /// Whether the panes show: the window holds every pane at its least
    /// size and one of them is in front, the focused pane.
    pub fn split_shown(&self) -> bool {
        match (&self.split, self.active_id.as_deref(), self.window) {
            (Some(split), Some(active), Some((w, h))) => split.contains(active) && split.fits(w, h),
            _ => false,
        }
    }

    /// Native gives the window's size on an iPad, `None` on an iPhone.
    /// Returns whether what the chrome hears changed: whether the panes
    /// show, and where one more could go.
    pub fn set_window(&mut self, window: Option<(f64, f64)>) -> bool {
        let before = (self.split_shown(), self.split_room());
        self.window = window.filter(|(w, h)| w.is_finite() && h.is_finite());
        before != (self.split_shown(), self.split_room())
    }

    /// Native gives where each pane shows while the panes show. Returns
    /// whether that changed.
    pub fn set_pane_rects(&mut self, rects: Vec<PaneRect>) -> bool {
        let changed = self.pane_rects != rects;
        self.pane_rects = rects;
        changed
    }

    /// Takes tab `id`'s pane out of the split; the tab stays open. Returns
    /// the pane that takes its room and, if `id` had the focus, the focus:
    /// the first pane of the part beside it, or the last pane left when the
    /// split ends.
    fn take_pane(&mut self, id: &str) -> Option<String> {
        let removed = self.split.as_mut()?.remove(id);
        match removed {
            Removed::NotIn => None,
            Removed::Kept { heir } => Some(heir),
            Removed::Ended { left } => {
                self.split = None;
                Some(left)
            }
        }
    }

    /// Opens tab `id` beside the tab in front, side by side.
    pub fn open_beside(&mut self, id: &str) -> Result<(), ModelError> {
        self.open_in_split(id, Place::Beside)
    }

    /// Opens tab `id` in a new pane `place`d after the tab in front, which
    /// keeps its pane; `id` becomes the focused pane. A pane already shows
    /// `id`: it takes the focus. Refused with no other tab in front, when
    /// one more pane would not fit, and when a split waits behind the tab in
    /// front that `id` is not a pane of.
    pub fn open_in_split(&mut self, id: &str, place: Place) -> Result<(), ModelError> {
        if self.tab(id).is_none() {
            return Err(ModelError::UnknownTab);
        }
        let focused = self
            .active_id
            .clone()
            .filter(|focused| focused != id)
            .ok_or(ModelError::NothingBeside)?;
        let window = self.window;
        match self.split.as_mut() {
            Some(split) if split.contains(&focused) => {
                if !split.contains(id) {
                    if !split.can_add(&focused, place, window) {
                        return Err(ModelError::NoRoom);
                    }
                    split.add(&focused, id, place);
                }
            }
            // The split waits behind the tab in front: a tab that is one of
            // its panes brings it back, focused there; any other is refused
            // so the panes are not thrown away.
            Some(split) => {
                if !split.contains(id) {
                    return Err(ModelError::SplitWaits);
                }
            }
            None => {
                let pair = PaneSplit::pair(&focused, id, place, split::EVEN)
                    .filter(|pair| self.pair_fits(pair))
                    .ok_or(ModelError::NoRoom)?;
                self.split = Some(pair);
            }
        }
        self.active_id = Some(id.to_owned());
        Ok(())
    }

    /// Opens applet `name` beside the tab in front: its tab when it has
    /// one, else a new one. The applet is a pane, not the whole screen.
    pub fn open_applet_beside(&mut self, name: &str) -> Result<String, ModelError> {
        self.open_applet_in_split(name, Place::Beside)
    }

    /// Opens applet `name` in a new pane `place`d after the tab in front.
    pub fn open_applet_in_split(&mut self, name: &str, place: Place) -> Result<String, ModelError> {
        let focused = self.active_id.clone().ok_or(ModelError::NothingBeside)?;
        if self.applet_tab(name) == Some(focused.as_str()) {
            return Err(ModelError::NothingBeside);
        }
        // Refused before a new applet tab is made for nothing.
        let room = self.split_room();
        let fits = match place {
            Place::Beside => room.beside,
            Place::Below => room.below,
        };
        let shown_already = self
            .applet_tab(name)
            .is_some_and(|tab| self.split.as_ref().is_some_and(|s| s.contains(tab)));
        let waits = self.split.as_ref().is_some_and(|s| !s.contains(&focused));
        if waits && !shown_already {
            return Err(ModelError::SplitWaits);
        }
        if self.window.is_some() && !fits && !shown_already {
            return Err(ModelError::NoRoom);
        }
        let id = self.applet_tab_or_new(name)?;
        self.open_in_split(&id, place)?;
        Ok(id)
    }

    /// Ends the split: the focused pane fills the page area. Returns
    /// whether there was one.
    pub fn close_split(&mut self) -> bool {
        self.split.take().is_some()
    }

    /// Closes tab `id`'s pane; the tab stays open, and the part beside the
    /// pane takes its room. When it had the focus, the pane that took its
    /// room takes it. Returns whether `id` was a pane.
    pub fn close_pane(&mut self, id: &str) -> bool {
        let Some(heir) = self.take_pane(id) else {
            return false;
        };
        if self.active_id.as_deref() == Some(id) {
            self.active_id = Some(heir);
        }
        true
    }

    /// Gives the focus to tab `id`'s pane of the split that shows. Returns
    /// whether the focus moved.
    pub fn focus_pane(&mut self, id: &str) -> bool {
        let pane = self.split_shown() && self.split.as_ref().is_some_and(|s| s.contains(id));
        if !pane || self.active_id.as_deref() == Some(id) {
            return false;
        }
        self.active_id = Some(id.to_owned());
        true
    }

    /// The pane before or after the focused one in reading order, while
    /// the panes show.
    pub fn cycle_pane(&self, forward: bool) -> Option<String> {
        if !self.split_shown() {
            return None;
        }
        let active = self.active_id.as_deref()?;
        self.split
            .as_ref()?
            .cycle(active, forward)
            .map(str::to_owned)
    }

    /// Sets the ratio of the divider at `path`. Returns whether it changed.
    pub fn set_split_ratio(&mut self, path: &[usize], ratio: f64) -> bool {
        self.split
            .as_mut()
            .is_some_and(|split| split.set_ratio(path, ratio))
    }

    /// The tab that shows applet `name`; one applet has one tab.
    pub fn applet_tab(&self, name: &str) -> Option<&str> {
        self.tabs
            .iter()
            .find(|t| crate::applet::applet_name_of(&t.url).as_deref() == Some(name))
            .map(|t| t.id.as_str())
    }

    /// Brings applet `name` to the front: its tab when it has one, else a
    /// new one, kept after every other tab. What was in front before is
    /// remembered for [`Self::leave_applet`]; going from one applet to
    /// another keeps what was before the first.
    pub fn open_applet(&mut self, name: &str) -> Result<String, ModelError> {
        let id = self.applet_tab_or_new(name)?;
        if !self.applet_in_front() {
            self.return_to = Some(match self.active_id.take() {
                Some(before) => ReturnTo::Tab(before),
                None => ReturnTo::Start,
            });
        }
        self.active_id = Some(id.clone());
        Ok(id)
    }

    /// Applet `name`'s tab, made after every other tab when it has none.
    fn applet_tab_or_new(&mut self, name: &str) -> Result<String, ModelError> {
        let url = format!("{}://{name}/", crate::applet::APPLET_SCHEME);
        if crate::applet::applet_name_of(&url).as_deref() != Some(name) {
            return Err(ModelError::NotAnApplet);
        }
        match self.applet_tab(name) {
            Some(id) => Ok(id.to_owned()),
            None => self.insert(self.tabs.len(), &url, String::new(), false),
        }
    }

    /// What leaving an applet goes back to, when it is still there.
    fn return_target(&self) -> Option<ReturnTo> {
        match self.return_to.as_ref()? {
            ReturnTo::Tab(id) if self.tab(id).is_some() && !self.is_applet_tab(id) => {
                Some(ReturnTo::Tab(id.clone()))
            }
            ReturnTo::Tab(_) => None,
            ReturnTo::Start => Some(ReturnTo::Start),
        }
    }

    /// Leaves the applet in front for what was in front before it. The
    /// applet's tab stays open, so its page keeps its state.
    pub fn leave_applet(&mut self) -> Leave {
        if !self.applet_alone() {
            return Leave::NotInApplet;
        }
        let target = self.return_target();
        self.return_to = None;
        match target {
            Some(ReturnTo::Tab(id)) => {
                self.active_id = Some(id.clone());
                Leave::Tab(id)
            }
            Some(ReturnTo::Start) => {
                self.active_id = None;
                Leave::Start
            }
            None => {
                self.active_id = None;
                Leave::Unknown
            }
        }
    }

    /// Leaves no tab in front, so the start page shows: a space with no
    /// tab of its own was switched to.
    pub fn deactivate(&mut self) {
        self.active_id = None;
    }

    pub fn activate(&mut self, id: &str) -> Result<(), ModelError> {
        if self.tab(id).is_none() {
            return Err(ModelError::UnknownTab);
        }
        self.active_id = Some(id.to_owned());
        Ok(())
    }

    /// Takes in what a page view reports. Returns whether the tab changed.
    pub fn apply_page(&mut self, id: &str, page: PageState) -> bool {
        let Ok(tab) = self.tab_mut(id) else {
            return false;
        };
        let before = tab.clone();
        if let Some(url) = page.url.filter(|url| !url.is_empty()) {
            tab.url = url;
        }
        tab.title = page.title;
        tab.loading = page.loading;
        // Whole steps of 5 % are enough for a bar and keep events few.
        tab.progress = if page.loading {
            (page.progress.clamp(0.0, 1.0) * 20.0).round() / 20.0
        } else {
            1.0
        };
        tab.can_go_back = page.can_go_back;
        tab.can_go_forward = page.can_go_forward;
        // A new load replaces a failure; the failure itself arrives after
        // its load has stopped.
        if page.loading {
            tab.error = None;
            tab.not_private = None;
        }
        *tab != before
    }

    /// Tab `id` did not open `url`, a page without https its room warns
    /// about: the chrome shows the notice. Returns whether the tab changed.
    pub fn warn_not_private(&mut self, id: &str, url: &str) -> bool {
        let Ok(tab) = self.tab_mut(id) else {
            return false;
        };
        let before = tab.clone();
        tab.not_private = Some(url.to_owned());
        tab.error = None;
        tab.loading = false;
        tab.progress = 1.0;
        *tab != before
    }

    /// The person leaves the notice of tab `id`: the page under it shows
    /// again at `shown`, the address its view holds, or the start page
    /// when it holds none. Returns the address the notice was for.
    pub fn leave_not_private(&mut self, id: &str, shown: Option<&str>) -> Option<String> {
        let tab = self.tab_mut(id).ok()?;
        let refused = tab.not_private.take()?;
        match shown.filter(|url| !url.is_empty() && *url != "about:blank") {
            Some(url) => url.clone_into(&mut tab.url),
            None => {
                tab.url = NEW_TAB_URL.to_owned();
                tab.title = String::new();
                tab.can_go_back = false;
                tab.can_go_forward = false;
            }
        }
        Some(refused)
    }

    /// Notes why tab `id`'s load failed. Returns whether the tab changed.
    pub fn fail_load(&mut self, id: &str, error: &str) -> bool {
        let Ok(tab) = self.tab_mut(id) else {
            return false;
        };
        let changed = tab.error.as_deref() != Some(error) || tab.loading;
        tab.error = Some(error.to_owned());
        tab.loading = false;
        tab.progress = 1.0;
        changed
    }

    /// The tabs to keep across a relaunch: every tab but the private ones.
    pub fn saved_tabs(&self) -> SavedTabs {
        let kept: Vec<&Tab> = self.tabs.iter().filter(|t| !t.private).collect();
        let active = self
            .active_id
            .as_deref()
            .and_then(|a| kept.iter().position(|t| t.id == a));
        let index = |id: &str| kept.iter().position(|t| t.id == id);
        let split = self
            .split
            .as_ref()
            .and_then(|split| split.to_saved(&index))
            .map(|tree| {
                let (left, right, ratio) = tree.first_two();
                SavedSplit {
                    left,
                    right,
                    ratio,
                    tree: Some(tree),
                }
            });
        SavedTabs {
            tabs: kept
                .into_iter()
                .map(|t| SavedTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                })
                .collect(),
            active,
            split,
        }
    }

    /// Opens the saved tabs, after any already open. Tabs whose address
    /// cannot be loaded are skipped. None of them loads until shown.
    pub fn restore(&mut self, saved: SavedTabs) {
        let mut active = None;
        // The id each saved tab got, for the split.
        let mut made: Vec<Option<String>> = vec![None; saved.tabs.len()];
        for (index, tab) in saved.tabs.into_iter().enumerate() {
            if self.tabs.len() >= MAX_TABS {
                break;
            }
            if tab.url.len() > MAX_SAVED_TEXT
                || tab.title.len() > MAX_SAVED_TEXT
                || !restorable(&tab.url)
            {
                continue;
            }
            // One applet has one tab.
            if crate::applet::applet_name_of(&tab.url)
                .is_some_and(|name| self.applet_tab(&name).is_some())
            {
                continue;
            }
            self.next_id += 1;
            let id = format!("t{}", self.next_id);
            if saved.active == Some(index) {
                active = Some(id.clone());
            }
            made[index] = Some(id.clone());
            self.tabs.push(Tab {
                id,
                url: tab.url,
                title: tab.title,
                loading: false,
                progress: 0.0,
                can_go_back: false,
                can_go_forward: false,
                private: false,
                error: None,
                not_private: None,
            });
        }
        self.active_id = active
            .or_else(|| self.active_id.clone())
            .or_else(|| self.tabs.last().map(|t| t.id.clone()));
        if self.split.is_none() {
            let id = |index: usize| made.get(index).cloned().flatten();
            self.split = saved
                .split
                .and_then(|kept| match (kept.tree, kept.left, kept.right) {
                    (Some(tree), _, _) => PaneSplit::from_saved(&tree, &id),
                    (None, Some(left), Some(right)) => {
                        PaneSplit::two(&id(left)?, &id(right)?, kept.ratio.unwrap_or(split::EVEN))
                    }
                    _ => None,
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(model: &Model) -> Vec<&str> {
        model.tabs.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn this_device_shows_its_chosen_name_or_what_it_is() {
        let mut model = Model::default();
        assert_eq!(model.snapshot().device_name, None, "nothing known yet");
        model.device = Some("iPad".into());
        assert_eq!(model.snapshot().device_name.as_deref(), Some("iPad"));
        model.device_name = Some("Sofa".into());
        assert_eq!(model.snapshot().device_name.as_deref(), Some("Sofa"));
        assert_eq!(
            model.snapshot().device.as_deref(),
            Some("iPad"),
            "kind stays"
        );
    }

    #[test]
    fn open_inserts_after_the_active_tab_and_activates_it() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        let b = model.open("https://b.test/", false).unwrap();
        model.activate(&a).unwrap();
        let c = model.open(NEW_TAB_URL, true).unwrap();
        assert_eq!(ids(&model), [a.as_str(), c.as_str(), b.as_str()]);
        assert_eq!(model.active_id(), Some(c.as_str()));
        let tab = model.tab(&c).unwrap();
        assert!(tab.private);
        assert!(!tab.loading);
    }

    #[test]
    fn close_cases() {
        // (name, tabs to open, tab index to activate, tab index to close, expected active index after)
        let cases = [
            ("active middle picks right", 3, 1, 1, Some(1)),
            ("active last picks left", 3, 2, 2, Some(1)),
            ("inactive keeps active", 3, 0, 2, Some(0)),
            ("only tab leaves none", 1, 0, 0, None),
        ];
        for (name, count, active, close, expected) in cases {
            let mut model = Model::default();
            let opened: Vec<String> = (0..count)
                .map(|i| model.open(&format!("https://{i}.test/"), false).unwrap())
                .collect();
            model.activate(&opened[active]).unwrap();
            model.close(&opened[close]).unwrap();
            let expected_id = expected.map(|i: usize| model.tabs[i].id.clone());
            assert_eq!(model.active_id().map(str::to_owned), expected_id, "{name}");
        }
    }

    #[test]
    fn deactivate_shows_the_start_page_and_keeps_every_tab() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        model.deactivate();
        assert_eq!(model.active_id(), None);
        assert_eq!(ids(&model), [a.as_str()]);
        assert_eq!(model.saved_tabs().active, None);
        model.activate(&a).unwrap();
        assert_eq!(model.active_id(), Some(a.as_str()));
    }

    #[test]
    fn unknown_ids_are_refused() {
        let mut model = Model::default();
        assert_eq!(model.close("t9"), Err(ModelError::UnknownTab));
        assert_eq!(model.activate("t9"), Err(ModelError::UnknownTab));
        assert!(model.tab_mut("t9").is_err());
    }

    #[test]
    fn saved_tabs_skip_private_tabs_and_restore_in_order() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        model.open("https://secret.test/", true).unwrap();
        let c = model.open("https://c.test/", false).unwrap();
        model.tab_mut(&a).unwrap().title = "A".into();
        model.activate(&c).unwrap();
        let saved = model.saved_tabs();
        assert_eq!(saved.active, Some(1));
        assert_eq!(saved.tabs.len(), 2);
        assert!(saved.tabs.iter().all(|t| !t.url.contains("secret")));

        let json = serde_json::to_string(&saved).unwrap();
        let mut restored = Model::default();
        restored.restore(serde_json::from_str(&json).unwrap());
        let urls: Vec<&str> = restored.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://a.test/", "https://c.test/"]);
        assert_eq!(restored.tabs[0].title, "A");
        assert_eq!(
            restored.active_id().map(str::to_owned),
            Some(restored.tabs[1].id.clone())
        );
        assert!(restored.tabs.iter().all(|t| !t.loading));
    }

    #[test]
    fn restore_skips_addresses_that_cannot_load() {
        let saved = SavedTabs {
            tabs: [
                "javascript:alert(1)",
                "file:///etc/hosts",
                "about:blank",
                "https://ok.test/",
            ]
            .into_iter()
            .map(|url| SavedTab {
                url: url.into(),
                title: String::new(),
            })
            .collect(),
            active: Some(0),
            split: None,
        };
        let mut model = Model::default();
        model.restore(saved);
        let urls: Vec<&str> = model.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["about:blank", "https://ok.test/"]);
        // The saved active tab was skipped; the last one is shown.
        assert_eq!(model.active_id(), Some(model.tabs[1].id.as_str()));
    }

    #[test]
    fn apply_page_reports_changes_only() {
        let mut model = Model::default();
        let id = model.open("https://a.test/", false).unwrap();
        let page = PageState {
            url: Some("https://a.test/next".into()),
            title: "Next".into(),
            loading: true,
            progress: 0.42,
            can_go_back: true,
            can_go_forward: false,
        };
        assert!(model.apply_page(&id, page.clone()));
        let tab = model.tab(&id).unwrap();
        assert_eq!(tab.url, "https://a.test/next");
        assert!((tab.progress - 0.4).abs() < f64::EPSILON);
        assert!(!model.apply_page(&id, page.clone()));
        assert!(!model.apply_page("t99", page.clone()));
        let done = PageState {
            url: None,
            loading: false,
            ..page
        };
        assert!(model.apply_page(&id, done));
        let tab = model.tab(&id).unwrap();
        assert_eq!(tab.url, "https://a.test/next");
        assert!((tab.progress - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_failed_load_holds_until_the_next_load_starts() {
        let mut model = Model::default();
        let id = model.open("http://down.test/", false).unwrap();
        assert!(model.fail_load(&id, "offline"));
        assert!(!model.fail_load(&id, "offline"));
        let tab = model.tab(&id).unwrap();
        assert_eq!(tab.error.as_deref(), Some("offline"));
        assert!(!tab.loading);
        let stopped = PageState {
            url: None,
            title: String::new(),
            loading: false,
            progress: 1.0,
            can_go_back: false,
            can_go_forward: false,
        };
        model.apply_page(&id, stopped.clone());
        assert!(model.tab(&id).unwrap().error.is_some(), "a stop keeps it");
        model.apply_page(
            &id,
            PageState {
                loading: true,
                ..stopped
            },
        );
        assert!(
            model.tab(&id).unwrap().error.is_none(),
            "a new load clears it"
        );
    }

    #[test]
    fn the_notice_before_a_page_without_https_holds_until_left_or_a_new_load() {
        let mut model = Model::default();
        let id = model.open("https://news.test/", false).unwrap();
        assert!(model.warn_not_private(&id, "http://plain.test/a"));
        assert!(!model.warn_not_private(&id, "http://plain.test/a"));
        let tab = model.tab(&id).unwrap();
        assert_eq!(tab.not_private.as_deref(), Some("http://plain.test/a"));
        assert!(!tab.loading);
        assert!(tab.error.is_none());
        let stopped = PageState {
            url: None,
            title: String::new(),
            loading: false,
            progress: 1.0,
            can_go_back: true,
            can_go_forward: false,
        };
        model.apply_page(&id, stopped.clone());
        assert!(
            model.tab(&id).unwrap().not_private.is_some(),
            "a stop keeps it"
        );
        model.apply_page(
            &id,
            PageState {
                loading: true,
                ..stopped
            },
        );
        assert!(
            model.tab(&id).unwrap().not_private.is_none(),
            "a new load clears it"
        );

        // Leaving shows the page under it, or the start page when the view
        // holds none.
        model.warn_not_private(&id, "http://plain.test/a");
        assert_eq!(
            model.leave_not_private(&id, Some("https://news.test/")),
            Some("http://plain.test/a".to_owned())
        );
        let tab = model.tab(&id).unwrap();
        assert_eq!(tab.url, "https://news.test/");
        assert!(tab.not_private.is_none());
        assert_eq!(model.leave_not_private(&id, None), None, "nothing to leave");
        for shown in [None, Some(""), Some("about:blank")] {
            model.warn_not_private(&id, "http://plain.test/a");
            assert!(model.leave_not_private(&id, shown).is_some());
            assert_eq!(model.tab(&id).unwrap().url, NEW_TAB_URL, "{shown:?}");
        }
        assert!(!model.warn_not_private("missing", "http://plain.test/"));
    }

    #[test]
    fn open_background_keeps_the_active_tab() {
        let mut model = Model::default();
        let first = model.open_background("https://a.test/", false).unwrap();
        assert_eq!(
            model.active_id(),
            Some(first.as_str()),
            "no tab: it is active"
        );
        let b = model.open("https://b.test/", false).unwrap();
        let c = model.open("https://c.test/", false).unwrap();
        model.activate(&b).unwrap();
        let back = model.open_background("https://link.test/", true).unwrap();
        assert_eq!(model.active_id(), Some(b.as_str()));
        assert_eq!(
            ids(&model),
            [first.as_str(), b.as_str(), back.as_str(), c.as_str()]
        );
        let tab = model.tab(&back).unwrap();
        assert!(tab.private && tab.loading);
    }

    #[test]
    fn reopen_brings_back_the_last_closed_tab_where_it_was() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        let b = model.open("https://b.test/", true).unwrap();
        let c = model.open("https://c.test/", false).unwrap();
        model.tab_mut(&b).unwrap().title = "B".into();
        model.close(&b).unwrap();
        let blank = model.open(NEW_TAB_URL, false).unwrap();
        model.close(&blank).unwrap();
        model.activate(&a).unwrap();

        assert!(model.can_reopen());
        let back = model.reopen().unwrap().expect("a closed tab");
        assert_eq!(model.active_id(), Some(back.as_str()));
        assert_eq!(ids(&model), [a.as_str(), back.as_str(), c.as_str()]);
        let tab = model.tab(&back).unwrap();
        assert_eq!(tab.url, "https://b.test/");
        assert_eq!(tab.title, "B");
        assert!(tab.private && tab.loading);
        // A blank tab is not kept, so nothing is left.
        assert!(!model.can_reopen());
        assert_eq!(model.reopen(), Ok(None));
    }

    #[test]
    fn reopen_cases() {
        // (name, tabs opened, closed in this order, expected reopened urls in order)
        let cases: [(&str, usize, Vec<usize>, Vec<&str>); 3] = [
            (
                "newest first",
                3,
                vec![0, 2],
                vec!["https://2.test/", "https://0.test/"],
            ),
            (
                "index past the end goes last",
                2,
                vec![1, 0],
                vec!["https://0.test/", "https://1.test/"],
            ),
            ("nothing closed", 2, vec![], vec![]),
        ];
        for (name, count, close, expected) in cases {
            let mut model = Model::default();
            let opened: Vec<String> = (0..count)
                .map(|i| model.open(&format!("https://{i}.test/"), false).unwrap())
                .collect();
            for index in close {
                model.close(&opened[index]).unwrap();
            }
            let mut got = Vec::new();
            while let Some(id) = model.reopen().unwrap() {
                got.push(model.tab(&id).unwrap().url.clone());
            }
            assert_eq!(got, expected, "{name}");
        }
    }

    #[test]
    fn closed_tabs_are_bounded() {
        let mut model = Model::default();
        for i in 0..MAX_CLOSED + 5 {
            let id = model.open(&format!("https://{i}.test/"), false).unwrap();
            model.close(&id).unwrap();
        }
        let mut reopened = 0;
        while model.reopen().unwrap().is_some() {
            reopened += 1;
        }
        assert_eq!(reopened, MAX_CLOSED);
        assert_eq!(model.tab_count(), MAX_CLOSED);
        // The oldest five were dropped: the last reopened is tab 5.
        assert_eq!(
            model.tab(model.id_at(0).unwrap()).unwrap().url,
            "https://5.test/"
        );
    }

    #[test]
    fn reopen_stops_at_the_cap() {
        let mut model = Model::default();
        let closing = model.open("https://gone.test/", false).unwrap();
        model.close(&closing).unwrap();
        for _ in 0..MAX_TABS {
            model.open(NEW_TAB_URL, false).unwrap();
        }
        assert_eq!(model.reopen(), Err(ModelError::TooManyTabs));
        assert_eq!(model.tab_count(), MAX_TABS);
    }

    #[test]
    fn active_index_and_id_at() {
        let mut model = Model::default();
        assert_eq!(model.active_index(), None);
        let a = model.open("https://a.test/", false).unwrap();
        let b = model.open("https://b.test/", false).unwrap();
        assert_eq!(model.active_index(), Some(1));
        assert_eq!(model.id_at(0), Some(a.as_str()));
        assert_eq!(model.id_at(1), Some(b.as_str()));
        assert_eq!(model.id_at(2), None);
    }

    const LARA: &str = "applet://lara/";

    #[test]
    fn an_applet_fills_the_screen_in_either_page_layout_and_can_be_left() {
        use crate::contract::PageLayout;
        for layout in [PageLayout::Whole, PageLayout::Standard] {
            let mut model = Model::default();
            model.settings.page_layout = layout;
            let page = model.open("https://a.test/", false).unwrap();
            model.open_applet("lara").unwrap();
            // Alone in front: native gives it the bare whole screen, and its
            // button is the Back button, whatever the page layout says.
            assert!(model.applet_alone(), "{layout:?}");
            assert_eq!(model.leave_applet(), Leave::Tab(page), "{layout:?}");
            assert!(!model.applet_alone(), "{layout:?}: a page in front");
        }
    }

    #[test]
    fn an_applet_has_one_tab_reused_on_open() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        let b = model.open("https://b.test/", false).unwrap();
        model.activate(&a).unwrap();
        let lara = model.open_applet("lara").unwrap();
        // Kept after every other tab, not beside the one in front.
        assert_eq!(ids(&model), [a.as_str(), b.as_str(), lara.as_str()]);
        assert_eq!(model.tab(&lara).unwrap().url, LARA);
        assert!(model.applet_in_front());
        assert_eq!(model.leave_applet(), Leave::Tab(a.clone()));
        model.activate(&b).unwrap();
        assert_eq!(model.open_applet("lara").unwrap(), lara, "the same tab");
        assert_eq!(model.tab_count(), 3);
        assert_eq!(model.applet_tab("lara"), Some(lara.as_str()));
        assert_eq!(model.applet_tab("other"), None);
        assert_eq!(
            model.open_applet("Not An Applet"),
            Err(ModelError::NotAnApplet)
        );
        assert_eq!(model.open_applet("lara/x"), Err(ModelError::NotAnApplet));
    }

    #[test]
    fn leave_applet_cases() {
        // (name, what is in front before: None the start page, open a second
        // applet first, close the tab before leaving, expected)
        enum Before {
            Tab,
            Start,
        }
        let cases = [
            ("back to the tab", Before::Tab, false, false, "tab"),
            (
                "back to the start page",
                Before::Start,
                false,
                false,
                "start",
            ),
            (
                "applet to applet keeps the first place",
                Before::Tab,
                true,
                false,
                "tab",
            ),
            (
                "the tab before was closed",
                Before::Tab,
                false,
                true,
                "unknown",
            ),
        ];
        for (name, before, second, close, expected) in cases {
            let mut model = Model::default();
            let a = model.open("https://a.test/", false).unwrap();
            if matches!(before, Before::Start) {
                model.deactivate();
            }
            model.open_applet("lara").unwrap();
            if second {
                model.open_applet("notes").unwrap();
            }
            if close {
                model.close(&a).unwrap();
            }
            let got = model.leave_applet();
            let want = match expected {
                "tab" => Leave::Tab(a.clone()),
                "start" => Leave::Start,
                _ => Leave::Unknown,
            };
            assert_eq!(got, want, "{name}");
            assert!(!model.applet_in_front(), "{name}");
            // The applet tabs stay open.
            assert!(model.applet_tab("lara").is_some(), "{name}");
            assert_eq!(model.leave_applet(), Leave::NotInApplet, "{name}");
        }
    }

    #[test]
    fn an_applet_restored_at_launch_has_no_place_to_return_to() {
        let mut model = Model::default();
        model.restore(SavedTabs {
            tabs: ["https://a.test/", LARA, LARA, "applet://notes/"]
                .into_iter()
                .map(|url| SavedTab {
                    url: url.into(),
                    title: String::new(),
                })
                .collect(),
            active: Some(1),
            split: None,
        });
        let urls: Vec<&str> = model.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://a.test/", LARA, "applet://notes/"],
            "one tab each"
        );
        assert!(model.applet_in_front());
        assert_eq!(model.leave_applet(), Leave::Unknown);
        assert_eq!(model.active_id(), None);
    }

    #[test]
    fn closing_tabs_never_brings_an_applet_forward() {
        let mut model = Model::default();
        let a = model.open("https://a.test/", false).unwrap();
        let b = model.open("https://b.test/", false).unwrap();
        let lara = model.open_applet("lara").unwrap();
        // Closing the applet goes back to what was before it.
        model.close(&lara).unwrap();
        assert_eq!(model.active_id(), Some(b.as_str()));
        model.open_applet("lara").unwrap();
        model.activate(&b).unwrap();
        // The last web tab closes: its left neighbour comes forward, not
        // the applet on its right.
        model.close(&b).unwrap();
        assert_eq!(model.active_id(), Some(a.as_str()));
        model.close(&a).unwrap();
        assert_eq!(model.active_id(), None, "only the applet is left");
        assert_eq!(model.tab_count(), 1);
    }

    fn web(model: &mut Model, n: usize) -> Vec<String> {
        (0..n)
            .map(|i| model.open(&format!("https://{i}.test/"), false).unwrap())
            .collect()
    }

    /// An 11-inch iPad's window, in landscape and upright.
    const LANDSCAPE: (f64, f64) = (1210.0, 834.0);
    const UPRIGHT: (f64, f64) = (834.0, 1210.0);

    /// A model in a landscape iPad window, room for four panes.
    fn wide() -> Model {
        let mut model = Model::default();
        model.set_window(Some(LANDSCAPE));
        model
    }

    #[test]
    fn open_beside_puts_two_tabs_side_by_side_and_focuses_the_new_one() {
        let mut model = wide();
        let tabs = web(&mut model, 3);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[2]).unwrap();
        let split = model.split().unwrap();
        assert_eq!(split.tabs(), [tabs[0].as_str(), tabs[2].as_str()]);
        assert_eq!(
            model.active_id(),
            Some(tabs[2].as_str()),
            "the focused pane"
        );
        assert!(model.split_shown());
        // Beside again from the focused pane: a third pane, after it.
        model.open_beside(&tabs[1]).unwrap();
        assert_eq!(
            model.split().unwrap().tabs(),
            [tabs[0].as_str(), tabs[2].as_str(), tabs[1].as_str()]
        );
        assert_eq!(model.active_id(), Some(tabs[1].as_str()));
        // A pane already: it only takes the focus.
        model.open_beside(&tabs[0]).unwrap();
        assert_eq!(model.split().unwrap().count(), 3);
        assert_eq!(model.active_id(), Some(tabs[0].as_str()));
        // Refusals: the tab in front itself, an unknown tab, nothing in front.
        assert_eq!(model.open_beside(&tabs[0]), Err(ModelError::NothingBeside));
        assert_eq!(model.open_beside("t99"), Err(ModelError::UnknownTab));
        model.deactivate();
        assert_eq!(model.open_beside(&tabs[1]), Err(ModelError::NothingBeside));
    }

    #[test]
    fn up_to_four_panes_beside_and_below_while_they_fit() {
        let mut model = wide();
        let tabs = web(&mut model, 6);
        model.activate(&tabs[0]).unwrap();
        model.open_in_split(&tabs[1], Place::Below).unwrap();
        model.open_in_split(&tabs[2], Place::Beside).unwrap();
        model.activate(&tabs[0]).unwrap();
        model.open_in_split(&tabs[3], Place::Beside).unwrap();
        assert_eq!(
            model.split().unwrap().tabs(),
            [&tabs[0], &tabs[3], &tabs[1], &tabs[2]].map(String::as_str)
        );
        assert_eq!(
            model.snapshot().split_room,
            SplitRoom::default(),
            "four is the most"
        );
        assert_eq!(
            model.open_in_split(&tabs[4], Place::Below),
            Err(ModelError::NoRoom)
        );
        assert_eq!(
            model.active_id(),
            Some(tabs[3].as_str()),
            "a refusal changes nothing"
        );
        // Upright, two side by side are all the width holds; stacked fit.
        let mut model = Model::default();
        model.set_window(Some(UPRIGHT));
        let tabs = web(&mut model, 3);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        let room = model.snapshot().split_room;
        assert!(!room.beside && room.below, "{room:?}");
        assert_eq!(model.open_beside(&tabs[2]), Err(ModelError::NoRoom));
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        // A Split View half offers no pane at all.
        let mut model = Model::default();
        model.set_window(Some((605.0, 834.0)));
        let tabs = web(&mut model, 2);
        model.activate(&tabs[0]).unwrap();
        assert_eq!(model.snapshot().split_room, SplitRoom::default());
        assert_eq!(model.open_beside(&tabs[1]), Err(ModelError::NoRoom));
        // An iPhone neither.
        let mut phone = Model::default();
        phone.set_window(None);
        web(&mut phone, 2);
        assert_eq!(phone.snapshot().split_room, SplitRoom::default());
    }

    #[test]
    fn split_shown_cases() {
        // (name, window, tab in front: index or None, expected)
        let cases = [
            ("a pane in front", Some(LANDSCAPE), Some(0), true),
            ("the other pane in front", Some(LANDSCAPE), Some(1), true),
            (
                "a tab outside the split in front",
                Some(LANDSCAPE),
                Some(2),
                false,
            ),
            ("the start page in front", Some(LANDSCAPE), None, false),
            ("a narrow window", Some((605.0, 834.0)), Some(0), false),
            ("an iPhone", None, Some(0), false),
        ];
        for (name, window, front, expected) in cases {
            let mut model = wide();
            let tabs = web(&mut model, 3);
            model.activate(&tabs[0]).unwrap();
            model.open_beside(&tabs[1]).unwrap();
            model.set_window(window);
            match front {
                Some(index) => model.activate(&tabs[index]).unwrap(),
                None => model.deactivate(),
            }
            assert_eq!(model.split_shown(), expected, "{name}");
            assert_eq!(
                model.snapshot().split.map(|split| split.shown),
                Some(expected),
                "{name}"
            );
            // The split stays until it is closed.
            assert!(model.split().is_some(), "{name}");
        }
    }

    #[test]
    fn set_window_says_when_what_the_chrome_hears_changes() {
        let mut model = wide();
        let tabs = web(&mut model, 2);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        assert!(
            !model.set_window(Some((1200.0, 830.0))),
            "a little smaller: the same"
        );
        assert!(model.set_window(Some((605.0, 834.0))), "too narrow: hidden");
        assert!(model.set_window(Some(LANDSCAPE)), "wide again: shown");
        assert!(
            model.set_window(Some((f64::NAN, 1.0))),
            "an odd size is no window"
        );
        assert!(!model.split_shown());
    }

    #[test]
    fn the_chrome_hears_where_each_pane_shows_while_they_show() {
        let mut model = wide();
        let tabs = web(&mut model, 3);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        let rects = vec![PaneRect {
            id: tabs[0].clone(),
            x: 0.0,
            y: 0.0,
            width: 601.0,
            height: 834.0,
        }];
        assert!(model.set_pane_rects(rects.clone()));
        assert!(!model.set_pane_rects(rects.clone()));
        let view = model.snapshot().split.unwrap();
        assert_eq!(view.panes, [tabs[0].as_str(), tabs[1].as_str()]);
        assert_eq!(view.rects, rects);
        model.activate(&tabs[2]).unwrap();
        assert!(
            model.snapshot().split.unwrap().rects.is_empty(),
            "not shown"
        );
    }

    #[test]
    fn focus_moves_between_panes_only_while_the_split_shows() {
        let mut model = wide();
        let tabs = web(&mut model, 4);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        assert!(model.focus_pane(&tabs[0]));
        assert_eq!(model.active_id(), Some(tabs[0].as_str()));
        assert!(!model.focus_pane(&tabs[0]), "already focused");
        assert!(!model.focus_pane(&tabs[3]), "no pane");
        assert_eq!(model.cycle_pane(true), Some(tabs[1].clone()));
        assert_eq!(model.cycle_pane(false), Some(tabs[2].clone()), "wraps");
        model.activate(&tabs[3]).unwrap();
        assert!(!model.focus_pane(&tabs[0]), "not shown");
        assert_eq!(model.cycle_pane(true), None, "not shown");
        assert_eq!(model.active_id(), Some(tabs[3].as_str()));
    }

    #[test]
    fn closing_a_pane_gives_its_room_and_the_focus_to_the_part_beside_it() {
        // (name, close the focused pane, expected in front after)
        for focused in [true, false] {
            let mut model = wide();
            let tabs = web(&mut model, 4);
            model.activate(&tabs[0]).unwrap();
            model.open_beside(&tabs[3]).unwrap();
            let closing = if focused { &tabs[3] } else { &tabs[0] };
            model.close(closing).unwrap();
            assert!(model.split().is_none(), "focused {focused}");
            let expected = if focused { &tabs[0] } else { &tabs[3] };
            assert_eq!(
                model.active_id(),
                Some(expected.as_str()),
                "focused {focused}: the pane beside, not a neighbour"
            );
        }
        // Of three, closing one keeps two; the focus goes to the pane that
        // took the room.
        let mut model = wide();
        let tabs = web(&mut model, 4);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        model.close(&tabs[2]).unwrap();
        assert_eq!(
            model.split().unwrap().tabs(),
            [tabs[0].as_str(), tabs[1].as_str()]
        );
        assert_eq!(model.active_id(), Some(tabs[1].as_str()));
        // Closing a tab outside the split keeps it.
        model.close(&tabs[3]).unwrap();
        assert!(model.split().is_some());
        assert!(model.close_split());
        assert!(!model.close_split());
        assert_eq!(model.active_id(), Some(tabs[1].as_str()));
    }

    #[test]
    fn close_pane_takes_one_pane_out_and_keeps_its_tab() {
        let mut model = wide();
        let tabs = web(&mut model, 3);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        // A pane that is not focused: the focus stays.
        assert!(model.close_pane(&tabs[0]));
        assert_eq!(model.active_id(), Some(tabs[2].as_str()));
        assert_eq!(
            model.split().unwrap().tabs(),
            [tabs[1].as_str(), tabs[2].as_str()]
        );
        // The focused one: the pane that takes its room takes the focus,
        // and the last two make no split.
        assert!(model.close_pane(&tabs[2]));
        assert!(model.split().is_none());
        assert_eq!(model.active_id(), Some(tabs[1].as_str()));
        assert_eq!(model.tab_count(), 3, "every tab stays open");
        assert!(!model.close_pane(&tabs[1]), "no split");
    }

    #[test]
    fn an_applet_beside_a_page_is_a_pane_not_the_whole_screen() {
        let mut model = wide();
        let tabs = web(&mut model, 2);
        model.activate(&tabs[0]).unwrap();
        let lara = model.open_applet_beside("lara").unwrap();
        assert_eq!(
            model.split().unwrap().tabs(),
            [tabs[0].as_str(), lara.as_str()]
        );
        assert!(model.applet_in_front());
        assert!(!model.applet_alone(), "a pane, not the whole screen");
        // The Back rule is for an applet alone.
        assert_eq!(model.leave_applet(), Leave::NotInApplet);
        // Beside itself is refused; another applet's tab goes below.
        assert_eq!(
            model.open_applet_beside("lara"),
            Err(ModelError::NothingBeside)
        );
        assert_eq!(
            model.open_applet_beside("Not An Applet"),
            Err(ModelError::NotAnApplet)
        );
        let notes = model.open_applet_in_split("notes", Place::Below).unwrap();
        assert_eq!(model.split().unwrap().count(), 3);
        assert!(model.close_pane(&notes));
        assert_eq!(model.active_id(), Some(lara.as_str()), "its room's heir");
        // A narrow window shows the applet alone: it has its Back button.
        model.set_window(Some((605.0, 834.0)));
        assert!(model.applet_alone());
        model.set_window(Some(LANDSCAPE));
        // Opening it alone from the switcher while a page of the split is
        // in front reuses its tab, which is in the split: the split shows.
        model.activate(&tabs[0]).unwrap();
        assert_eq!(model.open_applet("lara").unwrap(), lara);
        assert!(model.split_shown() && !model.applet_alone());
        // Another applet opened alone fills the screen; Back goes to the pane
        // that was focused, and the split shows again.
        model.open_applet("notes").unwrap();
        assert!(model.applet_alone());
        assert!(!model.focus_pane(&tabs[0]), "the split is not shown");
        assert_eq!(model.leave_applet(), Leave::Tab(tabs[0].clone()));
        assert!(model.split_shown());
        // With nothing in front, nothing to go beside.
        model.deactivate();
        assert_eq!(
            model.open_applet_beside("notes"),
            Err(ModelError::NothingBeside)
        );
    }

    #[test]
    fn an_applet_is_not_made_for_a_pane_with_no_room() {
        let mut model = Model::default();
        model.set_window(Some(UPRIGHT));
        let tabs = web(&mut model, 2);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        assert_eq!(model.open_applet_beside("lara"), Err(ModelError::NoRoom));
        assert_eq!(model.applet_tab("lara"), None, "no tab made for nothing");
    }

    #[test]
    fn the_split_is_saved_and_restored() {
        let mut model = wide();
        let tabs = web(&mut model, 4);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[2]).unwrap();
        model.open_in_split(&tabs[3], Place::Below).unwrap();
        assert!(model.set_split_ratio(&[], 0.3));
        assert!(!model.set_split_ratio(&[], 0.3));
        assert!(model.set_split_ratio(&[1], 0.7));
        let saved = model.saved_tabs();
        assert!(saved.split.as_ref().unwrap().tree.is_some());
        // Through the file's JSON, as a relaunch reads it.
        let json = serde_json::to_string(&saved).unwrap();
        let read: SavedTabs = serde_json::from_str(&json).unwrap();
        let mut back = wide();
        back.restore(read);
        let split = back.split().expect("restored");
        let urls: Vec<&str> = split
            .tabs()
            .into_iter()
            .map(|id| back.tab(id).unwrap().url.as_str())
            .collect();
        assert_eq!(
            urls,
            ["https://0.test/", "https://2.test/", "https://3.test/"]
        );
        assert!((split.ratio(&[]).unwrap() - 0.3).abs() < 1e-9);
        assert!((split.ratio(&[1]).unwrap() - 0.7).abs() < 1e-9);
        assert!(back.split_shown(), "the focused pane is in front again");
        // A file from before splits has none.
        let old: SavedTabs =
            serde_json::from_str(r#"{"tabs":[{"url":"https://a.test/","title":""}],"active":0}"#)
                .unwrap();
        assert_eq!(old.split, None);
        assert!(!json.is_empty() && !serde_json::to_string(&old).unwrap().contains("split"));
    }

    #[test]
    fn a_bad_split_in_the_tabs_file_keeps_every_tab() {
        for split in [
            r#"{"tree":{"unknown":1}}"#,
            r#"{"tree":{"leaf":-1}}"#,
            r#"{"left":0,"right":1,"ratio":null,"tree":{"branch":{"below":false,"ratio":null,"a":{"leaf":0},"b":{"leaf":1}}}}"#,
            r#""not a split""#,
            "7",
        ] {
            let json = format!(
                r#"{{"tabs":[{{"url":"https://a.test/","title":""}},{{"url":"https://b.test/","title":""}}],"active":1,"split":{split}}}"#
            );
            let read: SavedTabs = serde_json::from_str(&json).expect(split);
            assert_eq!(read.tabs.len(), 2, "{split}");
            assert_eq!(read.active, Some(1), "{split}");
            assert_eq!(read.split, None, "{split}");
        }
    }

    #[test]
    fn a_kept_tree_still_names_two_panes_for_an_older_build() {
        let mut model = wide();
        let tabs = web(&mut model, 3);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        assert!(model.set_split_ratio(&[], 0.3));
        let json = serde_json::to_value(model.saved_tabs()).unwrap();
        let split = &json["split"];
        assert_eq!(split["left"], 0);
        assert_eq!(split["right"], 1);
        assert!((split["ratio"].as_f64().unwrap() - 0.3).abs() < 1e-9);
        assert!(split["tree"].is_object());
    }

    #[test]
    fn open_beside_from_a_tab_outside_the_split_keeps_the_split() {
        let mut model = wide();
        let tabs = web(&mut model, 5);
        model.activate(&tabs[0]).unwrap();
        model.open_beside(&tabs[1]).unwrap();
        model.open_in_split(&tabs[2], Place::Below).unwrap();
        let before = model.split().unwrap().clone();
        model.activate(&tabs[3]).unwrap();
        assert!(!model.split_room().beside, "no pane is offered beside");
        assert!(!model.split_room().below);
        assert_eq!(model.open_beside(&tabs[4]), Err(ModelError::SplitWaits));
        assert_eq!(model.split(), Some(&before), "the waiting split is kept");
        assert_eq!(
            model.open_applet_beside("lara"),
            Err(ModelError::SplitWaits)
        );
        assert_eq!(model.applet_tab("lara"), None, "no tab made for nothing");
        assert_eq!(model.active_id(), Some(tabs[3].as_str()));
        // A tab that is a pane already: its split comes back, focused there.
        model.open_beside(&tabs[2]).unwrap();
        assert_eq!(model.split(), Some(&before));
        assert_eq!(model.active_id(), Some(tabs[2].as_str()));
        assert!(model.split_shown());
    }

    #[test]
    fn a_file_kept_while_two_panes_were_the_most_still_restores() {
        let json = r#"{"tabs":[{"url":"https://a.test/","title":""},{"url":"https://b.test/","title":""}],"active":0,"split":{"left":1,"right":0,"ratio":0.4}}"#;
        let read: SavedTabs = serde_json::from_str(json).unwrap();
        let mut back = wide();
        back.restore(read);
        let split = back.split().unwrap();
        assert_eq!(
            split.tabs(),
            [back.id_at(1).unwrap(), back.id_at(0).unwrap()]
        );
        assert!((split.ratio(&[]).unwrap() - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_split_with_a_private_or_lost_tab_keeps_only_what_comes_back() {
        // A private pane is never kept; two panes with one private are no
        // split.
        let mut model = wide();
        let a = model.open("https://a.test/", false).unwrap();
        let secret = model.open("https://secret.test/", true).unwrap();
        model.activate(&a).unwrap();
        model.open_beside(&secret).unwrap();
        assert_eq!(model.saved_tabs().split, None);
        let two = |left: usize, right: usize, ratio: f64| SavedSplit {
            left: Some(left),
            right: Some(right),
            ratio: Some(ratio),
            tree: None,
        };
        // (name, saved split) whose tabs do not all come back.
        let cases = [
            ("an index past the end", two(0, 9, 0.5)),
            ("a tab skipped at restore", two(0, 1, 0.5)),
            ("one tab twice", two(0, 0, 0.5)),
            ("no tabs named", SavedSplit::default()),
        ];
        for (name, split) in cases {
            let mut back = wide();
            back.restore(SavedTabs {
                tabs: ["https://a.test/", "javascript:alert(1)"]
                    .into_iter()
                    .map(|url| SavedTab {
                        url: url.into(),
                        title: String::new(),
                    })
                    .collect(),
                active: Some(0),
                split: Some(split),
            });
            assert!(back.split().is_none(), "{name}");
            assert_eq!(back.tab_count(), 1, "{name}");
        }
        // A ratio out of range comes back even.
        let mut back = wide();
        back.restore(SavedTabs {
            tabs: ["https://a.test/", "https://b.test/"]
                .into_iter()
                .map(|url| SavedTab {
                    url: url.into(),
                    title: String::new(),
                })
                .collect(),
            active: Some(0),
            split: Some(two(1, 0, f64::NAN)),
        });
        let split = back.split().unwrap();
        assert!((split.ratio(&[]).unwrap() - split::EVEN).abs() < 1e-9);
        assert_eq!(split.tabs().first().copied(), back.id_at(1));
    }

    #[test]
    fn open_stops_at_the_cap() {
        let mut model = Model::default();
        for _ in 0..MAX_TABS {
            model.open(NEW_TAB_URL, false).unwrap();
        }
        assert_eq!(model.open(NEW_TAB_URL, false), Err(ModelError::TooManyTabs));
    }
}

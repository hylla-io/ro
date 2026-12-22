//! The phone's library: the shared spaces with their Essentials and kept
//! tabs, which space each of this device's tabs is in, and what is open on
//! the other linked devices. Pure data; [`crate::library_sync`] runs it
//! behind a lock and [`crate::library_store`] keeps it in `library.json`.
//!
//! Spaces are the Mac's spaces: this device shows the copy the last exchange
//! brought ([`PhoneLibrary`]) with its own edits not yet answered on top. A
//! tab belongs to one space. A tab with no space yet (every tab saved before
//! spaces existed) or whose space is gone shows in the first space; the first
//! exchange that brings spaces puts the unplaced ones there for good.
//!
//! Deletes sync (see [`ro_sync::library`]). This device never closes
//! one of its own tabs because of what another device did: a tab opened from
//! an Essential that was removed elsewhere stays open as a plain tab, and
//! tabs in a space deleted elsewhere show in the first space.

use std::collections::{BTreeMap, HashMap, HashSet};

use ro_core::item::MAX_PAGE_TITLE_CHARS;
use ro_core::protection::{
    self, Choice, EffectiveProtection, ProtectionDefaults, ProtectionOption, RoomProtection,
};
use ro_core::spaces::SpaceLook;
use ro_sync::client::StateSync;
use ro_sync::library::{
    self, Change, LibItem, LibSpace, Library, LibraryError, Op, Outcome, PhoneLibrary, QueuedOp,
    Removed, Section, MAX_LIBRARY_LOGIN_SETS,
};
use ro_sync::presence::{DeviceView, Presence, PresenceTab};
use ro_sync::wire::{RoomRunsOn, SiteIcon};

use crate::contract::Settings;
use crate::data_store::{self, Store};
use crate::library_contract::{
    DeleteRefusal, DeleteTarget, DeleteWarning, DeviceTabs, ItemView, LibraryState,
    LibrarySyncView, LoginSetView, ReloadAsk, RemoteTab, Shelf, SpaceView, TrashKind, TrashView,
    RESTORE_DAYS,
};
use crate::library_store::{SavedLibrary, SavedTabPlace};

/// Longest address kept, as the sync wire bounds it.
const MAX_URL_BYTES: usize = 8 * 1024;

/// The id of the one space a device has before it links with a Mac. Its
/// pages go to the Mac's first space at linking, and its tabs with them.
pub const LOCAL_SPACE_ID: &str = "local";
/// The local space's name, as a new profile's first space on the Mac.
const LOCAL_SPACE_NAME: &str = "Personal";

/// One of this device's tabs as the app's tab list has it, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabRef<'a> {
    pub id: &'a str,
    pub url: &'a str,
    pub title: &'a str,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlacedTab {
    id: String,
    url: String,
    title: String,
    private: bool,
    /// The space it was opened in or moved to; None before any space.
    space: Option<String>,
    /// The Essential or kept tab it was opened from.
    item: Option<String>,
}

/// What the app does to its tab list after a library change. After an
/// [`TabEffect::Open`] it hands the new tab's id to
/// [`LibraryModel::place_tab`] with the space and item named here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabEffect {
    /// Opens a tab; `activate` false opens it in the background, unloaded
    /// until shown.
    Open {
        url: String,
        title: String,
        space: Option<String>,
        item: Option<String>,
        activate: bool,
    },
    Activate {
        tab_id: String,
    },
    /// Closes a tab, as the person closing it would (it can be reopened).
    Close {
        tab_id: String,
    },
}

/// What [`LibraryModel::sync_tabs`] found changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabsChange {
    /// What `library.json` keeps changed: save it.
    pub placement: bool,
    /// The open tabs other devices see changed, beyond their titles: sync
    /// soon. A title alone goes with the next sync, so a page that keeps
    /// retitling itself does not keep the phone syncing.
    pub presence: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LibraryModelError {
    #[error("that room no longer exists")]
    UnknownSpace,
    #[error("that page is no longer kept")]
    UnknownItem,
    #[error("that tab is closed")]
    UnknownTab,
    #[error("a room needs a name")]
    EmptyName,
    #[error("only web pages can be kept")]
    NotWebPage,
    #[error("there is no room yet: link your Mac, or make a room")]
    NoSpace,
    #[error("too many changes wait to reach your Mac; sync first")]
    QueueFull,
    #[error("the change breaks a limit of rooms and kept pages")]
    Invalid,
    #[error("the change is not possible now")]
    Refused,
    #[error("it was changed on another device first")]
    Conflict,
    #[error("every device keeps at least one room")]
    LastSpace,
    #[error("in careful mode only an empty room can be deleted")]
    NotEmpty,
    #[error("your Mac does not offer sign-ins per room yet; update ro there")]
    LoginsUnsupported,
    #[error("your Mac does not offer privacy settings per room yet; update ro there")]
    ProtectionUnsupported,
    #[error("those sign-ins no longer exist")]
    UnknownLoginSet,
    #[error("rooms still use these sign-ins; give them other sign-ins first")]
    LoginSetInUse,
    #[error("you have the most sets of sign-ins there can be; delete one first")]
    TooManyLoginSets,
}

impl From<LibraryError> for LibraryModelError {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::Invalid => Self::Invalid,
            LibraryError::QueueFull => Self::QueueFull,
        }
    }
}

/// A finished edit: whether it changed anything, and what the app does to
/// its tabs because of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edited {
    pub changed: bool,
    pub effects: Vec<TabEffect>,
}

impl Edited {
    fn of(outcome: Outcome) -> Self {
        Self {
            changed: outcome == Outcome::Applied,
            effects: Vec::new(),
        }
    }
}

/// An edit that would put open pages in another data store: made, or held
/// until the person agrees, as they lose what the page held and may be
/// signed out there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    Done(Edited),
    Asks(ReloadAsk),
}

/// One exchange in flight: a copy of the library it works on, and the
/// presence it sends. Made by [`LibraryModel::begin_exchange`] under the
/// lock; the exchange runs without it.
#[derive(Debug, Clone)]
pub struct ExchangeTicket {
    library: PhoneLibrary,
    presence: Option<Presence>,
    published: Presence,
    queued: HashSet<String>,
}

impl ExchangeTicket {
    pub fn library_mut(&mut self) -> &mut PhoneLibrary {
        &mut self.library
    }

    /// The open tabs to send; None when the Mac already has them.
    pub fn presence(&self) -> Option<Presence> {
        self.presence.clone()
    }
}

/// What one exchange changed here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExchangeOutcome {
    /// What the chrome shows changed: emit the state.
    pub changed: bool,
    /// The Mac is from before shared spaces.
    pub unsupported: bool,
    /// This device's open tabs changed while the exchange ran (or gained
    /// their spaces from it): tell the schedule, so they go soon.
    pub resend: bool,
    pub effects: Vec<TabEffect>,
    /// Short messages for the notice the chrome shows.
    pub notices: Vec<String>,
    /// Site icons the Mac sent of those this device asked for.
    pub icons: Vec<SiteIcon>,
    /// A tab here now belongs in another data store (a space changed its
    /// sign-ins elsewhere): place the pages again, which builds it anew.
    pub stores_changed: bool,
    /// Stores of sign-in sets deleted: remove them from this device.
    pub removed_stores: Vec<[u8; 16]>,
}

#[derive(Debug, Default)]
pub struct LibraryModel {
    library: PhoneLibrary,
    current_space: Option<String>,
    tabs: Vec<PlacedTab>,
    active_tab: Option<String>,
    /// Places read from `library.json`, waiting for the restored tabs.
    restoring: Vec<SavedTabPlace>,
    /// Places named before the tab list showed the tab.
    pending: HashMap<String, (Option<String>, Option<String>)>,
    devices: Vec<DeviceView>,
    /// Which computer runs each room's agent work, as the Mac said in the
    /// last exchange. Kept in memory only: it shows again after the next.
    runs_on: Vec<RoomRunsOn>,
    mac_supported: Option<bool>,
    last_exchange_at: Option<i64>,
    /// The open tabs the Mac took last, in this run of the app.
    published: Option<Presence>,
    /// The first exchange with a Mac runs: edits made meanwhile queue, so
    /// they reach the Mac after what this device sent it.
    linking: bool,
    /// The set each space used when the Mac last took sign-ins, kept while
    /// it does not (a downgraded or another Mac): those spaces' tabs wait.
    held_logins: BTreeMap<String, String>,
    /// Each space's protection choices for the options the Mac no longer
    /// sends, as it last sent them: a room never becomes less private
    /// because a Mac went back to an older build.
    held_protection: BTreeMap<String, RoomProtection>,
    /// The app settings a room that uses them gets, as the chrome's rows
    /// show them ([`Self::set_protection_defaults`]).
    defaults: ProtectionDefaults,
}

/// Open tabs without their titles.
fn untitled(presence: &Presence) -> Vec<(&str, Option<&str>, bool)> {
    presence
        .tabs
        .iter()
        .map(|tab| (tab.url.as_str(), tab.space.as_deref(), tab.active))
        .collect()
}

fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PAGE_TITLE_CHARS)
        .collect()
}

fn web_page(url: &str) -> bool {
    url.len() <= MAX_URL_BYTES && ro_core::navigation::is_allowed_str(url)
}

fn has_space(view: &Library, id: &str) -> bool {
    view.spaces.iter().any(|space| space.id == id)
}

/// The space `space` names if it still exists, else the first space.
fn resolve(view: &Library, space: Option<&str>) -> Option<String> {
    space
        .filter(|id| has_space(view, id))
        .or_else(|| view.spaces.first().map(|space| space.id.as_str()))
        .map(str::to_owned)
}

fn find_item<'a>(view: &'a Library, id: &str) -> Option<(&'a LibSpace, Shelf, &'a LibItem)> {
    view.spaces.iter().find_map(|space| {
        [
            (Shelf::Essentials, &space.essentials),
            (Shelf::Pinned, &space.pinned),
        ]
        .into_iter()
        .find_map(|(shelf, list)| {
            list.iter()
                .find(|item| item.id == id)
                .map(|item| (space, shelf, item))
        })
    })
}

fn item_views(list: &[LibItem], confirmed: &HashSet<&str>) -> Vec<ItemView> {
    list.iter()
        .map(|item| ItemView {
            id: item.id.clone(),
            url: item.url.clone(),
            title: item.title.clone(),
            folder: item.folder.clone(),
            pending: !confirmed.contains(item.id.as_str()),
        })
        .collect()
}

fn trash_view(entry: &library::TrashEntry) -> TrashView {
    let (kind, name, url, space_name, count) = match &entry.removed {
        Removed::Space { space, open } => (
            TrashKind::Space,
            space.name.clone(),
            None,
            space.name.clone(),
            space.essentials.len() + space.pinned.len() + open.len(),
        ),
        Removed::Item {
            space_name, item, ..
        } => (
            TrashKind::Item,
            if item.title.is_empty() {
                item.url.clone()
            } else {
                item.title.clone()
            },
            Some(item.url.clone()),
            space_name.clone(),
            1,
        ),
    };
    TrashView {
        id: entry.id,
        removed_at: entry.removed_at,
        by: entry.by.clone(),
        kind,
        name,
        url,
        space_name,
        count,
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

impl LibraryModel {
    pub fn from_saved(saved: SavedLibrary) -> Self {
        let mut model = Self {
            library: saved.library,
            current_space: saved.current_space,
            restoring: saved.tabs,
            devices: saved.devices,
            mac_supported: saved.mac_supported,
            last_exchange_at: saved.last_exchange_at,
            held_logins: saved.held_logins,
            held_protection: saved.held_protection,
            ..Self::default()
        };
        model.settle();
        model
    }

    /// What `library.json` keeps.
    pub fn to_saved(&self) -> SavedLibrary {
        SavedLibrary {
            library: self.library.clone(),
            current_space: self.current_space.clone(),
            tabs: self.saved_places(),
            devices: self.devices.clone(),
            mac_supported: self.mac_supported,
            last_exchange_at: self.last_exchange_at,
            held_logins: self.held_logins.clone(),
            held_protection: self.held_protection.clone(),
            ..SavedLibrary::default()
        }
    }

    fn saved_places(&self) -> Vec<SavedTabPlace> {
        // Before the restored tabs arrive, the file's own places stay.
        if self.tabs.is_empty() && !self.restoring.is_empty() {
            return self.restoring.clone();
        }
        self.tabs
            .iter()
            .filter(|tab| !tab.private)
            .map(|tab| SavedTabPlace {
                url: tab.url.clone(),
                space: tab.space.clone(),
                item: tab.item.clone(),
            })
            .collect()
    }

    /// The spaces and items this device shows: the Mac's copy with this
    /// device's unanswered edits on top.
    pub fn view(&self) -> Library {
        self.library.view()
    }

    pub fn phone_library(&self) -> &PhoneLibrary {
        &self.library
    }

    /// The space this device shows; None while there is no space.
    pub fn current_space(&self) -> Option<String> {
        resolve(&self.view(), self.current_space.as_deref())
    }

    /// The space tab `id` shows in.
    pub fn space_of(&self, tab_id: &str) -> Option<String> {
        let view = self.view();
        let tab = self.tabs.iter().find(|tab| tab.id == tab_id)?;
        resolve(&view, tab.space.as_deref())
    }

    /// Whether the Mac takes edits of sign-in sets: only then does the
    /// chrome offer them.
    pub fn takes_logins(&self) -> bool {
        self.view().takes_logins()
    }

    /// The data store tab `tab_id`'s page uses: its space's, or for a tab
    /// the list has not shown yet, the space it will be placed in. None
    /// while that space's sign-ins are not available: the Mac stopped
    /// sending sign-ins, and the page waits rather than open with others.
    pub fn store_of(&self, tab_id: &str, private: bool) -> Option<Store> {
        let view = self.view();
        let space = self.space_for(&view, tab_id);
        self.placed_store(&view, space.as_deref(), private)
    }

    /// The space tab `tab_id` is in, or for a tab the list has not shown
    /// yet, the space it will be placed in.
    fn space_for(&self, view: &Library, tab_id: &str) -> Option<String> {
        let space = match self.tabs.iter().find(|tab| tab.id == tab_id) {
            Some(tab) => tab.space.clone(),
            None => match self.pending.get(tab_id) {
                Some((space, _)) => space.clone(),
                None => self.current_space.clone(),
            },
        };
        resolve(view, space.as_deref())
    }

    /// The store of a page in `space`, or None while it waits for that
    /// space's sign-ins.
    fn placed_store(&self, view: &Library, space: Option<&str>, private: bool) -> Option<Store> {
        let waits = !private
            && !view.takes_logins()
            && space.is_some_and(|space| self.held_logins.contains_key(space));
        (!waits).then(|| data_store::store_for(view, space, private))
    }

    /// The stores this device's rooms forget on quit
    /// ([`ro_core::forget::forgetting`]): each room's store while its
    /// choice, as the Mac sent it or as this device keeps it, is on. A room
    /// whose sign-ins wait has no store here, and a private tab's store
    /// keeps nothing, so neither is ever named.
    pub fn forgetting_stores(&self) -> Vec<Store> {
        let view = self.view();
        ro_core::forget::forgetting(view.spaces.iter().filter_map(|space| {
            let store = self.placed_store(&view, Some(&space.id), false)?;
            let (room, _) = self.room_protection(&view, Some(&space.id));
            Some((store, room.forgets()))
        }))
    }

    /// The store the pages of space `id` use here, when they have one.
    pub fn space_store(&self, id: &str) -> Option<Store> {
        let view = self.view();
        let space = resolve(&view, Some(id))?;
        self.placed_store(&view, Some(&space), false)
    }

    /// Every tab's data store, by tab id; None for a tab that waits for its
    /// space's sign-ins.
    pub fn tab_stores(&self) -> HashMap<String, Option<Store>> {
        let view = self.view();
        self.tabs
            .iter()
            .map(|tab| {
                let space = resolve(&view, tab.space.as_deref());
                (
                    tab.id.clone(),
                    self.placed_store(&view, space.as_deref(), tab.private),
                )
            })
            .collect()
    }

    /// The tabs that wait for their space's sign-ins, as a Mac that stopped
    /// sending sign-ins left them, in list order.
    pub fn waiting_tabs(&self) -> Vec<String> {
        let stores = self.tab_stores();
        self.tabs
            .iter()
            .filter(|tab| stores.get(&tab.id).is_some_and(Option::is_none))
            .map(|tab| tab.id.clone())
            .collect()
    }

    /// Keeps which set each space used while the Mac took sign-ins, once it
    /// stops: never a reason to delete a store, only to keep a page from
    /// opening with other sign-ins. A Mac that takes them again ends it.
    fn hold_logins(&mut self, before: &Library) {
        if self.view().takes_logins() {
            self.held_logins.clear();
        } else if before.takes_logins() {
            self.held_logins = before
                .spaces
                .iter()
                .filter_map(|space| Some((space.id.clone(), space.login.clone()?)))
                .collect();
        }
    }

    /// Lets the tabs of tab `tab_id`'s space, which wait for sign-ins this
    /// device lacks, open with this device's Main sign-ins instead. Their
    /// pages open where the sites may not know the person, so it asks first
    /// as any change of sign-ins does: send it again `confirmed`. The held
    /// set's store stays, for when the Mac sends sign-ins again.
    pub fn use_main_sign_ins(
        &mut self,
        tab_id: &str,
        confirmed: bool,
    ) -> Result<Checked, LibraryModelError> {
        let view = self.view();
        let tab = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .ok_or(LibraryModelError::UnknownTab)?;
        let space = resolve(&view, tab.space.as_deref())
            .filter(|space| self.held_logins.contains_key(space))
            .ok_or(LibraryModelError::UnknownSpace)?;
        if !confirmed {
            let name = view
                .spaces
                .iter()
                .find(|each| each.id == space)
                .map_or_else(String::new, |each| each.name.clone());
            let tabs = self
                .tabs
                .iter()
                .filter(|tab| {
                    !tab.private && resolve(&view, tab.space.as_deref()) == Some(space.clone())
                })
                .count();
            return Ok(Checked::Asks(ReloadAsk {
                space_id: space,
                space_name: name,
                tabs,
            }));
        }
        self.held_logins.remove(&space);
        Ok(Checked::Done(Edited {
            changed: true,
            effects: Vec::new(),
        }))
    }

    /// Whether some space here waits for sign-ins this device lacks.
    pub fn holds_sign_ins(&self) -> bool {
        !self.held_logins.is_empty()
    }

    /// Lets go of every space's held sign-ins, as the person unpairs this
    /// device: the stores of those sets, which no Mac will name again, are
    /// given back for removal. Their spaces' tabs then use Main sign-ins.
    pub fn release_held_logins(&mut self) -> Vec<[u8; 16]> {
        let mut stores: Vec<[u8; 16]> = self
            .held_logins
            .values()
            .filter_map(|set| data_store::set_store(set))
            .collect();
        stores.sort_unstable();
        stores.dedup();
        self.held_logins.clear();
        stores
    }

    /// The stores of every sign-in set; None while the Mac takes no
    /// sign-ins, when the list says nothing of which sets are gone.
    pub fn set_stores(&self) -> Option<HashSet<[u8; 16]>> {
        let view = self.view();
        view.takes_logins().then(|| {
            view.login_sets()
                .iter()
                .filter_map(|set| data_store::set_store(&set.id))
                .collect()
        })
    }

    /// Gives a device that never linked its one local space, and puts tabs
    /// that have no space yet, or are in the local space once a Mac's spaces
    /// replaced it, in the first space.
    fn settle(&mut self) {
        if self.library.mac_id.is_none() && self.library.view().spaces.is_empty() {
            self.library.confirmed.spaces.push(LibSpace {
                id: LOCAL_SPACE_ID.to_owned(),
                name: LOCAL_SPACE_NAME.to_owned(),
                look: SpaceLook::default(),
                essentials: Vec::new(),
                pinned: Vec::new(),
                login: None,
                protection: Default::default(),
            });
        }
        let view = self.view();
        let Some(first) = view.spaces.first().map(|space| space.id.clone()) else {
            return;
        };
        let local_gone = !has_space(&view, LOCAL_SPACE_ID);
        let unplaced = |space: &Option<String>| match space.as_deref() {
            None => true,
            Some(id) => local_gone && id == LOCAL_SPACE_ID,
        };
        for tab in &mut self.tabs {
            if unplaced(&tab.space) {
                tab.space = Some(first.clone());
            }
        }
        for place in &mut self.restoring {
            if unplaced(&place.space) {
                place.space = Some(first.clone());
            }
        }
        for (space, _) in self.pending.values_mut() {
            if local_gone && space.as_deref() == Some(LOCAL_SPACE_ID) {
                *space = Some(first.clone());
            }
        }
        if unplaced(&self.current_space) {
            self.current_space = Some(first);
        }
    }

    /// Whether this device has never exchanged with a Mac: its edits are
    /// its own until it links, and then go to the Mac
    /// ([`Self::begin_exchange`]).
    fn unlinked(&self) -> bool {
        self.library.mac_id.is_none() && self.library.queue.is_empty() && !self.linking
    }

    /// The first exchange ended without the Mac's document: what this device
    /// queued meanwhile is its own again.
    fn end_linking(&mut self) {
        self.linking = false;
        if self.library.mac_id.is_some() {
            return;
        }
        let queued = std::mem::take(&mut self.library.queue);
        for queued in queued {
            let careful = self.library.confirmed.settings.careful_deletes;
            library::apply(&mut self.library.confirmed, &queued.op, careful, None);
        }
    }

    /// The exchange [`Self::begin_exchange`] started failed.
    pub fn abandon_exchange(&mut self) {
        self.end_linking();
        self.settle();
    }

    /// Shows the space of the tab in front when that tab is in another
    /// space, as after a tab of another space was opened or switched to.
    /// Returns whether the space shown changed.
    pub fn follow_active(&mut self) -> bool {
        let Some(active) = self.active_tab.clone() else {
            return false;
        };
        let Some(space) = self.space_of(&active) else {
            return false;
        };
        if self.current_space().as_deref() == Some(space.as_str()) {
            return false;
        }
        self.current_space = Some(space);
        true
    }

    /// This device's tabs in space `space`, in the tab list's order.
    pub fn tabs_in_space(&self, space: &str) -> Vec<String> {
        self.tabs_in(&self.view(), space)
    }

    pub fn select_space(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        if !has_space(&self.view(), id) {
            return Err(LibraryModelError::UnknownSpace);
        }
        let changed = self.current_space.as_deref() != Some(id);
        self.current_space = Some(id.to_owned());
        Ok(Edited {
            changed,
            effects: Vec::new(),
        })
    }

    /// Takes the tabs restored at launch, in order: each gets the place
    /// `library.json` kept for it, matched by address; a tab saved before
    /// spaces existed goes to the first space. Call once, before
    /// [`Self::sync_tabs`].
    pub fn restore_tabs(&mut self, tabs: &[TabRef<'_>], active: Option<&str>) -> TabsChange {
        let mut places = std::mem::take(&mut self.restoring);
        for tab in tabs.iter().filter(|tab| !tab.private && !is_applet(tab)) {
            if self.pending.contains_key(tab.id) || self.tabs.iter().any(|t| t.id == tab.id) {
                continue;
            }
            if let Some(at) = places.iter().position(|place| place.url == tab.url) {
                let place = places.remove(at);
                self.pending
                    .insert(tab.id.to_owned(), (place.space, place.item));
            } else {
                self.pending.insert(tab.id.to_owned(), (None, None));
            }
        }
        let change = self.sync_tabs(tabs, active);
        self.settle();
        change
    }

    /// Takes the app's tab list after any change to it: new tabs go to the
    /// current space (or the place [`Self::place_tab`] named), closed ones
    /// leave. An applet's tab is in no space: applets sit beside the spaces.
    pub fn sync_tabs(&mut self, tabs: &[TabRef<'_>], active: Option<&str>) -> TabsChange {
        let view = self.view();
        let before_places = self.saved_places();
        let before_presence = self.presence_in(&view);
        let current = resolve(&view, self.current_space.as_deref());
        let mut known: HashMap<String, PlacedTab> = std::mem::take(&mut self.tabs)
            .into_iter()
            .map(|tab| (tab.id.clone(), tab))
            .collect();
        let mut pending = std::mem::take(&mut self.pending);
        self.tabs = tabs
            .iter()
            .filter(|tab| !is_applet(tab))
            .map(|tab| {
                let (space, item) = match known.remove(tab.id) {
                    Some(placed) => (placed.space, placed.item),
                    None => pending
                        .remove(tab.id)
                        .unwrap_or_else(|| (current.clone(), None)),
                };
                PlacedTab {
                    id: tab.id.to_owned(),
                    url: tab.url.to_owned(),
                    title: tab.title.to_owned(),
                    private: tab.private,
                    space,
                    item,
                }
            })
            .collect();
        // A place named for a tab the list has not shown yet waits for it.
        self.pending = pending;
        self.active_tab = active
            .filter(|id| self.tabs.iter().any(|tab| tab.id == *id))
            .map(str::to_owned);
        TabsChange {
            placement: before_places != self.saved_places(),
            presence: untitled(&before_presence) != untitled(&self.presence_in(&view)),
        }
    }

    /// Names the space and item of a tab the app opened for a
    /// [`TabEffect::Open`]. The tab may be in the list already or not yet.
    pub fn place_tab(&mut self, tab_id: &str, space: Option<String>, item: Option<String>) {
        match self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            Some(tab) => {
                tab.space = space.or_else(|| tab.space.take());
                tab.item = item;
            }
            None => {
                self.pending.insert(tab_id.to_owned(), (space, item));
            }
        }
    }

    /// Moves a tab to another space, asking first (unless `confirmed`)
    /// when the space uses other sign-ins: its page is built again there.
    pub fn move_tab_asking(
        &mut self,
        tab_id: &str,
        space: &str,
        confirmed: bool,
    ) -> Result<Checked, LibraryModelError> {
        let view = self.view();
        let target = view
            .spaces
            .iter()
            .find(|each| each.id == space)
            .ok_or(LibraryModelError::UnknownSpace)?;
        let tab = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .ok_or(LibraryModelError::UnknownTab)?;
        let from = resolve(&view, tab.space.as_deref());
        let before = data_store::store_for(&view, from.as_deref(), tab.private);
        let after = data_store::store_for(&view, Some(space), tab.private);
        if before != after && !confirmed {
            return Ok(Checked::Asks(ReloadAsk {
                space_id: target.id.clone(),
                space_name: target.name.clone(),
                tabs: 1,
            }));
        }
        self.move_tab(tab_id, space).map(Checked::Done)
    }

    pub fn move_tab(&mut self, tab_id: &str, space: &str) -> Result<Edited, LibraryModelError> {
        if !has_space(&self.view(), space) {
            return Err(LibraryModelError::UnknownSpace);
        }
        let tab = self
            .tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)
            .ok_or(LibraryModelError::UnknownTab)?;
        let changed = tab.space.as_deref() != Some(space);
        tab.space = Some(space.to_owned());
        Ok(Edited {
            changed,
            effects: Vec::new(),
        })
    }

    /// This device's open tabs as other devices see them: never a private
    /// tab, the tab in front first.
    pub fn presence(&self) -> Presence {
        self.presence_in(&self.view())
    }

    fn presence_in(&self, view: &Library) -> Presence {
        Presence::bounded(
            self.tabs
                .iter()
                .filter(|tab| !tab.private)
                .map(|tab| PresenceTab {
                    url: tab.url.clone(),
                    title: clean_title(&tab.title),
                    space: resolve(view, tab.space.as_deref()),
                    active: self.active_tab.as_deref() == Some(tab.id.as_str()),
                }),
        )
    }

    fn edit(&mut self, op: Op) -> Result<Outcome, LibraryModelError> {
        let outcome = if self.unlinked() {
            // No Mac yet: the change is this device's own, made at once
            // with nothing to wait for.
            if !op.is_valid() {
                return Err(LibraryModelError::Invalid);
            }
            let careful = self.library.confirmed.settings.careful_deletes;
            library::apply(&mut self.library.confirmed, &op, careful, None).outcome
        } else {
            self.library.edit(op)?
        };
        match outcome {
            Outcome::Conflict => Err(LibraryModelError::Conflict),
            Outcome::Refused => Err(LibraryModelError::Refused),
            outcome => Ok(outcome),
        }
    }

    fn space_name(name: &str) -> Result<String, LibraryModelError> {
        ro_core::spaces::space_name(name).ok_or(LibraryModelError::EmptyName)
    }

    /// Makes a space, last, and shows it. Returns its id.
    pub fn create_space(
        &mut self,
        name: &str,
        look: SpaceLook,
    ) -> Result<String, LibraryModelError> {
        self.create_space_with(name, look, None)
    }

    /// Makes a space with the sign-ins of set `login` (None: Main), last,
    /// and shows it. Returns its id. A new space has no tabs, so nothing
    /// reloads.
    pub fn create_space_with(
        &mut self,
        name: &str,
        look: SpaceLook,
        login: Option<&str>,
    ) -> Result<String, LibraryModelError> {
        let name = Self::space_name(name)?;
        if !look.valid() {
            return Err(LibraryModelError::Invalid);
        }
        if let Some(login) = login {
            Self::check_set(&self.view(), login)?;
        }
        let id = library::new_id();
        self.edit(Op::SpaceCreate {
            id: id.clone(),
            name,
            look,
            before: None,
            login: login.map(str::to_owned),
        })?;
        self.current_space = Some(id.clone());
        self.settle();
        Ok(id)
    }

    pub fn rename_space(&mut self, id: &str, name: &str) -> Result<Edited, LibraryModelError> {
        let name = Self::space_name(name)?;
        let view = self.view();
        let space = view
            .spaces
            .iter()
            .find(|space| space.id == id)
            .ok_or(LibraryModelError::UnknownSpace)?;
        if space.name == name {
            return Ok(Edited::default());
        }
        let outcome = self.edit(Op::SpaceUpdate {
            id: id.to_owned(),
            name: Some(Change {
                from: space.name.clone(),
                to: name,
            }),
            look: None,
            login: None,
        })?;
        Ok(Edited::of(outcome))
    }

    pub fn set_space_look(
        &mut self,
        id: &str,
        look: SpaceLook,
    ) -> Result<Edited, LibraryModelError> {
        if !look.valid() {
            return Err(LibraryModelError::Invalid);
        }
        let view = self.view();
        let space = view
            .spaces
            .iter()
            .find(|space| space.id == id)
            .ok_or(LibraryModelError::UnknownSpace)?;
        if space.look == look {
            return Ok(Edited::default());
        }
        let outcome = self.edit(Op::SpaceUpdate {
            id: id.to_owned(),
            name: None,
            look: Some(Change {
                from: space.look.clone(),
                to: look,
            }),
            login: None,
        })?;
        Ok(Edited::of(outcome))
    }

    /// Refuses a set this library does not hold, or any set while the Mac
    /// takes no sign-ins.
    fn check_set(view: &Library, id: &str) -> Result<(), LibraryModelError> {
        if !view.takes_logins() {
            return Err(LibraryModelError::LoginsUnsupported);
        }
        if !view.login_sets().iter().any(|set| set.id == id) {
            return Err(LibraryModelError::UnknownLoginSet);
        }
        Ok(())
    }

    /// Gives space `id` the sign-ins of set `login` (None: Main). Its open
    /// tabs here move to the other store, so it asks first (unless
    /// `confirmed`) when any is open; a private tab keeps its own.
    pub fn set_space_login(
        &mut self,
        id: &str,
        login: Option<&str>,
        confirmed: bool,
    ) -> Result<Checked, LibraryModelError> {
        let view = self.view();
        let space = view
            .spaces
            .iter()
            .find(|space| space.id == id)
            .ok_or(LibraryModelError::UnknownSpace)?;
        if !view.takes_logins() {
            return Err(LibraryModelError::LoginsUnsupported);
        }
        if let Some(login) = login {
            Self::check_set(&view, login)?;
        }
        if space.login.as_deref() == login {
            return Ok(Checked::Done(Edited::default()));
        }
        let mut changed = view.clone();
        if let Some(target) = changed.spaces.iter_mut().find(|space| space.id == id) {
            target.login = login.map(str::to_owned);
        }
        let reloading = self
            .tabs
            .iter()
            .filter(|tab| resolve(&view, tab.space.as_deref()).as_deref() == Some(id))
            .filter(|tab| {
                data_store::store_for(&view, Some(id), tab.private)
                    != data_store::store_for(&changed, Some(id), tab.private)
            })
            .count();
        if reloading > 0 && !confirmed {
            return Ok(Checked::Asks(ReloadAsk {
                space_id: space.id.clone(),
                space_name: space.name.clone(),
                tabs: reloading,
            }));
        }
        let outcome = self.edit(Op::SpaceUpdate {
            id: id.to_owned(),
            name: None,
            look: None,
            login: Some(Change {
                from: space.login.clone(),
                to: login.map(str::to_owned),
            }),
        })?;
        Ok(Checked::Done(Edited::of(outcome)))
    }

    /// Sets option `option` of space `id` to `choice`, here at once and on
    /// the Mac. Refused unless the Mac takes edits of that option: an older
    /// Mac, or a device that never linked, keeps the app settings. Nothing
    /// reloads; the pages pick it up as they load.
    pub fn set_space_protection(
        &mut self,
        id: &str,
        option: ProtectionOption,
        choice: Choice,
    ) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        let space = view
            .spaces
            .iter()
            .find(|space| space.id == id)
            .ok_or(LibraryModelError::UnknownSpace)?;
        if !view.takes_protection(option.as_str()) {
            return Err(LibraryModelError::ProtectionUnsupported);
        }
        let from = space.protection.get(option);
        if from == choice {
            return Ok(Edited::default());
        }
        let outcome = self.edit(Op::SpaceProtect {
            id: id.to_owned(),
            option: option.as_str().to_owned(),
            change: Change { from, to: choice },
        })?;
        Ok(Edited::of(outcome))
    }

    /// Lets go of what this device kept of space `id`'s protection after
    /// the Mac stopped sending it: the room then uses the app settings
    /// here. It makes the room less private, so the chrome confirms first.
    pub fn use_app_protection(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        if !has_space(&self.view(), id) {
            return Err(LibraryModelError::UnknownSpace);
        }
        Ok(Edited {
            changed: self.held_protection.remove(id).is_some(),
            effects: Vec::new(),
        })
    }

    /// The room tab `tab_id`'s page is in, as its protection reads it.
    pub fn room_of(&self, tab_id: &str) -> Option<String> {
        let view = self.view();
        self.space_for(&view, tab_id)
    }

    /// What tab `tab_id`'s page gets: its room's choices over the app
    /// `settings`. A tab the list has not shown yet is placed as
    /// [`Self::store_of`] places it.
    pub fn effective_of(&self, tab_id: &str, settings: &Settings) -> EffectiveProtection {
        let view = self.view();
        let space = self.space_for(&view, tab_id);
        let (room, _) = self.room_protection(&view, space.as_deref());
        protection::resolve(&room, &settings.protection_defaults(), None)
    }

    /// Every tab's [`Self::effective_of`], by tab id.
    pub fn tab_protections(&self, settings: &Settings) -> HashMap<String, EffectiveProtection> {
        let view = self.view();
        let defaults = settings.protection_defaults();
        self.tabs
            .iter()
            .map(|tab| {
                let space = resolve(&view, tab.space.as_deref());
                let (room, _) = self.room_protection(&view, space.as_deref());
                (tab.id.clone(), protection::resolve(&room, &defaults, None))
            })
            .collect()
    }

    /// The app settings the chrome's rows resolve against. Returns whether
    /// they changed.
    pub fn set_protection_defaults(&mut self, defaults: ProtectionDefaults) -> bool {
        let changed = self.defaults != defaults;
        self.defaults = defaults;
        changed
    }

    /// The options the Mac takes edits of, in its order, that this build
    /// knows.
    fn protection_options(view: &Library) -> Vec<ProtectionOption> {
        let mut options: Vec<ProtectionOption> = Vec::new();
        for name in view.protection_options.as_deref().unwrap_or_default() {
            if let Some(option) = ProtectionOption::parse(name) {
                if !options.contains(&option) {
                    options.push(option);
                }
            }
        }
        options
    }

    /// The choices a page in `space` uses here, and the options among them
    /// held: what the Mac sent for each option it takes, and for one it no
    /// longer sends, what it sent last.
    fn room_protection(
        &self,
        view: &Library,
        space: Option<&str>,
    ) -> (RoomProtection, Vec<ProtectionOption>) {
        let sent = space
            .and_then(|id| view.spaces.iter().find(|each| each.id == id))
            .map(|each| each.protection)
            .unwrap_or_default();
        let held = space.and_then(|id| self.held_protection.get(id));
        let mut room = RoomProtection::default();
        let mut holding = Vec::new();
        for option in ProtectionOption::ALL {
            if view.takes_protection(option.as_str()) {
                room.set(option, sent.get(option));
            } else if let Some(choice) = held
                .map(|held| held.get(option))
                .filter(|choice| !choice.is_inherit())
            {
                room.set(option, choice);
                holding.push(option);
            }
        }
        (room, holding)
    }

    /// Keeps each space's choice of an option the Mac stops sending, as it
    /// was before this exchange (this device's unanswered edits included):
    /// never a reason to make a room less private. A Mac that takes the
    /// option again ends the hold of it.
    fn hold_protection(&mut self, before: &Library) {
        let view = self.view();
        for option in ProtectionOption::ALL {
            let name = option.as_str();
            if view.takes_protection(name) {
                for held in self.held_protection.values_mut() {
                    held.set(option, Choice::Inherit);
                }
            } else if before.takes_protection(name) {
                for space in &before.spaces {
                    let choice = space.protection.get(option);
                    if !choice.is_inherit() {
                        self.held_protection
                            .entry(space.id.clone())
                            .or_default()
                            .set(option, choice);
                    } else if let Some(held) = self.held_protection.get_mut(&space.id) {
                        held.set(option, Choice::Inherit);
                    }
                }
            }
        }
        self.held_protection
            .retain(|space, held| !held.is_default() && has_space(&view, space));
    }

    /// Makes a set of sign-ins, signed out of everything. Its id is made
    /// here, once, and names its store on every device. Returns the id.
    pub fn create_login_set(&mut self, name: &str) -> Result<String, LibraryModelError> {
        let name = Self::space_name(name)?;
        let view = self.view();
        if !view.takes_logins() {
            return Err(LibraryModelError::LoginsUnsupported);
        }
        if view.login_sets().len() >= MAX_LIBRARY_LOGIN_SETS {
            return Err(LibraryModelError::TooManyLoginSets);
        }
        let id = library::new_id();
        self.edit(Op::LoginSetCreate {
            id: id.clone(),
            name,
        })?;
        Ok(id)
    }

    pub fn rename_login_set(&mut self, id: &str, name: &str) -> Result<Edited, LibraryModelError> {
        let name = Self::space_name(name)?;
        let view = self.view();
        Self::check_set(&view, id)?;
        let Some(set) = view.login_sets().iter().find(|set| set.id == id) else {
            return Err(LibraryModelError::UnknownLoginSet);
        };
        if set.name == name {
            return Ok(Edited::default());
        }
        let outcome = self.edit(Op::LoginSetRename {
            id: id.to_owned(),
            name: Change {
                from: set.name.clone(),
                to: name,
            },
        })?;
        Ok(Edited::of(outcome))
    }

    /// Deletes a set no space uses, on every device; each device then
    /// removes its store, and with it every sign-in it held.
    pub fn delete_login_set(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        Self::check_set(&view, id)?;
        if view
            .spaces
            .iter()
            .any(|space| space.login.as_deref() == Some(id))
        {
            return Err(LibraryModelError::LoginSetInUse);
        }
        let outcome = self.edit(Op::LoginSetDelete { id: id.to_owned() })?;
        Ok(Edited::of(outcome))
    }

    pub fn reorder_space(
        &mut self,
        id: &str,
        before: Option<&str>,
    ) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        if !has_space(&view, id) || before.is_some_and(|before| !has_space(&view, before)) {
            return Err(LibraryModelError::UnknownSpace);
        }
        let outcome = self.edit(Op::SpaceReorder {
            id: id.to_owned(),
            before: before.map(str::to_owned),
        })?;
        Ok(Edited::of(outcome))
    }

    /// The Mac's name as it last listed itself, while this library is the
    /// copy of Mac `mac_id`'s: the name its person chose, or its system name.
    pub fn mac_name(&self, mac_id: &str) -> Option<String> {
        if self.library.mac_id.as_deref() != Some(mac_id) {
            return None;
        }
        self.devices
            .iter()
            .find(|device| device.id == mac_id)
            .map(|device| device.name.clone())
            .filter(|name| !name.is_empty())
    }

    fn linked_names(&self) -> Vec<String> {
        self.devices
            .iter()
            .map(|device| device.name.clone())
            .collect()
    }

    fn tabs_in(&self, view: &Library, space: &str) -> Vec<String> {
        self.tabs
            .iter()
            .filter(|tab| resolve(view, tab.space.as_deref()).as_deref() == Some(space))
            .map(|tab| tab.id.clone())
            .collect()
    }

    /// What deleting space `id` would do. `paired`: this device has a Mac.
    pub fn check_delete_space(
        &self,
        id: &str,
        paired: bool,
    ) -> Result<DeleteWarning, LibraryModelError> {
        let view = self.view();
        let space = view
            .spaces
            .iter()
            .find(|space| space.id == id)
            .ok_or(LibraryModelError::UnknownSpace)?;
        let careful = view.settings.careful_deletes;
        let items = space.essentials.len() + space.pinned.len();
        let tabs_here = self.tabs_in(&view, id).len();
        let refusal = if view.spaces.len() == 1 {
            Some(DeleteRefusal::LastSpace)
        } else if careful && (items > 0 || tabs_here > 0) {
            Some(DeleteRefusal::NotEmpty)
        } else {
            None
        };
        Ok(DeleteWarning {
            target: DeleteTarget::Space {
                id: space.id.clone(),
                name: space.name.clone(),
            },
            refusal,
            // A space goes from every device in both modes; the careful
            // mode only lets an empty one go.
            spreads: paired && !self.unlinked() && refusal.is_none(),
            careful_deletes: careful,
            devices: if paired {
                self.linked_names()
            } else {
                Vec::new()
            },
            items,
            tabs_here,
            restore_days: RESTORE_DAYS,
        })
    }

    /// Deletes space `id` on every device. This device's tabs in it close.
    pub fn delete_space(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        let warning = self.check_delete_space(id, false)?;
        match warning.refusal {
            Some(DeleteRefusal::LastSpace) => return Err(LibraryModelError::LastSpace),
            Some(DeleteRefusal::NotEmpty) => return Err(LibraryModelError::NotEmpty),
            None => {}
        }
        let closing = self.tabs_in(&self.view(), id);
        let outcome = self.edit(Op::SpaceDelete { id: id.to_owned() })?;
        let mut edited = Edited::of(outcome);
        if edited.changed {
            edited.effects = closing
                .into_iter()
                .map(|tab_id| TabEffect::Close { tab_id })
                .collect();
        }
        Ok(edited)
    }

    /// Keeps a page as an Essential or kept tab, in `space` or the current
    /// space, before `before` or last. With `tab`, that open tab becomes
    /// the item's tab. Returns the item's id (the one already kept when the
    /// list holds the address).
    pub fn add_item(
        &mut self,
        url: &str,
        title: &str,
        shelf: Shelf,
        space: Option<&str>,
        before: Option<&str>,
        tab: Option<&str>,
    ) -> Result<String, LibraryModelError> {
        if !web_page(url) {
            return Err(LibraryModelError::NotWebPage);
        }
        let view = self.view();
        let space = match space {
            Some(space) if has_space(&view, space) => space.to_owned(),
            Some(_) => return Err(LibraryModelError::UnknownSpace),
            None => {
                resolve(&view, self.current_space.as_deref()).ok_or(LibraryModelError::NoSpace)?
            }
        };
        if tab.is_some_and(|tab| !self.tabs.iter().any(|t| t.id == tab)) {
            return Err(LibraryModelError::UnknownTab);
        }
        self.edit(Op::ItemAdd {
            id: library::new_id(),
            space: space.clone(),
            section: shelf.section(),
            url: url.to_owned(),
            title: clean_title(title),
            before: before.map(str::to_owned),
            folder: None,
        })?;
        let view = self.view();
        let kept = view
            .spaces
            .iter()
            .find(|kept| kept.id == space)
            .and_then(|kept| {
                let list = if shelf == Shelf::Essentials {
                    &kept.essentials
                } else {
                    &kept.pinned
                };
                list.iter().find(|item| item.url == url)
            })
            .map(|item| item.id.clone())
            .ok_or(LibraryModelError::Refused)?;
        if let Some(tab) = tab.and_then(|tab| self.tabs.iter_mut().find(|t| t.id == tab)) {
            tab.item = Some(kept.clone());
            tab.space = Some(space);
        }
        Ok(kept)
    }

    pub fn move_item(
        &mut self,
        id: &str,
        space: &str,
        shelf: Shelf,
        before: Option<&str>,
    ) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        let (from, _, _) = find_item(&view, id).ok_or(LibraryModelError::UnknownItem)?;
        if !has_space(&view, space) {
            return Err(LibraryModelError::UnknownSpace);
        }
        let outcome = self.edit(Op::ItemMove {
            id: id.to_owned(),
            space: space.to_owned(),
            section: shelf.section(),
            before: before.map(str::to_owned),
            expect_space: from.id.clone(),
        })?;
        Ok(Edited::of(outcome))
    }

    fn unbind(&mut self, item: &str) -> bool {
        let mut bound = false;
        for tab in &mut self.tabs {
            if tab.item.as_deref() == Some(item) {
                tab.item = None;
                bound = true;
            }
        }
        bound
    }

    /// Takes an item off its shelf and keeps it open, here and on the Mac:
    /// its tab stays as a plain tab, or a tab opens for it unloaded.
    pub fn unkeep_item(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        let (space, _, item) = find_item(&view, id).ok_or(LibraryModelError::UnknownItem)?;
        let outcome = self.edit(Op::ItemMove {
            id: id.to_owned(),
            space: space.id.clone(),
            section: Section::Open,
            before: None,
            expect_space: space.id.clone(),
        })?;
        let mut edited = Edited::of(outcome);
        if edited.changed && !self.unbind(id) {
            edited.effects.push(TabEffect::Open {
                url: item.url.clone(),
                title: item.title.clone(),
                space: Some(space.id.clone()),
                item: None,
                activate: false,
            });
        }
        Ok(edited)
    }

    /// What removing item `id` would do.
    pub fn check_remove_item(
        &self,
        id: &str,
        paired: bool,
    ) -> Result<DeleteWarning, LibraryModelError> {
        let view = self.view();
        let (space, shelf, item) = find_item(&view, id).ok_or(LibraryModelError::UnknownItem)?;
        let careful = view.settings.careful_deletes;
        Ok(DeleteWarning {
            target: DeleteTarget::Item {
                id: item.id.clone(),
                title: item.title.clone(),
                url: item.url.clone(),
                shelf,
                space_id: space.id.clone(),
                space_name: space.name.clone(),
            },
            refusal: None,
            // In the careful mode it stays open as a tab elsewhere.
            spreads: paired && !self.unlinked() && !careful,
            careful_deletes: careful,
            devices: if paired {
                self.linked_names()
            } else {
                Vec::new()
            },
            items: 0,
            tabs_here: 0,
            restore_days: RESTORE_DAYS,
        })
    }

    /// Removes an Essential or kept tab on every device. Its tab here stays
    /// open as a plain tab.
    pub fn remove_item(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        let (_, _, item) = find_item(&view, id).ok_or(LibraryModelError::UnknownItem)?;
        let outcome = self.edit(Op::ItemRemove {
            id: id.to_owned(),
            expect_url: item.url.clone(),
        })?;
        if outcome == Outcome::Applied {
            self.unbind(id);
        }
        Ok(Edited::of(outcome))
    }

    /// Opens an item: its tab when one is open, else a new tab bound to it.
    /// Shows the item's space.
    pub fn open_item(&mut self, id: &str) -> Result<Edited, LibraryModelError> {
        let view = self.view();
        let (space, _, item) = find_item(&view, id).ok_or(LibraryModelError::UnknownItem)?;
        self.current_space = Some(space.id.clone());
        let effect = match self.tabs.iter().find(|tab| tab.item.as_deref() == Some(id)) {
            Some(tab) => TabEffect::Activate {
                tab_id: tab.id.clone(),
            },
            None => TabEffect::Open {
                url: item.url.clone(),
                title: item.title.clone(),
                space: Some(space.id.clone()),
                item: Some(id.to_owned()),
                activate: true,
            },
        };
        Ok(Edited {
            changed: true,
            effects: vec![effect],
        })
    }

    /// Opens another device's tab here, in the current space.
    pub fn open_remote_tab(&self, url: &str, title: &str) -> Result<Edited, LibraryModelError> {
        if !web_page(url) {
            return Err(LibraryModelError::NotWebPage);
        }
        Ok(Edited {
            changed: false,
            effects: vec![TabEffect::Open {
                url: url.to_owned(),
                title: clean_title(title),
                space: self.current_space(),
                item: None,
                activate: true,
            }],
        })
    }

    pub fn set_careful_deletes(&mut self, careful: bool) -> Result<Edited, LibraryModelError> {
        let outcome = self.edit(Op::SetCarefulDeletes { careful })?;
        Ok(Edited::of(outcome))
    }

    pub fn restore_trash(&mut self, entry: i64) -> Result<Edited, LibraryModelError> {
        if !self.view().trash.iter().any(|kept| kept.id == entry) {
            return Err(LibraryModelError::UnknownItem);
        }
        let outcome = self.edit(Op::TrashRestore { entry })?;
        Ok(Edited::of(outcome))
    }

    /// Starts an exchange with the Mac `mac_id`: a copy of the library and
    /// the open tabs, sent only when the Mac does not have them yet.
    pub fn begin_exchange(&mut self, mac_id: &str) -> ExchangeTicket {
        self.linking = self.library.mac_id.is_none();
        let published = self.presence();
        let same_mac = self.library.mac_id.as_deref() == Some(mac_id);
        let presence =
            (!same_mac || self.published.as_ref() != Some(&published)).then(|| published.clone());
        let library = if self.library.mac_id.is_none() {
            self.linking_copy()
        } else {
            self.library.clone()
        };
        ExchangeTicket {
            library,
            presence,
            published,
            queued: self
                .library
                .queue
                .iter()
                .map(|queued| queued.id.clone())
                .collect(),
        }
    }

    /// What a device that never linked sends the first Mac it links with:
    /// every space it made, then every page it keeps, as new edits; the
    /// local space's pages go to the Mac's first space, as an addition to a
    /// space the Mac does not have does. Ids stay, so tabs keep their pages.
    fn linking_copy(&self) -> PhoneLibrary {
        let view = self.view();
        let spaces = view
            .spaces
            .iter()
            .filter(|space| space.id != LOCAL_SPACE_ID)
            .map(|space| Op::SpaceCreate {
                id: space.id.clone(),
                name: space.name.clone(),
                look: space.look.clone(),
                before: None,
                login: None,
            });
        let items = view.spaces.iter().flat_map(|space| {
            [
                (Section::Essentials, &space.essentials),
                (Section::Pinned, &space.pinned),
            ]
            .into_iter()
            .flat_map(move |(section, list)| {
                list.iter().map(move |item| Op::ItemAdd {
                    id: item.id.clone(),
                    space: space.id.clone(),
                    section,
                    url: item.url.clone(),
                    title: item.title.clone(),
                    before: None,
                    folder: item.folder.clone(),
                })
            })
        });
        PhoneLibrary {
            mac_id: None,
            version: None,
            confirmed: Library::default(),
            queue: spaces
                .chain(items)
                .map(|op| QueuedOp {
                    id: library::new_id(),
                    op,
                })
                .filter(QueuedOp::is_valid)
                .collect(),
        }
    }

    /// Takes what the exchange brought. Edits made here while it ran stay
    /// queued for the next one.
    pub fn finish_exchange(
        &mut self,
        ticket: ExchangeTicket,
        result: StateSync,
        now: i64,
    ) -> ExchangeOutcome {
        let stores_before = self.tab_stores();
        let sets_before = self.set_stores();
        let view_before = self.view();
        let (report, devices, icons, runs_on) = match result {
            StateSync::Unsupported => {
                self.end_linking();
                let changed = self.mac_supported != Some(false);
                self.mac_supported = Some(false);
                self.last_exchange_at = Some(now);
                // A device that never linked keeps its own spaces: a Mac
                // from before spaces has none to give it.
                if self.library.mac_id.is_some() {
                    if let Some(mac) = ticket.library.mac_id.as_deref() {
                        self.library.bind(mac);
                    }
                }
                self.settle();
                return ExchangeOutcome {
                    changed,
                    unsupported: true,
                    ..ExchangeOutcome::default()
                };
            }
            StateSync::Synced {
                report,
                devices,
                icons,
                runs_on,
            } => (report, devices, icons, runs_on),
        };
        self.linking = false;
        let before = self.state();
        let mut library = ticket.library;
        // Edits made while the exchange ran, linking included, go with the
        // next one; an item the Mac reloaded is named by its new id.
        let made_meanwhile = self
            .library
            .queue
            .iter()
            .filter(|queued| !ticket.queued.contains(&queued.id))
            .cloned()
            .map(|mut queued| {
                queued.op.rebind(&report.rebound);
                queued
            });
        library.queue.extend(made_meanwhile);
        self.library = library;
        self.devices = devices;
        self.runs_on = runs_on;
        self.mac_supported = Some(true);
        self.last_exchange_at = Some(now);
        if ticket.presence.is_some() {
            self.published = Some(ticket.published);
        }

        // A tab of an item the Mac closed and kept stays that item's tab.
        for (old, new) in &report.rebound {
            for item in self
                .tabs
                .iter_mut()
                .map(|tab| &mut tab.item)
                .chain(self.pending.values_mut().map(|(_, item)| item))
                .chain(self.restoring.iter_mut().map(|place| &mut place.item))
                .filter(|item| item.as_deref() == Some(old.as_str()))
            {
                *item = Some(new.clone());
            }
        }
        let mut outcome = ExchangeOutcome {
            icons,
            ..ExchangeOutcome::default()
        };
        let mut reopened = 0;
        for removed in &report.removed {
            let bound = self.unbind(&removed.item.id);
            if !report.careful || bound {
                continue;
            }
            // Careful: what another device removed stays open here.
            let open_already = self
                .tabs
                .iter()
                .any(|tab| tab.url == removed.item.url && !tab.private);
            if !open_already {
                reopened += 1;
                outcome.effects.push(TabEffect::Open {
                    url: removed.item.url.clone(),
                    title: removed.item.title.clone(),
                    space: Some(removed.space.clone()),
                    item: None,
                    activate: false,
                });
            }
        }
        // A page the Mac did not keep stays here as a plain tab.
        for (queued, _) in &report.declined {
            if let Op::ItemAdd { id, .. } = &queued.op {
                self.unbind(id);
            }
        }
        self.settle();

        for space in &report.removed_spaces {
            outcome.notices.push(format!(
                "The room “{}” was deleted on another device.",
                space.name
            ));
        }
        let removed = report.removed.len();
        if removed > 0 {
            outcome.notices.push(if report.careful {
                format!(
                    "{} removed on another device; {} open here as tabs.",
                    plural(removed, "kept page was", "kept pages were"),
                    if reopened == 1 { "it stays" } else { "they stay" }
                )
            } else {
                format!(
                    "{} removed on another device. Restore within {RESTORE_DAYS} days from Recently removed.",
                    plural(removed, "kept page was", "kept pages were")
                )
            });
        }
        let conflicts = report
            .declined
            .iter()
            .filter(|(_, why)| *why == Outcome::Conflict)
            .count();
        let refused = report.declined.len() - conflicts;
        if conflicts > 0 {
            outcome.notices.push(format!(
                "{} not saved: changed on another device first.",
                plural(conflicts, "change was", "changes were")
            ));
        }
        if refused > 0 {
            outcome.notices.push(format!(
                "Your Mac did not take {}.",
                plural(refused, "change", "changes")
            ));
        }
        self.hold_logins(&view_before);
        self.hold_protection(&view_before);
        self.note_store_changes(&stores_before, sets_before, &mut outcome);
        outcome.changed = before != self.state() || !outcome.effects.is_empty();
        outcome.resend = self.published.as_ref() != Some(&self.presence());
        outcome
    }

    /// What an exchange did to the data stores: tabs whose space now uses
    /// other sign-ins (said in a notice, by space), and sets deleted.
    fn note_store_changes(
        &self,
        stores_before: &HashMap<String, Option<Store>>,
        sets_before: Option<HashSet<[u8; 16]>>,
        outcome: &mut ExchangeOutcome,
    ) {
        let view = self.view();
        let mut spaces: Vec<String> = Vec::new();
        for (tab, store) in self.tab_stores() {
            let Some(before) = stores_before.get(&tab).filter(|before| **before != store) else {
                continue;
            };
            outcome.stores_changed = true;
            // A tab that now waits for its sign-ins, or stops waiting, says
            // so in its own page; only a real switch is a notice.
            if before.is_none() || store.is_none() {
                continue;
            }
            if let Some(space) = self.space_of(&tab) {
                if !spaces.contains(&space) {
                    spaces.push(space);
                }
            }
        }
        for space in view
            .spaces
            .iter()
            .filter(|space| spaces.contains(&space.id))
        {
            outcome.notices.push(format!(
                "“{}” now uses other sign-ins. Its tabs here reload.",
                space.name
            ));
        }
        outcome.removed_stores = removed_stores(sets_before, self.set_stores());
    }

    /// Everything the chrome draws.
    pub fn state(&self) -> LibraryState {
        let view = self.view();
        let confirmed: HashSet<&str> = self
            .library
            .confirmed
            .spaces
            .iter()
            .flat_map(|space| space.essentials.iter().chain(&space.pinned))
            .map(|item| item.id.as_str())
            .collect();
        let mut tab_spaces = BTreeMap::new();
        let mut tab_items = BTreeMap::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for tab in &self.tabs {
            if let Some(space) = resolve(&view, tab.space.as_deref()) {
                *counts.entry(space.clone()).or_default() += 1;
                tab_spaces.insert(tab.id.clone(), space);
            }
            if let Some(item) = tab.item.as_deref() {
                if find_item(&view, item).is_some() {
                    tab_items.insert(tab.id.clone(), item.to_owned());
                }
            }
        }
        let mut trash: Vec<TrashView> = view.trash.iter().map(trash_view).collect();
        trash.sort_by_key(|entry| std::cmp::Reverse(entry.removed_at));
        LibraryState {
            spaces: view
                .spaces
                .iter()
                .map(|space| {
                    let (protection, held) = self.room_protection(&view, Some(&space.id));
                    SpaceView {
                        id: space.id.clone(),
                        name: space.name.clone(),
                        look: space.look.clone(),
                        essentials: item_views(&space.essentials, &confirmed),
                        pinned: item_views(&space.pinned, &confirmed),
                        tab_count: counts.get(&space.id).copied().unwrap_or(0),
                        login: space.login.clone(),
                        protection,
                        effective: protection::resolve(&protection, &self.defaults, None),
                        held,
                        runs_on: self
                            .runs_on
                            .iter()
                            .find(|runs| runs.space == space.id)
                            .cloned(),
                    }
                })
                .collect(),
            protection_options: Self::protection_options(&view),
            takes_logins: view.takes_logins(),
            waiting_tabs: self.waiting_tabs(),
            holds_sign_ins: self.holds_sign_ins(),
            logins: view
                .login_sets()
                .iter()
                .map(|set| LoginSetView {
                    id: set.id.clone(),
                    name: set.name.clone(),
                    space_ids: view
                        .spaces
                        .iter()
                        .filter(|space| space.login.as_deref() == Some(set.id.as_str()))
                        .map(|space| space.id.clone())
                        .collect(),
                })
                .collect(),
            current_space_id: resolve(&view, self.current_space.as_deref()),
            tab_spaces,
            tab_items,
            devices: self
                .devices
                .iter()
                .map(|device| DeviceTabs {
                    id: device.id.clone(),
                    name: device.name.clone(),
                    kind: device.kind.clone(),
                    last_seen: device.last_seen,
                    tabs: device
                        .tabs
                        .iter()
                        .map(|tab| RemoteTab {
                            url: tab.url.clone(),
                            title: tab.title.clone(),
                            space_id: tab.space.clone(),
                            active: tab.active,
                        })
                        .collect(),
                })
                .collect(),
            careful_deletes: view.settings.careful_deletes,
            trash,
            sync: LibrarySyncView {
                pending_edits: self.library.queue.len(),
                mac_supported: self.mac_supported,
                last_exchange_at: self.last_exchange_at,
                save_error: None,
                last_error: None,
            },
        }
    }
}

/// The stores of sets deleted between `before` and `after`. None when
/// either list is unknown (the Mac takes no sign-ins), so a Mac that stops
/// offering them, or another Mac, never wipes this device's sign-ins.
pub fn removed_stores(
    before: Option<HashSet<[u8; 16]>>,
    after: Option<HashSet<[u8; 16]>>,
) -> Vec<[u8; 16]> {
    match (before, after) {
        (Some(before), Some(after)) => {
            let mut gone: Vec<[u8; 16]> = before.difference(&after).copied().collect();
            gone.sort_unstable();
            gone
        }
        _ => Vec::new(),
    }
}

/// Whether `tab` shows an applet, which belongs to no space.
fn is_applet(tab: &TabRef<'_>) -> bool {
    crate::applet::is_applet_url(tab.url)
}

#[cfg(test)]
mod tests;

//! The library's half of a sync run, and the one place the app layer holds
//! the library: [`LibraryService`].
//!
//! A run is the history sync ([`crate::backend::Backend::sync`]) and then
//! one library and presence exchange ([`LibraryService::sync`]); a run
//! that only a change started ([`crate::schedule::Scope::State`]) skips the
//! history. The exchange holds the model's lock only to start and to finish,
//! so the chrome stays live while the Mac answers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use ro_core::protection::EffectiveProtection;
use ro_sync::client::{self, PairingLink, StateSync, SyncError, SyncReport};
use ro_sync::library::PhoneLibrary;
use ro_sync::presence::Presence;
use ro_sync::wire::MAX_ICONS_PER_MESSAGE;

use crate::contract::Settings;
use crate::data_store::Store;
use crate::library_contract::{LibraryCommand, LibraryReply, LibraryState};
use crate::library_model::{
    removed_stores, Checked, Edited, ExchangeOutcome, LibraryModel, LibraryModelError, TabEffect,
    TabRef, TabsChange,
};
use crate::library_store;
use crate::page_icons::wanted_origins;

/// One library and presence exchange with a Mac.
pub trait StateExchange {
    /// The Mac this exchange talks to.
    fn mac_id(&self) -> &str;
    /// Sends `library`'s queued edits and `presence`, asks for the icons
    /// of `icons_wanted` (origins), and merges the answer into `library`.
    fn exchange(
        &mut self,
        library: &mut PhoneLibrary,
        presence: Option<Presence>,
        kind: Option<&str>,
        name: Option<&str>,
        icons_wanted: &[String],
    ) -> Result<StateSync, SyncError>;
}

/// The real exchange, over the pairing's tailnet path.
pub struct LinkExchange<'a> {
    pub link: &'a PairingLink,
}

impl StateExchange for LinkExchange<'_> {
    fn mac_id(&self) -> &str {
        &self.link.mac_id
    }

    fn exchange(
        &mut self,
        library: &mut PhoneLibrary,
        presence: Option<Presence>,
        kind: Option<&str>,
        name: Option<&str>,
        icons_wanted: &[String],
    ) -> Result<StateSync, SyncError> {
        client::sync_state(
            self.link,
            library,
            presence,
            client::Introduction { kind, name },
            icons_wanted,
        )
    }
}

/// Whether the library exchange is worth trying after the history sync
/// ended so: not when the Mac cannot be reached or will not take this
/// device.
pub fn after_history(history: &Result<SyncReport, SyncError>) -> bool {
    !matches!(
        history,
        Err(SyncError::Unreachable
            | SyncError::Unauthorized
            | SyncError::NotApproved { .. }
            | SyncError::MacSyncOff
            | SyncError::WrongMac)
    )
}

/// What the app layer does after a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handled {
    /// What the chrome gets back.
    pub reply: LibraryReply,
    /// Apply these to the tab list, in order, then hand each new tab to
    /// [`LibraryService::place_tab`] and the list to
    /// [`LibraryService::sync_tabs`].
    pub effects: Vec<TabEffect>,
    /// The library changed: emit [`crate::library_contract::LIBRARY_EVENT`].
    pub changed: bool,
    /// An edit waits for the Mac, or this device's open tabs changed: tell
    /// the schedule ([`crate::schedule::Schedule::changed`]).
    pub sync_soon: bool,
    /// A tab now belongs in another data store: place the pages again,
    /// which builds its page anew there.
    pub stores_changed: bool,
    /// Stores of sign-in sets this edit deleted: remove them here.
    pub removed_stores: Vec<[u8; 16]>,
}

struct Inner {
    model: LibraryModel,
    save_error: Option<String>,
    exchange_error: Option<String>,
}

/// The library as the app holds it: the model behind a lock, saved to
/// `library.json` after each change that file keeps.
pub struct LibraryService {
    dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    /// One exchange at a time.
    exchanging: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl LibraryService {
    /// Loads `library.json` from `dir` (an empty library when it is
    /// missing or unreadable).
    pub fn open(dir: &Path) -> Self {
        let (saved, _) = library_store::load(dir);
        Self::with_model(LibraryModel::from_saved(saved), Some(dir.to_owned()))
    }

    /// A service over `model`; with no `dir` nothing is written (tests,
    /// the fake).
    pub fn with_model(model: LibraryModel, dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            inner: Mutex::new(Inner {
                model,
                save_error: None,
                exchange_error: None,
            }),
            exchanging: Mutex::new(()),
        }
    }

    fn save(&self, inner: &mut Inner) {
        let Some(dir) = &self.dir else {
            return;
        };
        inner.save_error = library_store::save(dir, &inner.model.to_saved())
            .err()
            .map(|error| format!("rooms could not be saved on this device: {error}"));
    }

    /// The Mac's name as it last listed itself, while these rooms are Mac
    /// `mac_id`'s copy.
    pub fn mac_name(&self, mac_id: &str) -> Option<String> {
        lock(&self.inner).model.mac_name(mac_id)
    }

    pub fn state(&self) -> LibraryState {
        let inner = lock(&self.inner);
        let mut state = inner.model.state();
        state.sync.save_error.clone_from(&inner.save_error);
        state.sync.last_error.clone_from(&inner.exchange_error);
        state
    }

    /// Shows the space of the tab in front when it is in another space
    /// ([`LibraryModel::follow_active`]); true when the space changed.
    pub fn follow_active(&self) -> bool {
        let mut inner = lock(&self.inner);
        let moved = inner.model.follow_active();
        if moved {
            self.save(&mut inner);
        }
        moved
    }

    /// This device's tabs in space `space`, in the tab list's order.
    pub fn tabs_in_space(&self, space: &str) -> Vec<String> {
        lock(&self.inner).model.tabs_in_space(space)
    }

    /// The space tab `tab_id` shows in.
    pub fn space_of(&self, tab_id: &str) -> Option<String> {
        lock(&self.inner).model.space_of(tab_id)
    }

    /// The tabs restored at launch, once, before any [`Self::sync_tabs`].
    pub fn restore_tabs(&self, tabs: &[TabRef<'_>], active: Option<&str>) -> TabsChange {
        let mut inner = lock(&self.inner);
        let change = inner.model.restore_tabs(tabs, active);
        self.save(&mut inner);
        change
    }

    /// The app's tab list after any change to it. When
    /// [`TabsChange::presence`] is set, tell the schedule.
    pub fn sync_tabs(&self, tabs: &[TabRef<'_>], active: Option<&str>) -> TabsChange {
        let mut inner = lock(&self.inner);
        let change = inner.model.sync_tabs(tabs, active);
        if change.placement {
            self.save(&mut inner);
        }
        change
    }

    /// The space and item of a tab opened for a [`TabEffect::Open`].
    pub fn place_tab(&self, tab_id: &str, space: Option<String>, item: Option<String>) {
        let mut inner = lock(&self.inner);
        inner.model.place_tab(tab_id, space, item);
    }

    /// The data store tab `tab_id`'s page uses ([`LibraryModel::store_of`]);
    /// None while it waits for its space's sign-ins.
    pub fn store_of(&self, tab_id: &str, private: bool) -> Option<Store> {
        lock(&self.inner).model.store_of(tab_id, private)
    }

    /// The stores the rooms forget on quit ([`LibraryModel::forgetting_stores`]).
    pub fn forgetting_stores(&self) -> Vec<Store> {
        lock(&self.inner).model.forgetting_stores()
    }

    /// The store space `id`'s pages use here ([`LibraryModel::space_store`]).
    pub fn space_store(&self, id: &str) -> Option<Store> {
        lock(&self.inner).model.space_store(id)
    }

    /// The app settings the rooms' rows resolve against: call at launch and
    /// after each change of Settings. Returns whether the rows changed.
    pub fn set_settings(&self, settings: &Settings) -> bool {
        lock(&self.inner)
            .model
            .set_protection_defaults(settings.protection_defaults())
    }

    /// The room tab `tab_id`'s page is in ([`LibraryModel::room_of`]).
    pub fn room_of(&self, tab_id: &str) -> Option<String> {
        lock(&self.inner).model.room_of(tab_id)
    }

    /// What tab `tab_id`'s page gets ([`LibraryModel::effective_of`]).
    pub fn effective_of(&self, tab_id: &str, settings: &Settings) -> EffectiveProtection {
        lock(&self.inner).model.effective_of(tab_id, settings)
    }

    /// Every tab's protection, by tab id ([`LibraryModel::tab_protections`]).
    pub fn tab_protections(&self, settings: &Settings) -> HashMap<String, EffectiveProtection> {
        lock(&self.inner).model.tab_protections(settings)
    }

    /// Lets go of held sign-ins as the person unpairs this device; gives
    /// the stores to remove ([`LibraryModel::release_held_logins`]).
    pub fn release_held_logins(&self) -> Vec<[u8; 16]> {
        let mut inner = lock(&self.inner);
        let stores = inner.model.release_held_logins();
        if !stores.is_empty() {
            self.save(&mut inner);
        }
        stores
    }

    /// The stores of every sign-in set; None while the Mac takes none.
    pub fn set_stores(&self) -> Option<HashSet<[u8; 16]>> {
        lock(&self.inner).model.set_stores()
    }

    /// The space a new tab opened by the person goes to.
    pub fn current_space(&self) -> Option<String> {
        lock(&self.inner).model.current_space()
    }

    /// Runs one chrome command. `paired`: this device has a Mac.
    pub fn handle(
        &self,
        command: LibraryCommand,
        paired: bool,
    ) -> Result<Handled, LibraryModelError> {
        let mut inner = lock(&self.inner);
        let model = &mut inner.model;
        let queued = model.phone_library().queue.len();
        let presence = model.presence();
        let stores = model.tab_stores();
        let sets = model.set_stores();
        let done = |edited: Edited| (LibraryReply::from_edit(&edited), edited);
        let checked = |checked: Checked| match checked {
            Checked::Done(edited) => done(edited),
            Checked::Asks(ask) => (LibraryReply::AsksReload { ask }, Edited::default()),
        };
        let (reply, edited) = match command {
            LibraryCommand::State => {
                drop(inner);
                return Ok(Handled {
                    reply: LibraryReply::State {
                        state: self.state(),
                    },
                    effects: Vec::new(),
                    changed: false,
                    sync_soon: false,
                    stores_changed: false,
                    removed_stores: Vec::new(),
                });
            }
            LibraryCommand::SelectSpace { id } => done(model.select_space(&id)?),
            LibraryCommand::CreateSpace { name, look, login } => {
                let id = model.create_space_with(&name, look, login.as_deref())?;
                (LibraryReply::Created { id }, Edited::changed())
            }
            LibraryCommand::RenameSpace { id, name } => done(model.rename_space(&id, &name)?),
            LibraryCommand::SetSpaceLook { id, look } => done(model.set_space_look(&id, look)?),
            LibraryCommand::ReorderSpace { id, before } => {
                done(model.reorder_space(&id, before.as_deref())?)
            }
            LibraryCommand::CheckDeleteSpace { id } => (
                LibraryReply::Warning {
                    warning: model.check_delete_space(&id, paired)?,
                },
                Edited::default(),
            ),
            LibraryCommand::DeleteSpace { id } => done(model.delete_space(&id)?),
            LibraryCommand::AddItem {
                url,
                title,
                shelf,
                space_id,
                before,
                tab_id,
            } => {
                let id = model.add_item(
                    &url,
                    &title,
                    shelf,
                    space_id.as_deref(),
                    before.as_deref(),
                    tab_id.as_deref(),
                )?;
                (LibraryReply::Created { id }, Edited::changed())
            }
            LibraryCommand::MoveItem {
                id,
                space_id,
                shelf,
                before,
            } => done(model.move_item(&id, &space_id, shelf, before.as_deref())?),
            LibraryCommand::UnkeepItem { id } => done(model.unkeep_item(&id)?),
            LibraryCommand::CheckRemoveItem { id } => (
                LibraryReply::Warning {
                    warning: model.check_remove_item(&id, paired)?,
                },
                Edited::default(),
            ),
            LibraryCommand::RemoveItem { id } => done(model.remove_item(&id)?),
            LibraryCommand::OpenItem { id } => done(model.open_item(&id)?),
            LibraryCommand::MoveTab {
                tab_id,
                space_id,
                confirmed,
            } => checked(model.move_tab_asking(&tab_id, &space_id, confirmed)?),
            LibraryCommand::UseMainSignIns { tab_id, confirmed } => {
                checked(model.use_main_sign_ins(&tab_id, confirmed)?)
            }
            LibraryCommand::SetSpaceLogin {
                id,
                login,
                confirmed,
            } => checked(model.set_space_login(&id, login.as_deref(), confirmed)?),
            LibraryCommand::SetSpaceProtection { id, option, choice } => {
                done(model.set_space_protection(&id, option, choice)?)
            }
            LibraryCommand::UseAppProtection { id } => done(model.use_app_protection(&id)?),
            LibraryCommand::CreateLoginSet { name } => {
                let id = model.create_login_set(&name)?;
                (LibraryReply::Created { id }, Edited::changed())
            }
            LibraryCommand::RenameLoginSet { id, name } => {
                done(model.rename_login_set(&id, &name)?)
            }
            LibraryCommand::DeleteLoginSet { id } => done(model.delete_login_set(&id)?),
            LibraryCommand::OpenRemoteTab { url, title } => {
                done(model.open_remote_tab(&url, &title)?)
            }
            LibraryCommand::SetCarefulDeletes { careful } => {
                done(model.set_careful_deletes(careful)?)
            }
            LibraryCommand::RestoreTrash { entry } => done(model.restore_trash(entry)?),
        };
        let sync_soon =
            inner.model.phone_library().queue.len() != queued || inner.model.presence() != presence;
        let stores_changed = inner.model.tab_stores() != stores;
        let removed_stores = removed_stores(sets, inner.model.set_stores());
        if edited.changed || stores_changed {
            self.save(&mut inner);
        }
        Ok(Handled {
            reply,
            effects: edited.effects,
            changed: edited.changed,
            sync_soon,
            stores_changed,
            removed_stores,
        })
    }

    /// One library and presence exchange; call it after the history sync
    /// ([`after_history`]). `kind` is "iPhone" or "iPad"; `name` is the
    /// name the person chose for this device, if any; `now` is Unix
    /// seconds; `lacks` says whether this device lacks a site's icon, by
    /// origin. Apply the outcome's effects as for [`Self::handle`], and keep
    /// its icons.
    pub fn sync(
        &self,
        exchange: &mut dyn StateExchange,
        kind: Option<&str>,
        name: Option<&str>,
        now: i64,
        lacks: &dyn Fn(&str) -> bool,
    ) -> Result<ExchangeOutcome, SyncError> {
        let _one = lock(&self.exchanging);
        let (mut ticket, wanted) = {
            let mut inner = lock(&self.inner);
            let wanted = wanted_origins(&inner.model.state(), lacks);
            (inner.model.begin_exchange(exchange.mac_id()), wanted)
        };
        let presence = ticket.presence();
        let result = match exchange.exchange(ticket.library_mut(), presence, kind, name, &wanted) {
            Ok(result) => result,
            Err(error) => {
                let mut inner = lock(&self.inner);
                inner.model.abandon_exchange();
                inner.exchange_error = Some(error.to_string());
                return Err(error);
            }
        };
        let mut inner = lock(&self.inner);
        inner.exchange_error = None;
        let mut outcome = inner.model.finish_exchange(ticket, result, now);
        // Pages this exchange brought (a first library, another device's new
        // tabs) name sites not asked for yet: ask soon rather than at the
        // next timed exchange. Not when the ask was full, so a Mac that
        // lacks some icons is not asked again and again.
        if wanted.len() < MAX_ICONS_PER_MESSAGE {
            let got: HashSet<&str> = outcome
                .icons
                .iter()
                .map(|icon| icon.origin.as_str())
                .collect();
            let still = wanted_origins(&inner.model.state(), |origin| {
                !got.contains(origin) && lacks(origin)
            });
            outcome.resend |= still.iter().any(|origin| !wanted.contains(origin));
        }
        self.save(&mut inner);
        Ok(outcome)
    }
}

impl Edited {
    fn changed() -> Self {
        Self {
            changed: true,
            effects: Vec::new(),
        }
    }
}

impl LibraryReply {
    fn from_edit(edited: &Edited) -> Self {
        if edited.changed || !edited.effects.is_empty() {
            Self::Done
        } else {
            Self::Unchanged
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_contract::Shelf;
    use crate::library_fake::FakeMac;

    const NOW: i64 = 1_800_000_000;

    fn tabs<'a>(list: &'a [(&'a str, &'a str)]) -> Vec<TabRef<'a>> {
        list.iter()
            .map(|(id, url)| TabRef {
                id,
                url,
                title: "T",
                private: false,
            })
            .collect()
    }

    #[test]
    fn the_history_result_decides_whether_the_library_goes_next() {
        let cases = [
            (Err(SyncError::Unreachable), false),
            (Err(SyncError::Unauthorized), false),
            (Err(SyncError::MacSyncOff), false),
            (Err(SyncError::Store), true),
            (Ok(SyncReport::default()), true),
        ];
        for (history, runs) in cases {
            assert_eq!(after_history(&history), runs, "{history:?}");
        }
    }

    #[test]
    fn a_synced_essential_gets_its_icon_from_the_mac_without_a_visit() {
        use ro_sync::wire::SiteIcon;
        use std::collections::BTreeSet;
        let dir = tempfile::tempdir().unwrap();
        let mut mac = FakeMac::sample();
        let rgba = ro_core::icon::encode_rgba32(&[3; ro_core::icon::RGBA32_BYTES]).unwrap();
        mac.icons = ["https://mail.example", "https://recipes.example"]
            .map(|origin| SiteIcon {
                origin: origin.into(),
                rgba: rgba.clone(),
            })
            .to_vec();
        let service = LibraryService::open(dir.path());
        // This device opened the wiki itself.
        let lacks = |origin: &str| origin != "https://wiki.example";

        // A fresh device lists nothing yet, so it asks for nothing; what
        // the exchange brought is asked for at once, not at the next timer.
        let first = service.sync(&mut mac, None, None, NOW, &lacks).unwrap();
        assert!(mac.icons_asked.is_empty());
        assert!(first.icons.is_empty());
        assert!(first.resend);

        let second = service.sync(&mut mac, None, None, NOW + 1, &lacks).unwrap();
        let asked: BTreeSet<&str> = mac.icons_asked.iter().map(String::as_str).collect();
        assert_eq!(
            asked,
            BTreeSet::from([
                "https://mail.example",
                "https://calendar.example",
                "https://news.example",
                "https://docs.example",
                "https://recipes.example",
            ])
        );
        let got: BTreeSet<&str> = second
            .icons
            .iter()
            .map(|icon| icon.origin.as_str())
            .collect();
        assert_eq!(
            got,
            BTreeSet::from(["https://mail.example", "https://recipes.example"])
        );
        // The Mac lacks the rest for now: they wait for the next timed
        // exchange rather than asking again at once.
        assert!(!second.resend);
    }

    #[test]
    fn a_service_saves_edits_and_a_new_service_reads_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut mac = FakeMac::sample();
        let service = LibraryService::open(dir.path());
        service.restore_tabs(&tabs(&[("t1", "https://a.test/")]), Some("t1"));
        service
            .sync(&mut mac, Some("iPhone"), None, NOW, &|_| false)
            .unwrap();
        let handled = service
            .handle(
                LibraryCommand::AddItem {
                    url: "https://new.test/".into(),
                    title: "New".into(),
                    shelf: Shelf::Essentials,
                    space_id: None,
                    before: None,
                    tab_id: Some("t1".into()),
                },
                true,
            )
            .unwrap();
        assert!(handled.changed && handled.sync_soon);
        let LibraryReply::Created { id } = handled.reply else {
            panic!("an item was made");
        };

        let again = LibraryService::open(dir.path());
        again.restore_tabs(&tabs(&[("t7", "https://a.test/")]), Some("t7"));
        let state = again.state();
        assert_eq!(state.sync.pending_edits, 1, "the edit waits for the Mac");
        assert_eq!(
            state.tab_items.get("t7"),
            Some(&id),
            "the tab kept its item"
        );
        assert_eq!(state.devices.len(), 2, "the Mac and the iPad");
        assert_eq!(state.sync.save_error, None);
    }

    #[test]
    fn an_exchange_that_fails_changes_nothing_and_an_edit_meanwhile_stays_queued() {
        let mut mac = FakeMac::sample();
        let service = LibraryService::with_model(LibraryModel::default(), None);
        service.sync(&mut mac, None, None, NOW, &|_| false).unwrap();
        let before = service.state();
        mac.offline = true;
        assert!(matches!(
            service.sync(&mut mac, None, None, NOW + 1, &|_| false),
            Err(SyncError::Unreachable)
        ));
        // Nothing changed but the reason, which Settings shows.
        let mut failed = before.clone();
        failed.sync.last_error = Some(SyncError::Unreachable.to_string());
        assert_eq!(service.state(), failed);
        mac.offline = false;
        service
            .handle(
                LibraryCommand::CreateSpace {
                    name: "Trips".into(),
                    look: Default::default(),
                    login: None,
                },
                true,
            )
            .unwrap();
        service
            .sync(&mut mac, None, None, NOW + 2, &|_| false)
            .unwrap();
        assert!(mac.library.spaces.iter().any(|space| space.name == "Trips"));
        assert_eq!(service.state().sync.pending_edits, 0);
        assert_eq!(
            service.state().sync.last_error,
            None,
            "a good exchange clears it"
        );
    }

    #[test]
    fn commands_that_fail_say_why_and_change_nothing() {
        let mut mac = FakeMac::sample();
        let service = LibraryService::with_model(LibraryModel::default(), None);
        service.sync(&mut mac, None, None, NOW, &|_| false).unwrap();
        let before = service.state();
        let cases = [
            (
                LibraryCommand::SelectSpace { id: "gone".into() },
                LibraryModelError::UnknownSpace,
            ),
            (
                LibraryCommand::RenameSpace {
                    id: before.spaces[0].id.clone(),
                    name: "   ".into(),
                },
                LibraryModelError::EmptyName,
            ),
            (
                LibraryCommand::AddItem {
                    url: "javascript:alert(1)".into(),
                    title: String::new(),
                    shelf: Shelf::Pinned,
                    space_id: None,
                    before: None,
                    tab_id: None,
                },
                LibraryModelError::NotWebPage,
            ),
            (
                LibraryCommand::RemoveItem { id: "gone".into() },
                LibraryModelError::UnknownItem,
            ),
            (
                LibraryCommand::MoveTab {
                    tab_id: "t404".into(),
                    space_id: before.spaces[0].id.clone(),
                    confirmed: false,
                },
                LibraryModelError::UnknownTab,
            ),
            (
                LibraryCommand::RestoreTrash { entry: 99 },
                LibraryModelError::UnknownItem,
            ),
        ];
        for (command, expected) in cases {
            let name = format!("{command:?}");
            assert_eq!(service.handle(command, true), Err(expected), "{name}");
        }
        assert_eq!(service.state(), before);
    }
    #[test]
    fn a_move_to_other_sign_ins_answers_with_a_question_and_a_deleted_set_names_its_store() {
        let mut mac = FakeMac::sample();
        mac.library.logins = Some(Vec::new());
        let service = LibraryService::with_model(LibraryModel::default(), None);
        service.restore_tabs(&tabs(&[("t1", "https://a.test/")]), Some("t1"));
        service.sync(&mut mac, None, None, NOW, &|_| false).unwrap();
        let state = service.state();
        let (work, home) = (state.spaces[0].id.clone(), state.spaces[1].id.clone());
        let LibraryReply::Created { id: set } = service
            .handle(
                LibraryCommand::CreateLoginSet {
                    name: "Home".into(),
                },
                true,
            )
            .unwrap()
            .reply
        else {
            panic!("a set was made");
        };
        let given = service
            .handle(
                LibraryCommand::SetSpaceLogin {
                    id: home.clone(),
                    login: Some(set.clone()),
                    confirmed: false,
                },
                true,
            )
            .unwrap();
        assert_eq!(given.reply, LibraryReply::Done);
        assert!(!given.stores_changed, "no tab is in Home");
        let move_tab = |confirmed| LibraryCommand::MoveTab {
            tab_id: "t1".into(),
            space_id: home.clone(),
            confirmed,
        };
        let asked = service.handle(move_tab(false), true).unwrap();
        assert_eq!(
            asked.reply,
            LibraryReply::AsksReload {
                ask: crate::library_contract::ReloadAsk {
                    space_id: home.clone(),
                    space_name: "Home".into(),
                    tabs: 1,
                },
            }
        );
        assert!(!asked.changed && !asked.stores_changed);
        assert_eq!(service.space_of("t1"), Some(work.clone()));
        let moved = service.handle(move_tab(true), true).unwrap();
        assert!(
            moved.stores_changed,
            "the page is built again in the set's store"
        );
        let store = crate::data_store::set_store(&set).unwrap();
        assert_eq!(service.store_of("t1", false), Some(Store::Set(store)));
        // Delete is refused while Home uses the set, then names its store.
        assert_eq!(
            service.handle(LibraryCommand::DeleteLoginSet { id: set.clone() }, true),
            Err(LibraryModelError::LoginSetInUse)
        );
        service
            .handle(
                LibraryCommand::SetSpaceLogin {
                    id: home,
                    login: None,
                    confirmed: true,
                },
                true,
            )
            .unwrap();
        let deleted = service
            .handle(LibraryCommand::DeleteLoginSet { id: set }, true)
            .unwrap();
        assert_eq!(deleted.removed_stores, [store]);
        assert!(deleted.sync_soon);
    }

    #[test]
    fn a_rooms_protection_is_set_through_the_command_and_follows_the_settings() {
        use ro_core::protection::{Choice, ProtectionOption};
        let mut mac = FakeMac::sample();
        mac.library.protection_options = Some(vec!["strict".into(), "round_page_size".into()]);
        let service = LibraryService::with_model(LibraryModel::default(), None);
        service.restore_tabs(&tabs(&[("t1", "https://a.test/")]), Some("t1"));
        service.sync(&mut mac, None, None, NOW, &|_| false).unwrap();
        let state = service.state();
        assert_eq!(
            state.protection_options,
            [ProtectionOption::Strict, ProtectionOption::RoundPageSize]
        );
        let work = state.spaces[0].id.clone();
        let set = |option, choice| LibraryCommand::SetSpaceProtection {
            id: work.clone(),
            option,
            choice,
        };
        let handled = service
            .handle(set(ProtectionOption::Strict, Choice::On), true)
            .unwrap();
        assert_eq!(handled.reply, LibraryReply::Done);
        assert!(handled.changed && handled.sync_soon);
        assert!(!handled.stores_changed, "nothing reloads");
        assert!(handled.effects.is_empty());
        assert_eq!(
            service.handle(set(ProtectionOption::CookieBanners, Choice::On), true),
            Err(LibraryModelError::ProtectionUnsupported)
        );
        assert!(service.effective_of("t1", &Settings::default()).strict);

        // The rows resolve against the settings they were given last.
        let round = Settings {
            round_page_size: true,
            ..Settings::default()
        };
        assert!(!service.state().spaces[0].effective.round_page_size);
        assert!(service.set_settings(&round));
        assert!(service.state().spaces[0].effective.round_page_size);
        assert!(service.tab_protections(&round)["t1"].round_page_size);
        // Nothing held: there is nothing to let go.
        let kept = service
            .handle(LibraryCommand::UseAppProtection { id: work }, true)
            .unwrap();
        assert_eq!(kept.reply, LibraryReply::Unchanged);
    }

    #[test]
    fn an_exchange_tells_the_mac_the_name_the_person_chose() {
        let service = LibraryService::with_model(LibraryModel::default(), None);
        let mut mac = FakeMac::sample();
        service
            .sync(&mut mac, Some("iPad"), Some("Sofa"), NOW, &|_| false)
            .unwrap();
        assert_eq!(mac.name_sent.as_deref(), Some("Sofa"));
        service
            .sync(&mut mac, Some("iPad"), None, NOW + 1, &|_| false)
            .unwrap();
        assert_eq!(mac.name_sent, None, "none chosen, none sent");
        assert_eq!(service.mac_name(&mac.mac_id).as_deref(), Some("Studio Mac"));
    }
}

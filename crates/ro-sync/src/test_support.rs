//! Stores and helpers the sync tests share.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ro_core::ids::{ProfileId, SpaceId};
use ro_core::ports::store::{ImportedVisit, Store};
use ro_core::profiles::ProfileKind;
use ro_core::session::{PersistedProfile, PersistedSpace, SessionState};

use crate::library::{self, Applied, HostError, HostView, Library, LibraryHost, Op, OpenTab};
use crate::presence::PresenceTab;
use crate::SharedStore;

/// A Mac's live library held in memory, following [`library::apply`], with
/// its open tabs.
pub(crate) struct MemoryHost {
    pub(crate) state: Mutex<(Library, Vec<OpenTab>)>,
    /// How often the hub said another device changed.
    pub(crate) changes: AtomicUsize,
    /// While set, every read and edit fails, as a browser shutting down.
    pub(crate) failing: std::sync::atomic::AtomicBool,
    /// The site icons the browser holds; it answers whatever it holds of
    /// those asked, and every origin asked is kept in `icons_asked`.
    pub(crate) icons: Mutex<Vec<crate::wire::SiteIcon>>,
    pub(crate) icons_asked: Mutex<Vec<String>>,
}

impl MemoryHost {
    pub(crate) fn new(library: Library, open: Vec<OpenTab>) -> Self {
        Self {
            state: Mutex::new((library, open)),
            changes: AtomicUsize::new(0),
            failing: std::sync::atomic::AtomicBool::new(false),
            icons: Mutex::new(Vec::new()),
            icons_asked: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn library(&self) -> Library {
        self.state.lock().unwrap().0.clone()
    }

    pub(crate) fn open(&self) -> Vec<OpenTab> {
        self.state.lock().unwrap().1.clone()
    }

    pub(crate) fn changes(&self) -> usize {
        self.changes.load(Ordering::SeqCst)
    }

    fn check(&self) -> Result<(), HostError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(HostError);
        }
        Ok(())
    }
}

impl LibraryHost for MemoryHost {
    fn system_name(&self) -> Option<String> {
        Some("Studio Mac".into())
    }

    fn read(&self) -> Result<HostView, HostError> {
        self.check()?;
        let state = self.state.lock().unwrap();
        Ok(HostView {
            name: "Studio Mac".into(),
            spaces: state.0.spaces.clone(),
            logins: state.0.logins.clone(),
            protection_options: state.0.protection_options.clone(),
            tabs: state
                .1
                .iter()
                .map(|tab| PresenceTab {
                    url: tab.item.url.clone(),
                    title: tab.item.title.clone(),
                    space: Some(tab.space.clone()),
                    active: false,
                })
                .collect(),
        })
    }

    fn apply(&self, op: &Op, careful: bool) -> Result<Applied, HostError> {
        self.check()?;
        let mut state = self.state.lock().unwrap();
        let (library, open) = &mut *state;
        Ok(library::apply(library, op, careful, Some(open)))
    }

    fn preview(&self, op: &Op, careful: bool) -> Result<Applied, HostError> {
        self.check()?;
        let (mut library, mut open) = self.state.lock().unwrap().clone();
        Ok(library::apply(&mut library, op, careful, Some(&mut open)))
    }

    fn devices_changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// Every icon held, asked for or not, so the hub's own bounds are
    /// what a test sees.
    fn icons(&self, origins: &[String]) -> Vec<crate::wire::SiteIcon> {
        self.icons_asked.lock().unwrap().extend_from_slice(origins);
        self.icons.lock().unwrap().clone()
    }
}

/// An in-memory store with one registered default profile.
pub(crate) fn store_with_profile() -> (SharedStore, ProfileId) {
    let store = ro_store::SqliteStore::in_memory().unwrap();
    let profile = ProfileId::generate();
    let space = SpaceId::generate();
    store.save_session(SessionState {
        profiles: vec![PersistedProfile {
            id: profile,
            name: "Personal".into(),
            kind: ProfileKind::Default,
        }],
        spaces: vec![PersistedSpace {
            id: space,
            profile,
            name: "Space".into(),
            look: Default::default(),
            jar: ro_core::logins::Jar::Main,
            protection: Default::default(),
        }],
        active_space: Some(space),
        ..SessionState::default()
    });
    assert!(store.flush(), "the session was not saved");
    // Open the profile's database now, under the import's long bound. Its
    // first open checks each schema step against references that
    // ro-store builds once per process and shares (`EXPECTED_MANIFESTS`).
    // Without this, whichever test reads first pays for building them
    // inside a 2-second read, and fails when many tests build them at once
    // (as when only the server tests run): its outcome would hang on which
    // tests ran before it.
    assert_eq!(
        store.import_history(profile, Vec::new()),
        Some(0),
        "the profile's database did not open"
    );
    (Arc::new(store), profile)
}

/// Adds visits with their own times.
pub(crate) fn add(store: &dyn Store, profile: ProfileId, visits: &[(&str, i64)]) {
    let visits = visits
        .iter()
        .map(|(url, visited_at)| ImportedVisit {
            url: (*url).into(),
            title: format!("Title of {url}"),
            visited_at: *visited_at,
            login_set: None,
        })
        .collect();
    assert!(store.import_history(profile, visits).is_some());
}

/// Every visit the profile holds, as `(url, visited_at)`.
pub(crate) fn visits(store: &dyn Store, profile: ProfileId) -> BTreeSet<(String, i64)> {
    let mut all = BTreeSet::new();
    let mut before = None;
    loop {
        let page = store
            .history_page_checked(profile, "", None, before, 200)
            .unwrap();
        let Some(last) = page.last() else {
            return all;
        };
        before = Some(last.id);
        all.extend(page.into_iter().map(|visit| (visit.url, visit.visited_at)));
    }
}

/// The set a list of `(url, visited_at)` pairs makes.
pub(crate) fn set(visits: &[(&str, i64)]) -> BTreeSet<(String, i64)> {
    visits
        .iter()
        .map(|(url, at)| ((*url).to_owned(), *at))
        .collect()
}

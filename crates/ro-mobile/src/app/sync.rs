//! The sync worker: one thread that syncs with the Mac when the schedule
//! says so. A run is the history sync, then the exchange of spaces and open
//! tabs; a run that only a change started is the exchange alone. A run
//! blocks for at most a few seconds per address tried.

use std::sync::atomic::{AtomicBool, Ordering};

/// The sign-in stores were swept once in this run of the app.
static STORES_SWEPT: AtomicBool = AtomicBool::new(false);
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Instant;

use ro_sync::client::{PairingLink, SyncError};
use ro_sync::household::hushall::SystemClock;
use ro_sync::household::relink;
use tauri::{AppHandle, Manager};

use super::{device_model, emit_notice, emit_state, library, lock, pages, Shared};
use crate::backend::{self, Backend};
use crate::contract::SyncStatus;
use crate::household_sync::{speaks_for_itself, LinkHousehold};
use crate::library_sync::{after_history, LinkExchange};
use crate::schedule::{Schedule, Scope, Trigger};

#[derive(Default)]
pub(crate) struct SyncControl {
    triggers: Mutex<Option<Sender<Trigger>>>,
    foreground: AtomicBool,
    /// The chrome shows the Devices view.
    watching: AtomicBool,
    /// One run at a time, from the worker or from leaving the front.
    running: Mutex<()>,
}

impl SyncControl {
    pub(crate) fn trigger(&self, trigger: Trigger) {
        if let Some(tx) = lock(&self.triggers).as_ref() {
            let _ = tx.send(trigger);
        }
    }

    pub(crate) fn foreground(&self, front: bool) {
        self.foreground.store(front, Ordering::Relaxed);
    }

    fn is_foreground(&self) -> bool {
        self.foreground.load(Ordering::Relaxed)
    }

    /// The Devices view opened or closed. Opening it asks for an exchange
    /// now, which the schedule lets go unless a run went a moment ago;
    /// while it stays open the worker polls every 15 seconds.
    pub(crate) fn watch(&self, watching: bool) {
        self.watching.store(watching, Ordering::Relaxed);
        if watching {
            self.trigger(Trigger::Devices);
        }
    }

    fn is_watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }
}

pub(crate) fn start(app: &AppHandle) {
    let (tx, rx) = mpsc::channel();
    *lock(&app.state::<Shared>().sync.triggers) = Some(tx);
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("ro-sync".into())
        .spawn(move || {
            let mut schedule = Schedule::default();
            loop {
                let control = app.state::<Shared>();
                let front = control.sync.is_foreground();
                schedule.watch(control.sync.is_watching());
                let trigger = match rx.recv_timeout(schedule.wait(Instant::now(), front)) {
                    // A change goes a little later, with any that follow it.
                    Ok(Trigger::Changed) => {
                        schedule.changed(Instant::now());
                        continue;
                    }
                    Ok(trigger) => trigger,
                    Err(RecvTimeoutError::Timeout) => match schedule.due(Instant::now(), front) {
                        Some(trigger) => trigger,
                        None => continue,
                    },
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let shared = app.state::<Shared>();
                let backend = shared.backend();
                // History opens first; until then only a change can go.
                if backend.is_none() && trigger.scope() == Scope::Full {
                    continue;
                }
                let link = shared.files().and_then(|files| files.link());
                let enabled = shared.model().sync.enabled;
                let front = shared.sync.is_foreground();
                if schedule.should_run(trigger, Instant::now(), link.is_some(), enabled, front) {
                    if let Some(link) = link {
                        run(&app, backend.as_deref(), &link, trigger.scope());
                    }
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("ro-mobile: sync thread not started: {error}");
    }
}

/// Syncs once, if paired and on, as the app leaves the front. Blocks.
pub(crate) fn run_leaving(app: &AppHandle, backend: &Backend) {
    let shared = app.state::<Shared>();
    let link = shared.files().and_then(|files| files.link());
    let enabled = shared.model().sync.enabled;
    if let (Some(link), true) = (link, enabled) {
        run(app, Some(backend), &link, Scope::Full);
    }
}

/// Syncs once and shows the result: the household first, then history (for
/// [`Scope::Full`]) and rooms and open tabs. A member of a group sends those
/// two only to a Mac that just took part in the household: one that refuses
/// it did not prove that it is still the first computer
/// ([`crate::household_sync::HouseholdService::may_send`]).
pub(crate) fn run(
    app: &AppHandle,
    backend: Option<&Backend>,
    link: &PairingLink,
    scope: Scope,
) -> SyncStatus {
    let shared = app.state::<Shared>();
    let mut linked = None;
    let mut said = None;
    let (history, exchanged) = {
        let _running = lock(&shared.sync.running);
        let kind = device_model();
        let name = shared.model().device_name.clone();
        // A Mac that is no longer the first computer gets nothing more from
        // this device: it may be in the wrong hands.
        let was_cut = shared
            .household()
            .is_some_and(|service| service.cut_off(&link.mac_id));
        let may_send = || {
            shared
                .household()
                .is_none_or(|service| service.may_send(&link.mac_id))
        };
        // On a full run, and before a change goes to a Mac that has not
        // proved itself since the app started.
        let household = shared
            .household()
            .filter(|_| scope == Scope::Full || !may_send());
        let mut answered = false;
        if let Some(service) = household.filter(|_| !was_cut) {
            match service.sync(
                &mut LinkHousehold { link },
                ro_sync::household::phone::PhoneMe {
                    kind: kind.as_deref(),
                    name: name.as_deref(),
                },
                Instant::now(),
            ) {
                Ok(took_part) => answered = took_part.is_some(),
                Err(SyncError::MacFailed(410)) => said = Some(SyncError::Unauthorized),
                Err(error) if speaks_for_itself(&error) => said = Some(error),
                Err(_) => {}
            }
        }
        // Out of reach for the household is out of reach for all.
        let unreachable = matches!(said, Some(SyncError::Unreachable));
        let goes_on = !unreachable && may_send();
        let history = match (scope, backend) {
            (Scope::Full, Some(backend)) if goes_on => Some(backend.sync(link)),
            _ => None,
        };
        let exchanged = match shared.library() {
            Some(service) if goes_on && history.as_ref().is_none_or(after_history) => {
                let now = ro_sync::auth::now_unix();
                let lacks = |origin: &str| !shared.icons().holds(origin);
                Some(service.sync(
                    &mut LinkExchange { link },
                    kind.as_deref(),
                    name.as_deref(),
                    now,
                    &lacks,
                ))
            }
            _ => None,
        };
        // Which Mac the rooms come from changes only when the group's first
        // computer does.
        if let Some(service) = household {
            linked = service.look(
                &link.mac_id,
                answered,
                Instant::now(),
                &SystemClock::new(),
                &mut relink::send,
            );
            if let (Some(linked), Some(files)) = (&linked, shared.files()) {
                match files.finish_pairing(linked) {
                    Ok(()) => service.relinked(),
                    // The next run asks again.
                    Err(error) => eprintln!("ro-mobile: {error}"),
                }
            }
        }
        (history, exchanged)
    };
    let paired = linked.as_ref().unwrap_or(link);
    let household = super::household_devices(&shared, paired);
    let moved = shared
        .household()
        .and_then(crate::household_sync::HouseholdService::moved);
    let group_changed = shared
        .household()
        .is_some_and(crate::household_sync::HouseholdService::group_changed);
    let (split, unproven) = shared.household().map_or((None, false), |service| {
        (service.split(), service.unproven(&paired.mac_id))
    });
    let status = {
        let mut model = shared.model();
        model.sync.household = household;
        model.sync.group_changed = group_changed;
        model.sync.moved = moved;
        model.sync.split = split;
        model.sync.unproven = unproven;
        match history {
            Some(Ok(report)) => {
                model.sync.last_sync_at = Some(report.synced_at);
                model.sync.last_error = None;
            }
            Some(Err(error)) => model.sync.last_error = Some(error.to_string()),
            // Nothing was sent: what the household exchange said is why.
            None => {
                if let Some(error) = said {
                    model.sync.last_error = Some(error.to_string());
                }
            }
        }
        // Paired with the new first computer by itself: what the old one
        // answered no longer counts.
        if let Some(linked) = &linked {
            model.sync.mac_name = first_name(&model.sync).or_else(|| backend::mac_name(linked));
            model.sync.last_error = None;
        }
        // The Mac's own name, as it listed itself in this exchange.
        if let Some(name) = shared
            .library()
            .and_then(|service| service.mac_name(&paired.mac_id))
        {
            model.sync.mac_name = Some(name);
        }
        model.sync.clone()
    };
    if let (Some(Ok(mut outcome)), Some(service)) = (exchanged, shared.library()) {
        super::site_icons::take_synced(app, std::mem::take(&mut outcome.icons));
        library::apply(app, service, outcome.effects);
        if outcome.stores_changed {
            pages::refresh(app);
        }
        // The Mac may have changed a room's protection, or stopped sending
        // it (then this device keeps it): pages get it as they load.
        pages::update_protection(app);
        pages::remove_stores(app, std::mem::take(&mut outcome.removed_stores));
        // Once a run, with the full list of sets in hand: stores no set
        // names go (a removal the app missed, another Mac's sets).
        if let Some(known) = service.set_stores() {
            if !STORES_SWEPT.swap(true, Ordering::Relaxed) {
                pages::sweep_stores(app, known);
            }
        }
        for notice in &outcome.notices {
            emit_notice(app, notice);
        }
        if outcome.resend {
            shared.sync.trigger(Trigger::Changed);
        }
    }
    emit_state(app);
    library::emit_library(app);
    if linked.is_some() {
        shared.sync.trigger(Trigger::Paired);
    }
    status
}

/// The first computer's name, as the list says it.
fn first_name(status: &SyncStatus) -> Option<String> {
    status
        .household
        .iter()
        .find(|device| device.first)
        .and_then(|device| device.name.clone())
}

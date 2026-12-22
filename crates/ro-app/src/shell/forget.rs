//! Forget on quit on the Mac: which rooms chose it, the marks of the stores
//! they use ([`ro_core::forget`]), and the wipes at launch and at quit.
//!
//! The choice lives on the room ([`RoomProtection::forget_on_quit`]) and
//! syncs with it. The session snapshot does not carry it (its strict reader
//! knows no such field), so this module keeps its own record, an app
//! setting written and flushed before the step that relies on it: the rooms
//! that chose it, and the marked stores. A store is a profile's own
//! sign-ins or one of its sets, the same store the engine's data calls
//! admit; a private window's, Work's, an extension's and an applet's store
//! are never one.
//!
//! At launch, before any view exists, every marked store and every store a
//! room forgets is wiped; the pages of those stores wait in the content
//! gate until the engine answers, at most [`ro_core::forget::LAUNCH_WAIT`]
//! (the next maintenance tick ends a longer wait). As ro quits, every
//! marked store is wiped again, as far as the time left allows.
//!
//! [`RoomProtection::forget_on_quit`]: ro_core::protection::RoomProtection

use std::sync::{Arc, Mutex};

use super::*;
use ro_core::browsing_data::{EngineDataCall, EngineDataCompletion, EngineDataReply};
use ro_core::forget::{forgetting, Forget, ForgetRecord, StoreKey};

/// The app setting that keeps the record. Not a person's preference: the
/// chrome cannot write it.
pub(super) const FORGET_KEY: &str = "privacy.forget-on-quit";

/// Longest the quit waits for its wipes. A wipe not done by then is done at
/// the next launch, before any page of its store loads.
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Answers of wipes, as the engine gives them on its own thread.
type Inbox = Arc<Mutex<Vec<(StoreKey, bool)>>>;

#[derive(Default)]
pub(super) struct ForgetState {
    forget: Forget<StoreKey>,
    /// What was last written, so only a change is written.
    written: ForgetRecord,
    /// The record was read at launch: before that, nothing is written.
    loaded: bool,
    inbox: Inbox,
    /// How far tests moved the clock on.
    #[cfg(test)]
    skew: std::time::Duration,
}

impl ForgetState {
    /// The clock the launch wait runs on; tests move it on by hand.
    fn now(&self) -> std::time::Instant {
        #[cfg(test)]
        return std::time::Instant::now() + self.skew;
        #[cfg(not(test))]
        std::time::Instant::now()
    }

    #[cfg(test)]
    pub(super) fn advance_for_test(&mut self, by: std::time::Duration) {
        self.skew += by;
    }
}

impl Shell {
    /// The store a room's pages use, when it can forget: a durable
    /// profile's own sign-ins or one of its sets.
    fn room_store(&self, space: &Space) -> Option<StoreKey> {
        StoreKey::of(self.partition_for(space.profile, space.jar))
    }

    /// The stores the rooms forget now.
    pub(super) fn forgetting(&self) -> Vec<StoreKey> {
        forgetting(
            self.spaces
                .iter()
                .filter_map(|space| Some((self.room_store(space)?, space.protection.forgets()))),
        )
    }

    /// Whether `key` still names a store of this session: its profile is
    /// durable and its set is the profile's own. A set or profile deleted
    /// since has its store erased by its own deletion.
    fn live_store(&self, key: StoreKey) -> Option<Partition> {
        let partition = self.partition_for(key.profile, key.jar);
        (self.profiles.get(key.profile).is_some() && StoreKey::of(partition) == Some(key))
            .then_some(partition)
    }

    fn forget_record(&self) -> ForgetRecord {
        ForgetRecord {
            rooms: self
                .spaces
                .iter()
                .filter(|space| space.protection.forgets())
                .map(|space| space.id)
                .collect(),
            stores: self.forget.forget.marked().to_vec(),
        }
    }

    /// Writes the record when it changed, and waits until it is on disk.
    fn write_forget_record(&mut self) {
        if !self.forget.loaded {
            return;
        }
        let record = self.forget_record();
        if record == self.forget.written {
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let written = self
            .store
            .set_app_setting(FORGET_KEY.to_owned(), record.text())
            && self.store.flush_until(deadline);
        if !written {
            crate::diagnostic!("forget on quit: the record was not written");
        }
        self.forget.written = record;
    }

    /// At launch, before any view: reads the record back, gives the rooms
    /// their choice again, and wipes every store it marks and every store a
    /// room forgets. Their pages wait for the answers.
    pub(super) fn forget_at_launch(&mut self) {
        let record = ForgetRecord::read(self.store.app_setting(FORGET_KEY).as_deref());
        for room in &record.rooms {
            let _ = self.spaces.set_protection(
                *room,
                ro_core::protection::ProtectionOption::ForgetOnQuit,
                ro_core::protection::Choice::On,
            );
        }
        self.forget.written = record.clone();
        self.forget.loaded = true;
        let live: Vec<StoreKey> = record
            .stores
            .into_iter()
            .filter(|key| self.live_store(*key).is_some())
            .collect();
        self.forget.forget = Forget::new(live);
        let rooms = self.forgetting();
        let wipe = self.forget.forget.launch(&rooms, self.forget.now());
        // The rooms' stores are marked before any of their pages is built.
        self.forget.forget.chosen(&rooms);
        self.write_forget_record();
        let asked = !wipe.is_empty();
        for key in wipe {
            self.ask_forget(key);
        }
        self.drain_forget_inbox();
        if asked {
            // A maintenance pass just after the wait's limit, so held pages
            // open on time when a wipe never answers.
            if let Some(queue) = &self.self_queue {
                queue.schedule_dormancy(
                    std::time::Instant::now()
                        + ro_core::forget::LAUNCH_WAIT
                        + std::time::Duration::from_millis(100),
                );
            }
        }
    }

    /// Asks the engine to wipe `key`'s store; the answer lands in the inbox.
    fn ask_forget(&self, key: StoreKey) {
        let Some(partition) = self.live_store(key) else {
            self.forget
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((key, false));
            return;
        };
        let inbox = self.forget.inbox.clone();
        let wake = self.self_queue.clone();
        self.engine.browsing_data_call(
            partition,
            EngineDataCall::Forget,
            EngineDataCompletion::new(move |reply| {
                let wiped = reply == EngineDataReply::Cleared;
                inbox
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((key, wiped));
                if let Some(queue) = wake {
                    let _ = queue.try_push(Command::ForgetSettled);
                }
            }),
        );
    }

    /// Takes the answers of launch wipes: a store answered stops holding its
    /// pages, and a store no room forgets any more loses its mark.
    pub(super) fn drain_forget_inbox(&mut self) {
        let answers =
            std::mem::take(&mut *self.forget.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        if answers.is_empty() {
            return;
        }
        let rooms = self.forgetting();
        for (key, wiped) in answers {
            if !wiped {
                crate::diagnostic!(
                    "forget on quit: a launch wipe was not confirmed; its mark stays"
                );
            }
            self.forget.forget.launch_wiped(key, wiped, &rooms);
        }
        self.write_forget_record();
        self.release_forget_holds();
    }

    /// A page of item `id` waits for its store's launch wipe.
    pub(super) fn waits_for_forget(&self, id: ItemId) -> bool {
        StoreKey::of(self.partition_of(id))
            .is_some_and(|key| self.forget.forget.waits(key, self.forget.now()))
    }

    /// The maintenance tick: a launch wait past its limit ends, and its
    /// pages open. The marks stay, so the next quit or launch wipes again.
    pub(super) fn expire_forget_wait(&mut self) {
        if !self.forget.forget.expired(self.forget.now()) {
            return;
        }
        crate::diagnostic!("forget on quit: a launch wipe did not answer in time; its pages open");
        self.forget.forget.stop_waiting();
        self.release_forget_holds();
    }

    fn release_forget_holds(&mut self) {
        let profiles: Vec<ProfileId> = self.profiles.iter().map(|profile| profile.id).collect();
        for profile in profiles {
            self.release_held_blocker_effects(profile);
        }
    }

    /// Before a view is built for item `id`: its store is marked, on disk,
    /// when a room forgets it.
    pub(super) fn forget_before_use(&mut self, id: ItemId) {
        let Some(key) = StoreKey::of(self.partition_of(id)) else {
            return;
        };
        let rooms = self.forgetting();
        if self.forget.forget.before_use(key, &rooms) {
            self.write_forget_record();
        }
    }

    /// The person turned the choice off in `space`: its store keeps what it
    /// holds now, unless another room still forgets it.
    pub(super) fn forget_turned_off(&mut self, space: SpaceId) {
        let Some(key) = self
            .spaces
            .get(space)
            .and_then(|space| self.room_store(space))
        else {
            return;
        };
        let rooms = self.forgetting();
        self.forget.forget.turned_off(key, &rooms);
    }

    /// Any change of state: a store a room now forgets is marked at once,
    /// and the record follows the rooms' choices.
    pub(super) fn sync_forget_record(&mut self) {
        if !self.forget.loaded {
            return;
        }
        let rooms = self.forgetting();
        self.forget.forget.chosen(&rooms);
        self.write_forget_record();
    }

    /// Whether the store of `space` forgets, by its own choice or another
    /// room's on the same sign-ins.
    pub(super) fn room_forgets(&self, space: &Space) -> bool {
        self.room_store(space)
            .is_some_and(|key| self.forgetting().contains(&key))
    }

    /// Whether `space` can forget at all: not a private window's room.
    pub(super) fn room_can_forget(&self, space: &Space) -> bool {
        self.room_store(space).is_some()
    }

    /// As ro quits: wipes every marked store and waits for the answers
    /// until `deadline` or [`QUIT_WAIT`], whichever is first. True when every
    /// wipe was confirmed. Nothing is written: the marks stay for the next
    /// launch.
    pub(super) fn forget_at_quit(&self, deadline: std::time::Instant) -> bool {
        let stores: Vec<Partition> = self
            .forget
            .forget
            .quit()
            .into_iter()
            .filter_map(|key| self.live_store(key))
            .collect();
        if stores.is_empty() {
            return true;
        }
        let deadline = deadline.min(std::time::Instant::now() + QUIT_WAIT);
        let (tx, rx) = std::sync::mpsc::channel();
        for partition in &stores {
            let tx = tx.clone();
            self.engine.browsing_data_call(
                *partition,
                EngineDataCall::Forget,
                EngineDataCompletion::new(move |reply| {
                    let _ = tx.send(reply == EngineDataReply::Cleared);
                }),
            );
        }
        drop(tx);
        let mut confirmed = 0;
        for _ in &stores {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left) {
                Ok(true) => confirmed += 1,
                Ok(false) => {}
                Err(_) => break,
            }
        }
        let all = confirmed == stores.len();
        if !all {
            crate::diagnostic!(
                "forget on quit: {confirmed} of {} wipes confirmed at quit; the next launch wipes again",
                stores.len()
            );
        }
        all
    }
}

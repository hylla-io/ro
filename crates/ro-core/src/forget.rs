//! Forget on quit: a room's choice that the website data its pages keep
//! (cookies, storage, caches) is wiped each time ro quits. Off at first.
//!
//! A room has no store of its own. Its pages use its sign-ins' store: the
//! profile's own (Main) or a named sign-in set, and other rooms may use the
//! same one. So the unit that forgets is that store, and it forgets when any
//! room that uses it has the choice on ([`forgetting`]). The person is told
//! which other rooms share it before they turn the choice on.
//!
//! Quitting is not a moment ro can count on: a Mac's quit can be cut short
//! and a phone app is stopped without notice. So the promise rests on a
//! durable mark, kept by [`Forget`]:
//!
//! - a store is marked before any page of a forgetting room is built in it
//!   ([`Forget::before_use`]), and the platform writes the mark to disk
//!   before it builds that page;
//! - every marked store is wiped when ro quits, as far as ro gets
//!   ([`Forget::quit`]);
//! - and again at the next launch, before any of its pages load
//!   ([`Forget::launch`], [`Forget::waits`]). A wipe that is not confirmed
//!   keeps its mark, so the launch after tries again.
//!
//! Turning the choice off keeps what the store holds now: its mark goes,
//! unless another room still forgets that store ([`Forget::turned_off`]).
//!
//! `S` is the platform's name for one website data store. Only stores a
//! room's pages use ever reach this: a private window's, Work's, an
//! extension's and an applet's are never named here.

use std::time::{Duration, Instant};

use crate::ids::{ProfileId, SpaceId};
use crate::logins::Jar;
use crate::ports::engine::Partition;

/// Longest a page waits for its store's launch wipe. WebKit answers in well
/// under a second; past this the page opens, the mark stays, and the next
/// quit or launch wipes again.
pub const LAUNCH_WAIT: Duration = Duration::from_secs(10);

/// Most stores one record keeps. Each store a room can use, on every
/// profile, fits well under this.
pub const MAX_MARKED: usize = 256;

/// The stores the rooms forget, each once, in the order the rooms come.
/// `rooms` pairs each room's store with whether the room has the choice on.
pub fn forgetting<S: Copy + Eq>(rooms: impl IntoIterator<Item = (S, bool)>) -> Vec<S> {
    let mut stores = Vec::new();
    for (store, on) in rooms {
        if on && !stores.contains(&store) {
            stores.push(store);
        }
    }
    stores
}

/// One store as the Mac's record names it: a profile's own sign-ins
/// (Main) or one of its sets. The same store the engine's data calls admit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreKey {
    pub profile: ProfileId,
    #[serde(default, skip_serializing_if = "Jar::is_main")]
    pub jar: Jar,
}

impl StoreKey {
    /// The store a view in `partition` uses; None for a private window's,
    /// which keeps nothing.
    pub fn of(partition: Partition) -> Option<Self> {
        match partition {
            Partition::Default(profile) | Partition::Persistent(profile) => Some(Self {
                profile,
                jar: Jar::Main,
            }),
            Partition::Jar(profile, set) => Some(Self {
                profile,
                jar: Jar::Set(set),
            }),
            Partition::Ephemeral(_) => None,
        }
    }
}

/// The Mac's durable record: the rooms that chose to forget, and the marked
/// stores. Its session snapshot cannot carry the choice, so it lives here.
/// Read leniently: what does not parse is an empty record, and a field a
/// newer build adds is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ForgetRecord {
    #[serde(default)]
    pub rooms: Vec<SpaceId>,
    #[serde(default)]
    pub stores: Vec<StoreKey>,
}

impl ForgetRecord {
    /// The record from its stored text; at most a session's rooms and
    /// [`MAX_MARKED`] stores.
    pub fn read(text: Option<&str>) -> Self {
        let mut record: Self = text
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        record.rooms.truncate(crate::session::MAX_SESSION_SPACES);
        record.stores.truncate(MAX_MARKED);
        record
    }

    /// The text to store.
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// The marks and the launch wipes still running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forget<S> {
    /// Stores that may hold data a room meant to forget. Durable: the
    /// platform writes them whenever a call here says the record changed.
    marked: Vec<S>,
    /// Launch wipes not yet answered; pages of these stores wait.
    wiping: Vec<S>,
    /// When the pages stop waiting whatever the wipes say.
    until: Option<Instant>,
}

impl<S> Default for Forget<S> {
    fn default() -> Self {
        Self {
            marked: Vec::new(),
            wiping: Vec::new(),
            until: None,
        }
    }
}

impl<S: Copy + Eq> Forget<S> {
    /// The marks as read back from the durable record: each once, at most
    /// [`MAX_MARKED`].
    pub fn new(marked: impl IntoIterator<Item = S>) -> Self {
        let mut forget = Self::default();
        for store in marked {
            if forget.marked.len() < MAX_MARKED && !forget.marked.contains(&store) {
                forget.marked.push(store);
            }
        }
        forget
    }

    /// The marks, as the durable record keeps them.
    pub fn marked(&self) -> &[S] {
        &self.marked
    }

    /// At launch, before any page is built: the stores to wipe now. That is
    /// every marked store, and every store a room forgets (a choice that
    /// arrived while ro was closed counts too). Their pages wait until each
    /// wipe answers, or until `now` + [`LAUNCH_WAIT`].
    pub fn launch(&mut self, forgetting: &[S], now: Instant) -> Vec<S> {
        let mut wipe = self.marked.clone();
        for store in forgetting {
            if !wipe.contains(store) {
                wipe.push(*store);
            }
        }
        self.wiping = wipe.clone();
        self.until = (!wipe.is_empty()).then(|| now + LAUNCH_WAIT);
        wipe
    }

    /// Whether a page of `store` must wait for its launch wipe at `now`.
    pub fn waits(&self, store: S, now: Instant) -> bool {
        self.wiping.contains(&store) && self.until.is_some_and(|until| now < until)
    }

    /// Whether any page still waits at `now`; false once the wait is over,
    /// so the platform lets every held page open.
    pub fn holding(&self, now: Instant) -> bool {
        !self.wiping.is_empty() && self.until.is_some_and(|until| now < until)
    }

    /// Whether a launch wait ran out at `now` with wipes unanswered: the
    /// platform then lets their pages open ([`Self::stop_waiting`]).
    pub fn expired(&self, now: Instant) -> bool {
        !self.wiping.is_empty() && !self.holding(now)
    }

    /// The launch wait ran out: no page waits any more. The marks stay.
    pub fn stop_waiting(&mut self) {
        self.wiping.clear();
        self.until = None;
    }

    /// A launch wipe of `store` answered: `wiped` when the engine confirmed
    /// it. A confirmed wipe of a store no room forgets drops its mark; any
    /// other keeps it. True: write the record.
    pub fn launch_wiped(&mut self, store: S, wiped: bool, forgetting: &[S]) -> bool {
        self.wiping.retain(|each| *each != store);
        if self.wiping.is_empty() {
            self.until = None;
        }
        if wiped && !forgetting.contains(&store) {
            return self.unmark(store);
        }
        // A store a room forgets keeps its mark: this session will use it.
        self.mark(store, forgetting)
    }

    /// Before a page is built in `store`: marks the store when a room
    /// forgets it. True: write the record now, before the page is built.
    pub fn before_use(&mut self, store: S, forgetting: &[S]) -> bool {
        self.mark(store, forgetting)
    }

    /// The rooms' choices changed: every store a room now forgets is marked
    /// at once. True: write the record.
    pub fn chosen(&mut self, forgetting: &[S]) -> bool {
        let mut changed = false;
        for store in forgetting {
            changed |= self.mark(*store, forgetting);
        }
        changed
    }

    /// The person turned the choice off in a room that uses `store`. What
    /// the store holds now stays, unless another room still forgets it.
    /// True: write the record.
    pub fn turned_off(&mut self, store: S, forgetting: &[S]) -> bool {
        if forgetting.contains(&store) {
            return false;
        }
        self.unmark(store)
    }

    /// What to wipe as ro quits: every marked store. The marks stay; the
    /// next launch wipes again, which costs little, and drops the marks of
    /// stores no room forgets then.
    pub fn quit(&self) -> Vec<S> {
        self.marked.clone()
    }

    fn mark(&mut self, store: S, forgetting: &[S]) -> bool {
        if !forgetting.contains(&store) || self.marked.contains(&store) {
            return false;
        }
        if self.marked.len() >= MAX_MARKED {
            return false;
        }
        self.marked.push(store);
        true
    }

    fn unmark(&mut self, store: S) -> bool {
        let before = self.marked.len();
        self.marked.retain(|each| *each != store);
        self.marked.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A store as a test names it: a profile's own, a sign-in set's, Work's
    /// and an applet's. Only the first two are ever a room's.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Store {
        Main,
        Set(u8),
        Work,
        Applet,
    }

    /// What each store holds, and the wipes asked of it.
    #[derive(Default)]
    struct FakeStores {
        data: BTreeMap<Store, Vec<&'static str>>,
        wiped: Vec<Store>,
    }

    impl FakeStores {
        fn full() -> Self {
            let mut stores = Self::default();
            for store in [
                Store::Main,
                Store::Set(1),
                Store::Set(2),
                Store::Work,
                Store::Applet,
            ] {
                stores.data.insert(store, vec!["cookie"]);
            }
            stores
        }

        fn wipe(&mut self, store: Store) {
            self.wiped.push(store);
            self.data.insert(store, Vec::new());
        }

        fn holds(&self, store: Store) -> bool {
            self.data.get(&store).is_some_and(|data| !data.is_empty())
        }
    }

    /// The durable record, as the platform writes it when a call says so.
    #[derive(Default)]
    struct Disk {
        marked: Vec<Store>,
        writes: usize,
    }

    impl Disk {
        fn save(&mut self, forget: &Forget<Store>, changed: bool) {
            if changed {
                self.marked = forget.marked().to_vec();
                self.writes += 1;
            }
        }
    }

    /// A fake clock: instants a test moves by hand.
    struct Clock(Instant);

    impl Clock {
        fn new() -> Self {
            Self(Instant::now())
        }
        fn now(&self) -> Instant {
            self.0
        }
        fn advance(&mut self, by: Duration) {
            self.0 += by;
        }
    }

    /// (each room's store and whether it forgets, the stores forgotten)
    type Case = (&'static [(Store, bool)], &'static [Store]);

    #[test]
    fn the_stores_rooms_forget_are_named_once_in_room_order() {
        let cases: [Case; 5] = [
            (&[], &[]),
            (&[(Store::Main, false), (Store::Set(1), false)], &[]),
            (
                &[(Store::Set(1), true), (Store::Main, false)],
                &[Store::Set(1)],
            ),
            // Two rooms on the same sign-ins: the store once.
            (&[(Store::Main, true), (Store::Main, true)], &[Store::Main]),
            // A store forgets when any room using it has the choice on.
            (
                &[
                    (Store::Main, false),
                    (Store::Set(2), true),
                    (Store::Main, true),
                ],
                &[Store::Set(2), Store::Main],
            ),
        ];
        for (rooms, expected) in cases {
            assert_eq!(forgetting(rooms.iter().copied()), expected, "{rooms:?}");
        }
    }

    #[test]
    fn a_store_is_marked_on_disk_before_its_first_page_is_built() {
        let mut disk = Disk::default();
        let mut forget = Forget::new(disk.marked.clone());
        let rooms = [Store::Set(1)];
        // The first page asks: the mark is written first.
        let changed = forget.before_use(Store::Set(1), &rooms);
        assert!(changed);
        disk.save(&forget, changed);
        assert_eq!(disk.marked, [Store::Set(1)]);
        // Later pages of the same store write nothing more.
        let changed = forget.before_use(Store::Set(1), &rooms);
        assert!(!changed);
        disk.save(&forget, changed);
        assert_eq!(disk.writes, 1);
        // A store no room forgets is never marked.
        assert!(!forget.before_use(Store::Main, &rooms));
        assert_eq!(forget.marked(), [Store::Set(1)]);
    }

    #[test]
    fn turning_the_choice_on_marks_at_once() {
        let mut forget = Forget::<Store>::default();
        assert!(forget.chosen(&[Store::Main, Store::Set(2)]));
        assert_eq!(forget.marked(), [Store::Main, Store::Set(2)]);
        assert!(!forget.chosen(&[Store::Main, Store::Set(2)]));
    }

    #[test]
    fn a_marked_store_is_wiped_at_quit_and_nothing_else_is() {
        let mut stores = FakeStores::full();
        let mut forget = Forget::<Store>::default();
        let rooms = [Store::Set(1)];
        forget.before_use(Store::Set(1), &rooms);
        for store in forget.quit() {
            stores.wipe(store);
        }
        assert_eq!(stores.wiped, [Store::Set(1)]);
        assert!(!stores.holds(Store::Set(1)));
        for kept in [Store::Main, Store::Set(2), Store::Work, Store::Applet] {
            assert!(stores.holds(kept), "{kept:?}");
        }
        // The mark stays for the next launch.
        assert_eq!(forget.marked(), [Store::Set(1)]);
    }

    #[test]
    fn after_a_kill_the_next_launch_wipes_before_any_page_loads() {
        let mut clock = Clock::new();
        let mut stores = FakeStores::full();
        let mut disk = Disk::default();
        let rooms = [Store::Main];
        // Session one: the room's first page marks the store, then ro is
        // killed before it can quit: no quit wipe runs.
        {
            let mut forget = Forget::new(disk.marked.clone());
            let changed = forget.before_use(Store::Main, &rooms);
            disk.save(&forget, changed);
        }
        // Session two, from the disk alone.
        let mut forget = Forget::new(disk.marked.clone());
        let wipe = forget.launch(&rooms, clock.now());
        assert_eq!(wipe, [Store::Main]);
        // Its pages wait; another store's do not.
        assert!(forget.waits(Store::Main, clock.now()));
        assert!(!forget.waits(Store::Set(1), clock.now()));
        assert!(forget.holding(clock.now()));
        clock.advance(Duration::from_millis(200));
        for store in wipe {
            stores.wipe(store);
            let changed = forget.launch_wiped(store, true, &rooms);
            disk.save(&forget, changed);
        }
        assert!(!forget.waits(Store::Main, clock.now()));
        assert!(!forget.holding(clock.now()));
        assert_eq!(stores.wiped, [Store::Main]);
        // The room still forgets, so its store stays marked.
        assert_eq!(disk.marked, [Store::Main]);
        for kept in [Store::Set(1), Store::Set(2), Store::Work, Store::Applet] {
            assert!(stores.holds(kept), "{kept:?}");
        }
    }

    #[test]
    fn a_choice_that_arrived_while_closed_is_wiped_at_launch() {
        // Another device turned the choice on; this one never marked it.
        let mut forget = Forget::<Store>::default();
        let wipe = forget.launch(&[Store::Set(2)], Instant::now());
        assert_eq!(wipe, [Store::Set(2)]);
    }

    #[test]
    fn a_failed_or_late_wipe_keeps_its_mark_and_the_wait_ends() {
        let mut clock = Clock::new();
        let rooms: [Store; 0] = [];
        let mut forget = Forget::new([Store::Set(1), Store::Set(2)]);
        let wipe = forget.launch(&rooms, clock.now());
        assert_eq!(wipe, [Store::Set(1), Store::Set(2)]);
        // The engine says the first did not finish: its mark stays.
        assert!(!forget.launch_wiped(Store::Set(1), false, &rooms));
        assert_eq!(forget.marked(), [Store::Set(1), Store::Set(2)]);
        // The second never answers. Its pages wait no longer than the limit.
        assert!(forget.waits(Store::Set(2), clock.now()));
        clock.advance(LAUNCH_WAIT);
        assert!(!forget.waits(Store::Set(2), clock.now()));
        assert!(!forget.holding(clock.now()));
        assert!(forget.expired(clock.now()));
        forget.stop_waiting();
        assert!(!forget.expired(clock.now()));
        assert_eq!(forget.marked(), [Store::Set(1), Store::Set(2)]);
    }

    #[test]
    fn a_confirmed_wipe_of_a_store_no_room_forgets_drops_its_mark() {
        let mut forget = Forget::new([Store::Set(1)]);
        let wipe = forget.launch(&[], Instant::now());
        assert!(forget.launch_wiped(wipe[0], true, &[]));
        assert!(forget.marked().is_empty());
        // Nothing to wipe the time after.
        assert!(forget.launch(&[], Instant::now()).is_empty());
    }

    #[test]
    fn turning_off_keeps_the_data_unless_another_room_still_forgets() {
        let mut forget = Forget::new([Store::Main, Store::Set(1)]);
        // Another room on Main still has the choice on: the mark stays.
        assert!(!forget.turned_off(Store::Main, &[Store::Main]));
        assert_eq!(forget.marked(), [Store::Main, Store::Set(1)]);
        // The last room on the set turned it off: nothing is wiped.
        assert!(forget.turned_off(Store::Set(1), &[Store::Main]));
        assert_eq!(forget.marked(), [Store::Main]);
        assert_eq!(forget.quit(), [Store::Main]);
    }

    #[test]
    fn off_everywhere_wipes_nothing() {
        let mut clock = Clock::new();
        let mut stores = FakeStores::full();
        let mut forget = Forget::<Store>::default();
        let rooms = forgetting([(Store::Main, false), (Store::Set(1), false)]);
        assert!(!forget.before_use(Store::Main, &rooms));
        assert!(!forget.chosen(&rooms));
        for store in forget.quit() {
            stores.wipe(store);
        }
        for store in forget.launch(&rooms, clock.now()) {
            stores.wipe(store);
        }
        clock.advance(Duration::from_secs(1));
        assert!(stores.wiped.is_empty());
        assert!(!forget.holding(clock.now()));
        assert!(!forget.waits(Store::Main, clock.now()));
    }

    #[test]
    fn the_macs_record_reads_leniently_and_writes_only_what_it_holds() {
        let profile = ProfileId::generate();
        let set = crate::ids::LoginSetId::generate();
        let record = ForgetRecord {
            rooms: vec![SpaceId::generate()],
            stores: vec![
                StoreKey {
                    profile,
                    jar: Jar::Main,
                },
                StoreKey {
                    profile,
                    jar: Jar::Set(set),
                },
            ],
        };
        assert_eq!(ForgetRecord::read(Some(&record.text())), record);
        // Main is written as no jar at all.
        let text: serde_json::Value = serde_json::from_str(&record.text()).unwrap();
        assert!(text["stores"][0].get("jar").is_none());
        for broken in [
            None,
            Some(""),
            Some("{"),
            Some("[]"),
            Some(r#"{"rooms": 3}"#),
        ] {
            assert_eq!(
                ForgetRecord::read(broken),
                ForgetRecord::default(),
                "{broken:?}"
            );
        }
        let newer = r#"{"rooms":[],"stores":[],"later":1}"#;
        assert_eq!(ForgetRecord::read(Some(newer)), ForgetRecord::default());
    }

    #[test]
    fn only_a_durable_store_has_a_key() {
        let profile = ProfileId::generate();
        let set = crate::ids::LoginSetId::generate();
        let main = Some(StoreKey {
            profile,
            jar: Jar::Main,
        });
        assert_eq!(StoreKey::of(Partition::Default(profile)), main);
        assert_eq!(StoreKey::of(Partition::Persistent(profile)), main);
        assert_eq!(
            StoreKey::of(Partition::Jar(profile, set)),
            Some(StoreKey {
                profile,
                jar: Jar::Set(set),
            })
        );
        // A private window's store keeps nothing, so it never forgets.
        assert_eq!(StoreKey::of(Partition::Ephemeral(profile)), None);
    }

    #[test]
    fn the_record_is_bounded_and_read_back_without_repeats() {
        let forget = Forget::new([Store::Main, Store::Main, Store::Set(1)]);
        assert_eq!(forget.marked(), [Store::Main, Store::Set(1)]);
        let many = Forget::new((0..=255u8).map(Store::Set).chain([Store::Main]));
        assert_eq!(many.marked().len(), MAX_MARKED);
    }
}

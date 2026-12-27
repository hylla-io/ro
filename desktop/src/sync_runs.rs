//! Agent work between this computer and the group's others, over the layer below
//! ([`ro_sync::household::runs`]): one [`Runs`] for the whole program, opened
//! with the listener, and one [`Asks`](ro_sync::household::runs::Asks).
//!
//! What this computer does for the others is in [`host`], in a build that has
//! Work, on a Mac: only a Mac listens, so only a Mac can be asked. Whether it
//! does any now is one [`Switch`].
//!
//! What this computer asks of another is in [`ask`], where it stands in [`why`],
//! and [`follow`] goes after it by itself. Every system has these. No screen
//! asks another computer yet.

use ro_sync::household::hushall::remote::Agent;
use ro_sync::household::runs::{RunClock, RunnerClock, Runs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no screen asks another computer yet")
)]
pub(crate) mod ask;
pub(crate) mod follow;
#[cfg(all(target_os = "macos", feature = "work-product"))]
pub(crate) mod host;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no screen asks another computer yet")
)]
pub(crate) mod why;

/// The runs of this program, once they are open.
static RUNS: OnceLock<Arc<Runs>> = OnceLock::new();
/// The runs were opened, or could not be.
static OPENED: AtomicBool = AtomicBool::new(false);
static SWITCH: LazyLock<Arc<Switch>> = LazyLock::new(Arc::default);

/// The one clock of both sides, for as long as the program runs.
fn clock() -> Arc<RunClock> {
    static CLOCK: LazyLock<Arc<RunnerClock>> = LazyLock::new(|| Arc::new(RunnerClock::new()));
    let clock: Arc<RunnerClock> = Arc::clone(&CLOCK);
    clock
}

/// Whether this computer does work for others, as its person set it. It is asked
/// before every step, so it reads memory only.
#[derive(Debug, Default)]
#[cfg_attr(
    not(all(target_os = "macos", feature = "work-product")),
    allow(dead_code)
)]
pub(crate) struct Switch {
    /// The application is there to do it.
    ready: AtomicBool,
    ai: AtomicBool,
    work: AtomicBool,
    sync: AtomicBool,
    /// The profile in front has a model that can be used. It counts for a new run
    /// only: one that runs has the models of its own profile, and its calls say
    /// when a key is gone.
    model: AtomicBool,
    /// This computer goes out by no proxy, so it can tell which pages are public.
    /// For a new run only, too.
    direct: AtomicBool,
    /// How many [`Pause`]s hold it.
    pauses: AtomicUsize,
}

#[cfg_attr(
    not(all(target_os = "macos", feature = "work-product")),
    allow(dead_code)
)]
impl Switch {
    fn on(&self) -> bool {
        [&self.ready, &self.ai, &self.work, &self.sync]
            .iter()
            .all(|flag| flag.load(Ordering::SeqCst))
    }

    fn agent(&self) -> Agent {
        if !self.on() || self.pauses.load(Ordering::SeqCst) > 0 {
            Agent::Off
        } else if !self.model.load(Ordering::SeqCst) {
            Agent::NoModel
        } else if !self.direct.load(Ordering::SeqCst) {
            Agent::Proxy
        } else {
            Agent::Ready
        }
    }
}

/// While this is there, no work for others starts or goes on here.
#[must_use]
struct Pause(Arc<Switch>);

impl Drop for Pause {
    fn drop(&mut self) {
        self.0.pauses.fetch_sub(1, Ordering::SeqCst);
    }
}

fn pause_of(switch: &Arc<Switch>) -> Pause {
    switch.pauses.fetch_add(1, Ordering::SeqCst);
    Pause(Arc::clone(switch))
}

/// Stops all that runs here for others, then does `act`, and takes nothing new
/// until that is done: this computer starts over or leaves its group.
pub(crate) fn while_paused<T>(act: impl FnOnce() -> T) -> T {
    let done = while_paused_of(&SWITCH, stop_all, act);
    // What was found for devices that belong no more goes now.
    if let Some(runs) = RUNS.get() {
        tidy(runs);
    }
    done
}

/// Deletes the results that are owed to nobody any more, and reads anew who
/// still waits for one. What could not be read is tried at the next round.
fn tidy(runs: &Runs) {
    let _ = runs.prune();
    #[cfg(all(target_os = "macos", feature = "work-product"))]
    host::look_who_waits(runs);
}

fn while_paused_of<T>(switch: &Arc<Switch>, stop: impl FnOnce(), act: impl FnOnce() -> T) -> T {
    let _paused = pause_of(switch);
    stop();
    act()
}

/// Whether this computer says to the others that it takes their work. None while
/// the application is still starting and nobody knows.
pub(crate) fn offers() -> Option<bool> {
    let host = cfg!(all(target_os = "macos", feature = "work-product"));
    offers_of(
        host,
        SWITCH.ready.load(Ordering::SeqCst) && OPENED.load(Ordering::SeqCst),
        RUNS.get().is_some_and(|runs| runs.offers()),
    )
}

fn offers_of(host: bool, known: bool, offers: bool) -> Option<bool> {
    if host && !known {
        return None;
    }
    Some(host && offers)
}

/// Stops all that runs here for others.
pub(crate) fn stop_all() {
    #[cfg(test)]
    tests::STOPS.set(tests::stops() + 1);
    if let Some(runs) = RUNS.get() {
        runs.stop_all();
    }
}

/// Stops all that runs, after the switch was turned off. The look first, so that
/// each run hears why; an act that hangs keeps that look from it, and it is
/// stopped all the same.
fn turned_off(runs: &Runs) {
    runs.tick();
    runs.stop_all();
}

/// Held while the setting for sync is read or stored, so that a look never
/// brings back what was just turned off.
static SETTING: Mutex<()> = Mutex::new(());

/// Stores with `store` that sync is `on`. Turned off, all that runs here for
/// others is stopped first. It may wait for the disk.
pub(crate) fn set_sync(on: bool, store: impl FnOnce()) {
    set_sync_of(&SWITCH, RUNS.get(), on, store);
    #[cfg(all(target_os = "macos", feature = "work-product"))]
    host::sync_changed();
}

fn set_sync_of(switch: &Switch, runs: Option<&Arc<Runs>>, on: bool, store: impl FnOnce()) {
    let _held = SETTING.lock().unwrap_or_else(PoisonError::into_inner);
    if !on {
        note_sync(switch, runs, false);
    }
    store();
    note_sync(switch, runs, on);
}

/// Notes whether sync is on. Turned off, all that runs here for others stops.
fn note_sync(switch: &Switch, runs: Option<&Arc<Runs>>, on: bool) {
    let was = switch.sync.swap(on, Ordering::SeqCst);
    if let Some(runs) = runs.filter(|_| was && !on) {
        turned_off(runs);
    }
}

/// Notes whether AI and Work are on, as they were stored. It returns at once:
/// what runs stops on a thread of its own.
#[cfg(feature = "work-product")]
pub(crate) fn note_work(ai: bool, work: bool) {
    note_work_of(&SWITCH, RUNS.get(), ai, work);
    #[cfg(target_os = "macos")]
    if ai && work {
        host::look_again();
    }
}

#[cfg(feature = "work-product")]
fn note_work_of(switch: &Switch, runs: Option<&Arc<Runs>>, ai: bool, work: bool) {
    let was = switch.ai.swap(ai, Ordering::SeqCst) & switch.work.swap(work, Ordering::SeqCst);
    if let Some(runs) = runs.filter(|_| was && !(ai && work)).cloned() {
        let spawned = std::thread::Builder::new()
            .name("ro-runs-off".into())
            .spawn(move || turned_off(&runs));
        // The timer finds the switch off within five seconds.
        drop(spawned);
    }
}

/// Ends every run for others with its true cost, before the application goes.
/// Where none runs it returns at once.
#[cfg(feature = "work-product")]
pub(crate) async fn quit() {
    #[cfg(target_os = "macos")]
    host::quit().await;
}

/// A look at each household round: the setting for sync, which another program
/// can change, results nobody waits for any more, whether there is a model and no
/// proxy, and works that a crash left. A setting that could not be read (None) is
/// as it was.
pub(crate) fn round(sync: impl FnOnce() -> Option<bool>) {
    round_of(&SWITCH, RUNS.get(), sync);
    // Also when the look below cannot read who waits.
    #[cfg(all(target_os = "macos", feature = "work-product"))]
    host::sync_changed();
    if let Some(runs) = RUNS.get() {
        tidy(runs);
    }
    #[cfg(all(target_os = "macos", feature = "work-product"))]
    host::look_again();
}

fn round_of(switch: &Switch, runs: Option<&Arc<Runs>>, sync: impl FnOnce() -> Option<bool>) {
    let _held = SETTING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(on) = sync() {
        note_sync(switch, runs, on);
    }
}

/// Opens both sides over `data_dir` and starts the timer of the first. None when
/// that fails, as when another ro has it: then no other computer's ask is
/// answered.
#[cfg(target_os = "macos")]
pub(crate) fn open(data_dir: &std::path::Path) -> Option<Arc<Runs>> {
    follow::start(data_dir);
    #[cfg(feature = "work-product")]
    let host = host::shared(&SWITCH, clock());
    #[cfg(not(feature = "work-product"))]
    let host = Arc::new(none::NoRuns);
    let opened =
        Runs::open(data_dir, host, clock()).and_then(|runs| runs.start_timer().map(|()| runs));
    let runs = match opened {
        Ok(runs) => Some(Arc::clone(RUNS.get_or_init(|| runs))),
        Err(_) => {
            eprintln!("sync: the agent work of other computers could not be opened");
            None
        }
    };
    #[cfg(feature = "work-product")]
    if let Some(runs) = &runs {
        host::watch_sleep(runs);
        host::look_who_waits(runs);
        // Only now it is known that the works left are this program's to delete.
        host::look_again();
    }
    OPENED.store(true, Ordering::SeqCst);
    runs
}

#[cfg(all(target_os = "macos", not(feature = "work-product")))]
mod none {
    use ro_sync::household::hushall::remote::Agent;
    use ro_sync::household::hushall::run::RunState;
    use ro_sync::household::runs::{RunHost, RunKey, Work};

    /// The application's part of runs, in a build without Work: it says so to
    /// nobody, and refuses every start as turned off.
    pub(super) struct NoRuns;

    impl RunHost for NoRuns {
        fn offers(&self) -> bool {
            false
        }

        fn agent(&self) -> Agent {
            Agent::Off
        }

        /// Never reached, since every start is refused as turned off. If it were,
        /// the work is over at once and cost nothing.
        fn start(&self, work: Work) {
            let why = RunState::Failed("not_ready".into());
            let _ = work.guard.finish(why, Some(0), None);
        }

        fn stop(&self, _: &RunKey) {}

        fn heard(&self, _: &RunKey) {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// How often this test called [`stop_all`].
        pub(super) static STOPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn stops() -> usize {
        STOPS.get()
    }

    pub(super) fn all_on() -> Arc<Switch> {
        let switch = Switch::default();
        for flag in [
            &switch.ready,
            &switch.ai,
            &switch.work,
            &switch.sync,
            &switch.model,
            &switch.direct,
        ] {
            flag.store(true, Ordering::SeqCst);
        }
        Arc::new(switch)
    }

    #[test]
    fn the_switch_is_on_only_with_everything_there() {
        assert_eq!(Switch::default().agent(), Agent::Off, "not ready yet");
        let switch = all_on();
        assert_eq!(switch.agent(), Agent::Ready);
        for flag in [&switch.ready, &switch.ai, &switch.work, &switch.sync] {
            flag.store(false, Ordering::SeqCst);
            assert_eq!((switch.agent(), switch.on()), (Agent::Off, false));
            flag.store(true, Ordering::SeqCst);
        }
        switch.model.store(false, Ordering::SeqCst);
        assert_eq!((switch.agent(), switch.on()), (Agent::NoModel, true));
        switch.model.store(true, Ordering::SeqCst);
        switch.direct.store(false, Ordering::SeqCst);
        assert_eq!((switch.agent(), switch.on()), (Agent::Proxy, true));
        switch.direct.store(true, Ordering::SeqCst);
        // Two pauses at once: the switch waits for both.
        let (one, two) = (pause_of(&switch), pause_of(&switch));
        drop(one);
        assert_eq!(switch.agent(), Agent::Off);
        drop(two);
        assert_eq!(switch.agent(), Agent::Ready);
    }

    #[test]
    fn sync_turned_off_is_off_before_it_is_stored() {
        let on = || SWITCH.sync.load(Ordering::SeqCst);
        set_sync(true, || assert!(!on(), "on only once it is stored"));
        assert!(on());
        set_sync(false, || assert!(!on(), "off before it is stored"));
        assert!(!on());
        round(|| Some(true));
        assert!(on());
        round(|| None);
        assert!(on(), "a setting nobody could read turns nothing off");
        round(|| Some(false));
        assert!(!on());
        round(|| None);
        assert!(!on());
    }

    #[test]
    fn nothing_is_said_to_the_others_until_the_application_knows() {
        assert_eq!(offers_of(true, false, false), None);
        assert_eq!(offers_of(true, true, false), Some(false));
        assert_eq!(offers_of(true, true, true), Some(true));
        // A system that never does others' work says so at once.
        assert_eq!(offers_of(false, false, false), Some(false));
        assert_eq!(offers_of(false, true, true), Some(false));
        // With nothing open, there is nothing to stop.
        stop_all();
    }
}

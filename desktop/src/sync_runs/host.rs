//! The work this Mac does for the group's other computers: who runs, how each is
//! stopped, and how it ends. The work itself is a [`RemoteLead`]'s.
//!
//! Each run has a supervisor. It owns what the run works under and gives it to
//! the work only for one act at a time ([`GuardHold`]). At the end every open
//! call and page is closed, the end is written down with what was found, and then
//! the work it made is deleted. ro is kept at full speed for the computer that
//! asked, until that one heard the end, while sync is on.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{ns_string, NSActivityOptions, NSProcessInfo};
use ro_app::work_lead::remote::{RemoteEnd, RemoteHold, RemoteNo, RemoteRun, RemoteStop};
use ro_core::work::WorkId;
use ro_sync::household::hushall::remote::Agent;
use ro_sync::household::hushall::run::{RunState, Stop};
use ro_sync::household::runs::{
    NoStep, RunClock, RunGuard, RunHost, RunKey, Runs, RunsError, Work,
};
use ro_sync::Zeroizing;
use tokio::sync::watch;

use super::ask::{MAX_TEXT_BYTES, RUN_KIND};
use super::Switch;
use crate::work_provider::AppLead;

/// How often the watch looks whether the Mac slept.
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// How far the clock that goes on through sleep may run ahead of the other.
const SLEPT_BY: Duration = Duration::from_secs(2);
/// How long work that was told to stop may take to end by itself.
const CUT_AFTER: Duration = Duration::from_secs(20);
/// The same while ro quits.
const CUT_AT_QUIT: Duration = Duration::from_millis(600);
/// How long deleting a run's work may take. What is left is deleted at a later
/// look.
const CLEAN_WITHIN: Duration = Duration::from_secs(15);
const CLEAN_AT_QUIT: Duration = Duration::from_millis(300);
/// How long a quit waits for all of it, within its bound for Work.
const QUIT_WITHIN: Duration = Duration::from_millis(1_400);
/// How long a word to stop an attempt nobody knows is kept, and how many are.
const MARKS_FOR: Duration = Duration::from_secs(10 * 60);
const MARKS: usize = 256;

pub(crate) type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// Whether a work is one of a run that is not over.
pub(crate) type Running = Box<dyn Fn(WorkId) -> bool + Send + Sync>;

/// The application that does one piece of work.
pub(crate) trait RemoteLead: Send + Sync {
    /// Does `text` in the new work `work`, every act under `remote`. When that is
    /// stopped it ends by itself; dropped, it closes what it opened.
    fn run(
        self: Arc<Self>,
        work: WorkId,
        text: Zeroizing<String>,
        remote: RemoteRun,
    ) -> Later<RemoteEnd>;
    /// Deletes every work made for a run, except those `running` names. It asks
    /// that after it read which there are: a new run is in the table first.
    fn clean(self: Arc<Self>, running: Running) -> Later<()>;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How far the clock that goes on through sleep is ahead of the one that stops.
/// None without such a clock.
fn ahead(clock: &RunClock) -> Option<Duration> {
    // In this order a pause between the two readings looks like no sleep.
    let continuous = clock.continuous()?;
    Some(continuous.saturating_sub(clock.mono()))
}

/// What a run works under, for its acts alone.
struct GuardHold {
    /// Gone once the run is over.
    guard: RwLock<Option<RunGuard>>,
    /// The first word that stopped it.
    why: Mutex<Option<Stop>>,
    clock: Arc<RunClock>,
    /// [`ahead`] when it started.
    ahead: Option<Duration>,
}

impl GuardHold {
    fn new(guard: RunGuard, clock: &Arc<RunClock>) -> Self {
        Self {
            guard: RwLock::new(Some(guard)),
            why: Mutex::default(),
            ahead: ahead(&**clock),
            clock: Arc::clone(clock),
        }
    }

    /// Whether the Mac slept since the run started. Without a clock that tells,
    /// nobody knows, which counts as sleep.
    fn slept(&self) -> bool {
        match (self.ahead, ahead(&*self.clock)) {
            (Some(then), Some(now)) => now.saturating_sub(then) > SLEPT_BY,
            _ => true,
        }
    }

    fn note(&self, why: Stop) {
        lock(&self.why).get_or_insert(why);
    }

    /// Why it was stopped, once something stopped it.
    fn stopped_by(&self) -> Stop {
        if let Some(why) = *lock(&self.why) {
            return why;
        }
        let guard = self.guard.read().unwrap_or_else(PoisonError::into_inner);
        match guard.as_ref().map(RunGuard::check) {
            Some(Err(NoStep::Stopped(why))) => why,
            _ => Stop::Cancelled,
        }
    }

    /// Takes the guard away. It waits for an act that is under way.
    fn let_go(&self) -> Option<RunGuard> {
        self.guard
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Notes the end, and what was found, in one. It waits for an act that is
    /// under way.
    fn finish(&self, state: RunState, spent: u64, found: Option<Zeroizing<String>>) {
        if let Some(guard) = self.let_go() {
            // A disk that refuses them gets them at a later look: until then both
            // are in memory alone.
            let _ = guard.finish(state, Some(spent), found);
        }
    }
}

impl RemoteHold for GuardHold {
    fn act(&self, act: Box<dyn FnOnce() + Send>) -> Result<(), RemoteNo> {
        // The look every second may not have come yet.
        if self.slept() {
            self.note(Stop::Slept);
            return Err(RemoteNo::Stopped);
        }
        let guard = self.guard.read().unwrap_or_else(PoisonError::into_inner);
        let Some(guard) = guard.as_ref() else {
            return Err(RemoteNo::Stopped);
        };
        match guard.act(act) {
            Ok(()) => Ok(()),
            Err(NoStep::Unread) => Err(RemoteNo::Unread),
            Err(NoStep::Stopped(why)) => {
                self.note(why);
                Err(RemoteNo::Stopped)
            }
        }
    }
}

/// A run that is not over yet.
struct Live {
    work: WorkId,
    remote: RemoteRun,
    hold: Arc<GuardHold>,
}

#[derive(Default)]
struct Table {
    live: BTreeMap<RunKey, Live>,
    /// Attempts whose end their askers do not know yet.
    unheard: BTreeSet<RunKey>,
    /// Counts the changes of `unheard`.
    changes: u64,
    /// Attempts told to stop that nobody knew, and when: one may start after.
    marks: VecDeque<(RunKey, Duration)>,
    quitting: bool,
    /// There while anything runs, or is unheard with sync on: a hidden ro would be
    /// slowed down otherwise, and could not answer the one who asks.
    awake: Option<Box<dyn Send>>,
}

/// How long the parts of an end may take. Tests make them short.
#[derive(Clone, Copy)]
struct Times {
    cut: Duration,
    cut_at_quit: Duration,
}

type Log = Box<dyn Fn(&str) + Send + Sync>;
/// Asks the system to keep the program at full speed until the answer is dropped.
type Awake = Box<dyn Fn() -> Box<dyn Send> + Send + Sync>;

/// Whether a run that comes into the table may work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum May {
    Work,
    /// It was told to stop before it came.
    Told,
    /// ro quits.
    Quits,
}

pub(super) struct Host {
    switch: Arc<Switch>,
    clock: Arc<RunClock>,
    /// A Mac with a clock that goes on through its sleep, which is no virtual
    /// machine.
    may_run: bool,
    runtime: tokio::runtime::Handle,
    lead: OnceLock<Arc<dyn RemoteLead>>,
    table: Mutex<Table>,
    /// How many runs are not over yet.
    count: watch::Sender<usize>,
    quit: watch::Sender<bool>,
    times: Times,
    log: Log,
    awake: Awake,
    /// Itself, for the tasks it starts.
    this: std::sync::Weak<Self>,
}

impl Host {
    fn new(
        switch: Arc<Switch>,
        clock: Arc<RunClock>,
        runtime: tokio::runtime::Handle,
        times: Times,
        log: Log,
        awake: Awake,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            switch,
            may_run: clock.continuous().is_some(),
            clock,
            runtime,
            lead: OnceLock::new(),
            table: Mutex::default(),
            count: watch::channel(0).0,
            quit: watch::channel(false).0,
            times,
            log,
            awake,
            this: this.clone(),
        })
    }

    /// Holds the program at full speed, or lets that go. An end that is owed holds
    /// it only while sync is on: without it nobody can ask here.
    fn stay_awake(&self, table: &mut Table) {
        let owes = !table.unheard.is_empty() && self.switch.sync.load(Ordering::SeqCst);
        if table.live.is_empty() && !owes {
            table.awake = None;
        } else if table.awake.is_none() {
            table.awake = Some((self.awake)());
        }
    }

    /// Sync was turned on or off.
    fn sync_changed(&self) {
        self.stay_awake(&mut lock(&self.table));
    }

    /// Puts a run into the table, and says whether it may work.
    fn enter(&self, key: &RunKey, live: Live) -> May {
        let mut table = lock(&self.table);
        let may = if table.quitting {
            May::Quits
        } else if table.marks.iter().any(|(marked, _)| marked == key) {
            May::Told
        } else {
            May::Work
        };
        table.live.insert(key.clone(), live);
        self.stay_awake(&mut table);
        self.count.send_replace(table.live.len());
        may
    }

    fn leave(&self, key: &RunKey) {
        let mut table = lock(&self.table);
        table.live.remove(key);
        self.stay_awake(&mut table);
        self.count.send_replace(table.live.len());
    }

    /// Notes that the asker of `key` is about to be owed its end: before that end
    /// is on disk, since the asker may hear it, and say so, at once after.
    fn owes(&self, key: &RunKey) {
        let mut table = lock(&self.table);
        table.unheard.insert(key.clone());
        table.changes += 1;
    }

    /// Reads anew who does not know an end yet: after a restart, and when one is
    /// owed no more because its time is over or its asker left. `owed` reads the
    /// disk, so it is asked with no lock held, and again when one was noted or
    /// heard meanwhile.
    pub(super) fn look_who_waits(&self, owed: impl Fn() -> Result<BTreeSet<RunKey>, RunsError>) {
        const TRIES: usize = 3;
        for _ in 0..TRIES {
            let before = lock(&self.table).changes;
            let Ok(mut owed) = owed() else {
                return;
            };
            let mut table = lock(&self.table);
            if table.changes != before {
                continue;
            }
            // Noted, and not on disk yet.
            let ending = table.live.keys().filter(|key| table.unheard.contains(key));
            owed.extend(ending.cloned());
            table.unheard = owed;
            self.stay_awake(&mut table);
            return;
        }
    }

    fn runs(&self, work: WorkId) -> bool {
        lock(&self.table)
            .live
            .values()
            .any(|live| live.work == work)
    }

    /// Stops every run that began before the Mac slept. True when there was one.
    fn look_for_sleep(&self) -> bool {
        let slept: Vec<_> = lock(&self.table)
            .live
            .values()
            .filter(|live| live.remote.stopped().is_none() && live.hold.slept())
            .map(|live| (live.remote.clone(), Arc::clone(&live.hold)))
            .collect();
        for (remote, hold) in &slept {
            hold.note(Stop::Slept);
            remote.stop();
        }
        !slept.is_empty()
    }

    /// Stops all that runs, takes nothing new, and waits until every run is over
    /// with its true cost.
    async fn shut_down(&self) {
        let running: Vec<_> = {
            let mut table = lock(&self.table);
            table.quitting = true;
            table
                .live
                .values()
                .map(|live| (live.remote.clone(), Arc::clone(&live.hold)))
                .collect()
        };
        self.quit.send_replace(true);
        for (remote, hold) in running {
            // A run that is only now at its end keeps that.
            if remote.stopped().is_none() {
                hold.note(Stop::Restarted);
                remote.stop();
            }
        }
        let mut count = self.count.subscribe();
        let _ = count.wait_for(|count| *count == 0).await;
    }

    /// `within`, or `at_quit` from the moment ro quits.
    async fn time_for(&self, within: Duration, at_quit: Duration) {
        let mut quit = self.quit.subscribe();
        let quits = async {
            let _ = quit.wait_for(|quit| *quit).await;
            tokio::time::sleep(at_quit).await;
        };
        tokio::select! {
            () = tokio::time::sleep(within) => {}
            () = quits => {}
        }
    }

    /// One run from its start to its end.
    async fn supervise(self: Arc<Self>, over: Over, asked: Asked, work: WorkId) {
        let Asked {
            kind,
            text,
            remote,
            hold,
            may,
        } = asked;
        let lead = self.lead.get().cloned();
        let refused = if kind != RUN_KIND {
            Some("kind_unknown")
        } else if text.len() > MAX_TEXT_BYTES {
            Some("too_long")
        } else if lead.is_none() {
            Some("not_ready")
        } else {
            None
        };
        if !may {
            remote.stop();
        }
        let ended = match (&lead, refused) {
            (_, Some(word)) => Ok(Err(word)),
            _ if !may => Ok(Ok(RemoteEnd::Stopped)),
            (None, None) => Ok(Err("not_ready")),
            (Some(lead), None) => {
                let mut task = tokio::spawn(Arc::clone(lead).run(work, text, remote.clone()));
                let by_itself = async {
                    tokio::select! {
                        biased;
                        ended = &mut task => return Some(ended),
                        () = remote.wait_stopped() => {}
                    }
                    tokio::select! {
                        biased;
                        ended = &mut task => Some(ended),
                        () = self.time_for(self.times.cut, self.times.cut_at_quit) => None,
                    }
                };
                match by_itself.await {
                    Some(ended) => ended.map(Ok),
                    None => {
                        task.abort();
                        (&mut task).await.map(Ok)
                    }
                }
            }
        };
        let spent_all = remote.stopped() == Some(RemoteStop::Spent);
        // Every call and page it opened is gone after this, and no other begins.
        remote.close().await;
        let spent = remote.total();
        // The end and what was found are one commit, before the work goes: a crash
        // in between leaves a work to delete, never an end without its text. When
        // the disk refuses that commit the work goes all the same, since nothing
        // reads a result out of it: a crash before the next try loses the result.
        let noted = tokio::task::spawn_blocking(move || {
            let (state, found) = state_of(ended, spent_all, &hold);
            (over.host.log)(&format!(
                "runs: run={} attempt={} state={} spent_micro_usd={spent}",
                over.key.run.as_str(),
                over.key.attempt,
                word_of(&state),
            ));
            over.host.owes(&over.key);
            hold.finish(state, spent, found);
            over
        });
        // It leaves the table only after its work is gone.
        let _over = noted.await;
        if let Some(lead) = lead {
            let this = Arc::clone(&self);
            let others = Box::new(move |other| other != work && this.runs(other));
            let mut clean = tokio::spawn(async move { lead.clean(others).await });
            tokio::select! {
                _ = &mut clean => {}
                () = self.time_for(CLEAN_WITHIN, CLEAN_AT_QUIT) => clean.abort(),
            }
        }
    }
}

/// Takes a run out of the table when it is dropped, however its supervisor ends.
/// One that ended without its word, by a panic, lets its guard go too: the core
/// reads that as a restart at full cost.
struct Over {
    host: Arc<Host>,
    key: RunKey,
    hold: Arc<GuardHold>,
    remote: RemoteRun,
}

impl Drop for Over {
    fn drop(&mut self) {
        // An open call, page or task of the lead ends before the group can hear
        // that the run is over. After a full end this changes nothing.
        self.remote.stop();
        self.hold.let_go();
        self.host.leave(&self.key);
    }
}

/// One piece of work as its supervisor takes it.
struct Asked {
    kind: String,
    text: Zeroizing<String>,
    remote: RemoteRun,
    hold: Arc<GuardHold>,
    may: bool,
}

type Ended = Result<Result<RemoteEnd, &'static str>, tokio::task::JoinError>;

/// What the group hears of how a run ended: a fixed word for a failure, never
/// what a model or a page said. What was found is there only with the end `Done`.
fn state_of(
    ended: Ended,
    spent_all: bool,
    hold: &GuardHold,
) -> (RunState, Option<Zeroizing<String>>) {
    let failed = |word: &str| (RunState::Failed(word.into()), None);
    // What stopped it counts, whatever it made of that.
    if let Some(why) = *lock(&hold.why) {
        return (RunState::Stopped(why), None);
    }
    match ended {
        Ok(Ok(RemoteEnd::Finished { text })) => (RunState::Done, Some(text)),
        Ok(Ok(RemoteEnd::Spent)) => (RunState::Stopped(Stop::Spent), None),
        Ok(Ok(RemoteEnd::Stopped)) => (RunState::Stopped(hold.stopped_by()), None),
        Ok(Ok(RemoteEnd::ModelFailed)) => failed("model"),
        Ok(Ok(RemoteEnd::Unfinished)) => failed("not_finished"),
        Ok(Ok(RemoteEnd::Failed)) => failed("could_not_run"),
        Ok(Err(word)) => failed(word),
        // Cut after the money was gone.
        Err(error) if error.is_cancelled() && spent_all => (RunState::Stopped(Stop::Spent), None),
        Err(error) if error.is_cancelled() => (RunState::Stopped(hold.stopped_by()), None),
        Err(_) => failed("internal"),
    }
}

fn word_of(state: &RunState) -> String {
    match state {
        RunState::Done => "done".into(),
        RunState::Failed(word) => format!("failed:{word}"),
        RunState::Stopped(why) => format!("stopped:{why:?}"),
        _ => "other".into(),
    }
}

impl RunHost for Host {
    fn offers(&self) -> bool {
        self.may_run && self.switch.on()
    }

    fn agent(&self) -> Agent {
        self.switch.agent()
    }

    fn start(&self, work: Work) {
        let Work {
            run,
            kind,
            text,
            micro_usd,
            guard,
            ..
        } = work;
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let hold = Arc::new(GuardHold::new(guard, &self.clock));
        let remote = RemoteRun::new(hold.clone(), micro_usd);
        let id = WorkId::generate();
        let live = Live {
            work: id,
            remote: remote.clone(),
            hold: hold.clone(),
        };
        let may = self.enter(&run, live);
        let over = Over {
            host: Arc::clone(&this),
            key: run,
            hold: hold.clone(),
            remote: remote.clone(),
        };
        if may == May::Quits {
            hold.note(Stop::Restarted);
        }
        let may = may == May::Work;
        let asked = Asked {
            kind,
            text,
            remote,
            hold,
            may,
        };
        self.runtime.spawn(this.supervise(over, asked, id));
    }

    fn stop(&self, run: &RunKey) {
        let remote = {
            let mut table = lock(&self.table);
            let now = self.clock.mono();
            table
                .marks
                .retain(|(_, at)| now.saturating_sub(*at) < MARKS_FOR);
            let known = table.live.get(run).map(|live| live.remote.clone());
            if known.is_none() && !table.marks.iter().any(|(marked, _)| marked == run) {
                if table.marks.len() >= MARKS {
                    table.marks.pop_front();
                }
                table.marks.push_back((run.clone(), now));
            }
            known
        };
        if let Some(remote) = remote {
            remote.stop();
        }
    }

    fn heard(&self, run: &RunKey) {
        let mut table = lock(&self.table);
        if table.unheard.remove(run) {
            table.changes += 1;
            self.stay_awake(&mut table);
        }
    }
}

/// Tells macOS that ro works, so that it does not slow down a hidden ro. The Mac
/// may still go to sleep by itself.
struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: the token is opaque and only handed back, once, to `endActivity:`.
// NSProcessInfo may be used from any thread.
unsafe impl Send for Activity {}

impl Activity {
    fn begin() -> Self {
        Self(
            NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                ns_string!("Work for another of your computers"),
            ),
        )
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: this is the token `beginActivityWithOptions:reason:` gave.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

// The one host of the program.

static HOST: OnceLock<Arc<Host>> = OnceLock::new();
/// Set when the Mac woke, for the watch.
static WOKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

pub(super) fn shared(switch: &Arc<Switch>, clock: Arc<RunClock>) -> Arc<Host> {
    let host = HOST.get_or_init(|| {
        let times = Times {
            cut: CUT_AFTER,
            cut_at_quit: CUT_AT_QUIT,
        };
        let log = Box::new(|line: &str| crate::write_diagnostic(format_args!("{line}")));
        let runtime = tauri::async_runtime::handle().inner().clone();
        let awake = Box::new(|| Box::new(Activity::begin()) as Box<dyn Send>);
        Host::new(Arc::clone(switch), clock, runtime, times, log, awake)
    });
    if let Some(lead) = LEAD.get() {
        let _ = host.lead.set(lead.clone());
    }
    Arc::clone(host)
}

/// Sync was turned on or off: an end that is owed holds ro awake only while on.
pub(super) fn sync_changed() {
    if let Some(host) = HOST.get() {
        host.sync_changed();
    }
}

/// Reads anew who does not know yet how their work ended.
pub(super) fn look_who_waits(runs: &Runs) {
    if let Some(host) = HOST.get() {
        host.look_who_waits(|| runs.owed());
    }
}

/// The Mac woke: the watch looks now. It waits for nothing.
pub(crate) fn woke() {
    *lock(&WOKE.0) = true;
    WOKE.1.notify_all();
}

/// Starts the thread that sees a sleep and stops what ran before it.
pub(super) fn watch_sleep(runs: &Arc<Runs>) {
    let runs = Arc::downgrade(runs);
    let spawned = std::thread::Builder::new()
        .name("ro-runs-wake".into())
        .spawn(move || loop {
            {
                let woken = lock(&WOKE.0);
                let (mut woken, _) = WOKE
                    .1
                    .wait_timeout_while(woken, WATCH_EVERY, |woken| !*woken)
                    .unwrap_or_else(PoisonError::into_inner);
                *woken = false;
            }
            let Some(runs) = runs.upgrade() else {
                break;
            };
            if HOST.get().is_some_and(|host| host.look_for_sleep()) {
                runs.tick();
            }
        });
    if spawned.is_err() {
        // Each act and the timer still see a sleep, only later.
        eprintln!("sync: the watch for sleep could not start");
    }
}

static LEAD: OnceLock<Arc<AppLead>> = OnceLock::new();

/// Gives the host the application, once its Work owner is there.
pub(crate) fn install(lead: Arc<AppLead>, ai: bool, work: bool) {
    let _ = LEAD.set(lead.clone());
    if let Some(host) = HOST.get() {
        let _ = host.lead.set(lead);
    }
    super::note_work(ai, work);
    super::SWITCH.ready.store(true, Ordering::SeqCst);
    look_again();
    // Says to the others what is now known.
    crate::sync_household::nudge();
}

/// How often, and how many times, a look waits for the application's profile.
const PROFILE_EVERY: Duration = Duration::from_secs(2);
const PROFILE_TRIES: u32 = 15;

/// Looks that are asked for from anywhere and made one at a time.
#[derive(Default)]
struct Looks {
    looking: AtomicBool,
    again: AtomicBool,
}

impl Looks {
    /// Asks for a look. True: the caller makes it, by [`Looks::make`].
    fn ask(&self) -> bool {
        self.again.store(true, Ordering::SeqCst);
        !self.looking.swap(true, Ordering::SeqCst)
    }

    /// Looks until nobody asked for another one meanwhile. A look that panics
    /// keeps no later one away.
    async fn make<F: Future<Output = ()>>(&self, mut look: impl FnMut() -> F) {
        struct Looking<'a>(&'a AtomicBool);
        impl Drop for Looking<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        loop {
            {
                let _looking = Looking(&self.looking);
                while self.again.swap(false, Ordering::SeqCst) {
                    look().await;
                }
            }
            // Asked for between the last look and here.
            if !self.again.load(Ordering::SeqCst) || self.looking.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    }
}

/// Deletes the works that a crash or a failed delete left. Only the program that
/// has the runs of this data folder does: for another they may still run.
async fn sweep(lead: Arc<dyn RemoteLead>, has_runs: bool, running: Running) {
    if has_runs {
        lead.clean(running).await;
    }
}

/// Notes in `switch` what a new run needs: whether this Mac goes out by no proxy
/// (`direct`), and whether there is a `model`. With no window in front nobody can
/// tell the second, and it asks again `every` so often: what was known stays.
async fn look_by<F: Future<Output = Option<bool>>>(
    switch: &Switch,
    direct: impl Future<Output = bool>,
    mut model: impl FnMut() -> F,
    every: Duration,
) {
    switch.direct.store(direct.await, Ordering::SeqCst);
    for _ in 0..PROFILE_TRIES {
        if let Some(ready) = model().await {
            switch.model.store(ready, Ordering::SeqCst);
            break;
        }
        tokio::time::sleep(every).await;
    }
}

/// Reads anew whether there is a model for a new run and no proxy, and deletes
/// works that a crash or a failed delete left. It returns at once.
pub(crate) fn look_again() {
    static LOOKS: Looks = Looks {
        looking: AtomicBool::new(false),
        again: AtomicBool::new(false),
    };
    let Some(lead) = LEAD.get().cloned() else {
        return;
    };
    if !LOOKS.ask() {
        return;
    }
    tauri::async_runtime::spawn(LOOKS.make(move || {
        let lead = lead.clone();
        async move {
            let switch = &super::SWITCH;
            let model = || lead.has_model(switch.on());
            look_by(switch, lead.can_tell(), model, PROFILE_EVERY).await;
            let running = |work| HOST.get().is_some_and(|host| host.runs(work));
            sweep(lead, super::RUNS.get().is_some(), Box::new(running)).await;
        }
    }));
}

/// Ends every run for others with its true cost, before the application goes.
/// It leaves the caller time for the rest.
pub(crate) async fn quit() {
    if let Some(host) = HOST.get() {
        // One that is not over by then reads as a restart, at its full cost.
        let _ = tokio::time::timeout(QUIT_WITHIN, host.shut_down()).await;
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;

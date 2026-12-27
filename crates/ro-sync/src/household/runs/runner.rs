//! The computer that does others' work.
//!
//! # Its locks
//!
//! The state (the rows, the desk and the list of what runs) has one lock, and
//! each hold its own. Whoever takes both takes the state first; nothing here
//! waits for a hold while it has the state, and the application is never called
//! under the state's lock. An act has its hold until it comes back. One that
//! hangs holds nobody up, since only a step of the same attempt waits for a hold:
//! a word to stop goes past it, a tick passes one that is taken, and another
//! device's word that it is there is put into the attempt's [`Mail`]. The lock of
//! that is the last one taken, and only to put in or take out.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use hushall::remote::{self, Agent, Answer, Contact, Desk, Here, Hold, Host, Keys, Terms};
use hushall::run::{RunState, Stop};
use hushall::{Clock, Corrected, DeviceId, Household, Key, Lease, Record, Thing};
use serde_json::Value;

use super::ledger::RunLedger;
use super::{NoStep, RunClock, RunHost, RunKey, RunsError, Work, DAY_LIMIT_MICRO_USD};
use crate::household::agent_work::ROOM_WORK;
use crate::household::key_sets::{self, RoomKeys};
use crate::household::{correction_ms, share_gate, sign_message};
use crate::sidecar::{create_private, Sidecar, SidecarError};
use crate::wire::RunRequest;

/// How often [`Runs::start_timer`] looks.
pub const TICK_EVERY: Duration = Duration::from_secs(5);

/// How often a tick forgets the rows too old to matter.
const FORGET_EVERY: Duration = Duration::from_secs(60 * 60);

/// The file whose lock keeps a second program from taking work over the same
/// data folder. It is empty.
const LOCK_FILE: &str = "runs.lock";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`lock`], unless somebody has it.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// What came of an ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answered {
    /// This computer's signed word, for the asker.
    Ran(Box<Record>),
    /// Nothing can be said: the ask is not the caller's word to this computer,
    /// or no word on it would be sure.
    Silent,
    /// Start over runs here: the asker tries again.
    Busy,
}

/// The last word of each device that an attempt's hold has not taken in. A later
/// one of the same device counts for more, so there is never more than one for
/// each device of the group.
type Mail = BTreeMap<DeviceId, Arc<Contact>>;

/// The hold of an attempt, and its mail.
struct Kept {
    hold: Mutex<Hold>,
    mail: Mutex<Mail>,
}

impl Kept {
    /// The hold, once nobody else has it.
    fn wait(&self) -> Taken<'_> {
        Taken {
            hold: lock(&self.hold),
            mail: &self.mail,
        }
    }

    /// The hold, unless somebody has it.
    fn now(&self) -> Option<Taken<'_>> {
        Some(Taken {
            hold: try_lock(&self.hold)?,
            mail: &self.mail,
        })
    }
}

/// A hold for one look or one step.
struct Taken<'a> {
    hold: MutexGuard<'a, Hold>,
    mail: &'a Mutex<Mail>,
}

impl Taken<'_> {
    /// Takes the mail in. Each word counts from when it came.
    fn read_mail(&mut self, clock: &dyn Clock, household: &Household) {
        let mail = std::mem::take(&mut *lock(self.mail));
        for contact in mail.values() {
            self.hold.heard(clock, household, contact);
        }
    }
}

/// An attempt that runs here. The application's [`RunGuard`] alone keeps its
/// hold.
struct Live {
    thing: Thing,
    kept: Weak<Kept>,
    /// The end of its hold ([`Hold::end`]), for when an act has that.
    end: Lease,
}

/// An attempt that runs now, held for one look.
struct Running {
    run: RunKey,
    thing: Thing,
    kept: Arc<Kept>,
    /// It was told to stop, or its longest time is over: known without its hold.
    over: bool,
}

struct State {
    ledger: RunLedger,
    desk: Desk,
    live: BTreeMap<RunKey, Live>,
    /// Something was started, and its end is not known to be on disk.
    busy: bool,
    /// When a tick forgets old rows next, on the monotonic clock.
    forget_at: Duration,
}

impl State {
    fn running(&mut self, clock: &dyn Clock) -> Vec<Running> {
        let desk = &self.desk;
        self.live
            .iter_mut()
            .filter_map(|(run, live)| {
                Some(Running {
                    run: run.clone(),
                    thing: live.thing.clone(),
                    kept: live.kept.upgrade()?,
                    over: desk.told_to_stop(&run.asker, &run.run, run.attempt)
                        || !live.end.still_mine(clock),
                })
            })
            .collect()
    }
}

/// This computer's copy of the household, as it was at one moment.
struct Copy {
    household: Household,
    me: DeviceId,
    /// Its wall clock as the others corrected it, for stamps alone.
    correction_ms: i64,
}

impl Copy {
    fn of(sidecar: &Sidecar) -> Result<Self, SidecarError> {
        let household = Household::load(sidecar)?;
        // The id its messages are signed by, read with the household.
        let signer = household.trust().signer.as_ref();
        let me = signer
            .map(|signer| signer.id().clone())
            .ok_or(SidecarError::Invalid("this computer has no key"))?;
        Ok(Self {
            me,
            correction_ms: correction_ms(sidecar)?,
            household,
        })
    }
}

/// Whether `thing`'s work for `asker` may use this computer's own keys: the only
/// ones it uses for others.
fn keys_for(household: &Household, thing: &Thing, asker: &DeviceId) -> Keys {
    // Another thing, such as who keeps the rooms, is no work.
    if thing.kind() != ROOM_WORK {
        return Keys::NotHere;
    }
    match key_sets::room_keys(household, thing.id(), asker) {
        RoomKeys::Own => Keys::Here,
        RoomKeys::Set(_) => Keys::NotHere,
        RoomKeys::Ended { .. } => Keys::Ended,
    }
}

/// This computer's settings for one asker, read before the state is locked.
struct Settings<'a> {
    household: &'a Household,
    asker: &'a DeviceId,
    agent: Agent,
    day_limit: u64,
}

impl Host for Settings<'_> {
    fn keys(&self, thing: &Thing) -> Keys {
        keys_for(self.household, thing, self.asker)
    }
    fn agent(&self) -> Agent {
        self.agent
    }
    fn day_limit(&self, _: &DeviceId) -> u64 {
        self.day_limit
    }
}

/// The work this computer does for the group's other devices. One for each
/// program and data folder, made when the program starts ([`Runs::open`]).
pub struct Runs {
    dir: PathBuf,
    host: Arc<dyn RunHost>,
    clock: Arc<RunClock>,
    terms: Terms,
    state: Mutex<State>,
    /// Locked for as long as this or any guard of it is there.
    _only: File,
}

impl Runs {
    /// Takes work over the data folder `dir` from now on, for `host`. What the
    /// program before this one left running is noted as over. `clock` is this
    /// computer's own, never a corrected one, and the only one from here on.
    pub fn open(
        dir: &Path,
        host: Arc<dyn RunHost>,
        clock: Arc<RunClock>,
    ) -> Result<Arc<Self>, RunsError> {
        let only = only_one(&dir.join(LOCK_FILE))?;
        let mut ledger = RunLedger::open(dir)?;
        remote::restarted(&mut ledger)?;
        remote::forget_old(&mut ledger, &*clock)?;
        let forget_at = clock.mono().saturating_add(FORGET_EVERY);
        Ok(Arc::new(Self {
            dir: dir.to_path_buf(),
            host,
            clock,
            terms: Terms::default(),
            state: Mutex::new(State {
                ledger,
                desk: Desk::default(),
                live: BTreeMap::new(),
                busy: false,
                forget_at,
            }),
            _only: only,
        }))
    }

    /// Whether this computer says that it takes others' work
    /// ([`RunHost::offers`]).
    pub fn offers(&self) -> bool {
        self.host.offers()
    }

    fn here<'a>(&'a self, copy: &'a Copy, settings: &'a Settings<'a>) -> Here<'a> {
        Here {
            household: &copy.household,
            me: &copy.me,
            clock: &*self.clock,
            now_ms: Corrected::new(&*self.clock, copy.correction_ms).wall_ms(),
            terms: &self.terms,
            host: settings,
        }
    }

    /// Answers the ask in `request`, which came over the link bound to the
    /// member `from`. The core checks it ([`remote::take`]), from this computer's
    /// own copy of the household and its own settings. A start reaches the
    /// application only once its row is on disk. An error means that nothing
    /// started, unless it is [`RunsError::Unsigned`].
    pub fn answer(
        self: &Arc<Self>,
        from: &DeviceId,
        request: &RunRequest,
    ) -> Result<Answered, RunsError> {
        let (Ok(record), Ok(text)) = (
            serde_json::from_value::<Record>(request.ask.clone()),
            request.read_text(),
        ) else {
            return Ok(Answered::Silent);
        };
        let Key::Ask { asker, run, .. } = &record.key else {
            return Ok(Answered::Silent);
        };
        let sidecar = Sidecar::open(&self.dir)?;
        let Some(_open) = share_gate(&sidecar) else {
            return Ok(Answered::Busy);
        };
        let copy = Copy::of(&sidecar)?;
        self.contact(&copy, &record);
        let settings = Settings {
            household: &copy.household,
            asker: from,
            agent: self.host.agent(),
            day_limit: self.day_limit(from)?,
        };
        let took = {
            let mut state = lock(&self.state);
            let State { ledger, desk, .. } = &mut *state;
            let here = self.here(&copy, &settings);
            match remote::take(ledger, desk, &here, from, &record, text.as_bytes())? {
                Answer::Start(started) => {
                    let remote::Started { row, start, hold } = *started;
                    let guard = self.hold(&mut state, &row, &start.thing, hold);
                    Took::Start(Box::new((row, start, guard)))
                }
                Answer::Ready(ready) => Took::Say(serde_json::to_value(ready)),
                Answer::Tell(row) => Took::Say(serde_json::to_value(row.ran())),
                Answer::Stop(row) => Took::Stop(row),
                Answer::Silent => return Ok(Answered::Silent),
            }
        };
        let says = match took {
            Took::Start(started) => {
                let (row, start, guard) = *started;
                self.host.start(Work {
                    run: guard.run.clone(),
                    thing: start.thing,
                    kind: start.kind,
                    text,
                    micro_usd: row.reserved,
                    guard,
                });
                serde_json::to_value(row.ran())
            }
            Took::Stop(row) => {
                self.host.stop(&key_of(&row));
                serde_json::to_value(row.ran())
            }
            Took::Say(says) => says,
        };
        let key = Key::Ran {
            runner: copy.me.clone(),
            asker: asker.clone(),
            run: run.clone(),
        };
        let clock = Corrected::new(&*self.clock, copy.correction_ms);
        says.ok()
            .and_then(|says| sign_message(copy.household.trust(), &clock, key, says))
            .map(|ran| Answered::Ran(Box::new(ran)))
            .ok_or(RunsError::Unsigned)
    }

    /// Notes that the attempt of `row` runs, and makes its guard.
    fn hold(
        self: &Arc<Self>,
        state: &mut State,
        row: &remote::Row,
        thing: &Thing,
        hold: Hold,
    ) -> RunGuard {
        let end = hold.end();
        let kept = Arc::new(Kept {
            hold: Mutex::new(hold),
            mail: Mutex::default(),
        });
        let run = key_of(row);
        state.live.insert(
            run.clone(),
            Live {
                thing: thing.clone(),
                kept: Arc::downgrade(&kept),
                end,
            },
        );
        state.busy = true;
        RunGuard {
            runs: Arc::clone(self),
            run,
            thing: thing.clone(),
            kept,
        }
    }

    /// Takes in `near`, a device's signed word that it is there
    /// ([`hushall::Key::Near`]), at the moment it came: what runs here for
    /// others goes on by it. Anything else is let go.
    pub fn heard(&self, near: &Value) {
        let Ok(record) = serde_json::from_value::<Record>(near.clone()) else {
            return;
        };
        if !matches!(record.key, Key::Near { .. }) {
            return;
        }
        let Ok(sidecar) = Sidecar::open(&self.dir) else {
            return;
        };
        let Some(_open) = share_gate(&sidecar) else {
            return;
        };
        if let Ok(copy) = Copy::of(&sidecar) {
            self.contact(&copy, &record);
        }
    }

    /// Passes the word in `record` on to all that runs, once, when it counts
    /// ([`Desk::contact`]). It waits for no hold: whoever brings the word has the
    /// household's gate and one of the listener's connections. A hold that is
    /// taken finds it in its mail before the next look.
    fn contact(&self, copy: &Copy, record: &Record) {
        let nothing = Settings {
            household: &copy.household,
            asker: &copy.me,
            agent: Agent::Off,
            day_limit: 0,
        };
        let running = {
            let mut state = lock(&self.state);
            let Some(contact) = state.desk.contact(&self.here(copy, &nothing), record) else {
                return;
            };
            let contact = Arc::new(contact);
            let running = state.running(&*self.clock);
            // Under the state's lock, so a device's last word is the one kept.
            for Running { kept, .. } in &running {
                lock(&kept.mail).insert(contact.device().clone(), Arc::clone(&contact));
            }
            running
        };
        for Running { kept, .. } in &running {
            if let Some(mut taken) = kept.now() {
                taken.read_mail(&*self.clock, &copy.household);
            }
        }
    }

    /// Looks at the clocks: tries again to keep the ends that could not be kept,
    /// and stops what may not go on. Until something started it only forgets old
    /// rows, once in a while.
    ///
    /// A run whose act has not come back is looked at the next time. When it was
    /// told to stop, or its longest time is over, the application hears so without
    /// that look, at every tick, so an act that hangs is cut too.
    pub fn tick(&self) {
        let running = {
            let mut state = lock(&self.state);
            let now = self.clock.mono();
            if now >= state.forget_at {
                state.forget_at = now.saturating_add(FORGET_EVERY);
                // What the disk refuses goes the next time.
                let _ = remote::forget_old(&mut state.ledger, &*self.clock);
            }
            if !state.busy {
                return;
            }
            let State {
                ledger, desk, live, ..
            } = &mut *state;
            desk.tick(&*self.clock);
            live.retain(|_, live| live.kept.strong_count() > 0);
            let kept = remote::settle(ledger, desk).is_ok();
            state.busy = !kept || !state.live.is_empty();
            state.running(&*self.clock)
        };
        for Running {
            run,
            thing,
            kept,
            over,
        } in &running
        {
            let agent = self.host.agent();
            let over = match kept.now() {
                Some(taken) => matches!(
                    self.step(run, thing, agent, taken, || ()),
                    Err(NoStep::Stopped(_))
                ),
                None => *over,
            };
            if over {
                self.host.stop(run);
            }
        }
    }

    /// Calls [`Runs::tick`] every [`TICK_EVERY`], for as long as this is there.
    pub fn start_timer(self: &Arc<Self>) -> Result<(), RunsError> {
        let this = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("ro-runs".into())
            .spawn(move || loop {
                std::thread::sleep(TICK_EVERY);
                match this.upgrade() {
                    Some(runs) => runs.tick(),
                    None => break,
                }
            })
            .map(|_| ())
            .map_err(|_| RunsError::NoTimer)
    }

    /// Does `act` when the attempt may go on right now: by its hold, by the keys
    /// it uses, and by whether agent work was turned off here (`agent`), each read
    /// anew. Having no model, or a proxy, only refuses new attempts: one that runs
    /// goes on. While the household cannot be read there is no step, and what needs
    /// no household still stops the attempt: its time, a word to stop, and agent
    /// work turned off. The mail waits then: who belongs is not known.
    /// The mail is read before the act and again after it.
    fn step<T>(
        &self,
        run: &RunKey,
        thing: &Thing,
        agent: Agent,
        mut taken: Taken<'_>,
        act: impl FnOnce() -> T,
    ) -> Result<T, NoStep> {
        let Ok(household) = self.household() else {
            let hold = &mut taken.hold;
            hold.check_unread(&*self.clock).map_err(NoStep::Stopped)?;
            if agent != Agent::Off {
                return Err(NoStep::Unread);
            }
            hold.stop(Stop::Off);
            return Err(NoStep::Stopped(Stop::Off));
        };
        taken.read_mail(&*self.clock, &household);
        let hold = &mut taken.hold;
        hold.check(&*self.clock, &household)
            .map_err(NoStep::Stopped)?;
        let why = if keys_for(&household, thing, &run.asker) != Keys::Here {
            Some(Stop::KeysEnded)
        } else {
            (agent == Agent::Off).then_some(Stop::Off)
        };
        if let Some(why) = why {
            hold.stop(why);
        }
        let did = hold
            .act(&*self.clock, &household, act)
            .map_err(NoStep::Stopped)?;
        // A word that came during the act counts by who belongs now, and may be
        // too old at the next look. Unread, it waits for that one all the same.
        if !lock(taken.mail).is_empty() {
            if let Ok(household) = self.household() {
                taken.read_mail(&*self.clock, &household);
            }
        }
        Ok(did)
    }

    /// This computer's copy of the household, read anew.
    fn household(&self) -> Result<Household, SidecarError> {
        Household::load(&Sidecar::open(&self.dir)?)
    }

    /// Stops all that runs here for others, at once: before this computer starts
    /// over or leaves, or because its person says so. It waits for no act: one
    /// that is under way may still come back after this does, and none begins.
    pub fn stop_all(&self) {
        let running = {
            let mut state = lock(&self.state);
            state.desk.stop_all();
            state.running(&*self.clock)
        };
        for Running { run, .. } in &running {
            self.host.stop(run);
        }
    }

    /// Lets `asker` start afresh, as this computer's person said: what it spent
    /// counts no more, and what still runs for it stops. Returns how many still
    /// did. Never for a message.
    pub fn clear_asker(&self, asker: &DeviceId) -> Result<usize, RunsError> {
        // The holds hear it from the core.
        let (count, running) = {
            let mut state = lock(&self.state);
            let State { ledger, desk, .. } = &mut *state;
            let count = remote::clear(ledger, desk, &*self.clock, asker)?;
            (count, state.running(&*self.clock))
        };
        for Running { run, .. } in running.iter().filter(|live| live.run.asker == *asker) {
            self.host.stop(run);
        }
        Ok(count)
    }

    /// What `asker` may spend here in a day, in millionths of a US dollar.
    pub fn day_limit(&self, asker: &DeviceId) -> Result<u64, RunsError> {
        let chosen = lock(&self.state).ledger.cap(asker)?;
        Ok(chosen.unwrap_or(DAY_LIMIT_MICRO_USD))
    }

    /// Keeps what `asker` may spend here in a day, as this computer's person
    /// chose. What runs already keeps what was set aside for it.
    pub fn set_day_limit(&self, asker: &DeviceId, micro_usd: u64) -> Result<(), RunsError> {
        Ok(lock(&self.state).ledger.set_cap(asker, micro_usd)?)
    }

    /// Notes how the attempt `run` ended, and lets go of its hold.
    fn finish(
        &self,
        run: &RunKey,
        kept: Arc<Kept>,
        state: RunState,
        spent: Option<u64>,
        result_sha256: Option<String>,
    ) -> Result<(), RunsError> {
        let mut held = lock(&self.state);
        let State {
            ledger, desk, live, ..
        } = &mut *held;
        let at = (&run.asker, &run.run, run.attempt);
        let noted = remote::end(ledger, desk, at, state, spent, result_sha256);
        // Only now, and also when the end could not be kept: the desk remembers
        // it, and the next look tries again.
        live.remove(run);
        drop(kept);
        noted.map(|_| ()).map_err(RunsError::State)
    }
}

/// What one attempt works under. It alone keeps the attempt's hold: once it is
/// gone the attempt is over, whatever still runs. So the application stops its
/// child processes and open calls first, and then calls [`RunGuard::finish`]. One
/// that is dropped without it is noted as a restart, with all that was set
/// aside as its cost.
pub struct RunGuard {
    runs: Arc<Runs>,
    run: RunKey,
    thing: Thing,
    kept: Arc<Kept>,
}

impl RunGuard {
    /// Whether the next step may be taken: asked before every one.
    pub fn check(&self) -> Result<(), NoStep> {
        self.act(|| ())
    }

    /// Does `act`, which others see, only if the attempt may go on right now.
    /// `act` only hands work over and returns at once: while it does not, nobody
    /// can look at this attempt, which is then cut by a word to stop or at its
    /// longest time alone. It calls nothing of [`Runs`] or of a guard.
    pub fn act<T>(&self, act: impl FnOnce() -> T) -> Result<T, NoStep> {
        let agent = self.runs.host.agent();
        let taken = self.kept.wait();
        self.runs.step(&self.run, &self.thing, agent, taken, act)
    }

    /// Notes how the attempt ended, after its last step: done, failed or
    /// stopped, what it cost in millionths of a US dollar (also past what was set
    /// aside; None when nobody can tell, and then all of that counts), and the
    /// hash of its result. The first end counts. An error means that it is not on
    /// disk yet: it is remembered and tried again, and there is nothing to do.
    pub fn finish(
        self,
        state: RunState,
        spent: Option<u64>,
        result_sha256: Option<String>,
    ) -> Result<(), RunsError> {
        let Self {
            runs, run, kept, ..
        } = self;
        runs.finish(&run, kept, state, spent, result_sha256)
    }
}

/// What the state decided, for after its lock.
enum Took {
    Start(Box<(remote::Row, hushall::run::Start, RunGuard)>),
    Stop(remote::Row),
    Say(serde_json::Result<Value>),
}

fn key_of(row: &remote::Row) -> RunKey {
    RunKey {
        asker: row.asker.clone(),
        run: row.run.clone(),
        attempt: row.attempt,
    }
}

/// The file at `path`, locked for this program alone until it is dropped.
fn only_one(path: &Path) -> Result<File, RunsError> {
    create_private(path).map_err(SidecarError::from)?;
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(SidecarError::from)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(RunsError::InUse),
        Err(TryLockError::Error(error)) => Err(SidecarError::from(error).into()),
    }
}

#[cfg(test)]
mod tests;

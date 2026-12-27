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

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use hushall::remote::{
    self, body_hash, Agent, Answer, Contact, Desk, Here, Hold, Host, Keys, Ledger, Terms, Today,
    DAY_MS, MAX_RESULT_BYTES,
};
use hushall::run::{Ran, RunState, Stop};
use hushall::{Clock, Corrected, DeviceId, Household, Key, Lease, Record, Thing};
use serde_json::Value;
use zeroize::Zeroizing;

use super::ledger::{key_of, result_of, RunLedger};
use super::result::ResultText;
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

/// Why an attempt failed whose result is longer than any may be.
const RESULT_TOO_LONG: &str = "result_too_long";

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

/// What this computer does, or did in the last week, for one device: for the eyes
/// of its person. No text of a request or a result is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForOther {
    pub asker: DeviceId,
    /// What it used of its day, as a new start is refused by.
    pub today: Today,
    /// What it may spend here in a day, in millionths of a US dollar.
    pub limit_micro_usd: u64,
    /// Its attempts, the newest first.
    pub runs: Vec<OneRun>,
}

/// One attempt this computer was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneRun {
    /// When it came, in Unix milliseconds on this computer's own clock.
    pub at_ms: u64,
    pub state: RunState,
    /// What was set aside for it, in millionths of a US dollar; 0 when it never
    /// started.
    pub set_aside: u64,
    /// What it cost, once it is over; None when nobody can tell.
    pub spent: Option<u64>,
}

/// What came of an ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answered {
    /// This computer's signed word, for the asker.
    Ran(Box<Record>),
    /// The same, with the text of the result it signs the hash of.
    Result(Box<Record>, ResultText),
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
        let runs = Arc::new(Self {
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
        });
        // What the disk refuses goes the next time.
        let _ = runs.prune();
        Ok(runs)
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
            let answer = remote::take(ledger, desk, &here, from, &record, text.as_bytes())?;
            ledger.settled();
            match answer {
                Answer::Start(started) => {
                    let remote::Started { row, start, hold } = *started;
                    let guard = self.hold(&mut state, &row, &start.thing, hold);
                    Took::Start(Box::new((row, start, guard)))
                }
                Answer::Ready(ready) => Took::Say(serde_json::to_value(ready)),
                Answer::Tell(row) => Took::Say(serde_json::to_value(row.ran())),
                Answer::Stop(row) => Took::Stop(row),
                Answer::Give(row) => Took::Give(row),
                // Its result went with the commit that notes this.
                Answer::Heard(row) => Took::Heard(row),
                Answer::Silent => return Ok(Answered::Silent),
            }
        };
        let mut result = None;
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
            Took::Give(row) => {
                // Nothing else waits while it is read.
                result = result_of(&sidecar, &key_of(&row))?;
                serde_json::to_value(Ran {
                    result_gone: result.is_none(),
                    ..row.ran()
                })
            }
            Took::Heard(row) => {
                self.host.heard(&key_of(&row));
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
            .map(|ran| match result {
                Some(text) => Answered::Result(Box::new(ran), text),
                None => Answered::Ran(Box::new(ran)),
            })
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

    /// The attempts whose askers do not know yet how they ended, though it cost
    /// something: each of a device that still belongs, for a day after it was
    /// asked for. This alone decides which results are kept. An asker that began
    /// another attempt of a run needs the one before no more.
    pub fn owed(&self) -> Result<BTreeSet<RunKey>, RunsError> {
        self.owed_of(&lock(&self.state))
    }

    fn owed_of(&self, state: &State) -> Result<BTreeSet<RunKey>, RunsError> {
        let rows = state.ledger.rows()?;
        let copy = Copy::of(&Sidecar::open(&self.dir)?)?;
        let now_ms = self.clock.wall_ms();
        let belongs = |asker: &DeviceId| {
            copy.household.is_member(&copy.me) && copy.household.is_member(asker)
        };
        let last = |row: &remote::Row| {
            let later = |other: &remote::Row| {
                other.asker == row.asker && other.run == row.run && other.attempt > row.attempt
            };
            !rows.iter().any(later)
        };
        Ok(rows
            .iter()
            .filter(|row| row.state.is_over() && !row.heard && row.reserved > 0)
            .filter(|row| row.at_ms.saturating_add(DAY_MS) > now_ms)
            .filter(|row| belongs(&row.asker) && last(row))
            .map(key_of)
            .collect())
    }

    /// Deletes every result that is owed to nobody any more ([`Runs::owed`]).
    /// Call it at each round, and once this computer started over or left. While
    /// the household cannot be read nothing goes, since nobody can tell.
    pub fn prune(&self) -> Result<(), RunsError> {
        // One lock for both: an end in between would bring a result.
        let state = lock(&self.state);
        let owed = self.owed_of(&state)?;
        Ok(state.ledger.keep_results(&owed)?)
    }

    /// Forgets the rows and results too old to matter, once in a while.
    fn forget(&self) {
        {
            let mut state = lock(&self.state);
            let now = self.clock.mono();
            if now < state.forget_at {
                return;
            }
            state.forget_at = now.saturating_add(FORGET_EVERY);
            // What the disk refuses goes the next time.
            let _ = remote::forget_old(&mut state.ledger, &*self.clock);
        }
        let _ = self.prune();
    }

    /// Looks at the clocks: tries again to keep the ends that could not be kept,
    /// and stops what may not go on. Until something started it only forgets old
    /// rows, once in a while.
    ///
    /// A run whose act has not come back is looked at the next time. When it was
    /// told to stop, or its longest time is over, the application hears so without
    /// that look, at every tick, so an act that hangs is cut too.
    pub fn tick(&self) {
        self.forget();
        let running = {
            let mut state = lock(&self.state);
            if !state.busy {
                return;
            }
            let State {
                ledger, desk, live, ..
            } = &mut *state;
            desk.tick(&*self.clock);
            live.retain(|_, live| live.kept.strong_count() > 0);
            let kept = remote::settle(ledger, desk).is_ok();
            if kept {
                ledger.settled();
            }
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
            ledger.settled();
            (count, state.running(&*self.clock))
        };
        for Running { run, .. } in running.iter().filter(|live| live.run.asker == *asker) {
            self.host.stop(run);
        }
        Ok(count)
    }

    /// What this computer does and did for each device that asked, as its rows
    /// say.
    pub fn for_others(&self) -> Result<Vec<ForOther>, RunsError> {
        let state = lock(&self.state);
        let rows = state.ledger.rows()?;
        let askers: BTreeSet<&DeviceId> = rows.iter().map(|row| &row.asker).collect();
        let now_ms = self.clock.wall_ms();
        askers
            .into_iter()
            .map(|asker| {
                let mut runs: Vec<OneRun> = rows
                    .iter()
                    .filter(|row| row.asker == *asker)
                    // It is no run: only that nothing is known of one.
                    .filter(|row| row.state != RunState::NotKnown)
                    .map(|row| OneRun {
                        at_ms: row.at_ms,
                        state: row.state.clone(),
                        set_aside: row.reserved,
                        spent: row.spent,
                    })
                    .collect();
                runs.sort_by_key(|run| std::cmp::Reverse(run.at_ms));
                let chosen = state.ledger.cap(asker)?;
                Ok(ForOther {
                    asker: asker.clone(),
                    today: remote::today(&rows, asker, now_ms),
                    limit_micro_usd: chosen.unwrap_or(DAY_LIMIT_MICRO_USD),
                    runs,
                })
            })
            .collect()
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
        result: Option<Zeroizing<String>>,
    ) -> Result<(), RunsError> {
        // Only what is done has a result: any other text goes here.
        let result = result.filter(|_| state == RunState::Done);
        let too_long = |text: &Zeroizing<String>| text.len() > MAX_RESULT_BYTES;
        let (state, result) = if result.as_ref().is_some_and(too_long) {
            (RunState::Failed(RESULT_TOO_LONG.into()), None)
        } else {
            (state, result)
        };
        let result_sha256 = result.as_ref().map(|text| body_hash(text.as_bytes()));
        let mut held = lock(&self.state);
        let State {
            ledger, desk, live, ..
        } = &mut *held;
        let at = (&run.asker, &run.run, run.attempt);
        if let Some(text) = result {
            ledger.bring(run.clone(), text);
        }
        // One commit for the end and the result. When it fails, both wait.
        let noted = remote::end(ledger, desk, at, state, spent, result_sha256);
        if noted.is_ok() {
            ledger.settled();
        }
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
    /// text of its result, which is kept only of one that is done: from here on
    /// this keeps the last copy of it. One longer than [`MAX_RESULT_BYTES`] makes
    /// it a failed one. The first end counts. An error means that it is not on
    /// disk yet: it is remembered and tried again, and there is nothing to do.
    pub fn finish(
        self,
        state: RunState,
        spent: Option<u64>,
        result: Option<Zeroizing<String>>,
    ) -> Result<(), RunsError> {
        let Self {
            runs, run, kept, ..
        } = self;
        runs.finish(&run, kept, state, spent, result)
    }
}

/// What the state decided, for after its lock.
enum Took {
    Start(Box<(remote::Row, hushall::run::Start, RunGuard)>),
    Stop(remote::Row),
    Give(remote::Row),
    Heard(remote::Row),
    Say(serde_json::Result<Value>),
}

/// The file at `path`, locked for this program alone until it is dropped.
pub(super) fn only_one(path: &Path) -> Result<File, RunsError> {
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

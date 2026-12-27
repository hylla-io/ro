//! The computer that asks another for work.
//!
//! Its one rule: never two attempts of a run at once. A start is on disk before
//! it is sent, and an attempt number is signed once: the file holds each number
//! once ([`super::ledger::AskedLedger::add`]). Another attempt may begin only when
//! the other computer said, signed, that the last one is over, or when the
//! longest that one can last has passed on this computer's own clock
//! ([`Asked::may_start_again`]). An HTTP status, a call that failed or an answer
//! that does not count is no word.
//!
//! The text of a request is in memory only. So after a restart of the program
//! nothing is sent again: a run asked before is read and stopped, and its wait
//! begins anew. It goes from memory too once no attempt can need it: when the run
//! is done or its person stopped it.
//!
//! Once a run is over, the other computer still owes its result, and keeps it
//! until it hears that it arrived. So [`Asks::poll`] goes on: it fetches the
//! result, stores it, and only then says so ([`Ask::Got`]), until that is
//! answered. An end without a result is told in the same way. Another attempt lets
//! the other computer delete what the last one found, so it begins only once that
//! computer said that it found nothing ([`Asks::again`]).

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hushall::remote::{self, body_hash, Asked, Heard, ResultWord, DAY_MS, KEEP_MS, MAX_BODY_BYTES};
use hushall::run::{Ask, Limits, Ran, RunId, RunState, PROTOCOL};
use hushall::{Clock, Corrected, DeviceId, Household, Key, Record, Thing, MAX_AHEAD_MS};
use zeroize::Zeroizing;

use super::ledger::{AskedLedger, AskedRow, Got, ResultState};
use super::runner::only_one;
use super::{FoundText, RunClock, RunsError};
use crate::client::{self, Connection, PairingLink};
use crate::household::agent_work::room_work;
use crate::household::key_sets::{self, RoomKeys};
use crate::household::{
    correction_ms, cut_off, exchange_by, share_gate, sign_message, HouseholdError, Me, Reach,
    Sender,
};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{self, RunRequest, RunResponse, HOUSEHOLD_PATH, MAX_RUN_ANSWER_BYTES};

/// How long a run is kept whose end nobody told, in milliseconds: far longer than
/// any attempt can last.
const KEEP_UNTOLD_MS: u64 = 30 * DAY_MS;

/// How often in a row a result may come that is not the one the other computer
/// signed, before this one gives it up.
const MAX_WRONG: u8 = 3;

/// The file whose lock keeps a second program from following the same runs. It is
/// empty.
const LOCK_FILE: &str = "asks.lock";

/// Work to ask another computer for.
#[derive(Clone)]
pub struct NewWork {
    /// The room it belongs to.
    pub space: String,
    /// The computer that shall do it: the household's first one, for now.
    pub on: DeviceId,
    /// The kind of work, in the application's word.
    pub kind: String,
    /// What is asked for. In memory only.
    pub text: Zeroizing<String>,
    /// What each attempt may take at most.
    pub limits: Limits,
}

/// Why nothing was asked, or no word came.
#[derive(Debug, thiserror::Error)]
pub enum AskError {
    #[error(transparent)]
    Household(#[from] HouseholdError),
    /// The text is longer than [`MAX_BODY_BYTES`].
    #[error("the request is too long")]
    TooLong,
    #[error("no such room")]
    NotARoom,
    /// The room uses a key set: only a computer's own keys work for others.
    #[error("the room uses keys that only work here")]
    Keys,
    /// The room's key set ended, and its person chose no other keys yet.
    #[error("the room's keys ended")]
    KeysEnded,
    /// The computer is not the household's first one, or is this one.
    #[error("work goes only to the first computer")]
    NotFirst,
    /// This computer has no link to it that may be used.
    #[error("there is no link to that computer")]
    NotLinked,
    /// This computer's own choice for the room does not send its work there.
    #[error("the room's work does not go to that computer")]
    NotChosen,
    /// The household exchange before the ask did not go through.
    #[error("the other computer could not be reached")]
    NotSynced(Reach),
    /// The question for a token got no answer that counts. No start was signed,
    /// so nothing runs, and to ask anew is safe.
    #[error("the other computer did not say that work may start")]
    NoToken,
    /// No signed word came that counts, about a run that was asked for: it may
    /// still run, or is over as it was before.
    #[error("the other computer gave no answer that counts")]
    NoWord,
    /// The same text was asked for in the same room, by this run, which may
    /// still go on.
    #[error("the same work was asked for already")]
    StillAsked(RunId),
    /// This computer asked for no such run.
    #[error("no such run")]
    Unknown,
    /// The last attempt may still run, for this long at most.
    #[error("the last attempt may still run")]
    MayStillRun(Duration),
    /// Its person stopped the run.
    #[error("the run was stopped")]
    Stopped,
    /// The text is gone, since the run is done or the program started again: ask
    /// anew.
    #[error("the request is not here any more")]
    TextGone,
}

impl From<SidecarError> for AskError {
    fn from(error: SidecarError) -> Self {
        Self::Household(error.into())
    }
}

/// Where a run this computer asked for is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunView {
    pub run: RunId,
    /// The room it was asked for in, as its signed start says it. None only of
    /// one that was over before a start was signed, after a restart.
    pub space: Option<String>,
    /// The latest attempt.
    pub attempt: u32,
    pub runner: DeviceId,
    /// What the other computer last said of it, signed; None before that.
    pub said: Option<Ran>,
    /// It said that the attempt is over.
    pub over: bool,
    /// This computer's person stopped it.
    pub stopping: bool,
    /// How long the attempt may still run at most, though nobody says so; None
    /// once another may begin.
    pub may_run_for: Option<Duration>,
    /// When it was asked, in Unix milliseconds.
    pub asked_at: u64,
    /// What became of its result; None until that is known.
    pub result: Option<ResultState>,
    /// Its text is still in memory, for another attempt.
    pub has_text: bool,
}

/// What [`Asks::poll`] says next about a run.
enum Next {
    Nothing,
    /// The signed start again, with its text.
    Start(Box<Record>, Arc<NewWork>),
    Stop,
    Read,
    /// Give the result, of the end the other computer told before.
    Fetch(Ran),
    /// This computer knows the end, and has what there is.
    Tell,
}

/// A run this computer asked for: its latest attempt.
struct Follow {
    attempt: u32,
    runner: DeviceId,
    /// None when the attempt was over before a start was signed.
    asked: Option<Asked>,
    said: Option<Ran>,
    over: bool,
    stopping: bool,
    asked_at: u64,
    /// None after a restart of the program, and once no attempt can need it.
    work: Option<Arc<NewWork>>,
    /// The room and the text's hash, as the start says them.
    of: Option<(Thing, String)>,
    /// What was noted of its result. Of a run that is not over, only that its
    /// person let it go.
    got: Option<Got>,
    /// How many wrong results came in a row.
    wrong: u8,
    /// The stamp of the last message signed about it.
    stamp_ms: u64,
}

/// The room and the text's hash in a signed `start`.
fn start_of(start: &Record) -> Option<(Thing, String)> {
    match serde_json::from_value(start.value.clone()) {
        Ok(Ask::Start(start)) => Some((start.thing, start.body_sha256)),
        _ => None,
    }
}

impl Follow {
    fn of(row: AskedRow, got: Option<Got>, clock: &dyn Clock) -> Result<Self, SidecarError> {
        let asked = match &row.start {
            Some(start) => Some(
                Asked::restored(clock, start)
                    .filter(|asked| asked.attempt() == row.attempt && *asked.runner() == row.runner)
                    .ok_or(SidecarError::Invalid("a kept run could not be read"))?,
            ),
            // Kept only for a number that was told over.
            None => None,
        };
        Ok(Self {
            attempt: row.attempt,
            runner: row.runner,
            over: row.over || asked.is_none(),
            asked,
            said: row.said,
            stopping: row.stopping,
            asked_at: row.asked_at,
            work: None,
            of: row.start.as_ref().and_then(start_of),
            got,
            wrong: 0,
            stamp_ms: row.start.map_or(0, |start| start.at.wall_ms),
        })
    }

    /// The end it had, when that has a result.
    fn found(&self) -> Option<&Ran> {
        self.said
            .as_ref()
            .filter(|ran| ran.state == RunState::Done && ran.result_sha256.is_some())
    }

    /// Whether the other computer keeps anything until it hears that this one
    /// knows the end. Of an attempt that never started, or that it does not know
    /// any more, it keeps nothing.
    fn is_kept_there(&self) -> bool {
        let nothing = |ran: &Ran| matches!(ran.state, RunState::Refused(_) | RunState::NotKnown);
        self.asked.is_some() && !self.said.as_ref().is_some_and(nothing)
    }

    fn next(&self, clock: &dyn Clock) -> Next {
        if !self.over {
            if self.stopping {
                return Next::Stop;
            }
            let start = self.asked.as_ref().and_then(|asked| asked.start(clock));
            return match start.cloned().zip(self.work.clone()) {
                Some((start, work)) => Next::Start(Box::new(start), work),
                None => Next::Read,
            };
        }
        match (self.got, self.found()) {
            (Some(Got { told: true, .. }), _) => Next::Nothing,
            // The good copy may still be there: nothing is said that deletes it.
            (Some(got), _) if got.state == ResultState::Damaged => Next::Nothing,
            _ if !self.is_kept_there() => Next::Nothing,
            (None, Some(said)) => Next::Fetch(said.clone()),
            _ => Next::Tell,
        }
    }

    /// Lets the text go when no other attempt will come.
    fn let_go(&mut self) {
        let done = |ran: &Ran| ran.state == RunState::Done;
        if self.stopping || self.said.as_ref().is_some_and(done) {
            self.work = None;
        }
    }

    /// Whether its person let the run go ([`Asks::let_go`]).
    fn was_let_go(&self) -> bool {
        self.got.is_some_and(|got| got.state == ResultState::LetGo)
    }

    fn may_run_for(&self, clock: &dyn Clock) -> Option<Duration> {
        if self.over {
            return None;
        }
        self.asked.as_ref()?.may_start_again(clock).err()
    }

    fn view(&self, run: &RunId, clock: &dyn Clock) -> RunView {
        RunView {
            run: run.clone(),
            space: self
                .of
                .as_ref()
                .map(|(thing, _)| thing.id().to_owned())
                .or_else(|| self.work.as_ref().map(|work| work.space.clone())),
            attempt: self.attempt,
            runner: self.runner.clone(),
            said: self.said.clone(),
            over: self.over,
            stopping: self.stopping,
            may_run_for: self.may_run_for(clock),
            asked_at: self.asked_at,
            result: self.got.map(|got| got.state).or_else(|| {
                let none = self.over && self.found().is_none();
                none.then_some(ResultState::None)
            }),
            has_text: self.work.is_some(),
        }
    }
}

struct State {
    ledger: AskedLedger,
    runs: BTreeMap<RunId, Follow>,
}

impl State {
    /// Forgets the runs too old to matter, on disk and here. One that may still
    /// run by the monotonic clock is followed on, whatever the wall clock says.
    fn forget_old(&mut self, clock: &dyn Clock) -> Result<(), SidecarError> {
        let now_ms = clock.wall_ms();
        let left = self.ledger.forget_old(
            now_ms.saturating_sub(KEEP_MS),
            now_ms.saturating_sub(KEEP_UNTOLD_MS),
        )?;
        self.runs.retain(|run, follow| {
            left.contains(run.as_str()) || follow.may_run_for(clock).is_some()
        });
        Ok(())
    }
}

/// The work this computer asks others for. One for each program, made when it
/// starts.
pub struct Asks {
    dir: PathBuf,
    clock: Arc<RunClock>,
    /// Never held while a call is on its way.
    state: Mutex<State>,
    /// Held while somebody asks for new work ([`Asks::ask`]).
    asking: Mutex<()>,
    /// Locked for as long as this is there.
    _only: File,
}

impl Asks {
    /// The runs asked for over the data folder `dir`. Those the program before
    /// this one asked for are followed on, each wait from now. `clock` is this
    /// computer's own, the one clock of the program. Refused while another program
    /// has them: two would each go after the same runs, and one could bring back
    /// what a person let go in the other.
    pub fn open(dir: &Path, clock: Arc<RunClock>) -> Result<Self, RunsError> {
        let only = only_one(&dir.join(LOCK_FILE))?;
        let mut state = State {
            ledger: AskedLedger::open(dir)?,
            runs: BTreeMap::new(),
        };
        state.forget_old(&*clock)?;
        // In the order of their attempts: the last one stays.
        for row in state.ledger.rows()? {
            let got = state.ledger.got(&row.run, row.attempt)?;
            state
                .runs
                .insert(row.run.clone(), Follow::of(row, got, &*clock)?);
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            clock,
            state: Mutex::new(state),
            asking: Mutex::new(()),
            _only: only,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for `work` and returns its run, whether or not the start was heard:
    /// [`Asks::poll`] tells. An error means that nothing was started and nothing
    /// is followed. The same work is not asked for while an earlier run of it may
    /// go on ([`AskError::StillAsked`]): so a second press begins no second one.
    pub fn ask(&self, me: &Me, work: NewWork) -> Result<RunId, AskError> {
        // One at a time: two at once would not see each other.
        let _asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(run) = self.still_asked(&work) {
            return Err(AskError::StillAsked(run));
        }
        let link = self.link_to(&work.on)?;
        self.ask_by(me, work, &mut exchange_over(&link), &mut run_over(&link))
    }

    /// The run that asked for the same text in the same room, while it may go on.
    fn still_asked(&self, work: &NewWork) -> Option<RunId> {
        let same = (room_work(&work.space)?, body_hash(work.text.as_bytes()));
        let state = self.state();
        let mut runs = state.runs.iter();
        runs.find(|(_, follow)| {
            // One that was let go had surely ended, though its wait began anew.
            follow.of.as_ref() == Some(&same)
                && !follow.was_let_go()
                && follow.may_run_for(&*self.clock).is_some()
        })
        .map(|(run, _)| run.clone())
    }

    /// [`Asks::ask`] with the calls sent by `exchange` and `send`.
    pub(crate) fn ask_by(
        &self,
        me: &Me,
        work: NewWork,
        exchange: &mut Sender<'_>,
        send: &mut Sender<'_>,
    ) -> Result<RunId, AskError> {
        // What the disk refuses goes the next time.
        let _ = self.state().forget_old(&*self.clock);
        // Random, and never used again: an old signed word is about no new run.
        let run = crate::auth::new_id()
            .map_err(SidecarError::from)
            .map(RunId::new)?
            .ok_or(SidecarError::Invalid("a run got no id"))?;
        self.begin(me, &run, 1, Arc::new(work), exchange, send)?;
        Ok(run)
    }

    /// Begins another attempt of `run`, once the last one is surely over. When
    /// nobody told its end yet, the other computer is asked for that first. If it
    /// was done, nothing begins: what it found is paid for, and [`Asks::poll`]
    /// fetches it. Without a word nothing begins either ([`AskError::NoWord`]),
    /// since another attempt would let that computer delete what it found. The way
    /// out of a silence that lasts is to let the run go and to ask anew.
    pub fn again(&self, me: &Me, run: &RunId) -> Result<(), AskError> {
        let link = self.link_to(&self.next(run)?.1.on)?;
        self.again_by(me, run, &mut exchange_over(&link), &mut run_over(&link))
    }

    /// [`Asks::again`] with the calls sent by `exchange` and `send`.
    pub(crate) fn again_by(
        &self,
        me: &Me,
        run: &RunId,
        exchange: &mut Sender<'_>,
        send: &mut Sender<'_>,
    ) -> Result<(), AskError> {
        let (attempt, work) = self.next(run)?;
        self.begin(me, run, attempt, work, exchange, send)
    }

    /// Whether the attempt `last` of `run` was done, once it is told over.
    fn was_done(&self, run: &RunId, last: u32) -> Option<bool> {
        let state = self.state();
        let follow = state.runs.get(run).filter(|f| f.attempt == last && f.over);
        let done = |ran: &Ran| ran.state == RunState::Done;
        follow.map(|follow| follow.said.as_ref().is_some_and(done))
    }

    /// [`Asks::was_done`], by the word of the computer `on` when none was heard
    /// before. An error means that it may still have a result.
    fn ask_if_done(
        &self,
        sidecar: &Sidecar,
        household: &Household,
        kept: &KeptLink,
        (on, run, last): (&DeviceId, &RunId, u32),
        send: &mut Sender<'_>,
    ) -> Result<bool, AskError> {
        if let Some(done) = self.was_done(run, last) {
            return Ok(done);
        }
        let own = own_id(household)?;
        let read = Ask::Read {
            attempt: last,
            result: false,
        };
        let read = self.sign(sidecar, household, on, run, &read)?;
        let said = call(kept, &read, None, send).and_then(|(word, _)| {
            self.hear(run, last, household, &own, &word);
            remote::word_on(household, &own, (on, run, last), &word)
        });
        match said {
            // Also a word that it knows nothing of it, whose number is no later
            // than one heard before: then there is nothing to lose.
            Some(ran) if ran.state.is_over() => Ok(ran.state == RunState::Done),
            // Another call may have heard it meanwhile.
            _ => self.was_done(run, last).ok_or(AskError::NoWord),
        }
    }

    /// The next attempt of `run` and its work, when one may begin.
    fn next(&self, run: &RunId) -> Result<(u32, Arc<NewWork>), AskError> {
        let state = self.state();
        let follow = state.runs.get(run).ok_or(AskError::Unknown)?;
        if let Some(left) = follow.may_run_for(&*self.clock) {
            return Err(AskError::MayStillRun(left));
        }
        if follow.stopping {
            return Err(AskError::Stopped);
        }
        let work = follow.work.clone().ok_or(AskError::TextGone)?;
        let attempt = follow.attempt.checked_add(1).ok_or(AskError::Unknown)?;
        Ok((attempt, work))
    }

    /// The computer the work of room `space` may go to, when it may, from this
    /// computer's own copy alone: nothing is sent. [`Asks::ask`] makes the same
    /// checks before it sends anything.
    pub fn look(&self, space: &str) -> Result<DeviceId, AskError> {
        let sidecar = Sidecar::open(&self.dir)?;
        let household = Household::load(&sidecar)?;
        let on = household.first().cloned().ok_or(AskError::NotFirst)?;
        self.may_go(&sidecar, &household, space, &on)?;
        Ok(on)
    }

    /// Whether the work of room `space` may go to the computer `on`, by
    /// `household`; the link it goes over.
    fn may_go(
        &self,
        sidecar: &Sidecar,
        household: &Household,
        space: &str,
        on: &DeviceId,
    ) -> Result<(Thing, KeptLink), AskError> {
        let own = own_id(household)?;
        let thing = room_work(space).ok_or(AskError::NotARoom)?;
        match key_sets::room_keys(household, space, &own) {
            RoomKeys::Own => {}
            RoomKeys::Set(_) => return Err(AskError::Keys),
            RoomKeys::Ended { .. } => return Err(AskError::KeysEnded),
        }
        if *on == own || !household.is_first(on) {
            return Err(AskError::NotFirst);
        }
        // The text goes with the start: never to a computer this one's person
        // did not choose, whatever that one would answer.
        if !household.sends_for(&thing, &own, on) {
            return Err(AskError::NotChosen);
        }
        Ok((thing, link_of(sidecar, on)?))
    }

    fn begin(
        &self,
        me: &Me,
        run: &RunId,
        attempt: u32,
        work: Arc<NewWork>,
        exchange: &mut Sender<'_>,
        send: &mut Sender<'_>,
    ) -> Result<(), AskError> {
        if work.text.len() > MAX_BODY_BYTES {
            return Err(AskError::TooLong);
        }
        let sidecar = Sidecar::open(&self.dir)?;
        let household = Household::load(&sidecar)?;
        let (_, kept) = self.may_go(&sidecar, &household, &work.space, &work.on)?;
        // The other one decides by its own copy: it hears of this computer's
        // choice first, and this one of what changed there.
        match exchange_by(&sidecar, me, &kept, &*self.clock, exchange)? {
            Reach::Ok => {}
            reach => return Err(AskError::NotSynced(reach)),
        }
        let household = Household::load(&sidecar)?;
        let own = own_id(&household)?;
        let (thing, kept) = self.may_go(&sidecar, &household, &work.space, &work.on)?;
        if attempt > 1 {
            let last = (&work.on, run, attempt - 1);
            if self.ask_if_done(&sidecar, &household, &kept, last, send)? {
                return Ok(());
            }
        }
        let body_sha256 = body_hash(work.text.as_bytes());
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt,
            body_sha256: body_sha256.clone(),
        };
        let prepare = self.sign(&sidecar, &household, &work.on, run, &prepare)?;
        let (word, _) = call(&kept, &prepare, None, send).ok_or(AskError::NoToken)?;
        let to = (&work.on, run, attempt);
        let row = AskedRow {
            run: run.clone(),
            attempt,
            runner: work.on.clone(),
            start: None,
            said: None,
            over: false,
            stopping: false,
            asked_at: self.clock.wall_ms(),
        };
        let prepared = match remote::heard(&household, &own, to, &word) {
            Some(Heard::Ready(prepared)) => prepared,
            // This number is over before a start was signed for it. Kept as
            // such, so none ever is.
            Some(Heard::Told(ran)) if ran.state.is_over() => {
                let row = AskedRow {
                    said: Some(ran),
                    over: true,
                    ..row
                };
                return self.follow(row, None, work);
            }
            Some(Heard::Told(_)) | None => return Err(AskError::NoToken),
        };
        let start = prepared.start(thing, work.kind.clone(), body_sha256, work.limits);
        let start = {
            // Not while Start over runs.
            let _open = share_gate(&sidecar).ok_or(HouseholdError::Busy)?;
            let start = self.sign(&sidecar, &household, &work.on, run, &Ask::Start(start))?;
            let asked = Asked::signed(&*self.clock, &prepared, start.clone());
            let asked = asked.ok_or(AskError::NoToken)?;
            let row = AskedRow {
                start: Some(start.clone()),
                ..row
            };
            // On disk before it is sent: a call that fails may have been heard.
            self.follow(row, Some(asked), Arc::clone(&work))?;
            start
        };
        // From here on it may run there, whatever comes back.
        if let Some((word, _)) = call(&kept, &start, Some(&work.text), send) {
            self.hear(run, attempt, &household, &own, &word);
        }
        Ok(())
    }

    /// Keeps the attempt `row`, and follows it from now on. Refused when the run
    /// went on meanwhile, was stopped, or was let go.
    fn follow(
        &self,
        row: AskedRow,
        asked: Option<Asked>,
        work: Arc<NewWork>,
    ) -> Result<(), AskError> {
        let mut state = self.state();
        if let Some(before) = state.runs.get(&row.run) {
            if before.stopping {
                return Err(AskError::Stopped);
            }
            if before.was_let_go() {
                return Err(AskError::TextGone);
            }
            if let Some(left) = before.may_run_for(&*self.clock) {
                return Err(AskError::MayStillRun(left));
            }
        } else if row.attempt > 1 {
            // Forgotten while "again" was on its way: nobody waits for it now.
            return Err(AskError::Unknown);
        }
        state.ledger.add(&row)?;
        let mut follow = Follow {
            attempt: row.attempt,
            runner: row.runner,
            asked,
            said: row.said,
            over: row.over,
            stopping: false,
            asked_at: row.asked_at,
            work: Some(work),
            of: row.start.as_ref().and_then(start_of),
            got: None,
            wrong: 0,
            stamp_ms: row.start.map_or(0, |start| start.at.wall_ms),
        };
        follow.let_go();
        state.runs.insert(row.run, follow);
        Ok(())
    }

    /// Says the next thing about `run` to the other computer, in one call at
    /// most: that it stops, when its person stopped it; the same signed start
    /// again, while it may still be the first one heard; where it is; once it is
    /// done, to give its result; and once that is on disk here, or there is none,
    /// that this computer knows. After the last one is answered it says nothing,
    /// and nothing of a result that came damaged ([`Asks::fetch_again`]).
    ///
    /// [`AskError::NoWord`] says that no answer came that counts: nothing changed
    /// by that. Any other error of a run that is over says that its result could
    /// not be kept here. Then the other computer hears nothing, keeps it, and the
    /// next call tries again.
    pub fn poll(&self, run: &RunId) -> Result<RunView, AskError> {
        let on = self.view(run)?.runner;
        let link = self.link_to(&on)?;
        self.poll_by(run, &mut run_over(&link))
    }

    /// [`Asks::poll`] with the call sent by `send`.
    pub(crate) fn poll_by(&self, run: &RunId, send: &mut Sender<'_>) -> Result<RunView, AskError> {
        let (view, next) = {
            let state = self.state();
            let follow = state.runs.get(run).ok_or(AskError::Unknown)?;
            (follow.view(run, &*self.clock), follow.next(&*self.clock))
        };
        let attempt = view.attempt;
        if matches!(next, Next::Nothing) {
            return Ok(view);
        }
        let sidecar = Sidecar::open(&self.dir)?;
        let household = Household::load(&sidecar)?;
        let own = own_id(&household)?;
        let kept = link_of(&sidecar, &view.runner)?;
        // The text goes again only where it may still go.
        let may_go = |work: &NewWork| self.may_go(&sidecar, &household, &work.space, &work.on);
        let next = match next {
            Next::Start(_, work) if may_go(&work).is_err() => Next::Read,
            next => next,
        };
        if matches!(next, Next::Tell) && !self.note_none(run, attempt)? {
            return self.view(run);
        }
        let ask = match &next {
            Next::Nothing | Next::Start(..) => None,
            Next::Stop => Some(Ask::Stop { attempt }),
            Next::Read => Some(Ask::Read {
                attempt,
                result: false,
            }),
            Next::Fetch(_) => Some(Ask::Read {
                attempt,
                result: true,
            }),
            Next::Tell => Some(Ask::Got { attempt }),
        };
        let answer = match (&next, ask) {
            (Next::Start(start, work), _) => call(&kept, start, Some(&work.text), send),
            (_, Some(ask)) => {
                let ask = self.sign(&sidecar, &household, &view.runner, run, &ask)?;
                call(&kept, &ask, None, send)
            }
            (_, None) => None,
        };
        let (word, text) = answer.ok_or(AskError::NoWord)?;
        let at = (&view.runner, run, attempt);
        match &next {
            Next::Fetch(said) => {
                let text = text.as_deref().map(Vec::as_slice);
                let word = remote::result_word(&household, &own, at, said, &word, text)
                    .ok_or(AskError::NoWord)?;
                self.take_result(run, attempt, word)?;
            }
            Next::Tell => {
                let heard = remote::word_on(&household, &own, at, &word)
                    .is_some_and(|ran| ran.heard || ran.state == RunState::NotKnown);
                if !heard {
                    return Err(AskError::NoWord);
                }
                self.note_told(run, attempt);
            }
            _ => self.hear(run, attempt, &household, &own, &word),
        }
        self.view(run)
    }

    /// Notes what came when the result of an attempt was asked for, on disk
    /// before it counts here: the other computer deletes its copy after that.
    fn take_result(
        &self,
        run: &RunId,
        attempt: u32,
        word: ResultWord<'_>,
    ) -> Result<(), SidecarError> {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        // Meanwhile its person may have let it go.
        let here = |follow: &&mut Follow| follow.attempt == attempt && follow.got.is_none();
        let Some(follow) = runs.get_mut(run).filter(here) else {
            return Ok(());
        };
        let (state, text) = match word {
            ResultWord::Text(text) => (ResultState::Here, Some(text)),
            ResultWord::Gone => (ResultState::Gone, None),
            ResultWord::Bad => {
                follow.wrong = follow.wrong.saturating_add(1);
                if follow.wrong < MAX_WRONG {
                    return Ok(());
                }
                (ResultState::Damaged, None)
            }
        };
        ledger.keep_got(run, attempt, state, text)?;
        follow.got = Some(Got { state, told: false });
        Ok(())
    }

    /// Notes that an attempt that is over has no result, unless something was
    /// noted of it. False when another attempt began meanwhile.
    fn note_none(&self, run: &RunId, attempt: u32) -> Result<bool, SidecarError> {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        let Some(follow) = runs.get_mut(run).filter(|f| f.attempt == attempt) else {
            return Ok(false);
        };
        if follow.got.is_none() {
            let state = ResultState::None;
            ledger.keep_got(run, attempt, state, None)?;
            follow.got = Some(Got { state, told: false });
        }
        Ok(true)
    }

    /// Notes that the other computer took in that this one knows the end. When
    /// the disk does not keep that, it is only told once more after a restart.
    fn note_told(&self, run: &RunId, attempt: u32) {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        let follow = runs.get_mut(run).filter(|f| f.attempt == attempt);
        if let Some(got) = follow.and_then(|follow| follow.got.as_mut()) {
            got.told = true;
            let _ = ledger.told(run, attempt);
        }
    }

    /// What the other computer found for `run`, while it is kept here.
    pub fn result(&self, run: &RunId) -> Result<Option<FoundText>, AskError> {
        let state = self.state();
        let follow = state.runs.get(run).ok_or(AskError::Unknown)?;
        let text = state.ledger.text(run, follow.attempt)?;
        Ok(text.map(FoundText::new))
    }

    /// Goes after the result of `run` once more, which came damaged too often. The
    /// other computer was not told to delete its copy, and keeps it for a day after
    /// the run was asked for. Of any other run it changes nothing.
    pub fn fetch_again(&self, run: &RunId) -> Result<(), AskError> {
        let mut state = self.state();
        let follow = state.runs.get_mut(run).ok_or(AskError::Unknown)?;
        // The file says so until something else comes.
        if follow
            .got
            .is_some_and(|got| got.state == ResultState::Damaged)
        {
            follow.got = None;
            follow.wrong = 0;
        }
        Ok(())
    }

    /// Deletes the result of `run` here, and the text of its request: its person
    /// needs neither any more ([`ResultState::LetGo`]). The other computer still
    /// hears that it may delete its copy, as soon as it says that the run is over.
    /// Refused only while the run may go on: one whose end nobody told can be let
    /// go once its longest time has passed.
    pub fn let_go(&self, run: &RunId) -> Result<(), AskError> {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        let follow = runs.get_mut(run).ok_or(AskError::Unknown)?;
        let state = ResultState::LetGo;
        // After a restart the wait begins anew, and it stays let go.
        if follow.got.is_some_and(|got| got.state == state) {
            return Ok(());
        }
        if let Some(left) = follow.may_run_for(&*self.clock) {
            return Err(AskError::MayStillRun(left));
        }
        let told = follow.got.is_some_and(|got| got.told);
        ledger.keep_got(run, follow.attempt, state, None)?;
        follow.got = Some(Got { state, told });
        follow.work = None;
        Ok(())
    }

    /// The runs [`Asks::poll`] still has something to say about.
    pub fn due(&self) -> Vec<RunId> {
        let state = self.state();
        let due = state
            .runs
            .iter()
            .filter(|(_, follow)| !matches!(follow.next(&*self.clock), Next::Nothing));
        due.map(|(run, _)| run.clone()).collect()
    }

    /// Forgets the runs too old to matter, with their results, as every new
    /// request does. Call it now and then, so that they also go when nobody asks
    /// any more.
    pub fn forget_old(&self) -> Result<(), AskError> {
        Ok(self.state().forget_old(&*self.clock)?)
    }

    /// Notes that this computer's person stops `run`. From now on
    /// [`Asks::poll`] says so to the other computer, until that one said that the
    /// run is over.
    pub fn stop(&self, run: &RunId) -> Result<(), AskError> {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        let follow = runs.get_mut(run).ok_or(AskError::Unknown)?;
        // It counts now, also when the disk does not keep it.
        follow.stopping = true;
        follow.let_go();
        Ok(ledger.stop(run)?)
    }

    /// Where every run is that this computer asked for.
    pub fn states(&self) -> Vec<RunView> {
        self.state()
            .runs
            .iter()
            .map(|(run, follow)| follow.view(run, &*self.clock))
            .collect()
    }

    fn view(&self, run: &RunId) -> Result<RunView, AskError> {
        self.state()
            .runs
            .get(run)
            .map(|follow| follow.view(run, &*self.clock))
            .ok_or(AskError::Unknown)
    }

    /// Takes in `word`, what came back about an attempt, when it counts
    /// ([`Asked::take`]). It counts also when the disk does not keep it: a word
    /// lost with the program only makes the wait after its restart longer. So this
    /// is no error, which would say that nothing was started.
    fn hear(
        &self,
        run: &RunId,
        attempt: u32,
        household: &Household,
        own: &DeviceId,
        word: &Record,
    ) {
        let mut state = self.state();
        let State { ledger, runs } = &mut *state;
        let Some(follow) = runs.get_mut(run).filter(|follow| follow.attempt == attempt) else {
            return;
        };
        let asked = follow.asked.as_mut();
        if let Some(ran) = asked.and_then(|asked| asked.take(&*self.clock, household, own, word)) {
            follow.over = follow.over || ran.state.is_over();
            follow.said = Some(ran.clone());
            follow.let_go();
            let _ = ledger.said(run, attempt, &ran);
        }
    }

    fn sign(
        &self,
        sidecar: &Sidecar,
        household: &Household,
        on: &DeviceId,
        run: &RunId,
        ask: &Ask,
    ) -> Result<Record, AskError> {
        let key = Key::Ask {
            asker: own_id(household)?,
            runner: on.clone(),
            run: run.clone(),
        };
        let value = serde_json::to_value(ask).map_err(|_| HouseholdError::Unreadable)?;
        let clock = Corrected::new(&*self.clock, correction_ms(sidecar)?);
        // The other computer answers only what is signed later than the last thing
        // it answered. One lock for both: no two messages of a run get one stamp.
        let mut state = self.state();
        let mut follow = state.runs.get_mut(run);
        let clock = Rising {
            clock: &clock,
            after_ms: follow.as_ref().map_or(0, |follow| follow.stamp_ms),
        };
        let signed = sign_message(household.trust(), &clock, key, value);
        let signed = signed.ok_or(AskError::NotFirst)?;
        if let Some(follow) = &mut follow {
            follow.stamp_ms = signed.at.wall_ms;
        }
        Ok(signed)
    }

    fn link_to(&self, on: &DeviceId) -> Result<PairingLink, AskError> {
        let sidecar = Sidecar::open(&self.dir)?;
        Ok(link_of(&sidecar, on)?.link)
    }
}

/// A wall clock whose reading is later than `after_ms`, though the clock went
/// back since. Only by as much as another computer takes: a stamp from further
/// ahead was answered by none, and would keep every one after it from being.
struct Rising<'a> {
    clock: &'a dyn Clock,
    after_ms: u64,
}

impl Clock for Rising<'_> {
    fn wall_ms(&self) -> u64 {
        let now_ms = self.clock.wall_ms();
        let next_ms = self.after_ms.saturating_add(1);
        if next_ms > now_ms.saturating_add(MAX_AHEAD_MS) {
            now_ms
        } else {
            now_ms.max(next_ms)
        }
    }
    fn mono(&self) -> Duration {
        self.clock.mono()
    }
    fn continuous(&self) -> Option<Duration> {
        self.clock.continuous()
    }
}

/// This computer, as its household copy signs.
fn own_id(household: &Household) -> Result<DeviceId, AskError> {
    let signer = household.trust().signer.as_ref();
    signer
        .map(|signer| signer.id().clone())
        .ok_or(AskError::Household(HouseholdError::Unreadable))
}

/// The link kept here to the member `on`, while anything may go over it.
fn link_of(sidecar: &Sidecar, on: &DeviceId) -> Result<KeptLink, AskError> {
    let kept = sidecar
        .kept_links()?
        .into_iter()
        .find(|kept| kept.member.as_deref() == Some(on.as_str()))
        .ok_or(AskError::NotLinked)?;
    if cut_off(sidecar, &kept)? {
        return Err(AskError::NotLinked);
    }
    Ok(kept)
}

/// Sends the signed `ask`, with `text`, and reads the signed record that comes
/// back, with the bytes of a result beside it. Both are still to be checked. None
/// for everything else: no status and no failed call is a word.
fn call(
    kept: &KeptLink,
    ask: &Record,
    text: Option<&str>,
    send: &mut Sender<'_>,
) -> Option<(Record, Option<Zeroizing<Vec<u8>>>)> {
    let request = RunRequest::new(ask, text).ok()?;
    let body = Zeroizing::new(wire::encode(&request).ok()?);
    let answer = Zeroizing::new(send(&body, kept.offset_secs).ok()?);
    if answer.len() > MAX_RUN_ANSWER_BYTES {
        return None;
    }
    let response: RunResponse = wire::decode(&answer).ok()?;
    response.validate().ok()?;
    let result = response.read_result().ok()?;
    Some((serde_json::from_value(response.ran).ok()?, result))
}

/// Sends household exchanges over `link`.
fn exchange_over(
    link: &PairingLink,
) -> impl FnMut(&[u8], i64) -> Result<Vec<u8>, client::SyncError> {
    let link = link.clone();
    move |body, offset| {
        Connection::by_their_clock(&link, offset).exchange("POST", HOUSEHOLD_PATH, body)
    }
}

/// Sends asks over `link`.
fn run_over(link: &PairingLink) -> impl FnMut(&[u8], i64) -> Result<Vec<u8>, client::SyncError> {
    let link = link.clone();
    move |body, offset| client::run_call(&link, offset, body)
}

#[cfg(test)]
mod tests;

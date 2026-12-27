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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hushall::remote::{self, body_hash, Asked, Heard, DAY_MS, KEEP_MS, MAX_BODY_BYTES};
use hushall::run::{Ask, Limits, Ran, RunId, RunState, PROTOCOL};
use hushall::{Clock, Corrected, DeviceId, Household, Key, Record, Thing};
use zeroize::Zeroizing;

use super::ledger::{AskedLedger, AskedRow};
use super::RunClock;
use crate::client::{self, Connection, PairingLink};
use crate::household::agent_work::room_work;
use crate::household::key_sets::{self, RoomKeys};
use crate::household::{
    correction_ms, cut_off, exchange_by, share_gate, sign_message, HouseholdError, Me, Reach,
    Sender,
};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{self, RunRequest, RunResponse, HOUSEHOLD_PATH};

/// How long a run is kept whose end nobody told, in milliseconds: far longer than
/// any attempt can last.
const KEEP_UNTOLD_MS: u64 = 30 * DAY_MS;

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
    /// The room uses a key set, or one that ended: only a computer's own keys
    /// work for others.
    #[error("the room uses keys that only work here")]
    Keys,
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
    /// No signed word came that counts. A start that was sent may have been
    /// heard.
    #[error("the other computer gave no answer that counts")]
    NoWord,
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
}

impl Follow {
    fn of(row: AskedRow, clock: &dyn Clock) -> Result<Self, SidecarError> {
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
        })
    }

    /// Lets the text go when no other attempt will come.
    fn let_go(&mut self) {
        let done = |ran: &Ran| ran.state == RunState::Done;
        if self.stopping || self.said.as_ref().is_some_and(done) {
            self.work = None;
        }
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
            attempt: self.attempt,
            runner: self.runner.clone(),
            said: self.said.clone(),
            over: self.over,
            stopping: self.stopping,
            may_run_for: self.may_run_for(clock),
            asked_at: self.asked_at,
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
}

impl Asks {
    /// The runs asked for over the data folder `dir`. Those the program before
    /// this one asked for are followed on, each wait from now. `clock` is this
    /// computer's own, the one clock of the program.
    pub fn open(dir: &Path, clock: Arc<RunClock>) -> Result<Self, SidecarError> {
        let mut state = State {
            ledger: AskedLedger::open(dir)?,
            runs: BTreeMap::new(),
        };
        state.forget_old(&*clock)?;
        // In the order of their attempts: the last one stays.
        for row in state.ledger.rows()? {
            state
                .runs
                .insert(row.run.clone(), Follow::of(row, &*clock)?);
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            clock,
            state: Mutex::new(state),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for `work` and returns its run, whether or not the start was heard:
    /// [`Asks::poll`] tells. An error means that nothing was started and nothing
    /// is followed.
    pub fn ask(&self, me: &Me, work: NewWork) -> Result<RunId, AskError> {
        let link = self.link_to(&work.on)?;
        self.ask_by(me, work, &mut exchange_over(&link), &mut run_over(&link))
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

    /// Begins another attempt of `run`, once the last one is surely over.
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

    /// Whether the work of `work` may go where it says, by `household`; the link
    /// it goes over.
    fn may_go(
        &self,
        sidecar: &Sidecar,
        household: &Household,
        work: &NewWork,
    ) -> Result<(Thing, KeptLink), AskError> {
        let own = own_id(household)?;
        let thing = room_work(&work.space).ok_or(AskError::NotARoom)?;
        if key_sets::room_keys(household, &work.space, &own) != RoomKeys::Own {
            return Err(AskError::Keys);
        }
        if work.on == own || !household.is_first(&work.on) {
            return Err(AskError::NotFirst);
        }
        // The text goes with the start: never to a computer this one's person
        // did not choose, whatever that one would answer.
        if !household.sends_for(&thing, &own, &work.on) {
            return Err(AskError::NotChosen);
        }
        Ok((thing, link_of(sidecar, &work.on)?))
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
        let (_, kept) = self.may_go(&sidecar, &Household::load(&sidecar)?, &work)?;
        // The other one decides by its own copy: it hears of this computer's
        // choice first, and this one of what changed there.
        match exchange_by(&sidecar, me, &kept, &*self.clock, exchange)? {
            Reach::Ok => {}
            reach => return Err(AskError::NotSynced(reach)),
        }
        let household = Household::load(&sidecar)?;
        let own = own_id(&household)?;
        let (thing, kept) = self.may_go(&sidecar, &household, &work)?;
        let body_sha256 = body_hash(work.text.as_bytes());
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt,
            body_sha256: body_sha256.clone(),
        };
        let prepare = self.sign(&sidecar, &household, &work.on, run, &prepare)?;
        let word = call(&kept, &prepare, None, send).ok_or(AskError::NoWord)?;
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
            Some(Heard::Told(_)) | None => return Err(AskError::NoWord),
        };
        let start = prepared.start(thing, work.kind.clone(), body_sha256, work.limits);
        let start = {
            // Not while Start over runs.
            let _open = share_gate(&sidecar).ok_or(HouseholdError::Busy)?;
            let start = self.sign(&sidecar, &household, &work.on, run, &Ask::Start(start))?;
            let asked = Asked::signed(&*self.clock, &prepared, start.clone());
            let asked = asked.ok_or(AskError::NoWord)?;
            let row = AskedRow {
                start: Some(start.clone()),
                ..row
            };
            // On disk before it is sent: a call that fails may have been heard.
            self.follow(row, Some(asked), Arc::clone(&work))?;
            start
        };
        // From here on it may run there, whatever comes back.
        if let Some(word) = call(&kept, &start, Some(&work.text), send) {
            self.hear(run, attempt, &household, &own, &word);
        }
        Ok(())
    }

    /// Keeps the attempt `row`, and follows it from now on. Refused when the run
    /// went on meanwhile, or was stopped.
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
            if let Some(left) = before.may_run_for(&*self.clock) {
                return Err(AskError::MayStillRun(left));
            }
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
        };
        follow.let_go();
        state.runs.insert(row.run, follow);
        Ok(())
    }

    /// Asks where `run` is, or that it stops when its person stopped it. The
    /// same signed start goes again while it may still be the first one heard.
    /// [`AskError::NoWord`] says that nobody answered: nothing changed by that.
    pub fn poll(&self, run: &RunId) -> Result<RunView, AskError> {
        let on = self.view(run)?.runner;
        let link = self.link_to(&on)?;
        self.poll_by(run, &mut run_over(&link))
    }

    /// [`Asks::poll`] with the call sent by `send`.
    pub(crate) fn poll_by(&self, run: &RunId, send: &mut Sender<'_>) -> Result<RunView, AskError> {
        let (view, start) = {
            let state = self.state();
            let follow = state.runs.get(run).ok_or(AskError::Unknown)?;
            let start = follow
                .asked
                .as_ref()
                .filter(|_| !follow.stopping)
                .and_then(|asked| asked.start(&*self.clock))
                .cloned()
                .zip(follow.work.clone());
            (follow.view(run, &*self.clock), start)
        };
        if view.over {
            return Ok(view);
        }
        let sidecar = Sidecar::open(&self.dir)?;
        let household = Household::load(&sidecar)?;
        let own = own_id(&household)?;
        let kept = link_of(&sidecar, &view.runner)?;
        let attempt = view.attempt;
        // The text goes again only where it may still go.
        let start = start.filter(|(_, work)| self.may_go(&sidecar, &household, work).is_ok());
        let word = match &start {
            Some((start, work)) => call(&kept, start, Some(&work.text), send),
            None => {
                let ask = if view.stopping {
                    Ask::Stop { attempt }
                } else {
                    Ask::Read { attempt }
                };
                let ask = self.sign(&sidecar, &household, &view.runner, run, &ask)?;
                call(&kept, &ask, None, send)
            }
        };
        let word = word.ok_or(AskError::NoWord)?;
        self.hear(run, attempt, &household, &own, &word);
        self.view(run)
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
        if let Some(ran) = asked.and_then(|asked| asked.take(household, own, word)) {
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
        sign_message(household.trust(), &clock, key, value).ok_or(AskError::NotFirst)
    }

    fn link_to(&self, on: &DeviceId) -> Result<PairingLink, AskError> {
        let sidecar = Sidecar::open(&self.dir)?;
        Ok(link_of(&sidecar, on)?.link)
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
/// back. None for everything else: no status and no failed call is a word.
fn call(
    kept: &KeptLink,
    ask: &Record,
    text: Option<&str>,
    send: &mut Sender<'_>,
) -> Option<Record> {
    let request = RunRequest::new(ask, text).ok()?;
    let body = Zeroizing::new(wire::encode(&request).ok()?);
    let answer = send(&body, kept.offset_secs).ok()?;
    let response: RunResponse = wire::decode(&answer).ok()?;
    response.validate().ok()?;
    serde_json::from_value(response.ran).ok()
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

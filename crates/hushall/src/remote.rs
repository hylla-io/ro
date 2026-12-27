//! Running a thing's work on another computer: what each side decides.
//!
//! Plain data and pure rules. The messages are [`crate::run`]'s; an
//! application carries them, keeps the runner's rows ([`Ledger`]) and does
//! the work.
//!
//! # The runner
//!
//! It takes an ask with [`take`]: it checks the signature, then every rule
//! from its own copy of the household and its own settings, and writes a row
//! before anything starts. No grant, cap or key travels in an ask. While it
//! works it keeps the [`Hold`] that [`take`] gave it and asks it before each
//! step.
//!
//! # The token
//!
//! An asker first asks for a token ([`Ask::Prepare`]). The runner gives one
//! for this asker, run, attempt and text ([`Ready`]), good for
//! [`Terms::fresh_for`] on the runner's own continuous clock, for one start,
//! and only while its program runs ([`Desk`]). A start without such a token is
//! never taken. So no clock of one computer is compared with another's to
//! tell whether a start is late. One that was held back is good for as long
//! as its token would have been, asleep or awake, and for nothing after it.
//!
//! The runner says that an attempt is over only when no token of that
//! attempt is good any more. So that word is true for good, whatever arrives
//! after it. It says that an attempt never started
//! ([`RunState::Refused`]) only when it still knows that. Its rows go in time,
//! and of an attempt that has none it says [`RunState::NotKnown`].
//!
//! # Never two at once
//!
//! A runner holds an attempt by two leases, both counted from the moment it
//! took the start:
//!
//! - *alone*: it ends when the runner has heard from no other device of the
//!   household for [`Terms::alone_after`]. Only a [`Contact`] renews it, which
//!   is the other device's own signed word; a step never does. A lost
//!   computer stops by itself.
//! - *the end*: it is never renewed. A runner that hears another device, but
//!   not the asker, goes on; so the asker's silence proves nothing, and only
//!   this lease bounds the attempt for the asker.
//!
//! So an asker starts another attempt only once the runner said, signed, that
//! the last one is over, or once the longest the attempt can possibly last
//! has passed on the asker's own monotonic clock, which counts no sleep
//! ([`Asked::may_start_again`]): the time its token was good for, the end, and
//! one step. The runner signed these three times with the token
//! ([`Times`]), so two builds with other constants do not disagree.
//!
//! # What this rests on
//!
//! The runner has a clock that goes on through its sleep and that nobody can
//! set ([`Clock::continuous`]). Without one it takes no work
//! ([`RunRefused::NoClock`]). A virtual machine that its host pauses may stop
//! every clock of its own; only a wall clock set right afterwards then shows
//! it ([`Lease`]). So for now an application takes no work in one, nor on
//! Windows, whose clock was not tested through a real sleep. Nothing here can
//! tell, so the application must.
//!
//! No timer runs in a computer that sleeps. So a step that was under way when
//! it fell asleep may still finish after it wakes, once, however long that
//! was. An application looks at the hold again right before any act that
//! others see ([`Hold::act`]), and cancels its open calls when it wakes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::Moment;
use crate::run::{Ask, Limits, Ran, Ready, RunId, RunState, Start, Stop, Times, PROTOCOL};
use crate::{
    Clock, DeviceId, Ended, Household, Key, Lease, LeaseState, Proven, Record, Thing, MAX_AHEAD_MS,
    MAX_KIND_CHARS, MAX_VALUE_BYTES,
};

/// How long a runner goes on without hearing from another device of the
/// household. The owner's choice: change it here alone.
pub const ALONE_AFTER: Duration = Duration::from_secs(3 * 60);
/// The longest an attempt lasts, whatever its asker allows.
pub const RUN_END: Duration = Duration::from_secs(30 * 60);
/// How long the token a start needs is good for, on the runner's own clocks.
pub const FRESH_FOR: Duration = Duration::from_secs(2 * 60);
/// The longest a runner goes on past a lease's end: it stops the step it is
/// in by then.
pub const LONGEST_STEP: Duration = Duration::from_secs(60);

/// Bytes of a request's text at most.
pub const MAX_BODY_BYTES: usize = 12 * 1024;
/// Bytes of a result at most.
pub const MAX_RESULT_BYTES: usize = 256 * 1024;
/// Bytes of a question ([`RunState::Asking`]) or of a reason
/// ([`RunState::Failed`]) at most. More is cut, so that the runner's word about
/// it always fits in a message, however it is written in JSON.
pub const MAX_WORDS_BYTES: usize = 512;
/// The longest [`Times::fresh_ms`] an asker accepts from a runner.
pub const MAX_FRESH_FOR: Duration = Duration::from_secs(10 * 60);
/// The longest [`Times::run_end_ms`] an asker accepts from a runner.
pub const MAX_RUN_END: Duration = Duration::from_secs(2 * 60 * 60);
/// The longest [`Times::longest_step_ms`] an asker accepts from a runner.
pub const MAX_LONGEST_STEP: Duration = Duration::from_secs(5 * 60);
/// Money one attempt may take at most, in millionths of a US dollar.
pub const MAX_RUN_MICRO_USD: u64 = 3_000_000;
/// The least money worth starting with: an attempt that could have only less
/// is refused. An application that needs more for a first step raises it here.
pub const MIN_RUN_MICRO_USD: u64 = 50_000;
/// Attempts of one asker a runner has going at once.
pub const MAX_RUNNING_PER_ASKER: usize = 1;
/// Attempts of other devices a runner has going at once, in all.
pub const MAX_RUNNING: usize = 2;
/// Attempts of one asker a runner starts in a day at most.
pub const MAX_STARTS_PER_DAY: usize = 20;
/// Tokens of one asker a runner keeps at once; a new one takes the place of
/// the oldest.
pub const MAX_TOKENS_PER_ASKER: usize = 8;
/// Rows a runner keeps of one asker at most. A new one takes the place of the
/// oldest that never started.
pub const MAX_ROWS_PER_ASKER: usize = 256;
/// The rolling day the caps count over, in milliseconds.
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How long a runner keeps the row of an attempt, in milliseconds. The row of
/// one that never started goes after [`DAY_MS`].
pub const KEEP_MS: u64 = 7 * DAY_MS;

/// The times of a runner. An application takes the default on every device; a
/// bench shortens them. What the asker needs of them the runner signs
/// ([`Times`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terms {
    /// [`ALONE_AFTER`].
    pub alone_after: Duration,
    /// [`RUN_END`].
    pub run_end: Duration,
    /// [`FRESH_FOR`].
    pub fresh_for: Duration,
    /// [`LONGEST_STEP`].
    pub longest_step: Duration,
}

impl Default for Terms {
    fn default() -> Self {
        Self {
            alone_after: ALONE_AFTER,
            run_end: RUN_END,
            fresh_for: FRESH_FOR,
            longest_step: LONGEST_STEP,
        }
    }
}

impl Terms {
    /// What the runner tells the asker of them.
    pub fn times(&self) -> Times {
        Times {
            fresh_ms: millis(self.fresh_for),
            run_end_ms: millis(self.run_end),
            longest_step_ms: millis(self.longest_step),
        }
    }
}

fn millis(length: Duration) -> u64 {
    u64::try_from(length.as_millis()).unwrap_or(u64::MAX)
}

/// Why a runner did not start an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRefused {
    /// The runner does not let the asker start work on it.
    NotAllowed,
    /// The asker's own choice for the thing does not name the runner.
    NotSent,
    /// The key set the thing uses ended.
    KeysEnded,
    /// The runner holds no keys for the key set the thing uses.
    KeysNotHere,
    /// The asker's daily limit on the runner is reached.
    CapReached,
    /// The runner has no free place now.
    Busy,
    /// Agent work is turned off on the runner.
    Off,
    /// The runner has no model to work with.
    NoModel,
    /// The runner goes out through a proxy, so it cannot tell where a page's
    /// name leads, and opens none for others.
    Proxy,
    /// The runner has no clock that goes on through sleep
    /// ([`Clock::continuous`]), so it cannot promise when an attempt ends.
    NoClock,
    /// The request's text is longer than [`MAX_BODY_BYTES`].
    TooLarge,
    /// It came without a token that is still good, or never came: it took too
    /// long on the way. Said only of an attempt whose token was never used, so
    /// it is never said of one that ran.
    Stale,
    /// The request does not read, is not the one that was signed, or is of
    /// another build's protocol ([`PROTOCOL`]).
    BadRequest,
}

/// Whether the runner holds the keys a thing's work uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// It does, or the thing uses the runner's own.
    Here,
    /// The key set ended.
    Ended,
    /// The key set is another computer's, and its keys are not here.
    NotHere,
}

/// Whether the runner can work for others at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    /// It can.
    Ready,
    /// Its person turned it off.
    Off,
    /// It has no model.
    NoModel,
    /// It goes out through a proxy.
    Proxy,
}

/// The runner's own settings, which only its person changes.
pub trait Host {
    /// The keys for `thing`'s work.
    fn keys(&self, thing: &Thing) -> Keys;
    /// Whether it can work.
    fn agent(&self) -> Agent;
    /// What `asker` may spend here in a rolling day, in millionths of a US
    /// dollar.
    fn day_limit(&self, asker: &DeviceId) -> u64;
}

/// What a runner keeps of one attempt, by asker, run and attempt. It is the
/// runner's own: never synced, and never taken from an asker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// Who asked.
    pub asker: DeviceId,
    /// The run.
    pub run: RunId,
    /// The attempt.
    pub attempt: u32,
    /// The text's hash, as signed; None when the attempt was stopped before
    /// it came, or did not read.
    #[serde(default)]
    pub body_sha256: Option<String>,
    /// Where it is.
    pub state: RunState,
    /// Numbers the changes of the state, from 1.
    pub seq: u64,
    /// Money set aside for it; 0 when it never started.
    pub reserved: u64,
    /// What it cost, once known. It may be more than was set aside, and is
    /// counted whole.
    #[serde(default)]
    pub spent: Option<u64>,
    /// The time it may take, in milliseconds.
    pub end_ms: u64,
    /// The hash of its result.
    #[serde(default)]
    pub result_sha256: Option<String>,
    /// When it came, on the runner's own wall clock.
    pub at_ms: u64,
    /// The runner's person let it go from the asker's cap ([`clear`]).
    #[serde(default)]
    pub cleared: bool,
    /// The stamp of the last [`Ask::Read`] or [`Ask::Got`] that was answered.
    /// None with this stamp or an earlier one is answered again.
    #[serde(default)]
    pub read_ms: u64,
    /// The asker said that it knows the end and has the result
    /// ([`Ask::Got`]).
    #[serde(default)]
    pub heard: bool,
}

impl Row {
    /// What it counts toward its asker's cap: its cost, or all that was set
    /// aside while the cost is not known.
    pub fn cost(&self) -> u64 {
        self.spent.unwrap_or(self.reserved)
    }

    /// What the runner says of it, to be signed.
    pub fn ran(&self) -> Ran {
        Ran {
            attempt: self.attempt,
            seq: self.seq,
            state: self.state.clone().cut(),
            spent_micro_usd: self.cost(),
            result_sha256: self.result_sha256.clone(),
            result_gone: self.heard && self.result_sha256.is_some(),
            heard: self.heard,
        }
    }

    fn at(&self) -> At<'_> {
        (&self.asker, &self.run, self.attempt)
    }

    fn is(&self, asker: &DeviceId, run: &RunId) -> bool {
        self.asker == *asker && self.run == *run
    }
}

/// What an asker used of what it may use on a runner in a rolling day
/// ([`today`]). Money is in millionths of a US dollar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Today {
    /// What the attempts that are over cost: all that was set aside, for one
    /// whose cost nobody knows.
    pub spent: u64,
    /// What is set aside for the attempts that still run. It is not spent yet.
    pub set_aside: u64,
    /// How many attempts started.
    pub starts: usize,
}

impl Today {
    /// All that counts toward the money the asker may spend in a day.
    pub fn money(&self) -> u64 {
        self.spent.saturating_add(self.set_aside)
    }
}

/// What `asker` used by `rows`, a runner's own, up to `now_ms` on its wall
/// clock. The runner refuses a start by this, so a screen that shows it shows
/// what counts.
pub fn today(rows: &[Row], asker: &DeviceId, now_ms: u64) -> Today {
    // A row dated after now, by a clock since set back, still counts.
    let counts = |row: &&Row| {
        row.asker == *asker
            && row.reserved > 0
            && !row.cleared
            && (!row.state.is_over() || row.at_ms.saturating_add(DAY_MS) > now_ms)
    };
    let mut today = Today::default();
    for row in rows.iter().filter(counts) {
        let money = if row.state.is_over() {
            &mut today.spent
        } else {
            &mut today.set_aside
        };
        *money = money.saturating_add(row.cost());
        today.starts += 1;
    }
    today
}

/// One change of a runner's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// This row takes the place of the one of the same asker, run and attempt.
    Keep(Row),
    /// The row of the same asker, run and attempt goes.
    Forget(Row),
}

impl Change {
    /// Makes it in `rows`, as a [`Ledger`] that holds them so does.
    pub fn apply(&self, rows: &mut Vec<Row>) {
        let (Self::Keep(row) | Self::Forget(row)) = self;
        let place = rows.iter().position(|held| held.at() == row.at());
        match (self, place) {
            (Self::Keep(row), Some(place)) => rows[place] = row.clone(),
            (Self::Keep(row), None) => rows.push(row.clone()),
            (Self::Forget(_), Some(place)) => {
                rows.remove(place);
            }
            (Self::Forget(_), None) => {}
        }
    }
}

/// Where a runner keeps its rows. The transaction is the ledger's own, and
/// [`Ledger::commit`] is all of it: [`take`], [`end`], [`settle`], [`clear`],
/// [`forget_old`] and [`restarted`] each read the rows once and commit once at most. An
/// application calls them one at a time, with the one [`Desk`] of its program,
/// and wraps none in a transaction of its own: what it rolled back afterwards
/// the desk would not know of. Nothing else writes the rows meanwhile, so two
/// starts never take the last of one cap.
pub trait Ledger {
    /// What can go wrong. Then nothing starts.
    type Error;
    /// Every row kept.
    fn rows(&self) -> Result<Vec<Row>, Self::Error>;
    /// Makes `changes`, in their order: all of them or none, and on disk before
    /// it returns. It begins the transaction and commits it. An error means
    /// that they may not be there: whatever they said is tried again.
    fn commit(&mut self, changes: &[Change]) -> Result<(), Self::Error>;
}

/// The rows as one call sees them, with its changes, which are written
/// together at its end.
struct Draft {
    rows: Vec<Row>,
    changes: Vec<Change>,
}

impl Draft {
    fn of<L: Ledger>(ledger: &L) -> Result<Self, L::Error> {
        Ok(Self {
            rows: ledger.rows()?,
            changes: Vec::new(),
        })
    }

    fn find(&self, at: At<'_>) -> Option<&Row> {
        self.rows.iter().find(|row| row.at() == at)
    }

    fn keep(&mut self, row: Row) {
        let change = Change::Keep(row);
        change.apply(&mut self.rows);
        self.changes.push(change);
    }

    /// Forgets the rows that `go`.
    fn forget(&mut self, go: impl Fn(&Row) -> bool) {
        let gone = self.rows.extract_if(.., |row| go(row));
        self.changes.extend(gone.map(Change::Forget));
    }

    /// Forgets the rows that are over and too old to matter.
    fn forget_old(&mut self, now_ms: u64) {
        self.forget(|row| {
            let keep = if row.reserved == 0 { DAY_MS } else { KEEP_MS };
            row.state.is_over() && row.at_ms.saturating_add(keep) < now_ms
        });
    }

    /// Keeps `row`, one more of its asker, when there is a place for it: the
    /// oldest that never started, or that the runner's person cleared once it
    /// was over, gives its own. Its token was spent, so nothing can start by
    /// it. Returns whether there was a place.
    fn add(&mut self, row: &Row) -> bool {
        let mine = || self.rows.iter().filter(|held| held.asker == row.asker);
        if mine().count() >= MAX_ROWS_PER_ASKER {
            let oldest = mine()
                .filter(|row| (row.reserved == 0 || row.cleared) && row.state.is_over())
                .min_by_key(|row| row.at_ms)
                .cloned();
            let Some(oldest) = oldest else {
                return false;
            };
            self.forget(|row| *row == oldest);
        }
        self.keep(row.clone());
        true
    }

    /// Notes an end. An attempt that is over keeps the end it has.
    fn end(&mut self, ending: &Ending) {
        let running = self.find(ending.at()).filter(|row| !row.state.is_over());
        if let Some(row) = running.cloned() {
            self.keep(Row {
                state: ending.state.clone(),
                seq: row.seq.saturating_add(1),
                spent: ending.spent,
                result_sha256: ending.result_sha256.clone(),
                ..row
            });
        }
    }

    /// Notes every end `desk` remembers, and then that of every attempt that has
    /// no hold any more. The desk forgets them once this is committed
    /// ([`Desk::settled`]), and not before.
    fn settle(&mut self, desk: &Desk) {
        for ending in &desk.unsaved {
            self.end(ending);
        }
        self.lose(|row| !desk.holds(row.at()));
    }

    /// Ends each attempt noted as running that is `lost`.
    fn lose(&mut self, lost: impl Fn(&Row) -> bool) {
        let running = self.rows.iter().filter(|row| !row.state.is_over());
        let lost: Vec<Ending> = running.filter(|row| lost(row)).map(Ending::lost).collect();
        for ending in &lost {
            self.end(ending);
        }
    }

    fn commit<L: Ledger>(&self, ledger: &mut L) -> Result<(), L::Error> {
        if self.changes.is_empty() {
            return Ok(());
        }
        ledger.commit(&self.changes)
    }
}

/// The runner, at the moment a message comes.
pub struct Here<'a> {
    /// Its own copy of the household.
    pub household: &'a Household,
    /// Itself.
    pub me: &'a DeviceId,
    /// Its own clocks, which no other device moves: the tokens, the leases
    /// and the caps count by them.
    pub clock: &'a dyn Clock,
    /// Its wall clock corrected by the others' ([`crate::Corrected`]): a
    /// stamp is read by it, and nothing else.
    pub now_ms: u64,
    /// The times.
    pub terms: &'a Terms,
    /// Its settings.
    pub host: &'a dyn Host,
}

impl Here<'_> {
    /// Whether a stamp lies further ahead of this device's time than any
    /// record may.
    fn far_ahead(&self, stamp_ms: u64) -> bool {
        stamp_ms > self.now_ms.saturating_add(MAX_AHEAD_MS)
    }
}

/// The asker's word to stop, as [`take`] leaves it for the hold.
#[derive(Clone, Debug, Default)]
struct StopWord(Arc<AtomicBool>);

impl PartialEq for StopWord {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for StopWord {}

/// A token a runner gave out.
#[derive(Clone, Debug)]
struct Token {
    asker: DeviceId,
    run: RunId,
    attempt: u32,
    body_sha256: String,
    token: String,
    times: Times,
    good: Lease,
    /// Its time is over, and no start used it. It is kept to tell so.
    lapsed: bool,
}

/// An attempt that runs here, as long as its [`Hold`] is kept.
#[derive(Clone, Debug)]
struct Held {
    asker: DeviceId,
    run: RunId,
    attempt: u32,
    stop: Weak<AtomicBool>,
}

impl Held {
    fn at(&self) -> At<'_> {
        (&self.asker, &self.run, self.attempt)
    }

    fn is_alive(&self) -> bool {
        self.stop.strong_count() > 0
    }
}

/// An end that is not known to be on disk yet.
#[derive(Clone, Debug)]
struct Ending {
    asker: DeviceId,
    run: RunId,
    attempt: u32,
    state: RunState,
    spent: Option<u64>,
    result_sha256: Option<String>,
}

impl Ending {
    fn at(&self) -> At<'_> {
        (&self.asker, &self.run, self.attempt)
    }

    /// The end of an attempt that nobody noted.
    fn lost(row: &Row) -> Self {
        Self {
            asker: row.asker.clone(),
            run: row.run.clone(),
            attempt: row.attempt,
            state: RunState::Stopped(Stop::Restarted),
            spent: None,
            result_sha256: None,
        }
    }
}

/// What a runner keeps in memory only: the tokens it gave out, the attempts
/// that run here, the ends it could not write yet, and when it last heard
/// from each device. One for each run of the program, made new when it
/// starts: a token given out before is then worth nothing.
#[derive(Debug, Default)]
pub struct Desk {
    tokens: Vec<Token>,
    held: Vec<Held>,
    unsaved: Vec<Ending>,
    heard: BTreeMap<DeviceId, u64>,
}

impl Desk {
    /// Looks at the clocks and lets go of what is no longer good. Call it
    /// every few seconds.
    pub fn tick(&mut self, clock: &dyn Clock) {
        for token in &mut self.tokens {
            token.lapsed = !token.good.still_mine(clock);
        }
        self.held.retain(Held::is_alive);
    }

    /// A contact with another device, when `record` is one: a message to this
    /// device, signed with the other's own record key, stamped at most
    /// [`MAX_AHEAD_MS`] from now, and later than the last one counted, so a
    /// message sent again is none. Whoever only knows the secret of a link
    /// makes none.
    pub fn contact(&mut self, here: &Here<'_>, record: &Record) -> Option<Contact> {
        let made = Moment::of(here.clock);
        let record = open(here.household, record)?;
        let (from, to) = match &record.key {
            Key::Near { from, to }
            | Key::Ask {
                asker: from,
                runner: to,
                ..
            }
            | Key::Ran {
                runner: from,
                asker: to,
                ..
            } => (from, to),
            _ => return None,
        };
        let stamp_ms = record.at.wall_ms;
        let counts = to == here.me
            && from != here.me
            && here.household.is_member(from)
            && here.now_ms.abs_diff(stamp_ms) <= MAX_AHEAD_MS
            && self.heard.get(from).is_none_or(|last| *last < stamp_ms);
        if !counts {
            return None;
        }
        self.heard.insert(from.clone(), stamp_ms);
        Some(Contact {
            device: from.clone(),
            made,
        })
    }

    /// Tells the holds of `run` up to `attempt` to stop.
    fn stop(&self, (asker, run, attempt): At<'_>) {
        self.held
            .iter()
            .filter(|held| held.asker == *asker && held.run == *run && held.attempt <= attempt)
            .filter_map(|held| held.stop.upgrade())
            .for_each(|stop| stop.store(true, Ordering::Release));
    }

    /// Tells every attempt that runs here to stop. It waits for no hold, so a
    /// step that hangs keeps no other from hearing it. An application cuts the
    /// steps after it.
    pub fn stop_all(&self) {
        for stop in self.held.iter().filter_map(|held| held.stop.upgrade()) {
            stop.store(true, Ordering::Release);
        }
    }

    /// Whether that attempt runs here and was told to stop. It waits for no hold.
    pub fn told_to_stop(&self, asker: &DeviceId, run: &RunId, attempt: u32) -> bool {
        self.held
            .iter()
            .filter(|held| held.at() == (asker, run, attempt))
            .filter_map(|held| held.stop.upgrade())
            .any(|stop| stop.load(Ordering::Acquire))
    }

    /// The tokens of `run` up to `attempt` are good no more.
    fn spend(&mut self, (asker, run, attempt): At<'_>) {
        self.tokens
            .retain(|token| token.asker != *asker || token.run != *run || token.attempt > attempt);
    }

    /// The token of an attempt that no start used, good or not. While there is
    /// one, the attempt never started.
    fn unused(&self, (asker, run, attempt): At<'_>) -> Option<&Token> {
        self.tokens
            .iter()
            .find(|token| token.asker == *asker && token.run == *run && token.attempt == attempt)
    }

    /// The token of an attempt, while it is good.
    fn token(&self, at: At<'_>) -> Option<&Token> {
        self.unused(at).filter(|token| !token.lapsed)
    }

    /// A token for an attempt that has none. None when the system gives no
    /// random numbers.
    fn give(
        &mut self,
        now: &Moment,
        at: At<'_>,
        body_sha256: String,
        terms: &Terms,
    ) -> Option<Ready> {
        let token = hushall_auth::b64(&hushall_auth::random_bytes::<16>().ok()?);
        let (asker, run, attempt) = at;
        while self.tokens.iter().filter(|t| t.asker == *asker).count() >= MAX_TOKENS_PER_ASKER {
            let oldest = self.tokens.iter().position(|t| t.asker == *asker)?;
            self.tokens.remove(oldest);
        }
        let times = terms.times();
        self.tokens.push(Token {
            asker: asker.clone(),
            run: run.clone(),
            attempt,
            body_sha256,
            token: token.clone(),
            times,
            good: Lease::start(now, terms.fresh_for),
            lapsed: false,
        });
        Some(Ready {
            v: PROTOCOL,
            attempt,
            token,
            times,
        })
    }

    /// The attempts that run here: the application keeps their [`Hold`]s, and
    /// has not said how they ended.
    fn live(&self) -> impl Iterator<Item = &Held> {
        let ended = |held: &Held| self.unsaved.iter().any(|ending| ending.at() == held.at());
        self.held
            .iter()
            .filter(move |held| held.is_alive() && !ended(held))
    }

    fn holds(&self, at: At<'_>) -> bool {
        self.live().any(|held| held.at() == at)
    }

    /// The ends it remembered are on disk now. Their attempts run here no more.
    fn settled(&mut self) {
        for ending in std::mem::take(&mut self.unsaved) {
            self.held.retain(|held| held.at() != ending.at());
        }
    }
}

/// Another device's own signed word to this one ([`Desk::contact`]), and when
/// it came. It has no copy, and one that is kept grows old: a hold counts from
/// when the word came, not from when the contact is passed on.
#[derive(Debug, PartialEq, Eq)]
pub struct Contact {
    device: DeviceId,
    made: Moment,
}

impl Contact {
    /// The device.
    pub fn device(&self) -> &DeviceId {
        &self.device
    }
}

/// One attempt: its asker, its run and its number.
type At<'a> = (&'a DeviceId, &'a RunId, u32);

/// An attempt the runner took.
#[derive(Debug, PartialEq, Eq)]
pub struct Started {
    /// Its row, kept already.
    pub row: Row,
    /// What was asked.
    pub start: Start,
    /// What the runner works under, from the moment it took the start. The
    /// attempt counts as running here for as long as the application keeps
    /// it, so it drops it only after the last step.
    pub hold: Hold,
}

/// What a runner does about an ask.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Say that a start may come, with this token.
    Ready(Ready),
    /// Start this attempt, now, and say it runs.
    Start(Box<Started>),
    /// Start nothing, and say where this attempt is: a refusal, or what is
    /// known of it already.
    Tell(Row),
    /// Stop this attempt, which runs here, and say where it is. Its hold
    /// knows already: this is for a step that can be cut short.
    Stop(Row),
    /// Say where this attempt is, which is done, and give the text of its result
    /// beside that. An application that has the text no more says so
    /// ([`Ran::result_gone`]).
    Give(Row),
    /// The asker knows how this attempt ended, and has its result: say so, and
    /// let the text of it go. It is on disk already ([`Row::heard`]).
    Heard(Row),
    /// Refuse the call with no reason: the ask is not the caller's word to
    /// this computer, or nothing can be said that the asker could rely on.
    Silent,
}

/// The hash that binds a text to a message: SHA-256, in hex.
pub fn body_hash(text: &[u8]) -> String {
    hushall_auth::sha256(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A message as its writer's proven word in `household`, under a key that
/// writer may write. The one door for a message: nothing else reads one.
fn open(household: &Household, record: &Record) -> Option<Record> {
    let trust = household.trust();
    let root = trust.root.as_ref()?;
    if !record.key.is_message()
        || !record.key.writable(&record.at.by, root.first())
        || record.value.to_string().len() > MAX_VALUE_BYTES
    {
        return None;
    }
    let proven = Proven::check(trust.label, root.id(), record.clone()).ok()?;
    Some(proven.into_record())
}

/// What the runner decided: the answer, and the row to keep before it is
/// given.
enum Decision {
    /// Give a token for the text of this hash.
    Give(String),
    /// Take this start, and keep this row first.
    Take(Start, Row),
    /// Answer this, and keep nothing.
    Say(Answer),
    /// Answer this, and keep this row first.
    Note(Answer, Row),
    /// Answer this, and keep this row first, which there is already: without
    /// it there is no answer.
    Mark(Answer, Row),
}

/// An ask that is its caller's word to this computer.
struct Asking<'a> {
    at: At<'a>,
    record: &'a Record,
    /// None when it does not read.
    ask: Option<Ask>,
    body: &'a [u8],
    /// A token was given for this attempt and no start used it: so it never
    /// started.
    unused: bool,
}

impl Asking<'_> {
    /// The row of this attempt, not started.
    fn row(&self, state: RunState, at_ms: u64) -> Row {
        let (asker, run, attempt) = self.at;
        Row {
            asker: asker.clone(),
            run: run.clone(),
            attempt,
            body_sha256: None,
            state,
            seq: 1,
            reserved: 0,
            spent: None,
            end_ms: 0,
            result_sha256: None,
            at_ms,
            cleared: false,
            read_ms: 0,
            heard: false,
        }
    }

    /// What the runner does about it, given every row it keeps. It changes
    /// nothing.
    ///
    /// What is known already is answered first, before any reason to refuse:
    /// a signed refusal says the attempt never runs, so none is ever given
    /// for one that does. Of an attempt it knows nothing of, it says that it
    /// never started only when its token was never used: a row may be gone.
    fn decide(&self, desk: &Desk, here: &Here<'_>, now: &Moment, rows: &[Row]) -> Decision {
        let (asker, run, attempt) = self.at;
        let mine = || rows.iter().filter(|row| row.is(asker, run));
        let known = mine().find(|row| row.attempt == attempt);
        let running = mine().find(|row| !row.state.is_over());
        let latest = mine().map(|row| row.attempt).max().unwrap_or(0);
        let far = here.far_ahead(self.record.at.wall_ms);
        // An attempt of the run goes on here, and no row says so: the rows were
        // lost under it. Any word about the run could let another one start.
        let unknown = |held: &Held| {
            let row = rows.iter().find(|row| row.at() == held.at());
            row.is_none_or(|row| row.state.is_over())
        };
        if desk
            .live()
            .any(|held| held.asker == *asker && held.run == *run && unknown(held))
        {
            return Decision::Say(Answer::Silent);
        }
        let tell = |row: &Row| Decision::Say(Answer::Tell(row.clone()));
        let refused = |why| self.row(RunState::Refused(why), now.wall_ms);
        let gone = || self.row(RunState::NotKnown, now.wall_ms);
        let never = |why| if self.unused { refused(why) } else { gone() };
        let note = |row: Row| Decision::Note(Answer::Tell(row.clone()), row);

        let hash = match &self.ask {
            Some(Ask::Stop { .. }) => {
                // What runs, or was never started, is stopped by this. Any other
                // may have ended before.
                let cancelled = self.row(RunState::Stopped(Stop::Cancelled), now.wall_ms);
                return match (running, known) {
                    // The attempt it names, or an earlier one of the run.
                    (Some(running), _) if running.attempt <= attempt => {
                        let answer = Answer::Stop(running.clone());
                        if known.is_none() && !far {
                            Decision::Note(answer, cancelled)
                        } else {
                            Decision::Say(answer)
                        }
                    }
                    (_, Some(known)) => tell(known),
                    _ if attempt < latest || far => Decision::Say(Answer::Silent),
                    // Before its start: the start then finds this row.
                    _ if self.unused => note(cancelled),
                    _ => note(gone()),
                };
            }
            Some(ask @ (Ask::Read { .. } | Ask::Got { .. })) => {
                return match known {
                    _ if far => Decision::Say(Answer::Silent),
                    Some(known) => self.once(here, ask, known),
                    // Its start may still come.
                    None if desk.token(self.at).is_some() => Decision::Say(Answer::Silent),
                    // It did not start, and cannot any more.
                    None if self.unused => note(refused(RunRefused::Stale)),
                    None => Decision::Say(Answer::Tell(gone())),
                };
            }
            Some(Ask::Prepare { body_sha256, .. }) => Some(body_sha256),
            Some(Ask::Start(start)) => Some(&start.body_sha256),
            None => None,
        };
        if far {
            return Decision::Say(Answer::Silent);
        }
        if let Some(known) = known {
            let same = known.body_sha256.is_none() || known.body_sha256.as_ref() == hash;
            return if same {
                tell(known)
            } else {
                Decision::Say(Answer::Silent)
            };
        }
        if let Some(running) = running {
            return tell(running);
        }
        if attempt < latest {
            // It never will start: a later one was decided.
            return Decision::Say(Answer::Tell(gone()));
        }
        match &self.ask {
            Some(Ask::Prepare { v, body_sha256, .. }) if *v == PROTOCOL => {
                self.prepare(desk, here, now, body_sha256)
            }
            Some(Ask::Start(start)) => match self.checked(desk, here, now, start, rows) {
                Ok(reserved) => {
                    let row = Row {
                        body_sha256: Some(start.body_sha256.clone()),
                        reserved,
                        end_ms: start.limits.end_ms.min(start.times.run_end_ms),
                        ..self.row(RunState::Running, now.wall_ms)
                    };
                    Decision::Take(start.clone(), row)
                }
                Err(why) => note(never(why)),
            },
            // A question for a token this build cannot read: no start was
            // signed yet.
            _ if self.record.value["op"] == "prepare" => note(refused(RunRefused::BadRequest)),
            _ => note(never(RunRefused::BadRequest)),
        }
    }

    /// About a read, or a word that the end was heard, of the attempt `known`.
    /// Each is good once: whoever caught it and sends it again gets no answer.
    /// So its stamp is within [`MAX_AHEAD_MS`] of the time here and later than
    /// the last one, and is kept before the answer is given.
    fn once(&self, here: &Here<'_>, ask: &Ask, known: &Row) -> Decision {
        let stamp_ms = self.record.at.wall_ms;
        if here.now_ms.abs_diff(stamp_ms) > MAX_AHEAD_MS || stamp_ms <= known.read_ms {
            return Decision::Say(Answer::Silent);
        }
        let mut row = Row {
            read_ms: stamp_ms,
            ..known.clone()
        };
        let answer = match ask {
            Ask::Got { .. } if !row.state.is_over() => return Decision::Say(Answer::Silent),
            Ask::Got { .. } => {
                row.heard = true;
                Answer::Heard(row.clone())
            }
            Ask::Read { result: true, .. }
                if row.state == RunState::Done && row.result_sha256.is_some() && !row.heard =>
            {
                Answer::Give(row.clone())
            }
            _ => Answer::Tell(row.clone()),
        };
        Decision::Mark(answer, row)
    }

    /// About a question for a token of an attempt nothing is known of. An
    /// attempt gets one token. The question again gets the same one while it
    /// is good, so nobody who sends it again pushes out an honest start.
    fn prepare(&self, desk: &Desk, here: &Here<'_>, now: &Moment, body_sha256: &str) -> Decision {
        let refused = |why| {
            let row = self.row(RunState::Refused(why), now.wall_ms);
            Decision::Note(Answer::Tell(row.clone()), row)
        };
        if now.continuous.is_none() {
            return refused(RunRefused::NoClock);
        }
        match desk.unused(self.at) {
            Some(token) if token.lapsed => refused(RunRefused::Stale),
            Some(token) if token.body_sha256 != body_sha256 => Decision::Say(Answer::Silent),
            Some(token) => Decision::Say(Answer::Ready(Ready {
                v: PROTOCOL,
                attempt: token.attempt,
                token: token.token.clone(),
                times: token.times,
            })),
            // Signed long ago, and sent by whoever kept it.
            None if self.record.at.wall_ms.saturating_add(MAX_AHEAD_MS) < here.now_ms => {
                Decision::Say(Answer::Silent)
            }
            None => Decision::Give(body_sha256.to_owned()),
        }
    }

    /// Every reason to refuse a start of a device that belongs, in order, and the
    /// money to set aside when there is none.
    fn checked(
        &self,
        desk: &Desk,
        here: &Here<'_>,
        now: &Moment,
        start: &Start,
        rows: &[Row],
    ) -> Result<u64, RunRefused> {
        let (asker, body) = (self.at.0, self.body);
        let household = here.household;
        if now.continuous.is_none() {
            return Err(RunRefused::NoClock);
        }
        if body.len() > MAX_BODY_BYTES {
            return Err(RunRefused::TooLarge);
        }
        let sized = !start.kind.is_empty()
            && start.kind.chars().count() <= MAX_KIND_CHARS
            && start.limits.end_ms > 0
            && start.limits.micro_usd >= MIN_RUN_MICRO_USD;
        if start.v != PROTOCOL || !sized || body_hash(body) != start.body_sha256 {
            return Err(RunRefused::BadRequest);
        }
        let token = desk
            .token(self.at)
            .filter(|token| token.token == start.token && token.body_sha256 == start.body_sha256)
            .ok_or(RunRefused::Stale)?;
        if token.times != start.times {
            return Err(RunRefused::BadRequest);
        }
        if !household.granted(here.me, asker) {
            return Err(RunRefused::NotAllowed);
        }
        if !household.sends_for(&start.thing, asker, here.me) {
            return Err(RunRefused::NotSent);
        }
        match here.host.keys(&start.thing) {
            Keys::Here => {}
            Keys::Ended => return Err(RunRefused::KeysEnded),
            Keys::NotHere => return Err(RunRefused::KeysNotHere),
        }
        match here.host.agent() {
            Agent::Ready => {}
            Agent::Off => return Err(RunRefused::Off),
            Agent::NoModel => return Err(RunRefused::NoModel),
            Agent::Proxy => return Err(RunRefused::Proxy),
        }
        let used = today(rows, asker, now.wall_ms);
        let left = here.host.day_limit(asker).saturating_sub(used.money());
        let reserve = start.limits.micro_usd.min(MAX_RUN_MICRO_USD).min(left);
        if reserve < MIN_RUN_MICRO_USD || used.starts >= MAX_STARTS_PER_DAY {
            return Err(RunRefused::CapReached);
        }
        // What runs here counts, too, when its row was lost.
        let running: BTreeSet<At<'_>> = rows
            .iter()
            .filter(|row| !row.state.is_over())
            .map(Row::at)
            .chain(desk.live().map(Held::at))
            .collect();
        if running.iter().filter(|(by, ..)| *by == asker).count() >= MAX_RUNNING_PER_ASKER
            || running.len() >= MAX_RUNNING
        {
            return Err(RunRefused::Busy);
        }
        Ok(reserve)
    }
}

/// Answers `record`, an ask that came with `body` over the link bound to the
/// member `from`: every check of the runner, with the row it decided kept
/// before the answer is given. Rows too old to matter go first.
pub fn take<L: Ledger>(
    ledger: &mut L,
    desk: &mut Desk,
    here: &Here<'_>,
    from: &DeviceId,
    record: &Record,
    body: &[u8],
) -> Result<Answer, L::Error> {
    // The one reading of the clocks: whatever happens before the first step,
    // the attempt's time counts from here.
    let now = Moment::of(here.clock);
    desk.tick(&now);
    // Whose word it is, over whose link, and to whom.
    let Some(record) = open(here.household, record) else {
        return Ok(Answer::Silent);
    };
    let Key::Ask { asker, runner, run } = &record.key else {
        return Ok(Answer::Silent);
    };
    // A device this copy does not know yet, or no more, is told nothing: a
    // word that it is over would not be true once this copy hears more.
    let stands = here.household.is_member(asker) && here.household.is_member(here.me);
    let attempt = record.value["attempt"]
        .as_u64()
        .and_then(|attempt| u32::try_from(attempt).ok())
        .filter(|attempt| *attempt > 0);
    let Some(attempt) =
        attempt.filter(|_| stands && asker == from && runner == here.me && asker != here.me)
    else {
        return Ok(Answer::Silent);
    };
    let at = (asker, run, attempt);
    let asking = Asking {
        at,
        record: &record,
        ask: serde_json::from_value(record.value.clone()).ok(),
        body,
        unused: desk.unused(at).is_some(),
    };
    // A stop counts at once, for the hold and for a start on its way,
    // whatever the disk does next.
    if matches!(asking.ask, Some(Ask::Stop { .. })) {
        desk.stop(at);
        desk.spend(at);
    }
    let mut draft = Draft::of(ledger)?;
    draft.settle(desk);
    draft.forget_old(now.wall_ms);
    let decision = asking.decide(desk, here, &now, &draft.rows);
    let room = match &decision {
        Decision::Note(_, row) | Decision::Take(_, row) => draft.add(row),
        // In its own place: a new row could push out another.
        Decision::Mark(_, row) => {
            draft.keep(row.clone());
            true
        }
        Decision::Give(_) | Decision::Say(_) => false,
    };
    // Nothing is given, started or said before this is on disk, and the desk
    // forgets nothing.
    draft.commit(ledger)?;
    desk.settled();
    let answer = match decision {
        // Without a place for a note the word still holds: its token goes.
        Decision::Say(answer) | Decision::Note(answer, _) | Decision::Mark(answer, _) => answer,
        Decision::Give(body_sha256) => {
            let ready = desk.give(&now, at, body_sha256, here.terms);
            return Ok(ready.map_or(Answer::Silent, Answer::Ready));
        }
        Decision::Take(start, row) if room => {
            let hold = Hold::start(&now, here, &row, start.thing.clone());
            desk.held.push(Held {
                asker: asker.clone(),
                run: run.clone(),
                attempt,
                stop: Arc::downgrade(&hold.stop_word.0),
            });
            Answer::Start(Box::new(Started { row, start, hold }))
        }
        Decision::Take(..) => {
            Answer::Tell(asking.row(RunState::Refused(RunRefused::CapReached), now.wall_ms))
        }
    };
    // One start for each token; and none is good once this attempt is said to
    // be over, or never to start.
    let decided = match &answer {
        Answer::Start(_) => true,
        Answer::Tell(row) => row.attempt == attempt && row.state.is_over(),
        // Over long ago, and so its token is.
        Answer::Give(_) | Answer::Heard(_) => false,
        Answer::Ready(_) | Answer::Stop(_) | Answer::Silent => false,
    };
    if decided {
        desk.spend(at);
    }
    Ok(answer)
}

/// Notes that an attempt is over as `state`, having cost `spent` (None when
/// that is not known: then all that was set aside counts). Call it after the
/// attempt's last step and before anyone is told. An attempt that is over
/// already keeps the end it has. Returns its row.
///
/// The end is remembered until its commit succeeded: when that fails, [`settle`]
/// and every ask try it again. So the end that is kept is the true one, with
/// the true cost.
pub fn end<L: Ledger>(
    ledger: &mut L,
    desk: &mut Desk,
    (asker, run, attempt): (&DeviceId, &RunId, u32),
    state: RunState,
    spent: Option<u64>,
    result_sha256: Option<String>,
) -> Result<Option<Row>, L::Error> {
    let at = (asker, run, attempt);
    // The first end counts, on disk or not.
    if state.is_over() && !desk.unsaved.iter().any(|ending| ending.at() == at) {
        desk.unsaved.push(Ending {
            asker: asker.clone(),
            run: run.clone(),
            attempt,
            state: state.cut(),
            spent,
            result_sha256,
        });
    }
    let mut draft = Draft::of(ledger)?;
    draft.settle(desk);
    draft.commit(ledger)?;
    desk.settled();
    Ok(draft.find(at).cloned())
}

/// Tries again to keep the ends that could not be kept, and ends every attempt
/// whose [`Hold`] the application let go of without an [`end`]: nothing runs
/// there. Call it every few seconds.
///
/// So an application calls [`end`] first and lets go of the hold after it. The
/// other way round, the attempt may be noted as [`Stop::Restarted`], with all
/// that was set aside for it as its cost.
pub fn settle<L: Ledger>(ledger: &mut L, desk: &mut Desk) -> Result<(), L::Error> {
    let mut draft = Draft::of(ledger)?;
    draft.settle(desk);
    draft.commit(ledger)?;
    desk.settled();
    Ok(())
}

/// The runner's program started: nothing it kept as running runs any more,
/// and none is taken up again. Call it before the first ask is taken, with a
/// new [`Desk`] from then on. A new desk knows no hold given out before, so an
/// application makes one only when no such hold is left.
pub fn restarted<L: Ledger>(ledger: &mut L) -> Result<(), L::Error> {
    let mut draft = Draft::of(ledger)?;
    draft.lose(|_| true);
    draft.commit(ledger)
}

/// Forgets the rows too old to matter, as every ask does. Call it when the
/// program starts and now and then, so that they also go when nobody asks any
/// more.
pub fn forget_old<L: Ledger>(ledger: &mut L, clock: &dyn Clock) -> Result<(), L::Error> {
    let mut draft = Draft::of(ledger)?;
    draft.forget_old(clock.wall_ms());
    draft.commit(ledger)
}

/// The runner's person lets `asker` start afresh: what it spent and started
/// here counts toward its caps no more, though a clock since set back dated
/// it ahead, and its rows make room for others. What still runs is told to
/// stop, and keeps its place until it has. Returns how many still
/// run. Only the runner's own person may ask for this, never a message.
pub fn clear<L: Ledger>(
    ledger: &mut L,
    desk: &mut Desk,
    clock: &dyn Clock,
    asker: &DeviceId,
) -> Result<usize, L::Error> {
    let now_ms = clock.wall_ms();
    let mut draft = Draft::of(ledger)?;
    draft.settle(desk);
    let mine: Vec<Row> = draft
        .rows
        .iter()
        .filter(|row| row.asker == *asker)
        .cloned()
        .collect();
    for row in mine {
        draft.keep(Row {
            cleared: true,
            at_ms: row.at_ms.min(now_ms),
            ..row
        });
    }
    draft.commit(ledger)?;
    desk.settled();
    // What still runs has a hold, whether or not it still has a row.
    let live = desk.live().filter(|held| held.asker == *asker);
    let running: Vec<_> = live.filter_map(|held| held.stop.upgrade()).collect();
    for stop in &running {
        stop.store(true, Ordering::Release);
    }
    Ok(running.len())
}

/// A runner's hold on one attempt it runs for another device: the two leases
/// of the module's notes. Work a device does for itself has none. It has no
/// copy, so a stop reaches all there is of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Hold {
    me: DeviceId,
    asker: DeviceId,
    thing: Thing,
    alone: Lease,
    end: Lease,
    stop_word: StopWord,
    stopped: Option<Stop>,
}

impl Hold {
    /// The hold of the attempt `row`, on `thing`, from `now`, when it was
    /// taken. The start itself was a contact.
    fn start(now: &Moment, here: &Here<'_>, row: &Row, thing: Thing) -> Self {
        Self {
            me: here.me.clone(),
            asker: row.asker.clone(),
            thing,
            alone: Lease::start(now, here.terms.alone_after),
            end: Lease::start(now, Duration::from_millis(row.end_ms)),
            stop_word: StopWord::default(),
            stopped: None,
        }
    }

    /// A contact with another device. It counts when that device belongs now,
    /// and revives nothing that ended. The time alone counts from when the
    /// contact was made: one passed on late, or again, gives no more than
    /// that. Returns whether it counted. `clock` is the runner's own, never a
    /// corrected one, and the same one the contact was made by.
    pub fn heard(&mut self, clock: &dyn Clock, household: &Household, contact: &Contact) -> bool {
        self.stopped.is_none()
            && contact.device != self.me
            && household.is_member(&contact.device)
            && self.alone.renew_from(clock, &contact.made)
    }

    /// Whether the runner may take its next step: asked before every one,
    /// with its own copy of the household as it is then. It renews nothing.
    /// Once it says stop, it says the same for good.
    pub fn check(&mut self, clock: &dyn Clock, household: &Household) -> Result<(), Stop> {
        if self.stopped.is_none() {
            self.stopped = self.why_stop(clock, household);
        }
        self.stopped.map_or(Ok(()), Err)
    }

    /// [`Hold::check`] while the runner cannot read its copy of the household:
    /// the word to stop and both leases count all the same. That it says nothing
    /// against a step allows none.
    pub fn check_unread(&mut self, clock: &dyn Clock) -> Result<(), Stop> {
        if self.stopped.is_none() {
            self.stopped = self.why_over(clock);
        }
        self.stopped.map_or(Ok(()), Err)
    }

    /// Its end, for a look at the clock that cannot wait for a step that has the
    /// hold. Nothing renews it.
    pub fn end(&self) -> Lease {
        self.end.clone()
    }

    fn why_stop(&mut self, clock: &dyn Clock, household: &Household) -> Option<Stop> {
        self.why_over(clock).or_else(|| {
            if !household.granted(&self.me, &self.asker) {
                Some(Stop::NotAllowed)
            } else if !household.sends_for(&self.thing, &self.asker, &self.me) {
                Some(Stop::NotSent)
            } else {
                None
            }
        })
    }

    /// Why it stops whatever the household says.
    fn why_over(&mut self, clock: &dyn Clock) -> Option<Stop> {
        let ended = |lease: &mut Lease| match lease.check(clock) {
            LeaseState::Held { .. } => None,
            LeaseState::Ended(ended) => Some(ended),
        };
        if self.stop_word.0.load(Ordering::Acquire) {
            return Some(Stop::Cancelled);
        }
        match (ended(&mut self.alone), ended(&mut self.end)) {
            (Some(Ended::Slept), _) => Some(Stop::Slept),
            (Some(Ended::Expired), _) => Some(Stop::Alone),
            // Sleep on the way counts, but is not why the time is out.
            (None, Some(_)) => Some(Stop::OutOfTime),
            (None, None) => None,
        }
    }

    /// Does `act`, which others see, only if the hold still holds right now:
    /// the way to send, write or pay anything in a step. [`Hold::check`] before
    /// the step is not enough, since the lid may have closed in between. What
    /// is left is the moment between this look and the act itself: a computer
    /// that falls asleep right there does the one act after it wakes. An
    /// application cancels its open calls on waking, which makes that rare.
    pub fn act<T>(
        &mut self,
        clock: &dyn Clock,
        household: &Household,
        act: impl FnOnce() -> T,
    ) -> Result<T, Stop> {
        self.check(clock, household).map(|()| act())
    }

    /// Stops it for a reason of the application's, such as the person's
    /// word, unless it stopped already.
    pub fn stop(&mut self, why: Stop) {
        self.stopped.get_or_insert(why);
    }
}

/// A runner's answer to an [`Ask::Prepare`], as the asker may act on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The start may be signed.
    Ready(Prepared),
    /// It may not: this is where the attempt is.
    Told(Ran),
}

/// The word of a runner that an attempt may start: what its start is made
/// from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    runner: DeviceId,
    run: RunId,
    ready: Ready,
}

impl Prepared {
    /// The start to sign, with the runner's token and times.
    pub fn start(&self, thing: Thing, kind: String, body_sha256: String, limits: Limits) -> Start {
        Start {
            v: self.ready.v,
            attempt: self.ready.attempt,
            thing,
            kind,
            body_sha256,
            limits,
            token: self.ready.token.clone(),
            times: self.ready.times,
        }
    }
}

/// Reads `record`, the answer of `runner` to the asker `me` about the attempt
/// `attempt` of `run`. None when it is not that computer's signed word, is of
/// another protocol, or names times longer than any build's ([`MAX_FRESH_FOR`],
/// [`MAX_RUN_END`], [`MAX_LONGEST_STEP`]). Until a start is signed nothing can run, so the asker
/// may then ask another computer at once.
pub fn heard(
    household: &Household,
    me: &DeviceId,
    (runner, run, attempt): (&DeviceId, &RunId, u32),
    record: &Record,
) -> Option<Heard> {
    let value = word_of(household, me, runner, run, record)?;
    if let Ok(ready) = serde_json::from_value::<Ready>(value.clone()) {
        let Times {
            fresh_ms,
            run_end_ms,
            longest_step_ms,
        } = ready.times;
        let bounded = fresh_ms <= millis(MAX_FRESH_FOR)
            && run_end_ms <= millis(MAX_RUN_END)
            && longest_step_ms <= millis(MAX_LONGEST_STEP);
        return (ready.v == PROTOCOL && ready.attempt == attempt && bounded).then(|| {
            Heard::Ready(Prepared {
                runner: runner.clone(),
                run: run.clone(),
                ready,
            })
        });
    }
    let ran = serde_json::from_value::<Ran>(value).ok()?;
    (ran.attempt == attempt).then_some(Heard::Told(ran))
}

/// What `runner`, which still belongs, says to `me` about `run`.
fn word_of(
    household: &Household,
    me: &DeviceId,
    runner: &DeviceId,
    run: &RunId,
    record: &Record,
) -> Option<serde_json::Value> {
    let record = open(household, record)?;
    let mine = matches!(&record.key, Key::Ran { runner: by, asker, run: of }
        if by == runner && asker == me && of == run);
    (mine && household.is_member(runner)).then_some(record.value)
}

/// The signed word of `runner` to `me` about the attempt `attempt` of `run`,
/// however late it comes. None when `record` is no such word.
pub fn word_on(
    household: &Household,
    me: &DeviceId,
    (runner, run, attempt): (&DeviceId, &RunId, u32),
    record: &Record,
) -> Option<Ran> {
    let value = word_of(household, me, runner, run, record)?;
    let ran: Ran = serde_json::from_value(value).ok()?;
    (ran.attempt == attempt).then_some(ran)
}

/// What an answer to a read for a result brings ([`result_word`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResultWord<'a> {
    /// The text the runner signed the hash of.
    Text(&'a str),
    /// The runner's signed word that it has the text no more.
    Gone,
    /// The runner's word, with no text or another one than it signed.
    Bad,
}

/// Without the text.
impl std::fmt::Debug for ResultWord<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "Text(..)",
            Self::Gone => "Gone",
            Self::Bad => "Bad",
        })
    }
}

/// Reads `record` and the `text` that came beside it: the answer of a runner
/// to a read for the result of an attempt that is done, as it `said` before.
/// None when `record` is not that computer's word on the attempt.
pub fn result_word<'a>(
    household: &Household,
    me: &DeviceId,
    at: (&DeviceId, &RunId, u32),
    said: &Ran,
    record: &Record,
    text: Option<&'a [u8]>,
) -> Option<ResultWord<'a>> {
    let ran = word_on(household, me, at, record)?;
    if ran.state == RunState::NotKnown {
        return Some(ResultWord::Gone);
    }
    let same = ran.state == RunState::Done
        && said.state == RunState::Done
        && ran.result_sha256.is_some()
        && ran.result_sha256 == said.result_sha256;
    if !same {
        return Some(ResultWord::Bad);
    }
    let text = match text {
        None if ran.result_gone => return Some(ResultWord::Gone),
        None => return Some(ResultWord::Bad),
        Some(text) => text,
    };
    let whole = text.len() <= MAX_RESULT_BYTES
        && Some(body_hash(text).as_str()) == said.result_sha256.as_deref();
    let text = whole.then(|| std::str::from_utf8(text).ok()).flatten();
    Some(text.map_or(ResultWord::Bad, ResultWord::Text))
}

/// An attempt as the device that asked for it follows it.
#[derive(Clone, Debug)]
pub struct Asked {
    runner: DeviceId,
    run: RunId,
    attempt: u32,
    /// The signed start, while it may still be sent.
    start: Option<Record>,
    fresh: Duration,
    longest: Duration,
    since: Duration,
    seq: u64,
    state: Option<RunState>,
}

impl Asked {
    /// The attempt whose `start`, made from `prepared`, was signed now. Save
    /// the start before it is sent: a call that failed may have been heard.
    /// None when it is not that start.
    pub fn signed(clock: &dyn Clock, prepared: &Prepared, start: Record) -> Option<Self> {
        let mut asked = Self::restored(clock, &start)?;
        let told: Start = serde_json::from_value(start.value.clone()).ok()?;
        let same = asked.runner == prepared.runner
            && asked.run == prepared.run
            && asked.attempt == prepared.ready.attempt
            && told.token == prepared.ready.token
            && told.times == prepared.ready.times;
        asked.start = Some(start);
        same.then_some(asked)
    }

    /// The attempt of a `start` saved before the asker's program started
    /// again. It counts anew from now, since nobody can tell how long the
    /// program was away, and the start is not sent again. None when it is no
    /// start.
    pub fn restored(clock: &dyn Clock, start: &Record) -> Option<Self> {
        let Key::Ask { runner, run, .. } = &start.key else {
            return None;
        };
        let Ok(Ask::Start(told)) = serde_json::from_value(start.value.clone()) else {
            return None;
        };
        let ms = Duration::from_millis;
        let times = told.times;
        Some(Self {
            runner: runner.clone(),
            run: run.clone(),
            attempt: told.attempt,
            start: None,
            fresh: ms(times.fresh_ms),
            longest: ms(times.fresh_ms)
                .saturating_add(ms(told.limits.end_ms.min(times.run_end_ms)))
                .saturating_add(ms(times.longest_step_ms)),
            since: clock.mono(),
            seq: 0,
            state: None,
        })
    }

    /// The signed start, to send or to send again: only until the runner said
    /// anything of it, and only for as long after it was signed as its token
    /// can be good. None from then on: ask where the attempt is
    /// ([`Ask::Read`]).
    pub fn start(&self, clock: &dyn Clock) -> Option<&Record> {
        let waited = clock.mono().saturating_sub(self.since);
        self.start
            .as_ref()
            .filter(|_| self.state.is_none() && waited < self.fresh)
    }

    /// Takes in what a runner said. It counts when it is the signed word of
    /// the computer this attempt went to, which still belongs, to `me`, of
    /// this very attempt, and later than what was heard before. That the
    /// runner knows nothing of it any more ([`RunState::NotKnown`]) has no
    /// later number: it counts also without one, but only once the longest the
    /// attempt can last has passed ([`Asked::may_start_again`]). Once over,
    /// it stays over. Returns what it said when it counted.
    pub fn take(
        &mut self,
        clock: &dyn Clock,
        household: &Household,
        me: &DeviceId,
        record: &Record,
    ) -> Option<Ran> {
        let value = word_of(household, me, &self.runner, &self.run, record)?;
        let ran: Ran = serde_json::from_value(value).ok()?;
        let forgotten = ran.state == RunState::NotKnown && self.may_start_again(clock).is_ok();
        let counts =
            ran.attempt == self.attempt && (ran.seq > self.seq || forgotten) && !self.is_over();
        if !counts {
            return None;
        }
        self.seq = ran.seq;
        self.state = Some(ran.state.clone());
        Some(ran)
    }

    /// Where the runner last said it is; None before its first word.
    pub fn state(&self) -> Option<&RunState> {
        self.state.as_ref()
    }

    /// Whether the runner said it is over.
    pub fn is_over(&self) -> bool {
        self.state.as_ref().is_some_and(RunState::is_over)
    }

    /// The computer it went to.
    pub fn runner(&self) -> &DeviceId {
        &self.runner
    }

    /// The attempt.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Whether another attempt may start, on any computer: the runner said
    /// this one is over, or the longest it can last has passed on this
    /// device's monotonic clock. Else how long is left at most. Silence
    /// alone never allows one.
    pub fn may_start_again(&self, clock: &dyn Clock) -> Result<(), Duration> {
        let waited = clock.mono().saturating_sub(self.since);
        if self.is_over() || waited >= self.longest {
            Ok(())
        } else {
            Err(self.longest.saturating_sub(waited))
        }
    }
}

#[cfg(test)]
mod tests;

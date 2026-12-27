//! Agent work for another computer: the layer that carries it. What each side
//! decides is hushåll's ([`hushall::remote`]); this one gives it a clock, a
//! file, a listener's messages and an application.
//!
//! - [`Runs`]: the computer that does the work. It takes signed asks
//!   ([`Runs::answer`]), hands work to the application ([`RunHost`]) and stops it
//!   when it must.
//! - [`Asks`]: the computer that asks for it.
//! - [`RunnerClock`]: the clock the first needs, which goes on through sleep.
//!
//! A program makes one of each when it starts and keeps it. Both count time from
//! when their clock was made, so a new one for a call would end no lease and no
//! wait.
//!
//! The text of a request is in memory and on its way over a link: no file, log or
//! error of this layer has it. The application may keep it while the work goes
//! on, and says which works those are ([`scratch`]).
//!
//! The text of a result is kept on disk, by the computer that made it until the
//! one that asked said, signed, that it has it, and then by that one until its
//! person needs it no more. No log or error has it.

use hushall::remote::Agent;
use hushall::run::{RunId, Stop};
use hushall::{Clock, DeviceId, Thing};
use zeroize::Zeroizing;

use crate::sidecar::SidecarError;

mod asker;
mod clock;
mod ledger;
mod result;
mod runner;
pub mod scratch;
#[cfg(test)]
pub(crate) mod test_group;

pub use asker::{AskError, Asks, NewWork, RunView};
pub use clock::RunnerClock;
pub use ledger::ResultState;
pub use result::{FoundText, ResultText};
pub use runner::{Answered, ForOther, OneRun, RunGuard, Runs, TICK_EVERY};

/// The clock a side of a run counts by, one for the whole program.
pub type RunClock = dyn Clock + Send + Sync;

/// What one device may spend here in a day unless this computer's person chose
/// otherwise, in millionths of a US dollar.
pub const DAY_LIMIT_MICRO_USD: u64 = 3_000_000;

/// One attempt a device asked this computer for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunKey {
    pub asker: DeviceId,
    pub run: RunId,
    pub attempt: u32,
}

/// The application that does the work. Every call returns at once: the first two
/// are asked at each start and before each step, and none may call back into
/// [`Runs`] or a [`RunGuard`] while it holds a lock those calls wait for.
pub trait RunHost: Send + Sync {
    /// Whether this computer says to the others that it takes their work.
    fn offers(&self) -> bool;
    /// Whether it can work now. [`Agent::Off`] also stops what runs;
    /// [`Agent::NoModel`] and [`Agent::Proxy`] only refuse new work.
    fn agent(&self) -> Agent;
    /// Starts `work`, whose row is on disk. It ends by [`RunGuard::finish`].
    fn start(&self, work: Work);
    /// Cuts the step that attempt is in and cancels its open calls: it may take
    /// no other one. Said again every few seconds until the attempt's guard is
    /// gone, and possibly of one that just finished.
    fn stop(&self, run: &RunKey);
    /// The device that asked for that attempt knows how it ended and has its
    /// result: nothing more is owed for it. It may come before the application is
    /// done with the attempt, and again.
    fn heard(&self, run: &RunKey);
}

/// Work this computer took from another device.
pub struct Work {
    pub run: RunKey,
    /// The room it belongs to, as [`super::agent_work::room_work`] names it.
    pub thing: Thing,
    /// The asker's word for the kind of work.
    pub kind: String,
    /// What was asked for. It goes into no log and no error.
    pub text: Zeroizing<String>,
    /// All it may spend, in millionths of a US dollar: what was set aside for
    /// it here, which may be less than the asker allowed.
    pub micro_usd: u64,
    /// What it works under. Asked before each step.
    pub guard: RunGuard,
}

/// Without the text.
impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work")
            .field("run", &self.run)
            .field("thing", &self.thing)
            .field("kind", &self.kind)
            .field("micro_usd", &self.micro_usd)
            .finish_non_exhaustive()
    }
}

/// Why a step may not be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoStep {
    /// The attempt is stopped, for good.
    #[error("the run was stopped")]
    Stopped(Stop),
    /// This computer's copy of the household could not be read, so nobody can
    /// tell. The next look may.
    #[error("the household could not be read")]
    Unread,
}

/// Why the runs of others could not be read or kept. Then nothing starts.
#[derive(Debug, thiserror::Error)]
pub enum RunsError {
    /// Another program has the same data folder open for this.
    #[error("another program has the runs of this data folder")]
    InUse,
    #[error(transparent)]
    State(#[from] SidecarError),
    /// The answer could not be signed: this computer is in no group.
    #[error("the answer could not be signed")]
    Unsigned,
    /// The system gave no thread for the timer.
    #[error("the timer of the runs could not start")]
    NoTimer,
}

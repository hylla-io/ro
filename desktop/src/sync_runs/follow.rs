//! Goes after the work this computer asked others for, until each piece is over,
//! its result is here, and the other computer knows that. One thread does it, and
//! nothing else calls [`Asks::poll`]: two at once would sign two messages where
//! only the later one counts. It runs on every system, while ro runs and sync is
//! on, whether or not a window shows the work.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use ro_sync::household::hushall::run::RunId;
use ro_sync::household::runs::{AskError, Asks};

/// How often it asks about a run while the other computer answers.
const EVERY: Duration = Duration::from_secs(5);
/// The same once that one gave no word for [`SILENT`] calls in a row, and how
/// often it looks whether sync is on again.
const SLOW: Duration = Duration::from_secs(60);
const SILENT: u32 = 3;
/// How often what is too old to matter is forgotten.
const FORGET_EVERY: Duration = Duration::from_secs(60 * 60);

/// The work this program asked others for, once it is open.
static ASKS: OnceLock<Asks> = OnceLock::new();
/// The runs to ask about at once; None while there is nothing new.
static NEWS: (Mutex<Option<Vec<RunId>>>, Condvar) = (Mutex::new(None), Condvar::new());

pub(super) fn asks() -> Option<&'static Asks> {
    ASKS.get()
}

/// Opens what this computer asked others for, over `data_dir`, and starts to go
/// after it.
pub(crate) fn start(data_dir: &Path) {
    let asks = match Asks::open(data_dir, super::clock()) {
        Ok(asks) => ASKS.get_or_init(|| asks),
        Err(_) => {
            eprintln!("sync: the work asked of other computers could not be opened");
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name("ro-runs-follow".into())
        .spawn(move || {
            let clock = super::clock();
            let mut pace = Pace::default();
            loop {
                let wait = pace.round(asks, clock.mono(), sync_is_on, || clock.mono());
                for run in news_within(wait) {
                    pace.at_once(&run);
                }
            }
        });
    if spawned.is_err() {
        eprintln!("sync: the work asked of other computers is not followed");
    }
}

fn sync_is_on() -> bool {
    let sidecar = crate::sync_settings::sidecar();
    sidecar.is_some_and(|sidecar| sidecar.enabled().unwrap_or(false))
}

/// Asks about `run` now: it was just asked for, or its person stopped it.
pub(super) fn at_once(run: &RunId) {
    let mut news = NEWS.0.lock().unwrap_or_else(PoisonError::into_inner);
    news.get_or_insert_default().push(run.clone());
    NEWS.1.notify_all();
}

/// Waits for news, for `wait` at most.
fn news_within(wait: Duration) -> Vec<RunId> {
    let news = NEWS.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut news, _) = NEWS
        .1
        .wait_timeout_while(news, wait, |news| news.is_none())
        .unwrap_or_else(PoisonError::into_inner);
    news.take().unwrap_or_default()
}

/// What is followed. Tests have one of their own.
trait Followed {
    fn due(&self) -> Vec<RunId>;
    fn poll(&self, run: &RunId) -> Result<(), AskError>;
    fn forget_old(&self);
}

impl Followed for Asks {
    fn due(&self) -> Vec<RunId> {
        Asks::due(self)
    }
    fn poll(&self, run: &RunId) -> Result<(), AskError> {
        Asks::poll(self, run).map(drop)
    }
    fn forget_old(&self) {
        // A disk that keeps them now lets them go an hour later.
        let _ = Asks::forget_old(self);
    }
}

/// When each run is asked about next.
#[derive(Default)]
struct Pace {
    /// By run, when, and how many calls in a row brought no word.
    runs: BTreeMap<RunId, (Duration, u32)>,
    forget_at: Duration,
}

impl Pace {
    /// Asks about `run` at the next round, and as often as at first.
    fn at_once(&mut self, run: &RunId) {
        self.runs.remove(run);
    }

    /// One call about each run whose time has come, at `now`. Returns how long to
    /// wait for the next round. Without sync nothing is sent.
    fn round(
        &mut self,
        asks: &dyn Followed,
        now: Duration,
        sync_is_on: impl Fn() -> bool,
        after: impl Fn() -> Duration,
    ) -> Duration {
        if now >= self.forget_at {
            asks.forget_old();
            self.forget_at = now + FORGET_EVERY;
        }
        let due = asks.due();
        self.runs.retain(|run, _| due.contains(run));
        for run in &due {
            let (at, silent) = self.runs.get(run).copied().unwrap_or((now, 0));
            if at > now {
                continue;
            }
            // Asked before each call: a call may take a while.
            if !sync_is_on() {
                return SLOW;
            }
            let silent = match asks.poll(run) {
                Ok(()) => 0,
                Err(_) => silent.saturating_add(1),
            };
            let wait = if silent >= SILENT { SLOW } else { EVERY };
            self.runs.insert(run.clone(), (after() + wait, silent));
        }
        // What is settled now keeps nobody awake.
        let due = asks.due();
        self.runs.retain(|run, _| due.contains(run));
        let now = after();
        let next = self.runs.values().map(|(at, _)| *at).min();
        next.unwrap_or(self.forget_at)
            .min(self.forget_at)
            .saturating_sub(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Runs whose computer answers or not, and which are over after so many
    /// answers.
    struct Fake {
        answers: Cell<bool>,
        left: RefCell<BTreeMap<RunId, u32>>,
        calls: RefCell<Vec<RunId>>,
        forgot: Cell<u32>,
    }

    impl Fake {
        fn new(runs: &[(&str, u32)]) -> Self {
            let run = |(id, left): &(&str, u32)| (RunId::new(*id).unwrap(), *left);
            Self {
                answers: Cell::new(true),
                left: RefCell::new(runs.iter().map(run).collect()),
                calls: RefCell::default(),
                forgot: Cell::new(0),
            }
        }
        fn calls(&self) -> usize {
            self.calls.take().len()
        }
    }

    impl Followed for Fake {
        fn due(&self) -> Vec<RunId> {
            self.left.borrow().keys().cloned().collect()
        }
        fn poll(&self, run: &RunId) -> Result<(), AskError> {
            self.calls.borrow_mut().push(run.clone());
            if !self.answers.get() {
                return Err(AskError::NoWord);
            }
            let mut left = self.left.borrow_mut();
            let answers = left.get_mut(run).unwrap();
            *answers -= 1;
            if *answers == 0 {
                left.remove(run);
            }
            Ok(())
        }
        fn forget_old(&self) {
            self.forgot.set(self.forgot.get() + 1);
        }
    }

    /// The rounds of `pace`, by a clock of their own.
    struct Rounds {
        pace: Pace,
        now: Duration,
        on: bool,
    }

    impl Rounds {
        fn new() -> Self {
            Self {
                pace: Pace::default(),
                now: Duration::from_secs(100),
                on: true,
            }
        }
        /// One round, and the wait it asks for passes.
        fn round(&mut self, asks: &Fake) -> Duration {
            let now = self.now;
            let wait = self.pace.round(asks, now, || self.on, || now);
            self.now += wait;
            wait
        }
    }

    #[test]
    fn following_slows_down_without_a_word_and_ends() {
        let asks = Fake::new(&[("r1", 5)]);
        let mut rounds = Rounds::new();
        assert_eq!((rounds.round(&asks), asks.calls()), (EVERY, 1));
        asks.answers.set(false);
        assert_eq!((rounds.round(&asks), asks.calls()), (EVERY, 1));
        assert_eq!((rounds.round(&asks), asks.calls()), (EVERY, 1));
        for _ in 0..4 {
            assert_eq!((rounds.round(&asks), asks.calls()), (SLOW, 1));
        }
        // One word, and it is as at first.
        asks.answers.set(true);
        for _ in 0..3 {
            assert_eq!((rounds.round(&asks), asks.calls()), (EVERY, 1));
        }
        // With the last word nothing is due, and it sleeps until something is
        // to be forgotten.
        let wait = rounds.round(&asks);
        assert!(wait > SLOW && wait <= FORGET_EVERY, "{wait:?}");
        assert_eq!(asks.calls(), 1);
        assert_eq!(asks.forgot.get(), 1);
        rounds.round(&asks);
        assert_eq!((asks.calls(), asks.forgot.get()), (0, 2));
    }

    #[test]
    fn a_silent_computer_keeps_no_other_run_waiting() {
        let asks = Fake::new(&[("r1", 9)]);
        let mut rounds = Rounds::new();
        asks.answers.set(false);
        for _ in 0..3 {
            rounds.round(&asks);
        }
        asks.calls();
        // Another was asked for, and its news ends the wait.
        rounds.now -= SLOW;
        let r2 = RunId::new("r2").unwrap();
        asks.left.borrow_mut().insert(r2.clone(), 9);
        assert_eq!(rounds.round(&asks), EVERY);
        assert_eq!(asks.calls.take(), [r2]);
        // The person stops the first: that is said at once.
        let r1 = RunId::new("r1").unwrap();
        rounds.pace.at_once(&r1);
        rounds.now -= EVERY;
        rounds.round(&asks);
        assert_eq!(asks.calls.take(), [r1]);
    }

    #[test]
    fn nothing_is_sent_while_sync_is_off() {
        let asks = Fake::new(&[("r1", 9)]);
        let mut rounds = Rounds::new();
        rounds.on = false;
        for _ in 0..3 {
            assert_eq!((rounds.round(&asks), asks.calls()), (SLOW, 0));
        }
        rounds.on = true;
        assert_eq!((rounds.round(&asks), asks.calls()), (EVERY, 1));
    }

    #[test]
    fn news_ends_the_wait() {
        let run = RunId::new("news").unwrap();
        at_once(&run);
        assert_eq!(news_within(Duration::from_secs(20)), [run]);
        assert!(news_within(Duration::ZERO).is_empty());
    }
}

//! How long a computer may go on with a run without being heard.
//!
//! A runner takes a [`Lease`] when it starts a run and renews it before each
//! step. The lease ends when its length passes without a renewal, counted on
//! the runner's own clocks only: no other device's clock is compared.
//!
//! Sleep: on macOS the monotonic clock stands still while the computer is
//! asleep. A lease counted on it alone would outlive a closed lid, and the
//! runner would act again on waking while the asker had already started the
//! run on the next computer. So the lease counts the longer of the two
//! clocks' elapsed times: wall time passes while asleep. A lease that ran out
//! while monotonic time stood still ended by [`Ended::Slept`]. A wall clock set
//! forward by hand ends it the same way, which is the safe side: the runner
//! stops. A wall clock set back cannot keep it alive past its monotonic
//! length.
//!
//! An asker that has not heard from the runner for
//! [`takeover_after`] may start the next attempt elsewhere: by then the
//! runner's lease has ended, and the runner checks it before every step.

use std::time::Duration;

use crate::Clock;

/// Why a lease ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Its length passed on the monotonic clock: the runner was not renewed
    /// in time while awake.
    Expired,
    /// Its length passed on the wall clock while the monotonic clock stood
    /// still: the computer slept (or its wall clock was set forward).
    Slept,
}

/// A lease's state at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseState {
    /// Still held, for at most this long without a renewal.
    Held {
        /// Time left.
        left: Duration,
    },
    /// Ended for good.
    Ended(Ended),
}

/// A runner's hold on one attempt of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    length: Duration,
    wall_ms: u64,
    mono: Duration,
    ended: Option<Ended>,
}

impl Lease {
    /// A lease of `length` from now.
    pub fn start(clock: &dyn Clock, length: Duration) -> Self {
        Self {
            length,
            wall_ms: clock.wall_ms(),
            mono: clock.mono(),
            ended: None,
        }
    }

    /// How long it lasts without a renewal.
    pub fn length(&self) -> Duration {
        self.length
    }

    /// Its state now. Once ended it stays ended, whatever the clocks do.
    pub fn check(&mut self, clock: &dyn Clock) -> LeaseState {
        if let Some(ended) = self.ended {
            return LeaseState::Ended(ended);
        }
        let mono = clock.mono().saturating_sub(self.mono);
        let wall = Duration::from_millis(clock.wall_ms().saturating_sub(self.wall_ms));
        let ended = if mono >= self.length {
            Some(Ended::Expired)
        } else if wall >= self.length {
            Some(Ended::Slept)
        } else {
            None
        };
        match ended {
            Some(ended) => {
                self.ended = Some(ended);
                LeaseState::Ended(ended)
            }
            None => LeaseState::Held {
                left: self.length - mono.max(wall),
            },
        }
    }

    /// Whether the runner may take its next step: true while held.
    pub fn still_mine(&mut self, clock: &dyn Clock) -> bool {
        matches!(self.check(clock), LeaseState::Held { .. })
    }

    /// Renews it from now, while it is held. A lease that ended is not
    /// renewed: the runner stops.
    pub fn renew(&mut self, clock: &dyn Clock) -> Result<(), Ended> {
        match self.check(clock) {
            LeaseState::Ended(ended) => Err(ended),
            LeaseState::Held { .. } => {
                self.wall_ms = clock.wall_ms();
                self.mono = clock.mono();
                Ok(())
            }
        }
    }
}

/// How long an asker waits without word from a runner before it starts the
/// next attempt elsewhere: the lease, plus the longest step the runner takes
/// between two checks, since a step begun just before the end runs on.
pub fn takeover_after(length: Duration, longest_step: Duration) -> Duration {
    length.saturating_add(longest_step)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A clock that moves only when told.
    #[derive(Default)]
    struct Hand {
        wall_ms: Cell<u64>,
        mono: Cell<Duration>,
    }

    impl Hand {
        fn at(wall_ms: u64) -> Self {
            let hand = Self::default();
            hand.wall_ms.set(wall_ms);
            hand
        }
        /// Awake: both clocks move.
        fn pass(&self, d: Duration) {
            self.mono.set(self.mono.get() + d);
            self.wall_ms.set(self.wall_ms.get() + d.as_millis() as u64);
        }
        /// Asleep: only the wall clock moves.
        fn sleep(&self, d: Duration) {
            self.wall_ms.set(self.wall_ms.get() + d.as_millis() as u64);
        }
        /// The wall clock is set, by hand or by time sync.
        fn set_wall(&self, wall_ms: u64) {
            self.wall_ms.set(wall_ms);
        }
    }

    impl Clock for Hand {
        fn wall_ms(&self) -> u64 {
            self.wall_ms.get()
        }
        fn mono(&self) -> Duration {
            self.mono.get()
        }
    }

    const MIN: u64 = 60_000;
    const START: u64 = 1_766_400_000_000;

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    #[test]
    fn the_lease_holds_while_it_is_renewed_in_time() {
        let clock = Hand::at(START);
        let mut lease = Lease::start(&clock, s(60));
        for _ in 0..100 {
            clock.pass(s(59));
            assert_eq!(lease.renew(&clock), Ok(()));
        }
        clock.pass(s(10));
        assert_eq!(lease.check(&clock), LeaseState::Held { left: s(50) });
    }

    /// Each case: what happens after the lease starts, then its state.
    #[test]
    fn the_lease_ends_on_either_clock() {
        type Case = (&'static str, fn(&Hand), LeaseState);
        let cases: [Case; 7] = [
            (
                "awake one second",
                |c| c.pass(s(1)),
                LeaseState::Held { left: s(59) },
            ),
            (
                "awake past the length",
                |c| c.pass(s(60)),
                LeaseState::Ended(Ended::Expired),
            ),
            (
                "the lid closed for three minutes, one second awake",
                |c| {
                    c.pass(s(1));
                    c.sleep(s(180));
                },
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "a short sleep inside the length",
                |c| c.sleep(s(30)),
                LeaseState::Held { left: s(30) },
            ),
            (
                "the wall clock set back ten minutes",
                |c| {
                    c.set_wall(START - 10 * MIN);
                    c.pass(s(20));
                },
                LeaseState::Held { left: s(40) },
            ),
            (
                "the wall clock set back cannot stretch the length",
                |c| {
                    c.set_wall(START - 10 * MIN);
                    c.pass(s(61));
                },
                LeaseState::Ended(Ended::Expired),
            ),
            (
                "the wall clock set forward ends it, on the safe side",
                |c| c.set_wall(START + 5 * MIN),
                LeaseState::Ended(Ended::Slept),
            ),
        ];
        for (name, happen, expected) in cases {
            let clock = Hand::at(START);
            let mut lease = Lease::start(&clock, s(60));
            happen(&clock);
            assert_eq!(lease.check(&clock), expected, "{name}");
        }
    }

    #[test]
    fn an_ended_lease_stays_ended_and_is_not_renewed() {
        let clock = Hand::at(START);
        let mut lease = Lease::start(&clock, s(60));
        clock.sleep(s(180));
        assert!(!lease.still_mine(&clock));
        // The wall clock goes back to where it was: still ended.
        clock.set_wall(START);
        assert_eq!(lease.check(&clock), LeaseState::Ended(Ended::Slept));
        assert_eq!(lease.renew(&clock), Err(Ended::Slept));
    }

    #[test]
    fn the_asker_waits_the_lease_and_one_step() {
        assert_eq!(takeover_after(s(60), s(5)), s(65));
        assert_eq!(takeover_after(Duration::MAX, s(5)), Duration::MAX);
    }
}

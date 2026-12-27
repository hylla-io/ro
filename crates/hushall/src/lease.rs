//! A length of time a computer holds something for, sleep included.
//!
//! A [`Lease`] ends when its length passes without a renewal, counted on
//! the computer's own clocks only: no other device's clock is compared. A
//! runner holds each attempt it runs for another device by two of them, and
//! what renews them, if anything, is [`crate::remote::Hold`]'s to say.
//!
//! How much time passed is what the continuous clock says
//! ([`Clock::continuous`]): it goes on while the computer sleeps, and nobody
//! can set it. So a closed lid cannot outlast a lease, whatever happens to
//! the wall clock. A clock without that reading holds nothing: the lease is
//! over at the first look.
//!
//! The other two clocks can only end a lease sooner, never lengthen it:
//!
//! - The monotonic clock stands still while a Mac or a Linux computer sleeps.
//!   A lease whose length passed on it too ended by [`Ended::Expired`], one
//!   that needed the sleep to run out by [`Ended::Slept`]. Between two looks a
//!   difference of at most 50 ms is no sleep, only the grain of the clocks.
//! - The wall clock is a second witness, for a computer whose other clocks
//!   stood still with it, such as a paused virtual machine. Set forward, it
//!   counts as sleep. Set back by more than [`SET_BACK`], it ends the lease as
//!   slept: the clocks contradict each other. Both stop a runner early, which
//!   is the safe side.
//!
//! Each look may count up to a grain of these clocks too much: a millisecond of
//! the wall clock, and up to 16 where the continuous clock ticks no finer, as on
//! Windows. So a lease that is looked at many times in each millisecond ends
//! early (one of ten seconds, looked at every tenth of a millisecond, after
//! about five). That is the safe side, and looks a few seconds apart lose next to
//! nothing. It then ended by [`Ended::Expired`], for no sleep ended it.

use std::time::Duration;

use crate::clock::Moment;
use crate::Clock;

/// How far the wall clock may fall behind the time that passed between two
/// looks, as when time sync corrects it, before a lease ends by it.
pub const SET_BACK: Duration = Duration::from_secs(2);

/// The most by which two clocks of an awake computer differ between two looks:
/// a step of the coarsest (16 ms), and the moment between reading the one and
/// the other. What the monotonic clock lacks beyond it was sleep. It decides
/// only which [`Ended`] a lease ends by, never when.
const GRAIN: Duration = Duration::from_millis(50);

/// Why a lease ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Its length passed while the computer was awake, by the monotonic clock
    /// and the grain of the others: it was not renewed in time.
    Expired,
    /// Its length passed, and the computer slept for some of it. Or nobody
    /// can tell: its wall clock was set, or it has no continuous clock.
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

/// A hold for a length of time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    length: Duration,
    /// What counted since it began or was renewed.
    used: Duration,
    /// The part of it that was not sleep: the monotonic clock's, and what the
    /// others counted more by no more than their grain.
    awake: Duration,
    /// The clocks at the last look.
    last: Moment,
    ended: Option<Ended>,
}

impl Lease {
    /// A lease of `length` from now.
    pub fn start(clock: &dyn Clock, length: Duration) -> Self {
        Self {
            length,
            used: Duration::ZERO,
            awake: Duration::ZERO,
            last: Moment::of(clock),
            ended: None,
        }
    }

    /// How long it lasts without a renewal.
    pub fn length(&self) -> Duration {
        self.length
    }

    /// Its state now. Once ended it stays ended, whatever the clocks do.
    pub fn check(&mut self, clock: &dyn Clock) -> LeaseState {
        if self.ended.is_none() {
            self.ended = self.count(Moment::of(clock));
        }
        match self.ended {
            Some(ended) => LeaseState::Ended(ended),
            None => LeaseState::Held {
                left: self.length.saturating_sub(self.used),
            },
        }
    }

    /// Counts the time since the last look, and says why it is over, if it
    /// is.
    fn count(&mut self, now: Moment) -> Option<Ended> {
        let last = std::mem::replace(&mut self.last, now);
        let awake = now.mono.saturating_sub(last.mono);
        self.awake = self.awake.saturating_add(awake);
        if self.awake >= self.length {
            return Some(Ended::Expired);
        }
        let went_on = match (last.continuous, now.continuous) {
            (Some(last), Some(now)) => now.checked_sub(last),
            _ => None,
        };
        let Some(went_on) = went_on else {
            return Some(Ended::Slept);
        };
        let passed = went_on.max(awake);
        let wall = |ms: u64| Duration::from_millis(ms);
        if wall(now.wall_ms).saturating_add(SET_BACK) < wall(last.wall_ms).saturating_add(passed) {
            return Some(Ended::Slept);
        }
        let wall_step = wall(now.wall_ms.saturating_sub(last.wall_ms));
        let counted = passed.max(wall_step);
        self.used = self.used.saturating_add(counted);
        let more = counted.saturating_sub(awake);
        if more <= GRAIN {
            self.awake = self.awake.saturating_add(more);
        }
        if self.used < self.length {
            None
        } else if self.awake >= self.length {
            Some(Ended::Expired)
        } else {
            Some(Ended::Slept)
        }
    }

    /// Whether it is held now.
    pub fn still_mine(&mut self, clock: &dyn Clock) -> bool {
        matches!(self.check(clock), LeaseState::Held { .. })
    }

    /// Renews it from now, while it is held. A lease that ended is not
    /// renewed.
    pub fn renew(&mut self, clock: &dyn Clock) -> Result<(), Ended> {
        match self.check(clock) {
            LeaseState::Ended(ended) => Err(ended),
            LeaseState::Held { .. } => {
                self.used = Duration::ZERO;
                self.awake = Duration::ZERO;
                Ok(())
            }
        }
    }

    /// Renews it from `then`, a reading of the same clocks made before now, as
    /// if it had been renewed at that moment. Returns whether it did: not when
    /// it is over, now or counted from `then`, nor when it was begun or renewed
    /// after `then`.
    pub(crate) fn renew_from(&mut self, clock: &dyn Clock, then: &Moment) -> bool {
        let now = Moment::of(clock);
        let mut renewed = Self::start(then, self.length);
        let counts = self.still_mine(&now) && renewed.still_mine(&now) && renewed.used <= self.used;
        if counts {
            *self = renewed;
        }
        counts
    }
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
        continuous: Cell<Option<Duration>>,
    }

    impl Hand {
        fn at(wall_ms: u64) -> Self {
            let hand = Self::default();
            hand.wall_ms.set(wall_ms);
            hand.continuous.set(Some(s(5)));
            hand
        }
        /// Awake: every clock moves.
        fn pass(&self, d: Duration) {
            self.mono.set(self.mono.get() + d);
            self.sleep(d);
        }
        /// Asleep: the monotonic clock stands still.
        fn sleep(&self, d: Duration) {
            self.continuous.set(self.continuous.get().map(|c| c + d));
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
        fn continuous(&self) -> Option<Duration> {
            self.continuous.get()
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
        let cases: [Case; 10] = [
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
                "the wall clock set back ten minutes ends it, on the safe side",
                |c| {
                    c.set_wall(START - 10 * MIN);
                    c.pass(s(20));
                },
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "the wall clock set back two seconds, as time sync does",
                |c| {
                    c.set_wall(START - 2_000);
                    c.pass(s(20));
                },
                LeaseState::Held { left: s(40) },
            ),
            (
                "the wall clock set back a moment more",
                |c| {
                    c.set_wall(START - 2_001);
                    c.pass(s(20));
                },
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "asleep, and the wall clock set back by less than it slept",
                |c| {
                    c.sleep(s(30));
                    c.set_wall(START + 28_000);
                },
                LeaseState::Held { left: s(30) },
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

    /// The wall clock is set wrong or right on the way, and each stretch
    /// between two checks counts by itself.
    #[test]
    fn a_wall_clock_set_on_the_way_hides_no_sleep_after_it() {
        type Case = (&'static str, &'static [fn(&Hand)], LeaseState);
        let hour = 60 * MIN;
        assert_eq!(hour, 3_600_000);
        let cases: [Case; 5] = [
            (
                "set back an hour, then asleep for fifty minutes",
                &[
                    |c| c.pass(s(10)),
                    |c| c.set_wall(START - 60 * MIN),
                    |c| c.sleep(s(3_000)),
                ],
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "set back an hour, then short sleeps that add up",
                &[
                    |c| c.set_wall(START - 60 * MIN),
                    |c| c.sleep(s(25)),
                    |c| c.pass(s(10)),
                    |c| c.sleep(s(25)),
                ],
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "set forward ten seconds: they count, on the safe side",
                &[|c| c.set_wall(START + 10_000), |c| c.pass(s(20))],
                LeaseState::Held { left: s(30) },
            ),
            (
                "set forward and back: a clock that went back proves nothing",
                &[
                    |c| c.set_wall(START + 10_000),
                    |c| c.set_wall(START),
                    |c| c.pass(s(20)),
                ],
                LeaseState::Ended(Ended::Slept),
            ),
            (
                "asleep only",
                &[|c| c.sleep(s(20)), |c| c.sleep(s(20))],
                LeaseState::Held { left: s(20) },
            ),
        ];
        for (name, stretches, expected) in cases {
            let clock = Hand::at(START);
            let mut lease = Lease::start(&clock, s(60));
            let mut state = LeaseState::Held { left: s(60) };
            for happen in stretches {
                happen(&clock);
                state = lease.check(&clock);
            }
            assert_eq!(state, expected, "{name}");
        }
    }

    /// A wall clock an hour fast; the lid closes, and on waking the clock is
    /// set right before anybody looks. By the wall clock little or no time
    /// passed, or as much as the lease is long.
    #[test]
    fn no_sleep_hides_behind_a_clock_set_back_on_waking() {
        for asleep in [700, 3_590, 3_600, 3_700, 3_779, 3_790, 4_199, 7_200] {
            let clock = Hand::at(START);
            let mut lease = Lease::start(&clock, s(600));
            clock.pass(s(10));
            assert_eq!(lease.check(&clock), LeaseState::Held { left: s(590) });
            clock.sleep(s(asleep));
            clock.set_wall(clock.wall_ms() - 60 * MIN);
            let ended = LeaseState::Ended(Ended::Slept);
            assert_eq!(lease.check(&clock), ended, "asleep for {asleep} s");
        }
    }

    /// A runner that hears nobody looks at its lease every 100.3 ms, as a thread
    /// that waits 100 ms on Linux does, and one look comes a millisecond before
    /// the length has passed. What the grains of the clocks counted too much
    /// ends the lease there: early, but not by sleep.
    #[test]
    fn the_grains_of_the_clocks_are_not_sleep() {
        const LOOKS: u64 = 15;
        const STEP_US: u64 = 100_300;
        let (fine, windows) = (1, 15_625_000);
        // One step of the continuous clock in nanoseconds, how many
        // microseconds before the length the last look comes, how many of them
        // the computer slept before the tenth look, and how it ended.
        let cases = [
            (fine, 1_000, 0, Some(Ended::Expired)),
            (windows, 1_000, 0, Some(Ended::Expired)),
            (fine, 1_000, 300_000, Some(Ended::Slept)),
            (windows, 1_000, 300_000, Some(Ended::Slept)),
            (fine, 60_000, 0, None),
        ];
        for (grain, before, slept, expected) in cases {
            let name = format!("a step of {grain} ns, {before} us before, {slept} us asleep");
            let clock = Hand::at(START);
            let read = |awake: u64, asleep: u64| {
                let us = awake + asleep;
                clock.wall_ms.set(START + us / 1_000);
                clock.mono.set(Duration::from_micros(awake));
                let on = us * 1_000 / grain * grain;
                clock.continuous.set(Some(Duration::from_nanos(on)));
            };
            read(0, 0);
            let mut lease = Lease::start(&clock, s(2));
            let first = 2_000_000 - before - slept - (LOOKS - 1) * STEP_US;
            for look in 0..LOOKS {
                assert!(lease.still_mine(&clock), "{name}: over before look {look}");
                read(first + look * STEP_US, if look < 10 { 0 } else { slept });
            }
            let ended = match lease.check(&clock) {
                LeaseState::Held { .. } => None,
                LeaseState::Ended(ended) => Some(ended),
            };
            assert_eq!(ended, expected, "{name}");
        }
    }

    /// Without a clock that goes on through sleep nothing can be promised.
    #[test]
    fn nothing_is_held_without_a_continuous_clock() {
        let ended = LeaseState::Ended(Ended::Slept);
        let clock = Hand::at(START);
        clock.continuous.set(None);
        assert_eq!(Lease::start(&clock, s(60)).check(&clock), ended);
        // It had one, and lost it; or it came only later; or it went back.
        let changes: [(Option<Duration>, Option<Duration>); 3] = [
            (Some(s(5)), None),
            (None, Some(s(5))),
            (Some(s(5)), Some(s(4))),
        ];
        for (at_first, then) in changes {
            clock.continuous.set(at_first);
            let mut lease = Lease::start(&clock, s(60));
            clock.continuous.set(then);
            assert_eq!(lease.check(&clock), ended, "{at_first:?}, {then:?}");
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
}

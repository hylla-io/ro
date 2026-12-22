//! When an edit was made: a hybrid logical clock.
//!
//! A [`Stamp`] is the writer's wall time in milliseconds, a counter for edits
//! within one millisecond, and the writer's id. Stamps order every edit in
//! the household the same way on every device. The clock never runs
//! backwards: when the wall clock steps back, or another device's stamp is
//! ahead, the counter carries on from the highest stamp seen.

use serde::{Deserialize, Serialize};

use crate::DeviceId;

/// One edit's place in the household's order: wall time, then counter, then
/// writer, so two edits never tie.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    /// The writer's wall clock when it made the edit, or later (see [`Hlc`]),
    /// in milliseconds since 1970.
    pub wall_ms: u64,
    /// Orders edits that share a millisecond.
    pub n: u32,
    /// The device that made the edit.
    pub by: DeviceId,
}

/// A device's hybrid logical clock: the highest stamp it has made or seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hlc {
    wall_ms: u64,
    n: u32,
}

impl Hlc {
    /// A clock that starts after every stamp in `seen`: give it the stamps a
    /// device has kept, so a restart with a clock set back never reuses a time.
    pub fn after<'a>(seen: impl IntoIterator<Item = &'a Stamp>) -> Self {
        let mut hlc = Self::default();
        for stamp in seen {
            hlc.observe(stamp);
        }
        hlc
    }

    /// The stamp for a new edit by `by` at wall time `now_ms`: later than every
    /// stamp this clock made or saw.
    pub fn stamp(&mut self, now_ms: u64, by: &DeviceId) -> Stamp {
        if now_ms > self.wall_ms {
            self.wall_ms = now_ms;
            self.n = 0;
        } else if self.n == u32::MAX {
            // Four billion edits in one millisecond: borrow the next one.
            self.wall_ms = self.wall_ms.saturating_add(1);
            self.n = 0;
        } else {
            self.n += 1;
        }
        Stamp {
            wall_ms: self.wall_ms,
            n: self.n,
            by: by.clone(),
        }
    }

    /// Takes in another device's stamp, so this device's next edit comes
    /// after it.
    pub fn observe(&mut self, stamp: &Stamp) {
        if (stamp.wall_ms, stamp.n) > (self.wall_ms, self.n) {
            self.wall_ms = stamp.wall_ms;
            self.n = stamp.n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> DeviceId {
        DeviceId::new(text).unwrap()
    }

    #[test]
    fn stamps_grow_when_the_wall_clock_steps_back() {
        let me = id("studio");
        let mut hlc = Hlc::default();
        let start = 1_766_400_000_000;
        let first = hlc.stamp(start, &me);
        let second = hlc.stamp(start, &me);
        // The wall clock steps back ten minutes.
        let third = hlc.stamp(start - 600_000, &me);
        let fourth = hlc.stamp(start + 1, &me);
        assert!(first < second && second < third && third < fourth);
        assert_eq!((third.wall_ms, third.n), (start, 2));
        assert_eq!((fourth.wall_ms, fourth.n), (start + 1, 0));
        // A restart with the clock still behind carries on from what was kept.
        let mut restarted = Hlc::after([&first, &fourth, &second]);
        let fifth = restarted.stamp(start - 600_000, &me);
        assert!(fifth > fourth);
    }

    #[test]
    fn a_stamp_seen_from_another_device_orders_the_next_edit_after_it() {
        let (me, air) = (id("studio"), id("air"));
        let mut hlc = Hlc::default();
        let mine = hlc.stamp(1000, &me);
        let theirs = Stamp {
            wall_ms: 5000,
            n: 7,
            by: air,
        };
        hlc.observe(&theirs);
        let next = hlc.stamp(1001, &me);
        assert!(mine < theirs && theirs < next);
        // An older stamp changes nothing.
        hlc.observe(&mine);
        assert!(hlc.stamp(1002, &me) > next);
    }

    #[test]
    fn stamps_order_by_time_then_counter_then_writer() {
        let at = |wall_ms, n, by: &str| Stamp {
            wall_ms,
            n,
            by: id(by),
        };
        let mut stamps = [at(2, 0, "a"), at(1, 5, "b"), at(1, 5, "a"), at(1, 0, "z")];
        stamps.sort();
        assert_eq!(
            stamps,
            [at(1, 0, "z"), at(1, 5, "a"), at(1, 5, "b"), at(2, 0, "a")]
        );
    }

    #[test]
    fn a_full_counter_borrows_the_next_millisecond() {
        let me = id("studio");
        let mut hlc = Hlc::after([&Stamp {
            wall_ms: 10,
            n: u32::MAX,
            by: me.clone(),
        }]);
        let next = hlc.stamp(10, &me);
        assert_eq!((next.wall_ms, next.n), (11, 0));
    }
}

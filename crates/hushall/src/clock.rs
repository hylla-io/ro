//! Time, as the core is given it.

use std::time::Duration;

/// A device's three readings of time. The core never reads the system's time
/// itself: an adapter passes one in, and tests pass a simulated one.
///
/// - The wall clock is for stamps. It may step, back or forward, when it is
///   set.
/// - The continuous clock tells how much time passed: nobody can set it, and
///   it goes on while the computer sleeps. A computer runs others' work only
///   when it has one ([`crate::Lease`], [`crate::remote`]).
/// - The monotonic clock (`std::time::Instant`) stands still while a Mac or a
///   Linux computer sleeps. What it did not count of the continuous clock's
///   time was sleep, and so a person can be told that a computer slept.
pub trait Clock {
    /// Wall time in milliseconds since 1970.
    fn wall_ms(&self) -> u64;
    /// Time since an arbitrary start that never steps back. It may stand
    /// still while the device sleeps.
    fn mono(&self) -> Duration;
    /// Time since an arbitrary start that never steps back, that nobody can
    /// set, and that goes on while the device sleeps. None when this clock has
    /// no such reading, which is the default: never answer with a clock that
    /// is only nearly one. A device with none runs no work for others
    /// ([`crate::remote::RunRefused::NoClock`]).
    fn continuous(&self) -> Option<Duration> {
        None
    }
}

impl<C: Clock + ?Sized> Clock for &C {
    fn wall_ms(&self) -> u64 {
        (**self).wall_ms()
    }
    fn mono(&self) -> Duration {
        (**self).mono()
    }
    fn continuous(&self) -> Option<Duration> {
        (**self).continuous()
    }
}

/// One reading of all three: everything one call decides counts from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moment {
    pub(crate) wall_ms: u64,
    pub(crate) mono: Duration,
    pub(crate) continuous: Option<Duration>,
}

impl Moment {
    pub(crate) fn of(clock: &dyn Clock) -> Self {
        Self {
            wall_ms: clock.wall_ms(),
            mono: clock.mono(),
            continuous: clock.continuous(),
        }
    }
}

impl Clock for Moment {
    fn wall_ms(&self) -> u64 {
        self.wall_ms
    }
    fn mono(&self) -> Duration {
        self.mono
    }
    fn continuous(&self) -> Option<Duration> {
        self.continuous
    }
}

/// The system's clocks: `SystemTime` and `Instant`. The standard library
/// promises no clock that goes on through sleep, so this one has no
/// [`Clock::continuous`]: an application that runs others' work brings its own.
#[cfg(feature = "system-clock")]
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    start: std::time::Instant,
}

#[cfg(feature = "system-clock")]
impl SystemClock {
    /// A clock whose monotonic time starts now.
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
        }
    }
}

#[cfg(feature = "system-clock")]
impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "system-clock")]
impl Clock for SystemClock {
    fn wall_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
    fn mono(&self) -> Duration {
        self.start.elapsed()
    }
}

/// A clock set right by what other devices' signed clocks said: the wall
/// clock moved by a learned correction, the other two untouched.
///
/// A device whose wall clock is ten minutes fast would stamp its edits ten
/// minutes ahead, and every other device would hold them back
/// ([`crate::MAX_AHEAD_MS`]) even after its clock was set right. Stamping
/// with the time the others keep avoids that. Leases go on reading the
/// device's own clocks: a correction must never stretch or shorten one.
#[derive(Clone, Copy, Debug)]
pub struct Corrected<C> {
    clock: C,
    offset_ms: i64,
}

impl<C: Clock> Corrected<C> {
    /// `clock`, its wall time moved by `offset_ms`.
    pub fn new(clock: C, offset_ms: i64) -> Self {
        Self { clock, offset_ms }
    }

    /// The milliseconds added to the wall clock.
    pub fn offset_ms(&self) -> i64 {
        self.offset_ms
    }
}

impl<C: Clock> Clock for Corrected<C> {
    fn wall_ms(&self) -> u64 {
        self.clock.wall_ms().saturating_add_signed(self.offset_ms)
    }
    fn mono(&self) -> Duration {
        self.clock.mono()
    }
    fn continuous(&self) -> Option<Duration> {
        self.clock.continuous()
    }
}

/// The correction for this device's wall clock, from what other devices'
/// signed clocks said: for each, its time minus this one's, in
/// milliseconds. The middle value, so one device with a wrong clock cannot
/// move it; between two middle values, the smaller move. 0 with none.
pub fn correction(offsets: impl IntoIterator<Item = i64>) -> i64 {
    let mut offsets: Vec<i64> = offsets.into_iter().collect();
    if offsets.is_empty() {
        return 0;
    }
    offsets.sort_unstable();
    let high = offsets.len() / 2;
    if offsets.len() % 2 == 1 {
        return offsets[high];
    }
    let low = offsets[high - 1];
    if low.unsigned_abs() <= offsets[high].unsigned_abs() {
        low
    } else {
        offsets[high]
    }
}

/// How far a wall clock may be off before a person is told: the window a
/// signed request is allowed.
pub const OFF_AFTER_MS: u64 = 120_000;

/// The whole minutes, rounded, that a clock `offset_ms` away from the
/// others is off by; None while within [`OFF_AFTER_MS`].
pub fn minutes_off(offset_ms: i64) -> Option<u64> {
    let off = offset_ms.unsigned_abs();
    (off > OFF_AFTER_MS).then(|| (off + 30_000) / 60_000)
}

#[cfg(test)]
mod correction_tests {
    use std::cell::Cell;

    use super::*;

    struct Fixed(Cell<u64>);

    impl Clock for Fixed {
        fn wall_ms(&self) -> u64 {
            self.0.get()
        }
        fn mono(&self) -> Duration {
            Duration::from_secs(7)
        }
        fn continuous(&self) -> Option<Duration> {
            Some(Duration::from_secs(9))
        }
    }

    #[test]
    fn the_correction_is_the_middle_offset_and_the_smaller_move_between_two() {
        let cases: [(&[i64], i64); 8] = [
            (&[], 0),
            (&[-600_000], -600_000),
            (&[-600_000, 0], 0),
            (&[0, 600_000], 0),
            (&[-600_000, -590_000], -590_000),
            (&[-600_000, -599_000, 500_000], -599_000),
            (&[5, -600_000, -601_000, -599_500], -599_500),
            (&[i64::MIN, i64::MAX, 0], 0),
        ];
        for (offsets, expected) in cases {
            assert_eq!(correction(offsets.iter().copied()), expected, "{offsets:?}");
        }
    }

    #[test]
    fn a_corrected_clock_moves_wall_time_only() {
        let fast = Fixed(Cell::new(1_000_600_000));
        let corrected = Corrected::new(&fast, -600_000);
        assert_eq!(corrected.wall_ms(), 1_000_000_000);
        assert_eq!(
            corrected.mono(),
            Duration::from_secs(7),
            "leases read their own clock"
        );
        assert_eq!(corrected.continuous(), Some(Duration::from_secs(9)));
        let borrowed: &dyn Clock = &&corrected;
        assert_eq!(borrowed.continuous(), Some(Duration::from_secs(9)));
        assert_eq!(corrected.offset_ms(), -600_000);
        assert_eq!(
            Corrected::new(Fixed(Cell::new(5)), -10).wall_ms(),
            0,
            "never below zero"
        );
    }

    #[test]
    fn a_clock_reads_as_off_past_two_minutes_in_rounded_minutes() {
        let cases = [
            (0, None),
            (120_000, None),
            (-120_000, None),
            (120_001, Some(2)),
            (-150_000, Some(3)),
            (-600_000, Some(10)),
            (629_999, Some(10)),
            (630_000, Some(11)),
            (i64::MIN, Some(153_722_867_280_913)),
        ];
        for (offset, expected) in cases {
            assert_eq!(minutes_off(offset), expected, "{offset}");
        }
    }
}

#[cfg(all(test, feature = "system-clock"))]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_moves_forward() {
        let clock = SystemClock::new();
        let (wall, mono) = (clock.wall_ms(), clock.mono());
        assert!(wall > 1_700_000_000_000);
        assert!(clock.mono() >= mono);
        assert_eq!(clock.continuous(), None, "it does not claim one");
    }
}

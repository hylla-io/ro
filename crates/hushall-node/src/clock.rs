//! A node's clocks: the system's, with the wall clock set off by a chosen
//! amount, and a lid.
//!
//! A process stopped by a signal (or a paused container) keeps its
//! monotonic clock running, unlike a computer that sleeps: on macOS and
//! Linux the monotonic clock stands still during sleep. Closing the lid
//! freezes this node's monotonic clock until it opens, so a stopped node
//! wakes as a slept computer does. Its continuous clock is the system's, and
//! goes on ([`crate::continuous`]).

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hushall::Clock;

/// Milliseconds since 1970 on the system's own wall clock, with no offset:
/// the time line a bench compares steps on.
pub fn real_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

#[derive(Debug, Default)]
struct State {
    offset_ms: i64,
    /// Monotonic time read when the lid closed.
    closed_at: Option<Duration>,
    /// Monotonic time the lid has been closed, in all.
    lost: Duration,
    /// The real time the lid last closed.
    closed_real_ms: Option<u64>,
}

/// A node's clocks.
#[derive(Debug)]
pub struct NodeClock {
    start: Instant,
    state: Mutex<State>,
}

impl NodeClock {
    /// The system's clocks, the wall clock set off by `offset_ms`.
    pub fn new(offset_ms: i64) -> Self {
        Self {
            start: Instant::now(),
            state: Mutex::new(State {
                offset_ms,
                ..State::default()
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sets the wall clock's offset, as a person or time sync would.
    pub fn set_offset(&self, offset_ms: i64) {
        self.state().offset_ms = offset_ms;
    }

    /// The monotonic clock stands still from now.
    pub fn close_lid(&self) {
        let now = self.start.elapsed();
        let mut state = self.state();
        if state.closed_at.is_none() {
            state.closed_at = Some(now);
            state.closed_real_ms = Some(real_ms());
        }
    }

    /// The monotonic clock moves again, without the time it stood still.
    pub fn open_lid(&self) {
        let now = self.start.elapsed();
        let mut state = self.state();
        if let Some(at) = state.closed_at.take() {
            state.lost += now.saturating_sub(at);
        }
    }

    /// The real time the lid last closed.
    pub fn closed_real_ms(&self) -> Option<u64> {
        self.state().closed_real_ms
    }

    fn mono_at(&self, elapsed: Duration) -> Duration {
        let state = self.state();
        state
            .closed_at
            .unwrap_or(elapsed)
            .saturating_sub(state.lost)
    }
}

impl Clock for NodeClock {
    fn wall_ms(&self) -> u64 {
        real_ms().saturating_add_signed(self.state().offset_ms)
    }
    fn mono(&self) -> Duration {
        self.mono_at(self.start.elapsed())
    }
    fn continuous(&self) -> Option<Duration> {
        crate::continuous::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_moves_the_wall_clock_and_the_lid_stops_the_monotonic_one() {
        let clock = NodeClock::new(-600_000);
        let real = real_ms();
        assert!(real.abs_diff(clock.wall_ms() + 600_000) < 1_000);
        clock.set_offset(0);
        assert!(real.abs_diff(clock.wall_ms()) < 1_000);

        let s = Duration::from_secs;
        assert_eq!(clock.mono_at(s(5)), s(5));
        clock.state().closed_at = Some(s(5));
        assert_eq!(clock.mono_at(s(65)), s(5), "it stands still while closed");
        let at = clock.state().closed_at.take().unwrap();
        clock.state().lost += s(65) - at;
        assert_eq!(clock.mono_at(s(66)), s(6), "and moves on without the gap");
    }

    #[test]
    fn closing_twice_keeps_the_first_close() {
        let clock = NodeClock::new(0);
        clock.close_lid();
        let first = clock.state().closed_at;
        std::thread::sleep(Duration::from_millis(5));
        clock.close_lid();
        assert_eq!(clock.state().closed_at, first);
        // The one clock that no lid stops.
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        {
            let (mono, on) = (clock.mono(), clock.continuous().unwrap());
            // Longer than one step of the Windows clock.
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(clock.mono(), mono);
            assert!(clock.continuous().unwrap() > on);
        }
        clock.open_lid();
        assert!(clock.state().closed_at.is_none());
        assert!(clock.closed_real_ms().is_some());
    }
}

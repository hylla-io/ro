//! Time, as the core is given it.

use std::time::Duration;

/// A device's two clocks. The core never reads the system's time itself: an
/// adapter passes one in, and tests pass a simulated one.
///
/// The two clocks differ when a computer sleeps. On macOS the monotonic
/// clock (`std::time::Instant`) stops while the computer is asleep, and the
/// wall clock does not; a lease compares the two to notice a closed lid
/// ([`crate::Lease`]). The wall clock may also step, back or forward, when it
/// is set.
pub trait Clock {
    /// Wall time in milliseconds since 1970.
    fn wall_ms(&self) -> u64;
    /// Time since an arbitrary start that never steps back. It may stand
    /// still while the device sleeps.
    fn mono(&self) -> Duration;
}

impl<C: Clock + ?Sized> Clock for &C {
    fn wall_ms(&self) -> u64 {
        (**self).wall_ms()
    }
    fn mono(&self) -> Duration {
        (**self).mono()
    }
}

/// The system's clocks: `SystemTime` and `Instant`.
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

#[cfg(all(test, feature = "system-clock"))]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_moves_forward() {
        let clock = SystemClock::new();
        let (wall, mono) = (clock.wall_ms(), clock.mono());
        assert!(wall > 1_700_000_000_000);
        assert!(clock.mono() >= mono);
    }
}

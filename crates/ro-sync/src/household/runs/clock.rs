//! The clock a computer runs others' work by: one that goes on through its
//! sleep and that nobody can set ([`hushall::Clock::continuous`]).
//!
//! Only a Mac has one here, `CLOCK_MONOTONIC_RAW`: clock_gettime(3) says that
//! it goes on "while the system is asleep" and is "unaffected by frequency or
//! time adjustments". A virtual machine has none, since its host can stop all its
//! clocks at once; the system says whether it is one (`kern.hv_vmm_present`),
//! and no answer counts as yes. Nor has any other system for now: the one of
//! Windows was never tested through a real sleep. Without this clock the core
//! refuses every start by itself (`no_clock`).

use std::time::Duration;

use hushall::{Clock, SystemClock};

/// This computer's own clocks. A program makes one when it starts and keeps it:
/// the monotonic time counts from then.
#[derive(Clone, Copy, Debug)]
pub struct RunnerClock {
    system: SystemClock,
    /// This is no virtual machine.
    may_run: bool,
}

impl RunnerClock {
    pub fn new() -> Self {
        Self {
            system: SystemClock::new(),
            may_run: may_run(system::in_a_virtual_machine()),
        }
    }
}

impl Default for RunnerClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for RunnerClock {
    fn wall_ms(&self) -> u64 {
        self.system.wall_ms()
    }
    fn mono(&self) -> Duration {
        self.system.mono()
    }
    fn continuous(&self) -> Option<Duration> {
        self.may_run.then(system::continuous).flatten()
    }
}

/// Whether a computer that says `word` of being a virtual machine may run
/// others' work: only one that says it is none. No word is no such word.
fn may_run(word: Option<i32>) -> bool {
    word == Some(0)
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Duration;

    /// The time since some moment before this program started, sleep included.
    pub(super) fn continuous() -> Option<Duration> {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is a valid timespec that lives through the call, and
        // the call writes nothing else.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut time) } != 0 {
            return None;
        }
        let secs = u64::try_from(time.tv_sec).ok()?;
        let nanos = u32::try_from(time.tv_nsec).ok()?;
        Some(Duration::new(secs, nanos))
    }

    /// What the system says of being a virtual machine: 1 in one, 0 in none.
    /// None when it does not say.
    pub(super) fn in_a_virtual_machine() -> Option<i32> {
        let mut word: libc::c_int = -1;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: the name ends in a zero byte; `word` is valid for `size`
        // bytes, `size` says so, and both live through the call. Nothing is set:
        // the new value is null and its length zero.
        let read = unsafe {
            libc::sysctlbyname(
                c"kern.hv_vmm_present".as_ptr(),
                std::ptr::from_mut(&mut word).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (read == 0 && size == std::mem::size_of::<libc::c_int>()).then_some(word)
    }
}

/// No clock of this system is taken to go on through sleep.
#[cfg(not(target_os = "macos"))]
mod system {
    use std::time::Duration;

    pub(super) fn continuous() -> Option<Duration> {
        None
    }

    pub(super) fn in_a_virtual_machine() -> Option<i32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_computer_that_says_it_is_no_virtual_machine_may_run() {
        for (word, may) in [
            (Some(0), true),
            (Some(1), false),
            (Some(2), false),
            (Some(-1), false),
            (None, false),
        ] {
            assert_eq!(may_run(word), may, "{word:?}");
        }
        let clock = RunnerClock {
            may_run: false,
            ..RunnerClock::new()
        };
        assert_eq!(clock.continuous(), None, "it says so by having no clock");
    }

    /// The raw reading: a Mac that runs tests may be a virtual machine.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_macs_continuous_clock_goes_on() {
        let first = system::continuous().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let passed = system::continuous().unwrap().checked_sub(first).unwrap();
        assert!(passed >= Duration::from_millis(19), "{passed:?}");
        let word = system::in_a_virtual_machine();
        assert!(matches!(word, Some(0 | 1)), "it says which: {word:?}");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_system_without_such_a_clock_has_none() {
        assert_eq!(RunnerClock::new().continuous(), None);
    }
}

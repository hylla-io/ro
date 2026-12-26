//! The clock that goes on while the computer sleeps, and that nobody can set:
//! what a runner measures its time by ([`hushall::Clock::continuous`]).
//!
//! Each system has one, and each documents it:
//!
//! - macOS: `CLOCK_MONOTONIC_RAW`. clock_gettime(3): it "increments
//!   monotonically, tracking the time since an arbitrary point like
//!   CLOCK_MONOTONIC", which "will continue to increment while the system is
//!   asleep", and it is "unaffected by frequency or time adjustments". Only
//!   `CLOCK_REALTIME` can be set. (`CLOCK_UPTIME_RAW` stands still in sleep.)
//! - Linux: `CLOCK_BOOTTIME`. clock_gettime(2): "A nonsettable system-wide
//!   clock that is identical to CLOCK_MONOTONIC, except that it also includes
//!   any time that the system is suspended." (There `CLOCK_MONOTONIC_RAW`
//!   does not.)
//! - Windows: `GetTickCount64`. Microsoft's page "Interrupt Time" names it "to
//!   retrieve elapsed time that accounts for sleep or hibernation". Its own page
//!   says that it moves in steps, "typically in the range of 10 milliseconds to
//!   16 milliseconds". Nobody has put a Windows computer to sleep to test it
//!   here, so for now an application takes no others' work on Windows.
//!
//! On any other system there is none here, and the node takes no work for
//! others.
//!
//! The one place in the hushall crates that calls the system directly.
#![allow(unsafe_code)]

use std::time::Duration;

/// The time since some moment before this program started, sleep included.
/// None when the system gives none.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn now() -> Option<Duration> {
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    #[cfg(target_os = "linux")]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid timespec that lives through the call, and the
    // call writes nothing else.
    if unsafe { libc::clock_gettime(CLOCK, &mut time) } != 0 {
        return None;
    }
    let secs = u64::try_from(time.tv_sec).ok()?;
    let nanos = u32::try_from(time.tv_nsec).ok()?;
    Some(Duration::new(secs, nanos))
}

/// The time since some moment before this program started, sleep included.
/// None when the system gives none.
#[cfg(windows)]
pub fn now() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    // SAFETY: the call takes nothing and only returns a number.
    Some(Duration::from_millis(unsafe { GetTickCount64() }))
}

/// No clock of this system is known to go on through sleep, so there is none:
/// a runner here refuses every ask.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn now() -> Option<Duration> {
    None
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
mod tests {
    use super::*;

    #[test]
    fn it_goes_on() {
        let first = now().unwrap();
        std::thread::sleep(Duration::from_millis(40));
        let passed = now().unwrap().checked_sub(first).unwrap();
        // One step of the Windows clock less than that, at most.
        assert!(passed >= Duration::from_millis(23), "{passed:?}");
    }
}

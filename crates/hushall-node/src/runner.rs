//! The counting runner: a real runner of a trivial job. It counts to a
//! number, one step at a time, and checks its lease before every step, as a
//! runner of real work must.

use std::time::Duration;

use hushall::run::{RunState, Stop};
use hushall::{Clock, DeviceId, Ended, Household, Lease};

/// Whether `from` may start work on `me`, read from the device list at the
/// moment the work would start: every computer checks before it starts.
pub fn may_start(
    household: &Household,
    me: &DeviceId,
    from: &DeviceId,
) -> Result<(), &'static str> {
    if household.is_removed(me) {
        return Err("this computer was removed");
    }
    if household.is_removed(from) {
        return Err("that device was removed");
    }
    if !household.is_member(from) {
        return Err("that device is not in the household");
    }
    if !household.granted(me, from) {
        return Err("that device may not start work here");
    }
    Ok(())
}

/// One attempt's count.
#[derive(Debug)]
pub struct Attempt {
    lease: Lease,
    count: u64,
    done: u64,
}

impl Attempt {
    /// An attempt that counts to `count`, with a lease of `lease` from now.
    pub fn start(clock: &dyn Clock, lease: Duration, count: u64) -> Self {
        Self {
            lease: Lease::start(clock, lease),
            count,
            done: 0,
        }
    }

    /// Steps taken.
    pub fn done(&self) -> u64 {
        self.done
    }

    /// The next step, if the lease still holds: the state after it.
    pub fn step(&mut self, clock: &dyn Clock) -> RunState {
        match self.lease.renew(clock) {
            Err(Ended::Slept) => RunState::Stopped(Stop::Slept),
            Err(Ended::Expired) => RunState::Stopped(Stop::LeaseEnded),
            Ok(()) => {
                self.done += 1;
                if self.done >= self.count {
                    RunState::Done
                } else {
                    RunState::Running
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use hushall::sim::SimClock;
    use hushall::{DeviceField, Hlc, Key};
    use serde_json::json;

    use super::*;

    const LEASE: Duration = Duration::from_secs(2);
    const STEP: Duration = Duration::from_millis(100);

    #[test]
    fn it_counts_while_awake_and_stops_as_slept_when_it_wakes_past_its_lease() {
        let clock = SimClock::at(1_766_400_000_000);
        let mut attempt = Attempt::start(&clock, LEASE, 3);
        clock.pass(STEP);
        assert_eq!(attempt.step(&clock), RunState::Running);
        clock.pass(STEP);
        assert_eq!(attempt.step(&clock), RunState::Running);
        clock.pass(STEP);
        assert_eq!(attempt.step(&clock), RunState::Done);

        let mut attempt = Attempt::start(&clock, LEASE, 100);
        clock.pass(STEP);
        assert_eq!(attempt.step(&clock), RunState::Running);
        // The lid closes for ten seconds.
        clock.sleep(Duration::from_secs(10));
        assert_eq!(attempt.step(&clock), RunState::Stopped(Stop::Slept));
        clock.pass(STEP);
        assert_eq!(
            attempt.step(&clock),
            RunState::Stopped(Stop::Slept),
            "it stays stopped"
        );
        assert_eq!(attempt.done(), 1);

        // Awake but stalled past the lease.
        let mut attempt = Attempt::start(&clock, LEASE, 100);
        clock.pass(Duration::from_secs(3));
        assert_eq!(attempt.step(&clock), RunState::Stopped(Stop::LeaseEnded));
    }

    #[test]
    fn work_starts_only_for_a_member_that_holds_a_grant() {
        let id = |text: &str| DeviceId::new(text).unwrap();
        let (studio, iphone, air, stranger) =
            (id("studio"), id("iphone"), id("air"), id("stranger"));
        let mut h = Household::new();
        let mut hlc = Hlc::default();
        let mut put = |by: &DeviceId, key, value| {
            h.write(by, &mut hlc, 1_000, key, value).unwrap();
        };
        for device in [&studio, &iphone, &air] {
            put(
                &studio,
                Key::Device(device.clone(), DeviceField::Joined),
                json!(true),
            );
        }
        put(
            &studio,
            Key::Grant {
                by: studio.clone(),
                to: iphone.clone(),
            },
            json!(true),
        );
        let mut removed = h.clone();
        removed
            .write(
                &iphone,
                &mut hlc,
                2_000,
                Key::Device(iphone.clone(), DeviceField::Removed),
                json!(true),
            )
            .unwrap();
        let mut studio_gone = h.clone();
        studio_gone
            .write(
                &air,
                &mut hlc,
                2_000,
                Key::Device(studio.clone(), DeviceField::Removed),
                json!(true),
            )
            .unwrap();
        let cases: [(&str, &Household, &DeviceId, Result<(), &str>); 6] = [
            ("a member with a grant", &h, &iphone, Ok(())),
            ("itself", &h, &studio, Ok(())),
            (
                "a member with no grant",
                &h,
                &air,
                Err("that device may not start work here"),
            ),
            (
                "a device that never joined",
                &h,
                &stranger,
                Err("that device is not in the household"),
            ),
            (
                "a removed device",
                &removed,
                &iphone,
                Err("that device was removed"),
            ),
            (
                "this computer was removed",
                &studio_gone,
                &iphone,
                Err("this computer was removed"),
            ),
        ];
        for (name, household, from, expected) in cases {
            assert_eq!(may_start(household, &studio, from), expected, "{name}");
        }
    }
}

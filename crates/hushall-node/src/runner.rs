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
    use hushall::testkit::{at, id, Kit};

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
        let (studio, iphone, air, stranger) =
            (id("studio"), id("iphone"), id("air"), id("stranger"));
        let kit = Kit::new("studio");
        let joined = vec![
            kit.founding(1_000),
            kit.admit("iphone", "iphone", at(1_001, 0, "studio")),
            kit.admit("air", "mac", at(1_002, 0, "studio")),
            kit.signed(
                hushall::Key::Grant {
                    by: studio.clone(),
                    to: iphone.clone(),
                },
                serde_json::json!(true),
                at(1_003, 0, "studio"),
            ),
            kit.signed(
                hushall::Key::Grant {
                    by: air.clone(),
                    to: iphone.clone(),
                },
                serde_json::json!(true),
                at(1_004, 0, "air"),
            ),
        ];
        let h = kit.with("studio", joined.clone());
        let with = |more: hushall::Record| kit.with("studio", joined.iter().cloned().chain([more]));
        let removed = with(kit.remove("iphone", at(2_000, 0, "studio")));
        let left = with(kit.leave("iphone", 2_000));
        let air_gone = with(kit.remove("air", at(2_000, 0, "studio")));
        type Case<'a> = (
            &'a str,
            &'a Household,
            &'a DeviceId,
            &'a DeviceId,
            Result<(), &'a str>,
        );
        let cases: [Case<'_>; 8] = [
            ("a member with a grant", &h, &studio, &iphone, Ok(())),
            ("itself", &h, &studio, &studio, Ok(())),
            (
                "a member with no grant",
                &h,
                &studio,
                &air,
                Err("that device may not start work here"),
            ),
            (
                "a device that never joined",
                &h,
                &studio,
                &stranger,
                Err("that device is not in the household"),
            ),
            (
                "a removed device",
                &removed,
                &studio,
                &iphone,
                Err("that device was removed"),
            ),
            (
                "a device that left",
                &left,
                &studio,
                &iphone,
                Err("that device was removed"),
            ),
            ("another computer, with a grant", &h, &air, &iphone, Ok(())),
            (
                "this computer was removed",
                &air_gone,
                &air,
                &iphone,
                Err("this computer was removed"),
            ),
        ];
        for (name, household, me, from, expected) in cases {
            assert_eq!(may_start(household, me, from), expected, "{name}");
        }
    }
}

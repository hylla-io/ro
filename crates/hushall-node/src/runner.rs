//! The counting runner: a real runner of a trivial job. It counts to a
//! number, one step at a time, each at a price, and asks its hold before
//! every step, as a runner of real work must.

use hushall::remote::{Contact, Hold};
use hushall::run::{RunState, Stop};
use hushall::{Clock, Household};

/// What one step costs, in millionths of a US dollar.
pub const STEP_MICRO_USD: u64 = 1_000;

/// One attempt's count.
#[derive(Debug)]
pub struct Attempt {
    /// None for work this device does for itself: it never stops for being
    /// alone, and has no end and no cap.
    held: Option<(Hold, u64)>,
    stopped: Option<Stop>,
    count: u64,
    done: u64,
}

impl Attempt {
    /// An attempt that counts to `count` for this device itself.
    pub fn own(count: u64) -> Self {
        Self {
            held: None,
            stopped: None,
            count,
            done: 0,
        }
    }

    /// An attempt that counts to `count` for another device, under `hold`,
    /// with `micro_usd` set aside for it.
    pub fn remote(hold: Hold, micro_usd: u64, count: u64) -> Self {
        Self {
            held: Some((hold, micro_usd)),
            ..Self::own(count)
        }
    }

    /// Steps taken.
    pub fn done(&self) -> u64 {
        self.done
    }

    /// What the steps taken cost.
    pub fn spent(&self) -> u64 {
        self.done.saturating_mul(STEP_MICRO_USD)
    }

    /// Another device's own word that it is there ([`Hold::heard`]).
    pub fn heard(&mut self, clock: &dyn Clock, household: &Household, contact: &Contact) {
        if let Some((hold, _)) = &mut self.held {
            hold.heard(clock, household, contact);
        }
    }

    /// The person's word: it stops before its next step.
    pub fn cancel(&mut self) {
        match &mut self.held {
            Some((hold, _)) => hold.stop(Stop::Cancelled),
            None => self.stopped = Some(Stop::Cancelled),
        }
    }

    /// The next step, if the hold still allows one, there is money for it
    /// and nobody stopped it: the state after it. Only a contact renews the
    /// hold; a step never does.
    pub fn step(&mut self, clock: &dyn Clock, household: &Household) -> RunState {
        let after = self.spent().saturating_add(STEP_MICRO_USD);
        if let Some((hold, micro_usd)) = &mut self.held {
            let held = hold.check(clock, household);
            if held.is_ok() && after > *micro_usd {
                hold.stop(Stop::Spent);
            }
            self.stopped = hold.check(clock, household).err();
        }
        if let Some(why) = self.stopped {
            return RunState::Stopped(why);
        }
        self.done += 1;
        if self.done >= self.count {
            RunState::Done
        } else {
            RunState::Running
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hushall::remote::{body_hash, take, Answer, Desk, Here, Terms, MIN_RUN_MICRO_USD};
    use hushall::run::{Ask, Limits, RunId, Start, PROTOCOL};
    use hushall::sim::SimClock;
    use hushall::testkit::{at, id, Kit, MemoryLedger, Settings};
    use hushall::{Key, Record, Thing};
    use serde_json::json;

    use super::*;

    const STEP: Duration = Duration::from_millis(100);
    const START: u64 = 1_766_400_000_000;

    fn terms() -> Terms {
        Terms {
            alone_after: Duration::from_secs(2),
            run_end: Duration::from_secs(60),
            ..Terms::default()
        }
    }

    /// Studio lets the iPhone start work on it, which chose it.
    fn household() -> Household {
        let kit = Kit::new("studio");
        let work = Thing::new("room.agent", "work").unwrap();
        let grant = Key::Grant {
            by: id("studio"),
            to: id("iphone"),
        };
        let runner = Key::Runner(work).own(&id("iphone"));
        kit.with(
            "studio",
            [
                kit.founding(1_000),
                kit.admit("iphone", "iphone", at(1_001, 0, "studio")),
                kit.signed(grant, json!(true), at(1_002, 0, "studio")),
                kit.signed(runner, json!(id("studio").as_str()), at(1_003, 0, "iphone")),
            ],
        )
    }

    fn here<'a>(
        household: &'a Household,
        me: &'a hushall::DeviceId,
        clock: &'a SimClock,
        terms: &'a Terms,
        host: &'a Settings,
    ) -> Here<'a> {
        Here {
            household,
            me,
            clock,
            now_ms: clock.wall_ms(),
            terms,
            host,
        }
    }

    fn says(key: Key, value: &impl serde::Serialize, wall_ms: u64) -> Record {
        let value = serde_json::to_value(value).unwrap();
        Kit::new("studio").signed(key, value, at(wall_ms, 0, "iphone"))
    }

    /// Studio took it from the iPhone, by the two messages it takes.
    fn attempt(clock: &SimClock, micro_usd: u64, count: u64) -> Attempt {
        let (h, me, terms, host) = (household(), id("studio"), terms(), Settings::default());
        let here = here(&h, &me, clock, &terms, &host);
        let (mut ledger, mut desk) = (MemoryLedger::default(), Desk::default());
        let mut takes = |ask: &Ask| {
            let key = Key::Ask {
                asker: id("iphone"),
                runner: id("studio"),
                run: RunId::new("r1").unwrap(),
            };
            let ask = says(key, ask, clock.wall_ms());
            take(&mut ledger, &mut desk, &here, &id("iphone"), &ask, b"").unwrap()
        };
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt: 1,
            body_sha256: body_hash(b""),
        };
        let Answer::Ready(ready) = takes(&prepare) else {
            panic!("no token");
        };
        let start = Ask::Start(Start {
            v: PROTOCOL,
            attempt: 1,
            thing: Thing::new("room.agent", "work").unwrap(),
            kind: "count".into(),
            body_sha256: body_hash(b""),
            limits: Limits {
                micro_usd: micro_usd.max(MIN_RUN_MICRO_USD),
                end_ms: 60_000,
            },
            token: ready.token,
            times: ready.times,
        });
        let Answer::Start(started) = takes(&start) else {
            panic!("it did not start");
        };
        Attempt::remote(started.hold, micro_usd, count)
    }

    /// The iPhone is there, says its own signed word.
    fn hears(attempt: &mut Attempt, clock: &SimClock, h: &Household) {
        let key = Key::Near {
            from: id("iphone"),
            to: id("studio"),
        };
        let word = says(key, &true, clock.wall_ms());
        let (me, terms, host) = (id("studio"), terms(), Settings::default());
        let here = here(h, &me, clock, &terms, &host);
        let contact = Desk::default().contact(&here, &word).unwrap();
        attempt.heard(clock, h, &contact);
    }

    #[test]
    fn it_counts_and_stops_for_each_reason() {
        let h = household();
        let clock = SimClock::at(START);
        let mut done = attempt(&clock, 1_000_000, 3);
        for state in [RunState::Running, RunState::Running, RunState::Done] {
            clock.pass(STEP);
            assert_eq!(done.step(&clock, &h), state);
        }
        assert_eq!(done.spent(), 3 * STEP_MICRO_USD);

        type Case = (&'static str, u64, fn(&SimClock, &mut Attempt), Stop);
        let cases: [Case; 4] = [
            (
                "the lid closes for ten seconds",
                1_000_000,
                |clock, _| clock.sleep(Duration::from_secs(10)),
                Stop::Slept,
            ),
            (
                "awake, but it hears nobody",
                1_000_000,
                |clock, _| clock.pass(Duration::from_secs(2)),
                Stop::Alone,
            ),
            (
                "no money for a second step",
                STEP_MICRO_USD,
                |_, _| {},
                Stop::Spent,
            ),
            (
                "the person stops it",
                1_000_000,
                |_, attempt| attempt.cancel(),
                Stop::Cancelled,
            ),
        ];
        for (name, micro_usd, happen, why) in cases {
            let clock = SimClock::at(START);
            let mut attempt = attempt(&clock, micro_usd, 100);
            clock.pass(STEP);
            assert_eq!(attempt.step(&clock, &h), RunState::Running, "{name}");
            happen(&clock, &mut attempt);
            assert_eq!(attempt.step(&clock, &h), RunState::Stopped(why), "{name}");
            hears(&mut attempt, &clock, &h);
            assert_eq!(attempt.step(&clock, &h), RunState::Stopped(why), "{name}");
            assert_eq!(attempt.done(), 1, "{name}: it stays stopped");
        }
    }

    #[test]
    fn its_steps_do_not_keep_it_going_but_a_contact_does() {
        let h = household();
        for (heard, state) in [
            (true, RunState::Running),
            (false, RunState::Stopped(Stop::Alone)),
        ] {
            let clock = SimClock::at(START);
            let mut attempt = attempt(&clock, 1_000_000, 100_000);
            let mut last = RunState::Running;
            for _ in 0..50 {
                clock.pass(STEP);
                if heard {
                    hears(&mut attempt, &clock, &h);
                }
                last = attempt.step(&clock, &h);
            }
            assert_eq!(last, state, "heard: {heard}");
        }
    }

    #[test]
    fn its_own_work_never_stops_for_being_alone() {
        let (h, clock) = (household(), SimClock::at(START));
        let mut attempt = Attempt::own(100);
        clock.pass(STEP);
        assert_eq!(attempt.step(&clock, &h), RunState::Running);
        clock.pass(Duration::from_secs(3_600));
        clock.sleep(Duration::from_secs(3_600));
        assert_eq!(attempt.step(&clock, &h), RunState::Running);
        attempt.cancel();
        let cancelled = RunState::Stopped(Stop::Cancelled);
        assert_eq!(attempt.step(&clock, &h), cancelled);
    }
}

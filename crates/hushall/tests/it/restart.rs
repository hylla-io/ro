//! Room "work" runs on Studio and falls back to Air. The iPhone asks Studio
//! to run it; then Studio's lid closes, or it is cut off from everyone, or
//! from the iPhone alone. Studio stops by itself, and says so once it is
//! heard again. The iPhone starts the run again only when Studio said it is
//! over, or when it must be: two attempts never act at the same time.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use hushall::remote::{
    body_hash, end, heard, take, Answer, Asked, Desk, Heard, Here, Hold, Terms, MIN_RUN_MICRO_USD,
};
use hushall::run::{self, Limits, RunId, RunState, Stop, PROTOCOL};
use hushall::sim::{Rng, SimClock, SimNet};
use hushall::testkit::{id, signer, Kit, MemoryLedger, Settings, LABEL};
use hushall::{
    choose, Ask, Clock, DeviceField, DeviceId, Hlc, Household, Key, Live, Record, Stamp, Thing,
};
use serde::Serialize;
use serde_json::json;

const START_MS: u64 = 1_766_400_000_000;
const END: Duration = Duration::from_secs(300);
const TERMS: Terms = Terms {
    alone_after: Duration::from_secs(60),
    run_end: END,
    fresh_for: Duration::from_secs(30),
    longest_step: Duration::from_secs(5),
};
const BODY: &[u8] = b"Compare these three vendors";
const COMPUTERS: [&str; 2] = ["studio", "air"];
const DEVICES: [&str; 3] = ["studio", "air", "iphone"];

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

fn household() -> Household {
    let mut h = Kit::new("studio").household("studio");
    let mut hlc = Hlc::default();
    let mut put = |me: &str, key: Key, value| {
        h.write_as(&signer(me), &mut hlc, START_MS, key, value)
            .unwrap();
    };
    for device in DEVICES {
        put(
            "studio",
            Key::Device(id(device), DeviceField::Joined),
            json!({"kind": if device == "iphone" { "iphone" } else { "mac" }}),
        );
    }
    for by in COMPUTERS {
        let grant = Key::Grant {
            by: id(by),
            to: id("iphone"),
        };
        put(by, grant, json!(true));
    }
    let own = |key: Key| key.own(&id("iphone"));
    put(
        "iphone",
        own(Key::Runner(work())),
        json!(id("studio").as_str()),
    );
    put(
        "iphone",
        own(Key::Fallback(work())),
        json!({"order": [id("air").as_str()]}),
    );
    h
}

/// `key` = `value` as the device named `by` signs it now.
fn says(h: &Household, by: &str, key: Key, value: serde_json::Value, wall_ms: u64) -> Record {
    let at = Stamp {
        wall_ms,
        n: 0,
        by: id(by),
    };
    let root = h.trust().root.as_ref().unwrap();
    signer(by).sign(LABEL, root.id(), key, value, at)
}

/// One computer that runs others' work.
#[derive(Default)]
struct Runner {
    ledger: MemoryLedger,
    desk: Desk,
}

impl Runner {
    /// What the computer `me` does about an ask of the iPhone's.
    fn takes(&mut self, h: &Household, me: &str, clock: &SimClock, ask: &Record) -> Answer {
        let here = Here {
            household: h,
            me: &id(me),
            clock,
            now_ms: clock.wall_ms(),
            terms: &TERMS,
            host: &Settings::default(),
        };
        let from = id("iphone");
        take(&mut self.ledger, &mut self.desk, &here, &from, ask, BODY).unwrap()
    }

    fn state(&self, attempt: u32) -> RunState {
        let mut rows = self.ledger.rows.iter();
        let row = rows.find(|row| row.attempt == attempt).unwrap();
        row.state.clone()
    }
}

/// What `by` says to the iPhone of `value`.
fn answers(h: &Household, by: &str, run: &RunId, value: &impl Serialize, wall_ms: u64) -> Record {
    let key = Key::Ran {
        runner: id(by),
        asker: id("iphone"),
        run: run.clone(),
    };
    says(h, by, key, serde_json::to_value(value).unwrap(), wall_ms)
}

/// One attempt on one computer.
struct Attempt {
    on: &'static str,
    number: u32,
    hold: Hold,
    over: bool,
    steps: Vec<u64>,
}

/// What happens to Studio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Trouble {
    /// Its lid closes.
    Lid,
    /// It hears nobody, awake.
    Cut,
    /// It hears Air, but not the iPhone.
    CutFromTheAsker,
}

/// Each attempt's computer, its steps (in seconds since the start) and its
/// state at the end.
type Told = Vec<(&'static str, Vec<u64>, RunState)>;

/// One run of the scenario. Every message is signed and goes through the
/// runner's and the asker's own checks.
fn run(seed: u64) -> (Trouble, u64, Told) {
    let mut rng = Rng::new(seed);
    let h = household();
    let net = SimNet::new(seed);
    let (iphone, studio, air) = (id("iphone"), id("studio"), id("air"));
    let clocks: BTreeMap<&str, SimClock> = DEVICES
        .into_iter()
        .map(|d| (d, SimClock::at(START_MS + rng.below(5_000))))
        .collect();
    for computer in COMPUTERS {
        net.listen(id(computer), Box::new(|_, _, _| Ok(Vec::new())));
    }
    let trouble = match rng.below(3) {
        0 => Trouble::Lid,
        1 => Trouble::Cut,
        _ => Trouble::CutFromTheAsker,
    };
    let step = 1 + rng.below(5);
    let from = 10 + rng.below(100);
    // A third are short ones, inside the hold.
    let longest = if rng.below(3) == 0 { 35 } else { 600 };
    let to = from + 20 + rng.below(longest);

    let run_id = RunId::new("r1").unwrap();
    let limits = Limits {
        micro_usd: MIN_RUN_MICRO_USD,
        end_ms: u64::try_from(END.as_millis()).unwrap(),
    };
    let needs = BTreeSet::new();
    let mut runners: BTreeMap<&str, Runner> = COMPUTERS
        .into_iter()
        .map(|c| (c, Runner::default()))
        .collect();
    let asks = |to: &str, ask: &run::Ask| {
        let key = Key::Ask {
            asker: id("iphone"),
            runner: id(to),
            run: run_id.clone(),
        };
        let wall_ms = clocks["iphone"].wall_ms();
        says(
            &h,
            "iphone",
            key,
            serde_json::to_value(ask).unwrap(),
            wall_ms,
        )
    };
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut asked: Option<Asked> = None;

    for t in 0..=900u64 {
        if t == from {
            match trouble {
                Trouble::Lid => net.sleep(&studio),
                Trouble::Cut => {
                    net.cut(&studio, &iphone);
                    net.cut(&studio, &air);
                }
                Trouble::CutFromTheAsker => net.cut(&studio, &iphone),
            }
        }
        if t == to {
            net.heal_all();
        }
        if t > 0 {
            for (device, clock) in &clocks {
                if net.is_asleep(&id(device)) {
                    clock.sleep(Duration::from_secs(1));
                } else {
                    clock.pass(Duration::from_secs(1));
                }
            }
        }
        // Each computer hears every device it can reach, or that reaches it.
        // Awake, it asks its hold before each step.
        for attempt in attempts.iter_mut().filter(|a| !a.over) {
            let (me, clock) = (id(attempt.on), &clocks[attempt.on]);
            if net.is_asleep(&me) {
                continue;
            }
            for other in DEVICES {
                if net.reachable(&id(other), &me) || net.reachable(&me, &id(other)) {
                    let key = Key::Near {
                        from: id(other),
                        to: me.clone(),
                    };
                    let word = says(&h, other, key, json!(true), clocks[other].wall_ms());
                    let here = Here {
                        household: &h,
                        me: &me,
                        clock,
                        now_ms: clock.wall_ms(),
                        terms: &TERMS,
                        host: &Settings::default(),
                    };
                    let desk = &mut runners.get_mut(attempt.on).unwrap().desk;
                    if let Some(contact) = desk.contact(&here, &word) {
                        attempt.hold.heard(clock, &h, &contact);
                    }
                }
            }
            if !t.is_multiple_of(step) {
                continue;
            }
            match attempt.hold.check(clock, &h) {
                Ok(()) => attempt.steps.push(t),
                Err(why) => {
                    attempt.over = true;
                    let at = (&iphone, &run_id, attempt.number);
                    let Runner { ledger, desk } = runners.get_mut(attempt.on).unwrap();
                    end(ledger, desk, at, RunState::Stopped(why), Some(0), None).unwrap();
                }
            }
        }
        // The iPhone asks after the newest attempt every ten seconds.
        if !t.is_multiple_of(10) {
            continue;
        }
        let phone = &clocks["iphone"];
        if let Some(asked) = &mut asked {
            let on = attempts.last().unwrap().on;
            if net.reachable(&iphone, &id(on)) {
                let read = asks(
                    on,
                    &run::Ask::Read {
                        attempt: asked.attempt(),
                        result: false,
                    },
                );
                let clock = &clocks[on];
                let told = runners.get_mut(on).unwrap().takes(&h, on, clock, &read);
                let (Answer::Tell(row) | Answer::Stop(row)) = told else {
                    panic!("seed {seed}: {on} says nothing");
                };
                let ran = answers(&h, on, &run_id, &row.ran(), clock.wall_ms());
                asked.take(phone, &h, &iphone, &ran);
            }
            // A run that took all its time is not started again.
            if asked.state() == Some(&RunState::Stopped(Stop::OutOfTime)) {
                continue;
            }
        }
        if asked
            .as_ref()
            .is_some_and(|a| a.may_start_again(phone).is_err())
        {
            continue;
        }
        let live: BTreeMap<DeviceId, Live> = COMPUTERS
            .map(|d| {
                let up = net.reachable(&iphone, &id(d));
                let live = if up {
                    Live::Up(BTreeSet::new())
                } else {
                    Live::Down
                };
                (id(d), live)
            })
            .into();
        let ask = Ask {
            thing: &work(),
            asker: &iphone,
            needs: &needs,
        };
        let chosen = choose(&h, ask, &live).unwrap().device;
        let on = COMPUTERS.into_iter().find(|c| id(c) == chosen).unwrap();
        let number = asked.as_ref().map_or(0, Asked::attempt) + 1;
        // Its two calls: the token, then the start signed with it.
        let clock = &clocks[on];
        let runner = runners.get_mut(on).unwrap();
        let prepare = run::Ask::Prepare {
            v: PROTOCOL,
            attempt: number,
            body_sha256: body_hash(BODY),
        };
        let taken = runner.takes(&h, on, clock, &asks(on, &prepare));
        let Answer::Ready(ready) = taken else {
            panic!("seed {seed}: {on} answered {taken:?}");
        };
        let ready = answers(&h, on, &run_id, &ready, clock.wall_ms());
        let at = (&chosen, &run_id, number);
        let Some(Heard::Ready(prepared)) = heard(&h, &iphone, at, &ready) else {
            panic!("seed {seed}: the iPhone cannot use {ready:?}");
        };
        let start = prepared.start(work(), "chat".into(), body_hash(BODY), limits);
        let start = asks(on, &run::Ask::Start(start));
        let taken = runner.takes(&h, on, clock, &start);
        asked = Asked::signed(phone, &prepared, start);
        let Answer::Start(started) = taken else {
            panic!("seed {seed}: {on} answered {taken:?}");
        };
        attempts.push(Attempt {
            on,
            number,
            hold: started.hold,
            over: false,
            steps: Vec::new(),
        });
    }

    // Two attempts never act at once: each attempt's steps end before the
    // next one's begin.
    for pair in attempts.windows(2) {
        if let (Some(last), Some(first)) = (pair[0].steps.last(), pair[1].steps.first()) {
            assert!(
                last < first,
                "seed {seed}, {trouble:?}: attempt {} acted at {last}, the next began at {first}",
                pair[0].number,
            );
        }
    }
    let told = attempts
        .into_iter()
        .map(|a| {
            let state = runners[a.on].state(a.number);
            (a.on, a.steps, state)
        })
        .collect();
    (trouble, to - from, told)
}

#[test]
fn a_run_starts_again_only_once_the_computer_before_has_stopped() {
    let mut seen: BTreeMap<(Trouble, &str), u32> = BTreeMap::new();
    for seed in 0..100 {
        let (trouble, lasted, attempts) = run(seed);
        let on: Vec<&str> = attempts.iter().map(|(on, ..)| *on).collect();
        let first = &attempts[0].2;
        let case = format!("seed {seed}, {trouble:?} for {lasted} s: {on:?}, {first:?}");
        let stop = match trouble {
            Trouble::Lid => Stop::Slept,
            Trouble::Cut => Stop::Alone,
            Trouble::CutFromTheAsker => Stop::OutOfTime,
        };
        match on.as_slice() {
            // It goes on through a short trouble, and as long as it hears
            // another device, until its time is out.
            ["studio"] => {
                assert_eq!(*first, RunState::Stopped(Stop::OutOfTime), "{case}");
                assert!(
                    lasted <= 65 || trouble == Trouble::CutFromTheAsker,
                    "{case}"
                );
                *seen.entry((trouble, "went on")).or_default() += 1;
            }
            // It stopped by itself and said so when it was back.
            ["studio", "studio"] => {
                assert_eq!(*first, RunState::Stopped(stop), "{case}");
                assert_ne!(trouble, Trouble::CutFromTheAsker, "{case}");
                *seen.entry((trouble, "again here")).or_default() += 1;
            }
            // It was not back when its time must have been out.
            ["studio", "air"] => {
                assert_eq!(*first, RunState::Stopped(stop), "{case}");
                assert!(attempts[1].1[0] >= 335, "{case}");
                *seen.entry((trouble, "next")).or_default() += 1;
            }
            _ => panic!("{case}"),
        }
    }
    // Every way it can go was met.
    for (trouble, how) in [
        (Trouble::Lid, "went on"),
        (Trouble::Lid, "again here"),
        (Trouble::Lid, "next"),
        (Trouble::Cut, "went on"),
        (Trouble::Cut, "again here"),
        (Trouble::Cut, "next"),
        (Trouble::CutFromTheAsker, "went on"),
        (Trouble::CutFromTheAsker, "next"),
    ] {
        assert!(
            seen.contains_key(&(trouble, how)),
            "{trouble:?} {how}: {seen:?}"
        );
    }
}

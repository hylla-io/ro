//! Room "work" runs on Studio and falls back to Air. The iPhone starts a run;
//! Studio's lid closes. After the takeover time the iPhone starts the run
//! again on Air. When Studio wakes, its lease has ended and it stops before
//! another step: two attempts never act at the same time.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use hushall::run::{RunEvent, RunState, Stop};
use hushall::sim::{Rng, SimClock, SimNet};
use hushall::testkit::{id, name_of, signer, Kit};
use hushall::{
    choose, takeover_after, Ask, Clock, DeviceField, DeviceId, Ended, Hlc, Household, Key, Lease,
    Live, Thing,
};
use serde_json::json;

const START_MS: u64 = 1_766_400_000_000;
const LEASE: Duration = Duration::from_secs(60);

fn household(work: &Thing) -> Household {
    let mut h = Kit::new("studio").household("studio");
    let mut hlc = Hlc::default();
    let mut put = |me: &str, key: Key, value| {
        h.write_as(&signer(me), &mut hlc, START_MS, key, value)
            .unwrap();
    };
    for device in ["studio", "air", "iphone"] {
        put(
            "studio",
            Key::Device(id(device), DeviceField::Joined),
            json!({"kind": if device == "iphone" { "iphone" } else { "mac" }}),
        );
    }
    put(
        "studio",
        Key::Grant {
            by: id("studio"),
            to: id("iphone"),
        },
        json!(true),
    );
    put(
        "air",
        Key::Grant {
            by: id("air"),
            to: id("iphone"),
        },
        json!(true),
    );
    put(
        "iphone",
        Key::Runner(work.clone()),
        json!(id("studio").as_str()),
    );
    put(
        "iphone",
        Key::Fallback(work.clone()),
        json!({"order": [id("air").as_str()]}),
    );
    // The iPhone lets its work go to both.
    for to in ["studio", "air"] {
        put(
            "iphone",
            Key::Send {
                by: id("iphone"),
                to: id(to),
            },
            json!(true),
        );
    }
    h
}

/// One attempt on one computer.
struct Attempt {
    on: DeviceId,
    number: u32,
    lease: Lease,
    stopped: Option<Stop>,
    steps: Vec<u64>,
}

/// One run of the scenario; returns each attempt's computer, its steps (in
/// seconds since the start) and how it stopped.
fn run(seed: u64) -> Vec<(String, Vec<u64>, Option<Stop>)> {
    let mut rng = Rng::new(seed);
    let work = Thing::new("room.agent", "work").unwrap();
    let h = household(&work);
    let net = SimNet::new(seed);
    let clocks: BTreeMap<DeviceId, SimClock> = ["studio", "air", "iphone"]
        .into_iter()
        .map(|d| (id(d), SimClock::at(START_MS + rng.below(5_000))))
        .collect();
    for computer in ["studio", "air"] {
        net.listen(id(computer), Box::new(|_, _, _| Ok(Vec::new())));
    }
    let step = Duration::from_secs(1 + rng.below(5));
    let close_at = 10 + rng.below(100);
    // From a nap shorter than the lease to ten minutes.
    let wake_at = close_at + 20 + rng.below(600);
    let (iphone, studio) = (id("iphone"), id("studio"));
    let needs = BTreeSet::new();
    let probe = |net: &SimNet| -> BTreeMap<DeviceId, Live> {
        ["studio", "air"]
            .into_iter()
            .map(|d| {
                let live = if net.reachable(&iphone, &id(d)) {
                    Live::Up(BTreeSet::new())
                } else {
                    Live::Down
                };
                (id(d), live)
            })
            .collect()
    };
    let start = |on: DeviceId, number: u32, clocks: &BTreeMap<DeviceId, SimClock>| Attempt {
        lease: Lease::start(&clocks[&on], LEASE),
        on,
        number,
        stopped: None,
        steps: Vec::new(),
    };

    let chosen = choose(
        &h,
        Ask {
            thing: &work,
            asker: &iphone,
            needs: &needs,
        },
        &probe(&net),
    )
    .unwrap();
    assert_eq!(chosen.device, studio);
    let mut attempts = vec![start(chosen.device, 1, &clocks)];
    let mut last_heard = clocks[&iphone].mono();
    let takeover = takeover_after(LEASE, step);

    for t in 1..=900u64 {
        if t == close_at {
            net.sleep(&studio);
        }
        if t == wake_at {
            net.wake(&studio);
        }
        for (device, clock) in &clocks {
            if net.is_asleep(device) {
                clock.sleep(Duration::from_secs(1));
            } else {
                clock.pass(Duration::from_secs(1));
            }
        }
        // Each awake computer checks its lease before each step.
        for attempt in attempts.iter_mut().filter(|a| a.stopped.is_none()) {
            if net.is_asleep(&attempt.on) || !t.is_multiple_of(step.as_secs()) {
                continue;
            }
            let clock = &clocks[&attempt.on];
            match attempt.lease.renew(clock) {
                Ok(()) => attempt.steps.push(t),
                Err(Ended::Slept) => attempt.stopped = Some(Stop::Slept),
                Err(Ended::Expired) => attempt.stopped = Some(Stop::LeaseEnded),
            }
        }
        // The iPhone follows the newest attempt.
        let latest = attempts.last().unwrap();
        let phone = &clocks[&iphone];
        if net.reachable(&iphone, &latest.on) && latest.stopped.is_none() {
            last_heard = phone.mono();
        }
        let stopped_here = net.reachable(&iphone, &latest.on) && latest.stopped.is_some();
        if stopped_here || phone.mono() - last_heard >= takeover {
            let found = choose(
                &h,
                Ask {
                    thing: &work,
                    asker: &iphone,
                    needs: &needs,
                },
                &probe(&net),
            );
            if let Ok(chosen) = found {
                if chosen.device != latest.on || latest.stopped.is_some() {
                    let number = latest.number + 1;
                    attempts.push(start(chosen.device, number, &clocks));
                    last_heard = phone.mono();
                }
            }
        }
    }

    // Two attempts never act at once: each attempt's steps end before the
    // next one's begin.
    for pair in attempts.windows(2) {
        let (old, new) = (&pair[0], &pair[1]);
        if let (Some(last), Some(first)) = (old.steps.last(), new.steps.first()) {
            assert!(
                last < first,
                "seed {seed}: attempt {} acted at {last}, attempt {} began at {first}",
                old.number,
                new.number
            );
        }
        // An event from the replaced attempt is stale to the iPhone.
        let event = RunEvent {
            run_id: "r1".into(),
            attempt: old.number,
            seq: old.steps.len() as u64,
            state: RunState::Stopped(old.stopped.unwrap_or(Stop::Replaced)),
        };
        assert!(event.is_stale(new.number));
    }
    attempts
        .into_iter()
        .map(|a| (name_of(&a.on).unwrap_or_default(), a.steps, a.stopped))
        .collect()
}

#[test]
fn a_run_starts_again_on_the_fallback_and_the_sleeper_stops_on_waking() {
    let mut restarted = 0;
    for seed in 0..200 {
        let attempts = run(seed);
        let on: Vec<&str> = attempts.iter().map(|(on, ..)| on.as_str()).collect();
        match on.as_slice() {
            // A nap shorter than the takeover: Studio goes on.
            ["studio"] => assert_eq!(attempts[0].2, None, "seed {seed}"),
            // Studio woke just past its lease, before the takeover time: the
            // iPhone saw it stop and started again on Studio itself.
            ["studio", "studio"] => assert_eq!(attempts[0].2, Some(Stop::Slept), "seed {seed}"),
            ["studio", "air"] => {
                restarted += 1;
                // Studio woke within the 15 minutes and stopped: it slept.
                assert_eq!(attempts[0].2, Some(Stop::Slept), "seed {seed}");
                assert_eq!(attempts[1].2, None, "seed {seed}");
                assert!(!attempts[1].1.is_empty(), "seed {seed}");
            }
            other => panic!("seed {seed}: {other:?}"),
        }
    }
    // Most seeds sleep past the lease.
    assert!(restarted > 150, "{restarted}");
}

#[test]
fn a_short_nap_inside_the_lease_changes_nothing() {
    // Find a seed whose nap is short, and check Studio's steps go on.
    let short = (0..200)
        .map(run)
        .find(|attempts| attempts.len() == 1)
        .expect("some seed naps briefly");
    assert!(short[0].1.len() > 100);
}

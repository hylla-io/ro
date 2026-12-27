use std::collections::BTreeSet;

use std::collections::BTreeMap;

use hushall::{DeviceField, DeviceId, Fallback, Household, Key, Live, Unavailable};
use serde_json::{json, Value};

use super::*;
use crate::household::test_book::Book;

/// The id of the device a test names: its key, made from the name.
fn id(name: &str) -> DeviceId {
    hushall::testkit::id(name)
}

/// The ids of the devices a test names, as a value lists them.
fn ids(names: &[&str]) -> Value {
    json!(names
        .iter()
        .map(|name| id(name).to_string())
        .collect::<Vec<_>>())
}

fn me() -> Me {
    Me {
        name: "my-mac".into(),
        kind: "mac".into(),
        listen: None,
    }
}

impl Book {
    fn grant(&mut self, by: &str, to: &str) -> &mut Self {
        self.put(
            by,
            Key::Grant {
                by: id(by),
                to: id(to),
            },
            json!(true),
        )
    }

    /// my-mac, the first computer, names the room's computer and fallback.
    fn room(&mut self, runner: &str, fallback: Value) -> &mut Self {
        let thing = room_work("work").unwrap();
        self.put(
            "mac",
            Key::Runner(thing.clone()),
            json!(id(runner).as_str()),
        )
        .put("mac", Key::Fallback(thing), fallback)
    }
}

/// my-mac (this computer), my-air and my-mini, and an iPhone.
fn three() -> Book {
    let mut book = Book::new();
    book.device("mac", "my-mac", "mac")
        .device("air", "my-air", "mac")
        .device("mini", "my-mini", "linux")
        .device("phone", "my-iphone", "iphone");
    book
}

fn order(names: &[&str]) -> Value {
    json!({ "order": ids(names) })
}

fn up() -> Option<Live> {
    Some(Live::Up(BTreeSet::new()))
}

#[test]
fn who_runs_a_rooms_agent_work_now_and_why_not_the_others() {
    use Unavailable::{Down, NotAllowed, NotHeard, Removed};
    // (case, room set up, air, mini, what the room does now)
    type Setup = fn(&mut Book);
    type Case = (&'static str, Setup, Option<Live>, Option<Live>, WorkNow);
    let cases: Vec<Case> = vec![
        ("no computer named", |_| {}, up(), up(), WorkNow::Here),
        (
            "this computer named",
            |b| {
                b.room("mac", json!("usual"));
            },
            up(),
            up(),
            WorkNow::On {
                device: id("mac"),
                passed: vec![],
            },
        ),
        (
            "another computer named, awake, allows it",
            |b| {
                b.grant("air", "mac").room("air", json!("usual"));
            },
            up(),
            up(),
            WorkNow::On {
                device: id("air"),
                passed: vec![],
            },
        ),
        (
            "another computer named, off: the usual order",
            |b| {
                b.grant("air", "mac")
                    .put("mac", Key::Usual, ids(&["air", "mac", "mini"]))
                    .room("air", json!("usual"));
            },
            Some(Live::Down),
            up(),
            WorkNow::On {
                device: id("mac"),
                passed: vec![(id("air"), Down)],
            },
        ),
        (
            "off, and no other computer is used",
            |b| {
                b.grant("air", "mac").room("air", json!("none"));
            },
            Some(Live::Down),
            up(),
            WorkNow::Nobody {
                tried: vec![(id("air"), Down)],
                waits: true,
            },
        ),
        (
            "awake but does not allow it; the next does not either",
            |b| {
                b.room("air", order(&["mini"]));
            },
            up(),
            up(),
            WorkNow::Nobody {
                tried: vec![(id("air"), NotAllowed), (id("mini"), NotAllowed)],
                waits: false,
            },
        ),
        (
            "off, then a computer not heard from, then this one",
            |b| {
                b.grant("air", "mac")
                    .grant("mini", "mac")
                    .room("air", order(&["mini", "mac"]));
            },
            Some(Live::Down),
            None,
            WorkNow::On {
                device: id("mac"),
                passed: vec![(id("air"), Down), (id("mini"), NotHeard)],
            },
        ),
        (
            "the named computer was removed",
            |b| {
                b.grant("mini", "mac").room("air", order(&["mini"])).put(
                    "mac",
                    Key::Device(id("air"), DeviceField::Removed),
                    json!(true),
                );
            },
            up(),
            up(),
            WorkNow::On {
                device: id("mini"),
                passed: vec![(id("air"), Removed)],
            },
        ),
    ];
    for (case, setup, air, mini, expected) in cases {
        let mut book = three();
        setup(&mut book);
        let mut live = BTreeMap::from([(id("mac"), Live::Up(BTreeSet::new()))]);
        for (who, state) in [("air", air), ("mini", mini)] {
            if let Some(state) = state {
                live.insert(id(who), state);
            }
        }
        let thing = room_work("work").unwrap();
        assert_eq!(
            work_now(&book.household, &thing, &id("mac"), &live),
            expected,
            "{case}"
        );
    }
    // A computer not in the household yet runs its rooms' work itself.
    let lone = Household::new();
    let thing = room_work("work").unwrap();
    assert_eq!(
        work_now(&lone, &thing, &id("mac"), &BTreeMap::new()),
        WorkNow::Here
    );
}

#[test]
fn what_this_computer_heard_reads_as_awake_off_or_not_heard() {
    let now = 10_000;
    let heard = |who: &str, last: Option<i64>, answered: bool| Heard {
        id: id(who),
        last,
        answered,
    };
    let live = liveness(
        &id("mac"),
        &[
            heard("air", Some(now - 60), true),
            heard("mini", Some(now - AWAKE_SECS), true),
            heard("studio", Some(now - 10), false),
            heard("never", None, true),
            // Heard both ways: the newer word wins.
            heard("twice", Some(now - 900), true),
            heard("twice", Some(now - 5), true),
        ],
        now,
    );
    assert_eq!(live.get(&id("mac")), up().as_ref(), "itself");
    assert_eq!(live.get(&id("air")), up().as_ref());
    assert_eq!(
        live.get(&id("mini")),
        Some(&Live::Down),
        "three minutes is not lately"
    );
    assert_eq!(
        live.get(&id("studio")),
        Some(&Live::Down),
        "its last try failed"
    );
    assert_eq!(live.get(&id("never")), None, "not heard from");
    assert_eq!(live.get(&id("twice")), up().as_ref());
}

#[test]
fn the_computers_follow_the_usual_order_then_this_one_then_by_name() {
    let mut book = three();
    let names = |book: &Book| {
        computers(&book.household, &id("mac"), &me())
            .into_iter()
            .map(|computer| (computer.name.unwrap(), computer.this))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&book),
        [
            ("my-mac".to_owned(), true),
            ("my-air".to_owned(), false),
            ("my-mini".to_owned(), false)
        ],
        "a phone is no computer"
    );
    // Another computer's usual order is not this one's.
    book.put("air", Key::Usual.own(&id("air")), ids(&["mini", "air"]));
    assert_eq!(names(&book)[0].0, "my-mac");
    book.put("mac", Key::Usual, ids(&["mini", "air"]));
    assert_eq!(
        names(&book)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["my-mini", "my-air", "my-mac"]
    );
    // This computer's name is what it says now, not what the household holds.
    let renamed = Me {
        name: "Studio".into(),
        ..me()
    };
    assert!(computers(&book.household, &id("mac"), &renamed)
        .iter()
        .any(|computer| computer.this && computer.name.as_deref() == Some("Studio")));
    // Alone: only this computer.
    assert_eq!(computers(&Household::new(), &id("mac"), &me()).len(), 1);
}

#[test]
fn phones_read_where_rooms_run_by_name_and_nothing_with_one_computer() {
    let spaces = ["work".to_owned(), "home".to_owned()];
    let mut alone = Book::new();
    alone
        .device("mac", "my-mac", "mac")
        .device("phone", "my-iphone", "iphone")
        .room("mac", json!("usual"));
    assert!(runs_on(&alone.household, &id("mac"), &me(), &spaces).is_empty());

    let mut book = three();
    book.room("air", order(&["mini", "mac"]));
    assert_eq!(
        runs_on(&book.household, &id("mac"), &me(), &spaces),
        [crate::wire::RoomRunsOn {
            space: "work".into(),
            on: "my-air".into(),
            kind: Some("mac".into()),
            fallback: "order".into(),
            order: vec!["my-mini".into(), "my-mac".into()],
            keys: None,
            keys_on: Vec::new(),
            keys_state: None,
            claimed: vec!["my-air".into(), "my-mini".into()],
        }],
        "a room no computer is named for is left out"
    );
    book.room("mac", json!("none"));
    let read = runs_on(&book.household, &id("mac"), &me(), &spaces);
    assert_eq!(
        (read[0].on.as_str(), read[0].fallback.as_str()),
        ("my-mac", "none")
    );
    assert!(read[0].order.is_empty());
}

#[test]
fn the_overview_says_which_computers_this_one_lets_start_work() {
    let mut book = three();
    book.grant("mac", "air").grant("mini", "mac");
    let overview = Overview::from_parts(book.household.clone(), id("mac"), &me(), &[], 1);
    assert_eq!(overview.allowed, BTreeSet::from([id("air")]));
    assert_eq!(overview.room("work"), (None, WorkNow::Here));
    assert_eq!(overview.room("not a room id"), (None, WorkNow::Here));
    assert!(overview.computer(&id("phone")).is_none());
}

mod edits {
    use std::cell::Cell;
    use std::time::Duration;

    use super::*;
    use crate::sidecar::Sidecar;

    struct Fixed(Cell<u64>);

    impl Clock for Fixed {
        fn wall_ms(&self) -> u64 {
            self.0.get()
        }
        fn mono(&self) -> Duration {
            Duration::ZERO
        }
    }

    fn clock() -> Fixed {
        Fixed(Cell::new(1_800_000_000_000))
    }

    /// A sidecar whose household lists this computer and my-air.
    fn two() -> (Sidecar, DeviceId) {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let mut book = Book::rooted(own.as_str(), sidecar.record_key().unwrap());
        sidecar
            .set_household_root(book.household.trust().root.as_ref().unwrap())
            .unwrap();
        book.device(own.as_str(), "my-mac", "mac")
            .device("air", "my-air", "mac");
        hushall::Store::keep(
            &sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
        (sidecar, own)
    }

    #[test]
    fn a_lone_computer_keeps_no_agent_work_records() {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = sidecar.member_id().unwrap();
        let clock = clock();
        assert!(matches!(
            set_room(&sidecar, &me(), "work", &own, Fallback::Usual, &clock),
            Err(EditError::Alone)
        ));
        assert!(matches!(
            set_usual(&sidecar, &me(), &[own], &clock),
            Err(EditError::Alone)
        ));
        assert!(Household::load(&sidecar)
            .unwrap()
            .records()
            .next()
            .is_none());
    }

    #[test]
    fn edits_are_kept_as_household_records_and_checked_first() {
        let (sidecar, own) = two();
        let clock = clock();
        let mac = own.as_str();
        let air = id("air").to_string();
        let air = air.as_str();
        set_room(
            &sidecar,
            &me(),
            "work",
            air,
            Fallback::Order(vec![own.clone()]),
            &clock,
        )
        .unwrap();
        set_usual(&sidecar, &me(), &[air.into(), mac.into()], &clock).unwrap();
        set_allowed(&sidecar, &me(), air, true, &clock).unwrap();
        let overview = overview(&sidecar, &me(), 1).unwrap();
        let (assignment, _) = overview.room("work");
        let assignment = assignment.unwrap();
        assert_eq!(assignment.runner, id("air"));
        assert_eq!(assignment.fallback, Fallback::Order(vec![own.clone()]));
        assert_eq!(overview.household.usual(&own), [id("air"), own.clone()]);
        assert_eq!(overview.allowed, BTreeSet::from([id("air")]));
        set_allowed(&sidecar, &me(), air, false, &clock).unwrap();
        assert!(
            overview_now(&sidecar).allowed.is_empty(),
            "once allowed, it can be taken back"
        );

        let refused = [
            set_room(&sidecar, &me(), "work", "nobody", Fallback::Usual, &clock),
            set_room(
                &sidecar,
                &me(),
                "work",
                id("phone").as_str(),
                Fallback::Usual,
                &clock,
            ),
            set_room(&sidecar, &me(), "not a room", air, Fallback::Usual, &clock),
            // The order never names the runner, nor a computer twice.
            set_room(
                &sidecar,
                &me(),
                "work",
                air,
                Fallback::Order(vec![id("air")]),
                &clock,
            ),
            set_room(
                &sidecar,
                &me(),
                "work",
                air,
                Fallback::Order(vec![own.clone(), own.clone()]),
                &clock,
            ),
            // The usual order names every computer once.
            set_usual(&sidecar, &me(), &[air.into()], &clock),
            set_usual(&sidecar, &me(), &[air.into(), air.into()], &clock),
            // A grant is for another computer.
            set_allowed(&sidecar, &me(), mac, true, &clock),
            set_allowed(&sidecar, &me(), "nobody", true, &clock),
        ];
        for (n, result) in refused.into_iter().enumerate() {
            assert!(result.is_err(), "edit {n} should be refused");
        }
        let after = overview_now(&sidecar);
        assert_eq!(
            after.room("work").0.unwrap().runner,
            id("air"),
            "nothing changed"
        );
    }

    /// Naming a computer for a room lets that room's work go there, and
    /// ends with the choice. A room that falls back to the usual order may
    /// send its work to the computers this computer put in that order; a
    /// room with no choice, to none.
    #[test]
    fn a_rooms_choice_lets_its_own_work_go_and_ends_with_it() {
        let (sidecar, own) = two();
        let clock = clock();
        let air = id("air");
        let goes = |space: &str| {
            let household = Household::load(&sidecar).unwrap();
            household.sends_for(&room_work(space).unwrap(), &own, &air)
        };
        set_usual(&sidecar, &me(), &[air.to_string(), own.to_string()], &clock).unwrap();
        let usual = |space: &str| {
            set_room(
                &sidecar,
                &me(),
                space,
                own.as_str(),
                Fallback::Usual,
                &clock,
            )
            .unwrap();
        };
        assert!(!goes("study"), "an order alone is no consent");
        usual("study");
        assert!(goes("study"), "the room uses the order");
        set_room(
            &sidecar,
            &me(),
            "work",
            air.as_str(),
            Fallback::None,
            &clock,
        )
        .unwrap();
        assert!(goes("work") && !goes("play"));
        set_room(
            &sidecar,
            &me(),
            "work",
            own.as_str(),
            Fallback::None,
            &clock,
        )
        .unwrap();
        assert!(!goes("work"), "taken back with the choice");
    }

    fn overview_now(sidecar: &Sidecar) -> Overview {
        overview(sidecar, &me(), 1).unwrap()
    }
}

/// Another computer's runner for a room is never where this computer's work
/// goes: it is a suggestion, shown, used only once this computer writes it.
/// The first computer's choice counts, but sends this computer's work
/// nowhere until its person takes it; and once the first computer replaced
/// what this one chose, that older choice sends nothing.
#[test]
fn another_computers_choice_for_a_room_is_a_suggestion_until_taken_here() {
    let thing = room_work("work").unwrap();
    let mut book = three();
    // my-air names itself for the room, with a fallback of its own, and
    // lets my-mac start work on it.
    book.grant("air", "mac")
        .put(
            "air",
            Key::Runner(thing.clone()).own(&id("air")),
            json!(id("air").as_str()),
        )
        .put(
            "air",
            Key::Fallback(thing.clone()).own(&id("air")),
            json!("none"),
        );
    let heard = [Heard {
        id: id("air"),
        last: Some(990),
        answered: true,
    }];
    let overview = Overview::from_parts(book.household.clone(), id("mac"), &me(), &heard, 1_000);
    let (assignment, now) = overview.room("work");
    assert_eq!(assignment, None);
    assert_eq!(now, WorkNow::Here);
    let suggested = overview.suggestion("work").unwrap();
    assert_eq!(
        (
            suggested.by,
            suggested.assignment.runner,
            suggested.assignment.fallback
        ),
        (id("air"), id("air"), Fallback::None)
    );
    // The first computer's choice counts for every computer's work, but
    // work goes there only once this computer lets it.
    let mut first = three();
    first
        .grant("air", "mini")
        .put("mac", Key::Runner(thing.clone()), json!(id("air").as_str()))
        .put("mac", Key::Fallback(thing.clone()), json!("none"));
    let heard_on_mini = [Heard {
        id: id("air"),
        last: Some(990),
        answered: true,
    }];
    let on_mini = |book: &Book| {
        Overview::from_parts(
            book.household.clone(),
            id("mini"),
            &me(),
            &heard_on_mini,
            1_000,
        )
    };
    let not_sent = WorkNow::Nobody {
        tried: vec![(id("air"), Unavailable::NotSent)],
        waits: true,
    };
    let read = on_mini(&first);
    assert_eq!(read.room("work").1, not_sent);
    let suggested = read.suggestion("work").unwrap();
    assert_eq!(
        (suggested.by, suggested.assignment.runner),
        (id("mac"), id("air"))
    );
    for key in [Key::Runner(thing.clone()), Key::Fallback(thing.clone())] {
        let value = match &key {
            Key::Runner(_) => json!(id("air").as_str()),
            _ => json!("none"),
        };
        first.put("mini", key.own(&id("mini")), value);
    }
    let read = on_mini(&first);
    assert_eq!(
        read.room("work").1,
        WorkNow::On {
            device: id("air"),
            passed: vec![],
        }
    );
    assert!(read.suggestion("work").is_none(), "taken");
    first
        .put("mac", Key::Runner(thing.clone()), json!(id("air").as_str()))
        .put("mac", Key::Fallback(thing), json!("none"));
    assert_eq!(on_mini(&first).room("work").1, not_sent, "replaced");
}

#[test]
fn needing_runs_changes_nothing_settings_shows() {
    let mut book = three();
    book.grant("air", "mac").room("air", json!("usual"));
    let heard = [Heard {
        id: id("air"),
        last: Some(100),
        answered: true,
    }];
    let household = book.household.clone();
    let overview = Overview::from_parts(household, id("mac"), &me(), &heard, 100);
    let on_air = WorkNow::On {
        device: id("air"),
        passed: vec![],
    };
    assert_eq!(overview.room("work").1, on_air, "as before runs");
    let needs = run_needs(&overview.household, "work", &overview.own);
    assert_eq!(needs, BTreeSet::from([RUNS.to_owned()]));
    let thing = room_work("work").unwrap();
    let now = |overview: &Overview| {
        work_now_needing(
            &overview.household,
            &thing,
            &overview.own,
            &needs,
            &overview.live,
        )
    };
    assert_ne!(now(&overview), on_air, "it does not say that it takes any");
    book.put(
        "air",
        Key::Device(id("air"), DeviceField::Abilities),
        json!([RUNS]),
    );
    let overview = Overview::from_parts(book.household, id("mac"), &me(), &heard, 100);
    assert_eq!(now(&overview), on_air);
    assert_eq!(overview.room("work").1, on_air);
}

#[test]
fn a_computer_says_that_it_takes_work_only_while_it_does() {
    use crate::household::runs::test_group::Group;
    let group = Group::new();
    let clock = &*group.clock;
    let abilities = |group: &Group| {
        let household = Household::load(&group.air).unwrap();
        household.device(&group.air_id()).unwrap().abilities
    };
    let publish = |offers| {
        clock.pass(1);
        publish_runs(&group.air, &me(), offers, clock).unwrap();
    };
    let before = group.air.rows("household");
    publish(false);
    assert!(abilities(&group).is_empty());
    assert_eq!(group.air.rows("household"), before, "nothing was written");
    // Its other words stay.
    let air = hushall::Signer::of(group.air.record_key().unwrap());
    let mut household = Household::load(&group.air).unwrap();
    let key = Key::Device(group.air_id(), DeviceField::Abilities);
    let mut hlc = hushall::Hlc::default();
    let other = household
        .write_as(&air, &mut hlc, clock.wall_ms(), key, json!(["keys:a"]))
        .unwrap();
    group.air.keep(&[other]).unwrap();
    publish(true);
    let both = BTreeSet::from(["keys:a".to_owned(), RUNS.to_owned()]);
    assert_eq!(abilities(&group), both);
    publish(false);
    assert_eq!(abilities(&group), BTreeSet::from(["keys:a".to_owned()]));
}

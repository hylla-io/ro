use serde_json::json;

use super::*;
use crate::rng::Rng;

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

fn at(wall_ms: u64, n: u32, by: &str) -> Stamp {
    Stamp {
        wall_ms,
        n,
        by: id(by),
    }
}

fn rec(key: Key, value: Value, stamp: Stamp) -> Record {
    Record {
        key,
        value,
        at: stamp,
    }
}

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

fn joined(device: &str, wall_ms: u64, by: &str) -> Record {
    rec(
        Key::Device(id(device), DeviceField::Joined),
        json!(true),
        at(wall_ms, 0, by),
    )
}

fn removed(device: &str, wall_ms: u64, by: &str) -> Record {
    rec(
        Key::Device(id(device), DeviceField::Removed),
        json!(true),
        at(wall_ms, 0, by),
    )
}

fn runner(device: &str, wall_ms: u64, by: &str) -> Record {
    rec(Key::Runner(work()), json!(device), at(wall_ms, 0, by))
}

fn household(records: impl IntoIterator<Item = Record>) -> Household {
    let mut h = Household::new();
    h.merge(records);
    h
}

#[test]
fn keys_read_and_write_one_text_each() {
    let cases = [
        (
            "device/studio/name",
            Key::Device(id("studio"), DeviceField::Name),
        ),
        (
            "device/studio/removed",
            Key::Device(id("studio"), DeviceField::Removed),
        ),
        ("runner/room.agent/work", Key::Runner(work())),
        ("fallback/room.agent/work", Key::Fallback(work())),
        (
            "device/phone/label",
            Key::Device(id("phone"), DeviceField::Label),
        ),
        ("usual", Key::Usual),
        (
            "grant/air/phone",
            Key::Grant {
                by: id("air"),
                to: id("phone"),
            },
        ),
        // Texts this build does not know are kept as they are.
        (
            "device/studio/colour",
            Key::Other("device/studio/colour".into()),
        ),
        (
            "runner/room agent/work",
            Key::Other("runner/room agent/work".into()),
        ),
        ("keys/work", Key::Other("keys/work".into())),
        ("usual/", Key::Other("usual/".into())),
    ];
    for (text, key) in cases {
        assert_eq!(Key::parse(text), Some(key.clone()), "{text}");
        assert_eq!(key.to_string(), text);
    }
    assert_eq!(Key::parse(""), None);
    assert_eq!(Key::parse(&"x".repeat(MAX_KEY_BYTES + 1)), None);
    let record = runner("studio", 5, "air");
    let text = serde_json::to_string(&record).unwrap();
    assert_eq!(
        text,
        r#"{"key":"runner/room.agent/work","value":"studio","at":{"wall_ms":5,"n":0,"by":"air"}}"#
    );
    assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), record);
}

/// Each case: records merged in this order, then the runner of "work".
#[test]
fn the_newest_stamp_wins_and_removals_stay() {
    type Case = (&'static str, Vec<Record>, Option<&'static str>);
    let base = || {
        vec![
            joined("studio", 1, "studio"),
            joined("air", 1, "studio"),
            joined("cloud", 1, "studio"),
        ]
    };
    let with = |more: Vec<Record>| base().into_iter().chain(more).collect::<Vec<_>>();
    let cases: Vec<Case> = vec![
        (
            "one write",
            with(vec![runner("studio", 10, "air")]),
            Some("studio"),
        ),
        (
            "a later stamp overwrites",
            with(vec![
                runner("studio", 10, "air"),
                runner("air", 11, "studio"),
            ]),
            Some("air"),
        ),
        (
            "an older stamp arriving late is ignored",
            with(vec![
                runner("air", 11, "studio"),
                runner("studio", 10, "air"),
            ]),
            Some("air"),
        ),
        (
            "same time: the counter decides",
            with(vec![
                rec(Key::Runner(work()), json!("cloud"), at(10, 1, "air")),
                rec(Key::Runner(work()), json!("air"), at(10, 0, "studio")),
            ]),
            Some("cloud"),
        ),
        (
            "same time and counter: the writer id decides",
            with(vec![
                runner("cloud", 10, "air"),
                runner("air", 10, "studio"),
            ]),
            Some("air"),
        ),
        (
            "a write by a device after its removal is ignored, and the older value comes back",
            with(vec![
                runner("studio", 10, "studio"),
                removed("air", 20, "studio"),
                runner("air", 30, "air"),
            ]),
            Some("studio"),
        ),
        (
            "the removal arriving last still hides it",
            with(vec![
                runner("studio", 10, "studio"),
                runner("air", 30, "air"),
                removed("air", 20, "studio"),
            ]),
            Some("studio"),
        ),
        (
            "what a removed device wrote before its removal stays",
            with(vec![
                runner("cloud", 10, "air"),
                removed("air", 20, "studio"),
            ]),
            Some("cloud"),
        ),
        (
            "a value of the wrong shape is not read; the older one is",
            with(vec![
                runner("studio", 10, "air"),
                rec(Key::Runner(work()), json!(42), at(11, 0, "cloud")),
            ]),
            Some("studio"),
        ),
        ("nobody named a runner", base(), None),
    ];
    for (name, records, expected) in cases {
        let h = household(records);
        assert_eq!(
            h.assignment(&work()).map(|a| a.runner),
            expected.map(id),
            "{name}"
        );
    }
}

#[test]
fn a_removed_device_stays_removed() {
    let mut h = household([
        joined("studio", 1, "studio"),
        joined("air", 1, "studio"),
        removed("air", 5, "studio"),
    ]);
    assert!(h.is_removed(&id("air")) && !h.is_member(&id("air")));
    // Joining again under the same id, or any later record, changes nothing.
    h.merge([
        joined("air", 9, "studio"),
        rec(
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
            at(9, 0, "air"),
        ),
    ]);
    assert!(h.is_removed(&id("air")) && !h.is_member(&id("air")));
    assert_eq!(
        h.devices()
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>(),
        ["studio"]
    );
    // Two devices that remove each other: the earlier removal stands.
    let both = household([
        joined("studio", 1, "studio"),
        joined("air", 1, "studio"),
        removed("air", 5, "studio"),
        removed("studio", 6, "air"),
    ]);
    assert!(both.is_removed(&id("air")));
    assert!(!both.is_removed(&id("studio")) && both.is_member(&id("studio")));
}

#[test]
fn a_device_alone_writes_its_own_fields_and_grants() {
    let name = |of: &str, by: &str| {
        rec(
            Key::Device(id(of), DeviceField::Name),
            json!("X"),
            at(5, 0, by),
        )
    };
    let grant = |by: &str, to: &str, writer: &str| {
        rec(
            Key::Grant {
                by: id(by),
                to: id(to),
            },
            json!(true),
            at(5, 0, writer),
        )
    };
    let mut h = Household::new();
    let merged = h.merge([
        name("air", "air"),
        name("air", "studio"),
        grant("air", "phone", "air"),
        grant("air", "phone", "phone"),
        joined("air", 5, "studio"),
        removed("cloud", 5, "air"),
    ]);
    assert_eq!(merged.kept.len(), 4);
    assert_eq!(
        merged
            .refused
            .iter()
            .map(|(_, why)| *why)
            .collect::<Vec<_>>(),
        [Refused::NotYours, Refused::NotYours]
    );
    assert!(h.granted(&id("air"), &id("phone")));
    assert!(!h.granted(&id("phone"), &id("air")));
    assert!(
        h.granted(&id("air"), &id("air")),
        "no grant needed on itself"
    );
}

#[test]
fn writes_are_refused_with_a_reason() {
    let me = id("studio");
    let mut hlc = Hlc::default();
    let mut h = household([
        joined("studio", 1, "studio"),
        joined("air", 1, "studio"),
        removed("cloud", 2, "studio"),
    ]);
    let cases: [(&str, Key, Value, Result<(), Refused>); 9] = [
        (
            "my name",
            Key::Device(me.clone(), DeviceField::Name),
            json!("Studio"),
            Ok(()),
        ),
        (
            "another's name",
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
            Err(Refused::NotYours),
        ),
        (
            "a grant in another's name",
            Key::Grant {
                by: id("air"),
                to: me.clone(),
            },
            json!(true),
            Err(Refused::NotYours),
        ),
        (
            "a runner that is no id",
            Key::Runner(work()),
            json!("a b"),
            Err(Refused::Shape),
        ),
        (
            "a fallback of the wrong shape",
            Key::Fallback(work()),
            json!({"order": "air"}),
            Err(Refused::Shape),
        ),
        (
            "a removed runner",
            Key::Runner(work()),
            json!("cloud"),
            Err(Refused::AboutRemoved),
        ),
        (
            "removing one removed",
            Key::Device(id("cloud"), DeviceField::Removed),
            json!(true),
            Err(Refused::AboutRemoved),
        ),
        (
            "a grant to one removed",
            Key::Grant {
                by: me.clone(),
                to: id("cloud"),
            },
            json!(true),
            Err(Refused::AboutRemoved),
        ),
        (
            "a value too long",
            Key::Other("notes".into()),
            json!("x".repeat(MAX_VALUE_BYTES)),
            Err(Refused::TooLong),
        ),
    ];
    for (name, key, value, expected) in cases {
        assert_eq!(
            h.write(&me, &mut hlc, 100, key, value).map(|_| ()),
            expected,
            "{name}"
        );
    }
    h.write(
        &me,
        &mut hlc,
        100,
        Key::Device(me.clone(), DeviceField::Removed),
        json!(true),
    )
    .unwrap();
    assert_eq!(
        h.write(&me, &mut hlc, 100, Key::Usual, json!([]))
            .map(|_| ()),
        Err(Refused::WriterRemoved)
    );
}

#[test]
fn a_write_beats_this_devices_last_one_even_with_a_fresh_clock() {
    let me = id("studio");
    let mut h = household([runner("air", 500, "studio")]);
    // A clock that knows nothing, at an earlier time.
    let mut hlc = Hlc::default();
    let record = h
        .write(&me, &mut hlc, 100, Key::Runner(work()), json!("studio"))
        .unwrap();
    assert!(record.at > at(500, 0, "studio"));
    assert_eq!(h.assignment(&work()).unwrap().runner, me);
}

#[test]
fn the_household_reads_devices_assignments_and_the_usual_order() {
    let h = household([
        joined("studio", 1, "studio"),
        joined("air", 2, "studio"),
        rec(
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
            at(3, 0, "air"),
        ),
        rec(
            Key::Device(id("air"), DeviceField::Kind),
            json!("mac"),
            at(3, 1, "air"),
        ),
        rec(
            Key::Device(id("air"), DeviceField::Abilities),
            json!(["agent", "key.openai"]),
            at(3, 2, "air"),
        ),
        rec(
            Key::Device(id("air"), DeviceField::Listen),
            json!(["100.64.0.2:47821"]),
            at(3, 3, "air"),
        ),
        runner("studio", 4, "air"),
        rec(
            Key::Fallback(work()),
            json!({"order": ["air"]}),
            at(4, 1, "air"),
        ),
        rec(Key::Usual, json!(["studio", "air"]), at(4, 2, "studio")),
    ]);
    assert_eq!(
        h.device(&id("air")),
        Some(Device {
            id: id("air"),
            name: Some("Air".into()),
            kind: Some("mac".into()),
            abilities: ["agent".to_owned(), "key.openai".to_owned()].into(),
            listen: vec!["100.64.0.2:47821".into()],
            label: None,
        })
    );
    assert_eq!(h.device(&id("studio")).unwrap().name, None);
    assert_eq!(
        h.assignment(&work()),
        Some(Assignment {
            thing: work(),
            runner: id("studio"),
            fallback: Fallback::Order(vec![id("air")])
        })
    );
    assert_eq!(h.usual(), [id("studio"), id("air")]);
    let other = Thing::new("applet", "lists").unwrap();
    assert_eq!(h.assignment(&other), None);
    // A runner with no fallback record uses the usual order.
    let plain = household([runner("studio", 4, "air")]);
    assert_eq!(plain.assignment(&work()).unwrap().fallback, Fallback::Usual);
    let fallbacks = [
        (json!("usual"), Fallback::Usual),
        (json!("none"), Fallback::None),
        (json!({"order": []}), Fallback::Order(vec![])),
    ];
    for (value, expected) in fallbacks {
        assert_eq!(
            serde_json::from_value::<Fallback>(value.clone()).unwrap(),
            expected
        );
        assert_eq!(serde_json::to_value(&expected).unwrap(), value);
    }
}

#[test]
fn a_device_gets_only_the_records_it_has_not_seen() {
    let a = household([
        joined("studio", 1, "studio"),
        runner("studio", 5, "air"),
        runner("air", 7, "studio"),
    ]);
    let mut b = Household::new();
    assert_eq!(a.since(&b.seen()).len(), 3);
    b.merge(a.since(&b.seen()));
    assert_eq!(a.since(&b.seen()).len(), 0);
    assert_eq!(b, a);
    let seen = b.seen();
    assert_eq!(seen.0.get(&id("studio")), Some(&at(7, 0, "studio")));
    assert!(seen.covers(&at(6, 0, "studio")) && !seen.covers(&at(8, 0, "studio")));
    assert!(!seen.covers(&at(1, 0, "cloud")));
}

/// Unknown keys are kept and passed on, so a later build's records cross
/// an earlier device intact.
#[test]
fn records_this_build_cannot_read_are_kept_and_passed_on() {
    let later = rec(
        Key::Other("keys/work".into()),
        json!({"endpoint": "x"}),
        at(5, 0, "air"),
    );
    let a = household([later.clone()]);
    assert_eq!(a.since(&Seen::default()), [later]);
}

/// A record from a small world, so keys, writers and stamps collide often.
fn random_record(rng: &mut Rng) -> Record {
    let writers = ["a", "b", "c", "d"];
    let device = id(rng.pick(&writers).unwrap());
    let fields = DeviceField::ALL;
    let things = [work(), Thing::new("applet", "lists").unwrap()];
    let key = match rng.below(7) {
        0 | 1 => Key::Device(device, *rng.pick(&fields).unwrap()),
        2 => Key::Runner(rng.pick(&things).unwrap().clone()),
        3 => Key::Fallback(rng.pick(&things).unwrap().clone()),
        4 => Key::Usual,
        5 => Key::Grant {
            by: device,
            to: id(rng.pick(&writers).unwrap()),
        },
        _ => Key::Other("later/x".into()),
    };
    let values = [
        json!(true),
        json!(false),
        json!("a"),
        json!("b"),
        json!(["a", "b"]),
        json!(["c"]),
        json!("none"),
        json!({"order": ["d", "a"]}),
        json!(7),
    ];
    let value = rng.pick(&values).unwrap().clone();
    // Writers write their own key more often than not, so few are refused.
    let by = match &key {
        Key::Device(d, f) if f.own() && rng.chance(800) => d.clone(),
        Key::Grant { by, .. } if rng.chance(800) => by.clone(),
        _ => id(rng.pick(&writers).unwrap()),
    };
    Record {
        key,
        value,
        at: Stamp {
            wall_ms: rng.below(12),
            n: rng.below(2) as u32,
            by,
        },
    }
}

/// What a device would show: the merge laws must hold for these too.
fn views(h: &Household) -> String {
    let things = [work(), Thing::new("applet", "lists").unwrap()];
    format!(
        "{:?} {:?} {:?} {:?}",
        h.devices(),
        things.iter().map(|t| h.assignment(t)).collect::<Vec<_>>(),
        h.usual(),
        ["a", "b", "c", "d"].map(|x| (h.is_removed(&id(x)), h.granted(&id("a"), &id(x)))),
    )
}

#[test]
fn the_merge_is_commutative_associative_and_idempotent() {
    for seed in 0..1000 {
        let mut rng = Rng::new(seed);
        let records: Vec<Record> = (0..rng.below(40) + 1)
            .map(|_| random_record(&mut rng))
            .collect();
        let whole = household(records.clone());

        // Any order.
        let mut shuffled = records.clone();
        rng.shuffle(&mut shuffled);
        assert_eq!(household(shuffled.clone()), whole, "order, seed {seed}");

        // Any grouping: merged in parts on separate devices, then together.
        let cut = rng.below(shuffled.len() as u64 + 1) as usize;
        let (left, right) = shuffled.split_at(cut);
        let mut a = household(left.to_vec());
        let b = household(right.to_vec());
        let mut b_records: Vec<Record> = b.records().cloned().collect();
        rng.shuffle(&mut b_records);
        a.merge(b_records);
        assert_eq!(a, whole, "grouping, seed {seed}");

        // Twice is once.
        let mut again = whole.clone();
        let merged = again.merge(records.clone());
        assert!(merged.kept.is_empty(), "seed {seed}");
        assert_eq!(again, whole, "idempotent, seed {seed}");
        assert_eq!(views(&a), views(&whole), "views, seed {seed}");
    }
}

#[test]
fn an_applications_own_key_reads_back_by_the_same_rules() {
    let key = Key::Other("app.thing/one/name".into());
    let cases: [(&str, Vec<Record>, Option<Value>); 5] = [
        ("nothing written", vec![], None),
        (
            "the newest wins",
            vec![
                rec(key.clone(), json!("old"), at(10, 0, "air")),
                rec(key.clone(), json!("new"), at(20, 0, "studio")),
            ],
            Some(json!("new")),
        ),
        (
            "a removed writer's later edit does not count",
            vec![
                rec(key.clone(), json!("kept"), at(10, 0, "studio")),
                removed("air", 15, "studio"),
                rec(key.clone(), json!("late"), at(20, 0, "air")),
            ],
            Some(json!("kept")),
        ),
        (
            "what a writer wrote before its removal still counts",
            vec![
                rec(key.clone(), json!("before"), at(10, 0, "air")),
                removed("air", 15, "studio"),
            ],
            Some(json!("before")),
        ),
        (
            "another key is not read",
            vec![rec(
                Key::Other("app.thing/two/name".into()),
                json!("x"),
                at(10, 0, "air"),
            )],
            None,
        ),
    ];
    for (case, records, want) in cases {
        let h = household(records);
        assert_eq!(h.value(&key).cloned(), want, "{case}");
    }
}

#[test]
fn a_label_names_a_device_until_it_names_itself() {
    let label = |device: &str, value: Value, wall_ms: u64, by: &str| {
        rec(
            Key::Device(id(device), DeviceField::Label),
            value,
            at(wall_ms, 0, by),
        )
    };
    let own = |field, value: &str, wall_ms: u64| {
        rec(
            Key::Device(id("phone"), field),
            json!(value),
            at(wall_ms, 0, "phone"),
        )
    };
    // (records, shown name, shown kind)
    let cases: [(Vec<Record>, Option<&str>, Option<&str>); 6] = [
        (vec![], None, None),
        (
            vec![label(
                "phone",
                json!({"name": "iPhone", "kind": "iPhone"}),
                2,
                "studio",
            )],
            Some("iPhone"),
            Some("iPhone"),
        ),
        (
            vec![
                label(
                    "phone",
                    json!({"name": "iPhone", "kind": "iPhone"}),
                    2,
                    "studio",
                ),
                own(DeviceField::Name, "Pocket", 1),
            ],
            Some("Pocket"),
            Some("iPhone"),
        ),
        (
            vec![
                label("phone", json!({"name": "iPhone"}), 2, "studio"),
                label("phone", json!({"name": "Old"}), 1, "air"),
            ],
            Some("iPhone"),
            None,
        ),
        // A label with nothing in it, or of the wrong shape, is never read.
        (vec![label("phone", json!({}), 2, "studio")], None, None),
        (
            vec![label("phone", json!("iPhone"), 2, "studio")],
            None,
            None,
        ),
    ];
    for (n, (records, name, kind)) in cases.into_iter().enumerate() {
        let h = household(records.into_iter().chain([joined("phone", 1, "studio")]));
        let device = h.device(&id("phone")).unwrap();
        assert_eq!(
            (device.shown_name(), device.shown_kind()),
            (name, kind),
            "case {n}"
        );
    }
    // Any device may label another; a removed device's label goes with it.
    let mut hlc = Hlc::default();
    let mut h = household([joined("phone", 1, "studio")]);
    h.write(
        &id("air"),
        &mut hlc,
        5,
        Key::Device(id("phone"), DeviceField::Label),
        json!({"name": "iPhone"}),
    )
    .unwrap();
    assert_eq!(
        h.write(
            &id("air"),
            &mut hlc,
            6,
            Key::Device(id("phone"), DeviceField::Label),
            json!({"colour": 1}),
        ),
        Err(Refused::Shape)
    );
    h.merge([removed("phone", 7, "studio")]);
    assert_eq!(h.device(&id("phone")), None);
}

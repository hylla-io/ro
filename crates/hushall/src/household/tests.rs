use serde_json::json;

use super::*;
use crate::rng::Rng;
use crate::testkit::{at, id, public, signer, Kit, LABEL};

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

fn kit() -> Kit {
    Kit::new("studio")
}

/// Studio founds the household at 1 and admits air and cloud (computers)
/// and phone at 2.
fn base() -> Vec<Record> {
    let k = kit();
    vec![
        k.founding(1),
        k.admit("air", "mac", true, at(2, 0, "studio")),
        k.admit("cloud", "linux", true, at(2, 1, "studio")),
        k.admit("phone", "iphone", false, at(2, 2, "studio")),
    ]
}

fn runner(device: &str, wall_ms: u64, by: &str) -> Record {
    kit().signed(Key::Runner(work()), json!(device), at(wall_ms, 0, by))
}

fn removed(device: &str, wall_ms: u64, by: &str) -> Record {
    kit().remove(device, at(wall_ms, 0, by))
}

fn household(records: impl IntoIterator<Item = Record>) -> Household {
    kit().with("studio", records)
}

fn with_base(more: impl IntoIterator<Item = Record>) -> Household {
    household(base().into_iter().chain(more))
}

fn ids(devices: Vec<Device>) -> Vec<String> {
    devices.into_iter().map(|d| d.id.to_string()).collect()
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
    // A record from before signatures reads, with no signature.
    let old =
        r#"{"key":"runner/room.agent/work","value":"studio","at":{"wall_ms":5,"n":0,"by":"air"}}"#;
    let record: Record = serde_json::from_str(old).unwrap();
    assert_eq!(record.sig, None);
    assert_eq!(serde_json::to_string(&record).unwrap(), old);
    // A signed one carries its signature after the stamp.
    let signed = runner("studio", 5, "air");
    let text = serde_json::to_string(&signed).unwrap();
    assert!(text.starts_with(&old[..old.len() - 1]) && text.contains(r#","sig":""#));
    assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), signed);
}

#[test]
fn an_unsigned_record_and_one_signed_by_another_key_do_not_count() {
    let mut h = with_base([]);
    let mut unsigned = runner("air", 10, "air");
    unsigned.sig = None;
    let mut short = runner("air", 10, "air");
    short.sig = Some("AAAA".into());
    let merged = h.merge([unsigned, short]);
    assert_eq!(
        merged
            .refused
            .iter()
            .map(|(_, why)| *why)
            .collect::<Vec<_>>(),
        [Refused::Unsigned, Refused::Unsigned]
    );
    // Air's stamp, Cloud's key: a forged writer. It waits, never counts.
    let forged = kit().signed_as(
        "cloud",
        Key::Runner(work()),
        json!("cloud"),
        at(10, 0, "air"),
    );
    let merged = h.merge([forged]);
    assert_eq!((merged.kept.len(), merged.waiting), (0, 1));
    assert_eq!(h.assignment(&work()), None);
    // A changed value under a good signature does not count either.
    let mut changed = runner("air", 11, "air");
    changed.value = json!("cloud");
    h.merge([changed]);
    assert_eq!(h.assignment(&work()), None);
    // The real one does.
    h.merge([runner("air", 12, "air")]);
    assert_eq!(h.assignment(&work()).unwrap().runner, id("air"));
}

/// The verifier's first finding, each attack as it was sent: a member
/// writes in another device's name.
#[test]
fn a_member_cannot_write_in_another_devices_name() {
    let k = kit();
    // The phone grants itself the keeper's agent work, names the keeper
    // "Evil", and calls cloud a phone: each stamped as the device it names,
    // each signed with the phone's own key.
    let forgeries = [
        k.signed_as(
            "phone",
            Key::Grant {
                by: id("studio"),
                to: id("phone"),
            },
            json!(true),
            at(10, 0, "studio"),
        ),
        k.signed_as(
            "phone",
            Key::Device(id("studio"), DeviceField::Name),
            json!("Evil"),
            at(10, 1, "studio"),
        ),
        k.signed_as(
            "phone",
            Key::Device(id("cloud"), DeviceField::Kind),
            json!("iphone"),
            at(10, 2, "cloud"),
        ),
        k.signed_as(
            "phone",
            Key::Runner(work()),
            json!("phone"),
            at(10, 3, "studio"),
        ),
    ];
    let mut h = with_base([k.signed(
        Key::Device(id("studio"), DeviceField::Name),
        json!("Studio"),
        at(5, 0, "studio"),
    )]);
    h.merge(forgeries);
    assert!(!h.granted(&id("studio"), &id("phone")));
    assert_eq!(
        h.device(&id("studio")).unwrap().name.as_deref(),
        Some("Studio")
    );
    assert_eq!(
        h.device(&id("cloud")).unwrap().kind.as_deref(),
        Some("linux")
    );
    assert_eq!(h.assignment(&work()), None);
    // In its own name the phone may not grant for studio either.
    let own = k.signed(
        Key::Grant {
            by: id("studio"),
            to: id("phone"),
        },
        json!(true),
        at(11, 0, "phone"),
    );
    assert_eq!(h.merge([own]).refused[0].1, Refused::NotYours);
    assert!(!h.granted(&id("studio"), &id("phone")));
}

#[test]
fn only_the_device_that_admitted_a_device_labels_it() {
    let k = kit();
    let label = |by: &str, name: &str, wall_ms| {
        k.signed(
            Key::Device(id("phone"), DeviceField::Label),
            json!({"name": name, "kind": "iphone"}),
            at(wall_ms, 0, by),
        )
    };
    // Air relabels the phone studio admitted: it does not count, even
    // stamped later.
    let h = with_base([label("studio", "Pocket", 5), label("air", "Evil", 9)]);
    assert_eq!(h.device(&id("phone")).unwrap().shown_name(), Some("Pocket"));
    // Air may not write it at all.
    let mut air = kit().with("air", base());
    let mut hlc = Hlc::default();
    assert_eq!(
        air.write(
            &id("air"),
            &mut hlc,
            9,
            Key::Device(id("phone"), DeviceField::Label),
            json!({"name": "Evil"}),
        ),
        Err(Refused::NotYours)
    );
}

#[test]
fn a_device_is_listed_only_when_a_device_that_may_admit_admitted_it() {
    let k = kit();
    let h = with_base([
        // The phone may not admit.
        k.admit("ghost1", "mac", true, at(5, 0, "phone")),
        // A device never admitted may not either.
        k.admit("ghost2", "mac", true, at(5, 0, "nobody")),
        // A forged admission in studio's name, signed by air's key.
        k.signed_as(
            "air",
            Key::Device(id("ghost3"), DeviceField::Joined),
            json!({"key": public("ghost3"), "kind": "mac", "admits": true}),
            at(5, 0, "studio"),
        ),
        // A device admitting itself, when it is not the first.
        k.admit("ghost4", "mac", true, at(5, 0, "ghost4")),
        // Air, a computer, may admit.
        k.admit("mini", "mac", true, at(6, 0, "air")),
    ]);
    assert_eq!(
        ids(h.devices()),
        ["air", "cloud", "mini", "phone", "studio"]
    );
    assert_eq!(h.admission(&id("mini")).unwrap().by, id("air"));
    // With no first device known, nothing counts.
    let mut lost = Household::trusting(Trust {
        label: LABEL,
        root: None,
        signer: None,
        families: &[],
    });
    let merged = lost.merge(base());
    assert_eq!((merged.kept.len(), merged.waiting), (0, 4));
    assert!(lost.devices().is_empty());
}

#[test]
fn a_device_keeps_the_kind_it_was_admitted_as() {
    let k = kit();
    let h = with_base([k.signed(
        Key::Device(id("phone"), DeviceField::Kind),
        json!("mac"),
        at(5, 0, "phone"),
    )]);
    let phone = h.device(&id("phone")).unwrap();
    assert_eq!(
        (phone.kind.as_deref(), phone.shown_kind()),
        (Some("iphone"), Some("iphone"))
    );
    assert!(!h.admission(&id("phone")).unwrap().admits);
}

/// The verifier's second finding: a removal stamped before its writer
/// was admitted does not count, however early.
#[test]
fn a_backdated_removal_locks_no_one_out() {
    let k = kit();
    let late = |device: &str| k.admit(device, "mac", true, at(1000, 0, "studio"));
    let h = household([
        k.founding(1),
        late("thief"),
        removed("studio", 1, "thief"),
        removed("studio", 999, "thief"),
        removed("air", 1, "thief"),
    ]);
    assert!(!h.is_removed(&id("studio")));
    assert!(h.is_member(&id("studio")));
    // Its records from well before its admission do not count either.
    let admitted_at = 1_000_000;
    let thief = |record| {
        household([
            k.founding(1),
            k.admit("thief", "mac", true, at(admitted_at, 0, "studio")),
            record,
        ])
    };
    assert_eq!(
        thief(runner("thief", 500, "thief")).assignment(&work()),
        None
    );
    // Within the slack just before it, they do: its first exchange.
    let first = thief(runner("thief", admitted_at - ADMIT_SLACK_MS / 2, "thief"));
    assert_eq!(first.assignment(&work()).unwrap().runner, id("thief"));
}

#[test]
fn two_devices_that_remove_each_other_are_both_removed() {
    for order in [[0, 1], [1, 0]] {
        let removals = [removed("air", 10, "studio"), removed("studio", 12, "air")];
        let h = with_base(order.map(|n| removals[n].clone()));
        assert!(
            h.is_removed(&id("air")) && h.is_removed(&id("studio")),
            "{order:?}"
        );
        // Cloud, a computer, is left to admit others.
        assert!(h.is_member(&id("cloud")));
        // Stamped the other way round, the same.
        let reversed = with_base([removed("air", 12, "studio"), removed("studio", 10, "air")]);
        assert!(reversed.is_removed(&id("air")) && reversed.is_removed(&id("studio")));
    }
    // A third device's removal stops the removed one's later removals.
    let h = with_base([removed("air", 10, "cloud"), removed("phone", 12, "air")]);
    assert!(h.is_removed(&id("air")) && !h.is_removed(&id("phone")));
}

#[test]
fn the_last_device_that_may_admit_is_never_locked_out() {
    let k = kit();
    // Two computers that remove each other: the first one admitted stays.
    let pair = [
        k.founding(1),
        k.admit("air", "mac", true, at(2, 0, "studio")),
    ];
    for removals in [
        vec![removed("air", 10, "studio"), removed("studio", 9, "air")],
        vec![removed("air", 9, "studio"), removed("studio", 10, "air")],
    ] {
        let h = household(pair.iter().cloned().chain(removals.clone()));
        assert!(h.is_member(&id("studio")), "{removals:?}");
        assert!(h.is_removed(&id("air")), "{removals:?}");
    }
    // One removal alone stands: air is left, and may admit.
    let h = household(pair.iter().cloned().chain([removed("studio", 9, "air")]));
    assert!(h.is_removed(&id("studio")) && h.is_member(&id("air")));
    // A phone alone with studio cannot remove it.
    let h = household([
        k.founding(1),
        k.admit("phone", "iphone", false, at(2, 0, "studio")),
        removed("studio", 3, "phone"),
    ]);
    assert!(h.is_member(&id("studio")));
    // Over random removals, someone who may admit always stays.
    for seed in 0..300 {
        let mut rng = Rng::new(seed);
        let names = ["studio", "air", "cloud", "mini", "phone"];
        let mut records = base();
        records.push(k.admit("mini", "mac", true, at(3, 0, "air")));
        for _ in 0..rng.below(12) {
            let by = *rng.pick(&names).unwrap();
            let of = *rng.pick(&names).unwrap();
            if by != of {
                records.push(removed(of, rng.below(20) + 1, by));
            }
        }
        let h = household(records);
        let standing = h
            .devices()
            .iter()
            .any(|d| h.admission(&d.id).is_some_and(|a| a.admits));
        assert!(standing, "seed {seed}");
    }
}

#[test]
fn a_removed_device_stays_removed_and_its_later_records_do_not_count() {
    let k = kit();
    let mut h = with_base([
        runner("studio", 5, "studio"),
        removed("air", 10, "studio"),
        runner("air", 20, "air"),
        k.signed(
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
            at(20, 1, "air"),
        ),
    ]);
    assert!(h.is_removed(&id("air")) && !h.is_member(&id("air")));
    assert_eq!(h.assignment(&work()).unwrap().runner, id("studio"));
    assert_eq!(ids(h.devices()), ["cloud", "phone", "studio"]);
    // Admitted again, by anyone, under its old id or its old key: no.
    h.merge([
        k.admit("air", "mac", true, at(30, 0, "studio")),
        k.signed(
            Key::Device(id("air2"), DeviceField::Joined),
            json!({"key": public("air"), "kind": "mac", "admits": true}),
            at(30, 0, "cloud"),
        ),
    ]);
    assert!(h.is_removed(&id("air")));
    assert!(!h.is_member(&id("air2")));
    // Its admitter writing its admission over, later, does not bring it
    // back either: the removal counts from the new admission on.
    let h = household([
        k.founding(1),
        k.admit("cloud", "linux", true, at(2, 0, "studio")),
        removed("phone", 6, "cloud"),
        k.admit("phone", "iphone", false, at(9, 0, "studio")),
    ]);
    assert!(h.is_removed(&id("phone")));
}

#[test]
fn a_second_key_for_a_device_is_a_claim_on_it_and_removes_it() {
    let k = kit();
    let claim = k.signed(
        Key::Device(id("phone"), DeviceField::Joined),
        json!({"key": public("air"), "kind": "mac", "admits": true}),
        at(10, 0, "air"),
    );
    let h = with_base([claim]);
    assert!(h.is_removed(&id("phone")));
    // Records signed with the claimed key never count as the phone's.
    let h = with_base([k.signed_as(
        "air",
        Key::Device(id("phone"), DeviceField::Name),
        json!("Evil"),
        at(10, 0, "phone"),
    )]);
    assert_eq!(h.device(&id("phone")).unwrap().name, None);
}

#[test]
fn an_old_signed_record_sent_again_does_not_roll_back() {
    let old = runner("air", 10, "studio");
    let new = runner("cloud", 20, "studio");
    let mut h = with_base([old.clone(), new]);
    let merged = h.merge([old]);
    assert!(merged.kept.is_empty());
    assert_eq!(h.assignment(&work()).unwrap().runner, id("cloud"));
}

/// Each case: records merged in this order, then the runner of "work".
#[test]
fn the_newest_stamp_wins_and_removals_stay() {
    let k = kit();
    type Case = (&'static str, Vec<Record>, Option<&'static str>);
    let cases: Vec<Case> = vec![
        (
            "one write",
            vec![runner("studio", 10, "air")],
            Some("studio"),
        ),
        (
            "a later stamp overwrites",
            vec![runner("studio", 10, "air"), runner("air", 11, "studio")],
            Some("air"),
        ),
        (
            "an older stamp arriving late is ignored",
            vec![runner("air", 11, "studio"), runner("studio", 10, "air")],
            Some("air"),
        ),
        (
            "same time: the counter decides",
            vec![
                k.signed(Key::Runner(work()), json!("cloud"), at(10, 1, "air")),
                k.signed(Key::Runner(work()), json!("air"), at(10, 0, "studio")),
            ],
            Some("cloud"),
        ),
        (
            "same time and counter: the writer id decides",
            vec![runner("cloud", 10, "air"), runner("air", 10, "studio")],
            Some("air"),
        ),
        (
            "a write by a device after its removal is ignored, and the older value comes back",
            vec![
                runner("studio", 10, "studio"),
                removed("air", 20, "studio"),
                runner("air", 30, "air"),
            ],
            Some("studio"),
        ),
        (
            "the removal arriving last still hides it",
            vec![
                runner("studio", 10, "studio"),
                runner("air", 30, "air"),
                removed("air", 20, "studio"),
            ],
            Some("studio"),
        ),
        (
            "what a removed device wrote before its removal stays",
            vec![runner("cloud", 10, "air"), removed("air", 20, "studio")],
            Some("cloud"),
        ),
        (
            "a value of the wrong shape is not read; the older one is",
            vec![
                runner("studio", 10, "air"),
                k.signed(Key::Runner(work()), json!(42), at(11, 0, "cloud")),
            ],
            Some("studio"),
        ),
        ("nobody named a runner", vec![], None),
    ];
    for (name, records, expected) in cases {
        let h = with_base(records);
        assert_eq!(
            h.assignment(&work()).map(|a| a.runner),
            expected.map(id),
            "{name}"
        );
    }
}

#[test]
fn writes_are_refused_with_a_reason() {
    let me = id("studio");
    let mut hlc = Hlc::default();
    let mut h = with_base([removed("cloud", 3, "studio")]);
    let cases: [(&str, Key, Value, Result<(), Refused>); 12] = [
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
            "an admission that is no admission",
            Key::Device(id("mini"), DeviceField::Joined),
            json!(true),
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
            "admitting one removed",
            Key::Device(id("cloud"), DeviceField::Joined),
            json!({"key": public("cloud"), "kind": "linux"}),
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
            "removing myself",
            Key::Device(me.clone(), DeviceField::Removed),
            json!(true),
            Err(Refused::NotYours),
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
    // Writing as a device whose key this copy does not hold: no.
    assert_eq!(
        h.write(&id("air"), &mut hlc, 100, Key::Usual, json!([]))
            .map(|_| ()),
        Err(Refused::Unsigned)
    );
    // A removed device writes nothing.
    let mut air = kit().with(
        "air",
        base().into_iter().chain([removed("air", 50, "studio")]),
    );
    assert_eq!(
        air.write(&id("air"), &mut hlc, 100, Key::Usual, json!([]))
            .map(|_| ()),
        Err(Refused::WriterRemoved)
    );
}

#[test]
fn a_write_beats_this_devices_last_one_even_with_a_fresh_clock() {
    let me = id("studio");
    let mut h = with_base([runner("air", 500, "studio")]);
    // A clock that knows nothing, at an earlier time.
    let mut hlc = Hlc::default();
    let record = h
        .write(&me, &mut hlc, 100, Key::Runner(work()), json!("studio"))
        .unwrap();
    assert!(record.at > at(500, 0, "studio"));
    assert!(record.sig.is_some());
    assert_eq!(h.assignment(&work()).unwrap().runner, me);
}

#[test]
fn the_household_reads_devices_assignments_and_the_usual_order() {
    let k = kit();
    let h = with_base([
        k.signed(
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
            at(3, 0, "air"),
        ),
        k.signed(
            Key::Device(id("air"), DeviceField::Abilities),
            json!(["agent", "key.openai"]),
            at(3, 2, "air"),
        ),
        k.signed(
            Key::Device(id("air"), DeviceField::Listen),
            json!(["100.64.0.2:47821"]),
            at(3, 3, "air"),
        ),
        runner("studio", 4, "air"),
        k.signed(
            Key::Fallback(work()),
            json!({"order": ["air"]}),
            at(4, 1, "air"),
        ),
        k.signed(Key::Usual, json!(["studio", "air"]), at(4, 2, "studio")),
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
fn a_device_gets_only_the_records_it_has_not_seen_oldest_first_in_pages() {
    let a = with_base([runner("studio", 5, "air"), runner("air", 7, "studio")]);
    let mut b = kit().household("cloud");
    assert_eq!(a.since(&b.seen()).len(), 6);
    b.merge(a.since(&b.seen()));
    assert_eq!(a.since(&b.seen()).len(), 0);
    assert_eq!(b, a);
    let seen = b.seen();
    assert_eq!(seen.0.get(&id("studio")), Some(&at(7, 0, "studio")));
    // Pages are cut in stamp order, so what a page brings moves seen on.
    let mut c = kit().household("cloud");
    let mut calls = 0;
    loop {
        let page = a.page(&c.seen(), 2, usize::MAX);
        if page.is_empty() {
            break;
        }
        assert!(page.windows(2).all(|w| w[0].at <= w[1].at));
        c.merge(page);
        calls += 1;
    }
    assert_eq!((calls, c == a), (3, true));
    // A byte bound still sends one record, however large.
    assert_eq!(a.page(&Seen::default(), 10, 1).len(), 1);
}

/// The verifier's fourth finding: 8192 records sent at once. A copy keeps
/// the newest [`MAX_RECORDS`] of them, no reply carries more than
/// [`crate::MAX_PAGE_RECORDS`], and pages bring the whole copy over.
#[test]
fn eight_thousand_records_are_capped_and_cross_in_pages() {
    let k = kit();
    let mut records = base();
    for n in 0..8192u32 {
        records.push(k.signed(
            Key::Device(id("air"), DeviceField::Listen),
            json!([format!("100.64.0.{}:1", n % 250)]),
            at(10 + u64::from(n), 0, "air"),
        ));
        // Each a new key, so all are kept.
        records.pop();
        records.push(k.signed(
            Key::Runner(Thing::new("room.agent", format!("r{n}")).unwrap()),
            json!("air"),
            at(10 + u64::from(n), 0, "air"),
        ));
    }
    let a = household(records);
    assert_eq!(a.records().count(), 4 + MAX_RECORDS);
    let runner = |n: u32| Key::Runner(Thing::new("room.agent", format!("r{n}")).unwrap());
    assert!(
        a.records().any(|r| r.key == runner(8191)),
        "the newest stay"
    );
    assert!(!a.records().any(|r| r.key == runner(0)), "the oldest go");
    let mut b = kit().household("cloud");
    let mut calls = 0;
    loop {
        let page = a.page(&b.seen(), crate::MAX_PAGE_RECORDS, crate::MAX_PAGE_BYTES);
        if page.is_empty() {
            break;
        }
        assert!(page.len() <= crate::MAX_PAGE_RECORDS);
        b.merge(page);
        calls += 1;
    }
    assert_eq!(calls, 2);
    assert_eq!(b, a);
}

#[test]
fn keys_this_build_cannot_read_are_kept_signed_and_capped_per_writer() {
    let k = kit();
    let later = k.signed(
        Key::Other("keys/work".into()),
        json!({"endpoint": "x"}),
        at(5, 0, "air"),
    );
    let a = with_base([later.clone()]);
    assert!(a.since(&Seen::default()).contains(&later));
    // From a device never admitted: not kept, not passed on.
    let stranger = k.signed(Key::Other("keys/x".into()), json!(1), at(5, 0, "stranger"));
    let b = with_base([stranger.clone()]);
    assert!(!b.since(&Seen::default()).contains(&stranger));
    // Junk: only each writer's newest few are kept, and others' stay.
    let junk = (0..200u64).map(|n| {
        k.signed(
            Key::Other(format!("junk/{n}")),
            json!(n),
            at(100 + n, 0, "phone"),
        )
    });
    let c = with_base(junk.chain([later.clone()]));
    let kept_junk = c
        .records()
        .filter(|r| r.at.by == id("phone") && matches!(r.key, Key::Other(_)))
        .count();
    assert_eq!(kept_junk, MAX_OTHER_PER_WRITER);
    assert!(c.records().any(|r| *r == later));
    assert!(c.records().any(|r| r.key == Key::Other("junk/199".into())));
    assert!(!c.records().any(|r| r.key == Key::Other("junk/0".into())));
}

#[test]
fn keys_in_a_declared_family_keep_their_own_bound_and_others_stay_capped() {
    const FAMILIES: &[Family] = &[
        Family {
            prefix: "app.room/",
            per_writer: 600,
        },
        Family {
            prefix: "app.small/",
            per_writer: 2,
        },
    ];
    let k = kit().with_families(FAMILIES);
    let mut records = base();
    records.extend((0..500u64).map(|n| {
        k.signed(
            Key::Other(format!("app.room/{n}")),
            json!(n),
            at(100 + n, 0, "air"),
        )
    }));
    records.extend((0..5u64).map(|n| {
        k.signed(
            Key::Other(format!("app.small/{n}")),
            json!(n),
            at(700 + n, 0, "air"),
        )
    }));
    records.extend((0..100u64).map(|n| {
        k.signed(
            Key::Other(format!("junk/{n}")),
            json!(n),
            at(800 + n, 0, "air"),
        )
    }));
    let count = |h: &Household, prefix: &str| {
        h.records()
            .filter(|r| matches!(&r.key, Key::Other(text) if text.starts_with(prefix)))
            .count()
    };
    let whole = k.with("studio", records.clone());
    assert_eq!(count(&whole, "app.room/"), 500, "a writer keeps all 500");
    assert_eq!(count(&whole, "app.small/"), 2);
    assert_eq!(
        count(&whole, "junk/"),
        MAX_OTHER_PER_WRITER,
        "junk stays capped"
    );
    assert_eq!(
        whole.value(&Key::Other("app.small/4".into())),
        Some(&json!(4)),
        "the newest win"
    );
    // Without the families, the app's keys are junk too.
    let plain = kit().with("studio", records.clone());
    assert_eq!(
        count(&plain, "app.room/") + count(&plain, "app.small/") + count(&plain, "junk/"),
        MAX_OTHER_PER_WRITER
    );
    // In any order and grouping, the same.
    let mut shuffled = records;
    Rng::new(11).shuffle(&mut shuffled);
    let mut again = k.household("studio");
    for part in shuffled.chunks(37) {
        again.merge(part.to_vec());
    }
    assert_eq!(again, whole);
    // Written one by one through the device's own path, the same bounds.
    let mut own = k.with("air", base());
    let mut hlc = Hlc::default();
    for n in 0..500u64 {
        own.write(
            &id("air"),
            &mut hlc,
            100 + n,
            Key::Other(format!("app.room/{n}")),
            json!(n),
        )
        .unwrap();
    }
    for n in 0..100u64 {
        own.write(
            &id("air"),
            &mut hlc,
            800 + n,
            Key::Other(format!("junk/{n}")),
            json!(n),
        )
        .unwrap();
    }
    assert_eq!(count(&own, "app.room/"), 500);
    assert_eq!(count(&own, "junk/"), MAX_OTHER_PER_WRITER);
}

#[test]
fn counted_gives_each_writers_record_that_counts_oldest_first() {
    let key = Key::Other("app.thing/one".into());
    let k = kit();
    let h = with_base([
        k.signed(key.clone(), json!("cloud"), at(30, 0, "cloud")),
        k.signed(key.clone(), json!("air old"), at(10, 0, "air")),
        k.signed(key.clone(), json!("air"), at(20, 0, "air")),
        removed("phone", 15, "studio"),
        k.signed(key.clone(), json!("phone late"), at(40, 0, "phone")),
        k.signed(key.clone(), json!("stranger"), at(50, 0, "stranger")),
    ]);
    let read: Vec<&Value> = h.counted(&key).into_iter().map(|r| &r.value).collect();
    assert_eq!(read, [&json!("air"), &json!("cloud")]);
    assert_eq!(h.value(&key), Some(&json!("cloud")));
}

#[test]
fn past_the_bound_the_writer_with_most_loses_its_oldest_first() {
    let k = kit();
    let thing = |n: u64| Thing::new("room.agent", format!("r{n}")).unwrap();
    let mut records = base();
    // Air floods; studio and cloud write a few each.
    records.extend(
        (0..50u64).map(|n| k.signed(Key::Runner(thing(n)), json!("air"), at(100 + n, 0, "air"))),
    );
    records.extend((0..3u64).map(|n| {
        k.signed(
            Key::Fallback(thing(n)),
            json!("none"),
            at(10 + n, 0, "studio"),
        )
    }));
    records
        .extend((0..3u64).map(|n| k.signed(Key::Usual, json!(["cloud"]), at(10 + n, 0, "cloud"))));
    let h = kit()
        .household("studio")
        .with_caps(MAX_MEMBERS, MAX_OTHER_PER_WRITER, 20);
    let mut h = h;
    h.merge(records.clone());
    let count = |by: &str| {
        h.records()
            .filter(|r| r.at.by == id(by) && !r.key.ledger())
            .count()
    };
    // Studio keeps its 3, cloud its 1 (one key), air the rest of 20.
    assert_eq!((count("studio"), count("cloud"), count("air")), (3, 1, 16));
    assert!(h.assignment(&thing(49)).is_some() && h.assignment(&thing(0)).is_none());
    // Admissions are never dropped.
    assert_eq!(h.devices().len(), 4);
    // In any order, the same.
    let mut shuffled = records;
    Rng::new(7).shuffle(&mut shuffled);
    let mut again = kit()
        .household("studio")
        .with_caps(MAX_MEMBERS, MAX_OTHER_PER_WRITER, 20);
    for part in shuffled.chunks(9) {
        again.merge(part.to_vec());
    }
    assert_eq!(again, h);
}

#[test]
fn a_record_that_comes_before_its_writers_admission_waits_for_it() {
    let k = kit();
    let mut h = household([k.founding(1)]);
    let early = runner("air", 5, "air");
    let merged = h.merge([early.clone()]);
    assert_eq!((merged.kept.len(), merged.waiting), (0, 1));
    let merged = h.merge([k.admit("air", "mac", true, at(4, 0, "studio"))]);
    assert_eq!(
        merged.kept.len(),
        2,
        "the admission and the record that waited"
    );
    assert_eq!(h.assignment(&work()).unwrap().runner, id("air"));
    // Its own records that wait go out with its offers.
    let mut air = kit().with("air", [k.founding(1)]);
    let mut hlc = Hlc::default();
    let mine = air
        .write(
            &id("air"),
            &mut hlc,
            5,
            Key::Device(id("air"), DeviceField::Name),
            json!("Air"),
        )
        .unwrap();
    assert_eq!(air.records().count(), 1);
    assert!(air.since(&Seen::default()).contains(&mine));
}

/// A record from a small world of signed writers, so keys, writers and
/// stamps collide often, and some writers are never admitted.
fn random_record(rng: &mut Rng) -> Record {
    let k = kit();
    let writers = ["studio", "air", "cloud", "phone", "ghost"];
    let device = id(rng.pick(&writers).unwrap());
    let things = [work(), Thing::new("applet", "lists").unwrap()];
    let key = match rng.below(9) {
        0 => Key::Device(device.clone(), *rng.pick(&DeviceField::ALL).unwrap()),
        1 | 2 => Key::Device(device.clone(), DeviceField::Name),
        3 => Key::Runner(rng.pick(&things).unwrap().clone()),
        4 => Key::Fallback(rng.pick(&things).unwrap().clone()),
        5 => Key::Usual,
        6 => Key::Grant {
            by: device.clone(),
            to: id(rng.pick(&writers).unwrap()),
        },
        7 => Key::Device(device.clone(), DeviceField::Removed),
        _ => Key::Other("later/x".into()),
    };
    let values = [
        json!(true),
        json!(false),
        json!("air"),
        json!("cloud"),
        json!(["air", "studio"]),
        json!("none"),
        json!({"order": ["cloud", "air"]}),
        json!({"name": "Pocket"}),
        json!(7),
    ];
    let value = match &key {
        Key::Device(d, DeviceField::Joined) => {
            json!({"key": public(d.as_str()), "kind": "mac", "admits": rng.chance(500)})
        }
        _ => rng.pick(&values).unwrap().clone(),
    };
    let by = match &key {
        Key::Device(d, f) if f.own() && rng.chance(800) => d.clone(),
        Key::Grant { by, .. } if rng.chance(800) => by.clone(),
        _ => id(rng.pick(&writers).unwrap()),
    };
    let stamp = Stamp {
        wall_ms: rng.below(12) + 2,
        n: rng.below(2) as u32,
        by,
    };
    if rng.chance(50) {
        // Now and then a forgery: signed by another device's key.
        let as_ = *rng.pick(&writers).unwrap();
        return k.signed_as(as_, key, value, stamp);
    }
    k.signed(key, value, stamp)
}

/// What a device would show: the merge laws must hold for these too.
fn views(h: &Household) -> String {
    let things = [work(), Thing::new("applet", "lists").unwrap()];
    let names = ["studio", "air", "cloud", "phone", "ghost"];
    format!(
        "{:?} {:?} {:?} {:?}",
        h.devices(),
        things.iter().map(|t| h.assignment(t)).collect::<Vec<_>>(),
        h.usual(),
        names.map(|x| (h.is_removed(&id(x)), h.granted(&id("air"), &id(x)))),
    )
}

#[test]
fn the_merge_is_commutative_associative_and_idempotent() {
    let k = kit();
    for seed in 0..1000 {
        let mut rng = Rng::new(seed);
        let mut records: Vec<Record> = vec![
            k.founding(1),
            k.admit("air", "mac", true, at(1 + rng.below(3), 0, "studio")),
        ];
        records.extend((0..rng.below(40) + 1).map(|_| random_record(&mut rng)));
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
        let mut b_records: Vec<Record> = b.since(&Seen::default());
        b_records.extend(right.iter().cloned());
        rng.shuffle(&mut b_records);
        a.merge(b_records);
        assert_eq!(a, whole, "grouping, seed {seed}");

        // Twice is once.
        let mut again = whole.clone();
        let merged = again.merge(records.clone());
        assert!(merged.kept.is_empty(), "seed {seed}");
        assert_eq!(again, whole, "idempotent, seed {seed}");
        assert_eq!(views(&a), views(&whole), "views, seed {seed}");
        // What a copy passes on is what it keeps: another device that takes
        // only that ends alike.
        let relayed = household(whole.since(&Seen::default()));
        assert_eq!(relayed, whole, "relay, seed {seed}");
        assert_eq!(views(&relayed), views(&whole), "relay views, seed {seed}");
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
                kit().signed(key.clone(), json!("old"), at(10, 0, "air")),
                kit().signed(key.clone(), json!("new"), at(20, 0, "studio")),
            ],
            Some(json!("new")),
        ),
        (
            "a removed writer's later edit does not count",
            vec![
                kit().signed(key.clone(), json!("kept"), at(10, 0, "studio")),
                removed("air", 15, "studio"),
                kit().signed(key.clone(), json!("late"), at(20, 0, "air")),
            ],
            Some(json!("kept")),
        ),
        (
            "what a writer wrote before its removal still counts",
            vec![
                kit().signed(key.clone(), json!("before"), at(10, 0, "air")),
                removed("air", 15, "studio"),
            ],
            Some(json!("before")),
        ),
        (
            "another key is not read",
            vec![kit().signed(
                Key::Other("app.thing/two/name".into()),
                json!("x"),
                at(10, 0, "air"),
            )],
            None,
        ),
    ];
    for (case, records, want) in cases {
        let h = with_base(records);
        assert_eq!(h.value(&key).cloned(), want, "{case}");
    }
}

#[test]
fn a_label_names_a_device_until_it_names_itself() {
    let k = kit();
    let label = |value: Value, wall_ms: u64| {
        k.signed(
            Key::Device(id("phone"), DeviceField::Label),
            value,
            at(wall_ms, 0, "studio"),
        )
    };
    let own_name = |value: &str| {
        k.signed(
            Key::Device(id("phone"), DeviceField::Name),
            json!(value),
            at(3, 0, "phone"),
        )
    };
    // (records, shown name)
    let cases: [(Vec<Record>, Option<&str>); 5] = [
        (vec![], None),
        (
            vec![label(json!({"name": "iPhone", "kind": "iphone"}), 3)],
            Some("iPhone"),
        ),
        (
            vec![label(json!({"name": "iPhone"}), 3), own_name("Pocket")],
            Some("Pocket"),
        ),
        // A label with nothing in it, or of the wrong shape, is never read.
        (vec![label(json!({}), 3)], None),
        (vec![label(json!("iPhone"), 3)], None),
    ];
    for (n, (records, name)) in cases.into_iter().enumerate() {
        let h = with_base(records);
        let device = h.device(&id("phone")).unwrap();
        assert_eq!(device.shown_name(), name, "case {n}");
        assert_eq!(device.shown_kind(), Some("iphone"), "case {n}");
    }
    // A removed device's label goes with it.
    let h = with_base([
        label(json!({"name": "iPhone"}), 3),
        removed("phone", 7, "studio"),
    ]);
    assert_eq!(h.device(&id("phone")), None);
}

#[test]
fn a_copy_that_only_reads_signs_nothing() {
    let mut reader = Household::trusting(Trust {
        label: LABEL,
        root: Some(kit().root()),
        signer: None,
        families: &[],
    });
    reader.merge(base());
    assert_eq!(reader.devices().len(), 4);
    let mut hlc = Hlc::default();
    assert_eq!(
        reader
            .write(&id("studio"), &mut hlc, 5, Key::Usual, json!([]))
            .map(|_| ()),
        Err(Refused::Unsigned)
    );
    // write_as signs with the signer given.
    let record = reader
        .write_as(&signer("studio"), &mut hlc, 5, Key::Usual, json!(["air"]))
        .unwrap();
    assert!(record.sig.is_some());
    assert_eq!(reader.usual(), [id("air")]);
}

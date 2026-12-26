//! Every key has one device that writes it, fixed by the key itself.

use super::*;
use crate::run::RunId;

fn run() -> RunId {
    RunId::new("r1").unwrap()
}

/// One key of every kind there is, about `named`, as the record table
/// lists them. A new kind of key does not compile here until it is added.
fn every_kind(named: &DeviceId, other: &DeviceId) -> Vec<Key> {
    let thing = || Thing::new("room.agent", "desk").unwrap();
    let mut keys: Vec<Key> = DeviceField::ALL
        .into_iter()
        .map(|field| Key::Device(named.clone(), field))
        .collect();
    keys.extend([
        Key::Runner(thing()),
        Key::Fallback(thing()),
        Key::Usual,
        Key::Own(named.clone(), Choice::Runner(thing())),
        Key::Own(named.clone(), Choice::Fallback(thing())),
        Key::Own(named.clone(), Choice::Usual),
        Key::Grant {
            by: named.clone(),
            to: other.clone(),
        },
        Key::Ask {
            asker: named.clone(),
            runner: other.clone(),
            run: run(),
        },
        Key::Ran {
            runner: named.clone(),
            asker: other.clone(),
            run: run(),
        },
        Key::Near {
            from: named.clone(),
            to: other.clone(),
        },
    ]);
    // What an application adds, and what a later build may.
    keys.extend(
        [
            format!("keyset/{named}x1/name"),
            format!("keyset/{named}x1/removed"),
            format!("keys/{named}/room.agent/desk"),
            "keys/room.agent/desk".to_owned(),
            "keyset/oldformat/name".to_owned(),
            format!("later/{named}"),
            format!("later/{named}/{other}"),
            format!("later/x/{other}"),
            "later/thing".to_owned(),
            "later".to_owned(),
            format!("device/{named}/later"),
            format!("send/{named}/{other}"),
            format!("ask/{named}/{other}"),
            format!("ran/{named}/{other}/a.b"),
            format!("near/{named}"),
        ]
        .map(Key::Other),
    );
    for key in &keys {
        match key {
            Key::Device(_, _)
            | Key::Runner(_)
            | Key::Fallback(_)
            | Key::Usual
            | Key::Own(_, Choice::Runner(_) | Choice::Fallback(_) | Choice::Usual)
            | Key::Grant { .. }
            | Key::Ask { .. }
            | Key::Ran { .. }
            | Key::Near { .. }
            | Key::Other(_) => {}
        }
    }
    keys
}

/// Whatever the kind, no device but the one the key names and the first
/// computer writes it; and each key has a writer, but the retired ones and
/// a message that does not read.
#[test]
fn no_kind_of_key_takes_any_other_writer() {
    let (first, named, other) = (id("my-mac"), id("my-air"), id("liar"));
    for key in every_kind(&named, &other) {
        let text = key.to_string();
        assert_eq!(Key::parse(&text), Some(key.clone()), "{text} reads back");
        assert!(!key.writable(&other, &first), "{text} takes any member");
        // A key that does not name the device does not take it either.
        let names_it = text
            .split('/')
            .nth(1)
            .is_some_and(|part| part.starts_with(named.as_str()));
        if !names_it {
            assert!(!key.writable(&named, &first), "{text}");
        }
        let writers = [&first, &named]
            .into_iter()
            .filter(|writer| key.writable(writer, &first))
            .count();
        // Retired, or a text that only starts as a message does.
        let nobodys = matches!(&key, Key::Other(text)
            if ["send/", "ask/", "ran/", "near/"].iter().any(|start| text.starts_with(start)));
        assert_eq!(writers == 0, nobodys, "{text}: {writers} writers");
    }
}

/// The table of docs/security-model.md, row by row: who writes each kind.
#[test]
fn the_writer_of_each_kind_is_the_one_the_table_says() {
    let (first, named, other) = (id("my-mac"), id("my-air"), id("liar"));
    let device = |field| Key::Device(named.clone(), field);
    let thing = Thing::new("room.agent", "desk").unwrap();
    // (key, the first computer writes it, the device it names writes it)
    let table = [
        (device(DeviceField::Joined), true, false),
        (device(DeviceField::Removed), true, true),
        (device(DeviceField::Label), true, false),
        (device(DeviceField::Name), false, true),
        (device(DeviceField::Kind), false, true),
        (device(DeviceField::Abilities), false, true),
        (device(DeviceField::Listen), false, true),
        (Key::Runner(thing.clone()), true, false),
        (Key::Fallback(thing.clone()), true, false),
        (Key::Usual, true, false),
        (Key::Runner(thing.clone()).own(&named), false, true),
        (Key::Fallback(thing).own(&named), false, true),
        (Key::Usual.own(&named), false, true),
        (
            Key::Grant {
                by: named.clone(),
                to: other.clone(),
            },
            false,
            true,
        ),
        // The three messages: the first computer forges none.
        (
            Key::Ask {
                asker: named.clone(),
                runner: other.clone(),
                run: run(),
            },
            false,
            true,
        ),
        (
            Key::Ran {
                runner: named.clone(),
                asker: other.clone(),
                run: run(),
            },
            false,
            true,
        ),
        (
            Key::Near {
                from: named.clone(),
                to: other.clone(),
            },
            false,
            true,
        ),
        (Key::Other(format!("keyset/{named}x/name")), true, true),
        (Key::Other("keys/r".into()).own(&named), true, true),
        (Key::Other("keys/r".into()), true, false),
    ];
    for (key, by_first, by_named) in table {
        assert_eq!(key.writable(&first, &first), by_first, "{key}: first");
        assert_eq!(key.writable(&named, &first), by_named, "{key}: named");
        assert!(!key.writable(&other, &first), "{key}: another");
    }
    // Nobody removes the first computer, itself included.
    let gone = Key::Device(first.clone(), DeviceField::Removed);
    for writer in [&first, &named] {
        assert!(!gone.writable(writer, &first));
    }
}

/// A row a build before kept under a key its writer may not write any
/// more goes from storage at the next load, this device's own too.
#[test]
fn a_retired_or_misplaced_row_leaves_storage() {
    use std::cell::RefCell;
    struct Rows(RefCell<Vec<Record>>);
    impl crate::Store for Rows {
        type Error = ();
        fn load(&self) -> Result<Vec<Record>, ()> {
            Ok(self.0.borrow().clone())
        }
        fn keep(&self, _: &[Record]) -> Result<(), ()> {
            Ok(())
        }
        fn forget(&self, slots: &[(Key, DeviceId)]) -> Result<(), ()> {
            self.0
                .borrow_mut()
                .retain(|row| !slots.contains(&(row.key.clone(), row.at.by.clone())));
            Ok(())
        }
        fn trust(&self) -> Result<Trust, ()> {
            Ok(kit().trust("my-air"))
        }
    }
    let k = kit();
    let send = Key::parse(&format!("send/{}/{}", id("my-air"), id("liar"))).unwrap();
    let kept = by("my-air", Key::Usual, json!([]), 22);
    let rows = Rows(RefCell::new(vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        k.signed(send, json!(true), at(20, 0, "my-air")),
        k.signed(Key::Usual, json!([]), at(21, 0, "my-air")),
        kept.clone(),
    ]));
    let household = Household::load(&rows).unwrap();
    assert_eq!(household.records().count(), 2);
    assert_eq!(rows.0.borrow().len(), 2);
    assert!(rows.0.borrow().contains(&kept));
}

/// Choosing a computer is consent for that thing while the choice counts:
/// not after the first computer replaced it, and never by an older record.
#[test]
fn consent_is_the_askers_own_choice_that_counts_now() {
    let k = kit();
    let desk = Thing::new("room.agent", "desk").unwrap();
    let (air, mini, liar) = (id("my-air"), id("my-mini"), id("liar"));
    let base = [
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        k.admit("my-mini", "mac", at(11, 0, "my-mac")),
        k.admit("liar", "mac", at(12, 0, "my-mac")),
    ];
    let runner = |who: &str, to: &DeviceId, wall| {
        by(who, Key::Runner(desk.clone()), json!(to.as_str()), wall)
    };
    let fallback =
        |who: &str, value: Value, wall| by(who, Key::Fallback(desk.clone()), value, wall);
    let usual = |who: &str, order: &[&DeviceId], wall| {
        let order: Vec<&str> = order.iter().map(|id| id.as_str()).collect();
        by(who, Key::Usual, json!(order), wall)
    };
    let all = [&mini, &liar, &air];
    // (case, records, the computers my-air's work may go to besides itself)
    let cases: Vec<(&str, Vec<Record>, Vec<&DeviceId>)> = vec![
        ("nothing chosen", vec![usual("my-air", &all, 20)], vec![]),
        ("its runner", vec![runner("my-air", &liar, 20)], vec![&liar]),
        (
            "replaced by the first computer: the older word is over",
            vec![
                runner("my-air", &liar, 20),
                runner("my-mac", &mini, 30),
                usual("my-mac", &all, 31),
            ],
            vec![],
        ),
        (
            "an order it wrote, though the first computer names the runner",
            vec![
                fallback("my-air", json!({ "order": [liar.as_str()] }), 40),
                runner("my-mac", &mini, 30),
            ],
            vec![],
        ),
        (
            "chosen again after that",
            vec![runner("my-mac", &mini, 30), runner("my-air", &mini, 40)],
            vec![&mini],
        ),
        (
            "its own order",
            vec![
                runner("my-air", &air, 20),
                fallback("my-air", json!({ "order": [mini.as_str()] }), 21),
                usual("my-air", &all, 22),
            ],
            vec![&mini],
        ),
        (
            "nowhere else",
            vec![
                runner("my-air", &air, 20),
                fallback("my-air", json!("none"), 21),
                usual("my-air", &all, 22),
            ],
            vec![],
        ),
        (
            "the usual order, its own",
            vec![runner("my-air", &air, 20), usual("my-air", &[&mini], 22)],
            vec![&mini],
        ),
        (
            "the usual order, another member's",
            vec![runner("my-air", &air, 20), usual("liar", &[&liar], 22)],
            vec![],
        ),
        (
            "another member's runner",
            vec![runner("liar", &liar, 20)],
            vec![],
        ),
    ];
    for (case, records, expected) in cases {
        let household = k.with("my-air", base.iter().cloned().chain(records));
        for to in [&mini, &liar] {
            assert_eq!(
                household.sends_for(&desk, &air, to),
                expected.contains(&to),
                "{case}: {:?}",
                crate::testkit::name_of(to)
            );
        }
        assert!(household.sends_for(&desk, &air, &air), "{case}: itself");
    }
}

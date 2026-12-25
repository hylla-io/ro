//! Tests of the one rule: the first computer, plus every device it
//! admitted that it did not remove and that did not leave.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::*;
use crate::testkit::{at, id, signer, Kit};
use crate::{Hlc, PublicKey, Root, Thing};

mod authority;
mod one_writer;
mod property;

fn kit() -> Kit {
    Kit::new("my-mac")
}

fn standing(household: &Household) -> BTreeSet<DeviceId> {
    household
        .devices()
        .into_iter()
        .map(|device| device.id)
        .collect()
}

fn ids(names: &[&str]) -> BTreeSet<DeviceId> {
    names.iter().map(|name| id(name)).collect()
}

/// A record the device named `by` signs, its choices under its own name.
fn by(name: &str, key: Key, value: Value, wall_ms: u64) -> Record {
    kit().signed(kit().mine(name, key), value, at(wall_ms, 0, name))
}

fn refused(household: &mut Household, record: Record) -> Option<Refused> {
    household
        .merge([record])
        .refused
        .first()
        .map(|(_, why)| *why)
}

/// The rule, case by case. Each row: the records, and who stands.
#[test]
fn who_stands_is_the_first_computer_and_every_admitted_device_not_gone() {
    let k = kit();
    type Case = (&'static str, Vec<Record>, &'static [&'static str]);
    let cases: Vec<Case> = vec![
        ("the first computer alone", vec![], &["my-mac"]),
        (
            "an admitted device",
            vec![k.admit("my-air", "mac", at(10, 0, "my-mac"))],
            &["my-mac", "my-air"],
        ),
        (
            "removed by the first computer",
            vec![
                k.admit("my-air", "mac", at(10, 0, "my-mac")),
                k.remove("my-air", at(20, 0, "my-mac")),
            ],
            &["my-mac"],
        ),
        (
            "a removal stamped before the admission counts the same",
            vec![
                k.admit("my-air", "mac", at(20, 0, "my-mac")),
                k.remove("my-air", at(10, 0, "my-mac")),
            ],
            &["my-mac"],
        ),
        (
            "admitted again after its removal: still out, for good",
            vec![
                k.admit("my-air", "mac", at(10, 0, "my-mac")),
                k.remove("my-air", at(20, 0, "my-mac")),
                k.admit("my-air", "linux", at(30, 0, "my-mac")),
            ],
            &["my-mac"],
        ),
        (
            "it left",
            vec![
                k.admit("my-phone", "iphone", at(10, 0, "my-mac")),
                k.leave("my-phone", 5),
            ],
            &["my-mac"],
        ),
        (
            "a leave from a key never admitted changes nothing",
            vec![
                k.admit("my-phone", "iphone", at(10, 0, "my-mac")),
                k.leave("stranger", 5),
            ],
            &["my-mac", "my-phone"],
        ),
        (
            "one leaves, the other stays",
            vec![
                k.admit("my-phone", "iphone", at(10, 0, "my-mac")),
                k.admit("my-air", "mac", at(11, 0, "my-mac")),
                k.leave("my-air", 50),
            ],
            &["my-mac", "my-phone"],
        ),
    ];
    for (case, records, expected) in cases {
        for order in [false, true] {
            let mut records = records.clone();
            if order {
                records.reverse();
            }
            let household = k.with("my-mac", records);
            assert_eq!(standing(&household), ids(expected), "{case}");
        }
    }
}

/// Who may write membership: only the first computer admits and removes;
/// a device removes only itself; nobody removes the first computer.
#[test]
fn only_the_first_computer_writes_membership() {
    let k = kit();
    let base = vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        k.admit("my-phone", "iphone", at(11, 0, "my-mac")),
    ];
    let joined = |device: &str| Key::Device(id(device), DeviceField::Joined);
    let removed = |device: &str| Key::Device(id(device), DeviceField::Removed);
    let cases: Vec<(&str, Record, Option<Refused>)> = vec![
        (
            "another computer admits a device",
            by("my-air", joined("puppet"), json!({"kind": "mac"}), 20),
            Some(Refused::NotYours),
        ),
        (
            "another computer removes a device",
            by("my-air", removed("my-phone"), json!(true), 20),
            Some(Refused::NotYours),
        ),
        (
            "a phone removes the first computer",
            by("my-phone", removed("my-mac"), json!(true), 20),
            Some(Refused::NotYours),
        ),
        (
            "the first computer removes itself",
            by("my-mac", removed("my-mac"), json!(true), 20),
            Some(Refused::NotYours),
        ),
        (
            "a removal that says false",
            by("my-mac", removed("my-air"), json!(false), 20),
            Some(Refused::Shape),
        ),
        (
            "an admission of an id that is no key",
            kit().signed(
                Key::Device(DeviceId::new("studio").unwrap(), DeviceField::Joined),
                json!({"kind": "mac"}),
                at(20, 0, "my-mac"),
            ),
            Some(Refused::Shape),
        ),
        (
            "an admission with a long value",
            by(
                "my-mac",
                joined("my-pad"),
                json!({"kind": "ipad", "x": "y".repeat(200)}),
                20,
            ),
            Some(Refused::TooLong),
        ),
        (
            "a label by another computer",
            by(
                "my-air",
                Key::Device(id("my-phone"), DeviceField::Label),
                json!({"name": "x"}),
                20,
            ),
            Some(Refused::NotYours),
        ),
        (
            "a device leaves",
            by("my-phone", removed("my-phone"), json!(true), 20),
            None,
        ),
    ];
    for (case, record, expected) in cases {
        let mut household = k.with("my-mac", base.clone());
        assert_eq!(refused(&mut household, record), expected, "{case}");
        let left = expected.is_none();
        assert_eq!(
            standing(&household),
            if left {
                ids(&["my-mac", "my-air"])
            } else {
                ids(&["my-mac", "my-air", "my-phone"])
            },
            "{case}"
        );
    }
    // The same rules hold for edits made here.
    let mut air = k.with("my-air", base.clone());
    let mut hlc = Hlc::default();
    assert_eq!(
        air.write(
            &id("my-air"),
            &mut hlc,
            30,
            removed("my-phone"),
            json!(true)
        ),
        Err(Refused::NotYours)
    );
    assert_eq!(
        air.write(
            &id("my-air"),
            &mut hlc,
            30,
            joined("puppet"),
            json!({"kind": "mac"})
        ),
        Err(Refused::NotYours)
    );
    assert!(air
        .write(&id("my-air"), &mut hlc, 30, removed("my-air"), json!(true))
        .is_ok());
    assert!(!air.is_member(&id("my-air")));
    assert_eq!(
        air.write(
            &id("my-air"),
            &mut hlc,
            31,
            Key::Usual.own(&id("my-air")),
            json!([])
        ),
        Err(Refused::WriterRemoved)
    );
}

/// A record whose writer did not sign it, or signed it for another
/// household, never counts, whatever it says.
#[test]
fn a_forged_or_replayed_record_is_refused() {
    let k = kit();
    let mut household = k.with("my-mac", [k.admit("my-air", "mac", at(10, 0, "my-mac"))]);
    // Signed by my-air, but says the first computer wrote it.
    let forged = k.signed_as(
        "my-air",
        Key::Device(id("puppet"), DeviceField::Joined),
        json!({"kind": "mac"}),
        at(20, 0, "my-mac"),
    );
    assert_eq!(refused(&mut household, forged), Some(Refused::Forged));
    // A record from another group whose first computer is another key,
    // even by the same first computer's key admitting the same device.
    let other = Kit::new("their-mac");
    let elsewhere = other.signed_as(
        "my-mac",
        Key::Device(id("puppet"), DeviceField::Joined),
        json!({"kind": "mac"}),
        at(20, 0, "my-mac"),
    );
    assert_eq!(refused(&mut household, elsewhere), Some(Refused::Forged));
    // A record whose writer's id is no key cannot be checked at all.
    let mut nameless = by("my-air", Key::Usual, json!([]), 20);
    nameless.at.by = DeviceId::new("studio").unwrap();
    nameless.key = Key::Usual.own(&nameless.at.by);
    assert_eq!(refused(&mut household, nameless), Some(Refused::Unsigned));
    let mut unsigned = by("my-air", Key::Usual, json!([]), 21);
    unsigned.sig = None;
    assert_eq!(refused(&mut household, unsigned), Some(Refused::Unsigned));
    assert_eq!(standing(&household), ids(&["my-mac", "my-air"]));
    // A first computer whose id is not its key is trusted for nothing.
    let mut trust = k.trust("my-mac");
    trust.root = Some(Root {
        id: DeviceId::new("studio").unwrap(),
        key: crate::testkit::public("my-mac"),
    });
    let mut broken = Household::trusting(trust);
    broken.merge([k.admit("my-air", "mac", at(10, 0, "my-mac"))]);
    assert_eq!(broken.records().count(), 0);
    assert!(broken.devices().is_empty());
}

/// A device's kind is the one it was admitted as, whatever it says.
#[test]
fn a_phone_cannot_call_itself_a_computer() {
    let k = kit();
    let mut household = k.with(
        "my-mac",
        [
            k.admit("my-phone", "iphone", at(10, 0, "my-mac")),
            by(
                "my-phone",
                Key::Device(id("my-phone"), DeviceField::Kind),
                json!("mac"),
                20,
            ),
            k.signed(
                Key::Device(id("my-phone"), DeviceField::Label),
                json!({"name": "Phone", "kind": "iphone"}),
                at(30, 0, "my-mac"),
            ),
        ],
    );
    let phone = household.device(&id("my-phone")).unwrap();
    assert_eq!(phone.kind.as_deref(), Some("iphone"));
    assert_eq!(phone.shown_name(), Some("Phone"));
    // Only the first computer labels it; another computer's label is
    // refused.
    let label = by(
        "my-phone",
        Key::Device(id("my-phone"), DeviceField::Label),
        json!({"kind": "mac"}),
        40,
    );
    assert_eq!(refused(&mut household, label), Some(Refused::NotYours));
}

/// Who may write each data record, and what counts.
#[test]
fn each_data_record_counts_only_from_who_may_write_it() {
    let k = kit().with_guarded(&["library"]);
    let library = Thing::new("library", "rooms").unwrap();
    let work = Thing::new("room.agent", "kitchen").unwrap();
    let base = vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        k.admit("my-mini", "mac", at(11, 0, "my-mac")),
        k.admit("my-phone", "iphone", at(12, 0, "my-mac")),
    ];
    let signed =
        |name: &str, key: Key, value: Value, wall: u64| k.signed(key, value, at(wall, 0, name));
    // (case, record, refused, then what counts)
    type Check = Box<dyn Fn(&Household) -> bool>;
    let library_runner = {
        let library = library.clone();
        move |runner: &'static str| -> Check {
            let library = library.clone();
            Box::new(move |h: &Household| {
                h.assignment(&library).map(|a| a.runner) == Some(id(runner))
            })
        }
    };
    let cases: Vec<(&str, Record, Option<Refused>, Check)> = vec![
        (
            "a device names itself",
            signed(
                "my-air",
                Key::Device(id("my-air"), DeviceField::Name),
                json!("Air"),
                20,
            ),
            None,
            Box::new(|h| h.device(&id("my-air")).unwrap().name.as_deref() == Some("Air")),
        ),
        (
            "a device names another",
            signed(
                "my-air",
                Key::Device(id("my-phone"), DeviceField::Name),
                json!("x"),
                20,
            ),
            Some(Refused::NotYours),
            Box::new(|h| h.device(&id("my-phone")).unwrap().name.is_none()),
        ),
        (
            "a grant in another's name",
            signed(
                "my-air",
                Key::Grant {
                    by: id("my-mini"),
                    to: id("my-air"),
                },
                json!(true),
                20,
            ),
            Some(Refused::NotYours),
            Box::new(|h| !h.granted(&id("my-mini"), &id("my-air"))),
        ),
        (
            "a grant by its giver",
            signed(
                "my-mini",
                Key::Grant {
                    by: id("my-mini"),
                    to: id("my-air"),
                },
                json!(true),
                20,
            ),
            None,
            Box::new(|h| h.granted(&id("my-mini"), &id("my-air"))),
        ),
        (
            "a member's runner counts for its own work, and is a suggestion to the others",
            signed(
                "my-phone",
                Key::Runner(work.clone()).own(&id("my-phone")),
                json!(id("my-mini").as_str()),
                20,
            ),
            None,
            Box::new({
                let work = work.clone();
                move |h| {
                    h.assignment_for(&work, &id("my-phone")).map(|a| a.runner)
                        == Some(id("my-mini"))
                        && h.assignment_for(&work, &id("my-air")).is_none()
                        && h.assignment(&work).is_none()
                        && h.suggestions(&work, &id("my-air"))
                            .iter()
                            .map(|s| (s.by.clone(), s.assignment.runner.clone()))
                            .eq([(id("my-phone"), id("my-mini"))])
                }
            }),
        ),
        (
            "the first computer's runner counts for every device's work",
            signed(
                "my-mac",
                Key::Runner(work.clone()),
                json!(id("my-mini").as_str()),
                20,
            ),
            None,
            Box::new({
                let work = work.clone();
                move |h| {
                    h.assignment_for(&work, &id("my-air")).map(|a| a.runner) == Some(id("my-mini"))
                        && h.suggestions(&work, &id("my-air")).is_empty()
                }
            }),
        ),
        (
            "a member's runner for every device's work",
            signed(
                "my-phone",
                Key::Runner(work.clone()),
                json!(id("my-phone").as_str()),
                20,
            ),
            Some(Refused::NotYours),
            Box::new({
                let work = work.clone();
                move |h| h.assignment(&work).is_none()
            }),
        ),
        (
            "a send grant, which no build reads any more",
            signed(
                "my-mini",
                Key::parse(&format!("send/{}/{}", id("my-mini"), id("my-air"))).unwrap(),
                json!(true),
                20,
            ),
            Some(Refused::NotYours),
            Box::new(|h| h.records().all(|r| !r.key.to_string().starts_with("send"))),
        ),
        (
            "the first computer names who keeps the rooms",
            signed(
                "my-mac",
                Key::Runner(library.clone()),
                json!(id("my-mini").as_str()),
                20,
            ),
            None,
            library_runner("my-mini"),
        ),
        (
            "a computer that names itself keeper of the rooms does not count",
            signed(
                "my-air",
                Key::Runner(library.clone()),
                json!(id("my-air").as_str()),
                99,
            ),
            Some(Refused::NotYours),
            library_runner("my-mac"),
        ),
        (
            "a computer hands the rooms to another for itself: it does not count",
            signed(
                "my-air",
                Key::Runner(library.clone()).own(&id("my-air")),
                json!(id("my-mini").as_str()),
                99,
            ),
            None,
            library_runner("my-mac"),
        ),
    ];
    for (case, record, expected, check) in cases {
        let mut household = k.with(
            "my-mac",
            base.iter().cloned().chain([signed(
                "my-mac",
                Key::Runner(library.clone()),
                json!(id("my-mac").as_str()),
                15,
            )]),
        );
        assert_eq!(refused(&mut household, record), expected, "{case}");
        assert!(check(&household), "{case}");
    }
    // The first computer's edit refuses a guarded runner another names.
    let mut air = k.with("my-air", base.clone());
    assert_eq!(
        air.write(
            &id("my-air"),
            &mut Hlc::default(),
            50,
            Key::Runner(library),
            json!(id("my-mini").as_str()),
        ),
        Err(Refused::NotYours)
    );
}

/// A device that is gone keeps nothing: its records are dropped, and
/// never sent on; only its last name stays, for the list.
#[test]
fn a_gone_device_keeps_nothing_but_its_last_name() {
    let k = kit();
    let records = vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        by(
            "my-air",
            Key::Device(id("my-air"), DeviceField::Name),
            json!("Air"),
            20,
        ),
        by("my-air", Key::Usual, json!([id("my-air").as_str()]), 21),
        by("my-air", Key::Other("keys/x".into()), json!(1), 22),
    ];
    let mut household = k.with("my-mac", records.clone());
    assert_eq!(
        household
            .records()
            .filter(|r| r.at.by == id("my-air"))
            .count(),
        3
    );
    let merged = household.merge([k.remove("my-air", at(30, 0, "my-mac"))]);
    assert_eq!(merged.dropped.len(), 2, "{:?}", merged.dropped);
    let kept: Vec<&Key> = household
        .records()
        .filter(|r| r.at.by == id("my-air"))
        .map(|r| &r.key)
        .collect();
    assert_eq!(kept, [&Key::Device(id("my-air"), DeviceField::Name)]);
    assert!(household.usual(&id("my-air")).is_empty());
    let gone = household.gone();
    assert_eq!(gone.len(), 1);
    assert_eq!(
        (gone[0].why, gone[0].name.as_deref(), gone[0].kind.as_str()),
        (Why::Removed, Some("Air"), "mac")
    );
    // Its records, sent again later, are dropped again.
    household.merge(records);
    assert_eq!(
        household
            .records()
            .filter(|r| r.at.by == id("my-air"))
            .count(),
        1
    );
    assert_eq!(
        household.since(&Seen::default()).len(),
        household.records().count()
    );
}

/// A key no admission names waits in memory, a few per key and a bounded
/// number in all; it decides nothing and is never sent on.
#[test]
fn records_from_unknown_keys_wait_bounded_and_decide_nothing() {
    let k = kit();
    let mut household = k.with("my-mac", [k.admit("my-air", "mac", at(10, 0, "my-mac"))]);
    let flood: Vec<Record> = (0..3_000u64)
        .map(|n| {
            let name = format!("o{}", n % 100);
            by(&name, Key::Other(format!("x/{n}")), json!(n), 1_000 + n)
        })
        .collect();
    household.merge(flood);
    assert!(
        household.waiting.len() <= MAX_WAITING,
        "{}",
        household.waiting.len()
    );
    let mut per: BTreeMap<&DeviceId, usize> = BTreeMap::new();
    for record in &household.waiting {
        *per.entry(&record.at.by).or_default() += 1;
    }
    assert!(per.values().all(|n| *n <= MAX_WAITING_PER_SIGNER));
    assert_eq!(standing(&household), ids(&["my-mac", "my-air"]));
    assert_eq!(household.records().count(), 1);
    assert!(household
        .since(&Seen::default())
        .iter()
        .all(|r| r.at.by != id("o1")));
    // Once the first computer admits one, its waiting records count.
    household.merge([k.admit("o1", "mac", at(5_000, 0, "my-mac"))]);
    assert!(household.records().any(|r| r.at.by == id("o1")));
}

/// Each writer that stands keeps its newest within its bound; a flood by
/// one takes no other's place.
#[test]
fn a_flood_by_a_member_takes_no_one_elses_place() {
    let k = kit();
    let mut household = k
        .with(
            "my-mac",
            [
                k.admit("liar", "mac", at(10, 0, "my-mac")),
                k.admit("my-air", "mac", at(11, 0, "my-mac")),
                by("my-air", Key::Usual, json!([]), 20),
            ],
        )
        .with_caps(8, 50);
    let flood: Vec<Record> = (0..500u64)
        .map(|n| {
            let thing = Thing::new("room.agent", format!("t{n}")).unwrap();
            by(
                "liar",
                Key::Runner(thing),
                json!(id("liar").as_str()),
                100 + n,
            )
        })
        .chain((0..100u64).map(|n| by("liar", Key::Other(format!("x/{n}")), json!(n), 10 + n)))
        .collect();
    household.merge(flood);
    let of = |name: &str| household.records().filter(|r| r.at.by == id(name)).count();
    assert_eq!(of("liar"), 50);
    assert_eq!(of("my-air"), 1);
    assert_eq!(standing(&household), ids(&["my-mac", "liar", "my-air"]));
    assert!(
        household
            .records()
            .filter(|r| matches!(r.key, Key::Other(_)))
            .count()
            <= 8
    );
}

/// Membership is bounded by construction: the first computer admits at
/// most MAX_ADMITTED devices, and every membership record fits in
/// MAX_LEDGER_BYTES.
#[test]
fn membership_has_a_maximum_size() {
    let k = kit();
    let names: Vec<String> = (0..MAX_ADMITTED + 10).map(|n| format!("d{n}")).collect();
    let mut household = k.household("my-mac");
    let mut hlc = Hlc::default();
    let kind = "k".repeat(MAX_KIND_CHARS);
    let first = id("my-mac");
    household
        .write(
            &first,
            &mut hlc,
            1,
            Key::Device(first.clone(), DeviceField::Joined),
            json!({ "kind": kind }),
        )
        .unwrap();
    for (n, name) in names.iter().enumerate() {
        let made = household.write(
            &first,
            &mut hlc,
            u64::MAX / 2,
            Key::Device(id(name), DeviceField::Joined),
            json!({ "kind": kind }),
        );
        if n < MAX_ADMITTED {
            made.unwrap();
        } else {
            assert_eq!(made, Err(Refused::Full), "{n}");
        }
    }
    // The largest membership: every device removed, gone with its leave,
    // and its longest last name, given before it went (a name given after
    // is dropped), and leaves at the largest stamps.
    let long_name = "n".repeat(MAX_LEDGER_VALUE_BYTES - 2);
    let mut more = Vec::new();
    for name in names.iter().take(MAX_ADMITTED) {
        more.push(by(
            name,
            Key::Device(id(name), DeviceField::Name),
            json!(long_name),
            u64::MAX / 2 - 1,
        ));
    }
    household.merge(more);
    for name in names.iter().take(MAX_ADMITTED) {
        household
            .write(
                &first,
                &mut hlc,
                u64::MAX / 2,
                Key::Device(id(name), DeviceField::Removed),
                json!(true),
            )
            .unwrap();
    }
    let mut more = Vec::new();
    for name in names.iter().take(MAX_ADMITTED) {
        let mut leave = Record {
            key: Key::Device(id(name), DeviceField::Removed),
            value: json!(true),
            at: Stamp {
                wall_ms: u64::MAX,
                n: u32::MAX,
                by: id(name),
            },
            sig: None,
        };
        leave = signer(name).sign(
            crate::testkit::LABEL,
            &k.root().key,
            leave.key,
            leave.value,
            leave.at,
        );
        more.push(leave);
    }
    household.merge(more);
    // The first computer's admissions beyond the bound, made elsewhere,
    // count for nothing.
    household.merge(
        names
            .iter()
            .skip(MAX_ADMITTED)
            .map(|name| k.admit(name, "mac", at(u64::MAX / 2 + 1, 0, "my-mac"))),
    );
    let ledger = household.ledger();
    let bytes: usize = ledger.iter().map(|r| record_bytes(r)).sum();
    assert_eq!(ledger.len(), MAX_LEDGER_RECORDS);
    assert!(bytes <= MAX_LEDGER_BYTES, "{bytes} > {MAX_LEDGER_BYTES}");
    assert_eq!(household.admitted_count(), MAX_ADMITTED);
    assert_eq!(standing(&household), ids(&["my-mac"]));
}

/// Old builds' membership (an admission that names a key apart from the
/// id, a "renewed" record) is no membership here.
#[test]
fn old_membership_records_count_for_nothing() {
    let k = kit();
    let mut household = k.household("my-mac");
    let old_renewal = by(
        "my-mac",
        Key::parse(&format!("device/{}/renewed", id("my-air"))).unwrap(),
        json!({"admits": true}),
        5,
    );
    assert!(matches!(old_renewal.key, Key::Other(_)));
    household.merge([old_renewal]);
    assert_eq!(standing(&household), ids(&["my-mac"]));
    // An old admission's extra fields are read past: its kind counts.
    household.merge([by(
        "my-mac",
        Key::Device(id("my-air"), DeviceField::Joined),
        json!({"key": PublicKey::from_bytes(&[1; 32]).unwrap(), "kind": "mac", "admits": true}),
        6,
    )]);
    assert_eq!(standing(&household), ids(&["my-mac", "my-air"]));
}

/// A name no person should read is no name, whoever wrote it: one rule for
/// a device's own name, the first computer's label, and a gone device's last
/// name. The records are kept as they are.
#[test]
fn a_name_that_does_not_read_is_no_name() {
    let longest = "å".repeat(MAX_NAME_CHARS);
    let cases = [
        ("my-air", true),
        (longest.as_str(), true),
        (&"a".repeat(MAX_NAME_CHARS + 1), false),
        (&"a".repeat(3_907), false),
        ("", false),
        (" my-air", false),
        ("my\nair", false),
        ("my\u{202E}air", false),
        ("my\u{2066}air", false),
        ("my\u{7f}air", false),
    ];
    for (name, reads) in cases {
        assert_eq!(readable_name(name), reads, "{name:?}");
        let want = reads.then_some(name);
        let value = json!(name);
        assert_eq!(name_text(Some(&value)).as_deref(), want, "{name:?}");
        let value = json!({ "name": name, "kind": "mac" });
        let label = shown_label(&value).unwrap();
        assert_eq!(label.name.as_deref(), want, "{name:?}");
        assert_eq!(label.kind.as_deref(), Some("mac"));
    }
}

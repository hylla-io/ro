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
        ..Trust::default()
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

/// Studio founds; air, cloud and phone come in that order (base), and
/// mini after them all, admitted by air.
fn ranked() -> Vec<Record> {
    let mut records = base();
    records.push(kit().admit("mini", "mac", true, at(3, 0, "air")));
    records
}

/// Who may remove whom, under each policy: (remover, target, counts).
#[test]
fn who_may_remove_whom_follows_rank_and_the_policy() {
    let cases: [(&str, &str, bool, bool); 8] = [
        // (remover, target, under OlderRemovesNewer, under AnyRemovesAny)
        ("studio", "air", true, true),
        ("air", "studio", false, true),
        ("air", "cloud", true, true),
        ("cloud", "air", false, true),
        // A phone removes no one but itself, under either policy.
        ("phone", "air", false, false),
        ("air", "mini", true, true),
        ("mini", "air", false, true),
        ("air", "air", true, true),
    ];
    for (by, of, older, any) in cases {
        for (policy, want) in [
            (Removal::OlderRemovesNewer, older),
            (Removal::AnyRemovesAny, any),
        ] {
            let k = kit().with_removal(policy);
            let before = k.with("studio", ranked());
            assert_eq!(
                before.may_remove(&id(by), &id(of)),
                want,
                "{by} may remove {of} under {policy:?}"
            );
            let h = k.with("studio", ranked().into_iter().chain([removed(of, 50, by)]));
            assert_eq!(
                h.is_removed(&id(of)),
                want,
                "{by} removes {of} under {policy:?}"
            );
            if want {
                assert_eq!(h.removed_by(&id(of)), Some(&id(by)));
            }
        }
    }
}

/// A removal by a device that stands counts whatever its stamp: one
/// stamped long before, or before the target was admitted, the same.
#[test]
fn a_removal_counts_by_rank_whatever_its_stamp() {
    let k = kit();
    for wall_ms in [1, 2, 50, 1_000_000] {
        let h = household(
            ranked()
                .into_iter()
                .chain([removed("mini", wall_ms, "studio")]),
        );
        assert!(h.is_removed(&id("mini")), "{wall_ms}");
        // And by a junior, whatever its stamp, never.
        let h = household(
            ranked()
                .into_iter()
                .chain([removed("studio", wall_ms, "mini")]),
        );
        assert!(h.is_member(&id("studio")), "{wall_ms}");
    }
    // Written before the device was admitted at all: it counts once it is.
    let h = household([
        k.founding(1),
        k.admit("cloud", "linux", true, at(2, 0, "studio")),
        removed("phone", 3, "cloud"),
        k.admit("phone", "iphone", false, at(9, 0, "studio")),
    ]);
    assert!(h.is_removed(&id("phone")));
}

/// Mutual removal: under the default only the senior's counts; under
/// AnyRemovesAny both do, in either order.
#[test]
fn two_devices_that_remove_each_other() {
    for stamps in [(10, 12), (12, 10)] {
        let removals = [
            removed("air", stamps.0, "studio"),
            removed("studio", stamps.1, "air"),
        ];
        let h = with_base(removals.clone());
        assert!(
            h.is_member(&id("studio")) && h.is_removed(&id("air")),
            "{stamps:?}"
        );
        // Under AnyRemovesAny both removals count: studio is removed, and
        // air with everything studio admitted is void with it.
        let any = kit().with_removal(Removal::AnyRemovesAny);
        let h = any.with("studio", base().into_iter().chain(removals));
        assert!(h.is_removed(&id("studio")), "{stamps:?}");
        assert!(h.devices().is_empty(), "{stamps:?}");
    }
}

/// A device leaves by removing itself; what it admitted goes with it.
#[test]
fn a_device_that_leaves_takes_what_it_admitted_with_it() {
    let h = household(ranked().into_iter().chain([removed("air", 20, "air")]));
    assert!(h.is_removed(&id("air")) && h.removed_by(&id("air")) == Some(&id("air")));
    assert!(!h.is_member(&id("mini")) && !h.is_removed(&id("mini")));
    // Its own word stays kept, so it stays out on every copy.
    assert!(h
        .records()
        .any(|r| r.key == Key::Device(id("air"), DeviceField::Removed)));
    let relayed = household(h.since(&Seen::default()));
    assert!(relayed.is_removed(&id("air")));
}

/// R2: when a device is removed, what it admitted is void, down the line,
/// unless a device that stands admitted it too; that one is kept.
#[test]
fn what_a_removed_device_admitted_is_void_unless_kept() {
    let k = kit();
    let mut records = ranked();
    records.push(k.admit("ipad", "ipad", false, at(4, 0, "mini")));
    let h = household(records.clone());
    assert_eq!(h.hangs_on(&id("air")), [id("mini"), id("ipad")]);
    assert_eq!(h.hangs_on(&id("mini")), [id("ipad")]);
    assert!(h.hangs_on(&id("phone")).is_empty());
    // Removed with nothing kept: both go.
    let gone = household(
        records
            .iter()
            .cloned()
            .chain([removed("air", 20, "studio")]),
    );
    assert_eq!(ids(gone.devices()), ["cloud", "phone", "studio"]);
    // Kept: studio admits the ipad too, with the same key.
    let kept = household(records.iter().cloned().chain([
        removed("air", 20, "studio"),
        k.admit("ipad", "ipad", false, at(21, 0, "studio")),
    ]));
    assert_eq!(ids(kept.devices()), ["cloud", "ipad", "phone", "studio"]);
    let ipad = kept.admission(&id("ipad")).unwrap();
    assert_eq!((&ipad.by, ipad.at.wall_ms), (&id("studio"), 21));
    // A device that does not stand writes nothing that counts, and keeps
    // no place in the bound: only what it added stays, so the list of what
    // may be brought back is the same after a restart.
    let mini_runner = k.signed(Key::Runner(work()), json!("mini"), at(30, 0, "mini"));
    let mut later = gone.clone();
    later.merge([mini_runner]);
    assert_eq!(later.assignment(&work()), None);
    assert!(!later
        .records()
        .any(|r| r.at.by == id("mini") && r.key != Key::Device(id("ipad"), DeviceField::Joined)));
    let restarted = household(later.records().cloned());
    assert!(restarted.may_renew(&id("studio"), &id("ipad")));
    assert_eq!(
        restarted
            .absent()
            .iter()
            .map(|a| a.id.to_string())
            .collect::<Vec<_>>(),
        ["air", "mini", "ipad"]
    );
}

/// R3: of two admissions of a device with different keys, the more senior
/// admitter's counts, whichever came first; the other is ignored and
/// removes nothing.
#[test]
fn a_second_key_for_a_device_is_ignored_and_the_senior_admitters_counts() {
    let k = kit();
    let claim = |by: &str, wall_ms| {
        k.signed(
            Key::Device(id("phone"), DeviceField::Joined),
            json!({"key": public(by), "kind": "mac", "admits": true}),
            at(wall_ms, 0, by),
        )
    };
    for wall_ms in [3, 30] {
        // Air (junior to studio) claims the phone studio admitted.
        let h = with_base([claim("air", wall_ms)]);
        let phone = h.admission(&id("phone")).unwrap();
        assert_eq!(
            (phone.key, phone.kind.as_str(), &phone.by),
            (Some(public("phone")), "iphone", &id("studio")),
            "{wall_ms}"
        );
        assert!(!h.is_removed(&id("phone")));
    }
    // Records signed with the claimed key never count as the phone's.
    let h = with_base([
        claim("air", 3),
        k.signed_as(
            "air",
            Key::Device(id("phone"), DeviceField::Name),
            json!("Evil"),
            at(10, 0, "phone"),
        ),
    ]);
    assert_eq!(h.device(&id("phone")).unwrap().name, None);
    // A device whose only admission names no key does not belong.
    let h = household([
        k.founding(1),
        k.signed(
            Key::Device(id("phone"), DeviceField::Joined),
            json!({"kind": "iphone", "admits": false}),
            at(2, 0, "studio"),
        ),
    ]);
    assert!(!h.is_member(&id("phone")));
}

/// A record from a small world of liars at every rank: each device writes
/// removals, admissions with its own or another's key, and forgeries.
fn liar_record(rng: &mut Rng) -> Record {
    let k = kit();
    let devices = ["studio", "air", "cloud", "mini", "phone", "ghost", "pad"];
    let writer = *rng.pick(&devices).unwrap();
    let target = *rng.pick(&devices).unwrap();
    let stamp = at(rng.below(40) + 1, rng.below(2) as u32, writer);
    match rng.below(5) {
        0 | 1 => removed(target, stamp.wall_ms, writer),
        2 => {
            let key_of = *rng.pick(&devices).unwrap();
            k.signed(
                Key::Device(id(target), DeviceField::Joined),
                json!({"key": public(key_of), "kind": "mac", "admits": rng.chance(500)}),
                stamp,
            )
        }
        3 => k.signed(Key::Runner(work()), json!(target), stamp),
        _ => {
            let as_ = *rng.pick(&devices).unwrap();
            k.signed_as(
                as_,
                Key::Device(id(target), DeviceField::Removed),
                json!(true),
                stamp,
            )
        }
    }
}

/// The invariant of the default policy, over seeded sets of records from
/// liars at every rank: every order and grouping gives the same copy, and
/// the first device always stands. Under AnyRemovesAny the merge laws hold
/// too, and the first device can fall.
#[test]
fn with_liars_at_every_rank_the_first_device_stands_in_any_order() {
    let mut fell = 0;
    for policy in [Removal::OlderRemovesNewer, Removal::AnyRemovesAny] {
        let k = kit().with_removal(policy);
        let copy = |records: &[Record]| k.with("studio", records.to_vec());
        for seed in 0..1500 {
            let mut rng = Rng::new(seed);
            let mut records = ranked();
            records.extend((0..rng.below(30) + 1).map(|_| liar_record(&mut rng)));
            let whole = copy(&records);
            let mut shuffled = records.clone();
            rng.shuffle(&mut shuffled);
            assert_eq!(copy(&shuffled), whole, "{policy:?} order, seed {seed}");
            let cut = rng.below(shuffled.len() as u64 + 1) as usize;
            let (left, right) = shuffled.split_at(cut);
            let mut a = copy(left);
            let b = copy(right);
            let mut more = b.since(&Seen::default());
            more.extend(right.iter().cloned());
            rng.shuffle(&mut more);
            a.merge(more);
            assert_eq!(a, whole, "{policy:?} grouping, seed {seed}");
            assert_eq!(views(&a), views(&whole), "{policy:?} views, seed {seed}");
            let relayed = copy(&whole.since(&Seen::default()));
            assert_eq!(
                views(&relayed),
                views(&whole),
                "{policy:?} relay, seed {seed}"
            );
            let removed_itself = records.iter().any(|r| {
                r.key == Key::Device(id("studio"), DeviceField::Removed)
                    && r.at.by == id("studio")
                    && r.sig
                        == kit()
                            .signed(r.key.clone(), r.value.clone(), r.at.clone())
                            .sig
            });
            let stands = whole.is_member(&id("studio"));
            match policy {
                Removal::OlderRemovesNewer => {
                    assert!(
                        stands || removed_itself,
                        "the first device stands, seed {seed}"
                    );
                }
                Removal::AnyRemovesAny => fell += usize::from(!stands && !removed_itself),
            }
        }
    }
    assert!(
        fell > 0,
        "under AnyRemovesAny a liar can remove the first device"
    );
}

/// A guarded runner: the most senior device's word counts, about itself
/// or a junior.
#[test]
fn a_guarded_runner_moves_only_by_its_runner_or_a_senior() {
    let library = Thing::new("library", "rooms").unwrap();
    let claim = |runner: &str, wall_ms: u64, by: &str| {
        kit().signed(
            Key::Runner(library.clone()),
            json!(runner),
            at(wall_ms, 0, by),
        )
    };
    let guarded = |records: Vec<Record>| {
        let mut trust = kit().trust("studio");
        trust.guarded = &["library"];
        let mut h = Household::trusting(trust);
        h.merge(ranked().into_iter().chain(records));
        h.assignment(&library).map(|a| a.runner)
    };
    let cases: [(&str, Vec<Record>, Option<&str>); 7] = [
        (
            "air names itself",
            vec![claim("air", 5, "air")],
            Some("air"),
        ),
        (
            "a senior names a junior",
            vec![claim("mini", 5, "air")],
            Some("mini"),
        ),
        (
            "a junior names a senior: no",
            vec![claim("air", 5, "mini")],
            None,
        ),
        (
            "a junior cannot take it",
            vec![claim("air", 5, "air"), claim("mini", 9, "mini")],
            Some("air"),
        ),
        (
            "the runner hands it on",
            vec![claim("air", 5, "air"), claim("mini", 9, "air")],
            Some("mini"),
        ),
        (
            "a senior takes it",
            vec![claim("air", 5, "air"), claim("studio", 9, "studio")],
            Some("studio"),
        ),
        (
            "a removed runner holds nothing",
            vec![
                claim("air", 5, "air"),
                removed("air", 6, "studio"),
                claim("cloud", 9, "cloud"),
            ],
            Some("cloud"),
        ),
    ];
    for (name, records, want) in cases {
        assert_eq!(guarded(records), want.map(id), "{name}");
    }
    // Unguarded, the newest wins, as for any runner.
    let h = household(
        ranked()
            .into_iter()
            .chain([claim("air", 5, "air"), claim("mini", 9, "mini")]),
    );
    assert_eq!(h.assignment(&library).map(|a| a.runner), Some(id("mini")));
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
            "what a removed device wrote counts no more",
            vec![runner("cloud", 10, "air"), removed("air", 20, "studio")],
            None,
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
            "a number that is not whole",
            Key::Other("notes".into()),
            json!({"weight": 0.5}),
            Err(Refused::Number),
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
    // A junior may not remove a senior; it may remove itself, and one
    // admitted after it.
    let mut cloud = kit().with("cloud", base());
    let remove = |h: &mut Household, hlc: &mut Hlc, of: &str| {
        h.write(
            &id("cloud"),
            hlc,
            100,
            Key::Device(id(of), DeviceField::Removed),
            json!(true),
        )
        .map(|_| ())
    };
    assert_eq!(remove(&mut cloud, &mut hlc, "air"), Err(Refused::Senior));
    assert_eq!(remove(&mut cloud, &mut hlc, "studio"), Err(Refused::Senior));
    assert_eq!(remove(&mut cloud, &mut hlc, "phone"), Ok(()));
    assert_eq!(remove(&mut cloud, &mut hlc, "cloud"), Ok(()));
    // A device that left removes no one any more: its removal of the
    // phone no longer counts (round four).
    assert!(cloud.is_removed(&id("cloud")) && cloud.is_member(&id("phone")));
    // A copy that does not know its household's first device signs nothing.
    let mut lost = Household::trusting(Trust {
        root: None,
        ..kit().trust("studio")
    });
    assert_eq!(
        lost.write(&me, &mut hlc, 100, Key::Usual, json!([]))
            .map(|_| ()),
        Err(Refused::Unsigned)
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
    // Pages carry who belongs first, then the rest, each in stamp order,
    // so what a page brings moves seen on.
    let mut c = kit().household("cloud");
    let mut calls = 0;
    loop {
        let page = a.page(&c.seen(), 2, usize::MAX);
        if page.is_empty() {
            break;
        }
        // Who belongs, then studio's own (a is studio's copy), then the
        // rest.
        let rank = |r: &Record| (!r.key.ledger(), r.at.by != id("studio"));
        assert!(page
            .windows(2)
            .all(|w| (rank(&w[0]), &w[0].at) <= (rank(&w[1]), &w[1].at)));
        c.merge(page);
        calls += 1;
    }
    assert_eq!((calls, c == a), (3, true));
    // A byte bound still sends one record, however large.
    assert_eq!(a.page(&Seen::default(), 10, 1).len(), 1);
}

/// The verifier's fourth finding, and the bound per writer: five writers
/// send 1100 records each at once. Each keeps its newest
/// [`MAX_PER_WRITER`] (what decided who belongs first), no reply carries
/// more than [`crate::MAX_PAGE_RECORDS`], and pages bring the whole copy
/// over.
#[test]
fn each_writer_keeps_its_newest_and_a_large_household_crosses_in_pages() {
    let k = kit();
    let mut records = base();
    records.push(k.admit("mini", "mac", true, at(2, 3, "studio")));
    let writers = ["studio", "air", "cloud", "phone", "mini"];
    let runner =
        |by: &str, n: u64| Key::Runner(Thing::new("room.agent", format!("{by}{n}")).unwrap());
    for by in writers {
        for n in 0..1100u64 {
            records.push(k.signed(runner(by, n), json!(by), at(10 + n, 0, by)));
        }
    }
    let a = household(records);
    for by in writers {
        let kept = a.records().filter(|r| r.at.by == id(by)).count();
        assert_eq!(kept, MAX_PER_WRITER, "{by}");
    }
    assert!(
        a.records().any(|r| r.key == runner("air", 1099)),
        "the newest stay"
    );
    assert!(
        !a.records().any(|r| r.key == runner("air", 0)),
        "the oldest go"
    );
    assert_eq!(a.devices().len(), 5, "what decided who belongs stays");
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
fn a_writer_past_its_bound_loses_its_own_oldest_and_no_one_elses() {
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
    // Studio keeps its 3, cloud its 1 (one key), air its newest 20.
    assert_eq!((count("studio"), count("cloud"), count("air")), (3, 1, 20));
    assert!(h.assignment(&thing(49)).is_some() && h.assignment(&thing(0)).is_none());
    // What decided who belongs is never dropped.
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
            "what a removed writer wrote counts no more",
            vec![
                kit().signed(key.clone(), json!("before"), at(10, 0, "air")),
                removed("air", 15, "studio"),
            ],
            None,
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
        ..Trust::default()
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

mod generated;
mod round_four;
mod round_three;
mod round_two;

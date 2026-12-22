//! The verifier's third round: each attack it proved, as a test. Each of
//! these failed on the rules of the second round (run against the tree at
//! 1bdad054c before the fix). Round four changed finding 1: a removal
//! stays when its remover goes only when a senior keeps it removed with
//! its own removal (the Remove dialog writes it).

use super::*;
use crate::rng::Rng;

fn admit_as(device: &str, kind: &str, admits: bool, wall_ms: u64, by: &str) -> Record {
    kit().admit(device, kind, admits, at(wall_ms, 0, by))
}

/// Studio founds; laptop (a computer) comes at 2 and the phone at 3, both
/// added by studio, so the laptop is senior to the phone.
fn laptop_and_phone() -> Vec<Record> {
    vec![
        kit().founding(1),
        admit_as("laptop", "mac", true, 2, "studio"),
        admit_as("lostphone", "iphone", false, 3, "studio"),
    ]
}

/// Finding 1, as proved: the laptop removes a lost phone; later the owner
/// retires the laptop on the first device, keeping the phone removed (the
/// first device writes its own removal of it). The phone stays removed, in
/// whatever order the records come, and on a copy made of what is kept.
#[test]
fn a_removal_stays_when_its_remover_is_removed() {
    let mut records = laptop_and_phone();
    records.push(removed("lostphone", 10, "laptop"));
    let h = household(records.clone());
    assert!(h.is_removed(&id("lostphone")));
    assert!(h.hangs_on(&id("laptop")).is_empty());
    records.push(removed("laptop", 20, "studio"));
    records.push(removed("lostphone", 20, "studio"));
    for order in [records.clone(), records.iter().rev().cloned().collect()] {
        let h = household(order);
        assert!(h.is_removed(&id("laptop")));
        assert!(
            h.is_removed(&id("lostphone")) && !h.is_member(&id("lostphone")),
            "the phone stays removed"
        );
        assert_eq!(ids(h.devices()), ["studio"]);
        let relayed = household(h.since(&Seen::default()));
        assert_eq!(relayed, h);
        assert!(relayed.is_removed(&id("lostphone")));
    }
}

fn renewed(device: &str, admits: bool, wall_ms: u64, by: &str) -> Record {
    kit().signed(
        Key::Device(id(device), DeviceField::Renewed),
        json!({ "admits": admits }),
        at(wall_ms, 0, by),
    )
}

/// Finding 1, how a device comes back: once its remover is gone and no
/// senior kept it removed, it stands with no renewal at all (round four).
/// A device added after the remover went never counts its removals.
#[test]
fn a_senior_brings_back_what_a_removed_device_removed() {
    let mut records = laptop_and_phone();
    records.push(admit_as("late", "mac", true, 5, "studio"));
    records.push(removed("lostphone", 10, "laptop"));
    records.push(removed("laptop", 20, "studio"));
    let h = household(records.clone());
    assert!(h.is_member(&id("lostphone")), "back by itself");
    assert!(!h.may_renew(&id("late"), &id("lostphone")), "junior");
    // A renewal written now changes nothing about who stands.
    let h = household(records.iter().cloned().chain([
        renewed("lostphone", false, 31, "late"),
        renewed("lostphone", false, 15, "studio"),
    ]));
    assert!(h.is_member(&id("lostphone")));
    let relayed = household(h.since(&Seen::default()));
    assert!(relayed.is_member(&id("lostphone")));
    // A phone added after the laptop went: the laptop's removal of it,
    // stamped before, does not count.
    records.push(admit_as("newphone", "iphone", false, 40, "studio"));
    records.push(removed("newphone", 15, "laptop"));
    let h = household(records);
    assert!(h.is_member(&id("newphone")));
    assert!(h.is_member(&id("lostphone")));
}

/// Finding 1, one level down: a computer the laptop added removed an old
/// phone; the laptop is removed and that computer not kept. The phone
/// stays removed when the first device keeps it removed.
#[test]
fn a_removal_by_a_device_that_goes_with_its_adder_stays() {
    let records = vec![
        kit().founding(1),
        admit_as("laptop", "mac", true, 2, "studio"),
        admit_as("mini", "mac", true, 5, "laptop"),
        admit_as("oldphone", "iphone", false, 6, "studio"),
        removed("oldphone", 10, "mini"),
        removed("laptop", 20, "studio"),
        removed("oldphone", 20, "studio"),
    ];
    let h = household(records);
    assert!(!h.is_member(&id("mini")));
    assert!(!h.is_member(&id("oldphone")), "the phone stays removed");
    let relayed = household(h.since(&Seen::default()));
    assert_eq!(relayed, h);
    assert!(!relayed.is_member(&id("oldphone")));
}

/// Finding 2: a device kept with `admits: false` adds no one; its adder
/// allows it again with a renewal, and from then on it adds devices. What
/// it added before that stays out.
#[test]
fn a_computer_allowed_again_adds_devices_again() {
    let mut records = vec![
        kit().founding(1),
        admit_as("mini", "mac", false, 5, "studio"),
        admit_as("early", "iphone", false, 6, "mini"),
    ];
    let h = household(records.clone());
    assert!(!h.is_member(&id("early")), "it may not add");
    // A second admission by the same device changes nothing: its first
    // stands.
    records.push(admit_as("mini", "mac", true, 7, "studio"));
    let h = household(records.clone());
    assert!(!h.admission(&id("mini")).unwrap().admits);
    records.push(renewed("mini", true, 7, "studio"));
    records.push(admit_as("later", "iphone", false, 8, "mini"));
    let h = household(records.clone());
    assert!(h.admission(&id("mini")).unwrap().admits);
    assert!(h.is_member(&id("later")));
    assert!(!h.is_member(&id("early")), "added before it was allowed");
    assert_eq!(
        h.admission(&id("mini")).unwrap().at.wall_ms,
        5,
        "its rank stays"
    );
    let relayed = household(h.since(&Seen::default()));
    assert!(relayed.is_member(&id("later")));
}

/// Finding 3: a phone removes no one but itself, a newer computer neither.
#[test]
fn a_phone_removes_nobody_but_itself() {
    let base = vec![
        kit().founding(1),
        admit_as("phone", "iphone", false, 2, "studio"),
        admit_as("newmac", "mac", true, 3, "studio"),
        admit_as("pad", "ipad", false, 4, "newmac"),
    ];
    for policy in [Removal::OlderRemovesNewer, Removal::AnyRemovesAny] {
        let k = kit().with_removal(policy);
        let h = k.with(
            "studio",
            base.iter().cloned().chain([removed("newmac", 10, "phone")]),
        );
        assert!(h.is_member(&id("newmac")), "{policy:?}");
        assert!(h.is_member(&id("pad")), "{policy:?}");
        assert!(!h.may_remove(&id("phone"), &id("newmac")), "{policy:?}");
        let h = k.with(
            "studio",
            base.iter().cloned().chain([removed("phone", 10, "phone")]),
        );
        assert!(h.is_removed(&id("phone")), "{policy:?}: it may leave");
    }
    let mut h = household(base);
    let mut hlc = Hlc::default();
    assert_eq!(
        h.write_as(
            &signer("phone"),
            &mut hlc,
            50,
            Key::Device(id("newmac"), DeviceField::Removed),
            json!(true)
        ),
        Err(Refused::NotYours)
    );
}

/// Finding 6: records whose signature fails against their writer's key
/// are not checked again on every merge: only when that key changes.
#[test]
fn a_forged_record_is_checked_once_not_on_every_merge() {
    let k = kit();
    let mut h = household(base());
    let forged: Vec<Record> = (0..MAX_PENDING as u64)
        .map(|n| {
            k.signed_as(
                "ghost",
                Key::Other(format!("junk/{n}")),
                json!(n),
                at(10 + n, 0, "studio"),
            )
        })
        .collect();
    let before = crate::sign::CHECKS.with(std::cell::Cell::get);
    h.merge(forged);
    let flood = crate::sign::CHECKS.with(std::cell::Cell::get) - before;
    assert!(
        flood >= MAX_PENDING as u64,
        "each was checked once: {flood}"
    );
    // Measured once on this Mac, debug build, a small merge with these
    // waiting: 154 ms before this change, 6.5 ms after (0.3 ms with none
    // waiting). The count is the bound this test holds.
    let before = crate::sign::CHECKS.with(std::cell::Cell::get);
    h.merge([runner("air", 20_000, "air")]);
    let small = crate::sign::CHECKS.with(std::cell::Cell::get) - before;
    assert!(small <= 2, "a small merge checks only what is new: {small}");
    assert_eq!(h.assignment(&work()).map(|a| a.runner), Some(id("air")));
    // Once the writer's key changes they are checked again, once.
}

/// Finding 9: under AnyRemovesAny, two admissions of one device by one
/// writer with the same stamp count the same in every order.
#[test]
fn two_admissions_with_one_stamp_count_alike_in_every_order() {
    let k = kit();
    let twin = |key_of: &str, admits: bool| {
        k.signed(
            Key::Device(id("pad"), DeviceField::Joined),
            json!({"key": public(key_of), "kind": "mac", "admits": admits}),
            at(5, 0, "air"),
        )
    };
    let records = vec![
        k.founding(1),
        admit_as("air", "mac", true, 2, "studio"),
        admit_as("cloud", "mac", true, 3, "studio"),
        twin("pad", true),
        twin("ghost", false),
        removed("air", 9, "cloud"),
        removed("cloud", 8, "pad"),
        admit_as("x", "iphone", false, 7, "pad"),
    ];
    for policy in [Removal::OlderRemovesNewer, Removal::AnyRemovesAny] {
        let k = kit().with_removal(policy);
        let whole = k.with("studio", records.clone());
        let mut rng = Rng::new(18994);
        for _ in 0..50 {
            let mut shuffled = records.clone();
            rng.shuffle(&mut shuffled);
            let other = k.with("studio", shuffled);
            assert_eq!(other, whole, "{policy:?}");
            assert_eq!(views(&other), views(&whole), "{policy:?}");
        }
    }
}

/// Finding 5: who belongs is a function of what is kept. Liar is senior to
/// the computer that added d; it admits d twice, once stamped before its
/// own admission (which cannot count) and once later under a key another
/// device holds (which outranks, and then does not count either). Every
/// copy, and the copy made of what is kept, must agree.
#[test]
fn membership_follows_what_a_copy_keeps() {
    let k = kit();
    let claim = |key_of: &str, wall_ms: u64| {
        k.signed(
            Key::Device(id("d"), DeviceField::Joined),
            json!({"key": public(key_of), "kind": "mac", "admits": true}),
            at(wall_ms, 0, "liar"),
        )
    };
    let records = vec![
        k.founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("j", "mac", true, 3, "studio"),
        admit_as("e", "mac", true, 4, "studio"),
        admit_as("d", "mac", true, 10, "j"),
        claim("d", 1),
        claim("e", 20),
    ];
    let whole = household(records.clone());
    let kept = household(whole.records().cloned());
    assert_eq!(kept, whole, "a copy of what is kept keeps the same");
    assert_eq!(views(&kept), views(&whole));
    assert_eq!(kept.is_member(&id("d")), whole.is_member(&id("d")));
    let mut reversed = records;
    reversed.reverse();
    assert_eq!(household(reversed), whole);
}

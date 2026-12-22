//! The verifier's fourth round: each attack it proved on the household
//! core, as a test. Each failed on the rules of the third round (the tree at
//! ee4a7e268) before the fix.

use super::*;

fn admit_as(device: &str, kind: &str, admits: bool, wall_ms: u64, by: &str) -> Record {
    kit().admit(device, kind, admits, at(wall_ms, 0, by))
}

fn renewed(device: &str, admits: bool, wall_ms: u64, by: &str) -> Record {
    kit().signed(
        Key::Device(id(device), DeviceField::Renewed),
        json!({ "admits": admits }),
        at(wall_ms, 0, by),
    )
}

/// The first device (studio) adds the liar at 2, then two honest computers
/// at 3 and 4; the first honest computer adds a phone at 5. Studio removes
/// the liar at 10.
fn liar_removed() -> Vec<Record> {
    vec![
        kit().founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("h", "mac", true, 3, "studio"),
        admit_as("h2", "mac", true, 4, "studio"),
        admit_as("hp", "iphone", false, 5, "h"),
        removed("liar", 10, "studio"),
    ]
}

fn stand(h: &Household, names: &[&str]) {
    for name in names {
        assert!(h.is_member(&id(name)), "{name} stands");
    }
}

/// Finding 1a: a removed device keeps writing removals, stamped after its
/// own removal or before it. None counts: a removal counts only while its
/// writer stands.
#[test]
fn a_removed_device_removes_no_one_whatever_its_stamp() {
    for stamp in [11, 9, 6] {
        let records: Vec<Record> = liar_removed()
            .into_iter()
            .chain([removed("h", stamp, "liar")])
            .collect();
        let h = household(records.clone());
        stand(&h, &["studio", "h", "h2", "hp"]);
        assert_eq!(h.removed_by(&id("h")), None, "stamped {stamp}");
        assert!(h.removed_by_device(&id("liar")).is_empty());
        let mut reversed = records;
        reversed.reverse();
        assert_eq!(household(reversed), h);
    }
}

/// Finding 1a, through a puppet: the liar added a puppet, studio kept it
/// (admitted it itself, unable to add) or removed it; the liar's removal
/// relayed by the puppet, or one the puppet writes itself, counts for
/// nothing.
#[test]
fn a_puppet_kept_or_removed_carries_no_removal() {
    let base: Vec<Record> = liar_removed()
        .into_iter()
        .chain([admit_as("p", "mac", true, 6, "liar")])
        .collect();
    let kept = admit_as("p", "mac", false, 12, "studio");
    let gone = removed("p", 12, "studio");
    for (keep, case) in [(kept, "kept"), (gone, "removed")] {
        let h = household(base.iter().cloned().chain([
            keep,
            removed("h", 9, "liar"),
            removed("h2", 13, "p"),
            removed("h2", 7, "p"),
        ]));
        stand(&h, &["studio", "h", "h2", "hp"]);
        assert!(!h.admission(&id("p")).is_some_and(|a| a.admits), "{case}");
    }
}

/// Finding 1a, what round three's finding 1 becomes: a removal that a
/// device made stays when that device is removed only when a senior keeps
/// it removed by its own removal. Without that, it no longer counts.
#[test]
fn a_removal_stays_only_when_a_senior_keeps_it() {
    let base = vec![
        kit().founding(1),
        admit_as("laptop", "mac", true, 2, "studio"),
        admit_as("lostphone", "iphone", false, 3, "studio"),
        removed("lostphone", 10, "laptop"),
        removed("laptop", 20, "studio"),
    ];
    let h = household(base.clone());
    assert!(h.is_member(&id("lostphone")), "not kept removed: it stands");
    let h = household(base.into_iter().chain([removed("lostphone", 20, "studio")]));
    assert_eq!(h.removed_by(&id("lostphone")), Some(&id("studio")));
    let relayed = household(h.since(&Seen::default()));
    assert_eq!(relayed, h);
}

/// Finding 1b: a device that left keeps its place in the list of devices
/// that do not stand, and what it had removed (counting no more) and what
/// it had added (void, which a senior may bring back) can be listed, after
/// a restart too.
#[test]
fn a_device_that_left_is_listed_with_what_it_removed_and_added() {
    let records = vec![
        kit().founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("h", "mac", true, 3, "studio"),
        admit_as("p", "iphone", false, 4, "liar"),
        removed("h", 5, "liar"),
        removed("liar", 6, "liar"),
    ];
    let h = household(records);
    let h = household(h.records().cloned());
    assert!(h.is_member(&id("h")));
    assert_eq!(h.removals_by(&id("liar")), [id("h")]);
    let absent: Vec<(String, Absence)> = h
        .absent()
        .into_iter()
        .map(|a| (a.id.to_string(), a.why))
        .collect();
    assert_eq!(
        absent,
        [
            (
                "liar".to_owned(),
                Absence::Left {
                    at: at(6, 0, "liar")
                }
            ),
            ("p".to_owned(), Absence::AdderGone { by: id("liar") }),
        ]
    );
    assert!(h.may_renew(&id("studio"), &id("p")));
    assert!(
        !h.may_renew(&id("h"), &id("p")),
        "junior to the one that left"
    );
    assert!(
        !h.may_renew(&id("studio"), &id("liar")),
        "it left: link it again"
    );
}

/// Finding 1a, one level down: a computer the liar added removes a phone;
/// once the liar is removed, that computer is void and its removal counts
/// for nothing.
#[test]
fn a_void_device_removes_no_one() {
    let h = household([
        kit().founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("mini", "mac", true, 5, "liar"),
        admit_as("oldphone", "iphone", false, 6, "studio"),
        removed("oldphone", 10, "mini"),
        removed("liar", 20, "studio"),
    ]);
    assert!(!h.is_member(&id("mini")));
    assert!(h.is_member(&id("oldphone")));
}

/// Finding 1c: the liar admits a puppet under the public key of a device a
/// senior added, stamped before that device's admission. The key belongs
/// to the admission whose writer is the more senior: the victim keeps its
/// place; the puppet gets none.
#[test]
fn a_key_belongs_to_the_most_senior_admission_of_it() {
    let k = kit();
    let squat = |wall_ms| {
        k.signed(
            Key::Device(id("p"), DeviceField::Joined),
            json!({"key": public("victim"), "kind": "mac", "admits": true}),
            at(wall_ms, 0, "liar"),
        )
    };
    let base = [
        k.founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("victim", "mac", true, 5, "studio"),
        admit_as("vp", "iphone", false, 6, "victim"),
    ];
    for stamp in [3, 4, 7] {
        let records: Vec<Record> = base.iter().cloned().chain([squat(stamp)]).collect();
        let h = household(records.clone());
        stand(&h, &["victim", "vp"]);
        assert!(!h.is_member(&id("p")), "stamped {stamp}");
        let mut reversed = records;
        reversed.reverse();
        assert_eq!(household(reversed), h);
        let kept = household(h.records().cloned());
        assert_eq!(kept, h);
        assert!(kept.is_member(&id("victim")));
    }
}

/// Finding 1c where the victim's adder is junior to the liar: the liar's
/// puppet holds the key while the liar stands (the liar could remove the
/// victim anyway); once the liar goes, the victim stands again.
#[test]
fn a_key_taken_by_a_senior_liar_comes_back_when_it_goes() {
    let k = kit();
    let records = vec![
        k.founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("h", "mac", true, 3, "studio"),
        admit_as("victim", "mac", true, 5, "h"),
        k.signed(
            Key::Device(id("p"), DeviceField::Joined),
            json!({"key": public("victim"), "kind": "mac", "admits": true}),
            at(4, 0, "liar"),
        ),
    ];
    let h = household(records.clone());
    assert!(!h.is_member(&id("victim")));
    let h = household(records.into_iter().chain([removed("liar", 10, "studio")]));
    assert!(h.is_member(&id("victim")));
    assert!(!h.is_member(&id("p")));
}

/// Finding 2, in the core: a device added from one that was removed is
/// void; a renewal by a device senior to its adder, written after that
/// adder went, brings it back with its own admission (its rank, key and
/// right to add), and what it had added stands again.
#[test]
fn a_renewal_brings_back_what_a_removed_device_added() {
    let base = vec![
        kit().founding(1),
        admit_as("liar", "mac", true, 2, "studio"),
        admit_as("mini", "mac", true, 5, "liar"),
        admit_as("minip", "iphone", false, 6, "mini"),
        removed("liar", 20, "studio"),
    ];
    let h = household(base.clone());
    assert!(!h.is_member(&id("mini")) && !h.is_member(&id("minip")));
    // Stamped before the liar went, or by the liar's junior: nothing.
    let h = household(
        base.iter()
            .cloned()
            .chain([renewed("mini", true, 15, "studio")]),
    );
    assert!(!h.is_member(&id("mini")));
    let records: Vec<Record> = base
        .into_iter()
        .chain([renewed("mini", true, 30, "studio")])
        .collect();
    let h = household(records.clone());
    stand(&h, &["mini", "minip"]);
    let mini = h.admission(&id("mini")).unwrap();
    assert!(mini.admits);
    assert_eq!((mini.at.wall_ms, mini.by.as_str()), (5, "liar"));
    let kept = household(h.records().cloned());
    assert_eq!(kept, h);
    stand(&kept, &["mini", "minip"]);
    let mut reversed = records;
    reversed.reverse();
    assert_eq!(household(reversed), h);
}

//! The verifier's second round: each attack it proved with a program,
//! sent as it sent it. Each of these failed on the rules before rank,
//! voiding and the household id (run against the tree at c80f9a6b1).

use super::*;

/// A time well after every base stamp.
const NOW: u64 = 1_766_400_000_000;

/// Studio founds and admits air (a computer), the phone, then the thief
/// (a computer, the newest).
fn with_thief() -> Vec<Record> {
    let k = kit();
    vec![
        k.founding(1),
        k.admit("air", "mac", true, at(2, 0, "studio")),
        k.admit("phone", "iphone", false, at(3, 0, "studio")),
        k.admit("thief", "mac", true, at(4, 0, "studio")),
    ]
}

fn write(h: &mut Household, me: &str, hlc: &mut Hlc, key: Key, value: Value) -> bool {
    h.write_as(&signer(me), hlc, NOW + 100, key, value).is_ok()
}

/// Finding 1: a computer in the household signs, stamped now, the removal
/// of the first device and of everyone else. It removes no one; the owner
/// on the first device then removes it and admits a new phone.
#[test]
fn a_computer_that_lies_removes_no_one_and_the_owner_still_acts() {
    let k = kit();
    let mut records = with_thief();
    for device in ["studio", "phone", "air"] {
        records.push(k.remove(device, at(NOW, 0, "thief")));
    }
    let mut studio = household(records);
    assert_eq!(ids(studio.devices()), ["air", "phone", "studio", "thief"]);
    let mut hlc = Hlc::default();
    let thief = Key::Device(id("thief"), DeviceField::Removed);
    assert!(write(&mut studio, "studio", &mut hlc, thief, json!(true)));
    let phone2 = Key::Device(id("phone2"), DeviceField::Joined);
    let admit = json!({"key": public("phone2"), "kind": "iphone", "admits": false});
    assert!(write(&mut studio, "studio", &mut hlc, phone2, admit));
    assert_eq!(ids(studio.devices()), ["air", "phone", "phone2", "studio"]);
    // Air (senior to the thief) removes it while the thief removes air:
    // only air's counts.
    let mut records = with_thief();
    records.push(k.remove("thief", at(NOW, 0, "air")));
    records.push(k.remove("air", at(NOW + 1, 0, "thief")));
    let h = household(records);
    assert!(h.is_member(&id("air")) && h.is_removed(&id("thief")));
}

/// Finding 1, a stolen phone: it removes no computer.
#[test]
fn a_phone_that_lies_removes_no_computer() {
    let k = kit();
    let mut records = base();
    for device in ["studio", "air", "cloud"] {
        records.push(k.remove(device, at(NOW, 0, "phone")));
    }
    let h = household(records);
    assert_eq!(ids(h.devices()), ["air", "cloud", "phone", "studio"]);
}

/// Finding 2: a computer admits made-up devices; once it is removed they
/// go with it, down the line.
#[test]
fn what_a_removed_computer_made_up_goes_with_it() {
    let k = kit();
    let mut records = with_thief();
    records.push(k.admit("ghost", "mac", true, at(10, 0, "thief")));
    records.push(k.admit("ghost2", "mac", true, at(11, 0, "ghost")));
    let mut h = household(records);
    assert!(h.is_member(&id("ghost")) && h.is_member(&id("ghost2")));
    h.merge([k.remove("thief", at(NOW, 0, "studio"))]);
    assert_eq!(ids(h.devices()), ["air", "phone", "studio"]);
}

/// Finding 2, the cap: the thief fills every place with made-up devices.
/// Once it is removed, the places are free, and the computer the owner
/// admitted meanwhile belongs.
#[test]
fn made_up_devices_hold_no_place_once_their_admitter_is_removed() {
    let k = kit();
    let mut records = with_thief();
    for n in 0..MAX_MEMBERS as u64 {
        records.push(k.admit(&format!("ghost{n}"), "mac", false, at(10 + n, 0, "thief")));
    }
    records.push(k.admit("newmac", "mac", true, at(NOW, 0, "studio")));
    let mut h = household(records);
    assert_eq!(h.devices().len(), MAX_MEMBERS);
    h.merge([k.remove("thief", at(NOW + 1, 0, "studio"))]);
    assert_eq!(ids(h.devices()), ["air", "newmac", "phone", "studio"]);
}

/// Finding 3: a phone listed with no key, claimed by the thief under a key
/// it holds as a computer, stamped 50 s before. The claim takes nothing
/// over: once studio admits the phone's key, the phone is the phone; what
/// the claimed "phone" admitted goes; nothing removes the real phone.
#[test]
fn a_claim_on_a_phone_listed_with_no_key_takes_nothing_over() {
    let k = kit();
    let keyless = k.signed(
        Key::Device(id("phone"), DeviceField::Joined),
        json!({"kind": "iphone", "admits": false}),
        at(NOW, 0, "studio"),
    );
    let claim = k.signed(
        Key::Device(id("phone"), DeviceField::Joined),
        json!({"key": public("puppet"), "kind": "mac", "admits": true}),
        at(NOW - 50_000, 0, "thief"),
    );
    let ghost = k.signed_as(
        "puppet",
        Key::Device(id("ghost"), DeviceField::Joined),
        json!({"key": public("ghost"), "kind": "mac", "admits": true}),
        at(NOW + 1, 0, "phone"),
    );
    let mut records = vec![
        k.founding(1),
        k.admit("air", "mac", true, at(2, 0, "studio")),
        k.admit("thief", "mac", true, at(4, 0, "studio")),
        keyless,
        claim,
        ghost,
        k.admit("phone", "iphone", false, at(NOW + 10, 0, "studio")),
    ];
    let h = household(records.clone());
    let phone = h.admission(&id("phone")).unwrap();
    assert_eq!(
        (phone.key, phone.kind.as_str(), phone.admits),
        (Some(public("phone")), "iphone", false)
    );
    assert!(!h.is_member(&id("ghost")));
    records.push(k.remove("thief", at(NOW + 20, 0, "studio")));
    let h = household(records);
    assert!(h.is_member(&id("phone")) && !h.is_removed(&id("phone")));
    assert_eq!(ids(h.devices()), ["air", "phone", "studio"]);
}

/// Finding 5: the thief admits 12 made-up devices and each sends 2000 room
/// records. Studio's own 1000 stay, during the flood and after; once the
/// thief is removed nothing of the flood is kept.
#[test]
fn a_flood_takes_no_place_from_an_honest_writer() {
    const FAMILIES: &[Family] = &[Family {
        prefix: "keys/",
        per_writer: 2048,
    }];
    let k = kit().with_families(FAMILIES);
    let room = |by: &str, n: u64| {
        k.signed(
            Key::Other(format!("keys/{by}{n}")),
            json!({"set": "work"}),
            at(100 + n, 0, by),
        )
    };
    let mut records = with_thief();
    records.extend((0..1000).map(|n| room("studio", n)));
    for g in 0..12u64 {
        let ghost = format!("ghost{g}");
        records.push(k.admit(&ghost, "mac", true, at(50 + g, 0, "thief")));
        records.extend((0..2000).map(|n| room(&ghost, n)));
    }
    let mut h = k.with("studio", records);
    let own = |h: &Household| {
        h.records()
            .filter(|r| r.at.by == id("studio") && matches!(&r.key, Key::Other(_)))
            .count()
    };
    assert_eq!(own(&h), 1000);
    h.merge([k.remove("thief", at(NOW, 0, "studio"))]);
    assert_eq!(own(&h), 1000);
    assert!(h.records().all(|r| !r.at.by.as_str().starts_with("ghost")));
}

/// Finding 6: a record signed in one household counts for nothing in
/// another, even with the same device ids and keys.
#[test]
fn a_record_from_another_household_counts_for_nothing() {
    let ours = Kit::new("studio");
    let theirs = Kit::new("mini");
    let mut h = ours.with(
        "studio",
        [
            ours.founding(1),
            ours.admit("air", "mac", true, at(2, 0, "studio")),
        ],
    );
    h.merge([theirs.signed(Key::Runner(work()), json!("air"), at(10, 0, "air"))]);
    assert_eq!(h.assignment(&work()), None);
    h.merge([ours.signed(Key::Runner(work()), json!("air"), at(11, 0, "air"))]);
    assert_eq!(h.assignment(&work()).map(|a| a.runner), Some(id("air")));
}

/// Finding 6: a number that is not whole is refused, when written and when
/// merged, so no two builds read a value differently.
#[test]
fn a_number_that_is_not_whole_is_refused() {
    let mut h = with_base([]);
    let mut hlc = Hlc::default();
    let key = Key::Other("app.n".into());
    assert!(!write(&mut h, "studio", &mut hlc, key.clone(), json!(1.5)));
    let merged = h.merge([kit().signed(key.clone(), json!({"a": [1, 2.25]}), at(6, 0, "air"))]);
    assert_eq!((merged.kept.len(), merged.refused.len()), (0, 1));
    assert!(write(
        &mut h,
        "studio",
        &mut hlc,
        key,
        json!([-3, 18446744073709551615u64])
    ));
}

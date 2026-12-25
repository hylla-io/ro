//! Who decides what, after the sixth review: each computer's own work
//! goes where it or the first computer says, and only where it agreed to
//! send it; only the first computer names who keeps the rooms; a gone
//! device's name is frozen; a record counts as seen only once it checks;
//! who belongs is digested by a hash; and an edit past a bound is refused.

use std::collections::BTreeMap;

use super::*;
use crate::{choose, Ask, Live};

fn work() -> Thing {
    Thing::new("room.agent", "desk").unwrap()
}

fn library() -> Thing {
    Thing::new("library", "rooms").unwrap()
}

/// my-mac (first), my-air, my-mini and liar, all computers that stand.
fn base() -> Vec<Record> {
    let k = kit();
    vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        k.admit("my-mini", "mac", at(11, 0, "my-mac")),
        k.admit("liar", "mac", at(12, 0, "my-mac")),
    ]
}

fn up(names: &[&str]) -> BTreeMap<DeviceId, Live> {
    names
        .iter()
        .map(|name| (id(name), Live::Up(BTreeSet::from(["keys:s1".to_owned()]))))
        .collect()
}

/// A liar that names itself the runner of a room, grants itself to all
/// and claims every ability is never chosen for my-air's work.
#[test]
fn another_members_runner_never_takes_this_computers_work() {
    let k = kit().with_guarded(&["library"]);
    let mut records = base();
    records.push(by(
        "liar",
        Key::Runner(work()),
        json!(id("liar").as_str()),
        50,
    ));
    records.push(by(
        "liar",
        Key::Grant {
            by: id("liar"),
            to: id("my-air"),
        },
        json!(true),
        51,
    ));
    let household = k.with("my-air", records);
    let needs = BTreeSet::from(["keys:s1".to_owned()]);
    let chosen = choose(
        &household,
        Ask {
            thing: &work(),
            asker: &id("my-air"),
            needs: &needs,
        },
        &up(&["my-air", "liar"]),
    );
    assert!(
        !matches!(&chosen, Ok(c) if c.device == id("liar")),
        "{chosen:?}"
    );
}

/// The first computer's runner for a room counts for my-air, but my-air's
/// work goes there only once my-air allowed its work to go to it.
#[test]
fn work_goes_only_where_the_asker_agreed_to_send_it() {
    let k = kit();
    let mut records = base();
    records.push(by(
        "my-mac",
        Key::Runner(work()),
        json!(id("my-mini").as_str()),
        50,
    ));
    records.push(by(
        "my-mini",
        Key::Grant {
            by: id("my-mini"),
            to: id("my-air"),
        },
        json!(true),
        51,
    ));
    let household = k.with("my-air", records);
    let chosen = choose(
        &household,
        Ask {
            thing: &work(),
            asker: &id("my-air"),
            needs: &BTreeSet::new(),
        },
        &up(&["my-air", "my-mini"]),
    );
    assert!(
        !matches!(&chosen, Ok(c) if c.device == id("my-mini")),
        "{chosen:?}"
    );
}

/// Only the first computer names who keeps the rooms: a computer that names
/// itself does not count, and its own edit is refused.
#[test]
fn only_the_first_computer_names_who_keeps_the_rooms() {
    let k = kit().with_guarded(&["library"]);
    let mut records = base();
    records.push(by(
        "my-mac",
        Key::Runner(library()),
        json!(id("my-mac").as_str()),
        20,
    ));
    for key in [
        Key::Runner(library()),
        Key::Runner(library()).own(&id("liar")),
    ] {
        records.push(k.signed(key, json!(id("liar").as_str()), at(90, 0, "liar")));
    }
    let household = k.with("my-mac", records.clone());
    assert_eq!(
        household.assignment(&library()).map(|a| a.runner),
        Some(id("my-mac"))
    );
    let mut liar = k.with("liar", records);
    assert!(liar
        .write(
            &id("liar"),
            &mut Hlc::default(),
            99,
            Key::Runner(library()),
            json!(id("liar").as_str()),
        )
        .is_err());
}

/// A gone device's name is the one it had when it left or was removed: a
/// name it stamps later is dropped, whatever order the records come in,
/// so every copy keeps the same one.
#[test]
fn a_gone_devices_name_is_frozen_when_it_goes() {
    let k = kit();
    let name = |value: &str, wall: u64| {
        by(
            "my-air",
            Key::Device(id("my-air"), DeviceField::Name),
            json!(value),
            wall,
        )
    };
    let all = vec![
        k.admit("my-air", "mac", at(10, 0, "my-mac")),
        name("Air", 20),
        k.remove("my-air", at(30, 0, "my-mac")),
        name("my-mac", 40),
    ];
    // The name stamped after its removal may come first, or last.
    let late_first = vec![
        all[0].clone(),
        all[2].clone(),
        all[3].clone(),
        all[1].clone(),
    ];
    for order in [all.clone(), late_first] {
        let mut household = k.household("my-mac");
        for record in order {
            household.merge([record]);
        }
        assert_eq!(household.gone()[0].name.as_deref(), Some("Air"));
        assert_eq!(household, k.with("my-mac", all.clone()));
    }
    // A leave freezes it the same way.
    let left = k.with(
        "my-mini",
        [
            k.admit("my-air", "mac", at(10, 0, "my-mac")),
            name("Desk", 25),
            k.leave("my-air", 30),
            name("my-mac", 31),
        ],
    );
    assert_eq!(left.gone()[0].name.as_deref(), Some("Desk"));
}

/// A copy of a real record with its value changed, met first in one
/// message, does not hide the real one.
#[test]
fn a_record_is_seen_only_once_its_signature_checks() {
    let k = kit();
    let real = k.remove("my-air", at(30, 0, "my-mac"));
    let mut fake = real.clone();
    fake.value = json!(false);
    for order in [
        vec![fake.clone(), real.clone()],
        vec![real.clone(), fake.clone()],
    ] {
        let mut household = k.with("my-mini", base());
        household.merge(order);
        assert!(!household.is_member(&id("my-air")));
    }
}

/// Who belongs is digested by a hash over the first computer's membership
/// records and valid leaves; names of gone devices are outside it.
#[test]
fn who_belongs_is_digested_by_a_hash_that_leaves_names_out() {
    let k = kit();
    let mut a = k.with("my-mac", base());
    a.merge([k.remove("my-air", at(30, 0, "my-mac"))]);
    let digest = a.ledger_digest();
    assert_eq!(digest.sum.len(), 64, "{digest:?}");
    let mut b = a.clone();
    b.merge([by(
        "my-air",
        Key::Device(id("my-air"), DeviceField::Name),
        json!("Air"),
        20,
    )]);
    assert_eq!(b.ledger_digest(), digest);
    b.merge([k.leave("liar", 40)]);
    assert_ne!(b.ledger_digest(), digest);
}

/// An edit that would pass a writer's bound is refused at the edit; no
/// record kept before is dropped for it.
#[test]
fn an_edit_past_a_writers_bound_is_refused_and_drops_nothing() {
    let k = kit();
    let mut household = k.with("my-air", base()).with_caps(8, 5);
    let mut hlc = Hlc::default();
    let room =
        |n: u64| Key::Runner(Thing::new("room.agent", format!("r{n}")).unwrap()).own(&id("my-air"));
    for n in 0..5 {
        household
            .write(
                &id("my-air"),
                &mut hlc,
                100 + n,
                room(n),
                json!(id("my-air").as_str()),
            )
            .unwrap();
    }
    let made = household.write(
        &id("my-air"),
        &mut hlc,
        200,
        room(9),
        json!(id("my-air").as_str()),
    );
    assert!(made.is_err(), "{made:?}");
    assert_eq!(
        household
            .records()
            .filter(|r| r.at.by == id("my-air"))
            .count(),
        5
    );
    // Changing one it keeps is no new record: it goes through.
    assert!(household
        .write(
            &id("my-air"),
            &mut hlc,
            300,
            room(0),
            json!(id("my-mini").as_str())
        )
        .is_ok());
}

/// A writer admitted as a heavy kind keeps the larger bound, at most
/// MAX_HEAVY of them at once, the first computer and then the oldest
/// admissions; any more keep the plain bound, refused at the edit past it.
#[test]
fn heavy_writers_keep_the_larger_bound_and_only_so_many_at_once() {
    let k = kit().with_heavy(&["mac"]);
    let mut records = vec![k.founding(1)];
    let names: Vec<String> = (0..MAX_HEAVY + 1).map(|n| format!("c{n}")).collect();
    for (n, name) in names.iter().enumerate() {
        records.push(k.admit(name, "mac", at(10 + n as u64, 0, "my-mac")));
    }
    records.push(k.admit("my-phone", "iphone", at(500, 0, "my-mac")));
    let household = k.with("my-mac", records.clone());
    let heavy: Vec<bool> = std::iter::once("my-mac")
        .chain(names.iter().map(String::as_str))
        .chain(["my-phone"])
        .map(|name| household.heavy.contains(&id(name)))
        .collect();
    // The first computer and the 16 oldest computers; not the 17th, nor
    // the phone.
    let mut want = vec![true; MAX_HEAVY];
    want.extend([false, false, false]);
    assert_eq!(heavy, want);
    // Each writes large fallbacks until its edit is refused: a heavy one
    // keeps far more, and both are refused at the edit, losing nothing.
    let order = json!({ "order": vec![id("c0").as_str(); 80] });
    let fill = |me: &str| {
        let mut household = k.with(me, records.clone());
        let mut hlc = Hlc::default();
        let mut n = 0u64;
        loop {
            let key =
                Key::Fallback(Thing::new("room.agent", format!("r{n}")).unwrap()).own(&id(me));
            let made = household.write(&id(me), &mut hlc, 1_000 + n, key, order.clone());
            if let Err(why) = made {
                let kept = household.records().filter(|r| r.at.by == id(me)).count();
                return (n, kept, why);
            }
            n += 1;
        }
    };
    let (heavy_made, heavy_kept, heavy_why) = fill("c0");
    let (plain_made, plain_kept, plain_why) = fill(&names[MAX_HEAVY - 1]);
    assert_eq!((heavy_why, plain_why), (Refused::Budget, Refused::Budget));
    assert_eq!(
        (heavy_kept, plain_kept),
        (heavy_made as usize, plain_made as usize)
    );
    assert!(heavy_made > 8 * plain_made, "{heavy_made} {plain_made}");
    // Removing a heavy one makes room for the next, by who belongs alone.
    let mut after = records;
    after.push(k.remove("c3", at(900, 0, "my-mac")));
    let household = k.with("my-mac", after);
    assert!(household.heavy.contains(&id(&names[MAX_HEAVY - 1])));
}

/// A family a writer filled: a new key takes the place of its oldest
/// record there only when that one says nothing (`null` or empty text);
/// every record that says something stays, and any copy keeps the same.
#[test]
fn a_full_family_gives_only_a_record_that_says_nothing_its_place() {
    const FAMILY: &[Family] = &[Family {
        prefix: "keys/",
        per_writer: 3,
    }];
    let key = |n: u64| Key::Other(format!("keys/{n}")).own(&id("my-air"));
    for (oldest, fits) in [
        (json!(""), true),
        (json!(null), true),
        (json!("s1"), false),
        (json!(0), false),
    ] {
        let k = kit().with_families(FAMILY);
        let mut household = k.with("my-air", base());
        let mut hlc = Hlc::default();
        let mut put = |household: &mut Household, n: u64, wall: u64, value: Value| {
            household.write(&id("my-air"), &mut hlc, wall, key(n), value)
        };
        put(&mut household, 0, 100, oldest.clone()).unwrap();
        put(&mut household, 1, 101, json!("s1")).unwrap();
        put(&mut household, 2, 102, json!("")).unwrap();
        let made = put(&mut household, 3, 103, json!("s1"));
        assert_eq!(made.is_ok(), fits, "{oldest}: {made:?}");
        let kept: Vec<u64> = (0..4)
            .filter(|n| household.value(&key(*n)).is_some())
            .collect();
        let want: &[u64] = if fits { &[1, 2, 3] } else { &[0, 1, 2] };
        assert_eq!(kept, want, "{oldest}");
        let mut copy = k.household("my-mac");
        copy.merge(household.since(&Seen::default()));
        assert_eq!(copy, household, "{oldest}");
    }
}

/// A liar whose id sorts first writes thousands of new records stamped
/// back in time between every two exchanges: an honest writer's records
/// still all reach a copy that lacks them, within a few.
#[test]
fn a_flooding_writer_does_not_starve_another() {
    const FLOOD: u64 = 3_000;
    let k = Kit::new("my-mac").with_heavy(&["mac"]);
    let mut names = ["w1", "w2", "w3", "w4"];
    names.sort_by_key(|name| id(name));
    let [liar, honest, ..] = names;
    let mut records = vec![
        k.founding(1),
        k.admit(liar, "mac", at(10, 0, "my-mac")),
        k.admit(honest, "mac", at(11, 0, "my-mac")),
        k.admit("my-pad", "ipad", at(12, 0, "my-mac")),
    ];
    let rooms = |who: &str, round: u64, wall: u64, many: u64| -> Vec<Record> {
        (0..many)
            .map(|n| {
                k.signed(
                    Key::Runner(Thing::new("room.agent", format!("{round}-{n}")).unwrap())
                        .own(&id(who)),
                    json!(id(who).as_str()),
                    at(wall + n, 0, who),
                )
            })
            .collect()
    };
    let work = rooms(honest, 0, 100_000, 2_500);
    // The copy holds only the newest of each, so `seen` covers the rest.
    let newest = |who: &str| {
        k.signed(
            Key::Device(id(who), DeviceField::Name),
            json!(who),
            at(9_000_000, 0, who),
        )
    };
    let mut behind = k.with("my-pad", records.clone());
    behind.merge([newest(liar), newest(honest)]);
    records.extend(work.iter().cloned());
    records.extend([newest(liar), newest(honest)]);
    let mut whole = k.with("my-mac", records);
    let held = |copy: &Household| {
        copy.records()
            .filter(|r| r.at.by == id(honest) && matches!(r.key, Key::Own(..)))
            .count()
    };
    let mut rounds = 0u64;
    while held(&behind) < work.len() {
        rounds += 1;
        assert!(rounds <= 5, "{} of {}", held(&behind), work.len());
        whole.merge(rooms(liar, rounds, 200_000 + rounds * 10_000, FLOOD));
        let page = whole.page_with(
            &behind.seen(),
            Some(&behind.digests()),
            Some(&behind.ledger_digest()),
            Some(&behind.names_digest()),
            behind.holds_for(Some(&whole.digests())).as_ref(),
            (crate::MAX_PAGE_RECORDS, crate::MAX_PAGE_BYTES),
        );
        behind.merge(page);
    }
}

/// A page takes the first computer's records and this device's own before
/// any other's, and one of each other writer in turn.
#[test]
fn a_page_serves_the_first_computer_and_its_sender_then_each_in_turn() {
    let k = kit();
    let mut records = base();
    let mut put = |who: &str, many: u64, wall: u64| {
        for n in 0..many {
            records.push(by(
                who,
                Key::Runner(Thing::new("room.agent", format!("{who}{n}")).unwrap()),
                json!(id("my-air").as_str()),
                wall + n,
            ));
        }
    };
    put("liar", 50, 100);
    put("my-mini", 5, 900);
    put("my-mac", 10, 1_000);
    put("my-air", 5, 2_000);
    let whole = k.with("my-air", records);
    let ledger = whole.ledger().len();
    let page = whole.page_with(
        &Seen::default(),
        None,
        None,
        None,
        None,
        (ledger + 20, 1 << 20),
    );
    let count = |who: &str| {
        page[ledger..]
            .iter()
            .filter(|record| record.at.by == id(who))
            .count()
    };
    assert_eq!(page.len(), ledger + 20);
    assert_eq!([count("my-mac"), count("my-air")], [10, 5]);
    let mut rest = [count("my-mini"), count("liar")];
    rest.sort_unstable();
    assert_eq!(rest, [2, 3], "in turn");
}

/// A copy that got only a writer's newest record lacks more of it than
/// half a page: it gets the rest over the next exchanges, never nothing.
#[test]
fn a_copy_that_lacks_more_than_half_a_page_of_one_writer_catches_up() {
    let k = kit();
    let mut records = base();
    for n in 0..40u64 {
        records.push(by(
            "my-air",
            Key::Runner(Thing::new("room.agent", format!("r{n}")).unwrap()),
            json!(id("my-air").as_str()),
            100 + n,
        ));
    }
    let whole = k.with("my-mac", records.clone());
    let mut behind = k.with("my-mini", base());
    behind.merge([records.last().unwrap().clone()]);
    let mut rounds = 0;
    while behind.digests() != whole.digests() {
        rounds += 1;
        assert!(rounds < 10, "never catches up");
        let page = whole.page_with(
            &behind.seen(),
            Some(&behind.digests()),
            Some(&behind.ledger_digest()),
            Some(&behind.names_digest()),
            behind.holds_for(Some(&whole.digests())).as_ref(),
            (20, 1024 * 1024),
        );
        assert!(page.len() <= 20);
        behind.merge(page);
    }
    assert!(rounds > 1);
}

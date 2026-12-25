//! The one property, over generated worlds: whatever devices other than
//! the first computer sign, who stands is exactly what the first
//! computer's records and the leaves of devices it admitted say, in any
//! order, grouping or repetition, and after a restart; and no device that
//! stands changes but one that left by itself.
//!
//! Each world has the first computer, 2 to 6 honest devices, 1 to 3 liars
//! the first computer admitted (stolen devices: they hold keys that stand)
//! and up to 6 keys from outside. Liars and outsiders write anything: each
//! other's and the first computer's membership, forgeries in any name,
//! records from another group, labels, names and runners of others,
//! floods, any stamp, copies of real records, and their own leave. They
//! also name themselves as the runner of every room and write usual orders,
//! fallbacks and grants, under their own names, under the first computer's
//! keys and in honest devices' names: none of it may change where an honest
//! device's work goes, what it agreed to, what it is called, whom it lets
//! start work, or who keeps the rooms. Every record kept of a liar's sits
//! under a key that names that liar. A gone device's kept name is one it signed before it went,
//! and who belongs digests to the same hash in every copy.

use std::collections::BTreeMap;

use super::*;
use crate::rng::Rng;

const ROOT: &str = "root";
const KINDS: [&str; 4] = ["mac", "iphone", "ipad", "linux"];

/// A generated world.
struct World {
    /// Every record, the liars' among them, in the order made.
    all: Vec<Record>,
    /// The first computer's and the honest devices' records alone.
    honest: Vec<Record>,
    /// Who stands, as the rule says, worked out apart from the code.
    expected: BTreeSet<DeviceId>,
    /// The liars that left by themselves.
    liars_left: BTreeSet<DeviceId>,
    /// The honest devices.
    honest_devices: Vec<String>,
}

fn world(seed: u64) -> World {
    let mut rng = Rng::new(seed);
    let k = Kit::new(ROOT);
    let other = Kit::new("their-root");
    let n_honest = 2 + rng.below(5) as usize;
    let n_liars = 1 + rng.below(3) as usize;
    let n_out = rng.below(7) as usize;
    let honest: Vec<String> = (0..n_honest).map(|n| format!("h{n}")).collect();
    let liars: Vec<String> = (0..n_liars).map(|n| format!("l{n}")).collect();
    let outsiders: Vec<String> = (0..n_out).map(|n| format!("o{n}")).collect();
    let stamp = |rng: &mut Rng| match rng.below(4) {
        0 => rng.below(50),
        1 => 10_000_000_000_000 + rng.below(1_000),
        _ => rng.below(30_000),
    };
    let mut root = vec![k.founding(1)];
    let mut admitted = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for name in honest.iter().chain(&liars) {
        let kind = *rng.pick(&KINDS).unwrap();
        root.push(k.admit(
            name,
            kind,
            at(10 + rng.below(10_000), rng.below(3) as u32, ROOT),
        ));
        admitted.insert(id(name));
        let chance = if name.starts_with('l') { 300 } else { 200 };
        if rng.chance(chance) {
            root.push(k.remove(name, at(stamp(&mut rng), 0, ROOT)));
            removed.insert(id(name));
        }
    }
    let mut left = BTreeSet::new();
    let mut honest_records = root.clone();
    for name in &honest {
        for n in 0..rng.below(4) {
            let key = match rng.below(3) {
                0 => Key::Device(id(name), DeviceField::Name),
                1 => Key::Other(format!("keys/{n}")).own(&id(name)),
                _ => Key::Runner(Thing::new("room.agent", format!("{name}{n}")).unwrap())
                    .own(&id(name)),
            };
            let value = match &key {
                Key::Own(..) => json!(id(name).as_str()),
                _ => json!(format!("{name}-{n}")),
            };
            honest_records.push(k.signed(
                key,
                value,
                at(20_000 + rng.below(1_000), n as u32, name),
            ));
        }
        if rng.chance(150) {
            honest_records.push(k.leave(name, stamp(&mut rng)));
            left.insert(id(name));
        }
    }
    let everyone: Vec<String> = std::iter::once(ROOT.to_owned())
        .chain(honest.iter().cloned())
        .chain(liars.iter().cloned())
        .chain(outsiders.iter().cloned())
        .collect();
    let mut lies: Vec<Record> = Vec::new();
    // A liar's choice, by turns under its own name, under the first
    // computer's keys, and in an honest device's name.
    let placed = |key: Key, me: &str, turn: u64| match turn % 3 {
        0 => key.own(&id(me)),
        1 => key,
        _ => key.own(&id(&honest[0])),
    };
    let mut liars_left = BTreeSet::new();
    for me in liars.iter().chain(&outsiders) {
        let count = 3 + rng.below(25);
        for n in 0..count {
            let target = rng.pick(&everyone).unwrap().clone();
            let t = stamp(&mut rng);
            let c = rng.below(4) as u32;
            let kind = *rng.pick(&KINDS).unwrap();
            let pick = rng.below(16);
            // A removal "of another" that names itself, signed by itself,
            // is its own leave.
            if matches!(pick, 1 | 4) && target == *me && liars.contains(me) {
                liars_left.insert(id(me));
            }
            let record = match pick {
                0 => k.signed(
                    Key::Device(id(&target), DeviceField::Joined),
                    json!({ "kind": kind }),
                    at(t, c, me),
                ),
                1 => k.signed(
                    Key::Device(id(&target), DeviceField::Removed),
                    json!(true),
                    at(t, c, me),
                ),
                2 => {
                    if liars.contains(me) && admitted.contains(&id(me)) {
                        liars_left.insert(id(me));
                    }
                    k.leave(me, t)
                }
                3 => k.signed_as(
                    me,
                    Key::Device(
                        id(&target),
                        if rng.chance(500) {
                            DeviceField::Joined
                        } else {
                            DeviceField::Removed
                        },
                    ),
                    if rng.chance(500) {
                        json!({ "kind": kind })
                    } else {
                        json!(true)
                    },
                    at(t, c, ROOT),
                ),
                4 => k.signed_as(
                    me,
                    Key::Device(id(&target), DeviceField::Removed),
                    json!(true),
                    at(t, c, &target),
                ),
                5 => other.signed_as(
                    ROOT,
                    Key::Device(id(me), DeviceField::Joined),
                    json!({ "kind": "mac" }),
                    at(t, c, ROOT),
                ),
                6 => k.signed(
                    Key::Device(id(&target), DeviceField::Label),
                    json!({"name": me, "kind": "mac"}),
                    at(t, c, me),
                ),
                7 => k.signed(
                    placed(Key::Other(format!("flood/{n}")), me, n),
                    json!("x".repeat(rng.below(300) as usize)),
                    at(t, c, me),
                ),
                8 => k.signed(
                    Key::Device(id(&target), DeviceField::Name),
                    json!(me),
                    at(t, c, me),
                ),
                9 => match lies.get(rng.below(lies.len() as u64 + 1) as usize) {
                    Some(copy) => copy.clone(),
                    None => k.signed(placed(Key::Usual, me, n), json!([]), at(t, c, me)),
                },
                10 => k.signed(
                    Key::Runner(Thing::new("library", "rooms").unwrap()),
                    json!(id(&target).as_str()),
                    at(t, c, me),
                ),
                11 => {
                    let room = rng.pick(&honest).unwrap().clone();
                    let thing =
                        Thing::new("room.agent", format!("{room}{}", rng.below(4))).unwrap();
                    k.signed(
                        placed(Key::Runner(thing), me, n),
                        json!(id(me).as_str()),
                        at(t, c, me),
                    )
                }
                12 => k.signed(
                    placed(Key::Usual, me, n),
                    json!([id(me).as_str()]),
                    at(t, c, me),
                ),
                13 => k.signed(
                    Key::Grant {
                        by: if n % 2 == 0 { id(me) } else { id(&honest[0]) },
                        to: id(&target),
                    },
                    json!(true),
                    at(t, c, me),
                ),
                14 => {
                    let room = rng.pick(&honest).unwrap().clone();
                    let thing =
                        Thing::new("room.agent", format!("{room}{}", rng.below(4))).unwrap();
                    k.signed(
                        placed(Key::Fallback(thing), me, n),
                        json!({ "order": [id(me).as_str()] }),
                        at(t, c, me),
                    )
                }
                _ => honest_records[rng.below(honest_records.len() as u64) as usize].clone(),
            };
            lies.push(record);
        }
    }
    // Honest devices choose where their own rooms' work goes, liars'
    // computers too, and their usual order; the first computer chooses for
    // some rooms, before or after them. Drawn apart, so the world above
    // stays what its seed made it.
    let mut own = Rng::new(seed ^ 0x5e4d);
    for name in &honest {
        for n in 0..4u32 {
            let thing = Thing::new("room.agent", format!("{name}{n}")).unwrap();
            let to = own.pick(&everyone).unwrap().clone();
            let (key, value) = match own.below(4) {
                0 => (Key::Runner(thing), json!(id(&to).as_str())),
                1 => (Key::Fallback(thing), json!({ "order": [id(&to).as_str()] })),
                2 => (Key::Usual, json!([id(&to).as_str()])),
                _ => continue,
            };
            let by = if own.chance(300) { ROOT } else { name.as_str() };
            honest_records.push(k.signed(
                k.mine(by, key),
                value,
                at(22_000 + own.below(1_000), 10 + n, by),
            ));
        }
    }
    let mut expected: BTreeSet<DeviceId> = admitted
        .iter()
        .filter(|d| !removed.contains(*d) && !left.contains(*d) && !liars_left.contains(*d))
        .cloned()
        .collect();
    expected.insert(id(ROOT));
    let mut all = honest_records.clone();
    all.extend(lies);
    rng.shuffle(&mut all);
    World {
        all,
        honest: honest_records,
        expected,
        liars_left,
        honest_devices: honest,
    }
}

/// The data records kept from `writers`.
fn data_of(household: &Household, writers: &BTreeSet<DeviceId>) -> Vec<Record> {
    let mut out: Vec<Record> = household
        .records()
        .filter(|r| writers.contains(&r.at.by) && !r.key.membership())
        .cloned()
        .collect();
    out.sort_by(|a, b| (&a.key, &a.at).cmp(&(&b.key, &b.at)));
    out
}

/// Whether the choice that counts for `device`'s work on `thing` is its own
/// and names `to`, read from the records alone.
fn said_so(records: &[Record], thing: &Thing, device: &DeviceId, to: &DeviceId) -> bool {
    let k = Kit::new(ROOT);
    let me = crate::testkit::name_of(device).unwrap();
    // The newest of a key as the device writes it and as the first computer
    // does.
    let newest = |key: Key| {
        let own = k.mine(&me, key.clone());
        records
            .iter()
            .filter(|r| {
                (r.key == own && r.at.by == *device) || (r.key == key && r.at.by == id(ROOT))
            })
            .max_by_key(|r| r.at.clone())
    };
    let Some(runner) = newest(Key::Runner(thing.clone())).filter(|r| r.at.by == *device) else {
        return false;
    };
    let names = |list: &Value| {
        list.as_array()
            .is_some_and(|list| list.contains(&json!(to.as_str())))
    };
    let own_fallback = k.mine(&me, Key::Fallback(thing.clone()));
    let fallback = records
        .iter()
        .filter(|r| r.key == own_fallback && r.at.by == *device)
        .max_by_key(|r| r.at.clone());
    runner.value == json!(to.as_str())
        || match fallback {
            Some(record) => names(&record.value["order"]),
            None => newest(Key::Usual).is_some_and(|usual| names(&usual.value)),
        }
}

fn check(seed: u64) {
    let w = world(seed);
    let k = Kit::new(ROOT).with_guarded(&["library"]);
    let mut rng = Rng::new(seed ^ 0x5eed);
    let whole = k.with(ROOT, w.all.clone());
    assert_eq!(standing(&whole), w.expected, "seed {seed}: whole");
    // No device that stands changes but a liar that left by itself.
    let honest_only = k.with(ROOT, w.honest.clone());
    let changed: BTreeSet<DeviceId> = standing(&honest_only)
        .symmetric_difference(&standing(&whole))
        .cloned()
        .collect();
    assert!(changed.is_subset(&w.liars_left), "seed {seed}: {changed:?}");
    let honest_writers: BTreeSet<DeviceId> = w
        .honest_devices
        .iter()
        .map(|name| id(name))
        .chain([id(ROOT)])
        .filter(|d| whole.is_member(d))
        .collect();
    let honest_data = data_of(&whole, &honest_writers);
    assert_eq!(
        honest_data,
        data_of(&honest_only, &honest_writers),
        "seed {seed}: honest data"
    );
    // Any order, grouping or repetition; any device's copy.
    let mut orders: Vec<(&str, Vec<Vec<Record>>)> = Vec::new();
    orders.push((
        "one at a time",
        w.all.iter().cloned().map(|r| vec![r]).collect(),
    ));
    let mut reversed = w.all.clone();
    reversed.reverse();
    orders.push(("reversed", reversed.into_iter().map(|r| vec![r]).collect()));
    let mut shuffled = w.all.clone();
    rng.shuffle(&mut shuffled);
    shuffled.extend(w.all.iter().take(rng.below(20) as usize).cloned());
    let mut chunks = Vec::new();
    while !shuffled.is_empty() {
        let take = (1 + rng.below(30) as usize).min(shuffled.len());
        chunks.push(shuffled.drain(..take).collect());
    }
    orders.push(("chunks with copies", chunks));
    for (order, groups) in orders {
        let me = if order == "reversed" {
            w.honest_devices[0].as_str()
        } else {
            ROOT
        };
        let mut copy = k.household(me);
        for group in groups {
            copy.merge(group);
        }
        assert_eq!(standing(&copy), w.expected, "seed {seed}: {order}");
        assert_eq!(
            data_of(&copy, &honest_writers),
            honest_data,
            "seed {seed}: {order}"
        );
        // Who belongs, by key and writer. A gone device's last name is
        // outside it: a copy that learned of the going first keeps the
        // name it held then.
        let named = |h: &Household| -> Vec<String> {
            h.ledger()
                .iter()
                .filter(|r| r.key.membership())
                .map(|r| {
                    format!(
                        "{} by {}",
                        r.key,
                        crate::testkit::name_of(&r.at.by).unwrap_or_default()
                    )
                })
                .collect()
        };
        assert_eq!(named(&copy), named(&whole), "seed {seed}: {order}");
        assert_eq!(
            copy.ledger_digest(),
            whole.ledger_digest(),
            "seed {seed}: {order}"
        );
    }
    // Where each honest device's work goes, its usual order and who keeps
    // the rooms are what the honest records alone say.
    let things: BTreeSet<Thing> = w
        .all
        .iter()
        .filter_map(|r| match &r.key {
            Key::Runner(thing)
            | Key::Fallback(thing)
            | Key::Own(_, Choice::Runner(thing) | Choice::Fallback(thing)) => Some(thing.clone()),
            _ => None,
        })
        .collect();
    for device in &honest_writers {
        for thing in &things {
            assert_eq!(
                whole.assignment_for(thing, device),
                honest_only.assignment_for(thing, device),
                "seed {seed}: work of {:?} on {thing:?}",
                crate::testkit::name_of(device)
            );
            // It goes only where the device itself said for this very
            // thing, by the choice that counts now.
            for to in w.expected.iter().filter(|to| *to != device) {
                assert_eq!(
                    whole.sends_for(thing, device, to),
                    said_so(&w.honest, thing, device, to),
                    "seed {seed}: {thing:?} to {:?}",
                    crate::testkit::name_of(to)
                );
            }
        }
        assert_eq!(
            whole.usual(device),
            honest_only.usual(device),
            "seed {seed}"
        );
    }
    // What it is called, what it says it can do and whom it lets start work
    // are its own words and the first computer's.
    for device in &honest_writers {
        assert_eq!(
            whole.device(device),
            honest_only.device(device),
            "seed {seed}"
        );
        for to in &w.expected {
            assert_eq!(
                whole.granted(device, to),
                device == to,
                "seed {seed}: no honest device granted anything"
            );
        }
    }
    // Every record kept of any device but the first computer names it.
    for record in whole.records().filter(|r| r.at.by != id(ROOT)) {
        assert_eq!(
            record.key.owner().as_ref(),
            Some(&record.at.by),
            "seed {seed}: {}",
            record.key
        );
    }
    let library = Thing::new("library", "rooms").unwrap();
    assert_eq!(
        whole.assignment(&library),
        honest_only.assignment(&library),
        "seed {seed}: who keeps the rooms"
    );
    // A gone device's kept name is one it signed before it went.
    for gone in whole.gone() {
        let Some(record) = whole
            .records()
            .find(|r| r.key == Key::Device(gone.id.clone(), DeviceField::Name))
        else {
            continue;
        };
        assert_eq!(record.at.by, gone.id, "seed {seed}");
        assert!(record.at < gone.at, "seed {seed}: name after it went");
    }
    // Who belongs digests its membership records alone.
    let membership = k.with(
        ROOT,
        whole.records().filter(|r| r.key.membership()).cloned(),
    );
    assert_eq!(
        membership.ledger_digest(),
        whole.ledger_digest(),
        "seed {seed}"
    );
    // Merging everything again changes nothing.
    let mut again = whole.clone();
    let merged = again.merge(w.all.clone());
    assert!(
        merged.kept.is_empty() && merged.dropped.is_empty(),
        "seed {seed}: again"
    );
    // A restart reads what was kept and gives the same view.
    let restarted = k.with(ROOT, whole.records().cloned());
    assert_eq!(restarted, whole, "seed {seed}: restart");
    assert_eq!(standing(&restarted), w.expected, "seed {seed}: restart");
    assert_eq!(restarted.gone(), whole.gone(), "seed {seed}: restart");
    assert_eq!(
        restarted.ledger_digest(),
        whole.ledger_digest(),
        "seed {seed}: restart"
    );
    assert_eq!(restarted.digests(), whole.digests(), "seed {seed}: restart");
    assert_eq!(
        restarted.assignment(&library),
        whole.assignment(&library),
        "seed {seed}"
    );
}

/// Seeds once found to break an earlier design, kept.
const FIXED: [u64; 8] = [5319, 11213, 17817, 22025, 3585, 4645, 7983, 9608];

#[test]
fn three_hundred_generated_worlds_hold() {
    for seed in (0..300).chain(FIXED) {
        check(seed);
    }
}

/// The long run: `cargo test -p hushall --release -- --ignored`.
#[test]
#[ignore = "30,000 worlds: run in release with --ignored"]
fn thirty_thousand_generated_worlds_hold() {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for part in 0..threads as u64 {
            scope.spawn(move || {
                let mut seed = part;
                while seed < 30_000 {
                    check(seed);
                    seed += threads as u64;
                }
            });
        }
    });
}

/// The world's checks see what they should: liars wrote records that
/// were refused, and some worlds have liars that left.
#[test]
fn the_generated_lies_are_refused_and_the_leaves_counted() {
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    let mut liars_left = 0;
    for seed in 0..60 {
        let w = world(seed);
        liars_left += w.liars_left.len();
        let mut household = Kit::new(ROOT).household(ROOT);
        for (_, why) in household.merge(w.all).refused {
            *refused.entry(format!("{why:?}")).or_default() += 1;
        }
    }
    for why in ["NotYours", "Forged"] {
        assert!(
            refused.get(why).copied().unwrap_or(0) > 20,
            "{why}: {refused:?}"
        );
    }
    assert!(liars_left > 3, "{liars_left}");
}

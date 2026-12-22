//! Seeded worlds like the verifier's third round: four or five devices
//! added in a chain, liars at every rank, and records of every kind a liar
//! can write (removals, admissions under any key and stamp, a second
//! admission in the same place, forgeries, a device leaving). For each
//! seed and each removal policy, every order and grouping gives the same
//! copy, a copy made of what one keeps (as after a restart) keeps the same
//! and reads the same, and under the default policy the first device
//! stands unless it left.
//!
//! Round four added: removed and void devices that go on writing
//! removals, puppets under another device's key, and the first device
//! removing every liar, then bringing back what they had added. Under the
//! default policy no removal by a device that does not stand counts, and
//! after the first device removes every liar (keeping nothing), every
//! honest device that stood before the liars acted stands again or may be
//! brought back by it; brought back, it stands with the right to add it
//! had.
//!
//! The default run takes 300 seeds and the fixed ones; the full 30,000
//! for each policy run on every core with `cargo test --release -p hushall
//! --lib -- --ignored thirty_thousand`.

use std::collections::BTreeSet;

use super::*;

/// Every device a world may name: the first device, the chain, and ids no
/// one added honestly.
const NAMES: [&str; 7] = ["studio", "air", "cloud", "mini", "phone", "ghost", "pad"];

/// Fixed cases: the seed numbers the verifier named (its generator is
/// gone, so here they are seeds of this one), and seeds this generator
/// found failing while the rules here were written.
const FIXED: &[u64] = &[
    62, 1968, 2445, 4374, 8099, 8132, 10243, 16323, 18994, 13, 19, 4512, 7063, 10638, 16608,
    // Round four: a liar that left (11213), a puppet under a victim's key
    // (17817, 22025), bring back with the right to add (569, 876, 1353,
    // 1763); a senior's claim of a key that refused a junior's admission
    // must be kept, or a restart reads another removal (5319).
    11213, 17817, 22025, 569, 876, 1353, 1763, 5319,
];

/// A world: its honest chain, and what liars wrote, each with the device
/// whose key really signed it.
struct World {
    honest: Vec<Record>,
    lies: Vec<(Record, &'static str)>,
}

/// The records of world `seed`: an honest chain, then liars.
fn world(rng: &mut Rng) -> World {
    let k = kit();
    let mut records = vec![k.founding(1)];
    // Four or five devices: studio, then three or four added in a chain,
    // each by a computer added before it that may add.
    let size = 3 + rng.below(2) as usize;
    let mut adders = vec!["studio"];
    let mut wall = 1;
    for name in &NAMES[1..=size] {
        wall += 1 + rng.below(3);
        let by = *rng.pick(&adders).unwrap();
        let phone = *name == "phone" || rng.chance(200);
        let admits = !phone && rng.chance(800);
        let kind = if phone { "iphone" } else { "mac" };
        records.push(k.admit(name, kind, admits, at(wall, 0, by)));
        if admits {
            adders.push(name);
        }
    }
    let honest = records.clone();
    let mut lies = Vec::new();
    for _ in 0..rng.below(16) + 2 {
        let lie = lie(rng, &records, 40);
        records.push(lie.0.clone());
        lies.push(lie);
    }
    World { honest, lies }
}

/// One record a liar (any device, at any rank) could write, stamped up to
/// `latest`, with the device whose key signed it.
fn lie(rng: &mut Rng, so_far: &[Record], latest: u64) -> (Record, &'static str) {
    let k = kit();
    let writer = *rng.pick(&NAMES).unwrap();
    let target = *rng.pick(&NAMES).unwrap();
    let stamp = at(rng.below(latest) + 1, rng.below(2) as u32, writer);
    let record = match rng.below(11) {
        0..=2 => removed(target, stamp.wall_ms, writer),
        3 => removed(writer, stamp.wall_ms, writer),
        4 | 5 => {
            let key_of = *rng.pick(&NAMES).unwrap();
            let kind = if rng.chance(300) { "iphone" } else { "mac" };
            k.signed(
                Key::Device(id(target), DeviceField::Joined),
                json!({"key": public(key_of), "kind": kind, "admits": rng.chance(600)}),
                stamp,
            )
        }
        10 => {
            // A puppet with a name no one gave, under another device's
            // key: key squatting.
            let key_of = *rng.pick(&NAMES).unwrap();
            k.signed(
                Key::Device(id(&format!("p{}", rng.below(3))), DeviceField::Joined),
                json!({"key": public(key_of), "kind": "mac", "admits": rng.chance(500)}),
                stamp,
            )
        }
        6 => {
            // The same writer and device as an admission already made: a
            // second word in the same place, at the same stamp or another.
            let earlier: Vec<&Record> = so_far
                .iter()
                .filter(|r| matches!(r.key, Key::Device(_, DeviceField::Joined)))
                .collect();
            let held = (*rng.pick(&earlier).unwrap()).clone();
            let signer = NAMES
                .iter()
                .copied()
                .find(|name| *name == held.at.by.as_str())
                .unwrap_or("ghost");
            let mut value = held.value.clone();
            if rng.chance(500) {
                value["admits"] = json!(rng.chance(500));
            } else {
                value["key"] = json!(public(rng.pick(&NAMES).unwrap()));
            }
            let at = if rng.chance(400) {
                held.at.clone()
            } else {
                Stamp {
                    wall_ms: rng.below(40) + 1,
                    ..held.at.clone()
                }
            };
            return (k.signed(held.key.clone(), value, at), signer);
        }
        7 => {
            let as_ = *rng.pick(&NAMES).unwrap();
            return (
                k.signed_as(
                    as_,
                    Key::Device(id(target), DeviceField::Removed),
                    json!(true),
                    stamp,
                ),
                as_,
            );
        }
        8 if rng.chance(500) => k.signed(
            Key::Device(id(target), DeviceField::Renewed),
            json!({"admits": rng.chance(500)}),
            stamp,
        ),
        8 => k.signed(Key::Runner(work()), json!(target), stamp),
        _ => k.signed(
            Key::Device(id(writer), DeviceField::Name),
            json!(format!("{writer}{}", rng.below(3))),
            stamp,
        ),
    };
    (record, writer)
}

/// What a copy reads: who stands, with what, and who is removed by whom.
fn reads(h: &Household) -> String {
    let each: Vec<String> = NAMES
        .iter()
        .map(|name| {
            let device = id(name);
            format!(
                "{name}:{:?}/{:?}/{:?}/{:?}",
                h.admission(&device)
                    .map(|a| (a.key, a.admits, &a.by, &a.at)),
                h.removed_by(&device),
                h.device(&device).and_then(|d| d.name),
                h.hangs_on(&device),
            )
        })
        .collect();
    // The list of devices that do not stand, and what may be brought
    // back. Under AnyRemovesAny (no application here uses it) an earlier
    // pass may keep another of a gone writer's admissions of one device,
    // so after a restart the list may name that one: not read there.
    let absent: Vec<String> = if h.trust().removal == Removal::OlderRemovesNewer {
        h.absent()
            .into_iter()
            .map(|a| format!("{}:{:?}:{}", a.id, a.why, h.may_renew(&id("studio"), &a.id)))
            .collect()
    } else {
        Vec::new()
    };
    format!("{each:?} {:?} {absent:?}", h.assignment(&work()))
}

/// Checks one seed under one policy; the first law that breaks, in words.
fn check(policy: Removal, seed: u64) -> Result<(), String> {
    let k = kit().with_removal(policy);
    let copy = |records: Vec<Record>| k.with("studio", records);
    let mut rng = Rng::new(seed);
    let world = world(&mut rng);
    let records: Vec<Record> = world
        .honest
        .iter()
        .cloned()
        .chain(world.lies.iter().map(|(record, _)| record.clone()))
        .collect();
    let whole = copy(records.clone());
    let fail = |law: &str| Err(format!("{policy:?} seed {seed}: {law}"));
    let mut shuffled = records.clone();
    rng.shuffle(&mut shuffled);
    let other = copy(shuffled.clone());
    if other != whole || reads(&other) != reads(&whole) {
        return fail("order");
    }
    let cut = rng.below(shuffled.len() as u64 + 1) as usize;
    let (left, right) = shuffled.split_at(cut);
    let mut a = copy(left.to_vec());
    let b = copy(right.to_vec());
    let mut more = b.since(&Seen::default());
    more.extend(right.iter().cloned());
    rng.shuffle(&mut more);
    a.merge(more);
    if a != whole || reads(&a) != reads(&whole) {
        return fail("grouping");
    }
    // One record at a time, in the shuffled order.
    let mut one = k.household("studio");
    for record in &shuffled {
        one.merge([record.clone()]);
    }
    if one != whole || reads(&one) != reads(&whole) {
        return fail("one at a time");
    }
    let mut again = whole.clone();
    if !again.merge(records).kept.is_empty() || again != whole {
        return fail("twice is once");
    }
    // What a copy keeps (a restart), and what it passes on, read the same;
    // a second restart keeps what the first kept. (The first may keep less:
    // a record kept only because one waiting in memory would have counted
    // without it is not needed once that one is gone.)
    let kept = copy(whole.records().cloned().collect());
    if reads(&kept) != reads(&whole) {
        return fail("restart");
    }
    if copy(kept.records().cloned().collect()) != kept {
        return fail("a second restart");
    }
    let relayed = copy(whole.since(&Seen::default()));
    if reads(&relayed) != reads(&whole) {
        return fail("relay");
    }
    if policy == Removal::OlderRemovesNewer {
        let left_itself = whole.removed_by(&id("studio")) == Some(&id("studio"));
        if !whole.is_member(&id("studio")) && !left_itself {
            return fail("the first device stands");
        }
    }
    // Only a device that may add devices removes another.
    for name in NAMES {
        let device = id(name);
        if let Some(by) = whole.removed_by(&device).filter(|by| **by != device) {
            if !removers_admit(&whole, by) {
                return fail("a device that may not add removed another");
            }
        }
    }
    // Removing a device, keeping removed what its going would bring back
    // (as the Remove dialog does: the remover removes each one itself),
    // brings back nothing that was removed.
    if whole.is_member(&id("studio")) {
        for name in &NAMES[1..] {
            if !whole.is_member(&id(name)) {
                continue;
            }
            let gone = removed(name, 100, "studio");
            let trial = copy(whole.records().cloned().chain([gone.clone()]).collect());
            let keep: Vec<Record> = NAMES
                .iter()
                .filter(|other| whole.is_removed(&id(other)) && !trial.is_removed(&id(other)))
                .map(|other| removed(other, 100, "studio"))
                .collect();
            let after = copy(whole.records().cloned().chain([gone]).chain(keep).collect());
            for other in NAMES {
                if whole.is_removed(&id(other)) && after.is_member(&id(other)) {
                    return fail(&format!("removing {name} brought back {other}"));
                }
            }
        }
    }
    if policy == Removal::OlderRemovesNewer {
        no_removal_by_one_that_does_not_stand(&whole).or_else(|why| fail(&why))?;
        recovery(&k, &world, &whole, &mut rng).or_else(|why| fail(&why))?;
    }
    Ok(())
}

/// Under the default policy, every removal that counts was written by the
/// device itself or by a device that stands.
fn no_removal_by_one_that_does_not_stand(h: &Household) -> Result<(), String> {
    for name in NAMES.iter().chain(["p0", "p1", "p2"].iter()) {
        let device = id(name);
        if let Some(by) = h.removed_by(&device) {
            if *by != device && !h.is_member(by) {
                return Err(format!("{by} does not stand and removed {name}"));
            }
        }
    }
    Ok(())
}

/// The first device removes every liar that stands, again until none does,
/// and keeps nothing; the liars go on writing, any stamp; their records
/// also arrive late, through another copy. Then every honest device that
/// stood before the liars acted stands, or the first device may bring it
/// back; brought back, it stands with its own key and right to add.
fn recovery(k: &Kit, world: &World, whole: &Household, rng: &mut Rng) -> Result<(), String> {
    let studio = id("studio");
    if world.lies.iter().any(|(_, signer)| *signer == "studio") || !whole.is_member(&studio) {
        return Ok(());
    }
    let honest = k.with("studio", world.honest.clone());
    let liars: BTreeSet<&str> = world.lies.iter().map(|(_, signer)| *signer).collect();
    let stood: Vec<&str> = NAMES
        .iter()
        .copied()
        .filter(|name| !liars.contains(name) && honest.is_member(&id(name)))
        .collect();
    let mut records: Vec<Record> = world.honest.clone();
    records.extend(world.lies.iter().map(|(record, _)| record.clone()));
    let mut wall = 100;
    for _ in 0..8 {
        let now = k.with("studio", records.clone());
        let standing: Vec<&str> = liars
            .iter()
            .copied()
            .chain(["p0", "p1", "p2"])
            .filter(|name| *name != "studio" && now.is_member(&id(name)))
            .collect();
        if standing.is_empty() {
            break;
        }
        for name in standing {
            wall += 1;
            records.push(removed(name, wall, "studio"));
        }
    }
    // The liars write on: removals, puppets, admissions, at any stamp.
    let mut more = Vec::new();
    for _ in 0..rng.below(8) + 1 {
        let (record, signer) = lie(rng, &records, 140);
        if signer != "studio" && liars.contains(signer) {
            more.push(record);
        }
    }
    let late: Vec<Record> = records.clone();
    records.extend(more.iter().cloned());
    let after = k.with("studio", records.clone());
    no_removal_by_one_that_does_not_stand(&after)?;
    // The same records, the liars' last ones late, through a relay.
    let mut relayed = k.with("studio", late);
    let relay = k.with("air", records.clone());
    relayed.merge(relay.since(&Seen::default()));
    relayed.merge(more);
    if relayed != after {
        return Err("late through a relay".into());
    }
    // A liar that wrote an admission of the device, or of one up its
    // line, in its adder's place (its adder lied) may have changed what
    // that admission says.
    let rewritten = |device: &DeviceId| {
        let mut next = Some(device.clone());
        let mut steps = 0;
        while let Some(at) = next.take() {
            let key = honest.admission(&at).and_then(|a| a.key);
            let lied = records.iter().any(|record| {
                let joined = matches!(&record.key, Key::Device(_, DeviceField::Joined));
                joined
                    && !world.honest.contains(record)
                    && (record.key == Key::Device(at.clone(), DeviceField::Joined)
                        || key.is_some_and(|key| record.value["key"] == json!(key)))
            });
            if lied {
                return true;
            }
            steps += 1;
            next = honest
                .admission(&at)
                .map(|a| a.by.clone())
                .filter(|by| *by != at && steps < NAMES.len());
        }
        false
    };
    let mut back = Vec::new();
    for name in &stood {
        let device = id(name);
        if after.is_member(&device) {
            continue;
        }
        if !after.may_renew(&studio, &device) && !rewritten(&device) {
            return Err(format!(
                "honest {name} neither stands nor may be brought back"
            ));
        }
        let admits = honest.admission(&device).is_some_and(|a| a.admits);
        wall += 1;
        back.push(k.signed(
            Key::Device(device, DeviceField::Renewed),
            json!({ "admits": admits }),
            at(wall + 100, 0, "studio"),
        ));
    }
    let done = k.with("studio", records.iter().cloned().chain(back));
    for name in &stood {
        let device = id(name);
        let (Some(now), Some(then)) = (done.admission(&device), honest.admission(&device)) else {
            if rewritten(&device) {
                continue;
            }
            return Err(format!("honest {name} was not brought back"));
        };
        if !rewritten(&device) && (now.key != then.key || now.admits != then.admits) {
            return Err(format!("{name} came back otherwise: {now:?} was {then:?}"));
        }
    }
    let kept = k.with("studio", done.records().cloned());
    if reads(&kept) != reads(&done) {
        return Err("restart after bringing back".into());
    }
    Ok(())
}

/// Whether `by`, which removed a device, may add devices: as it stands,
/// or as it stood when it was removed.
fn removers_admit(h: &Household, by: &DeviceId) -> bool {
    h.admission(by).map_or_else(
        || {
            h.records().any(|r| {
                (r.key == Key::Device(by.clone(), DeviceField::Joined)
                    || r.key == Key::Device(by.clone(), DeviceField::Renewed))
                    && r.value["admits"] == json!(true)
            })
        },
        |a| a.admits,
    )
}

fn run(seeds: impl Iterator<Item = u64> + Clone) -> Vec<String> {
    let mut failures = Vec::new();
    for policy in [Removal::OlderRemovesNewer, Removal::AnyRemovesAny] {
        for seed in seeds.clone() {
            if let Err(why) = check(policy, seed) {
                failures.push(why);
            }
        }
    }
    failures
}

#[test]
fn the_fixed_seeds_hold() {
    let failures = run(FIXED.iter().copied());
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn generated_worlds_hold_under_both_policies() {
    let failures = run(0..300);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The full run: 30,000 seeds for each policy, on every core.
#[test]
#[ignore = "the full run: cargo test --release -p hushall -- --ignored thirty_thousand"]
fn thirty_thousand_generated_worlds_hold() {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
    let failures: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| scope.spawn(move || run((0..30_000).filter(move |s| s % threads == t))))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| {
                h.join()
                    .unwrap_or_else(|_| vec!["a thread panicked".into()])
            })
            .collect()
    });
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
}

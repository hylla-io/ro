//! Seeded worlds like the verifier's third round: four or five devices
//! added in a chain, liars at every rank, and records of every kind a liar
//! can write (removals, admissions under any key and stamp, a second
//! admission in the same place, forgeries, a device leaving). For each
//! seed and each removal policy, every order and grouping gives the same
//! copy, a copy made of what one keeps (as after a restart) keeps the same
//! and reads the same, and under the default policy the first device
//! stands unless it left.
//!
//! The default run takes 300 seeds and the fixed ones; the full 20,000
//! for each policy run on every core with `cargo test --release -p hushall
//! --lib -- --ignored twenty_thousand` (about 25 s on a 12-core Mac).

use super::*;

/// Every device a world may name: the first device, the chain, and ids no
/// one added honestly.
const NAMES: [&str; 7] = ["studio", "air", "cloud", "mini", "phone", "ghost", "pad"];

/// Fixed cases: the seed numbers the verifier named (its generator is
/// gone, so here they are seeds of this one), and seeds this generator
/// found failing while the rules here were written.
const FIXED: &[u64] = &[
    62, 1968, 2445, 4374, 8099, 8132, 10243, 16323, 18994, 13, 19, 4512, 7063, 10638, 16608,
];

/// The records of world `seed`: an honest chain, then liars.
fn world(rng: &mut Rng) -> Vec<Record> {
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
    let lies = rng.below(16) + 2;
    for _ in 0..lies {
        records.push(lie(rng, &records));
    }
    records
}

/// One record a liar (any device, at any rank) could write.
fn lie(rng: &mut Rng, so_far: &[Record]) -> Record {
    let k = kit();
    let writer = *rng.pick(&NAMES).unwrap();
    let target = *rng.pick(&NAMES).unwrap();
    let stamp = at(rng.below(40) + 1, rng.below(2) as u32, writer);
    match rng.below(10) {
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
        6 => {
            // The same writer and device as an admission already made: a
            // second word in the same place, at the same stamp or another.
            let earlier: Vec<&Record> = so_far
                .iter()
                .filter(|r| matches!(r.key, Key::Device(_, DeviceField::Joined)))
                .collect();
            let held = (*rng.pick(&earlier).unwrap()).clone();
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
            k.signed(held.key.clone(), value, at)
        }
        7 => {
            let as_ = *rng.pick(&NAMES).unwrap();
            k.signed_as(
                as_,
                Key::Device(id(target), DeviceField::Removed),
                json!(true),
                stamp,
            )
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
    }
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
    format!("{each:?} {:?}", h.assignment(&work()))
}

/// Checks one seed under one policy; the first law that breaks, in words.
fn check(policy: Removal, seed: u64) -> Result<(), String> {
    let k = kit().with_removal(policy);
    let copy = |records: Vec<Record>| k.with("studio", records);
    let mut rng = Rng::new(seed);
    let records = world(&mut rng);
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
    // Removing a device brings back nothing it, or one under it, removed.
    if whole.is_member(&id("studio")) {
        for name in &NAMES[1..] {
            if !whole.is_member(&id(name)) {
                continue;
            }
            let after = copy(
                whole
                    .records()
                    .cloned()
                    .chain([removed(name, 100, "studio")])
                    .collect(),
            );
            for other in NAMES {
                if whole.is_removed(&id(other)) && after.is_member(&id(other)) {
                    return fail(&format!("removing {name} brought back {other}"));
                }
            }
        }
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

/// The full run: 20,000 seeds for each policy, on every core.
#[test]
#[ignore = "the full run: cargo test --release -p hushall -- --ignored twenty_thousand"]
fn twenty_thousand_generated_worlds_hold() {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
    let failures: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| scope.spawn(move || run((0..20_000).filter(move |s| s % threads == t))))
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

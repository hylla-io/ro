//! Who belongs once the recovery code named another first computer.
//!
//! The generated worlds here start as the others do and then move, one to
//! four times: to another computer, or to a new code alone. Every move makes
//! a new code. Each computer
//! that is first keeps some devices and leaves others out. The liars are the
//! devices that stand and lie, keys from outside, and every computer that
//! was first before (a stolen one): it goes on admitting and removing with
//! any stamp, in its own time as the first and in the one of now. Thieves
//! hold every code that was replaced, and make a branch of their own with it,
//! which captures a copy that hears it first, until its person types the code
//! of now there. They name keys they do not hold as the next owner key too,
//! the person's code of now first of all, and put the person's own moves on a
//! branch of theirs: no code of the person's ever owns such a branch.

use super::*;
use crate::rng::Rng;
use crate::testkit::{key, owner, public};
use crate::{Clock, Exchanged, Learned, Member, Root};

const ROOT: &str = "root";
const KINDS: [&str; 4] = ["mac", "iphone", "ipad", "linux"];

fn code(n: usize) -> crate::RecordKey {
    match n {
        0 => owner(ROOT),
        n => key(&format!("code {n}")),
    }
}

/// A thief's branch: its root, the code that owns it, and what its first
/// computer wrote in it.
struct Branch {
    root: Root,
    code: crate::RecordKey,
    records: Vec<Record>,
}

struct World {
    /// The household after each honest move, the founding one first.
    roots: Vec<Root>,
    /// Branches made with a code that was replaced: valid ones, which only a
    /// copy that heard of the honest move refuses.
    stale: Vec<Branch>,
    /// Branches a thief writes for a key they do not hold, as they travel.
    forged: Vec<Value>,
    all: Vec<Record>,
    honest: Vec<Record>,
    expected: BTreeSet<DeviceId>,
    /// The honest devices that stand at the end, the first computer among
    /// them.
    honest_standing: BTreeSet<DeviceId>,
    /// Computers that were first and are not now, but for one kept since.
    firsts: Vec<String>,
}

impl World {
    /// The person's own moves, as they travel.
    fn moves_of_now(&self) -> Vec<Value> {
        let root = serde_json::to_value(self.roots.last().unwrap()).unwrap();
        root["moves"].as_array().unwrap().clone()
    }
}

fn world(seed: u64) -> World {
    let mut rng = Rng::new(seed);
    let k = Kit::new(ROOT);
    let honest: Vec<String> = (0..3 + rng.below(4)).map(|n| format!("h{n}")).collect();
    let liars: Vec<String> = (0..1 + rng.below(3)).map(|n| format!("l{n}")).collect();
    let outsiders: Vec<String> = (0..1 + rng.below(4)).map(|n| format!("o{n}")).collect();
    let stamp = |rng: &mut Rng| match rng.below(4) {
        0 => rng.below(50),
        1 => 10_000_000_000_000 + rng.below(1_000),
        _ => rng.below(90_000),
    };
    let mut roots = vec![k.root()];
    let mut codes = 0usize;
    let mut first = ROOT.to_owned();
    let mut firsts: Vec<String> = Vec::new();
    // What each first computer wrote in its time, honestly.
    let mut wrote: Vec<Record> = vec![k.founding(1)];
    let mut standing: BTreeSet<String> = BTreeSet::new();
    for name in honest.iter().chain(&liars) {
        wrote.push(k.admit(
            name,
            rng.pick(&KINDS).unwrap(),
            at(10 + rng.below(9_000), 0, ROOT),
        ));
        standing.insert(name.clone());
    }
    let mut wall = 10_000u64;
    let mut gone: BTreeSet<String> = BTreeSet::new();
    for _ in 0..1 + rng.below(4) {
        wall += 5_000;
        let now = roots.last().unwrap().clone();
        let computers: Vec<String> = honest
            .iter()
            .filter(|name| standing.contains(*name) && **name != first)
            .cloned()
            .collect();
        // Now and then the code is typed on a computer that was first before.
        let back: Vec<String> = firsts
            .iter()
            .filter(|name| **name != first)
            .cloned()
            .collect();
        let to = if rng.chance(250) && !back.is_empty() {
            rng.pick(&back).cloned()
        } else {
            rng.pick(&computers).filter(|_| rng.chance(800)).cloned()
        };
        // None: a new code alone.
        let to = to.unwrap_or_else(|| first.clone());
        let next = code(codes + 1);
        let root = now.move_to(&code(codes), &id(&to), &next).unwrap();
        codes += 1;
        roots.push(root.clone());
        if to == first {
            continue;
        }
        firsts.push(first.clone());
        // It keeps some of the devices it knows, by its person's click, and
        // says of the others that they are out.
        let mut kept = BTreeSet::new();
        wrote.push(k.admit_in(&root, &to, "mac", at(wall, 0, &to)));
        for (n, name) in standing.iter().filter(|name| **name != to).enumerate() {
            if rng.chance(700) {
                wrote.push(k.admit_in(
                    &root,
                    name,
                    rng.pick(&KINDS).unwrap(),
                    at(wall + 1, n as u32, &to),
                ));
                kept.insert(name.clone());
            } else {
                wrote.push(k.remove_in(&root, name, at(wall + 1, n as u32, &to)));
                gone.insert(name.clone());
            }
        }
        // The old one may be brought back later, but only by a new key; here
        // it is out, or was never mentioned at all.
        if rng.chance(500) {
            wrote.push(k.remove_in(&root, &first, at(wall + 2, 0, &to)));
        }
        standing = kept;
        first = to;
    }
    let last = roots.last().unwrap().clone();
    // One that is first again: what a thief wrote with it before is a lie.
    let again = firsts.contains(&first).then(|| first.clone());
    firsts.retain(|name| *name != first);
    let mut honest_records = wrote.clone();
    for name in honest.iter().chain([&first]) {
        for n in 0..rng.below(4) {
            let thing = Thing::new("room.agent", format!("{name}{n}")).unwrap();
            let field = match rng.below(3) {
                0 => (Key::Device(id(name), DeviceField::Name), json!(name)),
                1 => (Key::Other(format!("keys/{n}")).own(&id(name)), json!(n)),
                _ => (Key::Runner(thing).own(&id(name)), json!(id(name).as_str())),
            };
            honest_records.push(k.signed(
                field.0,
                field.1,
                at(20_000 + rng.below(1_000), n as u32, name),
            ));
        }
    }
    let library = Thing::new("library", "rooms").unwrap();
    honest_records.push(k.signed(
        Key::Runner(library.clone()),
        json!(id(&first).as_str()),
        at(60_000, 0, &first),
    ));
    // The liars: every one of them says whatever it likes.
    let everyone: Vec<String> = honest
        .iter()
        .chain(&liars)
        .chain(&outsiders)
        .cloned()
        .chain([ROOT.to_owned()])
        .collect();
    let mut liars_left: BTreeSet<String> = BTreeSet::new();
    let mut lies = Vec::new();
    let runs: Vec<&Root> = roots.iter().collect();
    let earlier: Vec<&Root> = roots.iter().filter(|r| r.run() != last.run()).collect();
    if let Some(me) = &again {
        for n in 0..6 + rng.below(20) {
            let target = rng.pick(&everyone).unwrap().clone();
            let when = at(stamp(&mut rng), n as u32, me);
            let time = *rng.pick(&earlier).unwrap();
            lies.push(if rng.chance(500) {
                k.admit_in(time, &target, rng.pick(&KINDS).unwrap(), when)
            } else {
                k.remove_in(time, &target, when)
            });
        }
    }
    for me in liars.iter().chain(&outsiders).chain(&firsts) {
        for n in 0..6 + rng.below(20) {
            let target = rng.pick(&everyone).unwrap().clone();
            let when = at(stamp(&mut rng), rng.below(4) as u32, me);
            let time = *rng.pick(&runs).unwrap();
            let kind = *rng.pick(&KINDS).unwrap();
            let pick = rng.below(9);
            // Naming itself gone in the words of a leave is one.
            if *me == target && pick == 2 {
                liars_left.insert(me.clone());
            }
            lies.push(match pick {
                0 => k.admit_in(time, &target, kind, when),
                1 => {
                    if target == *me && time.run().is_empty() {
                        liars_left.insert(me.clone());
                    }
                    k.remove_in(time, &target, when)
                }
                2 => k.remove(&target, when),
                3 => {
                    let forged =
                        k.admit_in(&last, &target, kind, at(when.wall_ms, n as u32, &first));
                    k.signed_as(me, forged.key, forged.value, forged.at)
                }
                4 => k.signed(Key::Runner(library.clone()), json!(id(me).as_str()), when),
                5 => k.signed(
                    Key::Device(id(&target), DeviceField::Label),
                    json!({"name": me}),
                    when,
                ),
                6 => k.signed(Key::Usual, json!([id(me).as_str()]), when),
                7 => k.signed(
                    Key::Other(format!("flood/{n}")).own(&id(me)),
                    json!("x".repeat(rng.below(200) as usize)),
                    when,
                ),
                _ => wrote[rng.below(wrote.len() as u64) as usize].clone(),
            });
        }
    }
    // Branches made with codes that were replaced; the code of now is its
    // person's, and nobody else has it.
    let mut stale = Vec::new();
    for (used, root) in roots[..codes].iter().enumerate() {
        let thief = rng.pick(&everyone).unwrap().clone();
        let own = |n: u64| key(&format!("thief's code {seed} {n}"));
        let mut branch = root.move_to(&code(used), &id(&thief), &own(0)).unwrap();
        let turns = rng.below(6);
        for n in 0..turns {
            let to = if n % 2 == 0 { "o0" } else { thief.as_str() };
            branch = branch.move_to(&own(n), &id(to), &own(n + 1)).unwrap();
        }
        let head = crate::testkit::name_of(branch.first()).unwrap();
        // The computer that is first in both, in one and the same time: what
        // it writes is true in both.
        let both = branch.run() == roots[codes].run();
        let records = everyone
            .iter()
            .filter(|_| !both)
            .enumerate()
            .map(|(n, name)| {
                let when = at(stamp(&mut rng), n as u32, &head);
                if *name == head || rng.chance(700) {
                    k.admit_in(&branch, name, "mac", when)
                } else {
                    k.remove_in(&branch, name, when)
                }
            })
            .collect();
        stale.push(Branch {
            root: branch,
            code: own(turns),
            records,
        });
        for wrong in [key("a stranger"), key(&thief), key(ROOT)] {
            assert!(root.move_to(&wrong, &id(&thief), &key("x")).is_err());
        }
    }
    let forged = forgeries(&mut rng, &roots, codes, &everyone);
    let mut expected: BTreeSet<DeviceId> = standing
        .iter()
        .filter(|name| !liars_left.contains(*name))
        .map(|name| id(name))
        .collect();
    expected.insert(id(&first));
    // An honest device a liar's words are about did not leave; a computer
    // that was first and lies may be kept by none, since each is out.
    let honest_standing = honest
        .iter()
        .chain([&first])
        .map(|name| id(name))
        .filter(|device| expected.contains(device))
        .collect();
    let mut all = honest_records.clone();
    all.extend(lies);
    rng.shuffle(&mut all);
    World {
        roots,
        stale,
        forged,
        all,
        honest: honest_records,
        expected,
        honest_standing,
        firsts,
    }
}

/// What a thief writes who holds every used code, and no more: a branch
/// whose next owner is a key they do not hold (the person's code of now half
/// the time), signed in its place with one they do; and the person's own later
/// moves put after a move of the thief's.
fn forgeries(rng: &mut Rng, roots: &[Root], codes: usize, everyone: &[String]) -> Vec<Value> {
    let mut forged = Vec::new();
    let honest = serde_json::to_value(roots.last().unwrap()).unwrap();
    for (used, root) in roots[..codes].iter().enumerate() {
        let thief = id(rng.pick(everyone).unwrap());
        let named = match rng.below(4) {
            0 => public(rng.pick(everyone).unwrap()),
            1 => public("a stranger"),
            _ => PublicKey::of(&code(codes)),
        };
        let holder = match rng.below(3) {
            0 => key("thief's own"),
            1 => code(used),
            _ => code(rng.below(codes as u64) as usize),
        };
        if PublicKey::of(&holder) != named {
            forged.push(root.forged(&code(used), &thief, named, &holder));
        }
        // The thief holds the next code too: the branch is theirs by right,
        // and the person's moves from there on are not.
        if used + 1 < codes {
            let next = code(used + 1);
            let theirs = root.move_to(&code(used), &thief, &next).unwrap();
            if theirs.first() != roots[used + 1].first() {
                let mut mixed = serde_json::to_value(theirs).unwrap();
                let rest = honest["moves"].as_array().unwrap()[used + 1..].to_vec();
                mixed["moves"].as_array_mut().unwrap().extend(rest);
                forged.push(mixed);
            }
        }
    }
    forged
}

fn data_of(household: &Household, writers: &BTreeSet<DeviceId>) -> Vec<Record> {
    household
        .records()
        .filter(|r| writers.contains(&r.at.by) && !r.key.membership())
        .cloned()
        .collect()
}

fn check(seed: u64) {
    let w = world(seed);
    let k = Kit::new(ROOT).with_guarded(&["library"]);
    let mut rng = Rng::new(seed ^ 0x0dde);
    let last = w.roots.last().unwrap();
    let me = crate::testkit::name_of(last.first()).unwrap();
    let copy = |root: &Root| Household::trusting(k.trust_in(&me, root));
    let mut whole = copy(last);
    whole.merge(w.all.clone());
    assert_eq!(standing(&whole), w.expected, "seed {seed}: whole");
    let mut honest_only = copy(last);
    honest_only.merge(w.honest.clone());
    let honest_data = data_of(&whole, &w.honest_standing);
    assert_eq!(
        honest_data,
        data_of(&honest_only, &w.honest_standing),
        "seed {seed}: data"
    );
    let library = Thing::new("library", "rooms").unwrap();
    assert_eq!(
        whole.assignment(&library).unwrap().runner,
        *last.first(),
        "seed {seed}"
    );
    for device in &w.honest_standing {
        assert_eq!(
            whole.device(device),
            honest_only.device(device),
            "seed {seed}"
        );
    }
    // One writer for each record kept, the first computer of now.
    for record in whole.records() {
        assert!(
            record.key.writable(&record.at.by, last.first()),
            "seed {seed}: {}",
            record.key
        );
        assert!(
            whole.is_member(&record.at.by) || whole.is_ledger(record),
            "seed {seed}"
        );
    }
    for name in &w.firsts {
        assert!(!whole.is_member(&id(name)), "seed {seed}: {name} is out");
    }
    // Every order of words and records, in pieces, with copies. A record of
    // the new first computer that comes before its move is refused, and
    // comes again: a device sends its word with every message, and who
    // belongs whole while the digests differ.
    for order in 0..3 {
        let mut held = copy(&w.roots[0]);
        let mut words: Vec<Root> = w.roots.clone();
        let mut records = w.all.clone();
        if order > 0 {
            rng.shuffle(&mut words);
            rng.shuffle(&mut records);
        }
        while !words.is_empty() || !records.is_empty() {
            let word = if rng.chance(400) { words.pop() } else { None };
            let take = (rng.below(30) as usize).min(records.len());
            let group: Vec<Record> = records.drain(..take).collect();
            match word {
                Some(word) => {
                    let (learned, _) = held.learn(&word, group);
                    assert!(
                        matches!(learned, Learned::Same | Learned::Newer | Learned::Older),
                        "seed {seed}: {learned:?}"
                    );
                }
                None => {
                    held.merge(group);
                }
            }
        }
        assert_eq!(
            held.trust().root.as_ref(),
            Some(last),
            "seed {seed}: order {order}"
        );
        held.merge(w.all.clone());
        assert_eq!(standing(&held), w.expected, "seed {seed}: order {order}");
        assert_eq!(
            held.ledger_digest(),
            whole.ledger_digest(),
            "seed {seed}: order {order}"
        );
        assert_eq!(
            data_of(&held, &w.honest_standing),
            honest_data,
            "seed {seed}: order {order}"
        );
        // Nothing the thieves say after it changes anything.
        let before = held.clone();
        for branch in &w.stale {
            let records = w.all.iter().chain(&branch.records).cloned();
            let (learned, merged) = held.learn(&branch.root, records);
            assert_eq!(learned, Learned::Fork, "seed {seed}");
            assert!(
                merged.kept.is_empty() && merged.dropped.is_empty(),
                "seed {seed}"
            );
        }
        for word in &w.roots {
            held.learn(word, []);
        }
        assert_eq!(held.trust().root, before.trust().root, "seed {seed}");
        assert_eq!(held, before, "seed {seed}");
        assert_eq!(standing(&held), w.expected, "seed {seed}");
        // A restart reads the word and the records kept, and is the same.
        let text = serde_json::to_string(held.trust().root.as_ref().unwrap()).unwrap();
        let mut again = copy(&serde_json::from_str(&text).unwrap());
        again.merge(held.records().cloned());
        assert_eq!(again, held, "seed {seed}: restart");
        assert_eq!(standing(&again), w.expected, "seed {seed}: restart");
        assert_eq!(again.gone(), held.gone(), "seed {seed}: restart");
    }
}

/// The two branches of every split, after its person typed a code on the
/// device that follows the other one: both ways, both sides are alike.
fn check_branches(seed: u64) {
    let w = world(seed);
    let k = Kit::new(ROOT).with_guarded(&["library"]);
    let last = w.roots.last().unwrap();
    // A device that is nobody in the records, so it holds none of its own.
    let copy = |root: &Root| Household::trusting(k.trust_in("someone", root));
    let honest_code = code(w.roots.len() - 1);
    // Nothing written for a key its writer does not hold reads as a branch,
    // so the person's code of now moves no device toward one.
    for forged in &w.forged {
        let read = serde_json::from_value::<Root>(forged.clone());
        assert!(read.is_err(), "seed {seed}: {read:?}");
    }
    for branch in &w.stale {
        let every = || w.all.iter().chain(&branch.records).cloned();
        let mut honest = copy(last);
        honest.merge(every());
        // It was away, and heard the thief first.
        let mut captured = copy(&w.roots[0]);
        assert_eq!(captured.learn(&branch.root, every()).0, Learned::Newer);
        for word in &w.roots[1..] {
            let learned = captured.learn(word, every()).0;
            assert!(
                matches!(learned, Learned::Fork | Learned::Older),
                "seed {seed}: {learned:?}"
            );
        }
        assert_eq!(captured.trust().root.as_ref(), Some(&branch.root));
        // One code owns one branch.
        assert_eq!(last.opens_with(&honest_code), Ok(()), "seed {seed}");
        assert!(branch.root.opens_with(&honest_code).is_err(), "seed {seed}");
        assert_eq!(branch.root.opens_with(&branch.code), Ok(()), "seed {seed}");
        assert!(last.opens_with(&branch.code).is_err(), "seed {seed}");
        let sides = [
            (last, honest.clone(), captured.clone()),
            (&branch.root, captured, honest),
        ];
        for (root, there, mut switched) in sides {
            switched.follow(root);
            switched.merge(every());
            assert_eq!(switched, there, "seed {seed}");
            assert_eq!(standing(&switched), standing(&there), "seed {seed}");
            assert_eq!(switched.ledger_digest(), there.ledger_digest());
            assert_eq!(switched.learn(root, []).0, Learned::Same, "seed {seed}");
        }
    }
}

#[test]
fn a_typed_code_brings_both_sides_of_a_split_together() {
    for seed in 0..300 {
        check_branches(seed);
    }
}

#[test]
fn three_hundred_moved_worlds_hold() {
    for seed in 0..300 {
        check(seed);
    }
}

/// The long run: `cargo test -p hushall --release -- --ignored`.
#[test]
#[ignore = "30,000 worlds: run in release with --ignored"]
fn thirty_thousand_moved_worlds_hold() {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for part in 0..threads as u64 {
            scope.spawn(move || {
                let mut seed = part;
                while seed < 30_000 {
                    check(seed);
                    check_branches(seed);
                    seed += threads as u64;
                }
            });
        }
    });
}

/// The worlds hold what they should: moves of each kind, computers that were
/// first and lie, codes that were replaced, and a computer that is first a
/// second time.
#[test]
fn the_moved_worlds_have_every_kind_of_liar() {
    let (mut moves, mut stale, mut long, mut firsts, mut again) = (0, 0, 0, 0, 0);
    let (mut named, mut mixed) = (0, 0);
    for seed in 0..300 {
        let w = world(seed);
        moves += w.roots.len() - 1;
        stale += w.stale.len();
        long += w
            .stale
            .iter()
            .filter(|branch| branch.root.moves() > w.roots.len() - 1)
            .count();
        firsts += w.firsts.len();
        let now = json!(w.roots.last().unwrap().owner());
        let whole = w.roots.len() - 1;
        for forged in &w.forged {
            let moves = forged["moves"].as_array().unwrap();
            if moves.last().unwrap()["owner"] != now {
                continue;
            }
            // The person's own last move, on another branch, or a new one.
            let taken = moves.last() == w.moves_of_now().last();
            mixed += usize::from(taken && moves.len() == whole);
            named += usize::from(!taken);
        }
        let mut seen: Vec<&DeviceId> = Vec::new();
        for root in &w.roots {
            if seen.last() != Some(&root.first()) {
                again += usize::from(seen.contains(&root.first()));
                seen.push(root.first());
            }
        }
    }
    assert!(
        moves > 300 && stale > 300 && long > 50 && firsts > 150,
        "{moves} {stale} {long} {firsts}"
    );
    assert!(again > 20, "{again} computers were first a second time");
    assert!(
        named > 100 && mixed > 50,
        "{named} name the code of now, {mixed} take its moves"
    );
}

struct At(u64);

impl Clock for At {
    fn wall_ms(&self) -> u64 {
        self.0
    }
    fn mono(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

fn member(me: &str, root: &Root, records: impl IntoIterator<Item = Record>) -> Member {
    let mut household = Household::trusting(kit().trust_in(me, root));
    household.merge(records);
    Member::new(id(me), household)
}

fn base() -> Vec<Record> {
    let k = kit();
    vec![
        k.founding(1),
        k.admit("my-laptop", "mac", at(2, 0, "my-mac")),
        k.admit("my-phone", "iphone", at(3, 0, "my-mac")),
        k.admit("puppet", "mac", at(4, 0, "my-mac")),
        by(
            "my-phone",
            Key::Device(id("my-phone"), DeviceField::Name),
            json!("Phone"),
            5,
        ),
        by("my-laptop", Key::Usual, json!([]), 6),
        by(
            "my-mac",
            Key::Device(id("my-phone"), DeviceField::Label),
            json!({"name": "x"}),
            7,
        ),
    ]
}

fn first(who: &str, clock: u64) -> (Member, Root, Exchanged) {
    let start = kit().root();
    let root = start
        .move_to(&owner("my-mac"), &id(who), &key("code 1"))
        .unwrap();
    let mut laptop = member(who, &start, base());
    let done = laptop
        .become_first(
            &At(clock),
            &root,
            "mac",
            &[(id("my-phone"), "iphone".into())],
            &[id("my-mac"), id("puppet")],
        )
        .unwrap();
    (laptop, root, done)
}

/// The computer that takes over keeps what its person kept, in one step, and
/// nothing of what the one before it wrote.
#[test]
fn the_new_first_computer_keeps_what_its_person_kept() {
    let (laptop, root, done) = first("my-laptop", 1_000);
    let household = laptop.household();
    assert_eq!(standing(household), ids(&["my-laptop", "my-phone"]));
    assert_eq!(done.root.as_ref(), Some(&root));
    assert!(done.refused.is_empty());
    let phone = household.device(&id("my-phone")).unwrap();
    assert_eq!(phone.name.as_deref(), Some("Phone"), "its own word stays");
    assert_eq!(phone.label, None, "the old first computer's word goes");
    assert!(household.is_removed(&id("my-mac")) && household.is_removed(&id("puppet")));
    // What is saved is what is kept: a restart after it is the same.
    let mut stored: BTreeMap<(Key, DeviceId), Record> = base()
        .into_iter()
        .map(|r| ((r.key.clone(), r.at.by.clone()), r))
        .collect();
    for slot in &done.dropped {
        stored.remove(slot);
    }
    for record in done.kept {
        stored.insert((record.key.clone(), record.at.by.clone()), record);
    }
    let again = member("my-laptop", &root, stored.into_values());
    assert_eq!(again.household(), household);
    // Only the computer the move names takes over.
    let mut phone = member("my-phone", &kit().root(), base());
    assert_eq!(
        phone.become_first(&At(1), &root, "iphone", &[], &[]),
        Err(Refused::NotYours)
    );
}

/// Every message carries who is first, so a device that hears it from
/// anyone moves over: from the old first computer too, once that one knows.
#[test]
fn the_word_goes_from_any_device_to_any_device() {
    let clock = At(10_000);
    let (mut laptop, root, _) = first("my-laptop", 9_000);
    let mut old = member("my-mac", &kit().root(), base());
    let mut phone = member("my-phone", &kit().root(), base());
    // The old first computer hears it, and says it to the phone.
    let offer = laptop.household().trust().root.clone();
    assert_eq!(offer.as_ref(), Some(&root));
    let ask = old.offer(&id("my-laptop")).unwrap();
    assert_eq!(
        laptop.answer(&clock, &id("my-mac"), &ask.body),
        Err(crate::ExchangeError::Removed)
    );
    let (learned, _) = {
        let mut household = old.household().clone();
        let out = household.learn(&root, []);
        old = Member::new(id("my-mac"), household);
        out
    };
    assert_eq!(learned, Learned::Newer);
    assert!(!old.household().is_first(&id("my-mac")));
    let ask = phone.offer(&id("my-mac")).unwrap();
    let (answer, _) = old.answer(&clock, &id("my-phone"), &ask.body).unwrap();
    let done = phone
        .take_answer(&clock, &id("my-mac"), &ask, &answer)
        .unwrap();
    assert_eq!(done.root.as_ref(), Some(&root));
    assert_eq!(phone.household().first(), Some(&id("my-laptop")));
    // Its own name waits, in storage too, until the laptop's word on who
    // belongs comes.
    let name = Key::Device(id("my-phone"), DeviceField::Name);
    assert!(
        !done.dropped.contains(&(name, id("my-phone"))),
        "{:?}",
        done.dropped
    );
    assert!(!phone.household().is_member(&id("my-phone")));
    let ask = phone.offer(&id("my-laptop")).unwrap();
    let (answer, _) = laptop.answer(&clock, &id("my-phone"), &ask.body).unwrap();
    phone
        .take_answer(&clock, &id("my-laptop"), &ask, &answer)
        .unwrap();
    assert_eq!(standing(phone.household()), ids(&["my-laptop", "my-phone"]));
    assert_eq!(
        phone.household().said_name(&id("my-phone")).as_deref(),
        Some("Phone")
    );
    // Another household, and another new code made with one old one, are
    // refused before anything is taken.
    let other = Kit::new("their-mac");
    let mut theirs = Member::new(id("my-mac"), other.household("my-mac"));
    let ask = phone.offer(&id("my-mac"));
    assert!(ask.is_err(), "it is out");
    let ask = phone.offer(&id("someone")).unwrap();
    assert_eq!(
        theirs.answer(&clock, &id("my-phone"), &ask.body),
        Err(crate::ExchangeError::Another)
    );
    let code_1 = kit()
        .root()
        .move_to(&owner("my-mac"), &id("my-laptop"), &key("code 1"))
        .unwrap();
    let code_2 = kit()
        .root()
        .move_to(&owner("my-mac"), &id("thief"), &key("code 2"))
        .unwrap();
    let mut keeps = member("my-phone", &code_1, []);
    let thief = member("thief", &code_2, []);
    let ask = thief.offer(&id("my-phone")).unwrap();
    assert_eq!(
        keeps.answer(&clock, &id("thief"), &ask.body),
        Err(crate::ExchangeError::Fork(Box::new(code_2)))
    );
    assert_eq!(keeps.household().first(), Some(&id("my-laptop")));
}

/// A computer that is first a second time starts afresh: what it wrote the
/// first time, or what a thief wrote with it in between, counts for nothing.
#[test]
fn a_computer_that_is_first_again_starts_afresh() {
    let k = kit();
    let start = k.root();
    let away = start
        .move_to(&owner("my-mac"), &id("my-laptop"), &key("code 1"))
        .unwrap();
    let back = away
        .move_to(&key("code 1"), &id("my-mac"), &key("code 2"))
        .unwrap();
    let mut mac = member("my-mac", &back, base());
    assert_eq!(standing(mac.household()), ids(&["my-mac"]));
    let stolen = [
        k.admit("puppet", "mac", at(99, 0, "my-mac")),
        k.remove("my-phone", at(99, 1, "my-mac")),
        k.admit_in(&away, "puppet", "mac", at(99, 2, "my-mac")),
    ];
    let done = mac
        .become_first(
            &At(100),
            &back,
            "mac",
            &[(id("my-phone"), "iphone".into())],
            &[],
        )
        .unwrap();
    assert!(done.refused.is_empty());
    let mut household = mac.household().clone();
    let merged = household.merge(stolen);
    assert!(
        merged
            .refused
            .iter()
            .all(|(_, why)| *why == Refused::OtherTime),
        "{merged:?}"
    );
    assert_eq!(merged.refused.len(), 3);
    assert_eq!(standing(&household), ids(&["my-mac", "my-phone"]));
    // Edits it makes from now on name its time by themselves.
    let mut hlc = Hlc::default();
    let me = id("my-mac");
    let added = household
        .write(
            &me,
            &mut hlc,
            200,
            Key::Device(id("my-pad"), DeviceField::Joined),
            json!({"kind": "ipad"}),
        )
        .unwrap();
    assert_eq!(added.value["run"], json!(back.run()));
    household
        .write(
            &me,
            &mut hlc,
            201,
            Key::Device(id("my-pad"), DeviceField::Removed),
            json!(true),
        )
        .unwrap();
    assert_eq!(standing(&household), ids(&["my-mac", "my-phone"]));
    assert_eq!(household.gone().len(), 1);
}

/// A new code alone changes nothing about who belongs.
#[test]
fn a_new_code_leaves_every_device_where_it_is() {
    let start = kit().root();
    let mut household = Household::trusting(kit().trust_in("my-mac", &start));
    household.merge(base());
    let before = household.clone();
    let root = start
        .move_to(&owner("my-mac"), &id("my-mac"), &key("code 1"))
        .unwrap();
    let (learned, merged) = household.learn(&root, []);
    assert_eq!(learned, Learned::Newer);
    assert!(merged.kept.is_empty() && merged.dropped.is_empty());
    assert_eq!(household, before);
    assert_eq!(standing(&household), standing(&before));
}

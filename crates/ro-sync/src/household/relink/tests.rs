//! The bound on the search for the first computer, against anything a stolen
//! first computer can write and any time its computers take.

use std::cell::{Cell, RefCell};

use hushall::testkit::{at, id, Kit};
use hushall::{DeviceField, Key, Record};
use serde_json::json;

use super::*;

const WEEK: i64 = super::super::known::NEW_FOR_SECS;

/// Small, and the same on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % sides
    }
}

/// Milliseconds since this device began.
struct Ticking(Cell<u64>);

impl Clock for Ticking {
    fn wall_ms(&self) -> u64 {
        1_800_000_000_000 + self.0.get()
    }
    fn mono(&self) -> Duration {
        Duration::from_millis(self.0.get())
    }
}

/// A device that looks, and what it keeps on its disk.
struct Device {
    places: String,
    rings: Cell<Rings>,
    clock: Ticking,
    /// Complete looks since each address of each computer was asked, or since
    /// that one got a place.
    waits: BTreeMap<(String, String), usize>,
}

impl Device {
    fn new() -> Self {
        Self {
            places: "{}".into(),
            rings: Cell::default(),
            clock: Ticking(Cell::new(0)),
            waits: BTreeMap::new(),
        }
    }

    fn places(&self) -> Places {
        serde_json::from_str(&self.places).unwrap()
    }

    /// Keeps the table `next`: every place of before is in it, as it was, and
    /// new ones come after all of those.
    fn keep(&mut self, next: &Places) {
        let before = self.places();
        let last = before.0.values().filter_map(|place| place.turn).max();
        for (id, place) in &before.0 {
            let now = next.0.get(id).expect("a place went");
            assert_eq!((now.since, now.turn), (place.since, place.turn));
        }
        for (id, place) in &next.0 {
            if !before.0.contains_key(id) {
                assert!(place.turn > last, "a new place goes to the end");
                for at in place.addresses() {
                    self.waits.insert((id.clone(), at), 0);
                }
            }
        }
        assert!(next.0.len() <= MAX_PLACES);
        self.places = serde_json::to_string(next).unwrap();
    }

    /// One look, all of it from the disk. A question to an address takes
    /// `takes` milliseconds. `cut`: ro closes after so many questions.
    /// Whether the look ran to its end.
    fn look(&mut self, cut: Option<usize>, takes: &mut dyn FnMut(&str) -> u64) -> bool {
        let places = self.places();
        let rings = &self.rings;
        let mut turns = Turns::new(rings.get(), |now| rings.set(now));
        let mut search = Search::new(&places, None, &mut turns, For::Look, &self.clock);
        let mut whole = false;
        let mut asked = BTreeSet::new();
        while cut != Some(asked.len()) {
            let Some(address) = search.next(&self.clock) else {
                whole = true;
                break;
            };
            let now = &self.clock.0;
            now.set(now.get() + takes(&address));
            assert!(asked.insert(address), "one address is asked once in a look");
        }
        for ((_, at), waits) in &mut self.waits {
            if asked.contains(at) {
                *waits = 0;
            }
        }
        if whole {
            for ((id, at), waits) in &mut self.waits {
                // Those asked in this look start at one, as the next look is
                // the first they wait for.
                *waits += 1;
                assert!(*waits <= LOOKS_AT_MOST, "{id} at {at} waits {waits}");
            }
        }
        whole
    }
}

/// The honest computers, and every way to write where each listens.
const HONEST: [(&str, [&str; 6]); 2] = [
    (
        "my-laptop",
        [
            "100.64.0.2",
            "fd7a:115c:a1e0::2",
            "my-laptop.example.ts.net",
            "::ffff:100.64.0.2",
            "MY-Laptop.example.ts.net.",
            "fd7a:115c:a1e0:0:0:0:0:2",
        ],
    ),
    (
        "my-studio",
        [
            "100.64.0.3",
            "fd7a:115c:a1e0::3",
            "my-studio.example.ts.net",
            "::ffff:100.64.0.3",
            "my-studio.EXAMPLE.ts.net",
            "fd7a:115c:a1e0::0003",
        ],
    ),
];

/// Where a planted computer says it listens: addresses of its own that never
/// answer, and those of the honest ones, in any number and order.
fn anywhere(dice: &mut Dice) -> Vec<String> {
    (0..=dice.roll(4))
        .map(|_| match dice.roll(3) {
            0 => format!("100.99.{}.{}", dice.roll(8), dice.roll(256)),
            _ => HONEST[dice.roll(2) as usize].1[dice.roll(6) as usize].to_owned(),
        })
        .collect()
}

/// What a thief at my-mac writes in one go: anything it or a computer it
/// planted can sign, at any stamp.
fn wave(kit: &Kit, dice: &mut Dice, names: &mut Vec<String>, honest: &[&str]) -> Vec<Record> {
    let mut records = Vec::new();
    let many = [0, 1, 8, 24, 24, 120][dice.roll(6) as usize];
    for _ in 0..many {
        let name = format!("planted-{}", names.len());
        let key = Key::Device(id(&name), DeviceField::Listen);
        records.push(kit.admit(&name, "mac", at(dice.roll(5_000), 0, "my-mac")));
        records.push(kit.signed(key, json!(anywhere(dice)), at(dice.roll(5_000), 1, &name)));
        names.push(name);
    }
    for _ in 0..dice.roll(30) {
        let Some(name) = names.get(dice.roll(names.len().max(1) as u64) as usize) else {
            break;
        };
        records.push(match dice.roll(3) {
            0 => kit.leave(name, dice.roll(5_000)),
            1 => kit.remove(name, at(dice.roll(5_000), 2, "my-mac")),
            _ => kit.admit(name, "mac", at(dice.roll(9_000), 3, "my-mac")),
        });
    }
    for name in honest {
        match dice.roll(12) {
            0 => records.push(kit.remove(name, at(dice.roll(9_000), 4, "my-mac"))),
            1 => records.push(kit.admit(name, "mac", at(dice.roll(9_000), 5, "my-mac"))),
            _ => {}
        }
    }
    for at in (1..records.len()).rev() {
        records.swap(at, dice.roll(at as u64 + 1) as usize);
    }
    records
}

/// Whatever a stolen first computer writes, a place my-mini has stays as it
/// is, and every computer with one is asked within the bound: also when my-mini
/// starts anew at any point, and reads the records in a copy of any age. An
/// honest computer that is reached at one of its addresses alone is heard
/// within the bound: its own limit never refuses my-mini, whatever addresses
/// the planted ones give.
fn attacked_worlds(worlds: u64) {
    let kit = Kit::new("my-mac");
    let own = id("my-mini");
    let honest = HONEST.map(|(name, _)| name);
    for world in 0..worlds {
        let mut dice = Dice(world);
        // The one address each is reached at in this world.
        let live = HONEST.map(|(_, at)| at[dice.roll(3) as usize]);
        let limits: [RefCell<AskLimit>; 2] = Default::default();
        let unheard = [Cell::new(0), Cell::new(0)];
        let mut names = Vec::new();
        let mut device = Device::new();
        let mut start = vec![
            kit.founding(1),
            kit.admit("my-mini", "mac", at(2, 0, "my-mac")),
        ];
        for (name, listens) in HONEST {
            start.push(kit.admit(name, "mac", at(3, 0, "my-mac")));
            let key = Key::Device(id(name), DeviceField::Listen);
            start.push(kit.signed(key, json!(listens[..3]), at(4, 0, name)));
        }
        let mut household = kit.with("my-mini", start.clone());
        let mut tenure = Tenure::default();
        // My-mini learned where the honest ones are before the thief came.
        device.keep(&Places::default().updated(&household, &own, 1_800_000_000));
        for _ in 0..150 {
            household.merge(wave(&kit, &mut dice, &mut names, &honest));
            if dice.roll(20) == 0 {
                // It answers from a copy that lacks what it had said.
                household = kit.with("my-mini", start.clone());
            }
            let now = clock_secs(&device.clock);
            let from_first = dice.roll(2) == 0;
            let next = device
                .places()
                .noted(&household, &own, now, &mut tenure, from_first);
            device.keep(&next);
            for name in honest {
                assert!(next.0.contains_key(id(name).as_str()), "world {world}");
            }
            let cut = (dice.roll(4) == 0).then(|| dice.roll(12) as usize);
            let slow = dice.roll(3);
            let clock = Cell::new(device.clock.0.get());
            let whole = device.look(cut, &mut |address| {
                for ((limit, live), unheard) in limits.iter().zip(live).zip(&unheard) {
                    if address == live {
                        let now = 1_800_000_000 + clock.get() as i64 / 1_000;
                        assert!(limit.borrow_mut().admit("my-mini", now), "world {world}");
                        unheard.set(0);
                    }
                }
                let takes = match slow {
                    0 => dice.roll(10_001),
                    _ => 10_000,
                };
                clock.set(clock.get() + takes);
                takes
            });
            if whole {
                for unheard in &unheard {
                    unheard.set(unheard.get() + 1);
                    assert!(unheard.get() <= LOOKS_AT_MOST, "world {world}: not heard");
                }
            }
            // The next look, or a day later.
            let wait = [600_000, 86_400_000][usize::from(dice.roll(40) == 0)];
            device.clock.0.set(device.clock.0.get() + wait);
        }
        assert_eq!(tenure, Tenure::default(), "nobody moved the group");
    }
}

#[test]
fn nothing_a_first_computer_writes_hides_a_computer() {
    attacked_worlds(3);
}

#[test]
#[ignore = "long: run with --release -- --ignored"]
fn nothing_a_first_computer_writes_hides_a_computer_in_many_worlds() {
    attacked_worlds(300);
}

/// The same bound with the table alone, in many worlds: what a thief can do to
/// it is to add places, at any time and at any age, until it is full.
fn ring_worlds(worlds: u64) {
    for world in 0..worlds {
        let mut dice = Dice(world);
        let mut device = Device::new();
        let mut added = 0;
        // Some knew every planted one for long, some learn them as they go.
        let ages = [0, WEEK, 2 * WEEK][dice.roll(3) as usize];
        let batch = [1, 6, 24, 511][dice.roll(4) as usize];
        // The computer sleeps in the middle of every question.
        let sleeps = world % 4 == 1;
        for _ in 0..(LOOKS_AT_MOST * 2 + 20) {
            let mut places = device.places();
            for _ in 0..dice.roll(batch + 1) {
                let now = clock_secs(&device.clock);
                let mut listen = vec![format!("100.98.{}.{}", added / 250, added % 250)];
                if dice.roll(3) == 0 {
                    listen = anywhere(&mut dice);
                }
                let place = Place {
                    listen,
                    since: Some(now - ages),
                    ..Place::default()
                };
                let was_first = dice.roll(3) == 0;
                places.add(id(&format!("ring-{added}")).to_string(), place, was_first);
                // A table that is full takes none, so few names are enough.
                added = (added + 1) % 2_000;
            }
            device.keep(&places);
            let cut = (dice.roll(6) == 0).then(|| dice.roll(14) as usize);
            let jumps = dice.roll(10) == 0;
            device.look(cut, &mut |_| {
                if sleeps || (jumps && dice.roll(5) == 0) {
                    return 3_600_000;
                }
                [10_000, 10_000, 10_000, 8_000, 2_000, 0][dice.roll(6) as usize]
            });
            device.clock.0.set(device.clock.0.get() + 600_000);
        }
    }
}

#[test]
fn every_place_is_asked_within_the_bound() {
    ring_worlds(20);
}

#[test]
#[ignore = "long: run with --release -- --ignored"]
fn every_place_is_asked_within_the_bound_in_many_worlds() {
    ring_worlds(1_000);
}

/// A phone that is open for one question at a time, each to a computer that
/// never answers, still gets round: a look that was cut short among the
/// computers known for long leaves the next one to begin with the ring.
#[test]
fn a_look_that_is_always_cut_short_still_gets_round() {
    let mut device = Device::new();
    let mut places = Places::default();
    for n in 0..MAX_PLACES {
        let place = Place {
            since: Some(if n + 1 == MAX_PLACES {
                1_800_000_000
            } else {
                5
            }),
            listen: vec![format!("100.98.{}.{}", n / 250, n % 250)],
            ..Place::default()
        };
        places.add(id(&format!("ring-{n}")).to_string(), place, true);
    }
    device.keep(&places);
    let newest = format!(
        "100.98.{}.{}",
        (MAX_PLACES - 1) / 250,
        (MAX_PLACES - 1) % 250
    );
    let mut met = false;
    let mut looks = 0;
    while !met {
        looks += 1;
        assert!(looks <= MAX_PLACES + 1, "never asked");
        device.look(Some(1), &mut |address| {
            met |= address == newest;
            8_000
        });
    }
}

/// The search for a typed code goes on where it stopped, and takes no turn of
/// a look.
#[test]
fn a_search_for_a_code_has_a_ring_of_its_own() {
    let mut places = Places::default();
    for n in 0..100 {
        let place = Place {
            listen: vec![format!("100.98.0.{n}")],
            since: Some(1_800_000_000),
            ..Place::default()
        };
        places.add(id(&format!("ring-{n}")).to_string(), place, false);
    }
    let clock = Ticking(Cell::new(0));
    let mut turns = Turns::default();
    let mut ask = |which| {
        let mut search = Search::new(&places, None, &mut turns, which, &clock);
        std::iter::from_fn(|| search.next(&clock)).collect::<Vec<_>>()
    };
    let ring = |from: usize| -> Vec<String> {
        (from..from + RING_AT_MOST)
            .map(|n| format!("100.98.0.{n}"))
            .collect()
    };
    assert_eq!(ask(For::Code), ring(0));
    assert_eq!(ask(For::Look), ring(0));
    assert_eq!(ask(For::Code), ring(24));
    assert_eq!(ask(For::Look), ring(24));
}

/// A table from before there was a ring gets its turns in the order this
/// device learned the places, and the search needs no other table.
#[test]
fn a_table_from_before_gets_its_turns() {
    let text = json!({
        id("late").to_string(): {"listen": ["100.64.0.3"], "since": 9},
        id("early").to_string(): {"listen": ["100.64.0.2"], "since": 5},
        id("first").to_string(): {"listen": ["100.64.0.1"]},
    });
    let places: Places = serde_json::from_value(text).unwrap();
    let places = places.numbered();
    let turn = |name: &str| places.0[id(name).as_str()].turn;
    assert_eq!(["first", "early", "late"].map(turn), [1, 2, 3].map(Some));
    assert_eq!(places.clone().numbered(), places);
}

/// A table that is full of planted computers takes no more of them, and still
/// has room for one the owner's code made first.
#[test]
fn a_full_table_has_room_for_a_first_computer() {
    let mut places = Places::default();
    for n in 0..600 {
        places.add(format!("{n:03}"), Place::default(), false);
    }
    assert_eq!(places.0.len(), MAX_PLACES - FOR_FIRSTS);
    places.add("one the code named".into(), Place::default(), true);
    assert!(places.0.contains_key("one the code named"));
    for n in 0..600 {
        places.add(format!("first {n:03}"), Place::default(), true);
    }
    assert_eq!(places.0.len(), MAX_PLACES);
    assert!(places.0.contains_key("000"));
}

/// Each address is written the one way, so no spelling of it is asked twice;
/// at most one of each kind is asked, and none off the tailnet is kept.
#[test]
fn an_address_is_one_however_it_is_written() {
    for (text, expected) in [
        ("100.64.0.2", Some("100.64.0.2")),
        ("::ffff:100.64.0.2", Some("100.64.0.2")),
        ("FD7A:115C:A1E0:0::2", Some("fd7a:115c:a1e0::2")),
        ("My-Mac.Example.ts.net.", Some("my-mac.example.ts.net")),
        ("192.168.1.2", None),
        ("my-mac.example.com", None),
        ("", None),
    ] {
        let read = read_place(text).map(|at| at.to_string());
        assert_eq!(read.as_deref(), expected, "{text}");
    }
    let place = Place {
        listen: HONEST[0].1.map(str::to_owned).to_vec(),
        ..Place::default()
    };
    assert_eq!(place.addresses(), HONEST[0].1[..ASKED_AT_MOST]);
}

/// One computer gets at most this many questions in a look, whatever anybody
/// writes, and its limit lets ten looks a minute through.
#[test]
fn a_limit_holds_the_questions_of_ten_looks() {
    assert_eq!(ASKS_A_LOOK, 11);
    let mut limit = AskLimit::default();
    for n in 0..10 * ASKS_A_LOOK {
        assert!(limit.admit("my-mini", 5), "{n}");
    }
    assert!(!limit.admit("my-mini", 5));
}

/// The first computer is asked for a link at each address of its place and
/// where the news came from, each once; again after newer news; never when the
/// last exchange with it was good; and no more once it answered.
#[test]
fn the_first_computer_is_met_once_at_each_address() {
    let clock = Ticking(Cell::new(0));
    let (laptop, studio) = (id("my-laptop"), id("my-studio"));
    let place = Place {
        listen: vec!["100.64.0.2".into(), "my-laptop.example.ts.net".into()],
        ..Place::default()
    };
    let mut turns = Turns::default();
    let places = Places::default();
    let called = Some(studio.as_str());
    let mut search = Search::new(&places, called, &mut turns, For::Look, &clock);
    let meets = |search: &mut Search<'_, '_>| {
        std::iter::from_fn(|| search.meet(&laptop, &place)).collect::<Vec<_>>()
    };
    assert_eq!(search.meet(&studio, &place), None, "called just now");
    assert_eq!(meets(&mut search), place.listen);
    search.brought_news("100.64.0.9");
    let mut all = place.listen.clone();
    all.push("100.64.0.9".into());
    assert_eq!(meets(&mut search), all);
    search.brought_news("100.64.0.2");
    assert_eq!(meets(&mut search), place.listen, "one address once");
    search.brought_news("100.64.0.9");
    search.met_first(&laptop, None);
    assert_eq!(meets(&mut search), [""; 0]);
    assert_eq!(search.next(&clock), None, "over");
}

/// A look that is cut short among the addresses of one place goes on there with
/// the others, also when ro starts anew: none waits another round.
#[test]
fn a_look_cut_short_within_a_place_goes_on_with_its_other_addresses() {
    let clock = Ticking(Cell::new(0));
    let mut places = Places::default();
    for (name, listens) in HONEST {
        let place = Place {
            listen: listens[..3].iter().map(|at| (*at).to_owned()).collect(),
            since: Some(1_800_000_000),
            ..Place::default()
        };
        places.add(id(name).to_string(), place, false);
    }
    let mut kept = String::from("{}");
    let mut asked = Vec::new();
    for _ in 0..7 {
        let rings: Rings = serde_json::from_str(&kept).unwrap();
        let mut turns = Turns::new(rings, |now| kept = serde_json::to_string(&now).unwrap());
        let mut search = Search::new(&places, None, &mut turns, For::Look, &clock);
        asked.extend(search.next(&clock));
    }
    let mut expected = [&HONEST[0].1[..3], &HONEST[1].1[..3]].concat();
    expected.push(HONEST[0].1[0]);
    assert_eq!(asked, expected);
}

/// The moves name the first computer, so it takes a place, also one of those
/// kept free, when no admission of it came yet.
#[test]
fn the_first_computer_of_now_takes_a_place_with_no_admission() {
    let kit = Kit::new("my-mac");
    let mut places = Places::default();
    for n in 0..MAX_PLACES {
        places.add(format!("{n:03}"), Place::default(), false);
    }
    let full = places.0.len();
    let root = kit.root();
    let (owner, next) = (
        hushall::testkit::owner("my-mac"),
        hushall::testkit::key("next"),
    );
    let root = root.move_to(&owner, &id("my-laptop"), &next).unwrap();
    let mut household = kit.household("my-mini");
    let key = Key::Device(id("my-laptop"), DeviceField::Listen);
    let listens = kit.signed(key, json!(["100.64.0.2"]), at(4, 0, "my-laptop"));
    household.learn(&root, [listens]);
    let places = places.updated(&household, &id("my-mini"), 5);
    assert_eq!(places.0.len(), full + 1);
    assert_eq!(places.0[id("my-laptop").as_str()].listen, ["100.64.0.2"]);
}

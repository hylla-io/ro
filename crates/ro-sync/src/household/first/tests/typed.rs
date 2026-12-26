//! Typing the code of now on a device in a thief's branch, with a clock that
//! moves: one search reaches a few places of a full table and no more, so what
//! typing takes out of the table counts.

use super::buried::Ticking;
use super::passed_on::branches;
use super::search::{fill, first_of};
use super::*;
use crate::household::relink::HeldRings;

/// Seconds a question to a computer that never answers takes.
const SILENT_MS: u64 = 8_000;
/// How often a device looks, in milliseconds.
const EVERY_MS: u64 = 600_000;

/// One table my-mini and the phone have when their person types.
#[derive(Clone, Copy, Debug)]
struct Table {
    /// The thief's branch names my-studio as first once.
    names_studio: bool,
    /// Days since when my-studio is known, and the planted computers.
    studio: i64,
    planted: i64,
    /// All places are taken: the thief's branch named 62 of its own computers
    /// as first too.
    full: bool,
}

/// My-mac is stolen. Its person moved the group to my-laptop, and only
/// my-studio heard of it. My-mini and the phone are in the thief's branch, know
/// the person's moves from an answer, and have no place of my-laptop.
fn captured(table: Table) -> (Group, String) {
    let mut group = group_of_four();
    let (laptop, mini, studio) = (group.laptop.id(), group.mini.id(), group.studio().id());
    let phone = group.phone.kept.own_id().unwrap();
    let code = group.code();
    let founding = group.mini.sidecar.household_root().unwrap().unwrap();
    let named: Vec<String> = (0..62).map(|n| format!("named-{n}")).collect();

    let sidecar = &group.mini.sidecar;
    fill(&group.mini, NOW - table.planted * DAY, &[&laptop]);
    let mut places = Places::read(sidecar);
    // The planted ones were there first, so they have their turn before it.
    let (mut turns, before_studio) = (1.., places.0.len() as u64);
    for (id, place) in &mut places.0 {
        place.turn = turns.next().filter(|_| *id != studio.as_str());
    }
    let place = places.0.get_mut(studio.as_str()).unwrap();
    place.since = Some(NOW - table.studio * DAY);
    place.turn = Some(before_studio + 1);
    let mut more = |name: &str, n: usize| {
        let at = format!("100.71.0.{n}");
        let mut place = Place::signed(&founding, name, &[&at], NOW);
        place.turn = Some(before_studio + 2 + n as u64);
        let id = hushall::testkit::id(name).to_string();
        places.0.insert(id, place);
    };
    if table.full {
        for n in 0..3 {
            more(&format!("one more {n}"), 100 + n);
        }
        for (n, name) in named.iter().enumerate() {
            more(name, n);
        }
        assert_eq!(places.0.len(), relink::MAX_PLACES);
    } else {
        // One of the places kept free is taken.
        more("one more", 100);
    }
    let text = serde_json::to_string(&places).unwrap();
    sidecar.set_places(&text).unwrap();
    sidecar.run_sql(&format!(
        "DELETE FROM household WHERE key LIKE 'device/{laptop}/%'"
    ));

    group.move_to_laptop(&code, &[&mini, &studio, &phone]);
    let current = group.laptop.written.borrow().clone();
    group.asleep.borrow_mut().insert(MAC);
    group.look(group.studio());
    group.round_of(group.studio());
    assert_eq!(first_of(group.studio()), laptop);

    group.asleep.borrow_mut().clear();
    let mut once = Vec::new();
    if table.full {
        once.extend(named.iter().map(|name| hushall::testkit::id(name)));
    }
    once.push(if table.names_studio {
        studio
    } else {
        mini.clone()
    });
    branches(&group, &group.mac, &code, &once, [&mini, &phone]);
    group.asleep.borrow_mut().extend([STUDIO, LAPTOP]);
    group.round_of(&group.mini);
    assert_eq!(first_of(&group.mini), group.mac.id(), "{table:?}");
    let theirs = sidecar_root(&group.mini);
    let mine = sidecar_root(&group.laptop);
    assert!(theirs.moves() > 1, "{table:?}: in the thief's branch");
    branch::note(&group.mini.sidecar, &mine).unwrap();

    let kept = &mut group.phone.kept;
    kept.places = Places::read(&group.mini.sidecar);
    kept.records
        .retain(|record| !record.to_string().contains(laptop.as_str()));
    kept.root = Some(theirs.clone());
    kept.rivals.note(&theirs, &mine);
    assert!(!kept.places.0.contains_key(laptop.as_str()));

    let mut asleep = group.asleep.borrow_mut();
    asleep.clear();
    asleep.insert(MAC);
    drop(asleep);
    (group, current)
}

fn sidecar_root(computer: &Computer) -> Root {
    computer.sidecar.household_root().unwrap().unwrap()
}

/// The answer of `group`, which takes its time when nobody is there.
fn ask(group: &Group, clock: &Ticking, at: &str, body: &[u8]) -> Result<Vec<u8>, SyncError> {
    if group.at(at).is_none() {
        clock.0.set(clock.0.get() + SILENT_MS);
    }
    group.ask(at, body)
}

/// The verifier's table: 446 silent places, and the person types the code at
/// once. Only my-studio can say where my-laptop is, and the search of that
/// moment does not reach it. Each device links within the bound of the ring all
/// the same: typing takes away no place that nobody needs.
#[test]
fn a_code_typed_at_once_leaves_the_way_to_the_first_computer() {
    let rows = [
        (false, 1, 30),
        (true, 1, 30),
        (true, 20, 30),
        (true, 20, 10),
    ];
    for (names_studio, studio, planted) in rows {
        links_after_typing(Table {
            names_studio,
            studio,
            planted,
            full: false,
        });
    }
}

/// The same with every place of the table taken: my-laptop gets one, and
/// my-studio keeps its own.
#[test]
fn a_code_typed_at_a_full_table_gives_the_first_computer_a_place() {
    for studio in [1, 20] {
        links_after_typing(Table {
            names_studio: true,
            studio,
            planted: 30,
            full: true,
        });
    }
}

fn links_after_typing(table: Table) {
    let (group, current) = captured(table);
    let (laptop, studio) = (group.laptop.id(), group.studio().id());

    let clock = Ticking(Cell::new(NOW_MS + 60_000));
    let send = &mut |at: &str, body: &[u8]| ask(&group, &clock, at, body);
    let sidecar = &group.mini.sidecar;
    let held = HeldRings::default();
    let turns = &mut Turns::of(sidecar, &held);
    let chosen = branch::choose(sidecar, &current, turns, &clock, send).unwrap();
    assert_eq!(chosen, Chosen::Switched, "{table:?}");
    let looks = (1..=relink::LOOKS_AT_MOST).find(|_| {
        clock.0.set(clock.0.get() + EVERY_MS);
        let turns = &mut Turns::of(sidecar, &held);
        relink::look(sidecar, turns, &clock, send).unwrap()
    });
    assert!(looks.is_some(), "{table:?}: my-mini");
    let links = sidecar.kept_links().unwrap();
    assert_eq!(links[0].member.as_deref(), Some(laptop.as_str()));
    let places = Places::read(sidecar);
    assert_eq!(places.0[laptop.as_str()].listen, [LAPTOP], "{table:?}");
    assert!(places.0.contains_key(studio.as_str()), "{table:?}");

    let clock = Ticking(Cell::new(NOW_MS + 60_000));
    let send = &mut |at: &str, body: &[u8]| ask(&group, &clock, at, body);
    let mut kept = group.phone.kept.clone();
    let turns = &mut Turns::default();
    let chosen = phone::choose(&mut kept, &current, turns, &clock, send);
    assert_eq!(chosen, Chosen::Switched, "{table:?}: the phone");
    let link = (1..=relink::LOOKS_AT_MOST).find_map(|_| {
        clock.0.set(clock.0.get() + EVERY_MS);
        phone::look(&mut kept, turns, false, &clock, send, &mut |_| ())
    });
    let link = link.unwrap_or_else(|| panic!("{table:?}: the phone"));
    assert_eq!(link.ips[0].to_string(), LAPTOP, "{table:?}");
    assert_eq!(kept.places.0[laptop.as_str()].listen, [LAPTOP], "{table:?}");
    assert!(kept.places.0.contains_key(studio.as_str()), "{table:?}");
}

/// My-mini and the phone know that my-laptop is first and have no link to it.
/// Typing the code of now again does not end at "nothing to do": it says that
/// the device looks, so the caller has it look at once. Once linked, there is
/// nothing to do.
#[test]
fn a_code_typed_again_while_a_device_looks_has_it_look_again() {
    let table = Table {
        names_studio: true,
        studio: 1,
        planted: 30,
        full: false,
    };
    let (mut group, current) = captured(table);
    group.asleep.borrow_mut().extend([STUDIO, LAPTOP]);
    let mut phone = group.phone.clone();
    let choose = |group: &Group, phone: &mut Phone| {
        let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
        let turns = &mut Turns::default();
        let on_phone = phone::choose(&mut phone.kept, &current, turns, &group.clock, send);
        (group.choose(&group.mini, &current), on_phone)
    };
    let switched = (Chosen::Switched, Chosen::Switched);
    assert_eq!(choose(&group, &mut phone), switched);
    let looks = (Chosen::Looking, Chosen::Looking);
    for _ in 0..2 {
        let places = Places::read(&group.mini.sidecar);
        let on_phone = phone.kept.places.clone();
        assert_eq!(choose(&group, &mut phone), looks);
        // Typed often, it costs no place.
        assert_eq!(Places::read(&group.mini.sidecar), places);
        assert_eq!(phone.kept.places, on_phone);
    }

    group.asleep.borrow_mut().clear();
    group.asleep.borrow_mut().insert(MAC);
    group.phone = phone.clone();
    let linked = |group: &Group| {
        let links = group.mini.sidecar.kept_links().unwrap();
        links[0].member.as_deref() == Some(group.laptop.id().as_str())
            && group.phone.link.ips[0].to_string() == LAPTOP
    };
    for _ in 0..3 {
        group.round();
    }
    assert!(linked(&group));
    phone = group.phone.clone();
    let kept = (Chosen::Kept, Chosen::Kept);
    assert_eq!(choose(&group, &mut phone), kept);
}

/// How long a device looks is kept through a restart, counts for one first
/// computer, does not grow with a clock that was set back, and ends with the
/// link.
#[test]
fn a_device_knows_that_it_looks_for_more_than_a_day() {
    let mut group = group();
    let (mini, phone_id) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let code = group.code();
    let long = |group: &Group, now: i64| {
        let on_mini = relink::looks_long(&group.mini.sidecar, now).unwrap();
        (on_mini, group.phone.kept.looks_long(now))
    };
    assert_eq!(long(&group, NOW), (false, false));
    let founding = sidecar_root(&group.mac);
    group.move_to_laptop(&code, &[&mini, &phone_id]);
    // Each heard of the move, and my-laptop is out of reach.
    let root = sidecar_root(&group.laptop);
    group.mini.sidecar.set_household_root(&root).unwrap();
    group.phone.kept.root = Some(root);
    group.asleep.borrow_mut().extend([MAC, LAPTOP]);
    let nobody = &mut |_: &str, _: &[u8]| Err(SyncError::Unreachable);
    let mut look = |group: &mut Group, now: i64| {
        let clock = Fixed(Cell::new(u64::try_from(now * 1000).unwrap()));
        // As its file holds it.
        let file = serde_json::to_string(&group.phone.kept).unwrap();
        group.phone.kept = serde_json::from_str(&file).unwrap();
        let kept = &mut group.phone.kept;
        let turns = &mut Turns::default();
        assert!(phone::look(kept, turns, false, &clock, nobody, &mut |_| ()).is_none());
        long(group, now)
    };
    for (after, expected) in [
        (0, false),
        (DAY, false),
        (DAY + 1, true),
        // The clock was an hour ahead, and is set right.
        (-3_600, false),
        (DAY - 3_600, false),
        (DAY - 3_599, true),
    ] {
        let said = look(&mut group, NOW + after);
        assert_eq!(said, (expected, expected), "{after} s");
    }

    group.asleep.borrow_mut().clear();
    for _ in 0..2 {
        group.round();
    }
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
    assert_eq!(long(&group, NOW + 9 * DAY), (false, false));
    assert_eq!(group.mini.sidecar.looking().unwrap(), None);
    assert_eq!(group.phone.kept.looking, None);

    // Another first computer, and another day.
    let later = NOW + 2 * DAY;
    let (one, other) = (&founding, &sidecar_root(&group.laptop));
    let since = relink::FirstSince::looking(None, one, NOW);
    let same = relink::FirstSince::looking(Some(since.clone()), one, later);
    let another = relink::FirstSince::looking(Some(since), other, later);
    assert!(same.is_long(later) && !another.is_long(later));
}

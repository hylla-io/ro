//! Finding the new first computer after a move, with the thief's hand in it:
//! a full table, a used code, an old address, a computer in the middle, and a
//! disk that takes no writes.

use hushall::testkit::{at, id, Kit};

use super::*;
use crate::household::relink::HeldRings;

/// Fills the places my-mini keeps open with planted computers, known here
/// since `since`; `but` have none.
pub(super) fn fill(computer: &Computer, since: i64, but: &[&DeviceId]) {
    let root = computer.sidecar.household_root().unwrap().unwrap();
    let mut places = Places::read(&computer.sidecar);
    for gone in but {
        places.0.remove(gone.as_str());
    }
    for n in 0.. {
        if places.0.len() >= relink::MAX_PLACES - hushall::MAX_MOVES - 1 {
            break;
        }
        let (name, at) = (
            format!("filler-{n}"),
            format!("100.70.{}.{}", n / 250, n % 250),
        );
        let place = Place::signed(&root, &name, &[&at], since);
        places.0.insert(id(&name).to_string(), place);
    }
    let text = serde_json::to_string(&places).unwrap();
    computer.sidecar.set_places(&text).unwrap();
}

pub(super) fn first_of(computer: &Computer) -> DeviceId {
    let root = computer.sidecar.household_root().unwrap().unwrap();
    root.first().clone()
}

/// A thief filled my-mini's table before my-laptop was linked, so my-laptop has
/// no place there. My-studio brings the news of the move, and with it where
/// my-laptop says it listens: my-mini takes one of the places kept free, and
/// links to it in the same look. Also when my-mini never heard a record of
/// my-laptop, and when it knows my-laptop's records but no admission of now.
#[test]
fn news_from_a_third_computer_gives_the_new_first_one_a_place() {
    for never_heard in [true, false] {
        let group = group_of_four();
        let (laptop, mini) = (group.laptop.id(), group.mini.id());
        let studio = group.studio();
        let code = group.code();
        fill(&group.mini, NOW - 30 * DAY, &[&laptop]);
        if never_heard {
            group.mini.sidecar.run_sql(&format!(
                "DELETE FROM household WHERE key LIKE 'device/{laptop}/%'"
            ));
        }
        group.move_to_laptop(&code, &[&mini, &studio.id()]);
        group.asleep.borrow_mut().insert(MAC);
        group.round_of(studio);
        group.round_of(studio);
        assert_eq!(first_of(studio), laptop);
        assert!(group.look(&group.mini), "{never_heard}: linked at once");
        let places = Places::read(&group.mini.sidecar);
        assert_eq!(places.0[laptop.as_str()].listen, [LAPTOP]);
        let links = group.mini.sidecar.kept_links().unwrap();
        assert_eq!(links[0].member.as_deref(), Some(laptop.as_str()));
    }
}

/// The fourth check's table for the way back: my-studio's person moved the
/// group there with the code; a thief with that used code makes my-laptop first
/// in a branch of its own, and my-mini and the phone hear the thief alone and
/// link to it. Then the person types the code of now on them: however long
/// my-studio was known, and however many others longer, its place is still
/// there.
#[test]
fn a_used_code_does_not_remove_the_way_back() {
    for (days, longer) in [(1, 0), (20, 0), (20, 15), (20, 16), (1, 400)] {
        let case = format!("known {days} days, {longer} longer");
        let mut group = group_of_four();
        let (mini, phone_id) = (group.mini.id(), group.phone.kept.own_id().unwrap());
        let studio = group.studio().id();
        let code = group.code();
        let root = group.mini.sidecar.household_root().unwrap().unwrap();
        let aged = |places: &Places| {
            let mut places = places.clone();
            for (held, place) in &mut places.0 {
                let known = if *held == studio.to_string() {
                    days
                } else {
                    30
                };
                place.since = Some(NOW - known * DAY);
            }
            for n in 0..longer {
                let (name, at) = (
                    format!("longer-{n}"),
                    format!("100.70.{}.{}", n / 250, n % 250),
                );
                let place = Place::signed(&root, &name, &[&at], NOW - 60 * DAY);
                places.0.insert(id(&name).to_string(), place);
            }
            places
        };
        let text = serde_json::to_string(&aged(&Places::read(&group.mini.sidecar))).unwrap();
        group.mini.sidecar.set_places(&text).unwrap();
        group.phone.kept.places = aged(&group.phone.kept.places);

        group.move_to(group.studio(), &code, &[&mini, &phone_id]);
        let current = group.studio().written.borrow().clone();
        group.asleep.borrow_mut().extend([MAC, STUDIO]);
        group.move_to_laptop(&code, &[&mini, &phone_id]);
        for _ in 0..3 {
            group.round();
        }
        assert_eq!(first_of(&group.mini), group.laptop.id(), "{case}: captured");
        assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP, "{case}");

        group.asleep.borrow_mut().remove(STUDIO);
        let held = HeldRings::default();
        let tries = (1..=relink::LOOKS_AT_MOST).find(|_| {
            let sidecar = &group.mini.sidecar;
            let mut turns = Turns::of(sidecar, &held);
            let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
            let chosen = branch::choose(sidecar, &current, &mut turns, &group.clock, send);
            chosen.unwrap() == Chosen::Switched
        });
        assert!(tries.is_some(), "{case}: my-mini");
        let mut phone = group.phone.clone();
        let mut turns = Turns::default();
        let tries = (1..=relink::LOOKS_AT_MOST).find(|_| {
            let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
            let kept = &mut phone.kept;
            let chosen = phone::choose(kept, &current, &mut turns, &group.clock, send);
            chosen == Chosen::Switched
        });
        assert!(tries.is_some(), "{case}: the phone");
        group.phone = phone;
        for _ in 0..3 {
            group.round();
        }
        assert_eq!(first_of(&group.mini), studio, "{case}");
        assert_eq!(group.phone.link.ips[0].to_string(), STUDIO, "{case}");
    }
}

/// My-laptop's address changed. A thief at the first computer pushes it out of
/// the group's list and admits it again with its old signed word: the newest
/// word this device ever heard stays, and a newer one is taken.
#[test]
fn an_older_word_on_an_address_never_takes_a_newer_ones_place() {
    let kit = Kit::new("my-mac");
    let own = id("my-mini");
    let laptop = id("my-laptop").to_string();
    let says = |address: &str, wall_ms| {
        kit.with(
            "my-mini",
            [
                kit.founding(1),
                kit.admit("my-mini", "mac", at(2, 0, "my-mac")),
                kit.admit("my-laptop", "mac", at(9_000 + wall_ms, 0, "my-mac")),
                kit.signed(
                    Key::Device(id("my-laptop"), DeviceField::Listen),
                    json!([address]),
                    at(wall_ms, 0, "my-laptop"),
                ),
            ],
        )
    };
    let mut places = Places::default();
    for (address, wall_ms, expected) in [
        ("100.64.0.2", 10, "100.64.0.2"),
        ("100.64.0.77", 20, "100.64.0.77"),
        ("100.64.0.2", 10, "100.64.0.77"),
        ("100.64.0.78", 21, "100.64.0.78"),
    ] {
        places = places.updated(&says(address, wall_ms), &own, 5);
        assert_eq!(places.0[&laptop].listen, [expected], "{address} {wall_ms}");
        // The same through the file.
        let text = serde_json::to_string(&places).unwrap();
        places = serde_json::from_str::<Places>(&text).unwrap().trusted();
    }
}

/// My-mini heard of the move while my-laptop slept. It sends my-mac nothing
/// more, says that it looks for my-laptop, and links to it in the first look
/// after it woke, though hundreds of planted computers are before it on the
/// ring.
#[test]
fn a_known_move_waits_for_no_turn() {
    let group = group();
    let (laptop, mini) = (group.laptop.id(), group.mini.id());
    let code = group.code();
    fill(&group.mini, NOW - 30 * DAY, &[]);
    assert!(!relink::looks_for_first(&group.mini.sidecar).unwrap());
    let done = group.move_to_laptop(&code, &[&mini]);
    let Moved::Done {
        old_first: Some(old),
    } = done
    else {
        panic!("{done:?}");
    };
    let tell = &mut |body: &[u8], _| group.call(&old.link, body);
    relink::tell(&group.laptop.sidecar, &old, tell).unwrap();
    group.asleep.borrow_mut().insert(LAPTOP);
    let held = HeldRings::default();
    let look = |clock: &Slow| {
        let mut asked = Vec::new();
        let linked = relink::look(
            &group.mini.sidecar,
            &mut Turns::of(&group.mini.sidecar, &held),
            clock,
            &mut |at, body| {
                asked.push(at.to_owned());
                clock.0.set(clock.0.get() + 8);
                group.ask(at, body)
            },
        );
        (linked.unwrap(), asked)
    };
    // My-mac, asked in its turn or called, says that my-laptop is first.
    group.round_of(&group.mini);
    assert_eq!(first_of(&group.mini), laptop);
    let kept = group.mini.sidecar.kept_links().unwrap().remove(0);
    assert!(cut_off(&group.mini.sidecar, &kept).unwrap());
    assert!(!may_send_rooms(&group.mini.sidecar, &kept).unwrap());
    assert!(relink::looks_for_first(&group.mini.sidecar).unwrap());
    for _ in 0..3 {
        let (linked, asked) = look(&Slow(Cell::new(5)));
        assert!(!linked);
        assert_eq!(asked[0], LAPTOP, "before any other");
    }
    group.asleep.borrow_mut().clear();
    assert!(look(&Slow(Cell::new(5))).0, "the first look after it woke");
    assert!(!relink::looks_for_first(&group.mini.sidecar).unwrap());
}

/// A disk that takes no writes does not hold the ring still while ro runs.
#[test]
fn the_ring_goes_on_when_the_disk_takes_no_writes() {
    let group = group();
    fill(&group.mini, NOW, &[]);
    group.mini.sidecar.run_sql(
        "CREATE TRIGGER fails BEFORE INSERT ON meta WHEN NEW.key = 'household_rings'
         BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;",
    );
    let held = HeldRings::default();
    let mut asked = BTreeSet::new();
    for _ in 0..relink::LOOKS_AT_MOST {
        let clock = Slow(Cell::new(5));
        relink::look(
            &group.mini.sidecar,
            &mut Turns::of(&group.mini.sidecar, &held),
            &clock,
            &mut |at, _| {
                clock.0.set(clock.0.get() + 10);
                asked.insert(at.to_owned());
                Err(SyncError::Unreachable)
            },
        )
        .unwrap();
    }
    let mut places = Places::read(&group.mini.sidecar);
    // My-mini calls my-mac: the exchange asks that one.
    places.0.remove(group.mac.id().as_str());
    for place in places.0.values() {
        assert!(
            asked.contains(&place.listen[0]),
            "{} not asked",
            place.listen[0]
        );
    }
}

/// A thief's computer passes on what my-mini asks it, to stand between the two
/// or to use up my-mini's questions at my-laptop. My-laptop answers only what
/// is put to its own address, and counts nothing else on my-mini.
#[test]
fn a_question_passed_on_is_answered_and_counted_nowhere() {
    let group = group();
    let (laptop, mini) = (group.laptop.id(), group.mini.id());
    let code = group.code();
    group.move_to_laptop(&code, &[&mini]);
    let household = read(&group.mini.sidecar).unwrap();
    let signer = hushall::Signer::of(group.mini.sidecar.record_key().unwrap());
    let thief = "100.64.9.9";
    let counted = Cell::new(0);
    let answers = |body: &[u8]| {
        let mut count = |_: &DeviceId, _: &str, _| {
            counted.set(counted.get() + 1);
            true
        };
        relink::answer(&group.laptop.sidecar, None, body, NOW, &mut count).unwrap()
    };
    let mut passes_on = |_: &str, body: &[u8]| answers(body).ok_or(SyncError::Unauthorized);
    let place = Place {
        listen: vec![thief.into()],
        ..Place::default()
    };
    let at = (thief, &place);
    let clock = &group.clock;
    assert!(relink::ask_who(&household, &signer, thief, clock, &mut passes_on).is_none());
    assert!(relink::ask(&household, &signer, &laptop, at, clock, &mut passes_on).is_none());
    assert_eq!(counted.get(), 0);
    let who = relink::ask_who(&household, &signer, LAPTOP, clock, &mut passes_on);
    assert_eq!(who.unwrap().root.unwrap().first(), &laptop);
    assert_eq!(counted.get(), 1);
    // The address it came in at counts too, before its record says so.
    let mut sent = Vec::new();
    relink::ask_who(&household, &signer, thief, clock, &mut |_, body| {
        sent = body.to_vec();
        Err(SyncError::Unreachable)
    });
    let here = Some(thief.parse().unwrap());
    let answered = relink::answer(&group.laptop.sidecar, here, &sent, NOW, &mut |_, _, _| true);
    assert!(answered.unwrap().is_some());
}

/// What an answer passes on of other computers is taken only when each signed
/// it itself, for its own place, and the moves name it as a first computer.
#[test]
fn only_a_first_computers_own_word_on_its_place_is_taken() {
    let group = group_of_four();
    let (laptop, mini, studio) = (group.laptop.id(), group.mini.id(), group.studio().id());
    let code = group.code();
    group.move_to_laptop(&code, &[&mini, &studio]);
    let household = read(&group.mini.sidecar).unwrap();
    let signer = hushall::Signer::of(group.mini.sidecar.record_key().unwrap());
    let heard = |change: &dyn Fn(&mut wire::RelinkAnswer)| {
        let send = &mut |at: &str, body: &[u8]| {
            let mut answer: wire::RelinkAnswer = wire::decode(&group.ask(at, body)?)?;
            change(&mut answer);
            Ok(wire::encode(&answer)?)
        };
        relink::ask_who(&household, &signer, LAPTOP, &group.clock, send).unwrap()
    };
    let listens = |heard: &relink::Heard, who: &DeviceId| {
        let key = Key::Device(who.clone(), DeviceField::Listen);
        heard.records.iter().any(|word| word.record().key == key)
    };
    let as_sent = heard(&|_| ());
    assert!(listens(&as_sent, &laptop));
    assert!(as_sent.link.is_none());
    let forged = heard(&|answer| {
        for record in &mut answer.records {
            record["value"] = json!(["100.64.9.9"]);
        }
    });
    assert!(forged.records.is_empty(), "changed on the way");
    let of_another = read(&group.laptop.sidecar).unwrap();
    let of_another = relink::values(&of_another);
    let more = heard(&|answer| answer.records.clone_from(&of_another));
    assert!(listens(&more, &laptop));
    assert!(!listens(&more, &studio), "it was never first");
    assert!(more
        .records
        .iter()
        .all(|word| !word.record().key.membership()));
}

/// Planted computers that answer, and lie: no JSON, the founding again, a chain
/// of another group, a move nobody signed, a used code's branch, or an answer
/// of another kind. None ends the search or changes who is first, and my-laptop
/// is heard within the bound.
#[test]
fn a_lie_ends_no_search() {
    let group = group();
    let (laptop, mini) = (group.laptop.id(), group.mini.id());
    let code = group.code();
    let founding = group.mac.sidecar.household_root().unwrap().unwrap();
    let foreign = Kit::new("a stranger").root();
    fill(&group.mini, NOW - 30 * DAY, &[]);
    let key = hushall::key_of_code(&code).unwrap();
    let next = hushall::testkit::key("the thief's");
    let branch = founding.move_to(&key, &id("filler-1"), &next).unwrap();
    group.move_to_laptop(&code, &[&mini]);
    let moved = group.laptop.sidecar.household_root().unwrap().unwrap();
    let mut unsigned = json!(moved);
    unsigned["moves"][0]["first"] = json!(id("filler-2"));
    let current = hushall::key_of_code(&group.laptop.written.borrow()).unwrap();
    let mut unproven = json!(moved.move_to(&current, &id("filler-3"), &next).unwrap());
    unproven["moves"][1]["held"] = unproven["moves"][1]["sig"].clone();
    // The used branch comes last: heard first, it would be followed.
    let lies = [json!(founding), json!(foreign), unsigned, unproven];
    let mut told = 0;
    let held = HeldRings::default();
    let heard = (1..=relink::LOOKS_AT_MOST).find(|_| {
        let clock = Slow(Cell::new(5));
        relink::look(
            &group.mini.sidecar,
            &mut Turns::of(&group.mini.sidecar, &held),
            &clock,
            &mut |at, body| {
                clock.0.set(clock.0.get() + 8);
                if group.at(at).is_some() {
                    return group.ask(at, body);
                }
                told += 1;
                if told % 5 == 0 {
                    return Ok(b"no JSON".to_vec());
                }
                let lie = &lies[told % lies.len()];
                Ok(
                    json!({"wire": wire::WIRE_VERSION, "now": NOW, "charter": lie})
                        .to_string()
                        .into_bytes(),
                )
            },
        )
        .unwrap();
        let first = first_of(&group.mini);
        assert!(first == laptop || first == group.mac.id());
        first == laptop
    });
    assert!(heard.is_some() && told > 0);
    // Heard after, the branch of the used code changes nothing: it is noted.
    let send = &mut |_: &str, _: &[u8]| {
        Ok(
            json!({"wire": wire::WIRE_VERSION, "now": NOW, "charter": branch})
                .to_string()
                .into_bytes(),
        )
    };
    let mut turns = Turns::default();
    relink::look(&group.mini.sidecar, &mut turns, &group.clock, send).unwrap();
    assert_eq!(first_of(&group.mini), laptop);
    assert!(branch::split(&group.mini.sidecar).unwrap().is_some());
}

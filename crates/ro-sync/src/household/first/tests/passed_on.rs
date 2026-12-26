//! What a stolen first computer passes on in its answers: words it made up in
//! another computer's name, and a used code's branch that names an honest
//! computer. A device takes only what each computer signed itself.

use hushall::testkit::key;
use hushall::Signer;

use super::search::{fill, first_of};
use super::*;
use crate::household::relink::HeldRings;

/// Where the thief says that an honest computer listens. Nobody is there.
const NOWHERE: &str = "100.64.9.9";

/// Words on `of`'s place that the computer with `thief` made up, each a way to
/// make one: signed by another key, stamped last of all or a little later, and
/// with no signature.
fn forged(thief: &Computer, of: &DeviceId) -> Vec<serde_json::Value> {
    let signer = Signer::of(thief.sidecar.record_key().unwrap());
    let root = thief.sidecar.household_root().unwrap().unwrap();
    let mut made = Vec::new();
    for wall_ms in [u64::MAX, NOW_MS + 60_000] {
        let at = hushall::Stamp {
            wall_ms,
            n: u32::MAX,
            by: of.clone(),
        };
        let record = signer.sign(
            crate::auth::SCHEME.record_label,
            root.id(),
            Key::Device(of.clone(), DeviceField::Listen),
            json!([NOWHERE]),
            at,
        );
        made.push(json!(record));
        let mut bare = json!(record);
        bare.as_object_mut().unwrap().remove("sig");
        made.push(bare);
    }
    made
}

/// The answer of the group to a question, with `words` added to those of
/// my-laptop. No signature covers the records of an answer, so its own stays
/// good.
fn with_words(
    group: &Group,
    words: &[serde_json::Value],
    at: &str,
    body: &[u8],
) -> Result<Vec<u8>, SyncError> {
    let answer = group.ask(at, body)?;
    if at != LAPTOP {
        return Ok(answer);
    }
    let mut answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    let mut records = answer["records"].as_array().cloned().unwrap_or_default();
    records.extend_from_slice(words);
    answer["records"] = json!(records);
    Ok(serde_json::to_vec(&answer).unwrap())
}

/// The verifier's case A. The group moved from my-mac to my-laptop, my-laptop is
/// stolen, and its person moves the group back to my-mac. My-laptop refuses the
/// household, so my-mini and the phone ask it for a link, and it adds made-up
/// words on where my-mac listens. They change nothing: with my-studio awake to
/// bring the news or not, and my-laptop on the tailnet or off it.
#[test]
fn a_made_up_word_in_a_link_answer_moves_nobody() {
    for lies in [false, true] {
        for news in [false, true] {
            for on_the_tailnet in [true, false] {
                let case = format!("lies {lies}, news {news}, on the tailnet {on_the_tailnet}");
                let mut group = group_of_four();
                let (mac, mini) = (group.mac.id(), group.mini.id());
                let (studio, phone_id) = (group.studio().id(), group.phone.kept.own_id().unwrap());
                let code = group.code();
                group.move_to_laptop(&code, &[&mini, &studio, &phone_id]);
                group.look(&group.mac);
                for _ in 0..3 {
                    group.round();
                }
                let laptop = group.laptop.id();
                assert_eq!(first_of(&group.mac), laptop, "{case}");
                assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP, "{case}");

                group.refuses.borrow_mut().insert(LAPTOP);
                if !news {
                    group.asleep.borrow_mut().insert(STUDIO);
                }
                let words = if lies {
                    forged(&group.laptop, &mac)
                } else {
                    Vec::new()
                };
                let mut phone = group.phone.clone();
                let look = |group: &Group, phone: &mut Phone| {
                    let told = Cell::new(0);
                    let mut send = |at: &str, body: &[u8]| {
                        told.set(told.get() + usize::from(at == LAPTOP));
                        with_words(group, &words, at, body)
                    };
                    let sidecar = &group.mini.sidecar;
                    // The last exchange with my-laptop was not good.
                    for kept in sidecar.kept_links().unwrap() {
                        if kept.member.as_deref() == Some(laptop.as_str()) {
                            let state = Reach::NotSynced.as_str();
                            sidecar
                                .note_link(
                                    &kept.link.mac_id,
                                    kept.member.as_deref(),
                                    state,
                                    None,
                                    0,
                                )
                                .unwrap();
                        }
                    }
                    let mut turns = Turns::default();
                    relink::look(sidecar, &mut turns, &group.clock, &mut send).unwrap();
                    let mut turns = Turns::default();
                    let kept = &mut phone.kept;
                    let keep = &mut |_: &PhoneHousehold| ();
                    let link = phone::look(kept, &mut turns, false, &group.clock, &mut send, keep);
                    if let Some(link) = link {
                        phone.link = link;
                    }
                    told.get()
                };
                assert!(look(&group, &mut phone) > 0, "{case}: my-laptop was asked");
                for places in [&Places::read(&group.mini.sidecar), &phone.kept.places] {
                    assert_eq!(places.0[mac.as_str()].listen, [MAC], "{case}");
                }
                let current = group.laptop.written.borrow().clone();
                group.move_to(&group.mac, &current, &[&mini, &studio, &phone_id]);
                if news {
                    group.look(group.studio());
                }
                if !on_the_tailnet {
                    group.asleep.borrow_mut().insert(LAPTOP);
                }
                look(&group, &mut phone);
                assert_eq!(first_of(&group.mini), mac, "{case}");
                let links = group.mini.sidecar.kept_links().unwrap();
                assert_eq!(links[0].member.as_deref(), Some(mac.as_str()), "{case}");
                assert_eq!(phone.link.ips[0].to_string(), MAC, "{case}: the phone");
            }
        }
    }
}

/// `thief` follows a branch it made with a used code, which names `once` as the
/// first computers before itself and admits `kept`.
pub(super) fn branches(
    group: &Group,
    thief: &Computer,
    code: &str,
    once: &[DeviceId],
    kept: [&DeviceId; 2],
) {
    let mut owner = hushall::key_of_code(code).unwrap();
    let mut root = group.mini.sidecar.household_root().unwrap().unwrap();
    let own_id = thief.id();
    for (n, first) in once.iter().chain([&own_id]).enumerate() {
        let next = key(&format!("the thief's {n}"));
        root = root.move_to(&owner, first, &next).unwrap();
        owner = next;
    }
    let signer = Signer::of(thief.sidecar.record_key().unwrap());
    let own = thief.id();
    let admitted = (0..).zip([&own, kept[0], kept[1]]);
    let records: Vec<_> = admitted
        .map(|(n, device)| {
            let at = hushall::Stamp {
                wall_ms: NOW_MS,
                n,
                by: thief.id(),
            };
            let key = Key::Device(device.clone(), DeviceField::Joined);
            let value = json!({"kind": "mac", "run": root.run()});
            let label = crate::auth::SCHEME.record_label;
            signer.sign(label, root.id(), key, value, at)
        })
        .collect();
    thief.sidecar.set_household_root(&root).unwrap();
    crate::household::Store::keep(&thief.sidecar, &records).unwrap();
}

/// The verifier's case B. Its person moved the group to my-studio. A thief with
/// the used code makes a branch that names my-studio once and then my-laptop, and
/// makes up where my-studio listens. The code of now, typed the same day, finds
/// my-studio at the first try.
#[test]
fn a_made_up_word_does_not_close_the_way_back() {
    for lies in [false, true] {
        let mut group = group_of_four();
        let (mini, phone_id) = (group.mini.id(), group.phone.kept.own_id().unwrap());
        let studio = group.studio().id();
        let code = group.code();
        let once = std::slice::from_ref(&studio);
        branches(&group, &group.laptop, &code, once, [&mini, &phone_id]);
        group.move_to(group.studio(), &code, &[&mini, &phone_id]);
        let current = group.studio().written.borrow().clone();
        group.asleep.borrow_mut().extend([MAC, STUDIO]);
        let words = if lies {
            forged(&group.laptop, &studio)
        } else {
            Vec::new()
        };
        let send = &mut |at: &str, body: &[u8]| with_words(&group, &words, at, body);
        relink::look(
            &group.mini.sidecar,
            &mut Turns::default(),
            &group.clock,
            send,
        )
        .unwrap();
        let mut phone = group.phone.clone();
        let keep = &mut |_: &PhoneHousehold| ();
        let turns = &mut Turns::default();
        phone::look(&mut phone.kept, turns, false, &group.clock, send, keep);
        assert_eq!(first_of(&group.mini), group.laptop.id(), "captured");
        let captured = phone.kept.root.as_ref().unwrap().first().clone();
        assert_eq!(captured, group.laptop.id(), "captured");

        group.asleep.borrow_mut().remove(STUDIO);
        // A phone that lost my-studio's place hears of its branch in a look. That
        // is enough to choose it later, with nobody awake.
        let mut other = phone.clone();
        other.kept.places.0.remove(studio.as_str());
        let of_studio = |record: &serde_json::Value| record.to_string().contains(studio.as_str());
        other.kept.records.retain(|record| !of_studio(record));
        let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
        let turns = &mut Turns::default();
        let mut kept_at_once = 0;
        let keep = &mut |_: &PhoneHousehold| kept_at_once += 1;
        let listens = Place::signed(
            &group.mini.sidecar.household_root().unwrap().unwrap(),
            "a third",
            &[STUDIO],
            NOW,
        );
        let third = hushall::testkit::id("a third").to_string();
        other.kept.places.0.insert(third, listens);
        phone::look(&mut other.kept, turns, false, &group.clock, send, keep);
        assert!(other.kept.split().is_some() && kept_at_once > 0);
        // The thief's branch names my-studio too, so the look gave it a place.
        other.kept.places.0.remove(studio.as_str());
        let nobody = &mut |_: &str, _: &[u8]| Err(SyncError::Unreachable);
        let turns = &mut Turns::default();
        let chosen = phone::choose(&mut other.kept, &current, turns, &group.clock, nobody);
        assert_eq!(chosen, Chosen::Switched);
        let listed = &other.kept.places.0[studio.as_str()];
        assert_eq!(listed.listen, [STUDIO]);

        assert_eq!(group.choose(&group.mini, &current), Chosen::Switched);
        let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
        let turns = &mut Turns::default();
        let chosen = phone::choose(&mut phone.kept, &current, turns, &group.clock, send);
        assert_eq!(chosen, Chosen::Switched, "the phone, lies {lies}");
        group.phone = phone;
        for _ in 0..2 {
            group.round();
        }
        let links = group.mini.sidecar.kept_links().unwrap();
        assert_eq!(links[0].member.as_deref(), Some(studio.as_str()), "{lies}");
        assert_eq!(group.phone.link.ips[0].to_string(), STUDIO, "{lies}");
    }
}

/// How my-mini heard that there is another branch before its person typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// Not at all: the code is looked for.
    Not,
    /// In a look, with my-laptop's word on its place.
    InALook,
    /// In an exchange, which carries no such word.
    InAnExchange,
}

/// My-mac is stolen and filled my-mini's table before my-mini heard of my-laptop,
/// where its person moved the group. With the used code it leads my-mini into a
/// branch that names my-studio once. Typing the code of now keeps my-studio's
/// place, however long my-mini knew it, and leads to my-laptop in each case.
#[test]
fn typing_the_code_keeps_an_honest_place_and_finds_the_way_back() {
    for (names_studio, heard, days) in [
        (false, Heard::Not, 1),
        (true, Heard::Not, 1),
        (true, Heard::Not, 60),
        (true, Heard::InALook, 1),
        (true, Heard::InALook, 60),
        (true, Heard::InAnExchange, 1),
        (true, Heard::InAnExchange, 60),
    ] {
        let case = format!("names my-studio {names_studio}, {heard:?}, {days} days");
        let group = group_of_four();
        let (laptop, mini) = (group.laptop.id(), group.mini.id());
        let studio = group.studio().id();
        let code = group.code();
        fill(&group.mini, NOW - 30 * DAY, &[&laptop]);
        let sidecar = &group.mini.sidecar;
        sidecar.run_sql(&format!(
            "DELETE FROM household WHERE key LIKE 'device/{laptop}/%'"
        ));
        let mut places = Places::read(sidecar);
        places.0.get_mut(studio.as_str()).unwrap().since = Some(NOW - days * DAY);
        // One more, so that some of the room kept for first computers is
        // taken: that alone is no reason to give a place back.
        let founding = sidecar.household_root().unwrap().unwrap();
        let one = Place::signed(&founding, "one more", &["100.70.9.9"], NOW);
        let one_id = hushall::testkit::id("one more").to_string();
        places.0.insert(one_id, one);
        let text = serde_json::to_string(&places).unwrap();
        sidecar.set_places(&text).unwrap();

        group.move_to_laptop(&code, &[&mini, &studio]);
        let current = group.laptop.written.borrow().clone();
        group.asleep.borrow_mut().insert(MAC);
        group.look(group.studio());
        group.round_of(group.studio());
        assert_eq!(first_of(group.studio()), laptop, "{case}");
        group.asleep.borrow_mut().clear();
        let once = if names_studio { &studio } else { &mini };
        let once = std::slice::from_ref(once);
        branches(&group, &group.mac, &code, once, [&mini, &studio]);
        group.asleep.borrow_mut().extend([STUDIO, LAPTOP]);
        group.round_of(&group.mini);
        assert_eq!(first_of(&group.mini), group.mac.id(), "{case}");
        let captured = sidecar.household_root().unwrap().unwrap();
        assert_eq!(captured.moves(), 2, "{case}: in the thief's branch");

        group.asleep.borrow_mut().clear();
        match heard {
            Heard::Not => {}
            Heard::InALook => {
                let held = HeldRings::default();
                let hears = (0..relink::LOOKS_AT_MOST).any(|_| {
                    let mut turns = Turns::of(sidecar, &held);
                    let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
                    relink::look(sidecar, &mut turns, &group.clock, send).unwrap();
                    branch::split(sidecar).unwrap().is_some()
                });
                assert!(hears, "{case}");
                assert_eq!(first_of(&group.mini), group.mac.id(), "{case}");
            }
            Heard::InAnExchange => {
                let other = group.laptop.sidecar.household_root().unwrap().unwrap();
                branch::note(sidecar, &other).unwrap();
            }
        }
        group.asleep.borrow_mut().insert(MAC);
        if heard == Heard::InALook {
            // What it heard is enough: nobody answers while its person types.
            group.asleep.borrow_mut().extend([STUDIO, LAPTOP]);
        }
        let held = HeldRings::default();
        let chosen = (0..relink::LOOKS_AT_MOST).any(|_| {
            let mut turns = Turns::of(sidecar, &held);
            let send = &mut |at: &str, body: &[u8]| group.ask(at, body);
            let chosen = branch::choose(sidecar, &current, &mut turns, &group.clock, send);
            chosen.unwrap() == Chosen::Switched
        });
        assert!(chosen, "{case}");
        let after = Places::read(sidecar);
        let kept = after.0.contains_key(studio.as_str());
        assert!(kept, "{case}: my-studio's place");
        group.asleep.borrow_mut().remove(STUDIO);
        group.asleep.borrow_mut().remove(LAPTOP);
        assert!(group.look(&group.mini), "{case}: linked in the first look");
        let links = sidecar.kept_links().unwrap();
        assert_eq!(links[0].member.as_deref(), Some(laptop.as_str()), "{case}");
    }
}

/// The first run of a build that checks its table, after one that did not: what
/// my-mini keeps has no signed word in it, and one place was moved by a forgery.
/// The computers it has records of are where they say, known as long as before;
/// the others go. It writes the table anew at its next round, and nobody links
/// again.
#[test]
fn a_table_from_before_is_learned_again_at_the_first_round() {
    let mut group = group_of_four();
    let sidecar = &group.mini.sidecar;
    let places = Places::read(sidecar);
    let mut old = json!(places);
    for (_, place) in old.as_object_mut().unwrap() {
        place.as_object_mut().unwrap().remove("word");
        place["since"] = json!(NOW - 40 * DAY);
    }
    let laptop = group.laptop.id();
    old[laptop.as_str()]["listen"] = json!([NOWHERE]);
    old[laptop.as_str()]["said"] = json!([u64::MAX, 0]);
    old[hushall::testkit::id("planted").as_str()] = json!({"listen": [NOWHERE], "turn": 90});
    sidecar.set_places(&old.to_string()).unwrap();
    group.phone.kept.places = serde_json::from_value(old).unwrap();

    group.round();
    let stored: serde_json::Value =
        serde_json::from_str(&group.mini.sidecar.places().unwrap().unwrap()).unwrap();
    for table in [stored, json!(group.phone.kept.places)] {
        let table = table.as_object().unwrap();
        let planted = hushall::testkit::id("planted");
        assert!(!table.contains_key(planted.as_str()), "the made-up one");
        assert_eq!(table[laptop.as_str()]["listen"], json!([LAPTOP]));
        for id in places.0.keys() {
            assert!(table[id]["word"]["sig"].is_string());
            assert_eq!(table[id]["since"], json!(NOW - 40 * DAY));
        }
    }
    let links = group.mini.sidecar.kept_links().unwrap();
    assert_eq!(links[0].state, "ok");
}

use serde_json::{json, Value};

use super::*;
use crate::testkit::{id, key, public};

const FIRST: &str = "my-mac";

fn founded() -> Root {
    Root::found(id(FIRST), public("code 0"))
}

fn text(root: &Root) -> String {
    serde_json::to_string(root).unwrap()
}

fn moved(root: &Root, code: &str, first: &str, next: &str) -> Result<Root, NotMoved> {
    root.move_to(&key(code), &id(first), &public(next))
}

/// `root` with a move more, signed by `code` as it says, whether it holds or
/// not: what a holder of a code can make outside [`Root::move_to`].
fn forced(
    root: &Root,
    code: &str,
    (n, first, owner, run): (u32, &str, &str, Option<&str>),
) -> Result<Root, BadRoot> {
    let mut step = Move {
        n,
        first: id(first),
        owner: public(owner),
        run: run.map(str::to_owned),
        sig: String::new(),
    };
    let input = step.input(root.id(), &public(code));
    step.sig = hushall_auth::b64(&key(code).sign(&input));
    let mut parts = Parts::from(root.clone());
    parts.moves.push(step);
    Root::try_from(parts)
}

/// The id is the hash of the founding, computed apart (Python's hashlib).
#[test]
fn a_households_id_is_the_hash_of_its_founding() {
    let first = DeviceId::of_key(&PublicKey::from_bytes(&[1; 32]).unwrap());
    let owner = PublicKey::from_bytes(&[2; 32]).unwrap();
    let root = Root::found(first.clone(), owner);
    assert_eq!(root.id().to_string(), KNOWN_ID);
    assert_eq!(root.id().to_string().len(), 43, "as long as a device's id");
    let other_first = DeviceId::of_key(&PublicKey::from_bytes(&[3; 32]).unwrap());
    assert_ne!(Root::found(other_first, owner).id(), root.id());
    let other_owner = PublicKey::from_bytes(&[3; 32]).unwrap();
    assert_ne!(Root::found(first, other_owner).id(), root.id());
}

const KNOWN_ID: &str = "6b2OgYJ6PoBpIIC4Os3GJPfTvDIyvlfD9HLOacuoOqQ";

#[test]
fn a_move_names_the_first_computer_and_a_new_key_from_then_on() {
    let start = founded();
    assert_eq!((start.first(), start.run()), (&id(FIRST), ""));
    let one = moved(&start, "code 0", "my-laptop", "code 1").unwrap();
    assert_eq!(one.first(), &id("my-laptop"));
    assert_eq!(one.owner(), &public("code 1"));
    assert_eq!(one.id(), start.id(), "the household is the same");
    assert_eq!(one.run().len(), 22);
    // A new code alone: the first computer's time goes on.
    let two = moved(&one, "code 1", "my-laptop", "code 2").unwrap();
    assert_eq!(two.first(), &id("my-laptop"));
    assert_eq!(two.run(), one.run());
    // The first one again, later: a new time.
    let three = moved(&two, "code 2", FIRST, "code 3").unwrap();
    assert_eq!(three.first(), &id(FIRST));
    assert!(!three.run().is_empty() && three.run() != one.run());
    assert_eq!(three.moves(), 3);
    for root in [&start, &one, &two, &three] {
        assert_eq!(serde_json::from_str::<Root>(&text(root)).unwrap(), *root);
    }
}

#[test]
fn only_the_key_of_now_moves_the_household() {
    let start = founded();
    let cases = [
        (
            "a stranger's key",
            moved(&start, "code 9", "my-laptop", "code 1"),
            NotMoved::WrongKey,
        ),
        (
            "the first one's own key",
            moved(&start, FIRST, "my-laptop", "code 1"),
            NotMoved::WrongKey,
        ),
        (
            "the same key again",
            moved(&start, "code 0", "my-laptop", "code 0"),
            NotMoved::UsedKey,
        ),
        (
            "an id that is no key",
            start.move_to(
                &key("code 0"),
                &DeviceId::new("x").unwrap(),
                &public("code 1"),
            ),
            NotMoved::NotAKey,
        ),
    ];
    for (case, made, why) in cases {
        assert_eq!(made, Err(why), "{case}");
    }
    for first in [FIRST, "my-laptop"] {
        let next = moved(&start, "code 0", first, "code 1").unwrap();
        for again in [FIRST, "my-laptop", "thief"] {
            assert_eq!(
                moved(&next, "code 0", again, "code 2"),
                Err(NotMoved::OldKey),
                "a code is used once"
            );
        }
        assert_eq!(
            moved(&next, "code 1", FIRST, "code 0"),
            Err(NotMoved::UsedKey),
            "a key that was replaced does not come back"
        );
    }
}

/// What a holder of the code can sign outside this crate, and whether it
/// holds: only the next number, a key the household never had, and the time
/// of now exactly when the first computer stays.
#[test]
fn a_code_holder_cannot_keep_the_key_skip_a_number_or_name_an_old_time() {
    let start = founded();
    let one = moved(&start, "code 0", "my-laptop", "code 1").unwrap();
    let two = moved(&one, "code 1", FIRST, "code 2").unwrap();
    let (old, now) = (one.run().to_owned(), two.run().to_owned());
    let rows = [
        ("the next one", (3, "a", "code 3", None), true),
        (
            "a new key alone",
            (3, FIRST, "code 3", Some(now.as_str())),
            true,
        ),
        ("a move that keeps the key", (3, "a", "code 2", None), false),
        ("nothing changed", (3, FIRST, "code 2", Some(&now)), false),
        ("a key of before", (3, "a", "code 0", None), false),
        ("the number of before", (2, "a", "code 3", None), false),
        ("a number left out", (4, "a", "code 3", None), false),
        ("the highest number", (u32::MAX, "a", "code 3", None), false),
        ("number 0", (0, "a", "code 3", None), false),
        (
            "an old time, first unchanged",
            (3, FIRST, "code 3", Some(&old)),
            false,
        ),
        (
            "the founding time again",
            (3, FIRST, "code 3", Some("")),
            false,
        ),
        (
            "the time of now on another",
            (3, "my-laptop", "code 3", Some(&now)),
            false,
        ),
        (
            "its own old time on another",
            (3, "my-laptop", "code 3", Some(&old)),
            false,
        ),
        (
            "first unchanged, no time",
            (3, FIRST, "code 3", None),
            false,
        ),
    ];
    for (case, step, holds) in rows {
        assert_eq!(forced(&two, "code 2", step).is_ok(), holds, "{case}");
    }
}

/// A root that was changed anywhere does not read.
#[test]
fn a_forged_root_does_not_read() {
    let start = founded();
    let root = moved(&start, "code 0", "my-laptop", "code 1").unwrap();
    let root = moved(&root, "code 1", "my-mini", "code 2").unwrap();
    let good: Value = serde_json::to_value(&root).unwrap();
    assert!(serde_json::from_value::<Root>(good.clone()).is_ok());
    let thief = id("thief").to_string();
    type Change = Box<dyn Fn(&mut Value)>;
    let changes: Vec<(&str, Change)> = vec![
        ("founder", {
            let t = thief.clone();
            Box::new(move |v| v["first"] = json!(t))
        }),
        (
            "founding key",
            Box::new(|v| v["owner"] = json!(public("thief"))),
        ),
        ("first of a move", {
            let t = thief.clone();
            Box::new(move |v| v["moves"][1]["first"] = json!(t))
        }),
        (
            "key of a move",
            Box::new(|v| v["moves"][0]["owner"] = json!(public("thief"))),
        ),
        ("number", Box::new(|v| v["moves"][1]["n"] = json!(9))),
        ("number 0", Box::new(|v| v["moves"][1]["n"] = json!(0))),
        ("time", Box::new(|v| v["moves"][1]["run"] = json!(""))),
        (
            "signature",
            Box::new(|v| v["moves"][1]["sig"] = v["moves"][0]["sig"].clone()),
        ),
        (
            "order",
            Box::new(|v| v["moves"].as_array_mut().unwrap().reverse()),
        ),
        (
            "a move left out",
            Box::new(|v| {
                v["moves"].as_array_mut().unwrap().remove(0);
            }),
        ),
        (
            "a move twice",
            Box::new(|v| {
                let last = v["moves"][1].clone();
                v["moves"].as_array_mut().unwrap().push(last);
            }),
        ),
        (
            "an old build's",
            Box::new(|v| *v = json!({"id": id(FIRST), "key": public(FIRST)})),
        ),
    ];
    for (case, change) in changes {
        let mut value = good.clone();
        change(&mut value);
        assert!(serde_json::from_value::<Root>(value).is_err(), "{case}");
    }
    // A move of another household, whose owner key is the same.
    let other = Root::found(id("their-mac"), public("code 0"));
    let theirs = moved(&other, "code 0", "thief", "code 1").unwrap();
    let mut mixed = serde_json::to_value(&start).unwrap();
    mixed["moves"] = serde_json::to_value(&theirs).unwrap()["moves"].clone();
    assert!(serde_json::from_value::<Root>(mixed).is_err());
}

/// What counts of two words, whichever is heard first. Each row: the two,
/// and the one that counts; None when they are two branches.
#[test]
fn the_longer_of_one_line_counts_and_two_branches_stay_apart() {
    let start = founded();
    let a = moved(&start, "code 0", "a", "code 1").unwrap();
    let after = moved(&a, "code 1", "b", "code 2").unwrap();
    let renewed = moved(&a, "code 1", "a", "code 2").unwrap();
    let rival = moved(&start, "code 0", "thief", "thief 1").unwrap();
    let mut far = rival.clone();
    for n in 1..9 {
        let (now, next) = (format!("thief {n}"), format!("thief {}", n + 1));
        far = moved(&far, &now, "thief", &next).unwrap();
    }
    let rows = [
        ("a move beats none", &start, &a, Some(&a), None),
        ("and what came after it", &start, &after, Some(&after), None),
        ("the longer of one line", &a, &after, Some(&after), None),
        ("two moves of one number", &a, &rival, None, Some(0)),
        ("however long the other is", &a, &far, None, Some(0)),
        ("they part later", &after, &renewed, None, Some(1)),
    ];
    for (case, one, other, counts, parts) in rows {
        assert_eq!(one.parts_at(other), parts, "{case}");
        for (mut held, heard) in [(one.clone(), other), (other.clone(), one)] {
            let was = held.clone();
            let learned = held.learn(heard);
            let Some(counts) = counts else {
                assert_eq!((learned, &held), (Learned::Fork, &was), "{case}");
                continue;
            };
            assert_eq!(&held, counts, "{case}");
            let expected = if was == *counts {
                Learned::Older
            } else {
                Learned::Newer
            };
            assert_eq!(learned, expected, "{case}");
            assert_eq!(held.learn(counts), Learned::Same, "{case}");
        }
    }
    let mut elsewhere = Root::found(id("their-mac"), public("code 0"));
    assert_eq!(elsewhere.learn(&a), Learned::Another);
    assert_eq!(elsewhere.parts_at(&a), None);
    assert_eq!(elsewhere.first(), &id("their-mac"));
}

/// The old code after a move: nothing it signs changes a device that heard
/// of the move, however many the thief makes.
#[test]
fn an_old_code_changes_no_device_that_heard_of_the_new_one() {
    let start = founded();
    let honest = moved(&start, "code 0", "my-laptop", "code 1").unwrap();
    for n in 0..200 {
        let theirs = moved(&start, "code 0", "thief", &format!("thief code {n}")).unwrap();
        let mut held = honest.clone();
        assert_eq!(held.learn(&theirs), Learned::Fork, "{n}");
        assert_eq!(held, honest, "{n}");
    }
}

#[test]
fn a_household_moves_a_bounded_number_of_times_and_a_root_has_a_maximum_size() {
    // The largest there is: every move but the first leaves the first
    // computer as it was, and so names its time.
    let mut root = founded();
    for n in 0..MAX_MOVES {
        assert_eq!(root.opens_with(&key(&format!("code {n}"))), Ok(()));
        root = moved(&root, &format!("code {n}"), "a", &format!("code {}", n + 1)).unwrap();
    }
    let bytes = text(&root).len();
    assert!(bytes <= MAX_ROOT_BYTES, "{bytes} > {MAX_ROOT_BYTES}");
    assert!(
        bytes > MAX_ROOT_BYTES * 95 / 100,
        "the bound is close: {bytes}"
    );
    assert_eq!(serde_json::from_str::<Root>(&text(&root)).unwrap(), root);
    let last = format!("code {MAX_MOVES}");
    assert_eq!(root.opens_with(&key(&last)), Err(NotMoved::Full));
    assert_eq!(moved(&root, &last, "c", "one more"), Err(NotMoved::Full));
    let n = u32::try_from(MAX_MOVES).unwrap() + 1;
    let more = forced(&root, &last, (n, "c", "one more", None));
    assert_eq!(more, Err(BadRoot::TooMany));
}

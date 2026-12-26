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

fn moved(root: &Root, code: &str, first: &str, next: Option<&str>) -> Result<Root, NotMoved> {
    let next = next.map(public);
    root.move_to(&key(code), &id(first), next.as_ref())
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
fn a_move_names_the_first_computer_and_the_key_from_then_on() {
    let start = founded();
    assert_eq!((start.first(), start.run()), (&id(FIRST), ""));
    let one = moved(&start, "code 0", "my-laptop", None).unwrap();
    assert_eq!(one.first(), &id("my-laptop"));
    assert_eq!(one.owner(), &public("code 0"));
    assert_eq!(one.id(), start.id(), "the household is the same");
    assert_eq!(one.run().len(), 22);
    // A new code alone: the first computer's time goes on.
    let two = moved(&one, "code 0", "my-laptop", Some("code 1")).unwrap();
    assert_eq!(two.first(), &id("my-laptop"));
    assert_eq!(two.run(), one.run());
    // The first one again, later: a new time.
    let three = moved(&two, "code 1", FIRST, None).unwrap();
    assert_eq!(three.first(), &id(FIRST));
    assert!(!three.run().is_empty() && three.run() != one.run());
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
            moved(&start, "code 9", "my-laptop", None),
            NotMoved::WrongKey,
        ),
        (
            "the first one's own key",
            moved(&start, FIRST, "my-laptop", None),
            NotMoved::WrongKey,
        ),
        (
            "no change",
            moved(&start, "code 0", FIRST, None),
            NotMoved::AlreadyFirst,
        ),
        (
            "an id that is no key",
            start.move_to(&key("code 0"), &DeviceId::new("x").unwrap(), None),
            NotMoved::NotAKey,
        ),
    ];
    for (case, made, why) in cases {
        assert_eq!(made, Err(why), "{case}");
    }
    let new_code = moved(&start, "code 0", FIRST, Some("code 1")).unwrap();
    assert_eq!(
        moved(&new_code, "code 0", "my-laptop", None),
        Err(NotMoved::OldKey)
    );
    // A key that was replaced does not come back.
    assert!(moved(&new_code, "code 1", FIRST, Some("code 0")).is_err());
}

/// A root that was changed anywhere does not read.
#[test]
fn a_forged_root_does_not_read() {
    let start = founded();
    let root = moved(&start, "code 0", "my-laptop", Some("code 1")).unwrap();
    let root = moved(&root, "code 1", "my-mini", None).unwrap();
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
    let theirs = moved(&other, "code 0", "thief", None).unwrap();
    let mut mixed = serde_json::to_value(&start).unwrap();
    mixed["moves"] = serde_json::to_value(&theirs).unwrap()["moves"].clone();
    assert!(serde_json::from_value::<Root>(mixed).is_err());
}

/// What counts of two words, whichever is heard first. Each row: the two,
/// and the one that counts.
#[test]
fn every_device_picks_the_same_whatever_it_hears_first() {
    let start = founded();
    let a = moved(&start, "code 0", "a", None).unwrap();
    let b = moved(&start, "code 0", "b", None).unwrap();
    let a_then_b = moved(&a, "code 0", "b", None).unwrap();
    let new_code = moved(&start, "code 0", "c", Some("code 1")).unwrap();
    let after = moved(&new_code, "code 1", "d", None).unwrap();
    let mut far = start.clone();
    for n in 0..9 {
        far = moved(
            &far,
            "code 0",
            if n % 2 == 0 { "thief" } else { "thief 2" },
            None,
        )
        .unwrap();
    }
    let tie = {
        let signer = public("code 0");
        let hash = |root: &Root| root.moves[0].hash(&root.id, &signer);
        if hash(&a) < hash(&b) {
            &a
        } else {
            &b
        }
    };
    let rows = [
        ("a move beats none", &start, &a, &a),
        ("the later number", &a_then_b, &b, &a_then_b),
        ("two of one number: the smaller hash", &a, &b, tie),
        (
            "a new code beats any number of the old one's",
            &far,
            &new_code,
            &new_code,
        ),
        ("and what came after it", &far, &after, &after),
        ("the longer of one line", &new_code, &after, &after),
    ];
    for (case, one, other, counts) in rows {
        for (mut held, heard) in [(one.clone(), other), (other.clone(), one)] {
            let was = held.clone();
            let learned = held.learn(heard);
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
    assert_eq!(elsewhere.first(), &id("their-mac"));
}

/// The old code after a new one was made: nothing it signs changes a device
/// that heard of the new code, not even a second "new code", and however
/// many the thief makes to find one that would sort first.
#[test]
fn an_old_code_changes_no_device_that_heard_of_the_new_one() {
    let start = founded();
    let honest = moved(&start, "code 0", "my-laptop", Some("code 1")).unwrap();
    for n in 0..200 {
        let theirs = moved(&start, "code 0", "thief", Some(&format!("thief code {n}"))).unwrap();
        let mut held = honest.clone();
        assert_eq!(held.learn(&theirs), Learned::Fork, "{n}");
        assert_eq!(held, honest, "{n}");
    }
}

#[test]
fn a_household_moves_a_bounded_number_of_times_and_a_root_has_a_maximum_size() {
    let mut root = founded();
    // Moves that keep the code take one place between them.
    for n in 0..300 {
        root = moved(&root, "code 0", if n % 2 == 0 { "a" } else { "b" }, None).unwrap();
    }
    assert_eq!(root.moves.len(), 1);
    root = founded();
    for n in 0..MAX_MOVES {
        assert!(root.may_move());
        root = moved(
            &root,
            &format!("code {n}"),
            if n % 2 == 0 { "a" } else { "b" },
            Some(&format!("code {}", n + 1)),
        )
        .unwrap();
    }
    assert!(!root.may_move());
    let last = format!("code {MAX_MOVES}");
    for next in [None, Some("one more")] {
        assert_eq!(moved(&root, &last, "c", next), Err(NotMoved::Full));
    }
    // The largest any holder of the key can make: every number and time at
    // its longest.
    let mut parts = Parts::from(founded());
    for n in 0..MAX_MOVES {
        let signer = key(&format!("code {n}"));
        let mut step = Move {
            n: u32::MAX,
            first: id("a"),
            owner: public(&format!("code {}", n + 1)),
            run: Some("r".repeat(RUN_CHARS)),
            sig: String::new(),
        };
        let input = step.input(root.id(), &PublicKey::of(&signer));
        step.sig = hushall_auth::b64(&signer.sign(&input));
        parts.moves.push(step);
    }
    let largest = Root::try_from(parts.clone()).unwrap();
    let bytes = text(&largest).len();
    assert!(bytes <= MAX_ROOT_BYTES, "{bytes} > {MAX_ROOT_BYTES}");
    assert!(
        bytes > MAX_ROOT_BYTES * 95 / 100,
        "the bound is close: {bytes}"
    );
    parts.moves.push(parts.moves[0].clone());
    assert_eq!(Root::try_from(parts), Err(BadRoot::TooMany));
    // At the last number a move that keeps the key could not win any more;
    // a new code still can.
    let mut end = Parts::from(founded());
    let mut step = Move {
        n: u32::MAX,
        first: id("a"),
        owner: public("code 0"),
        run: None,
        sig: String::new(),
    };
    let input = step.input(founded().id(), &public("code 0"));
    step.sig = hushall_auth::b64(&key("code 0").sign(&input));
    end.moves.push(step);
    let end = Root::try_from(end).unwrap();
    assert_eq!(moved(&end, "code 0", "b", None), Err(NotMoved::Full));
    let on = moved(&end, "code 0", "b", Some("code 1")).unwrap();
    let mut held = end.clone();
    assert_eq!(held.learn(&on), Learned::Newer);
}

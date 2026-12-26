use super::*;
use hushall::testkit::{id, key, owner, public, root_of};

fn moved(root: &Root, code: &RecordKey, first: &str, next: &str) -> Root {
    root.move_to(code, &id(first), &public(next)).unwrap()
}

#[test]
fn a_device_keeps_a_few_other_branches_until_its_person_settles_them() {
    let start = root_of(&id("my-mac"));
    let code = owner(id("my-mac").as_str());
    let held = moved(&start, &code, "my-laptop", "code 1");
    let mut rivals = Rivals::default();
    for no_rival in [&start, &held, &root_of(&id("their-mac"))] {
        rivals.note(&held, no_rival);
    }
    rivals.note(&held, &moved(&held, &key("code 1"), "my-mini", "code 2"));
    assert!(rivals.is_empty(), "all of one line, or another group's");

    let rival = moved(&start, &code, "thief", "thief 1");
    let longer = moved(&rival, &key("thief 1"), "thief", "thief 2");
    rivals.note(&held, &rival);
    rivals.note(&held, &longer);
    rivals.note(&held, &rival);
    assert_eq!(
        rivals.against(&held).collect::<Vec<_>>(),
        [&longer],
        "one branch once, at its longest"
    );
    for n in 0..20 {
        let more = moved(&start, &code, "thief", &format!("more {n}"));
        rivals.note(&held, &more);
    }
    assert_eq!(rivals.against(&held).count(), MAX_RIVALS);
    let text = serde_json::to_string(&rivals).unwrap();
    assert!(text.len() <= MAX_RIVALS_BYTES);
    assert_eq!(serde_json::from_str::<Rivals>(&text).unwrap(), rivals);

    // The person's code owns the branch followed: settled for good.
    assert_eq!(owned(&key("code 1"), &held, &rivals).as_ref(), Some(&held));
    assert_eq!(
        owned(&key("thief 2"), &held, &rivals).as_ref(),
        Some(&longer)
    );
    assert_eq!(owned(&key("thief 1"), &held, &rivals), None, "used up");
    rivals.settle(&held);
    rivals.note(&held, &longer);
    assert_eq!(rivals.against(&held).count(), 0);
    // A branch that parts after it is news again.
    let on = moved(&held, &key("code 1"), "my-mini", "code 2");
    let part = moved(&held, &key("code 1"), "thief", "thief 9");
    rivals.note(&on, &part);
    assert_eq!(rivals.against(&on).collect::<Vec<_>>(), [&part]);
}

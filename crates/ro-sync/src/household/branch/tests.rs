use super::*;
use hushall::testkit::{id, key, owner, root_of};

fn moved(root: &Root, code: &RecordKey, first: &str, next: &str) -> Root {
    root.move_to(code, &id(first), &key(next)).unwrap()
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

/// What the first computer of another branch says of its place is kept beside
/// that branch, its newest word alone, and goes when the branch goes on to
/// another computer or its person settled it. No other computer's word is, nor
/// one that somebody else signed.
#[test]
fn a_branch_keeps_where_its_first_computer_listens() {
    let start = root_of(&id("my-mac"));
    let code = owner(id("my-mac").as_str());
    let held = moved(&start, &code, "my-laptop", "code 1");
    let rival = moved(&start, &code, "my-studio", "code 2");
    let says = |as_: &str, by: &str, listen: serde_json::Value, wall_ms| {
        let at = hushall::testkit::at(wall_ms, 0, by);
        let key = hushall::Key::Device(id(by), hushall::DeviceField::Listen);
        let label = crate::auth::SCHEME.record_label;
        let record = hushall::testkit::signer(as_).sign(label, start.id(), key, listen, at);
        relink::passed_on(&start, vec![serde_json::json!(record)])
    };
    let one = |as_: &str, by: &str, at: &str, n| says(as_, by, serde_json::json!([at]), n);
    let mut rivals = Rivals::default();
    rivals.note(&held, &rival);
    rivals.hear(&one("my-mini", "my-mini", "100.64.0.3", 5));
    rivals.hear(&one("my-mini", "my-studio", "100.64.9.9", 9));
    assert!(rivals.words_of(&rival).is_empty());
    let newest = one("my-studio", "my-studio", "100.64.0.5", 7);
    for words in [
        one("my-studio", "my-studio", "100.64.0.4", 6),
        newest.clone(),
        one("my-studio", "my-studio", "100.64.0.4", 6),
    ] {
        rivals.hear(&words);
    }
    assert_eq!(rivals.words_of(&rival), newest);
    // As long as a word may be: it fits, and is read back.
    let most = serde_json::json!(vec!["x".repeat(251); relink::MAX_LISTEN - 1]);
    let mut most = most.as_array().unwrap().clone();
    most.push("100.64.0.6".into());
    let long = says("my-studio", "my-studio", most.into(), u64::MAX);
    rivals.hear(&long);
    let text = serde_json::to_string(&rivals).unwrap();
    assert!(text.len() <= MAX_RIVALS_BYTES / MAX_RIVALS);
    let mut rivals: Rivals = serde_json::from_str(&text).unwrap();
    assert_eq!(rivals.words_of(&rival), long);

    let mut settled = rivals.clone();
    settled.settle(&held);
    assert!(settled.words_of(&rival).is_empty());
    rivals.note(&held, &moved(&rival, &key("code 2"), "my-mini", "code 3"));
    rivals.hear(&[]);
    assert!(rivals.words_of(&rival).is_empty());
}

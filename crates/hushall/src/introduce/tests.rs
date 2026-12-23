use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::testkit::{id, signer, Kit};
use crate::{DeviceField, Hlc, Key};

/// An id as plain text, for what travels.
fn plain(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

/// A household as Studio keeps it: Studio, Air and Cloud are computers,
/// the iPhone and iPad phones; Old was removed.
fn household() -> Household {
    let mut hlc = Hlc::default();
    let mut household = Kit::new("studio").household("studio");
    let mut now = 1_000;
    let mut put = |household: &mut Household, key: Key, value| {
        now += 1;
        household
            .write_as(&signer("studio"), &mut hlc, now, key, value)
            .unwrap();
    };
    for (device, kind) in [
        ("studio", "mac"),
        ("air", "mac"),
        ("cloud", "linux"),
        ("iphone", "iPhone"),
        ("ipad", "iPad"),
        ("old", "mac"),
        ("gone", "mac"),
    ] {
        put(
            &mut household,
            Key::Device(id(device), DeviceField::Joined),
            json!({ "kind": kind }),
        );
        put(
            &mut household,
            Key::Device(id(device), DeviceField::Label),
            json!({ "kind": kind }),
        );
    }
    put(
        &mut household,
        Key::Device(id("old"), DeviceField::Removed),
        json!(true),
    );
    household.merge([Kit::new("studio").leave("gone", 5_000)]);
    assert!(household.is_removed(&id("gone")));
    household
}

fn computer(device: &Device) -> bool {
    matches!(device.shown_kind(), Some("mac" | "windows" | "linux"))
}

fn pairs(list: &[(&str, &str)]) -> BTreeSet<Pair> {
    list.iter()
        .map(|(x, y)| Pair::new(id(x), id(y)).unwrap())
        .collect()
}

#[test]
fn a_pair_has_one_order_and_knows_its_sides() {
    let pair = Pair::new(plain("phone"), plain("air")).unwrap();
    assert_eq!(Some(pair.clone()), Pair::new(plain("air"), plain("phone")));
    assert_eq!((pair.a(), pair.b()), (&plain("air"), &plain("phone")));
    assert!(pair.has(&plain("air")) && !pair.has(&plain("studio")));
    assert_eq!(pair.other(&plain("air")), Some(&plain("phone")));
    assert_eq!(pair.other(&plain("studio")), None);
    assert_eq!(Pair::new(plain("air"), plain("air")), None);
}

#[test]
fn the_introducer_pairs_each_phone_with_each_other_computer_it_links() {
    let household = household();
    let studio = id("studio");
    let phone_and_computer = |x: &Device, y: &Device| computer(x) != computer(y);
    let direct = |list: &[&str]| list.iter().map(|d| id(d)).collect::<BTreeSet<_>>();
    type Case<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);
    let cases: [Case<'_>; 8] = [
        ("nobody linked", &[], &[]),
        ("one phone alone", &["iphone"], &[]),
        (
            "a phone and a computer",
            &["iphone", "air"],
            &[("iphone", "air")],
        ),
        (
            "two phones and two computers: four pairs, no phone pair, no computer pair",
            &["iphone", "ipad", "air", "cloud"],
            &[
                ("iphone", "air"),
                ("iphone", "cloud"),
                ("ipad", "air"),
                ("ipad", "cloud"),
            ],
        ),
        ("itself is never paired", &["studio", "iphone"], &[]),
        (
            "a computer that left is never paired again",
            &["gone", "iphone"],
            &[],
        ),
        ("a removed device is never paired", &["old", "iphone"], &[]),
        (
            "a device not in the household is never paired",
            &["stranger", "iphone"],
            &[],
        ),
    ];
    for (case, linked, expected) in cases {
        assert_eq!(
            wanted(&household, &studio, &direct(linked), phone_and_computer),
            pairs(expected),
            "{case}"
        );
        // Another computer introduces no one, whoever it links.
        assert!(wanted(&household, &id("air"), &direct(linked), phone_and_computer).is_empty());
    }
}

#[test]
fn a_box_label_names_its_introduction_and_both_sides() {
    let label = seal_label("i1", &plain("iphone"), &plain("air"));
    assert_eq!(label, "hushall introduction v1 i1 iphone air");
    assert_ne!(label, seal_label("i1", &plain("air"), &plain("iphone")));
    assert_ne!(label, seal_label("i2", &plain("iphone"), &plain("air")));
}

#[test]
fn a_device_takes_only_an_introduction_from_the_first_computer_to_a_member() {
    let household = household();
    let (me, studio) = (id("iphone"), id("studio"));
    let introduction = |id_text: &str, with: &str, by: &str| Introduction {
        id: id_text.into(),
        with: id(with),
        by: id(by),
        sealed: String::new(),
    };
    let cases = [
        (
            "a computer it can know",
            introduction("i1", "air", "studio"),
            Ok(()),
        ),
        (
            "an id that is no id",
            introduction("i 1", "air", "studio"),
            Err(Declined::BadId),
        ),
        (
            "one that names another introducer",
            introduction("i1", "air", "cloud"),
            Err(Declined::NotFromIntroducer),
        ),
        (
            "itself",
            introduction("i1", "iphone", "studio"),
            Err(Declined::ToItself),
        ),
        (
            "a device that left",
            introduction("i1", "gone", "studio"),
            Err(Declined::Removed),
        ),
        (
            "a removed device",
            introduction("i1", "old", "studio"),
            Err(Declined::Removed),
        ),
        (
            "a device never seen",
            introduction("i1", "stranger", "studio"),
            Err(Declined::Unknown),
        ),
    ];
    for (case, given, expected) in cases {
        assert_eq!(check(&household, &me, &studio, &given), expected, "{case}");
    }
    // Another computer that stands introduces no one.
    let from_air = introduction("i1", "cloud", "air");
    assert_eq!(
        check(&household, &me, &id("air"), &from_air),
        Err(Declined::NotFirst)
    );
}

#[test]
fn an_introduction_travels_as_plain_json_and_reads_back() {
    let introduction = Introduction {
        id: "i1".into(),
        with: plain("air"),
        by: plain("studio"),
        sealed: "AAAA".into(),
    };
    let text = serde_json::to_string(&introduction).unwrap();
    assert_eq!(
        text,
        r#"{"id":"i1","with":"air","by":"studio","sealed":"AAAA"}"#
    );
    assert_eq!(
        serde_json::from_str::<Introduction>(&text).unwrap(),
        introduction
    );
    // A later build may add fields: this one reads past them.
    let later = r#"{"id":"i1","with":"air","by":"studio","sealed":"AAAA","note":"x"}"#;
    assert_eq!(
        serde_json::from_str::<Introduction>(later).unwrap(),
        introduction
    );
}

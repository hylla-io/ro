use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::testkit::{public, signer, Kit};
use crate::{DeviceField, Hlc, Key};

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

/// A household as Studio keeps it: Studio, Air and Cloud are computers,
/// the iPhone and iPad phones; Old was removed.
fn household() -> Household {
    let studio = id("studio");
    let mut hlc = Hlc::default();
    let mut household = Kit::new("studio").household("studio");
    let mut now = 1_000;
    let mut put = |household: &mut Household, key: Key, value| {
        now += 1;
        household
            .write_as(&signer(studio.as_str()), &mut hlc, now, key, value)
            .unwrap();
    };
    for (device, kind) in [
        ("studio", "mac"),
        ("air", "mac"),
        ("cloud", "linux"),
        ("iphone", "iPhone"),
        ("ipad", "iPad"),
        ("old", "mac"),
    ] {
        put(
            &mut household,
            Key::Device(id(device), DeviceField::Joined),
            json!({"key": public(device), "kind": kind, "admits": kind == "mac"}),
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
    let pair = Pair::new(id("phone"), id("air")).unwrap();
    assert_eq!(Some(pair.clone()), Pair::new(id("air"), id("phone")));
    assert_eq!((pair.a(), pair.b()), (&id("air"), &id("phone")));
    assert!(pair.has(&id("air")) && !pair.has(&id("studio")));
    assert_eq!(pair.other(&id("air")), Some(&id("phone")));
    assert_eq!(pair.other(&id("studio")), None);
    assert_eq!(Pair::new(id("air"), id("air")), None);
}

#[test]
fn the_introducer_pairs_each_phone_with_each_other_computer_it_links() {
    let household = household();
    let studio = id("studio");
    let phone_and_computer = |x: &Device, y: &Device| computer(x) != computer(y);
    let direct = |list: &[&str]| list.iter().map(|d| id(d)).collect::<BTreeSet<_>>();
    type Case<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);
    let cases: [Case<'_>; 7] = [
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
    }
}

#[test]
fn a_box_label_names_its_introduction_and_both_sides() {
    let label = seal_label("i1", &id("iphone"), &id("air"));
    assert_eq!(label, "hushall introduction v1 i1 iphone air");
    assert_ne!(label, seal_label("i1", &id("air"), &id("iphone")));
    assert_ne!(label, seal_label("i2", &id("iphone"), &id("air")));
}

#[test]
fn a_device_takes_only_an_introduction_from_its_introducer_to_a_member() {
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
}

#[test]
fn an_introduction_travels_as_plain_json_and_reads_back() {
    let introduction = Introduction {
        id: "i1".into(),
        with: id("air"),
        by: id("studio"),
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

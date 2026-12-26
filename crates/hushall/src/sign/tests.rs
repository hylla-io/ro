use serde_json::json;

use super::*;
use crate::{Stamp, Thing};

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// RFC 8032's first test seed.
const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";

/// Fixed bytes in, fixed signing input and signature out, computed apart
/// from this code (Node's crypto, OpenSSL's Ed25519), so two platforms sign
/// and check the same bytes. A change here breaks every device's records.
#[test]
fn the_signing_input_and_signature_match_their_fixed_vectors() {
    let key = Key::Runner(Thing::new("room.agent", "work").unwrap());
    // Members out of order, a non-ASCII string with a line break and a
    // quote, a null, a negative number: canonical JSON sorts and escapes.
    let value = json!({"b": 1, "a": [true, null, "ä\n\"x"], "c": {"z": -2, "y": "é"}});
    let at = Stamp {
        wall_ms: 1_766_400_000_000,
        n: 7,
        by: DeviceId::new("studio").unwrap(),
    };
    let signer = Signer::new(
        at.by.clone(),
        hushall_auth::RecordKey::from_seed(&unhex(SEED)).unwrap(),
    );
    // Any 32 bytes are a household's id here: the vector was made with these.
    let house = HouseholdId::of_bytes(*signer.public().as_bytes());
    let input = signing_input("hushall test record v1", &house, &key, &value, &at);
    assert_eq!(
        input,
        unhex("0000001668757368616c6c2074657374207265636f726420763100000020d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a0000001672756e6e65722f726f6f6d2e6167656e742f776f726b000000377b2261223a5b747275652c6e756c6c2c22c3a45c6e5c2278225d2c2262223a312c2263223a7b2279223a22c3a9222c227a223a2d327d7d0000019b45a50000000000070000000673747564696f")
    );
    let record = signer.sign(
        "hushall test record v1",
        &house,
        key.clone(),
        value.clone(),
        at.clone(),
    );
    assert_eq!(
        record.sig.as_deref(),
        Some("7X4BBwoJTAeLV6GSbvS6XRWtLy7kRaM-NpjwO3HCK8n9Ia35iXuSTWTBvHWrsQLFAZz96BHtLbV7uZQ-H8hyBw")
    );
    assert!(signed_by(
        "hushall test record v1",
        &house,
        &record,
        &signer.public()
    ));
    // The same value with its members in another order signs the same.
    let reordered: Value =
        serde_json::from_str(r#"{"c":{"y":"é","z":-2},"a":[true,null,"ä\n\"x"],"b":1}"#).unwrap();
    assert_eq!(
        signing_input("hushall test record v1", &house, &key, &reordered, &at),
        input
    );
    // Another label, household, key, value, time, counter or writer is
    // another input.
    let other_at = |f: fn(&mut Stamp)| {
        let mut at = at.clone();
        f(&mut at);
        signing_input("hushall test record v1", &house, &key, &value, &at)
    };
    assert_ne!(signing_input("other", &house, &key, &value, &at), input);
    let elsewhere = HouseholdId::of_bytes([7; 32]);
    assert_ne!(
        signing_input("hushall test record v1", &elsewhere, &key, &value, &at),
        input
    );
    assert_ne!(
        signing_input("hushall test record v1", &house, &Key::Usual, &value, &at),
        input
    );
    assert_ne!(
        signing_input("hushall test record v1", &house, &key, &json!(1), &at),
        input
    );
    assert_ne!(other_at(|at| at.wall_ms += 1), input);
    assert_ne!(other_at(|at| at.n += 1), input);
    assert_ne!(other_at(|at| at.by = DeviceId::new("air").unwrap()), input);
    // A record signed under one label, or for one household, does not
    // check under another.
    assert!(!signed_by("other", &house, &record, &signer.public()));
    assert!(!signed_by(
        "hushall test record v1",
        &elsewhere,
        &record,
        &signer.public()
    ));
}

/// A statement checks only for its own label, parts and key, and is never
/// a record's bytes.
/// A record is its writer's word only as that device signed it, in that
/// household and under that label.
#[test]
fn a_record_is_its_writers_word_alone() {
    let kit = crate::testkit::Kit::new("my-mac");
    let key = Key::Device(crate::testkit::id("my-laptop"), crate::DeviceField::Listen);
    let at = crate::testkit::at(5, 0, "my-laptop");
    let own = kit.signed(key.clone(), json!(["100.64.0.2"]), at.clone());
    let (label, root) = (kit.trust("my-mac").label, kit.root());
    let holds = |record: &Record, label: &str, household| {
        Proven::check(label, household, record.clone()).map_err(|unproven| unproven.why)
    };
    let proven = holds(&own, label, root.id()).unwrap();
    assert_eq!((proven.record(), proven.household()), (&own, root.id()));
    let forged = Err(Refused::Forged);
    assert_eq!(holds(&own, "another label", root.id()), forged);
    let elsewhere = crate::testkit::Kit::new("a stranger").root();
    assert_eq!(holds(&own, label, elsewhere.id()), forged);
    let mut changed = own.clone();
    changed.value = json!(["100.64.9.9"]);
    assert_eq!(holds(&changed, label, root.id()), forged);
    let mut bare = own;
    bare.sig = None;
    assert_eq!(holds(&bare, label, root.id()), Err(Refused::Unsigned));
    let by_another = kit.signed_as("thief", key, json!(["100.64.0.2"]), at);
    assert_eq!(holds(&by_another, label, root.id()), forged);
}

#[test]
fn a_statement_counts_for_its_own_parts_alone() {
    let key = |seed: u8| hushall_auth::RecordKey::from_seed(&[seed; 32]).unwrap();
    let signer = Signer::of(key(1));
    let said = signer.state("answer", &[b"nonce", b"asker"]);
    let public = signer.public();
    assert!(public.stated("answer", &[b"nonce", b"asker"], &said));
    let others: [(&str, &[&[u8]]); 5] = [
        ("other", &[b"nonce", b"asker"]),
        ("answer", &[b"nonce", b"other"]),
        ("answer", &[b"nonceasker"]),
        ("answer", &[b"nonc", b"easker"]),
        ("answer", &[b"nonce", b"asker", b""]),
    ];
    for (label, parts) in others {
        assert!(!public.stated(label, parts, &said), "{label} {parts:?}");
    }
    assert!(!Signer::of(key(2))
        .public()
        .stated("answer", &[b"nonce", b"asker"], &said));
    assert!(!public.stated("answer", &[b"nonce", b"asker"], "not base64!"));
}

#[test]
fn a_public_key_travels_as_base64_and_a_signer_hides_its_seed() {
    let key = hushall_auth::RecordKey::from_seed(&unhex(SEED)).unwrap();
    let signer = Signer::new(DeviceId::new("studio").unwrap(), key);
    let public = signer.public();
    let text = serde_json::to_string(&public).unwrap();
    assert_eq!(text, "\"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo\"");
    assert_eq!(serde_json::from_str::<PublicKey>(&text).unwrap(), public);
    assert!(serde_json::from_str::<PublicKey>("\"AAAA\"").is_err());
    assert!(PublicKey::parse("not base64!").is_none());
    let shown = format!("{signer:?}");
    assert!(shown.contains("studio") && !shown.contains("nWGx"));
}

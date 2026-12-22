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
    // quote, a null, a negative fraction: canonical JSON sorts and escapes.
    let value = json!({"b": 1, "a": [true, null, "ä\n\"x"], "c": {"z": -2.5, "y": "é"}});
    let at = Stamp {
        wall_ms: 1_766_400_000_000,
        n: 7,
        by: DeviceId::new("studio").unwrap(),
    };
    let input = signing_input("hushall test record v1", &key, &value, &at);
    assert_eq!(
        input,
        unhex("0000001668757368616c6c2074657374207265636f72642076310000001672756e6e65722f726f6f6d2e6167656e742f776f726b000000397b2261223a5b747275652c6e756c6c2c22c3a45c6e5c2278225d2c2262223a312c2263223a7b2279223a22c3a9222c227a223a2d322e357d7d0000019b45a50000000000070000000673747564696f")
    );
    let signer = Signer::new(
        at.by.clone(),
        hushall_auth::RecordKey::from_seed(&unhex(SEED)).unwrap(),
    );
    let record = signer.sign(
        "hushall test record v1",
        key.clone(),
        value.clone(),
        at.clone(),
    );
    assert_eq!(
        record.sig.as_deref(),
        Some("GSyzswYsLZkDqtxLGLBp1X7MIHxd5XTQhL1Q54t7IsRXzda8CQ2hBNO4_bLrYavZHdo4ODttTSMAtwQAzxvnDg")
    );
    assert!(signed_by(
        "hushall test record v1",
        &record,
        &signer.public()
    ));
    // The same value with its members in another order signs the same.
    let reordered: Value =
        serde_json::from_str(r#"{"c":{"y":"é","z":-2.5},"a":[true,null,"ä\n\"x"],"b":1}"#).unwrap();
    assert_eq!(
        signing_input("hushall test record v1", &key, &reordered, &at),
        input
    );
    // Another label, key, value, time, counter or writer is another input.
    let other_at = |f: fn(&mut Stamp)| {
        let mut at = at.clone();
        f(&mut at);
        signing_input("hushall test record v1", &key, &value, &at)
    };
    assert_ne!(signing_input("other", &key, &value, &at), input);
    assert_ne!(
        signing_input("hushall test record v1", &Key::Usual, &value, &at),
        input
    );
    assert_ne!(
        signing_input("hushall test record v1", &key, &json!(1), &at),
        input
    );
    assert_ne!(other_at(|at| at.wall_ms += 1), input);
    assert_ne!(other_at(|at| at.n += 1), input);
    assert_ne!(other_at(|at| at.by = DeviceId::new("air").unwrap()), input);
    // A record signed under one label does not check under another.
    assert!(!signed_by("other", &record, &signer.public()));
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

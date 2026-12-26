use super::*;

/// A scheme no application uses, so these tests hold no application's words.
const TEST: Scheme = Scheme {
    code_label: "test code v1",
    key_label: "test key v1",
    record_label: "test record v1",
    headers: Headers {
        device: "x-test-device",
        ts: "x-test-ts",
        nonce: "x-test-nonce",
        sig: "x-test-sig",
    },
};

/// A case name, then the secret, method, path, time, nonce and body.
type SignedParts<'a> = (&'a str, &'a [u8], &'a str, &'a str, i64, &'a str, &'a [u8]);

/// Known answers computed apart from this code, with Python's `hmac` and
/// `hashlib` modules. An application's own vectors (its labels) live
/// beside its scheme.
#[test]
fn signatures_match_their_known_answers() {
    let seven = [7u8; SECRET_BYTES];
    let counting: [u8; SECRET_BYTES] = std::array::from_fn(|i| i as u8);
    let cases: [(SignedParts<'_>, &str); 3] = [
        (
            ("post", &seven, "POST", "/v1/sync", 1000, "n1", b"{}"),
            "zjDsd2ScFXFBuwdps5DfOoKkdDsSelO1nGFe4HyFIak",
        ),
        (
            (
                "reply",
                &seven,
                REPLY_METHOD,
                "/v1/state?since=3",
                1_766_400_000,
                "AQEBAQEBAQEBAQEBAQEBAQ",
                "{\"name\":\"Bärbar dator\"}".as_bytes(),
            ),
            "6s93VxL2nK_z5MCLinTmsoz7x0VLo6fzDUkAwilIDb0",
        ),
        (
            ("empty", &counting, "GET", "/v1/hello", -5, "", b""),
            "EY7asI5bymZTPYme70Mmf2tFTsAHOs0JzUI3uO_3zqY",
        ),
    ];
    for ((name, secret, method, path, ts, nonce, body), want) in cases {
        let sig = sign(secret, method, path, ts, nonce, body);
        assert_eq!(sig, want, "{name}");
        assert!(
            verify(secret, method, path, ts, nonce, body, &sig),
            "{name}"
        );
    }
}

/// Head signatures: known answers computed apart with Python's `hmac`
/// module; each signed part changes the signature; and neither a head
/// signature nor a request signature stands for the other.
#[test]
fn head_signatures_match_their_known_answers_and_bind_every_part() {
    let seven = [7u8; SECRET_BYTES];
    let counting: [u8; SECRET_BYTES] = std::array::from_fn(|i| i as u8);
    let head = sign_head(&seven, "POST", "/v1/sync", 1000, "n1", 16_385);
    assert_eq!(head, "H1M-7wbBZc6dY4o9o8IAXj5FRNBNLWT0wRxViLoOmnM");
    assert_eq!(
        sign_head(&counting, "GET", "/v1/hello", -5, "", 0),
        "9s0Ug2U9Zg_jDqbttUdU2lBBkhtUoiRdPw26wh7UaU4"
    );
    assert!(verify_head(
        &seven, "POST", "/v1/sync", 1000, "n1", 16_385, &head
    ));
    type HeadParts<'a> = (&'a str, &'a [u8], &'a str, &'a str, i64, &'a str, u64);
    let cases: [HeadParts<'_>; 6] = [
        ("secret", &counting, "POST", "/v1/sync", 1000, "n1", 16_385),
        ("method", &seven, "PUT", "/v1/sync", 1000, "n1", 16_385),
        ("path", &seven, "POST", "/v1/state", 1000, "n1", 16_385),
        ("time", &seven, "POST", "/v1/sync", 1001, "n1", 16_385),
        ("nonce", &seven, "POST", "/v1/sync", 1000, "n2", 16_385),
        ("length", &seven, "POST", "/v1/sync", 1000, "n1", 16_386),
    ];
    for (name, secret, method, path, ts, nonce, length) in cases {
        assert!(
            !verify_head(secret, method, path, ts, nonce, length, &head),
            "{name}"
        );
    }
    assert!(!verify_head(
        &seven,
        "POST",
        "/v1/sync",
        1000,
        "n1",
        16_385,
        "not base64!"
    ));
    // The two signatures never stand for each other.
    let body_sig = sign(&seven, "POST", "/v1/sync", 1000, "n1", b"");
    assert_ne!(
        body_sig,
        sign_head(&seven, "POST", "/v1/sync", 1000, "n1", 0)
    );
    assert!(!verify_head(
        &seven, "POST", "/v1/sync", 1000, "n1", 0, &body_sig
    ));
    assert!(!verify(&seven, "POST", "/v1/sync", 1000, "n1", b"", &head));
}

#[test]
fn the_pairing_code_and_device_key_follow_the_scheme_labels() {
    let secret = [7u8; SECRET_BYTES];
    let share = b64(&[1u8; SHARE_BYTES]);
    let value = b64(&[2u8; SHARE_BYTES]);
    assert_eq!(
        pairing_code(&TEST, &secret, "device-1", &share, &value),
        "185184"
    );
    assert_eq!(
        b64(&*linked_secret(&TEST, &secret, "device-1", &share, &value)),
        "gotjziHjnAnH1z9-bZ6p7G25S2JEvVrC8oyODRq9udU"
    );
    // Another label is another code and another key.
    let other = Scheme {
        code_label: "test code v2",
        key_label: "test key v2",
        ..TEST
    };
    assert_ne!(
        pairing_code(&other, &secret, "device-1", &share, &value),
        "185184"
    );
    assert_ne!(
        *linked_secret(&other, &secret, "device-1", &share, &value),
        *linked_secret(&TEST, &secret, "device-1", &share, &value)
    );
    // Every part changes the code.
    let third = b64(&[3u8; SHARE_BYTES]);
    for (name, code) in [
        (
            "secret",
            pairing_code(&TEST, &[8u8; SECRET_BYTES], "device-1", &share, &value),
        ),
        (
            "device",
            pairing_code(&TEST, &secret, "device-2", &share, &value),
        ),
        (
            "share",
            pairing_code(&TEST, &secret, "device-1", &third, &value),
        ),
        (
            "value",
            pairing_code(&TEST, &secret, "device-1", &share, &third),
        ),
    ] {
        assert_ne!(code, "185184", "{name}");
        assert_eq!(code.len(), CODE_DIGITS, "{name}");
    }
    assert_eq!(spaced_code("472915"), "472 915");
    assert_eq!(spaced_code("12"), "12");
    assert!(valid_share(&share));
    assert!(!valid_share("AQEB"));
    assert!(!valid_share("not base64!"));
}

#[test]
fn signature_binds_every_signed_part() {
    let secret = [7u8; SECRET_BYTES];
    let sig = sign(&secret, "POST", "/v1/sync", 1000, "n1", b"{}");
    assert!(verify(&secret, "POST", "/v1/sync", 1000, "n1", b"{}", &sig));
    let cases: [SignedParts<'_>; 6] = [
        (
            "secret",
            &[8u8; SECRET_BYTES],
            "POST",
            "/v1/sync",
            1000,
            "n1",
            b"{}",
        ),
        ("method", &secret, "GET", "/v1/sync", 1000, "n1", b"{}"),
        ("path", &secret, "POST", "/v1/hello", 1000, "n1", b"{}"),
        ("time", &secret, "POST", "/v1/sync", 1001, "n1", b"{}"),
        ("nonce", &secret, "POST", "/v1/sync", 1000, "n2", b"{}"),
        ("body", &secret, "POST", "/v1/sync", 1000, "n1", b"{ }"),
    ];
    for (name, secret, method, path, ts, nonce, body) in cases {
        assert!(
            !verify(secret, method, path, ts, nonce, body, &sig),
            "{name}"
        );
    }
    assert!(!verify(
        &secret,
        "POST",
        "/v1/sync",
        1000,
        "n1",
        b"{}",
        "not base64!"
    ));
}

#[test]
fn timestamps_outside_the_window_are_stale() {
    let cases = [
        (1000, 1000, true),
        (880, 1000, true),
        (879, 1000, false),
        (1120, 1000, true),
        (1121, 1000, false),
        (i64::MIN, 1000, false),
        (i64::MAX, -1, false),
    ];
    for (ts, now, fresh) in cases {
        assert_eq!(timestamp_fresh(ts, now), fresh, "ts {ts} now {now}");
    }
}

#[test]
fn replayed_signatures_are_refused_inside_the_window() {
    let mut guard = ReplayGuard::default();
    assert!(guard.admit("a", 1000, 1000));
    assert!(!guard.admit("a", 1000, 1100));
    assert!(guard.admit("b", 1000, 1100));
    assert!(guard.admit("a", 1000, 1000 + 2 * MAX_CLOCK_SKEW_SECS + 1));
}

#[test]
fn the_replay_guard_forgets_the_oldest_past_its_limit() {
    let mut guard = ReplayGuard::default();
    for i in 0..MAX_REMEMBERED_SIGNATURES {
        assert!(guard.admit(&format!("s{i}"), 1000 + i as i64 % 100, 1100));
    }
    assert!(guard.admit("one more", 1100, 1100));
    assert_eq!(guard.seen.len(), MAX_REMEMBERED_SIGNATURES);
    assert!(!guard.admit("one more", 1100, 1100));
}

#[test]
fn ids_are_random_and_url_safe() {
    let a = new_id().unwrap();
    let b = new_id().unwrap();
    assert_ne!(a, b);
    assert_eq!(a.len(), 22);
    assert_eq!(unb64(&a).map(|bytes| bytes.len()), Some(ID_BYTES));
}

#[test]
fn a_sealed_box_opens_only_with_its_key_and_label() {
    let key = [9u8; SECRET_BYTES];
    let plain = b"a pair secret";
    let sealed = seal(&key, "introduction v1", plain).unwrap();
    assert_eq!(sealed.len(), plain.len() + SEAL_OVERHEAD);
    assert!(!sealed.windows(plain.len()).any(|w| w == plain));
    assert_eq!(
        open(&key, "introduction v1", &sealed)
            .as_deref()
            .map(Vec::as_slice),
        Some(&plain[..])
    );
    // Two seals of one message differ: each has its own nonce.
    assert_ne!(seal(&key, "introduction v1", plain).unwrap(), sealed);
    assert!(open(&[8u8; SECRET_BYTES], "introduction v1", &sealed).is_none());
    assert!(open(&key, "introduction v2", &sealed).is_none());
    for at in [0, SEAL_NONCE_BYTES, sealed.len() - 1] {
        let mut changed = sealed.clone();
        changed[at] ^= 1;
        assert!(
            open(&key, "introduction v1", &changed).is_none(),
            "byte {at}"
        );
    }
    assert!(open(&key, "introduction v1", &sealed[..SEAL_OVERHEAD - 1]).is_none());
    assert!(open(&key, "introduction v1", &[]).is_none());
    let empty = seal(&key, "introduction v1", b"").unwrap();
    assert_eq!(
        open(&key, "introduction v1", &empty)
            .as_deref()
            .map(Vec::len),
        Some(0)
    );
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// RFC 8032, section 7.1, test 1: a record key from a known seed makes the
/// known public half and signature, so every platform signs alike.
#[test]
fn a_record_key_matches_the_rfc_8032_known_answer() {
    let seed = unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
    let public = unhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let want = unhex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    );
    let key = RecordKey::from_seed(&seed).unwrap();
    assert_eq!(key.public().as_slice(), public.as_slice());
    assert_eq!(key.seed(), seed.as_slice());
    let signature = key.sign(b"");
    assert_eq!(signature.as_slice(), want.as_slice());
    assert!(verify_record(&public, b"", &signature));
    // Another message, another key, a changed byte or a short input: no.
    assert!(!verify_record(&public, b"x", &signature));
    let other = RecordKey::generate().unwrap();
    assert!(!verify_record(&other.public(), b"", &signature));
    let mut changed = signature;
    changed[0] ^= 1;
    assert!(!verify_record(&public, b"", &changed));
    assert!(!verify_record(&public[..31], b"", &signature));
    assert!(!verify_record(&public, b"", &signature[..63]));
    assert!(RecordKey::from_seed(&seed[..31]).is_none());
    // Its Debug shows the public half only.
    let shown = format!("{key:?}");
    assert!(shown.contains(&b64(&public)) && !shown.contains(&b64(&seed)));
}

/// SHA-256 of the empty input and of "abc", as FIPS 180-2 gives them.
#[test]
fn sha256_matches_its_known_answers() {
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(
        hex(sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// Every way to write a point of small order, and every way to write a point
/// whose y is not below p: 2^255 - 19 up to 2^255 - 1, each with either sign.
#[test]
fn a_weak_key_is_no_key_somebody_holds() {
    let zeros = "00".repeat(31);
    let ones = "ff".repeat(30);
    let small = [
        ("0", format!("00{zeros}")),
        ("the identity", format!("01{zeros}")),
        (
            "order 8",
            "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05".into(),
        ),
        (
            "order 8, the other",
            "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a".into(),
        ),
        ("p - 1", format!("ec{ones}7f")),
    ];
    let past = (0xed..=0xff).map(|low| ("p and past it", format!("{low:02x}{ones}7f")));
    let mut identities = 0;
    for (case, text) in small.into_iter().chain(past) {
        for sign in [0, 0x80] {
            let mut key = unhex(&text);
            key[31] |= sign;
            assert!(!is_sound_key(&key), "{case}: {text}, sign {sign}");
            // The identity as R, and S = 0: for the identity key it holds for
            // any message, which is why the key is refused.
            let mut nobody = [0; SIGNATURE_BYTES];
            nobody[0] = 1;
            identities += usize::from(verify_record(&key, b"any message", &nobody));
        }
    }
    assert!(identities > 0, "ring takes at least one of them");
    // The last y below p that is no small order, a key of any other length,
    // and real keys.
    assert!(is_sound_key(&unhex(&format!("eb{ones}7f"))));
    assert!(is_sound_key(&unhex(&format!("ed{ones}7e"))));
    assert!(!is_sound_key(&[2; 31]) && !is_sound_key(&[2; 33]));
    for _ in 0..200 {
        assert!(is_sound_key(&RecordKey::generate().unwrap().public()));
    }
}

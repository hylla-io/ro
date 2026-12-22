use super::*;

/// A scheme no application uses, so these tests hold no application's words.
const TEST: Scheme = Scheme {
    code_label: "test code v1",
    key_label: "test key v1",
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

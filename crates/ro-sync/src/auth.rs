//! Request signatures, in ro's words. Every request carries its device id, a
//! Unix time, a random nonce and `HMAC-SHA256(secret, method \n path \n ts \n
//! nonce \n hex(sha256(body)))`. WireGuard already encrypts the tailnet,
//! so the signature only proves which paired device is speaking. A device
//! also sends a head signature ([`HEADER_HEAD_SIG`]) over the method, path,
//! time, nonce and declared length, which the Mac checks before it reads a
//! large body.
//!
//! The signing itself lives in [`hushall_auth`]; this module names ro's labels
//! and header names ([`SCHEME`]) and keeps the functions ro has always
//! called, so nothing a device sends or stores changed when the code moved.

use zeroize::Zeroizing;

pub use hushall_auth::{
    b64, new_id, now_unix, random_bytes, sign, sign_head, spaced_code, timestamp_fresh, unb64,
    valid_share, verify, verify_head, RandomError, ReplayGuard, CODE_DIGITS, ID_BYTES,
    MAX_CLOCK_SKEW_SECS, NONCE_BYTES, REPLY_METHOD, SECRET_BYTES, SHARE_BYTES,
};
use hushall_auth::{Headers, Scheme};

/// ro's wire words. They are part of the wire: keep them, word for word,
/// when names are changed in bulk, or paired devices stop understanding
/// each other.
pub const SCHEME: Scheme = Scheme {
    code_label: "ro-sync pairing code v1",
    key_label: "ro-sync device key v1",
    record_label: "ro-sync household record v1",
    headers: Headers {
        device: "x-zs-device",
        ts: "x-zs-ts",
        nonce: "x-zs-nonce",
        sig: "x-zs-sig",
    },
};

pub const HEADER_DEVICE: &str = SCHEME.headers.device;
pub const HEADER_TS: &str = SCHEME.headers.ts;
pub const HEADER_NONCE: &str = SCHEME.headers.nonce;
pub const HEADER_SIG: &str = SCHEME.headers.sig;
/// The head signature ([`sign_head`]) a device sends beside its request
/// signature, so the Mac can prove it before reading a large body. Devices
/// built before it do not send it; it is part of the wire like the others.
pub const HEADER_HEAD_SIG: &str = "x-zs-head-sig";

/// The code both sides show while the owner approves a device:
///
/// ```text
/// tag  = HMAC-SHA256(link secret, "ro-sync pairing code v1\n" device_id "\n" share "\n" value)
/// code = big-endian u32 of tag[0..4] mod 1_000_000, as six digits
/// ```
///
/// `share` is the phone's random share and `value` the Mac's random value,
/// both URL-safe base64 as they travel. The phone and the Mac compute it
/// apart; equal codes show both sides hold the same secret, share and value.
pub fn pairing_code(link_secret: &[u8], device_id: &str, share: &str, value: &str) -> String {
    hushall_auth::pairing_code(&SCHEME, link_secret, device_id, share, value)
}

/// The secret an approved device signs with from then on:
/// `HMAC-SHA256(link secret, "ro-sync device key v1\n" device_id "\n"
/// share "\n" value)`. The share crossed the tailnet only, never the QR
/// code, so a person who saw the code alone cannot sign as the device.
pub fn linked_secret(
    link_secret: &[u8],
    device_id: &str,
    share: &str,
    value: &str,
) -> Zeroizing<Vec<u8>> {
    let secret = hushall_auth::linked_secret(&SCHEME, link_secret, device_id, share, value);
    Zeroizing::new(secret.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A known answer, computed apart from this code (Python's `hmac`
    /// module); the phone's tests hold the same vector.
    #[test]
    fn the_pairing_code_and_device_key_match_their_known_answers() {
        let secret = [7u8; SECRET_BYTES];
        let share = b64(&[1u8; SHARE_BYTES]);
        let value = b64(&[2u8; SHARE_BYTES]);
        assert_eq!(share, "AQEBAQEBAQEBAQEBAQEBAQ");
        assert_eq!(value, "AgICAgICAgICAgICAgICAg");
        assert_eq!(
            pairing_code(&secret, "device-1", &share, &value),
            KNOWN_CODE
        );
        assert_eq!(
            b64(&linked_secret(&secret, "device-1", &share, &value)),
            KNOWN_KEY
        );
        assert_eq!(spaced_code("472915"), "472 915");
        assert_eq!(spaced_code("12"), "12");
        // Every part changes the code.
        let other = b64(&[3u8; SHARE_BYTES]);
        for (name, code) in [
            (
                "secret",
                pairing_code(&[8u8; SECRET_BYTES], "device-1", &share, &value),
            ),
            ("device", pairing_code(&secret, "device-2", &share, &value)),
            ("share", pairing_code(&secret, "device-1", &other, &value)),
            ("value", pairing_code(&secret, "device-1", &share, &other)),
        ] {
            assert_ne!(code, KNOWN_CODE, "{name}");
            assert_eq!(code.len(), CODE_DIGITS, "{name}");
        }
        assert!(valid_share(&share));
        assert!(!valid_share("AQEB"));
        assert!(!valid_share("not base64!"));
    }

    const KNOWN_CODE: &str = "341293";
    const KNOWN_KEY: &str = "GKh_xNEpH69UmZpUhxa_Rs-jnuWQlM7icvcDy-AuyvM";

    /// A case name, then the secret, method, path, time, nonce and body.
    type SignedParts<'a> = (&'a str, &'a [u8], &'a str, &'a str, i64, &'a str, &'a [u8]);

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

    /// Wire bytes, fixed before the signing code moved to `hushall-auth`
    /// and computed apart with Python's `hmac` module: the signature, the
    /// pairing code, the device key and the header names a device sends must
    /// never change, or paired devices stop understanding each other.
    #[test]
    fn the_wire_bytes_match_their_fixed_vectors() {
        assert_eq!(
            [
                HEADER_DEVICE,
                HEADER_TS,
                HEADER_NONCE,
                HEADER_SIG,
                HEADER_HEAD_SIG,
                REPLY_METHOD
            ],
            [
                "x-zs-device",
                "x-zs-ts",
                "x-zs-nonce",
                "x-zs-sig",
                "x-zs-head-sig",
                "REPLY"
            ]
        );
        let seven = [7u8; SECRET_BYTES];
        let counting: [u8; SECRET_BYTES] = std::array::from_fn(|i| i as u8);
        let signatures: [SignedParts<'_>; 3] = [
            ("post", &seven, "POST", "/v1/sync", 1000, "n1", b"{}"),
            (
                "reply",
                &seven,
                REPLY_METHOD,
                "/v1/state?since=3",
                1_766_400_000,
                "AQEBAQEBAQEBAQEBAQEBAQ",
                "{\"name\":\"Bärbar dator\"}".as_bytes(),
            ),
            ("empty", &counting, "GET", "/v1/hello", -5, "", b""),
        ];
        let expected = [
            "zjDsd2ScFXFBuwdps5DfOoKkdDsSelO1nGFe4HyFIak",
            "6s93VxL2nK_z5MCLinTmsoz7x0VLo6fzDUkAwilIDb0",
            "EY7asI5bymZTPYme70Mmf2tFTsAHOs0JzUI3uO_3zqY",
        ];
        for ((name, secret, method, path, ts, nonce, body), want) in
            signatures.into_iter().zip(expected)
        {
            let sig = sign(secret, method, path, ts, nonce, body);
            assert_eq!(sig, want, "{name}");
            assert!(
                verify(secret, method, path, ts, nonce, body, &sig),
                "{name}"
            );
        }
        let share = b64(&[0xffu8; SHARE_BYTES]);
        let value = b64(&[0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(share, "_____________________w");
        assert_eq!(value, "AAECAwQFBgcICQoLDA0ODw");
        let device = "Zm9vYmFyYmF6cXV4MTIzNA";
        assert_eq!(pairing_code(&counting, device, &share, &value), "135429");
        assert_eq!(
            b64(&linked_secret(&counting, device, &share, &value)),
            "NirzmzgdGykmWjmrBUp7Jh2keIKpLRLsd4rJZktv41g"
        );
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
    fn ids_are_random_and_url_safe() {
        let a = new_id().unwrap();
        let b = new_id().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 22);
        assert_eq!(unb64(&a).map(|bytes| bytes.len()), Some(ID_BYTES));
    }
}

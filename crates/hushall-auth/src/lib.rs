//! Signed requests between paired devices, and the keys a pairing derives.
//!
//! Every request carries its device id, a Unix time, a random nonce and
//! `HMAC-SHA256(secret, method \n path \n ts \n nonce \n hex(sha256(body)))`.
//! A reply signs its request's path and nonce with [`REPLY_METHOD`] and its
//! own time, so it answers that request and no other. A request may also
//! carry a head signature ([`sign_head`]) over its method, path, time,
//! nonce and declared body length, so a receiver can prove the device
//! before it reads a large body. The network below
//! (for example a WireGuard tailnet) is trusted to encrypt; the signature
//! proves which paired device is speaking.
//!
//! An application names its own labels and header names in a [`Scheme`]:
//! they are part of its wire format, and this crate holds no application's
//! words.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::dbg_macro, clippy::print_stderr, clippy::print_stdout)]

mod agree;
mod code;

pub use agree::{Agreement, HALF_BYTES};
pub use code::{key_of_code, recovery_code, CodeError, CODE_CHARS, CODE_GROUP};

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, digest, hkdf, hmac, signature};
use zeroize::Zeroizing;

/// The header names one application signs its requests with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Headers {
    /// The sending device's id.
    pub device: &'static str,
    /// The Unix time of the request, in seconds.
    pub ts: &'static str,
    /// The request's random nonce.
    pub nonce: &'static str,
    /// The signature from [`sign`].
    pub sig: &'static str,
}

/// One application's wire words: the labels its pairing derivations start
/// with and its header names. They are part of its wire format: change one
/// and every paired device stops understanding the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    /// The label of the code both screens show while a pairing is approved.
    pub code_label: &'static str,
    /// The label of the secret an approved device signs with.
    pub key_label: &'static str,
    /// The label every record a device signs with its [`RecordKey`]
    /// starts with, so a signature made for this application means nothing
    /// to another.
    pub record_label: &'static str,
    /// The header names.
    pub headers: Headers,
}

/// The method a reply signs in place of a request method. A reply signs its
/// request's path and nonce with its own time, so it answers that request.
pub const REPLY_METHOD: &str = "REPLY";
/// A request whose time is further than this from the receiver's is refused.
pub const MAX_CLOCK_SKEW_SECS: i64 = 120;
/// Bytes of a device secret.
pub const SECRET_BYTES: usize = 32;
/// Bytes of a device id before encoding.
pub const ID_BYTES: usize = 16;
/// Bytes of a request nonce before encoding.
pub const NONCE_BYTES: usize = 16;
/// Bytes of the random share a joining device adds when it asks to pair, and
/// of the random value the answering computer replies with, before encoding.
pub const SHARE_BYTES: usize = 16;
/// Digits of the code both screens show while a pairing is approved.
pub const CODE_DIGITS: usize = 6;
/// Bytes [`seal`] adds to a message: a nonce and a tag.
pub const SEAL_OVERHEAD: usize = SEAL_NONCE_BYTES + 16;
/// Signatures remembered for replay refusal; past this the oldest go.
const MAX_REMEMBERED_SIGNATURES: usize = 4096;
const SEAL_NONCE_BYTES: usize = 12;

/// The system's random source failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the system random source failed")]
pub struct RandomError;

/// `N` bytes from the system's random source.
pub fn random_bytes<const N: usize>() -> Result<[u8; N], RandomError> {
    let mut bytes = [0u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| RandomError)?;
    Ok(bytes)
}

/// A new random id: [`ID_BYTES`] bytes in URL-safe base64.
pub fn new_id() -> Result<String, RandomError> {
    Ok(b64(&random_bytes::<ID_BYTES>()?))
}

/// URL-safe base64 without padding, as ids, nonces and signatures travel.
pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The bytes of URL-safe base64 without padding; None when it is not.
pub fn unb64(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// The SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(digest::digest(&digest::SHA256, bytes).as_ref());
    out
}

/// The system's Unix time in seconds; 0 before 1970.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn signing_input(method: &str, path: &str, ts: i64, nonce: &str, body: &[u8]) -> Vec<u8> {
    let body_hash = digest::digest(&digest::SHA256, body);
    let mut hex = String::with_capacity(64);
    for byte in body_hash.as_ref() {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("{method}\n{path}\n{ts}\n{nonce}\n{hex}").into_bytes()
}

/// The signature header's value for one request or reply.
pub fn sign(secret: &[u8], method: &str, path: &str, ts: i64, nonce: &str, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    b64(hmac::sign(&key, &signing_input(method, path, ts, nonce, body)).as_ref())
}

/// Checks a signature in constant time.
pub fn verify(
    secret: &[u8],
    method: &str,
    path: &str,
    ts: i64,
    nonce: &str,
    body: &[u8],
    signature: &str,
) -> bool {
    let Some(tag) = unb64(signature) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(&key, &signing_input(method, path, ts, nonce, body), &tag).is_ok()
}

/// The label a head signature starts with: what it signs can never read as
/// what [`sign`] signs (that has five lines and starts with the method;
/// this has six and starts with this label), so neither signature stands
/// for the other.
pub const HEAD_LABEL: &str = "hushall-auth request head v1";

fn head_input(method: &str, path: &str, ts: i64, nonce: &str, length: u64) -> Vec<u8> {
    format!("{HEAD_LABEL}\n{method}\n{path}\n{ts}\n{nonce}\n{length}").into_bytes()
}

/// A head signature: `HMAC-SHA256(secret, HEAD_LABEL \n method \n path \n
/// ts \n nonce \n length)`, with `length` the declared body length in
/// decimal. It proves the device before its body is read, so a receiver may
/// set aside room for a large body only for a request that carries one. It
/// is sent beside the request signature from [`sign`], never in its place.
pub fn sign_head(
    secret: &[u8],
    method: &str,
    path: &str,
    ts: i64,
    nonce: &str,
    length: u64,
) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    b64(hmac::sign(&key, &head_input(method, path, ts, nonce, length)).as_ref())
}

/// Checks a head signature from [`sign_head`] in constant time.
pub fn verify_head(
    secret: &[u8],
    method: &str,
    path: &str,
    ts: i64,
    nonce: &str,
    length: u64,
    signature: &str,
) -> bool {
    let Some(tag) = unb64(signature) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(&key, &head_input(method, path, ts, nonce, length), &tag).is_ok()
}

/// Whether a request time lies within [`MAX_CLOCK_SKEW_SECS`] of `now`.
pub fn timestamp_fresh(ts: i64, now: i64) -> bool {
    ts.checked_sub(now)
        .is_some_and(|skew| skew.abs() <= MAX_CLOCK_SKEW_SECS)
}

/// Refuses a signature seen inside the clock window, so a captured request
/// cannot run twice.
#[derive(Default)]
pub struct ReplayGuard {
    seen: HashMap<String, i64>,
}

impl ReplayGuard {
    /// True the first time `signature` is seen; it is then remembered until
    /// its request time leaves the window.
    pub fn admit(&mut self, signature: &str, ts: i64, now: i64) -> bool {
        self.seen
            .retain(|_, seen_ts| now.saturating_sub(*seen_ts) <= 2 * MAX_CLOCK_SKEW_SECS);
        if self.seen.contains_key(signature) {
            return false;
        }
        if self.seen.len() >= MAX_REMEMBERED_SIGNATURES {
            if let Some(oldest) = self
                .seen
                .iter()
                .min_by_key(|(_, seen_ts)| **seen_ts)
                .map(|(key, _)| key.clone())
            {
                self.seen.remove(&oldest);
            }
        }
        self.seen.insert(signature.to_owned(), ts);
        true
    }
}

/// What the device key and the pairing code are derived from: a label, the
/// device id, the joining device's share and the answering value, each as
/// sent (base64).
fn pairing_input(label: &str, device_id: &str, share: &str, value: &str) -> Vec<u8> {
    format!("{label}\n{device_id}\n{share}\n{value}").into_bytes()
}

/// The code both sides show while the person approves a device:
///
/// ```text
/// tag  = HMAC-SHA256(link secret, code_label "\n" device_id "\n" share "\n" value)
/// code = big-endian u32 of tag[0..4] mod 1_000_000, as six digits
/// ```
///
/// `share` is the joining device's random share and `value` the answering
/// computer's random value, both URL-safe base64 as they travel. Each side
/// computes it apart; equal codes show both hold the same secret, share and
/// value.
pub fn pairing_code(
    scheme: &Scheme,
    link_secret: &[u8],
    device_id: &str,
    share: &str,
    value: &str,
) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, link_secret);
    let tag = hmac::sign(
        &key,
        &pairing_input(scheme.code_label, device_id, share, value),
    );
    let mut first = [0u8; 4];
    first.copy_from_slice(&tag.as_ref()[..4]);
    format!("{:06}", u32::from_be_bytes(first) % 1_000_000)
}

/// A six-digit code as people read it: `472 915`.
pub fn spaced_code(code: &str) -> String {
    match (code.get(..3), code.get(3..)) {
        (Some(head), Some(tail)) if code.len() == CODE_DIGITS => format!("{head} {tail}"),
        _ => code.to_owned(),
    }
}

/// The secret an approved device signs with from then on:
/// `HMAC-SHA256(link secret, key_label "\n" device_id "\n" share "\n" value)`.
/// The share crosses the network only, never the code a person sees, so
/// someone who saw the code alone cannot sign as the device.
pub fn linked_secret(
    scheme: &Scheme,
    link_secret: &[u8],
    device_id: &str,
    share: &str,
    value: &str,
) -> Zeroizing<[u8; SECRET_BYTES]> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, link_secret);
    let tag = hmac::sign(
        &key,
        &pairing_input(scheme.key_label, device_id, share, value),
    );
    let mut secret = Zeroizing::new([0u8; SECRET_BYTES]);
    secret.copy_from_slice(tag.as_ref());
    secret
}

/// Whether `text` is a share or value as sent: base64 of [`SHARE_BYTES`].
pub fn valid_share(text: &str) -> bool {
    text.len() <= 64 && unb64(text).is_some_and(|bytes| bytes.len() == SHARE_BYTES)
}

/// The sealing key for one purpose: HKDF-SHA256 over `key` with `label` as
/// its info, so one secret seals for several purposes without one box
/// opening as another.
fn sealing_key(key: &[u8], label: &str) -> aead::LessSafeKey {
    let info = [label.as_bytes()];
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(key);
    // ChaCha20-Poly1305's key is 32 bytes, far below HKDF-SHA256's limit of
    // 255 * 32, so this expansion cannot fail.
    let okm = prk
        .expand(&info, &aead::CHACHA20_POLY1305)
        .expect("a 32-byte key is within HKDF's output limit");
    aead::LessSafeKey::new(aead::UnboundKey::from(okm))
}

/// Seals `plain` for the holder of `key` (ChaCha20-Poly1305 under a key
/// derived for `label`): a random nonce, then the ciphertext and its tag.
/// Only [`open`] with the same key and label reads it, and any changed
/// byte makes it unreadable.
pub fn seal(key: &[u8], label: &str, plain: &[u8]) -> Result<Vec<u8>, RandomError> {
    let nonce = random_bytes::<SEAL_NONCE_BYTES>()?;
    let mut sealed = Vec::with_capacity(plain.len() + SEAL_OVERHEAD);
    sealed.extend_from_slice(&nonce);
    let mut body = plain.to_vec();
    sealing_key(key, label)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut body,
        )
        // ChaCha20-Poly1305 refuses only messages over 256 GiB.
        .expect("a message held in memory is within the cipher's limit");
    sealed.extend_from_slice(&body);
    Ok(sealed)
}

/// The message [`seal`] sealed with the same key and label; None when
/// the box was changed, is too short, or was sealed with another key or
/// label.
pub fn open(key: &[u8], label: &str, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if sealed.len() < SEAL_OVERHEAD {
        return None;
    }
    let (nonce, body) = sealed.split_at(SEAL_NONCE_BYTES);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut body = Zeroizing::new(body.to_vec());
    let plain_len = sealing_key(key, label)
        .open_in_place(nonce, aead::Aad::empty(), &mut body)
        .ok()?
        .len();
    body.truncate(plain_len);
    Some(body)
}

/// Bytes of the public half of a [`RecordKey`] (Ed25519).
pub const PUBLIC_KEY_BYTES: usize = 32;
/// Bytes of a signature a [`RecordKey`] makes (Ed25519).
pub const SIGNATURE_BYTES: usize = 64;
/// Bytes of the seed a [`RecordKey`] is kept as.
pub const SEED_BYTES: usize = 32;

/// A device's own key for what it writes (Ed25519). The device makes it
/// once and keeps its seed where it keeps its other secrets; only the
/// public half ever leaves the device. The seed is wiped from memory when
/// the key is dropped. The key pair ring derives for each signature lives
/// only for that call; ring does not wipe it.
#[derive(Clone)]
pub struct RecordKey {
    seed: Zeroizing<[u8; SEED_BYTES]>,
    public: [u8; PUBLIC_KEY_BYTES],
}

impl RecordKey {
    /// A new key from the system's random source.
    pub fn generate() -> Result<Self, RandomError> {
        let seed = Zeroizing::new(random_bytes::<SEED_BYTES>()?);
        Self::from_seed(seed.as_slice()).ok_or(RandomError)
    }

    /// The key a kept seed makes; None when it is not [`SEED_BYTES`] long.
    pub fn from_seed(seed: &[u8]) -> Option<Self> {
        let seed: [u8; SEED_BYTES] = seed.try_into().ok()?;
        let seed = Zeroizing::new(seed);
        let pair = signature::Ed25519KeyPair::from_seed_unchecked(seed.as_slice()).ok()?;
        let public = signature::KeyPair::public_key(&pair)
            .as_ref()
            .try_into()
            .ok()?;
        Some(Self { seed, public })
    }

    /// The seed, to keep. Never send or log it.
    pub fn seed(&self) -> &[u8] {
        self.seed.as_slice()
    }

    /// The public half, which others check signatures with.
    pub fn public(&self) -> [u8; PUBLIC_KEY_BYTES] {
        self.public
    }

    /// The signature of `message`.
    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_BYTES] {
        let mut out = [0u8; SIGNATURE_BYTES];
        if let Ok(pair) = signature::Ed25519KeyPair::from_seed_unchecked(self.seed.as_slice()) {
            out.copy_from_slice(pair.sign(message).as_ref());
        }
        out
    }
}

impl std::fmt::Debug for RecordKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordKey")
            .field("public", &b64(&self.public))
            .finish_non_exhaustive()
    }
}

/// Whether `signature` is the signature of `message` by the key whose
/// public half is `public`.
pub fn verify_record(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    public.len() == PUBLIC_KEY_BYTES
        && signature.len() == SIGNATURE_BYTES
        && signature::UnparsedPublicKey::new(&signature::ED25519, public)
            .verify(message, signature)
            .is_ok()
}

/// The y of every point of small order on Ed25519's curve, as a key writes it
/// without its top bit: 0 (order 4), 1 (the identity), the two of order 8,
/// and p - 1 (order 2).
const SMALL_ORDER: [[u8; PUBLIC_KEY_BYTES]; 5] = [
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ],
    [
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ],
    [
        0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98,
        0xf0, 0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53,
        0xfc, 0x05,
    ],
    [
        0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67,
        0x0f, 0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac,
        0x03, 0x7a,
    ],
    [
        0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0x7f,
    ],
];

/// Whether `public` can be a key somebody holds: 32 bytes that write their
/// point the one way (y below p = 2^255 - 19), and no point of small order.
/// [`verify_record`] takes such weak keys, and for one of them a signature can
/// be made that holds for any message, by nobody. No [`RecordKey`] has one. For a
/// caller whose rule rests on a signature proving that its key is held.
pub fn is_sound_key(public: &[u8]) -> bool {
    let Ok(mut y) = <[u8; PUBLIC_KEY_BYTES]>::try_from(public) else {
        return false;
    };
    // The top bit is the sign of x.
    y[PUBLIC_KEY_BYTES - 1] &= 0x7f;
    let [low, middle @ .., high] = &y;
    let past_p = *high == 0x7f && *low >= 0xed && middle.iter().all(|byte| *byte == 0xff);
    !past_p && !SMALL_ORDER.contains(&y)
}

#[cfg(test)]
mod tests;

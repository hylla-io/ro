# hushall-auth

Signed requests and pairing keys for the devices of one household.
In prose the name is hushåll ("household" in Swedish); the crate id is plain ASCII.

## What it is

- `sign` and `verify`: an HMAC-SHA256 signature over a request's method, path, time, nonce and body hash.
  A reply signs with the method `REPLY`, so it answers one request and no other.
- `sign_head` and `verify_head`: an HMAC-SHA256 over a fixed label, the method, path, time, nonce and declared body length, so a receiver can prove the device before it reads a large body.
- `ReplayGuard` and `timestamp_fresh`: a captured request does not run twice, and a request more than 120 seconds off is refused.
- `pairing_code` and `linked_secret`: the six digits both screens show while a person approves a device, and the secret that device signs with afterwards.
- `RecordKey` and `verify_record`: Ed25519 (ring) for household records; the seed stays in `Zeroizing` and `Debug` shows only the public half. Known answer: RFC 8032 test 1.
- `is_sound_key`: refuses the weak public keys `verify_record` takes (points of small order, and y not below p), for a rule that rests on a key being held.
- `seal` and `open`: ChaCha20-Poly1305 under a key derived (HKDF-SHA256) from a shared secret and a label.
- `recovery_code` and `key_of_code`: a record key's seed as groups of letters and digits (Crockford's base32 with a checksum of 24 bits), for a person to keep. A slip is told before the key is used.
- `Agreement`: an X25519 agreement used once, and the secret both sides derive from it (HKDF-SHA256 over a label and what the exchange was about).
- `new_id`, `random_bytes`, `b64`, `unb64`: random ids and URL-safe base64.

An application names its own derivation labels and header names in a `Scheme`.
They are part of its wire format: change one and its paired devices stop understanding each other.

## What it must not know

HTTP, paths, storage, devices, households, or any application's names.
It depends on `base64`, `ring`, `thiserror` and `zeroize` only, each pinned exactly.
The workspace check `cargo xtask check-hushall-boundary` holds that list.

## How to test it alone

```sh
cargo test --manifest-path crates/hushall-auth/Cargo.toml
```

This builds the crate and its four dependencies and nothing else.
The signature and pairing tests are known answers computed apart from this code, with Python's `hmac` module.

## Licence

MPL-2.0, as the repository.

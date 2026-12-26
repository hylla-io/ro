# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- `is_sound_key`: whether a public key can be one that somebody holds. It refuses points of small order and keys whose y is not below p, both of which `verify_record` takes.
- `recovery_code` and `key_of_code`: a `RecordKey`'s seed as letters and digits a person can write down, with a checksum. Typed text forgives case, spaces, dashes and look-alikes (O for 0, I and L for 1); `CodeError` says what is wrong with the rest.
- `Agreement`: one side of an X25519 agreement, used once, and the secret both sides derive.
- `RecordKey`: an Ed25519 key for signing records, its seed held in `Zeroizing` and its `Debug` showing only the public half; `verify_record`. `Scheme` gains `record_label`, the label each record signature is made under.
- `sign_head` and `verify_head`: a head signature over a request's method, path, time, nonce and declared body length, under `HEAD_LABEL`, so a receiver can prove the device before it reads a large body. Additive: `sign` and `Scheme` are unchanged.

## 0.1.0

- First version: request signing, the replay guard, pairing code and device key derivation (moved unchanged from ro's sync crate, with the labels and header names now given by a `Scheme`), and `seal`/`open`.

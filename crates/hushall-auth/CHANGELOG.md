# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- `RecordKey`: an Ed25519 key for signing records, its seed held in `Zeroizing` and its `Debug` showing only the public half; `verify_record`. `Scheme` gains `record_label`, the label each record signature is made under.

## 0.1.0

- First version: request signing, the replay guard, pairing code and device key derivation (moved unchanged from ro's sync crate, with the labels and header names now given by a `Scheme`), and `seal`/`open`.

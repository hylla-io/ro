# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- `Member::offer` and `Member::take_answer`: an exchange in two halves, so an application that shares its member between threads holds no lock while the network works. `Member::exchange` is now made of them and behaves as before.

## 0.1.0

- First version: device and thing ids, the hybrid clock, the household record and its merge, assignments and grants, `choose`, leases, the run messages, the exchange between two members, and the `sim` and `system-clock` features.

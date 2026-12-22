# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- `Member::offer` and `Member::take_answer`: an exchange in two halves, so an application that shares its member between threads holds no lock while the network works. `Member::exchange` is now made of them and behaves as before.
- `Corrected`: a clock whose wall time is moved by a learned correction; its monotonic time, which leases read, is left alone.
- `correction`: the correction for this device's wall clock from what other devices' signed clocks said: the middle offset, the smaller move between two middles, and 0 with none.
- `minutes_off`: how many whole minutes a clock is off, once it is off by more than `OFF_AFTER_MS`.
- `OFF_AFTER_MS`: how far a clock may be off (two minutes, the signing window) before a person is told.
- `Store` trait: where an application keeps its copy of the household, one record per key and writer; `Household::load` reads a household back from one.
- `DeviceField::Label` and `Label`: what the device that paired another calls it (a name, a kind), until that device names itself.
- `Device::label`, `Device::shown_name` and `Device::shown_kind`: a device's own name and kind, else the ones it was paired under.
- `Household::value`: the value that counts for a key, by the same rules the household's own readers use, so an application reads back the keys it adds (`Key::Other`).
- `introduce`: a device two others trust gives them a secret for each other. `wanted` picks the pairs, `Introduction` is the message to one side, `seal_label` binds a sealed secret to its introduction and both sides, and `check` says whether a side takes one (from its introducer, to a member not removed).

## 0.1.0

- First version: device and thing ids, the hybrid clock, the household record and its merge, assignments and grants, `choose`, leases, the run messages, the exchange between two members, and the `sim` and `system-clock` features.

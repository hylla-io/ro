# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- `may_remove` (breaking) takes whether the remover may admit: a device that may not admit removes nobody but itself. `Household::may_remove` and `write` follow it (`Refused::NotYours`).
- A removal counts only while its writer stands (`OlderRemovesNewer`): once the remover is removed, leaves or is voided, its removals count for nothing, whatever their stamps. To keep one, a senior writes its own removal. `Household::removed_by_device`, `removed_admission` and `removals_by` read what a device removed. `Household::label_of` reads a device's label from its admitter; `said_name` the name a device gave itself, standing or not.
- A key belongs to the device whose admission of it has the most senior standing admitter: an admission of another id under a key a standing device holds is refused.
- `DeviceField::Renewed` (`device/<id>/renewed` = `{"admits": bool}`): by the admitter of a standing device or a device senior to it, it gives back the right to admit (`true`); by a standing device senior to a gone adder, it brings back a voided device with its own admission (its key, kind and `admits`). `Household::may_renew` says who may write one; `Household::absent` lists every device that does not stand, with why (`Absent`, `Absence`).
- Exchange: `Digest` gains an optional `ledger` part (`Part`) for the records that decide who stands; those go first and whole, outside the page bounds, then the sender's own, then the rest. Where digests differ, either way, records are sent again, less those the peer lists in `Holds` (`MAX_HOLDS`). `Message` gains optional `holds`. `Peer`, `Member::peer` and `Member::knowing` let an application keep what a peer holds between exchanges.
- Each (device, writer) slot's oldest admission signed by that writer is the one that counts, so membership is a function of the records a copy keeps; a copy loaded again reads the same.
- Exchange completeness: `Digest`, `Digests` and `Household::digests`; `Household::page_with` sends again what a peer is missing under what it has seen; `Message` gains optional `digests`. `Member` keeps each peer's digests.
- A record whose signature failed is not checked again until its writer's admitted key changes. Waiting records are bounded per sender (`MAX_PENDING_PER_SENDER`) as well as in all: `Household::merge_from`.
- `AnyRemovesAny`: two admissions with one stamp are ordered by signature too, so every order counts them alike.

- Seniority (breaking). Each device has a fixed place by its admission. `may_remove` and `Removal` (`OlderRemovesNewer`, the default, or `AnyRemovesAny`), set in `Trust::removal`: a removal counts only by the device itself or a senior that stands; the first device is removed only by itself. The old rescue of the last admitting device is gone. `Household::may_remove`, `senior`, `hangs_on`, `removed_by` and `runner_claims` are new. `Refused::Senior` refuses a removal this device may not write.
- What a removed device admitted is void, recursively, unless a device that stands admitted the same id and key. A second key for a device that stands is ignored; the more senior admitter wins. An admission needs a key. `MAX_MEMBERS` counts devices that stand.
- The records of a removed or voided writer no longer count. A writer's records count from its admission until it leaves; `ADMIT_SLACK_MS` is gone.
- `Refused::Backdated` and `MAX_BEHIND_MS` are gone: order of arrival decides nothing now. A record far in the future still waits.
- Per-writer bounds only: `MAX_PER_WRITER` (1024) and `MAX_BYTES_PER_WRITER` (360 KiB); `MAX_RECORDS` is `MAX_MEMBERS × MAX_PER_WRITER`. The fair share between writers is gone.
- The signing input (breaking) covers the household's id, the first device's public key: `signing_input`, `Signer::sign` and `signed_by` take it. Vectors updated.
- `Refused::Number`: a value with a number that is not whole is refused at write and at merge.
- `Trust::guarded`: runner things whose claim counts only from the device named or one senior to it; the most senior claim wins.

- Signed records. `Record` gains an optional `sig`. `Household::merge` keeps only records signed by their writer's admitted key (`Refused::Unsigned`), and `Household::load` forgets old unsigned rows from the `Store`. A household trusts a `Trust` (its `Root`, the first device and its key, and this device's `Signer`): `Household::trusting`; `Household::new` trusts nothing. `Household::write` signs with the trust's signer; `write_as` signs as a given `Signer`.
- Admission: `device/<id>/joined` now holds an `Admit` (`{key, kind, admits}`). The first device admits itself; only an admitted device with `admits` admits others; a device's kind comes from its admission; a key used once is never admitted again; at most `MAX_MEMBERS` admissions count. `Household::admission` reads one.
- Writers: a label only by the device's admitter, a grant only by its giver, an unknown key only by a member and at most `MAX_OTHER_PER_WRITER` per writer. A writer's records count from its admission (`ADMIT_SLACK_MS` of slack) to its removal.
- Removals: only from a writer admitted and not removed then; mutual removals remove both; the last admitting device is never locked out. `Member` refuses a record stamped more than `MAX_BEHIND_MS` behind the newest it holds from that writer (`Refused::Backdated`).
- Bounds: `Household::page` and `MAX_PAGE_RECORDS`/`MAX_PAGE_BYTES` for each exchange message, oldest first; a copy keeps at most `MAX_RECORDS` ordinary records, the oldest dropped first. `Merged` and `Exchanged` gain `waiting` and `dropped`.
- `Store` gains `trust` (required) and `forget` (default: nothing).
- Key families: `Family` (a key-text prefix and a per-writer bound) and `Trust::families`. An application declares the keys it adds; a writer keeps up to its family's bound of them, newest first, instead of `MAX_OTHER_PER_WRITER`. Keys in no family stay capped as unknown, and every family still counts toward `MAX_RECORDS`.
- `Household::counted`: every writer's record for a key that counts now, oldest first, for an application whose rule for its own key is not "the newest wins".
- `signing_input`, `PublicKey`, `Signer`, `Root`, `Trust`; `RecordKey` from hushall-auth. Feature `sim` adds `testkit`.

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

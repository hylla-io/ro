# Changelog

This crate follows semantic versioning. While it is 0.x, a breaking change raises the minor number.

## Unreleased

- Consent per thing (breaking): `choose` sends an asker's work for a thing to a computer when the asker's own runner or fallback for that thing names it, as long as that choice stands (`Household::sends_for`), or when `Key::Send` says so for every thing. The first computer's choice gives no consent for another, and an own `Key::Send` of false later than the choice wins.
- Fair catch-up: a page carries the first computer's and the sender's own records first, then one of each other writer in turn; `holds_for` passes over a writer that does not fit and goes on. `MAX_HOLDS` is every heavy writer's records at once (52,224).
- `Signer::state` and `PublicKey::stated`: a signature over an application's own statement, never a record's. `Household::records_under` reads the application's keys under a prefix.
- One rule for who belongs (breaking). A device's id is its record key (`DeviceId::of_key`, `DeviceId::key`, `Signer::of`), and the household's id is its first computer's id (`Root::of`, `Root::whole`). Only the first computer writes membership: it admits a device (`device/<id>/joined` = `Admit` `{kind}`) and removes it (`device/<id>/removed`); a device may leave by writing that key itself. Who stands is the first computer and every device it admitted that was not removed and did not leave: a pure function of the records, whatever else anyone writes. Removing and leaving are for good: a device comes back only under a new key. The first computer is never removed and does not leave. At most `MAX_ADMITTED` (256) devices are ever admitted (`Refused::Full`); `MAX_MEMBERS` is that and the first computer.
- Gone: `Removal` and `Trust::removal`, `may_remove`, seniority, `hangs_on`, `removed_by`, `removed_by_device`, `removals_by`, `removed_admission`, `may_renew`, `absent` (`Absent`, `Absence`), `DeviceField::Renewed`, the `key` and `admits` fields of an admission, key claims, `Refused::Senior` and `Household::merge_from`. `Household::gone` lists the devices that left or were removed (`Gone`, `Why`), with the last name each gave itself; `is_first`, `first`, `was_admitted` and `admitted_count` are new.
- Data records count only from a device that stands, where it may write: its own name, abilities and addresses; a label only by the first computer; a grant only by its giver; shared choices by any member; a guarded runner (`Trust::guarded`) only by the first computer or the computer it names. Records signed by keys no admission names wait in memory, a few per signer and a bounded number in all, the oldest let go first; they never decide anything and are never passed on. A forged signature is `Refused::Forged`.
- Exchange: who belongs (`Household::ledger`, at most `MAX_LEDGER_RECORDS` and `MAX_LEDGER_BYTES`) goes first and whole when the peer's `ledger_digest` differs; then the rest by per-writer digests (`Digest`, `Digests`, `Holds`, `MAX_HOLDS`), each page within `MAX_PAGE_RECORDS` and `MAX_PAGE_BYTES`. `Message` and `Peer` gain an optional `ledger` part; `MAX_MESSAGE_BYTES` bounds a whole message. `Peer`, `Member::peer` and `Member::knowing` keep what a peer holds between exchanges.
- Bounds per writer that stands: `MAX_PER_WRITER` (1024) and `MAX_BYTES_PER_WRITER` (160 KiB); `MAX_RECORDS` counts them and who belongs.
- A computer's own say (breaking): runner, fallback and the usual order count for an asker's work only when the asker or the first computer wrote them (`assignment_for`, `usual(asker)`); another member's records are `Suggestion`s (`suggestions`). `assignment` reads the first computer's choice alone. A guarded runner is named only by the first computer: a computer can no longer name itself. New `Key::Send` (`send/<by>/<to>`, written only by `by`); `choose` passes a computer the asker did not agree to send work to (`Unavailable::NotSent`), even when it claims every ability.
- Budgets (breaking): `Trust::heavy` names the kinds that keep a heavy writer's bound, `MAX_PER_HEAVY_WRITER` (3072) and `MAX_BYTES_PER_HEAVY_WRITER` (1.5 MiB), for at most `MAX_HEAVY` (17) writers; `MAX_HOUSEHOLD_BYTES` bounds a copy. A write past its writer's bound is refused at the write (`Refused::Budget`); in a full family it takes the place of the writer's oldest record there only when that one says nothing (`null` or empty text).
- A copy that lacks more of one writer than half a page gets it in parts over the next exchanges.
- Who belongs is digested by SHA-256 over the sorted membership records (`hushall_auth::sha256`); a gone device's last name is outside it, with its own digest and an optional `names` part in `Message`, `Read` and `Peer`. `Member`'s `page_with` takes the peer's names part.
- A gone device's name is frozen: the newest name it stamped before it left or was removed.
- A record is noted as seen only after its signature verifies.
- `introduce`: only the first computer introduces, and only devices that stand (`Declined::NotFirst`).
- The signing input covers the household's id, the first computer's key: `signing_input`, `Signer::sign` and `signed_by` take it. Vectors fixed.
- Signed records: `Record` gains an optional `sig`; `Household::merge` keeps only records signed by their writer's key (`Refused::Unsigned`), and `Household::load` forgets rows it does not hold. A household trusts a `Trust` (its `Root` and this device's `Signer`): `Household::trusting`; `Household::new` trusts nothing. `write` signs with the trust's signer; `write_as` as a given `Signer`. `Refused::Number` refuses a number that is not whole.
- Key families: `Family` and `Trust::families` bound the keys an application adds, per writer. `Household::counted` reads every writer's record for a key; `Household::value` the value that counts.
- `Store`: where an application keeps its copy, one record per key and writer, with `trust` and `forget`.
- `Member::offer` and `Member::take_answer`: an exchange in two halves.
- `Corrected`, `correction`, `minutes_off` and `OFF_AFTER_MS`: a clock set right by what other devices' signed clocks said.
- `DeviceField::Label` and `Label`; `Device::label`, `shown_name` and `shown_kind`.
- Feature `sim` adds `testkit`: signed households for tests, with keys made from device names.

## 0.1.0

- First version: device and thing ids, the hybrid clock, the household record and its merge, assignments and grants, `choose`, leases, the run messages, the exchange between two members, and the `sim` and `system-clock` features.

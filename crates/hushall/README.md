# hushall

The devices of one household, which computer runs each thing, and who may ask whom.
In prose the name is hushåll ("household" in Swedish); the crate id is plain ASCII.

## What it is

Plain data and pure rules. No sockets, no threads, no async runtime, and no system clock in the default build.
An application brings the network and the time in through two small traits, `Transport` and `Clock`.

- `Household`: the record every device keeps a full copy of.
  Each `Record` sets one `Key` and carries a `Stamp` from a hybrid clock (`Hlc`).
  For each key the newest valid record wins, so copies merge in any order and end alike.
  Every record is signed (Ed25519) by its writer; a copy keeps only records signed with the key their writer was admitted with.
  Admission is the root of trust: the first device admits itself, and an admitted computer admits the others, each with its key and kind (`Admit`, `Trust`, `Root`, `Signer`).
  A device alone writes its own name, kind, abilities and addresses; only its admitter writes its label; only the giver writes a grant.
  A removal counts only from a writer admitted and not removed then; a record stamped far behind what this copy holds from its writer is refused; two devices that remove each other are both removed; the last admitting device is never locked out.
  A removed device stays removed, and its key is never admitted again; what it wrote after its removal is ignored.
  Copies are bounded: 4096 ordinary records, shared between writers, the oldest dropped first, never an admission or a removal.
- `Thing`: something a computer runs, as `{kind, id}`. The kind is the application's word.
- An assignment: each thing's runner, and where it goes when the runner is away (`Fallback`: the usual order, none, or an order of its own).
- Grants: whether one computer lets another device start work on it.
- `choose`: which computer serves a thing now, from the household, what the asker knows of each computer (`Liveness`) and what the work needs.
  It returns every computer it passed over, with the reason.
- `Lease`: how long a runner may go on without being heard.
  It counts the wall clock and the monotonic clock, so a computer that slept past its lease stops when it wakes.
  (On macOS the monotonic clock stands still during sleep.)
- `Member`: one device's copy and the one-call exchange that keeps two copies alike. Each message carries at most 4096 records and 4 MiB, oldest first; the rest follow next time.
- `signing_input`: the exact bytes a record's signature covers, pinned by fixed vectors.
- Feature `sim`: also `testkit`, signed households for tests and benches, with keys made from device names (never for anything real).
- `run`: the messages of running work on another computer.
- Feature `sim`: `SimNet` and `SimClock`, a seeded network and clock.
  They are working implementations of `Transport` and `Clock`, not mocks: a call reaches the other device's code unless the network sleeps, cuts or loses it.
- Feature `system-clock`: `SystemClock`, the system's clocks.

## What it must not know

Any application: no rooms, documents, storage engines, platforms, HTTP or VPN.
It depends on `hushall-auth`, `serde`, `serde_json` and `thiserror` only, each pinned exactly.
The workspace check `cargo xtask check-hushall-boundary` holds that list and refuses any ro crate or name.

## How to test it alone

```sh
cargo test --manifest-path crates/hushall/Cargo.toml --no-default-features
cargo test --manifest-path crates/hushall/Cargo.toml --all-features
```

The first runs the unit tests: the merge laws over 1,000 seeds with forged, admitting and removing writers, the attacks on the record (forged writer, forged grant, relabel, ghost device, backdated and mutual removals, replay), the signing vectors, the decision table of `choose`, the lease cases.
The second adds the simulation: three computers and a phone that converge after partitions, over 200 seeds, and a run that starts again on the next computer while its runner sleeps.
Each takes a few seconds, most of it compiling.

## Licence

MPL-2.0, as the repository.

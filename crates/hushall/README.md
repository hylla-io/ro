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
  Each device has a fixed place by its admission (the first device first, then by admission stamp; one admitted by another is always after it).
  One rule, `may_remove`, decides removals under a policy the application sets in its `Trust` (`Removal`): only a device that may admit removes another (anyone may remove itself); with `OlderRemovesNewer` (the default) a removal counts only from the device itself or from a device that stands and is before it, so the first device is removed only by itself and is never locked out; with `AnyRemovesAny` any device that may admit removes any other.
  A removal counts only while its remover stands, whatever the order records arrive in and whatever its stamp; to keep a device removed after its remover goes, a senior writes its own removal. A key belongs to one standing device. A `renewed` record gives a kept computer back the right to admit, or, from a device senior to a gone adder, brings back what that adder had added; `absent` lists every device that does not stand, with why.
  What a removed device admitted goes with it, and so on down, unless a device that stands admitted the same device with the same key; `hangs_on` lists them so an application can ask its person which to keep.
  A removed device stays removed, and its key is never admitted again; what a removed or voided writer wrote no longer counts.
  Each exchange carries a digest per writer, so a copy missing a record under what it has seen gets it again.
  The signature covers the household's id (the first device's key), so a record from another group counts for nothing; a value with a number that is not whole is refused.
  A guarded runner (`Trust::guarded`) moves only by the device it names or one before that.
  Copies are bounded per writer only: each writer's deciding admissions and removals, then its newest records up to `MAX_PER_WRITER` and `MAX_BYTES_PER_WRITER`; one writer's flood takes no one else's place.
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

The first runs the unit tests: the merge laws over 1,000 seeds with forged, admitting and removing writers, the attacks on the record (forged writer, forged grant, relabel, ghost device, removals by newer devices, mutual removals, replay, floods, records from another group), the first device standing over 1,500 generated sets of lying records under each removal policy, a generated world of 4 to 5 devices with liars at every rank under both policies (300 seeds by default plus fixed seeds, 30,000 in the ignored `thirty_thousand_generated_worlds_hold`, run with `--release -- --ignored`), with removed and voided devices that keep writing removals, self-removal, key squatting, bring back and late arrival through a relay, the signing vectors, the decision table of `choose`, the lease cases.
The second adds the simulation: three computers and a phone that converge after partitions, over 200 seeds, and a run that starts again on the next computer while its runner sleeps.
Each takes a few seconds, most of it compiling.

## Licence

MPL-2.0, as the repository.

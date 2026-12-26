# hushall

The devices of one household, which computer runs each thing, and who may ask whom.
In prose the name is hushåll ("household" in Swedish); the crate id is plain ASCII.

## What it is

Plain data and pure rules. No sockets, no threads, no async runtime, and no system clock in the default build.
An application brings the network and the time in through two small traits, `Transport` and `Clock`.

- `Household`: the record every device keeps a full copy of.
  Each `Record` sets one `Key` and carries a `Stamp` from a hybrid clock (`Hlc`).
  For each key the newest valid record wins, so copies merge in any order and end alike.
  Every record is signed (Ed25519) by its writer, and a device's id is its public key, so a signature checks against the id itself (`Signer::of`, `DeviceId::of_key`).
  The household's id is a hash of the computer that founded it and of its owner's public key (`Root::found`), so nobody can claim another's; every signature covers it, so a record from another group counts for nothing.
  Which computer is first is a chain of moves in the `Root`, each signed by the owner key of now and by the next one, which it names: the founding computer, until a move names another (`Root::move_to`). Both signatures cover the household's id, the hash of the move before, the number, who is first and both keys, so nobody names a key they do not hold, and a move fits one chain at one place. A move that names a weak key (small order, or not canonical) does not count. The owner key's seed is the recovery code (`recovery_code`, `key_of_code`); a person keeps it, no copy holds it. A `Root` proves itself: whoever passes it on can leave it out or send an old one, and can change nothing in it.
  Every move names a new owner key (`Root::move_to` asks for the key itself, which signs), so a code is the latest of one chain at most, and its number is exactly one more than the one before. Of two chains of one household the longer counts when it carries on the other, so a thief with an old code cannot undo a new one. Two chains that part have no winner (`Learned::Fork`, `ExchangeError::Fork` with the other's root): only a holder of a key that was the owner at that number can make one. Each device keeps the chain it learned first, until its person proves with the latest code of the other that it is theirs (`Root::opens_with`, `Household::follow`). At most `MAX_MOVES` (64) moves are ever made, and a `Root` takes at most `MAX_ROOT_BYTES`.
  One rule decides who belongs: the first computer of now admits each device (`Admit`, with its kind) and removes it; a device may leave by itself; nothing else changes who belongs.
  Who stands is the first computer and every device it admitted that was not removed and did not leave: a pure function of the records a copy holds, in any order.
  Removing and leaving are for good: a device comes back only under a new key, as a new device. The first computer is never removed. After a move only what the new first computer writes counts, in its own time as the first (`Root::run`): it admits again each device its person keeps (`Member::become_first`), and nothing the computer before it signs changes anything, whatever its stamps say. A leave stays for good across moves. When the first computer and the code are both lost, the others start over.
  At most `MAX_ADMITTED` devices are ever admitted.
  Every record has one writer: the device its key names, or the first computer when it names none (`Key::owner`, `Key::writable`). The first computer may also remove a device and write an application's keys that name another; nothing is open to any other device.
  So a device alone writes its own name, abilities, addresses, choices (`runner/<by>/<kind>/<id>`, `fallback/<by>/<kind>/<id>`, `usual/<by>`) and grants; only the first computer writes a label, and the choices whose key names no device. An application's key names its owner in its second part (`Key::own`).
  A name that is not one line of visible text (`readable_name`) is kept and passed on, and reads as no name.
  A guarded runner (`Trust::guarded`) is named only by the first computer.
  Records from a device that does not stand count for nothing: from a key no admission names they wait in a small bounded room, from a device gone they are dropped. `gone` lists the devices that left or were removed, with the last name each stamped before it went. A record counts as seen only once its signature verifies.
  Copies are bounded per writer that stands: its newest records up to `MAX_PER_WRITER` and `MAX_BYTES_PER_WRITER`, or, for at most `MAX_HEAVY` writers admitted as a kind the application declares heavy (`Trust::heavy`), `MAX_PER_HEAVY_WRITER` and `MAX_BYTES_PER_HEAVY_WRITER`; one writer's flood takes no one else's place. A write past its writer's bound is refused at the write (`Refused::Budget`) and lets nothing go that says something: in a full family only a record that was taken back (`null` or empty text) gives its place. `MAX_HOUSEHOLD_BYTES` bounds a whole copy.
  Each exchange carries the `Root` first, so a move reaches a device with the first message of anyone who knows it; two devices of different households refuse each other (`ExchangeError::Another`). Then each exchange carries who belongs first and whole when it differs (`ledger`, at most `MAX_LEDGER_BYTES`; its digest is SHA-256 over the sorted membership records), the last names of gone devices when only they differ, then a digest per writer, so a copy missing a record under what it has seen gets it again; no message passes `MAX_MESSAGE_BYTES`.
- `Thing`: something a computer runs, as `{kind, id}`. The kind is the application's word.
- An assignment: each thing's runner, and where it goes when the runner is away (`Fallback`: the usual order, none, or an order of its own).
  A computer's own copy decides where its own work goes: `assignment_for(thing, asker)` and `usual(asker)` count only what the asker or the first computer wrote; anyone else's choice is a `Suggestion` (`suggestions`), never used.
- Grants: whether one computer lets another device start work on it (`grant/<by>/<to>`).
- Consent: a device's work on a thing goes to another computer only while the choice that counts for it is its own and names that computer (`sends_for`): as the runner, in its order, or in the usual order it falls back to.
  `choose` needs both; a claimed ability alone never picks a computer.
- `choose`: which computer serves a thing now, from the household, what the asker knows of each computer (`Liveness`) and what the work needs.
  It returns every computer it passed over, with the reason.
- `Lease`: how long a runner may go on without being heard.
  It counts the wall clock and the monotonic clock, so a computer that slept past its lease stops when it wakes.
  (On macOS the monotonic clock stands still during sleep.)
- `Member`: one device's copy and the one-call exchange that keeps two copies alike. Each message carries at most 4096 records and 4 MiB; the rest follow next time. The first computer's and the sender's own go first, then one of each other writer in turn, oldest first, so a flood starves no one.
- `Signer::state` and `PublicKey::stated`: a signature over an application's own words, under its own label, that can never be a record's.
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

The first runs the unit tests: who stands as a table; who is first as a table of competing chains, with forged, foreign, replayed and transplanted ones, and ones that name a key their maker does not hold; the same property in generated worlds where the first computer moves and the old one, thieves with an old code, and strangers go on signing (30,000 in the ignored `thirty_thousand_moved_worlds_hold`); only the first computer writes membership; forged and replayed records, records from another group, kind lying, the authority of each data record, a member's flood, keys from outside waiting bounded, the size of who belongs; the property that, for any set of records signed by keys other than the first computer's, who stands is what the first computer's records and valid leaves say, and no device that stands changes but one that left (300 generated worlds by default plus fixed seeds, 30,000 in the ignored `thirty_thousand_generated_worlds_hold`, run with `--release -- --ignored`; liars hold one to three keys that stand and any number from outside, flood, stamp anywhere, copy, reorder, regroup and restart); a message never passing its bound under a flooding liar; two copies converging in a few rounds with an idle exchange near nothing; the signing vectors; the decision table of `choose`; the lease cases.
The second adds the simulation: three computers and a phone that converge after partitions, over 200 seeds, and a run that starts again on the next computer while its runner sleeps.
Each takes a few seconds, most of it compiling.

## Licence

MPL-2.0, as the repository.

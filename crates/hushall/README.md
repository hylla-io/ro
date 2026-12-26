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
- `Lease`: a hold for a length of time.
  It counts on the device's continuous clock (`Clock::continuous`), which goes on through sleep and which nobody can set, so a computer that slept past its lease finds it ended when it wakes, whatever its wall clock says. The other two clocks can only end it sooner: a wall clock set forward counts as sleep, and one set back by more than two seconds ends it.
  The monotonic clock, which stands still while a Mac or a Linux computer sleeps, tells whether the lease ended asleep or awake.
  A clock without a continuous reading holds nothing. `SystemClock` has none: the standard library promises none. An application brings its own (hushall-node's `continuous` module shows how on macOS, Linux and Windows; the one for Windows was never tested through a real sleep).
- `Member`: one device's copy and the one-call exchange that keeps two copies alike. Each message carries at most 4096 records and 4 MiB; the rest follow next time. The first computer's and the sender's own go first, then one of each other writer in turn, oldest first, so a flood starves no one.
- `Signer::state` and `PublicKey::stated`: a signature over an application's own words, under its own label, that can never be a record's.
- `signing_input`: the exact bytes a record's signature covers, pinned by fixed vectors.
- Feature `sim`: also `testkit`, signed households for tests and benches, with keys made from device names (never for anything real).
- `run`: the messages of running work on another computer: `ask/<asker>/<runner>/<run>` (written by the asker only: prepare, start, stop or read) and `ran/<runner>/<asker>/<run>` (written by the runner only: a token, or where the attempt is). `near/<from>/<to>` says only that `from` is there.
  Each is a signed record used once. The household never keeps one or passes it on (`Key::is_message`, `Refused::Message`).
- `remote`: what the two sides of such work decide.
  Starting takes two calls. The asker asks for a token (`Ask::Prepare`); the runner gives one for this asker, run, attempt and text, with its protocol number and its times (`Ready`). The token is good for two minutes on the runner's own continuous clock, for one start, and only while the runner's program runs. The start carries the token, the number and the times, signed. A start without a good token is never taken, so nothing rests on two computers' clocks agreeing. An attempt has one token: asked again, the runner gives the same one, and a question signed more than two minutes ago gets no answer. A runner without a continuous clock gives none (`RunRefused::NoClock`).
  The runner answers every ask with `take`: it checks the signature, whose link it came over, that the ask names this computer and that both devices belong, and is silent when one of these fails. Then it checks the protocol, the text's size and hash, the token and its times, its own grant, the asker's choice, the keys, its settings, the asker's daily limit and its free places, in that order. What it knows of the attempt already it answers first, so a start that comes twice runs once. It keeps a row (`Ledger`) before anything starts. Each call reads the rows once and hands the ledger all its changes in one `commit`, which makes all of them or none; the ledger owns that transaction, so an application wraps the calls in none. It says that an attempt is over only when no token of that attempt is good any more. It says that one never started only when it still knows that; of an attempt whose row is gone it says `RunState::NotKnown`.
  A `Desk` holds what a runner keeps in memory only: the tokens, the attempts that run, and the ends it could not write yet, which `settle` tries again. An end is forgotten only once it is committed. `settle` also ends an attempt whose hold is gone, so call `end` first and let go of the hold after it. When the rows of an attempt are lost while its hold is alive, the runner says nothing of that run and still counts it as running. One for each run of the program.
  While it works the runner asks the `Hold` that `take` gave it before each step. The hold has two leases, both from the moment the start was taken: one ends when the runner has heard from no other device that belongs for `ALONE_AFTER` (three minutes); the other is the end, and nothing renews it. Only a `Contact` renews the first: another device's own signed word, and each word once. The three minutes count from when the word came, not from when the contact is passed on, so one that is kept keeps nothing going. Neither a hold nor a contact can be copied. The secret of a link is not enough, and a step never counts. Each step also reads the grant and the asker's choice again. A stop reaches the hold at once, also one that comes before the application has noted the run. Right before an act that others see, `Hold::act` looks once more.
  `clear` is for the runner's own person: it frees an asker's daily limit, and lets its old rows make room.
  The asker follows an attempt with `Asked`, which gives out the signed start only while its token can be good. It may start another only when the runner said, signed, that this one is over, or when the longest it can last has passed on the asker's own monotonic clock: the token's time, the end and one step, as the runner signed them. Silence alone never allows a second, and neither does a call that failed.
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

The first runs the unit tests: who stands as a table; who is first as a table of competing chains, with forged, foreign, replayed and transplanted ones, and ones that name a key their maker does not hold; the same property in generated worlds where the first computer moves and the old one, thieves with an old code, and strangers go on signing (30,000 in the ignored `thirty_thousand_moved_worlds_hold`); only the first computer writes membership; forged and replayed records, records from another group, kind lying, the authority of each data record, a member's flood, keys from outside waiting bounded, the size of who belongs; the property that, for any set of records signed by keys other than the first computer's, who stands is what the first computer's records and valid leaves say, and no device that stands changes but one that left (300 generated worlds by default plus fixed seeds, 30,000 in the ignored `thirty_thousand_generated_worlds_hold`, run with `--release -- --ignored`; liars hold one to three keys that stand and any number from outside, flood, stamp anywhere, copy, reorder, regroup and restart); a message never passing its bound under a flooding liar; two copies converging in a few rounds with an idle exchange near nothing; the signing vectors; the decision table of `choose`; the lease cases; every reason to refuse a start, as a table; what a token is good for; what counts as a contact; what a runner's hold ends on; which word lets an asker start again.
The second adds the simulation: three computers and a phone that converge after partitions, over 200 seeds, and a run whose computer sleeps, is cut off, or is cut off from the asker alone, over 100 seeds; and two computers whose lids close, clocks are set (also in the moment of waking), programs start again, disks fill and grants come and go, while calls are lost, the newest start comes late, people stop runs, the asker sleeps and starts again, and old signed asks and answers come again, over 400 seeds: an attempt acts on one computer in one go, two never act at once, none takes a step after its stop, and a computer that hears nobody stops in time.
Each takes a few seconds, most of it compiling.

## Licence

MPL-2.0, as the repository.

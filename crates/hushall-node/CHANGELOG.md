# Changelog

This crate is never published. It follows semantic versioning all the same.

## Unreleased

- Runs go through `hushall::remote`: signed asks and answers (`/v1/run/ask` replaces `/v1/run/start` and `/v1/run/events`), a token before each start, a signed word between two devices after each exchange (`/v1/near`), rows on disk (`runs.json`, `FileLedger`), a hold that only another device's contact renews, and a daily limit for each asker. Fixed: any member could read any run; two askers with one run id shared a run; a late older attempt stopped a newer one; a runner's own steps kept it going while cut off; an asker started a second attempt on silence alone.
- `continuous`: the system's clock that goes on through sleep, by one call of libc or windows-sys; `NodeClock` reads it. A node answers `/v1/near` only when the word it got counted.
- `--alone-ms` replaces `--lease-ms`; `--run-end-ms`, `--fresh-ms` and `--longest-step-ms` are new. `Config::terms` replaces `Config::lease`.
- `/control/stop`, `cut`, `lose-answer`, `run-cap`, `sign-ask` and `send-ask`. `/control/state` reports the rows, `unanswered`, and for each ask how its attempts ended.
- Bench: 19 scenarios; the last new one sends a caught read again. The next computer starts only once the attempt before must be over; seven new ones about runs. The loopback level runs two households at once (`bench::run_loopback`).
- `/control/become-first` takes the next recovery code as `next`, not the next owner's public key: the next key signs the move too.
- Ids are keys: a node's id in the household is its record key (`DeviceId::of_key`). `--id` is now only its name. `/control/state` reports `id` (the key), `name`, `first`, `member`, `gone` (each with `removed` or `left`), `links`, `outbox` and `refused_why`; it no longer reports `removed`. `Config::id` is now `Config::name`.
- New membership rule: only the first computer admits (`{"kind": …}`) and removes; a device may leave by itself. `Trust` lost its removal field.
- A node forgets the secret, the address and the introductions of a device that was removed or left.
- `/control/start-over`: a new record key, so a new id, an empty household whose first computer is the node itself, and no links, introductions or runs from before. `FileStore::new_record_key`.
- The node's wire takes messages up to `hushall::MAX_MESSAGE_BYTES`.
- Bench: ten scenarios. A computer that lies changes nobody's membership; an introduction comes only from the first computer; the first computer removes a computer; a device leaves; the first computer is lost and another computer starts over with a new phone (`ipad`, a new service in `compose.yaml`). The removal, liar, "void unless kept" and old start-over scenarios are gone. Every wait polls a node's own report; the fixed sleeps are gone.

- Signed records: a node makes its record key once (`record.key`, owner-only) and signs every record with it. `/control/trust` tells it the household's first device and key (kept in `root.json`); `/control/state` reports its `key`, whether it is `admitted`, and the `grants` it holds. `/control/lie` sends a peer records signed with the node's own key but stamped as it likes, for the bench. `FileStore::load` takes the `Trust`; `FileStore::record_key`, `root` and `set_root`. No new flag.
- Bench: Studio admits every device with its key and kind; the new last scenario has a member that lies ignored and then removed.

- A node stamps its household edits, and takes in others' records, by its clock corrected with `hushall::correction` over the offsets its signed calls learned from the peers it heard. A node whose clock is fast no longer writes records the others hold back. Leases keep its own clock. `/control/state` reports the correction as `clock_correction_ms`.
- Bench: in "a clock ten minutes off", each off clock learns how far it is off; what the fast computer writes, and what the others write, is taken in at once, before and after its clock is set right.
- Introductions: `/control/introduce` makes a node introduce two devices it shares a secret with; each side takes its sealed half from `/v1/introductions` with `/control/collect`. A node forgets an introduced secret once either side or the introducer is removed. `/control/state` lists them as `introduced`. No new flag.
- Bench: the iPhone and Late start as strangers; the new last scenario has Studio introduce them while Late sleeps, both take one secret, the iPhone then speaks to Late directly, and a removal ends it.

## 0.1.0

- First version: the node (household exchange, liveness, a counting runner, a control port), and the bench with its loopback and Docker levels.

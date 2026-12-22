# Changelog

This crate is never published. It follows semantic versioning all the same.

## Unreleased

- A node stamps its household edits, and takes in others' records, by its clock corrected with `hushall::correction` over the offsets its signed calls learned from the peers it heard. A node whose clock is fast no longer writes records the others hold back. Leases keep its own clock. `/control/state` reports the correction as `clock_correction_ms`.
- Bench: in "a clock ten minutes off", each off clock learns how far it is off; what the fast computer writes, and what the others write, is taken in at once, before and after its clock is set right.
- Introductions: `/control/introduce` makes a node introduce two devices it shares a secret with; each side takes its sealed half from `/v1/introductions` with `/control/collect`. A node forgets an introduced secret once either side or the introducer is removed. `/control/state` lists them as `introduced`. No new flag.
- Bench: the iPhone and Late start as strangers; the new last scenario has Studio introduce them while Late sleeps, both take one secret, the iPhone then speaks to Late directly, and a removal ends it.

## 0.1.0

- First version: the node (household exchange, liveness, a counting runner, a control port), and the bench with its loopback and Docker levels.

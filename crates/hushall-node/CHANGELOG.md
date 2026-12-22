# Changelog

This crate is never published. It follows semantic versioning all the same.

## Unreleased

- A node stamps its household edits, and takes in others' records, by its clock corrected with `hushall::correction` over the offsets its signed calls learned from the peers it heard. A node whose clock is fast no longer writes records the others hold back. Leases keep its own clock. `/control/state` reports the correction as `clock_correction_ms`.
- Bench: in "a clock ten minutes off", each off clock learns how far it is off; what the fast computer writes, and what the others write, is taken in at once, before and after its clock is set right.

## 0.1.0

- First version: the node (household exchange, liveness, a counting runner, a control port), and the bench with its loopback and Docker levels.

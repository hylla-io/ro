//! A headless member of a hushåll household, for benches: the household
//! exchange over HTTP, liveness, and runs of a counting runner, in one
//! process that a bench starts, stops, pauses and cuts off.
//!
//! Never shipped in an application: the workspace check
//! `check-hushall-boundary` refuses any application crate or bundle that
//! names it.
//!
//! - [`node`]: one member: its listeners and its threads.
//! - [`clock`]: its clocks, with a wall clock set off at will and a lid that
//!   stops the monotonic clock, as sleep does.
//! - [`runner`]: the counting runner, and the check a computer makes before
//!   it starts anyone's work.
//! - [`store`]: the household in a JSON file.
//! - [`bench`]: the scenarios, and the two ways to run them: processes on
//!   loopback, or containers on a Docker network.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::dbg_macro, clippy::print_stderr, clippy::print_stdout)]

use hushall_auth::{Headers, Scheme};

pub mod bench;
pub mod clock;
pub mod node;
pub mod runner;
pub mod store;

/// The bench's wire words. An application passes its own.
pub const SCHEME: Scheme = Scheme {
    code_label: "hushall-node code v1",
    key_label: "hushall-node key v1",
    record_label: "hushall-node record v1",
    headers: Headers {
        device: "x-hushall-device",
        ts: "x-hushall-ts",
        nonce: "x-hushall-nonce",
        sig: "x-hushall-sig",
    },
};

/// Is this computer awake, and what can it do now.
pub const PING_PATH: &str = "/v1/ping";
/// Start an attempt of a run.
pub const RUN_START_PATH: &str = "/v1/run/start";
/// The events of an attempt after a number.
pub const RUN_EVENTS_PATH: &str = "/v1/run/events";
/// The introductions waiting for the caller ([`hushall::introduce`]).
pub const INTRODUCTIONS_PATH: &str = "/v1/introductions";
/// The device id the bench signs its control calls as.
pub const BENCH_ID: &str = "bench";

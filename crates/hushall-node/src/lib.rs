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
//! - [`continuous`]: the system's clock that goes on through sleep. The only
//!   module with unsafe code.
//! - [`runner`]: the counting runner.
//! - [`store`]: the household, and the rows of the runs others asked for, in
//!   JSON files.
//! - [`bench`]: the scenarios, and the two ways to run them: processes on
//!   loopback, or containers on a Docker network.
#![deny(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::dbg_macro, clippy::print_stderr, clippy::print_stdout)]

use hushall_auth::{Headers, Scheme};

pub mod bench;
pub mod clock;
pub mod continuous;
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
/// Prepare, start, stop or read an attempt of a run: a signed ask, and the
/// work's text. The runner's signed word comes back.
pub const RUN_ASK_PATH: &str = "/v1/run/ask";
/// The caller's signed word that it is there, and the other's in answer.
pub const NEAR_PATH: &str = "/v1/near";
/// The introductions waiting for the caller ([`hushall::introduce`]).
pub const INTRODUCTIONS_PATH: &str = "/v1/introductions";
/// The device id the bench signs its control calls as.
pub const BENCH_ID: &str = "bench";

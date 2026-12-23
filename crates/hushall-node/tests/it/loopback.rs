//! The bench's first level: six devices, and a seventh in the last
//! scenario, as processes of this computer.
//! It needs SIGSTOP, so it runs where processes take signals.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hushall_node::bench::{self, Loopback};

#[test]
fn the_household_holds_between_processes_on_one_computer() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hushall-loopback-{}", std::process::id()));
    let node = PathBuf::from(env!("CARGO_BIN_EXE_hushall-node"));
    let started = Instant::now();
    let mut machines = Loopback::new(node, root.clone()).unwrap();
    let mut lines = Vec::new();
    let result = bench::run(&mut machines, &mut |line| lines.push(line.to_owned()));
    drop(machines);
    assert!(
        result.is_ok(),
        "{}\n{}",
        lines.join("\n"),
        result.unwrap_err()
    );
    assert_eq!(lines.len(), bench::SCENARIOS.len() + 2, "{lines:?}");
    assert!(!root.exists(), "the bench removed its folders");
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

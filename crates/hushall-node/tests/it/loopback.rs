//! The bench's first level: two households at once, each of six devices, and
//! a seventh in the last scenario, as processes of this computer.
//! It needs SIGSTOP, so it runs where processes take signals.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hushall_node::bench;

#[test]
fn the_household_holds_between_processes_on_one_computer() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hushall-loopback-{}", std::process::id()));
    let node = PathBuf::from(env!("CARGO_BIN_EXE_hushall-node"));
    let started = Instant::now();
    let mut lines = Vec::new();
    let result = bench::run_loopback(&node, &root, &mut |line| lines.push(line.to_owned()));
    assert!(
        result.is_ok(),
        "{}\n{}",
        lines.join("\n"),
        result.unwrap_err()
    );
    for (name, _) in bench::SCENARIOS {
        let ok = format!("ok   {name} (");
        assert!(lines.iter().any(|line| line.starts_with(&ok)), "{name}");
    }
    assert!(!root.exists(), "the bench removed its folders");
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

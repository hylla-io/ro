//! `cargo xtask privacy-report`: a thin wrapper that runs the node driver in
//! `scripts/privacy-report/run.mjs` from the repository root. The driver
//! builds the Mac test app and the simulator app, measures what websites see
//! from ro, and keeps `docs/protection.html` current with `--write-docs`.
//! See `docs/privacy-report.md`.
//!
//! The wrapper checks the options first, so a typo fails before a long build.

use std::path::Path;
use std::process::Command;

const SCRIPT: &str = "scripts/privacy-report/run.mjs";
const FLAGS: [&str; 8] = [
    "--mac-only",
    "--no-simulators",
    "--write-docs",
    "--yes",
    "--no-build",
    "--docs-only",
    "--help",
    "-h",
];
const WITH_VALUE: [&str; 2] = ["--out", "--from"];

/// The arguments for `node`: the script, then the options as given.
fn node_arguments(arguments: &[String]) -> Result<Vec<String>, String> {
    let mut checked = vec![SCRIPT.to_owned()];
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        if FLAGS.contains(&argument.as_str()) {
            checked.push(argument.clone());
        } else if WITH_VALUE.contains(&argument.as_str()) {
            let value = rest
                .next()
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("{argument} needs a folder"))?;
            checked.push(argument.clone());
            checked.push(value.clone());
        } else {
            return Err(format!(
                "unknown option {argument}; see cargo xtask privacy-report --help"
            ));
        }
    }
    Ok(checked)
}

/// Runs the driver and gives back its exit code: 0 when every check passed,
/// 1 when one failed, 2 when the run could not be done.
pub(crate) fn run(arguments: &[String]) -> i32 {
    let node_arguments = match node_arguments(arguments) {
        Ok(checked) => checked,
        Err(error) => {
            eprintln!("privacy report: {error}");
            return 2;
        }
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut child = match Command::new("node")
        .args(&node_arguments)
        .current_dir(&root)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            eprintln!("privacy report: could not start node: {error}");
            return 2;
        }
    };
    // Ctrl-C reaches the driver too, which stops its test app and deletes its
    // simulators before it ends; this process waits for that.
    ignore_interrupts();
    match child.wait() {
        Ok(status) => status.code().unwrap_or(2),
        Err(error) => {
            eprintln!("privacy report: {error}");
            2
        }
    }
}

#[cfg(target_os = "macos")]
fn ignore_interrupts() {
    // SAFETY: setting a signal's disposition to "ignore" has no handler to run
    // and touches no Rust state; the child already has its own disposition.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGTERM, libc::SIG_IGN);
    }
}

#[cfg(not(target_os = "macos"))]
fn ignore_interrupts() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn the_script_comes_first_and_the_options_pass_through_in_order() {
        let given = strings(&["--mac-only", "--out", "/tmp/r", "--write-docs", "--yes"]);
        assert_eq!(
            node_arguments(&given),
            Ok(strings(&[
                SCRIPT,
                "--mac-only",
                "--out",
                "/tmp/r",
                "--write-docs",
                "--yes"
            ]))
        );
        assert_eq!(node_arguments(&[]), Ok(strings(&[SCRIPT])));
    }

    #[test]
    fn every_documented_option_is_accepted() {
        for flag in FLAGS {
            assert!(node_arguments(&strings(&[flag])).is_ok(), "{flag}");
        }
        for option in WITH_VALUE {
            assert!(
                node_arguments(&strings(&[option, "dir"])).is_ok(),
                "{option}"
            );
        }
    }

    #[test]
    fn a_typo_or_a_missing_folder_fails_before_anything_runs() {
        assert!(node_arguments(&strings(&["--write-doc"]))
            .unwrap_err()
            .contains("unknown option --write-doc"));
        assert_eq!(
            node_arguments(&strings(&["--out"])),
            Err("--out needs a folder".to_owned())
        );
        assert_eq!(
            node_arguments(&strings(&["--from", "--yes"])),
            Err("--from needs a folder".to_owned())
        );
    }

    #[test]
    fn the_driver_script_exists_where_the_wrapper_looks() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        assert!(root.join(SCRIPT).is_file());
    }
}

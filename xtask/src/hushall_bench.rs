//! `cargo xtask hushall-bench <loopback|docker> [--keep-image]`: builds the
//! household bench node and driver (crates/hushall-node), then runs the
//! bench.
//!
//! - `loopback`: two households at once, each of six devices as processes of this
//!   computer. About 12 seconds.
//! - `docker`: six devices as Linux containers on one Docker network; the
//!   node is built inside the image. Needs a running Docker engine. The
//!   bench removes its containers, network and image when it ends;
//!   `--keep-image` keeps the image for the next run.

use std::path::Path;
use std::process::Command;

pub(crate) fn run(arguments: &[String]) -> Result<(), String> {
    let level = arguments.first().map(String::as_str);
    let keep_image = arguments[1..].iter().any(|a| a == "--keep-image");
    let unknown = arguments.iter().skip(1).find(|a| *a != "--keep-image");
    if !matches!(level, Some("loopback" | "docker")) || unknown.is_some() {
        return Err("usage: cargo xtask hushall-bench <loopback|docker> [--keep-image]".into());
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("no repository folder")?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let built = Command::new(cargo)
        .args([
            "build",
            "--locked",
            "--quiet",
            "--package",
            "hushall-node",
            "--bins",
        ])
        .current_dir(repository)
        .status()
        .map_err(|e| format!("cargo build: {e}"))?;
    if !built.success() {
        return Err("the bench did not build".into());
    }
    // The bench lands beside this program: the same target folder and
    // profile.
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bench = me.with_file_name(format!("hushall-bench{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(&bench);
    command.arg(level.unwrap_or_default());
    if level == Some("docker") {
        command.arg("--repo").arg(repository);
        if keep_image {
            command.arg("--keep-image");
        }
    }
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", bench.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the {} bench failed", level.unwrap_or_default()))
    }
}

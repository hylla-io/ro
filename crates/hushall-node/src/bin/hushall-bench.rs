//! `hushall-bench`: runs the household bench.
//!
//! ```text
//! hushall-bench loopback                       devices as processes on 127.0.0.1
//! hushall-bench docker --repo DIR [--keep-image]  devices as containers on one network
//! ```
//!
//! The node binary is found beside this one. Every process, container,
//! network and image the bench makes, it removes when it ends.

use std::path::PathBuf;

use hushall_node::bench::{self, Docker, Loopback};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut say = |line: &str| println!("{line}");
    let result = match args.first().map(String::as_str) {
        Some("loopback") => loopback(&mut say),
        Some("docker") => docker(&args[1..], &mut say),
        _ => Err("usage: hushall-bench <loopback|docker --repo DIR [--keep-image]>".into()),
    };
    if let Err(error) = result {
        eprintln!("hushall-bench: {error}");
        std::process::exit(1);
    }
}

fn loopback(say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = me.parent().ok_or("no folder")?;
    let node = dir.join(format!("hushall-node{}", std::env::consts::EXE_SUFFIX));
    let root = dir.join(format!("hushall-bench-{}", std::process::id()));
    let mut machines = Loopback::new(node, root)?;
    bench::run(&mut machines, say)
}

fn docker(args: &[String], say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let mut repository = None;
    let mut keep_image = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                repository = args.get(i).map(PathBuf::from);
            }
            "--keep-image" => keep_image = true,
            other => return Err(format!("unknown flag {other}")),
        }
        i += 1;
    }
    let repository = repository.ok_or("--repo is needed")?;
    say("building the node's image");
    let mut machines = Docker::new(&repository, keep_image)?;
    bench::run(&mut machines, say)
}

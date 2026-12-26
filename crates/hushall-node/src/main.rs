//! `hushall-node`: one household member, for benches. Never shipped.
//!
//! ```text
//! hushall-node --id NAME --control ADDR --state DIR [--listen ADDR] [--loopback]
//!              [--clock-offset-ms N] [--step-ms N] [--tick-ms N]
//!              [--call-timeout-ms N] [--probe-timeout-ms N]
//!              [--alone-ms N] [--run-end-ms N] [--fresh-ms N] [--longest-step-ms N]
//!              [--ability WORD]... [--peer KEY-ID=HOST:PORT]...
//! hushall-node ctl --state DIR PATH        (the body on stdin; the answer on stdout)
//! ```
//!
//! `--id` is the node's name, for the bench's logs; its id in the household
//! is its record key, made in its folder. A peer is named by that id.
//!
//! Once listening it prints one line of JSON, `{"listen":…,"control":…}`,
//! and runs until it is stopped.

use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hushall::remote::Terms;
use hushall::{DeviceId, Transport};
use hushall_http::{HttpTransport, PeerRule};
use hushall_node::clock::NodeClock;
use hushall_node::node::{
    bench_id, wire, Config, Node, PairSecrets, CONTROL_ADDR_FILE, CONTROL_KEY_FILE,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("ctl") => ctl(&args[1..]),
        _ => serve(&args),
    };
    if let Err(error) = result {
        eprintln!("hushall-node: {error}");
        std::process::exit(2);
    }
}

fn value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or(format!("{flag} needs a value"))
}

fn number<T: std::str::FromStr>(text: &str, flag: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("{flag}: not a number: {text}"))
}

/// The node's flags.
fn parse(args: &[String]) -> Result<Config, String> {
    let ms = Duration::from_millis;
    let mut config = Config {
        name: String::new(),
        listen: None,
        control: SocketAddr::from(([127, 0, 0, 1], 0)),
        state: PathBuf::new(),
        clock_offset_ms: 0,
        terms: Terms::default(),
        step: ms(1_000),
        tick: ms(1_000),
        call_timeout: ms(5_000),
        probe_timeout: ms(2_000),
        abilities: Vec::new(),
        rule: PeerRule::Tailnet,
        peers: Vec::new(),
    };
    let (mut id, mut state) = (false, false);
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--id" => {
                let name = value(args, &mut i, flag)?;
                DeviceId::new(name).map_err(|e| format!("--id {name}: {e}"))?;
                config.name = name.to_owned();
                id = true;
            }
            "--listen" => config.listen = Some(number(value(args, &mut i, flag)?, flag)?),
            "--control" => config.control = number(value(args, &mut i, flag)?, flag)?,
            "--state" => {
                config.state = PathBuf::from(value(args, &mut i, flag)?);
                state = true;
            }
            "--loopback" => config.rule = PeerRule::TailnetOrLoopback,
            "--clock-offset-ms" => {
                config.clock_offset_ms = number(value(args, &mut i, flag)?, flag)?
            }
            "--alone-ms" => {
                config.terms.alone_after = ms(number(value(args, &mut i, flag)?, flag)?)
            }
            "--run-end-ms" => config.terms.run_end = ms(number(value(args, &mut i, flag)?, flag)?),
            "--fresh-ms" => config.terms.fresh_for = ms(number(value(args, &mut i, flag)?, flag)?),
            "--longest-step-ms" => {
                config.terms.longest_step = ms(number(value(args, &mut i, flag)?, flag)?)
            }
            "--step-ms" => config.step = ms(number(value(args, &mut i, flag)?, flag)?),
            "--tick-ms" => config.tick = ms(number(value(args, &mut i, flag)?, flag)?),
            "--call-timeout-ms" => {
                config.call_timeout = ms(number(value(args, &mut i, flag)?, flag)?)
            }
            "--probe-timeout-ms" => {
                config.probe_timeout = ms(number(value(args, &mut i, flag)?, flag)?)
            }
            "--ability" => config.abilities.push(value(args, &mut i, flag)?.to_owned()),
            "--peer" => {
                let text = value(args, &mut i, flag)?;
                let (peer, address) = text
                    .split_once('=')
                    .ok_or(format!("--peer {text}: want ID=HOST:PORT"))?;
                config.peers.push((
                    DeviceId::new(peer).map_err(|e| e.to_string())?,
                    address.to_owned(),
                ));
            }
            other => return Err(format!("unknown flag {other}")),
        }
        i += 1;
    }
    if !id || !state {
        return Err("--id and --state are needed".into());
    }
    if !config.control.ip().is_loopback() {
        return Err("--control must be a loopback address".into());
    }
    Ok(config)
}

fn serve(args: &[String]) -> Result<(), String> {
    let config = parse(args)?;
    let node = Node::start(config).map_err(|e| e.to_string())?;
    let ready = serde_json::json!({
        "listen": node.listen_addr().map(|addr| addr.to_string()),
        "control": node.control_addr().to_string(),
    });
    println!("{ready}");
    loop {
        std::thread::park();
    }
}

/// One control call to the node whose folder is given, as the bench.
fn ctl(args: &[String]) -> Result<(), String> {
    let (state, path) = match args {
        [flag, state, path] if flag == "--state" => (PathBuf::from(state), path.clone()),
        _ => return Err("usage: hushall-node ctl --state DIR PATH".into()),
    };
    let read =
        |name: &str| std::fs::read_to_string(state.join(name)).map_err(|e| format!("{name}: {e}"));
    let key =
        hushall_auth::unb64(read(CONTROL_KEY_FILE)?.trim()).ok_or("an unreadable control key")?;
    let address = read(CONTROL_ADDR_FILE)?;
    let mut body = Vec::new();
    std::io::stdin()
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    let node = DeviceId::new("node").map_err(|e| e.to_string())?;
    let secrets = Arc::new(PairSecrets::default());
    secrets.set(node.clone(), key);
    let transport = HttpTransport::new(
        bench_id(),
        wire(PeerRule::TailnetOrLoopback),
        secrets,
        Arc::new(NodeClock::new(0)),
    );
    transport.set_addresses(node.clone(), vec![address.trim().to_owned()]);
    let answer = transport
        .call(&node, &path, &body, Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    println!("{}", String::from_utf8_lossy(&answer));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn flags_read_as_written_and_bad_ones_are_refused() {
        let config = parse(&args(
            "--id air --state /s --listen 127.0.0.1:0 --loopback --clock-offset-ms -600000 --alone-ms 2000 --run-end-ms 20000 --peer studio=studio:7700 --ability gpu",
        ))
        .unwrap();
        assert_eq!(config.name, "air");
        assert_eq!(config.clock_offset_ms, -600_000);
        assert_eq!(
            config.terms,
            Terms {
                alone_after: Duration::from_secs(2),
                run_end: Duration::from_secs(20),
                ..Terms::default()
            }
        );
        assert_eq!(config.rule, PeerRule::TailnetOrLoopback);
        assert_eq!(
            config.peers,
            vec![(DeviceId::new("studio").unwrap(), "studio:7700".to_owned())]
        );
        assert_eq!(config.abilities, ["gpu"]);
        for bad in [
            "--state /s",
            "--id air",
            "--id air --state /s --control 0.0.0.0:7701",
            "--id air --state /s --run-end-ms soon",
            "--id air --state /s --peer studio",
            "--id air --state /s --what",
            "--id ../x --state /s",
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
    }
}

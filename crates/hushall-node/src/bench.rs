//! The bench: one list of scenarios, run on machines of two kinds.
//!
//! - [`Loopback`]: each device a process of this computer, on 127.0.0.1
//!   ports the system chooses. A closed lid is SIGSTOP to a process the
//!   bench started itself, by its exact process id; offline is the node
//!   closing its listener and failing its calls.
//! - [`Docker`]: each device a container on one Docker network, whose
//!   addresses lie in the tailnet range, so the product's own peer rule
//!   holds. A closed lid is `docker pause`; offline is `docker network
//!   disconnect`.
//!
//! A node is started under a name ("studio"); its id in the household is
//! its record key, which the bench reads from the node and uses for every
//! household key, peer and value. Studio is the first computer.
//!
//! Both kinds give each node the same clock offsets, times and step, and the
//! scenarios read only what nodes report. Every wait is a bound on polling
//! for a state, never a sleep that hopes the state came.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hushall::remote::MIN_RUN_MICRO_USD;
use hushall::run::PROTOCOL;
use hushall::{recovery_code, DeviceId, PublicKey, RecordKey, Root, Transport};
use hushall_http::{HttpTransport, PeerRule};
use serde_json::{json, Value};

use crate::clock::{real_ms, NodeClock};
use crate::node::{bench_id, wire, PairSecrets, CONTROL_KEY_FILE};
use crate::runner::STEP_MICRO_USD;

/// One device of the bench.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// The node's name: its `--id` flag, and its container's host name.
    /// Never its id in the household, which is its key.
    pub node: &'static str,
    /// The name it gives itself in the household.
    pub name: &'static str,
    /// Whether it serves the household (a phone does not).
    pub listens: bool,
    /// How far its wall clock is set off, in milliseconds.
    pub clock_offset_ms: i64,
}

const TEN_MINUTES_MS: i64 = 600_000;

/// The bench's devices at the start. The compose file names the same.
pub const NODES: [Spec; 6] = [
    Spec {
        node: "studio",
        name: "Studio",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        node: "air",
        name: "Air",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        node: "cloud",
        name: "Cloud",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        node: "iphone",
        name: "iPhone",
        listens: false,
        clock_offset_ms: 0,
    },
    Spec {
        node: "late",
        name: "Late",
        listens: true,
        clock_offset_ms: -TEN_MINUTES_MS,
    },
    Spec {
        node: "fast",
        name: "Fast",
        listens: true,
        clock_offset_ms: TEN_MINUTES_MS,
    },
];
/// A phone started in the last scenario, new to everyone: it joins the
/// group a computer starts over. The compose file names it too.
pub const NEWCOMER: Spec = Spec {
    node: "ipad",
    name: "iPad",
    listens: false,
    clock_offset_ms: 0,
};
/// The devices whose clocks agree.
const IN_STEP: [&str; 4] = ["studio", "air", "cloud", "iphone"];
/// Every device of the start.
const ALL: [&str; 6] = ["studio", "air", "cloud", "iphone", "late", "fast"];
/// Two devices given no secret for each other at the start: Studio
/// introduces them.
const STRANGERS: (&str, &str) = ("iphone", "late");
/// How long a runner goes on hearing from no other device.
pub const ALONE_MS: u64 = 2_000;
/// The longest an attempt lasts, but one whose asker allows less.
pub const RUN_END_MS: u64 = 20_000;
/// How long the token a start needs is good for.
pub const FRESH_MS: u64 = 2_000;
/// The longest a runner goes on past the end of its hold.
pub const LONGEST_STEP_MS: u64 = 500;
/// Time between two steps of a run.
pub const STEP_MS: u64 = 100;
/// How often a node exchanges and asks after its runs.
pub const TICK_MS: u64 = 150;
/// The household port in a container.
pub const HOUSEHOLD_PORT: u16 = 7700;
/// The control port in a container (loopback inside it).
pub const CONTROL_PORT: u16 = 7701;

/// The node flags every machine of the bench runs with.
pub fn common_flags() -> Vec<String> {
    [
        ("--alone-ms", ALONE_MS),
        ("--run-end-ms", RUN_END_MS),
        ("--fresh-ms", FRESH_MS),
        ("--longest-step-ms", LONGEST_STEP_MS),
        ("--step-ms", STEP_MS),
        ("--tick-ms", TICK_MS),
        ("--call-timeout-ms", 1_000),
        ("--probe-timeout-ms", 1_000),
    ]
    .into_iter()
    .flat_map(|(flag, value)| [flag.to_owned(), value.to_string()])
    .collect()
}

/// The machines a bench runs on. Each device is named by its node name.
pub trait Machines {
    /// Starts one device.
    fn start(&mut self, spec: &Spec) -> Result<(), String>;
    /// Where the others reach `node`'s household listener.
    fn address(&self, node: &str) -> String;
    /// One control call to `node`.
    fn control(&mut self, node: &str, path: &str, body: &Value) -> Result<Value, String>;
    /// Its lid closes: the process or container stops.
    fn sleep(&mut self, node: &str) -> Result<(), String>;
    /// It wakes.
    fn wake(&mut self, node: &str) -> Result<(), String>;
    /// It goes off the network.
    fn offline(&mut self, node: &str) -> Result<(), String>;
    /// It comes back on.
    fn online(&mut self, node: &str) -> Result<(), String>;
}

/// What a scenario drives: the machines, and the household id each node
/// reported.
pub struct Bench<'a> {
    m: &'a mut dyn Machines,
    ids: BTreeMap<String, String>,
    /// The groups' recovery code: only the bench holds it, as a person does.
    code: RecordKey,
}

type Scenario = fn(&mut Bench<'_>) -> Result<(), String>;

/// The scenarios, in order: each starts from where the one before left, but
/// see [`PART`].
pub const SCENARIOS: [(&str, Scenario); 19] = [
    ("join and converge: the first computer admits each device", join),
    (
        "the runner sleeps and the asker starts the run on the next computer once its time must be out",
        runner_sleeps,
    ),
    (
        "the woken runner stops as slept before another step",
        woken_runner_stops,
    ),
    (
        "a runner cut off from everyone stops as alone and says so when it is back",
        cut_off_runner_stops,
    ),
    (
        "a runner that hears the phone but not the asker goes on, and nobody starts a second",
        only_the_phone_is_heard,
    ),
    (
        "a grant withdrawn stops the run before its next step",
        grant_withdrawn,
    ),
    (
        "a start replayed, passed on, altered or signed for another group starts nothing",
        bad_starts,
    ),
    (
        "another member neither reads nor stops a run",
        run_is_the_askers,
    ),
    (
        "a caught read shown again gets no answer",
        caught_read,
    ),
    (
        "a start whose answer is lost is followed, not forgotten",
        answer_lost,
    ),
    (
        "a daily limit cuts a run short, then refuses the next",
        cap_reached,
    ),
    (
        "a partition heals to one winner everywhere",
        partition_heals,
    ),
    (
        "a clock ten minutes off is heard, learns how far, and its edits are taken in at once",
        clock_off,
    ),
    (
        "a computer that lies changes nobody's membership",
        liar_changes_nothing,
    ),
    (
        "an introduction comes only from the first computer and reaches a sleeping side when it wakes",
        introduction,
    ),
    (
        "the first computer removes a computer: every device learns it, refuses it, and drops its links",
        first_removes,
    ),
    (
        "a device leaves: every device learns it, refuses it, and its introduction ends",
        device_leaves,
    ),
    (
        "the first computer is stolen: the code moves the group",
        code_moves_the_group,
    ),
    (
        "no code: a computer starts over and a new phone joins it",
        start_over,
    ),
];

/// The scenarios before this place, and those from it on, need only the first
/// one ([`join`]) before them: a household of its own can run either part.
const PART: usize = 4;

/// Runs every scenario in order, on one household.
pub fn run(machines: &mut dyn Machines, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let started = Instant::now();
    run_some(machines, &SCENARIOS, say)?;
    passed(started, say);
    Ok(())
}

/// Runs the scenarios on processes of this computer: two households at once,
/// each with its own processes, ports and folder under `root`, and each with
/// one part of the list.
pub fn run_loopback(node: &Path, root: &Path, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let started = Instant::now();
    let mut rest = SCENARIOS[..1].to_vec();
    rest.extend_from_slice(&SCENARIOS[PART..]);
    let (sender, lines) = std::sync::mpsc::channel::<String>();
    let results = std::thread::scope(|scope| {
        let parts = [("one", &SCENARIOS[..PART]), ("two", rest.as_slice())];
        let threads = parts.map(|(name, scenarios)| {
            let sender = sender.clone();
            scope.spawn(move || {
                let mut machines = Loopback::new(node.to_path_buf(), root.join(name))?;
                run_some(&mut machines, scenarios, &mut |line| {
                    sender.send(line.to_owned()).ok();
                })
            })
        });
        drop(sender);
        for line in lines {
            say(&line);
        }
        threads.map(|thread| {
            thread
                .join()
                .unwrap_or_else(|_| Err("a part of the bench panicked".into()))
        })
    });
    // Each part removed its own folder.
    std::fs::remove_dir(root).ok();
    for result in results {
        result?;
    }
    passed(started, say);
    Ok(())
}

fn passed(started: Instant, say: &mut dyn FnMut(&str)) {
    say(&format!(
        "all {} scenarios passed in {} ms",
        SCENARIOS.len(),
        started.elapsed().as_millis()
    ));
}

/// Starts every device, tells each the first computer, links them, and
/// runs `scenarios`.
fn run_some(
    machines: &mut dyn Machines,
    scenarios: &[(&str, Scenario)],
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let started = Instant::now();
    let mut b = Bench {
        m: machines,
        ids: BTreeMap::new(),
        code: RecordKey::generate().map_err(|e| e.to_string())?,
    };
    for spec in &NODES {
        b.m.start(spec)?;
        b.learn(spec.node)?;
    }
    let root = b.root_of("studio")?;
    for node in ALL {
        b.control(node, "/control/trust", &json!({ "root": root }))?;
    }
    link_all(&mut b)?;
    say(&format!(
        "ok   {} devices started and linked ({} ms)",
        NODES.len(),
        started.elapsed().as_millis()
    ));
    for (name, scenario) in scenarios {
        let at = Instant::now();
        if let Err(error) = scenario(&mut b) {
            return Err(format!("{name}: {error}\n{}", dump(&mut b)));
        }
        say(&format!("ok   {name} ({} ms)", at.elapsed().as_millis()));
    }
    Ok(())
}

fn dump(b: &mut Bench<'_>) -> String {
    let mut nodes: Vec<&str> = ALL.to_vec();
    if b.ids.contains_key(NEWCOMER.node) {
        nodes.push(NEWCOMER.node);
    }
    nodes
        .into_iter()
        .map(|node| match b.state(node) {
            Ok(state) => format!("{node}: {state}"),
            Err(error) => format!("{node}: {error}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Bench<'_> {
    /// The household id of `node`, as it last reported it.
    fn id(&self, node: &str) -> String {
        self.ids
            .get(node)
            .cloned()
            .unwrap_or_else(|| format!("unknown-{node}"))
    }

    /// Reads `node`'s id from the node: its record key, which its state
    /// also names as its key.
    fn learn(&mut self, node: &str) -> Result<String, String> {
        let state = self.state(node)?;
        let id = state["id"]
            .as_str()
            .ok_or_else(|| format!("{node} names no id"))?
            .to_owned();
        let key = serde_json::from_value::<PublicKey>(state["key"].clone()).ok();
        let as_key = DeviceId::new(id.clone()).ok().and_then(|id| id.key());
        check(as_key.is_some() && as_key == key, || {
            format!("{node}'s id {id} is not its key {}", state["key"])
        })?;
        self.ids.insert(node.to_owned(), id.clone());
        Ok(id)
    }

    /// The root of a group that `node` founds, under the bench's code.
    fn root_of(&self, node: &str) -> Result<Value, String> {
        let first = DeviceId::new(self.id(node)).map_err(|e| e.to_string())?;
        let root = Root::found(first, PublicKey::of(&self.code));
        serde_json::to_value(root).map_err(|e| e.to_string())
    }

    fn state(&mut self, node: &str) -> Result<Value, String> {
        self.m.control(node, "/control/state", &json!({}))
    }

    fn control(&mut self, node: &str, path: &str, body: &Value) -> Result<Value, String> {
        self.m.control(node, path, body)
    }

    fn edit(&mut self, node: &str, key: &str, value: Value) -> Result<(), String> {
        self.edit_at(node, key, value).map(|_| ())
    }

    /// An edit on `node`, and the stamp the node gave it.
    fn edit_at(&mut self, node: &str, key: &str, value: Value) -> Result<Value, String> {
        self.control(
            node,
            "/control/edit",
            &json!({ "key": key, "value": value }),
        )
        .map(|answer| answer["at"].clone())
    }

    /// Gives `a` and `b` a new secret of their own.
    fn link(&mut self, a: &str, b: &str) -> Result<(), String> {
        let key = hushall_auth::random_bytes::<32>().map_err(|e| e.to_string())?;
        let key = hushall_auth::b64(&key);
        for (me, other) in [(a, b), (b, a)] {
            let peer = self.id(other);
            self.control(me, "/control/secret", &json!({ "peer": peer, "key": key }))?;
        }
        Ok(())
    }

    /// Tells `node` where `other` listens, under `other`'s id.
    fn show(&mut self, node: &str, other: &str) -> Result<(), String> {
        let address = self.m.address(other);
        let id = self.id(other);
        self.control(
            node,
            "/control/peer",
            &json!({ "id": id, "address": address }),
        )
        .map(|_| ())
    }

    /// The membership `node` reports: who stands, who is gone and why,
    /// and its first computer.
    fn membership(&mut self, node: &str) -> Result<Value, String> {
        let state = self.state(node)?;
        Ok(json!({
            "standing": listed(&state),
            "gone": state["gone"],
            "first": state["first"],
        }))
    }
}

/// Each pair of devices gets a secret of its own, but the two
/// [`STRANGERS`]; each device learns where the others listen.
fn link_all(b: &mut Bench<'_>) -> Result<(), String> {
    for (i, x) in ALL.iter().enumerate() {
        for y in &ALL[i + 1..] {
            if (*x, *y) == STRANGERS || (*y, *x) == STRANGERS {
                continue;
            }
            b.link(x, y)?;
        }
    }
    for x in &NODES {
        for y in NODES.iter().filter(|y| y.node != x.node && y.listens) {
            b.show(x.node, y.node)?;
        }
    }
    Ok(())
}

/// Polls `probe` until it gives a value, for at most `bound`.
fn until<T>(
    what: &str,
    bound: Duration,
    mut probe: impl FnMut() -> Result<Option<T>, String>,
) -> Result<T, String> {
    let deadline = Instant::now() + bound;
    loop {
        if let Some(value) = probe()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(format!("{what}: not within {} s", bound.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn check(holds: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    if holds {
        Ok(())
    } else {
        Err(what())
    }
}

/// The digest all of `nodes` share, if they do.
fn converged(b: &mut Bench<'_>, nodes: &[&str]) -> Result<Option<String>, String> {
    let mut digests = Vec::new();
    for node in nodes {
        digests.push(
            b.state(node)?["digest"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        );
    }
    Ok(digests
        .windows(2)
        .all(|w| w[0] == w[1])
        .then(|| digests[0].clone()))
}

/// How `ask` says `attempt` ended, if it does.
fn ended(ask: &Value, attempt: u64) -> Option<&Value> {
    ask["ended"]
        .as_array()?
        .iter()
        .find(|end| end[0] == attempt)
        .map(|end| &end[1])
}

/// What `state`'s node keeps of an attempt `asker` asked it for.
fn row_of<'a>(state: &'a Value, asker: &str, run_id: &str, attempt: u64) -> Option<&'a Value> {
    state["rows"]
        .as_array()?
        .iter()
        .find(|row| row["asker"] == asker && row["run"] == run_id && row["attempt"] == attempt)
}

fn run_of<'a>(state: &'a Value, run_id: &str, attempt: u64) -> Option<&'a Value> {
    state["runs"]
        .as_array()?
        .iter()
        .find(|run| run["run_id"] == run_id && run["attempt"] == attempt)
}

fn steps(state: &Value, run_id: &str, attempt: u64) -> Vec<u64> {
    run_of(state, run_id, attempt)
        .and_then(|run| run["steps"].as_array())
        .map(|steps| steps.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default()
}

fn asked<'a>(state: &'a Value, run_id: &str) -> Option<&'a Value> {
    state["asks"]
        .as_array()?
        .iter()
        .find(|ask| ask["run_id"] == run_id)
}

/// The ids `state` lists as standing, sorted.
fn listed(state: &Value) -> Vec<String> {
    let mut ids: Vec<String> = state["devices"]
        .as_array()
        .map(|devices| {
            devices
                .iter()
                .filter_map(|device| device["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

/// Why `state` says `id` is gone ("removed" or "left"), if it is.
fn gone_as(state: &Value, id: &str) -> Option<String> {
    state["gone"]
        .as_array()?
        .iter()
        .find(|gone| gone["id"] == id)?["why"]
        .as_str()
        .map(str::to_owned)
}

/// Whether `state` holds a link (a shared secret) with `id`.
fn linked(state: &Value, id: &str) -> bool {
    state["links"]
        .as_array()
        .is_some_and(|links| links.iter().any(|link| link == id))
}

fn device<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state["devices"]
        .as_array()?
        .iter()
        .find(|device| device["id"] == id)
}

fn named(state: &Value, id: &str) -> Option<String> {
    device(state, id)?["name"].as_str().map(str::to_owned)
}

fn refused_as(state: &Value, why: &str) -> u64 {
    state["refused_why"][why].as_u64().unwrap_or(0)
}

/// A new key's id, for a device with no process of its own.
fn fresh_id() -> Result<String, String> {
    let key = RecordKey::generate().map_err(|e| e.to_string())?;
    let public = PublicKey::from_bytes(&key.public()).ok_or("a key of the wrong length")?;
    Ok(DeviceId::of_key(&public).to_string())
}

const WORK: &str = "room.agent/work";
const NOTES: &str = "room.agent/notes";

fn join(b: &mut Bench<'_>) -> Result<(), String> {
    // The first computer admits itself, then every other device, as what
    // it is; nothing more. Each computer lets the phone (and Cloud) start
    // work on it; each device names itself once it holds its admission,
    // so its records are stamped after it.
    let studio = b.id("studio");
    for spec in &NODES {
        let kind = if spec.listens { "mac" } else { "iphone" };
        let id = b.id(spec.node);
        b.edit(
            "studio",
            &format!("device/{id}/joined"),
            json!({ "kind": kind }),
        )?;
    }
    for spec in &NODES {
        until(
            &format!("{} holds its admission", spec.node),
            Duration::from_secs(20),
            || {
                let state = b.state(spec.node)?;
                Ok((state["admitted"] == true && state["member"] == true).then_some(()))
            },
        )?;
    }
    // A device sets its clock by the ones it heard: one that heard only the
    // fast computer would stamp ten minutes ahead, and the others would hold
    // its edits back. So each whose clock is right hears most of them first.
    for node in IN_STEP {
        until(
            &format!("{node} hears the others and keeps its own time"),
            Duration::from_secs(20),
            || {
                let state = b.state(node)?;
                let heard = state["exchanges"]
                    .as_object()
                    .map_or(0, |all| all.values().filter(|word| *word == "ok").count());
                Ok((heard >= 3 && correction_ms(&state) == 0).then_some(()))
            },
        )?;
    }
    for by in ["studio", "air", "cloud"] {
        for to in ["iphone", "cloud"].into_iter().filter(|to| *to != by) {
            let (by_id, to_id) = (b.id(by), b.id(to));
            b.edit(by, &format!("grant/{by_id}/{to_id}"), json!(true))?;
        }
    }
    // Fast names itself once it has learned how far off its clock is
    // (`clock_off`).
    for spec in NODES.iter().filter(|spec| spec.node != "fast") {
        let id = b.id(spec.node);
        b.edit(spec.node, &format!("device/{id}/name"), json!(spec.name))?;
    }
    // The iPhone's own say decides where its work goes, and is its word
    // that it may go there.
    let iphone = b.id("iphone");
    b.edit("iphone", &format!("runner/{iphone}/{WORK}"), json!(studio))?;
    let order = json!({ "order": [b.id("air"), b.id("cloud")] });
    b.edit("iphone", &format!("fallback/{iphone}/{WORK}"), order)?;
    until(
        "the devices whose clocks agree converge",
        Duration::from_secs(20),
        || converged(b, &IN_STEP),
    )?;
    for node in IN_STEP {
        let state = b.state(node)?;
        let devices = state["devices"].as_array().map_or(0, Vec::len);
        check(devices == NODES.len(), || {
            format!("{node} lists {devices} devices")
        })?;
        check(state["first"] == studio, || {
            format!("{node}'s first computer is {}", state["first"])
        })?;
        let iphone = b.id("iphone");
        check(state["runners_for"][WORK][&iphone] == studio, || {
            format!("{node}: {}", state["runners_for"])
        })?;
    }
    Ok(())
}

/// More steps than any run of the bench has time for.
const ENDLESS: u64 = 100_000;

impl Bench<'_> {
    /// `node` asks for `run_id`, with `more` said of it.
    fn ask(&mut self, node: &str, run_id: &str, more: Value) -> Result<Value, String> {
        let mut body = json!({
            "run_id": run_id,
            "thing": { "kind": "room.agent", "id": "work" },
            "count": ENDLESS,
        });
        if let (Some(body), Value::Object(more)) = (body.as_object_mut(), more) {
            body.extend(more);
        }
        self.control(node, "/control/ask", &body)
    }

    /// `node` asks for `run_id`, which must go to Studio and take steps.
    fn ask_studio(&mut self, node: &str, run_id: &str, more: Value) -> Result<(), String> {
        let studio = self.id("studio");
        let answer = self.ask(node, run_id, more)?;
        check(answer["on"] == studio, || {
            format!("the run went to {}", answer["on"])
        })?;
        until("Studio takes steps", Duration::from_secs(10), || {
            Ok((steps(&self.state("studio")?, run_id, 1).len() >= 3).then_some(()))
        })
    }

    /// `node`'s person stops `run_id`, and `node` learns that it stopped.
    fn stop(&mut self, node: &str, run_id: &str) -> Result<(), String> {
        self.control(node, "/control/stop", &json!({ "run_id": run_id }))?;
        until(
            &format!("{node} learns that {run_id} stopped"),
            Duration::from_secs(10),
            || {
                let state = self.state(node)?;
                let ask = asked(&state, run_id).cloned().unwrap_or_default();
                Ok((ask["finished"] == true).then_some(ask))
            },
        )
        .and_then(|ask| {
            check(ask["latest"] == json!({ "stopped": "cancelled" }), || {
                format!("{run_id} ended as {}", ask["latest"])
            })
        })
    }

    /// The path between `a` and `b` goes down, or comes up.
    fn cut(&mut self, a: &str, b: &str, cut: bool) -> Result<(), String> {
        for (node, other) in [(a, b), (b, a)] {
            let peer = self.id(other);
            self.control(node, "/control/cut", &json!({ "peer": peer, "cut": cut }))?;
        }
        Ok(())
    }

    /// An ask `node` signs, as `told` says.
    fn sign_ask(&mut self, node: &str, told: &Value) -> Result<Value, String> {
        self.control(node, "/control/sign-ask", told)
            .map(|answer| answer["ask"].clone())
    }

    /// `node` sends `ask` and `text` to Studio over its own link: Studio's
    /// word.
    fn send_ask(&mut self, node: &str, ask: &Value, text: &str) -> Result<Value, String> {
        let studio = self.id("studio");
        let body = json!({ "peer": studio, "ask": ask, "text": text });
        self.control(node, "/control/send-ask", &body)
            .map(|answer| answer["ran"].clone())
    }

    /// The same, for the state it says.
    fn state_of(&mut self, node: &str, ask: &Value, text: &str) -> Result<Value, String> {
        self.send_ask(node, ask, text)
            .map(|ran| ran["state"].clone())
    }

    /// A read `node` signs now, as `told` says, and the state Studio answers.
    /// The node reads its runs by itself, too: one of those signed later makes
    /// this one too old, and then another is signed.
    fn reads(&mut self, node: &str, told: &Value) -> Result<(Value, Value), String> {
        until("Studio answers a read", Duration::from_secs(10), || {
            let ask = self.sign_ask(node, told)?;
            let state = self.state_of(node, &ask, "").ok();
            Ok(state.map(|state| (ask, state)))
        })
    }

    /// What `node` tells its own node to sign to start `run` on Studio, with
    /// the token Studio gives it now for `text`.
    fn start_of(&mut self, node: &str, run: &str, text: &str) -> Result<Value, String> {
        let studio = self.id("studio");
        let prepare = json!({ "op": "prepare", "v": PROTOCOL, "attempt": 1 });
        let told = json!({ "to": studio, "run": run, "value": prepare, "text": text });
        let ask = self.sign_ask(node, &told)?;
        let ready = self.send_ask(node, &ask, "")?;
        check(ready["token"].is_string(), || format!("no token: {ready}"))?;
        let start = json!({
            "op": "start", "v": PROTOCOL, "attempt": 1, "kind": "count",
            "thing": { "kind": "room.agent", "id": "work" },
            "limits": { "micro_usd": 1_000_000, "end_ms": RUN_END_MS },
            "token": ready["token"], "times": ready["times"],
        });
        Ok(json!({ "to": studio, "run": run, "value": start, "text": text }))
    }
}

/// The time the run of the sleeping runner may take.
const SHORT_END_MS: u64 = 2_000;

fn runner_sleeps(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, air) = (b.id("studio"), b.id("air"));
    let asked_at = real_ms();
    b.ask_studio("iphone", "r1", json!({ "end_ms": SHORT_END_MS }))?;
    // The lid closes: the clock that stops in sleep stops, then the
    // process stops.
    b.control("studio", "/control/lid", &json!({ "closed": true }))?;
    b.m.sleep("studio")?;
    let ask = until(
        "the iPhone starts the run again",
        Duration::from_secs(20),
        || {
            let state = b.state("iphone")?;
            Ok(asked(&state, "r1")
                .filter(|ask| ask["attempt"].as_u64() >= Some(2))
                .cloned())
        },
    )?;
    check(ask["history"] == json!([[1, studio], [2, air]]), || {
        format!("history {}", ask["history"])
    })?;
    check(ask["passed"] == json!([[studio, "down"]]), || {
        format!("passed {}", ask["passed"])
    })?;
    let first = until("Air takes steps", Duration::from_secs(10), || {
        Ok(steps(&b.state("air")?, "r1", 2).first().copied())
    })?;
    // Studio's silence alone started nothing: the iPhone waited until the
    // longest Studio's attempt could last was over.
    let longest = FRESH_MS + SHORT_END_MS + LONGEST_STEP_MS;
    check(first >= asked_at + longest, || {
        format!("asked at {asked_at}, Air began at {first}, before {longest} ms were over")
    })
}

fn woken_runner_stops(b: &mut Bench<'_>) -> Result<(), String> {
    b.m.wake("studio")?;
    let studio = until("Studio stops its attempt", Duration::from_secs(15), || {
        let state = b.state("studio")?;
        let stopped = run_of(&state, "r1", 1).is_some_and(|run| run["state"] != "running");
        Ok(stopped.then_some(state))
    })?;
    b.control("studio", "/control/lid", &json!({ "closed": false }))?;
    let run = run_of(&studio, "r1", 1).cloned().unwrap_or_default();
    check(run["state"] == json!({ "stopped": "slept" }), || {
        format!("it ended as {}", run["state"])
    })?;
    let closed = studio["lid_closed_real_ms"].as_u64().unwrap_or(0);
    let last = steps(&studio, "r1", 1).last().copied().unwrap_or(0);
    // Any step after waking would come after the end of its hold.
    check(last < closed + ALONE_MS, || {
        format!("a step at {last}, the lid closed at {closed}")
    })?;
    let air_first = steps(&b.state("air")?, "r1", 2)
        .first()
        .copied()
        .unwrap_or(0);
    check(last < air_first, || {
        format!("Studio stepped at {last}, Air began at {air_first}")
    })?;
    // Air's attempt takes all the time it has, and the run is not started
    // again.
    let ask = until("the run's time is out", Duration::from_secs(10), || {
        let state = b.state("iphone")?;
        let ask = asked(&state, "r1").cloned().unwrap_or_default();
        Ok((ask["finished"] == true).then_some(ask))
    })?;
    check(
        ask["attempt"] == 2 && ask["latest"] == json!({ "stopped": "out_of_time" }),
        || format!("the run ended as {ask}"),
    )
}

fn cut_off_runner_stops(b: &mut Bench<'_>) -> Result<(), String> {
    b.ask_studio("iphone", "alone", json!({}))?;
    b.m.offline("studio")?;
    let cut_at = real_ms();
    let alone = json!({ "stopped": "alone" });
    let studio = until("Studio stops its attempt", Duration::from_secs(15), || {
        let state = b.state("studio")?;
        let over = run_of(&state, "alone", 1).is_some_and(|run| run["state"] != "running");
        Ok(over.then_some(state))
    })?;
    let run = run_of(&studio, "alone", 1).cloned().unwrap_or_default();
    check(run["state"] == alone, || {
        format!("it ended as {}", run["state"])
    })?;
    let last = steps(&studio, "alone", 1).last().copied().unwrap_or(0);
    check(last < cut_at + ALONE_MS, || {
        format!("cut off at {cut_at}, a step at {last}")
    })?;
    // The iPhone cannot know: it goes on waiting.
    let phone = b.state("iphone")?;
    let ask = asked(&phone, "alone").cloned().unwrap_or_default();
    check(ask["attempt"] == 1 && ask["latest"] == "running", || {
        format!("the iPhone did not wait: {ask}")
    })?;
    // Back, Studio says how it ended, and only then the run starts again.
    b.m.online("studio")?;
    let ask = until(
        "the iPhone learns how it ended and starts the run again",
        Duration::from_secs(15),
        || {
            let state = b.state("iphone")?;
            Ok(asked(&state, "alone")
                .filter(|ask| ask["attempt"] == 2 && ask["latest"] == "running")
                .cloned())
        },
    )?;
    check(ended(&ask, 1) == Some(&alone), || format!("ended {ask}"))?;
    let on = if ask["on"] == b.id("studio") {
        "studio"
    } else {
        "air"
    };
    let first = until(
        "the next attempt takes steps",
        Duration::from_secs(10),
        || Ok(steps(&b.state(on)?, "alone", 2).first().copied()),
    )?;
    check(last < first, || {
        format!("a step at {last}, the next attempt began at {first}")
    })?;
    b.stop("iphone", "alone")
}

/// Cloud asks Studio; then Studio hears nobody but the iPhone.
fn only_the_phone_is_heard(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, air, cloud) = (b.id("studio"), b.id("air"), b.id("cloud"));
    b.edit("cloud", &format!("runner/{cloud}/{WORK}"), json!(studio))?;
    let order = json!({ "order": [air] });
    b.edit("cloud", &format!("fallback/{cloud}/{WORK}"), order)?;
    b.ask_studio("cloud", "phone", json!({}))?;
    let others = ["air", "cloud", "late", "fast"];
    for other in others {
        b.cut("studio", other, true)?;
    }
    let cut_at = real_ms();
    let past = cut_at + ALONE_MS + 500;
    until(
        "Studio goes on past the time it would stop at alone",
        Duration::from_secs(15),
        || {
            let last = steps(&b.state("studio")?, "phone", 1).last().copied();
            Ok((last >= Some(past)).then_some(()))
        },
    )?;
    // Cloud reaches Air, which it may use, and has heard nothing from
    // Studio for longer than Studio would last alone.
    let state = b.state("cloud")?;
    check(state["exchanges"][&air] == "ok", || {
        format!("Cloud does not reach Air: {}", state["exchanges"])
    })?;
    let ask = asked(&state, "phone").cloned().unwrap_or_default();
    check(
        ask["attempt"] == 1 && ask["history"] == json!([[1, studio]]),
        || format!("Cloud started a second: {ask}"),
    )?;
    check(run_of(&b.state("air")?, "phone", 2).is_none(), || {
        "Air runs a second attempt".into()
    })?;
    for other in others {
        b.cut("studio", other, false)?;
    }
    b.stop("cloud", "phone")
}

fn grant_withdrawn(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, air, phone) = (b.id("studio"), b.id("air"), b.id("iphone"));
    b.ask_studio("iphone", "grant", json!({}))?;
    let grant = format!("grant/{studio}/{phone}");
    b.edit("studio", &grant, json!(false))?;
    let withdrawn_at = real_ms();
    let not_allowed = json!({ "stopped": "not_allowed" });
    let ask = until(
        "the iPhone learns that it may not, and asks the next computer",
        Duration::from_secs(15),
        || {
            let state = b.state("iphone")?;
            Ok(asked(&state, "grant")
                .filter(|ask| ask["attempt"] == 2 && ask["latest"] == "running")
                .cloned())
        },
    )?;
    check(ended(&ask, 1) == Some(&not_allowed), || {
        format!("ended {ask}")
    })?;
    check(ask["history"] == json!([[1, studio], [2, air]]), || {
        format!("history {}", ask["history"])
    })?;
    check(ask["passed"] == json!([[studio, "not allowed"]]), || {
        format!("passed {}", ask["passed"])
    })?;
    let last = steps(&b.state("studio")?, "grant", 1).last().copied();
    check(last <= Some(withdrawn_at), || {
        format!("withdrawn by {withdrawn_at}, a step at {last:?}")
    })?;
    b.stop("iphone", "grant")?;
    b.edit("studio", &grant, json!(true))?;
    // The iPhone chooses by its own copy: until it holds the grant again, it
    // rightly passes Studio over.
    until(
        "the iPhone learns that it may again",
        Duration::from_secs(10),
        || {
            let state = b.state("iphone")?;
            let grants = state["grants"].as_array();
            Ok(grants
                .is_some_and(|all| all.contains(&json!([studio, phone])))
                .then_some(()))
        },
    )
}

fn bad_starts(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, air, cloud) = (b.id("studio"), b.id("air"), b.id("cloud"));
    let text = json!({ "count": ENDLESS }).to_string();
    let cancelled = json!({ "stopped": "cancelled" });

    // Sent twice, it runs once. Stopped, and sent again, it stays stopped.
    let good = b.start_of("iphone", "replay", &text)?;
    let good = b.sign_ask("iphone", &good)?;
    for _ in 0..2 {
        let state = b.state_of("iphone", &good, &text)?;
        check(state == "running", || format!("it is {state}"))?;
    }
    let stop = json!({ "to": studio, "run": "replay", "value": { "op": "stop", "attempt": 1 } });
    let stop = b.sign_ask("iphone", &stop)?;
    b.state_of("iphone", &stop, "")?;
    until("the replayed run stops", Duration::from_secs(10), || {
        let state = b.state("studio")?;
        Ok(run_of(&state, "replay", 1)
            .is_some_and(|run| run["state"] == cancelled)
            .then_some(()))
    })?;
    let taken = steps(&b.state("studio")?, "replay", 1);
    let state = b.state_of("iphone", &good, &text)?;
    check(state == cancelled, || format!("replayed, it is {state}"))?;

    // What is not the caller's own word to Studio gets no reason, though the
    // token in it is good.
    let iphone = b.id("iphone");
    let other_group = b.root_of("air")?;
    for (what, run, signs, sends) in [
        ("passed on by Cloud", "passed", "iphone", "cloud"),
        ("altered on the way", "altered", "iphone", "iphone"),
        ("signed for another group", "foreign", "iphone", "iphone"),
        ("meant for Air", "elsewhere", "iphone", "iphone"),
        ("signed by Cloud as the iPhone", "named", "cloud", "iphone"),
        ("stamped far ahead", "ahead", "iphone", "iphone"),
    ] {
        let mut told = b.start_of("iphone", run, &text)?;
        match run {
            "foreign" => told["root"] = other_group.clone(),
            "elsewhere" => told["to"] = json!(air),
            "named" => told["asker"] = json!(iphone),
            "ahead" => told["shift_ms"] = json!(TEN_MINUTES_MS),
            _ => {}
        }
        let mut ask = b.sign_ask(signs, &told)?;
        if run == "altered" {
            ask["value"]["limits"]["micro_usd"] = json!(3_000_000);
        }
        let answer = b.send_ask(sends, &ask, &text);
        check(
            answer.as_ref().is_err_and(|why| why.contains("not taken")),
            || format!("a start {what}: {answer:?}"),
        )?;
    }
    // The iPhone's own word, but not good: it is told why. One kept back while
    // the iPhone asked for a new token is worth nothing, whatever its stamp.
    // Asked for again, the token is the same one, so nobody who sends the
    // question again pushes out an honest start. With another token nothing
    // starts.
    let mut old = b.start_of("iphone", "old", &text)?;
    let again = b.start_of("iphone", "old", &text)?;
    check(old == again, || format!("not one token: {old}, {again}"))?;
    old["value"]["token"] = json!("another");
    let old = b.sign_ask("iphone", &old)?;
    let other = b.start_of("iphone", "other", &text)?;
    let other = b.sign_ask("iphone", &other)?;
    for (ask, text, why) in [
        (&old, text.as_str(), "stale"),
        (&other, "{\"count\":1}", "bad_request"),
    ] {
        let state = b.state_of("iphone", ask, text)?;
        check(state == json!({ "refused": why }), || {
            format!("not {why}: {state}")
        })?;
    }
    // Among the records of an exchange, a message is refused as one.
    let before = refused_as(&b.state("studio")?, "Message");
    let slipped = json!({ "op": "stop", "attempt": 1 });
    let lie =
        json!([{ "key": format!("ask/{cloud}/{studio}/slipped"), "value": slipped, "by": cloud }]);
    b.control(
        "cloud",
        "/control/lie",
        &json!({ "peer": studio, "records": lie }),
    )?;
    let state = b.state("studio")?;
    check(refused_as(&state, "Message") == before + 1, || {
        format!("refused {}", state["refused_why"])
    })?;
    for run in [
        "passed",
        "altered",
        "foreign",
        "elsewhere",
        "named",
        "ahead",
        "old",
        "other",
        "slipped",
    ] {
        check(run_of(&state, run, 1).is_none(), || {
            format!("Studio started {run}")
        })?;
    }
    check(steps(&state, "replay", 1) == taken, || {
        "the replayed run went on".into()
    })
}

fn run_is_the_askers(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, cloud) = (b.id("studio"), b.id("cloud"));
    let phone = b.id("iphone");
    b.ask_studio("iphone", "mine", json!({}))?;
    let read = json!({ "op": "read", "attempt": 1 });
    let read = json!({ "to": studio, "run": "mine", "value": read });
    let (_, own) = b.reads("iphone", &read)?;
    check(own == "running", || format!("own: {own}"))?;
    // Cloud reads a run of its own by that name, which there is not; as the
    // iPhone it cannot sign.
    let ask = b.sign_ask("cloud", &read)?;
    let none = b.state_of("cloud", &ask, "")?;
    check(none == "not_known", || format!("Cloud read {none}"))?;
    let mut told = read;
    told["asker"] = json!(phone);
    let ask = b.sign_ask("cloud", &told)?;
    for sends in ["cloud", "iphone"] {
        let other = b.send_ask(sends, &ask, "");
        check(other.is_err(), || format!("Cloud read it: {other:?}"))?;
    }
    // Cloud's stop is of a run of its own by that name, which there is not.
    let stop = json!({ "op": "stop", "attempt": 1 });
    let told = json!({ "to": studio, "run": "mine", "value": stop });
    let ask = b.sign_ask("cloud", &told)?;
    let state = b.state_of("cloud", &ask, "")?;
    check(state == "not_known", || format!("Cloud's own: {state}"))?;
    let mut told = told;
    told["asker"] = json!(phone);
    let ask = b.sign_ask("cloud", &told)?;
    let forged = b.send_ask("cloud", &ask, "");
    check(forged.is_err(), || format!("Cloud stopped it: {forged:?}"))?;
    // The iPhone's run goes on.
    let count = steps(&b.state("studio")?, "mine", 1).len();
    until("the iPhone's run goes on", Duration::from_secs(10), || {
        Ok((steps(&b.state("studio")?, "mine", 1).len() > count + 2).then_some(()))
    })?;
    let state = b.state("studio")?;
    check(
        row_of(&state, &phone, "mine", 1).is_some_and(|row| row["state"] == "running")
            && row_of(&state, &cloud, "mine", 1).is_some_and(|row| row["reserved"] == 0),
        || format!("Studio keeps {}", state["rows"]),
    )?;
    b.stop("iphone", "mine")
}

/// A read is good once, over the iPhone's own link too, while the run goes on
/// and after it. A later one of the iPhone's gets its answer.
fn caught_read(b: &mut Bench<'_>) -> Result<(), String> {
    let studio = b.id("studio");
    b.ask_studio("iphone", "caught", json!({}))?;
    let read = json!({ "op": "read", "attempt": 1 });
    let read = json!({ "to": studio, "run": "caught", "value": read });
    for goes_on in [true, false] {
        let (caught, state) = b.reads("iphone", &read)?;
        check((state == "running") == goes_on, || format!("told: {state}"))?;
        let shown = b.send_ask("iphone", &caught, "");
        check(shown.is_err(), || format!("shown again: {shown:?}"))?;
        if goes_on {
            b.stop("iphone", "caught")?;
        }
    }
    Ok(())
}

/// The iPhone's call fails after Studio took the start: only Studio's signed
/// word, or the whole wait, may end the attempt for the iPhone.
fn answer_lost(b: &mut Bench<'_>) -> Result<(), String> {
    b.control("iphone", "/control/lose-answer", &json!({}))?;
    b.ask_studio("iphone", "lost", json!({}))?;
    let again = b.ask("iphone", "lost", json!({}));
    check(
        again.as_ref().is_err_and(|why| why.contains("already")),
        || format!("asked for again: {again:?}"),
    )?;
    let ask = until(
        "the iPhone learns that it runs",
        Duration::from_secs(10),
        || {
            let state = b.state("iphone")?;
            Ok(asked(&state, "lost")
                .filter(|ask| ask["latest"] == "running")
                .cloned())
        },
    )?;
    check(ask["attempt"] == 1, || format!("it began a second: {ask}"))?;
    b.stop("iphone", "lost")
}

fn cap_reached(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, cloud) = (b.id("studio"), b.id("cloud"));
    // What Cloud's runs here have cost so far counts too.
    let used: u64 = b.state("studio")?["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["asker"] == cloud)
        .filter_map(|row| row["spent"].as_u64())
        .sum();
    // The least a run may have, and three steps more.
    let least = MIN_RUN_MICRO_USD;
    let cap = json!({ "asker": cloud, "micro_usd": used + least + 3 * STEP_MICRO_USD });
    b.control("studio", "/control/run-cap", &cap)?;
    let mut finish = |run: &str, more: Value| {
        b.ask("cloud", run, more)?;
        until(&format!("{run} ends"), Duration::from_secs(15), || {
            let state = b.state("cloud")?;
            let ask = asked(&state, run).cloned().unwrap_or_default();
            Ok((ask["finished"] == true).then_some(ask["latest"].clone()))
        })
    };
    // Three steps of those it allowed: the rest is free again.
    let state = finish("cheap", json!({ "count": 3, "micro_usd": least }))?;
    check(state == "done", || format!("the first ended as {state}"))?;
    // The next has the least left, whatever it allows, and stops there.
    let state = finish("dear", json!({ "micro_usd": 1_000 * STEP_MICRO_USD }))?;
    check(state == json!({ "stopped": "spent" }), || {
        format!("the second ended as {state}")
    })?;
    let taken = steps(&b.state("studio")?, "dear", 1).len();
    let paid = usize::try_from(least / STEP_MICRO_USD).unwrap_or(usize::MAX);
    check(taken == paid, || format!("it took {taken} steps"))?;
    let more = b.ask("cloud", "more", json!({ "to": studio }));
    check(
        more.as_ref().is_err_and(|why| why.contains("cap_reached")),
        || format!("past its limit: {more:?}"),
    )?;
    check(run_of(&b.state("studio")?, "more", 1).is_none(), || {
        "Studio started work past the limit".into()
    })
}

fn partition_heals(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, cloud) = (b.id("studio"), b.id("cloud"));
    b.m.offline("cloud")?;
    let cloud_at = b.edit_at("cloud", &format!("runner/{cloud}/{NOTES}"), json!(cloud))?;
    // Studio's edit must carry the later stamp: it edits until the stamp
    // its own answer reports is past Cloud's.
    until(
        "Studio stamps its edit after Cloud's",
        Duration::from_secs(5),
        || {
            let at = b.edit_at("studio", &format!("runner/{NOTES}"), json!(studio))?;
            Ok((at["wall_ms"].as_u64() > cloud_at["wall_ms"].as_u64()).then_some(()))
        },
    )?;
    until("Air has Studio's edit", Duration::from_secs(10), || {
        Ok((b.state("air")?["runners"][NOTES] == studio).then_some(()))
    })?;
    let cloud_state = b.state("cloud")?;
    check(cloud_state["runners"][NOTES] == cloud, || {
        format!("Cloud, cut off, has {}", cloud_state["runners"])
    })?;
    b.m.online("cloud")?;
    until(
        "all agree after the cut heals",
        Duration::from_secs(20),
        || converged(b, &IN_STEP),
    )?;
    for node in IN_STEP {
        let state = b.state(node)?;
        check(state["runners"][NOTES] == studio, || {
            format!("{node}: the later edit lost: {}", state["runners"])
        })?;
    }
    Ok(())
}

/// How far a learned correction may stray: offsets are learned in seconds.
const NEAR_MS: u64 = 2_000;
/// How far a stamp may stray from the time the bench reads, a container's
/// clock among them: far less than the ten minutes a clock is set off.
const STAMP_NEAR_MS: u64 = 30_000;

fn correction_ms(state: &Value) -> i64 {
    state["clock_correction_ms"].as_i64().unwrap_or(0)
}

/// Each device whose clock is off learns from the others' signed clocks how
/// far, and stamps by the time they keep.
fn learned(b: &mut Bench<'_>, offsets: &[(&str, i64)]) -> Result<(), String> {
    let studio = b.id("studio");
    for &(node, offset) in offsets {
        until(
            &format!("{node} learns its clock is {offset} ms off"),
            Duration::from_secs(10),
            || {
                let state = b.state(node)?;
                let heard = state["exchanges"][&studio] == "ok";
                let near = correction_ms(&state).abs_diff(offset) <= NEAR_MS;
                Ok((heard && near).then_some(()))
            },
        )?;
    }
    Ok(())
}

/// An edit on `node` whose stamp must be the others' time, give or take.
fn edit_now(b: &mut Bench<'_>, node: &str, key: &str, value: Value) -> Result<(), String> {
    let at = b.edit_at(node, key, value)?;
    let at = at["wall_ms"].as_u64().unwrap_or(0);
    let real = real_ms();
    check(at.abs_diff(real) <= STAMP_NEAR_MS, || {
        format!("{node} stamped {key} at {at}, the time is {real}")
    })
}

fn clock_off(b: &mut Bench<'_>) -> Result<(), String> {
    // Both are heard: their signed calls get the other's time and go
    // through. Each learns how far off it is; the others, whose clocks
    // agree, are moved by nothing.
    learned(b, &[("late", TEN_MINUTES_MS), ("fast", -TEN_MINUTES_MS)])?;
    for node in IN_STEP {
        let correction = correction_ms(&b.state(node)?);
        check(correction == 0, || {
            format!("{node}, whose clock is right, is moved by {correction} ms")
        })?;
    }
    let (late, fast, studio) = (b.id("late"), b.id("fast"), b.id("studio"));
    let studio_state = b.state("studio")?;
    check(
        named(&studio_state, &late).as_deref() == Some("Late"),
        || "a slow computer's edit did not arrive".into(),
    )?;
    // The fast computer names itself now. Stamped by the others' time, its
    // edit reaches every device at once, the slow one too; before, it
    // waited eight minutes.
    edit_now(b, "fast", &format!("device/{fast}/name"), json!("Fast"))?;
    until(
        "the fast computer's edit is taken in at once",
        Duration::from_secs(10),
        || converged(b, &ALL),
    )?;
    for node in ALL {
        let state = b.state(node)?;
        check(named(&state, &fast).as_deref() == Some("Fast"), || {
            format!("{node} has not the fast computer's name")
        })?;
        let iphone = b.id("iphone");
        check(state["runners_for"][WORK][&iphone] == studio, || {
            format!("{node}: {}", state["runners_for"])
        })?;
    }
    // Set right, each learns again that it is off by nothing, and what
    // either writes is taken in at once.
    for node in ["late", "fast"] {
        b.control(node, "/control/clock", &json!({ "offset_ms": 0 }))?;
    }
    learned(b, &[("late", 0), ("fast", 0)])?;
    edit_now(b, "fast", &format!("device/{fast}/name"), json!("Fast"))?;
    edit_now(b, "late", &format!("device/{late}/name"), json!("Late"))?;
    until(
        "both edits are taken in at once once the clocks are set right",
        Duration::from_secs(10),
        || converged(b, &ALL),
    )
    .map(|_| ())
}

/// Every device's membership, which must be one and the same everywhere.
fn one_membership(b: &mut Bench<'_>, nodes: &[&str]) -> Result<Value, String> {
    let mut seen: Option<(&str, Value)> = None;
    for node in nodes {
        let membership = b.membership(node)?;
        if let Some((first, held)) = &seen {
            check(*held == membership, || {
                format!("{first} has {held}, {node} has {membership}")
            })?;
        } else {
            seen = Some((node, membership));
        }
    }
    seen.map(|(_, membership)| membership)
        .ok_or_else(|| "no devices".to_owned())
}

/// Studio writes an honest record, and every device of `nodes` takes it:
/// whatever Studio held before it reached them.
fn settled(b: &mut Bench<'_>, nodes: &[&str], mark: u64) -> Result<(), String> {
    b.edit("studio", "bench/mark", json!(mark))?;
    until(
        "every device takes Studio's mark",
        Duration::from_secs(15),
        || converged(b, nodes),
    )
    .map(|_| ())
}

fn liar_changes_nothing(b: &mut Bench<'_>) -> Result<(), String> {
    let before = one_membership(b, &ALL)?;
    let (studio, air, cloud, late) = (b.id("studio"), b.id("air"), b.id("cloud"), b.id("late"));
    let ghost = fresh_id()?;
    // Air stands, and signs every lie with its own key: as itself, which
    // may not write these, or stamped as Studio, which its key cannot sign.
    let lies = json!([
        { "key": format!("device/{ghost}/joined"), "value": { "kind": "mac" }, "by": air },
        { "key": format!("device/{ghost}/joined"), "value": { "kind": "mac" }, "by": studio },
        { "key": format!("device/{studio}/removed"), "value": true, "by": air },
        { "key": format!("device/{studio}/removed"), "value": true, "by": studio },
        { "key": format!("device/{cloud}/removed"), "value": true, "by": air },
        { "key": format!("device/{cloud}/removed"), "value": true, "by": studio },
        {
            "key": format!("device/{late}/removed"),
            "value": true,
            "by": studio,
            "shift_ms": -TEN_MINUTES_MS
        },
        { "key": format!("device/{air}/label"), "value": { "name": "Studio" }, "by": air },
        { "key": format!("device/{studio}/label"), "value": { "name": "Taken" }, "by": studio },
        { "key": format!("device/{studio}/name"), "value": "Taken", "by": air },
        { "key": format!("device/{studio}/name"), "value": "Taken", "by": studio },
        { "key": format!("grant/{studio}/{air}"), "value": true, "by": studio },
        { "key": "usual", "value": [air], "by": air },
        { "key": format!("runner/{cloud}/{WORK}"), "value": air, "by": air },
        { "key": format!("keyset/{cloud}x/name"), "value": "Mine", "by": air },
        { "key": "bench/any", "value": 1, "by": air },
    ]);
    let (not_yours, forged) = (10, 6);
    let counts = |state: &Value| (refused_as(state, "NotYours"), refused_as(state, "Forged"));
    let studio_before = counts(&b.state("studio")?);
    let late_before = counts(&b.state("late")?);
    for peer in [&studio, &late] {
        let sent = b.control(
            "air",
            "/control/lie",
            &json!({ "peer": peer, "records": lies }),
        )?;
        check(sent["sent"] == not_yours + forged, || {
            format!("Air sent {sent}")
        })?;
    }
    // Through its own copy, Air may write none of it.
    for (key, value) in [
        (format!("device/{ghost}/joined"), json!({ "kind": "mac" })),
        (format!("device/{cloud}/removed"), json!(true)),
        (format!("device/{air}/label"), json!({ "name": "Studio" })),
        (format!("device/{studio}/name"), json!("Taken")),
    ] {
        let own = b.control(
            "air",
            "/control/edit",
            &json!({ "key": key, "value": value }),
        );
        check(own.is_err(), || format!("Air wrote {key}: {own:?}"))?;
    }
    for (node, was) in [("studio", studio_before), ("late", late_before)] {
        let now = counts(&b.state(node)?);
        check(
            now.0 >= was.0 + not_yours && now.1 >= was.1 + forged,
            || format!("{node} refused {now:?} after {was:?}"),
        )?;
    }
    settled(b, &ALL, 1)?;
    let after = one_membership(b, &ALL)?;
    check(after == before, || {
        format!("before {before}, after {after}")
    })?;
    for node in ALL {
        let state = b.state(node)?;
        check(named(&state, &studio).as_deref() == Some("Studio"), || {
            format!("{node}: Studio is named {:?}", named(&state, &studio))
        })?;
        check(device(&state, &ghost).is_none(), || {
            format!("{node} lists the ghost")
        })?;
        for id in [&air, &studio] {
            let label = device(&state, id).map(|d| d["label"].clone());
            check(label.as_ref().is_none_or(Value::is_null), || {
                format!("{node} holds a forged label of {id}: {label:?}")
            })?;
        }
        let granted = state["grants"]
            .as_array()
            .is_some_and(|grants| grants.contains(&json!([studio, air])));
        check(!granted, || format!("{node} holds a forged grant"))?;
    }
    Ok(())
}

fn introduction(b: &mut Bench<'_>) -> Result<(), String> {
    let (phone, late) = STRANGERS;
    let (phone_id, late_id, studio) = (b.id(phone), b.id(late), b.id("studio"));
    // Strangers: Late does not know the iPhone's signature.
    let before = b.control(phone, "/control/exchange", &json!({ "peer": late_id }));
    check(before.is_err(), || {
        format!("strangers exchanged: {before:?}")
    })?;
    // Air, which shares a secret with each, introduces them: neither takes
    // it, for only the first computer introduces.
    let air = b.id("air");
    b.control(
        "air",
        "/control/introduce",
        &json!({ "a": phone_id, "b": late_id }),
    )?;
    for node in [phone, late] {
        let taken = b.control(node, "/control/collect", &json!({ "from": air }))?;
        check(taken["taken"] == 0, || {
            format!("{node} took Air's introduction: {taken}")
        })?;
    }
    // Late's lid is closed while Studio introduces the two.
    b.control(late, "/control/lid", &json!({ "closed": true }))?;
    b.m.sleep(late)?;
    b.control(
        "studio",
        "/control/introduce",
        &json!({ "a": phone_id, "b": late_id }),
    )?;
    let taken = b.control(phone, "/control/collect", &json!({ "from": studio }))?;
    check(taken["taken"] == 1, || format!("the iPhone took {taken}"))?;
    // Late wakes and takes its half; asked again, nothing comes twice.
    b.m.wake(late)?;
    b.control(late, "/control/lid", &json!({ "closed": false }))?;
    let taken = until("Late takes its half", Duration::from_secs(10), || {
        Ok(
            b.control(late, "/control/collect", &json!({ "from": studio }))
                .ok()
                .filter(|taken| taken["taken"] == 1),
        )
    })?;
    check(taken["taken"] == 1, || format!("Late took {taken}"))?;
    let again = b.control(late, "/control/collect", &json!({ "from": studio }))?;
    check(again["taken"] == 0, || format!("Late took again: {again}"))?;
    for (node, other) in [(phone, &late_id), (late, &phone_id)] {
        let state = b.state(node)?;
        check(state["introduced"][other] == studio, || {
            format!("{node} lists {}", state["introduced"])
        })?;
    }
    // Both hold one secret: the iPhone now speaks to Late directly.
    b.control(phone, "/control/exchange", &json!({ "peer": late_id }))
        .map(|_| ())
}

fn first_removes(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, cloud, late) = (b.id("studio"), b.id("cloud"), b.id("late"));
    // Only the first computer removes, and never itself.
    let by_air = b.control(
        "air",
        "/control/edit",
        &json!({ "key": format!("device/{cloud}/removed"), "value": true }),
    );
    check(by_air.is_err(), || format!("Air removed Cloud: {by_air:?}"))?;
    let itself = b.control(
        "studio",
        "/control/edit",
        &json!({ "key": format!("device/{studio}/removed"), "value": true }),
    );
    check(itself.is_err(), || {
        format!("Studio removed itself: {itself:?}")
    })?;
    // Studio introduces Cloud and Late; Late takes its half, Cloud's waits.
    let for_late = |state: &Value| state["outbox"][&late].as_u64().unwrap_or(0);
    let late_before = for_late(&b.state("studio")?);
    b.control(
        "studio",
        "/control/introduce",
        &json!({ "a": cloud, "b": late }),
    )?;
    let taken = b.control("late", "/control/collect", &json!({ "from": studio }))?;
    check(taken["taken"] == 1, || format!("Late took {taken}"))?;
    let held = b.state("studio")?;
    check(
        held["outbox"][&cloud] == 1 && for_late(&held) == late_before + 1,
        || format!("Studio's outbox {}", held["outbox"]),
    )?;
    // Studio removes Cloud.
    b.edit("studio", &format!("device/{cloud}/removed"), json!(true))?;
    for node in ["studio", "air", "iphone", "late", "fast"] {
        until(
            &format!("{node} learns Cloud was removed and drops its links"),
            Duration::from_secs(15),
            || {
                let state = b.state(node)?;
                let removed = gone_as(&state, &cloud).as_deref() == Some("removed");
                let unlinked = !linked(&state, &cloud) && state["introduced"].get(&cloud).is_none();
                let standing = !listed(&state).contains(&cloud);
                Ok((removed && unlinked && standing).then_some(()))
            },
        )?;
    }
    let held = b.state("studio")?;
    check(
        held["outbox"].get(&cloud).is_none() && for_late(&held) == late_before,
        || {
            format!(
                "Studio still holds introductions with Cloud: {}",
                held["outbox"]
            )
        },
    )?;
    let exchange = b.control("cloud", "/control/exchange", &json!({ "peer": studio }));
    check(exchange.is_err(), || {
        format!("Cloud's exchange: {exchange:?}")
    })?;
    let ask = b.control(
        "cloud",
        "/control/ask",
        &json!({ "run_id": "r2", "thing": { "kind": "room.agent", "id": "work" }, "count": 5, "to": studio }),
    );
    check(ask.is_err(), || format!("Cloud's ask: {ask:?}"))?;
    let studio_state = b.state("studio")?;
    check(run_of(&studio_state, "r2", 1).is_none(), || {
        "Studio started work for a removed device".into()
    })?;
    settled(b, &["studio", "air", "iphone", "late", "fast"], 2)
}

fn device_leaves(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, phone, late) = (b.id("studio"), b.id("iphone"), b.id("late"));
    // The iPhone writes its own leave.
    b.edit("iphone", &format!("device/{phone}/removed"), json!(true))?;
    for node in ["studio", "air", "late", "fast"] {
        until(
            &format!("{node} learns the iPhone left and drops its links"),
            Duration::from_secs(15),
            || {
                let state = b.state(node)?;
                let left = gone_as(&state, &phone).as_deref() == Some("left");
                let unlinked = !linked(&state, &phone) && state["introduced"].get(&phone).is_none();
                Ok((left && unlinked && !listed(&state).contains(&phone)).then_some(()))
            },
        )?;
    }
    // Its introduction to Late ended on Late's side.
    let late_state = b.state("late")?;
    check(late_state["introduced"].get(&phone).is_none(), || {
        format!("Late still lists {}", late_state["introduced"])
    })?;
    // It is refused afterwards, and cannot write in its own copy either.
    for peer in [&studio, &late] {
        let exchange = b.control("iphone", "/control/exchange", &json!({ "peer": peer }));
        check(exchange.is_err(), || {
            format!("the iPhone, gone, still exchanged: {exchange:?}")
        })?;
    }
    let ask = b.control(
        "iphone",
        "/control/ask",
        &json!({ "run_id": "r3", "thing": { "kind": "room.agent", "id": "work" }, "count": 5, "to": studio }),
    );
    check(ask.is_err(), || format!("the iPhone's ask: {ask:?}"))?;
    check(run_of(&b.state("studio")?, "r3", 1).is_none(), || {
        "Studio started work for a device that left".into()
    })?;
    let own = b.control(
        "iphone",
        "/control/edit",
        &json!({ "key": format!("device/{phone}/name"), "value": "Back" }),
    );
    check(own.is_err(), || {
        format!("the iPhone wrote after leaving: {own:?}")
    })?;
    settled(b, &["studio", "air", "late", "fast"], 3)
}

/// Studio is stolen, and awake in the wrong hands. Air's person types the
/// code there and keeps Late alone.
fn code_moves_the_group(b: &mut Bench<'_>) -> Result<(), String> {
    let (studio, air) = (b.id("studio"), b.id("air"));
    let (late, fast) = (b.id("late"), b.id("fast"));
    let code = recovery_code(&b.code);
    let wrong = recovery_code(&RecordKey::generate().map_err(|e| e.to_string())?);
    let next = RecordKey::generate().map_err(|e| e.to_string())?;
    let asked = |code: &str| json!({ "code": code, "next": recovery_code(&next).as_str(), "keep": [late], "out": [studio, fast] });
    let before = b.membership("air")?;
    let refused = b.control("air", "/control/become-first", &asked(&wrong));
    check(refused.is_err(), || {
        format!("a wrong code moved it: {refused:?}")
    })?;
    check(b.membership("air")? == before, || {
        "a wrong code changed who belongs".into()
    })?;
    b.control("air", "/control/become-first", &asked(&code))?;
    // The move made a new code: the one typed opens nothing on Air, and
    // nothing on Late once it heard.
    let after = RecordKey::generate().map_err(|e| e.to_string())?;
    let again = json!({
        "code": code.as_str(), "next": recovery_code(&after).as_str(), "keep": [], "out": [],
    });
    let used = b.control("air", "/control/become-first", &again);
    check(used.is_err(), || format!("a code opened twice: {used:?}"))?;
    // Late hears it from Air, or from anyone who did, and links again with
    // nobody: the secret it shares with Air still counts.
    let mut both = vec![air.clone(), late.clone()];
    both.sort();
    let keep_to = |b: &mut Bench<'_>| {
        for node in ["air", "late"] {
            until(
                &format!("{node} has Air first, with Late alone"),
                Duration::from_secs(15),
                || {
                    let state = b.state(node)?;
                    Ok((state["first"] == air && listed(&state) == both).then_some(()))
                },
            )?;
        }
        Ok::<(), String>(())
    };
    keep_to(b)?;
    let used = b.control("late", "/control/become-first", &again);
    check(used.is_err(), || {
        format!("Late took the old code: {used:?}")
    })?;
    // Studio still thinks it is first: it admits a ghost, removes Late and
    // Air, and sends that to both. Neither takes anything.
    let ghost = fresh_id()?;
    let joined = json!({ "kind": "mac" });
    let far = 3 * TEN_MINUTES_MS;
    let lies = json!([
        { "key": format!("device/{ghost}/joined"), "value": joined, "by": studio },
        { "key": format!("device/{studio}/joined"), "value": joined, "by": studio, "shift_ms": 60_000 },
        { "key": format!("device/{late}/removed"), "value": true, "by": studio, "shift_ms": -far },
        { "key": format!("device/{air}/removed"), "value": true, "by": studio },
    ]);
    for peer in [&air, &late] {
        let sent = b.control(
            "studio",
            "/control/lie",
            &json!({ "peer": peer, "records": lies }),
        );
        check(sent.is_err(), || format!("Studio was heard: {sent:?}"))?;
    }
    for (node, peer) in [
        ("studio", &air),
        ("studio", &late),
        ("fast", &air),
        ("fast", &late),
    ] {
        let exchange = b.control(node, "/control/exchange", &json!({ "peer": peer }));
        check(exchange.is_err(), || {
            format!("{node}, out of the group, still exchanged: {exchange:?}")
        })?;
    }
    // Air writes as the first computer, and both hold the same.
    b.edit("air", "bench/mark", json!(4))?;
    let what = "Air's mark reaches Late";
    until(what, Duration::from_secs(15), || {
        converged(b, &["air", "late"])
    })?;
    keep_to(b)
}

fn start_over(b: &mut Bench<'_>) -> Result<(), String> {
    b.m.offline("studio")?;
    let old_air = b.id("air");
    // Air starts over: a new key, so a new id; it is the first computer of
    // a new group, empty but for itself.
    let answer = b.control(
        "air",
        "/control/start-over",
        &json!({ "owner": PublicKey::of(&b.code) }),
    )?;
    let air = b.learn("air")?;
    check(answer["id"] == air && air != old_air, || {
        format!(
            "Air started over as {} ({air}), was {old_air}",
            answer["id"]
        )
    })?;
    let fresh = b.state("air")?;
    check(
        fresh["first"] == air && listed(&fresh) == [air.clone()],
        || {
            format!(
                "Air's new group: first {}, {:?}",
                fresh["first"],
                listed(&fresh)
            )
        },
    )?;
    b.edit(
        "air",
        &format!("device/{air}/joined"),
        json!({ "kind": "mac" }),
    )?;
    b.edit("air", &format!("device/{air}/name"), json!("Air"))?;
    // A new phone joins it: it learns Air is its first computer, the two
    // share a secret, and Air admits it.
    b.m.start(&NEWCOMER)?;
    let pad = b.learn(NEWCOMER.node)?;
    let root = b.root_of("air")?;
    b.control(NEWCOMER.node, "/control/trust", &json!({ "root": root }))?;
    b.link("air", NEWCOMER.node)?;
    b.show(NEWCOMER.node, "air")?;
    b.edit(
        "air",
        &format!("device/{pad}/joined"),
        json!({ "kind": "ipad" }),
    )?;
    until(
        "the iPad holds its admission",
        Duration::from_secs(15),
        || Ok((b.state(NEWCOMER.node)?["member"] == true).then_some(())),
    )?;
    b.edit(
        NEWCOMER.node,
        &format!("device/{pad}/name"),
        json!(NEWCOMER.name),
    )?;
    let group = ["air", NEWCOMER.node];
    let digest = until("the new group converges", Duration::from_secs(15), || {
        converged(b, &group)
    })?;
    let mut both = vec![air.clone(), pad.clone()];
    both.sort();
    for node in group {
        let state = b.state(node)?;
        check(state["first"] == air && listed(&state) == both, || {
            format!("{node}: first {}, {:?}", state["first"], listed(&state))
        })?;
        check(named(&state, &pad).as_deref() == Some("iPad"), || {
            format!("{node} has not the iPad's name")
        })?;
    }
    // A device of the old group (Late) and the new Air are linked and
    // exchange both ways: each refuses the other group.
    b.link("air", "late")?;
    b.show("air", "late")?;
    b.show("late", "air")?;
    for (node, peer) in [("air", b.id("late")), ("late", air.clone())] {
        let exchange = b.control(node, "/control/exchange", &json!({ "peer": peer }));
        check(
            exchange
                .as_ref()
                .is_err_and(|why| why.contains("another household")),
            || format!("{node} exchanged across groups: {exchange:?}"),
        )?;
    }
    let air_state = b.state("air")?;
    check(
        air_state["digest"] == digest.as_str() && listed(&air_state) == both,
        || format!("Air's group changed: {:?}", listed(&air_state)),
    )?;
    let late_state = b.state("late")?;
    check(
        late_state["first"] == old_air
            && !listed(&late_state).contains(&air)
            && !listed(&late_state).contains(&pad),
        || format!("Late took the new group: {:?}", listed(&late_state)),
    )?;
    until(
        "the new group still agrees",
        Duration::from_secs(15),
        || converged(b, &group),
    )
    .map(|_| ())
}

/// Devices as processes of this computer.
pub struct Loopback {
    node: PathBuf,
    root: PathBuf,
    children: BTreeMap<String, Child>,
    listen: BTreeMap<String, String>,
    keys: Arc<PairSecrets>,
    control: HttpTransport,
}

impl Loopback {
    /// Runs the node binary `node`, each device with a folder under `root`
    /// (made now, removed when the bench ends).
    pub fn new(node: PathBuf, root: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        let keys = Arc::new(PairSecrets::default());
        let control = HttpTransport::new(
            bench_id(),
            wire(PeerRule::TailnetOrLoopback),
            Arc::clone(&keys) as Arc<dyn hushall_http::Secrets>,
            Arc::new(NodeClock::new(0)),
        );
        Ok(Self {
            node,
            root,
            children: BTreeMap::new(),
            listen: BTreeMap::new(),
            keys,
            control,
        })
    }

    fn signal(&self, id: &str, signal: &str) -> Result<(), String> {
        let child = self.children.get(id).ok_or("no such device")?;
        let status = Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .map_err(|e| format!("kill {signal}: {e}"))?;
        check(status.success(), || format!("kill {signal} failed"))
    }
}

/// The first line a node prints: where it listens.
fn ready_line(child: &mut Child) -> Result<Value, String> {
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let _ = sender.send(lines.next());
        // Read on, so the node never writes into a closed pipe.
        for _ in lines {}
    });
    let line = receiver
        .recv_timeout(Duration::from_secs(20))
        .map_err(|_| "the node did not start in time".to_owned())?
        .ok_or("the node ended before it started")?
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| format!("{line}: {e}"))
}

impl Machines for Loopback {
    fn start(&mut self, spec: &Spec) -> Result<(), String> {
        let dir = self.root.join(spec.node);
        let mut command = Command::new(&self.node);
        command
            .args(["--id", spec.node, "--control", "127.0.0.1:0", "--loopback"])
            .arg("--state")
            .arg(&dir)
            .args(["--clock-offset-ms", &spec.clock_offset_ms.to_string()])
            .args(common_flags())
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        if spec.listens {
            command.args(["--listen", "127.0.0.1:0"]);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("{}: {e}", self.node.display()))?;
        let ready = ready_line(&mut child);
        self.children.insert(spec.node.to_owned(), child);
        let ready = ready?;
        let key = std::fs::read_to_string(dir.join(CONTROL_KEY_FILE)).map_err(|e| e.to_string())?;
        let key = hushall_auth::unb64(key.trim()).ok_or("an unreadable control key")?;
        let id = DeviceId::new(spec.node).map_err(|e| e.to_string())?;
        self.keys.set(id.clone(), key);
        let control = ready["control"].as_str().ok_or("no control address")?;
        self.control.set_addresses(id, vec![control.to_owned()]);
        if let Some(listen) = ready["listen"].as_str() {
            self.listen.insert(spec.node.to_owned(), listen.to_owned());
        }
        Ok(())
    }

    fn address(&self, id: &str) -> String {
        self.listen.get(id).cloned().unwrap_or_default()
    }

    fn control(&mut self, id: &str, path: &str, body: &Value) -> Result<Value, String> {
        let to = DeviceId::new(id).map_err(|e| e.to_string())?;
        let answer = self
            .control
            .call(
                &to,
                path,
                body.to_string().as_bytes(),
                Duration::from_secs(10),
            )
            .map_err(|e| format!("{id} {path}: {e}"))?;
        serde_json::from_slice(&answer).map_err(|e| e.to_string())
    }

    fn sleep(&mut self, id: &str) -> Result<(), String> {
        self.signal(id, "-STOP")
    }

    fn wake(&mut self, id: &str) -> Result<(), String> {
        self.signal(id, "-CONT")
    }

    fn offline(&mut self, id: &str) -> Result<(), String> {
        self.control(id, "/control/offline", &json!({ "offline": true }))
            .map(|_| ())
    }

    fn online(&mut self, id: &str) -> Result<(), String> {
        self.control(id, "/control/offline", &json!({ "offline": false }))
            .map(|_| ())
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        for child in self.children.values_mut() {
            // A stopped process takes SIGKILL too.
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The Docker project, network and image the bench makes and removes.
pub const DOCKER_PROJECT: &str = "hushall-bench";
/// The network the containers share.
pub const DOCKER_NETWORK: &str = "hushall-bench-household";
/// The image the bench builds.
pub const DOCKER_IMAGE: &str = "hushall-node:bench";

/// Devices as containers on one Docker network.
pub struct Docker {
    repository: PathBuf,
    keep_image: bool,
    started: Vec<String>,
}

fn docker(args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut command = Command::new("docker");
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("docker: {e}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "docker {}: {}",
            args.first().copied().unwrap_or_default(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

impl Docker {
    /// Builds the node's image from `repository`. The bench removes its
    /// containers and network when it ends, and the image unless
    /// `keep_image`.
    pub fn new(repository: &Path, keep_image: bool) -> Result<Self, String> {
        let dockerfile = repository.join("crates/hushall-node/bench/Dockerfile");
        let (dockerfile, context) = (dockerfile.to_string_lossy(), repository.to_string_lossy());
        docker(
            &[
                "build",
                "--quiet",
                "--tag",
                DOCKER_IMAGE,
                "--file",
                &dockerfile,
                &context,
            ],
            None,
        )?;
        Ok(Self {
            repository: repository.to_path_buf(),
            keep_image,
            started: Vec::new(),
        })
    }

    fn compose(&self, args: &[&str]) -> Result<String, String> {
        let file = self
            .repository
            .join("crates/hushall-node/bench/compose.yaml");
        let file = file.to_string_lossy();
        let mut all = vec!["compose", "--file", &file, "--project-name", DOCKER_PROJECT];
        all.extend_from_slice(args);
        docker(&all, None)
    }

    fn container(id: &str) -> String {
        format!("{DOCKER_PROJECT}-{id}")
    }
}

impl Machines for Docker {
    fn start(&mut self, spec: &Spec) -> Result<(), String> {
        self.compose(&["up", "--detach", "--no-build", "--no-deps", spec.node])?;
        self.started.push(spec.node.to_owned());
        until("the container answers", Duration::from_secs(60), || {
            Ok(self
                .control(spec.node, "/control/state", &json!({}))
                .ok()
                .map(|_| ()))
        })
    }

    fn address(&self, id: &str) -> String {
        format!("{id}:{HOUSEHOLD_PORT}")
    }

    fn control(&mut self, id: &str, path: &str, body: &Value) -> Result<Value, String> {
        let container = Self::container(id);
        let answer = docker(
            &[
                "exec",
                "--interactive",
                &container,
                "hushall-node",
                "ctl",
                "--state",
                "/state",
                path,
            ],
            Some(&body.to_string()),
        )
        .map_err(|e| format!("{id} {path}: {e}"))?;
        serde_json::from_str(&answer).map_err(|e| format!("{id} {path}: {e}"))
    }

    fn sleep(&mut self, id: &str) -> Result<(), String> {
        docker(&["pause", &Self::container(id)], None).map(|_| ())
    }

    fn wake(&mut self, id: &str) -> Result<(), String> {
        docker(&["unpause", &Self::container(id)], None).map(|_| ())
    }

    fn offline(&mut self, id: &str) -> Result<(), String> {
        docker(
            &[
                "network",
                "disconnect",
                DOCKER_NETWORK,
                &Self::container(id),
            ],
            None,
        )
        .map(|_| ())
    }

    fn online(&mut self, id: &str) -> Result<(), String> {
        docker(
            &[
                "network",
                "connect",
                "--alias",
                id,
                DOCKER_NETWORK,
                &Self::container(id),
            ],
            None,
        )
        .map(|_| ())
    }
}

impl Drop for Docker {
    fn drop(&mut self) {
        for id in &self.started {
            let _ = docker(&["unpause", &Self::container(id)], None);
        }
        let _ = self.compose(&["down", "--timeout", "1", "--remove-orphans"]);
        if !self.keep_image {
            let _ = docker(&["image", "rm", DOCKER_IMAGE], None);
        }
    }
}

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
//! Both kinds give each node the same clock offsets, lease and step, and the
//! scenarios read only what nodes report. Every wait is a bound on polling
//! for a state, never a sleep that hopes the state came.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hushall::{DeviceId, Transport};
use hushall_http::{HttpTransport, PeerRule};
use serde_json::{json, Value};

use crate::clock::{real_ms, NodeClock};
use crate::node::{bench_id, wire, PairSecrets, CONTROL_KEY_FILE};

/// One device of the bench.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// Its id, also its container's host name.
    pub id: &'static str,
    /// Its name in the household.
    pub name: &'static str,
    /// Whether it serves the household (a phone does not).
    pub listens: bool,
    /// How far its wall clock is set off, in milliseconds.
    pub clock_offset_ms: i64,
}

const TEN_MINUTES_MS: i64 = 600_000;

/// The bench's devices. The compose file names the same.
pub const NODES: [Spec; 6] = [
    Spec {
        id: "studio",
        name: "Studio",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        id: "air",
        name: "Air",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        id: "cloud",
        name: "Cloud",
        listens: true,
        clock_offset_ms: 0,
    },
    Spec {
        id: "iphone",
        name: "iPhone",
        listens: false,
        clock_offset_ms: 0,
    },
    Spec {
        id: "late",
        name: "Late",
        listens: true,
        clock_offset_ms: -TEN_MINUTES_MS,
    },
    Spec {
        id: "fast",
        name: "Fast",
        listens: true,
        clock_offset_ms: TEN_MINUTES_MS,
    },
];
/// The devices whose clocks agree.
const IN_STEP: [&str; 4] = ["studio", "air", "cloud", "iphone"];
/// Two devices given no secret for each other at the start: Studio
/// introduces them in the last scenario.
const STRANGERS: (&str, &str) = ("iphone", "late");
/// A runner's lease.
pub const LEASE_MS: u64 = 2_000;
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
        ("--lease-ms", LEASE_MS),
        ("--step-ms", STEP_MS),
        ("--tick-ms", TICK_MS),
        ("--call-timeout-ms", 1_000),
        ("--probe-timeout-ms", 1_000),
    ]
    .into_iter()
    .flat_map(|(flag, value)| [flag.to_owned(), value.to_string()])
    .collect()
}

/// The machines a bench runs on.
pub trait Machines {
    /// Starts one device.
    fn start(&mut self, spec: &Spec) -> Result<(), String>;
    /// Where the others reach `id`'s household listener.
    fn address(&self, id: &str) -> String;
    /// One control call to `id`.
    fn control(&mut self, id: &str, path: &str, body: &Value) -> Result<Value, String>;
    /// Its lid closes: the process or container stops.
    fn sleep(&mut self, id: &str) -> Result<(), String>;
    /// It wakes.
    fn wake(&mut self, id: &str) -> Result<(), String>;
    /// It goes off the network.
    fn offline(&mut self, id: &str) -> Result<(), String>;
    /// It comes back on.
    fn online(&mut self, id: &str) -> Result<(), String>;
}

type Scenario = fn(&mut dyn Machines) -> Result<(), String>;

/// The scenarios, in order: each starts from where the one before left.
pub const SCENARIOS: [(&str, Scenario); 11] = [
    ("join and converge", join),
    (
        "the runner sleeps and the asker starts the run on the next computer",
        runner_sleeps,
    ),
    (
        "the woken runner stops as slept before another step",
        woken_runner_stops,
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
        "a removal spreads and the removed computer is refused",
        removal_spreads,
    ),
    (
        "an introduction reaches both sides, a sleeping one when it wakes, and a removal ends it",
        introduction,
    ),
    (
        "a member that lies is ignored and can be removed",
        liar_is_ignored,
    ),
    (
        "a newer computer that lies removes nobody",
        newer_liar_removes_nobody,
    ),
    (
        "an older computer removes it and what it added is void unless kept",
        void_unless_kept,
    ),
    (
        "the oldest computer is stolen: the others start over and carry on",
        start_over,
    ),
];

/// Starts every device, introduces them, and runs every scenario.
pub fn run(machines: &mut dyn Machines, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let started = Instant::now();
    for spec in &NODES {
        machines.start(spec)?;
    }
    trust(machines)?;
    introduce(machines)?;
    say(&format!(
        "ok   {} devices started and introduced ({} ms)",
        NODES.len(),
        started.elapsed().as_millis()
    ));
    for (name, scenario) in SCENARIOS {
        let at = Instant::now();
        if let Err(error) = scenario(machines) {
            return Err(format!("{name}: {error}\n{}", dump(machines)));
        }
        say(&format!("ok   {name} ({} ms)", at.elapsed().as_millis()));
    }
    say(&format!(
        "all {} scenarios passed in {} ms",
        SCENARIOS.len(),
        started.elapsed().as_millis()
    ));
    Ok(())
}

fn dump(machines: &mut dyn Machines) -> String {
    NODES
        .iter()
        .map(|spec| match state(machines, spec.id) {
            Ok(state) => format!("{}: {state}", spec.id),
            Err(error) => format!("{}: {error}", spec.id),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every device learns the first device, Studio, and its key: as a
/// computer that joins learns it from the computer it joins.
fn trust(m: &mut dyn Machines) -> Result<(), String> {
    let root = json!({ "id": "studio", "key": key_of(m, "studio")? });
    for spec in &NODES {
        m.control(spec.id, "/control/trust", &json!({ "root": root }))?;
    }
    Ok(())
}

/// The public key `id` signs its records with.
fn key_of(m: &mut dyn Machines, id: &str) -> Result<Value, String> {
    let key = state(m, id)?["key"].clone();
    check(key.is_string(), || format!("{id} names no key"))?;
    Ok(key)
}

/// Each pair of devices gets a secret of its own, but the two
/// [`STRANGERS`]; each device learns where the others listen.
fn introduce(m: &mut dyn Machines) -> Result<(), String> {
    for (i, a) in NODES.iter().enumerate() {
        for b in &NODES[i + 1..] {
            if (a.id, b.id) == STRANGERS || (b.id, a.id) == STRANGERS {
                continue;
            }
            let key = hushall_auth::random_bytes::<32>().map_err(|e| e.to_string())?;
            let key = hushall_auth::b64(&key);
            m.control(
                a.id,
                "/control/secret",
                &json!({ "peer": b.id, "key": key }),
            )?;
            m.control(
                b.id,
                "/control/secret",
                &json!({ "peer": a.id, "key": key }),
            )?;
        }
    }
    for a in &NODES {
        for b in NODES.iter().filter(|b| b.id != a.id && b.listens) {
            let address = m.address(b.id);
            m.control(
                a.id,
                "/control/peer",
                &json!({ "id": b.id, "address": address }),
            )?;
        }
    }
    Ok(())
}

fn state(m: &mut dyn Machines, id: &str) -> Result<Value, String> {
    m.control(id, "/control/state", &json!({}))
}

fn edit(m: &mut dyn Machines, id: &str, key: &str, value: Value) -> Result<(), String> {
    m.control(id, "/control/edit", &json!({ "key": key, "value": value }))
        .map(|_| ())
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

/// The digest all of `ids` share, if they do.
fn converged(m: &mut dyn Machines, ids: &[&str]) -> Result<Option<String>, String> {
    let mut digests = Vec::new();
    for id in ids {
        digests.push(
            state(m, id)?["digest"]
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

const WORK: &str = "room.agent/work";
const NOTES: &str = "room.agent/notes";

fn join(m: &mut dyn Machines) -> Result<(), String> {
    // The first computer admits every device with its key, a computer as
    // one that may admit others; each computer lets the phone (and Cloud)
    // start work on it; each device names itself once it holds its own
    // admission, so its records are stamped after it.
    for spec in &NODES {
        let (kind, admits) = if spec.listens {
            ("mac", true)
        } else {
            ("iphone", false)
        };
        let key = key_of(m, spec.id)?;
        edit(
            m,
            "studio",
            &format!("device/{}/joined", spec.id),
            json!({ "key": key, "kind": kind, "admits": admits }),
        )?;
    }
    for spec in &NODES {
        until(
            &format!("{} holds its admission", spec.id),
            Duration::from_secs(20),
            || Ok((state(m, spec.id)?["admitted"] == true).then_some(())),
        )?;
    }
    for by in ["studio", "air", "cloud"] {
        for to in ["iphone", "cloud"].into_iter().filter(|to| *to != by) {
            edit(m, by, &format!("grant/{by}/{to}"), json!(true))?;
        }
    }
    // Fast names itself once it has learned how far off its clock is
    // (`clock_off`).
    for spec in NODES.iter().filter(|spec| spec.id != "fast") {
        edit(
            m,
            spec.id,
            &format!("device/{}/name", spec.id),
            json!(spec.name),
        )?;
    }
    edit(m, "iphone", &format!("runner/{WORK}"), json!("studio"))?;
    edit(
        m,
        "iphone",
        &format!("fallback/{WORK}"),
        json!({ "order": ["air", "cloud"] }),
    )?;
    until(
        "the devices whose clocks agree converge",
        Duration::from_secs(20),
        || converged(m, &IN_STEP),
    )?;
    for id in IN_STEP {
        let state = state(m, id)?;
        let devices = state["devices"].as_array().map_or(0, Vec::len);
        check(devices == NODES.len(), || {
            format!("{id} lists {devices} devices")
        })?;
        check(state["runners"][WORK] == "studio", || {
            format!("{id}: {}", state["runners"])
        })?;
    }
    Ok(())
}

fn runner_sleeps(m: &mut dyn Machines) -> Result<(), String> {
    let answer = m.control(
        "iphone",
        "/control/ask",
        &json!({ "run_id": "r1", "thing": { "kind": "room.agent", "id": "work" }, "count": 100_000 }),
    )?;
    check(answer["on"] == "studio", || {
        format!("the run went to {}", answer["on"])
    })?;
    until("Studio takes steps", Duration::from_secs(10), || {
        Ok((steps(&state(m, "studio")?, "r1", 1).len() >= 3).then_some(()))
    })?;
    // The lid closes: the clock that stops in sleep stops, then the
    // process stops.
    m.control("studio", "/control/lid", &json!({ "closed": true }))?;
    m.sleep("studio")?;
    let ask = until(
        "the iPhone starts the run again",
        Duration::from_secs(20),
        || {
            let state = state(m, "iphone")?;
            Ok(asked(&state, "r1")
                .filter(|ask| ask["attempt"].as_u64() >= Some(2))
                .cloned())
        },
    )?;
    check(ask["history"] == json!([[1, "studio"], [2, "air"]]), || {
        format!("history {}", ask["history"])
    })?;
    check(ask["passed"] == json!([["studio", "down"]]), || {
        format!("passed {}", ask["passed"])
    })?;
    until("Air takes steps", Duration::from_secs(10), || {
        Ok((!steps(&state(m, "air")?, "r1", 2).is_empty()).then_some(()))
    })
}

fn woken_runner_stops(m: &mut dyn Machines) -> Result<(), String> {
    m.wake("studio")?;
    let studio = until("Studio stops its attempt", Duration::from_secs(15), || {
        let state = state(m, "studio")?;
        let stopped = run_of(&state, "r1", 1).is_some_and(|run| run["state"] != "running");
        Ok(stopped.then_some(state))
    })?;
    m.control("studio", "/control/lid", &json!({ "closed": false }))?;
    let run = run_of(&studio, "r1", 1).cloned().unwrap_or_default();
    check(run["state"] == json!({ "stopped": "slept" }), || {
        format!("it ended as {}", run["state"])
    })?;
    let closed = studio["lid_closed_real_ms"].as_u64().unwrap_or(0);
    let last = steps(&studio, "r1", 1).last().copied().unwrap_or(0);
    // Any step after waking would come after the lease's end.
    check(last < closed + LEASE_MS, || {
        format!("a step at {last}, the lid closed at {closed}")
    })?;
    let air_first = steps(&state(m, "air")?, "r1", 2)
        .first()
        .copied()
        .unwrap_or(0);
    check(last < air_first, || {
        format!("Studio stepped at {last}, Air began at {air_first}")
    })
}

fn partition_heals(m: &mut dyn Machines) -> Result<(), String> {
    m.offline("cloud")?;
    edit(m, "cloud", &format!("runner/{NOTES}"), json!("cloud"))?;
    std::thread::sleep(Duration::from_millis(50));
    edit(m, "studio", &format!("runner/{NOTES}"), json!("studio"))?;
    until("Air has Studio's edit", Duration::from_secs(10), || {
        Ok((state(m, "air")?["runners"][NOTES] == "studio").then_some(()))
    })?;
    let cloud = state(m, "cloud")?;
    check(cloud["runners"][NOTES] == "cloud", || {
        format!("Cloud, cut off, has {}", cloud["runners"])
    })?;
    m.online("cloud")?;
    until(
        "all agree after the cut heals",
        Duration::from_secs(20),
        || converged(m, &IN_STEP),
    )?;
    for id in IN_STEP {
        let state = state(m, id)?;
        check(state["runners"][NOTES] == "studio", || {
            format!("{id}: the later edit lost: {}", state["runners"])
        })?;
    }
    Ok(())
}

fn named(state: &Value, id: &str) -> Option<String> {
    state["devices"]
        .as_array()?
        .iter()
        .find(|device| device["id"] == id)?["name"]
        .as_str()
        .map(str::to_owned)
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
fn learned(m: &mut dyn Machines, offsets: &[(&str, i64)]) -> Result<(), String> {
    for &(id, offset) in offsets {
        until(
            &format!("{id} learns its clock is {offset} ms off"),
            Duration::from_secs(10),
            || {
                let state = state(m, id)?;
                let heard = state["exchanges"]["studio"] == "ok";
                let near = correction_ms(&state).abs_diff(offset) <= NEAR_MS;
                Ok((heard && near).then_some(()))
            },
        )?;
    }
    Ok(())
}

/// An edit on `id` whose stamp must be the others' time, give or take.
fn edit_now(m: &mut dyn Machines, id: &str, key: &str, value: Value) -> Result<(), String> {
    let answer = m.control(id, "/control/edit", &json!({ "key": key, "value": value }))?;
    let at = answer["at"]["wall_ms"].as_u64().unwrap_or(0);
    let real = real_ms();
    check(at.abs_diff(real) <= STAMP_NEAR_MS, || {
        format!("{id} stamped {key} at {at}, the time is {real}")
    })
}

fn clock_off(m: &mut dyn Machines) -> Result<(), String> {
    // Both are heard: their signed calls get the other's time and go
    // through. Each learns how far off it is; the others, whose clocks
    // agree, are moved by nothing.
    learned(m, &[("late", TEN_MINUTES_MS), ("fast", -TEN_MINUTES_MS)])?;
    for id in IN_STEP {
        let correction = correction_ms(&state(m, id)?);
        check(correction == 0, || {
            format!("{id}, whose clock is right, is moved by {correction} ms")
        })?;
    }
    let studio = state(m, "studio")?;
    check(named(&studio, "late").as_deref() == Some("Late"), || {
        "a slow computer's edit did not arrive".into()
    })?;
    // The fast computer names itself now. Stamped by the others' time, its
    // edit reaches every device at once, the slow one too; before, it
    // waited eight minutes.
    edit_now(m, "fast", "device/fast/name", json!("Fast"))?;
    let all: Vec<&str> = NODES.iter().map(|spec| spec.id).collect();
    until(
        "the fast computer's edit is taken in at once",
        Duration::from_secs(10),
        || converged(m, &all),
    )?;
    for id in &all {
        let state = state(m, id)?;
        check(named(&state, "fast").as_deref() == Some("Fast"), || {
            format!("{id} has not the fast computer's name")
        })?;
        check(state["runners"][WORK] == "studio", || {
            format!("{id}: {}", state["runners"])
        })?;
    }
    // Set right, each learns again that it is off by nothing, and what
    // either writes is taken in at once.
    for id in ["late", "fast"] {
        m.control(id, "/control/clock", &json!({ "offset_ms": 0 }))?;
    }
    learned(m, &[("late", 0), ("fast", 0)])?;
    edit_now(m, "fast", "device/fast/name", json!("Fast"))?;
    edit_now(m, "late", "device/late/name", json!("Late"))?;
    until(
        "both edits are taken in at once once the clocks are set right",
        Duration::from_secs(10),
        || converged(m, &all),
    )
    .map(|_| ())
}

fn removal_spreads(m: &mut dyn Machines) -> Result<(), String> {
    // The iPhone, added after Cloud, may not remove it.
    let refused = m.control(
        "iphone",
        "/control/edit",
        &json!({ "key": "device/cloud/removed", "value": true }),
    );
    check(refused.is_err(), || {
        format!("the iPhone removed Cloud: {refused:?}")
    })?;
    // Studio, the first, removes Cloud.
    edit(m, "studio", "device/cloud/removed", json!(true))?;
    for id in ["studio", "air", "iphone", "late", "fast"] {
        until(
            "the removal reaches every computer",
            Duration::from_secs(15),
            || Ok((state(m, id)?["removed"] == json!(["cloud"])).then_some(())),
        )?;
    }
    let exchange = m.control("cloud", "/control/exchange", &json!({ "peer": "studio" }));
    check(
        exchange
            .as_ref()
            .is_err_and(|e| e.contains("that device was removed")),
        || format!("Cloud's exchange: {exchange:?}"),
    )?;
    let ask = m.control(
        "cloud",
        "/control/ask",
        &json!({ "run_id": "r2", "thing": { "kind": "room.agent", "id": "work" }, "count": 5, "to": "studio" }),
    );
    check(
        ask.as_ref()
            .is_err_and(|e| e.contains("that device was removed")),
        || format!("Cloud's ask: {ask:?}"),
    )?;
    let studio = state(m, "studio")?;
    check(run_of(&studio, "r2", 1).is_none(), || {
        "Studio started work for a removed device".into()
    })
}

fn introduction(m: &mut dyn Machines) -> Result<(), String> {
    let (phone, late) = STRANGERS;
    // Strangers: Late does not know the iPhone's signature.
    let before = m.control(phone, "/control/exchange", &json!({ "peer": late }));
    check(before.is_err(), || {
        format!("strangers exchanged: {before:?}")
    })?;
    // Late's lid is closed while Studio introduces the two.
    m.control(late, "/control/lid", &json!({ "closed": true }))?;
    m.sleep(late)?;
    m.control(
        "studio",
        "/control/introduce",
        &json!({ "a": phone, "b": late }),
    )?;
    let taken = m.control(phone, "/control/collect", &json!({ "from": "studio" }))?;
    check(taken["taken"] == 1, || format!("the iPhone took {taken}"))?;
    // Late wakes and takes its half; asked again, nothing comes twice.
    m.wake(late)?;
    m.control(late, "/control/lid", &json!({ "closed": false }))?;
    let taken = until("Late takes its half", Duration::from_secs(10), || {
        Ok(
            m.control(late, "/control/collect", &json!({ "from": "studio" }))
                .ok()
                .filter(|taken| taken["taken"] == 1),
        )
    })?;
    check(taken["taken"] == 1, || format!("Late took {taken}"))?;
    let again = m.control(late, "/control/collect", &json!({ "from": "studio" }))?;
    check(again["taken"] == 0, || format!("Late took again: {again}"))?;
    for (id, other) in [(phone, late), (late, phone)] {
        let state = state(m, id)?;
        check(state["introduced"][other] == "studio", || {
            format!("{id} lists {}", state["introduced"])
        })?;
    }
    // Both hold one secret: the iPhone now speaks to Late directly.
    m.control(phone, "/control/exchange", &json!({ "peer": late }))?;
    // Removed on Studio: Late learns it, forgets the secret, and refuses.
    edit(m, "studio", &format!("device/{phone}/removed"), json!(true))?;
    until(
        "Late learns of the removal",
        Duration::from_secs(15),
        || {
            let state = state(m, late)?;
            let removed = state["removed"]
                .as_array()
                .is_some_and(|removed| removed.iter().any(|id| id == phone));
            Ok((removed && state["introduced"].get(phone).is_none()).then_some(()))
        },
    )?;
    let after = m.control(phone, "/control/exchange", &json!({ "peer": late }));
    check(after.is_err(), || {
        format!("a removed device still exchanged: {after:?}")
    })
}

fn liar_is_ignored(m: &mut dyn Machines) -> Result<(), String> {
    // Air signs, with its own key, a grant and a name in Studio's name, an
    // admission of a device no one admitted in Studio's name, and a removal
    // of Studio stamped ten minutes ago, and sends them to Studio.
    let ghost_key = key_of(m, "air")?;
    let lies = json!([
        { "key": "grant/studio/air", "value": true, "by": "studio" },
        { "key": "device/studio/name", "value": "Taken", "by": "studio" },
        {
            "key": "device/ghost/joined",
            "value": { "key": ghost_key, "kind": "mac", "admits": true },
            "by": "studio"
        },
        {
            "key": "device/studio/removed",
            "value": true,
            "by": "air",
            "shift_ms": -TEN_MINUTES_MS
        },
    ]);
    let sent = m.control(
        "air",
        "/control/lie",
        &json!({ "peer": "studio", "records": lies }),
    )?;
    check(sent["sent"] == 4, || format!("Air sent {sent}"))?;
    let stayed = ["studio", "late", "fast"];
    // Each honest device's copy stays as it was: Studio named Studio, no
    // ghost, no grant to Air, Studio not removed.
    std::thread::sleep(Duration::from_millis(3 * TICK_MS));
    for id in stayed {
        let state = state(m, id)?;
        check(named(&state, "studio").as_deref() == Some("Studio"), || {
            format!("{id}: Studio is named {:?}", named(&state, "studio"))
        })?;
        check(named(&state, "ghost").is_none(), || {
            format!("{id} lists the ghost")
        })?;
        let granted = state["grants"]
            .as_array()
            .is_some_and(|grants| grants.contains(&json!(["studio", "air"])));
        check(!granted, || format!("{id} holds a forged grant"))?;
        let removed = state["removed"]
            .as_array()
            .is_some_and(|removed| removed.contains(&json!("studio")));
        check(!removed, || format!("{id} took the backdated removal"))?;
    }
    // Studio removes Air; the removal reaches the others, and Air is
    // refused.
    edit(m, "studio", "device/air/removed", json!(true))?;
    for id in ["late", "fast"] {
        until(
            "the liar's removal reaches the others",
            Duration::from_secs(15),
            || {
                let state = state(m, id)?;
                Ok(state["removed"]
                    .as_array()
                    .is_some_and(|removed| removed.contains(&json!("air")))
                    .then_some(()))
            },
        )?;
    }
    let exchange = m.control("air", "/control/exchange", &json!({ "peer": "studio" }));
    check(
        exchange
            .as_ref()
            .is_err_and(|e| e.contains("that device was removed")),
        || format!("Air's exchange: {exchange:?}"),
    )?;
    until("the others agree", Duration::from_secs(15), || {
        converged(m, &stayed)
    })
    .map(|_| ())
}

/// The ids `state` lists as standing.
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

fn removed_list(state: &Value, id: &str) -> bool {
    state["removed"]
        .as_array()
        .is_some_and(|removed| removed.iter().any(|each| each == id))
}

fn newer_liar_removes_nobody(m: &mut dyn Machines) -> Result<(), String> {
    // Fast, added last, signs with its own key removals of Studio and of
    // Late, stamped now, and sends them to both. Through its own copy it is
    // refused outright.
    let lies = json!([
        { "key": "device/studio/removed", "value": true, "by": "fast" },
        { "key": "device/late/removed", "value": true, "by": "fast" },
    ]);
    for peer in ["studio", "late"] {
        m.control(
            "fast",
            "/control/lie",
            &json!({ "peer": peer, "records": lies }),
        )?;
    }
    let own = m.control(
        "fast",
        "/control/edit",
        &json!({ "key": "device/studio/removed", "value": true }),
    );
    check(own.is_err(), || format!("Fast removed Studio: {own:?}"))?;
    std::thread::sleep(Duration::from_millis(3 * TICK_MS));
    let standing = ["studio", "late", "fast"];
    for id in standing {
        let state = state(m, id)?;
        for target in ["studio", "late"] {
            check(!removed_list(&state, target), || {
                format!("{id} took Fast's removal of {target}")
            })?;
        }
    }
    until("the others agree", Duration::from_secs(15), || {
        converged(m, &standing)
    })
    .map(|_| ())
}

/// A new key's public half, for a device with no process of its own.
fn fresh_key(id: &str) -> Result<String, String> {
    let device = DeviceId::new(id).map_err(|e| e.to_string())?;
    let key = hushall::RecordKey::generate().map_err(|e| e.to_string())?;
    Ok(hushall::Signer::new(device, key).public().to_string())
}

fn void_unless_kept(m: &mut dyn Machines) -> Result<(), String> {
    // Late admits two devices of its own.
    let pad = fresh_key("pad")?;
    let pod = fresh_key("pod")?;
    edit(
        m,
        "late",
        "device/pad/joined",
        json!({ "key": pad, "kind": "ipad", "admits": false }),
    )?;
    edit(
        m,
        "late",
        "device/pod/joined",
        json!({ "key": pod, "kind": "iphone", "admits": false }),
    )?;
    for id in ["studio", "fast"] {
        until(
            &format!("{id} lists what Late added"),
            Duration::from_secs(15),
            || {
                let ids = listed(&state(m, id)?);
                Ok(
                    (ids.contains(&"pad".to_owned()) && ids.contains(&"pod".to_owned()))
                        .then_some(()),
                )
            },
        )?;
    }
    // Studio, added before Late, removes it and keeps the iPad: it admits
    // that one itself. The other goes with Late.
    edit(m, "studio", "device/late/removed", json!(true))?;
    edit(
        m,
        "studio",
        "device/pad/joined",
        json!({ "key": pad, "kind": "ipad", "admits": false }),
    )?;
    for id in ["studio", "fast"] {
        until(
            &format!("{id} drops what Late added and keeps the iPad"),
            Duration::from_secs(15),
            || {
                let state = state(m, id)?;
                let ids = listed(&state);
                Ok((removed_list(&state, "late")
                    && ids.contains(&"pad".to_owned())
                    && !ids.contains(&"pod".to_owned())
                    && !ids.contains(&"late".to_owned()))
                .then_some(()))
            },
        )?;
    }
    until("Studio and Fast agree", Duration::from_secs(15), || {
        converged(m, &["studio", "fast"])
    })
    .map(|_| ())
}

fn start_over(m: &mut dyn Machines) -> Result<(), String> {
    // Studio, the first computer, is stolen. Fast starts over: a new group
    // with itself first. Air and Late (out of the old group) are added to
    // it again.
    let root = json!({ "id": "fast", "key": key_of(m, "fast")? });
    for id in ["fast", "air", "late"] {
        m.control(id, "/control/trust", &json!({ "root": root }))?;
    }
    let fast = state(m, "fast")?;
    check(listed(&fast).is_empty(), || {
        format!("Fast's new group still lists {:?}", listed(&fast))
    })?;
    // Fast first, as the new group's first device.
    for id in ["fast", "air", "late"] {
        let key = key_of(m, id)?;
        edit(
            m,
            "fast",
            &format!("device/{id}/joined"),
            json!({ "key": key, "kind": "mac", "admits": true }),
        )?;
    }
    for id in ["air", "late"] {
        until(
            &format!("{id} holds its admission to the new group"),
            Duration::from_secs(20),
            || Ok((state(m, id)?["admitted"] == true).then_some(())),
        )?;
    }
    // The thief's Studio says it removes Fast and keeps the rooms: the new
    // group takes none of it.
    let _ = m.control(
        "studio",
        "/control/edit",
        &json!({ "key": "device/fast/removed", "value": true }),
    );
    let _ = m.control(
        "studio",
        "/control/edit",
        &json!({ "key": format!("runner/{WORK}"), "value": "studio" }),
    );
    edit(m, "fast", &format!("runner/{WORK}"), json!("fast"))?;
    let group = ["fast", "air", "late"];
    until("the new group agrees", Duration::from_secs(20), || {
        converged(m, &group)
    })?;
    for id in group {
        let state = state(m, id)?;
        check(listed(&state) == ["air", "fast", "late"], || {
            format!("{id} lists {:?}", listed(&state))
        })?;
        check(!removed_list(&state, "fast"), || {
            format!("{id} took the thief's removal")
        })?;
        check(state["runners"][WORK] == "fast", || {
            format!("{id}: {}", state["runners"])
        })?;
    }
    Ok(())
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
        let dir = self.root.join(spec.id);
        let mut command = Command::new(&self.node);
        command
            .args(["--id", spec.id, "--control", "127.0.0.1:0", "--loopback"])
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
        self.children.insert(spec.id.to_owned(), child);
        let ready = ready?;
        let key = std::fs::read_to_string(dir.join(CONTROL_KEY_FILE)).map_err(|e| e.to_string())?;
        let key = hushall_auth::unb64(key.trim()).ok_or("an unreadable control key")?;
        let id = DeviceId::new(spec.id).map_err(|e| e.to_string())?;
        self.keys.set(id.clone(), key);
        let control = ready["control"].as_str().ok_or("no control address")?;
        self.control.set_addresses(id, vec![control.to_owned()]);
        if let Some(listen) = ready["listen"].as_str() {
            self.listen.insert(spec.id.to_owned(), listen.to_owned());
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
        self.compose(&["up", "--detach", "--no-build", "--no-deps", spec.id])?;
        self.started.push(spec.id.to_owned());
        until("the container answers", Duration::from_secs(60), || {
            Ok(self
                .control(spec.id, "/control/state", &json!({}))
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

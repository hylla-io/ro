//! Three computers and a phone edit the household while the network drops,
//! cuts and sleeps; once it heals, every device that was not removed holds
//! the same record and shows the same.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hushall::sim::{Rng, SimClock, SimLink, SimNet};
use hushall::testkit::{id, Kit};
use hushall::{DeviceField, DeviceId, Household, Key, Member, Thing, EXCHANGE_PATH};
use serde_json::{json, Value};

const START_MS: u64 = 1_766_400_000_000;

struct Device {
    id: DeviceId,
    member: Rc<RefCell<Member>>,
    clock: Rc<SimClock>,
    link: SimLink,
    computer: bool,
}

fn things() -> [Thing; 2] {
    [
        Thing::new("room.agent", "work").unwrap(),
        Thing::new("applet", "lists").unwrap(),
    ]
}

/// A device's id, its copy of the household, its clock, and whether it is a
/// computer (which answers calls).
type Parts = (DeviceId, Rc<RefCell<Member>>, Rc<SimClock>, bool);

/// A network where each computer answers household exchanges.
fn network(devices: &[Parts], seed: u64) -> SimNet {
    let net = SimNet::new(seed);
    for (device, member, clock, _) in devices.iter().filter(|d| d.3) {
        let (member, clock) = (member.clone(), clock.clone());
        net.listen(
            device.clone(),
            Box::new(move |from, path, body| {
                if path != EXCHANGE_PATH {
                    return Err("no such path".into());
                }
                member
                    .borrow_mut()
                    .answer(&*clock, from, body)
                    .map(|(answer, _)| answer)
                    .map_err(|e| e.to_string())
            }),
        );
    }
    net
}

fn random_edit(
    rng: &mut Rng,
    me: &DeviceId,
    all: &[DeviceId],
    computers: &[DeviceId],
) -> (Key, Value) {
    let thing = rng.pick(&things()).unwrap().clone();
    let some_computers = |rng: &mut Rng| {
        let mut order: Vec<Value> = computers.iter().map(|c| json!(c.as_str())).collect();
        rng.shuffle(&mut order);
        order.truncate(rng.below(computers.len() as u64 + 1) as usize);
        Value::Array(order)
    };
    let (key, value) = match rng.below(5) {
        0 => (
            Key::Runner(thing),
            json!(rng.pick(computers).unwrap().as_str()),
        ),
        1 => {
            let value = match rng.below(3) {
                0 => json!("usual"),
                1 => json!("none"),
                _ => json!({"order": some_computers(rng)}),
            };
            (Key::Fallback(thing), value)
        }
        2 => (Key::Usual, some_computers(rng)),
        3 => (
            Key::Device(me.clone(), DeviceField::Name),
            json!(format!("{me} {}", rng.below(100))),
        ),
        _ => (
            Key::Grant {
                by: me.clone(),
                to: rng.pick(all).unwrap().clone(),
            },
            json!(rng.chance(500)),
        ),
    };
    // Studio, the first computer, chooses for all; the others for
    // themselves.
    let key = if *me == id("studio") {
        key
    } else {
        key.own(me)
    };
    (key, value)
}

/// What a device would show, for comparing devices.
fn shown(h: &Household) -> String {
    // Each device's own view: where its work goes, and its usual order.
    let views: Vec<String> = h
        .devices()
        .iter()
        .map(|d| {
            format!(
                "{:?} {:?}",
                things().map(|t| h.assignment_for(&t, &d.id)),
                h.usual(&d.id)
            )
        })
        .collect();
    format!("{:?} {views:?}", h.devices())
}

/// One run: returns the record every remaining device ends with, as text.
fn run(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let names = [
        ("studio", true),
        ("air", true),
        ("cloud", true),
        ("iphone", false),
    ];
    let parts: Vec<Parts> = names
        .iter()
        .map(|(name, computer)| {
            // Each clock is off by up to a minute either way.
            let clock = Rc::new(SimClock::at(START_MS - 60_000 + rng.below(120_000)));
            let member = Rc::new(RefCell::new(Member::new(
                id(name),
                Kit::new("studio").household(name),
            )));
            (id(name), member, clock, *computer)
        })
        .collect();
    let net = network(&parts, seed);
    let devices: Vec<Device> = parts
        .into_iter()
        .map(|(id, member, clock, computer)| Device {
            link: net.link(id.clone()),
            id,
            member,
            clock,
            computer,
        })
        .collect();
    let all: Vec<DeviceId> = devices.iter().map(|d| d.id.clone()).collect();
    let computers: Vec<DeviceId> = devices
        .iter()
        .filter(|d| d.computer)
        .map(|d| d.id.clone())
        .collect();
    let studio = &devices[0];
    for device in &all {
        studio
            .member
            .borrow_mut()
            .edit(
                &*studio.clock,
                Key::Device(device.clone(), DeviceField::Joined),
                json!({
                    "kind": if *device == id("iphone") { "iphone" } else { "mac" },
                }),
            )
            .unwrap();
    }
    net.set_loss(100);
    let remove_cloud_at = seed.is_multiple_of(4).then(|| rng.below(80));
    let timeout = Duration::from_secs(5);
    for round in 0..80 {
        if remove_cloud_at == Some(round) {
            studio
                .member
                .borrow_mut()
                .edit(
                    &*studio.clock,
                    Key::Device(id("cloud"), DeviceField::Removed),
                    json!(true),
                )
                .unwrap();
        }
        let device = &devices[rng.below(devices.len() as u64) as usize];
        match rng.below(10) {
            0..=3 => {
                let (key, value) = random_edit(&mut rng, &device.id, &all, &computers);
                // A removed device's own copy may refuse; that is its business.
                let _ = device.member.borrow_mut().edit(&*device.clock, key, value);
            }
            4..=6 => {
                let peer = rng.pick(&computers).unwrap();
                if !net.is_asleep(&device.id) {
                    let _ = device.member.borrow_mut().exchange(
                        &device.link,
                        &*device.clock,
                        peer,
                        timeout,
                    );
                }
            }
            7 => {
                let (a, b) = (rng.pick(&all).unwrap(), rng.pick(&all).unwrap());
                if rng.chance(500) {
                    net.cut(a, b);
                } else {
                    net.heal(a, b);
                }
            }
            8 => {
                let computer = rng.pick(&computers).unwrap();
                if rng.chance(500) {
                    net.sleep(computer);
                } else {
                    net.wake(computer);
                }
            }
            _ => {
                let d = Duration::from_millis(rng.below(30_000));
                for device in &devices {
                    if net.is_asleep(&device.id) {
                        device.clock.sleep(d);
                    } else {
                        device.clock.pass(d);
                    }
                }
            }
        }
    }

    // The network heals; every device that remains talks to every computer
    // that remains, a few times over.
    net.heal_all();
    net.set_loss(0);
    for device in &devices {
        device.clock.pass(Duration::from_secs(600));
    }
    let gone = |d: &DeviceId| studio.member.borrow().household().is_removed(d);
    let remaining: Vec<&Device> = devices.iter().filter(|d| !gone(&d.id)).collect();
    for _ in 0..2 {
        for device in &remaining {
            for peer in remaining.iter().filter(|p| p.computer && p.id != device.id) {
                device
                    .member
                    .borrow_mut()
                    .exchange(&device.link, &*device.clock, &peer.id, timeout)
                    .unwrap();
            }
        }
    }
    let first = remaining[0].member.borrow().household().clone();
    for device in &remaining {
        let h = device.member.borrow();
        assert_eq!(*h.household(), first, "seed {seed}: {} differs", device.id);
        assert_eq!(shown(h.household()), shown(&first), "seed {seed}");
    }
    if remove_cloud_at.is_some() {
        assert!(first.is_removed(&id("cloud")), "seed {seed}");
        assert!(
            first.devices().iter().all(|d| d.id != id("cloud")),
            "seed {seed}"
        );
        // Cloud is refused by every remaining computer.
        let cloud = &devices[2];
        for peer in remaining.iter().filter(|p| p.computer) {
            assert!(cloud
                .member
                .borrow_mut()
                .exchange(&cloud.link, &*cloud.clock, &peer.id, timeout)
                .is_err());
        }
    } else {
        assert_eq!(first.devices().len(), 4, "seed {seed}");
    }
    first
        .records()
        .map(|r| serde_json::to_string(r).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn three_computers_and_a_phone_converge_after_partitions() {
    for seed in 0..200 {
        run(seed);
    }
}

#[test]
fn a_seed_runs_the_same_way_twice() {
    assert_eq!(run(7), run(7));
    assert_ne!(run(7), run(8));
}

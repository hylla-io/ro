use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::*;
use crate::testkit::{id, signer, Kit};
use crate::{DeviceField, Hlc, Key};

/// The admission of `device` by the first computer: the iPhone a phone,
/// the rest computers.
fn admit(device: &str) -> Value {
    let phone = device == "iphone";
    json!({"kind": if phone { "iphone" } else { "mac" }})
}

/// `value` with each device's name, where it names one, its id.
fn ids(value: Value) -> Value {
    match value {
        Value::String(text) => match text.as_str() {
            "root" | "studio" | "air" | "cloud" | "iphone" | "ghost" => {
                Value::String(id(&text).to_string())
            }
            _ => Value::String(text),
        },
        Value::Array(items) => Value::Array(items.into_iter().map(ids).collect()),
        Value::Object(members) => {
            Value::Object(members.into_iter().map(|(k, v)| (k, ids(v))).collect())
        }
        other => other,
    }
}

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

/// The household every row starts from: Studio, Air and Cloud are
/// computers, the iPhone asks. Studio and Air let the iPhone start work;
/// Cloud does not. The first device's usual order is Studio, Air, Cloud,
/// and "work" runs on Studio by its word; the iPhone names Studio too, so
/// its own choice counts for its own work, and its work may go to all three. Each row then makes its own
/// edits.
fn base() -> (Household, Hlc) {
    // The household's first device admits the rest and runs nothing: any
    // of them may be removed, by it.
    let mut h = Kit::new("root").household("studio");
    let mut hlc = Hlc::default();
    let mut put = |h: &mut Household, me: &str, key: Key, value: Value| {
        let key = Kit::new("root").mine(me, key);
        h.write_as(&signer(me), &mut hlc, 1000, key, ids(value))
            .unwrap();
    };
    for device in ["root", "studio", "air", "cloud", "iphone"] {
        put(
            &mut h,
            "root",
            Key::Device(id(device), DeviceField::Joined),
            admit(device),
        );
    }
    for computer in ["studio", "air"] {
        put(
            &mut h,
            computer,
            Key::Grant {
                by: id(computer),
                to: id("iphone"),
            },
            json!(true),
        );
    }
    // What the first device writes stays when another device is removed;
    // what a removed device wrote goes with it.
    put(
        &mut h,
        "root",
        Key::Usual,
        json!(["studio", "air", "cloud"]),
    );
    put(&mut h, "root", Key::Runner(work()), json!("studio"));
    put(&mut h, "iphone", Key::Runner(work()), json!("studio"));
    (h, hlc)
}

fn up(abilities: &[&str]) -> Live {
    Live::Up(abilities.iter().map(|a| (*a).to_owned()).collect())
}

/// Liveness: each computer listed with its state; one not listed is not
/// heard from.
fn live(states: &[(&str, Live)]) -> BTreeMap<DeviceId, Live> {
    states.iter().map(|(d, l)| (id(d), l.clone())).collect()
}

type Edit = (&'static str, Key, Value);
/// The computer chosen and those passed over, or why none.
type Expected = Result<(&'static str, Vec<(&'static str, Unavailable)>), NoRunner>;

struct Row {
    name: &'static str,
    edits: Vec<Edit>,
    asker: &'static str,
    needs: &'static [&'static str],
    live: Vec<(&'static str, Live)>,
    expected: Expected,
}

fn fallback_key() -> Key {
    Key::Fallback(work())
}

fn fallback(value: Value) -> Edit {
    ("iphone", fallback_key(), value)
}

/// A removal, by the household's first device.
fn remove(device: &str) -> Edit {
    (
        "root",
        Key::Device(id(device), DeviceField::Removed),
        json!(true),
    )
}

fn tried(list: &[(&str, Unavailable)]) -> Vec<(DeviceId, Unavailable)> {
    list.iter().map(|(d, u)| (id(d), u.clone())).collect()
}

/// The decision table of [`choose`]: every row of the design's table, and
/// the edges between them.
#[test]
fn choose_follows_its_decision_table() {
    use Unavailable::*;
    let all_up = || {
        vec![
            ("studio", up(&["key.openai"])),
            ("air", up(&["key.openai"])),
            ("cloud", up(&["key.openai"])),
        ]
    };
    let studio_down = || {
        vec![
            ("studio", Live::Down),
            ("air", up(&["key.openai"])),
            ("cloud", up(&["key.openai"])),
        ]
    };
    let rows = vec![
        Row {
            name: "the runner is awake",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Ok(("studio", vec![])),
        },
        Row {
            name: "the runner is asleep: the usual order gives the next",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Ok(("air", vec![("studio", Down)])),
        },
        Row {
            name: "the runner is asleep: its own order",
            edits: vec![fallback(json!({"order": ["cloud", "air"]}))],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Ok(("air", vec![("studio", Down), ("cloud", NotAllowed)])),
        },
        Row {
            name: "the runner is asleep and fallbacks are refused: it waits",
            edits: vec![fallback(json!("none"))],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down)]),
                waits: true,
            }),
        },
        Row {
            name: "the runner was never heard from",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: vec![("air", up(&[]))],
            expected: Ok(("air", vec![("studio", NotHeard)])),
        },
        Row {
            name: "the runner was removed",
            edits: vec![remove("studio")],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Ok(("air", vec![("studio", Removed)])),
        },
        Row {
            name: "the runner never joined",
            edits: vec![("iphone", Key::Runner(work()), json!("ghost"))],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Ok(("studio", vec![("ghost", Unknown)])),
        },
        Row {
            name: "the runner does not let the asker start work",
            edits: vec![(
                "studio",
                Key::Grant {
                    by: id("studio"),
                    to: id("iphone"),
                },
                json!(false),
            )],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Ok(("air", vec![("studio", NotAllowed)])),
        },
        Row {
            name: "the runner lacks the key the work needs",
            edits: vec![],
            asker: "iphone",
            needs: &["key.openai"],
            live: vec![("studio", up(&[])), ("air", up(&["key.openai"]))],
            expected: Ok(("air", vec![("studio", Missing("key.openai".into()))])),
        },
        Row {
            name: "the first missing need is named",
            edits: vec![fallback(json!("none"))],
            asker: "iphone",
            needs: &["agent", "key.openai"],
            live: vec![("studio", up(&["agent"]))],
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Missing("key.openai".into()))]),
                waits: true,
            }),
        },
        Row {
            name: "the asker is the runner: no grant needed",
            edits: vec![("cloud", Key::Runner(work()), json!("cloud"))],
            asker: "cloud",
            needs: &[],
            live: all_up(),
            expected: Ok(("cloud", vec![])),
        },
        Row {
            name: "the asker is in the order: no grant needed on itself",
            edits: vec![
                ("cloud", Key::Runner(work()), json!("studio")),
                ("cloud", Key::Fallback(work()), json!({"order": ["cloud"]})),
            ],
            asker: "cloud",
            needs: &[],
            live: studio_down(),
            expected: Ok(("cloud", vec![("studio", NotAllowed)])),
        },
        Row {
            name: "the order names a removed device",
            edits: vec![
                fallback(json!({"order": ["cloud", "air"]})),
                remove("cloud"),
            ],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Ok(("air", vec![("studio", Down), ("cloud", Removed)])),
        },
        Row {
            name: "the order names the runner again and a device twice",
            edits: vec![fallback(json!({"order": ["studio", "air", "air"]}))],
            asker: "iphone",
            needs: &[],
            live: vec![("studio", Live::Down), ("air", Live::Down)],
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down), ("air", Down)]),
                waits: false,
            }),
        },
        Row {
            name: "an empty order of its own",
            edits: vec![fallback(json!({"order": []}))],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down)]),
                waits: false,
            }),
        },
        Row {
            name: "an empty usual order",
            edits: vec![("iphone", Key::Usual, json!([]))],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down)]),
                waits: false,
            }),
        },
        Row {
            name: "every computer is down",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: vec![
                ("studio", Live::Down),
                ("air", Live::Down),
                ("cloud", Live::Down),
            ],
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down), ("air", Down), ("cloud", NotAllowed)]),
                waits: false,
            }),
        },
        Row {
            name: "a refused computer is passed over before its liveness counts",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: vec![("studio", Live::Down), ("air", Live::Down)],
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", Down), ("air", Down), ("cloud", NotAllowed)]),
                waits: false,
            }),
        },
        Row {
            name: "a grant given later counts",
            edits: vec![(
                "cloud",
                Key::Grant {
                    by: id("cloud"),
                    to: id("iphone"),
                },
                json!(true),
            )],
            asker: "iphone",
            needs: &[],
            live: vec![
                ("studio", Live::Down),
                ("air", Live::Down),
                ("cloud", up(&[])),
            ],
            expected: Ok(("cloud", vec![("studio", Down), ("air", Down)])),
        },
        Row {
            name: "the first computer replaced the asker's choice: it is no consent any more",
            edits: vec![
                ("iphone", fallback_key(), json!({"order": ["air"]})),
                ("root", Key::Runner(work()), json!("studio")),
            ],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("studio", NotSent), ("air", NotSent), ("cloud", NotAllowed)]),
                waits: false,
            }),
        },
        Row {
            name: "a key the asker lacks sends the work nowhere it did not name",
            edits: vec![
                ("iphone", Key::Runner(work()), json!("iphone")),
                ("iphone", fallback_key(), json!("none")),
            ],
            asker: "iphone",
            needs: &["key.openai"],
            live: all_up().into_iter().chain([("iphone", up(&[]))]).collect(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("iphone", Missing("key.openai".into()))]),
                waits: true,
            }),
        },
        Row {
            name: "naming a computer for this thing sends it this work",
            edits: vec![
                ("studio", Key::Runner(work()), json!("air")),
                (
                    "air",
                    Key::Grant {
                        by: id("air"),
                        to: id("studio"),
                    },
                    json!(true),
                ),
            ],
            asker: "studio",
            needs: &[],
            live: all_up(),
            expected: Ok(("air", vec![])),
        },
        Row {
            name: "naming a computer for another thing sends it none of this work",
            edits: vec![
                (
                    "studio",
                    Key::Runner(Thing::new("room.agent", "play").unwrap()),
                    json!("air"),
                ),
                ("studio", Key::Runner(work()), json!("cloud")),
                ("studio", Key::Fallback(work()), json!("usual")),
                (
                    "air",
                    Key::Grant {
                        by: id("air"),
                        to: id("studio"),
                    },
                    json!(true),
                ),
            ],
            asker: "studio",
            needs: &[],
            live: all_up(),
            // The usual order names all three: only itself is left.
            expected: Ok(("studio", vec![("cloud", NotAllowed)])),
        },
        Row {
            name: "what the first computer names for the asker sends nothing",
            edits: vec![
                ("root", Key::Runner(work()), json!("air")),
                ("root", Key::Fallback(work()), json!("none")),
                (
                    "air",
                    Key::Grant {
                        by: id("air"),
                        to: id("studio"),
                    },
                    json!(true),
                ),
            ],
            asker: "studio",
            needs: &[],
            live: all_up(),
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[("air", NotSent)]),
                waits: true,
            }),
        },
        Row {
            name: "another member's runner is a suggestion: never used",
            edits: vec![
                ("air", Key::Runner(work()), json!("air")),
                ("air", Key::Fallback(work()), json!("none")),
                ("air", Key::Usual, json!(["air"])),
            ],
            asker: "cloud",
            needs: &[],
            live: all_up(),
            expected: Ok(("cloud", vec![("studio", NotAllowed), ("air", NotAllowed)])),
        },
        Row {
            name: "another member's usual order is not the asker's",
            edits: vec![("studio", Key::Usual, json!([]))],
            asker: "iphone",
            needs: &[],
            live: studio_down(),
            expected: Ok(("air", vec![("studio", Down)])),
        },
        Row {
            name: "a computer that claims what the work needs is still asked for its grant",
            edits: vec![],
            asker: "iphone",
            needs: &["key.openai"],
            live: vec![
                ("studio", up(&[])),
                ("air", up(&[])),
                ("cloud", up(&["key.openai"])),
            ],
            expected: Err(NoRunner::NoneAvailable {
                tried: tried(&[
                    ("studio", Missing("key.openai".into())),
                    ("air", Missing("key.openai".into())),
                    ("cloud", NotAllowed),
                ]),
                waits: false,
            }),
        },
        Row {
            name: "the thing has no runner",
            edits: vec![],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Err(NoRunner::Unassigned),
        },
        Row {
            name: "the asker was removed",
            edits: vec![remove("iphone")],
            asker: "iphone",
            needs: &[],
            live: all_up(),
            expected: Err(NoRunner::AskerRemoved),
        },
        Row {
            name: "the asker never joined",
            edits: vec![],
            asker: "stranger",
            needs: &[],
            live: all_up(),
            expected: Err(NoRunner::AskerUnknown),
        },
    ];
    for row in rows {
        let (mut h, mut hlc) = base();
        for (writer, key, value) in row.edits {
            let key = Kit::new("root").mine(writer, key);
            h.write_as(&signer(writer), &mut hlc, 2000, key, ids(value))
                .unwrap();
        }
        let thing = if row.name == "the thing has no runner" {
            Thing::new("applet", "lists").unwrap()
        } else {
            work()
        };
        let needs: BTreeSet<String> = row.needs.iter().map(|n| (*n).to_owned()).collect();
        let asker = id(row.asker);
        let got = choose(
            &h,
            Ask {
                thing: &thing,
                asker: &asker,
                needs: &needs,
            },
            &live(&row.live),
        );
        let expected = row.expected.map(|(device, passed)| Chosen {
            device: id(device),
            runner: h.assignment_for(&thing, &asker).unwrap().runner,
            passed: tried(&passed),
        });
        assert_eq!(got, expected, "{}", row.name);
    }
}

#[test]
fn a_fallback_is_named_as_one() {
    let (h, _) = base();
    let asker = id("iphone");
    let needs = BTreeSet::new();
    let ask = Ask {
        thing: &work(),
        asker: &asker,
        needs: &needs,
    };
    let on_runner = choose(&h, ask, &live(&[("studio", up(&[]))])).unwrap();
    assert!(!on_runner.is_fallback());
    let elsewhere = choose(&h, ask, &live(&[("studio", Live::Down), ("air", up(&[]))])).unwrap();
    assert!(elsewhere.is_fallback());
}

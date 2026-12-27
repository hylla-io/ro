//! Agent work by room: the computer that runs each room's agent work, where
//! it goes when that computer is off, the person's usual order, and which
//! computers may start agent work on this one. The room editor and
//! Settings › Your devices read and change it here; the rules live in
//! `ro_sync::household::agent_work`, and every change is a household record
//! the other computers take at their next exchange.
//!
//! Every target runs it, as the household does. Nothing here runs work: what
//! this computer does for others, and what it asks of the first computer, is in
//! `sync_runs`.

use super::*;
use ro_sync::household::agent_work::{self, EditError, Overview, WorkNow};
use ro_sync::household::hushall::{DeviceId, Fallback, Live, Unavailable};
use ro_sync::household::{self, key_sets};
use sync_household::ShownName;

/// How a computer stands, in the words its row says.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AgentComputerState {
    ThisComputer,
    /// Heard from in the last few minutes.
    Awake,
    /// Not heard from lately: asleep, off or away.
    Off,
    /// Never heard from by this computer: known through another.
    NotHeard,
}

/// One of the household's computers, as agent work lists it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AgentComputer {
    pub(crate) id: String,
    /// The name it shows; None for one that has not said yet.
    pub(crate) name: Option<ShownName>,
    /// "mac", "windows" or "linux", when it said.
    pub(crate) kind: Option<String>,
    pub(crate) state: AgentComputerState,
    /// This computer lets it start agent work here. False for this computer.
    pub(crate) allowed: bool,
    /// It is the group's first computer, the one work can be sent to.
    pub(crate) first: bool,
}

/// What Settings shows of agent work.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AgentWorkStatus {
    /// The household's computers in the person's usual order. With fewer
    /// than two, nothing about agent work shows.
    pub(crate) computers: Vec<AgentComputer>,
    /// The last change was not kept.
    pub(crate) failed: bool,
    /// The last change was refused: this computer keeps as many agent work
    /// choices as it may.
    pub(crate) full: bool,
}

/// Where a room's agent work goes when its computer is off.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AgentFallback {
    /// The usual order.
    Usual,
    /// Nowhere: it waits for its computer.
    None,
    /// These computers, by id, in order.
    Order { order: Vec<String> },
}

/// Why a computer was passed over.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AgentPassedWhy {
    Off,
    NotHeard,
    /// It does not let this computer start agent work on it.
    NotAllowed,
    /// This computer does not send its agent work there.
    NotSent,
    /// It is no longer one of the devices.
    Gone,
    /// It lacks what the work needs.
    Missing,
    /// It has no keys for the room's key set.
    NoKeys,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AgentPassed {
    pub(crate) device: String,
    pub(crate) why: AgentPassedWhy,
}

/// Where a room's agent work goes now, from this computer.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AgentWorkNow {
    /// No computer is named: it runs where it is started.
    Here,
    /// `device` would run it; `passed` were tried first.
    On {
        device: String,
        passed: Vec<AgentPassed>,
    },
    /// No computer can now.
    Nobody {
        tried: Vec<AgentPassed>,
        waits: bool,
    },
    /// The room's key set ended: its work waits for another choice of keys.
    KeysEnded,
}

/// Another computer's choice for a room's agent work: shown, never used
/// here until this computer takes it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AgentSuggestion {
    /// The computer that suggests it, by id.
    pub(crate) by: String,
    /// The computer it names to run the room's work, by id.
    pub(crate) runner: String,
    pub(crate) fallback: AgentFallback,
}

/// Another computer's choice of a key set for a room: shown, never used
/// here until this computer takes it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AgentKeysSuggestion {
    /// The computer that suggests it, by id.
    pub(crate) by: String,
    /// The key set, by id and name; None when no name of it reads.
    pub(crate) set: String,
    pub(crate) name: Option<ShownName>,
}

/// What the room editor shows of a room's agent work.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct RoomAgentWork {
    /// As in [`AgentWorkStatus::computers`]: fewer than two shows nothing.
    pub(crate) computers: Vec<AgentComputer>,
    /// The computer this computer named for the room (or the first
    /// computer did); None: it runs where it is started.
    pub(crate) runner: Option<String>,
    pub(crate) fallback: AgentFallback,
    pub(crate) now: AgentWorkNow,
    /// Another computer's choice for the room, when it differs from this
    /// one's: it changes nothing here until taken.
    pub(crate) suggestion: Option<AgentSuggestion>,
    /// The last change was not kept.
    pub(crate) failed: bool,
    /// The last change was refused: this computer keeps as many agent work
    /// choices as it may.
    pub(crate) full: bool,
    /// The key set the room uses; None: this computer's keys, unless
    /// `keys_ended` says otherwise.
    pub(crate) key_set: Option<String>,
    /// The key set the room chose ended, and why: the room uses no keys until
    /// its person chooses again. Shown also on a computer that is alone now.
    pub(crate) keys_ended: Option<sync_key_sets::RoomKeysEnded>,
    /// Another computer's key set for the room, when it differs from this
    /// one's: it changes nothing here until taken.
    pub(crate) keys_suggestion: Option<AgentKeysSuggestion>,
    /// The key sets a room may use, with where their keys are.
    pub(crate) key_sets: Vec<sync_key_sets::RoomKeySet>,
    /// The last key set choice was refused: this computer already names a key
    /// set for this many rooms, as many as it may.
    #[specta(type = Option<f64>)]
    pub(crate) rooms_full: Option<usize>,
}

impl RoomAgentWork {
    fn none() -> Self {
        Self {
            computers: Vec::new(),
            runner: None,
            fallback: AgentFallback::Usual,
            now: AgentWorkNow::Here,
            suggestion: None,
            failed: false,
            full: false,
            key_set: None,
            keys_ended: None,
            keys_suggestion: None,
            key_sets: Vec::new(),
            rooms_full: None,
        }
    }
}

pub(crate) fn computers_of(overview: &Overview) -> Vec<AgentComputer> {
    overview
        .computers
        .iter()
        .map(|computer| AgentComputer {
            id: computer.id.to_string(),
            name: computer.name.clone().map(|name| {
                ShownName::new(
                    name,
                    computer.this
                        || household::vouched(&overview.household, &overview.own, &computer.id),
                )
            }),
            kind: computer.kind.clone(),
            state: if computer.this {
                AgentComputerState::ThisComputer
            } else {
                match overview.live.get(&computer.id) {
                    Some(Live::Up(_)) => AgentComputerState::Awake,
                    Some(Live::Down) => AgentComputerState::Off,
                    None => AgentComputerState::NotHeard,
                }
            },
            allowed: overview.allowed.contains(&computer.id),
            first: overview.household.is_first(&computer.id),
        })
        .collect()
}

fn passed_of(passed: &[(DeviceId, Unavailable)]) -> Vec<AgentPassed> {
    passed
        .iter()
        .map(|(device, why)| AgentPassed {
            device: device.to_string(),
            why: match why {
                Unavailable::Down => AgentPassedWhy::Off,
                Unavailable::NotHeard => AgentPassedWhy::NotHeard,
                Unavailable::NotAllowed => AgentPassedWhy::NotAllowed,
                Unavailable::NotSent => AgentPassedWhy::NotSent,
                Unavailable::Unknown | Unavailable::Removed => AgentPassedWhy::Gone,
                Unavailable::Missing(need) => {
                    if key_sets::set_of_need(need).is_some() {
                        AgentPassedWhy::NoKeys
                    } else {
                        AgentPassedWhy::Missing
                    }
                }
            },
        })
        .collect()
}

/// The room editor's view of room `space`.
fn room_of(overview: &Overview, space: &str) -> RoomAgentWork {
    let (assignment, now) = overview.room(space);
    let (key_set, key_sets) = sync_key_sets::room_keys(
        &overview.household,
        &overview.own,
        &overview.computers,
        space,
    );
    let fallback = fallback_of(assignment.as_ref().map(|a| &a.fallback));
    let suggestion = overview.suggestion(space).map(|s| AgentSuggestion {
        by: s.by.to_string(),
        runner: s.assignment.runner.to_string(),
        fallback: fallback_of(Some(&s.assignment.fallback)),
    });
    let keys_suggestion = key_sets::room_suggestion(&overview.household, space, &overview.own)
        .filter(|(by, _)| overview.computer(by).is_some())
        .map(|(by, set)| AgentKeysSuggestion {
            by: by.to_string(),
            name: sync_key_sets::set_name(&set, &overview.own),
            set: set.id,
        });
    RoomAgentWork {
        computers: computers_of(overview),
        runner: assignment.map(|a| a.runner.to_string()),
        fallback,
        now: match now {
            WorkNow::Here => AgentWorkNow::Here,
            WorkNow::On { device, passed } => AgentWorkNow::On {
                device: device.to_string(),
                passed: passed_of(&passed),
            },
            WorkNow::Nobody { tried, waits } => AgentWorkNow::Nobody {
                tried: passed_of(&tried),
                waits,
            },
            WorkNow::KeysEnded => AgentWorkNow::KeysEnded,
        },
        suggestion,
        failed: false,
        full: false,
        key_set,
        keys_ended: sync_key_sets::room_keys_ended(&overview.household, &overview.own, space),
        keys_suggestion,
        key_sets,
        rooms_full: None,
    }
}

fn fallback_of(fallback: Option<&Fallback>) -> AgentFallback {
    match fallback {
        None | Some(Fallback::Usual) => AgentFallback::Usual,
        Some(Fallback::None) => AgentFallback::None,
        Some(Fallback::Order(order)) => AgentFallback::Order {
            order: order.iter().map(ToString::to_string).collect(),
        },
    }
}

pub(crate) fn overview_now(sidecar: &ro_sync::sidecar::Sidecar) -> Option<Overview> {
    agent_work::overview(
        sidecar,
        &sync_household::me(sidecar),
        ro_sync::auth::now_unix(),
    )
    .ok()
}

/// How the last change went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Changed {
    Kept,
    Failed,
    /// Refused at this computer's bound.
    Full,
}

fn status_now(changed: Changed) -> AgentWorkStatus {
    let computers = sync_settings::sidecar()
        .and_then(|sidecar| overview_now(&sidecar))
        .map(|overview| computers_of(&overview))
        .unwrap_or_default();
    AgentWorkStatus {
        computers,
        failed: changed == Changed::Failed,
        full: changed == Changed::Full,
    }
}

fn room_now(space: &str, changed: Changed) -> RoomAgentWork {
    let room = sync_settings::sidecar()
        .and_then(|sidecar| overview_now(&sidecar))
        .map(|overview| room_of(&overview, space))
        .unwrap_or_else(RoomAgentWork::none);
    RoomAgentWork {
        failed: changed == Changed::Failed,
        full: changed == Changed::Full,
        ..room
    }
}

/// Runs an edit on the sidecar, then has the household exchange at once.
fn change(
    edit: impl FnOnce(&ro_sync::sidecar::Sidecar, &ro_sync::household::Me) -> Result<(), EditError>,
) -> Changed {
    let Some(sidecar) = sync_settings::sidecar() else {
        return Changed::Failed;
    };
    match edit(&sidecar, &sync_household::me(&sidecar)) {
        Ok(()) => {
            sync_household::nudge();
            Changed::Kept
        }
        Err(EditError::Full) => Changed::Full,
        Err(_) => Changed::Failed,
    }
}

fn fallback_from(fallback: AgentFallback) -> Option<Fallback> {
    Some(match fallback {
        AgentFallback::Usual => Fallback::Usual,
        AgentFallback::None => Fallback::None,
        AgentFallback::Order { order } => Fallback::Order(
            order
                .into_iter()
                .map(DeviceId::new)
                .collect::<Result<_, _>>()
                .ok()?,
        ),
    })
}

/// Settings: the household's computers for agent work.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_work_status(caller: WebviewWindow) -> AgentWorkStatus {
    if !authorize(&caller, CallerPolicy::Main, "agent_work_status") {
        return AgentWorkStatus::default();
    }
    tauri::async_runtime::spawn_blocking(|| status_now(Changed::Kept))
        .await
        .unwrap_or_default()
}

/// Keeps the person's usual order of computers, every computer once.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_work_set_usual(
    caller: WebviewWindow,
    order: Vec<String>,
) -> AgentWorkStatus {
    if !authorize(&caller, CallerPolicy::Main, "agent_work_set_usual") {
        return AgentWorkStatus::default();
    }
    tauri::async_runtime::spawn_blocking(move || {
        status_now(change(|sidecar, me| {
            agent_work::set_usual(sidecar, me, &order, &hushall_clock())
        }))
    })
    .await
    .unwrap_or_default()
}

/// Lets another computer start agent work on this one, or stops it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_work_set_allowed(
    caller: WebviewWindow,
    device: String,
    allowed: bool,
) -> AgentWorkStatus {
    if !authorize(&caller, CallerPolicy::Main, "agent_work_set_allowed") {
        return AgentWorkStatus::default();
    }
    tauri::async_runtime::spawn_blocking(move || {
        status_now(change(|sidecar, me| {
            agent_work::set_allowed(sidecar, me, &device, allowed, &hushall_clock())
        }))
    })
    .await
    .unwrap_or_default()
}

/// The room editor: room `space`'s agent work.
#[tauri::command]
#[specta::specta]
pub(crate) async fn room_agent_work(caller: WebviewWindow, space: String) -> RoomAgentWork {
    if !authorize(&caller, CallerPolicy::Main, "room_agent_work") {
        return RoomAgentWork::none();
    }
    tauri::async_runtime::spawn_blocking(move || room_now(&space, Changed::Kept))
        .await
        .unwrap_or_else(|_| RoomAgentWork::none())
}

/// Names the computer that runs room `space`'s agent work, and where it
/// goes when that computer is off.
#[tauri::command]
#[specta::specta]
pub(crate) async fn room_agent_work_set(
    caller: WebviewWindow,
    space: String,
    runner: String,
    fallback: AgentFallback,
) -> RoomAgentWork {
    if !authorize(&caller, CallerPolicy::Main, "room_agent_work_set") {
        return RoomAgentWork::none();
    }
    tauri::async_runtime::spawn_blocking(move || {
        let changed = match fallback_from(fallback) {
            Some(fallback) => change(|sidecar, me| {
                agent_work::set_room(sidecar, me, &space, &runner, fallback, &hushall_clock())
            }),
            None => Changed::Failed,
        };
        room_now(&space, changed)
    })
    .await
    .unwrap_or_else(|_| RoomAgentWork::none())
}

/// Names the key set room `space` uses; None: this computer's keys.
#[tauri::command]
#[specta::specta]
pub(crate) async fn room_key_set_set(
    caller: WebviewWindow,
    space: String,
    set: Option<String>,
) -> RoomAgentWork {
    if !authorize(&caller, CallerPolicy::Main, "room_key_set_set") {
        return RoomAgentWork::none();
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut rooms_full = None;
        let changed = change(|sidecar, me| {
            sync_key_sets::set_room_keys(sidecar, me, &space, set.as_deref()).map_err(|full| {
                rooms_full = full;
                EditError::Refused
            })
        });
        RoomAgentWork {
            rooms_full,
            ..room_now(&space, changed)
        }
    })
    .await
    .unwrap_or_else(|_| RoomAgentWork::none())
}

fn hushall_clock() -> ro_sync::household::hushall::SystemClock {
    ro_sync::household::hushall::SystemClock::new()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ro_sync::household::agent_work::{room_work, Heard};
    use ro_sync::household::hushall::{
        DeviceField, Hlc, Household, Key, RecordKey, Root, Signer, Trust,
    };
    use ro_sync::household::Me;
    use serde_json::{json, Value};

    /// The signer of `name`, its key made from its name (tests only).
    fn signer(name: &str) -> Signer {
        let mut seed = [9u8; 32];
        for (n, byte) in name.bytes().enumerate() {
            seed[n % 32] ^= byte;
        }
        Signer::of(RecordKey::from_seed(&seed).unwrap())
    }

    /// The id of `name`: its key.
    pub(crate) fn id(name: &str) -> DeviceId {
        signer(name).id().clone()
    }

    fn s(name: &str) -> String {
        id(name).to_string()
    }

    /// The name an id stands for here.
    fn name_of(text: &str) -> &'static str {
        ["mac", "air", "mini"]
            .into_iter()
            .find(|name| s(name) == text)
            .unwrap_or("?")
    }

    pub(crate) fn put(household: &mut Household, hlc: &mut Hlc, by: &str, key: Key, value: Value) {
        household.write_as(&signer(by), hlc, 5, key, value).unwrap();
    }

    /// my-mac (this one), my-air and my-mini; my-air lets this one start work.
    pub(crate) fn household(room: Option<(&str, Value)>) -> Household {
        // my-mac is the household's first device and admits the others.
        let mut household = Household::trusting(Trust {
            label: ro_sync::auth::SCHEME.record_label,
            root: Some(Root::found(
                signer("mac").id().clone(),
                signer("code").public(),
            )),
            signer: None,
            families: ro_sync::household::key_sets::FAMILIES,
            guarded: ro_sync::household::GUARDED,
            heavy: ro_sync::household::HEAVY,
        });
        let mut hlc = Hlc::default();
        for (who, name) in [("mac", "my-mac"), ("air", "my-air"), ("mini", "my-mini")] {
            put(
                &mut household,
                &mut hlc,
                "mac",
                Key::Device(id(who), DeviceField::Joined),
                json!({ "kind": "mac" }),
            );
            put(
                &mut household,
                &mut hlc,
                who,
                Key::Device(id(who), DeviceField::Name),
                json!(name),
            );
        }
        put(
            &mut household,
            &mut hlc,
            "air",
            Key::Grant {
                by: id("air"),
                to: id("mac"),
            },
            json!(true),
        );
        put(
            &mut household,
            &mut hlc,
            "mac",
            Key::Grant {
                by: id("mac"),
                to: id("mini"),
            },
            json!(true),
        );
        if let Some((runner, fallback)) = room {
            let thing = room_work("work").unwrap();
            put(
                &mut household,
                &mut hlc,
                "mac",
                Key::Runner(thing.clone()),
                json!(s(runner)),
            );
            put(
                &mut household,
                &mut hlc,
                "mac",
                Key::Fallback(thing),
                fallback,
            );
        }
        household
    }

    fn overview(household: Household) -> Overview {
        let me = Me {
            name: "my-mac".into(),
            kind: "mac".into(),
            listen: None,
        };
        let heard = [Heard {
            id: id("air"),
            last: Some(900),
            answered: true,
        }];
        Overview::from_parts(household, id("mac"), &me, &heard, 1_000)
    }

    #[test]
    fn each_computer_reads_its_state_and_whether_it_may_start_work_here() {
        let computers = computers_of(&overview(household(None)));
        let rows: Vec<_> = computers
            .iter()
            .map(|c| {
                let name = c
                    .name
                    .as_ref()
                    .map(|name| (name.raw.as_str(), name.vouched));
                assert_eq!(c.first, name_of(&c.id) == "mac");
                (name_of(&c.id), name, c.state, c.allowed)
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "mac",
                    Some(("my-mac", true)),
                    AgentComputerState::ThisComputer,
                    false
                ),
                (
                    "air",
                    Some(("my-air", false)),
                    AgentComputerState::Awake,
                    false
                ),
                (
                    "mini",
                    Some(("my-mini", false)),
                    AgentComputerState::NotHeard,
                    true
                ),
            ]
        );
    }

    #[test]
    fn a_room_reads_its_computer_fallback_and_where_its_work_goes_now() {
        let cases = [
            (None, None, AgentFallback::Usual, AgentWorkNow::Here),
            (
                Some(("air", json!("none"))),
                Some("air"),
                AgentFallback::None,
                AgentWorkNow::On {
                    device: s("air"),
                    passed: vec![],
                },
            ),
            (
                Some(("mini", json!({ "order": [s("air")] }))),
                Some("mini"),
                AgentFallback::Order {
                    order: vec![s("air")],
                },
                AgentWorkNow::On {
                    device: s("air"),
                    passed: vec![AgentPassed {
                        device: s("mini"),
                        why: AgentPassedWhy::NotAllowed,
                    }],
                },
            ),
            (
                Some(("mini", json!("none"))),
                Some("mini"),
                AgentFallback::None,
                AgentWorkNow::Nobody {
                    tried: vec![AgentPassed {
                        device: s("mini"),
                        why: AgentPassedWhy::NotAllowed,
                    }],
                    waits: true,
                },
            ),
        ];
        for (room, runner, fallback, now) in cases {
            let read = room_of(&overview(household(room.clone())), "work");
            assert_eq!(read.runner.as_deref().map(name_of), runner, "{room:?}");
            assert_eq!(read.fallback, fallback, "{room:?}");
            assert_eq!(read.now, now, "{room:?}");
            assert_eq!(read.computers.len(), 3);
        }
    }

    /// Another computer's choice for a room is a suggestion: shown, never
    /// used here.
    #[test]
    fn another_computers_choice_is_a_suggestion() {
        let mut household = household(None);
        let mut hlc = Hlc::default();
        let thing = room_work("work").unwrap();
        put(
            &mut household,
            &mut hlc,
            "air",
            Key::Runner(thing).own(&id("air")),
            json!(s("mini")),
        );
        let read = room_of(&overview(household.clone()), "work");
        assert_eq!(read.runner, None);
        assert_eq!(read.now, AgentWorkNow::Here);
        assert_eq!(
            read.suggestion,
            Some(AgentSuggestion {
                by: s("air"),
                runner: s("mini"),
                fallback: AgentFallback::Usual,
            })
        );
    }

    /// A key set another computer chose for a room is a suggestion too.
    #[test]
    fn another_computers_key_set_for_a_room_is_a_suggestion() {
        let mut household = household(None);
        let mut hlc = Hlc::default();
        let set = format!("{}{}", id("air"), "a".repeat(20));
        for (key, value) in [
            (format!("keyset/{set}/name"), json!("Work keys")),
            (format!("keys/{}/room.agent/work", id("air")), json!(set)),
        ] {
            put(&mut household, &mut hlc, "air", Key::Other(key), value);
        }
        let read = room_of(&overview(household.clone()), "work");
        assert_eq!(read.key_set, None, "it changes nothing here");
        assert_eq!(
            read.keys_suggestion,
            Some(AgentKeysSuggestion {
                by: s("air"),
                set: set.clone(),
                name: Some(ShownName::claimed("Work keys")),
            })
        );
        put(
            &mut household,
            &mut hlc,
            "mac",
            Key::Other("keys/room.agent/work".into()),
            json!(set),
        );
        let read = room_of(&overview(household), "work");
        assert_eq!((read.key_set, read.keys_suggestion), (Some(set), None));
    }

    /// The editor is told that the room's key set ended, and why; it never
    /// reads as "this computer's keys".
    #[test]
    fn a_room_whose_key_set_ended_says_so() {
        use sync_key_sets::RoomKeysEnded;
        let mut household = household(None);
        let mut hlc = Hlc::default();
        let set = format!("{}{}", id("air"), "a".repeat(20));
        let lost = format!("{}{}", id("air"), "b".repeat(20));
        let room_key = || Key::Other("keys/room.agent/work".into());
        let name = Key::Other(format!("keyset/{set}/name"));
        put(&mut household, &mut hlc, "air", name, json!("Work keys"));
        put(&mut household, &mut hlc, "mac", room_key(), json!(set));
        let read = |household: &Household| room_of(&overview(household.clone()), "work");
        assert_eq!(read(&household).keys_ended, None);
        let removed = Key::Other(format!("keyset/{set}/removed"));
        put(&mut household, &mut hlc, "air", removed, json!(true));
        let room = read(&household);
        assert_eq!(room.keys_ended, Some(RoomKeysEnded::Removed));
        assert_eq!((room.key_set, room.now), (None, AgentWorkNow::KeysEnded));
        put(&mut household, &mut hlc, "mac", room_key(), json!(lost));
        assert_eq!(read(&household).keys_ended, Some(RoomKeysEnded::Lost));
        let out = Key::Device(id("air"), DeviceField::Removed);
        put(&mut household, &mut hlc, "mac", out, json!(true));
        assert_eq!(read(&household).keys_ended, Some(RoomKeysEnded::WithMaker));
        put(&mut household, &mut hlc, "mac", room_key(), json!(""));
        let room = read(&household);
        assert_eq!((room.keys_ended, room.now), (None, AgentWorkNow::Here));
    }

    #[test]
    fn a_computer_without_the_rooms_keys_is_passed_over_for_that_reason() {
        let passed = passed_of(&[
            (id("air"), Unavailable::Missing("keys:s1".into())),
            (id("mini"), Unavailable::Missing("gpu".into())),
        ]);
        let whys: Vec<_> = passed.iter().map(|each| each.why).collect();
        assert_eq!(whys, [AgentPassedWhy::NoKeys, AgentPassedWhy::Missing]);
        let room = room_of(&overview(household(None)), "work");
        assert_eq!((room.key_set, room.key_sets.len()), (None, 0));
    }

    #[test]
    fn a_fallback_from_the_editor_names_computers_by_id() {
        assert_eq!(fallback_from(AgentFallback::Usual), Some(Fallback::Usual));
        assert_eq!(fallback_from(AgentFallback::None), Some(Fallback::None));
        assert_eq!(
            fallback_from(AgentFallback::Order {
                order: vec![s("air")]
            }),
            Some(Fallback::Order(vec![id("air")]))
        );
        assert_eq!(
            fallback_from(AgentFallback::Order {
                order: vec!["not an id".into()]
            }),
            None
        );
    }

    #[test]
    fn without_sync_state_nothing_about_agent_work_shows() {
        // Tests never start sync, so no data folder is set.
        assert!(status_now(Changed::Kept).computers.is_empty());
        assert_eq!(room_now("work", Changed::Kept), RoomAgentWork::none());
        assert_eq!(change(|_, _| Ok(())), Changed::Failed);
    }
}

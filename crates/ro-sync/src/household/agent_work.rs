//! Room agent work: which computer runs a room's agent work, and where it
//! goes when that computer is off. Every edit here is a household record
//! ([`Key::Runner`], [`Key::Fallback`], [`Key::Usual`], [`Key::Grant`]), so it
//! reaches the other computers with the next exchange; the rooms themselves
//! do not change.
//!
//! [`Overview::room`] answers "who runs agent work for this room now, and
//! why not the others" as plain data, from hushåll's [`choose`] over what this
//! computer has heard of each computer. A request a person sends to the first
//! computer runs there, carried by [`super::runs`]; all other agent work runs
//! on the computer it starts on, and the person is told so where it matters. A
//! computer that takes others' work says so by the ability [`RUNS`], which
//! [`run_needs`] asks for.
//!
//! Where this computer's work goes is its own say: only a choice this
//! computer made, or the first computer made, counts for it. Another
//! computer's choice for a room is shown as a suggestion, and used only
//! once this computer's person takes it. Work goes to another computer only
//! when that one lets this one start work there and this computer's own
//! choice for the room, the one that counts now, names it. There is no word
//! that sends work in general: when the first computer's choice counts, this
//! computer's person takes it first ([`Overview::suggestion`]).
//!
//! The computer that takes work checks its own grant from its own copy, never
//! the asker's word, and caps what one asker may spend of its keys
//! ([`super::runs::Runs`]).

use std::collections::{BTreeMap, BTreeSet};

use hushall::{
    choose, Ask, Assignment, Clock, Corrected, DeviceField, DeviceId, Fallback, Household, Key,
    Live, Liveness, Member, NoRunner, Store, Thing, Unavailable,
};
use serde_json::{json, Value};

use super::key_sets::{self, RoomKeys};
use super::{correction_ms, id, tend, HouseholdError, Me, Reach};
use crate::identity::DeviceKind;
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::RoomRunsOn;

/// The kind of the thing "a room's agent work"; its id is the room's id.
pub const ROOM_WORK: &str = "room.agent";
/// The ability a computer names while it takes agent work of the group's other
/// devices ([`super::runs`]), by the first form of its messages.
pub const RUNS: &str = "runs-1";
/// A computer heard from this recently reads as awake.
pub const AWAKE_SECS: i64 = 3 * 60;
/// Computers a fallback order names at most.
pub const MAX_ORDER: usize = crate::sidecar::MAX_DEVICES;

/// The thing whose runner does room `space`'s agent work; None for an id
/// no thing can carry.
pub fn room_work(space: &str) -> Option<Thing> {
    Thing::new(ROOM_WORK, space).ok()
}

/// Whether a kind word names a computer (a Mac, Windows or Linux), not a
/// phone or tablet.
pub fn is_computer(kind: Option<&str>) -> bool {
    kind.and_then(DeviceKind::parse)
        .is_some_and(|kind| !kind.is_handheld())
}

/// One computer as agent work sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computer {
    pub id: DeviceId,
    /// The name it shows; None for one that has not said yet.
    pub name: Option<String>,
    /// Its kind word ("mac", "windows", "linux").
    pub kind: Option<String>,
    /// It is this computer.
    pub this: bool,
}

/// The household's computers, this one included, in the person's usual
/// order: the ones that order names first, then the rest, this computer
/// first and the others by name.
pub fn computers(household: &Household, own: &DeviceId, me: &Me) -> Vec<Computer> {
    let mut all: Vec<Computer> = household
        .devices()
        .into_iter()
        .filter(|device| device.id != *own && is_computer(device.shown_kind()))
        .map(|device| Computer {
            name: device.shown_name().map(str::to_owned),
            kind: kind_word(device.shown_kind()),
            id: device.id,
            this: false,
        })
        .collect();
    all.push(Computer {
        id: own.clone(),
        name: Some(me.name.clone()).filter(|name| crate::identity::readable_name(name)),
        kind: kind_word(Some(&me.kind)),
        this: true,
    });
    all.sort_by(|a, b| (!a.this, &a.name, &a.id).cmp(&(!b.this, &b.name, &b.id)));
    let usual = household.usual(own);
    let place = |computer: &Computer| usual.iter().position(|id| *id == computer.id);
    // Stable: the ones the order names by their place, the rest after.
    all.sort_by_key(|computer| place(computer).unwrap_or(usize::MAX));
    all
}

fn kind_word(kind: Option<&str>) -> Option<String> {
    kind.and_then(DeviceKind::parse)
        .map(|kind| kind.as_str().to_owned())
}

/// What this computer heard from another one lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub id: DeviceId,
    /// When it last went through, in Unix seconds; None: never yet.
    pub last: Option<i64>,
    /// The last try went through.
    pub answered: bool,
}

/// What this computer knows of each computer now: itself is up; another is
/// up when it was heard from in the last [`AWAKE_SECS`], down when heard
/// from before or when its last try failed, and not heard from when this
/// computer never heard from it (it is known only through another).
pub fn liveness(own: &DeviceId, heard: &[Heard], now: i64) -> BTreeMap<DeviceId, Live> {
    let mut live = BTreeMap::new();
    for each in heard {
        let state = match each.last {
            None => continue,
            Some(at) if each.answered && now - at < AWAKE_SECS => Live::Up(BTreeSet::new()),
            Some(_) => Live::Down,
        };
        // Heard twice (a computer this one joined that also joined this
        // one): up wins.
        let kept = live.entry(each.id.clone()).or_insert(Live::Down);
        if state != Live::Down {
            *kept = state;
        }
    }
    live.insert(own.clone(), Live::Up(BTreeSet::new()));
    live
}

/// What the sidecar says this computer heard from each computer: the ones
/// it joined by their last exchange, the ones linked here by their last call.
fn heard(sidecar: &Sidecar) -> Result<Vec<Heard>, SidecarError> {
    let mut heard: Vec<Heard> = sidecar
        .kept_links()?
        .iter()
        .filter_map(|kept: &KeptLink| {
            Some(Heard {
                id: DeviceId::new(kept.member.as_deref()?).ok()?,
                last: kept.last_ok,
                answered: Reach::parse(&kept.state) == Reach::Ok,
            })
        })
        .collect();
    let members = sidecar.household_members()?;
    for device in sidecar.devices()? {
        let Some(member) = members.get(&device.id) else {
            continue;
        };
        if let (true, Ok(id)) = (device.linked(), DeviceId::new(member.as_str())) {
            heard.push(Heard {
                id,
                last: device.last_seen,
                answered: true,
            });
        }
    }
    Ok(heard)
}

/// Where a room's agent work goes now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkNow {
    /// No computer is named for the room (or this computer is not in the
    /// household yet): it runs on the computer it is started on.
    Here,
    /// `device` runs it; `passed` are the computers tried first, in
    /// order, with why each was passed over.
    On {
        device: DeviceId,
        passed: Vec<(DeviceId, Unavailable)>,
    },
    /// No computer can: each one tried, in order, with why. `waits` when
    /// the room uses no other computer.
    Nobody {
        tried: Vec<(DeviceId, Unavailable)>,
        waits: bool,
    },
    /// The key set chosen for the room ended: its work waits, on every
    /// computer, until its person chooses other keys
    /// ([`RoomKeys::Ended`]).
    KeysEnded,
}

/// Who runs `thing` for `asker` now, and why not the others, when the
/// work needs nothing of a computer.
pub fn work_now(
    household: &Household,
    thing: &Thing,
    asker: &DeviceId,
    live: &dyn Liveness,
) -> WorkNow {
    work_now_needing(household, thing, asker, &BTreeSet::new(), live)
}

/// [`work_now`] for work that needs `needs` of a computer, such as the keys
/// of the room's key set ([`key_sets::needs`]).
pub fn work_now_needing(
    household: &Household,
    thing: &Thing,
    asker: &DeviceId,
    needs: &BTreeSet<String>,
    live: &dyn Liveness,
) -> WorkNow {
    let ask = Ask {
        thing,
        asker,
        needs,
    };
    match choose(household, ask, live) {
        Ok(chosen) => WorkNow::On {
            device: chosen.device,
            passed: chosen.passed,
        },
        Err(NoRunner::NoneAvailable { tried, waits }) => WorkNow::Nobody { tried, waits },
        Err(NoRunner::Unassigned | NoRunner::AskerUnknown | NoRunner::AskerRemoved) => {
            WorkNow::Here
        }
    }
}

/// Everything agent work shows, read once from the sidecar.
#[derive(Clone, Debug)]
pub struct Overview {
    pub own: DeviceId,
    pub household: Household,
    /// The household's computers, this one first unless the usual order
    /// says otherwise; with one, nothing about agent work shows.
    pub computers: Vec<Computer>,
    pub live: BTreeMap<DeviceId, Live>,
    /// The computers this one lets start agent work on it.
    pub allowed: BTreeSet<DeviceId>,
}

impl Overview {
    /// The overview from what this computer holds and heard.
    pub fn from_parts(
        household: Household,
        own: DeviceId,
        me: &Me,
        heard: &[Heard],
        now: i64,
    ) -> Self {
        let computers = computers(&household, &own, me);
        let allowed = computers
            .iter()
            .filter(|computer| !computer.this && household.granted(&own, &computer.id))
            .map(|computer| computer.id.clone())
            .collect();
        let mut live = liveness(&own, heard, now);
        // What each computer that is up can do: the key sets it holds.
        for (device, state) in &mut live {
            if let Live::Up(has) = state {
                *has = key_sets::abilities(&household, device);
            }
        }
        Self {
            live,
            own,
            household,
            computers,
            allowed,
        }
    }

    /// Room `space`'s assignment for this computer's own work and where
    /// that work goes now.
    pub fn room(&self, space: &str) -> (Option<Assignment>, WorkNow) {
        let Some(thing) = room_work(space) else {
            return (None, WorkNow::Here);
        };
        let assignment = self.household.assignment_for(&thing, &self.own);
        // Also for a room no computer is named for, which needs nothing of
        // the computer it is started on.
        if let RoomKeys::Ended { .. } = key_sets::room_keys(&self.household, space, &self.own) {
            return (assignment, WorkNow::KeysEnded);
        }
        let needs = key_sets::needs(&self.household, space, &self.own);
        let now = work_now_needing(&self.household, &thing, &self.own, &needs, &self.live);
        (assignment, now)
    }

    /// What another computer chose for room `space`'s work, for this
    /// computer's person to take: the first computer's choice while it counts
    /// here and names a computer this one did not name itself (its work goes
    /// there only once taken); else the newest other computer's choice that
    /// differs from what counts here.
    pub fn suggestion(&self, space: &str) -> Option<hushall::Suggestion> {
        let thing = room_work(space)?;
        let counts = self.household.assignment_for(&thing, &self.own);
        if let Some(assignment) = counts.clone().filter(|a| self.asks_first(&thing, a)) {
            let by = self.household.first()?.clone();
            return Some(hushall::Suggestion { by, assignment });
        }
        self.household
            .suggestions(&thing, &self.own)
            .into_iter()
            .filter(|each| self.computer(&each.by).is_some())
            .find(|each| {
                counts.as_ref().is_none_or(|own| {
                    own.runner != each.assignment.runner || own.fallback != each.assignment.fallback
                })
            })
    }

    /// Whether `assignment`, the one that counts here for `thing`, names a
    /// computer this one's own choice does not send that work to.
    fn asks_first(&self, thing: &Thing, assignment: &Assignment) -> bool {
        let order = match &assignment.fallback {
            Fallback::None => Vec::new(),
            Fallback::Usual => self.household.usual(&self.own),
            Fallback::Order(order) => order.clone(),
        };
        std::iter::once(&assignment.runner)
            .chain(&order)
            .filter(|id| self.computer(id).is_some())
            .any(|id| !self.household.sends_for(thing, &self.own, id))
    }

    /// The computer `id` names, when it is one of the household's.
    pub fn computer(&self, id: &DeviceId) -> Option<&Computer> {
        self.computers.iter().find(|computer| computer.id == *id)
    }
}

/// The overview as the sidecar holds it now.
pub fn overview(sidecar: &Sidecar, me: &Me, now: i64) -> Result<Overview, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    Ok(Overview::from_parts(
        Household::load(sidecar)?,
        own,
        me,
        &heard(sidecar)?,
        now,
    ))
}

/// Why an agent work edit was not kept.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    Household(#[from] HouseholdError),
    /// There is no other computer: nothing to choose.
    #[error("this is the only computer")]
    Alone,
    /// The id names no computer of the household, or names this one where
    /// another is meant.
    #[error("not one of your other computers")]
    NotAComputer,
    /// The room id cannot name a thing.
    #[error("no such room")]
    NotARoom,
    /// The household would not take it.
    #[error("the household refused the edit")]
    Refused,
    /// This computer keeps as many choices as it may: one more would pass
    /// its bound in the household. Nothing it chose before is let go.
    #[error("this computer keeps as many choices as it may")]
    Full,
}

impl From<SidecarError> for EditError {
    fn from(error: SidecarError) -> Self {
        Self::Household(error.into())
    }
}

/// Makes the edits `plan` gives, from the household's computers, as this
/// computer, and keeps them; the others take them at the next exchange.
fn edit(
    sidecar: &Sidecar,
    me: &Me,
    clock: &dyn Clock,
    plan: impl FnOnce(&DeviceId, &[Computer]) -> Result<Vec<(Key, Value)>, EditError>,
) -> Result<(), EditError> {
    edit_with(sidecar, me, clock, |_, own, computers| plan(own, computers))
}

/// [`edit`], with the household as this computer holds it for the plan to
/// read, and the plan's own errors.
pub(super) fn edit_with<E: From<EditError>>(
    sidecar: &Sidecar,
    me: &Me,
    clock: &dyn Clock,
    plan: impl FnOnce(&Household, &DeviceId, &[Computer]) -> Result<Vec<(Key, Value)>, E>,
) -> Result<(), E> {
    edit_alone_too(sidecar, me, clock, |household, own, computers| {
        if computers.len() < 2 {
            return Err(EditError::Alone.into());
        }
        plan(household, own, computers)
    })
}

/// [`edit_with`] that asks the plan also while this is the only computer.
pub(super) fn edit_alone_too<E: From<EditError>>(
    sidecar: &Sidecar,
    me: &Me,
    clock: &dyn Clock,
    plan: impl FnOnce(&Household, &DeviceId, &[Computer]) -> Result<Vec<(Key, Value)>, E>,
) -> Result<(), E> {
    // Not while Start over runs: an edit then would land in the new group.
    let _open = super::share_gate(sidecar).ok_or(EditError::Household(HouseholdError::Busy))?;
    let own = id(&sidecar.member_id().map_err(EditError::from)?).map_err(EditError::from)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar).map_err(EditError::from)?);
    let mut member = Member::new(
        own.clone(),
        Household::load(sidecar).map_err(EditError::from)?,
    );
    let mut made = tend(&mut member, &corrected, me);
    let computers = computers(member.household(), &own, me);
    for (key, value) in plan(member.household(), &own, &computers)? {
        let key = match key {
            // A choice goes under this computer's own name, unless it is the
            // first computer, whose choices count for all.
            Key::Runner(_) | Key::Fallback(_) | Key::Usual => member.household().mine(key, &own),
            key => key,
        };
        made.push(
            member
                .edit(&corrected, key, value)
                .map_err(|refused| match refused {
                    hushall::Refused::Budget => EditError::Full,
                    _ => EditError::Refused,
                })?,
        );
    }
    sidecar.keep(&made).map_err(EditError::from)?;
    Ok(())
}

fn computer_id(computers: &[Computer], text: &str) -> Result<DeviceId, EditError> {
    computers
        .iter()
        .find(|computer| computer.id.as_str() == text)
        .map(|computer| computer.id.clone())
        .ok_or(EditError::NotAComputer)
}

/// Names the computer that runs room `space`'s agent work from this
/// computer, and where it goes when that computer is off. An order names
/// other computers, each once, never the runner. Choosing them here lets
/// this room's work go to each, as long as the choice stands
/// ([`Household::sends_for`]).
pub fn set_room(
    sidecar: &Sidecar,
    me: &Me,
    space: &str,
    runner: &str,
    fallback: Fallback,
    clock: &dyn Clock,
) -> Result<(), EditError> {
    let thing = room_work(space).ok_or(EditError::NotARoom)?;
    edit(sidecar, me, clock, |_, computers| {
        let runner = computer_id(computers, runner)?;
        let fallback = match fallback {
            Fallback::Order(order) => {
                let mut seen = BTreeSet::new();
                let mut kept = Vec::new();
                for each in &order {
                    let each = computer_id(computers, each.as_str())?;
                    if each == runner || !seen.insert(each.clone()) {
                        return Err(EditError::NotAComputer);
                    }
                    kept.push(each);
                }
                if kept.len() > MAX_ORDER {
                    return Err(EditError::NotAComputer);
                }
                Fallback::Order(kept)
            }
            other => other,
        };
        let fallback = serde_json::to_value(fallback).map_err(|_| EditError::Refused)?;
        Ok(vec![
            (Key::Runner(thing.clone()), json!(runner.as_str())),
            (Key::Fallback(thing), fallback),
        ])
    })
}

/// Keeps this computer's usual order of computers. It names each computer
/// of the household once. A room whose own choice here falls back to the
/// usual order may send its work to each of them.
pub fn set_usual(
    sidecar: &Sidecar,
    me: &Me,
    order: &[String],
    clock: &dyn Clock,
) -> Result<(), EditError> {
    edit(sidecar, me, clock, |_, computers| {
        let mut seen = BTreeSet::new();
        for each in order {
            if !seen.insert(computer_id(computers, each)?) {
                return Err(EditError::NotAComputer);
            }
        }
        if seen.len() != computers.len() {
            return Err(EditError::NotAComputer);
        }
        Ok(vec![(Key::Usual, json!(order))])
    })
}

/// What computer `asker`'s agent work for room `space` needs of another computer
/// that shall do it: what it needs anyway ([`key_sets::needs`]), and that it
/// takes others' work ([`RUNS`]). [`Overview::room`] does not ask for that:
/// only the first computer can be asked for now, and Settings would call every
/// other one lacking.
pub fn run_needs(household: &Household, space: &str, asker: &DeviceId) -> BTreeSet<String> {
    let mut needs = key_sets::needs(household, space, asker);
    needs.insert(RUNS.to_owned());
    needs
}

/// Says in this computer's own record whether it takes others' work
/// (`offers`), where the record says otherwise. Its other abilities stay.
/// Nothing is written while it is the only computer.
pub fn publish_runs(
    sidecar: &Sidecar,
    me: &Me,
    offers: bool,
    clock: &dyn Clock,
) -> Result<(), EditError> {
    edit_with(sidecar, me, clock, |household, own, _| {
        let said = household
            .device(own)
            .map(|device| device.abilities)
            .unwrap_or_default();
        if said.contains(RUNS) == offers {
            return Ok(Vec::new());
        }
        let mut next = said;
        if offers {
            next.insert(RUNS.to_owned());
        } else {
            next.remove(RUNS);
        }
        Ok(vec![(
            Key::Device(own.clone(), DeviceField::Abilities),
            json!(next),
        )])
    })
}

/// Lets computer `to` start agent work on this one, or stops it. Only this
/// computer writes its own grants.
pub fn set_allowed(
    sidecar: &Sidecar,
    me: &Me,
    to: &str,
    allowed: bool,
    clock: &dyn Clock,
) -> Result<(), EditError> {
    edit(sidecar, me, clock, |own, computers| {
        let to = computer_id(computers, to)?;
        if to == *own {
            return Err(EditError::NotAComputer);
        }
        Ok(vec![(
            Key::Grant {
                by: own.clone(),
                to,
            },
            json!(allowed),
        )])
    })
}

/// The word a phone reads for a room whose key set ended.
const KEYS_ENDED: &str = "ended";
/// The word for a room whose key set has no name that reads.
const KEYS_UNNAMED: &str = "unnamed";
/// The word for a room whose keys are on a computer with no name that reads.
const HOLDER_UNNAMED: &str = "holder-unnamed";

/// The fallback word a phone reads.
fn fallback_word(fallback: &Fallback) -> &'static str {
    match fallback {
        Fallback::Usual => "usual",
        Fallback::None => "none",
        Fallback::Order(_) => "order",
    }
}

/// What phones show of each room's agent work, in names: only rooms a
/// computer is named for, and nothing while there is one computer.
pub fn runs_on(
    household: &Household,
    own: &DeviceId,
    me: &Me,
    spaces: &[String],
) -> Vec<RoomRunsOn> {
    let computers = computers(household, own, me);
    if computers.len() < 2 {
        return Vec::new();
    }
    let name = |id: &DeviceId| {
        computers
            .iter()
            .find(|computer| computer.id == *id)
            .and_then(|computer| Some((computer.name.clone()?, computer.kind.clone())))
    };
    spaces
        .iter()
        .filter_map(|space| {
            let assignment = household.assignment_for(&room_work(space)?, own)?;
            let (on, kind) = name(&assignment.runner)?;
            let order: Vec<String> = match &assignment.fallback {
                Fallback::Order(order) => order
                    .iter()
                    .filter_map(|id| name(id).map(|(name, _)| name))
                    .collect(),
                Fallback::Usual | Fallback::None => Vec::new(),
            };
            let (set, keys_state) = match key_sets::room_keys(household, space, own) {
                RoomKeys::Own => (None, None),
                RoomKeys::Ended { .. } => (None, Some(KEYS_ENDED)),
                RoomKeys::Set(set) if set.name.is_empty() => (Some(set), Some(KEYS_UNNAMED)),
                RoomKeys::Set(set) => (Some(set), None),
            };
            let keys_on: Vec<String> = set
                .as_ref()
                .map(|set| {
                    key_sets::holders(household, set)
                        .iter()
                        .filter_map(|id| name(id).map(|(name, _)| name))
                        .collect()
                })
                .unwrap_or_default();
            let holders = set
                .as_ref()
                .map(|set| key_sets::holders(household, set).len());
            let keys_state = keys_state.or_else(|| {
                (keys_on.is_empty() && holders.is_some_and(|n| n > 0)).then_some(HOLDER_UNNAMED)
            });
            let mut claimed: BTreeSet<String> = computers
                .iter()
                .filter(|computer| !super::vouched(household, own, &computer.id))
                .filter_map(|computer| computer.name.clone())
                .filter(|name| *name == on || order.contains(name) || keys_on.contains(name))
                .collect();
            claimed.extend(
                set.as_ref()
                    .filter(|set| set.maker != *own && !set.name.is_empty())
                    .map(|set| set.name.clone()),
            );
            Some(RoomRunsOn {
                space: space.clone(),
                on,
                kind,
                fallback: fallback_word(&assignment.fallback).to_owned(),
                order,
                keys: set.map(|set| set.name).filter(|name| !name.is_empty()),
                keys_on,
                keys_state: keys_state.map(str::to_owned),
                claimed: claimed.into_iter().collect(),
            })
        })
        .filter(RoomRunsOn::is_valid)
        .collect()
}

/// [`runs_on`] as the sidecar holds it; empty when anything fails, since a
/// phone's exchange never fails for it.
pub fn runs_on_of(sidecar: &Sidecar, me: &Me, spaces: &[String]) -> Vec<RoomRunsOn> {
    let Ok(household) = Household::load(sidecar) else {
        return Vec::new();
    };
    // A lone computer makes no household id for it.
    let computers_known = household
        .devices()
        .iter()
        .filter(|device| is_computer(device.shown_kind()))
        .count();
    if computers_known < 2 {
        return Vec::new();
    }
    let Ok(own) = sidecar.member_id() else {
        return Vec::new();
    };
    let Ok(own) = DeviceId::new(own) else {
        return Vec::new();
    };
    runs_on(&household, &own, me, spaces)
}

#[cfg(test)]
mod tests;

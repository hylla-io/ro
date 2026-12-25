//! Which computer serves a thing now.
//!
//! [`choose`] is a total function of plain data: the household record, what
//! the asking device knows of each computer right now ([`Liveness`]) and what
//! the work needs. It tries the thing's runner, then its fallback order, and
//! takes the first computer that is a member, lets the asker start work on
//! it, is one the asker lets its work go to, is awake and has what the work
//! needs. Only then are its abilities weighed: what a computer says it can
//! do never makes it chosen on its own. The runner and the order are the
//! asker's own, or the first computer's ([`Household::assignment_for`]).
//! Every computer it passed over comes back with the reason, so the person
//! can be told.

use std::collections::{BTreeMap, BTreeSet};

use crate::{DeviceId, Fallback, Household, Thing};

/// What the asking device knows of one computer right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Live {
    /// It answered, and said it has these abilities now.
    Up(BTreeSet<String>),
    /// It did not answer: asleep, off or out of reach.
    Down,
}

/// What the asker knows of each computer. A computer it has no word on yet
/// counts as not heard from.
pub trait Liveness {
    /// The computer's state, or None when not heard from.
    fn live(&self, device: &DeviceId) -> Option<Live>;
}

impl Liveness for BTreeMap<DeviceId, Live> {
    fn live(&self, device: &DeviceId) -> Option<Live> {
        self.get(device).cloned()
    }
}

/// Why a computer was passed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// It is not in the household: it never joined.
    Unknown,
    /// It was removed from the household.
    Removed,
    /// It did not answer.
    Down,
    /// The asker has no word on it yet.
    NotHeard,
    /// It does not let the asker start work on it.
    NotAllowed,
    /// The asker does not let this work go to it: it named it for the thing
    /// nowhere and sends it no work in general ([`Household::sends_for`]).
    NotSent,
    /// It lacks something the work needs (the first one missing).
    Missing(String),
}

/// The computer that serves the thing now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// The computer.
    pub device: DeviceId,
    /// The thing's own runner, which [`Chosen::device`] may differ from.
    pub runner: DeviceId,
    /// The computers tried before it, with why each was passed over.
    pub passed: Vec<(DeviceId, Unavailable)>,
}

impl Chosen {
    /// Whether a computer other than the runner serves it.
    pub fn is_fallback(&self) -> bool {
        self.device != self.runner
    }
}

/// Why no computer serves the thing now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRunner {
    /// The asker is not in the household.
    AskerUnknown,
    /// The asker was removed from the household.
    AskerRemoved,
    /// No device named a runner for the thing.
    Unassigned,
    /// Every computer tried was passed over. `waits` is true when the
    /// thing refuses fallbacks, so it waits for its runner.
    NoneAvailable {
        /// Each computer tried, in order, with why.
        tried: Vec<(DeviceId, Unavailable)>,
        /// The thing refuses fallbacks.
        waits: bool,
    },
}

/// One request for a computer.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    /// The thing to run.
    pub thing: &'a Thing,
    /// The device asking.
    pub asker: &'a DeviceId,
    /// Abilities the computer must have now (the application's words).
    pub needs: &'a BTreeSet<String>,
}

/// The computer that serves `ask` now: the runner, else the first good
/// computer in the fallback order (the thing's own, or the usual one), as
/// the asker or the first computer wrote them. Each computer is tried once,
/// in order.
pub fn choose(
    household: &Household,
    ask: Ask<'_>,
    live: &dyn Liveness,
) -> Result<Chosen, NoRunner> {
    if household.is_removed(ask.asker) {
        return Err(NoRunner::AskerRemoved);
    }
    if !household.is_member(ask.asker) {
        return Err(NoRunner::AskerUnknown);
    }
    let assignment = household
        .assignment_for(ask.thing, ask.asker)
        .ok_or(NoRunner::Unassigned)?;
    let order = match &assignment.fallback {
        Fallback::None => Vec::new(),
        Fallback::Usual => household.usual(ask.asker),
        Fallback::Order(order) => order.clone(),
    };
    let mut tried: Vec<(DeviceId, Unavailable)> = Vec::new();
    let mut seen = BTreeSet::new();
    for device in std::iter::once(assignment.runner.clone()).chain(order) {
        if !seen.insert(device.clone()) {
            continue;
        }
        match unavailable(household, &ask, live, &device) {
            None => {
                return Ok(Chosen {
                    device,
                    runner: assignment.runner,
                    passed: tried,
                })
            }
            Some(why) => tried.push((device, why)),
        }
    }
    Err(NoRunner::NoneAvailable {
        tried,
        waits: assignment.fallback == Fallback::None,
    })
}

fn unavailable(
    household: &Household,
    ask: &Ask<'_>,
    live: &dyn Liveness,
    device: &DeviceId,
) -> Option<Unavailable> {
    if household.is_removed(device) {
        return Some(Unavailable::Removed);
    }
    if !household.is_member(device) {
        return Some(Unavailable::Unknown);
    }
    if !household.granted(device, ask.asker) {
        return Some(Unavailable::NotAllowed);
    }
    if !household.sends_for(ask.thing, ask.asker, device) {
        return Some(Unavailable::NotSent);
    }
    match live.live(device) {
        None => Some(Unavailable::NotHeard),
        Some(Live::Down) => Some(Unavailable::Down),
        Some(Live::Up(has)) => ask
            .needs
            .iter()
            .find(|need| !has.contains(*need))
            .map(|need| Unavailable::Missing(need.clone())),
    }
}

#[cfg(test)]
mod tests;

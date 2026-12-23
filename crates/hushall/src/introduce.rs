//! Introductions: a device that two others trust gives each of them a new
//! secret for the other, so the two can speak to each other directly from
//! then on, with no second approval.
//!
//! The introducer picks the pairs ([`wanted`]), makes one secret for each
//! pair, and hands it to each side sealed for that side alone
//! ([`Introduction`], sealed under [`seal_label`]). A side that is away
//! gets it the next time it calls: the introducer keeps what it made until
//! a side of the pair leaves. Only the household's first computer
//! introduces. A side takes an introduction only when
//! [`check`] says so. Removing either device, on any device, ends the pair
//! everywhere the removal reaches.
//!
//! This module holds the rules and the message; sealing and storage are the
//! application's.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Device, DeviceId, Household};

/// Introductions one message carries at most.
pub const MAX_INTRODUCTIONS: usize = 64;
/// The start of every [`seal_label`].
pub const INTRODUCTION_LABEL: &str = "hushall introduction v1";

/// Two different devices, in id order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pair {
    a: DeviceId,
    b: DeviceId,
}

impl Pair {
    /// The pair of `x` and `y`, in either order; None when they are one
    /// device.
    pub fn new(x: DeviceId, y: DeviceId) -> Option<Self> {
        match x.cmp(&y) {
            std::cmp::Ordering::Less => Some(Self { a: x, b: y }),
            std::cmp::Ordering::Greater => Some(Self { a: y, b: x }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// The device whose id sorts first.
    pub fn a(&self) -> &DeviceId {
        &self.a
    }

    /// The device whose id sorts last.
    pub fn b(&self) -> &DeviceId {
        &self.b
    }

    /// Whether `device` is one of the two.
    pub fn has(&self, device: &DeviceId) -> bool {
        self.a == *device || self.b == *device
    }

    /// The other side of the pair from `device`; None when `device` is
    /// neither.
    pub fn other(&self, device: &DeviceId) -> Option<&DeviceId> {
        if self.a == *device {
            Some(&self.b)
        } else if self.b == *device {
            Some(&self.a)
        } else {
            None
        }
    }
}

/// The pairs `me` introduces: none unless `me` is the first computer;
/// then every two devices among `direct` (the devices `me` holds a secret
/// with) that belong to the household now, neither of them `me`, which the
/// application finds `worth` introducing (a phone and a computer, say). A
/// device removed or gone never belongs again, so it is never introduced
/// again.
pub fn wanted(
    household: &Household,
    me: &DeviceId,
    direct: &BTreeSet<DeviceId>,
    worth: impl Fn(&Device, &Device) -> bool,
) -> BTreeSet<Pair> {
    if !household.is_first(me) {
        return BTreeSet::new();
    }
    let members: Vec<Device> = direct
        .iter()
        .filter(|id| *id != me)
        .filter_map(|id| household.device(id))
        .collect();
    let mut pairs = BTreeSet::new();
    for (n, x) in members.iter().enumerate() {
        for y in &members[n + 1..] {
            if worth(x, y) {
                if let Some(pair) = Pair::new(x.id.clone(), y.id.clone()) {
                    pairs.insert(pair);
                }
            }
        }
    }
    pairs
}

/// The label a pair's secret is sealed under for `to`, by introduction
/// `id` to `with`. It binds the box to its introduction: a box opened
/// under any other id, recipient or partner does not open.
pub fn seal_label(id: &str, to: &DeviceId, with: &DeviceId) -> String {
    format!("{INTRODUCTION_LABEL} {id} {to} {with}")
}

/// One introduction as it travels to one side of its pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Introduction {
    /// Which introduction: the introducer's id for the pair's secret. A new
    /// id for the same pair replaces the secret.
    pub id: String,
    /// The other side of the pair.
    pub with: DeviceId,
    /// The device that introduces them.
    pub by: DeviceId,
    /// The secret, sealed for the receiving side under [`seal_label`], as
    /// the application encodes it (base64, say).
    pub sealed: String,
}

/// Why a device does not take an introduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Declined {
    /// The id is no id.
    #[error("the introduction's id is not well formed")]
    BadId,
    /// It names an introducer other than the device it came from.
    #[error("the introduction came from another device than its introducer")]
    NotFromIntroducer,
    /// It came from a device other than the household's first computer.
    #[error("only the first computer introduces devices")]
    NotFirst,
    /// It introduces the device to itself.
    #[error("a device is not introduced to itself")]
    ToItself,
    /// The other side is not a member of the household here.
    #[error("the other device is not known here")]
    Unknown,
    /// The other side, or the introducer, was removed.
    #[error("the other device or the introducer was removed")]
    Removed,
}

/// Whether `me` takes `introduction`, which came from `from` over a
/// link `me` trusts: `from` is the first computer, and the other side
/// belongs. Check it after merging the household records the same
/// answer brought, so a device that joined in that answer is known.
pub fn check(
    household: &Household,
    me: &DeviceId,
    from: &DeviceId,
    introduction: &Introduction,
) -> Result<(), Declined> {
    if DeviceId::new(introduction.id.as_str()).is_err() {
        return Err(Declined::BadId);
    }
    if introduction.by != *from {
        return Err(Declined::NotFromIntroducer);
    }
    if !household.is_first(from) {
        return Err(Declined::NotFirst);
    }
    if introduction.with == *me {
        return Err(Declined::ToItself);
    }
    if household.is_removed(&introduction.with) || household.is_removed(from) {
        return Err(Declined::Removed);
    }
    if !household.is_member(&introduction.with) {
        return Err(Declined::Unknown);
    }
    Ok(())
}

#[cfg(test)]
mod tests;

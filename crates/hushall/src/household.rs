//! The household record: which devices belong, what each says about itself,
//! which computer runs each thing, and who may ask whom.
//!
//! Every device keeps a full copy. Copies merge by themselves: each
//! [`Record`] sets one [`Key`], carries its [`Stamp`] and its writer's
//! signature, and for each key the newest record that counts wins.
//!
//! # The one rule
//!
//! A device's id is its public key ([`DeviceId::of_key`]), so a signature
//! checks against the id itself and no id ever has two keys. The household's
//! id is the hash of its founding ([`crate::Root`]); every signature covers
//! it, so a record counts in no other household.
//!
//! Only the first computer writes who belongs. Which computer that is, the
//! [`crate::Root`] says: the founding one, until the holder of the recovery
//! code names another. There are three kinds of membership record:
//!
//! - an admission, `device/<id>/joined`, by the first computer ([`Admit`]:
//!   the device's kind, fixed there);
//! - a removal, `device/<id>/removed`, by the first computer;
//! - a leave, the same key, by the device itself.
//!
//! An admission and a removal name the first computer's time they were
//! written in ([`crate::Root::run`]) and count in no other: not once
//! another computer is first, and not when the same one is first again.
//!
//! **Standing** is the first computer, plus every device with an admission,
//! no removal and no leave. That is the whole rule: a function of the root
//! and the records held, with no order, stamp or rank in it. A removal or a leave is
//! for good; a device that comes back is linked again, with a new key and so
//! a new id. The first computer cannot be removed and does not leave.
//!
//! # Everything else
//!
//! - Every key has one device that writes it, fixed by the key itself: the
//!   device the key names, or the first computer of now
//!   ([`Key::writable`]). In a
//!   key's text the name is its second part (`device/<id>/name`,
//!   `runner/<id>/<kind>/<id>`); a key that names no device is the first
//!   computer's. No key is open to every device that stands. A record that
//!   breaks this is refused, and one counts only while its writer stands.
//! - Where a computer's own work goes is its own say: a runner, a fallback
//!   or the usual order counts for computer C only from C's own keys
//!   ([`Key::Own`]) or from the first computer's
//!   ([`Household::assignment_for`]). What another member chose for itself
//!   is a suggestion ([`Household::suggestions`]), never used until C writes
//!   the same itself.
//! - Work goes to another computer only when that one granted the asker and
//!   the asker's own choice for this very thing, the one that counts now,
//!   names it ([`Household::sends_for`]). Naming it for one thing lets
//!   nothing else go there; what the first computer chose is no word of the
//!   asker's, and a choice it replaced says nothing more.
//! - The runner of a thing whose kind the application guards
//!   ([`Trust::guarded`]) is the first computer's to name, for every
//!   device; a device's own choice of one is never read
//!   ([`Household::assignment`]).
//! - Records from a device that does not stand are not kept and not passed
//!   on: those of a device removed or gone are dropped; those of a key no
//!   admission names yet wait in memory, a few per key and a bounded number
//!   in all, the oldest dropped first. A waiting record decides nothing.
//!   The one exception is a gone device's last name, one short record, kept
//!   with the membership records so the list can name it.
//! - Bounds by construction: at most [`MAX_ADMITTED`] admissions ever (the
//!   first computer refuses more, [`Refused::Full`]), as many removals, and
//!   one leave per admitted device, so membership is at most
//!   [`MAX_LEDGER_BYTES`]. Each writer that stands keeps at most
//!   [`MAX_PER_WRITER`] records of at most [`MAX_BYTES_PER_WRITER`] bytes,
//!   its newest first; of those, at most [`MAX_OTHER_PER_WRITER`] under keys
//!   this build does not know, and at most its family's own bound in a family
//!   the application declares ([`Family`], [`Trust::families`]). An edit
//!   made here that would pass one of these bounds is refused
//!   ([`Refused::Budget`]): a device never loses its own records to them.
//!   Only a writer that keeps more than they allow (a liar, or a later
//!   build) loses its oldest.
//! - A name that is not one line of visible text ([`readable_name`]) is kept
//!   and passed on, and reads here as no name, wherever a device is named.
//! - A value of the wrong shape under a data key is kept and passed on (a
//!   later build may read it) but never read here. A value with a number
//!   that is not whole is refused, so every build reads every value alike.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::id::KEY_ID_CHARS;
use crate::run::RunId;
use crate::sign::{well_signed, Proven};
use crate::{DeviceId, Hlc, Learned, Root, Signer, Stamp, Thing, Trust};

/// Bytes a record's value may take as JSON.
pub const MAX_VALUE_BYTES: usize = 4096;
/// Bytes a key may take as text.
pub const MAX_KEY_BYTES: usize = 320;
/// Characters a kind may take in an admission.
pub const MAX_KIND_CHARS: usize = 64;
/// Devices the first computer admits at most, ever: removed and gone ones
/// count too. To make room, the person starts over.
pub const MAX_ADMITTED: usize = 256;
/// Devices that stand at once at most: the first computer and every device
/// it admitted.
pub const MAX_MEMBERS: usize = MAX_ADMITTED + 1;
/// Bytes a membership record's value may take as JSON: an admission, a
/// removal, a leave, or a gone device's last name.
pub const MAX_LEDGER_VALUE_BYTES: usize = 160;
/// Membership records a copy keeps at most: the first computer's own
/// admission, and for each device it admitted an admission, a removal, a
/// leave and, once it is gone, its last name.
pub const MAX_LEDGER_RECORDS: usize = 1 + 4 * MAX_ADMITTED;
/// Bytes of membership records, as JSON, a copy keeps and sends at most:
/// [`MAX_LEDGER_RECORDS`] of at most 600 bytes each.
pub const MAX_LEDGER_BYTES: usize = MAX_LEDGER_RECORDS * 600;
/// Characters a device's name may take to be read ([`readable_name`]).
pub const MAX_NAME_CHARS: usize = 64;
/// Records under keys this build does not know ([`Key::Other`]) kept from
/// one writer; its newest win.
pub const MAX_OTHER_PER_WRITER: usize = 64;
/// Records kept from one writer that stands, all keys together, its newest
/// first. Membership records are apart. A heavy writer keeps more
/// ([`MAX_PER_HEAVY_WRITER`]).
pub const MAX_PER_WRITER: usize = 1024;
/// Bytes of records, as JSON, kept from one writer that stands. A heavy
/// writer keeps more ([`MAX_BYTES_PER_HEAVY_WRITER`]).
pub const MAX_BYTES_PER_WRITER: usize = 160 * 1024;
/// Records kept from a heavy writer: one admitted as a kind the
/// application declares heavy ([`Trust::heavy`]), such as a computer that
/// names a runner for each of many things. The largest writer of the
/// application this was sized for, at every limit of its own, keeps 2,500
/// records (that application tests it, from real records); this is that
/// with about 20% to spare.
pub const MAX_PER_HEAVY_WRITER: usize = 3072;
/// Bytes of records, as JSON, kept from a heavy writer. The largest writer
/// of the application this was sized for, at every limit of its own, takes
/// 1,377,377 bytes (1.31 MiB, measured from real records); this is that
/// with about 12% to spare. One heavy writer fits one exchange page.
pub const MAX_BYTES_PER_HEAVY_WRITER: usize = 1536 * 1024;
/// Heavy writers at once at most: the first computer, then the others of a
/// heavy kind that stand, oldest admission first. Any more that stand keep
/// a plain writer's bound, so the copy's size holds whatever was admitted.
pub const MAX_HEAVY: usize = 17;
/// Bytes of records, as JSON, a copy keeps at most: [`MAX_HEAVY`] heavy
/// writers and every other device that may stand, each at its bound, and
/// who belongs (66,675,288 bytes, about 63.6 MiB). A phone keeps it all in
/// one file.
pub const MAX_HOUSEHOLD_BYTES: usize = MAX_HEAVY * MAX_BYTES_PER_HEAVY_WRITER
    + (MAX_MEMBERS - MAX_HEAVY) * MAX_BYTES_PER_WRITER
    + MAX_LEDGER_BYTES;
/// The most records a copy keeps: every device that may stand, at its
/// bound, and the membership records.
pub const MAX_RECORDS: usize = MAX_HEAVY * MAX_PER_HEAVY_WRITER
    + (MAX_MEMBERS - MAX_HEAVY) * MAX_PER_WRITER
    + MAX_LEDGER_RECORDS;
/// Records that wait in memory at most, for keys no admission names yet.
const MAX_WAITING: usize = 1024;
/// Of those, at most this many signed by one key (this device's own are
/// not cut).
const MAX_WAITING_PER_SIGNER: usize = 32;

/// A family of keys an application declares as its own: the [`Key::Other`]
/// texts that start with `prefix`. Its records are kept up to `per_writer`
/// from each writer (its newest win), instead of the
/// [`MAX_OTHER_PER_WRITER`] kept of keys no one declared, and they still
/// count toward the writer's [`MAX_PER_WRITER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// The start of every key text in the family.
    pub prefix: &'static str,
    /// Records in the family kept from one writer.
    pub per_writer: usize,
}

/// What a device says about itself, or what the first computer says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceField {
    /// It belongs: its admission, by the first computer. Value: an
    /// [`Admit`], which fixes its kind. The first computer's admission of
    /// itself says its own kind.
    Joined,
    /// The name its person chose. Its own. Value: a string.
    Name,
    /// The application's word for what it is, as it says. Its own. Value: a
    /// string. What the household reads as its kind is the kind it was
    /// admitted as ([`Admit::kind`]): a device cannot change it.
    Kind,
    /// What it can do, in the application's words. Its own. Value: strings.
    Abilities,
    /// Where it listens, in the application's words. Its own. Value: strings.
    Listen,
    /// It no longer belongs, for good: the first computer removed it, or it
    /// left (it wrote this about itself). Value: `true`.
    Removed,
    /// What the first computer calls it until it names itself. Value: a
    /// [`Label`].
    Label,
}

impl DeviceField {
    const ALL: [Self; 7] = [
        Self::Joined,
        Self::Name,
        Self::Kind,
        Self::Abilities,
        Self::Listen,
        Self::Removed,
        Self::Label,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Joined => "joined",
            Self::Name => "name",
            Self::Kind => "kind",
            Self::Abilities => "abilities",
            Self::Listen => "listen",
            Self::Removed => "removed",
            Self::Label => "label",
        }
    }
}

/// What one record sets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A fact about one device.
    Device(DeviceId, DeviceField),
    /// The computer that runs a thing, as the first computer says for every
    /// device. Value: a device id.
    Runner(Thing),
    /// Where a thing goes when that runner is away. Value: a [`Fallback`].
    Fallback(Thing),
    /// The usual order of computers, for things that use it, as the first
    /// computer says. Value: device ids.
    Usual,
    /// A device's own choice, for its own work. Only it writes it.
    Own(DeviceId, Choice),
    /// Whether `by` lets `to` start work on it. Only `by` writes it.
    /// Value: `true` or `false`.
    Grant {
        /// The device that runs the work.
        by: DeviceId,
        /// The device that may ask.
        to: DeviceId,
    },
    /// A message, never kept or passed on ([`Key::is_message`]): `asker`
    /// asks `runner` to start or stop an attempt of `run`. Only `asker`
    /// writes it. Value: a [`crate::run::Ask`].
    Ask {
        /// The device that wants the work done.
        asker: DeviceId,
        /// The computer it asks.
        runner: DeviceId,
        /// The run, as the asker calls it.
        run: RunId,
    },
    /// A message, never kept or passed on ([`Key::is_message`]): `runner`
    /// tells `asker` where an attempt of `run` is. Only `runner` writes it.
    /// Value: a [`crate::run::Ran`], or a [`crate::run::Ready`].
    Ran {
        /// The computer that was asked.
        runner: DeviceId,
        /// The device that asked it.
        asker: DeviceId,
        /// The run, as the asker calls it.
        run: RunId,
    },
    /// A message, never kept or passed on ([`Key::is_message`]): `from` tells
    /// `to` that it is there, now ([`crate::remote::Desk::contact`]). Only
    /// `from` writes it. Value: `true`.
    Near {
        /// The device that is there.
        from: DeviceId,
        /// The device it tells.
        to: DeviceId,
    },
    /// A key this build does not know: kept and passed on, never read. It is
    /// written by the device its second part starts with, or by the first
    /// computer.
    Other(String),
}

/// What a device chooses for its own work ([`Key::Own`]): the same three
/// the first computer chooses for all.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Choice {
    /// As [`Key::Runner`].
    Runner(Thing),
    /// As [`Key::Fallback`].
    Fallback(Thing),
    /// As [`Key::Usual`].
    Usual,
}

/// The first parts of key texts no build reads any more: refused, so a copy
/// that kept one lets it go.
const RETIRED: [&str; 1] = ["send"];
/// The first parts of the key texts of messages. A text that starts with one
/// and is no message is nobody's to write.
const MESSAGES: [&str; 3] = ["ask", "ran", "near"];

/// The first part of a key text.
fn family_of(text: &str) -> &str {
    text.split('/').next().unwrap_or_default()
}

/// The device an application's key text names: its second part, or the
/// start of it, when that is a key.
fn named_in(text: &str) -> Option<DeviceId> {
    let head = text.split('/').nth(1)?.get(..KEY_ID_CHARS)?;
    DeviceId::new(head).ok().filter(|id| id.key().is_some())
}

impl Key {
    /// The key a text names. A well-formed text this build does not know is
    /// [`Key::Other`]; None for an empty or overlong text.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.len() > MAX_KEY_BYTES {
            return None;
        }
        let parts: Vec<&str> = text.split('/').collect();
        let thing = |kind: &str, id: &str| Thing::new(kind, id).ok();
        let device = |id: &str| DeviceId::new(id).ok();
        let known = match parts.as_slice() {
            ["device", id, field] => device(id).and_then(|id| {
                DeviceField::ALL
                    .into_iter()
                    .find(|f| f.as_str() == *field)
                    .map(|f| Self::Device(id, f))
            }),
            ["runner", kind, id] => thing(kind, id).map(Self::Runner),
            ["fallback", kind, id] => thing(kind, id).map(Self::Fallback),
            ["usual"] => Some(Self::Usual),
            ["runner", by, kind, id] => device(by)
                .zip(thing(kind, id))
                .map(|(by, thing)| Self::Own(by, Choice::Runner(thing))),
            ["fallback", by, kind, id] => device(by)
                .zip(thing(kind, id))
                .map(|(by, thing)| Self::Own(by, Choice::Fallback(thing))),
            ["usual", by] => device(by).map(|by| Self::Own(by, Choice::Usual)),
            ["grant", by, to] => device(by)
                .zip(device(to))
                .map(|(by, to)| Self::Grant { by, to }),
            ["ask", asker, runner, run] => device(asker)
                .zip(device(runner))
                .zip(RunId::new(*run))
                .map(|((asker, runner), run)| Self::Ask { asker, runner, run }),
            ["ran", runner, asker, run] => device(runner)
                .zip(device(asker))
                .zip(RunId::new(*run))
                .map(|((runner, asker), run)| Self::Ran { runner, asker, run }),
            ["near", from, to] => device(from)
                .zip(device(to))
                .map(|(from, to)| Self::Near { from, to }),
            _ => None,
        };
        Some(known.unwrap_or_else(|| Self::Other(text.to_owned())))
    }

    /// The device this key names as the one it belongs to: a device's own
    /// fields, choices and grants, and an application's keys that name one.
    /// None for a key of the first computer's.
    pub fn owner(&self) -> Option<DeviceId> {
        match self {
            Self::Device(_, DeviceField::Joined | DeviceField::Label)
            | Self::Runner(_)
            | Self::Fallback(_)
            | Self::Usual => None,
            Self::Device(device, _)
            | Self::Own(device, _)
            | Self::Grant { by: device, .. }
            | Self::Ask { asker: device, .. }
            | Self::Ran { runner: device, .. }
            | Self::Near { from: device, .. } => Some(device.clone()),
            Self::Other(text) => named_in(text),
        }
    }

    /// Whether `writer` may write this key in the household whose first
    /// computer is `first`. One rule for every kind of key: its owner
    /// ([`Key::owner`]) writes it, or, when it names none, the first
    /// computer. The first computer may also write two kinds that name
    /// another device: its removal (never its own), and an application's
    /// keys, such as the removal of a thing that device made. Nothing is
    /// open to any other device.
    pub fn writable(&self, writer: &DeviceId, first: &DeviceId) -> bool {
        let owns = self.owner().as_ref().unwrap_or(first) == writer;
        match self {
            Self::Device(device, DeviceField::Removed) => {
                device != first && (owns || writer == first)
            }
            Self::Other(text) => {
                let family = family_of(text);
                !RETIRED.contains(&family)
                    && !MESSAGES.contains(&family)
                    && (owns || writer == first)
            }
            _ => owns,
        }
    }

    /// This key as `by` writes it for its own work, on a device that is not
    /// the first computer: a choice under its own name, and an
    /// application's key with `by` as its second part. Any other key as it
    /// is.
    #[must_use]
    pub fn own(self, by: &DeviceId) -> Self {
        match self {
            Self::Runner(thing) => Self::Own(by.clone(), Choice::Runner(thing)),
            Self::Fallback(thing) => Self::Own(by.clone(), Choice::Fallback(thing)),
            Self::Usual => Self::Own(by.clone(), Choice::Usual),
            Self::Other(text) => Self::Other(match text.split_once('/') {
                Some((family, rest)) => format!("{family}/{by}/{rest}"),
                None => format!("{text}/{by}"),
            }),
            key => key,
        }
    }

    /// Whether a record under this key is a message from one device to
    /// another, and no part of the household: it is never merged, written
    /// into a copy or passed on ([`Refused::Message`]). [`crate::remote`]
    /// reads them. A text that only starts as one counts too.
    pub fn is_message(&self) -> bool {
        match self {
            Self::Ask { .. } | Self::Ran { .. } | Self::Near { .. } => true,
            Self::Other(text) => MESSAGES.contains(&family_of(text)),
            _ => false,
        }
    }

    /// Whether this key says who belongs: an admission, a removal or a
    /// leave.
    pub fn membership(&self) -> bool {
        matches!(
            self,
            Self::Device(_, DeviceField::Joined | DeviceField::Removed)
        )
    }

    /// Whether `value` has the shape this key reads.
    pub fn reads(&self, value: &Value) -> bool {
        match self {
            Self::Device(_, DeviceField::Joined) => admit(value).is_some(),
            Self::Device(_, DeviceField::Removed) => removal(value).is_some(),
            Self::Device(_, DeviceField::Name | DeviceField::Kind) => value.is_string(),
            Self::Device(_, DeviceField::Abilities | DeviceField::Listen) => {
                strings(value).is_some()
            }
            Self::Device(_, DeviceField::Label) => label(value).is_some(),
            Self::Runner(_) | Self::Own(_, Choice::Runner(_)) => device_id(value).is_some(),
            Self::Fallback(_) | Self::Own(_, Choice::Fallback(_)) => {
                serde_json::from_value::<Fallback>(value.clone()).is_ok()
            }
            Self::Usual | Self::Own(_, Choice::Usual) => device_ids(value).is_some(),
            Self::Grant { .. } => value.is_boolean(),
            Self::Ask { .. } => crate::run::Ask::deserialize(value).is_ok(),
            Self::Ran { .. } => {
                crate::run::Ran::deserialize(value).is_ok()
                    || crate::run::Ready::deserialize(value).is_ok()
            }
            Self::Near { .. } => *value == Value::Bool(true),
            Self::Other(_) => true,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Device(id, field) => write!(f, "device/{id}/{}", field.as_str()),
            Self::Runner(t) => write!(f, "runner/{}/{}", t.kind(), t.id()),
            Self::Fallback(t) => write!(f, "fallback/{}/{}", t.kind(), t.id()),
            Self::Usual => f.write_str("usual"),
            Self::Own(by, Choice::Runner(t)) => write!(f, "runner/{by}/{}/{}", t.kind(), t.id()),
            Self::Own(by, Choice::Fallback(t)) => {
                write!(f, "fallback/{by}/{}/{}", t.kind(), t.id())
            }
            Self::Own(by, Choice::Usual) => write!(f, "usual/{by}"),
            Self::Grant { by, to } => write!(f, "grant/{by}/{to}"),
            Self::Ask { asker, runner, run } => write!(f, "ask/{asker}/{runner}/{run}"),
            Self::Ran { runner, asker, run } => write!(f, "ran/{runner}/{asker}/{run}"),
            Self::Near { from, to } => write!(f, "near/{from}/{to}"),
            Self::Other(text) => f.write_str(text),
        }
    }
}

impl Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("a key is 1 to 320 bytes"))
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn label(value: &Value) -> Option<Label> {
    let label: Label = serde_json::from_value(value.clone()).ok()?;
    (label.name.is_some() || label.kind.is_some()).then_some(label)
}

/// The label a value holds, its name left out when it is not one to show
/// ([`readable_name`]).
fn shown_label(value: &Value) -> Option<Label> {
    let mut label = label(value)?;
    label.name = label.name.filter(|name| readable_name(name));
    Some(label)
}

fn admit(value: &Value) -> Option<Admit> {
    let admit: Admit = serde_json::from_value(value.clone()).ok()?;
    let kind_ok = !admit.kind.is_empty() && admit.kind.chars().count() <= MAX_KIND_CHARS;
    kind_ok.then_some(admit)
}

/// The first computer's time a removal names: empty for `true`, which a
/// leave and a removal by the founding computer say.
fn removal(value: &Value) -> Option<&str> {
    match value {
        Value::Bool(true) => Some(""),
        Value::Object(members) if members.len() == 1 => members.get("run")?.as_str(),
        _ => None,
    }
}

fn device_id(value: &Value) -> Option<DeviceId> {
    DeviceId::new(value.as_str()?).ok()
}

fn device_ids(value: &Value) -> Option<Vec<DeviceId>> {
    value.as_array()?.iter().map(device_id).collect()
}

/// Where a thing goes when its runner is away.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fallback {
    /// The person's usual order ([`Key::Usual`]).
    #[default]
    Usual,
    /// Nowhere: the thing waits for its runner.
    None,
    /// These computers, in this order.
    Order(Vec<DeviceId>),
}

/// What the first computer calls a device ([`DeviceField::Label`]), until
/// that device names itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The name it was linked under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The application's word for what it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// A device's admission, as its [`DeviceField::Joined`] record says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admit {
    /// The application's word for what it is ("mac", "iphone"), fixed here.
    pub kind: String,
    /// The first computer's time it was written in ([`crate::Root::run`]);
    /// absent in the founding computer's. [`Household::write`] sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// A device's admission as the household reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admission {
    /// What it is, as it was admitted.
    pub kind: String,
    /// When the first computer admitted it.
    pub at: Stamp,
}

/// Why a device that was admitted no longer belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The first computer removed it.
    Removed,
    /// It left by itself.
    Left,
}

/// A device that was admitted and no longer belongs, for good
/// ([`Household::gone`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    /// Its id.
    pub id: DeviceId,
    /// What it was admitted as.
    pub kind: String,
    /// Removed, or left.
    pub why: Why,
    /// When the removal or the leave was written (the removal, when both).
    pub at: Stamp,
    /// The last name it gave itself, when it gave one.
    pub name: Option<String>,
}

/// What another member suggests for a computer's own work on a thing
/// ([`Household::suggestions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// The member that wrote it.
    pub by: DeviceId,
    /// Its runner and fallback.
    pub assignment: Assignment,
}

/// The computer that runs a thing, and where the thing goes when it is away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// The thing.
    pub thing: Thing,
    /// Its runner.
    pub runner: DeviceId,
    /// Where it goes when its runner is away.
    pub fallback: Fallback,
}

/// One edit to the household: a key, its new value, when and by whom, and
/// the writer's signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// What it sets.
    pub key: Key,
    /// The new value.
    pub value: Value,
    /// When, and by whom.
    pub at: Stamp,
    /// The writer's signature over [`crate::signing_input`], URL-safe
    /// base64. A record without one is not taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
}

impl Record {
    /// Whether it beats `other`, a record of the same key and writer: the
    /// later stamp wins, and between equal stamps (which only a faulty
    /// writer makes) the value, then the signature, that sorts last as
    /// text, so every device keeps the same one.
    fn beats(&self, other: &Record) -> bool {
        match self.at.cmp(&other.at) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => {
                (json_text(&self.value), &self.sig) > (json_text(&other.value), &other.sig)
            }
        }
    }

    fn slot(&self) -> (Key, DeviceId) {
        (self.key.clone(), self.at.by.clone())
    }

    fn same(&self, other: &Record) -> bool {
        self.at == other.at && self.key == other.key && self.sig == other.sig
    }
}

/// A device that will not take a record or an edit, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The writer may not write this key ([`Key::writable`]).
    #[error("this device may not write this")]
    NotYours,
    /// It is a message from one device to another, and no part of the
    /// household ([`Key::is_message`]).
    #[error("this is a message, not a record of the group")]
    Message,
    /// The value is longer than [`MAX_VALUE_BYTES`], or a membership value
    /// longer than [`MAX_LEDGER_VALUE_BYTES`].
    #[error("the value is too long")]
    TooLong,
    /// The value has the wrong shape for a membership key, or an admission
    /// names an id that is no key.
    #[error("the value has the wrong shape")]
    Shape,
    /// The value holds a number that is not a whole number from -2^63 to
    /// 2^64 - 1: builds could read it differently.
    #[error("the value holds a number that is not whole")]
    Number,
    /// The writer no longer belongs: it was removed, or it left.
    #[error("this device was removed")]
    WriterRemoved,
    /// The edit is about a device that no longer belongs.
    #[error("that device was removed")]
    AboutRemoved,
    /// The first computer has admitted [`MAX_ADMITTED`] devices.
    #[error("this group has had as many devices as it may")]
    Full,
    /// The edit would pass one of this device's own bounds: its records
    /// ([`MAX_PER_WRITER`]), their bytes ([`MAX_BYTES_PER_WRITER`]), or the
    /// records of a family or of keys this build does not know. It is
    /// refused rather than let an older record of its own go, unless the
    /// oldest one in the full family says nothing (`null` or empty text).
    #[error("this device keeps as many records as it may")]
    Budget,
    /// The record carries no signature of the right shape, its writer's id
    /// is no key, or this copy has no key to sign with or does not know its
    /// household yet.
    #[error("the record is not signed")]
    Unsigned,
    /// The signature is not its writer's over this household.
    #[error("the signature is not its writer's")]
    Forged,
    /// The first computer wrote it in another time as the first
    /// ([`crate::Root::run`]).
    #[error("this was written before the first computer changed")]
    OtherTime,
}

/// What a merge did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Records that are new here: save them, and they are passed on.
    pub kept: Vec<Record>,
    /// Records refused, with why.
    pub refused: Vec<(Record, Refused)>,
    /// Records that wait in memory: no admission names their writer yet.
    pub waiting: usize,
    /// Records kept before that are no longer kept (a bound was reached, or
    /// their writer no longer belongs): forget them, by key and writer.
    pub dropped: Vec<(Key, DeviceId)>,
}

/// The newest stamp each writer's records have reached here. A device sends
/// it so the other side sends back only what is newer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Seen(pub BTreeMap<DeviceId, Stamp>);

impl Seen {
    /// Whether a record stamped `at` is already covered.
    pub fn covers(&self, at: &Stamp) -> bool {
        self.0.get(&at.by).is_some_and(|seen| seen >= at)
    }
}

/// What one writer's records kept here come to: how many, and the sum of
/// the first 16 bytes of their signatures. Two copies that keep the same
/// records of a writer have the same digest; a copy that lacks one has
/// another, whatever its stamp ([`Household::page_with`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Digest {
    /// Records kept from the writer.
    pub n: u32,
    /// The wrapping sum of each record's signature's first 16 bytes, read
    /// as a big-endian number, in 32 hex digits.
    pub sum: String,
}

/// A count and digest of records: as in [`Digest`], or of who belongs
/// ([`Household::ledger_digest`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// How many.
    pub n: u32,
    /// For data, the wrapping sum of [`Digest`], in 32 hex digits; for who
    /// belongs, a SHA-256, in 64. Builds before sent a wrapping sum for who
    /// belongs too: it never matches a hash, so who belongs goes whole.
    pub sum: String,
}

/// For each writer whose digest differs from the other side's, which of
/// its records a copy holds: the first characters of each one's
/// signature ([`Household::holds_for`]). The other side sends only those
/// it lacks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Holds(pub BTreeMap<DeviceId, Vec<String>>);

impl Holds {
    /// Whether an honest device could have sent it: at most [`MAX_HOLDS`]
    /// ids in all, of at most [`MAX_MEMBERS`] writers, each the start of a
    /// signature.
    pub(crate) fn within_bounds(&self) -> bool {
        self.0.len() <= MAX_MEMBERS
            && self.0.values().map(Vec::len).sum::<usize>() <= MAX_HOLDS
            && self.0.values().flatten().all(|id| {
                id.len() <= HOLD_CHARS
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
    }
}

impl Part {
    /// Whether its sum is hex digits, as many as a SHA-256 has at most.
    pub(crate) fn within_bounds(&self) -> bool {
        hex(&self.sum)
    }
}

impl Digests {
    /// Whether it names at most as many writers as may stand, each with a
    /// sum of the right shape.
    pub(crate) fn within_bounds(&self) -> bool {
        self.0.len() <= MAX_MEMBERS && self.0.values().all(|each| hex(&each.sum))
    }
}

fn hex(sum: &str) -> bool {
    sum.len() <= 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Record ids one message lists at most in its [`Holds`]: room for every
/// heavy writer's records at once, so a writer that floods its own bound
/// leaves room for the others'.
pub const MAX_HOLDS: usize = MAX_HEAVY * MAX_PER_HEAVY_WRITER;
/// Characters of a signature that name a record in [`Holds`].
const HOLD_CHARS: usize = 16;

/// Each standing writer's [`Digest`], sent beside [`Seen`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Digests(pub BTreeMap<DeviceId, Digest>);

/// One device as the household sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Its id.
    pub id: DeviceId,
    /// The name its person chose, if any.
    pub name: Option<String>,
    /// The application's word for what it is, as it was admitted.
    pub kind: Option<String>,
    /// What it says it can do.
    pub abilities: BTreeSet<String>,
    /// Where it says it listens.
    pub listen: Vec<String>,
    /// What the first computer calls it, when it does.
    pub label: Option<Label>,
}

impl Device {
    /// The name to show: its own, else the one it was linked under.
    pub fn shown_name(&self) -> Option<&str> {
        self.name
            .as_deref()
            .or_else(|| self.label.as_ref()?.name.as_deref())
    }

    /// What it is: the kind it was admitted as, else the one it was
    /// labelled with.
    pub fn shown_kind(&self) -> Option<&str> {
        self.kind
            .as_deref()
            .or_else(|| self.label.as_ref()?.kind.as_deref())
    }
}

/// Who belongs, read from the membership records kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    /// The first computer's own admission: its kind.
    first: Option<Admission>,
    /// Every device the first computer admitted, standing or not.
    admitted: BTreeMap<DeviceId, Admission>,
    /// Devices the first computer removed, with the removal's stamp.
    removed: BTreeMap<DeviceId, Stamp>,
    /// Admitted devices that left, with the leave's stamp.
    left: BTreeMap<DeviceId, Stamp>,
}

impl Ledger {
    /// Whether `device` no longer belongs, for good: the first computer
    /// removed it, or it left.
    fn gone(&self, device: &DeviceId) -> bool {
        self.removed.contains_key(device) || self.left.contains_key(device)
    }

    /// When `device` went: its removal or its leave, the earlier when both.
    fn gone_at(&self, device: &DeviceId) -> Option<&Stamp> {
        match (self.removed.get(device), self.left.get(device)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The rule: the first computer, or admitted and neither removed nor
    /// gone.
    fn stands(&self, device: &DeviceId, first: &DeviceId) -> bool {
        device == first || (self.admitted.contains_key(device) && !self.gone(device))
    }
}

/// The bounds a copy keeps to; tests shrink them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caps {
    other_per_writer: usize,
    per_writer: usize,
    bytes_per_writer: usize,
    heavy_per_writer: usize,
    heavy_bytes_per_writer: usize,
    waiting: usize,
    waiting_per_signer: usize,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            other_per_writer: MAX_OTHER_PER_WRITER,
            per_writer: MAX_PER_WRITER,
            bytes_per_writer: MAX_BYTES_PER_WRITER,
            heavy_per_writer: MAX_PER_HEAVY_WRITER,
            heavy_bytes_per_writer: MAX_BYTES_PER_HEAVY_WRITER,
            waiting: MAX_WAITING,
            waiting_per_signer: MAX_WAITING_PER_SIGNER,
        }
    }
}

/// The household record. See the module's notes for its rules.
#[derive(Clone, Debug, Default)]
pub struct Household {
    /// For each key, each writer's record kept: every one checked against
    /// its writer's id.
    records: BTreeMap<Key, BTreeMap<DeviceId, Record>>,
    /// Records whose writer no admission names yet, checked; never saved
    /// or passed on, but for this device's own.
    waiting: Vec<Record>,
    trust: Trust,
    ledger: Ledger,
    caps: Caps,
    /// What each writer's kept data records take of its bound.
    usage: BTreeMap<DeviceId, Usage>,
    /// The writers that keep a heavy writer's bound ([`MAX_HEAVY`]).
    heavy: BTreeSet<DeviceId>,
}

/// What one writer's kept data records take: how many, their bytes, and
/// how many in each bucket ([`Household::bucket`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Usage {
    count: usize,
    bytes: usize,
    buckets: BTreeMap<usize, usize>,
}

impl PartialEq for Household {
    /// Two copies are alike when they keep the same records.
    fn eq(&self, other: &Self) -> bool {
        self.records == other.records
    }
}

impl Eq for Household {}

impl Household {
    /// A household with no records that trusts no device: it takes no
    /// record. Use [`Household::trusting`] or [`Household::load`].
    pub fn new() -> Self {
        Self::default()
    }

    /// A household with no records yet, trusting `trust`.
    pub fn trusting(trust: Trust) -> Self {
        Self {
            trust,
            ..Self::default()
        }
    }

    #[cfg(test)]
    fn with_caps(mut self, other: usize, per_writer: usize) -> Self {
        self.caps = Caps {
            other_per_writer: other,
            per_writer,
            heavy_per_writer: per_writer,
            ..Caps::default()
        };
        self
    }

    /// What this copy trusts, and how it signs.
    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// The first computer now. None while this copy does not know its
    /// household.
    pub fn first(&self) -> Option<&DeviceId> {
        self.trust.root.as_ref().map(Root::first)
    }

    /// Whether `device` is the first computer.
    pub fn is_first(&self, device: &DeviceId) -> bool {
        self.first() == Some(device)
    }

    /// Every record kept under a key an application adds ([`Key::Other`])
    /// whose text starts with `prefix`, in key order.
    pub fn records_under(&self, prefix: String) -> impl Iterator<Item = &Record> {
        self.records
            .range(Key::Other(prefix.clone())..)
            .take_while(
                move |(key, _)| matches!(key, Key::Other(text) if text.starts_with(&prefix)),
            )
            .flat_map(|(_, slot)| slot.values())
    }

    /// Every record kept, in key order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values().flat_map(BTreeMap::values)
    }

    /// Takes in records from another device or from storage. Who belongs
    /// after it is a function of the records held, whatever their order or
    /// grouping; data a bound let go on one copy comes again by digest
    /// ([`Household::page_with`]).
    pub fn merge(&mut self, incoming: impl IntoIterator<Item = Record>) -> Merged {
        let mut merged = Merged::default();
        let Some(root) = self.trust.root.clone() else {
            // Nothing can be checked before the household is known.
            merged.waiting = incoming.into_iter().count();
            return merged;
        };
        let mut fresh = Vec::new();
        let mut known: BTreeSet<Identity> = self
            .records()
            .chain(self.waiting.iter())
            .map(identity)
            .collect();
        for record in incoming {
            // Noted as seen only once it checks: a copy with its value
            // changed, met first, does not hide the real one.
            if known.contains(&identity(&record)) {
                continue;
            }
            let refusal = if record.key.is_message() {
                Some(Refused::Message)
            } else if !well_signed(&record) {
                Some(Refused::Unsigned)
            } else if !record.key.writable(&record.at.by, root.first()) {
                Some(Refused::NotYours)
            } else if record.value.to_string().len() > MAX_VALUE_BYTES {
                Some(Refused::TooLong)
            } else if !whole_numbers(&record.value) {
                Some(Refused::Number)
            } else if let Some(why) = membership_shape(&record.key, &record.value) {
                Some(why)
            } else if !in_its_time(&record, &root) {
                Some(Refused::OtherTime)
            } else {
                None
            };
            if let Some(why) = refusal {
                merged.refused.push((record, why));
                continue;
            }
            // Last, as it costs the most.
            match Proven::check(self.trust.label, root.id(), record) {
                Ok(proven) => {
                    known.insert(identity(proven.record()));
                    fresh.push(proven);
                }
                Err(unproven) => merged.refused.push((*unproven.record, unproven.why)),
            }
        }
        let watch: Vec<Identity> = fresh.iter().map(|new| identity(new.record())).collect();
        self.settle(&root, fresh, &mut merged);
        let waiting: BTreeSet<Identity> = self.waiting.iter().map(identity).collect();
        merged.waiting = watch.iter().filter(|id| waiting.contains(id)).count();
        merged
    }

    /// Takes in another device's word on the first computer, and then its
    /// records, as one step: what is kept is worked out once, from both. The
    /// records are merged whatever the word was, but for one of another
    /// household, whose records are none here.
    pub fn learn(
        &mut self,
        root: &Root,
        incoming: impl IntoIterator<Item = Record>,
    ) -> (Learned, Merged) {
        let learned = match &mut self.trust.root {
            Some(held) => held.learn(root),
            none => {
                *none = Some(root.clone());
                Learned::Newer
            }
        };
        if learned == Learned::Another {
            return (learned, Merged::default());
        }
        (learned, self.merge(incoming))
    }

    /// Follows `root` from now on in place of the branch kept here, because
    /// this device's person typed the recovery code that is `root`'s owner
    /// key now ([`Learned::Fork`]). Whoever calls it checks that key. What
    /// only the other branch's first computer wrote goes. A root of another
    /// household changes nothing.
    pub fn follow(&mut self, root: &Root) -> Merged {
        if self
            .trust
            .root
            .as_ref()
            .is_none_or(|held| held.id() != root.id())
        {
            return Merged::default();
        }
        self.trust.root = Some(root.clone());
        self.merge([])
    }

    /// Works out again what is kept from what was kept, what waited and
    /// `fresh`, every one checked already.
    fn settle(&mut self, root: &Root, fresh: Vec<Proven>, merged: &mut Merged) {
        let first = root.first();
        let before: BTreeMap<(Key, DeviceId), Record> = self
            .records()
            .map(|record| (record.slot(), record.clone()))
            .collect();
        let pool = std::mem::take(&mut self.records)
            .into_values()
            .flat_map(BTreeMap::into_values)
            .chain(std::mem::take(&mut self.waiting))
            .chain(fresh.into_iter().map(Proven::into_record))
            // What was kept under another first computer, or in another
            // time of this one, may not count now.
            .filter(|record| {
                record.key.writable(&record.at.by, first) && in_its_time(record, root)
            });
        // Each writer's newest record for each key.
        let mut slots: BTreeMap<(Key, DeviceId), Record> = BTreeMap::new();
        // Every name each device gave itself, for a gone device's last
        // name before it went.
        let mut names: BTreeMap<DeviceId, Vec<Record>> = BTreeMap::new();
        for record in pool {
            if record.key == Key::Device(record.at.by.clone(), DeviceField::Name) {
                names
                    .entry(record.at.by.clone())
                    .or_default()
                    .push(record.clone());
            }
            let slot = record.slot();
            if slots.get(&slot).is_none_or(|held| record.beats(held)) {
                slots.insert(slot, record);
            }
        }
        // Who belongs: the first computer's admissions and removals, at
        // most MAX_ADMITTED of each, oldest first; then the leaves of the
        // devices it admitted.
        let mut ledger = Ledger::default();
        let mut keep: Vec<Record> = Vec::new();
        let mut admits: Vec<(&Stamp, &DeviceId, &Record)> = Vec::new();
        let mut removals: Vec<(&Stamp, &DeviceId, &Record)> = Vec::new();
        for ((key, writer), record) in &slots {
            match key {
                _ if *writer != *first => {}
                Key::Device(device, DeviceField::Joined) if device == first => {
                    if let Some(admit) = admit(&record.value) {
                        ledger.first = Some(Admission {
                            kind: admit.kind,
                            at: record.at.clone(),
                        });
                        keep.push(record.clone());
                    }
                }
                Key::Device(device, DeviceField::Joined) => {
                    admits.push((&record.at, device, record));
                }
                Key::Device(device, DeviceField::Removed) => {
                    removals.push((&record.at, device, record));
                }
                _ => {}
            }
        }
        admits.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        removals.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        for (_, device, record) in admits.into_iter().take(MAX_ADMITTED) {
            if let Some(admit) = admit(&record.value) {
                ledger.admitted.insert(
                    device.clone(),
                    Admission {
                        kind: admit.kind,
                        at: record.at.clone(),
                    },
                );
                keep.push(record.clone());
            }
        }
        for (at, device, record) in removals.into_iter().take(MAX_ADMITTED) {
            ledger.removed.insert(device.clone(), at.clone());
            keep.push(record.clone());
        }
        for ((key, writer), record) in &slots {
            if let Key::Device(device, DeviceField::Removed) = key {
                if device == writer && ledger.admitted.contains_key(device) {
                    ledger.left.insert(device.clone(), record.at.clone());
                    keep.push(record.clone());
                }
            }
        }
        // A gone device's last name: the newest it stamped before it went
        // (its removal or leave, the earlier); a name stamped later is
        // dropped. By stamp alone, so every copy keeps the same one,
        // whatever order the records came in. A gone key can still stamp a
        // name back in time; it is one short record, shown as its claim,
        // and never makes who belongs go again (names have a digest of
        // their own).
        let short = |record: &Record| {
            record.value.is_string() && record.value.to_string().len() <= MAX_LEDGER_VALUE_BYTES
        };
        for device in ledger.admitted.keys() {
            let Some(gone_at) = ledger.gone_at(device) else {
                continue;
            };
            let name = names
                .get(device)
                .into_iter()
                .flatten()
                .filter(|record| record.at < *gone_at && short(record))
                .reduce(|best, record| if record.beats(best) { record } else { best })
                .cloned();
            keep.extend(name);
        }
        // Everything else: kept from a writer that stands, within its
        // bound; dropped from one admitted and gone (its last name is
        // kept above); waiting from a key no admission names (removed or
        // not: its admission may come later).
        let heavy = self.heavy_of(&ledger, first);
        let kept_ids: BTreeSet<Identity> = keep.iter().map(identity).collect();
        let mut by_writer: BTreeMap<DeviceId, Vec<Record>> = BTreeMap::new();
        let mut waiting: Vec<Record> = Vec::new();
        for ((key, writer), record) in slots {
            if kept_ids.contains(&identity(&record)) {
                continue;
            }
            if ledger.stands(&writer, first) {
                if !key.membership() {
                    by_writer.entry(writer).or_default().push(record);
                }
            } else if ledger.admitted.contains_key(&writer) {
                // Gone: dropped.
            } else {
                waiting.push(record);
            }
        }
        let mut records: BTreeMap<Key, BTreeMap<DeviceId, Record>> = BTreeMap::new();
        for record in keep {
            records
                .entry(record.key.clone())
                .or_default()
                .insert(record.at.by.clone(), record);
        }
        for (_, mut list) in by_writer {
            // Newest first; between equal stamps and keys (a faulty or
            // lying writer), by signature, so every copy keeps the same.
            list.sort_by(|a, b| {
                b.at.cmp(&a.at)
                    .then(a.key.cmp(&b.key))
                    .then(a.sig.cmp(&b.sig))
            });
            let mut held: BTreeMap<usize, usize> = BTreeMap::new();
            let (mut count, mut bytes) = (0usize, 0usize);
            let (per_writer, bytes_per_writer) = match list.first() {
                Some(record) => self.caps_of(&heavy, &record.at.by),
                None => continue,
            };
            for record in list {
                let size = record_bytes(&record);
                if count >= per_writer || bytes.saturating_add(size) > bytes_per_writer {
                    continue;
                }
                if let Some(bucket) = self.bucket(&record.key) {
                    let in_bucket = held.entry(bucket).or_default();
                    if *in_bucket >= self.bound(bucket) {
                        continue;
                    }
                    *in_bucket += 1;
                }
                count += 1;
                bytes = bytes.saturating_add(size);
                records
                    .entry(record.key.clone())
                    .or_default()
                    .insert(record.at.by.clone(), record);
            }
        }
        self.records = records;
        self.ledger = ledger;
        self.heavy = heavy;
        self.usage = BTreeMap::new();
        let data: Vec<Record> = self.data().cloned().collect();
        for record in &data {
            self.note_use(record, 1);
        }
        self.waiting = self.bound_waiting(waiting);
        for record in self.records() {
            match before.get(&record.slot()) {
                Some(old) if old.same(record) => {}
                _ => merged.kept.push(record.clone()),
            }
        }
        let own_waiting: BTreeSet<Identity> = self
            .waiting
            .iter()
            .filter(|held| self.is_own(held))
            .map(identity)
            .collect();
        for (slot, record) in &before {
            let (key, writer) = slot;
            let kept = self
                .records
                .get(key)
                .is_some_and(|slot| slot.contains_key(writer));
            // This device's own that wait for its admission under a new
            // first computer stay in storage: no one else may hold them.
            if !kept && !own_waiting.contains(&identity(record)) {
                merged.dropped.push(slot.clone());
            }
        }
    }

    fn is_own(&self, record: &Record) -> bool {
        self.trust.signer.as_ref().map(Signer::id) == Some(&record.at.by)
    }

    /// What may wait: this device's own, which its own bounds hold already,
    /// then the newest, at most a few for each key and a bounded number in
    /// all.
    fn bound_waiting(&self, mut waiting: Vec<Record>) -> Vec<Record> {
        let own = |record: &Record| self.is_own(record);
        waiting.sort_by(|a, b| {
            own(b)
                .cmp(&own(a))
                .then(b.at.cmp(&a.at))
                .then(a.key.cmp(&b.key))
                .then(a.sig.cmp(&b.sig))
        });
        let mut per_signer: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut kept = Vec::new();
        let mut others = 0;
        for record in waiting {
            if own(&record) {
                kept.push(record);
                continue;
            }
            if others >= self.caps.waiting {
                break;
            }
            let held = per_signer.entry(record.at.by.clone()).or_default();
            if *held >= self.caps.waiting_per_signer {
                continue;
            }
            *held += 1;
            others += 1;
            kept.push(record);
        }
        kept
    }

    /// Whether `record`, kept, says who belongs: membership, or a gone
    /// device's last name. These go first and whole in an exchange.
    fn is_ledger(&self, record: &Record) -> bool {
        record.key.membership()
            || (self.ledger.admitted.contains_key(&record.at.by) && self.ledger.gone(&record.at.by))
    }

    /// Whether `device` belongs now: the first computer, or admitted and
    /// neither removed nor gone.
    pub fn is_member(&self, device: &DeviceId) -> bool {
        self.first()
            .is_some_and(|first| self.ledger.stands(device, first))
    }

    /// Whether `device` no longer belongs, for good: the first computer
    /// removed it, or it left. It never belongs again; it is linked again
    /// under a new id.
    pub fn is_removed(&self, device: &DeviceId) -> bool {
        self.ledger.gone(device)
    }

    /// Whether `device` left by its own word: for good, whoever is first.
    pub fn left(&self, device: &DeviceId) -> bool {
        self.ledger.left.contains_key(device)
    }

    /// Whether the first computer admitted `device`, whether it belongs
    /// now or not.
    pub fn was_admitted(&self, device: &DeviceId) -> bool {
        self.ledger.admitted.contains_key(device)
    }

    /// How many devices the first computer has admitted, gone ones too.
    /// It admits at most [`MAX_ADMITTED`].
    pub fn admitted_count(&self) -> usize {
        self.ledger.admitted.len()
    }

    /// The admission of `id` while it belongs: for the first computer, its
    /// own (its kind), once it wrote one.
    pub fn admission(&self, id: &DeviceId) -> Option<&Admission> {
        if self.is_first(id) {
            return self.ledger.first.as_ref();
        }
        self.ledger
            .admitted
            .get(id)
            .filter(|_| !self.ledger.gone(id))
    }

    /// Every device the first computer admitted that no longer belongs,
    /// oldest admission first, each with why and its last name.
    pub fn gone(&self) -> Vec<Gone> {
        let mut out: Vec<(&Stamp, Gone)> = self
            .ledger
            .admitted
            .iter()
            .filter_map(|(id, admission)| {
                let (why, at) = match (self.ledger.removed.get(id), self.ledger.left.get(id)) {
                    (Some(at), _) => (Why::Removed, at),
                    (None, Some(at)) => (Why::Left, at),
                    (None, None) => return None,
                };
                Some((
                    &admission.at,
                    Gone {
                        id: id.clone(),
                        kind: admission.kind.clone(),
                        why,
                        at: at.clone(),
                        name: self.said_name(id),
                    },
                ))
            })
            .collect();
        out.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
        out.into_iter().map(|(_, gone)| gone).collect()
    }

    /// The name `device` gave itself, as kept here, whether or not it
    /// belongs: for a gone device, the last name it gave.
    pub fn said_name(&self, device: &DeviceId) -> Option<String> {
        let record = self
            .records
            .get(&Key::Device(device.clone(), DeviceField::Name))?
            .get(device)?;
        name_text(Some(&record.value))
    }

    /// What the first computer calls `device`, whether or not it belongs.
    pub fn label_of(&self, device: &DeviceId) -> Option<Label> {
        let first = self.first()?;
        let record = self
            .records
            .get(&Key::Device(device.clone(), DeviceField::Label))?
            .get(first)?;
        shown_label(&record.value)
    }

    /// Makes an edit as `me` at wall time `now_ms` and keeps it, signed
    /// with this copy's signer ([`Trust::signer`]). Returns the record to
    /// send on.
    pub fn write(
        &mut self,
        me: &DeviceId,
        hlc: &mut Hlc,
        now_ms: u64,
        key: Key,
        value: Value,
    ) -> Result<Record, Refused> {
        let signer = self
            .trust
            .signer
            .clone()
            .filter(|signer| signer.id() == me)
            .ok_or(Refused::Unsigned)?;
        self.write_as(&signer, hlc, now_ms, key, value)
    }

    /// [`Household::write`] signed by `signer`: a device that keeps several
    /// devices' keys, such as a test or a bench.
    pub fn write_as(
        &mut self,
        signer: &Signer,
        hlc: &mut Hlc,
        now_ms: u64,
        key: Key,
        value: Value,
    ) -> Result<Record, Refused> {
        let me = signer.id();
        let Some(root) = self.trust.root.clone() else {
            return Err(Refused::Unsigned);
        };
        if me.key() != Some(signer.public()) {
            return Err(Refused::Unsigned);
        }
        if key.is_message() {
            return Err(Refused::Message);
        }
        if !key.writable(me, root.first()) {
            return Err(Refused::NotYours);
        }
        let value = timed(&key, value, me, &root);
        if !key.reads(&value) {
            return Err(Refused::Shape);
        }
        if !whole_numbers(&value) {
            return Err(Refused::Number);
        }
        if value.to_string().len() > MAX_VALUE_BYTES {
            return Err(Refused::TooLong);
        }
        if let Some(why) = membership_shape(&key, &value) {
            return Err(why);
        }
        if self.is_removed(me) {
            return Err(Refused::WriterRemoved);
        }
        let gone = |device: &DeviceId| self.is_removed(device);
        let about_removed = match &key {
            Key::Device(device, _) => gone(device),
            Key::Grant { to, .. } => gone(to),
            Key::Runner(_) | Key::Own(_, Choice::Runner(_)) => {
                device_id(&value).is_some_and(|d| gone(&d))
            }
            Key::Fallback(_)
            | Key::Usual
            | Key::Own(..)
            | Key::Ask { .. }
            | Key::Ran { .. }
            | Key::Near { .. }
            | Key::Other(_) => false,
        };
        if about_removed {
            return Err(Refused::AboutRemoved);
        }
        if let Key::Device(device, DeviceField::Joined) = &key {
            if device != root.first()
                && !self.was_admitted(device)
                && self.admitted_count() >= MAX_ADMITTED
            {
                return Err(Refused::Full);
            }
        }
        // Whatever the caller's clock says, this edit beats the last one
        // this device made to the key.
        if let Some(kept) = self.records.get(&key).and_then(|slot| slot.get(me)) {
            hlc.observe(&kept.at);
        }
        for held in self
            .waiting
            .iter()
            .filter(|held| held.key == key && held.at.by == *me)
        {
            hlc.observe(&held.at);
        }
        let at = hlc.stamp(now_ms, me);
        let record = signer.sign(self.trust.label, root.id(), key, value, at);
        if !self.fits(&record) {
            return Err(Refused::Budget);
        }
        if !self.keep_own(&record) {
            self.merge([record.clone()]);
        }
        Ok(record)
    }

    /// Counts `record` in (or, with `-1`, out of) its writer's usage.
    fn note_use(&mut self, record: &Record, sign: isize) {
        let bucket = self.bucket(&record.key);
        let bytes = record_bytes(record);
        let usage = self.usage.entry(record.at.by.clone()).or_default();
        let step = |value: usize, by: usize| {
            if sign < 0 {
                value.saturating_sub(by)
            } else {
                value.saturating_add(by)
            }
        };
        usage.count = step(usage.count, 1);
        usage.bytes = step(usage.bytes, bytes);
        if let Some(bucket) = bucket {
            let held = usage.buckets.entry(bucket).or_default();
            *held = step(*held, 1);
        }
    }

    /// Whether `record`, this device's own edit, keeps its writer within
    /// every bound: it replaces the writer's record of the same key, if
    /// any. In a full family it may also take the place of the writer's
    /// oldest record there, when that one says nothing ([`says_nothing`]).
    /// Membership, and the records of a writer that does not stand yet
    /// (they wait), are not counted here.
    fn fits(&self, record: &Record) -> bool {
        let me = &record.at.by;
        if record.key.membership() || !self.is_member(me) {
            return true;
        }
        let usage = self.usage.get(me).cloned().unwrap_or_default();
        let old = self.records.get(&record.key).and_then(|slot| slot.get(me));
        let bucket = self.bucket(&record.key);
        let full = |old_count: usize| {
            bucket.is_some_and(|bucket| {
                let held = usage.buckets.get(&bucket).copied().unwrap_or(0);
                held.saturating_sub(old_count) >= self.bound(bucket)
            })
        };
        let old = match old {
            None if full(0) => self
                .oldest_in(me, bucket)
                .filter(|oldest| says_nothing(&oldest.value) && oldest.at < record.at),
            held => held,
        };
        let (old_count, old_bytes) = old.map_or((0, 0), |old| (1, record_bytes(old)));
        let count = usage.count.saturating_sub(old_count) + 1;
        let bytes = usage.bytes.saturating_sub(old_bytes) + record_bytes(record);
        let in_family = !full(old_count);
        let (per_writer, bytes_per_writer) = self.caps_of(&self.heavy, me);
        count <= per_writer && bytes <= bytes_per_writer && in_family
    }

    /// The record of `writer` in `bucket` that goes first when the bucket is
    /// over its bound: the order [`Household::settle`] lets them go in.
    fn oldest_in(&self, writer: &DeviceId, bucket: Option<usize>) -> Option<&Record> {
        self.data()
            .filter(|record| record.at.by == *writer && self.bucket(&record.key) == bucket)
            .min_by(|a, b| {
                a.at.cmp(&b.at)
                    .then(b.key.cmp(&a.key))
                    .then(b.sig.cmp(&a.sig))
            })
    }

    /// The writers that keep a heavy writer's bound: the first computer
    /// when it was admitted as a heavy kind, then each other device that
    /// stands and was admitted as one, oldest admission first, at most
    /// [`MAX_HEAVY`] in all. A function of who belongs alone.
    fn heavy_of(&self, ledger: &Ledger, first: &DeviceId) -> BTreeSet<DeviceId> {
        let heavy_kind = |kind: &str| self.trust.heavy.contains(&kind);
        let mut out = BTreeSet::new();
        if ledger
            .first
            .as_ref()
            .is_some_and(|own| heavy_kind(&own.kind))
        {
            out.insert(first.clone());
        }
        let mut others: Vec<(&Stamp, &DeviceId)> = ledger
            .admitted
            .iter()
            .filter(|(device, admission)| !ledger.gone(device) && heavy_kind(&admission.kind))
            .map(|(device, admission)| (&admission.at, device))
            .collect();
        others.sort();
        for (_, device) in others {
            if out.len() >= MAX_HEAVY {
                break;
            }
            out.insert(device.clone());
        }
        out
    }

    /// The records and bytes `writer` keeps at most.
    fn caps_of(&self, heavy: &BTreeSet<DeviceId>, writer: &DeviceId) -> (usize, usize) {
        if heavy.contains(writer) {
            (self.caps.heavy_per_writer, self.caps.heavy_bytes_per_writer)
        } else {
            (self.caps.per_writer, self.caps.bytes_per_writer)
        }
    }

    /// Keeps this device's own new data record at once, when it stands and
    /// no bound is near; false when a full merge must decide.
    fn keep_own(&mut self, record: &Record) -> bool {
        let me = &record.at.by;
        if !self.is_member(me) || record.key.membership() {
            return false;
        }
        let usage = self.usage.get(me).cloned().unwrap_or_default();
        let bucket = self.bucket(&record.key);
        let (per_writer, bytes_per_writer) = self.caps_of(&self.heavy, me);
        let simple = usage.count + 1 < per_writer
            && usage.bytes + record_bytes(record) < bytes_per_writer
            && bucket.is_none_or(|bucket| {
                usage.buckets.get(&bucket).copied().unwrap_or(0) < self.bound(bucket)
            });
        if !simple {
            return false;
        }
        let replaced = self
            .records
            .entry(record.key.clone())
            .or_default()
            .insert(me.clone(), record.clone());
        if let Some(old) = replaced {
            self.note_use(&old, -1);
        }
        self.note_use(record, 1);
        true
    }

    /// Which per-writer bound `key` counts under: None for a key this build
    /// knows; the index of the first family whose prefix it starts with;
    /// past the families, keys no one declared.
    fn bucket(&self, key: &Key) -> Option<usize> {
        let Key::Other(text) = key else {
            return None;
        };
        let families = self.trust.families;
        Some(
            families
                .iter()
                .position(|family| !family.prefix.is_empty() && text.starts_with(family.prefix))
                .unwrap_or(families.len()),
        )
    }

    /// The per-writer bound of `bucket` ([`Household::bucket`]).
    fn bound(&self, bucket: usize) -> usize {
        self.trust
            .families
            .get(bucket)
            .map_or(self.caps.other_per_writer, |family| family.per_writer)
    }

    /// The data records kept: those of writers that stand.
    fn data(&self) -> impl Iterator<Item = &Record> {
        self.records().filter(|record| !self.is_ledger(record))
    }

    /// The membership records kept, and gone devices' last names: who
    /// belongs, oldest first. At most [`MAX_LEDGER_RECORDS`] of at most
    /// [`MAX_LEDGER_BYTES`] in all.
    pub fn ledger(&self) -> Vec<&Record> {
        let mut out: Vec<&Record> = self
            .records()
            .filter(|record| self.is_ledger(record))
            .collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.key.cmp(&b.key)));
        out
    }

    /// The [`Part`] of who belongs: the count and SHA-256 of the
    /// membership records kept (the first computer's admissions and
    /// removals, and valid leaves), sorted by key text and writer, each as
    /// its key text, writer, stamp and signature, which covers its value.
    /// Two copies that agree on who belongs have the same one; names of
    /// gone devices are outside it. A hash, so no writer can choose its
    /// records to make another copy's sum.
    pub fn ledger_digest(&self) -> Part {
        hash_of(self.records().filter(|record| record.key.membership()))
    }

    /// The [`Part`] of gone devices' last names, apart from who belongs:
    /// a copy whose names differ is sent the names alone
    /// ([`Household::page_with`]), so they reach every copy without
    /// sending who belongs again.
    pub fn names_digest(&self) -> Part {
        hash_of(
            self.records()
                .filter(|record| !record.key.membership() && self.is_ledger(record)),
        )
    }

    /// The newest stamp kept of each writer that stands, over its data.
    pub fn seen(&self) -> Seen {
        let mut seen = Seen::default();
        for record in self.data() {
            let newest = seen
                .0
                .entry(record.at.by.clone())
                .or_insert_with(|| record.at.clone());
            if record.at > *newest {
                *newest = record.at.clone();
            }
        }
        seen
    }

    /// Each standing writer's [`Digest`] of the data kept here.
    pub fn digests(&self) -> Digests {
        let mut by_writer: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
        for record in self.data() {
            by_writer.entry(&record.at.by).or_default().push(record);
        }
        Digests(
            by_writer
                .into_iter()
                .map(|(writer, records)| (writer.clone(), digest_of(records.into_iter())))
                .collect(),
        )
    }

    /// Whose records go first in an exchange: the first computer's, this
    /// device's own, then every other writer's alike.
    fn rank(&self, writer: &DeviceId) -> u8 {
        if self.is_first(writer) {
            0
        } else if self.trust.signer.as_ref().map(Signer::id) == Some(writer) {
            1
        } else {
            2
        }
    }

    /// Deals each writer's records, in the order given, into at most
    /// `max_records` and `max_bytes` (one record more when a single record
    /// is larger and `whole` says so): the first computer's and this
    /// device's own first, then one of each other writer in turn, so a
    /// writer that floods takes no other's place.
    fn deal<'a>(
        &self,
        lists: BTreeMap<&DeviceId, Vec<&'a Record>>,
        max_records: usize,
        max_bytes: usize,
        whole: bool,
    ) -> Vec<&'a Record> {
        let mut turns: BTreeMap<u8, Vec<std::vec::IntoIter<&'a Record>>> = BTreeMap::new();
        for (writer, list) in lists {
            turns
                .entry(self.rank(writer))
                .or_default()
                .push(list.into_iter());
        }
        let mut page = Vec::new();
        let mut bytes = 0usize;
        for mut lists in turns.into_values() {
            while !lists.is_empty() {
                // A writer's records go in order: one that does not fit ends
                // its turns here, and the next exchange starts with it.
                lists.retain_mut(|list| {
                    let Some(record) = list.next() else {
                        return false;
                    };
                    let size = record_bytes(record);
                    let fits = bytes.saturating_add(size) <= max_bytes;
                    if page.len() >= max_records || !(fits || (whole && page.is_empty())) {
                        return false;
                    }
                    bytes = bytes.saturating_add(size);
                    page.push(record);
                    true
                });
            }
        }
        page
    }

    /// The [`Holds`] to send a device whose digests are `theirs`: for each
    /// writer whose data here differs from what it keeps, the ids of those
    /// kept here, at most [`MAX_HOLDS`] in all: the first computer's and
    /// this device's own first, then the writers with the fewest. One that
    /// does not fit is passed over, never those after it. None when no
    /// digest differs, or none is known.
    pub fn holds_for(&self, theirs: Option<&Digests>) -> Option<Holds> {
        let theirs = theirs?;
        let mine = self.digests();
        let mut holds = BTreeMap::new();
        let mut listed = 0usize;
        let mut writers: Vec<(&DeviceId, &Digest)> = mine.0.iter().collect();
        writers.sort_by_key(|(writer, digest)| (self.rank(writer), digest.n));
        for (writer, digest) in writers {
            let same = theirs
                .0
                .get(writer)
                .is_some_and(|their| their.n == digest.n && their.sum == digest.sum);
            if same || !theirs.0.contains_key(writer) {
                continue;
            }
            let ids: Vec<String> = self
                .data()
                .filter(|record| record.at.by == *writer)
                .filter_map(hold_id)
                .collect();
            if listed.saturating_add(ids.len()) > MAX_HOLDS {
                continue;
            }
            listed += ids.len();
            holds.insert(writer.clone(), ids);
        }
        (!holds.is_empty()).then_some(Holds(holds))
    }

    /// What to send a device that has seen `seen`, keeps data whose digests
    /// are `theirs`, membership whose part is `their_ledger` and gone
    /// devices' names whose part is `their_names` (and, when it knew this
    /// copy's, holds `holds`):
    ///
    /// 1. who belongs, whole, when its part differs or is not known (at most
    ///    [`MAX_LEDGER_BYTES`]); else gone devices' names alone, when theirs
    ///    differ;
    /// 2. data it has not seen, each writer's oldest first;
    /// 3. for each writer whose data it keeps otherwise though `seen` covers
    ///    it, those records again, less the ones it holds, at most half the
    ///    page. What the other side then holds, it lists, so the next
    ///    exchange sends the rest.
    ///
    /// In 2 and 3 the first computer's records and this device's own go
    /// first, then the other writers' in turn, one record each, so no writer
    /// starves another.
    ///
    /// The data stays within `limit` (records, bytes) less what the
    /// membership took (one record more when a single record is larger).
    /// Copies that agree send nothing.
    pub fn page_with(
        &self,
        seen: &Seen,
        theirs: Option<&Digests>,
        their_ledger: Option<&Part>,
        their_names: Option<&Part>,
        holds: Option<&Holds>,
        limit: (usize, usize),
    ) -> Vec<Record> {
        let (max_records, max_bytes) = limit;
        let mut page: Vec<Record> = Vec::new();
        let (mut count, mut bytes) = (0usize, 0usize);
        let whole = their_ledger != Some(&self.ledger_digest());
        let names = !whole && their_names != Some(&self.names_digest());
        if whole || names {
            for record in self
                .ledger()
                .into_iter()
                .filter(|record| whole || !record.key.membership())
            {
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(record_bytes(record));
                page.push(record.clone());
            }
        }
        let max_records = max_records.saturating_sub(count);
        let max_bytes = max_bytes.saturating_sub(bytes);
        let mut again: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
        if let Some(theirs) = theirs {
            let mut covered: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
            for record in self.data().filter(|record| seen.covers(&record.at)) {
                covered.entry(&record.at.by).or_default().push(record);
            }
            // By set: each record is looked up once, whatever the list's length.
            let held: BTreeMap<&DeviceId, HashSet<&str>> = holds
                .into_iter()
                .flat_map(|holds| &holds.0)
                .map(|(writer, ids)| (writer, ids.iter().map(String::as_str).collect()))
                .collect();
            let lacks = |writer: &DeviceId, record: &Record| {
                held.get(writer)
                    .is_none_or(|ids| hold_id(record).is_none_or(|id| !ids.contains(id.as_str())))
            };
            for (writer, lacked) in covered {
                // It holds none of this writer's: `seen` sends them all.
                let Some(their) = theirs.0.get(writer) else {
                    continue;
                };
                let mine = digest_of(lacked.iter().copied());
                if mine.n == their.n && mine.sum == their.sum {
                    continue;
                }
                again.insert(
                    writer,
                    lacked.into_iter().filter(|r| lacks(writer, r)).collect(),
                );
            }
        }
        let again = self.deal(again, max_records / 2, max_bytes / 2, false);
        let again_bytes: usize = again.iter().map(|record| record_bytes(record)).sum();
        page.extend(self.unseen(
            seen,
            max_records.saturating_sub(again.len()),
            max_bytes.saturating_sub(again_bytes),
        ));
        page.extend(again.into_iter().cloned());
        page
    }

    /// Everything a device that has seen `seen` lacks: who belongs, whole,
    /// then the data it has not seen, with this device's own that wait for
    /// its admission (the device it calls may be the one that admits it).
    pub fn since(&self, seen: &Seen) -> Vec<Record> {
        self.page_with(seen, None, None, None, None, (usize::MAX, usize::MAX))
    }

    /// The data a device that has seen `seen` lacks, each writer's oldest
    /// first, dealt out fairly ([`Household::deal`]) and cut to
    /// `max_records` and `max_bytes` (one record more when a single record
    /// is larger).
    fn unseen(&self, seen: &Seen, max_records: usize, max_bytes: usize) -> Vec<Record> {
        let me = self.trust.signer.as_ref().map(Signer::id);
        let own = |record: &Record| Some(&record.at.by) == me;
        let mut out: Vec<&Record> = self
            .data()
            .chain(self.waiting.iter().filter(|held| own(held)))
            .filter(|record| !seen.covers(&record.at))
            .collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.key.cmp(&b.key)));
        let mut lists: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
        for record in out {
            lists.entry(&record.at.by).or_default().push(record);
        }
        self.deal(lists, max_records, max_bytes, true)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Whether `record` waits here for its writer's admission.
    pub(crate) fn waits(&self, record: &Record) -> bool {
        self.waiting.iter().any(|held| held.same(record))
    }

    /// Whether this copy keeps `record` itself.
    pub(crate) fn holds(&self, record: &Record) -> bool {
        self.records
            .get(&record.key)
            .and_then(|slot| slot.get(&record.at.by))
            .is_some_and(|kept| kept.same(record))
    }

    /// The record that counts for `key`: the newest one that reads, of
    /// those [`Household::counted`] gives.
    fn current(&self, key: &Key) -> Option<&Record> {
        self.counted(key)
            .into_iter()
            .filter(|record| key.reads(&record.value))
            .reduce(|best, record| if record.beats(best) { record } else { best })
    }

    /// Whether `record`, kept, counts now: its writer stands, and a
    /// guarded runner names a device that stands.
    fn counts(&self, record: &Record) -> bool {
        if !self.is_member(&record.at.by) {
            return false;
        }
        if let Key::Runner(thing) = &record.key {
            if self.trust.guarded.contains(&thing.kind()) {
                return device_id(&record.value).is_some_and(|named| self.is_member(&named));
            }
        }
        true
    }

    /// The devices that belong now, by id: the first computer and every
    /// device admitted and not gone.
    pub fn devices(&self) -> Vec<Device> {
        let Some(first) = self.first() else {
            return Vec::new();
        };
        let mut ids: Vec<&DeviceId> = self
            .ledger
            .admitted
            .keys()
            .filter(|id| !self.ledger.gone(id))
            .collect();
        ids.push(first);
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .map(|id| {
                let field = |field| {
                    self.current(&Key::Device(id.clone(), field))
                        .map(|record| &record.value)
                };
                Device {
                    id: id.clone(),
                    name: name_text(field(DeviceField::Name)),
                    kind: self.admission(id).map(|admission| admission.kind.clone()),
                    abilities: field(DeviceField::Abilities)
                        .and_then(strings)
                        .unwrap_or_default()
                        .into_iter()
                        .collect(),
                    listen: field(DeviceField::Listen)
                        .and_then(strings)
                        .unwrap_or_default(),
                    label: field(DeviceField::Label).and_then(shown_label),
                }
            })
            .collect()
    }

    /// The device `id`, when it belongs now.
    pub fn device(&self, id: &DeviceId) -> Option<Device> {
        self.devices().into_iter().find(|device| device.id == *id)
    }

    /// The computer the first computer names to run `thing`, and where the
    /// thing goes when that one is away: what every device reads for a
    /// guarded thing ([`Trust::guarded`]). None when it named none.
    pub fn assignment(&self, thing: &Thing) -> Option<Assignment> {
        self.chosen_under(thing, |choice| choice).map(|(_, a)| a)
    }

    /// The computer that runs `thing` for `asker`'s own work, and where
    /// it goes when that one is away: the newest runner that `asker` or
    /// the first computer wrote, with that same writer's fallback. What
    /// another member wrote is only a suggestion ([`Household::suggestions`]).
    /// For a guarded thing, the first computer's alone. None when neither
    /// named one.
    pub fn assignment_for(&self, thing: &Thing, asker: &DeviceId) -> Option<Assignment> {
        self.counting(thing, asker).map(|(_, a)| a)
    }

    /// [`Household::assignment_for`], with its runner's record: whose choice
    /// it is.
    fn counting(&self, thing: &Thing, asker: &DeviceId) -> Option<(&Record, Assignment)> {
        let shared = self.chosen_under(thing, |choice| choice);
        if self.trust.guarded.contains(&thing.kind()) {
            return shared;
        }
        shared
            .into_iter()
            .chain(self.chosen_under(thing, |choice| choice.own(asker)))
            .reduce(|best, own| if own.0.beats(best.0) { own } else { best })
    }

    /// What each other member that stands chose for its own work on `thing`,
    /// newest first: for `asker`, a suggestion, never used until `asker`
    /// writes the same itself. None for a guarded thing.
    pub fn suggestions(&self, thing: &Thing, asker: &DeviceId) -> Vec<Suggestion> {
        if self.trust.guarded.contains(&thing.kind()) {
            return Vec::new();
        }
        let mut found: Vec<(&Record, Assignment)> = self
            .ledger
            .admitted
            .keys()
            .filter(|by| *by != asker)
            .filter_map(|by| self.chosen_under(thing, |choice| choice.own(by)))
            .collect();
        found.sort_by(|a, b| b.0.at.cmp(&a.0.at));
        found
            .into_iter()
            .map(|(record, assignment)| Suggestion {
                by: record.at.by.clone(),
                assignment,
            })
            .collect()
    }

    /// The runner of `thing` and its fallback, under the keys `whose` makes
    /// of the first computer's, with the runner's record.
    fn chosen_under(
        &self,
        thing: &Thing,
        whose: impl Fn(Key) -> Key,
    ) -> Option<(&Record, Assignment)> {
        let record = self.current(&whose(Key::Runner(thing.clone())))?;
        let fallback = self
            .value(&whose(Key::Fallback(thing.clone())))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        let assignment = Assignment {
            thing: thing.clone(),
            runner: device_id(&record.value)?,
            fallback,
        };
        Some((record, assignment))
    }

    /// `key` as `by` writes it for its own work: the first computer's
    /// choices count for every device; any other device's are its own
    /// ([`Key::own`]).
    pub fn mine(&self, key: Key, by: &DeviceId) -> Key {
        if self.is_first(by) {
            key
        } else {
            key.own(by)
        }
    }

    /// The value that counts for `key`, by the rules every reader here
    /// uses: the newest record that reads, from a writer that stands, about
    /// a device that stands. For a key an application adds
    /// ([`Key::Other`]), this is how it reads its own records back.
    pub fn value(&self, key: &Key) -> Option<&Value> {
        self.current(key).map(|record| &record.value)
    }

    /// Every writer's record for `key` that counts now, oldest first: each
    /// writer's newest, from a writer that stands, whatever its value's
    /// shape. For an application whose rule for a key of its own
    /// ([`Key::Other`]) is not "the newest wins": it reads them all and
    /// picks. Membership is read by [`Household::is_member`], never here.
    pub fn counted(&self, key: &Key) -> Vec<&Record> {
        if let Key::Device(device, _) = key {
            if !self.is_member(device) {
                return Vec::new();
            }
        }
        if key.membership() {
            return Vec::new();
        }
        let mut out: Vec<&Record> = self
            .records
            .get(key)
            .map(|slot| slot.values().filter(|record| self.counts(record)).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.sig.cmp(&b.sig)));
        out
    }

    /// [`Household::counted`], each as its writer's proven word: every record kept
    /// here was checked on its way in.
    pub fn proven(&self, key: &Key) -> Vec<Proven> {
        let Some(root) = &self.trust.root else {
            return Vec::new();
        };
        self.counted(key)
            .into_iter()
            .map(|record| Proven::kept(root.id(), record.clone()))
            .collect()
    }

    /// The usual order of computers for `asker`'s own work: the newest that
    /// `asker` or the first computer wrote; empty when neither did.
    pub fn usual(&self, asker: &DeviceId) -> Vec<DeviceId> {
        self.current(&Key::Usual)
            .into_iter()
            .chain(self.current(&Key::Usual.own(asker)))
            .reduce(|best, record| if record.beats(best) { record } else { best })
            .and_then(|record| device_ids(&record.value))
            .unwrap_or_default()
    }

    /// Whether `by` lets its own work on `thing` go to `to`: the choice that
    /// counts for that thing now is `by`'s own, and names `to` as its runner,
    /// in its fallback order, or in `by`'s usual order when it falls back to
    /// that. What the first computer chose is no word of `by`'s, and what
    /// `by` chose before says nothing once another choice counts. A device's
    /// work always goes to itself.
    pub fn sends_for(&self, thing: &Thing, by: &DeviceId, to: &DeviceId) -> bool {
        if by == to {
            return true;
        }
        if !self.is_member(to) || !self.is_member(by) {
            return false;
        }
        self.counting(thing, by).is_some_and(|(record, chosen)| {
            record.at.by == *by
                && (chosen.runner == *to
                    || match chosen.fallback {
                        Fallback::None => false,
                        Fallback::Usual => self.usual(by).contains(to),
                        Fallback::Order(order) => order.contains(to),
                    })
        })
    }

    /// Whether `by` lets `to` start work on it. A device needs no grant
    /// to start work on itself.
    pub fn granted(&self, by: &DeviceId, to: &DeviceId) -> bool {
        if by == to {
            return true;
        }
        if !self.is_member(to) || !self.is_member(by) {
            return false;
        }
        self.current(&Key::Grant {
            by: by.clone(),
            to: to.clone(),
        })
        .is_some_and(|record| record.value == Value::Bool(true))
    }
}

/// Whether `record` is no word of the first computer on who belongs, or is
/// one it wrote in its time as the first that goes on now.
fn in_its_time(record: &Record, root: &Root) -> bool {
    let Key::Device(device, field) = &record.key else {
        return true;
    };
    match field {
        DeviceField::Joined => {
            admit(&record.value).is_some_and(|admit| admit.run.unwrap_or_default() == root.run())
        }
        // A leave says no time: it is for good, whoever is first.
        DeviceField::Removed if *device == record.at.by => record.value == Value::Bool(true),
        DeviceField::Removed => removal(&record.value) == Some(root.run()),
        _ => true,
    }
}

/// `value` for `key` as `me` writes it now: an admission and a removal by
/// the first computer name its time as the first; any other as it is.
fn timed(key: &Key, value: Value, me: &DeviceId, root: &Root) -> Value {
    let run = root.run();
    if me != root.first() {
        return value;
    }
    match (key, value) {
        (Key::Device(_, DeviceField::Joined), Value::Object(mut members)) => {
            members.remove("run");
            if !run.is_empty() {
                members.insert("run".into(), Value::from(run));
            }
            Value::Object(members)
        }
        (Key::Device(_, DeviceField::Removed), Value::Bool(true)) if !run.is_empty() => {
            serde_json::json!({ "run": run })
        }
        (_, value) => value,
    }
}

/// Why a membership record is refused for its shape, if it is: its value
/// reads and is short, and an admission names an id that is a key.
fn membership_shape(key: &Key, value: &Value) -> Option<Refused> {
    let Key::Device(device, field @ (DeviceField::Joined | DeviceField::Removed)) = key else {
        return None;
    };
    if !key.reads(value) {
        return Some(Refused::Shape);
    }
    if value.to_string().len() > MAX_LEDGER_VALUE_BYTES {
        return Some(Refused::TooLong);
    }
    if *field == DeviceField::Joined && device.key().is_none() {
        return Some(Refused::Shape);
    }
    None
}

/// Whether a value says nothing: `null` or an empty text, which an
/// application writes to take back what a key said. In a full family the
/// writer's oldest such record gives its place to a new one; a record that
/// says something never does.
fn says_nothing(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(str::is_empty)
}

/// A record as one, whoever passed it on.
type Identity = (Key, Stamp, Option<String>);

fn identity(record: &Record) -> Identity {
    (record.key.clone(), record.at.clone(), record.sig.clone())
}

/// The [`Digest`] of `records`.
fn digest_of<'a>(records: impl Iterator<Item = &'a Record>) -> Digest {
    let (mut n, mut sum) = (0u32, 0u128);
    for record in records {
        let part = record
            .sig
            .as_deref()
            .and_then(hushall_auth::unb64)
            .and_then(|bytes| {
                bytes
                    .get(..16)
                    .and_then(|head| <[u8; 16]>::try_from(head).ok())
            })
            .map_or(0, u128::from_be_bytes);
        n = n.saturating_add(1);
        sum = sum.wrapping_add(part);
    }
    Digest {
        n,
        sum: format!("{sum:032x}"),
    }
}

/// The count and SHA-256 of `records`, sorted by key text and writer, each
/// as its key text, writer, stamp and signature, which covers its value.
fn hash_of<'a>(records: impl Iterator<Item = &'a Record>) -> Part {
    let mut list: Vec<(String, &Record)> = records
        .map(|record| (record.key.to_string(), record))
        .collect();
    list.sort_by(|a, b| (&a.0, &a.1.at.by).cmp(&(&b.0, &b.1.at.by)));
    let mut input = Vec::new();
    let part = |input: &mut Vec<u8>, bytes: &[u8]| {
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        input.extend_from_slice(&length.to_be_bytes());
        input.extend_from_slice(bytes);
    };
    for (key, record) in &list {
        part(&mut input, key.as_bytes());
        part(&mut input, record.at.by.as_str().as_bytes());
        input.extend_from_slice(&record.at.wall_ms.to_be_bytes());
        input.extend_from_slice(&record.at.n.to_be_bytes());
        part(
            &mut input,
            record.sig.as_deref().unwrap_or_default().as_bytes(),
        );
    }
    let hash = hushall_auth::sha256(&input);
    Part {
        n: u32::try_from(list.len()).unwrap_or(u32::MAX),
        sum: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
    }
}

/// The id a record goes by in [`Holds`]: the start of its signature.
fn hold_id(record: &Record) -> Option<String> {
    record
        .sig
        .as_deref()
        .map(|sig| sig.chars().take(HOLD_CHARS).collect())
}

/// Whether every number in `value` is a whole number that fits 64 bits:
/// the numbers every build parses and writes back alike.
fn whole_numbers(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.is_i64() || number.is_u64(),
        Value::Array(items) => items.iter().all(whole_numbers),
        Value::Object(members) => members.values().all(whole_numbers),
        Value::Null | Value::Bool(_) | Value::String(_) => true,
    }
}

/// The bytes `record` takes as JSON.
pub(crate) fn record_bytes(record: &Record) -> usize {
    serde_json::to_vec(record)
        .map(|bytes| bytes.len())
        .unwrap_or(0)
}

/// A value as compact JSON text, which orders values that tie on a stamp.
fn json_text(value: &Value) -> String {
    value.to_string()
}

/// The name a value holds, when it is one to show: the one place that
/// decides it, for every reader of a device's name.
fn name_text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|name| readable_name(name))
        .map(str::to_owned)
}

/// A character a name may not hold: a control character (a line break, a
/// tab), a line or paragraph separator, or a mark that turns the direction
/// of the text around it, which could make one name read as another.
pub fn hidden_in_a_name(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// Whether a name another device sent can be shown: trimmed already, 1 to
/// [`MAX_NAME_CHARS`] characters, one line of visible text.
pub fn readable_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(hidden_in_a_name)
}

#[cfg(test)]
mod tests;

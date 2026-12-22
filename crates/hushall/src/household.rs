//! The household record: which devices exist, what each says about itself,
//! which computer runs each thing, and who may ask whom.
//!
//! Every device keeps a full copy. Copies merge by themselves, with no device
//! in charge: each [`Record`] sets one [`Key`] and carries its [`Stamp`], and
//! for each key the newest valid record wins. The merge is commutative,
//! associative and idempotent, so devices that have seen the same records
//! agree, whatever order the records came in.
//!
//! The rules:
//!
//! - A device alone writes its own name, kind, abilities and addresses, and
//!   the grants it gives. A record that breaks this is refused at the merge.
//! - Removing a device is for good. Records about a removed device are
//!   ignored, and so is anything it wrote after it was removed. Pairing it
//!   again gives it a new id.
//! - A value of the wrong shape is kept and passed on (a later build may
//!   read it) but never read here: the newest record that reads wins.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DeviceId, Hlc, Stamp, Thing};

/// Bytes a record's value may take as JSON.
pub const MAX_VALUE_BYTES: usize = 4096;
/// Bytes a key may take as text.
pub const MAX_KEY_BYTES: usize = 320;

/// What a device says about itself, or what others say of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceField {
    /// It belongs to the household. Written by the device that paired it,
    /// or by the first device for itself. Value: `true`.
    Joined,
    /// The name its person chose. Its own. Value: a string.
    Name,
    /// The application's word for what it is. Its own. Value: a string.
    Kind,
    /// What it can do, in the application's words. Its own. Value: strings.
    Abilities,
    /// Where it listens, in the application's words. Its own. Value: strings.
    Listen,
    /// It left the household for good. Value: `true`.
    Removed,
    /// What another device calls it until it says itself: written by the
    /// device that paired it, for a device that does not take part in the
    /// household yet. Value: a [`Label`].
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

    /// Whether only the device itself may write it.
    fn own(self) -> bool {
        matches!(
            self,
            Self::Name | Self::Kind | Self::Abilities | Self::Listen
        )
    }
}

/// What one record sets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A fact about one device.
    Device(DeviceId, DeviceField),
    /// The computer that runs a thing. Value: a device id.
    Runner(Thing),
    /// Where a thing goes when its runner is away. Value: a [`Fallback`].
    Fallback(Thing),
    /// The person's usual order of computers, for things that use it.
    /// Value: device ids.
    Usual,
    /// Whether `by` lets `to` start work on it. Only `by` writes it.
    /// Value: `true` or `false`.
    Grant {
        /// The device that runs the work.
        by: DeviceId,
        /// The device that may ask.
        to: DeviceId,
    },
    /// A key this build does not know: kept and passed on, never read.
    Other(String),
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
            ["grant", by, to] => device(by)
                .zip(device(to))
                .map(|(by, to)| Self::Grant { by, to }),
            _ => None,
        };
        Some(known.unwrap_or_else(|| Self::Other(text.to_owned())))
    }

    /// Whether `writer` may write this key.
    pub fn writable_by(&self, writer: &DeviceId) -> bool {
        match self {
            Self::Device(device, field) => !field.own() || device == writer,
            Self::Grant { by, .. } => by == writer,
            Self::Runner(_) | Self::Fallback(_) | Self::Usual | Self::Other(_) => true,
        }
    }

    /// Whether `value` has the shape this key reads.
    pub fn reads(&self, value: &Value) -> bool {
        match self {
            Self::Device(_, DeviceField::Joined | DeviceField::Removed) => {
                *value == Value::Bool(true)
            }
            Self::Device(_, DeviceField::Name | DeviceField::Kind) => value.is_string(),
            Self::Device(_, DeviceField::Abilities | DeviceField::Listen) => {
                strings(value).is_some()
            }
            Self::Device(_, DeviceField::Label) => label(value).is_some(),
            Self::Runner(_) => device_id(value).is_some(),
            Self::Fallback(_) => serde_json::from_value::<Fallback>(value.clone()).is_ok(),
            Self::Usual => device_ids(value).is_some(),
            Self::Grant { .. } => value.is_boolean(),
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
            Self::Grant { by, to } => write!(f, "grant/{by}/{to}"),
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

/// What a device that paired another calls it ([`DeviceField::Label`]),
/// until that device names itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The name it was paired under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The application's word for what it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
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

/// One edit to the household: a key, its new value, and when and by whom.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// What it sets.
    pub key: Key,
    /// The new value.
    pub value: Value,
    /// When, and by whom.
    pub at: Stamp,
}

impl Record {
    /// Whether it beats `other`, a record of the same key and writer: the
    /// later stamp wins, and between equal stamps (which only a faulty
    /// writer makes) the value that sorts last as JSON text, so every device
    /// keeps the same one.
    fn beats(&self, other: &Record) -> bool {
        match self.at.cmp(&other.at) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => json_text(&self.value) > json_text(&other.value),
        }
    }
}

/// A device that will not take a record or an edit, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The writer may not write this key: another device's own field, or a
    /// grant given in another device's name.
    #[error("only the device itself writes this")]
    NotYours,
    /// The value is longer than [`MAX_VALUE_BYTES`].
    #[error("the value is too long")]
    TooLong,
    /// The value has the wrong shape for its key.
    #[error("the value has the wrong shape")]
    Shape,
    /// The writer was removed from the household.
    #[error("this device was removed")]
    WriterRemoved,
    /// The edit is about a device that was removed.
    #[error("that device was removed")]
    AboutRemoved,
}

/// What a merge did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Records that are new here: save them, and they are passed on.
    pub kept: Vec<Record>,
    /// Records refused, with why.
    pub refused: Vec<(Record, Refused)>,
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

/// One device as the household sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Its id.
    pub id: DeviceId,
    /// The name its person chose, if any.
    pub name: Option<String>,
    /// The application's word for what it is, if it said.
    pub kind: Option<String>,
    /// What it says it can do.
    pub abilities: BTreeSet<String>,
    /// Where it says it listens.
    pub listen: Vec<String>,
    /// What the device that paired it calls it, when one did.
    pub label: Option<Label>,
}

impl Device {
    /// The name to show: its own, else the one it was paired under.
    pub fn shown_name(&self) -> Option<&str> {
        self.name
            .as_deref()
            .or_else(|| self.label.as_ref()?.name.as_deref())
    }

    /// What it is: its own word, else the one it was paired as.
    pub fn shown_kind(&self) -> Option<&str> {
        self.kind
            .as_deref()
            .or_else(|| self.label.as_ref()?.kind.as_deref())
    }
}

/// The household record. See the module's notes for its rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Household {
    /// For each key, each writer's newest record. Keeping every writer's
    /// (not only the winner) lets a removal hide what the removed device
    /// wrote and bring back what was there before.
    records: BTreeMap<Key, BTreeMap<DeviceId, Record>>,
}

impl Household {
    /// A household with no records.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every record kept, in key order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values().flat_map(BTreeMap::values)
    }

    /// Takes in records from another device or from storage. Commutative,
    /// associative and idempotent: the order and grouping records arrive in
    /// never changes the result.
    pub fn merge(&mut self, incoming: impl IntoIterator<Item = Record>) -> Merged {
        let mut merged = Merged::default();
        for record in incoming {
            if !record.key.writable_by(&record.at.by) {
                merged.refused.push((record, Refused::NotYours));
                continue;
            }
            if record.value.to_string().len() > MAX_VALUE_BYTES {
                merged.refused.push((record, Refused::TooLong));
                continue;
            }
            let slot = self.records.entry(record.key.clone()).or_default();
            match slot.get(&record.at.by) {
                Some(kept) if !record.beats(kept) => {}
                _ => {
                    slot.insert(record.at.by.clone(), record.clone());
                    merged.kept.push(record);
                }
            }
        }
        merged
    }

    /// Makes an edit as `me` at wall time `now_ms` and keeps it. Returns the
    /// record to send on.
    pub fn write(
        &mut self,
        me: &DeviceId,
        hlc: &mut Hlc,
        now_ms: u64,
        key: Key,
        value: Value,
    ) -> Result<Record, Refused> {
        if !key.writable_by(me) {
            return Err(Refused::NotYours);
        }
        if !key.reads(&value) {
            return Err(Refused::Shape);
        }
        if value.to_string().len() > MAX_VALUE_BYTES {
            return Err(Refused::TooLong);
        }
        let removed = self.removals();
        if removed.contains_key(me) {
            return Err(Refused::WriterRemoved);
        }
        let about_removed = match &key {
            Key::Device(device, _) => removed.contains_key(device),
            Key::Grant { to, .. } => removed.contains_key(to),
            Key::Runner(_) => device_id(&value).is_some_and(|d| removed.contains_key(&d)),
            Key::Fallback(_) | Key::Usual | Key::Other(_) => false,
        };
        if about_removed {
            return Err(Refused::AboutRemoved);
        }
        // Whatever the caller's clock says, this edit beats the last one
        // this device made to the key.
        if let Some(kept) = self.records.get(&key).and_then(|slot| slot.get(me)) {
            hlc.observe(&kept.at);
        }
        let record = Record {
            key,
            value,
            at: hlc.stamp(now_ms, me),
        };
        self.merge([record.clone()]);
        Ok(record)
    }

    /// The newest stamp kept from each writer.
    pub fn seen(&self) -> Seen {
        let mut seen = Seen::default();
        for record in self.records() {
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

    /// The records a device that has seen `seen` lacks.
    pub fn since(&self, seen: &Seen) -> Vec<Record> {
        self.records()
            .filter(|record| !seen.covers(&record.at))
            .cloned()
            .collect()
    }

    /// Each removed device, with the stamp of its removal. Removals are
    /// taken oldest first; one made by a device already removed by then does
    /// not count, so two devices that remove each other leave the earlier
    /// removal standing.
    fn removals(&self) -> BTreeMap<DeviceId, Stamp> {
        let mut removals: Vec<&Record> = self
            .records
            .iter()
            .filter(|(key, _)| matches!(key, Key::Device(_, DeviceField::Removed)))
            .flat_map(|(_, slot)| slot.values())
            .filter(|record| record.key.reads(&record.value))
            .collect();
        removals.sort_by(|a, b| a.at.cmp(&b.at));
        let mut removed = BTreeMap::new();
        for record in removals {
            let Key::Device(device, _) = &record.key else {
                continue;
            };
            if removed.contains_key(&record.at.by) || removed.contains_key(device) {
                continue;
            }
            removed.insert(device.clone(), record.at.clone());
        }
        removed
    }

    /// The record that counts for `key`: the newest one that reads, from
    /// a writer not removed by then, about no removed device.
    fn current(&self, key: &Key, removed: &BTreeMap<DeviceId, Stamp>) -> Option<&Record> {
        if let Key::Device(device, field) = key {
            if *field != DeviceField::Removed && removed.contains_key(device) {
                return None;
            }
        }
        self.records
            .get(key)?
            .values()
            .filter(|record| key.reads(&record.value))
            .filter(|record| {
                removed
                    .get(&record.at.by)
                    .is_none_or(|gone| record.at <= *gone)
            })
            .fold(None, |best: Option<&Record>, record| match best {
                Some(best) if !record.beats(best) => Some(best),
                _ => Some(record),
            })
    }

    /// Whether `device` was removed from the household.
    pub fn is_removed(&self, device: &DeviceId) -> bool {
        self.removals().contains_key(device)
    }

    /// Whether `device` belongs to the household now: it joined and was
    /// not removed.
    pub fn is_member(&self, device: &DeviceId) -> bool {
        let removed = self.removals();
        self.current(&Key::Device(device.clone(), DeviceField::Joined), &removed)
            .is_some()
    }

    /// The devices that belong to the household now, by id.
    pub fn devices(&self) -> Vec<Device> {
        let removed = self.removals();
        let joined: BTreeSet<&DeviceId> = self
            .records
            .keys()
            .filter_map(|key| match key {
                Key::Device(id, DeviceField::Joined) => Some(id),
                _ => None,
            })
            .collect();
        joined
            .into_iter()
            .filter(|id| {
                self.current(&Key::Device((*id).clone(), DeviceField::Joined), &removed)
                    .is_some()
            })
            .map(|id| {
                let field = |field| {
                    self.current(&Key::Device(id.clone(), field), &removed)
                        .map(|record| &record.value)
                };
                let text = |field| field_text(field);
                Device {
                    id: id.clone(),
                    name: text(field(DeviceField::Name)),
                    kind: text(field(DeviceField::Kind)),
                    abilities: field(DeviceField::Abilities)
                        .and_then(strings)
                        .unwrap_or_default()
                        .into_iter()
                        .collect(),
                    listen: field(DeviceField::Listen)
                        .and_then(strings)
                        .unwrap_or_default(),
                    label: field(DeviceField::Label).and_then(label),
                }
            })
            .collect()
    }

    /// The device `id`, when it belongs to the household now.
    pub fn device(&self, id: &DeviceId) -> Option<Device> {
        self.devices().into_iter().find(|device| device.id == *id)
    }

    /// The computer that runs `thing` and where it goes when that one is
    /// away; None when no device named a runner.
    pub fn assignment(&self, thing: &Thing) -> Option<Assignment> {
        let removed = self.removals();
        let runner = device_id(&self.current(&Key::Runner(thing.clone()), &removed)?.value)?;
        let fallback = self
            .current(&Key::Fallback(thing.clone()), &removed)
            .and_then(|record| serde_json::from_value(record.value.clone()).ok())
            .unwrap_or_default();
        Some(Assignment {
            thing: thing.clone(),
            runner,
            fallback,
        })
    }

    /// The value that counts for `key`, by the rules every reader here
    /// uses: the newest record that reads, from a writer not removed by
    /// then, about no removed device. For a key an application adds
    /// ([`Key::Other`]), this is how it reads its own records back.
    pub fn value(&self, key: &Key) -> Option<&Value> {
        self.current(key, &self.removals())
            .map(|record| &record.value)
    }

    /// The person's usual order of computers; empty when not set.
    pub fn usual(&self) -> Vec<DeviceId> {
        self.current(&Key::Usual, &self.removals())
            .and_then(|record| device_ids(&record.value))
            .unwrap_or_default()
    }

    /// Whether `by` lets `to` start work on it. A device needs no grant
    /// to start work on itself.
    pub fn granted(&self, by: &DeviceId, to: &DeviceId) -> bool {
        if by == to {
            return true;
        }
        let removed = self.removals();
        if removed.contains_key(to) || removed.contains_key(by) {
            return false;
        }
        self.current(
            &Key::Grant {
                by: by.clone(),
                to: to.clone(),
            },
            &removed,
        )
        .is_some_and(|record| record.value == Value::Bool(true))
    }
}

/// A value as compact JSON text, which orders values that tie on a stamp.
fn json_text(value: &Value) -> String {
    value.to_string()
}

fn field_text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

#[cfg(test)]
mod tests;

//! The household record: which devices exist, what each says about itself,
//! which computer runs each thing, and who may ask whom.
//!
//! Every device keeps a full copy. Copies merge by themselves, with no device
//! in charge: each [`Record`] sets one [`Key`] and carries its [`Stamp`] and
//! its writer's signature, and for each key the newest valid record wins.
//! The merge is commutative, associative and idempotent, so devices that
//! have seen the same records agree, whatever order the records came in.
//!
//! The rules:
//!
//! - Every record is signed by the device that wrote it ([`crate::sign`]).
//!   A record counts only when its writer was admitted and the key it was
//!   admitted with checks the signature. A device that passes records on
//!   needs no trust.
//! - Admission is the root of trust. The household's first device admits
//!   itself; every other device is admitted, with its key and its kind, by
//!   a device already admitted that may admit others (the computer its
//!   person clicked Allow on). A device that joins learns the first
//!   device's key over the link its person allowed ([`Trust::root`]).
//! - A device alone writes its own name, abilities and addresses, and the
//!   grants it gives; only the device that admitted another labels it. Its
//!   kind is the kind it was admitted as. A record that breaks a rule does
//!   not count.
//! - A record counts only from its writer's admission on (give or take
//!   [`ADMIT_SLACK_MS`], so the first exchange's own records count).
//! - Removing a device is for good. A removal counts only when its writer
//!   was admitted and not removed when it wrote it. Two devices that remove
//!   each other are both removed. A removed device's key is never admitted
//!   again; pairing it again gives it a new id and key. Records about a
//!   removed device are ignored, and so is anything it wrote after it was
//!   removed.
//! - No record locks the last device out: when every device that may admit
//!   others would be removed, the one admitted first stays.
//! - A value of the wrong shape is kept and passed on (a later build may
//!   read it) but never read here: the newest record that reads wins.
//! - Bounds: [`MAX_MEMBERS`] admissions count; each writer keeps at most
//!   [`MAX_OTHER_PER_WRITER`] keys this build does not know, and at most
//!   its family's own bound of keys in a family the application declares
//!   ([`Family`], [`Trust::families`]); past
//!   [`MAX_RECORDS`] records in all, each writer's oldest go first, fairly
//!   (admissions and removals are never dropped).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sign::{signed_by, well_signed};
use crate::{DeviceId, Hlc, PublicKey, Signer, Stamp, Thing, Trust};

/// Bytes a record's value may take as JSON.
pub const MAX_VALUE_BYTES: usize = 4096;
/// Bytes a key may take as text.
pub const MAX_KEY_BYTES: usize = 320;
/// Characters a kind may take in an admission.
pub const MAX_KIND_CHARS: usize = 64;
/// Admissions that count: the household's devices over its whole life,
/// removed ones included.
pub const MAX_MEMBERS: usize = 128;
/// Records under keys this build does not know ([`Key::Other`]) kept from
/// one writer; its newest win.
pub const MAX_OTHER_PER_WRITER: usize = 64;
/// Records kept in all, besides admissions and removals. Past it, the
/// writer with the most loses its oldest first.
pub const MAX_RECORDS: usize = 4096;
/// A family of keys an application declares as its own: the [`Key::Other`]
/// texts that start with `prefix`. Its records are kept up to
/// `per_writer` from each writer (its newest win), instead of the
/// [`MAX_OTHER_PER_WRITER`] kept of keys no one declared, and they still
/// count toward [`MAX_RECORDS`]. The application passes its families in
/// [`Trust::families`]; a key in no family stays capped as unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// The start of every key text in the family.
    pub prefix: &'static str,
    /// Records in the family kept from one writer.
    pub per_writer: usize,
}

/// How long before its writer's admission a record may be stamped and
/// still count: a device's first records are stamped by its own clock just
/// before the computer it joins admits it.
pub const ADMIT_SLACK_MS: u64 = 120_000;
/// Records a copy holds in memory while it cannot check them yet (their
/// writer's admission has not come).
const MAX_PENDING: usize = 4096;
/// Keys one device can be named with, by admissions of it, that are tried.
const MAX_KEYS_PER_DEVICE: usize = 4;

/// What a device says about itself, or what others say of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceField {
    /// It belongs to the household: its admission. Written by a device
    /// already admitted that may admit others, the one its person allowed it
    /// on, or by the household's first device for itself. Value: an
    /// [`Admit`], which fixes its key and kind for good.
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
    /// It left the household for good. Value: `true`.
    Removed,
    /// What another device calls it until it says itself: written only by
    /// the device that admitted it. Value: a [`Label`].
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

    /// Whether `writer` may write this key, by the rules that need nothing
    /// but the key: a device's own fields only by itself, a grant only by
    /// its giver, no device removes itself, and only the household's first
    /// device (`root`) admits itself. Who may admit or label another, and
    /// whether the writer belongs, the household decides from its records.
    pub fn writable_by(&self, writer: &DeviceId) -> bool {
        self.writable(writer, None)
    }

    fn writable(&self, writer: &DeviceId, root: Option<&DeviceId>) -> bool {
        match self {
            Self::Device(device, DeviceField::Joined) => {
                device != writer || root.is_none_or(|root| root == writer)
            }
            Self::Device(device, DeviceField::Removed) => device != writer,
            Self::Device(device, field) => !field.own() || device == writer,
            Self::Grant { by, .. } => by == writer,
            Self::Runner(_) | Self::Fallback(_) | Self::Usual | Self::Other(_) => true,
        }
    }

    /// Whether the household's ledger of who belongs reads this key.
    fn ledger(&self) -> bool {
        matches!(
            self,
            Self::Device(_, DeviceField::Joined | DeviceField::Removed)
        )
    }

    /// Whether `value` has the shape this key reads.
    pub fn reads(&self, value: &Value) -> bool {
        match self {
            Self::Device(_, DeviceField::Joined) => admit(value).is_some(),
            Self::Device(_, DeviceField::Removed) => *value == Value::Bool(true),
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

fn admit(value: &Value) -> Option<Admit> {
    let admit: Admit = serde_json::from_value(value.clone()).ok()?;
    let kind_ok = !admit.kind.is_empty() && admit.kind.chars().count() <= MAX_KIND_CHARS;
    kind_ok.then_some(admit)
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

/// A device's admission, as its [`DeviceField::Joined`] record says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admit {
    /// The public half of the key it signs its records with. None only for
    /// a device listed before it took part: it can write nothing until the
    /// device that admitted it admits it again with its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PublicKey>,
    /// The application's word for what it is ("mac", "iphone"), fixed here.
    pub kind: String,
    /// Whether it may admit other devices (a computer its person can click
    /// Allow on).
    #[serde(default)]
    pub admits: bool,
}

/// A device's place in the household, as the ledger of admissions found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admission {
    /// The key its records must be signed with; None while it has none.
    pub key: Option<PublicKey>,
    /// What it is, as it was admitted.
    pub kind: String,
    /// Whether it may admit others.
    pub admits: bool,
    /// The device that admitted it (itself, for the first device).
    pub by: DeviceId,
    /// When.
    pub at: Stamp,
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
    /// base64. Builds from before signatures send none; such a record is
    /// not taken.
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
    /// The writer may not write this key: another device's own field, a
    /// grant given in another device's name, a device removing or admitting
    /// itself, or an admission or label by a device that may not give it.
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
    /// The record carries no signature of the right shape, or this copy
    /// has no key to sign with.
    #[error("the record is not signed")]
    Unsigned,
    /// The record is stamped further back than the newest this device has
    /// from its writer allows ([`crate::MAX_AHEAD_MS`]).
    #[error("the record is stamped too far back")]
    Backdated,
}

/// What a merge did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Records that are new here: save them, and they are passed on.
    pub kept: Vec<Record>,
    /// Records refused, with why.
    pub refused: Vec<(Record, Refused)>,
    /// Records that wait in memory: they cannot be checked until their
    /// writer's admission comes.
    pub waiting: usize,
    /// Records kept before that are no longer kept (a bound was reached,
    /// or what made them count changed): forget them, by key and writer.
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
    /// What the device that admitted it calls it, when it did.
    pub label: Option<Label>,
}

impl Device {
    /// The name to show: its own, else the one it was paired under.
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

/// A record kept, with the key that checked its signature.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    record: Record,
    signer: PublicKey,
}

/// Who belongs, read from the admissions and removals in stamp order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    /// Every device admitted, removed ones too.
    admitted: BTreeMap<DeviceId, Admission>,
    /// Each removed device, with when.
    removed: BTreeMap<DeviceId, Stamp>,
}

/// The bounds a copy keeps to; tests shrink them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caps {
    members: usize,
    other_per_writer: usize,
    records: usize,
    pending: usize,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            members: MAX_MEMBERS,
            other_per_writer: MAX_OTHER_PER_WRITER,
            records: MAX_RECORDS,
            pending: MAX_PENDING,
        }
    }
}

/// The household record. See the module's notes for its rules.
#[derive(Clone, Debug, Default)]
pub struct Household {
    /// For each key, each writer's newest record that counts or may count.
    /// Keeping every writer's (not only the winner) lets a removal hide
    /// what the removed device wrote and bring back what was there before.
    records: BTreeMap<Key, BTreeMap<DeviceId, Kept>>,
    /// Records that cannot be checked yet; never saved or passed on, except
    /// this device's own.
    pending: Vec<Record>,
    trust: Trust,
    ledger: Ledger,
    caps: Caps,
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
    fn with_caps(mut self, members: usize, other: usize, records: usize) -> Self {
        self.caps = Caps {
            members,
            other_per_writer: other,
            records,
            pending: MAX_PENDING,
        };
        self
    }

    /// What this copy trusts, and how it signs.
    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// Every record kept, in key order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| &kept.record)
    }

    /// Takes in records from another device or from storage. Commutative,
    /// associative and idempotent: the order and grouping records arrive in
    /// never changes the result (while fewer than a few thousand wait for
    /// an admission that has not come).
    pub fn merge(&mut self, incoming: impl IntoIterator<Item = Record>) -> Merged {
        let root = self.trust.root.as_ref().map(|root| root.id.clone());
        let mut merged = Merged::default();
        let mut fresh = Vec::new();
        for record in incoming {
            let refusal = if !well_signed(&record) {
                Some(Refused::Unsigned)
            } else if !record.key.writable(&record.at.by, root.as_ref()) {
                Some(Refused::NotYours)
            } else if record.value.to_string().len() > MAX_VALUE_BYTES {
                Some(Refused::TooLong)
            } else {
                None
            };
            match refusal {
                Some(why) => merged.refused.push((record, why)),
                None => fresh.push(record),
            }
        }
        let watch: Vec<Identity> = fresh.iter().map(identity).collect();
        self.settle(fresh, &mut merged);
        let waiting: BTreeSet<Identity> = self.pending.iter().map(identity).collect();
        merged.waiting = watch.iter().filter(|id| waiting.contains(id)).count();
        merged
    }

    /// Works out again what is kept from what was kept, what waited and
    /// `fresh`.
    fn settle(&mut self, fresh: Vec<Record>, merged: &mut Merged) {
        let before: BTreeMap<(Key, DeviceId), Record> = self
            .records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| (kept.record.slot(), kept.record.clone()))
            .collect();
        // Everything there is to go on: kept (already checked), waiting
        // and new.
        let mut pool: Vec<(Record, Option<PublicKey>)> = self
            .records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| (kept.record.clone(), Some(kept.signer)))
            .collect();
        let mut known: BTreeSet<Identity> =
            pool.iter().map(|(record, _)| identity(record)).collect();
        for record in std::mem::take(&mut self.pending).into_iter().chain(fresh) {
            if known.insert(identity(&record)) {
                pool.push((record, None));
            }
        }
        let label = self.trust.label;
        let keys = self.candidate_keys(&pool);
        // Each record with the key that checks it, of those its writer may
        // have been admitted with.
        let mut checked: Vec<Kept> = Vec::new();
        let mut waiting: Vec<Record> = Vec::new();
        for (record, signer) in pool {
            let tried = keys.get(&record.at.by).map(Vec::as_slice).unwrap_or(&[]);
            let found = match signer {
                Some(signer) if tried.contains(&signer) => Some(signer),
                _ => tried
                    .iter()
                    .copied()
                    .find(|key| signed_by(label, &record, key)),
            };
            match found {
                Some(signer) => checked.push(Kept { record, signer }),
                None => waiting.push(record),
            }
        }
        // The ledger, from each writer's newest admission and removal.
        let (ledger_records, others): (Vec<Kept>, Vec<Kept>) = checked
            .into_iter()
            .partition(|kept| kept.record.key.ledger());
        let ledger_slots = newest_per_slot(ledger_records);
        self.ledger = self.read_ledger(&ledger_slots);
        let mut records: BTreeMap<Key, BTreeMap<DeviceId, Kept>> = BTreeMap::new();
        for kept in ledger_slots {
            let writer = &kept.record.at.by;
            let fits = self
                .ledger
                .admitted
                .get(writer)
                .is_some_and(|admission| admission.key == Some(kept.signer))
                && match &kept.record.key {
                    Key::Device(device, _) => self.ledger.admitted.contains_key(device),
                    _ => false,
                };
            if fits {
                records
                    .entry(kept.record.key.clone())
                    .or_default()
                    .insert(writer.clone(), kept);
            } else {
                waiting.push(kept.record);
            }
        }
        // Everything else: only what its writer's admitted key signed.
        let mut by_writer: BTreeMap<DeviceId, Vec<Kept>> = BTreeMap::new();
        for kept in others {
            let fits = self
                .ledger
                .admitted
                .get(&kept.record.at.by)
                .is_some_and(|admission| admission.key == Some(kept.signer));
            if fits {
                by_writer
                    .entry(kept.record.at.by.clone())
                    .or_default()
                    .push(kept);
            } else {
                waiting.push(kept.record);
            }
        }
        let mut lists: Vec<Vec<Kept>> = Vec::new();
        for (_, list) in by_writer {
            let mut list = newest_per_slot(list);
            // Newest first.
            list.sort_by(|a, b| {
                b.record
                    .at
                    .cmp(&a.record.at)
                    .then(a.record.key.cmp(&b.record.key))
            });
            let mut held: BTreeMap<usize, usize> = BTreeMap::new();
            let mut capped = Vec::with_capacity(list.len());
            for kept in list {
                if let Some(bucket) = self.bucket(&kept.record.key) {
                    let count = held.entry(bucket).or_default();
                    *count += 1;
                    if *count > self.bound(bucket) {
                        waiting.push(kept.record);
                        continue;
                    }
                }
                capped.push(kept);
            }
            lists.push(capped);
        }
        let share = fair_share(lists.iter().map(Vec::len), self.caps.records);
        for list in lists {
            for (n, kept) in list.into_iter().enumerate() {
                if n < share {
                    records
                        .entry(kept.record.key.clone())
                        .or_default()
                        .insert(kept.record.at.by.clone(), kept);
                } else {
                    waiting.push(kept.record);
                }
            }
        }
        self.records = records;
        // What waits: newest first, each once, within the bound.
        waiting.sort_by(|a, b| {
            b.at.cmp(&a.at)
                .then(a.key.cmp(&b.key))
                .then(a.sig.cmp(&b.sig))
        });
        waiting.dedup_by(|a, b| a.same(b));
        waiting.truncate(self.caps.pending);
        self.pending = waiting;
        for kept in self.records.values().flat_map(BTreeMap::values) {
            match before.get(&kept.record.slot()) {
                Some(old) if old.same(&kept.record) => {}
                _ => merged.kept.push(kept.record.clone()),
            }
        }
        for slot in before.keys() {
            let (key, writer) = slot;
            if !self
                .records
                .get(key)
                .is_some_and(|slot| slot.contains_key(writer))
            {
                merged.dropped.push(slot.clone());
            }
        }
    }

    /// The keys each device may sign with: the root's, then any an
    /// admission of it names that a key of its writer signed, with no
    /// regard yet to time or removals (the ledger reads those).
    fn candidate_keys(
        &self,
        pool: &[(Record, Option<PublicKey>)],
    ) -> BTreeMap<DeviceId, Vec<PublicKey>> {
        let mut keys: BTreeMap<DeviceId, Vec<PublicKey>> = BTreeMap::new();
        let Some(root) = &self.trust.root else {
            return keys;
        };
        keys.insert(root.id.clone(), vec![root.key]);
        let mut admits: Vec<(&Record, Option<PublicKey>, DeviceId, PublicKey)> = pool
            .iter()
            .filter_map(|(record, signer)| {
                let Key::Device(device, DeviceField::Joined) = &record.key else {
                    return None;
                };
                let key = admit(&record.value)?.key?;
                Some((record, *signer, device.clone(), key))
            })
            .collect();
        admits.sort_by(|a, b| a.0.at.cmp(&b.0.at).then(a.0.sig.cmp(&b.0.sig)));
        loop {
            let mut grew = false;
            for (record, signer, device, key) in &admits {
                let held = keys.get(device).map(Vec::len).unwrap_or(0);
                if held >= MAX_KEYS_PER_DEVICE
                    || keys.get(device).is_some_and(|held| held.contains(key))
                {
                    continue;
                }
                let writer_keys = keys.get(&record.at.by).cloned().unwrap_or_default();
                let checked = match signer {
                    Some(signer) => writer_keys.contains(signer),
                    None => writer_keys
                        .iter()
                        .any(|writer_key| signed_by(self.trust.label, record, writer_key)),
                };
                if checked {
                    keys.entry(device.clone()).or_default().push(*key);
                    grew = true;
                }
            }
            if !grew {
                return keys;
            }
        }
    }

    /// Reads who belongs from each writer's newest admission and removal.
    /// When every device that may admit others would be removed, it reads
    /// again with the one admitted first kept.
    fn read_ledger(&self, slots: &[Kept]) -> Ledger {
        let mut events: Vec<&Kept> = slots.iter().collect();
        events.sort_by(|a, b| {
            a.record
                .at
                .cmp(&b.record.at)
                .then(a.record.key.cmp(&b.record.key))
        });
        let ledger = self.ledger_pass(&events, None);
        let stranded = !ledger.admitted.is_empty()
            && !ledger
                .admitted
                .iter()
                .any(|(id, admission)| admission.admits && !ledger.removed.contains_key(id));
        if !stranded {
            return ledger;
        }
        let first = ledger
            .admitted
            .iter()
            .filter(|(_, admission)| admission.admits)
            .min_by(|a, b| a.1.at.cmp(&b.1.at).then(a.0.cmp(b.0)))
            .map(|(id, _)| id.clone());
        self.ledger_pass(&events, first.as_ref())
    }

    fn ledger_pass(&self, events: &[&Kept], kept_in: Option<&DeviceId>) -> Ledger {
        let root = self.trust.root.as_ref();
        let mut ledger = Ledger::default();
        let mut used: BTreeSet<PublicKey> = BTreeSet::new();
        let mut removed_by: BTreeMap<DeviceId, DeviceId> = BTreeMap::new();
        // Removals of a device not admitted yet, by a writer that stood:
        // they count when it is admitted, so an admission made again later
        // cannot bring a removed device back.
        let mut early: BTreeMap<DeviceId, DeviceId> = BTreeMap::new();
        for kept in events {
            let record = &kept.record;
            let writer = &record.at.by;
            let Key::Device(device, field) = &record.key else {
                continue;
            };
            // The writer as admitted by now, signing with that key.
            let standing = ledger
                .admitted
                .get(writer)
                .filter(|admission| admission.key == Some(kept.signer) && admission.at < record.at);
            let removed_by_now = ledger.removed.contains_key(writer);
            match field {
                DeviceField::Joined => {
                    let Some(admit) = admit(&record.value) else {
                        continue;
                    };
                    let by_root_itself = device == writer
                        && root.is_some_and(|root| {
                            root.id == *writer
                                && admit.key == Some(root.key)
                                && kept.signer == root.key
                        });
                    let by_admitter = device != writer
                        && standing.is_some_and(|admission| admission.admits)
                        && !removed_by_now;
                    if !(by_root_itself || by_admitter) {
                        continue;
                    }
                    if ledger.removed.contains_key(device) {
                        continue;
                    }
                    if let Some(held) = ledger.admitted.get(device) {
                        // Another key for a device already admitted: a claim
                        // on its name, read as its writer removing it.
                        if admit.key.is_some() && admit.key != held.key {
                            remove(
                                &mut ledger,
                                &mut removed_by,
                                &mut used,
                                writer,
                                device,
                                &record.at,
                                kept_in,
                            );
                        }
                        continue;
                    }
                    if admit.key.is_some_and(|key| used.contains(&key))
                        || ledger.admitted.len() >= self.caps.members
                    {
                        continue;
                    }
                    if let Some(key) = admit.key {
                        used.insert(key);
                    }
                    ledger.admitted.insert(
                        device.clone(),
                        Admission {
                            key: admit.key,
                            kind: admit.kind,
                            admits: admit.admits,
                            by: writer.clone(),
                            at: record.at.clone(),
                        },
                    );
                    if let Some(remover) = early.remove(device) {
                        remove(
                            &mut ledger,
                            &mut removed_by,
                            &mut used,
                            &remover,
                            device,
                            &record.at,
                            kept_in,
                        );
                    }
                }
                DeviceField::Removed => {
                    if standing.is_none() || device == writer {
                        continue;
                    }
                    // A device removed before it wrote this counts only
                    // when it removes the device that removed it.
                    if removed_by_now && removed_by.get(writer) != Some(device) {
                        continue;
                    }
                    let target_in = ledger
                        .admitted
                        .get(device)
                        .is_some_and(|admission| admission.at < record.at);
                    if target_in {
                        remove(
                            &mut ledger,
                            &mut removed_by,
                            &mut used,
                            writer,
                            device,
                            &record.at,
                            kept_in,
                        );
                    } else if !ledger.admitted.contains_key(device) {
                        early
                            .entry(device.clone())
                            .or_insert_with(|| writer.clone());
                    }
                }
                _ => {}
            }
        }
        ledger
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
        let root = self.trust.root.as_ref().map(|root| &root.id);
        if !key.writable(me, root) {
            return Err(Refused::NotYours);
        }
        if !key.reads(&value) {
            return Err(Refused::Shape);
        }
        if value.to_string().len() > MAX_VALUE_BYTES {
            return Err(Refused::TooLong);
        }
        let removed = &self.ledger.removed;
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
        let may = match &key {
            Key::Device(device, DeviceField::Joined) if device != me => self
                .ledger
                .admitted
                .get(me)
                .is_some_and(|admission| admission.admits),
            Key::Device(device, DeviceField::Label) => self
                .ledger
                .admitted
                .get(device)
                .is_some_and(|admission| admission.by == *me),
            _ => true,
        };
        if !may {
            return Err(Refused::NotYours);
        }
        // Whatever the caller's clock says, this edit beats the last one
        // this device made to the key.
        if let Some(kept) = self.records.get(&key).and_then(|slot| slot.get(me)) {
            hlc.observe(&kept.record.at);
        }
        for held in self
            .pending
            .iter()
            .filter(|held| held.key == key && held.at.by == *me)
        {
            hlc.observe(&held.at);
        }
        let at = hlc.stamp(now_ms, me);
        let record = signer.sign(self.trust.label, key, value, at);
        if !self.keep_own(&record, signer) {
            self.merge([record.clone()]);
        }
        Ok(record)
    }

    /// Keeps this device's own new record at once, when nothing about who
    /// belongs changes and no bound is near; false when a full merge must
    /// decide.
    fn keep_own(&mut self, record: &Record, signer: &Signer) -> bool {
        let me = signer.id();
        let admitted = self
            .ledger
            .admitted
            .get(me)
            .is_some_and(|admission| admission.key == Some(signer.public()));
        let kept: usize = self.records.values().map(BTreeMap::len).sum();
        let bucket = self.bucket(&record.key);
        let in_bucket = |bucket: usize| {
            self.records
                .iter()
                .filter(|(key, slot)| self.bucket(key) == Some(bucket) && slot.contains_key(me))
                .count()
        };
        let simple = admitted
            && !record.key.ledger()
            && kept < self.caps.records
            && bucket.is_none_or(|bucket| in_bucket(bucket) < self.bound(bucket));
        if !simple {
            return false;
        }
        self.records.entry(record.key.clone()).or_default().insert(
            me.clone(),
            Kept {
                record: record.clone(),
                signer: signer.public(),
            },
        );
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

    /// The records a device that has seen `seen` lacks, oldest first:
    /// every one kept, and this device's own that wait for its admission
    /// (the device it calls may be the one that admits it).
    pub fn since(&self, seen: &Seen) -> Vec<Record> {
        self.page(seen, usize::MAX, usize::MAX)
    }

    /// [`Household::since`] cut to at most `max_records` records of at most
    /// `max_bytes` bytes as JSON, oldest first: the other side's `seen`
    /// grows with what it takes, so the next call sends the next ones.
    pub fn page(&self, seen: &Seen, max_records: usize, max_bytes: usize) -> Vec<Record> {
        let me = self.trust.signer.as_ref().map(Signer::id);
        let mut out: Vec<&Record> = self
            .records()
            .chain(self.pending.iter().filter(|held| Some(&held.at.by) == me))
            .filter(|record| !seen.covers(&record.at))
            .collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.key.cmp(&b.key)));
        let mut bytes = 0usize;
        let mut page = Vec::new();
        for record in out {
            let size = serde_json::to_vec(record).map(|v| v.len()).unwrap_or(0);
            if page.len() >= max_records
                || (!page.is_empty() && bytes.saturating_add(size) > max_bytes)
            {
                break;
            }
            bytes = bytes.saturating_add(size);
            page.push(record.clone());
        }
        page
    }

    /// Whether this copy keeps `record` itself.
    pub(crate) fn holds(&self, record: &Record) -> bool {
        self.records
            .get(&record.key)
            .and_then(|slot| slot.get(&record.at.by))
            .is_some_and(|kept| kept.record.same(record))
    }

    /// The device admitted as `id` (removed or not), as the ledger reads it.
    pub fn admission(&self, id: &DeviceId) -> Option<&Admission> {
        self.ledger.admitted.get(id)
    }

    /// The record that counts for `key`: the newest one that reads, from
    /// a writer admitted by then and not removed by then, about no removed
    /// device, labels only from the device that admitted it.
    fn current(&self, key: &Key) -> Option<&Record> {
        let removed = &self.ledger.removed;
        if let Key::Device(device, _) = key {
            if removed.contains_key(device) || !self.ledger.admitted.contains_key(device) {
                return None;
            }
        }
        if key.ledger() {
            return None;
        }
        self.records
            .get(key)?
            .values()
            .map(|kept| &kept.record)
            .filter(|record| key.reads(&record.value))
            .filter(|record| self.counts(record))
            .fold(None, |best: Option<&Record>, record| match best {
                Some(best) if !record.beats(best) => Some(best),
                _ => Some(record),
            })
    }

    /// Whether `record`, kept, counts now: its writer was admitted by then
    /// and not yet removed, and a label comes from the device's admitter.
    fn counts(&self, record: &Record) -> bool {
        let writer = &record.at.by;
        let Some(admission) = self.ledger.admitted.get(writer) else {
            return false;
        };
        if record.at.wall_ms.saturating_add(ADMIT_SLACK_MS) < admission.at.wall_ms {
            return false;
        }
        if self
            .ledger
            .removed
            .get(writer)
            .is_some_and(|gone| record.at > *gone)
        {
            return false;
        }
        match &record.key {
            Key::Device(device, DeviceField::Label) => self
                .ledger
                .admitted
                .get(device)
                .is_some_and(|about| about.by == *writer),
            _ => true,
        }
    }

    /// Whether `device` was removed from the household.
    pub fn is_removed(&self, device: &DeviceId) -> bool {
        self.ledger.removed.contains_key(device)
    }

    /// Whether `device` belongs to the household now: it was admitted and
    /// not removed.
    pub fn is_member(&self, device: &DeviceId) -> bool {
        self.ledger.admitted.contains_key(device) && !self.is_removed(device)
    }

    /// The devices that belong to the household now, by id.
    pub fn devices(&self) -> Vec<Device> {
        self.ledger
            .admitted
            .iter()
            .filter(|(id, _)| !self.is_removed(id))
            .map(|(id, admission)| {
                let field = |field| {
                    self.current(&Key::Device(id.clone(), field))
                        .map(|record| &record.value)
                };
                Device {
                    id: id.clone(),
                    name: field_text(field(DeviceField::Name)),
                    kind: Some(admission.kind.clone()),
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
        let runner = device_id(&self.current(&Key::Runner(thing.clone()))?.value)?;
        let fallback = self
            .current(&Key::Fallback(thing.clone()))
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
        self.current(key).map(|record| &record.value)
    }

    /// Every writer's record for `key` that counts now, oldest first: each
    /// writer's newest, from a writer admitted by then and not removed by
    /// then, whatever its value's shape. For an application whose rule for
    /// a key of its own ([`Key::Other`]) is not "the newest wins": it reads
    /// them all and picks.
    pub fn counted(&self, key: &Key) -> Vec<&Record> {
        if let Key::Device(device, _) = key {
            if self.ledger.removed.contains_key(device)
                || !self.ledger.admitted.contains_key(device)
            {
                return Vec::new();
            }
        }
        if key.ledger() {
            return Vec::new();
        }
        let mut out: Vec<&Record> = self
            .records
            .get(key)
            .map(|slot| {
                slot.values()
                    .map(|kept| &kept.record)
                    .filter(|record| self.counts(record))
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.sig.cmp(&b.sig)));
        out
    }

    /// The person's usual order of computers; empty when not set.
    pub fn usual(&self) -> Vec<DeviceId> {
        self.current(&Key::Usual)
            .and_then(|record| device_ids(&record.value))
            .unwrap_or_default()
    }

    /// Whether `by` lets `to` start work on it. A device needs no grant
    /// to start work on itself.
    pub fn granted(&self, by: &DeviceId, to: &DeviceId) -> bool {
        if by == to {
            return true;
        }
        if self.is_removed(to) || self.is_removed(by) {
            return false;
        }
        self.current(&Key::Grant {
            by: by.clone(),
            to: to.clone(),
        })
        .is_some_and(|record| record.value == Value::Bool(true))
    }
}

/// Counts `device` removed by `writer` at `at`, unless it is the device
/// kept in so the household is never left with no one to admit others.
#[allow(clippy::too_many_arguments)]
fn remove(
    ledger: &mut Ledger,
    removed_by: &mut BTreeMap<DeviceId, DeviceId>,
    used: &mut BTreeSet<PublicKey>,
    writer: &DeviceId,
    device: &DeviceId,
    at: &Stamp,
    kept_in: Option<&DeviceId>,
) {
    if kept_in == Some(device) || ledger.removed.contains_key(device) {
        return;
    }
    if let Some(key) = ledger
        .admitted
        .get(device)
        .and_then(|admission| admission.key)
    {
        used.insert(key);
    }
    ledger.removed.insert(device.clone(), at.clone());
    removed_by.insert(device.clone(), writer.clone());
}

/// A record as one, whoever passed it on.
type Identity = (Key, Stamp, Option<String>);

fn identity(record: &Record) -> Identity {
    (record.key.clone(), record.at.clone(), record.sig.clone())
}

/// For each key and writer, the newest record; the others go: the writer
/// replaced them.
///
/// An admission is the exception: a writer's first admission of a device
/// with a key stands for good (one without a key gives way to one with),
/// so writing it again later can neither change the device's key nor bring
/// it back after a removal.
fn newest_per_slot(list: Vec<Kept>) -> Vec<Kept> {
    let mut slots: BTreeMap<(Key, DeviceId), Kept> = BTreeMap::new();
    for kept in list {
        let wins = match slots.get(&kept.record.slot()) {
            None => true,
            Some(held) if matches!(kept.record.key, Key::Device(_, DeviceField::Joined)) => {
                first_admission(&kept.record, &held.record)
            }
            Some(held) => kept.record.beats(&held.record),
        };
        if wins {
            slots.insert(kept.record.slot(), kept);
        }
    }
    slots.into_values().collect()
}

/// Whether admission `a` stands over `b`, of the same device by the same
/// writer: one with a key over one without, then the earlier.
fn first_admission(a: &Record, b: &Record) -> bool {
    let keyed = |record: &Record| admit(&record.value).is_some_and(|admit| admit.key.is_some());
    match (keyed(a), keyed(b)) {
        (true, false) => true,
        (false, true) => false,
        _ => b.beats(a),
    }
}

/// The most records each writer keeps so that all writers together keep
/// at most `cap`: every writer with fewer keeps all of its own.
fn fair_share(counts: impl Iterator<Item = usize>, cap: usize) -> usize {
    let mut counts: Vec<usize> = counts.collect();
    if counts.iter().sum::<usize>() <= cap {
        return usize::MAX;
    }
    counts.sort_unstable();
    let mut left = cap;
    let mut writers = counts.len();
    for count in counts {
        let even = left / writers;
        if count > even {
            return even;
        }
        left -= count;
        writers -= 1;
    }
    usize::MAX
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

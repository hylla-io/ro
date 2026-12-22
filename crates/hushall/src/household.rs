//! The household record: which devices exist, what each says about itself,
//! which computer runs each thing, and who may ask whom.
//!
//! Every device keeps a full copy. Copies merge by themselves, with no device
//! in charge: each [`Record`] sets one [`Key`] and carries its [`Stamp`] and
//! its writer's signature, and for each key the newest valid record wins.
//! Who belongs is a pure function of the records held, never of the order
//! they came in or of any clock, so devices that have seen the same records
//! agree.
//!
//! The rules:
//!
//! - Every record is signed by the device that wrote it ([`crate::sign`]),
//!   over the household's id (its first device's key), so it counts in no
//!   other household. A record counts only when its writer stands (below)
//!   and the key it stands with checks the signature. A device that passes
//!   records on needs no trust.
//! - Admission is the root of trust. The household's first device admits
//!   itself and is rank 0. Every other device is admitted, with its key and
//!   its kind, by a computer that stands (the one its person clicked Allow
//!   on), and its rank is the stamp of that admission: always after the
//!   device that admitted it. Rank is a strict order (stamp, then id): a
//!   device ranked earlier is *senior*.
//! - A device *stands* when an admission of it counts and no removal of it
//!   does. An admission counts when its writer stands and may admit. When
//!   several do, the most senior admitter's wins (its key, its kind, its
//!   rank) and the rest are ignored: a second key for a device never
//!   removes it or replaces its key. A key belongs to one device only: the
//!   one whose admission under it has the most senior writer, whatever the
//!   stamps say, so a junior cannot take a device's key by backdating.
//! - A removal counts when the device wrote it about itself (it left), or
//!   when a device that stands and may remove it wrote it, whatever its
//!   stamp ([`Household::may_remove`], by the policy in [`Trust::removal`]).
//!   By default only a senior device may remove a junior one, so no device
//!   but the first can remove the first, and *the first device always
//!   stands* unless it leaves itself.
//! - A device that does not stand (it left, was removed, or is void)
//!   removes no one: its removals stop counting when it stops standing,
//!   whatever their stamp and whenever they arrive. A senior that removes
//!   it and wants one of them to stay writes its own removal of that device
//!   (the Remove dialog asks). (Under [`Removal::AnyRemovesAny`] a removed
//!   device's removal of the device that removed it still counts: two that
//!   remove each other both go.)
//! - When a device stops standing, every admission it wrote stops counting,
//!   and so on down: what it admitted is void, unless a device that stands
//!   admitted it too (it was kept), or a computer senior to the device that
//!   went renewed it after that one went (it was brought back, with its own
//!   rank, key and right to add). A void device takes no place in the
//!   household and removes no one; its records count for nothing and are
//!   not kept, but for its admission, so it can be listed
//!   ([`Household::absent`]) and brought back.
//! - A device alone writes its own name, abilities and addresses, and the
//!   grants it gives; only the device whose admission of another counts
//!   labels it. Its kind is the kind it was admitted as. A record that
//!   breaks a rule does not count.
//! - The runner of a thing whose kind the application guards
//!   ([`Trust::guarded`]) is the one named by the most senior device that
//!   names itself or a device junior to it: a junior device never takes it
//!   from a senior one.
//! - A value of the wrong shape is kept and passed on (a later build may
//!   read it) but never read here: the newest record that reads wins. A
//!   value with a number that is not a whole number is refused, so every
//!   build reads every value alike.
//! - Bounds: [`MAX_MEMBERS`] devices stand at once. Each writer that
//!   stands keeps at most [`MAX_PER_WRITER`] records of at most
//!   [`MAX_BYTES_PER_WRITER`] bytes, its newest first, after the
//!   admissions and removals that decide who belongs; of those, at most
//!   [`MAX_OTHER_PER_WRITER`] under keys this build does not know, and at
//!   most its family's own bound in a family the application declares
//!   ([`Family`], [`Trust::families`]). No writer's records take another
//!   writer's place.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
/// Devices that stand at once. Removed and void devices take no place.
pub const MAX_MEMBERS: usize = 128;
/// Records under keys this build does not know ([`Key::Other`]) kept from
/// one writer; its newest win.
pub const MAX_OTHER_PER_WRITER: usize = 64;
/// Records kept from one writer, all keys together: the admissions and
/// removals that decide who belongs first, then its newest.
pub const MAX_PER_WRITER: usize = 1024;
/// Bytes of records, as JSON, kept from one writer.
pub const MAX_BYTES_PER_WRITER: usize = 360 * 1024;
/// The most records a copy keeps: every device that may stand, at its
/// bound.
pub const MAX_RECORDS: usize = MAX_MEMBERS * MAX_PER_WRITER;
/// A family of keys an application declares as its own: the [`Key::Other`]
/// texts that start with `prefix`. Its records are kept up to
/// `per_writer` from each writer (its newest win), instead of the
/// [`MAX_OTHER_PER_WRITER`] kept of keys no one declared, and they still
/// count toward the writer's [`MAX_PER_WRITER`]. The application passes its
/// families in [`Trust::families`]; a key in no family stays capped as
/// unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    /// The start of every key text in the family.
    pub prefix: &'static str,
    /// Records in the family kept from one writer.
    pub per_writer: usize,
}

/// Who may remove whom ([`Trust::removal`]). Either way a device may
/// remove itself, a removal counts only from a device that stands, and
/// what a removed device admitted is void unless kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Removal {
    /// A device removes only devices ranked after it: a junior never
    /// removes a senior, two devices never remove each other, and the
    /// first device always stands.
    #[default]
    OlderRemovesNewer,
    /// Any device that stands removes any other, in stamp order; two
    /// devices that remove each other are both removed. A device that lies
    /// can remove the first device too.
    AnyRemovesAny,
}

/// Whether `remover` may remove `target` under `policy`, each given with
/// its rank (the stamp of the admission that counts for it), the remover
/// also with whether it may admit devices. A device always may remove
/// itself (it leaves); another device only when it may admit devices (a
/// computer, never a phone) and the policy lets it. The one rule every
/// reader and writer here asks; [`Household::may_remove`] asks it of the
/// record.
pub fn may_remove(
    policy: Removal,
    remover: (&DeviceId, &Stamp, bool),
    target: (&DeviceId, &Stamp),
) -> bool {
    if remover.0 == target.0 {
        return true;
    }
    if !remover.2 {
        return false;
    }
    match policy {
        Removal::OlderRemovesNewer => ranked_before((remover.0, remover.1), target),
        Removal::AnyRemovesAny => true,
    }
}

/// Whether a device ranked `a` is senior to one ranked `b`: by the stamp
/// of the admission that counts for each, then by id.
fn ranked_before(a: (&DeviceId, &Stamp), b: (&DeviceId, &Stamp)) -> bool {
    (a.1, a.0) < (b.1, b.0)
}

/// Records a copy holds in memory while it cannot check them yet (their
/// writer's admission has not come), or that count for nothing now.
const MAX_PENDING: usize = 4096;
/// Of those, the most that came from one device ([`Household::merge_from`]),
/// so one device's flood takes no other device's place.
const MAX_PENDING_PER_SENDER: usize = MAX_PENDING / 4;
/// Admissions and removals kept from one writer about devices that neither
/// stand nor were removed.
const MAX_UNDECIDED_PER_WRITER: usize = MAX_MEMBERS;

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
    /// It no longer belongs: it left (it wrote this about itself), or a
    /// device that may remove it did ([`Household::may_remove`]). Value:
    /// `true`.
    Removed,
    /// What another device calls it until it says itself: written only by
    /// the device that admitted it. Value: a [`Label`].
    Label,
    /// Its admission renewed, by a computer that stands and is the device
    /// that admitted it or senior to that one: whether it may admit others
    /// from now on (a computer allowed again). For a device whose admitter
    /// no longer stands, a renewal by a computer senior to that admitter,
    /// written after it went, brings it back with its own admission; one
    /// that says what that admission says changes nothing else. Value:
    /// `{"admits": bool}`.
    Renewed,
}

impl DeviceField {
    const ALL: [Self; 8] = [
        Self::Joined,
        Self::Name,
        Self::Kind,
        Self::Abilities,
        Self::Listen,
        Self::Removed,
        Self::Label,
        Self::Renewed,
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
            Self::Renewed => "renewed",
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
    /// its giver, and only the household's first device (`root`) admits
    /// itself. Who may admit or label another, and
    /// whether the writer belongs, the household decides from its records.
    pub fn writable_by(&self, writer: &DeviceId) -> bool {
        self.writable(writer, None)
    }

    fn writable(&self, writer: &DeviceId, root: Option<&DeviceId>) -> bool {
        match self {
            Self::Device(device, DeviceField::Joined) => {
                device != writer || root.is_none_or(|root| root == writer)
            }
            Self::Device(device, field) => !field.own() || device == writer,
            Self::Grant { by, .. } => by == writer,
            Self::Runner(_) | Self::Fallback(_) | Self::Usual | Self::Other(_) => true,
        }
    }

    /// Whether the household's ledger of who belongs reads this key.
    fn ledger(&self) -> bool {
        matches!(
            self,
            Self::Device(
                _,
                DeviceField::Joined | DeviceField::Removed | DeviceField::Renewed
            )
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
            Self::Device(_, DeviceField::Renewed) => renewal(value).is_some(),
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

/// Whether a renewal lets its device admit others; None when the value is
/// no renewal.
fn renewal(value: &Value) -> Option<bool> {
    let fields = value.as_object()?;
    (fields.len() == 1).then_some(())?;
    fields.get("admits")?.as_bool()
}

fn admit(value: &Value) -> Option<Admit> {
    let admit: Admit = serde_json::from_value(value.clone()).ok()?;
    let kind_ok = !admit.kind.is_empty() && admit.kind.chars().count() <= MAX_KIND_CHARS;
    (kind_ok && admit.key.is_some()).then_some(admit)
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
    /// The public half of the key it signs its records with. Every
    /// admission names one: an admission without (builds from before
    /// listed phones so) counts for nothing.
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
    /// The device whose admission of it counts (itself, for the first
    /// device).
    pub by: DeviceId,
    /// When that admission was written: the device's rank. A device ranked
    /// earlier is senior ([`Household::senior`]).
    pub at: Stamp,
}

/// Why a device that had a place does not stand ([`Household::absent`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Absence {
    /// It removed itself, at this stamp.
    Left {
        /// When.
        at: Stamp,
    },
    /// A device that stands removed it, at this stamp.
    Removed {
        /// The device that removed it.
        by: DeviceId,
        /// When.
        at: Stamp,
    },
    /// The device that added it no longer stands.
    AdderGone {
        /// That device.
        by: DeviceId,
    },
    /// Another device holds the key it was added with.
    KeyHeld {
        /// That device.
        by: DeviceId,
    },
}

/// A device that had a place and does not stand now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Absent {
    /// Its id.
    pub id: DeviceId,
    /// The admission it had (or would have).
    pub admission: Admission,
    /// Why it does not stand.
    pub why: Absence,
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
    /// grant given in another device's name, a device admitting itself, or
    /// an admission or label by a device that may not give it.
    #[error("only the device itself writes this")]
    NotYours,
    /// The value is longer than [`MAX_VALUE_BYTES`].
    #[error("the value is too long")]
    TooLong,
    /// The value has the wrong shape for its key.
    #[error("the value has the wrong shape")]
    Shape,
    /// The value holds a number that is not a whole number from -2^63 to
    /// 2^64 - 1: builds could read it differently.
    #[error("the value holds a number that is not whole")]
    Number,
    /// The writer was removed from the household.
    #[error("this device was removed")]
    WriterRemoved,
    /// The edit is about a device that was removed.
    #[error("that device was removed")]
    AboutRemoved,
    /// A removal of a device this one may not remove: by default, one that
    /// was here first ([`Household::may_remove`]).
    #[error("that device was here first")]
    Senior,
    /// The record carries no signature of the right shape, or this copy
    /// has no key to sign with or does not know its household yet.
    #[error("the record is not signed")]
    Unsigned,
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

/// What one writer's records kept here come to: how many, and the sum of
/// the first 16 bytes of their signatures. Two copies that keep the same
/// records of a writer have the same digest; a copy that lacks one has
/// another, whatever its stamp, so a record stamped back in time, or one
/// that waited in memory and was let go, is sent again
/// ([`Household::page_with`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Digest {
    /// Records kept from the writer.
    pub n: u32,
    /// The wrapping sum of each record's signature's first 16 bytes, read
    /// as a big-endian number, in 32 hex digits.
    pub sum: String,
    /// The same over its admissions, removals and renewals alone: who
    /// belongs is sent apart, first. Absent from builds before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger: Option<Part>,
}

/// A count and sum of records, as in [`Digest`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// How many.
    pub n: u32,
    /// The wrapping sum, in 32 hex digits.
    pub sum: String,
}

/// For each writer whose digest differs from the other side's, which of
/// its records a copy holds: the first characters of each one's
/// signature ([`Household::holds_for`]). The other side sends only those
/// it lacks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Holds(pub BTreeMap<DeviceId, Vec<String>>);

/// Record ids one message lists at most in its [`Holds`].
pub const MAX_HOLDS: usize = 4096;
/// Characters of a signature that name a record in [`Holds`].
const HOLD_CHARS: usize = 16;

/// Each writer's [`Digest`], sent beside [`Seen`].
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

/// A device that no longer stands because a removal counts: who removed
/// it, the admission it had, and the stamp of the removal that counts
/// (None for a removal only thought of, as [`Household::hangs_on`] thinks).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Gone {
    by: DeviceId,
    admission: Admission,
    at: Option<Stamp>,
}

/// A device that does not stand because the device that admitted it no
/// longer does, though that admission was good when it was written. It
/// removes no one; a device senior to its admitter may bring it back
/// ([`Household::may_renew`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Void {
    admission: Admission,
    /// Where that admission is in the pool read, and the key that checked
    /// it (its admitter's).
    place: usize,
    signer: PublicKey,
    /// The stamp of the removal that cut its line off (None: only thought
    /// of).
    cut: Option<Stamp>,
}

/// Who belongs: read from the admissions and removals, in rank order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    /// Every device that stands, with the admission that counts for it.
    admitted: BTreeMap<DeviceId, Admission>,
    /// Every device a removal counts for.
    removed: BTreeMap<DeviceId, Gone>,
    /// Devices whose admitter no longer stands, admitted while it did.
    void: BTreeMap<DeviceId, Void>,
    /// For a device a renewal allowed to admit others, the renewal's stamp:
    /// only its admissions written after it count.
    admits_from: BTreeMap<DeviceId, Stamp>,
    /// Devices with no place because another device holds the key they
    /// were admitted with: the admission, and the device that holds it.
    held: BTreeMap<DeviceId, (Admission, DeviceId)>,
    /// The ledger records, by their place in the pool read, that decided,
    /// each with the key that checked it: the admission that counts for
    /// each device, the removal that counts for each removed one, and every
    /// record whose being there changed what another one did.
    decisive: BTreeMap<usize, PublicKey>,
}

impl Ledger {
    /// Whether `a` is senior to `b`, both standing.
    fn senior(&self, a: &DeviceId, b: &DeviceId) -> bool {
        match (self.admitted.get(a), self.admitted.get(b)) {
            (Some(x), Some(y)) => ranked_before((a, &x.at), (b, &y.at)),
            _ => false,
        }
    }

    /// The rank of `device`: the stamp of the admission that counts, or
    /// counted, for it (standing, removed or void).
    fn rank(&self, device: &DeviceId) -> Option<&Stamp> {
        self.admitted
            .get(device)
            .or_else(|| self.past(device).map(|(admission, _)| admission))
            .map(|admission| &admission.at)
    }

    /// Whether `a` is ranked before `b`, each by the admission that
    /// counts or counted for it.
    fn outranks(&self, a: &DeviceId, b: &DeviceId) -> bool {
        match (self.rank(a), self.rank(b)) {
            (Some(x), Some(y)) => ranked_before((a, x), (b, y)),
            _ => false,
        }
    }

    /// The key `device` was admitted with: standing, removed or void.
    fn key_of(&self, device: &DeviceId) -> Option<PublicKey> {
        self.admitted
            .get(device)
            .or_else(|| self.past(device).map(|(admission, _)| admission))
            .and_then(|admission| admission.key)
    }

    /// For a device that does not stand but whose admission was good: that
    /// admission, and the stamp at which it stopped standing (None: never,
    /// in thought).
    fn past(&self, device: &DeviceId) -> Option<(&Admission, Option<&Stamp>)> {
        if self.admitted.contains_key(device) {
            return None;
        }
        self.removed
            .get(device)
            .map(|gone| (&gone.admission, gone.at.as_ref()))
            .or_else(|| {
                self.void
                    .get(device)
                    .map(|void| (&void.admission, void.cut.as_ref()))
            })
    }

    /// Holds the admissions that make `device` void, up its line, as
    /// decisive: a removal it wrote counts, so a copy of what is kept must
    /// read it the same.
    fn hold_line(&mut self, device: &DeviceId) {
        let mut next = Some(device.clone());
        let mut steps = 0;
        while let Some(at) = next.take() {
            if steps > self.void.len() || self.removed.contains_key(&at) {
                break;
            }
            let Some(void) = self.void.get(&at) else {
                break;
            };
            self.decisive.insert(void.place, void.signer);
            next = Some(void.admission.by.clone());
            steps += 1;
        }
    }
}

/// A record to go on: the key known to check it (one kept before), the
/// key it was last found not signed by (it is not checked again under that
/// key), and the device it came from, while it waits.
#[derive(Clone, Debug)]
struct Entry {
    record: Record,
    good: Option<PublicKey>,
    bad: Option<PublicKey>,
    from: Option<DeviceId>,
}

impl Entry {
    fn new(record: Record, from: Option<DeviceId>) -> Self {
        Self {
            record,
            good: None,
            bad: None,
            from,
        }
    }

    fn checked(record: Record, signer: PublicKey) -> Self {
        Self {
            record,
            good: Some(signer),
            bad: None,
            from: None,
        }
    }
}

/// Checks signatures once each: a record against a key.
struct Proof<'a> {
    label: &'a str,
    household: Option<PublicKey>,
    memo: RefCell<HashMap<(usize, PublicKey), bool>>,
}

impl Proof<'_> {
    /// Whether `key` signed entry `n`.
    fn signs(&self, n: usize, entry: &Entry, key: &PublicKey) -> bool {
        if entry.good == Some(*key) {
            return true;
        }
        if entry.bad == Some(*key) {
            return false;
        }
        let Some(household) = &self.household else {
            return false;
        };
        *self
            .memo
            .borrow_mut()
            .entry((n, *key))
            .or_insert_with(|| signed_by(self.label, household, &entry.record, key))
    }

    /// For each entry found not signed by a key, that key (the least, when
    /// several).
    fn failures(&self) -> HashMap<usize, PublicKey> {
        let mut failed: HashMap<usize, PublicKey> = HashMap::new();
        for ((n, key), signs) in self.memo.borrow().iter() {
            if !signs {
                let held = failed.entry(*n).or_insert(*key);
                if *key < *held {
                    *held = *key;
                }
            }
        }
        failed
    }
}

/// The ledger records, read for the pass: admissions in stamp order, and
/// removals by the device they name.
struct Facts<'a> {
    pool: &'a [Entry],
    /// (place in the pool, the device, what it says), by stamp.
    admits: Vec<(usize, &'a DeviceId, Admit)>,
    /// The places in `admits` of each device's admissions.
    of: BTreeMap<&'a DeviceId, Vec<usize>>,
    /// The places in `admits` of each (device, admitter): one writer's
    /// words about one device.
    slots: BTreeMap<(&'a DeviceId, &'a DeviceId), Vec<usize>>,
    /// The places in the pool of each device's removals, by stamp.
    removals: BTreeMap<&'a DeviceId, Vec<usize>>,
    /// The places in the pool of each device's renewals, with what each
    /// says, by stamp.
    renewals: BTreeMap<&'a DeviceId, Vec<(usize, bool)>>,
    /// The places in `admits` of each key admitted under.
    by_key: BTreeMap<PublicKey, Vec<usize>>,
}

impl<'a> Facts<'a> {
    fn of(pool: &'a [Entry]) -> Self {
        let mut admits = Vec::new();
        let mut removals: BTreeMap<&DeviceId, Vec<usize>> = BTreeMap::new();
        let mut renewals: BTreeMap<&DeviceId, Vec<(usize, bool)>> = BTreeMap::new();
        for (n, entry) in pool.iter().enumerate() {
            let record = &entry.record;
            match &record.key {
                Key::Device(device, DeviceField::Renewed) => {
                    if let Some(admits) = renewal(&record.value) {
                        renewals.entry(device).or_default().push((n, admits));
                    }
                }
                Key::Device(device, DeviceField::Joined) => {
                    if let Some(admit) = admit(&record.value) {
                        admits.push((n, device, admit));
                    }
                }
                Key::Device(device, DeviceField::Removed) if record.value == Value::Bool(true) => {
                    removals.entry(device).or_default().push(n);
                }
                _ => {}
            }
        }
        let order = |a: &Record, b: &Record| {
            a.at.cmp(&b.at)
                .then(a.key.cmp(&b.key))
                .then(a.sig.cmp(&b.sig))
        };
        admits.sort_by(|a, b| order(&pool[a.0].record, &pool[b.0].record));
        for list in removals.values_mut() {
            list.sort_by(|a, b| order(&pool[*a].record, &pool[*b].record));
        }
        for list in renewals.values_mut() {
            list.sort_by(|a, b| order(&pool[a.0].record, &pool[b.0].record));
        }
        let mut of: BTreeMap<&DeviceId, Vec<usize>> = BTreeMap::new();
        let mut slots: BTreeMap<(&DeviceId, &DeviceId), Vec<usize>> = BTreeMap::new();
        let mut by_key: BTreeMap<PublicKey, Vec<usize>> = BTreeMap::new();
        for (place, (n, device, admit)) in admits.iter().enumerate() {
            of.entry(*device).or_default().push(place);
            if let Some(key) = admit.key {
                by_key.entry(key).or_default().push(place);
            }
            slots
                .entry((*device, &pool[*n].record.at.by))
                .or_default()
                .push(place);
        }
        Self {
            pool,
            admits,
            of,
            slots,
            removals,
            renewals,
            by_key,
        }
    }
}

/// Whether a removal (by its place in the pool) counts against a device
/// with that rank, given who stands so far.
type Counts<'c> = dyn Fn(&Ledger, usize, &DeviceId, &Stamp) -> bool + 'c;

/// The bounds a copy keeps to; tests shrink them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caps {
    members: usize,
    other_per_writer: usize,
    per_writer: usize,
    bytes_per_writer: usize,
    pending: usize,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            members: MAX_MEMBERS,
            other_per_writer: MAX_OTHER_PER_WRITER,
            per_writer: MAX_PER_WRITER,
            bytes_per_writer: MAX_BYTES_PER_WRITER,
            pending: MAX_PENDING,
        }
    }
}

/// What a kept record means for its writer's bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    /// It decided who belongs: always kept.
    Decisive,
    /// Any other record: kept within the bounds, newest first.
    Other,
}

/// The household record. See the module's notes for its rules.
#[derive(Clone, Debug, Default)]
pub struct Household {
    /// For each key, each writer's newest record that counts or decides who
    /// belongs.
    records: BTreeMap<Key, BTreeMap<DeviceId, Kept>>,
    /// Records that cannot be checked yet, or that count for nothing now;
    /// never saved or passed on, except this device's own.
    pending: Vec<Entry>,
    trust: Trust,
    ledger: Ledger,
    caps: Caps,
    /// What each writer's kept records take of its bound.
    usage: BTreeMap<DeviceId, Usage>,
}

/// What one writer's kept records take: how many, their bytes, and how many
/// in each bucket ([`Household::bucket`]).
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
    fn with_caps(mut self, members: usize, other: usize, per_writer: usize) -> Self {
        self.caps = Caps {
            members,
            other_per_writer: other,
            per_writer,
            ..Caps::default()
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
    /// never changes the result (while fewer than a few thousand wait in
    /// memory).
    pub fn merge(&mut self, incoming: impl IntoIterator<Item = Record>) -> Merged {
        self.take(None, incoming)
    }

    /// [`Household::merge`] of records device `from` sent: of those that
    /// must wait in memory, at most a quarter of what may wait are kept from
    /// any one device, so one device's flood takes no other's place.
    pub fn merge_from(
        &mut self,
        from: &DeviceId,
        incoming: impl IntoIterator<Item = Record>,
    ) -> Merged {
        self.take(Some(from), incoming)
    }

    fn take(
        &mut self,
        from: Option<&DeviceId>,
        incoming: impl IntoIterator<Item = Record>,
    ) -> Merged {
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
            } else if !whole_numbers(&record.value) {
                Some(Refused::Number)
            } else {
                None
            };
            match refusal {
                Some(why) => merged.refused.push((record, why)),
                None => fresh.push(Entry::new(record, from.cloned())),
            }
        }
        let watch: Vec<Identity> = fresh.iter().map(|entry| identity(&entry.record)).collect();
        self.settle(fresh, &mut merged);
        let waiting: BTreeSet<Identity> = self
            .pending
            .iter()
            .map(|entry| identity(&entry.record))
            .collect();
        merged.waiting = watch.iter().filter(|id| waiting.contains(id)).count();
        merged
    }

    fn proof(&self) -> Proof<'static> {
        Proof {
            label: self.trust.label,
            household: self.trust.root.as_ref().map(|root| root.key),
            memo: RefCell::new(HashMap::new()),
        }
    }

    /// Works out again what is kept from what was kept, what waited and
    /// `fresh`. A record waits only while its writer does not stand, or
    /// stands under a key it was not checked against yet: one that failed
    /// against its writer's key is not checked again until that key changes.
    fn settle(&mut self, fresh: Vec<Entry>, merged: &mut Merged) {
        let before: BTreeMap<(Key, DeviceId), Record> = self
            .records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| (kept.record.slot(), kept.record.clone()))
            .collect();
        // Everything there is to go on: kept (already checked), waiting
        // and new.
        let mut pool: Vec<Entry> = self
            .records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| Entry::checked(kept.record.clone(), kept.signer))
            .collect();
        let mut known: BTreeSet<Identity> =
            pool.iter().map(|entry| identity(&entry.record)).collect();
        for entry in std::mem::take(&mut self.pending).into_iter().chain(fresh) {
            if known.insert(identity(&entry.record)) {
                pool.push(entry);
            }
        }
        let (ledger_pool, others): (Vec<Entry>, Vec<Entry>) = pool
            .into_iter()
            .partition(|entry| entry.record.key.ledger());
        let proof = self.proof();
        self.ledger = self.read_ledger(&Facts::of(&ledger_pool), &proof, None);
        let failed = proof.failures();
        let mut waiting: Vec<Entry> = Vec::new();
        let mut records: BTreeMap<Key, BTreeMap<DeviceId, Kept>> = BTreeMap::new();
        let mut by_writer: BTreeMap<DeviceId, Vec<(Class, Kept)>> = BTreeMap::new();
        // Admissions and removals: what decided, kept; the rest of what a
        // writer that stands signed, within its bound.
        let mut ledger_slots: BTreeMap<(Key, DeviceId), Kept> = BTreeMap::new();
        // What a device that no longer stands added: kept within its
        // writer's bound, so the list of what may be brought back is the
        // same after a restart.
        let void_places: BTreeMap<usize, PublicKey> = self
            .ledger
            .void
            .values()
            .map(|void| (void.place, void.signer))
            .collect();
        for (n, entry) in ledger_pool.iter().enumerate() {
            let record = &entry.record;
            let writer = &record.at.by;
            if let Some(signer) = self.ledger.decisive.get(&n).copied() {
                let kept = Kept {
                    record: record.clone(),
                    signer,
                };
                let removed_itself = matches!(&record.key,
                    Key::Device(device, DeviceField::Removed) if device == writer);
                if removed_itself {
                    // A device that left: its own word stays, apart from
                    // any bound, so it stays out.
                    records
                        .entry(record.key.clone())
                        .or_default()
                        .insert(writer.clone(), kept);
                } else {
                    by_writer
                        .entry(writer.clone())
                        .or_default()
                        .push((Class::Decisive, kept));
                }
                continue;
            }
            // A removal by a device that no longer stands counts for
            // nothing, but is kept within its writer's bound, so what it
            // had removed can be listed ([`Household::removals_by`]).
            let past_removal = matches!(&record.key, Key::Device(device, DeviceField::Removed) if device != writer)
                .then(|| self.ledger.past(writer))
                .flatten()
                .and_then(|(admission, _)| admission.key)
                .filter(|key| proof.signs(n, entry, key));
            if let Some(signer) = void_places.get(&n).copied().or(past_removal) {
                by_writer.entry(writer.clone()).or_default().push((
                    Class::Other,
                    Kept {
                        record: record.clone(),
                        signer,
                    },
                ));
                continue;
            }
            let key = self
                .ledger
                .admitted
                .get(writer)
                .and_then(|admission| admission.key);
            match key.filter(|key| proof.signs(n, entry, key)) {
                Some(signer) => {
                    let kept = Kept {
                        record: record.clone(),
                        signer,
                    };
                    // Each writer's first admission of a device (stamped
                    // after its own, as [`Household::head`] reads), and its
                    // newest other word: the ledger reads no other.
                    let slot = kept.record.slot();
                    let rank = self.ledger.admitted.get(writer).map(|held| &held.at);
                    let valid = |record: &Record| match &record.key {
                        Key::Device(device, _) if device != writer => {
                            rank.is_none_or(|rank| record.at > *rank)
                        }
                        _ => true,
                    };
                    let wins = ledger_slots.get(&slot).is_none_or(|held| {
                        if matches!(kept.record.key, Key::Device(_, DeviceField::Joined)) {
                            match (valid(&held.record), valid(&kept.record)) {
                                (false, true) => true,
                                (true, false) => false,
                                _ => held.record.beats(&kept.record),
                            }
                        } else {
                            kept.record.beats(&held.record)
                        }
                    });
                    if wins {
                        if let Some(lost) = ledger_slots.insert(slot, kept) {
                            waiting.push(Entry::checked(lost.record, lost.signer));
                        }
                    } else {
                        waiting.push(Entry::checked(kept.record, kept.signer));
                    }
                }
                None => waiting.push(Entry {
                    bad: failed.get(&n).copied().or(entry.bad),
                    ..entry.clone()
                }),
            }
        }
        for kept in ledger_slots.into_values() {
            by_writer
                .entry(kept.record.at.by.clone())
                .or_default()
                .push((Class::Other, kept));
        }
        // Everything else: only what a writer that stands signed with the
        // key it stands with; and, of a device that no longer stands, the
        // name it gave itself, so the list of devices that do not stand can
        // say what each called itself ([`Household::said_name`]).
        let mut ordinary: BTreeMap<DeviceId, Vec<Kept>> = BTreeMap::new();
        for entry in others {
            let writer = &entry.record.at.by;
            let own_name = entry.record.key == Key::Device(writer.clone(), DeviceField::Name);
            let key = self
                .ledger
                .admitted
                .get(writer)
                .or_else(|| {
                    own_name
                        .then(|| self.ledger.past(writer).map(|(admission, _)| admission))
                        .flatten()
                })
                .and_then(|admission| admission.key);
            let checked = key.filter(|key| {
                entry.good == Some(*key)
                    || (entry.bad != Some(*key)
                        && self.trust.root.as_ref().is_some_and(|root| {
                            signed_by(self.trust.label, &root.key, &entry.record, key)
                        }))
            });
            match checked {
                Some(signer) => ordinary
                    .entry(entry.record.at.by.clone())
                    .or_default()
                    .push(Kept {
                        record: entry.record,
                        signer,
                    }),
                None => waiting.push(Entry {
                    bad: key.or(entry.bad),
                    ..entry
                }),
            }
        }
        for (writer, list) in ordinary {
            let list = newest_per_slot(list);
            by_writer
                .entry(writer)
                .or_default()
                .extend(list.into_iter().map(|kept| (Class::Other, kept)));
        }
        for (_, mut list) in by_writer {
            // What decided first, then newest first; between equal stamps
            // and keys (a faulty or lying writer), by signature, so every
            // copy keeps the same.
            list.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(b.1.record.at.cmp(&a.1.record.at))
                    .then(a.1.record.key.cmp(&b.1.record.key))
                    .then(a.1.record.sig.cmp(&b.1.record.sig))
            });
            let mut held: BTreeMap<usize, usize> = BTreeMap::new();
            let (mut count, mut bytes, mut undecided) = (0usize, 0usize, 0usize);
            for (class, kept) in list {
                let size = record_bytes(&kept.record);
                if class == Class::Other {
                    if count >= self.caps.per_writer
                        || bytes.saturating_add(size) > self.caps.bytes_per_writer
                    {
                        waiting.push(Entry::checked(kept.record, kept.signer));
                        continue;
                    }
                    if let Key::Device(device, _) = &kept.record.key {
                        if kept.record.key.ledger()
                            && !self.ledger.admitted.contains_key(device)
                            && !self.ledger.removed.contains_key(device)
                        {
                            undecided += 1;
                            if undecided > MAX_UNDECIDED_PER_WRITER {
                                waiting.push(Entry::checked(kept.record, kept.signer));
                                continue;
                            }
                        }
                    }
                    if let Some(bucket) = self.bucket(&kept.record.key) {
                        let in_bucket = held.entry(bucket).or_default();
                        *in_bucket += 1;
                        if *in_bucket > self.bound(bucket) {
                            waiting.push(Entry::checked(kept.record, kept.signer));
                            continue;
                        }
                    }
                }
                // One record per key and writer: what decided holds its
                // slot, and the writer's later word waits.
                let slot = records.entry(kept.record.key.clone()).or_default();
                if slot.contains_key(&kept.record.at.by) {
                    waiting.push(Entry::checked(kept.record, kept.signer));
                    continue;
                }
                count += 1;
                bytes = bytes.saturating_add(size);
                slot.insert(kept.record.at.by.clone(), kept);
            }
        }
        self.records = records;
        self.usage = BTreeMap::new();
        let kept: Vec<Record> = self.records().cloned().collect();
        for record in &kept {
            self.note_use(record, 1);
        }
        // What waits: newest first, each once, within the bound, and within
        // each sending device's share.
        waiting.sort_by(|a, b| {
            b.record
                .at
                .cmp(&a.record.at)
                .then(a.record.key.cmp(&b.record.key))
                .then(a.record.sig.cmp(&b.record.sig))
                .then(a.from.cmp(&b.from))
        });
        waiting.dedup_by(|a, b| a.record.same(&b.record));
        waiting.retain(|entry| !self.holds(&entry.record));
        let mut shares: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut parked = Vec::new();
        for entry in waiting {
            if parked.len() >= self.caps.pending {
                break;
            }
            if let Some(from) = &entry.from {
                let share = shares.entry(from.clone()).or_default();
                if *share >= MAX_PENDING_PER_SENDER.min(self.caps.pending) {
                    continue;
                }
                *share += 1;
            }
            parked.push(entry);
        }
        self.pending = parked;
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

    /// Reads who belongs from the admissions and removals, by the policy
    /// this copy trusts. `forced` reads as removed whatever the records
    /// say: what would stop standing with it.
    ///
    /// Under the default policy a removal of a device counts when the
    /// device wrote it (it left), or when its writer stands, may add
    /// devices, is senior to the device, and signs with the key it was
    /// admitted with. A writer that does not stand removes no one: what it
    /// removed comes back when it goes, unless the device that removed it
    /// wrote its own removal of each one it keeps out.
    fn read_ledger(
        &self,
        facts: &Facts<'_>,
        proof: &Proof<'_>,
        forced: Option<&DeviceId>,
    ) -> Ledger {
        match self.trust.removal {
            Removal::OlderRemovesNewer => {
                let counts = |ledger: &Ledger, n: usize, target: &DeviceId, rank: &Stamp| {
                    let entry = &facts.pool[n];
                    let by = &entry.record.at.by;
                    // Only a device that stands: one removed, or void, or
                    // that left, removes no one, whatever its stamp says.
                    let Some(admission) = ledger.admitted.get(by) else {
                        return false;
                    };
                    // Allowed by a renewal: only after it.
                    let allowed = ledger
                        .admits_from
                        .get(by)
                        .is_none_or(|from| *from < entry.record.at);
                    allowed
                        && admission.key.is_some_and(|key| proof.signs(n, entry, &key))
                        && may_remove(
                            Removal::OlderRemovesNewer,
                            (by, &admission.at, admission.admits),
                            (target, rank),
                        )
                };
                self.rank_pass(facts, proof, forced, &counts)
            }
            Removal::AnyRemovesAny => {
                // In stamp order, each removal by a device that stands then,
                // or by one the device it names removed (two that remove
                // each other both go), of a device that stands then.
                let mut order: Vec<usize> = facts.removals.values().flatten().copied().collect();
                order.sort_by(|a, b| {
                    let (x, y) = (&facts.pool[*a].record, &facts.pool[*b].record);
                    x.at.cmp(&y.at)
                        .then(x.key.cmp(&y.key))
                        .then(x.sig.cmp(&y.sig))
                });
                let mut counted: BTreeMap<DeviceId, usize> = BTreeMap::new();
                let none = |_: &Ledger, _: usize, _: &DeviceId, _: &Stamp| false;
                let mut ledger = self.rank_pass(facts, proof, forced, &none);
                // Every record that decided in any pass, so a copy that
                // takes only what this one keeps reads the same steps.
                let mut decisive = ledger.decisive.clone();
                for n in order {
                    let entry = &facts.pool[n];
                    let by = &entry.record.at.by;
                    let Key::Device(target, _) = &entry.record.key else {
                        continue;
                    };
                    if by == target || counted.contains_key(target) {
                        continue;
                    }
                    let Some(held) = ledger.admitted.get(target) else {
                        continue;
                    };
                    let signs =
                        |key: Option<PublicKey>| key.is_some_and(|key| proof.signs(n, entry, &key));
                    let allowed = ledger
                        .admits_from
                        .get(by)
                        .is_none_or(|from| *from < entry.record.at);
                    let stands = allowed
                        && ledger.admitted.get(by).is_some_and(|admission| {
                            signs(admission.key)
                                && may_remove(
                                    Removal::AnyRemovesAny,
                                    (by, &admission.at, admission.admits),
                                    (target, &held.at),
                                )
                        });
                    let answers = allowed
                        && ledger.removed.get(by).is_some_and(|gone| {
                            gone.by == *target && gone.admission.admits && signs(gone.admission.key)
                        });
                    let signer = if stands {
                        ledger.admitted.get(by).and_then(|admission| admission.key)
                    } else {
                        ledger.removed.get(by).and_then(|gone| gone.admission.key)
                    };
                    let Some(signer) = signer.filter(|_| stands || answers) else {
                        continue;
                    };
                    counted.insert(target.clone(), n);
                    decisive.insert(n, signer);
                    let counts = |_: &Ledger, m: usize, target: &DeviceId, _: &Stamp| {
                        counted.get(target) == Some(&m)
                    };
                    ledger = self.rank_pass(facts, proof, forced, &counts);
                    decisive.extend(ledger.decisive.iter().map(|(n, key)| (*n, *key)));
                }
                ledger.decisive = decisive;
                ledger
            }
        }
    }

    /// The key a writer's word about a device must be signed with: the
    /// first device's own, for its own admission, else the key the writer
    /// was admitted with (standing, removed or void).
    fn writer_key(
        &self,
        ledger: &Ledger,
        device: &DeviceId,
        writer: &DeviceId,
    ) -> Option<PublicKey> {
        if device == writer {
            return self
                .trust
                .root
                .as_ref()
                .filter(|root| root.id == *writer)
                .map(|root| root.key);
        }
        ledger.key_of(writer)
    }

    /// The admission (by its place in `facts.admits`) that one writer's words
    /// about one device come to: its oldest well-signed one stamped after
    /// the writer's own admission, once that is known, so a device's rank
    /// and key never move and a twin stamped back before its writer takes
    /// nothing; for the first device's own, the oldest under its own key.
    /// None when it signed none.
    fn head(
        &self,
        ledger: &Ledger,
        facts: &Facts<'_>,
        proof: &Proof<'_>,
        place: usize,
    ) -> Option<usize> {
        let (n, device, _) = &facts.admits[place];
        let writer = &facts.pool[*n].record.at.by;
        let key = self.writer_key(ledger, device, writer)?;
        let signed = facts
            .slots
            .get(&(*device, writer))
            .into_iter()
            .flatten()
            .copied()
            .filter(|other| {
                let m = facts.admits[*other].0;
                proof.signs(m, &facts.pool[m], &key)
            });
        let record = |place: usize| &facts.pool[facts.admits[place].0].record;
        // Stamped no later than its writer's own admission: it can never
        // count, so it takes no place from one that can.
        let rank = (*device != writer).then(|| ledger.rank(writer)).flatten();
        let signed = signed.filter(|other| rank.is_none_or(|rank| record(*other).at > *rank));
        let oldest = |best: usize, other: usize| {
            if record(best).beats(record(other)) {
                other
            } else {
                best
            }
        };
        if *device == writer {
            // Only the first device admits itself, and only under its own
            // key.
            signed
                .filter(|other| facts.admits[*other].2.key == Some(key))
                .reduce(oldest)
        } else {
            signed.reduce(oldest)
        }
    }

    /// One pass over the admissions in stamp order. Each device is decided
    /// once, at the admission that counts for it: by then every device
    /// senior to it is decided, so whether its admitter stands and which
    /// removals of it count is known. Of one writer's words about one
    /// device only its newest counts ([`Household::head`]).
    fn rank_pass(
        &self,
        facts: &Facts<'_>,
        proof: &Proof<'_>,
        forced: Option<&DeviceId>,
        counts: &Counts<'_>,
    ) -> Ledger {
        let mut ledger = Ledger::default();
        let mut used: BTreeMap<PublicKey, DeviceId> = BTreeMap::new();
        let mut decided: BTreeSet<&DeviceId> = BTreeSet::new();
        for (place, (n, device, admit)) in facts.admits.iter().enumerate() {
            if decided.contains(device) {
                continue;
            }
            let writer = &facts.pool[*n].record.at.by;
            // Of one writer's admissions of a device only its first counts:
            // a copy keeps only that one, so one made of what is kept reads
            // the same.
            if self.head(&ledger, facts, proof, place) != Some(place) {
                continue;
            }
            // Written by a device that no longer stands: it counts only
            // when a device senior to that one brought it back.
            let back = if self.counts_admit(&ledger, proof, facts, *n, device, admit) {
                None
            } else if let Some(back) = self.brought_back(&ledger, proof, facts, place) {
                Some(back)
            } else {
                self.note_void(&mut ledger, proof, facts, place);
                continue;
            };
            let Some(key) = admit.key else {
                continue;
            };
            // A device senior to this admitter that stands and admitted it
            // too (later): that one counts instead.
            let outranker = facts
                .of
                .get(device)
                .into_iter()
                .flatten()
                .copied()
                .find(|other| {
                    let (m, _, other_admit) = &facts.admits[*other];
                    *other != place
                        && ledger.outranks(&facts.pool[*m].record.at.by, writer)
                        && self.head(&ledger, facts, proof, *other) == Some(*other)
                        && self.counts_admit(&ledger, proof, facts, *m, device, other_admit)
                });
            if let Some(other) = outranker {
                let m = facts.admits[other].0;
                if let Some(signer) = ledger.key_of(&facts.pool[m].record.at.by) {
                    ledger.decisive.insert(m, signer);
                }
                continue;
            }
            // A key belongs to one device: the one whose admission of it
            // has the most senior writer. A junior's admission of another
            // device under it, whatever its stamp, takes nothing.
            if let Some((m, signer)) = self.key_claimed_above(&ledger, proof, facts, place, &key) {
                // The claim that refused it decides: a copy that keeps
                // only what decides reads the same refusal.
                ledger.decisive.insert(m, signer);
                continue;
            }
            if let Some(holder) = used.get(&key) {
                if back.is_some() {
                    // Brought back under a key another holds: it stays
                    // void, listed as such.
                    self.note_void(&mut ledger, proof, facts, place);
                } else if holder != *device {
                    let at = facts.pool[*n].record.at.clone();
                    ledger.held.entry((*device).clone()).or_insert_with(|| {
                        (
                            Admission {
                                key: Some(key),
                                kind: admit.kind.clone(),
                                admits: admit.admits,
                                by: writer.clone(),
                                at,
                            },
                            holder.clone(),
                        )
                    });
                }
                continue;
            }
            if ledger.admitted.len() >= self.caps.members {
                continue;
            }
            decided.insert(device);
            used.insert(key, (*device).clone());
            if let Some((m, signer)) = back {
                // What brought it back, and what its admitter's going
                // rests on, decide: a copy of what is kept reads the same.
                ledger.decisive.insert(m, signer);
                ledger.hold_line(writer);
            }
            // Admitted before by a device that no longer stands: what
            // counted against it then still counts (it left, or a device
            // that stands removed it).
            let prior = ledger.void.remove(*device);
            let at = facts.pool[*n].record.at.clone();
            let mut admission = Admission {
                key: Some(key),
                kind: admit.kind.clone(),
                admits: admit.admits,
                by: writer.clone(),
                at,
            };
            // Its renewals: each by a computer that stands, signed with its
            // key, written after this admission.
            let renewals = if *device == writer {
                Vec::new()
            } else {
                Self::renewals_of(&ledger, facts, proof, device, &admission)
            };
            Self::renew(&mut ledger, facts, &renewals, device, &mut admission);
            let signer = if *device == writer {
                key
            } else {
                ledger.key_of(writer).unwrap_or(key)
            };
            ledger.decisive.insert(*n, signer);
            let remover = if forced == Some(*device) {
                Some(((*device).clone(), None))
            } else {
                let prior_key = prior.as_ref().and_then(|prior| prior.admission.key);
                let mut by_prior = false;
                let found = facts
                    .removals
                    .get(device)
                    .into_iter()
                    .flatten()
                    .copied()
                    .find(|m| {
                        let entry = &facts.pool[*m];
                        let by = &entry.record.at.by;
                        if by == *device {
                            if proof.signs(*m, entry, &key) {
                                return true;
                            }
                            by_prior =
                                prior_key.is_some_and(|prior| proof.signs(*m, entry, &prior));
                            return by_prior;
                        }
                        if counts(&ledger, *m, device, &admission.at) {
                            by_prior = false;
                            return true;
                        }
                        by_prior = prior
                            .as_ref()
                            .is_some_and(|prior| counts(&ledger, *m, device, &prior.admission.at));
                        by_prior
                    });
                found.map(|m| {
                    let by = facts.pool[m].record.at.by.clone();
                    let signer = if by == **device {
                        if by_prior {
                            prior_key
                        } else {
                            Some(key)
                        }
                    } else {
                        ledger.key_of(&by)
                    };
                    if let Some(signer) = signer {
                        ledger.decisive.insert(m, signer);
                    }
                    if by_prior {
                        if let Some(prior) = &prior {
                            ledger.decisive.insert(prior.place, prior.signer);
                            ledger.hold_line(&prior.admission.by);
                        }
                    }
                    ledger.hold_line(&by);
                    (by, Some(facts.pool[m].record.at.clone()))
                })
            };
            match remover {
                Some((by, at)) => {
                    ledger
                        .removed
                        .insert((*device).clone(), Gone { by, admission, at });
                }
                None => {
                    ledger.admitted.insert((*device).clone(), admission);
                }
            }
        }
        // Void only while its admitter no longer stands: an admission
        // signed by a device that stands again (kept, under another key)
        // is no place at all.
        loop {
            let orphans: Vec<DeviceId> = ledger
                .void
                .iter()
                .filter(|(_, void)| {
                    // The admitter's place as it ends: the one that checked
                    // this admission, ranked before it.
                    ledger.past(&void.admission.by).is_none_or(|(adder, _)| {
                        adder.key != Some(void.signer) || adder.at >= void.admission.at
                    })
                })
                .map(|(id, _)| id.clone())
                .collect();
            if orphans.is_empty() {
                break;
            }
            for orphan in orphans {
                ledger.void.remove(&orphan);
            }
        }
        // A device whose key another holds is listed only while it has no
        // other place.
        let placed: BTreeSet<DeviceId> = ledger
            .admitted
            .keys()
            .chain(ledger.removed.keys())
            .chain(ledger.void.keys())
            .cloned()
            .collect();
        ledger.held.retain(|device, _| !placed.contains(device));
        ledger
    }

    /// Another device's admission under `key` whose writer stands, is
    /// senior to the writer of the admission at `place`, and counts: then
    /// the key is that device's. (Its place in the pool, and its writer's
    /// key.)
    fn key_claimed_above(
        &self,
        ledger: &Ledger,
        proof: &Proof<'_>,
        facts: &Facts<'_>,
        place: usize,
        key: &PublicKey,
    ) -> Option<(usize, PublicKey)> {
        let (n, device, _) = &facts.admits[place];
        let writer = &facts.pool[*n].record.at.by;
        facts
            .by_key
            .get(key)
            .into_iter()
            .flatten()
            .copied()
            .find_map(|other| {
                let (m, other_device, other_admit) = &facts.admits[other];
                let other_writer = &facts.pool[*m].record.at.by;
                let claims = other_device != device
                    && ledger.admitted.contains_key(other_writer)
                    && ledger.outranks(other_writer, writer)
                    && self.head(ledger, facts, proof, other) == Some(other)
                    && self.counts_admit(ledger, proof, facts, *m, other_device, other_admit);
                claims
                    .then(|| self.writer_key(ledger, other_device, other_writer))
                    .flatten()
                    .map(|signer| (*m, signer))
            })
    }

    /// The renewals of `device`, admitted as `admission`, that may count:
    /// each by a computer that stands, signed with its key, written after
    /// the admission. (Place in the pool, writer, what it says, key.)
    fn renewals_of<'f>(
        ledger: &Ledger,
        facts: &Facts<'f>,
        proof: &Proof<'_>,
        device: &DeviceId,
        admission: &Admission,
    ) -> Vec<(usize, &'f DeviceId, bool, PublicKey)> {
        facts
            .renewals
            .get(device)
            .into_iter()
            .flatten()
            .filter_map(|(m, admits)| {
                let entry = &facts.pool[*m];
                let by = &entry.record.at.by;
                let held = ledger.admitted.get(by)?;
                let signer = held.key?;
                (held.admits
                    && by != device
                    && entry.record.at > admission.at
                    && proof.signs(*m, entry, &signer))
                .then_some((*m, by, *admits, signer))
            })
            .collect()
    }

    /// Whether `device` may admit others: as the newest of `renewals` by
    /// the device that admitted it, or by one senior to that one, says.
    /// A renewal that changes it decides; one that allows it lets only what
    /// the device writes after it count.
    fn renew(
        ledger: &mut Ledger,
        facts: &Facts<'_>,
        renewals: &[(usize, &DeviceId, bool, PublicKey)],
        device: &DeviceId,
        admission: &mut Admission,
    ) {
        let admitter = ledger
            .admitted
            .get(&admission.by)
            .or_else(|| ledger.past(&admission.by).map(|(held, _)| held))
            .map(|held| held.at.clone());
        let says = renewals
            .iter()
            .filter(|(_, by, _, _)| {
                **by == admission.by
                    || ledger.admitted.get(*by).is_some_and(|held| {
                        admitter
                            .as_ref()
                            .is_some_and(|at| ranked_before((by, &held.at), (&admission.by, at)))
                    })
            })
            .reduce(|best, other| {
                if facts.pool[other.0].record.beats(&facts.pool[best.0].record) {
                    other
                } else {
                    best
                }
            });
        if let Some((m, _, admits, signer)) = says {
            if *admits != admission.admits {
                admission.admits = *admits;
                ledger.decisive.insert(*m, *signer);
                if *admits {
                    ledger
                        .admits_from
                        .insert(device.clone(), facts.pool[*m].record.at.clone());
                }
            }
        }
    }

    /// The admission at `place`, written by a device that no longer stands
    /// and could admit, after its own admission: with the key that checked it
    /// (its writer's) and the stamp at which that writer stopped standing
    /// (None: only thought of). None for any other admission.
    fn void_admission(
        &self,
        ledger: &Ledger,
        proof: &Proof<'_>,
        facts: &Facts<'_>,
        place: usize,
    ) -> Option<(Admission, PublicKey, Option<Stamp>)> {
        let (n, device, admit) = &facts.admits[place];
        let device: &DeviceId = device;
        let entry = &facts.pool[*n];
        let writer = &entry.record.at.by;
        let first = self
            .trust
            .root
            .as_ref()
            .is_some_and(|root| root.id == *device);
        if writer == device || first {
            return None;
        }
        let key = admit.key?;
        let (by, cut) = ledger.past(writer)?;
        let signer = by.key?;
        // Its stamp is the writer's word: one stamped after the writer went
        // is listed all the same, so a writer that backdates its going
        // hides nothing it added. Only a senior brings any of it back.
        if !by.admits || by.at >= entry.record.at || !proof.signs(*n, entry, &signer) {
            return None;
        }
        let admission = Admission {
            key: Some(key),
            kind: admit.kind.clone(),
            admits: admit.admits,
            by: writer.clone(),
            at: entry.record.at.clone(),
        };
        Some((admission, signer, cut.cloned()))
    }

    /// For the admission at `place` of a device whose admitter no longer
    /// stands ([`Household::void_admission`]): the renewal that brings it
    /// back, by its place in the pool and the key that checked it. A
    /// renewal by a computer that stands and is senior to that admitter,
    /// written after the admitter stopped standing ([`Household::may_renew`]).
    fn brought_back(
        &self,
        ledger: &Ledger,
        proof: &Proof<'_>,
        facts: &Facts<'_>,
        place: usize,
    ) -> Option<(usize, PublicKey)> {
        let (admission, _, cut) = self.void_admission(ledger, proof, facts, place)?;
        let cut = cut?;
        let (adder, _) = ledger.past(&admission.by)?;
        let device = facts.admits[place].1;
        Self::renewals_of(ledger, facts, proof, device, &admission)
            .into_iter()
            .find(|(m, by, _, _)| {
                facts.pool[*m].record.at > cut
                    && ledger.admitted.get(*by).is_some_and(|held| {
                        ranked_before((by, &held.at), (&admission.by, &adder.at))
                    })
            })
            .map(|(m, _, _, signer)| (m, signer))
    }

    /// Notes the admission at `place` of a device that has no place yet,
    /// written by a device that no longer stands while it still stood:
    /// the device is void. A void device removes no one; it is listed
    /// ([`Household::absent`]) and may be brought back.
    fn note_void(&self, ledger: &mut Ledger, proof: &Proof<'_>, facts: &Facts<'_>, place: usize) {
        let (n, device, _) = &facts.admits[place];
        let device: &DeviceId = device;
        if ledger.void.contains_key(device)
            || ledger.removed.contains_key(device)
            || ledger.admitted.contains_key(device)
        {
            return;
        }
        let Some((mut admission, signer, cut)) = self.void_admission(ledger, proof, facts, place)
        else {
            return;
        };
        let renewals = Self::renewals_of(ledger, facts, proof, device, &admission);
        Self::renew(ledger, facts, &renewals, device, &mut admission);
        ledger.void.insert(
            device.clone(),
            Void {
                admission,
                place: *n,
                signer,
                cut,
            },
        );
    }

    /// Whether the admission at pool place `n` of `device` may count, by
    /// who stands so far: the first device admitting itself with the key
    /// this copy trusts it with, or a computer that stands, signed with its
    /// key, after its own admission. No one else admits the first device.
    fn counts_admit(
        &self,
        ledger: &Ledger,
        proof: &Proof<'_>,
        facts: &Facts<'_>,
        n: usize,
        device: &DeviceId,
        admit: &Admit,
    ) -> bool {
        let entry = &facts.pool[n];
        let writer = &entry.record.at.by;
        let Some(key) = admit.key else {
            return false;
        };
        let root = self.trust.root.as_ref();
        if device == writer {
            return root.is_some_and(|root| {
                root.id == *writer && key == root.key && proof.signs(n, entry, &root.key)
            });
        }
        if root.is_some_and(|root| root.id == *device) {
            return false;
        }
        let allowed = ledger
            .admits_from
            .get(writer)
            .is_none_or(|from| *from < entry.record.at);
        ledger.admitted.get(writer).is_some_and(|admission| {
            admission.admits
                && allowed
                && admission.at < entry.record.at
                && admission.key.is_some_and(|key| proof.signs(n, entry, &key))
        })
    }

    /// The ledger records kept, as a pool to read again.
    fn ledger_pool(&self) -> Vec<Entry> {
        self.records
            .iter()
            .filter(|(key, _)| key.ledger())
            .flat_map(|(_, slot)| slot.values())
            .map(|kept| Entry::checked(kept.record.clone(), kept.signer))
            .collect()
    }

    /// Whether `remover` may remove `target` now: it stands, and the rule
    /// of [`Trust::removal`] lets it ([`may_remove`]). A device that does
    /// not stand yet may be removed by any that stands: the removal counts
    /// once it is admitted, if it is ranked after the remover then.
    pub fn may_remove(&self, remover: &DeviceId, target: &DeviceId) -> bool {
        let Some(by) = self.ledger.admitted.get(remover) else {
            return false;
        };
        let rank = (remover, &by.at, by.admits);
        match self.ledger.admitted.get(target) {
            Some(held) => may_remove(self.trust.removal, rank, (target, &held.at)),
            None => (remover == target || by.admits) && !self.is_removed(target),
        }
    }

    /// Whether `renewer` may renew `device`'s admission
    /// ([`DeviceField::Renewed`]): it stands and may admit devices, and
    /// either `device` stands and `renewer` admitted it or is senior to the
    /// device that did (it may allow it again), or `device` was added by a
    /// device that no longer stands and `renewer` is senior to that one (it
    /// may bring it back). A device that left, or that a device that stands
    /// removed, is not brought back: it is paired again.
    pub fn may_renew(&self, renewer: &DeviceId, device: &DeviceId) -> bool {
        let Some(me) = self.ledger.admitted.get(renewer) else {
            return false;
        };
        if !me.admits || renewer == device {
            return false;
        }
        if let Some(held) = self.ledger.admitted.get(device) {
            return held.by == *renewer || self.ledger.outranks(renewer, &held.by);
        }
        let Some(void) = self.ledger.void.get(device) else {
            return false;
        };
        let adder = &void.admission.by;
        matches!(self.ledger.past(adder), Some((_, Some(_))))
            && self.ledger.outranks(renewer, adder)
    }

    /// The devices that once had a place and do not stand now, each with
    /// its admission and why, oldest first: every one a person may want to
    /// see, whoever made it so.
    pub fn absent(&self) -> Vec<Absent> {
        let mut out: Vec<Absent> = Vec::new();
        for (id, gone) in &self.ledger.removed {
            let at = gone.at.clone().unwrap_or_else(|| gone.admission.at.clone());
            let why = if gone.by == *id {
                Absence::Left { at }
            } else {
                Absence::Removed {
                    by: gone.by.clone(),
                    at,
                }
            };
            out.push(Absent {
                id: id.clone(),
                admission: gone.admission.clone(),
                why,
            });
        }
        for (id, void) in &self.ledger.void {
            out.push(Absent {
                id: id.clone(),
                admission: void.admission.clone(),
                why: Absence::AdderGone {
                    by: void.admission.by.clone(),
                },
            });
        }
        for (id, (admission, holder)) in &self.ledger.held {
            out.push(Absent {
                id: id.clone(),
                admission: admission.clone(),
                why: Absence::KeyHeld { by: holder.clone() },
            });
        }
        out.sort_by(|a, b| (&a.admission.at, &a.id).cmp(&(&b.admission.at, &b.id)));
        out
    }

    /// The name `device` gave itself, as kept here, whether or not it
    /// stands: for a device that no longer stands, what it called itself.
    pub fn said_name(&self, device: &DeviceId) -> Option<String> {
        let kept = self
            .records
            .get(&Key::Device(device.clone(), DeviceField::Name))?
            .get(device)?;
        field_text(Some(&kept.record.value))
    }

    /// The devices `writer` wrote a removal of (other than itself) that
    /// this copy keeps, whether or not they count: for a device that no
    /// longer stands, what it had removed. Oldest removal first.
    pub fn removals_by(&self, writer: &DeviceId) -> Vec<DeviceId> {
        let mut out: Vec<(&Stamp, &DeviceId)> = self
            .records
            .iter()
            .filter_map(|(key, slot)| match key {
                Key::Device(device, DeviceField::Removed) if device != writer => slot
                    .get(writer)
                    .filter(|kept| kept.record.value == Value::Bool(true))
                    .map(|kept| (&kept.record.at, device)),
                _ => None,
            })
            .collect();
        out.sort();
        out.into_iter().map(|(_, device)| device.clone()).collect()
    }

    /// Whether `a` is senior to `b`: both stand and `a` is ranked first.
    pub fn senior(&self, a: &DeviceId, b: &DeviceId) -> bool {
        self.ledger.senior(a, b)
    }

    /// The devices that stand now and would not if `device` were removed:
    /// what it admitted, and so on down, that no device left standing
    /// admitted too. Oldest first.
    pub fn hangs_on(&self, device: &DeviceId) -> Vec<DeviceId> {
        if !self.is_member(device) {
            return Vec::new();
        }
        let pool = self.ledger_pool();
        let proof = self.proof();
        let after = self.read_ledger(&Facts::of(&pool), &proof, Some(device));
        let mut gone: Vec<(&Stamp, &DeviceId)> = self
            .ledger
            .admitted
            .iter()
            .filter(|(id, _)| *id != device && !after.admitted.contains_key(*id))
            .map(|(id, admission)| (&admission.at, id))
            .collect();
        gone.sort();
        gone.into_iter().map(|(_, id)| id.clone()).collect()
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
        if !key.writable(me, Some(&root.id)) {
            return Err(Refused::NotYours);
        }
        if !key.reads(&value) {
            return Err(Refused::Shape);
        }
        if !whole_numbers(&value) {
            return Err(Refused::Number);
        }
        if value.to_string().len() > MAX_VALUE_BYTES {
            return Err(Refused::TooLong);
        }
        let removed = &self.ledger.removed;
        if removed.contains_key(me) {
            return Err(Refused::WriterRemoved);
        }
        let about_removed = match &key {
            // Bringing a removed device back is what a renewal is for.
            Key::Device(_, DeviceField::Renewed) => false,
            Key::Device(device, _) => removed.contains_key(device),
            Key::Grant { to, .. } => removed.contains_key(to),
            Key::Runner(_) => device_id(&value).is_some_and(|d| removed.contains_key(&d)),
            Key::Fallback(_) | Key::Usual | Key::Other(_) => false,
        };
        if about_removed {
            return Err(Refused::AboutRemoved);
        }
        let admitted = &self.ledger.admitted;
        let admits = admitted.get(me).is_some_and(|admission| admission.admits);
        let labels = |device: &DeviceId| {
            admitted
                .get(device)
                .is_some_and(|admission| admission.by == *me)
        };
        match &key {
            Key::Device(device, DeviceField::Joined) if device != me && !admits => {
                return Err(Refused::NotYours);
            }
            Key::Device(device, DeviceField::Label) if !labels(device) => {
                return Err(Refused::NotYours);
            }
            Key::Device(device, DeviceField::Renewed) if !self.may_renew(me, device) => {
                return Err(Refused::NotYours);
            }
            Key::Device(device, DeviceField::Removed) if device != me => {
                if !admits {
                    return Err(Refused::NotYours);
                }
                if !self.may_remove(me, device) {
                    return Err(Refused::Senior);
                }
            }
            _ => {}
        }
        // Whatever the caller's clock says, this edit beats the last one
        // this device made to the key.
        if let Some(kept) = self.records.get(&key).and_then(|slot| slot.get(me)) {
            hlc.observe(&kept.record.at);
        }
        for held in self
            .pending
            .iter()
            .map(|entry| &entry.record)
            .filter(|held| held.key == key && held.at.by == *me)
        {
            hlc.observe(&held.at);
        }
        let at = hlc.stamp(now_ms, me);
        let record = signer.sign(self.trust.label, &root.key, key, value, at);
        if !self.keep_own(&record, signer) {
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
        if !admitted || record.key.ledger() {
            return false;
        }
        let usage = self.usage.get(me).cloned().unwrap_or_default();
        let bucket = self.bucket(&record.key);
        let simple = usage.count + 1 < self.caps.per_writer
            && usage.bytes + record_bytes(record) < self.caps.bytes_per_writer
            && bucket.is_none_or(|bucket| {
                usage.buckets.get(&bucket).copied().unwrap_or(0) < self.bound(bucket)
            });
        if !simple {
            return false;
        }
        let replaced = self.records.entry(record.key.clone()).or_default().insert(
            me.clone(),
            Kept {
                record: record.clone(),
                signer: signer.public(),
            },
        );
        if let Some(old) = replaced {
            self.note_use(&old.record, -1);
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

    /// Each writer's [`Digest`] of the records kept here.
    pub fn digests(&self) -> Digests {
        let mut by_writer: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
        for record in self.records() {
            by_writer.entry(&record.at.by).or_default().push(record);
        }
        Digests(
            by_writer
                .into_iter()
                .map(|(writer, records)| {
                    let mut digest = digest_of(records.iter().copied());
                    let ledger = digest_of(records.iter().copied().filter(|r| r.key.ledger()));
                    digest.ledger = Some(Part {
                        n: ledger.n,
                        sum: ledger.sum,
                    });
                    (writer.clone(), digest)
                })
                .collect(),
        )
    }

    /// The [`Holds`] to send a device whose digests are `theirs`: for each
    /// writer whose records here differ from what it keeps, the ids of
    /// those kept here, at most [`MAX_HOLDS`] in all. None when no digest
    /// differs, or none is known.
    pub fn holds_for(&self, theirs: Option<&Digests>) -> Option<Holds> {
        let theirs = theirs?;
        let mine = self.digests();
        let mut holds = BTreeMap::new();
        let mut listed = 0usize;
        for (writer, digest) in &mine.0 {
            let same = theirs
                .0
                .get(writer)
                .is_some_and(|their| their.n == digest.n && their.sum == digest.sum);
            if same || !theirs.0.contains_key(writer) {
                continue;
            }
            let ids: Vec<String> = self
                .records()
                .filter(|record| record.at.by == *writer)
                .filter_map(hold_id)
                .collect();
            if listed.saturating_add(ids.len()) > MAX_HOLDS {
                break;
            }
            listed += ids.len();
            holds.insert(writer.clone(), ids);
        }
        (!holds.is_empty()).then_some(Holds(holds))
    }

    /// [`Household::page`] for a device that also sent its [`Digests`]
    /// (and, when it knew this copy's, its [`Holds`]): for each writer
    /// whose records it keeps otherwise than this copy, though its `seen`
    /// covers them, whichever side holds more, those records go again. Who
    /// belongs goes first and whole: a writer's admissions, removals and
    /// renewals it lacks. Of the rest at most half a page goes this way, a
    /// writer at a time, without the ones it says it holds. Both sides then
    /// hold the same records and keep the same within each writer's bound,
    /// so copies that agree send nothing again, and each exchange makes
    /// progress.
    pub fn page_with(
        &self,
        seen: &Seen,
        theirs: Option<&Digests>,
        holds: Option<&Holds>,
        max_records: usize,
        max_bytes: usize,
    ) -> Vec<Record> {
        let Some(theirs) = theirs else {
            return self.page(seen, max_records, max_bytes);
        };
        // This copy's records of each writer the other side's `seen`
        // covers: what it should hold of them.
        let mut covered: BTreeMap<&DeviceId, Vec<&Record>> = BTreeMap::new();
        for record in self.records().filter(|record| seen.covers(&record.at)) {
            covered.entry(&record.at.by).or_default().push(record);
        }
        let lacks = |writer: &DeviceId, record: &Record| {
            holds
                .and_then(|holds| holds.0.get(writer))
                .is_none_or(|ids| hold_id(record).is_none_or(|id| !ids.contains(&id)))
        };
        let (mut count, mut bytes) = (0usize, 0usize);
        let mut first: Vec<&Record> = Vec::new();
        let mut again: Vec<&Record> = Vec::new();
        for (writer, lacked) in covered {
            // It holds none of this writer's: `seen` sends them all.
            let Some(their) = theirs.0.get(writer) else {
                continue;
            };
            let ledger: Vec<&Record> = lacked.iter().copied().filter(|r| r.key.ledger()).collect();
            let data: Vec<&Record> = lacked.iter().copied().filter(|r| !r.key.ledger()).collect();
            let (go_ledger, go_data) = match &their.ledger {
                Some(their_ledger) => {
                    let mine = digest_of(ledger.iter().copied());
                    let their_data = minus(their, their_ledger);
                    let my_data = digest_of(data.iter().copied());
                    (
                        mine.n != their_ledger.n || mine.sum != their_ledger.sum,
                        my_data.n != their_data.n || my_data.sum != their_data.sum,
                    )
                }
                // A build before parts: the whole of it.
                None => {
                    let mine = digest_of(lacked.iter().copied());
                    let differs = mine.n != their.n || mine.sum != their.sum;
                    (differs, differs)
                }
            };
            if go_ledger {
                for record in ledger.into_iter().filter(|r| lacks(writer, r)) {
                    count = count.saturating_add(1);
                    bytes = bytes.saturating_add(record_bytes(record));
                    first.push(record);
                }
            }
            if !go_data {
                continue;
            }
            let send: Vec<&Record> = data.into_iter().filter(|r| lacks(writer, r)).collect();
            let size: usize = send.iter().map(|record| record_bytes(record)).sum();
            if !again.is_empty()
                && (count.saturating_add(send.len()) > max_records / 2
                    || bytes.saturating_add(size) > max_bytes / 2)
            {
                continue;
            }
            count = count.saturating_add(send.len());
            bytes = bytes.saturating_add(size);
            again.extend(send);
        }
        let mut page: Vec<Record> = first.into_iter().cloned().collect();
        page.extend(self.page(
            seen,
            max_records.saturating_sub(count),
            max_bytes.saturating_sub(bytes),
        ));
        page.extend(again.into_iter().cloned());
        page
    }

    /// The records a device that has seen `seen` lacks, oldest first:
    /// every one kept, and this device's own that wait for its admission
    /// (the device it calls may be the one that admits it).
    pub fn since(&self, seen: &Seen) -> Vec<Record> {
        self.page(seen, usize::MAX, usize::MAX)
    }

    /// [`Household::since`] cut to at most `max_records` records of at most
    /// `max_bytes` bytes as JSON: who belongs first, then this device's
    /// own, then the rest, oldest first within each. The other side's
    /// `seen` grows with what it takes, so the next call sends the next
    /// ones; one a writer's newer word moved `seen` past is sent again by
    /// digest ([`Household::page_with`]).
    pub fn page(&self, seen: &Seen, max_records: usize, max_bytes: usize) -> Vec<Record> {
        let me = self.trust.signer.as_ref().map(Signer::id);
        let mut out: Vec<&Record> = self
            .records()
            .chain(
                self.pending
                    .iter()
                    .map(|entry| &entry.record)
                    .filter(|held| Some(&held.at.by) == me),
            )
            .filter(|record| !seen.covers(&record.at))
            .collect();
        // Who belongs first, then this device's own, then the rest; oldest
        // first within each.
        let rank = |record: &Record| {
            if record.key.ledger() {
                0
            } else if Some(&record.at.by) == me {
                1
            } else {
                2
            }
        };
        out.sort_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then(a.at.cmp(&b.at))
                .then(a.key.cmp(&b.key))
        });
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

    /// The admission that counts for `id`, while it stands.
    pub fn admission(&self, id: &DeviceId) -> Option<&Admission> {
        self.ledger.admitted.get(id)
    }

    /// The record that counts for `key`: the newest one that reads, from a
    /// writer that stands, about a device that stands, labels only from the
    /// device whose admission of it counts, and a guarded runner only as
    /// handed on ([`Trust::guarded`]).
    fn current(&self, key: &Key) -> Option<&Record> {
        if let Key::Device(device, _) = key {
            if !self.is_member(device) {
                return None;
            }
        }
        if key.ledger() {
            return None;
        }
        let records = self
            .records
            .get(key)?
            .values()
            .map(|kept| &kept.record)
            .filter(|record| key.reads(&record.value))
            .filter(|record| self.counts(record));
        if let Key::Runner(thing) = key {
            if self.trust.guarded.contains(&thing.kind()) {
                return self.handed_on(records.collect());
            }
        }
        records.fold(None, |best: Option<&Record>, record| match best {
            Some(best) if !record.beats(best) => Some(best),
            _ => Some(record),
        })
    }

    /// A guarded runner: of the claims that count (each writer's newest,
    /// naming a device that stands, written by that device itself or by a
    /// device senior to it), the most senior writer's. A junior device
    /// cannot take the runner from a senior one or hand it to one senior to
    /// itself; the runner hands it on by writing again; a senior takes it.
    fn handed_on<'a>(&self, records: Vec<&'a Record>) -> Option<&'a Record> {
        records
            .into_iter()
            .filter(|record| {
                device_id(&record.value).is_some_and(|named| {
                    self.is_member(&named)
                        && (record.at.by == named || self.senior(&record.at.by, &named))
                })
            })
            .reduce(|best, record| {
                if self.senior(&record.at.by, &best.at.by) {
                    record
                } else {
                    best
                }
            })
    }

    /// Whether `record`, kept, counts now: its writer stands, and a label
    /// comes from the device whose admission of the device counts.
    fn counts(&self, record: &Record) -> bool {
        let writer = &record.at.by;
        if !self.ledger.admitted.contains_key(writer) {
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

    /// Whether a removal of `device` counts: it left, or a device that may
    /// remove it did. A device that is void, or not admitted yet, is not
    /// removed: it just does not belong.
    pub fn is_removed(&self, device: &DeviceId) -> bool {
        self.ledger.removed.contains_key(device)
    }

    /// The device whose removal of `device` counts (itself, when it left).
    pub fn removed_by(&self, device: &DeviceId) -> Option<&DeviceId> {
        self.ledger.removed.get(device).map(|gone| &gone.by)
    }

    /// What the device whose admission of `device` counts (or counted,
    /// for a removed one) calls it: its newest label from that device.
    pub fn label_of(&self, device: &DeviceId) -> Option<Label> {
        let by = self
            .ledger
            .admitted
            .get(device)
            .or_else(|| self.ledger.removed.get(device).map(|gone| &gone.admission))?
            .by
            .clone();
        let record = self
            .records
            .get(&Key::Device(device.clone(), DeviceField::Label))?
            .get(&by)?;
        label(&record.record.value)
    }

    /// The admission a removed device had: its key and kind, to add it
    /// again.
    pub fn removed_admission(&self, device: &DeviceId) -> Option<&Admission> {
        self.ledger.removed.get(device).map(|gone| &gone.admission)
    }

    /// The devices whose removal that counts `remover` wrote, other than
    /// itself, oldest first. They stay removed when `remover` is removed.
    pub fn removed_by_device(&self, remover: &DeviceId) -> Vec<DeviceId> {
        let mut gone: Vec<(&Stamp, &DeviceId)> = self
            .ledger
            .removed
            .iter()
            .filter(|(id, gone)| gone.by == *remover && *id != remover)
            .map(|(id, gone)| (&gone.admission.at, id))
            .collect();
        gone.sort();
        gone.into_iter().map(|(_, id)| id.clone()).collect()
    }

    /// Whether `device` belongs to the household now: it stands.
    pub fn is_member(&self, device: &DeviceId) -> bool {
        self.ledger.admitted.contains_key(device)
    }

    /// The devices that belong to the household now, by id.
    pub fn devices(&self) -> Vec<Device> {
        self.ledger
            .admitted
            .iter()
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

    /// The device each writer that stands names as the runner of `thing`,
    /// newest first: what each says, whether or not it counts.
    pub fn runner_claims(&self, thing: &Thing) -> Vec<(DeviceId, DeviceId)> {
        let key = Key::Runner(thing.clone());
        let mut claims: Vec<&Record> = self
            .records
            .get(&key)
            .map(|slot| {
                slot.values()
                    .map(|kept| &kept.record)
                    .filter(|record| self.counts(record))
                    .collect()
            })
            .unwrap_or_default();
        claims.sort_by(|a, b| b.at.cmp(&a.at));
        claims
            .into_iter()
            .filter_map(|record| Some((record.at.by.clone(), device_id(&record.value)?)))
            .collect()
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
    /// picks.
    pub fn counted(&self, key: &Key) -> Vec<&Record> {
        if let Key::Device(device, _) = key {
            if !self.is_member(device) {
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

/// A record as one, whoever passed it on.
type Identity = (Key, Stamp, Option<String>);

fn identity(record: &Record) -> Identity {
    (record.key.clone(), record.at.clone(), record.sig.clone())
}

/// The [`Digest`] of `records`, all of one writer.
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
        ledger: None,
    }
}

/// The id a record goes by in [`Holds`]: the start of its signature.
fn hold_id(record: &Record) -> Option<String> {
    record
        .sig
        .as_deref()
        .map(|sig| sig.chars().take(HOLD_CHARS).collect())
}

/// What a digest comes to without one of its parts.
fn minus(whole: &Digest, part: &Part) -> Part {
    let read = |sum: &str| u128::from_str_radix(sum, 16).unwrap_or(0);
    Part {
        n: whole.n.saturating_sub(part.n),
        sum: format!("{:032x}", read(&whole.sum).wrapping_sub(read(&part.sum))),
    }
}

/// For each key and writer, the newest record; the others go: the writer
/// replaced them.
fn newest_per_slot(list: Vec<Kept>) -> Vec<Kept> {
    let mut slots: BTreeMap<(Key, DeviceId), Kept> = BTreeMap::new();
    for kept in list {
        let wins = slots
            .get(&kept.record.slot())
            .is_none_or(|held| kept.record.beats(&held.record));
        if wins {
            slots.insert(kept.record.slot(), kept);
        }
    }
    slots.into_values().collect()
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
fn record_bytes(record: &Record) -> usize {
    serde_json::to_vec(record)
        .map(|bytes| bytes.len())
        .unwrap_or(0)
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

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
//!   removes it or replaces its key. A key belongs to one device only.
//! - A removal counts when the device wrote it about itself (it left), or
//!   when a device that stands and may remove it wrote it, whatever its
//!   stamp ([`Household::may_remove`], by the policy in [`Trust::removal`]).
//!   By default only a senior device may remove a junior one, so no device
//!   but the first can remove the first, and *the first device always
//!   stands* unless it leaves itself.
//! - When a device stops standing, every admission it wrote stops counting,
//!   and so on down: what it admitted is void, unless a device that stands
//!   admitted it too (it was kept). A void device takes no place in the
//!   household; its records count for nothing and are not kept.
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
/// its rank (the stamp of the admission that counts for it). The one rule
/// every reader and writer here asks; [`Household::may_remove`] asks it of
/// the record.
pub fn may_remove(
    policy: Removal,
    remover: (&DeviceId, &Stamp),
    target: (&DeviceId, &Stamp),
) -> bool {
    if remover.0 == target.0 {
        return true;
    }
    match policy {
        Removal::OlderRemovesNewer => ranked_before(remover, target),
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
/// it, and the admission it had.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Gone {
    by: DeviceId,
    admission: Admission,
}

/// Who belongs: read from the admissions and removals, in rank order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    /// Every device that stands, with the admission that counts for it.
    admitted: BTreeMap<DeviceId, Admission>,
    /// Every device a removal counts for.
    removed: BTreeMap<DeviceId, Gone>,
    /// The ledger records, by their place in the pool read, that decided,
    /// each with the key that checked it: the admission that counts for
    /// each device, and the removal that counts for each removed one.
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

    /// The key `device` was admitted with, standing or removed.
    fn key_of(&self, device: &DeviceId) -> Option<PublicKey> {
        self.admitted
            .get(device)
            .or_else(|| self.removed.get(device).map(|gone| &gone.admission))
            .and_then(|admission| admission.key)
    }
}

/// A record to go on, with the key already known to check it (one kept
/// before), if any.
type Entry = (Record, Option<PublicKey>);

/// Checks signatures once each: a record against a key.
struct Proof<'a> {
    label: &'a str,
    household: Option<PublicKey>,
    memo: RefCell<HashMap<(usize, PublicKey), bool>>,
}

impl Proof<'_> {
    /// Whether `key` signed entry `n`.
    fn signs(&self, n: usize, entry: &Entry, key: &PublicKey) -> bool {
        if entry.1 == Some(*key) {
            return true;
        }
        let Some(household) = &self.household else {
            return false;
        };
        *self
            .memo
            .borrow_mut()
            .entry((n, *key))
            .or_insert_with(|| signed_by(self.label, household, &entry.0, key))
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
    /// The places in the pool of each device's removals, by stamp.
    removals: BTreeMap<&'a DeviceId, Vec<usize>>,
}

impl<'a> Facts<'a> {
    fn of(pool: &'a [Entry]) -> Self {
        let mut admits = Vec::new();
        let mut removals: BTreeMap<&DeviceId, Vec<usize>> = BTreeMap::new();
        for (n, (record, _)) in pool.iter().enumerate() {
            match &record.key {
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
        admits.sort_by(|a, b| order(&pool[a.0].0, &pool[b.0].0));
        for list in removals.values_mut() {
            list.sort_by(|a, b| order(&pool[*a].0, &pool[*b].0));
        }
        let mut of: BTreeMap<&DeviceId, Vec<usize>> = BTreeMap::new();
        for (place, (_, device, _)) in admits.iter().enumerate() {
            of.entry(*device).or_default().push(place);
        }
        Self {
            pool,
            admits,
            of,
            removals,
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
    /// Records that cannot be checked yet, or that count for nothing now,
    /// with the key that checked each, when one did; never saved or passed
    /// on, except this device's own.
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
                None => fresh.push(record),
            }
        }
        let watch: Vec<Identity> = fresh.iter().map(identity).collect();
        self.settle(fresh, &mut merged);
        let waiting: BTreeSet<Identity> = self
            .pending
            .iter()
            .map(|(record, _)| identity(record))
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
        let mut pool: Vec<Entry> = self
            .records
            .values()
            .flat_map(BTreeMap::values)
            .map(|kept| (kept.record.clone(), Some(kept.signer)))
            .collect();
        let mut known: BTreeSet<Identity> =
            pool.iter().map(|(record, _)| identity(record)).collect();
        let fresh = fresh.into_iter().map(|record| (record, None));
        for (record, signer) in std::mem::take(&mut self.pending).into_iter().chain(fresh) {
            if known.insert(identity(&record)) {
                pool.push((record, signer));
            }
        }
        let (ledger_pool, others): (Vec<Entry>, Vec<Entry>) = pool
            .into_iter()
            .partition(|(record, _)| record.key.ledger());
        let proof = self.proof();
        self.ledger = self.read_ledger(&Facts::of(&ledger_pool), &proof, None);
        let mut waiting: Vec<Entry> = Vec::new();
        let mut records: BTreeMap<Key, BTreeMap<DeviceId, Kept>> = BTreeMap::new();
        let mut by_writer: BTreeMap<DeviceId, Vec<(Class, Kept)>> = BTreeMap::new();
        // Admissions and removals: what decided, kept; the rest of what a
        // writer that stands signed, within its bound.
        let mut ledger_slots: BTreeMap<(Key, DeviceId), Kept> = BTreeMap::new();
        for (n, entry) in ledger_pool.iter().enumerate() {
            let record = &entry.0;
            let writer = &record.at.by;
            if let Some(signer) = self.ledger.decisive.get(&n).copied() {
                {
                    let kept = Kept {
                        record: record.clone(),
                        signer,
                    };
                    let removed_itself = matches!(&record.key,
                        Key::Device(device, DeviceField::Removed) if device == writer);
                    if removed_itself {
                        // A device that left: its own word stays, apart
                        // from any bound, so it stays out.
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
            }
            let signer = self
                .ledger
                .admitted
                .get(writer)
                .and_then(|admission| admission.key)
                .filter(|key| proof.signs(n, entry, key));
            match signer {
                Some(signer) => {
                    let kept = Kept {
                        record: record.clone(),
                        signer,
                    };
                    let slot = kept.record.slot();
                    let wins = ledger_slots.get(&slot).is_none_or(|held| {
                        if matches!(kept.record.key, Key::Device(_, DeviceField::Joined)) {
                            held.record.beats(&kept.record)
                        } else {
                            kept.record.beats(&held.record)
                        }
                    });
                    if wins {
                        if let Some(lost) = ledger_slots.insert(slot, kept) {
                            waiting.push((lost.record, Some(lost.signer)));
                        }
                    } else {
                        waiting.push((kept.record, Some(kept.signer)));
                    }
                }
                None => waiting.push(entry.clone()),
            }
        }
        for kept in ledger_slots.into_values() {
            by_writer
                .entry(kept.record.at.by.clone())
                .or_default()
                .push((Class::Other, kept));
        }
        // Everything else: only what a writer that stands signed with the
        // key it stands with.
        let mut ordinary: BTreeMap<DeviceId, Vec<Kept>> = BTreeMap::new();
        for (record, signer) in others {
            let key = self
                .ledger
                .admitted
                .get(&record.at.by)
                .and_then(|admission| admission.key);
            let checked =
                key.filter(|key| {
                    signer == Some(*key)
                        || self.trust.root.as_ref().is_some_and(|root| {
                            signed_by(self.trust.label, &root.key, &record, key)
                        })
                });
            match checked {
                Some(signer) => ordinary
                    .entry(record.at.by.clone())
                    .or_default()
                    .push(Kept { record, signer }),
                None => waiting.push((record, signer)),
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
            // What decided first, then newest first.
            list.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(b.1.record.at.cmp(&a.1.record.at))
                    .then(a.1.record.key.cmp(&b.1.record.key))
            });
            let mut held: BTreeMap<usize, usize> = BTreeMap::new();
            let (mut count, mut bytes, mut undecided) = (0usize, 0usize, 0usize);
            for (class, kept) in list {
                let size = record_bytes(&kept.record);
                if class == Class::Other {
                    if count >= self.caps.per_writer
                        || bytes.saturating_add(size) > self.caps.bytes_per_writer
                    {
                        waiting.push((kept.record, Some(kept.signer)));
                        continue;
                    }
                    if let Key::Device(device, _) = &kept.record.key {
                        if kept.record.key.ledger()
                            && !self.ledger.admitted.contains_key(device)
                            && !self.ledger.removed.contains_key(device)
                        {
                            undecided += 1;
                            if undecided > MAX_UNDECIDED_PER_WRITER {
                                waiting.push((kept.record, Some(kept.signer)));
                                continue;
                            }
                        }
                    }
                    if let Some(bucket) = self.bucket(&kept.record.key) {
                        let in_bucket = held.entry(bucket).or_default();
                        *in_bucket += 1;
                        if *in_bucket > self.bound(bucket) {
                            waiting.push((kept.record, Some(kept.signer)));
                            continue;
                        }
                    }
                }
                // One record per key and writer: what decided holds its
                // slot, and the writer's later word waits.
                let slot = records.entry(kept.record.key.clone()).or_default();
                if slot.contains_key(&kept.record.at.by) {
                    waiting.push((kept.record, Some(kept.signer)));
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
        // What waits: newest first, each once, within the bound.
        waiting.sort_by(|(a, _), (b, _)| {
            b.at.cmp(&a.at)
                .then(a.key.cmp(&b.key))
                .then(a.sig.cmp(&b.sig))
        });
        waiting.dedup_by(|(a, _), (b, _)| a.same(b));
        waiting.retain(|(record, _)| !self.holds(record));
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

    /// Reads who belongs from the admissions and removals, by the policy
    /// this copy trusts. `forced` reads as removed whatever the records
    /// say: what would stop standing with it.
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
                    let by = &entry.0.at.by;
                    ledger.admitted.get(by).is_some_and(|admission| {
                        admission.key.is_some_and(|key| proof.signs(n, entry, &key))
                            && may_remove(
                                Removal::OlderRemovesNewer,
                                (by, &admission.at),
                                (target, rank),
                            )
                    })
                };
                self.rank_pass(facts, proof, forced, &counts)
            }
            Removal::AnyRemovesAny => {
                // In stamp order, each removal by a device that stands then,
                // or by one the device it names removed (two that remove
                // each other both go), of a device that stands then.
                let mut order: Vec<usize> = facts.removals.values().flatten().copied().collect();
                order.sort_by(|a, b| {
                    let (x, y) = (&facts.pool[*a].0, &facts.pool[*b].0);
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
                    let by = &entry.0.at.by;
                    let Key::Device(target, _) = &entry.0.key else {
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
                    let stands = ledger.admitted.get(by).is_some_and(|admission| {
                        signs(admission.key)
                            && may_remove(
                                Removal::AnyRemovesAny,
                                (by, &admission.at),
                                (target, &held.at),
                            )
                    });
                    let answers = ledger
                        .removed
                        .get(by)
                        .is_some_and(|gone| gone.by == *target && signs(gone.admission.key));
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

    /// One pass over the admissions in stamp order. Each device is decided
    /// once, at the admission that counts for it: by then every device
    /// senior to it is decided, so whether its admitter stands and which
    /// removals of it count is known.
    fn rank_pass(
        &self,
        facts: &Facts<'_>,
        proof: &Proof<'_>,
        forced: Option<&DeviceId>,
        counts: &Counts<'_>,
    ) -> Ledger {
        let mut ledger = Ledger::default();
        let mut used: BTreeSet<PublicKey> = BTreeSet::new();
        let mut decided: BTreeSet<&DeviceId> = BTreeSet::new();
        for (place, (n, device, admit)) in facts.admits.iter().enumerate() {
            if decided.contains(device)
                || !self.counts_admit(&ledger, proof, facts, *n, device, admit)
            {
                continue;
            }
            let Some(key) = admit.key else {
                continue;
            };
            let writer = &facts.pool[*n].0.at.by;
            // A device senior to this admitter that stands and admitted it
            // too (later): that one counts instead.
            let outranked = facts.of.get(device).into_iter().flatten().any(|other| {
                let (m, _, other_admit) = &facts.admits[*other];
                *other != place
                    && ledger.senior(&facts.pool[*m].0.at.by, writer)
                    && self.counts_admit(&ledger, proof, facts, *m, device, other_admit)
            });
            if outranked || used.contains(&key) || ledger.admitted.len() >= self.caps.members {
                continue;
            }
            decided.insert(device);
            used.insert(key);
            let at = facts.pool[*n].0.at.clone();
            let admission = Admission {
                key: Some(key),
                kind: admit.kind.clone(),
                admits: admit.admits,
                by: writer.clone(),
                at,
            };
            let signer = if *device == writer {
                key
            } else {
                ledger
                    .admitted
                    .get(writer)
                    .and_then(|admission| admission.key)
                    .unwrap_or(key)
            };
            ledger.decisive.insert(*n, signer);
            let remover = if forced == Some(*device) {
                Some((*device).clone())
            } else {
                facts
                    .removals
                    .get(device)
                    .into_iter()
                    .flatten()
                    .find(|m| {
                        let entry = &facts.pool[**m];
                        if entry.0.at.by == **device {
                            proof.signs(**m, entry, &key)
                        } else {
                            counts(&ledger, **m, device, &admission.at)
                        }
                    })
                    .map(|m| {
                        let by = facts.pool[*m].0.at.by.clone();
                        let signer = if by == **device {
                            Some(key)
                        } else {
                            ledger.key_of(&by)
                        };
                        if let Some(signer) = signer {
                            ledger.decisive.insert(*m, signer);
                        }
                        by
                    })
            };
            match remover {
                Some(by) => {
                    ledger
                        .removed
                        .insert((*device).clone(), Gone { by, admission });
                }
                None => {
                    ledger.admitted.insert((*device).clone(), admission);
                }
            }
        }
        ledger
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
        let writer = &entry.0.at.by;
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
        ledger.admitted.get(writer).is_some_and(|admission| {
            admission.admits
                && admission.at < entry.0.at
                && admission.key.is_some_and(|key| proof.signs(n, entry, &key))
        })
    }

    /// The ledger records kept, as a pool to read again.
    fn ledger_pool(&self) -> Vec<Entry> {
        self.records
            .iter()
            .filter(|(key, _)| key.ledger())
            .flat_map(|(_, slot)| slot.values())
            .map(|kept| (kept.record.clone(), Some(kept.signer)))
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
        match self.ledger.admitted.get(target) {
            Some(held) => may_remove(self.trust.removal, (remover, &by.at), (target, &held.at)),
            None => !self.is_removed(target),
        }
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
            Key::Device(device, DeviceField::Removed) if device != me => {
                if !admitted.contains_key(me) {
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
        for (held, _) in self
            .pending
            .iter()
            .filter(|(held, _)| held.key == key && held.at.by == *me)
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
            .chain(
                self.pending
                    .iter()
                    .map(|(held, _)| held)
                    .filter(|held| Some(&held.at.by) == me),
            )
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

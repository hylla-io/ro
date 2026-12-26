//! Who wrote a record, proven: every record is signed by the device that
//! wrote it, with its own key ([`hushall_auth::RecordKey`]), and a device
//! takes a record only when the writer's key checks the signature. The
//! writer's id is its key ([`crate::DeviceId::of_key`]), so no lookup and no
//! admission is needed to check it. A device that passes records on therefore
//! needs no trust: it can drop a record, but it cannot change one or make
//! one in another device's name.
//!
//! The signature covers a fixed encoding of the record ([`signing_input`]),
//! after a label the application chooses ([`Trust::label`]) and the
//! household's id ([`crate::Root::id`]), so every
//! platform signs and checks the same bytes and a record counts in no other
//! household.

use std::fmt;
use std::sync::Arc;

use hushall_auth::{RecordKey, PUBLIC_KEY_BYTES, SIGNATURE_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DeviceId, HouseholdId, Key, Record, Refused, Root, Stamp};

/// The public half of a device's record key, as it travels: URL-safe
/// base64 of [`PUBLIC_KEY_BYTES`] bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey([u8; PUBLIC_KEY_BYTES]);

impl PublicKey {
    /// The public half of `key`.
    pub fn of(key: &RecordKey) -> Self {
        Self(key.public())
    }

    /// The key these bytes are; None when they are not [`PUBLIC_KEY_BYTES`].
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(bytes.try_into().ok()?))
    }

    /// The key a text names; None when it is no key.
    pub fn parse(text: &str) -> Option<Self> {
        Self::from_bytes(&hushall_auth::unb64(text)?)
    }

    /// Its bytes.
    pub fn as_bytes(&self) -> &[u8; PUBLIC_KEY_BYTES] {
        &self.0
    }

    /// Whether somebody can hold it ([`hushall_auth::is_sound_key`]).
    pub(crate) fn is_sound(&self) -> bool {
        hushall_auth::is_sound_key(&self.0)
    }

    /// Whether `signature` is what [`Signer::state`] gave for `parts` under
    /// `label` with this key.
    pub fn stated(&self, label: &str, parts: &[&[u8]], signature: &str) -> bool {
        self.verifies(&statement_input(label, parts), signature)
    }

    /// Whether `signature` (base64) is this key's signature of `message`.
    pub fn verifies(&self, message: &[u8], signature: &str) -> bool {
        hushall_auth::unb64(signature)
            .is_some_and(|signature| hushall_auth::verify_record(&self.0, message, &signature))
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hushall_auth::b64(&self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({self})")
    }
}

impl Serialize for PublicKey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("a key is 32 bytes in base64"))
    }
}

/// This device's identity in the household: its id and its record key. It
/// signs every record this device writes. Cheap to clone; the key's seed is
/// wiped when the last clone goes.
#[derive(Clone)]
pub struct Signer {
    id: DeviceId,
    key: Arc<RecordKey>,
}

impl Signer {
    /// Device `id`, signing with `key`.
    pub fn new(id: DeviceId, key: RecordKey) -> Self {
        Self {
            id,
            key: Arc::new(key),
        }
    }

    /// The device whose id is `key`'s public half, signing with `key`:
    /// how every device signs, since its id is its key.
    pub fn of(key: RecordKey) -> Self {
        let id = DeviceId::of_key(&PublicKey(key.public()));
        Self::new(id, key)
    }

    /// The device.
    pub fn id(&self) -> &DeviceId {
        &self.id
    }

    /// The public half of its key.
    pub fn public(&self) -> PublicKey {
        PublicKey(self.key.public())
    }

    /// This device's signature (base64) of `parts` under `label`: a
    /// statement to one asker, such as "I am this device", which is no
    /// record and never reads as one. The caller puts the asker's own fresh
    /// value among the parts, so a statement counts once.
    pub fn state(&self, label: &str, parts: &[&[u8]]) -> String {
        hushall_auth::b64(&self.key.sign(&statement_input(label, parts)))
    }

    /// The record `key` = `value` stamped `at`, signed under `label` for
    /// household `household`. The stamp is
    /// the caller's: [`crate::Household::write`] makes the right one.
    pub fn sign(
        &self,
        label: &str,
        household: &HouseholdId,
        key: Key,
        value: Value,
        at: Stamp,
    ) -> Record {
        let signature = self
            .key
            .sign(&signing_input(label, household, &key, &value, &at));
        Record {
            key,
            value,
            at,
            sig: Some(hushall_auth::b64(&signature)),
        }
    }
}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer")
            .field("id", &self.id)
            .field("public", &self.public())
            .finish_non_exhaustive()
    }
}

/// What one device trusts, and how it signs: the application's label, the
/// household's root, this device's own signer, and the application's rules
/// for its own keys and things.
#[derive(Clone, Debug, Default)]
pub struct Trust {
    /// The label every signature starts with: the application's own
    /// (`hushall_auth::Scheme::record_label`).
    pub label: &'static str,
    /// The household: its founding and its moves, which say who is its
    /// first computer. None while a device that joined has not learned it
    /// yet: then it takes no record.
    pub root: Option<Root>,
    /// This device's signer; None for a copy that only reads.
    pub signer: Option<Signer>,
    /// The key families the application declares, each with its own
    /// per-writer bound ([`crate::Family`]). Empty: every key it adds is
    /// capped as unknown.
    pub families: &'static [crate::Family],
    /// The kinds of thing whose runner only the first computer names
    /// ([`crate::Household::assignment`]).
    pub guarded: &'static [&'static str],
    /// The kinds of device, as admitted, that keep a heavy writer's bound
    /// ([`crate::MAX_PER_HEAVY_WRITER`], [`crate::MAX_HEAVY`] at once):
    /// those that write a choice for each thing. Empty: every writer keeps
    /// the plain bound.
    pub heavy: &'static [&'static str],
}

/// The bytes a statement's signature covers: the label, the word
/// "statement" and each part, every one after its length (4 bytes,
/// big-endian). A record's second part is a 32-byte id
/// ([`signing_input`]), so no statement is ever a record's bytes.
fn statement_input(label: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for bytes in [label.as_bytes(), b"statement"]
        .into_iter()
        .chain(parts.iter().copied())
    {
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// The bytes a record's signature covers:
///
/// ```text
/// part(label) part(household: its id, 32 bytes)
/// part(key text) part(value as canonical JSON)
/// wall_ms (8 bytes, big-endian) n (4 bytes, big-endian) part(writer id)
/// part(x) = length of x (4 bytes, big-endian) then x
/// ```
///
/// Canonical JSON: no spaces, object members by key in byte order, strings
/// as serde_json writes them, numbers only whole (a record with any other
/// number is refused, [`crate::Refused::Number`]).
pub fn signing_input(
    label: &str,
    household: &HouseholdId,
    key: &Key,
    value: &Value,
    at: &Stamp,
) -> Vec<u8> {
    let mut out = Vec::new();
    let part = |out: &mut Vec<u8>, bytes: &[u8]| {
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(bytes);
    };
    part(&mut out, label.as_bytes());
    part(&mut out, household.as_bytes());
    part(&mut out, key.to_string().as_bytes());
    let mut canonical = String::new();
    canonical_json(value, &mut canonical);
    part(&mut out, canonical.as_bytes());
    out.extend_from_slice(&at.wall_ms.to_be_bytes());
    out.extend_from_slice(&at.n.to_be_bytes());
    part(&mut out, at.by.as_str().as_bytes());
    out
}

fn canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(members) => {
            let mut sorted: Vec<(&String, &Value)> = members.iter().collect();
            sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (n, (name, item)) in sorted.into_iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(name.clone()).to_string());
                out.push(':');
                canonical_json(item, out);
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Whether `record` carries a signature of the right shape.
pub(crate) fn well_signed(record: &Record) -> bool {
    record.sig.as_deref().is_some_and(|sig| {
        hushall_auth::unb64(sig).is_some_and(|bytes| bytes.len() == SIGNATURE_BYTES)
    })
}

/// A record whose writer's signature was checked: it is that device's own word
/// in one household, whoever passed it on. Whether it counts is the household's
/// to say.
///
/// There is one way for a record that came from elsewhere to become one,
/// [`Proven::check`], and [`Household::merge`](crate::Household::merge) takes that way
/// too. So [`Household::proven`](crate::Household::proven) hands out what a copy keeps
/// without checking it again. A function that acts on another device's word asks
/// for this type, and then no unchecked record can reach it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proven {
    record: Record,
    household: HouseholdId,
}

/// A record that is not its writer's word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unproven {
    /// The record.
    pub record: Box<Record>,
    /// [`Refused::Unsigned`] or [`Refused::Forged`].
    pub why: Refused,
}

impl Proven {
    /// Takes `record` when the device it names as its writer signed it under
    /// `label` in `household`. That device's id is its key, so nothing else is
    /// needed to check it.
    pub fn check(label: &str, household: &HouseholdId, record: Record) -> Result<Self, Unproven> {
        let why = match record.at.by.key() {
            Some(key) if well_signed(&record) => {
                if signed_by(label, household, &record, &key) {
                    return Ok(Self::kept(household, record));
                }
                Refused::Forged
            }
            _ => Refused::Unsigned,
        };
        Err(Unproven {
            record: Box::new(record),
            why,
        })
    }

    /// A record a copy of `household` keeps: it was checked on its way in.
    pub(crate) fn kept(household: &HouseholdId, record: Record) -> Self {
        Self {
            record,
            household: *household,
        }
    }

    /// The record.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// The record, to be passed on or merged.
    pub fn into_record(self) -> Record {
        self.record
    }

    /// The household it was said in.
    pub fn household(&self) -> &HouseholdId {
        &self.household
    }
}

/// Whether `key` signed `record` under `label`, for `household`. Only
/// [`Proven::check`] asks.
fn signed_by(label: &str, household: &HouseholdId, record: &Record, key: &PublicKey) -> bool {
    #[cfg(test)]
    CHECKS.with(|checks| checks.set(checks.get() + 1));
    record.sig.as_deref().is_some_and(|sig| {
        key.verifies(
            &signing_input(label, household, &record.key, &record.value, &record.at),
            sig,
        )
    })
}

#[cfg(test)]
thread_local! {
    /// Signatures checked on this thread, for tests that bound the work.
    pub(crate) static CHECKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;

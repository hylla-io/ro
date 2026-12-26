//! Signed households for tests and benches: each device's key comes from
//! its name, and its id is that key, so a test can make any device's
//! records, honest or not. Never use these keys for anything real.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::remote::{self, Agent, Change, Host, Keys, Ledger, Row};
use crate::{
    DeviceField, DeviceId, Family, Household, Key, PublicKey, Record, RecordKey, Root, Signer,
    Stamp, Thing, Trust,
};

/// The label kit records are signed under.
pub const LABEL: &str = "hushall test record v1";

/// The name of each id this kit made, so it can sign as that id again.
fn names() -> &'static Mutex<BTreeMap<DeviceId, String>> {
    static NAMES: OnceLock<Mutex<BTreeMap<DeviceId, String>>> = OnceLock::new();
    NAMES.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The owner key of the household the device named `root` founds.
pub fn owner(root: &str) -> RecordKey {
    key(&format!("{root}'s recovery code"))
}

/// A household's id of these bytes, for fixed vectors of what a signature
/// covers.
pub fn household_id(bytes: [u8; 32]) -> crate::HouseholdId {
    crate::HouseholdId::of_bytes(bytes)
}

/// The household that begins with the device `first`, under an owner key
/// made from its id.
pub fn root_of(first: &DeviceId) -> Root {
    Root::found(first.clone(), PublicKey::of(&owner(first.as_str())))
}

/// `root` with a move more, as it travels, that names `named` as the next
/// owner key and is signed in its place by `holder`: a forgery unless
/// `named` is `holder`'s.
pub fn forged(
    root: &Root,
    owner: &RecordKey,
    first: &DeviceId,
    named: PublicKey,
    holder: &RecordKey,
) -> Value {
    root.forged(owner, first, named, holder)
}

/// A household whose first computer is `root`.
#[derive(Clone, Debug)]
pub struct Kit {
    root: String,
    families: &'static [Family],
    guarded: &'static [&'static str],
    heavy: &'static [&'static str],
}

/// The key of the device named `name`, made from its name.
pub fn key(name: &str) -> RecordKey {
    let mut seed = [0u8; 32];
    for (n, byte) in name.bytes().enumerate() {
        seed[n % 32] ^= byte.rotate_left((n % 8) as u32);
    }
    seed[31] ^= name.len() as u8;
    seed[30] ^= 0x5a;
    RecordKey::from_seed(&seed).expect("32 bytes are a seed")
}

/// The public key of the device named `name`.
pub fn public(name: &str) -> PublicKey {
    PublicKey::from_bytes(&key(name).public()).expect("a key is 32 bytes")
}

/// The id of the device named `name`: its key.
pub fn id(name: &str) -> DeviceId {
    let id = DeviceId::of_key(&public(name));
    names()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(id.clone())
        .or_insert_with(|| name.to_owned());
    id
}

/// The name of a device this kit made the id of.
pub fn name_of(id: &DeviceId) -> Option<String> {
    names()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(id)
        .cloned()
}

/// The signer of the device named `name`.
pub fn signer(name: &str) -> Signer {
    Signer::new(id(name), key(name))
}

/// A stamp at `wall_ms` with counter `n`, by the device named `by`.
pub fn at(wall_ms: u64, n: u32, by: &str) -> Stamp {
    Stamp {
        wall_ms,
        n,
        by: id(by),
    }
}

impl Kit {
    /// A household whose first computer is named `root`.
    pub fn new(root: &str) -> Self {
        Self {
            root: root.to_owned(),
            families: &[],
            guarded: &[],
            heavy: &[],
        }
    }

    /// The same household, whose application declares `families`.
    pub fn with_families(mut self, families: &'static [Family]) -> Self {
        self.families = families;
        self
    }

    /// The same household, whose application guards the runner of things
    /// of these kinds.
    pub fn with_guarded(mut self, guarded: &'static [&'static str]) -> Self {
        self.guarded = guarded;
        self
    }

    /// The same household, whose application gives devices admitted as
    /// these kinds a heavy writer's bound.
    pub fn with_heavy(mut self, heavy: &'static [&'static str]) -> Self {
        self.heavy = heavy;
        self
    }

    /// Its founding: the first computer and the owner key ([`owner`]).
    pub fn root(&self) -> Root {
        Root::found(id(&self.root), PublicKey::of(&owner(&self.root)))
    }

    /// What device `me` trusts and signs with.
    pub fn trust(&self, me: &str) -> Trust {
        Trust {
            label: LABEL,
            root: Some(self.root()),
            signer: Some(signer(me)),
            families: self.families,
            guarded: self.guarded,
            heavy: self.heavy,
        }
    }

    /// An empty copy as device `me` keeps it.
    pub fn household(&self, me: &str) -> Household {
        Household::trusting(self.trust(me))
    }

    /// A copy as device `me` keeps it, holding `records`.
    pub fn with(&self, me: &str, records: impl IntoIterator<Item = Record>) -> Household {
        let mut household = self.household(me);
        household.merge(records);
        household
    }

    /// `key` as the device named `name` writes it for its own work: as it is
    /// for the first computer, else under its own name ([`Key::own`]).
    pub fn mine(&self, name: &str, key: Key) -> Key {
        if name == self.root {
            key
        } else {
            key.own(&id(name))
        }
    }

    /// The record `key` = `value` stamped `at`, signed by its writer (a
    /// device this kit named).
    pub fn signed(&self, key: Key, value: Value, at: Stamp) -> Record {
        let name = name_of(&at.by).expect("the writer is a device this kit named");
        self.signed_as(&name, key, value, at)
    }

    /// The record `key` = `value` stamped `at`, signed by the device named
    /// `as_` whatever the stamp says: a forgery when they differ.
    pub fn signed_as(&self, as_: &str, key: Key, value: Value, at: Stamp) -> Record {
        signer(as_).sign(LABEL, self.root().id(), key, value, at)
    }

    /// The first computer admitting itself, as a Mac, at `wall_ms`.
    pub fn founding(&self, wall_ms: u64) -> Record {
        let root = self.root.clone();
        self.admit(&root, "mac", at(wall_ms, 0, &root))
    }

    /// The admission of `device` as `kind`, written `at` (by the first
    /// computer, when `at` says so).
    pub fn admit(&self, device: &str, kind: &str, at: Stamp) -> Record {
        self.signed(
            Key::Device(id(device), DeviceField::Joined),
            json!({ "kind": kind }),
            at,
        )
    }

    /// What device `me` trusts once the household is as `root` says.
    pub fn trust_in(&self, me: &str, root: &Root) -> Trust {
        Trust {
            root: Some(root.clone()),
            ..self.trust(me)
        }
    }

    /// The admission of `device` as `kind` in the time of `root`'s first
    /// computer ([`Root::run`]), written `at`.
    pub fn admit_in(&self, root: &Root, device: &str, kind: &str, at: Stamp) -> Record {
        let value = match root.run() {
            "" => json!({ "kind": kind }),
            run => json!({ "kind": kind, "run": run }),
        };
        self.signed(Key::Device(id(device), DeviceField::Joined), value, at)
    }

    /// The removal of `device` in the time of `root`'s first computer,
    /// written `at`.
    pub fn remove_in(&self, root: &Root, device: &str, at: Stamp) -> Record {
        let value = match root.run() {
            "" => json!(true),
            run => json!({ "run": run }),
        };
        self.signed(Key::Device(id(device), DeviceField::Removed), value, at)
    }

    /// The removal of `device`, written `at` (a leave, when `at` is by the
    /// device itself).
    pub fn remove(&self, device: &str, at: Stamp) -> Record {
        self.signed(
            Key::Device(id(device), DeviceField::Removed),
            json!(true),
            at,
        )
    }

    /// `device` leaving by itself at `wall_ms`.
    pub fn leave(&self, device: &str, wall_ms: u64) -> Record {
        self.remove(device, at(wall_ms, 0, device))
    }
}

/// A runner's rows in memory. A clone is a copy, as a disk is after a
/// restart.
#[derive(Clone, Debug, Default)]
pub struct MemoryLedger {
    /// The rows, in the order they were first kept.
    pub rows: Vec<Row>,
    /// Whether a commit fails and writes nothing, as with a full disk.
    pub full: bool,
    /// Whether a commit writes everything and still says that it failed, as
    /// when the disk's last word is lost.
    pub unsure: bool,
}

/// [`MemoryLedger::full`], or [`MemoryLedger::unsure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl Ledger for MemoryLedger {
    type Error = Full;
    fn rows(&self) -> Result<Vec<Row>, Full> {
        Ok(self.rows.clone())
    }
    fn commit(&mut self, changes: &[Change]) -> Result<(), Full> {
        if self.full {
            return Err(Full);
        }
        for change in changes {
            change.apply(&mut self.rows);
        }
        if self.unsure {
            return Err(Full);
        }
        Ok(())
    }
}

/// A runner's settings, as plain values.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// The keys of every thing.
    pub keys: Keys,
    /// Whether it can work.
    pub agent: Agent,
    /// Every asker's daily limit.
    pub day_limit: u64,
}

impl Default for Settings {
    /// Ready, with the money of one attempt for each day.
    fn default() -> Self {
        Self {
            keys: Keys::Here,
            agent: Agent::Ready,
            day_limit: remote::MAX_RUN_MICRO_USD,
        }
    }
}

impl Host for Settings {
    fn keys(&self, _: &Thing) -> Keys {
        self.keys
    }
    fn agent(&self) -> Agent {
        self.agent
    }
    fn day_limit(&self, _: &DeviceId) -> u64 {
        self.day_limit
    }
}

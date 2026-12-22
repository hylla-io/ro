//! Signed households for tests and benches: each device's key comes from
//! its name, so a test can make any device's records, honest or not.
//! Never use these keys for anything real.

use serde_json::{json, Value};

use crate::{
    DeviceField, DeviceId, Family, Household, Key, PublicKey, Record, RecordKey, Removal, Root,
    Signer, Stamp, Trust,
};

/// The label kit records are signed under.
pub const LABEL: &str = "hushall test record v1";

/// A household whose first device is `root`.
#[derive(Clone, Debug)]
pub struct Kit {
    root: DeviceId,
    families: &'static [Family],
    removal: Removal,
}

/// The id `name` is; panics on a name no id can be.
pub fn id(name: &str) -> DeviceId {
    DeviceId::new(name).expect("a kit name is an id")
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

/// The signer of the device named `name`.
pub fn signer(name: &str) -> Signer {
    Signer::new(id(name), key(name))
}

/// The public key of the device named `name`.
pub fn public(name: &str) -> PublicKey {
    signer(name).public()
}

/// A stamp at `wall_ms` with counter `n`, by `by`.
pub fn at(wall_ms: u64, n: u32, by: &str) -> Stamp {
    Stamp {
        wall_ms,
        n,
        by: id(by),
    }
}

impl Kit {
    /// A household whose first device is `root`.
    pub fn new(root: &str) -> Self {
        Self {
            root: id(root),
            families: &[],
            removal: Removal::default(),
        }
    }

    /// The same household, whose application declares `families`.
    pub fn with_families(mut self, families: &'static [Family]) -> Self {
        self.families = families;
        self
    }

    /// The same household, removing by `removal`.
    pub fn with_removal(mut self, removal: Removal) -> Self {
        self.removal = removal;
        self
    }

    /// Its first device.
    pub fn root(&self) -> Root {
        Root {
            id: self.root.clone(),
            key: public(self.root.as_str()),
        }
    }

    /// What device `me` trusts and signs with.
    pub fn trust(&self, me: &str) -> Trust {
        Trust {
            label: LABEL,
            root: Some(self.root()),
            signer: Some(signer(me)),
            families: self.families,
            removal: self.removal,
            guarded: &[],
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

    /// The record `key` = `value` stamped `at`, signed by its writer.
    pub fn signed(&self, key: Key, value: Value, at: Stamp) -> Record {
        signer(at.by.as_str()).sign(LABEL, &self.root().key, key, value, at)
    }

    /// The record `key` = `value` stamped `at`, signed by `as_` whatever
    /// the stamp says: a forgery when they differ.
    pub fn signed_as(&self, as_: &str, key: Key, value: Value, at: Stamp) -> Record {
        signer(as_).sign(LABEL, &self.root().key, key, value, at)
    }

    /// The first device admitting itself at `wall_ms`.
    pub fn founding(&self, wall_ms: u64) -> Record {
        let root = self.root.as_str().to_owned();
        self.admit(&root, "mac", true, at(wall_ms, 0, &root))
    }

    /// The admission of `device` (with its kit key) as `kind`, written `at`.
    pub fn admit(&self, device: &str, kind: &str, admits: bool, at: Stamp) -> Record {
        self.signed(
            Key::Device(id(device), DeviceField::Joined),
            json!({"key": public(device), "kind": kind, "admits": admits}),
            at,
        )
    }

    /// The removal of `device`, written `at`.
    pub fn remove(&self, device: &str, at: Stamp) -> Record {
        self.signed(
            Key::Device(id(device), DeviceField::Removed),
            json!(true),
            at,
        )
    }
}

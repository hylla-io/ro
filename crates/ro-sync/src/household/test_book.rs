//! A household for tests, written record by record, each signed by its
//! writer's own key.

use std::collections::BTreeMap;

use hushall::{
    DeviceField, DeviceId, Hlc, Household, Key, Record, RecordKey, Refused, Root, Signer, Trust,
};
use serde_json::{json, Value};

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

/// Writes records as `by`, each signed with its own key, at a time that
/// only grows. "mac" is the household's first device.
pub(crate) struct Book {
    pub(crate) household: Household,
    pub(crate) hlc: Hlc,
    pub(crate) at: u64,
    pub(crate) root: String,
    pub(crate) signers: BTreeMap<String, Signer>,
}

impl Book {
    pub(crate) fn new() -> Self {
        Self::rooted("mac", RecordKey::generate().unwrap())
    }

    /// A book whose first device is `root`, signing with `key`.
    pub(crate) fn rooted(root: &str, key: RecordKey) -> Self {
        let first = Signer::new(id(root), key);
        let household = Household::trusting(Trust {
            label: crate::auth::SCHEME.record_label,
            root: Some(Root {
                id: id(root),
                key: first.public(),
            }),
            signer: None,
            families: crate::household::key_sets::FAMILIES,
            removal: crate::household::REMOVAL,
            guarded: crate::household::GUARDED,
        });
        Self {
            household,
            hlc: Hlc::default(),
            at: 1_000,
            root: root.to_owned(),
            signers: BTreeMap::from([(root.to_owned(), first)]),
        }
    }

    pub(crate) fn signer(&mut self, by: &str) -> Signer {
        self.signers
            .entry(by.to_owned())
            .or_insert_with(|| Signer::new(id(by), RecordKey::generate().unwrap()))
            .clone()
    }

    pub(crate) fn put(&mut self, by: &str, key: Key, value: Value) -> &mut Self {
        self.try_put(by, key, value).unwrap();
        self
    }

    /// Writes as `by`, signed by its own key, as a device that may lie
    /// would: the household here still says whether it takes it.
    pub(crate) fn try_put(&mut self, by: &str, key: Key, value: Value) -> Result<Record, Refused> {
        self.at += 1;
        let signer = self.signer(by);
        self.household
            .write_as(&signer, &mut self.hlc, self.at, key, value)
    }

    /// A device the first device admitted (or the first device itself),
    /// that named itself.
    pub(crate) fn device(&mut self, who: &str, name: &str, kind: &str) -> &mut Self {
        let key = self.signer(who).public();
        let admits = !matches!(kind, "iphone" | "ipad");
        let root = self.root.clone();
        self.put(
            &root,
            Key::Device(id(who), DeviceField::Joined),
            json!({"key": key, "kind": kind, "admits": admits}),
        )
        .put(who, Key::Device(id(who), DeviceField::Name), json!(name))
    }
}

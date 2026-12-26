//! A household for tests, written record by record, each signed by its
//! writer's own key.

use std::collections::BTreeMap;

use hushall::testkit::key;
use hushall::{DeviceField, Hlc, Household, Key, Record, RecordKey, Refused, Root, Signer, Trust};
use serde_json::{json, Value};

/// Writes records as `by`, each signed with its own key, at a time that
/// only grows. "mac" is the household's first computer. A name stands for
/// the device whose key the name makes ([`hushall::testkit::id`]); a
/// sidecar's own name is its id.
pub(crate) struct Book {
    pub(crate) household: Household,
    pub(crate) hlc: Hlc,
    pub(crate) at: u64,
    pub(crate) root: String,
    pub(crate) signers: BTreeMap<String, Signer>,
}

impl Book {
    pub(crate) fn new() -> Self {
        Self::rooted("mac", key("mac"))
    }

    /// A book whose first computer is `root`, signing with `key`.
    pub(crate) fn rooted(root: &str, key: RecordKey) -> Self {
        let first = Signer::of(key);
        let household = Household::trusting(Trust {
            label: crate::auth::SCHEME.record_label,
            root: Some(Root::found(
                first.id().clone(),
                hushall::testkit::public("code"),
            )),
            signer: None,
            families: crate::household::key_sets::FAMILIES,
            guarded: crate::household::GUARDED,
            heavy: crate::household::HEAVY,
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
            .or_insert_with(|| Signer::of(key(by)))
            .clone()
    }

    /// The id of the device `who` names here.
    pub(crate) fn id(&mut self, who: &str) -> hushall::DeviceId {
        self.signer(who).id().clone()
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

    /// Writes as `by` even past its bounds, as a build that does not refuse
    /// would: signed and merged, so the household keeps what its rules let
    /// it keep.
    pub(crate) fn put_past_bounds(&mut self, by: &str, key: Key, value: Value) -> &mut Self {
        self.at += 1;
        let signer = self.signer(by);
        let root = self
            .household
            .trust()
            .root
            .clone()
            .expect("a book has a root");
        let at = self.hlc.stamp(self.at, signer.id());
        let record = signer.sign(crate::auth::SCHEME.record_label, root.id(), key, value, at);
        self.household.merge([record]);
        self
    }

    /// A device the first computer admitted (or the first computer
    /// itself), that named itself.
    pub(crate) fn device(&mut self, who: &str, name: &str, kind: &str) -> &mut Self {
        let device = self.id(who);
        let root = self.root.clone();
        self.put(
            &root,
            Key::Device(device.clone(), DeviceField::Joined),
            json!({ "kind": kind }),
        )
        .put(who, Key::Device(device, DeviceField::Name), json!(name))
    }
}

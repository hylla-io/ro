//! Where a device keeps its copy of the household between runs.

use crate::{DeviceId, Household, Key, Record, Trust};

/// A device's kept copy of the household, as an application stores it: in
/// its own database, a file, or memory. The core never touches storage
/// itself.
///
/// Keeping is per key and writer: a record replaces the one kept for the
/// same [`Key`](crate::Key) and the same writer, which is exactly what
/// [`Household::merge`] reports as kept. Records it cannot read are the
/// store's to skip.
pub trait Store {
    /// Why the store failed.
    type Error;
    /// Every record kept.
    fn load(&self) -> Result<Vec<Record>, Self::Error>;
    /// Keeps records that are new here, each in place of the one kept for
    /// its key and writer.
    fn keep(&self, records: &[Record]) -> Result<(), Self::Error>;
    /// Forgets the records kept for these keys and writers
    /// ([`Merged::dropped`](crate::Merged)).
    fn forget(&self, slots: &[(Key, DeviceId)]) -> Result<(), Self::Error> {
        let _ = slots;
        Ok(())
    }
    /// What this device trusts and signs with: the application's label,
    /// the household's first device, and this device's own key.
    fn trust(&self) -> Result<Trust, Self::Error>;
}

impl Household {
    /// The household as `store` keeps it, trusting what it says. A kept
    /// row that is not kept now (it can never count, its writer no longer
    /// belongs, or a bound let it go) is forgotten; this device's own rows
    /// that wait for its admission stay.
    pub fn load<S: Store + ?Sized>(store: &S) -> Result<Self, S::Error> {
        let mut household = Self::trusting(store.trust()?);
        let rows = store.load()?;
        if household.first().is_none() {
            household.merge(rows);
            return Ok(household);
        }
        let me = household
            .trust()
            .signer
            .as_ref()
            .map(|signer| signer.id().clone());
        household.merge(rows.iter().cloned());
        let gone: Vec<(Key, DeviceId)> = rows
            .iter()
            .filter(|row| {
                let own = Some(&row.at.by) == me.as_ref();
                !(household.holds(row) || own && household.waits(row))
            })
            .map(|row| (row.key.clone(), row.at.by.clone()))
            .collect();
        if !gone.is_empty() {
            store.forget(&gone)?;
        }
        Ok(household)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::{DeviceField, Hlc, Key};

    /// A store in memory: one record per key and writer.
    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<(String, String), Record>>);

    impl Store for Memory {
        type Error = ();
        fn load(&self) -> Result<Vec<Record>, ()> {
            Ok(self.0.borrow().values().cloned().collect())
        }
        fn trust(&self) -> Result<Trust, ()> {
            Ok(crate::testkit::Kit::new("studio").trust("studio"))
        }
        fn keep(&self, records: &[Record]) -> Result<(), ()> {
            for record in records {
                let slot = (record.key.to_string(), record.at.by.to_string());
                self.0.borrow_mut().insert(slot, record.clone());
            }
            Ok(())
        }
        fn forget(&self, slots: &[(Key, DeviceId)]) -> Result<(), ()> {
            for (key, writer) in slots {
                self.0
                    .borrow_mut()
                    .remove(&(key.to_string(), writer.to_string()));
            }
            Ok(())
        }
    }

    #[test]
    fn what_a_merge_keeps_loads_back_as_the_same_household() {
        let studio = crate::testkit::id("studio");
        let mut hlc = Hlc::default();
        let store = Memory::default();
        let mut household = Household::trusting(store.trust().unwrap());
        let founding = household
            .write(
                &studio,
                &mut hlc,
                999,
                Key::Device(studio.clone(), DeviceField::Joined),
                json!({"kind": "mac"}),
            )
            .unwrap();
        store.keep(&[founding]).unwrap();
        for (n, name) in ["Studio", "Kitchen"].into_iter().enumerate() {
            let record = household
                .write(
                    &studio,
                    &mut hlc,
                    1_000 + n as u64,
                    Key::Device(studio.clone(), DeviceField::Name),
                    json!(name),
                )
                .unwrap();
            store.keep(&[record]).unwrap();
        }
        // A row from a build before signatures is not taken, and goes.
        let old: Record = serde_json::from_value(json!({
            "key": "usual", "value": ["studio"], "at": {"wall_ms": 5, "n": 0, "by": "studio"}
        }))
        .unwrap();
        store.keep(&[old]).unwrap();
        assert_eq!(store.0.borrow().len(), 3);
        assert_eq!(Household::load(&store).unwrap(), household);
        assert_eq!(
            store.0.borrow().len(),
            2,
            "one record per key and writer, the old row gone"
        );
        assert_eq!(Household::load(&store).unwrap(), household);
        assert_eq!(
            Household::load(&store)
                .unwrap()
                .device(&studio)
                .unwrap()
                .name
                .as_deref(),
            Some("Kitchen")
        );
    }
}

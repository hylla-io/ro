//! Where a device keeps its copy of the household between runs.

use crate::{Household, Record};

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
}

impl Household {
    /// The household as `store` keeps it.
    pub fn load<S: Store + ?Sized>(store: &S) -> Result<Self, S::Error> {
        let mut household = Self::new();
        household.merge(store.load()?);
        Ok(household)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::{DeviceField, DeviceId, Hlc, Key};

    /// A store in memory: one record per key and writer.
    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<(String, String), Record>>);

    impl Store for Memory {
        type Error = ();
        fn load(&self) -> Result<Vec<Record>, ()> {
            Ok(self.0.borrow().values().cloned().collect())
        }
        fn keep(&self, records: &[Record]) -> Result<(), ()> {
            for record in records {
                let slot = (record.key.to_string(), record.at.by.to_string());
                self.0.borrow_mut().insert(slot, record.clone());
            }
            Ok(())
        }
    }

    #[test]
    fn what_a_merge_keeps_loads_back_as_the_same_household() {
        let studio = DeviceId::new("studio").unwrap();
        let mut hlc = Hlc::default();
        let mut household = Household::new();
        let store = Memory::default();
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
        let joined = household
            .write(
                &studio,
                &mut hlc,
                1_002,
                Key::Device(studio.clone(), DeviceField::Joined),
                json!(true),
            )
            .unwrap();
        store.keep(&[joined]).unwrap();
        assert_eq!(store.0.borrow().len(), 2, "one record per key and writer");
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

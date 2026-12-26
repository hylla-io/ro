//! The system's secret store, for tests: it holds seeds in memory, and says
//! no when told to.

use std::collections::BTreeMap;
use std::sync::Mutex;

use zeroize::Zeroizing;

use super::first::{found, CodeKeeper, NotKept};
use crate::sidecar::Sidecar;

#[derive(Default)]
pub(crate) struct FakeKeeper {
    pub(crate) seeds: Mutex<BTreeMap<String, String>>,
    /// It refuses everything while true, as a locked Keychain does.
    pub(crate) locked: Mutex<bool>,
}

impl FakeKeeper {
    pub(crate) fn lock(&self, locked: bool) {
        *self.locked.lock().unwrap() = locked;
    }

    pub(crate) fn held(&self) -> Vec<String> {
        self.seeds.lock().unwrap().keys().cloned().collect()
    }

    fn open(&self) -> Result<(), NotKept> {
        if *self.locked.lock().unwrap() {
            return Err(NotKept);
        }
        Ok(())
    }
}

impl CodeKeeper for FakeKeeper {
    fn keep(&self, owner: &str, seed: &str) -> Result<(), NotKept> {
        self.open()?;
        self.seeds
            .lock()
            .unwrap()
            .insert(owner.to_owned(), seed.to_owned());
        Ok(())
    }

    fn read(&self, owner: &str) -> Result<Option<Zeroizing<String>>, NotKept> {
        self.open()?;
        Ok(self
            .seeds
            .lock()
            .unwrap()
            .get(owner)
            .cloned()
            .map(Zeroizing::new))
    }

    fn forget(&self, owner: &str) -> Result<(), NotKept> {
        self.open()?;
        self.seeds.lock().unwrap().remove(owner);
        Ok(())
    }
}

/// A computer that founded its own group, as the app has it at its start.
pub(crate) fn founded() -> Sidecar {
    let sidecar = Sidecar::in_memory().unwrap();
    assert!(found(&sidecar, &FakeKeeper::default()).unwrap());
    sidecar
}

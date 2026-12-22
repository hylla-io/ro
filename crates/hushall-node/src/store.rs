//! The household as a JSON file: written whole to a new file, then renamed
//! over the old one, so a crash leaves the old copy or the new one.

use std::path::{Path, PathBuf};

use hushall::{Household, Record};
use serde_json::Value;

/// The file a node keeps its household in.
#[derive(Clone, Debug)]
pub struct FileStore {
    path: PathBuf,
}

impl FileStore {
    /// The store in `dir`, made if missing.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(Self {
            path: dir.join("household.json"),
        })
    }

    /// The household as kept; empty when there is none yet. A record this
    /// build cannot read is skipped, and the others kept.
    pub fn load(&self) -> std::io::Result<Household> {
        let text = match std::fs::read(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Household::new())
            }
            Err(error) => return Err(error),
        };
        let values: Vec<Value> = serde_json::from_slice(&text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let mut household = Household::new();
        household.merge(
            values
                .into_iter()
                .filter_map(|value| serde_json::from_value::<Record>(value).ok()),
        );
        Ok(household)
    }

    /// Keeps `household` whole.
    pub fn save(&self, household: &Household) -> std::io::Result<()> {
        let records: Vec<&Record> = household.records().collect();
        let text = serde_json::to_vec_pretty(&records)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let fresh = self.path.with_extension("json.new");
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use hushall::{DeviceField, DeviceId, Hlc, Key};
    use serde_json::json;

    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hushall-node-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_household_comes_back_as_saved_and_an_unreadable_record_is_skipped() {
        let dir = dir("round");
        let store = FileStore::open(&dir).unwrap();
        assert_eq!(store.load().unwrap(), Household::new(), "nothing yet");
        let studio = DeviceId::new("studio").unwrap();
        let mut household = Household::new();
        let mut hlc = Hlc::default();
        for (key, value) in [
            (
                Key::Device(studio.clone(), DeviceField::Joined),
                json!(true),
            ),
            (
                Key::Device(studio.clone(), DeviceField::Name),
                json!("Studio"),
            ),
            (Key::parse("later/kind").unwrap(), json!({"new": 1})),
        ] {
            household
                .write(&studio, &mut hlc, 1_000, key, value)
                .unwrap();
        }
        store.save(&household).unwrap();
        assert_eq!(store.load().unwrap(), household);

        let mut values: Value =
            serde_json::from_slice(&std::fs::read(dir.join("household.json")).unwrap()).unwrap();
        values.as_array_mut().unwrap().push(json!({"key": "usual"}));
        std::fs::write(dir.join("household.json"), values.to_string()).unwrap();
        assert_eq!(store.load().unwrap(), household);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

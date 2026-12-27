//! The household as a JSON file: written whole to a new file, then renamed
//! over the old one, so a crash leaves the old copy or the new one.

use std::io::Write;
use std::path::{Path, PathBuf};

use hushall::remote::{Change, Ledger, Row};
use hushall::{Household, Record, RecordKey, Root, Trust};
use serde_json::Value;

/// The file a node keeps its record key in.
pub const RECORD_KEY_FILE: &str = "record.key";
/// The file a node keeps the household's root in.
pub const ROOT_FILE: &str = "root.json";

fn invalid(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
}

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

    /// The household as kept, trusting `trust`; empty when there is none
    /// yet. A record this build cannot read, or that is not signed as
    /// `trust` wants, is skipped, and the others kept.
    pub fn load(&self, trust: Trust) -> std::io::Result<Household> {
        let mut household = Household::trusting(trust);
        let text = match std::fs::read(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(household),
            Err(error) => return Err(error),
        };
        let values: Vec<Value> = serde_json::from_slice(&text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        household.merge(
            values
                .into_iter()
                .filter_map(|value| serde_json::from_value::<Record>(value).ok()),
        );
        Ok(household)
    }

    /// This node's record key: made once, then kept in the folder, readable
    /// by its owner alone. Never sent.
    pub fn record_key(&self) -> std::io::Result<RecordKey> {
        let path = self.folder().join(RECORD_KEY_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => hushall_auth::unb64(text.trim())
                .and_then(|seed| RecordKey::from_seed(&seed))
                .ok_or_else(|| invalid("an unreadable record key")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.new_record_key(),
            Err(error) => Err(error),
        }
    }

    /// A new record key in place of the old one, which is lost: the node
    /// starts over as a new device.
    pub fn new_record_key(&self) -> std::io::Result<RecordKey> {
        let key = RecordKey::generate().map_err(|_| invalid("no random numbers"))?;
        let path = self.folder().join(RECORD_KEY_FILE);
        crate::node::write_private(&path, hushall_auth::b64(key.seed()).as_bytes())?;
        Ok(key)
    }

    /// The root, as the bench told it; None before.
    pub fn root(&self) -> std::io::Result<Option<Root>> {
        match std::fs::read(self.folder().join(ROOT_FILE)) {
            Ok(text) => serde_json::from_slice(&text).map(Some).map_err(invalid),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Keeps the household's root.
    pub fn set_root(&self, root: &Root) -> std::io::Result<()> {
        let text = serde_json::to_vec(root).map_err(invalid)?;
        std::fs::write(self.folder().join(ROOT_FILE), text)
    }

    fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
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

/// The file a node keeps the rows of the runs it was asked for in.
pub const RUNS_FILE: &str = "runs.json";

/// A node's rows ([`hushall::remote::Ledger`]) as a JSON file, written whole to a
/// new file that is on the disk before it takes the old one's place: so the
/// changes of one commit are there together, or none is.
#[derive(Debug)]
pub struct FileLedger {
    path: PathBuf,
    rows: Vec<Row>,
}

impl FileLedger {
    /// The rows kept in `dir`; none when there is no file yet. A file that
    /// does not read is an error: its caps would be lost.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        let path = dir.join(RUNS_FILE);
        let rows = match std::fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).map_err(invalid)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(Self { path, rows })
    }

    /// Keeps `rows` in place of those held, once they are on disk.
    fn save(&mut self, rows: Vec<Row>) -> std::io::Result<()> {
        let fresh = self.path.with_extension("json.new");
        let mut file = std::fs::File::create(&fresh)?;
        file.write_all(&serde_json::to_vec_pretty(&rows).map_err(invalid)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&fresh, &self.path)?;
        // The new name itself. Windows opens no folder as a file.
        #[cfg(unix)]
        if let Some(folder) = self.path.parent() {
            std::fs::File::open(folder)?.sync_all()?;
        }
        self.rows = rows;
        Ok(())
    }
}

impl Ledger for FileLedger {
    type Error = std::io::Error;
    fn rows(&self) -> std::io::Result<Vec<Row>> {
        Ok(self.rows.clone())
    }
    fn commit(&mut self, changes: &[Change]) -> std::io::Result<()> {
        let mut rows = self.rows.clone();
        for change in changes {
            change.apply(&mut rows);
        }
        self.save(rows)
    }
}

#[cfg(test)]
mod tests {
    use hushall::testkit::{self, Kit};
    use hushall::{DeviceField, Hlc, Key};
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
        let kit = Kit::new("studio");
        assert_eq!(
            store.load(kit.trust("studio")).unwrap(),
            Household::new(),
            "nothing yet"
        );
        let studio = testkit::id("studio");
        let mut household = kit.household("studio");
        let mut hlc = Hlc::default();
        for (key, value) in [
            (
                Key::Device(studio.clone(), DeviceField::Joined),
                json!({"kind": "mac"}),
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
        assert_eq!(store.load(kit.trust("studio")).unwrap(), household);

        let mut values: Value =
            serde_json::from_slice(&std::fs::read(dir.join("household.json")).unwrap()).unwrap();
        values.as_array_mut().unwrap().push(json!({"key": "usual"}));
        // A record with no signature, as a build before signing kept it.
        values.as_array_mut().unwrap().push(
            json!({"key": format!("device/{studio}/name"), "value": "Old", "at": {"wall_ms": 2_000, "n": 0, "by": studio}}),
        );
        std::fs::write(dir.join("household.json"), values.to_string()).unwrap();
        assert_eq!(store.load(kit.trust("studio")).unwrap(), household);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rows_come_back_after_a_restart_and_what_ran_is_over() {
        use hushall::remote::{end, restarted, Desk};
        use hushall::run::{RunId, RunState, Stop};
        let dir = dir("runs");
        std::fs::create_dir_all(&dir).unwrap();
        let (air, run) = (testkit::id("air"), RunId::new("r1").unwrap());
        let row = |attempt| Row {
            asker: air.clone(),
            run: run.clone(),
            attempt,
            body_sha256: Some("ab".into()),
            state: RunState::Running,
            seq: 1,
            reserved: 5,
            spent: None,
            end_ms: 6,
            result_sha256: None,
            at_ms: 7,
            cleared: false,
            read_ms: 0,
            heard: false,
        };
        let mut ledger = FileLedger::open(&dir).unwrap();
        assert_eq!(ledger.rows().unwrap(), []);
        let rows = [1, 2, 3].map(|attempt| Change::Keep(row(attempt)));
        ledger.commit(&rows).unwrap();
        let (at, mut desk) = ((&air, &run, 1), Desk::default());
        end(&mut ledger, &mut desk, at, RunState::Done, Some(4), None).unwrap();
        // A commit that fails leaves nothing of its changes, here or on disk.
        let fresh = dir.join("runs.json.new");
        std::fs::create_dir(&fresh).unwrap();
        let changes = [Change::Forget(row(1)), Change::Keep(row(4))];
        assert!(ledger.commit(&changes).is_err());
        assert_eq!(ledger.rows().unwrap().len(), 3);
        std::fs::remove_dir(&fresh).unwrap();
        ledger.commit(&[Change::Forget(row(3))]).unwrap();
        drop(ledger);

        let mut ledger = FileLedger::open(&dir).unwrap();
        restarted(&mut ledger).unwrap();
        let state = |attempt| {
            let rows = ledger.rows().unwrap();
            let row = rows.into_iter().find(|row| row.attempt == attempt);
            row.map(|row| (row.state.clone(), row.cost()))
        };
        assert_eq!(state(1), Some((RunState::Done, 4)));
        let stopped = RunState::Stopped(Stop::Restarted);
        assert_eq!(state(2), Some((stopped, 5)), "all set aside is counted");
        assert_eq!((state(3), state(4)), (None, None));
        std::fs::write(dir.join(RUNS_FILE), "[{").unwrap();
        assert!(FileLedger::open(&dir).is_err(), "no caps, no node");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_record_key_is_made_once_and_the_root_kept() {
        let dir = dir("key");
        let store = FileStore::open(&dir).unwrap();
        let key = store.record_key().unwrap();
        assert_eq!(
            store.record_key().unwrap().public(),
            key.public(),
            "made once"
        );
        assert_eq!(store.root().unwrap(), None);
        let root = Kit::new("studio").root();
        store.set_root(&root).unwrap();
        assert_eq!(store.root().unwrap(), Some(root));
        let again = store.new_record_key().unwrap();
        assert_ne!(again.public(), key.public(), "a new key");
        assert_eq!(store.record_key().unwrap().public(), again.public(), "kept");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(RECORD_KEY_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the owner's alone");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

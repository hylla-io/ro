//! The sidecar `sync.sqlite`: sync state kept beside a store, never in it.
//!
//! On the Mac it holds the Mac id, the on/off flag, the paired devices with
//! their secrets and the tombstones phones sent. On a phone it holds the
//! cursors for its Mac, its own tombstones waiting to be sent and those the
//! Mac relayed. The file is created owner-only (0600).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use zeroize::Zeroizing;

use crate::auth::{self, RandomError, SECRET_BYTES};
use crate::library::{Outcome, Removed, TrashEntry, MAX_TRASH_ENTRIES, TRASH_KEEP_SECS};
use crate::presence::{DeviceView, Presence, PresenceTab};
use crate::wire::{Coverage, Tombstone};

/// The kind a linked device that never named one is listed as.
const DEFAULT_KIND: &str = "Phone";

/// 4 added the approval columns of `pending_links`; a device with no
/// pending row (every device paired before) stays linked.
const SCHEMA_VERSION: i64 = 4;
/// Devices one Mac may pair.
pub const MAX_DEVICES: usize = 16;
/// Characters of a device name.
pub const MAX_DEVICE_NAME_CHARS: usize = hushall::MAX_NAME_CHARS;
/// How long a new pairing waits for its device to ask, and then for the
/// owner to approve it. Past it the pairing is refused and removed, so a code
/// nobody scanned, a request nobody approved, or a code seen by someone else
/// later, opens nothing.
pub const LINK_TTL_SECS: i64 = 10 * 60;
/// Tombstones kept; past this the oldest go, and a visit they covered could
/// come back from a device that was offline the whole time.
pub const MAX_TOMBSTONES: i64 = 10_000;
/// The meta key of the name this computer's person chose for it.
const OWN_NAME_KEY: &str = "name";
/// The meta key of this computer's household id in builds before the id
/// was its record key. A file that holds it keeps household rows of the
/// old kind, which are dropped when it opens ([`drop_old_household`]).
const OLD_MEMBER_ID_KEY: &str = "household_id";
/// The meta key, before a device id, of the name that device's person chose.
const DEVICE_NAME_PREFIX: &str = "device_name:";
/// The meta key of the rooms this computer follows on another computer
/// (`crate::library::follow`), as JSON.
const FOLLOWED_KEY: &str = "followed_rooms";
/// The meta key, before a device id, of the model a device asked to link as
/// ("Mac", "iPhone"), kept when its person allowed it: it fixes whether it
/// joins the household as a computer or a phone.
const DEVICE_MODEL_PREFIX: &str = "device_model:";
/// The meta key of the seed of this computer's household record key. It is
/// never sent, synced or logged.
const RECORD_KEY_KEY: &str = "household_key";
/// The meta key of who is the household's first computer ([`hushall::Root`]):
/// this computer's own founding, or what the computer it joined said, and
/// every move since. Absent before either.
const ROOT_KEY: &str = "household_root";
/// The meta key of the owner key whose code this computer's person has not
/// said they saved: its public half. The seed itself is only in the system's
/// secret store ([`crate::household::first::CodeKeeper`]).
const CODE_WAITS_KEY: &str = "household_code_waits";
/// The meta key of the owner keys (their public halves, as JSON) whose seeds
/// are to go from the system's secret store.
const CODES_TO_DROP_KEY: &str = "household_codes_to_drop";
/// The meta key of where the other computers were last known to listen, and
/// their names, as JSON ([`crate::household::relink::Places`]).
const PLACES_KEY: &str = "household_places";
/// The meta key of the first computer whose first whole answer settled which
/// of those places stay ([`hushall::Root::run`]).
const PLACES_SETTLED_KEY: &str = "household_places_settled";
/// The meta key of since when this computer knows the first computer of now as
/// the first, as JSON ([`crate::household::relink::FirstSince`]).
const PLACES_FIRST_KEY: &str = "household_places_first";
/// The meta key of since when this computer looks for the first computer of now,
/// as JSON ([`crate::household::relink::FirstSince`]); absent while it does not.
const LOOKING_KEY: &str = "household_looking";
/// The meta key of where the searches stand on the ring of those places, as
/// JSON ([`crate::household::relink::Rings`]).
const RINGS_KEY: &str = "household_rings";
/// The meta key of the other branches of the group this computer heard of, as
/// JSON ([`crate::household::branch::Rivals`]).
const RIVALS_KEY: &str = "household_rivals";
/// The meta key that says this computer was a member of the group it is in.
const JOINED_KEY: &str = "household_joined";
/// The meta key of when this computer first heard of each device, by its own
/// clock, as JSON: Unix seconds by household id. Never sent or synced.
const HEARD_KEY: &str = "household_heard";
/// The origin of a phone's own tombstones.
pub(crate) const LOCAL_ORIGIN: &str = "local";
/// The origin of tombstones a phone received from its Mac.
pub(crate) const MAC_ORIGIN: &str = "mac";

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS devices (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        last_seen INTEGER,
        history_cursor INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE TABLE IF NOT EXISTS tombstones (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        origin TEXT NOT NULL,
        kind TEXT NOT NULL,
        url TEXT NOT NULL DEFAULT '',
        start_at INTEGER NOT NULL DEFAULT 0,
        end_at INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL DEFAULT 0,
        UNIQUE (kind, url, start_at, end_at, at)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS peers (
        mac_id TEXT PRIMARY KEY,
        mac_profile TEXT,
        mac_cursor INTEGER NOT NULL DEFAULT 0,
        tombstone_cursor INTEGER NOT NULL DEFAULT 0,
        local_profile TEXT,
        local_cursor INTEGER NOT NULL DEFAULT 0,
        sent_tombstone_cursor INTEGER NOT NULL DEFAULT 0,
        last_sync INTEGER
    ) STRICT;
    CREATE TABLE IF NOT EXISTS echoes (
        id INTEGER PRIMARY KEY
    ) STRICT;
    CREATE TABLE IF NOT EXISTS pending_links (
        device_id TEXT PRIMARY KEY,
        created_at INTEGER NOT NULL,
        share TEXT,
        value TEXT,
        asked_at INTEGER,
        contested INTEGER NOT NULL DEFAULT 0,
        model TEXT
    ) STRICT;
";

/// The library tables: added to version 4 files as they are, with no version
/// change, so a build from before them still opens the file.
const LIBRARY_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS presence (
        device_id TEXT PRIMARY KEY,
        kind TEXT,
        updated_at INTEGER NOT NULL,
        tabs TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS applied_ops (
        device_id TEXT NOT NULL,
        op_id TEXT NOT NULL,
        outcome TEXT NOT NULL,
        applied_at INTEGER NOT NULL,
        PRIMARY KEY (device_id, op_id)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS sync_trash (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        removed_at INTEGER NOT NULL,
        device TEXT NOT NULL,
        body TEXT NOT NULL
    ) STRICT;
";
/// The tables [`LIBRARY_SCHEMA`] makes.
const LIBRARY_TABLES: [&str; 3] = ["presence", "applied_ops", "sync_trash"];
/// The household tables (`crate::household`): added to version 4 files as
/// they are, with no version change, as the library tables were.
///
/// - `household`: this computer's copy of the household record, one record
///   per key and writer, as JSON.
/// - `household_members`: which household member each linked computer is,
///   by the device id it was linked under; set by its first exchange.
/// - `household_links`: the computers this one joined, by the id their
///   link names, with their member id once known, the link it signs with
///   (it carries the key), when it last exchanged, the clock offset it
///   learned (seconds) and how the last try went.
const HOUSEHOLD_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS household (
        key TEXT NOT NULL,
        writer TEXT NOT NULL,
        record TEXT NOT NULL,
        PRIMARY KEY (key, writer)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS household_members (
        device_id TEXT PRIMARY KEY,
        member TEXT NOT NULL UNIQUE
    ) STRICT;
    CREATE TABLE IF NOT EXISTS household_links (
        mac_id TEXT PRIMARY KEY,
        member TEXT,
        link TEXT NOT NULL,
        joined_at INTEGER NOT NULL,
        last_ok INTEGER,
        offset_secs INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'ok'
    ) STRICT;
";
/// The tables [`HOUSEHOLD_SCHEMA`] makes.
const HOUSEHOLD_TABLES: [&str; 3] = ["household", "household_members", "household_links"];
/// The introduction tables (`crate::household`), added to version 4 files
/// as they are, as the household tables were:
///
/// - `introductions`: the pairs this computer introduced, by the member ids
///   of the two sides in id order, with the secret it made for them. Kept
///   until a side leaves, so a side that was away gets it when it next
///   calls.
/// - `pair_secrets`: the secrets other computers gave this one, one for each
///   device it was introduced to, by that device's member id.
const INTRODUCTION_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS introductions (
        id TEXT PRIMARY KEY,
        a TEXT NOT NULL,
        b TEXT NOT NULL,
        secret BLOB NOT NULL,
        created_at INTEGER NOT NULL,
        UNIQUE (a, b)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS pair_secrets (
        device TEXT PRIMARY KEY,
        id TEXT NOT NULL,
        secret BLOB NOT NULL,
        introduced_by TEXT NOT NULL,
        created_at INTEGER NOT NULL
    ) STRICT;
";
/// The tables [`INTRODUCTION_SCHEMA`] makes.
const INTRODUCTION_TABLES: [&str; 2] = ["introductions", "pair_secrets"];

/// The tables of agent work for another computer (`crate::household::runs`),
/// added to version 4 files as they are, as the household tables were. None
/// holds the text of a request. Two hold the text of results, each until the
/// other side needs it no more.
///
/// - `runs_taken`: what this computer keeps of each attempt others asked it
///   for ([`hushall::remote::Row`], as JSON).
/// - `run_caps`: what each of them may spend here in a day, in millionths of a
///   US dollar, where this computer's person chose it.
/// - `runs_asked`: each attempt this computer asked another for: the signed
///   start (none when the attempt was over before one was signed), what the
///   other last said, whether that ends it, whether its person stopped it, and
///   when it was asked, in Unix milliseconds. A number is there once, so no
///   second start is ever signed for it.
/// - `runs_scratch`: the works this computer's application made for attempts
///   others asked for, by id, each with its profile. One that is still here when
///   the program starts was left by a crash, and goes.
/// - `runs_results`: the text of the result of an attempt others asked for,
///   from the commit that notes it as done until its asker has it.
/// - `runs_got`: what became of the result of an attempt asked of another
///   computer (`here`, `gone`, `damaged`, `none` or `let_go`), its text while
///   it is here, and whether that computer took in that this one knows.
const RUNS_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS runs_taken (
        asker TEXT NOT NULL,
        run TEXT NOT NULL,
        attempt INTEGER NOT NULL,
        row TEXT NOT NULL,
        PRIMARY KEY (asker, run, attempt)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS run_caps (
        asker TEXT PRIMARY KEY,
        micro_usd_per_day INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS runs_asked (
        run TEXT NOT NULL,
        attempt INTEGER NOT NULL,
        runner TEXT NOT NULL,
        start TEXT,
        said TEXT,
        over INTEGER NOT NULL DEFAULT 0,
        stopping INTEGER NOT NULL DEFAULT 0,
        asked_at INTEGER NOT NULL,
        PRIMARY KEY (run, attempt)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS runs_scratch (
        work TEXT PRIMARY KEY,
        profile TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS runs_results (
        asker TEXT NOT NULL,
        run TEXT NOT NULL,
        attempt INTEGER NOT NULL,
        text BLOB NOT NULL,
        PRIMARY KEY (asker, run, attempt)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS runs_got (
        run TEXT NOT NULL,
        attempt INTEGER NOT NULL,
        state TEXT NOT NULL,
        text BLOB,
        told INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (run, attempt)
    ) STRICT;
";
/// The tables [`RUNS_SCHEMA`] makes.
const RUNS_TABLES: [&str; 6] = [
    "runs_taken",
    "run_caps",
    "runs_asked",
    "runs_scratch",
    "runs_results",
    "runs_got",
];

/// Bytes of what a joined computer was last known to keep
/// ([`Sidecar::keep_household_peer`]): as much as one may say of itself.
pub const MAX_HOUSEHOLD_PEER_BYTES: usize = hushall::MAX_PEER_BYTES;

/// The meta key of what the computer joined as `mac_id` was last known to
/// keep.
fn household_peer_key(mac_id: &str) -> String {
    format!("household_peer:{mac_id}")
}

/// Answered edits remembered, so a resent edit is answered, not applied
/// again; past this the oldest go.
pub const MAX_APPLIED_OPS: i64 = 4096;

/// Columns version 4 added to `pending_links`, for a version 3 file.
const PENDING_COLUMNS: [(&str, &str); 5] = [
    ("share", "TEXT"),
    ("value", "TEXT"),
    ("asked_at", "INTEGER"),
    ("contested", "INTEGER NOT NULL DEFAULT 0"),
    ("model", "TEXT"),
];

#[derive(Debug, thiserror::Error)]
pub enum SidecarError {
    #[error("sync state storage failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("sync state file failed: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error("sync state was written by a newer version of ro")]
    Newer,
    #[error("{0}")]
    Invalid(&'static str),
}

/// A paired device as listed; its secret never leaves the sidecar here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_seen: Option<i64>,
    /// The Mac `history.id` this device last said it had taken in.
    pub history_cursor: i64,
    pub pairing: Pairing,
}

impl Device {
    /// Approved by the owner (or paired before approval existed): it syncs.
    pub fn linked(&self) -> bool {
        self.pairing == Pairing::Linked
    }
}

/// How far a device's pairing has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pairing {
    /// Its code was made; no device has asked with it yet. It works until
    /// `expires_at`.
    Waiting { expires_at: i64 },
    /// A device asked to link with the code and waits for the owner.
    Asking(Asking),
    /// Approved: it syncs until removed.
    Linked,
}

/// A device that asked to link, as the owner sees it before approving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    /// The six digits the device shows too ([`auth::pairing_code`]).
    pub code: String,
    /// When the request stops waiting, in Unix seconds.
    pub expires_at: i64,
    /// A second device asked with the same code, so the code was seen by
    /// more than one device: it cannot be approved.
    pub contested: bool,
    /// What the device said it is, such as "iPad".
    pub model: Option<String>,
}

/// Where a pairing made by [`Sidecar::add_pending_device`] stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// No device asked yet; the code works until `expires_at`.
    Waiting { expires_at: i64 },
    /// A device asked to link; the owner has not approved it.
    Asking(Asking),
    /// Approved by the owner, or paired before approval existed.
    Linked,
    /// Unused or unapproved for [`LINK_TTL_SECS`]; the pairing is now
    /// removed.
    Expired,
    /// No such device: cancelled, rejected, removed or never made.
    Gone,
}

/// What [`Sidecar::ask_to_link`] did with a device's request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskOutcome {
    /// The request waits for the owner; `value` is the Mac's half of the
    /// code and the device key.
    Asked { value: String, expires_at: i64 },
    /// Another device already asked with this code; this one is refused and
    /// the request is marked contested.
    Used,
    /// No code waits for this device (linked, expired or gone).
    NotWaiting,
}

/// What [`Sidecar::approve`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApproveOutcome {
    /// The device is linked and signs with its new key from now on.
    Approved,
    /// Two devices asked with the code: it is not approved.
    Contested,
    /// No request waits: not asked yet, expired, rejected or gone.
    NotAsking,
}

/// A device row with its pending row, if any.
struct Row {
    device: Device,
    secret: Zeroizing<Vec<u8>>,
    pending: Option<PendingRow>,
}

struct PendingRow {
    created_at: i64,
    share: Option<String>,
    value: Option<String>,
    asked_at: Option<i64>,
    contested: bool,
    model: Option<String>,
}

impl PendingRow {
    /// A code waits ten minutes for its device; a request waits ten minutes
    /// from when the device asked.
    fn expires_at(&self) -> i64 {
        self.asked_at
            .unwrap_or(self.created_at)
            .saturating_add(LINK_TTL_SECS)
    }

    fn pairing(&self, secret: &[u8], id: &str) -> Pairing {
        match (&self.share, &self.value) {
            (Some(share), Some(value)) => Pairing::Asking(Asking {
                code: auth::pairing_code(secret, id, share, value),
                expires_at: self.expires_at(),
                contested: self.contested,
                model: self.model.clone(),
            }),
            _ => Pairing::Waiting {
                expires_at: self.expires_at(),
            },
        }
    }
}

const ROW_SELECT: &str =
    "SELECT d.id, d.name, d.created_at, d.last_seen, d.history_cursor, d.secret,
        p.device_id IS NOT NULL, p.created_at, p.share, p.value, p.asked_at, p.contested, p.model
     FROM devices d LEFT JOIN pending_links p ON p.device_id = d.id";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let id: String = row.get(0)?;
    let secret = Zeroizing::new(row.get::<_, Vec<u8>>(5)?);
    let pending = if row.get::<_, bool>(6)? {
        Some(PendingRow {
            created_at: row.get(7)?,
            share: row.get(8)?,
            value: row.get(9)?,
            asked_at: row.get(10)?,
            contested: row.get(11)?,
            model: row.get(12)?,
        })
    } else {
        None
    };
    let pairing = pending
        .as_ref()
        .map_or(Pairing::Linked, |pending| pending.pairing(&secret, &id));
    Ok(Row {
        device: Device {
            id,
            name: row.get(1)?,
            created_at: row.get(2)?,
            last_seen: row.get(3)?,
            history_cursor: row.get(4)?,
            pairing,
        },
        secret,
        pending,
    })
}

/// A device just paired, with the secret its pairing link carries.
pub struct NewDevice {
    pub id: String,
    pub secret: Zeroizing<Vec<u8>>,
}

/// A phone's sync position against one Mac.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub mac_id: String,
    pub mac_profile: Option<String>,
    pub mac_cursor: i64,
    pub tombstone_cursor: i64,
    pub local_profile: Option<String>,
    pub local_cursor: i64,
    pub sent_tombstone_cursor: i64,
    pub last_sync: Option<i64>,
}

/// One page of tombstones past a cursor.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TombstonePage {
    pub tombstones: Vec<Tombstone>,
    pub cursor: i64,
    pub more: bool,
}

/// Which tombstones a page carries.
#[derive(Clone, Copy)]
pub(crate) enum Origins<'a> {
    Only(&'a str),
    Except(&'a str),
}

pub struct Sidecar {
    conn: Connection,
    /// Shared by every connection to the same file in this process: Start
    /// over holds it alone, household answers share it.
    gate: Arc<RwLock<()>>,
}

/// The household gate of each sidecar file this process opened.
static GATES: Mutex<Option<HashMap<PathBuf, Arc<RwLock<()>>>>> = Mutex::new(None);

fn gate_of(path: &Path) -> Arc<RwLock<()>> {
    let mut gates = GATES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    gates
        .get_or_insert_with(HashMap::new)
        .entry(path.to_path_buf())
        .or_default()
        .clone()
}

impl Sidecar {
    /// Opens or creates `<dir>/sync.sqlite`. `dir` must exist.
    pub fn open(dir: &Path) -> Result<Self, SidecarError> {
        let path = dir.join(crate::SIDECAR_FILE);
        create_private(&path)?;
        let conn = Connection::open(&path)?;
        // One gate for one file, however the folder was named.
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        Self::init(conn, gate_of(&canonical))
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, SidecarError> {
        Self::init(Connection::open_in_memory()?, Arc::default())
    }

    /// The connection, for the tables another module of this crate keeps.
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    /// The household gate of this file: held alone while Start over runs,
    /// shared while a household request is answered or made.
    pub(crate) fn household_gate(&self) -> &RwLock<()> {
        &self.gate
    }

    /// Runs `work` in one transaction: an error, or a failure to keep it,
    /// leaves the file as it was. `work` may call what is atomic itself.
    pub(crate) fn atomically<T, E: From<SidecarError>>(
        &self,
        work: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let run = |sql: &str| self.conn.execute_batch(sql).map_err(SidecarError::from);
        run("SAVEPOINT whole")?;
        let done = work().and_then(|done| {
            run("RELEASE whole")?;
            Ok(done)
        });
        if done.is_err() {
            // The error of the work says more than one of this.
            let _ = run("ROLLBACK TO whole; RELEASE whole");
        }
        done
    }

    /// Runs `sql` on the file, for tests of a write that fails.
    #[cfg(test)]
    pub(crate) fn run_sql(&self, sql: &str) {
        self.conn.execute_batch(sql).unwrap();
    }

    /// Everything the meta table holds, for tests that look for a secret.
    #[cfg(test)]
    pub(crate) fn meta_text(&self) -> String {
        self.conn
            .query_row(
                "SELECT group_concat(key || '=' || value, char(10)) FROM meta",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// Rows a table holds, for tests that check what is left behind.
    #[cfg(test)]
    pub(crate) fn rows(&self, table: &str) -> i64 {
        self.conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap_or(-1)
    }

    fn init(conn: Connection, gate: Arc<RwLock<()>>) -> Result<Self, SidecarError> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // What is deleted is overwritten in the file: secrets of links, and the
        // results of runs.
        conn.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(SidecarError::Newer);
        }
        // The Mac opens the file every few seconds; a current file is only read.
        if version < SCHEMA_VERSION {
            // One writer migrates; another opening at once waits, then finds
            // the columns there.
            let transaction = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            transaction.execute_batch(SCHEMA)?;
            let present: HashSet<String> = transaction
                .prepare("SELECT name FROM pragma_table_info('pending_links')")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for (column, declaration) in PENDING_COLUMNS {
                if !present.contains(column) {
                    transaction.execute_batch(&format!(
                        "ALTER TABLE pending_links ADD COLUMN {column} {declaration}"
                    ))?;
                }
            }
            transaction.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
            transaction.commit()?;
        }
        // Read first: a file that has the tables is not written.
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN (?1, ?2, ?3)",
            LIBRARY_TABLES,
            |row| row.get(0),
        )?;
        if usize::try_from(present).ok() != Some(LIBRARY_TABLES.len()) {
            let transaction = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            transaction.execute_batch(LIBRARY_SCHEMA)?;
            transaction.commit()?;
        }
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN (?1, ?2, ?3)",
            HOUSEHOLD_TABLES,
            |row| row.get(0),
        )?;
        if usize::try_from(present).ok() != Some(HOUSEHOLD_TABLES.len()) {
            let transaction = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            transaction.execute_batch(HOUSEHOLD_SCHEMA)?;
            transaction.commit()?;
        }
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN (?1, ?2)",
            INTRODUCTION_TABLES,
            |row| row.get(0),
        )?;
        if usize::try_from(present).ok() != Some(INTRODUCTION_TABLES.len()) {
            let transaction = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            transaction.execute_batch(INTRODUCTION_SCHEMA)?;
            transaction.commit()?;
        }
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
                 AND name IN (?1, ?2, ?3, ?4, ?5, ?6)",
            RUNS_TABLES,
            |row| row.get(0),
        )?;
        if usize::try_from(present).ok() != Some(RUNS_TABLES.len()) {
            let transaction = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            transaction.execute_batch(RUNS_SCHEMA)?;
            transaction.commit()?;
        }
        drop_old_household(&conn)?;
        Ok(Self { conn, gate })
    }

    fn meta(&self, key: &str) -> Result<Option<String>, SidecarError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<(), SidecarError> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// This side's id, made once.
    pub fn mac_id(&self) -> Result<String, SidecarError> {
        if let Some(id) = self.meta("mac_id")? {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES ('mac_id', ?1)",
            [auth::new_id()?],
        )?;
        self.meta("mac_id")?
            .ok_or(SidecarError::Invalid("the Mac id was not kept"))
    }

    /// Sync is on unless the owner turned it off.
    pub fn enabled(&self) -> Result<bool, SidecarError> {
        Ok(self.meta("enabled")?.as_deref() != Some("0"))
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), SidecarError> {
        self.set_meta("enabled", if enabled { "1" } else { "0" })
    }

    /// The name this computer's person chose for it; None while they chose
    /// none, and it shows its system name, read at the time.
    pub fn own_name(&self) -> Result<Option<String>, SidecarError> {
        Ok(self
            .meta(OWN_NAME_KEY)?
            .filter(|name| crate::identity::chosen_name(name).is_ok()))
    }

    /// Keeps the name this computer's person chose, by the rules of
    /// [`crate::identity::chosen_name`], and answers it as kept.
    pub fn set_own_name(&self, name: &str) -> Result<String, SidecarError> {
        let name = crate::identity::chosen_name(name)
            .map_err(|_| SidecarError::Invalid("a name has 1 to 40 characters on one line"))?;
        self.set_meta(OWN_NAME_KEY, &name)?;
        Ok(name)
    }

    /// The names linked devices' people chose for them, by device id. A
    /// device that sent none is listed by the name it was linked under.
    pub fn chosen_names(&self) -> Result<HashMap<String, String>, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT key, value FROM meta WHERE substr(key, 1, 12) = 'device_name:'")?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(key, name)| {
                let id = key.strip_prefix(DEVICE_NAME_PREFIX)?;
                crate::identity::readable_name(&name).then(|| (id.to_owned(), name))
            })
            .collect())
    }

    /// What each device that sent its open tabs said it is ("iPhone",
    /// "iPad"), by device id.
    pub fn device_kinds(&self) -> Result<HashMap<String, String>, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT device_id, kind FROM presence WHERE kind IS NOT NULL")?;
        let kinds = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(kinds)
    }

    /// Keeps the name device `id` says its person chose; true when it
    /// changed. A device not paired here keeps nothing.
    pub fn set_chosen_name(&self, id: &str, name: &str) -> Result<bool, SidecarError> {
        if !crate::identity::readable_name(name) {
            return Err(SidecarError::Invalid(
                "a device sent a name that cannot be shown",
            ));
        }
        let key = format!("{DEVICE_NAME_PREFIX}{id}");
        if self.meta(&key)?.as_deref() == Some(name) {
            return Ok(false);
        }
        let kept = self.conn.execute(
            "INSERT INTO meta(key, value)
             SELECT ?1, ?2 WHERE EXISTS(SELECT 1 FROM devices WHERE id = ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, name, id],
        )?;
        Ok(kept > 0)
    }

    /// Pairs a new device under a unique name, linked at once. Pairings a
    /// person makes go through [`Self::add_pending_device`].
    pub fn add_device(&self, name: &str, now: i64) -> Result<NewDevice, SidecarError> {
        self.insert_device(name, now)
    }

    /// Pairs a new device that counts as linked only once it asked with its
    /// code and the owner approved it, and is refused and removed if either
    /// takes longer than [`LINK_TTL_SECS`].
    pub fn add_pending_device(&self, name: &str, now: i64) -> Result<NewDevice, SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        let device = self.insert_device(name, now)?;
        transaction.execute(
            "INSERT INTO pending_links(device_id, created_at) VALUES (?1, ?2)",
            params![device.id, now],
        )?;
        transaction.commit()?;
        Ok(device)
    }

    fn insert_device(&self, name: &str, now: i64) -> Result<NewDevice, SidecarError> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_DEVICE_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(SidecarError::Invalid(
                "a device name has 1 to 64 printable characters",
            ));
        }
        if self.devices()?.len() >= MAX_DEVICES {
            return Err(SidecarError::Invalid("16 devices are already paired"));
        }
        let id = auth::new_id()?;
        let secret = Zeroizing::new(auth::random_bytes::<SECRET_BYTES>()?.to_vec());
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO devices(id, name, secret, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, secret.as_slice(), now],
        )?;
        if added == 0 {
            return Err(SidecarError::Invalid(
                "a device with that name is already paired",
            ));
        }
        Ok(NewDevice { id, secret })
    }

    /// Every device with how far its pairing has come. A pairing past its
    /// time still lists until [`Self::purge_expired_links`] removes it.
    pub fn devices(&self) -> Result<Vec<Device>, SidecarError> {
        let mut statement = self
            .conn
            .prepare(&format!("{ROW_SELECT} ORDER BY d.created_at, d.id"))?;
        let devices = statement
            .query_map([], |row| read_row(row).map(|row| row.device))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(devices)
    }

    fn row(&self, id: &str) -> Result<Option<Row>, SidecarError> {
        Ok(self
            .conn
            .query_row(&format!("{ROW_SELECT} WHERE d.id = ?1"), [id], read_row)
            .optional()?)
    }

    pub fn has_devices(&self) -> Result<bool, SidecarError> {
        Ok(self
            .conn
            .query_row("SELECT EXISTS(SELECT 1 FROM devices)", [], |row| row.get(0))?)
    }

    pub fn device_secret(&self, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SidecarError> {
        Ok(self
            .conn
            .query_row("SELECT secret FROM devices WHERE id = ?1", [id], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?
            .map(Zeroizing::new))
    }

    /// Removes a device by id or by name; returns how many went.
    pub fn revoke(&self, id_or_name: &str) -> Result<usize, SidecarError> {
        self.atomically(|| {
            self.conn.execute(
                "DELETE FROM pending_links WHERE device_id IN
                     (SELECT id FROM devices WHERE id = ?1 OR name = ?1)",
                [id_or_name],
            )?;
            let removed = self.conn.execute(
                "DELETE FROM devices WHERE id = ?1 OR name = ?1",
                [id_or_name],
            )?;
            forget_removed_devices(&self.conn)?;
            Ok(removed)
        })
    }

    /// Where the pairing of device `id` stands at `now`. A pairing found
    /// expired is removed here, so it can never be used after.
    pub fn link_state(&self, id: &str, now: i64) -> Result<LinkState, SidecarError> {
        let Some(row) = self.row(id)? else {
            return Ok(LinkState::Gone);
        };
        let Some(pending) = row.pending else {
            return Ok(LinkState::Linked);
        };
        if now >= pending.expires_at() {
            self.revoke(id)?;
            return Ok(LinkState::Expired);
        }
        Ok(match row.device.pairing {
            Pairing::Asking(asking) => LinkState::Asking(asking),
            Pairing::Waiting { expires_at } => LinkState::Waiting { expires_at },
            Pairing::Linked => LinkState::Linked,
        })
    }

    /// A device that scanned its code asks to link with its random `share`
    /// (already checked by the caller). The first device to ask holds the
    /// request; another asking with the same code is refused, and the request
    /// is marked contested so the owner cannot approve it. Asking again with
    /// the same share answers the same value, so a lost reply is harmless.
    pub fn ask_to_link(
        &self,
        id: &str,
        share: &str,
        model: Option<&str>,
        now: i64,
    ) -> Result<AskOutcome, SidecarError> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let Some(pending) = self.row(id)?.and_then(|row| row.pending) else {
            return Ok(AskOutcome::NotWaiting);
        };
        if now >= pending.expires_at() {
            self.revoke_in(&transaction, id)?;
            transaction.commit()?;
            return Ok(AskOutcome::NotWaiting);
        }
        let expires_at = pending.expires_at();
        let outcome = match (pending.share.as_deref(), pending.value) {
            (Some(held), Some(value)) if held == share => AskOutcome::Asked { value, expires_at },
            (Some(_), _) => {
                transaction.execute(
                    "UPDATE pending_links SET contested = 1 WHERE device_id = ?1",
                    [id],
                )?;
                AskOutcome::Used
            }
            (None, _) => {
                let value = auth::b64(&auth::random_bytes::<{ auth::SHARE_BYTES }>()?);
                transaction.execute(
                    "UPDATE pending_links SET share = ?2, value = ?3, asked_at = ?4, model = ?5
                     WHERE device_id = ?1",
                    params![id, share, value, now, model],
                )?;
                AskOutcome::Asked {
                    value,
                    expires_at: now.saturating_add(LINK_TTL_SECS),
                }
            }
        };
        transaction.commit()?;
        Ok(outcome)
    }

    /// The key a device that asked to link signs with
    /// ([`auth::linked_secret`]); None when it has not asked.
    pub fn asking_secret(&self, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SidecarError> {
        let Some(row) = self.row(id)? else {
            return Ok(None);
        };
        Ok(match row.pending {
            Some(PendingRow {
                share: Some(share),
                value: Some(value),
                ..
            }) => Some(auth::linked_secret(&row.secret, id, &share, &value)),
            _ => None,
        })
    }

    /// The owner approves the device that asked: from now on it signs with
    /// its new key and syncs.
    pub fn approve(&self, id: &str, now: i64) -> Result<ApproveOutcome, SidecarError> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let Some(row) = self.row(id)? else {
            return Ok(ApproveOutcome::NotAsking);
        };
        let Some(pending) = row.pending else {
            return Ok(ApproveOutcome::NotAsking);
        };
        if now >= pending.expires_at() {
            self.revoke_in(&transaction, id)?;
            transaction.commit()?;
            return Ok(ApproveOutcome::NotAsking);
        }
        let (Some(share), Some(value)) = (pending.share, pending.value) else {
            return Ok(ApproveOutcome::NotAsking);
        };
        if pending.contested {
            return Ok(ApproveOutcome::Contested);
        }
        let key = auth::linked_secret(&row.secret, id, &share, &value);
        transaction.execute(
            "UPDATE devices SET secret = ?2 WHERE id = ?1",
            params![id, key.as_slice()],
        )?;
        if let Some(model) = &pending.model {
            transaction.execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![format!("{DEVICE_MODEL_PREFIX}{id}"), model],
            )?;
        }
        transaction.execute("DELETE FROM pending_links WHERE device_id = ?1", [id])?;
        transaction.commit()?;
        Ok(ApproveOutcome::Approved)
    }

    fn revoke_in(&self, transaction: &Connection, id: &str) -> Result<(), SidecarError> {
        transaction.execute("DELETE FROM pending_links WHERE device_id = ?1", [id])?;
        transaction.execute("DELETE FROM devices WHERE id = ?1", [id])?;
        forget_removed_devices(transaction)?;
        Ok(())
    }

    /// Withdraws a code, or rejects a device that asked with it, before the
    /// owner approved it; true when one went. A linked device stays:
    /// removing it is [`Self::revoke`].
    pub fn cancel_link(&self, id: &str) -> Result<bool, SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        let pending =
            transaction.execute("DELETE FROM pending_links WHERE device_id = ?1", [id])?;
        if pending > 0 {
            transaction.execute("DELETE FROM devices WHERE id = ?1", [id])?;
            forget_removed_devices(&transaction)?;
        }
        transaction.commit()?;
        Ok(pending > 0)
    }

    /// Removes every code left unused, and every request left unapproved,
    /// for [`LINK_TTL_SECS`]; returns how many went.
    pub fn purge_expired_links(&self, now: i64) -> Result<usize, SidecarError> {
        let cutoff = now.saturating_sub(LINK_TTL_SECS);
        // The hub asks every scan: a read answers when nothing is due.
        let due: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_links
                 WHERE COALESCE(asked_at, created_at) <= ?1)",
            [cutoff],
            |row| row.get(0),
        )?;
        if !due {
            return Ok(0);
        }
        let transaction = self.conn.unchecked_transaction()?;
        let removed = transaction.execute(
            "DELETE FROM devices WHERE id IN (SELECT device_id FROM pending_links
                 WHERE COALESCE(asked_at, created_at) <= ?1)",
            [cutoff],
        )?;
        transaction.execute(
            "DELETE FROM pending_links WHERE COALESCE(asked_at, created_at) <= ?1
                 OR device_id NOT IN (SELECT id FROM devices)",
            [cutoff],
        )?;
        forget_removed_devices(&transaction)?;
        transaction.commit()?;
        Ok(removed)
    }

    /// The careful mode for deletes ([`LibrarySettings::careful_deletes`]):
    /// off unless the owner turned it on.
    pub fn careful_deletes(&self) -> Result<bool, SidecarError> {
        Ok(self.meta("careful_deletes")?.as_deref() == Some("1"))
    }

    pub fn set_careful_deletes(&self, careful: bool) -> Result<(), SidecarError> {
        self.set_meta("careful_deletes", if careful { "1" } else { "0" })
    }

    /// Replaces device `id`'s open tabs; true when they changed.
    pub fn save_presence(
        &self,
        id: &str,
        kind: Option<&str>,
        presence: &Presence,
        now: i64,
    ) -> Result<bool, SidecarError> {
        let tabs = serde_json::to_string(&presence.tabs)
            .map_err(|_| SidecarError::Invalid("open tabs could not be kept"))?;
        let transaction = self.conn.unchecked_transaction()?;
        let held: Option<(Option<String>, String)> = transaction
            .query_row(
                "SELECT kind, tabs FROM presence WHERE device_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        // A device that names no kind keeps the one it named before.
        let kind = kind
            .map(str::to_owned)
            .or_else(|| held.as_ref().and_then(|(kind, _)| kind.clone()));
        let changed = held.as_ref() != Some(&(kind.clone(), tabs.clone()));
        transaction.execute(
            "INSERT INTO presence(device_id, kind, updated_at, tabs)
             SELECT ?1, ?2, ?3, ?4 WHERE EXISTS(SELECT 1 FROM devices WHERE id = ?1)
             ON CONFLICT(device_id) DO UPDATE SET
                 kind = excluded.kind, updated_at = excluded.updated_at, tabs = excluded.tabs",
            params![id, kind, now, tabs],
        )?;
        transaction.commit()?;
        Ok(changed)
    }

    /// Every linked device but `except`, with the open tabs it last sent.
    pub fn linked_presence(&self, except: &str) -> Result<Vec<DeviceView>, SidecarError> {
        let mut statement = self.conn.prepare(
            "SELECT p.device_id, p.kind, p.tabs FROM presence p
             JOIN devices d ON d.id = p.device_id",
        )?;
        let mut held: HashMap<String, (Option<String>, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
            .collect::<rusqlite::Result<_>>()?;
        let mut chosen = self.chosen_names()?;
        // A computer that joined this one says its own name and kind in the
        // household: "Mac", not the phone kind a device without one gets.
        let mut computers = crate::household::linked_computers(self)?;
        let mut views = Vec::new();
        for device in self.devices()? {
            if !device.linked() || device.id == except {
                continue;
            }
            let (kind, tabs) = held.remove(&device.id).unwrap_or_default();
            let (computer_name, computer_kind) = computers.remove(&device.id).unwrap_or_default();
            let kind = kind.or_else(|| {
                computer_kind.map(|kind| crate::household::model_word(&kind).to_owned())
            });
            // A name the device gave itself is its claim, and the answer says
            // which is which; the one it was linked under is this computer's.
            let name = computer_name
                .or_else(|| chosen.remove(&device.id))
                .unwrap_or_else(|| device.name.clone());
            // A row that no longer reads as tabs shows none.
            let tabs: Vec<PresenceTab> = serde_json::from_str(&tabs).unwrap_or_default();
            views.push(DeviceView {
                given: name == device.name,
                id: device.id,
                name,
                kind: kind.unwrap_or_else(|| DEFAULT_KIND.to_owned()),
                last_seen: device.last_seen,
                tabs,
            });
        }
        Ok(views)
    }

    /// The answer kept for edit `op_id` from device `id`, if it was applied.
    pub fn applied_op(&self, id: &str, op_id: &str) -> Result<Option<Outcome>, SidecarError> {
        let outcome: Option<String> = self
            .conn
            .query_row(
                "SELECT outcome FROM applied_ops WHERE device_id = ?1 AND op_id = ?2",
                [id, op_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(outcome.as_deref().and_then(Outcome::parse))
    }

    /// Keeps the answer to an edit; the log keeps each device's newest
    /// [`MAX_APPLIED_OPS`], so a busy device never pushes out the answers
    /// another device has yet to hear.
    pub fn record_op(
        &self,
        id: &str,
        op_id: &str,
        outcome: Outcome,
        now: i64,
    ) -> Result<(), SidecarError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO applied_ops(device_id, op_id, outcome, applied_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, op_id, outcome.as_str(), now],
        )?;
        self.conn.execute(
            "DELETE FROM applied_ops WHERE device_id = ?1 AND rowid <= (
                 SELECT rowid FROM applied_ops WHERE device_id = ?1
                 ORDER BY rowid DESC LIMIT 1 OFFSET ?2
             )",
            params![id, MAX_APPLIED_OPS],
        )?;
        Ok(())
    }

    /// Keeps what a synced delete removed, for [`TRASH_KEEP_SECS`]; `by`
    /// names the device the delete came from. Returns the record's id.
    pub fn add_trash(&self, by: &str, removed: &Removed, now: i64) -> Result<i64, SidecarError> {
        let body = serde_json::to_string(removed)
            .map_err(|_| SidecarError::Invalid("a removed item could not be kept"))?;
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "INSERT INTO sync_trash(removed_at, device, body) VALUES (?1, ?2, ?3)",
            params![now, by, body],
        )?;
        let id = transaction.last_insert_rowid();
        transaction.execute(
            "DELETE FROM sync_trash WHERE id <= (
                 SELECT id FROM sync_trash ORDER BY id DESC LIMIT 1 OFFSET ?1
             )",
            [i64::try_from(MAX_TRASH_ENTRIES).unwrap_or(i64::MAX)],
        )?;
        transaction.commit()?;
        Ok(id)
    }

    /// The records of synced deletes younger than [`TRASH_KEEP_SECS`],
    /// newest first; older ones are removed here.
    pub fn trash(&self, now: i64) -> Result<Vec<TrashEntry>, SidecarError> {
        let cutoff = now.saturating_sub(TRASH_KEEP_SECS);
        // Read first: the hub asks at every exchange.
        let due: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_trash WHERE removed_at <= ?1)",
            [cutoff],
            |row| row.get(0),
        )?;
        if due {
            self.conn
                .execute("DELETE FROM sync_trash WHERE removed_at <= ?1", [cutoff])?;
        }
        let mut statement = self
            .conn
            .prepare("SELECT id, removed_at, device, body FROM sync_trash ORDER BY id DESC")?;
        let rows: Vec<(i64, i64, String, String)> = statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, removed_at, by, body)| {
                Some(TrashEntry {
                    id,
                    removed_at,
                    by,
                    removed: serde_json::from_str(&body).ok()?,
                })
            })
            .collect())
    }

    /// One record of a synced delete, if it is still kept.
    pub fn trash_entry(&self, id: i64, now: i64) -> Result<Option<TrashEntry>, SidecarError> {
        Ok(self.trash(now)?.into_iter().find(|entry| entry.id == id))
    }

    /// Puts `removed` in record `id` in place of what it held, as when a
    /// delete kept before it was made removed more or less than foreseen;
    /// true when the record is still there.
    pub fn replace_trash(&self, id: i64, removed: &Removed) -> Result<bool, SidecarError> {
        let body = serde_json::to_string(removed)
            .map_err(|_| SidecarError::Invalid("a removed item could not be kept"))?;
        Ok(self.conn.execute(
            "UPDATE sync_trash SET body = ?2 WHERE id = ?1",
            params![id, body],
        )? > 0)
    }

    /// Drops a record, as after it was put back; true when one went.
    pub fn remove_trash(&self, id: i64) -> Result<bool, SidecarError> {
        Ok(self
            .conn
            .execute("DELETE FROM sync_trash WHERE id = ?1", [id])?
            > 0)
    }

    /// Notes that a device synced and what it has taken in.
    pub fn record_contact(
        &self,
        id: &str,
        now: i64,
        history_cursor: Option<i64>,
    ) -> Result<(), SidecarError> {
        self.conn.execute(
            "UPDATE devices SET last_seen = ?2,
                 history_cursor = COALESCE(?3, history_cursor)
             WHERE id = ?1",
            params![id, now, history_cursor],
        )?;
        Ok(())
    }

    pub(crate) fn has_tombstone(&self, tombstone: &Tombstone) -> Result<bool, SidecarError> {
        let (kind, url, start, end, at) = columns(tombstone);
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tombstones
             WHERE kind = ?1 AND url = ?2 AND start_at = ?3 AND end_at = ?4 AND at = ?5)",
            params![kind, url, start, end, at],
            |row| row.get(0),
        )?)
    }

    /// Keeps a tombstone; false when the same one is already kept.
    pub(crate) fn add_tombstone(
        &self,
        origin: &str,
        tombstone: &Tombstone,
    ) -> Result<bool, SidecarError> {
        let (kind, url, start, end, at) = columns(tombstone);
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO tombstones(origin, kind, url, start_at, end_at, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![origin, kind, url, start, end, at],
        )?;
        if added > 0 {
            self.conn.execute(
                "DELETE FROM tombstones WHERE seq <= (
                     SELECT seq FROM tombstones ORDER BY seq DESC LIMIT 1 OFFSET ?1
                 )",
                [MAX_TOMBSTONES],
            )?;
        }
        Ok(added > 0)
    }

    /// Tombstones past `after`, in order, within the message bounds. The
    /// cursor passes rows of other origins too, so they are not read again.
    pub(crate) fn tombstones_after(
        &self,
        after: i64,
        origins: Origins<'_>,
    ) -> Result<TombstonePage, SidecarError> {
        let mut statement = self.conn.prepare(
            "SELECT seq, origin, kind, url, start_at, end_at, at
             FROM tombstones WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let limit = i64::try_from(crate::wire::MAX_TOMBSTONES_PER_MESSAGE * 4).unwrap_or(i64::MAX);
        let rows: Vec<(i64, String, Option<Tombstone>)> = statement
            .query_map(params![after, limit], |row| {
                Ok((row.get(0)?, row.get(1)?, from_columns(row)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let scanned_all = rows.len() < usize::try_from(limit).unwrap_or(usize::MAX);
        let mut page = TombstonePage {
            tombstones: Vec::new(),
            cursor: after,
            more: false,
        };
        let mut bytes = 0usize;
        for (seq, origin, tombstone) in rows {
            let wanted = match origins {
                Origins::Only(only) => origin == only,
                Origins::Except(except) => origin != except,
            };
            if let Some(tombstone) = tombstone.filter(|_| wanted) {
                let size = tombstone.wire_bytes();
                if page.tombstones.len() == crate::wire::MAX_TOMBSTONES_PER_MESSAGE
                    || bytes + size > crate::wire::TOMBSTONE_BYTES_BUDGET
                {
                    page.more = true;
                    return Ok(page);
                }
                bytes += size;
                page.tombstones.push(tombstone);
            }
            page.cursor = seq;
        }
        page.more = !scanned_all;
        Ok(page)
    }

    /// Every kept tombstone, for dropping incoming visits they cover.
    pub fn coverage(&self) -> Result<Coverage, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT seq, origin, kind, url, start_at, end_at, at FROM tombstones")?;
        let mut coverage = Coverage::default();
        let rows = statement.query_map([], from_columns)?;
        for tombstone in rows {
            if let Some(tombstone) = tombstone? {
                coverage.add(&tombstone);
            }
        }
        Ok(coverage)
    }

    pub fn peer(&self, mac_id: &str) -> Result<Peer, SidecarError> {
        let peer = self
            .conn
            .query_row(
                "SELECT mac_profile, mac_cursor, tombstone_cursor, local_profile,
                        local_cursor, sent_tombstone_cursor, last_sync
                 FROM peers WHERE mac_id = ?1",
                [mac_id],
                |row| {
                    Ok(Peer {
                        mac_id: mac_id.to_owned(),
                        mac_profile: row.get(0)?,
                        mac_cursor: row.get(1)?,
                        tombstone_cursor: row.get(2)?,
                        local_profile: row.get(3)?,
                        local_cursor: row.get(4)?,
                        sent_tombstone_cursor: row.get(5)?,
                        last_sync: row.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(peer.unwrap_or_else(|| Peer {
            mac_id: mac_id.to_owned(),
            ..Peer::default()
        }))
    }

    /// Whether this side has ever stored a sync position for `mac_id`.
    pub fn has_peer(&self, mac_id: &str) -> Result<bool, SidecarError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM peers WHERE mac_id = ?1)",
            [mac_id],
            |row| row.get(0),
        )?)
    }

    /// The sequence of the newest kept tombstone, or 0.
    pub(crate) fn last_tombstone_seq(&self) -> Result<i64, SidecarError> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM tombstones", [], |row| {
                row.get(0)
            })?)
    }

    /// Notes local `history.id`s an import made, so they are never sent back.
    pub(crate) fn add_echoes(&self, ids: &[i64]) -> Result<(), SidecarError> {
        let mut statement = self
            .conn
            .prepare_cached("INSERT OR IGNORE INTO echoes(id) VALUES (?1)")?;
        for id in ids {
            statement.execute([id])?;
        }
        Ok(())
    }

    /// Imported `history.id`s past `after`.
    pub(crate) fn echoes_after(&self, after: i64) -> Result<HashSet<i64>, SidecarError> {
        let mut statement = self.conn.prepare("SELECT id FROM echoes WHERE id > ?1")?;
        let ids = statement
            .query_map([after], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// Forgets imported ids at or before `through`; the cursor has passed
    /// them. With `None`, forgets them all.
    pub(crate) fn drop_echoes(&self, through: Option<i64>) -> Result<(), SidecarError> {
        self.conn
            .execute("DELETE FROM echoes WHERE ?1 IS NULL OR id <= ?1", [through])?;
        Ok(())
    }

    pub fn save_peer(&self, peer: &Peer) -> Result<(), SidecarError> {
        self.conn.execute(
            "INSERT INTO peers(mac_id, mac_profile, mac_cursor, tombstone_cursor,
                               local_profile, local_cursor, sent_tombstone_cursor, last_sync)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(mac_id) DO UPDATE SET
                 mac_profile = excluded.mac_profile,
                 mac_cursor = excluded.mac_cursor,
                 tombstone_cursor = excluded.tombstone_cursor,
                 local_profile = excluded.local_profile,
                 local_cursor = excluded.local_cursor,
                 sent_tombstone_cursor = excluded.sent_tombstone_cursor,
                 last_sync = excluded.last_sync",
            params![
                peer.mac_id,
                peer.mac_profile,
                peer.mac_cursor,
                peer.tombstone_cursor,
                peer.local_profile,
                peer.local_cursor,
                peer.sent_tombstone_cursor,
                peer.last_sync
            ],
        )?;
        Ok(())
    }
}

/// A computer this one joined, as kept in `household_links`.
#[derive(Clone)]
pub struct KeptLink {
    /// Its member id in the household, once an exchange told it.
    pub member: Option<String>,
    /// The link this computer signs with; it carries the key.
    pub link: crate::client::PairingLink,
    pub joined_at: i64,
    /// When the last exchange with it went through, in Unix seconds.
    pub last_ok: Option<i64>,
    /// Seconds to add to this clock when signing for it, from its signed
    /// clock answer.
    pub offset_secs: i64,
    /// How the last try went, as [`crate::household::LinkState::as_str`] says.
    pub state: String,
}

impl std::fmt::Debug for KeptLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeptLink")
            .field("mac_id", &self.link.mac_id)
            .field("member", &self.member)
            .field("last_ok", &self.last_ok)
            .field("offset_secs", &self.offset_secs)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Sidecar {
    /// Which household member each linked computer is, by the device id it
    /// was linked under.
    pub fn household_members(&self) -> Result<HashMap<String, String>, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT device_id, member FROM household_members")?;
        let members = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(members)
    }

    /// Notes that linked device `device_id` is household member `member`.
    /// True when it is so now; false when the device is not linked here, it
    /// already said it is another member, or another device is that member.
    pub fn bind_member(&self, device_id: &str, member: &str) -> Result<bool, SidecarError> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let held: Option<String> = transaction
            .query_row(
                "SELECT member FROM household_members WHERE device_id = ?1",
                [device_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(held) = held {
            return Ok(held == member);
        }
        let added = transaction.execute(
            "INSERT OR IGNORE INTO household_members(device_id, member)
             SELECT ?1, ?2 WHERE EXISTS(SELECT 1 FROM devices WHERE id = ?1)",
            params![device_id, member],
        )?;
        transaction.commit()?;
        Ok(added > 0)
    }

    /// The computers this one joined.
    pub fn kept_links(&self) -> Result<Vec<KeptLink>, SidecarError> {
        let mut statement = self.conn.prepare(
            "SELECT member, link, joined_at, last_ok, offset_secs, state
             FROM household_links ORDER BY joined_at, mac_id",
        )?;
        type LinkRow = (Option<String>, String, i64, Option<i64>, i64, String);
        let rows: Vec<LinkRow> = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(member, link, joined_at, last_ok, offset_secs, state)| {
                let link = Zeroizing::new(link);
                Some(KeptLink {
                    member,
                    link: crate::client::PairingLink::parse(&link).ok()?,
                    joined_at,
                    last_ok,
                    offset_secs,
                    state,
                })
            })
            .collect())
    }

    /// Keeps the link this computer joined another with, in place of any it
    /// held for that computer.
    pub fn keep_link(
        &self,
        link: &crate::client::PairingLink,
        now: i64,
    ) -> Result<(), SidecarError> {
        let text = link.to_link_string();
        let transaction = self.conn.unchecked_transaction()?;
        // A computer that joins another takes that one's household: its
        // first computer comes with the next answer.
        forget_root(&transaction)?;
        forget_places(&transaction)?;
        transaction.execute(
            "DELETE FROM meta WHERE key = ?1",
            [household_peer_key(&link.mac_id)],
        )?;
        transaction.execute(
            "INSERT INTO household_links(mac_id, link, joined_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(mac_id) DO UPDATE SET link = excluded.link, member = NULL,
                 joined_at = excluded.joined_at, last_ok = NULL, offset_secs = 0,
                 state = 'ok'",
            params![link.mac_id, text.as_str(), now],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Keeps the link the household's first computer, member `member`, made
    /// with this one by their record keys, in place of every link kept here:
    /// this computer calls the first computer alone. The household stays.
    pub(crate) fn replace_links(
        &self,
        link: &crate::client::PairingLink,
        member: &str,
        now: i64,
    ) -> Result<(), SidecarError> {
        let text = link.to_link_string();
        let transaction = self.conn.unchecked_transaction()?;
        forget_links(&transaction)?;
        transaction.execute(
            "INSERT INTO household_links(mac_id, member, link, joined_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![link.mac_id, member, text.as_str(), now],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Notes how the last try with the computer `mac_id` went.
    pub fn note_link(
        &self,
        mac_id: &str,
        member: Option<&str>,
        state: &str,
        last_ok: Option<i64>,
        offset_secs: i64,
    ) -> Result<(), SidecarError> {
        self.conn.execute(
            "UPDATE household_links SET member = COALESCE(?2, member), state = ?3,
                 last_ok = COALESCE(?4, last_ok), offset_secs = ?5
             WHERE mac_id = ?1",
            params![mac_id, member, state, last_ok, offset_secs],
        )?;
        Ok(())
    }

    /// Forgets the link to the computer `mac_id`; true when one went.
    pub fn forget_link(&self, mac_id: &str) -> Result<bool, SidecarError> {
        self.conn.execute(
            "DELETE FROM meta WHERE key = ?1",
            [household_peer_key(mac_id)],
        )?;
        Ok(self
            .conn
            .execute("DELETE FROM household_links WHERE mac_id = ?1", [mac_id])?
            > 0)
    }

    /// What the computer this one joined as `mac_id` was last known to
    /// keep, as the household exchange kept it (JSON); None when nothing is
    /// kept.
    pub fn household_peer(&self, mac_id: &str) -> Result<Option<String>, SidecarError> {
        self.meta(&household_peer_key(mac_id))
    }

    /// Keeps what the computer joined as `mac_id` was last known to keep,
    /// for the next exchange; one entry for each link kept here, of at most
    /// [`MAX_HOUSEHOLD_PEER_BYTES`] (a larger one is not kept).
    pub fn keep_household_peer(&self, mac_id: &str, text: &str) -> Result<(), SidecarError> {
        if text.len() > MAX_HOUSEHOLD_PEER_BYTES {
            return Ok(());
        }
        let linked: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM household_links WHERE mac_id = ?1",
            [mac_id],
            |row| row.get(0),
        )?;
        if linked == 0 {
            return Ok(());
        }
        self.set_meta(&household_peer_key(mac_id), text)
    }

    /// This computer's id in the household: the public half of its record
    /// key ([`hushall::DeviceId::of_key`]), made once.
    pub fn member_id(&self) -> Result<String, SidecarError> {
        Ok(hushall::Signer::of(self.record_key()?).id().to_string())
    }

    /// Gives this computer a new key, so a new household id, and forgets
    /// its copy of the household and the computers it joined, as after it
    /// left or was removed: both are for good, so it joins again as a new
    /// device. Devices linked here stay linked.
    pub fn renew_member_id(&self) -> Result<String, SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        forget_household(&transaction)?;
        transaction.commit()?;
        self.member_id()
    }

    /// Starts over as `new` says: a new key, so a new id,
    /// and every device linked here unlinked, so an old link secret is
    /// refused here from now on. The rooms, history and settings stay. One
    /// transaction: a failure on the way leaves everything as it was.
    pub(crate) fn start_over(&self, new: &NewGroup) -> Result<(), SidecarError> {
        self.start_over_by(new, &|_| Ok(()))
    }

    /// [`Self::start_over`], calling `between` after each step inside the
    /// transaction (a test's fault, to show a failure leaves all as it was).
    pub(crate) fn start_over_by(
        &self,
        new: &NewGroup,
        between: &dyn Fn(usize) -> Result<(), SidecarError>,
    ) -> Result<(), SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        forget_root(&transaction)?;
        between(1)?;
        forget_household(&transaction)?;
        between(2)?;
        transaction.execute_batch("DELETE FROM pending_links; DELETE FROM devices;")?;
        forget_removed_devices(&transaction)?;
        between(3)?;
        // The new key, so the new id, and the new group, in the same
        // transaction.
        let seed = Zeroizing::new(auth::b64(new.key.seed()));
        put_meta(&transaction, RECORD_KEY_KEY, &seed)?;
        if let Some((root, waits)) = &new.founded {
            put_root(&transaction, root)?;
            note_code(&transaction, Some(waits))?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Notes what the key typed here for `provider` in key set `set` is for
    /// (an address, or "" for the provider's own service), or what this
    /// computer's person allowed without a key (an address and its models).
    /// `household::key_sets` makes the text. Either is used only while its
    /// set names the same.
    pub fn bind_set_key(
        &self,
        set: &str,
        provider: &str,
        server: &str,
    ) -> Result<(), SidecarError> {
        self.set_meta(&set_key_server_key(set, provider), server)
    }

    /// The server the key typed here for `provider` in set `set` is for;
    /// None for a key typed before this was kept, or none at all.
    pub fn set_key_server(
        &self,
        set: &str,
        provider: &str,
    ) -> Result<Option<String>, SidecarError> {
        self.meta(&set_key_server_key(set, provider))
    }

    /// Notes the models of set `set`'s `provider` that this computer's person
    /// saw when they typed its key here, or allowed since.
    pub fn bind_set_models(
        &self,
        set: &str,
        provider: &str,
        models: &str,
    ) -> Result<(), SidecarError> {
        self.set_meta(&format!("{SET_KEY_MODELS}{set}:{provider}"), models)
    }

    /// The models noted with the key typed here; None for a key typed before
    /// they were kept.
    pub fn set_key_models(
        &self,
        set: &str,
        provider: &str,
    ) -> Result<Option<String>, SidecarError> {
        self.meta(&format!("{SET_KEY_MODELS}{set}:{provider}"))
    }

    /// Forgets what the keys of set `set` were for, once its keys are gone.
    pub fn forget_set_keys(&self, set: &str) -> Result<(), SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        for kind in [SET_KEY_SERVER, SET_KEY_MODELS] {
            let start = format!("{kind}{set}:");
            transaction.execute(
                "DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1",
                [start],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The key sets this computer ever kept a key or a yes for, by id: a set
    /// whose maker is gone leaves no record in the household, and its keys
    /// are still here.
    pub fn bound_sets(&self) -> Result<std::collections::BTreeSet<String>, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT key FROM meta WHERE substr(key, 1, 15) = 'set_key_server:'")?;
        let keys = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(keys
            .iter()
            .filter_map(|key| key.strip_prefix(SET_KEY_SERVER)?.split_once(':'))
            .map(|(set, _)| set.to_owned())
            .collect())
    }

    /// The membership records kept about `device` alone: its admission, its
    /// removal and its leave. Read without the rest of the household, so a
    /// caller that proved nothing costs little.
    pub(crate) fn membership_of(
        &self,
        device: &hushall::DeviceId,
    ) -> Result<Vec<hushall::Record>, SidecarError> {
        use hushall::DeviceField::{Joined, Removed};
        self.records_about(device, &[Joined, Removed])
    }

    /// The records kept of `fields` of `device` alone, read without the rest
    /// of the household.
    pub(crate) fn records_about(
        &self,
        device: &hushall::DeviceId,
        fields: &[hushall::DeviceField],
    ) -> Result<Vec<hushall::Record>, SidecarError> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT record FROM household WHERE key = ?1 LIMIT 4")?;
        let mut records = Vec::new();
        for field in fields {
            let key = hushall::Key::Device(device.clone(), *field).to_string();
            let rows = statement
                .query_map([key], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            records.extend(
                rows.iter()
                    .filter_map(|text| serde_json::from_str(text).ok()),
            );
        }
        Ok(records)
    }

    /// Notes the model device `id` was allowed as, as [`Self::approve`] does
    /// (tests that link a device without asking).
    #[cfg(test)]
    pub(crate) fn note_model(&self, id: &str, model: &str) -> Result<(), SidecarError> {
        self.set_meta(&format!("{DEVICE_MODEL_PREFIX}{id}"), model)
    }

    /// The model device `id` asked to link as, kept when it was allowed;
    /// None for a device allowed before this was kept.
    pub fn device_model(&self, id: &str) -> Result<Option<String>, SidecarError> {
        self.meta(&format!("{DEVICE_MODEL_PREFIX}{id}"))
    }

    /// This computer's household record key, made once. Its seed stays in
    /// this file.
    pub fn record_key(&self) -> Result<hushall::RecordKey, SidecarError> {
        if let Some(seed) = self.meta(RECORD_KEY_KEY)? {
            let seed = Zeroizing::new(seed);
            return auth::unb64(&seed)
                .map(Zeroizing::new)
                .and_then(|bytes| hushall::RecordKey::from_seed(&bytes))
                .ok_or(SidecarError::Invalid("the household key was not kept"));
        }
        let key = hushall::RecordKey::generate()?;
        let seed = Zeroizing::new(auth::b64(key.seed()));
        self.conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES (?1, ?2)",
            params![RECORD_KEY_KEY, seed.as_str()],
        )?;
        // Another thread may have made one first: use the one kept.
        self.record_key()
    }

    /// Who is the household's first computer; None before this computer
    /// founded its group or heard of the one it joined.
    pub fn household_root(&self) -> Result<Option<hushall::Root>, SidecarError> {
        Ok(self
            .meta(ROOT_KEY)?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// The kept word on who is first holds a move of an older build, which
    /// this one cannot check ([`crate::household::first::older_move`]): this
    /// computer reads as in no group, and does not found one by itself.
    pub fn moved_by_older(&self) -> Result<bool, SidecarError> {
        Ok(self
            .meta(ROOT_KEY)?
            .is_some_and(|text| crate::household::first::older_move(&text)))
    }

    /// Keeps who is the household's first computer.
    pub fn set_household_root(&self, root: &hushall::Root) -> Result<(), SidecarError> {
        self.take_household(Some(root), &[], &[])
    }

    /// Keeps the group this computer founds, unless it is in one or joined
    /// a computer; false then, and nothing changes. `waits` is the owner key
    /// whose code the person has to save.
    pub(crate) fn found_household(
        &self,
        root: &hushall::Root,
        waits: &str,
    ) -> Result<bool, SidecarError> {
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let taken: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key = ?1)
                 OR EXISTS(SELECT 1 FROM household_links)",
            [ROOT_KEY],
            |row| row.get(0),
        )?;
        if taken {
            return Ok(false);
        }
        put_root(&transaction, root)?;
        note_code(&transaction, Some(waits))?;
        transaction.commit()?;
        Ok(true)
    }

    /// Keeps what an exchange or a move brought, in one transaction: who is
    /// first now, when that changed, then the records to keep and to forget.
    pub(crate) fn take_household(
        &self,
        root: Option<&hushall::Root>,
        keep: &[hushall::Record],
        forget: &[(hushall::Key, hushall::DeviceId)],
    ) -> Result<(), SidecarError> {
        self.atomically(|| {
            if let Some(root) = root {
                put_root(&self.conn, root)?;
            }
            put_records(&self.conn, keep)?;
            drop_records(&self.conn, forget)
        })
    }

    /// The other branches of the group this computer heard of, as JSON.
    pub(crate) fn rivals(&self) -> Result<Option<String>, SidecarError> {
        self.meta(RIVALS_KEY)
    }

    pub(crate) fn set_rivals(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(RIVALS_KEY, json)
    }

    /// Whether this computer was a member of the group it is in: who is first
    /// then says whom it calls. One that joined a computer that is not the
    /// first never was.
    pub(crate) fn joined_group(&self) -> Result<bool, SidecarError> {
        Ok(self.meta(JOINED_KEY)?.is_some())
    }

    pub(crate) fn note_joined_group(&self) -> Result<(), SidecarError> {
        if self.joined_group()? {
            return Ok(());
        }
        self.set_meta(JOINED_KEY, "1")
    }

    /// When this computer first heard of each device, by its own clock, as
    /// JSON.
    pub(crate) fn heard(&self) -> Result<Option<String>, SidecarError> {
        self.meta(HEARD_KEY)
    }

    pub(crate) fn set_heard(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(HEARD_KEY, json)
    }

    /// The owner key (its public half) whose code this computer's person has
    /// not said they saved.
    pub fn code_waits(&self) -> Result<Option<String>, SidecarError> {
        self.meta(CODE_WAITS_KEY)
    }

    /// Notes that the person saved the code of owner key `owner`.
    pub(crate) fn code_saved(&self, owner: &str) -> Result<(), SidecarError> {
        self.conn.execute(
            "DELETE FROM meta WHERE key = ?1 AND value = ?2",
            [CODE_WAITS_KEY, owner],
        )?;
        Ok(())
    }

    /// The owner keys whose seeds are to go from the secret store.
    pub(crate) fn codes_to_drop(&self) -> Result<Vec<String>, SidecarError> {
        codes_to_drop(&self.conn)
    }

    /// Notes that the seed of owner key `owner` is to go from the secret
    /// store, or that it went (or stays, as the one in use).
    pub(crate) fn drop_code(&self, owner: &str, still: bool) -> Result<(), SidecarError> {
        let transaction = self.conn.unchecked_transaction()?;
        set_code_to_drop(&transaction, owner, still)?;
        transaction.commit()?;
        Ok(())
    }

    /// Where the other computers were last known to listen, as JSON.
    pub(crate) fn places(&self) -> Result<Option<String>, SidecarError> {
        self.meta(PLACES_KEY)
    }

    pub(crate) fn set_places(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(PLACES_KEY, json)
    }

    /// Which first computer's first whole answer settled the places.
    pub(crate) fn places_settled(&self) -> Result<Option<String>, SidecarError> {
        self.meta(PLACES_SETTLED_KEY)
    }

    pub(crate) fn set_places_settled(&self, run: &str) -> Result<(), SidecarError> {
        self.set_meta(PLACES_SETTLED_KEY, run)
    }

    /// Since when the first computer of now is known as the first, as JSON.
    pub(crate) fn places_first(&self) -> Result<Option<String>, SidecarError> {
        self.meta(PLACES_FIRST_KEY)
    }

    pub(crate) fn set_places_first(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(PLACES_FIRST_KEY, json)
    }

    /// Since when this computer looks for the first computer of now, as JSON.
    pub(crate) fn looking(&self) -> Result<Option<String>, SidecarError> {
        self.meta(LOOKING_KEY)
    }

    /// None: it does not look for one.
    pub(crate) fn set_looking(&self, json: Option<&str>) -> Result<(), SidecarError> {
        match json {
            Some(json) => self.set_meta(LOOKING_KEY, json),
            None => {
                self.conn
                    .execute("DELETE FROM meta WHERE key = ?1", [LOOKING_KEY])?;
                Ok(())
            }
        }
    }

    /// Where the searches stand on the ring of places, as JSON.
    pub(crate) fn rings(&self) -> Result<Option<String>, SidecarError> {
        self.meta(RINGS_KEY)
    }

    pub(crate) fn set_rings(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(RINGS_KEY, json)
    }

    /// Gives device `id` the secret it signs with from now on.
    pub(crate) fn set_device_secret(&self, id: &str, secret: &[u8]) -> Result<(), SidecarError> {
        self.conn.execute(
            "UPDATE devices SET secret = ?2 WHERE id = ?1",
            params![id, secret],
        )?;
        Ok(())
    }

    /// Links the household's member `member` here by its record key, with
    /// the secret the two derived, in place of any link it had: the new
    /// device's id, or None when no more devices fit. `name` gets a number
    /// when another device has it.
    pub(crate) fn relink_member(
        &self,
        member: &str,
        name: &str,
        model: &str,
        secret: &[u8],
        now: i64,
    ) -> Result<Option<String>, SidecarError> {
        let id = auth::new_id()?;
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        transaction.execute(
            "DELETE FROM devices WHERE id IN
                 (SELECT device_id FROM household_members WHERE member = ?1)",
            [member],
        )?;
        let held: usize =
            transaction.query_row("SELECT COUNT(*) FROM devices", [], |row| row.get(0))?;
        if held >= MAX_DEVICES {
            return Ok(None);
        }
        let mut added = 0;
        for n in 1..=MAX_DEVICES + 1 {
            let tried = if n == 1 {
                name.to_owned()
            } else {
                let short: String = name.chars().take(MAX_DEVICE_NAME_CHARS - 4).collect();
                format!("{short} {n}")
            };
            added = transaction.execute(
                "INSERT OR IGNORE INTO devices(id, name, secret, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, tried, secret, now],
            )?;
            if added > 0 {
                break;
            }
        }
        if added == 0 {
            return Ok(None);
        }
        forget_removed_devices(&transaction)?;
        transaction.execute(
            "INSERT INTO household_members(device_id, member) VALUES (?1, ?2)",
            params![id, member],
        )?;
        put_meta(&transaction, &format!("{DEVICE_MODEL_PREFIX}{id}"), model)?;
        transaction.commit()?;
        Ok(Some(id))
    }
}

/// What a computer that starts over is: its new record key, and, when it can
/// add devices, the group it founds: who is first in it, and the owner key
/// whose code its person has to save.
pub(crate) struct NewGroup {
    pub(crate) key: hushall::RecordKey,
    pub(crate) founded: Option<(hushall::Root, String)>,
}

fn put_meta(conn: &Connection, key: &str, value: &str) -> Result<(), SidecarError> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>, SidecarError> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Keeps who is first. A code that waits to be saved here is no longer shown,
/// and its seed is to go, once its owner key counts no more or another
/// computer is first: only the first computer holds a code.
fn put_root(conn: &Connection, root: &hushall::Root) -> Result<(), SidecarError> {
    let text = serde_json::to_string(root)
        .map_err(|_| SidecarError::Invalid("the household root could not be kept"))?;
    put_meta(conn, ROOT_KEY, &text)?;
    let waits = get_meta(conn, CODE_WAITS_KEY)?;
    let first_here = own_id(conn)?.is_some_and(|own| own == *root.first());
    if waits.is_some_and(|waits| !first_here || waits != root.owner().to_string()) {
        note_code(conn, None)?;
    }
    Ok(())
}

/// This computer's household id; None before its key was made.
fn own_id(conn: &Connection) -> Result<Option<hushall::DeviceId>, SidecarError> {
    Ok(get_meta(conn, RECORD_KEY_KEY)?
        .map(Zeroizing::new)
        .and_then(|seed| auth::unb64(&seed).map(Zeroizing::new))
        .and_then(|seed| hushall::RecordKey::from_seed(&seed))
        .map(|key| hushall::DeviceId::of_key(&hushall::PublicKey::of(&key))))
}

fn forget_root(conn: &Connection) -> Result<(), SidecarError> {
    conn.execute(
        "DELETE FROM meta WHERE key IN (?1, ?2, ?3)",
        [ROOT_KEY, RIVALS_KEY, JOINED_KEY],
    )?;
    note_code(conn, None)
}

/// Notes `waits` as the owner key whose code has to be saved; the one noted
/// before it is to go from the secret store.
fn note_code(conn: &Connection, waits: Option<&str>) -> Result<(), SidecarError> {
    if let Some(before) = get_meta(conn, CODE_WAITS_KEY)? {
        if Some(before.as_str()) != waits {
            set_code_to_drop(conn, &before, true)?;
        }
    }
    match waits {
        Some(waits) => {
            put_meta(conn, CODE_WAITS_KEY, waits)?;
            set_code_to_drop(conn, waits, false)
        }
        None => {
            conn.execute("DELETE FROM meta WHERE key = ?1", [CODE_WAITS_KEY])?;
            Ok(())
        }
    }
}

fn codes_to_drop(conn: &Connection) -> Result<Vec<String>, SidecarError> {
    Ok(get_meta(conn, CODES_TO_DROP_KEY)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

fn set_code_to_drop(conn: &Connection, owner: &str, still: bool) -> Result<(), SidecarError> {
    let mut owners = codes_to_drop(conn)?;
    owners.retain(|held| held != owner);
    if still {
        owners.push(owner.to_owned());
    }
    if owners.is_empty() {
        conn.execute("DELETE FROM meta WHERE key = ?1", [CODES_TO_DROP_KEY])?;
        return Ok(());
    }
    let text = serde_json::to_string(&owners)
        .map_err(|_| SidecarError::Invalid("the old codes could not be kept"))?;
    put_meta(conn, CODES_TO_DROP_KEY, &text)
}

/// Forgets the links to the computers this one joined, and what each was
/// known to keep.
fn forget_links(conn: &Connection) -> Result<(), SidecarError> {
    conn.execute_batch(
        "DELETE FROM household_links;
         DELETE FROM meta WHERE substr(key, 1, 15) = 'household_peer:';",
    )?;
    Ok(())
}

/// Forgets where the computers of the household it was in listen.
fn forget_places(conn: &Connection) -> Result<(), SidecarError> {
    conn.execute(
        "DELETE FROM meta WHERE key IN (?1, ?2, ?3, ?4, ?5)",
        [
            PLACES_KEY,
            PLACES_SETTLED_KEY,
            PLACES_FIRST_KEY,
            LOOKING_KEY,
            RINGS_KEY,
        ],
    )?;
    Ok(())
}

/// Forgets this computer's part in its household: its key, who is first,
/// every record, link and introduction. Devices linked here stay.
fn forget_household(conn: &Connection) -> Result<(), SidecarError> {
    forget_root(conn)?;
    forget_links(conn)?;
    forget_places(conn)?;
    conn.execute("DELETE FROM meta WHERE key = ?1", [RECORD_KEY_KEY])?;
    conn.execute_batch(
        "DELETE FROM household; DELETE FROM introductions; DELETE FROM pair_secrets;",
    )?;
    Ok(())
}

fn put_records(conn: &Connection, records: &[hushall::Record]) -> Result<(), SidecarError> {
    let mut statement = conn.prepare_cached(
        "INSERT INTO household(key, writer, record) VALUES (?1, ?2, ?3)
         ON CONFLICT(key, writer) DO UPDATE SET record = excluded.record",
    )?;
    for record in records {
        let text = serde_json::to_string(record)
            .map_err(|_| SidecarError::Invalid("a household record could not be kept"))?;
        statement.execute(params![record.key.to_string(), record.at.by.as_str(), text])?;
    }
    Ok(())
}

fn drop_records(
    conn: &Connection,
    slots: &[(hushall::Key, hushall::DeviceId)],
) -> Result<(), SidecarError> {
    let mut statement =
        conn.prepare_cached("DELETE FROM household WHERE key = ?1 AND writer = ?2")?;
    for (key, writer) in slots {
        statement.execute(params![key.to_string(), writer.as_str()])?;
    }
    Ok(())
}

/// A pair this computer introduced, as kept in `introductions`.
pub struct MadeIntroduction {
    pub id: String,
    /// The member ids of the two sides, in id order.
    pub a: String,
    pub b: String,
    /// The secret the two share; it never leaves this computer unsealed.
    pub secret: Zeroizing<Vec<u8>>,
}

/// A secret another computer gave this one for a device, as kept in
/// `pair_secrets`.
pub struct PairSecret {
    /// The member id of the device it is shared with.
    pub device: String,
    /// The introduction it came in.
    pub id: String,
    pub secret: Zeroizing<Vec<u8>>,
    /// The member id of the computer that introduced the two.
    pub introduced_by: String,
    pub created_at: i64,
}

impl Sidecar {
    /// The pairs this computer introduced.
    pub fn introductions(&self) -> Result<Vec<MadeIntroduction>, SidecarError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, a, b, secret FROM introductions ORDER BY a, b")?;
        let made = statement
            .query_map([], |row| {
                Ok(MadeIntroduction {
                    id: row.get(0)?,
                    a: row.get(1)?,
                    b: row.get(2)?,
                    secret: Zeroizing::new(row.get(3)?),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(made)
    }

    /// Keeps a new introduction of `a` and `b` (in id order); false when
    /// the pair already has one, which stays.
    pub fn add_introduction(
        &self,
        id: &str,
        a: &str,
        b: &str,
        secret: &[u8],
        now: i64,
    ) -> Result<bool, SidecarError> {
        Ok(self.conn.execute(
            "INSERT OR IGNORE INTO introductions(id, a, b, secret, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, a, b, secret, now],
        )? > 0)
    }

    /// Forgets the introduction `id`; true when one went.
    pub fn drop_introduction(&self, id: &str) -> Result<bool, SidecarError> {
        Ok(self
            .conn
            .execute("DELETE FROM introductions WHERE id = ?1", [id])?
            > 0)
    }

    /// The secrets other computers gave this one, by device.
    pub fn pair_secrets(&self) -> Result<Vec<PairSecret>, SidecarError> {
        let mut statement = self.conn.prepare(
            "SELECT device, id, secret, introduced_by, created_at FROM pair_secrets
             ORDER BY device",
        )?;
        let kept = statement
            .query_map([], |row| {
                Ok(PairSecret {
                    device: row.get(0)?,
                    id: row.get(1)?,
                    secret: Zeroizing::new(row.get(2)?),
                    introduced_by: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(kept)
    }

    /// Keeps the secret introduction `id` gave for `device`, in place of
    /// any held for it.
    pub fn keep_pair_secret(
        &self,
        device: &str,
        id: &str,
        secret: &[u8],
        introduced_by: &str,
        now: i64,
    ) -> Result<(), SidecarError> {
        self.conn.execute(
            "INSERT INTO pair_secrets(device, id, secret, introduced_by, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(device) DO UPDATE SET id = excluded.id, secret = excluded.secret,
                 introduced_by = excluded.introduced_by, created_at = excluded.created_at",
            params![device, id, secret, introduced_by, now],
        )?;
        Ok(())
    }

    /// Forgets the secret held for `device`; true when one went.
    pub fn forget_pair_secret(&self, device: &str) -> Result<bool, SidecarError> {
        Ok(self
            .conn
            .execute("DELETE FROM pair_secrets WHERE device = ?1", [device])?
            > 0)
    }
}

/// The household record kept in the sidecar, one record per key and writer.
/// A row that no longer reads as a record is skipped.
impl hushall::Store for Sidecar {
    type Error = SidecarError;

    /// ro's record label, who is the household's first computer (None until
    /// this computer founded its group, [`crate::household::first::found`],
    /// or heard of the one it joined), and this computer's own key.
    fn trust(&self) -> Result<hushall::Trust, SidecarError> {
        let signer = hushall::Signer::of(self.record_key()?);
        Ok(hushall::Trust {
            label: auth::SCHEME.record_label,
            root: self.household_root()?,
            signer: Some(signer),
            families: crate::household::key_sets::FAMILIES,
            guarded: crate::household::GUARDED,
            heavy: crate::household::HEAVY,
        })
    }

    fn forget(&self, slots: &[(hushall::Key, hushall::DeviceId)]) -> Result<(), SidecarError> {
        self.take_household(None, &[], slots)
    }

    fn load(&self) -> Result<Vec<hushall::Record>, SidecarError> {
        let mut statement = self.conn.prepare("SELECT record FROM household")?;
        let rows: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .iter()
            .filter_map(|text| serde_json::from_str(text).ok())
            .collect())
    }

    fn keep(&self, records: &[hushall::Record]) -> Result<(), SidecarError> {
        self.take_household(None, records, &[])
    }
}

/// The start of the meta key that keeps which server a set's key is for.
const SET_KEY_SERVER: &str = "set_key_server:";
/// The start of the meta key that keeps which models a set's key is for.
const SET_KEY_MODELS: &str = "set_key_models:";

fn set_key_server_key(set: &str, provider: &str) -> String {
    format!("{SET_KEY_SERVER}{set}:{provider}")
}

/// Drops the household rows of a file from before a group had a recovery
/// code, once, as it opens: what names the first computer the old way, the
/// records, the introductions and the secrets they gave, and what each
/// joined computer was known to keep. The links to the computers this one
/// joined stay, as do the devices linked here and this computer's key: the
/// first computer founds its group anew and admits each linked device again
/// at its next call, with no new link. Nothing is converted.
///
/// Such a file says itself what it is: it names a first computer this build
/// does not read, or, on the computer that was first, it holds records and
/// names none. A file from before a device's id was its key holds
/// [`OLD_MEMBER_ID_KEY`]; its member ids go too.
fn drop_old_household(conn: &Connection) -> Result<(), SidecarError> {
    let older = get_meta(conn, OLD_MEMBER_ID_KEY)?.is_some();
    let old = match get_meta(conn, ROOT_KEY)? {
        // One whose move an older build made stays, for its person to hear of
        // it ([`Sidecar::moved_by_older`]).
        Some(text) => {
            serde_json::from_str::<hushall::Root>(&text).is_err()
                && !crate::household::first::older_move(&text)
        }
        None => conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM household)
                 AND NOT EXISTS(SELECT 1 FROM household_links)",
            [],
            |row| row.get(0),
        )?,
    };
    if !older && !old {
        return Ok(());
    }
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    transaction.execute_batch(
        "DELETE FROM household;
         DELETE FROM introductions; DELETE FROM pair_secrets;
         DELETE FROM meta WHERE substr(key, 1, 15) = 'household_peer:';",
    )?;
    if old {
        forget_root(&transaction)?;
    }
    if older {
        transaction.execute_batch(
            "DELETE FROM household_members; UPDATE household_links SET member = NULL;",
        )?;
        transaction.execute("DELETE FROM meta WHERE key = ?1", [OLD_MEMBER_ID_KEY])?;
    }
    transaction.commit()?;
    Ok(())
}

fn forget_removed_devices(conn: &Connection) -> Result<(), SidecarError> {
    conn.execute_batch(
        "DELETE FROM presence WHERE device_id NOT IN (SELECT id FROM devices);
         DELETE FROM applied_ops WHERE device_id NOT IN (SELECT id FROM devices);
         DELETE FROM household_members WHERE device_id NOT IN (SELECT id FROM devices);
         DELETE FROM meta WHERE substr(key, 1, 12) = 'device_name:'
             AND substr(key, 13) NOT IN (SELECT id FROM devices);
         DELETE FROM meta WHERE substr(key, 1, 13) = 'device_model:'
             AND substr(key, 14) NOT IN (SELECT id FROM devices);",
    )?;
    Ok(())
}

fn columns(tombstone: &Tombstone) -> (&'static str, &str, i64, i64, i64) {
    match tombstone {
        Tombstone::ForgetUrl { url, at } => ("forget_url", url.as_str(), 0, 0, *at),
        Tombstone::ClearRange { start, end } => ("clear_range", "", *start, *end, 0),
    }
}

/// Reads the tombstone of a row laid out as `seq, origin, kind, url,
/// start_at, end_at, at`; an unknown kind reads as none.
fn from_columns(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Tombstone>> {
    let kind: String = row.get(2)?;
    Ok(match kind.as_str() {
        "forget_url" => Some(Tombstone::ForgetUrl {
            url: row.get(3)?,
            at: row.get(6)?,
        }),
        "clear_range" => Some(Tombstone::ClearRange {
            start: row.get(4)?,
            end: row.get(5)?,
        }),
        _ => None,
    })
}

impl Sidecar {
    /// What this computer keeps of the rooms it follows on another
    /// computer, as JSON; None before it ever followed one.
    pub fn followed(&self) -> Result<Option<String>, SidecarError> {
        self.meta(FOLLOWED_KEY)
    }

    pub fn set_followed(&self, json: &str) -> Result<(), SidecarError> {
        self.set_meta(FOLLOWED_KEY, json)
    }
}

/// Creates the file owner-only before SQLite opens it, and narrows an
/// existing one.
pub(crate) fn create_private(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
    }
    Ok(())
}

/// The version 3 layout as the app shipped it, for migration tests.
#[cfg(test)]
pub(crate) const VERSION_3_SCHEMA: &str = "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
                 CREATE TABLE devices (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                     secret BLOB NOT NULL, created_at INTEGER NOT NULL, last_seen INTEGER,
                     history_cursor INTEGER NOT NULL DEFAULT 0) STRICT;
                 CREATE TABLE tombstones (seq INTEGER PRIMARY KEY AUTOINCREMENT,
                     origin TEXT NOT NULL, kind TEXT NOT NULL, url TEXT NOT NULL DEFAULT '',
                     start_at INTEGER NOT NULL DEFAULT 0, end_at INTEGER NOT NULL DEFAULT 0,
                     at INTEGER NOT NULL DEFAULT 0, UNIQUE (kind, url, start_at, end_at, at)) STRICT;
                 CREATE TABLE peers (mac_id TEXT PRIMARY KEY, mac_profile TEXT,
                     mac_cursor INTEGER NOT NULL DEFAULT 0, tombstone_cursor INTEGER NOT NULL DEFAULT 0,
                     local_profile TEXT, local_cursor INTEGER NOT NULL DEFAULT 0,
                     sent_tombstone_cursor INTEGER NOT NULL DEFAULT 0, last_sync INTEGER) STRICT;
                 CREATE TABLE echoes (id INTEGER PRIMARY KEY) STRICT;
                 CREATE TABLE pending_links (device_id TEXT PRIMARY KEY,
                     created_at INTEGER NOT NULL) STRICT;
                 PRAGMA user_version = 3;";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_4_file_gains_the_library_tables_and_stays_version_4() {
        let dir = tempfile::tempdir().unwrap();
        {
            let sidecar = Sidecar::open(dir.path()).unwrap();
            sidecar.add_device("iPhone", 1).unwrap();
            // As a build from before the library left it.
            sidecar
                .conn
                .execute_batch(
                    "DROP TABLE presence; DROP TABLE applied_ops; DROP TABLE sync_trash;",
                )
                .unwrap();
        }
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let version: i64 = sidecar
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION, "an older build still opens it");
        for table in LIBRARY_TABLES {
            assert_eq!(sidecar.rows(table), 0, "{table}");
        }
        assert_eq!(sidecar.devices().unwrap().len(), 1);
        // A version 3 file gets them too.
        let old = Connection::open_in_memory().unwrap();
        old.execute_batch(VERSION_3_SCHEMA).unwrap();
        let migrated = Sidecar::init(old, Arc::default()).unwrap();
        assert_eq!(migrated.rows("sync_trash"), 0);
    }

    #[test]
    fn the_edit_log_and_the_records_of_deletes_are_bounded() {
        let sidecar = Sidecar::in_memory().unwrap();
        let phone = sidecar.add_device("iPhone", 1).unwrap().id;
        let pad = sidecar.add_device("iPad", 2).unwrap().id;
        sidecar
            .record_op(&pad, "pad-op", Outcome::Applied, 0)
            .unwrap();
        for n in 0..MAX_APPLIED_OPS + 5 {
            sidecar
                .record_op(&phone, &format!("op{n}"), Outcome::Applied, n)
                .unwrap();
        }
        assert_eq!(sidecar.rows("applied_ops"), MAX_APPLIED_OPS + 1);
        assert_eq!(
            sidecar.applied_op(&pad, "pad-op").unwrap(),
            Some(Outcome::Applied),
            "a busy device never pushes out another device's answers"
        );
        assert_eq!(
            sidecar.applied_op(&phone, "op0").unwrap(),
            None,
            "the oldest went"
        );
        assert_eq!(
            sidecar
                .applied_op(&phone, &format!("op{}", MAX_APPLIED_OPS + 4))
                .unwrap(),
            Some(Outcome::Applied)
        );
        let removed = Removed::Item {
            space: "s1".into(),
            space_name: "Work".into(),
            section: crate::library::Section::Pinned,
            item: crate::library::LibItem {
                id: "i1".into(),
                url: "https://a.example/".into(),
                title: "A".into(),
                folder: None,
            },
        };
        let entries = i64::try_from(MAX_TRASH_ENTRIES).unwrap() + 3;
        for _ in 0..entries {
            sidecar.add_trash("iPhone", &removed, 100).unwrap();
        }
        let kept = sidecar.trash(100).unwrap();
        assert_eq!(kept.len(), MAX_TRASH_ENTRIES);
        assert_eq!(kept[0].id, entries, "newest first");
        assert!(sidecar.remove_trash(entries).unwrap());
        assert!(!sidecar.remove_trash(entries).unwrap());
        assert!(!sidecar.careful_deletes().unwrap());
        sidecar.set_careful_deletes(true).unwrap();
        assert!(sidecar.careful_deletes().unwrap());
    }

    #[test]
    fn devices_pair_list_and_revoke() {
        let sidecar = Sidecar::in_memory().unwrap();
        assert!(!sidecar.has_devices().unwrap());
        let phone = sidecar.add_device("iphone", 10).unwrap();
        assert_eq!(phone.secret.len(), SECRET_BYTES);
        assert!(sidecar.add_device("iphone", 11).is_err(), "duplicate name");
        assert!(sidecar.add_device("", 11).is_err(), "empty name");
        assert!(sidecar.add_device("a\nb", 11).is_err(), "control character");
        let pad = sidecar.add_device("ipad", 12).unwrap();
        assert_eq!(
            sidecar
                .device_secret(&phone.id)
                .unwrap()
                .unwrap()
                .as_slice(),
            phone.secret.as_slice()
        );
        sidecar.record_contact(&pad.id, 50, Some(7)).unwrap();
        let listed = sidecar.devices().unwrap();
        assert_eq!(
            listed.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["iphone", "ipad"]
        );
        assert_eq!(listed[1].last_seen, Some(50));
        assert_eq!(listed[1].history_cursor, 7);
        assert_eq!(sidecar.revoke("iphone").unwrap(), 1);
        assert_eq!(sidecar.revoke(&pad.id).unwrap(), 1);
        assert!(sidecar.device_secret(&phone.id).unwrap().is_none());
        assert!(!sidecar.has_devices().unwrap());
    }

    fn share(byte: u8) -> String {
        auth::b64(&[byte; auth::SHARE_BYTES])
    }

    fn asking(state: LinkState) -> Asking {
        match state {
            LinkState::Asking(asking) => asking,
            other => panic!("not asking: {other:?}"),
        }
    }

    #[test]
    fn a_pairing_waits_for_its_device_then_for_the_owner() {
        let sidecar = Sidecar::in_memory().unwrap();
        let phone = sidecar.add_pending_device("iPhone", 1_000).unwrap();
        let expires_at = 1_000 + LINK_TTL_SECS;
        assert_eq!(
            sidecar.link_state(&phone.id, 1_000).unwrap(),
            LinkState::Waiting { expires_at }
        );
        assert!(!sidecar.devices().unwrap()[0].linked());
        assert!(sidecar.has_devices().unwrap(), "a waiting pairing listens");
        assert!(sidecar.asking_secret(&phone.id).unwrap().is_none());
        assert_eq!(
            sidecar.approve(&phone.id, 1_000).unwrap(),
            ApproveOutcome::NotAsking,
            "nothing to approve before the device asks"
        );

        // The device asks; its request waits ten minutes from now.
        let AskOutcome::Asked { value, expires_at } = sidecar
            .ask_to_link(&phone.id, &share(1), Some("iPhone"), 1_100)
            .unwrap()
        else {
            panic!("not asked");
        };
        assert_eq!(expires_at, 1_100 + LINK_TTL_SECS);
        let code = auth::pairing_code(&phone.secret, &phone.id, &share(1), &value);
        let state = asking(sidecar.link_state(&phone.id, 1_100).unwrap());
        assert_eq!(
            state,
            Asking {
                code: code.clone(),
                expires_at,
                contested: false,
                model: Some("iPhone".into())
            }
        );
        assert_eq!(
            sidecar.devices().unwrap()[0].pairing,
            Pairing::Asking(state)
        );
        // Asking again with the same share is the same request.
        assert_eq!(
            sidecar
                .ask_to_link(&phone.id, &share(1), None, 1_200)
                .unwrap(),
            AskOutcome::Asked {
                value: value.clone(),
                expires_at
            }
        );
        let key = auth::linked_secret(&phone.secret, &phone.id, &share(1), &value);
        assert_eq!(
            sidecar
                .asking_secret(&phone.id)
                .unwrap()
                .unwrap()
                .as_slice(),
            key.as_slice()
        );

        // Approved: the device signs with its new key and never expires.
        assert_eq!(
            sidecar.approve(&phone.id, 1_200).unwrap(),
            ApproveOutcome::Approved
        );
        assert_eq!(
            sidecar.link_state(&phone.id, expires_at + 1).unwrap(),
            LinkState::Linked
        );
        assert_eq!(
            sidecar
                .device_secret(&phone.id)
                .unwrap()
                .unwrap()
                .as_slice(),
            key.as_slice(),
            "the secret the code carried no longer signs"
        );
        assert!(sidecar.devices().unwrap()[0].linked());
        assert!(
            !sidecar.cancel_link(&phone.id).unwrap(),
            "a linked device stays"
        );
        assert_eq!(
            sidecar
                .ask_to_link(&phone.id, &share(1), None, 1_300)
                .unwrap(),
            AskOutcome::NotWaiting
        );
    }

    #[test]
    fn a_code_or_request_left_ten_minutes_goes() {
        let sidecar = Sidecar::in_memory().unwrap();
        let pad = sidecar.add_pending_device("iPad", 1_000).unwrap();
        let expires_at = 1_000 + LINK_TTL_SECS;
        assert_eq!(
            sidecar.link_state(&pad.id, expires_at - 1).unwrap(),
            LinkState::Waiting { expires_at }
        );
        assert_eq!(
            sidecar.link_state(&pad.id, expires_at).unwrap(),
            LinkState::Expired
        );
        assert!(sidecar.device_secret(&pad.id).unwrap().is_none(), "removed");
        assert_eq!(
            sidecar.link_state(&pad.id, expires_at).unwrap(),
            LinkState::Gone
        );
        // The name is free again; a request nobody approves goes the same way.
        let again = sidecar.add_pending_device("iPad", 2_000).unwrap();
        sidecar
            .ask_to_link(&again.id, &share(1), None, 2_500)
            .unwrap();
        let asked_until = 2_500 + LINK_TTL_SECS;
        assert!(matches!(
            sidecar.link_state(&again.id, asked_until - 1).unwrap(),
            LinkState::Asking(_)
        ));
        assert_eq!(
            sidecar.approve(&again.id, asked_until).unwrap(),
            ApproveOutcome::NotAsking
        );
        assert!(sidecar.device_secret(&again.id).unwrap().is_none());
        // A code past its time takes no request.
        let late = sidecar.add_pending_device("late", 3_000).unwrap();
        assert_eq!(
            sidecar
                .ask_to_link(&late.id, &share(1), None, 3_000 + LINK_TTL_SECS)
                .unwrap(),
            AskOutcome::NotWaiting
        );
        assert!(sidecar.device_secret(&late.id).unwrap().is_none());
    }

    #[test]
    fn a_second_device_asking_with_the_same_code_is_refused_and_blocks_approval() {
        let sidecar = Sidecar::in_memory().unwrap();
        let phone = sidecar.add_pending_device("iPhone", 1_000).unwrap();
        let pad = sidecar.add_pending_device("iPad", 1_000).unwrap();
        let AskOutcome::Asked {
            value: phone_value, ..
        } = sidecar
            .ask_to_link(&phone.id, &share(1), None, 1_010)
            .unwrap()
        else {
            panic!("not asked");
        };
        let AskOutcome::Asked {
            value: pad_value, ..
        } = sidecar
            .ask_to_link(&pad.id, &share(1), None, 1_020)
            .unwrap()
        else {
            panic!("not asked");
        };
        assert_ne!(phone_value, pad_value, "each request has its own value");
        let phone_code = asking(sidecar.link_state(&phone.id, 1_030).unwrap()).code;
        let pad_code = asking(sidecar.link_state(&pad.id, 1_030).unwrap()).code;
        assert_ne!(
            phone_code, pad_code,
            "two waiting devices never share a code"
        );

        // Someone else uses the iPhone's code: refused, and it cannot be approved.
        assert_eq!(
            sidecar
                .ask_to_link(&phone.id, &share(9), None, 1_040)
                .unwrap(),
            AskOutcome::Used
        );
        assert!(asking(sidecar.link_state(&phone.id, 1_050).unwrap()).contested);
        assert_eq!(
            sidecar.approve(&phone.id, 1_050).unwrap(),
            ApproveOutcome::Contested
        );
        // The iPad is untouched; rejecting the iPhone removes it at once.
        assert_eq!(
            sidecar.approve(&pad.id, 1_050).unwrap(),
            ApproveOutcome::Approved
        );
        assert!(sidecar.cancel_link(&phone.id).unwrap());
        assert_eq!(
            sidecar.link_state(&phone.id, 1_050).unwrap(),
            LinkState::Gone
        );
        assert_eq!(
            sidecar.link_state(&pad.id, 1_050).unwrap(),
            LinkState::Linked
        );
    }

    #[test]
    fn devices_linked_in_version_3_stay_linked_with_their_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::SIDECAR_FILE);
        let secret = [5u8; SECRET_BYTES];
        {
            // The version 3 layout as the app shipped it, with one linked
            // device and one code still waiting.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(VERSION_3_SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO devices(id, name, secret, created_at, last_seen, history_cursor)
                 VALUES ('linked-id', 'iPhone', ?1, 10, 50, 7)",
                [secret.as_slice()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO devices(id, name, secret, created_at) VALUES ('waiting-id', 'iPad', ?1, 100)",
                [[6u8; SECRET_BYTES].as_slice()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO pending_links(device_id, created_at) VALUES ('waiting-id', 100)",
                [],
            )
            .unwrap();
        }
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let version: i64 = sidecar
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(
            sidecar.link_state("linked-id", 1_000_000).unwrap(),
            LinkState::Linked,
            "a device linked before approval existed counts as approved"
        );
        assert_eq!(
            sidecar
                .device_secret("linked-id")
                .unwrap()
                .unwrap()
                .as_slice(),
            secret.as_slice(),
            "its secret is untouched, so it signs as before"
        );
        let listed = sidecar.devices().unwrap();
        assert!(listed[0].linked() && listed[0].last_seen == Some(50));
        assert_eq!(listed[0].history_cursor, 7);
        assert_eq!(
            sidecar.link_state("waiting-id", 200).unwrap(),
            LinkState::Waiting {
                expires_at: 100 + LINK_TTL_SECS
            }
        );
        assert!(matches!(
            sidecar
                .ask_to_link("waiting-id", &share(1), None, 200)
                .unwrap(),
            AskOutcome::Asked { .. }
        ));
        drop(sidecar);
        // Opening again migrates nothing twice.
        Sidecar::open(dir.path()).unwrap();
    }

    #[test]
    fn cancel_purge_and_revoke_leave_no_pending_rows() {
        let sidecar = Sidecar::in_memory().unwrap();
        let pending = |sidecar: &Sidecar| -> i64 {
            sidecar
                .conn
                .query_row("SELECT COUNT(*) FROM pending_links", [], |row| row.get(0))
                .unwrap()
        };
        let cancelled = sidecar.add_pending_device("one", 100).unwrap();
        assert!(sidecar.cancel_link(&cancelled.id).unwrap());
        assert!(sidecar.device_secret(&cancelled.id).unwrap().is_none());
        assert!(!sidecar.cancel_link(&cancelled.id).unwrap());

        let old = sidecar.add_pending_device("old", 100).unwrap();
        let fresh = sidecar
            .add_pending_device("fresh", 100 + LINK_TTL_SECS)
            .unwrap();
        let linked = sidecar.add_device("linked", 0).unwrap();
        // Made as long ago as "old", but asked since: its own ten minutes run.
        let asked = sidecar.add_pending_device("asked", 100).unwrap();
        sidecar
            .ask_to_link(&asked.id, &share(1), None, 100 + LINK_TTL_SECS - 1)
            .unwrap();
        assert_eq!(sidecar.purge_expired_links(100 + LINK_TTL_SECS).unwrap(), 1);
        assert!(sidecar.device_secret(&old.id).unwrap().is_none());
        assert!(sidecar.device_secret(&fresh.id).unwrap().is_some());
        assert!(sidecar.device_secret(&asked.id).unwrap().is_some());
        assert!(sidecar.device_secret(&linked.id).unwrap().is_some());
        assert_eq!(pending(&sidecar), 2);
        assert_eq!(
            sidecar
                .purge_expired_links(100 + 2 * LINK_TTL_SECS)
                .unwrap(),
            2,
            "both past their own ten minutes"
        );
        sidecar.add_pending_device("fresh", 1_000).unwrap();

        assert_eq!(sidecar.revoke("fresh").unwrap(), 1);
        assert_eq!(pending(&sidecar), 0);
        assert!(
            sidecar.add_pending_device("", 1).is_err(),
            "names are checked as for any device"
        );
        assert_eq!(pending(&sidecar), 0, "a refused pairing leaves no row");
    }

    #[test]
    fn devices_paired_before_pending_links_existed_stay_linked() {
        let dir = tempfile::tempdir().unwrap();
        let first = Sidecar::open(dir.path()).unwrap();
        let phone = first.add_pending_device("iphone", 10).unwrap();
        // Back to the version 2 layout, which had no pending pairings.
        first
            .conn
            .execute_batch("DROP TABLE pending_links; PRAGMA user_version = 2;")
            .unwrap();
        drop(first);
        let again = Sidecar::open(dir.path()).unwrap();
        assert_eq!(
            again
                .link_state(&phone.id, 10 + LINK_TTL_SECS * 10)
                .unwrap(),
            LinkState::Linked
        );
        assert!(again.devices().unwrap()[0].linked());
        again.add_pending_device("ipad", 20).unwrap();
    }

    #[test]
    fn a_computer_keeps_the_name_its_person_chose_and_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let first = Sidecar::open(dir.path()).unwrap();
        let id = first.mac_id().unwrap();
        assert_eq!(
            first.own_name().unwrap(),
            None,
            "no name until one is chosen"
        );
        assert_eq!(first.set_own_name("  Studio  ").unwrap(), "Studio");
        for bad in [
            "",
            "   ",
            "Stu\ndio",
            &"a".repeat(crate::identity::MAX_NAME_CHARS + 1),
        ] {
            assert!(first.set_own_name(bad).is_err(), "{bad:?}");
        }
        drop(first);
        let again = Sidecar::open(dir.path()).unwrap();
        assert_eq!(again.own_name().unwrap().as_deref(), Some("Studio"));
        assert_eq!(again.mac_id().unwrap(), id, "a name leaves the id alone");
        again.set_own_name("Kitchen").unwrap();
        assert_eq!(again.own_name().unwrap().as_deref(), Some("Kitchen"));
    }

    #[test]
    fn a_name_a_device_chose_is_kept_beside_the_one_it_was_linked_under() {
        let sidecar = Sidecar::in_memory().unwrap();
        let phone = sidecar.add_device("iPhone", 1).unwrap().id;
        let pad = sidecar.add_device("iPad", 2).unwrap().id;
        assert!(sidecar.chosen_names().unwrap().is_empty());
        assert!(sidecar.set_chosen_name(&phone, "Pocket").unwrap());
        assert!(
            !sidecar.set_chosen_name(&phone, "Pocket").unwrap(),
            "unchanged"
        );
        // Two devices may share a name; the linked-under names stay unique.
        assert!(sidecar.set_chosen_name(&pad, "Pocket").unwrap());
        assert!(
            !sidecar.set_chosen_name("nobody", "Ghost").unwrap(),
            "not paired here"
        );
        assert!(sidecar.set_chosen_name(&pad, "Po\ncket").is_err());
        let names = sidecar.chosen_names().unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(names[&phone], "Pocket");
        let listed: Vec<String> = sidecar
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        assert_eq!(listed, ["iPhone", "iPad"]);
        // Other devices see the chosen name, with the kind the device sent.
        sidecar
            .save_presence(&phone, Some("iPhone"), &Presence::default(), 5)
            .unwrap();
        let views = sidecar.linked_presence(&pad).unwrap();
        assert_eq!(
            views
                .iter()
                .map(|view| (view.name.as_str(), view.given, view.kind.as_str()))
                .collect::<Vec<_>>(),
            [("Pocket", false, "iPhone")],
            "the name it chose goes out as its own claim"
        );
        assert_eq!(sidecar.device_kinds().unwrap()[&phone], "iPhone");
        // A removed device's name goes with it; the computer's own stays.
        sidecar.set_own_name("Studio").unwrap();
        sidecar.revoke(&phone).unwrap();
        assert_eq!(
            sidecar
                .chosen_names()
                .unwrap()
                .into_keys()
                .collect::<Vec<_>>(),
            std::slice::from_ref(&pad)
        );
        assert_eq!(sidecar.own_name().unwrap().as_deref(), Some("Studio"));
    }

    #[test]
    fn mac_id_and_switch_persist() {
        let dir = tempfile::tempdir().unwrap();
        let first = Sidecar::open(dir.path()).unwrap();
        let id = first.mac_id().unwrap();
        assert!(first.enabled().unwrap());
        first.set_enabled(false).unwrap();
        drop(first);
        let again = Sidecar::open(dir.path()).unwrap();
        assert_eq!(again.mac_id().unwrap(), id);
        assert!(!again.enabled().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(crate::SIDECAR_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn tombstone_pages_skip_other_origins_and_advance() {
        let sidecar = Sidecar::in_memory().unwrap();
        let forget = |n: i64| Tombstone::ForgetUrl {
            url: format!("https://{n}.example/"),
            at: n,
        };
        assert!(sidecar.add_tombstone("phone", &forget(1)).unwrap());
        assert!(
            !sidecar.add_tombstone("pad", &forget(1)).unwrap(),
            "same tombstone"
        );
        assert!(sidecar.add_tombstone("pad", &forget(2)).unwrap());
        assert!(sidecar
            .add_tombstone("phone", &Tombstone::ClearRange { start: 1, end: 9 })
            .unwrap());
        let for_pad = sidecar.tombstones_after(0, Origins::Except("pad")).unwrap();
        assert_eq!(
            for_pad.tombstones,
            vec![forget(1), Tombstone::ClearRange { start: 1, end: 9 }]
        );
        // An ignored duplicate may still use a sequence number, so the last
        // row's number is read rather than assumed.
        let last: i64 = sidecar
            .conn
            .query_row("SELECT MAX(seq) FROM tombstones", [], |row| row.get(0))
            .unwrap();
        assert_eq!(for_pad.cursor, last);
        assert!(!for_pad.more);
        let for_phone = sidecar
            .tombstones_after(0, Origins::Except("phone"))
            .unwrap();
        assert_eq!(for_phone.tombstones, vec![forget(2)]);
        assert_eq!(for_phone.cursor, last, "cursor passes skipped rows");
        let none = sidecar
            .tombstones_after(last, Origins::Only("phone"))
            .unwrap();
        assert!(none.tombstones.is_empty());
        assert_eq!(none.cursor, last);
        assert!(sidecar.has_tombstone(&forget(2)).unwrap());
        assert!(!sidecar.has_tombstone(&forget(3)).unwrap());
    }

    /// What the other side says it holds, at its bound, is kept: a flood
    /// must not leave this computer with an older word of it.
    #[test]
    fn the_largest_word_of_what_another_holds_is_kept() {
        let sidecar = Sidecar::in_memory().unwrap();
        let link = crate::client::PairingLink::new(
            "my-mac-id".into(),
            "device".into(),
            None,
            vec!["100.64.0.1".parse().unwrap()],
            crate::DEFAULT_PORT,
            &[7u8; 32],
        )
        .unwrap();
        sidecar.keep_link(&link, 1).unwrap();
        let ids = vec!["a".repeat(16); hushall::MAX_HOLDS];
        let writer = hushall::testkit::id("my-air");
        let peer = hushall::Peer {
            holds: Some(hushall::Holds([(writer, ids)].into())),
            ..hushall::Peer::default()
        };
        let text = serde_json::to_string(&peer).unwrap();
        assert!(text.len() > 512 * 1024);
        sidecar.keep_household_peer("my-mac-id", &text).unwrap();
        assert_eq!(sidecar.household_peer("my-mac-id").unwrap(), Some(text));
    }

    #[test]
    fn peers_round_trip() {
        let sidecar = Sidecar::in_memory().unwrap();
        let mut peer = sidecar.peer("mac").unwrap();
        assert_eq!(peer.mac_cursor, 0);
        peer.mac_cursor = 9;
        peer.mac_profile = Some("p".into());
        peer.local_cursor = 4;
        sidecar.save_peer(&peer).unwrap();
        assert_eq!(sidecar.peer("mac").unwrap(), peer);
    }

    #[test]
    fn a_version_4_file_gains_the_household_tables_and_stays_version_4() {
        use hushall::Store;
        let dir = tempfile::tempdir().unwrap();
        let member = {
            let sidecar = Sidecar::open(dir.path()).unwrap();
            sidecar.add_device("iPhone", 1).unwrap();
            let member = sidecar.member_id().unwrap();
            // As a build from before the household left it.
            sidecar
                .conn
                .execute_batch(
                    "DROP TABLE household; DROP TABLE household_members;
                     DROP TABLE household_links;",
                )
                .unwrap();
            member
        };
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let version: i64 = sidecar
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION, "an older build still opens it");
        for table in HOUSEHOLD_TABLES {
            assert_eq!(sidecar.rows(table), 0, "{table}");
        }
        assert_eq!(sidecar.member_id().unwrap(), member, "the id stays");
        assert_eq!(sidecar.devices().unwrap().len(), 1);

        // Records are kept one per key and writer, and read back.
        let root = hushall::testkit::root_of(&hushall::DeviceId::new(member.as_str()).unwrap());
        assert!(sidecar.found_household(&root, "code").unwrap());
        let mut household = hushall::Household::load(&sidecar).unwrap();
        let mut hlc = hushall::Hlc::default();
        let me = hushall::DeviceId::new(member.as_str()).unwrap();
        let key = hushall::Store::trust(&sidecar)
            .unwrap()
            .signer
            .unwrap()
            .public();
        let founding = household
            .write(
                &me,
                &mut hlc,
                4,
                hushall::Key::Device(me.clone(), hushall::DeviceField::Joined),
                serde_json::json!({"kind": "mac"}),
            )
            .unwrap();
        assert_eq!(hushall::DeviceId::of_key(&key), me, "its id is its key");
        sidecar.keep(&[founding]).unwrap();
        for name in ["Studio", "Kitchen"] {
            let record = household
                .write(
                    &me,
                    &mut hlc,
                    5,
                    hushall::Key::Device(me.clone(), hushall::DeviceField::Name),
                    serde_json::json!(name),
                )
                .unwrap();
            sidecar.keep(&[record]).unwrap();
        }
        assert_eq!(sidecar.rows("household"), 2);
        assert_eq!(hushall::Household::load(&sidecar).unwrap(), household);
        // A row a later build wrote that this one cannot read is skipped.
        sidecar
            .conn
            .execute(
                "INSERT INTO household(key, writer, record) VALUES ('x', 'y', 'not json')",
                [],
            )
            .unwrap();
        assert_eq!(sidecar.load().unwrap().len(), 2);

        // Joining again after a removal starts afresh.
        let renewed = sidecar.renew_member_id().unwrap();
        assert_ne!(renewed, member);
        assert_eq!(sidecar.rows("household"), 0);
    }

    #[test]
    fn a_device_is_bound_to_one_member_and_the_binding_goes_with_it() {
        let sidecar = Sidecar::in_memory().unwrap();
        let air = sidecar.add_device("Air", 1).unwrap().id;
        let mini = sidecar.add_device("Mini", 1).unwrap().id;
        assert!(sidecar.bind_member(&air, "air").unwrap());
        assert!(sidecar.bind_member(&air, "air").unwrap(), "again, the same");
        assert!(!sidecar.bind_member(&air, "other").unwrap());
        assert!(!sidecar.bind_member(&mini, "air").unwrap(), "taken");
        assert!(!sidecar.bind_member("nobody", "x").unwrap(), "not linked");
        sidecar.revoke(&air).unwrap();
        assert!(sidecar.household_members().unwrap().is_empty());
        assert!(sidecar.bind_member(&mini, "air").unwrap(), "free again");
    }

    #[test]
    fn a_file_from_before_introductions_gains_their_tables_and_keeps_its_household() {
        let dir = tempfile::tempdir().unwrap();
        let member = {
            let sidecar = Sidecar::open(dir.path()).unwrap();
            let member = sidecar.member_id().unwrap();
            // As the build with the household and no introductions left it.
            sidecar
                .conn
                .execute_batch("DROP TABLE introductions; DROP TABLE pair_secrets;")
                .unwrap();
            member
        };
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let version: i64 = sidecar
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION, "an older build still opens it");
        for table in INTRODUCTION_TABLES {
            assert_eq!(sidecar.rows(table), 0, "{table}");
        }
        assert_eq!(sidecar.member_id().unwrap(), member);

        // One introduction per pair; a second for the same pair is refused.
        assert!(sidecar
            .add_introduction("i1", "air", "phone", &[1; 32], 5)
            .unwrap());
        assert!(!sidecar
            .add_introduction("i2", "air", "phone", &[2; 32], 6)
            .unwrap());
        let made = sidecar.introductions().unwrap();
        assert_eq!(
            (made.len(), made[0].id.as_str(), made[0].secret.as_slice()),
            (1, "i1", &[1u8; 32][..])
        );
        assert!(sidecar.drop_introduction("i1").unwrap());
        assert!(!sidecar.drop_introduction("i1").unwrap());

        // A secret given for a device replaces the one held for it.
        sidecar
            .keep_pair_secret("phone", "i1", &[1; 32], "studio", 5)
            .unwrap();
        sidecar
            .keep_pair_secret("phone", "i2", &[2; 32], "studio", 6)
            .unwrap();
        let held = sidecar.pair_secrets().unwrap();
        assert_eq!(
            (
                held.len(),
                held[0].id.as_str(),
                held[0].secret.as_slice(),
                held[0].created_at
            ),
            (1, "i2", &[2u8; 32][..], 6)
        );
        // Joining again after a removal forgets them all.
        sidecar
            .add_introduction("i3", "air", "phone", &[3; 32], 7)
            .unwrap();
        sidecar.renew_member_id().unwrap();
        assert_eq!(sidecar.rows("introductions"), 0);
        assert_eq!(sidecar.rows("pair_secrets"), 0);
        assert!(sidecar.forget_pair_secret("phone").is_ok_and(|gone| !gone));
    }

    #[test]
    fn a_file_from_before_gets_the_run_tables_and_keeps_its_version() {
        // As the build before runs left it, and the one before results.
        for since in [0, 4] {
            let dir = tempfile::tempdir().unwrap();
            let member = {
                let sidecar = Sidecar::open(dir.path()).unwrap();
                for table in &RUNS_TABLES[since..] {
                    sidecar.run_sql(&format!("DROP TABLE {table}"));
                }
                if since > 0 {
                    sidecar.run_sql("INSERT INTO run_caps VALUES ('my-air', 7)");
                }
                sidecar.member_id().unwrap()
            };
            let sidecar = Sidecar::open(dir.path()).unwrap();
            let version: i64 = sidecar
                .conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .unwrap();
            assert_eq!(version, SCHEMA_VERSION, "an older build still opens it");
            for table in RUNS_TABLES {
                let kept = i64::from(since > 0 && table == "run_caps");
                assert_eq!(sidecar.rows(table), kept, "{table}");
            }
            assert_eq!(sidecar.member_id().unwrap(), member);
        }
    }

    /// A file a build from before ids were keys wrote holds the old
    /// household id. Its household rows go once, as it opens: the records,
    /// the members, the introductions and their secrets, what each joined
    /// computer was known to keep, and the member a kept link named. The
    /// devices linked here, the link itself, a first device whose id is its
    /// key, and this computer's key stay.
    #[test]
    fn a_file_with_the_old_household_id_drops_its_household_rows_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = hushall::testkit::root_of(&hushall::testkit::id("my-mac"));
        let (member, phone) = {
            let sidecar = Sidecar::open(dir.path()).unwrap();
            let phone = sidecar.add_device("iPhone", 1).unwrap();
            let link = crate::client::PairingLink::new(
                "my-mac-id".into(),
                "my-air-id".into(),
                None,
                vec!["100.64.0.1".parse().unwrap()],
                crate::DEFAULT_PORT,
                &[7; 32],
            )
            .unwrap();
            sidecar.keep_link(&link, 1).unwrap();
            sidecar
                .note_link("my-mac-id", Some("old-mac"), "ok", Some(2), 0)
                .unwrap();
            sidecar.set_household_root(&root).unwrap();
            assert!(sidecar.bind_member(&phone.id, "old-phone").unwrap());
            sidecar
                .add_introduction("i1", "old-air", "old-phone", &[1; 32], 5)
                .unwrap();
            sidecar
                .keep_pair_secret("old-pad", "i2", &[2; 32], "old-mac", 5)
                .unwrap();
            sidecar.keep_household_peer("my-mac-id", "{}").unwrap();
            sidecar
                .conn
                .execute_batch(
                    "INSERT INTO meta(key, value) VALUES ('household_id', 'old-air');
                     INSERT INTO household(key, writer, record)
                     VALUES ('device/old-phone/joined', 'old-mac',
                             '{\"key\":\"AAAA\",\"kind\":\"iPhone\",\"admits\":false}');",
                )
                .unwrap();
            (sidecar.member_id().unwrap(), phone)
        };
        let sidecar = Sidecar::open(dir.path()).unwrap();
        for table in [
            "household",
            "household_members",
            "introductions",
            "pair_secrets",
        ] {
            assert_eq!(sidecar.rows(table), 0, "{table}");
        }
        assert!(sidecar.meta(OLD_MEMBER_ID_KEY).unwrap().is_none());
        assert!(sidecar.household_peer("my-mac-id").unwrap().is_none());
        let kept = sidecar.kept_links().unwrap();
        assert_eq!(kept.len(), 1, "the link stays");
        assert_eq!(kept[0].member, None, "its member is learned again");
        assert_eq!(sidecar.household_root().unwrap(), Some(root.clone()));
        assert_eq!(sidecar.member_id().unwrap(), member, "the key stays");
        assert_eq!(
            sidecar.link_state(&phone.id, 1).unwrap(),
            LinkState::Linked,
            "the phone stays linked"
        );
        // Once: rows written after the drop stay when it opens again.
        assert!(sidecar.bind_member(&phone.id, "new-phone").unwrap());
        drop(sidecar);
        let sidecar = Sidecar::open(dir.path()).unwrap();
        assert_eq!(sidecar.rows("household_members"), 1);
    }

    /// Round four, finding 7: one sidecar file has one Start over gate,
    /// however the folder it is opened through is named.
    #[cfg(unix)]
    #[test]
    fn one_file_has_one_gate_however_its_folder_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("again");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let a = Sidecar::open(&real).unwrap();
        let b = Sidecar::open(&link).unwrap();
        let c = Sidecar::open(&real.join(".")).unwrap();
        assert!(Arc::ptr_eq(&a.gate, &b.gate));
        assert!(Arc::ptr_eq(&a.gate, &c.gate));
    }
}

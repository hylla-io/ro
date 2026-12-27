//! What this computer keeps of runs, in `sync.sqlite`: the rows of the
//! attempts others asked it for, what each may spend, and the attempts it
//! asked others for. None of it holds a request's text. The results of both are
//! here too, each for as long as somebody needs it.
//!
//! The rows of taken attempts are hushåll's ([`Ledger`]): every call of the
//! core reads them once and hands over all its changes in one commit, which
//! is the whole transaction. So [`RunLedger`] owns its connection, and nothing
//! can wrap a commit in another transaction. A row that does not read, such as
//! one a later build wrote, is an error: then nothing is taken.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use hushall::remote::{Change, Ledger, Row};
use hushall::run::{Ran, RunId, RunState};
use hushall::{DeviceId, Record};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use zeroize::Zeroizing;

use super::result::ResultText;
use super::RunKey;
use crate::sidecar::{Sidecar, SidecarError};

const UNREADABLE: SidecarError = SidecarError::Invalid("a kept run could not be read");
const UNWRITABLE: SidecarError = SidecarError::Invalid("a run could not be kept");

/// Millionths of a US dollar as the file holds them.
fn stored(amount: u64) -> i64 {
    i64::try_from(amount).unwrap_or(i64::MAX)
}

/// The rows of the attempts others asked this computer for, and what each of
/// them may spend here.
pub(super) struct RunLedger {
    sidecar: Sidecar,
    /// The results of attempts whose end is not on disk yet. Each is written by
    /// the very commit that notes its attempt as done.
    waiting: BTreeMap<RunKey, Zeroizing<String>>,
}

/// The attempt of `row`.
pub(super) fn key_of(row: &Row) -> RunKey {
    RunKey {
        asker: row.asker.clone(),
        run: row.run.clone(),
        attempt: row.attempt,
    }
}

/// The text of the result of `run`, while it is kept in `sidecar`.
pub(super) fn result_of(
    sidecar: &Sidecar,
    run: &RunKey,
) -> Result<Option<ResultText>, SidecarError> {
    let text = sidecar
        .connection()
        .query_row(
            "SELECT text FROM runs_results WHERE asker = ?1 AND run = ?2 AND attempt = ?3",
            params![run.asker.as_str(), run.run.as_str(), run.attempt],
            |row| row.get(0).map(Zeroizing::new),
        )
        .optional()?;
    Ok(text.map(ResultText::new))
}

impl RunLedger {
    /// The ledger of the data folder `dir`, over a connection of its own.
    pub(super) fn open(dir: &Path) -> Result<Self, SidecarError> {
        Ok(Self {
            sidecar: Sidecar::open(dir)?,
            waiting: BTreeMap::new(),
        })
    }

    /// Hands over the result of `run`, whose end as done is noted next.
    pub(super) fn bring(&mut self, run: RunKey, text: Zeroizing<String>) {
        self.waiting.insert(run, text);
    }

    /// Every end that was remembered is on disk now, so each result handed over
    /// is there too, or belongs to an attempt that ended in another way.
    pub(super) fn settled(&mut self) {
        self.waiting.clear();
    }

    /// Deletes every result but those of `owed`.
    pub(super) fn keep_results(&self, owed: &BTreeSet<RunKey>) -> Result<(), SidecarError> {
        let conn = self.sidecar.connection();
        let kept: Vec<(i64, String, String, u32)> = conn
            .prepare("SELECT rowid, asker, run, attempt FROM runs_results")?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (id, asker, run, attempt) in kept {
            let is_owed = owed.iter().any(|key| {
                key.asker.as_str() == asker && key.run.as_str() == run && key.attempt == attempt
            });
            if !is_owed {
                conn.execute("DELETE FROM runs_results WHERE rowid = ?1", [id])?;
            }
        }
        Ok(())
    }

    /// What `asker` may spend here in a day, when this computer's person chose
    /// it.
    pub(super) fn cap(&self, asker: &DeviceId) -> Result<Option<u64>, SidecarError> {
        let cap: Option<i64> = self
            .sidecar
            .connection()
            .query_row(
                "SELECT micro_usd_per_day FROM run_caps WHERE asker = ?1",
                [asker.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        cap.map(|cap| u64::try_from(cap).map_err(|_| UNREADABLE))
            .transpose()
    }

    /// Keeps what `asker` may spend here in a day.
    pub(super) fn set_cap(&self, asker: &DeviceId, micro_usd: u64) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "INSERT INTO run_caps(asker, micro_usd_per_day) VALUES (?1, ?2)
             ON CONFLICT(asker) DO UPDATE SET micro_usd_per_day = excluded.micro_usd_per_day",
            params![asker.as_str(), stored(micro_usd)],
        )?;
        Ok(())
    }
}

impl Ledger for RunLedger {
    type Error = SidecarError;

    fn rows(&self) -> Result<Vec<Row>, SidecarError> {
        let mut statement = self
            .sidecar
            .connection()
            .prepare("SELECT row FROM runs_taken ORDER BY rowid")?;
        let rows: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        rows.iter()
            .map(|row| serde_json::from_str(row).map_err(|_| UNREADABLE))
            .collect()
    }

    fn commit(&mut self, changes: &[Change]) -> Result<(), SidecarError> {
        let conn = self.sidecar.connection();
        if !conn.is_autocommit() {
            return Err(SidecarError::Invalid(
                "a change of the runs was begun inside another one",
            ));
        }
        // An error on the way drops the transaction, which undoes it all.
        let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        for change in changes {
            match change {
                Change::Keep(row) => {
                    let text = serde_json::to_string(row).map_err(|_| UNWRITABLE)?;
                    transaction.execute(
                        "INSERT INTO runs_taken(asker, run, attempt, row) VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(asker, run, attempt) DO UPDATE SET row = excluded.row",
                        params![row.asker.as_str(), row.run.as_str(), row.attempt, text],
                    )?;
                    if row.heard {
                        delete_result(&transaction, row)?;
                    } else if row.state == RunState::Done {
                        if let Some(text) = self.waiting.get(&key_of(row)) {
                            transaction.execute(
                                "INSERT INTO runs_results(asker, run, attempt, text)
                                 VALUES (?1, ?2, ?3, ?4)
                                 ON CONFLICT(asker, run, attempt) DO NOTHING",
                                params![
                                    row.asker.as_str(),
                                    row.run.as_str(),
                                    row.attempt,
                                    text.as_bytes()
                                ],
                            )?;
                        }
                    }
                }
                Change::Forget(row) => {
                    transaction.execute(
                        "DELETE FROM runs_taken WHERE asker = ?1 AND run = ?2 AND attempt = ?3",
                        params![row.asker.as_str(), row.run.as_str(), row.attempt],
                    )?;
                    delete_result(&transaction, row)?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

/// The result of an attempt goes with its row, and as soon as its asker has it:
/// in the commit that says so.
fn delete_result(transaction: &Transaction<'_>, row: &Row) -> Result<(), SidecarError> {
    transaction.execute(
        "DELETE FROM runs_results WHERE asker = ?1 AND run = ?2 AND attempt = ?3",
        params![row.asker.as_str(), row.run.as_str(), row.attempt],
    )?;
    Ok(())
}

/// What became of the result of an attempt this computer asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultState {
    /// Its text is here.
    Here,
    /// The other computer said, signed, that it has it no more.
    Gone,
    /// What came was never what the other computer had signed. That one may still
    /// have it.
    Damaged,
    /// There is none.
    None,
    /// Its person needs it no more, nor the run.
    LetGo,
}

impl ResultState {
    const ALL: [Self; 5] = [
        Self::Here,
        Self::Gone,
        Self::Damaged,
        Self::None,
        Self::LetGo,
    ];

    fn word(self) -> &'static str {
        match self {
            Self::Here => "here",
            Self::Gone => "gone",
            Self::Damaged => "damaged",
            Self::None => "none",
            Self::LetGo => "let_go",
        }
    }
}

/// What this computer noted once an attempt it asked for was over, or its person
/// let it go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Got {
    pub(super) state: ResultState,
    /// The other computer took in that this one knows.
    pub(super) told: bool,
}

/// One attempt this computer asked another for, as kept.
pub(super) struct AskedRow {
    pub(super) run: RunId,
    pub(super) attempt: u32,
    pub(super) runner: DeviceId,
    /// The signed start; None when the attempt was over before one was signed.
    pub(super) start: Option<Record>,
    /// What the other computer last said that counted.
    pub(super) said: Option<Ran>,
    pub(super) over: bool,
    pub(super) stopping: bool,
    /// When it was asked, in Unix milliseconds by this computer's clock.
    pub(super) asked_at: u64,
}

/// The attempts this computer asked others for.
pub(super) struct AskedLedger {
    sidecar: Sidecar,
}

impl AskedLedger {
    pub(super) fn open(dir: &Path) -> Result<Self, SidecarError> {
        Ok(Self {
            sidecar: Sidecar::open(dir)?,
        })
    }

    /// Every attempt kept, each run's in their order.
    pub(super) fn rows(&self) -> Result<Vec<AskedRow>, SidecarError> {
        type Kept = (
            String,
            u32,
            String,
            Option<String>,
            Option<String>,
            bool,
            bool,
            i64,
        );
        let mut statement = self.sidecar.connection().prepare(
            "SELECT run, attempt, runner, start, said, over, stopping, asked_at
             FROM runs_asked ORDER BY run, attempt",
        )?;
        let rows: Vec<Kept> = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(
                |(run, attempt, runner, start, said, over, stopping, asked_at)| {
                    Ok(AskedRow {
                        run: RunId::new(run).ok_or(UNREADABLE)?,
                        attempt,
                        runner: DeviceId::new(runner).map_err(|_| UNREADABLE)?,
                        start: read(start)?,
                        said: read(said)?,
                        over,
                        stopping,
                        asked_at: u64::try_from(asked_at).unwrap_or(0),
                    })
                },
            )
            .collect()
    }

    /// Keeps a new attempt. A number that is there already is an error, and
    /// what is there stays.
    pub(super) fn add(&self, row: &AskedRow) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "INSERT INTO runs_asked(run, attempt, runner, start, said, over, stopping, asked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.run.as_str(),
                row.attempt,
                row.runner.as_str(),
                row.start.as_ref().map(written).transpose()?,
                row.said.as_ref().map(written).transpose()?,
                row.over,
                row.stopping,
                stored(row.asked_at),
            ],
        )?;
        Ok(())
    }

    /// Notes what the other computer said of an attempt. One that is over
    /// stays over.
    pub(super) fn said(&self, run: &RunId, attempt: u32, ran: &Ran) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "UPDATE runs_asked SET said = ?3, over = MAX(over, ?4) WHERE run = ?1 AND attempt = ?2",
            params![run.as_str(), attempt, written(ran)?, ran.state.is_over()],
        )?;
        Ok(())
    }

    /// What became of the result of an attempt, once something did.
    pub(super) fn got(&self, run: &RunId, attempt: u32) -> Result<Option<Got>, SidecarError> {
        let kept: Option<(String, bool)> = self
            .sidecar
            .connection()
            .query_row(
                "SELECT state, told FROM runs_got WHERE run = ?1 AND attempt = ?2",
                params![run.as_str(), attempt],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let read = |(word, told): (String, bool)| {
            let state = ResultState::ALL
                .into_iter()
                .find(|state| state.word() == word)
                .ok_or(UNREADABLE)?;
            Ok(Got { state, told })
        };
        kept.map(read).transpose()
    }

    /// Notes what became of the result of an attempt, with its `text` when that
    /// is here: both at once. What was noted before gives way, but whether the
    /// other computer was told stays.
    pub(super) fn keep_got(
        &self,
        run: &RunId,
        attempt: u32,
        state: ResultState,
        text: Option<&str>,
    ) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "INSERT INTO runs_got(run, attempt, state, text, told) VALUES (?1, ?2, ?3, ?4, 0)
             ON CONFLICT(run, attempt) DO UPDATE SET state = excluded.state, text = excluded.text",
            params![run.as_str(), attempt, state.word(), text.map(str::as_bytes)],
        )?;
        Ok(())
    }

    /// Notes that the other computer took in that this one knows the end.
    pub(super) fn told(&self, run: &RunId, attempt: u32) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "UPDATE runs_got SET told = 1 WHERE run = ?1 AND attempt = ?2",
            params![run.as_str(), attempt],
        )?;
        Ok(())
    }

    /// The text of the result of an attempt, while it is here.
    pub(super) fn text(
        &self,
        run: &RunId,
        attempt: u32,
    ) -> Result<Option<Zeroizing<String>>, SidecarError> {
        let text: Option<Option<Zeroizing<Vec<u8>>>> = self
            .sidecar
            .connection()
            .query_row(
                "SELECT text FROM runs_got WHERE run = ?1 AND attempt = ?2",
                params![run.as_str(), attempt],
                |row| Ok(row.get::<_, Option<Vec<u8>>>(0)?.map(Zeroizing::new)),
            )
            .optional()?;
        text.flatten()
            .map(|bytes| {
                std::str::from_utf8(&bytes)
                    .map(|text| Zeroizing::new(text.to_owned()))
                    .map_err(|_| UNREADABLE)
            })
            .transpose()
    }

    /// Notes that this computer's person stopped a run.
    pub(super) fn stop(&self, run: &RunId) -> Result<(), SidecarError> {
        self.sidecar.connection().execute(
            "UPDATE runs_asked SET stopping = 1 WHERE run = ?1",
            [run.as_str()],
        )?;
        Ok(())
    }

    /// Forgets each run whose last attempt was asked for before `told_before_ms`
    /// and is over by the other computer's word, or before `before_ms`, whatever
    /// was told of it. A run's id is never used again, so none of its numbers is.
    /// Returns the runs that are left.
    pub(super) fn forget_old(
        &self,
        told_before_ms: u64,
        before_ms: u64,
    ) -> Result<BTreeSet<String>, SidecarError> {
        // The results go with their runs, in one transaction.
        let transaction =
            Transaction::new_unchecked(self.sidecar.connection(), TransactionBehavior::Immediate)?;
        transaction.execute(
            "DELETE FROM runs_asked WHERE run IN
                 (SELECT last.run FROM runs_asked last
                  WHERE (last.asked_at < ?2 OR (last.over = 1 AND last.asked_at < ?1))
                      AND last.attempt =
                          (SELECT MAX(attempt) FROM runs_asked WHERE run = last.run))",
            [stored(told_before_ms), stored(before_ms)],
        )?;
        transaction.execute(
            "DELETE FROM runs_got WHERE run NOT IN (SELECT run FROM runs_asked)",
            [],
        )?;
        let left = transaction
            .prepare("SELECT DISTINCT run FROM runs_asked")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        transaction.commit()?;
        Ok(left)
    }
}

fn read<T: serde::de::DeserializeOwned>(text: Option<String>) -> Result<Option<T>, SidecarError> {
    text.map(|text| serde_json::from_str(&text).map_err(|_| UNREADABLE))
        .transpose()
}

fn written<T: serde::Serialize>(value: &T) -> Result<String, SidecarError> {
    serde_json::to_string(value).map_err(|_| UNWRITABLE)
}

#[cfg(test)]
mod tests {
    use hushall::remote::{self, Desk};
    use hushall::run::{RunState, Stop};
    use hushall::testkit::id;

    use super::*;

    fn row(run: &str, state: RunState) -> Row {
        Row {
            asker: id("my-air"),
            run: RunId::new(run).unwrap(),
            attempt: 1,
            body_sha256: Some("ab".into()),
            state,
            seq: 1,
            reserved: 50_000,
            spent: None,
            end_ms: 1_000,
            result_sha256: None,
            at_ms: 1_800_000_000_000,
            cleared: false,
            read_ms: 0,
            heard: false,
        }
    }

    fn keep(run: &str) -> Change {
        Change::Keep(row(run, RunState::Running))
    }

    #[test]
    fn a_commit_makes_all_changes_or_none() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger = RunLedger::open(dir.path()).unwrap();
        ledger.commit(&[keep("r1")]).unwrap();
        ledger.sidecar.run_sql(
            "CREATE TRIGGER full BEFORE INSERT ON runs_taken WHEN NEW.run = 'r3'
             BEGIN SELECT RAISE(ABORT, 'full'); END;",
        );
        let gone = Change::Forget(row("r1", RunState::Running));
        assert!(ledger
            .commit(&[gone.clone(), keep("r2"), keep("r3")])
            .is_err());
        assert_eq!(ledger.rows().unwrap(), [row("r1", RunState::Running)]);
        ledger.sidecar.run_sql("DROP TRIGGER full;");
        let ended = row("r3", RunState::Done);
        let changes = [gone, keep("r2"), keep("r3"), Change::Keep(ended.clone())];
        ledger.commit(&changes).unwrap();
        assert_eq!(
            ledger.rows().unwrap(),
            [row("r2", RunState::Running), ended]
        );
    }

    #[test]
    fn a_commit_inside_another_transaction_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger = RunLedger::open(dir.path()).unwrap();
        for begin in ["BEGIN", "SAVEPOINT whole"] {
            ledger.sidecar.run_sql(begin);
            assert!(ledger.commit(&[keep("r1")]).is_err(), "{begin}");
            ledger.sidecar.run_sql("ROLLBACK");
            assert!(ledger.rows().unwrap().is_empty(), "{begin}");
        }
        ledger.commit(&[keep("r1")]).unwrap();
    }

    #[test]
    fn rows_are_there_after_the_file_opens_again() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut ledger = RunLedger::open(dir.path()).unwrap();
            ledger.commit(&[keep("r1")]).unwrap();
            assert_eq!(ledger.cap(&id("my-air")).unwrap(), None);
            ledger.set_cap(&id("my-air"), 7).unwrap();
        }
        let mut ledger = RunLedger::open(dir.path()).unwrap();
        assert_eq!(ledger.rows().unwrap(), [row("r1", RunState::Running)]);
        assert_eq!(ledger.cap(&id("my-air")).unwrap(), Some(7));
        remote::restarted(&mut ledger).unwrap();
        let rows = RunLedger::open(dir.path()).unwrap().rows().unwrap();
        assert_eq!(rows[0].state, RunState::Stopped(Stop::Restarted));
    }

    #[test]
    fn a_number_is_kept_once_and_old_runs_go_when_their_last_attempt_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AskedLedger::open(dir.path()).unwrap();
        let row = |run: &str, attempt, over, asked_at| AskedRow {
            run: RunId::new(run).unwrap(),
            attempt,
            runner: id("my-mac"),
            start: None,
            said: None,
            over,
            stopping: false,
            asked_at,
        };
        for row in [
            // Nobody ever said that the first attempt is over.
            row("old", 1, false, 10),
            row("old", 2, true, 20),
            row("open", 1, true, 10),
            row("open", 2, false, 20),
            row("new", 1, true, 200),
            // Nobody ever will say how these ended.
            row("lost", 1, false, 4),
            row("late", 1, false, 4),
            row("late", 2, false, 5),
        ] {
            ledger.add(&row).unwrap();
        }
        assert!(ledger.add(&row("new", 1, false, 300)).is_err());
        let names = ledger.forget_old(100, 5).unwrap();
        assert!(names.iter().eq(["late", "new", "open"]), "{names:?}");
        let left: Vec<(String, u32, bool)> = ledger
            .rows()
            .unwrap()
            .into_iter()
            .map(|row| (row.run.to_string(), row.attempt, row.over))
            .collect();
        let kept = |run: &str, attempt, over| (run.to_owned(), attempt, over);
        assert_eq!(
            left,
            [
                kept("late", 1, false),
                kept("late", 2, false),
                kept("new", 1, true),
                kept("open", 1, true),
                kept("open", 2, false)
            ]
        );
    }

    #[test]
    fn an_unreadable_row_lets_nothing_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger = RunLedger::open(dir.path()).unwrap();
        ledger.commit(&[keep("r1")]).unwrap();
        // A word of a later build.
        ledger
            .sidecar
            .run_sql("UPDATE runs_taken SET row = replace(row, 'running', 'dreaming')");
        assert!(ledger.rows().is_err());
        assert!(remote::settle(&mut ledger, &mut Desk::default()).is_err());
        assert!(remote::restarted(&mut ledger).is_err());
    }
}

//! The works the application made here for attempts others asked for. Each goes
//! when its attempt is over; the ids are kept so that one a crash left goes too.
//! This is the only place that says a work came from another computer.

use rusqlite::params;

use crate::sidecar::{Sidecar, SidecarError};

/// A work made for one attempt, by its id and its profile's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScratchWork {
    pub work: String,
    pub profile: String,
}

/// Notes `scratch`, before the work is made.
pub fn note(sidecar: &Sidecar, scratch: &ScratchWork) -> Result<(), SidecarError> {
    sidecar.connection().execute(
        "INSERT INTO runs_scratch(work, profile) VALUES (?1, ?2)",
        params![scratch.work, scratch.profile],
    )?;
    Ok(())
}

/// Every work noted and not forgotten.
pub fn left(sidecar: &Sidecar) -> Result<Vec<ScratchWork>, SidecarError> {
    let mut statement = sidecar
        .connection()
        .prepare("SELECT work, profile FROM runs_scratch ORDER BY rowid")?;
    let rows = statement.query_map([], |row| {
        Ok(ScratchWork {
            work: row.get(0)?,
            profile: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forgets the work `work`, once it is gone.
pub fn forget(sidecar: &Sidecar, work: &str) -> Result<(), SidecarError> {
    sidecar
        .connection()
        .execute("DELETE FROM runs_scratch WHERE work = ?1", [work])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noted_work_is_there_until_it_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let of = |work: &str| ScratchWork {
            work: work.into(),
            profile: "p".into(),
        };
        {
            let sidecar = Sidecar::open(dir.path()).unwrap();
            assert_eq!(left(&sidecar).unwrap(), []);
            note(&sidecar, &of("a")).unwrap();
            note(&sidecar, &of("b")).unwrap();
            assert!(note(&sidecar, &of("a")).is_err(), "an id is new");
        }
        // As after a restart.
        let sidecar = Sidecar::open(dir.path()).unwrap();
        assert_eq!(left(&sidecar).unwrap(), [of("a"), of("b")]);
        forget(&sidecar, "a").unwrap();
        forget(&sidecar, "a").unwrap();
        assert_eq!(left(&sidecar).unwrap(), [of("b")]);
    }
}

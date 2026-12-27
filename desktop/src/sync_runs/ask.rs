//! Asking another of the owner's computers for agent work. Every call here waits
//! for the disk or for the other computer, so a command calls it off its thread.

use std::path::Path;
use std::sync::OnceLock;

use ro_sync::household::hushall::remote::{MAX_RUN_MICRO_USD, RUN_END};
use ro_sync::household::hushall::run::{Limits, RunId};
use ro_sync::household::runs::{AskError, Asks, NewWork, RunView};
use ro_sync::household::{self, Me};
use ro_sync::sidecar::Sidecar;
use ro_sync::Zeroizing;

/// The kind of work this build asks for and does: searches and public pages.
pub(crate) const RUN_KIND: &str = "work.public-1";
/// The longest request a work can hold (`the_ask_limit_is_the_works_text_limit`).
pub(crate) const MAX_TEXT_BYTES: usize = 8192;
/// Whether work with files may go to another computer. Files are not sent.
const SEND_WITH_FILES: bool = false;

/// The work this program asked others for, once it is open.
static ASKS: OnceLock<Asks> = OnceLock::new();

/// What a person asks for in a room, for its other computer to do.
pub(crate) struct AskHere {
    pub(crate) space: String,
    pub(crate) text: Zeroizing<String>,
    /// How many files, folders or notes go with it.
    pub(crate) files: usize,
}

/// Why nothing was asked.
#[derive(Debug)]
pub(crate) enum NotAsked {
    /// It has files. They stay on this computer, so the work does too.
    HasFiles,
    /// It is longer than a work can hold.
    TooLong,
    Ask(AskError),
}

impl From<AskError> for NotAsked {
    fn from(error: AskError) -> Self {
        Self::Ask(error)
    }
}

/// Opens what this computer asked others for, over `data_dir`.
pub(crate) fn open(data_dir: &Path) {
    match Asks::open(data_dir, super::clock()) {
        Ok(asks) => drop(ASKS.set(asks)),
        Err(_) => eprintln!("sync: the work asked of other computers could not be opened"),
    }
}

fn asks() -> Result<&'static Asks, NotAsked> {
    ASKS.get().ok_or(NotAsked::Ask(AskError::Unknown))
}

/// What can be told before anything is read or sent.
fn check(ask: &AskHere) -> Result<(), NotAsked> {
    if ask.files > 0 && !SEND_WITH_FILES {
        return Err(NotAsked::HasFiles);
    }
    if ask.text.len() > MAX_TEXT_BYTES {
        return Err(NotAsked::TooLong);
    }
    Ok(())
}

/// Asks the group's first computer for `ask`, over `asks`.
pub(super) fn ask_by(
    asks: &Asks,
    sidecar: &Sidecar,
    me: &Me,
    ask: AskHere,
) -> Result<RunId, NotAsked> {
    check(&ask)?;
    let on = household::read(sidecar)
        .map_err(AskError::from)?
        .first()
        .cloned()
        .ok_or(AskError::NotFirst)?;
    let work = NewWork {
        space: ask.space,
        on,
        kind: RUN_KIND.into(),
        text: ask.text,
        limits: Limits {
            micro_usd: MAX_RUN_MICRO_USD,
            end_ms: u64::try_from(RUN_END.as_millis()).unwrap_or(u64::MAX),
        },
    };
    Ok(asks.ask(me, work)?)
}

/// Asks the group's first computer for `ask`.
pub(crate) fn ask(ask: AskHere) -> Result<RunId, NotAsked> {
    // Before anything is opened or sent.
    check(&ask)?;
    let sidecar = crate::sync_settings::sidecar().ok_or(AskError::Unknown)?;
    ask_by(asks()?, &sidecar, &crate::sync_household::me(&sidecar), ask)
}

/// Asks how `run` goes.
pub(crate) fn poll(run: &RunId) -> Result<RunView, NotAsked> {
    Ok(asks()?.poll(run)?)
}

/// Stops `run`.
pub(crate) fn stop(run: &RunId) -> Result<(), NotAsked> {
    Ok(asks()?.stop(run)?)
}

/// Asks for `run` once more, when its last attempt is surely over.
pub(crate) fn again(run: &RunId) -> Result<(), NotAsked> {
    let sidecar = crate::sync_settings::sidecar().ok_or(AskError::Unknown)?;
    Ok(asks()?.again(&crate::sync_household::me(&sidecar), run)?)
}

/// Every run this computer asked for.
pub(crate) fn list() -> Vec<RunView> {
    ASKS.get().map(Asks::states).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(text: String, files: usize) -> AskHere {
        AskHere {
            space: "work".into(),
            text: Zeroizing::new(text),
            files,
        }
    }

    /// Each refusal comes before the household is read: this data folder is in
    /// no group, which would be another word.
    fn refused(ask: AskHere) -> NotAsked {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let asks = Asks::open(dir.path(), super::super::clock()).unwrap();
        let me = Me {
            name: "my-air".into(),
            kind: "mac".into(),
            listen: None,
        };
        let refused = ask_by(&asks, &sidecar, &me, ask).unwrap_err();
        assert!(asks.states().is_empty());
        refused
    }

    #[test]
    fn a_request_with_files_is_not_sent() {
        assert!(matches!(
            refused(here("plan".into(), 1)),
            NotAsked::HasFiles
        ));
        assert!(matches!(
            ask(here("plan".into(), 1)),
            Err(NotAsked::HasFiles)
        ));
    }

    #[test]
    fn a_request_too_long_for_work_is_not_sent() {
        let long = "é".repeat(MAX_TEXT_BYTES / 2) + "a";
        assert!(matches!(refused(here(long, 0)), NotAsked::TooLong));
        let fits = "é".repeat(MAX_TEXT_BYTES / 2);
        assert!(matches!(refused(here(fits, 0)), NotAsked::Ask(_)));
    }

    #[test]
    fn with_nothing_open_every_call_says_so() {
        let run = RunId::new("r1").unwrap();
        for said in [
            ask(here("plan".into(), 0)).err(),
            poll(&run).err(),
            stop(&run).err(),
            again(&run).err(),
        ] {
            assert!(matches!(said, Some(NotAsked::Ask(AskError::Unknown))));
        }
        assert!(list().is_empty());
    }

    #[test]
    fn the_ask_limit_is_the_works_text_limit() {
        assert_eq!(MAX_TEXT_BYTES, ro_core::work::MAX_WORK_TEXT_BYTES);
        const { assert!(MAX_TEXT_BYTES <= ro_sync::household::hushall::remote::MAX_BODY_BYTES) };
    }
}

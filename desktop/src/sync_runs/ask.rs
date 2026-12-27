//! Asking another of the owner's computers for agent work: all a screen needs.
//! Every call here waits for the disk or for the other computer, so a command
//! calls it off its thread. What happens after that is [`follow`]'s: a screen
//! reads it with [`list`], and asks no computer for it.

use ro_sync::household::hushall::remote::{MAX_RUN_MICRO_USD, RUN_END};
use ro_sync::household::hushall::run::{Limits, RunId};
use ro_sync::household::runs::{AskError, Asks, FoundText, NewWork};
use ro_sync::household::{self, Me};
use ro_sync::sidecar::Sidecar;
use ro_sync::Zeroizing;

use super::follow;
use super::why::{now_of, Now};

/// The kind of work this build asks for and does: searches and public pages.
pub(crate) const RUN_KIND: &str = "work.public-2";
/// The longest request a work can hold (`the_ask_limit_is_the_works_text_limit`).
pub(crate) const MAX_TEXT_BYTES: usize = 8192;
/// Whether work with files may go to another computer. Files are not sent.
const SEND_WITH_FILES: bool = false;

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
    /// Sync is off here.
    SyncOff,
    /// The window in front has no such room.
    NoRoom,
    /// What this computer asked others for is not open, or not yet.
    NotOpen,
    Ask(AskError),
}

impl From<AskError> for NotAsked {
    fn from(error: AskError) -> Self {
        Self::Ask(error)
    }
}

fn asks() -> Result<&'static Asks, NotAsked> {
    follow::asks().ok_or(NotAsked::NotOpen)
}

fn sidecar() -> Result<Sidecar, NotAsked> {
    crate::sync_settings::sidecar().ok_or(NotAsked::NotOpen)
}

/// Whether `sidecar`'s computer syncs at all.
fn check_sync(sidecar: &Sidecar) -> Result<(), NotAsked> {
    match sidecar.enabled().map_err(AskError::from)? {
        true => Ok(()),
        false => Err(NotAsked::SyncOff),
    }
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

/// Asks the group's first computer for `ask`, over `asks`. `has_room` says
/// whether a room is there. All that can be told here is, before anything is
/// sent: the rest of it by [`Asks::ask`], from this computer's own copy.
pub(super) fn ask_by(
    asks: &Asks,
    sidecar: &Sidecar,
    me: &Me,
    ask: AskHere,
    has_room: impl FnOnce(&str) -> bool,
) -> Result<RunId, NotAsked> {
    check(&ask)?;
    check_sync(sidecar)?;
    if !has_room(&ask.space) {
        return Err(NotAsked::NoRoom);
    }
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
    let sidecar = sidecar()?;
    let me = crate::sync_household::me(&sidecar);
    let run = ask_by(asks()?, &sidecar, &me, ask, crate::spaces::has)?;
    follow::at_once(&run);
    Ok(run)
}

/// Stops `run`. The other computer hears it at once, or as soon as it can.
pub(crate) fn stop(run: &RunId) -> Result<(), NotAsked> {
    let stopped = asks()?.stop(run);
    // It counts also when the disk did not keep it.
    follow::at_once(run);
    Ok(stopped?)
}

/// Asks for `run` once more, when its last attempt is surely over. Nothing else
/// begins another one. When the other computer now says that the last one was done,
/// none begins and its result comes: [`list`] tells which it is.
pub(crate) fn again(run: &RunId) -> Result<(), NotAsked> {
    let sidecar = sidecar()?;
    let me = crate::sync_household::me(&sidecar);
    again_by(asks()?, &sidecar, &me, run, crate::spaces::has)?;
    follow::at_once(run);
    Ok(())
}

/// [`again`] over `asks`. The run's room must still be there (`has_room`): it may
/// be deleted since, or the window in front may be another one, or private.
pub(super) fn again_by(
    asks: &Asks,
    sidecar: &Sidecar,
    me: &Me,
    run: &RunId,
    has_room: impl FnOnce(&str) -> bool,
) -> Result<(), NotAsked> {
    check_sync(sidecar)?;
    if !space_of(asks, run)?.is_some_and(|space| has_room(&space)) {
        return Err(NotAsked::NoRoom);
    }
    Ok(asks.again(me, run)?)
}

/// The room `run` was asked for in, while that is known.
fn space_of(asks: &Asks, run: &RunId) -> Result<Option<String>, NotAsked> {
    let mut states = asks.states().into_iter();
    let view = states.find(|view| view.run == *run);
    Ok(view.ok_or(AskError::Unknown)?.space)
}

/// Whether the work of room `space` could be sent to the first computer now, as
/// far as this one can tell without asking it. Nothing is sent.
pub(crate) fn look(sidecar: &Sidecar, space: &str) -> Result<(), NotAsked> {
    check_sync(sidecar)?;
    if !crate::spaces::has(space) {
        return Err(NotAsked::NoRoom);
    }
    asks()?.look(space)?;
    Ok(())
}

/// What the other computer found for `run`, once it is here. It is text to show
/// and nothing else: no link in it opens by itself, and nothing in it is a
/// command. Only a window that has the run's room reads it: another profile's
/// window, or a private one, does not.
pub(crate) fn result(run: &RunId) -> Result<Option<FoundText>, NotAsked> {
    result_by(asks()?, run, crate::spaces::has)
}

pub(super) fn result_by(
    asks: &Asks,
    run: &RunId,
    has_room: impl FnOnce(&str) -> bool,
) -> Result<Option<FoundText>, NotAsked> {
    if !space_of(asks, run)?.is_some_and(|space| has_room(&space)) {
        return Err(NotAsked::NoRoom);
    }
    Ok(asks.result(run)?)
}

/// Goes after the result of `run` once more, which came damaged.
pub(crate) fn fetch_again(run: &RunId) -> Result<(), NotAsked> {
    asks()?.fetch_again(run)?;
    follow::at_once(run);
    Ok(())
}

/// Deletes the text of `run` and what was found for it: its person needs neither
/// any more. Also of a run whose end nobody told, once it can go on no more.
pub(crate) fn let_go(run: &RunId) -> Result<(), NotAsked> {
    Ok(asks()?.let_go(run)?)
}

/// Where every run is that this computer asked for.
pub(crate) fn list() -> Vec<Now> {
    let states = follow::asks().map(Asks::states).unwrap_or_default();
    states.iter().map(now_of).collect()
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
        let refused = ask_by(&asks, &sidecar, &me, ask, |room| room == "work").unwrap_err();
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
            stop(&run).err(),
            again(&run).err(),
            result(&run).err(),
            fetch_again(&run).err(),
            let_go(&run).err(),
        ] {
            assert!(matches!(said, Some(NotAsked::NotOpen)), "{said:?}");
        }
        assert!(list().is_empty());
    }

    #[test]
    fn the_ask_limit_is_the_works_text_limit() {
        assert_eq!(MAX_TEXT_BYTES, ro_core::work::MAX_WORK_TEXT_BYTES);
        const { assert!(MAX_TEXT_BYTES <= ro_sync::household::hushall::remote::MAX_BODY_BYTES) };
    }
}

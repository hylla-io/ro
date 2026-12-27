//! What a screen reads of the work this computer asked the first computer for, and
//! what it may do about it. Every command waits for the disk or for the other
//! computer off the caller's thread. An answer of None says that nobody knows how
//! it went: the list tells. No answer here has the text of a request, and only
//! [`RunResult`] has a result: as inert text, never as markup.
//!
//! A private window has no rooms, so it asks for nothing and reads nothing. A run
//! of a room that the window in front does not have is listed without its room's
//! name, and its result is not read there.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

use ro_sync::household::agent_work::{Overview, RUNS};
use ro_sync::household::hushall::remote::{RunRefused, DAY_MS, KEEP_MS};
use ro_sync::household::hushall::run::{RunId, Stop};
use ro_sync::household::hushall::Live;
use ro_sync::household::runs::{AskError, FoundText};
use ro_sync::household::{key_sets, Reach};
use ro_sync::Zeroizing;

use super::ask::{self, AskHere, NotAsked};
use super::why::{Again, Before, Failed, Later, Now, Phase, Why};
use crate::sync_agent_work::{computers_of, AgentComputer};
use crate::sync_household::ShownName;
use crate::{authorize, CallerPolicy};

/// Why something did not go, or how it ended: one word for each sentence a person
/// reads.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunWord {
    // Nothing was sent.
    HasFiles,
    TooLong,
    SyncOff,
    NoRoom,
    RoomKeys,
    KeysEnded,
    NotFirst,
    NotLinked,
    NotChosen,
    Unreachable,
    Removed,
    NotSynced,
    TheirSyncOff,
    Clock,
    Outdated,
    NoToken,
    StillAsked,
    NotOpen,
    NotSaved,
    // The other computer did not start it.
    RefusedNotAllowed,
    RefusedNotSent,
    RefusedKeysEnded,
    RefusedKeysNotHere,
    RefusedCapReached,
    RefusedBusy,
    RefusedOff,
    RefusedNoModel,
    RefusedProxy,
    RefusedNoClock,
    RefusedTooLarge,
    RefusedStale,
    RefusedBadRequest,
    // It ran, and was stopped.
    StoppedCancelled,
    StoppedSlept,
    StoppedAlone,
    StoppedOutOfTime,
    StoppedSpent,
    StoppedNotAllowed,
    StoppedNotSent,
    StoppedRestarted,
    StoppedOff,
    StoppedKeysEnded,
    // It failed.
    FailedModel,
    FailedNotFinished,
    FailedCouldNotRun,
    FailedKindUnknown,
    FailedTooLong,
    FailedNotReady,
    FailedInternal,
    FailedResultTooLong,
    FailedOther,
    // Told only later.
    /// Its time is over, and nobody said how it ended.
    NoWord,
    /// "Again" began nothing: the other computer was silent, or said that the
    /// last attempt still runs. Which of the two is not known.
    AgainNoWord,
    MayStillRun,
    /// The other computer knows nothing of it any more.
    NotKnown,
    /// This computer has no such run in its list any more.
    NotListed,
    TextGone,
    WasStopped,
    ResultGone,
    ResultDamaged,
}

/// A [`RunWord`], with what its sentence needs.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct RunReason {
    pub(crate) word: RunWord,
    /// How long the last attempt may still run at most, in milliseconds.
    #[specta(type = Option<f64>)]
    pub(crate) left_ms: Option<u64>,
    /// The run that asked for the same already.
    pub(crate) run: Option<String>,
    /// A wrong clock on one of the two computers may be all there is to it.
    pub(crate) clock: bool,
}

impl RunReason {
    fn of(why: &Why) -> Self {
        let mut left_ms = None;
        let mut run = None;
        let word = match why {
            Why::Before(before) => match before {
                Before::HasFiles => RunWord::HasFiles,
                Before::TooLong => RunWord::TooLong,
                Before::SyncOff => RunWord::SyncOff,
                Before::NoRoom => RunWord::NoRoom,
                Before::RoomKeys => RunWord::RoomKeys,
                Before::KeysEnded => RunWord::KeysEnded,
                Before::NotFirst => RunWord::NotFirst,
                Before::NotLinked => RunWord::NotLinked,
                Before::NotChosen => RunWord::NotChosen,
                Before::NotReached(reach) => match reach {
                    Reach::Unreachable => RunWord::Unreachable,
                    Reach::Removed => RunWord::Removed,
                    // The first is never a reason.
                    Reach::Ok | Reach::NotSynced => RunWord::NotSynced,
                    Reach::SyncOff => RunWord::TheirSyncOff,
                    Reach::Clock => RunWord::Clock,
                    Reach::Outdated => RunWord::Outdated,
                },
                Before::NoToken => RunWord::NoToken,
                Before::StillAsked(of) => {
                    run = Some(of.as_str().to_owned());
                    RunWord::StillAsked
                }
                Before::NotOpen => RunWord::NotOpen,
                Before::NotKept => RunWord::NotSaved,
            },
            Why::Refused(why) => match why {
                RunRefused::NotAllowed => RunWord::RefusedNotAllowed,
                RunRefused::NotSent => RunWord::RefusedNotSent,
                RunRefused::KeysEnded => RunWord::RefusedKeysEnded,
                RunRefused::KeysNotHere => RunWord::RefusedKeysNotHere,
                RunRefused::CapReached => RunWord::RefusedCapReached,
                RunRefused::Busy => RunWord::RefusedBusy,
                RunRefused::Off => RunWord::RefusedOff,
                RunRefused::NoModel => RunWord::RefusedNoModel,
                RunRefused::Proxy => RunWord::RefusedProxy,
                RunRefused::NoClock => RunWord::RefusedNoClock,
                RunRefused::TooLarge => RunWord::RefusedTooLarge,
                RunRefused::Stale => RunWord::RefusedStale,
                RunRefused::BadRequest => RunWord::RefusedBadRequest,
            },
            Why::Stopped(stop) => match stop {
                Stop::Cancelled => RunWord::StoppedCancelled,
                Stop::Slept => RunWord::StoppedSlept,
                Stop::Alone => RunWord::StoppedAlone,
                Stop::OutOfTime => RunWord::StoppedOutOfTime,
                Stop::Spent => RunWord::StoppedSpent,
                Stop::NotAllowed => RunWord::StoppedNotAllowed,
                Stop::NotSent => RunWord::StoppedNotSent,
                Stop::Restarted => RunWord::StoppedRestarted,
                Stop::Off => RunWord::StoppedOff,
                Stop::KeysEnded => RunWord::StoppedKeysEnded,
            },
            Why::Failed(failed) => match failed {
                Failed::Model => RunWord::FailedModel,
                Failed::NotFinished => RunWord::FailedNotFinished,
                Failed::CouldNotRun => RunWord::FailedCouldNotRun,
                Failed::KindUnknown => RunWord::FailedKindUnknown,
                Failed::TooLong => RunWord::FailedTooLong,
                Failed::NotReady => RunWord::FailedNotReady,
                Failed::Internal => RunWord::FailedInternal,
                Failed::ResultTooLong => RunWord::FailedResultTooLong,
                Failed::Other => RunWord::FailedOther,
            },
            Why::Later(later) => match later {
                Later::NoWord => RunWord::NoWord,
                Later::MayStillRun(left) => {
                    left_ms = Some(millis(*left));
                    RunWord::MayStillRun
                }
                Later::NotKnown => RunWord::NotKnown,
                Later::TextGone => RunWord::TextGone,
                Later::Stopped => RunWord::WasStopped,
                Later::ResultGone => RunWord::ResultGone,
                Later::ResultDamaged => RunWord::ResultDamaged,
            },
        };
        Self {
            word,
            left_ms,
            run,
            clock: why.may_be_a_clock(),
        }
    }

    /// Why a call of this computer's person did not go. Two words mean another
    /// thing here than in the list.
    fn of_call(error: &NotAsked) -> Self {
        let why = Why::from(error);
        let reason = Self::of(&why);
        let word = match why {
            Why::Later(Later::NoWord) => RunWord::AgainNoWord,
            Why::Later(Later::NotKnown) => RunWord::NotListed,
            _ => reason.word,
        };
        Self { word, ..reason }
    }
}

fn millis(length: Duration) -> u64 {
    u64::try_from(length.as_millis()).unwrap_or(u64::MAX)
}

/// Where a run stands.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunPhase {
    NoWordYet,
    Working,
    Stopping,
    Fetching,
    Found,
    /// [`AgentRun::reason`] says how.
    Ended,
}

/// Whether the same may be asked for once more, as the same run.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RunAgain {
    Now,
    /// Not before this many milliseconds: the last attempt may still run.
    After {
        #[specta(type = f64)]
        ms: u64,
    },
    /// The request is to be written anew.
    Never {
        word: RunWord,
    },
}

/// What a run cost, in millionths of a US dollar.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RunCost {
    Unknown,
    /// Nothing may be spent yet: this is the most it was given.
    SetAside {
        #[specta(type = f64)]
        micro_usd: u64,
    },
    /// As the computer that ran it counted.
    Counted {
        #[specta(type = f64)]
        micro_usd: u64,
    },
    /// Nobody knows, so all that was set aside counts. Only the computer that ran
    /// it can tell that from a cost.
    All {
        #[specta(type = f64)]
        micro_usd: u64,
    },
}

/// How a piece of work for another computer stands on the one that does it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunHereState {
    Running,
    Done,
    Failed,
    Stopped,
    Refused,
}

/// A piece of work this computer asked for. Times are in Unix milliseconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct AgentRun {
    pub(crate) run: String,
    /// The computer that does it.
    pub(crate) name: Option<ShownName>,
    /// The name of its room; None when the window in front has no such room.
    pub(crate) room: Option<String>,
    /// How often it was asked for.
    pub(crate) attempt: u32,
    pub(crate) phase: RunPhase,
    /// How it ended, with [`RunPhase::Ended`] alone.
    pub(crate) reason: Option<RunReason>,
    pub(crate) again: RunAgain,
    pub(crate) can_stop: bool,
    pub(crate) may_let_go: bool,
    pub(crate) cost: RunCost,
    #[specta(type = f64)]
    pub(crate) asked_at: u64,
    /// When it goes from this computer, with its result; None while it is not over.
    #[specta(type = Option<f64>)]
    pub(crate) goes_at: Option<u64>,
    /// Until when the other computer keeps the result this one still wants.
    #[specta(type = Option<f64>)]
    pub(crate) there_until: Option<u64>,
}

/// What this computer thinks may keep the work from starting. It never blocks: the
/// other computer decides, and what is known here may be old.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunDoubt {
    Away,
    NotAllowed,
    NotTaking,
}

/// Where the work of a room could go from here.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct RunTarget {
    /// The group's first computer; None when there is none but this one.
    pub(crate) first: Option<AgentComputer>,
    /// This computer's own choice sends the room's work there.
    pub(crate) chosen: bool,
    /// Why a request would not be sent now.
    pub(crate) blocked: Option<RunReason>,
    pub(crate) doubt: Option<RunDoubt>,
}

/// What came of a request.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct RunAsked {
    /// The run that asks for it, when it was sent.
    pub(crate) run: Option<String>,
    pub(crate) problem: Option<RunReason>,
    pub(crate) runs: Vec<AgentRun>,
}

/// What came of a change to a run. Without a problem it is not said that anything
/// began: [`RunChanged::runs`] tells.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct RunChanged {
    pub(crate) problem: Option<RunReason>,
    pub(crate) runs: Vec<AgentRun>,
}

/// What the other computer found, as inert text. It has no `Debug`, so that no log
/// can show it.
#[derive(Deserialize, Serialize, specta::Type)]
pub(crate) struct RunResult {
    /// None when there is none here.
    pub(crate) text: Option<String>,
    pub(crate) problem: Option<RunReason>,
}

/// One run as the screen shows it; None for one its person let go. `name` is what
/// its computer is called here, `room` the name of its room.
fn run_of(now: &Now, name: Option<ShownName>, room: Option<String>) -> Option<AgentRun> {
    let (phase, reason) = match &now.phase {
        Phase::LetGo => return None,
        Phase::NoWordYet => (RunPhase::NoWordYet, None),
        Phase::Working => (RunPhase::Working, None),
        Phase::Stopping => (RunPhase::Stopping, None),
        Phase::Fetching => (RunPhase::Fetching, None),
        Phase::Found => (RunPhase::Found, None),
        Phase::Ended(why) => (RunPhase::Ended, Some(why)),
    };
    let never_began = matches!(reason, Some(Why::Before(_)));
    let cost = match (now.counts_micro_usd, reason) {
        _ if never_began => RunCost::Counted { micro_usd: 0 },
        // The word says that nobody knows.
        (None, _) | (_, Some(Why::Later(Later::NotKnown | Later::NoWord))) => RunCost::Unknown,
        (Some(micro_usd), _) if now.over => RunCost::Counted { micro_usd },
        (Some(micro_usd), _) => RunCost::SetAside { micro_usd },
    };
    let wanted =
        phase == RunPhase::Fetching || matches!(reason, Some(Why::Later(Later::ResultDamaged)));
    Some(AgentRun {
        run: now.run.as_str().to_owned(),
        name,
        room,
        attempt: now.attempt,
        phase,
        reason: reason.map(RunReason::of),
        again: match &now.again {
            Again::Now => RunAgain::Now,
            Again::After(left) => RunAgain::After { ms: millis(*left) },
            Again::Never(why) => RunAgain::Never {
                word: RunReason::of(why).word,
            },
        },
        can_stop: matches!(phase, RunPhase::NoWordYet | RunPhase::Working),
        may_let_go: now.may_let_go,
        cost,
        asked_at: now.asked_at,
        goes_at: now.over.then(|| now.asked_at.saturating_add(KEEP_MS)),
        there_until: wanted.then(|| now.asked_at.saturating_add(DAY_MS)),
    })
}

/// The runs in `all`, the newest first; none in a private window.
fn runs_of(
    private: bool,
    all: Vec<Now>,
    name: impl Fn(&Now) -> Option<ShownName>,
    room: impl Fn(&str) -> Option<String>,
) -> Vec<AgentRun> {
    if private {
        return Vec::new();
    }
    let mut runs: Vec<AgentRun> = all
        .iter()
        .filter_map(|now| run_of(now, name(now), now.space.as_deref().and_then(&room)))
        .collect();
    runs.sort_by(|a, b| (b.asked_at, &b.run).cmp(&(a.asked_at, &a.run)));
    runs
}

fn runs_now() -> Vec<AgentRun> {
    let all = ask::list();
    if all.is_empty() {
        return Vec::new();
    }
    // Without its name a computer is still listed.
    let known = crate::sync_settings::sidecar().and_then(|sidecar| {
        let household = ro_sync::household::read(&sidecar).ok()?;
        Some((household, sidecar.member_id().ok()?))
    });
    runs_of(
        crate::spaces::is_private(),
        all,
        |now| {
            let (household, own) = known.as_ref()?;
            crate::sync_household::shown_name(household, own, now.runner.as_str())
        },
        crate::spaces::name_of,
    )
}

/// The computer the room's work could go to by `overview`. `looked` says whether a
/// request would be sent now.
fn target_of(overview: &Overview, space: &str, looked: Result<(), NotAsked>) -> RunTarget {
    let household = &overview.household;
    let first = household.first().filter(|first| **first != overview.own);
    let shown = first.and_then(|first| {
        let mut computers = computers_of(overview).into_iter();
        Some((first, computers.find(|each| each.id == first.as_str())?))
    });
    let Some((first, shown)) = shown else {
        return RunTarget::default();
    };
    let thing = ro_sync::household::agent_work::room_work(space);
    let up = matches!(overview.live.get(first), Some(Live::Up(_)));
    let doubt = if !household.granted(first, &overview.own) {
        Some(RunDoubt::NotAllowed)
    } else if !up {
        Some(RunDoubt::Away)
    } else if !key_sets::abilities(household, first).contains(RUNS) {
        Some(RunDoubt::NotTaking)
    } else {
        None
    };
    RunTarget {
        chosen: thing.is_some_and(|thing| household.sends_for(&thing, &overview.own, first)),
        first: Some(shown),
        blocked: looked.err().map(|error| RunReason::of_call(&error)),
        doubt,
    }
}

fn target_now(space: &str) -> RunTarget {
    if crate::spaces::is_private() {
        return RunTarget::default();
    }
    let Some(sidecar) = crate::sync_settings::sidecar() else {
        return RunTarget::default();
    };
    match crate::sync_agent_work::overview_now(&sidecar) {
        Some(overview) => target_of(&overview, space, ask::look(&sidecar, space)),
        None => RunTarget::default(),
    }
}

/// `act` on the run that `text` names, then where every run is.
fn change(text: &str, act: impl FnOnce(&RunId) -> Result<(), NotAsked>) -> RunChanged {
    let private = crate::spaces::is_private();
    RunChanged {
        problem: change_by(private, text, act),
        runs: runs_now(),
    }
}

fn change_by(
    private: bool,
    text: &str,
    act: impl FnOnce(&RunId) -> Result<(), NotAsked>,
) -> Option<RunReason> {
    let done = match RunId::new(text) {
        _ if private => Err(NotAsked::NoRoom),
        None => Err(NotAsked::Ask(AskError::Unknown)),
        Some(run) => act(&run),
    };
    done.err().map(|error| RunReason::of_call(&error))
}

/// [`ask::stop`]. It counts also when the disk did not keep it, so then nothing is
/// wrong: the list says that it is being stopped.
fn stop(run: &RunId) -> Result<(), NotAsked> {
    match ask::stop(run) {
        Err(NotAsked::Ask(AskError::Household(_))) => Ok(()),
        said => said,
    }
}

fn result_of(
    text: &str,
    read: impl FnOnce(&RunId) -> Result<Option<FoundText>, NotAsked>,
) -> RunResult {
    let read = RunId::new(text)
        .ok_or(NotAsked::Ask(AskError::Unknown))
        .and_then(|run| read(&run));
    match read {
        Ok(found) => RunResult {
            // The one way out of a result: inert text.
            text: found.map(|found| found.plain().to_string()),
            problem: None,
        },
        Err(error) => RunResult {
            text: None,
            problem: Some(RunReason::of_call(&error)),
        },
    }
}

/// Work: where the work of room `space` could go. Nothing is sent for it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_runs_target(caller: WebviewWindow, space: String) -> RunTarget {
    if !authorize(&caller, CallerPolicy::Main, "agent_runs_target") {
        return RunTarget::default();
    }
    tauri::async_runtime::spawn_blocking(move || target_now(&space))
        .await
        .unwrap_or_default()
}

/// Sends `text` to the first computer, as a request of room `space`. `files` is how
/// many files, tabs, notes or cards go with it: with any, nothing is sent.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_ask(
    caller: WebviewWindow,
    space: String,
    text: String,
    files: u32,
) -> Option<RunAsked> {
    let text = Zeroizing::new(text);
    if !authorize(&caller, CallerPolicy::Main, "agent_run_ask") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let asked = ask::ask(AskHere {
            space,
            text,
            files: usize::try_from(files).unwrap_or(usize::MAX),
        });
        let problem = asked.as_ref().err().map(RunReason::of_call);
        RunAsked {
            run: asked.ok().map(|run| run.as_str().to_owned()),
            problem,
            runs: runs_now(),
        }
    })
    .await
    .ok()
}

/// Where every piece of work is that this computer asked for, the newest first.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_runs(caller: WebviewWindow) -> Option<Vec<AgentRun>> {
    if !authorize(&caller, CallerPolicy::Main, "agent_runs") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(runs_now).await.ok()
}

/// Stops `run`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_stop(caller: WebviewWindow, run: String) -> Option<RunChanged> {
    if !authorize(&caller, CallerPolicy::Main, "agent_run_stop") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || change(&run, stop))
        .await
        .ok()
}

/// Asks for `run` once more. It may begin nothing, when the last attempt was done
/// after all.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_again(caller: WebviewWindow, run: String) -> Option<RunChanged> {
    if !authorize(&caller, CallerPolicy::Main, "agent_run_again") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || change(&run, ask::again))
        .await
        .ok()
}

/// Goes after the result of `run` once more, which came damaged.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_fetch(caller: WebviewWindow, run: String) -> Option<RunChanged> {
    if !authorize(&caller, CallerPolicy::Main, "agent_run_fetch") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || change(&run, ask::fetch_again))
        .await
        .ok()
}

/// Deletes the result of `run` here, and takes it off the list.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_let_go(caller: WebviewWindow, run: String) -> Option<RunChanged> {
    if !authorize(&caller, CallerPolicy::Main, "agent_run_let_go") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || change(&run, ask::let_go))
        .await
        .ok()
}

/// What the other computer found for `run`, as text to show and nothing else.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_run_result(caller: WebviewWindow, run: String) -> Option<RunResult> {
    if !authorize(&caller, CallerPolicy::Main, "agent_run_result") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || result_of(&run, ask::result))
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::super::why::now_of;
    use super::super::why::tests::view;
    use super::*;
    use crate::sync_agent_work::tests::{household, id, put};
    use ro_sync::household::agent_work::Heard;
    use ro_sync::household::hushall::run::RunState;
    use ro_sync::household::hushall::{DeviceField, Hlc, Key};
    use ro_sync::household::runs::{ResultState, RunView};
    use ro_sync::household::{HouseholdError, Me};
    use serde_json::json;

    fn seen(view: &RunView) -> AgentRun {
        run_of(&now_of(view), None, Some("Work".into())).unwrap()
    }

    fn word(why: Why) -> RunWord {
        RunReason::of(&why).word
    }

    /// Each reason has a word of its own: two in one word would share a sentence.
    #[test]
    fn every_reason_has_a_word() {
        let left = Duration::from_millis(9_500);
        let of = RunId::new("r1").unwrap();
        let mut words: Vec<RunWord> = Vec::new();
        words.extend(
            [
                Before::HasFiles,
                Before::TooLong,
                Before::SyncOff,
                Before::NoRoom,
                Before::RoomKeys,
                Before::KeysEnded,
                Before::NotFirst,
                Before::NotLinked,
                Before::NotChosen,
                Before::NotReached(Reach::Unreachable),
                Before::NotReached(Reach::Removed),
                Before::NotReached(Reach::NotSynced),
                Before::NotReached(Reach::SyncOff),
                Before::NotReached(Reach::Clock),
                Before::NotReached(Reach::Outdated),
                Before::NoToken,
                Before::StillAsked(of.clone()),
                Before::NotOpen,
                Before::NotKept,
            ]
            .map(|before| word(Why::Before(before))),
        );
        words.extend(
            [
                RunRefused::NotAllowed,
                RunRefused::NotSent,
                RunRefused::KeysEnded,
                RunRefused::KeysNotHere,
                RunRefused::CapReached,
                RunRefused::Busy,
                RunRefused::Off,
                RunRefused::NoModel,
                RunRefused::Proxy,
                RunRefused::NoClock,
                RunRefused::TooLarge,
                RunRefused::Stale,
                RunRefused::BadRequest,
            ]
            .map(|why| word(Why::Refused(why))),
        );
        words.extend(
            [
                Stop::Cancelled,
                Stop::Slept,
                Stop::Alone,
                Stop::OutOfTime,
                Stop::Spent,
                Stop::NotAllowed,
                Stop::NotSent,
                Stop::Restarted,
                Stop::Off,
                Stop::KeysEnded,
            ]
            .map(|why| word(Why::Stopped(why))),
        );
        words.extend(
            [
                Failed::Model,
                Failed::NotFinished,
                Failed::CouldNotRun,
                Failed::KindUnknown,
                Failed::TooLong,
                Failed::NotReady,
                Failed::Internal,
                Failed::ResultTooLong,
                Failed::Other,
            ]
            .map(|why| word(Why::Failed(why))),
        );
        words.extend(
            [
                Later::NoWord,
                Later::MayStillRun(left),
                Later::NotKnown,
                Later::TextGone,
                Later::Stopped,
                Later::ResultGone,
                Later::ResultDamaged,
            ]
            .map(|why| word(Why::Later(why))),
        );
        // What a call says of its own.
        words.extend(
            [AskError::NoWord, AskError::Unknown]
                .map(|error| RunReason::of_call(&NotAsked::Ask(error)).word),
        );
        let names: std::collections::BTreeSet<String> =
            words.iter().map(|word| format!("{word:?}")).collect();
        assert_eq!(names.len(), words.len(), "{words:?}");
        assert_eq!(names.len(), 60);

        let still = RunReason::of(&Why::Before(Before::StillAsked(of)));
        assert_eq!((still.run.as_deref(), still.clock), (Some("r1"), false));
        let may = RunReason::of(&Why::Later(Later::MayStillRun(left)));
        assert_eq!(may.left_ms, Some(9_500));
        assert!(RunReason::of(&Why::Stopped(Stop::Alone)).clock);
    }

    #[test]
    fn a_running_run_shows_no_cost() {
        let running = seen(&view(Some(RunState::Running)));
        assert_eq!(running.cost, RunCost::SetAside { micro_usd: 7 });
        assert_eq!((running.goes_at, running.there_until), (None, None));
        assert!(running.can_stop && !running.may_let_go);
        assert_eq!(seen(&view(None)).cost, RunCost::Unknown);
        let over = seen(&view(Some(RunState::Stopped(Stop::Spent))));
        assert_eq!(over.cost, RunCost::Counted { micro_usd: 7 });
        assert_eq!(over.goes_at, Some(1 + KEEP_MS));
        assert!(over.may_let_go && !over.can_stop);
        let unknown = seen(&view(Some(RunState::NotKnown)));
        assert_eq!(unknown.cost, RunCost::Unknown);
        // Nobody said how it ended, so what was set aside is no cost.
        let silent = RunView {
            may_run_for: None,
            ..view(Some(RunState::Running))
        };
        let silent = seen(&silent);
        assert_eq!((silent.cost, silent.goes_at), (RunCost::Unknown, None));
        assert_eq!(silent.reason.unwrap().word, RunWord::NoWord);
    }

    #[test]
    fn a_result_says_how_long_the_other_copy_stays() {
        let done = view(Some(RunState::Done));
        let fetching = seen(&done);
        assert_eq!(fetching.phase, RunPhase::Fetching);
        assert_eq!(fetching.there_until, Some(1 + DAY_MS));
        for (result, phase, there) in [
            (ResultState::Here, RunPhase::Found, None),
            (ResultState::Damaged, RunPhase::Ended, Some(1 + DAY_MS)),
            (ResultState::Gone, RunPhase::Ended, None),
        ] {
            let run = seen(&RunView {
                result: Some(result),
                ..done.clone()
            });
            assert_eq!((run.phase, run.there_until), (phase, there));
            assert_eq!(run.goes_at, Some(1 + KEEP_MS));
        }
    }

    #[test]
    fn a_let_go_run_is_not_listed() {
        let of = |run: &str, asked_at, result| {
            now_of(&RunView {
                run: RunId::new(run).unwrap(),
                asked_at,
                result,
                ..view(Some(RunState::Done))
            })
        };
        let all = vec![
            of("r1", 1, Some(ResultState::Here)),
            of("r2", 2, Some(ResultState::LetGo)),
            of("r3", 3, None),
        ];
        let room = |space: &str| (space == "work").then(|| "Work".to_owned());
        let listed = |private, all| runs_of(private, all, |_| None, room);
        let runs = listed(false, all.clone());
        let ids: Vec<_> = runs.iter().map(|run| run.run.as_str()).collect();
        assert_eq!(ids, ["r3", "r1"], "the newest first");
        assert_eq!(runs[0].room.as_deref(), Some("Work"));
        assert!(listed(true, all.clone()).is_empty(), "a private window");
        // A room of another profile's window has no name here.
        assert_eq!(runs_of(false, all, |_| None, |_| None)[0].room, None);
    }

    #[test]
    fn a_private_window_changes_no_run() {
        let nothing = |_: &RunId| -> Result<(), NotAsked> { panic!("nothing is done") };
        let refused = change_by(true, "r1", nothing).unwrap();
        assert_eq!(refused.word, RunWord::NoRoom);
        // Nor does an id that is none.
        let refused = change_by(false, "", nothing).unwrap();
        assert_eq!(refused.word, RunWord::NotListed);
        assert_eq!(change_by(false, "r1", |_| Ok(())), None);
    }

    #[test]
    fn a_failure_of_the_disk_has_its_own_word() {
        let error = NotAsked::Ask(HouseholdError::Unreadable.into());
        assert_eq!(RunReason::of_call(&error).word, RunWord::NotSaved);
        assert_eq!(
            RunReason::of_call(&NotAsked::NotOpen).word,
            RunWord::NotOpen
        );
        let gone = result_of("r1", |_| Err(NotAsked::NoRoom));
        assert!(gone.text.is_none() && gone.problem.unwrap().word == RunWord::NoRoom);
        assert!(result_of("r1", |_| Ok(None)).problem.is_none());
    }

    /// my-air as it sees its first computer, my-mac.
    #[test]
    fn a_target_says_what_this_computer_knows() {
        let me = Me {
            name: "my-air".into(),
            kind: "mac".into(),
            listen: None,
        };
        let mut household = household(None);
        let mut hlc = Hlc::default();
        let look = |household: &_, own: &str, last: Option<i64>, looked| {
            let heard = [Heard {
                id: id("mac"),
                last,
                answered: true,
            }];
            let overview =
                Overview::from_parts(Clone::clone(household), id(own), &me, &heard, 1_000);
            target_of(&overview, "work", looked)
        };
        // The first computer itself has nowhere to send work.
        assert_eq!(look(&household, "mac", None, Ok(())), RunTarget::default());

        let seen = look(
            &household,
            "air",
            Some(900),
            Err(AskError::NotChosen.into()),
        );
        let first = seen.first.clone().unwrap();
        assert!(first.first && first.id == id("mac").to_string());
        assert_eq!(seen.blocked.unwrap().word, RunWord::NotChosen);
        assert_eq!(
            (seen.chosen, seen.doubt),
            (false, Some(RunDoubt::NotAllowed))
        );

        let grant = Key::Grant {
            by: id("mac"),
            to: id("air"),
        };
        put(&mut household, &mut hlc, "mac", grant, json!(true));
        let runner = Key::Runner(ro_sync::household::agent_work::room_work("work").unwrap());
        let runner = runner.own(&id("air"));
        put(
            &mut household,
            &mut hlc,
            "air",
            runner,
            json!(id("mac").as_str()),
        );
        let seen = look(&household, "air", Some(900), Ok(()));
        assert_eq!(
            (seen.chosen, seen.blocked, seen.doubt),
            (true, None, Some(RunDoubt::NotTaking))
        );
        let says = Key::Device(id("mac"), DeviceField::Abilities);
        put(&mut household, &mut hlc, "mac", says, json!([RUNS]));
        assert_eq!(look(&household, "air", Some(900), Ok(())).doubt, None);
        assert_eq!(
            look(&household, "air", Some(1), Ok(())).doubt,
            Some(RunDoubt::Away)
        );
    }
}

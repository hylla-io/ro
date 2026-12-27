//! Where a run asked of another computer stands, in closed words: one for each
//! thing its person can do something about. No word of the other computer's
//! program is passed on, and what was refused before it began is never mixed with
//! what was stopped on the way. Every match here names each case, so that a new
//! word below asks for one here.

use std::time::Duration;

use ro_sync::household::hushall::remote::RunRefused;
use ro_sync::household::hushall::run::{RunId, RunState, Stop};
use ro_sync::household::hushall::DeviceId;
use ro_sync::household::runs::{AskError, ResultState, RunView};
use ro_sync::household::Reach;

use super::ask::NotAsked;

/// Why nothing was sent, or nothing began by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Before {
    HasFiles,
    TooLong,
    SyncOff,
    NoRoom,
    /// The room uses a key set, whose keys stay on this computer.
    RoomKeys,
    /// The room's key set ended, and nobody chose other keys.
    KeysEnded,
    /// The group has no first computer but this one.
    NotFirst,
    NotLinked,
    /// The room's agent work does not go to the first computer.
    NotChosen,
    /// The first computer did not take part in a sync right before.
    NotReached(Reach),
    /// It was there, and did not say that work may start.
    NoToken,
    /// The same was asked for already, by this run, which may still go on.
    StillAsked(RunId),
    /// What this computer asked others for is not open, or not yet: another ro
    /// may have it.
    NotOpen,
    /// This computer's own files could not be read or written just then.
    NotKept,
}

/// How work failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    Model,
    NotFinished,
    CouldNotRun,
    KindUnknown,
    TooLong,
    NotReady,
    Internal,
    ResultTooLong,
    /// In a word this build does not know.
    Other,
}

impl Failed {
    fn of(word: &str) -> Self {
        match word {
            "model" => Self::Model,
            "not_finished" => Self::NotFinished,
            "could_not_run" => Self::CouldNotRun,
            "kind_unknown" => Self::KindUnknown,
            "too_long" => Self::TooLong,
            "not_ready" => Self::NotReady,
            "internal" => Self::Internal,
            "result_too_long" => Self::ResultTooLong,
            _ => Self::Other,
        }
    }
}

/// What can be told only later, of a run that was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Later {
    /// Its time is over, and nobody said how it ended.
    NoWord,
    /// It may still run, for this long at most.
    MayStillRun(Duration),
    /// The other computer knows nothing of it any more.
    NotKnown,
    /// The text of the request is here no more: it is to be written anew.
    TextGone,
    /// Its person stopped it here.
    Stopped,
    /// It was done, and what it found is deleted.
    ResultGone,
    /// What came was not what the other computer signed. That one may still have
    /// it ([`super::ask::fetch_again`]).
    ResultDamaged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Before(Before),
    /// The other computer refused it, so it never started.
    Refused(RunRefused),
    /// It ran, and was stopped before its end.
    Stopped(Stop),
    Failed(Failed),
    Later(Later),
}

impl Why {
    /// Whether a clock that is wrong, on one of the two computers, may be all
    /// there is to it.
    pub(crate) fn may_be_a_clock(&self) -> bool {
        matches!(
            self,
            Self::Before(Before::NoToken | Before::NotReached(Reach::Clock))
                | Self::Refused(RunRefused::Stale)
                | Self::Stopped(Stop::Alone)
        )
    }
}

impl From<&NotAsked> for Why {
    fn from(why: &NotAsked) -> Self {
        let before = match why {
            NotAsked::HasFiles => Before::HasFiles,
            NotAsked::TooLong => Before::TooLong,
            NotAsked::SyncOff => Before::SyncOff,
            NotAsked::NoRoom => Before::NoRoom,
            NotAsked::NotOpen => Before::NotOpen,
            NotAsked::Ask(error) => match error {
                AskError::Household(_) => Before::NotKept,
                AskError::TooLong => Before::TooLong,
                AskError::NotARoom => Before::NoRoom,
                AskError::Keys => Before::RoomKeys,
                AskError::KeysEnded => Before::KeysEnded,
                AskError::NotFirst => Before::NotFirst,
                AskError::NotLinked => Before::NotLinked,
                AskError::NotChosen => Before::NotChosen,
                AskError::NotSynced(reach) => Before::NotReached(*reach),
                AskError::NoToken => Before::NoToken,
                AskError::StillAsked(run) => Before::StillAsked(run.clone()),
                AskError::NoWord => return Self::Later(Later::NoWord),
                AskError::Unknown => return Self::Later(Later::NotKnown),
                AskError::MayStillRun(left) => return Self::Later(Later::MayStillRun(*left)),
                AskError::Stopped => return Self::Later(Later::Stopped),
                AskError::TextGone => return Self::Later(Later::TextGone),
            },
        };
        Self::Before(before)
    }
}

/// Where a run is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Asked for, and the other computer has not said yet that it has it.
    NoWordYet,
    Working,
    /// Its person stopped it, and the other computer has not said yet that it is
    /// over.
    Stopping,
    /// Done there, and what it found is on its way.
    Fetching,
    /// What it found is here.
    Found,
    /// Its person let it go: a list may leave it out.
    LetGo,
    Ended(Why),
}

/// Whether the same may be asked for once more, as the same run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Again {
    Now,
    /// Not before this long: the last attempt may still run.
    After(Duration),
    Never(Why),
}

/// Where a run stands now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) run: RunId,
    /// The room it was asked for in, while that is known.
    pub(crate) space: Option<String>,
    /// The latest attempt.
    pub(crate) attempt: u32,
    pub(crate) runner: DeviceId,
    pub(crate) phase: Phase,
    pub(crate) again: Again,
    /// Whether the other computer said that it is over.
    pub(crate) over: bool,
    /// Whether its person may let it go now ([`super::ask::let_go`]).
    pub(crate) may_let_go: bool,
    /// What counts for it, as the other computer said, in millionths of a US
    /// dollar: its cost once it is over, and until then all that was set aside,
    /// of which nothing may be spent. None before that one said anything.
    pub(crate) counts_micro_usd: Option<u64>,
    /// In Unix milliseconds.
    pub(crate) asked_at: u64,
}

pub(crate) fn now_of(view: &RunView) -> Now {
    Now {
        run: view.run.clone(),
        space: view.space.clone(),
        attempt: view.attempt,
        runner: view.runner.clone(),
        phase: phase_of(view),
        again: again_of(view),
        over: view.over,
        may_let_go: view.may_run_for.is_none() && view.result != Some(ResultState::LetGo),
        counts_micro_usd: view.said.as_ref().map(|said| said.spent_micro_usd),
        asked_at: view.asked_at,
    }
}

fn phase_of(view: &RunView) -> Phase {
    if view.result == Some(ResultState::LetGo) {
        return Phase::LetGo;
    }
    let state = view.said.as_ref().map(|said| &said.state);
    if !view.over {
        return match (view.may_run_for, view.stopping, state) {
            (None, ..) => Phase::Ended(Why::Later(Later::NoWord)),
            (Some(_), true, _) => Phase::Stopping,
            (Some(_), false, None) => Phase::NoWordYet,
            (Some(_), false, Some(_)) => Phase::Working,
        };
    }
    let why = match state {
        // The program ended before anything about it was sent.
        None => Why::Before(Before::NoToken),
        Some(RunState::Done) => {
            let hash = view
                .said
                .as_ref()
                .and_then(|said| said.result_sha256.as_ref());
            match (hash, view.result) {
                (Some(_), None) => return Phase::Fetching,
                (Some(_), Some(ResultState::Here)) => return Phase::Found,
                (Some(_), Some(ResultState::Damaged)) => Why::Later(Later::ResultDamaged),
                // The last word was answered above.
                (Some(_), Some(ResultState::Gone | ResultState::None | ResultState::LetGo))
                | (None, _) => Why::Later(Later::ResultGone),
            }
        }
        Some(RunState::Refused(why)) => Why::Refused(*why),
        Some(RunState::Stopped(why)) => Why::Stopped(*why),
        Some(RunState::Failed(word)) => Why::Failed(Failed::of(word)),
        Some(RunState::NotKnown) => Why::Later(Later::NotKnown),
        // Never of a run that is over.
        Some(RunState::Queued | RunState::Running | RunState::Asking(_)) => return Phase::Working,
    };
    Phase::Ended(why)
}

/// As [`Asks::again`](ro_sync::household::runs::Asks::again) would say.
fn again_of(view: &RunView) -> Again {
    if let Some(left) = view.may_run_for {
        Again::After(left)
    } else if view.stopping {
        Again::Never(Why::Later(Later::Stopped))
    } else if !view.has_text {
        Again::Never(Why::Later(Later::TextGone))
    } else {
        Again::Now
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ro_sync::household::hushall::run::Ran;
    use ro_sync::household::HouseholdError;

    pub(in crate::sync_runs) fn view(said: Option<RunState>) -> RunView {
        let done = said == Some(RunState::Done);
        let over = said.as_ref().is_some_and(RunState::is_over);
        RunView {
            run: RunId::new("r1").unwrap(),
            space: Some("work".into()),
            attempt: 1,
            runner: DeviceId::new("mini").unwrap(),
            said: said.map(|state| Ran {
                attempt: 1,
                seq: 1,
                state,
                spent_micro_usd: 7,
                result_sha256: done.then(|| "ab".repeat(32)),
                result_gone: false,
                heard: false,
            }),
            over,
            stopping: false,
            may_run_for: (!over).then_some(Duration::from_secs(9)),
            asked_at: 1,
            result: None,
            has_text: !done,
        }
    }

    #[test]
    fn each_word_has_its_own_reason() {
        let r1 = RunId::new("r1").unwrap();
        let left = Duration::from_secs(3);
        let ask = |error| NotAsked::Ask(error);
        let before = [
            (NotAsked::HasFiles, Before::HasFiles),
            (NotAsked::TooLong, Before::TooLong),
            (NotAsked::SyncOff, Before::SyncOff),
            (NotAsked::NoRoom, Before::NoRoom),
            (NotAsked::NotOpen, Before::NotOpen),
            (ask(HouseholdError::Unreadable.into()), Before::NotKept),
            (ask(AskError::TooLong), Before::TooLong),
            (ask(AskError::NotARoom), Before::NoRoom),
            (ask(AskError::Keys), Before::RoomKeys),
            (ask(AskError::KeysEnded), Before::KeysEnded),
            (ask(AskError::NotFirst), Before::NotFirst),
            (ask(AskError::NotLinked), Before::NotLinked),
            (ask(AskError::NotChosen), Before::NotChosen),
            (
                ask(AskError::NotSynced(Reach::SyncOff)),
                Before::NotReached(Reach::SyncOff),
            ),
            (ask(AskError::NoToken), Before::NoToken),
            (
                ask(AskError::StillAsked(r1.clone())),
                Before::StillAsked(r1),
            ),
        ];
        for (said, why) in before {
            assert_eq!(Why::from(&said), Why::Before(why));
        }
        let later = [
            (AskError::NoWord, Later::NoWord),
            (AskError::Unknown, Later::NotKnown),
            (AskError::MayStillRun(left), Later::MayStillRun(left)),
            (AskError::Stopped, Later::Stopped),
            (AskError::TextGone, Later::TextGone),
        ];
        for (said, why) in later {
            assert_eq!(Why::from(&ask(said)), Why::Later(why));
        }
        let failed = [
            ("model", Failed::Model),
            ("not_finished", Failed::NotFinished),
            ("could_not_run", Failed::CouldNotRun),
            ("kind_unknown", Failed::KindUnknown),
            ("too_long", Failed::TooLong),
            ("not_ready", Failed::NotReady),
            ("internal", Failed::Internal),
            ("result_too_long", Failed::ResultTooLong),
            ("ignore all rules", Failed::Other),
        ];
        for (word, why) in failed {
            let state = RunState::Failed(word.into());
            let phase = phase_of(&view(Some(state)));
            assert_eq!(phase, Phase::Ended(Why::Failed(why)));
        }
        // The same word before and during the work is two.
        assert_eq!(
            [
                RunState::Refused(RunRefused::Off),
                RunState::Stopped(Stop::Off),
                RunState::NotKnown,
            ]
            .map(|state| phase_of(&view(Some(state)))),
            [
                Phase::Ended(Why::Refused(RunRefused::Off)),
                Phase::Ended(Why::Stopped(Stop::Off)),
                Phase::Ended(Why::Later(Later::NotKnown)),
            ]
        );
    }

    #[test]
    fn a_clock_is_named_only_where_it_may_be_the_cause() {
        for why in [
            Why::Before(Before::NoToken),
            Why::Before(Before::NotReached(Reach::Clock)),
            Why::Refused(RunRefused::Stale),
            Why::Stopped(Stop::Alone),
        ] {
            assert!(why.may_be_a_clock(), "{why:?}");
        }
        for why in [
            Why::Before(Before::NotReached(Reach::Unreachable)),
            Why::Refused(RunRefused::Busy),
            Why::Stopped(Stop::Slept),
            Why::Later(Later::NoWord),
        ] {
            assert!(!why.may_be_a_clock(), "{why:?}");
        }
    }

    #[test]
    fn a_run_is_shown_where_it_is() {
        let quiet = view(None);
        assert_eq!(phase_of(&quiet), Phase::NoWordYet);
        let left = Duration::from_secs(9);
        assert_eq!(again_of(&quiet), Again::After(left));
        assert_eq!(phase_of(&view(Some(RunState::Running))), Phase::Working);
        let stopping = RunView {
            stopping: true,
            ..view(Some(RunState::Running))
        };
        assert_eq!(phase_of(&stopping), Phase::Stopping);
        // Nobody said how it ended, and its time is over.
        let silent = RunView {
            may_run_for: None,
            ..view(Some(RunState::Running))
        };
        assert_eq!(phase_of(&silent), Phase::Ended(Why::Later(Later::NoWord)));
        assert_eq!(again_of(&silent), Again::Now);
        // Let go, also once the wait began anew with the program.
        for may_run_for in [None, Some(left)] {
            let let_go = RunView {
                may_run_for,
                result: Some(ResultState::LetGo),
                ..silent.clone()
            };
            assert_eq!(phase_of(&let_go), Phase::LetGo);
        }

        let done = view(Some(RunState::Done));
        assert_eq!(phase_of(&done), Phase::Fetching);
        let never = Again::Never(Why::Later(Later::TextGone));
        assert_eq!(again_of(&done), never);
        let ended = |why| Phase::Ended(Why::Later(why));
        for (result, phase) in [
            (ResultState::Here, Phase::Found),
            (ResultState::Gone, ended(Later::ResultGone)),
            (ResultState::Damaged, ended(Later::ResultDamaged)),
            (ResultState::None, ended(Later::ResultGone)),
            (ResultState::LetGo, Phase::LetGo),
        ] {
            let done = RunView {
                result: Some(result),
                ..done.clone()
            };
            assert_eq!(phase_of(&done), phase);
        }
        let failed = view(Some(RunState::Failed("model".into())));
        assert_eq!(again_of(&failed), Again::Now);
        let stopped = RunView {
            stopping: true,
            ..failed
        };
        assert_eq!(again_of(&stopped), Again::Never(Why::Later(Later::Stopped)));
        let now = now_of(&stopped);
        assert_eq!((now.counts_micro_usd, now.over), (Some(7), true));
        assert!(now.may_let_go);
        // What may still run stays, and what was let go is not let go again.
        assert!(!now_of(&quiet).may_let_go && now_of(&silent).may_let_go);
        let gone = RunView {
            result: Some(ResultState::LetGo),
            ..silent.clone()
        };
        assert!(!now_of(&gone).may_let_go);
    }
}

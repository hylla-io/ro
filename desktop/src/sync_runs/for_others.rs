//! What this computer does for the group's others, for the eyes of its person:
//! who asked, what runs, and the money of the day against its limit. No text of a
//! request or a result is here: this computer keeps none of them for its person.
//! Only the first computer does such work, and only a Mac with Work.

use super::screen::{RunCost, RunHereState};
use crate::sync_household::ShownName;
use crate::{authorize, CallerPolicy};
use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

/// Whether this computer takes work for others now, and if not, why.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TakesWork {
    Taking,
    NoSync,
    NoAi,
    NoWork,
    NoModel,
    /// It goes out through a proxy, so it cannot tell which pages are public.
    Proxy,
    /// It cannot measure time while it sleeps, as in a virtual machine.
    #[default]
    NotThisMac,
    /// ro starts, or a change of the group is under way.
    NotReady,
    /// The runs could not be opened: another ro may have them.
    NotOpen,
}

/// One piece of work this computer was asked for.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct RunHere {
    /// In Unix milliseconds.
    #[specta(type = f64)]
    pub(crate) asked_at: u64,
    pub(crate) state: RunHereState,
    pub(crate) cost: RunCost,
}

/// Another computer, and what this one does for it. Money is in millionths of a
/// US dollar.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct AskerHere {
    pub(crate) id: String,
    /// None for one that shows no name, or is gone.
    pub(crate) name: Option<ShownName>,
    /// It is still one of the group's computers.
    pub(crate) belongs: bool,
    /// It may start agent work here.
    pub(crate) allowed: bool,
    /// What its work cost in the last 24 hours, without what still runs.
    #[specta(type = f64)]
    pub(crate) spent: u64,
    /// What is set aside for what runs now.
    #[specta(type = f64)]
    pub(crate) set_aside: u64,
    #[specta(type = f64)]
    pub(crate) limit: u64,
    /// How many requests started in the last 24 hours, and how many may.
    pub(crate) starts: u32,
    pub(crate) max_starts: u32,
    /// The last few, the one that runs first.
    pub(crate) runs: Vec<RunHere>,
}

/// What the first computer shows of the work it does for others.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, specta::Type)]
pub(crate) struct WorkForOthers {
    /// Whether there is anything to show here at all.
    pub(crate) shows: bool,
    /// Whether the runs and every limit could be read. Without that a run or a sum
    /// may be missing or 0, so the screen lists no run and no sum.
    pub(crate) known: bool,
    pub(crate) state: TakesWork,
    pub(crate) computers: Vec<AskerHere>,
}

/// Settings: what this computer does for the group's others. A computer that does
/// none, or that is not the first one, shows nothing; nor does a private window.
#[tauri::command]
#[specta::specta]
pub(crate) async fn agent_runs_for_others(caller: WebviewWindow) -> WorkForOthers {
    if !authorize(&caller, CallerPolicy::Main, "agent_runs_for_others") {
        return WorkForOthers::default();
    }
    tauri::async_runtime::spawn_blocking(now)
        .await
        .unwrap_or_default()
}

#[cfg(not(all(target_os = "macos", feature = "work-product")))]
fn now() -> WorkForOthers {
    WorkForOthers::default()
}

#[cfg(all(target_os = "macos", feature = "work-product"))]
use here::now;

#[cfg(all(target_os = "macos", feature = "work-product"))]
mod here {
    use super::*;
    use ro_sync::household::agent_work::Overview;
    use ro_sync::household::hushall::remote::MAX_STARTS_PER_DAY;
    use ro_sync::household::hushall::run::RunState;
    use ro_sync::household::hushall::DeviceId;
    use ro_sync::household::runs::{ForOther, OneRun};

    /// How many runs of each computer are shown.
    const SHOWN: usize = 5;

    pub(super) fn now() -> WorkForOthers {
        if crate::spaces::is_private() {
            return WorkForOthers::default();
        }
        let Some(sidecar) = crate::sync_settings::sidecar() else {
            return WorkForOthers::default();
        };
        let Some(overview) = crate::sync_agent_work::overview_now(&sidecar) else {
            return WorkForOthers::default();
        };
        let runs = crate::sync_runs::RUNS.get();
        // What could not be read is asked for again by the screen.
        view(
            &overview,
            crate::sync_runs::takes_work(),
            runs.and_then(|runs| runs.for_others().ok()),
            |id| runs?.day_limit(id).ok(),
        )
    }

    /// Each other computer that asked, or may; the ones that ask by name first.
    /// `done` is None when it could not be read, and so is the `limit` of a
    /// computer that did not ask lately.
    fn view(
        overview: &Overview,
        state: TakesWork,
        done: Option<Vec<ForOther>>,
        limit: impl Fn(&DeviceId) -> Option<u64>,
    ) -> WorkForOthers {
        let mut known = done.is_some();
        let done = done.unwrap_or_default();
        let others = || overview.computers.iter().filter(|computer| !computer.this);
        let first = overview.household.is_first(&overview.own) && others().count() > 0;
        if !first && done.is_empty() {
            return WorkForOthers::default();
        }
        let gone = |id: &DeviceId| others().all(|computer| computer.id != *id);
        let ids: Vec<DeviceId> = others()
            .map(|computer| computer.id.clone())
            .filter(|id| {
                overview.allowed.contains(id) || done.iter().any(|asker| asker.asker == *id)
            })
            .chain(
                done.iter()
                    .map(|asker| asker.asker.clone())
                    .filter(|id| gone(id)),
            )
            .collect();
        let computers = ids
            .into_iter()
            .map(|id| {
                let did = done.iter().find(|asker| asker.asker == id);
                let limit = match did {
                    Some(did) => Some(did.limit_micro_usd),
                    None => limit(&id),
                };
                known &= limit.is_some();
                asker_of(overview, &id, did, limit.unwrap_or_default())
            })
            .collect();
        WorkForOthers {
            shows: true,
            known,
            state,
            computers,
        }
    }

    fn asker_of(
        overview: &Overview,
        id: &DeviceId,
        did: Option<&ForOther>,
        limit: u64,
    ) -> AskerHere {
        let today = did.map(|did| did.today).unwrap_or_default();
        let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        // The newest first, as they come; what runs before all of them.
        let mut runs: Vec<&OneRun> = did.iter().flat_map(|did| &did.runs).collect();
        runs.sort_by_key(|run| run.state.is_over());
        AskerHere {
            id: id.to_string(),
            name: crate::sync_household::shown_name(
                &overview.household,
                overview.own.as_str(),
                id.as_str(),
            ),
            belongs: overview.computer(id).is_some(),
            allowed: overview.allowed.contains(id),
            spent: today.spent,
            set_aside: today.set_aside,
            limit,
            starts: count(today.starts),
            max_starts: count(MAX_STARTS_PER_DAY),
            runs: runs.into_iter().take(SHOWN).map(run_of).collect(),
        }
    }

    fn run_of(run: &OneRun) -> RunHere {
        let state = match run.state {
            RunState::Queued | RunState::Running | RunState::Asking(_) => RunHereState::Running,
            RunState::Done => RunHereState::Done,
            RunState::Failed(_) => RunHereState::Failed,
            RunState::Stopped(_) => RunHereState::Stopped,
            // The second is none, and the layer below leaves it out.
            RunState::Refused(_) | RunState::NotKnown => RunHereState::Refused,
        };
        let cost = match run.spent {
            _ if state == RunHereState::Running => RunCost::SetAside {
                micro_usd: run.set_aside,
            },
            Some(micro_usd) => RunCost::Counted { micro_usd },
            // It never started.
            None if run.set_aside == 0 => RunCost::Counted { micro_usd: 0 },
            None => RunCost::All {
                micro_usd: run.set_aside,
            },
        };
        RunHere {
            asked_at: run.at_ms,
            state,
            cost,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::sync_agent_work::tests::{household, id};
        use ro_sync::household::hushall::remote::{RunRefused, Today};
        use ro_sync::household::hushall::run::Stop;
        use ro_sync::household::runs::DAY_LIMIT_MICRO_USD;
        use ro_sync::household::Me;

        /// my-mac, the first computer, which lets my-mini start work.
        fn overview(own: &str) -> Overview {
            let me = Me {
                name: "my-mac".into(),
                kind: "mac".into(),
                listen: None,
            };
            Overview::from_parts(household(None), id(own), &me, &[], 1_000)
        }

        /// What is seen when all could be read.
        fn seen(own: &str, state: TakesWork, done: Vec<ForOther>) -> WorkForOthers {
            let limit = |_: &DeviceId| Some(DAY_LIMIT_MICRO_USD);
            view(&overview(own), state, Some(done), limit)
        }

        fn run(at_ms: u64, state: RunState, spent: Option<u64>) -> OneRun {
            let set_aside = if matches!(state, RunState::Refused(_)) {
                0
            } else {
                3_000_000
            };
            OneRun {
                at_ms,
                state,
                set_aside,
                spent,
            }
        }

        fn asked(by: &str, runs: Vec<OneRun>) -> ForOther {
            ForOther {
                asker: id(by),
                today: Today {
                    spent: 40_000,
                    set_aside: 3_000_000,
                    starts: 2,
                },
                limit_micro_usd: 5_000_000,
                runs,
            }
        }

        #[test]
        fn an_allowed_computer_is_shown_before_it_asked_for_anything() {
            let seen = seen("mac", TakesWork::Taking, Vec::new());
            assert!(seen.shows && seen.known);
            // my-air may not start work here, and never asked.
            assert_eq!(seen.computers.len(), 1);
            let mini = &seen.computers[0];
            assert_eq!(mini.id, id("mini").to_string());
            assert!(mini.belongs && mini.allowed && mini.runs.is_empty());
            assert_eq!((mini.spent, mini.set_aside, mini.starts), (0, 0, 0));
            assert_eq!((mini.limit, mini.max_starts), (3_000_000, 20));
        }

        #[test]
        fn what_runs_is_first_and_its_money_is_not_called_spent() {
            let runs = vec![
                run(9, RunState::Refused(RunRefused::Busy), None),
                run(8, RunState::Running, None),
                run(7, RunState::Done, Some(40_000)),
                run(6, RunState::Stopped(Stop::Restarted), None),
                run(5, RunState::Failed("model".into()), Some(1)),
                run(4, RunState::Done, Some(2)),
            ];
            let seen = seen("mac", TakesWork::NoModel, vec![asked("air", runs)]);
            assert_eq!(seen.state, TakesWork::NoModel);
            let air = seen
                .computers
                .iter()
                .find(|each| each.id == id("air").to_string());
            let air = air.unwrap();
            assert!(air.belongs && !air.allowed);
            assert_eq!((air.spent, air.set_aside), (40_000, 3_000_000));
            assert_eq!((air.limit, air.starts), (5_000_000, 2));
            let shown: Vec<_> = air
                .runs
                .iter()
                .map(|run| (run.asked_at, run.state, run.cost))
                .collect();
            let counted = |micro_usd| RunCost::Counted { micro_usd };
            let all = 3_000_000;
            assert_eq!(
                shown,
                [
                    (
                        8,
                        RunHereState::Running,
                        RunCost::SetAside { micro_usd: all }
                    ),
                    (9, RunHereState::Refused, counted(0)),
                    (7, RunHereState::Done, counted(40_000)),
                    (6, RunHereState::Stopped, RunCost::All { micro_usd: all }),
                    (5, RunHereState::Failed, counted(1)),
                ]
            );
        }

        #[test]
        fn a_computer_that_left_still_shows_what_it_cost() {
            let done = vec![asked("gone", vec![run(7, RunState::Done, Some(40_000))])];
            let seen = seen("mac", TakesWork::Taking, done);
            let gone = seen.computers.last().unwrap();
            assert_eq!((gone.belongs, gone.allowed), (false, false));
            assert_eq!((&gone.name, gone.runs.len()), (&None, 1));
        }

        #[test]
        fn a_computer_that_is_not_the_first_shows_nothing() {
            let nothing = seen("mini", TakesWork::Taking, Vec::new());
            assert_eq!(nothing, WorkForOthers::default());
            // Unless something is still counted here, from when it was.
            let done = vec![asked("air", Vec::new())];
            assert!(seen("mini", TakesWork::Taking, done).shows);
        }

        #[test]
        fn what_could_not_be_read_is_not_called_nothing() {
            let mac = overview("mac");
            // Another ro has the runs, or the disk gave none of them.
            let unread = view(&mac, TakesWork::NotOpen, None, |_| None);
            assert!(unread.shows && !unread.known);
            assert_eq!(unread.computers.len(), 1, "the way to stop it stays");
            // The runs were read, and the limit of one that asked nothing was not.
            let half = view(&mac, TakesWork::Taking, Some(Vec::new()), |_| None);
            assert!(!half.known);
        }

        #[test]
        fn a_limit_its_person_chose_counts_also_before_the_first_request() {
            let of = |_: &DeviceId| Some(7_000_000);
            let seen = view(&overview("mac"), TakesWork::Taking, Some(Vec::new()), of);
            assert_eq!((seen.known, seen.computers[0].limit), (true, 7_000_000));
        }
    }
}

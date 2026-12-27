//! Agent work this computer does for the group's other computers. This build
//! does none: it says so to nobody, and refuses every start as turned off. What
//! it has is the layer below ([`ro_sync::household::runs`]): one for the whole
//! program, opened with the listener.
//!
//! Only a Mac listens, so only a Mac could be asked. On any other system there
//! is nothing here to stop or to offer.

use ro_sync::household::runs::Runs;
use std::sync::{Arc, OnceLock};

/// The runs of this program, once they are open.
static RUNS: OnceLock<Arc<Runs>> = OnceLock::new();

/// Whether this computer says to the others that it takes their work.
pub(crate) fn offers() -> bool {
    RUNS.get().is_some_and(|runs| runs.offers())
}

/// Stops all that runs here for others, before this computer starts over or
/// leaves its group.
pub(crate) fn stop_all() {
    #[cfg(test)]
    tests::STOPS.set(tests::stops() + 1);
    if let Some(runs) = RUNS.get() {
        runs.stop_all();
    }
}

/// Opens the runs of `data_dir` and starts their timer. None when that fails,
/// as when another ro has them: then no other computer's ask is answered.
#[cfg(target_os = "macos")]
pub(crate) fn open(data_dir: &std::path::Path) -> Option<Arc<Runs>> {
    let clock = Arc::new(ro_sync::household::runs::RunnerClock::new());
    let opened = Runs::open(data_dir, Arc::new(none::NoRunsYet), clock)
        .and_then(|runs| runs.start_timer().map(|()| runs));
    let Ok(runs) = opened else {
        eprintln!("sync: the agent work of other computers could not be opened");
        return None;
    };
    Some(Arc::clone(RUNS.get_or_init(|| runs)))
}

#[cfg(target_os = "macos")]
mod none {
    use ro_sync::household::hushall::remote::Agent;
    use ro_sync::household::hushall::run::RunState;
    use ro_sync::household::runs::{RunHost, RunKey, Work};

    /// The application's part of runs, in a build that has none.
    pub(super) struct NoRunsYet;

    impl RunHost for NoRunsYet {
        fn offers(&self) -> bool {
            false
        }

        fn agent(&self) -> Agent {
            Agent::Off
        }

        /// Never reached, since every start is refused as turned off. If it were,
        /// the work is over at once and cost nothing.
        fn start(&self, work: Work) {
            let why = RunState::Failed("this ro does no work for other computers".into());
            let _ = work.guard.finish(why, Some(0), None);
        }

        fn stop(&self, _: &RunKey) {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// How often this test called [`stop_all`].
        pub(super) static STOPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn stops() -> usize {
        STOPS.get()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_application_of_this_build_is_off_and_offers_nothing() {
        use ro_sync::household::hushall::remote::Agent;
        use ro_sync::household::runs::RunHost;
        // The layer refuses every start for one that is off
        // (`a_host_that_refuses_starts_nothing_and_says_off`, in ro-sync).
        assert_eq!(none::NoRunsYet.agent(), Agent::Off);
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(ro_sync::household::runs::RunnerClock::new());
        let runs = Runs::open(dir.path(), Arc::new(none::NoRunsYet), clock).unwrap();
        assert!(!runs.offers());
    }

    #[test]
    fn this_build_announces_no_runs() {
        assert!(!offers());
        // With nothing open, there is nothing to stop.
        stop_all();
    }
}

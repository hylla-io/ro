//! The steps of a quit, in order, and where a quit is. When the hard
//! deadline ends a quit, its log line names the step that held it, and a
//! wait that hits its own bound says which step and how long it waited.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A step of a quit. A quit only moves forward through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    /// Pages save their drafts.
    RendererFlush,
    /// Work's local tasks stop.
    #[cfg_attr(not(feature = "work-product"), allow(dead_code))]
    WorkOperations,
    /// The shell saves the session, checkpoints the store, runs the
    /// forget-on-quit wipes and tears the engine down.
    ShellAndStore,
    /// The main thread ends the event loop.
    EventLoopExit,
    /// Exit handlers run and the process exits.
    ProcessExit,
}

impl Step {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::RendererFlush => "renderer_flush",
            Self::WorkOperations => "work_operations",
            Self::ShellAndStore => "shell_and_store",
            Self::EventLoopExit => "event_loop_exit",
            Self::ProcessExit => "process_exit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entered {
    step: Step,
    at: Instant,
    started: Instant,
}

/// Where the current quit is.
#[derive(Default)]
pub(crate) struct Progress(Mutex<Option<Entered>>);

/// The step a quit was in, and for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Holder {
    pub(crate) step: Step,
    pub(crate) held: Duration,
    pub(crate) total: Duration,
}

impl Progress {
    /// Records that the quit entered `step` at `now`. A step before the
    /// current one is ignored. The first step starts a new quit: a quit the
    /// person cancelled during it leaves that step behind.
    pub(crate) fn enter(&self, step: Step, now: Instant) {
        let mut current = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if current.is_some_and(|current| step < current.step) {
            return;
        }
        let started = match *current {
            Some(current) if step != Step::RendererFlush => current.started,
            _ => now,
        };
        *current = Some(Entered {
            step,
            at: now,
            started,
        });
    }

    pub(crate) fn holder(&self, now: Instant) -> Option<Holder> {
        let current = *self.0.lock().unwrap_or_else(|error| error.into_inner());
        current.map(|entered| Holder {
            step: entered.step,
            held: now.saturating_duration_since(entered.at),
            total: now.saturating_duration_since(entered.started),
        })
    }
}

impl Holder {
    /// The line the hard-exit watchdog writes before it forces the exit.
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    pub(crate) fn deadline_line(&self) -> String {
        format!(
            "shutdown: the hard deadline came during step={}; that step had run {} ms of a {} ms quit",
            self.step.name(),
            self.held.as_millis(),
            self.total.as_millis()
        )
    }

    /// The line a clean end of the event loop writes.
    pub(crate) fn finished_line(&self, exit_code: Option<i32>) -> String {
        match exit_code {
            Some(code) => format!(
                "shutdown: the event loop ended {} ms after the quit began; exit code {code}",
                self.total.as_millis()
            ),
            None => format!(
                "shutdown: the event loop ended {} ms after the quit began",
                self.total.as_millis()
            ),
        }
    }
}

/// The line a wait writes when it hits its bound.
pub(crate) fn bound_line(step: Step, waited: Duration) -> String {
    format!(
        "shutdown: step={} hit its bound after {} ms",
        step.name(),
        waited.as_millis()
    )
}

/// Waits for `work` until `until` at most. Past the bound, the work is left
/// behind and the line says which step waited and how long.
#[cfg_attr(not(feature = "work-product"), allow(dead_code))]
pub(crate) async fn bounded<T>(
    step: Step,
    until: Instant,
    work: impl std::future::Future<Output = T>,
) -> Result<T, String> {
    let began = Instant::now();
    tokio::time::timeout_at(until.into(), work)
        .await
        .map_err(|_| bound_line(step, began.elapsed()))
}

/// Waits for `own` and for `other`, both at once: a slow one takes nothing of the
/// other's time.
#[cfg_attr(not(feature = "work-product"), allow(dead_code))]
pub(crate) async fn beside<T>(
    other: impl std::future::Future<Output = ()>,
    own: impl std::future::Future<Output = T>,
) -> T {
    tokio::join!(other, own).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_that_is_slow_to_end_does_not_keep_the_other_from_beginning() {
        let (tell, told) = tokio::sync::oneshot::channel();
        // The first ends only once the second began.
        let other = async { told.await.unwrap() };
        let own = async {
            tell.send(()).unwrap();
            7
        };
        let both = tokio::time::timeout(Duration::from_secs(5), beside(other, own));
        assert_eq!(both.await, Ok(7));
    }

    #[test]
    fn a_quit_moves_forward_and_names_the_step_that_holds_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let progress = Progress::default();
        assert_eq!(progress.holder(at(0)), None);
        // (step entered, when, step reported at +5 ms, held, total)
        let table = [
            (Step::RendererFlush, 0, Step::RendererFlush, 5, 5),
            (Step::WorkOperations, 100, Step::WorkOperations, 5, 105),
            (Step::ShellAndStore, 300, Step::ShellAndStore, 5, 305),
            // A late call for an earlier step changes nothing.
            (Step::WorkOperations, 400, Step::ShellAndStore, 105, 405),
            (Step::EventLoopExit, 900, Step::EventLoopExit, 5, 905),
            (Step::ProcessExit, 950, Step::ProcessExit, 5, 955),
        ];
        for (step, when, reported, held, total) in table {
            progress.enter(step, at(when));
            assert_eq!(
                progress.holder(at(when + 5)),
                Some(Holder {
                    step: reported,
                    held: Duration::from_millis(held),
                    total: Duration::from_millis(total),
                }),
                "{step:?} at {when}"
            );
        }
    }

    #[test]
    fn a_new_quit_after_a_cancelled_one_starts_its_own_clock() {
        let start = Instant::now();
        let progress = Progress::default();
        progress.enter(Step::RendererFlush, start);
        let again = start + Duration::from_secs(60);
        progress.enter(Step::RendererFlush, again);
        progress.enter(Step::WorkOperations, again + Duration::from_millis(10));
        let holder = progress.holder(again + Duration::from_millis(20)).unwrap();
        assert_eq!(holder.total, Duration::from_millis(20));
    }

    #[test]
    fn the_lines_name_the_step_and_the_time() {
        let holder = Holder {
            step: Step::ShellAndStore,
            held: Duration::from_millis(9000),
            total: Duration::from_millis(12000),
        };
        assert_eq!(
            holder.deadline_line(),
            "shutdown: the hard deadline came during step=shell_and_store; that step had run 9000 ms of a 12000 ms quit"
        );
        assert_eq!(
            holder.finished_line(Some(0)),
            "shutdown: the event loop ended 12000 ms after the quit began; exit code 0"
        );
        assert_eq!(
            holder.finished_line(None),
            "shutdown: the event loop ended 12000 ms after the quit began"
        );
        assert_eq!(
            bound_line(Step::WorkOperations, Duration::from_millis(2000)),
            "shutdown: step=work_operations hit its bound after 2000 ms"
        );
    }

    #[tokio::test]
    async fn a_hung_step_ends_at_its_bound_and_a_finished_one_keeps_its_answer() {
        let past = Instant::now();
        let hung = bounded(Step::WorkOperations, past, std::future::pending::<bool>()).await;
        let line = hung.unwrap_err();
        assert!(
            line.starts_with("shutdown: step=work_operations hit its bound after "),
            "{line}"
        );
        let later = Instant::now() + Duration::from_secs(60);
        let done = bounded(Step::WorkOperations, later, async { true }).await;
        assert_eq!(done, Ok(true));
    }
}

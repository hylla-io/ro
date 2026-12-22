// SPDX-License-Identifier: Apache-2.0

//! A system termination that waits for the host, as plain data.
//!
//! `applicationShouldTerminate:` answers `NSTerminateLater`. AppKit then
//! waits inside `terminate:` until `replyToApplicationShouldTerminate:`,
//! running the main run loop in a modal mode. `[NSApp run]` cannot return
//! while `terminate:` is on its stack, so `stop:` never ends that wait: the
//! reply has to come from inside it. AppKit then calls
//! `applicationWillTerminate:` and exits the process itself.
//!
//! This file depends on nothing, so ro's desktop tests compile it as well.

/// Where a system termination is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Termination {
    /// No system termination waits for a reply.
    #[default]
    Idle,
    /// AppKit waits for the reply.
    Waiting,
    /// The reply was sent. Nothing sends it again.
    Replied,
}

/// What the event loop does when the host asks it to exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitStep {
    /// No termination waits: stop `[NSApp run]`, as upstream does.
    StopRunLoop,
    /// Deliver `LoopDestroyed`, then reply YES.
    DestroyThenReply,
    /// The reply was already sent.
    Nothing,
}

/// What the termination deadline does when it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeadlineStep {
    /// The termination is over.
    Nothing,
    /// A host callback holds the loop state: look again soon.
    LookAgain,
    /// Exit unsuccessfully: set exit code 1, deliver `LoopDestroyed`, then
    /// reply YES. The code is 1 even when the host already chose one, so the
    /// host's own record of a late quit and the process agree.
    ExitUnsuccessfully,
}

/// What `applicationShouldTerminate:` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deferral {
    /// The first ask: start the deadline and wait for the host.
    StartDeadline,
    /// A reply is already owed: keep waiting for it.
    AlreadyWaiting,
    /// The reply was already sent and the host is done: AppKit may end now.
    AlreadyReplied,
}

/// `NSTerminateNow`.
pub(crate) const TERMINATE_NOW: usize = 1;
/// `NSTerminateLater`.
pub(crate) const TERMINATE_LATER: usize = 2;

impl Deferral {
    /// The answer to `applicationShouldTerminate:`. After the reply nothing
    /// would reply again, so a later ask must not wait for one.
    pub(crate) fn answer(self) -> usize {
        match self {
            Self::StartDeadline | Self::AlreadyWaiting => TERMINATE_LATER,
            Self::AlreadyReplied => TERMINATE_NOW,
        }
    }
}

impl Termination {
    /// `applicationShouldTerminate:` asked. Only the first ask starts the
    /// deadline.
    pub(crate) fn defer(&mut self) -> Deferral {
        match *self {
            Self::Idle => {
                *self = Self::Waiting;
                Deferral::StartDeadline
            }
            Self::Waiting => Deferral::AlreadyWaiting,
            Self::Replied => Deferral::AlreadyReplied,
        }
    }

    /// The host asked the event loop to exit.
    pub(crate) fn exit_requested(&mut self) -> ExitStep {
        match *self {
            Self::Idle => ExitStep::StopRunLoop,
            Self::Waiting => {
                *self = Self::Replied;
                ExitStep::DestroyThenReply
            }
            Self::Replied => ExitStep::Nothing,
        }
    }

    /// The termination deadline fired. `busy`: a host callback holds the
    /// loop state, so touching it now would lock it again on this thread.
    pub(crate) fn deadline(&mut self, busy: bool) -> DeadlineStep {
        match *self {
            Self::Waiting if busy => DeadlineStep::LookAgain,
            Self::Waiting => {
                *self = Self::Replied;
                DeadlineStep::ExitUnsuccessfully
            }
            Self::Idle | Self::Replied => DeadlineStep::Nothing,
        }
    }

    /// `[NSApp run]` returned, or AppKit calls `applicationWillTerminate:`.
    /// True when a reply is still owed: send it after `LoopDestroyed`.
    pub(crate) fn take_reply(&mut self) -> bool {
        if *self == Self::Waiting {
            *self = Self::Replied;
            return true;
        }
        false
    }

    /// AppKit exits with code 0 after `applicationWillTerminate:`. A replied
    /// termination keeps the host's code instead.
    pub(crate) fn exit_code_to_keep(self, code: i32) -> Option<i32> {
        (self == Self::Replied && code != 0).then_some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One event a run can see, in order.
    #[derive(Clone, Copy, Debug)]
    enum Event {
        ShouldTerminate,
        HostExit,
        Deadline { busy: bool },
        LoopReturned,
    }

    /// What a run did.
    #[derive(Debug, Default)]
    struct Run {
        replies: usize,
        stops: usize,
        destroyed: usize,
        /// Each answer to `applicationShouldTerminate:`, in order.
        answers: Vec<usize>,
        state: Termination,
    }

    /// Plays events and counts replies, as AppState does with AppKit.
    fn play(events: &[Event]) -> Run {
        let mut run = Run::default();
        for event in events {
            match *event {
                Event::ShouldTerminate => {
                    run.answers.push(run.state.defer().answer());
                }
                Event::HostExit => match run.state.exit_requested() {
                    ExitStep::StopRunLoop => run.stops += 1,
                    ExitStep::DestroyThenReply => {
                        run.destroyed += 1;
                        run.replies += 1;
                    }
                    ExitStep::Nothing => {}
                },
                Event::Deadline { busy } => {
                    if run.state.deadline(busy) == DeadlineStep::ExitUnsuccessfully {
                        run.destroyed += 1;
                        run.replies += 1;
                    }
                }
                Event::LoopReturned => {
                    if run.destroyed == 0 {
                        run.destroyed += 1;
                    }
                    if run.state.take_reply() {
                        run.replies += 1;
                    }
                }
            }
        }
        run
    }

    #[test]
    fn every_path_replies_once_and_destroys_the_loop_once() {
        use Event::*;
        const LATER: usize = TERMINATE_LATER;
        const NOW: usize = TERMINATE_NOW;
        let busy = Deadline { busy: true };
        let free = Deadline { busy: false };
        // (events, replies, stops of [NSApp run], answers to AppKit's asks)
        let table: &[(&[Event], usize, usize, &[usize])] = &[
            // Dock Quit, logout, an Apple-event quit: the host finishes in time.
            (&[ShouldTerminate, HostExit], 1, 0, &[LATER]),
            (&[ShouldTerminate, HostExit, free], 1, 0, &[LATER]),
            (
                &[ShouldTerminate, HostExit, HostExit, LoopReturned],
                1,
                0,
                &[LATER],
            ),
            // A host step hangs: the deadline replies.
            (&[ShouldTerminate, free], 1, 0, &[LATER]),
            (
                &[ShouldTerminate, free, HostExit, LoopReturned],
                1,
                0,
                &[LATER],
            ),
            // The deadline meets a busy loop state, then looks again.
            (&[ShouldTerminate, busy, busy, free], 1, 0, &[LATER]),
            (&[ShouldTerminate, busy, HostExit], 1, 0, &[LATER]),
            // AppKit asks twice while the reply is owed.
            (
                &[ShouldTerminate, ShouldTerminate, HostExit],
                1,
                0,
                &[LATER, LATER],
            ),
            // AppKit asks again after the reply: nothing would reply again,
            // so it may end at once.
            (
                &[ShouldTerminate, HostExit, ShouldTerminate],
                1,
                0,
                &[LATER, NOW],
            ),
            (
                &[ShouldTerminate, free, ShouldTerminate],
                1,
                0,
                &[LATER, NOW],
            ),
            (
                &[ShouldTerminate, ShouldTerminate, HostExit, ShouldTerminate],
                1,
                0,
                &[LATER, LATER, NOW],
            ),
            (
                &[
                    ShouldTerminate,
                    HostExit,
                    ShouldTerminate,
                    free,
                    LoopReturned,
                ],
                1,
                0,
                &[LATER, NOW],
            ),
            // Cmd-Q: the host's own quit, no system termination.
            (&[HostExit, LoopReturned], 0, 1, &[]),
            // A system termination after the host stopped the loop.
            (&[HostExit, ShouldTerminate, LoopReturned], 1, 1, &[LATER]),
            (
                &[HostExit, ShouldTerminate, LoopReturned, ShouldTerminate],
                1,
                1,
                &[LATER, NOW],
            ),
        ];
        for (events, replies, stops, answers) in table {
            let run = play(events);
            assert_eq!(run.replies, *replies, "{events:?}");
            assert_eq!(run.stops, *stops, "{events:?}");
            assert_eq!(run.answers, *answers, "{events:?}");
            assert!(run.destroyed <= 1, "{events:?}");
            if *replies == 1 {
                assert_eq!(run.state, Termination::Replied, "{events:?}");
            }
        }
    }

    #[test]
    fn appkit_waits_only_while_a_reply_is_owed() {
        let mut state = Termination::default();
        assert_eq!(state.defer(), Deferral::StartDeadline);
        assert_eq!(state.defer(), Deferral::AlreadyWaiting);
        assert_eq!(state.exit_requested(), ExitStep::DestroyThenReply);
        assert_eq!(state.defer(), Deferral::AlreadyReplied);
        let answers = [
            (Deferral::StartDeadline, 2),
            (Deferral::AlreadyWaiting, 2),
            (Deferral::AlreadyReplied, 1),
        ];
        for (deferral, answer) in answers {
            assert_eq!(deferral.answer(), answer, "{deferral:?}");
        }
    }

    #[test]
    fn a_waiting_termination_never_stops_the_run_loop() {
        let mut state = Termination::default();
        assert_eq!(state.defer(), Deferral::StartDeadline);
        assert_eq!(state.exit_requested(), ExitStep::DestroyThenReply);
        assert_eq!(state.exit_requested(), ExitStep::Nothing);
        assert!(!state.take_reply());
    }

    #[test]
    fn the_deadline_fails_once_and_waits_out_a_busy_loop() {
        // (busy at each firing, the steps it takes)
        let table: &[(&[bool], &[DeadlineStep])] = &[
            (
                &[false, false],
                &[DeadlineStep::ExitUnsuccessfully, DeadlineStep::Nothing],
            ),
            (
                &[true, true, false],
                &[
                    DeadlineStep::LookAgain,
                    DeadlineStep::LookAgain,
                    DeadlineStep::ExitUnsuccessfully,
                ],
            ),
        ];
        for (busy, steps) in table {
            let mut state = Termination::default();
            state.defer();
            let taken: Vec<_> = busy.iter().map(|busy| state.deadline(*busy)).collect();
            assert_eq!(taken, *steps, "{busy:?}");
        }
        for state in [Termination::Idle, Termination::Replied] {
            for busy in [false, true] {
                let mut state = state;
                assert_eq!(state.deadline(busy), DeadlineStep::Nothing, "{state:?}");
            }
        }
    }

    #[test]
    fn only_a_replied_termination_keeps_a_failing_exit_code() {
        let cases = [
            (Termination::Idle, 1, None),
            (Termination::Waiting, 1, None),
            (Termination::Replied, 0, None),
            (Termination::Replied, 1, Some(1)),
        ];
        for (state, code, kept) in cases {
            assert_eq!(state.exit_code_to_keep(code), kept, "{state:?} {code}");
        }
    }
}

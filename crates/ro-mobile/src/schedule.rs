//! When the phone syncs with the Mac. The Mac never calls the phone, so the
//! phone syncs at launch, when it comes to the front, every minute while in
//! front, right after pairing, and when the person asks. Leaving the front
//! also syncs, in a background task (`app::sync::run_leaving`). A change to
//! the library or to this device's open tabs syncs them alone two seconds
//! later ([`Trigger::Changed`]), so other devices see it soon. While the
//! Devices view is open the phone exchanges its tabs every 15 seconds, and
//! opening the view exchanges them at once unless a run went a moment ago
//! ([`Trigger::Devices`]).

use std::time::{Duration, Instant};

/// Time between syncs while the app is in front.
pub const PERIOD: Duration = Duration::from_secs(60);
/// Coming to the front again this soon after a sync does not sync again.
const FOREGROUND_GAP: Duration = Duration::from_secs(30);
/// A change syncs this long after the last change, so a burst goes as one.
pub const CHANGE_DELAY: Duration = Duration::from_secs(2);
/// A change waits at most this long, however long the burst goes on.
pub const CHANGE_MAX_DELAY: Duration = Duration::from_secs(10);
/// Time between exchanges while the Devices view is open in front.
pub const WATCH_PERIOD: Duration = Duration::from_secs(15);
/// Opening the Devices view this soon after a sync does not sync again, so
/// opening and closing it over and over never floods the Mac.
pub const DEVICES_GAP: Duration = Duration::from_secs(5);
/// A timer wakes a little early or late; this much slack keeps a rhythm
/// from slipping to twice its period.
const SLACK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Launch,
    Foreground,
    Periodic,
    Paired,
    Manual,
    /// The library or this device's open tabs changed.
    Changed,
    /// The Devices view opened, or its 15-second poll came round.
    Devices,
}

/// What one run syncs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// History, then the library and open tabs.
    Full,
    /// The library and open tabs only.
    State,
}

impl Trigger {
    pub fn scope(self) -> Scope {
        match self {
            Self::Changed | Self::Devices => Scope::State,
            _ => Scope::Full,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingChange {
    first: Instant,
    last: Instant,
}

impl PendingChange {
    fn due(self) -> Instant {
        (self.last + CHANGE_DELAY).min(self.first + CHANGE_MAX_DELAY)
    }
}

#[derive(Debug, Default)]
pub struct Schedule {
    last_attempt: Option<Instant>,
    change: Option<PendingChange>,
    /// The Devices view is open: the other devices' tabs are being read.
    watching: bool,
}

impl Schedule {
    /// Notes whether the Devices view is open.
    pub fn watch(&mut self, watching: bool) {
        self.watching = watching;
    }

    /// The time between runs while in front.
    fn period(&self) -> Duration {
        if self.watching {
            WATCH_PERIOD
        } else {
            PERIOD
        }
    }

    /// Notes a change that other devices should see soon.
    pub fn changed(&mut self, now: Instant) {
        self.change = Some(match self.change {
            Some(pending) => PendingChange {
                first: pending.first,
                last: now.max(pending.last),
            },
            None => PendingChange {
                first: now,
                last: now,
            },
        });
    }

    /// When the noted change is due to sync.
    pub fn change_due(&self) -> Option<Instant> {
        self.change.map(PendingChange::due)
    }

    /// What is due now, if anything, when the worker wakes on its own.
    pub fn due(&self, now: Instant, foreground: bool) -> Option<Trigger> {
        if self.change_due().is_some_and(|due| due <= now) {
            return Some(Trigger::Changed);
        }
        if !foreground {
            return None;
        }
        // While the Devices view is open the poll goes every 15 seconds, and
        // carries the open tabs alone: the history waits for the next full run.
        match self
            .last_attempt
            .map(|at| now.saturating_duration_since(at))
        {
            None => Some(Trigger::Periodic),
            Some(gap) if gap + SLACK >= PERIOD => Some(Trigger::Periodic),
            Some(gap) if self.watching && gap + SLACK >= WATCH_PERIOD => Some(Trigger::Devices),
            Some(_) => None,
        }
    }

    /// How long the worker may wait for a trigger before something is due.
    pub fn wait(&self, now: Instant, foreground: bool) -> Duration {
        let period = match (foreground, self.last_attempt) {
            (true, Some(at)) => (at + self.period()).saturating_duration_since(now),
            _ => PERIOD,
        };
        self.change_due()
            .map_or(period, |due| due.saturating_duration_since(now).min(period))
    }

    /// Whether to sync now; when it says yes, it counts as an attempt.
    pub fn should_run(
        &mut self,
        trigger: Trigger,
        now: Instant,
        paired: bool,
        enabled: bool,
        foreground: bool,
    ) -> bool {
        if !paired || !enabled {
            // A change noted now cannot go; pairing or turning sync on
            // starts a run that carries everything.
            self.change = None;
            return false;
        }
        let since = self
            .last_attempt
            .map(|at| now.saturating_duration_since(at));
        let due = match trigger {
            Trigger::Launch | Trigger::Paired | Trigger::Manual => true,
            Trigger::Foreground => since.is_none_or(|gap| gap >= FOREGROUND_GAP),
            Trigger::Periodic => foreground && since.is_none_or(|gap| gap + SLACK >= PERIOD),
            Trigger::Changed => self.change_due().is_some_and(|due| due <= now),
            // Opening the view, or its poll: never twice within a few seconds.
            Trigger::Devices => foreground && since.is_none_or(|gap| gap >= DEVICES_GAP),
        };
        if due {
            self.last_attempt = Some(now);
            // This run carries every change noted up to now.
            if self.change.is_some_and(|pending| pending.last <= now) {
                self.change = None;
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_cases() {
        let s = Duration::from_secs;
        // (name, trigger, seconds since the last attempt, paired, enabled, foreground, runs)
        let cases = [
            (
                "unpaired never syncs",
                Trigger::Manual,
                None,
                false,
                true,
                true,
                false,
            ),
            (
                "turned off never syncs",
                Trigger::Launch,
                None,
                true,
                false,
                true,
                false,
            ),
            (
                "launch syncs",
                Trigger::Launch,
                Some(1),
                true,
                true,
                true,
                true,
            ),
            (
                "pairing syncs",
                Trigger::Paired,
                Some(1),
                true,
                true,
                true,
                true,
            ),
            (
                "asking syncs",
                Trigger::Manual,
                Some(1),
                true,
                true,
                true,
                true,
            ),
            (
                "front right after a sync waits",
                Trigger::Foreground,
                Some(5),
                true,
                true,
                true,
                false,
            ),
            (
                "front later syncs",
                Trigger::Foreground,
                Some(31),
                true,
                true,
                true,
                true,
            ),
            (
                "first front syncs",
                Trigger::Foreground,
                None,
                true,
                true,
                true,
                true,
            ),
            (
                "timer in front syncs",
                Trigger::Periodic,
                Some(60),
                true,
                true,
                true,
                true,
            ),
            (
                "timer a bit early syncs",
                Trigger::Periodic,
                Some(59),
                true,
                true,
                true,
                true,
            ),
            (
                "timer too early waits",
                Trigger::Periodic,
                Some(30),
                true,
                true,
                true,
                false,
            ),
            (
                "timer in back waits",
                Trigger::Periodic,
                Some(900),
                true,
                true,
                false,
                false,
            ),
            (
                "opening the devices syncs",
                Trigger::Devices,
                Some(5),
                true,
                true,
                true,
                true,
            ),
            (
                "opening the devices first syncs",
                Trigger::Devices,
                None,
                true,
                true,
                true,
                true,
            ),
            (
                "opening the devices right after a sync waits",
                Trigger::Devices,
                Some(4),
                true,
                true,
                true,
                false,
            ),
            (
                "the devices in back wait",
                Trigger::Devices,
                Some(900),
                true,
                true,
                false,
                false,
            ),
            (
                "the devices unpaired never sync",
                Trigger::Devices,
                Some(900),
                false,
                true,
                true,
                false,
            ),
        ];
        let base = Instant::now();
        for (name, trigger, since, paired, enabled, foreground, runs) in cases {
            let mut schedule = Schedule::default();
            let now = base + s(3600);
            if let Some(since) = since {
                schedule.last_attempt = Some(now - s(since));
            }
            let got = schedule.should_run(trigger, now, paired, enabled, foreground);
            assert_eq!(got, runs, "{name}");
            assert_eq!(
                schedule.last_attempt == Some(now),
                runs,
                "{name}: attempt kept"
            );
        }
    }

    #[test]
    fn a_change_syncs_two_seconds_after_the_last_one_and_never_waits_past_ten() {
        let s = Duration::from_secs;
        let base = Instant::now();
        let mut schedule = Schedule::default();
        assert_eq!(schedule.due(base, true), Some(Trigger::Periodic));
        assert!(schedule.should_run(Trigger::Launch, base, true, true, true));
        assert_eq!(schedule.due(base, true), None);

        schedule.changed(base + s(1));
        assert_eq!(schedule.change_due(), Some(base + s(3)));
        assert_eq!(schedule.wait(base + s(1), true), s(2));
        assert!(
            !schedule.should_run(Trigger::Changed, base + s(2), true, true, true),
            "too soon"
        );
        // A burst: each change pushes it out, up to ten seconds after the first.
        for at in 2..12 {
            schedule.changed(base + s(at));
        }
        assert_eq!(schedule.change_due(), Some(base + s(11)));
        assert_eq!(schedule.due(base + s(11), false), Some(Trigger::Changed));
        assert!(schedule.should_run(Trigger::Changed, base + s(11), true, true, false));
        assert_eq!(schedule.change_due(), None, "the run carried it");
        assert!(
            !schedule.should_run(Trigger::Changed, base + s(20), true, true, true),
            "nothing left"
        );
        assert_eq!(Trigger::Changed.scope(), Scope::State);
        assert_eq!(Trigger::Periodic.scope(), Scope::Full);
    }

    #[test]
    fn any_run_carries_a_pending_change_and_unpaired_changes_never_sync() {
        let s = Duration::from_secs;
        let base = Instant::now();
        let mut schedule = Schedule::default();
        schedule.changed(base);
        assert!(!schedule.should_run(Trigger::Changed, base + s(5), false, true, true));
        assert_eq!(
            schedule.change_due(),
            None,
            "nothing can go, so nothing waits"
        );
        schedule.changed(base);
        assert!(!schedule.should_run(Trigger::Changed, base + s(5), true, false, true));
        assert!(schedule.should_run(Trigger::Manual, base + s(1), true, true, true));
        assert_eq!(schedule.change_due(), None);
        // A change made after the run started waits for the next one.
        schedule.changed(base + s(9));
        assert!(schedule.should_run(Trigger::Manual, base + s(8), true, true, true));
        assert_eq!(schedule.change_due(), Some(base + s(11)));
    }

    #[test]
    fn the_worker_waits_for_the_period_or_the_change_whichever_is_first() {
        let s = Duration::from_secs;
        let base = Instant::now();
        let mut schedule = Schedule::default();
        assert_eq!(schedule.wait(base, false), PERIOD);
        assert!(schedule.should_run(Trigger::Launch, base, true, true, true));
        assert_eq!(schedule.wait(base + s(15), true), s(45));
        assert_eq!(schedule.wait(base + s(15), false), PERIOD, "in back");
        schedule.changed(base + s(20));
        assert_eq!(schedule.wait(base + s(20), true), s(2));
        assert_eq!(schedule.wait(base + s(30), true), Duration::ZERO, "overdue");
        assert_eq!(schedule.due(base + s(61), true), Some(Trigger::Changed));
    }

    #[test]
    fn the_open_devices_view_polls_every_fifteen_seconds_for_tabs_alone() {
        let s = Duration::from_secs;
        let base = Instant::now();
        let mut schedule = Schedule::default();
        assert!(schedule.should_run(Trigger::Launch, base, true, true, true));
        assert_eq!(schedule.due(base + s(15), true), None, "closed: a minute");
        assert_eq!(schedule.wait(base + s(15), true), s(45));

        schedule.watch(true);
        assert_eq!(schedule.wait(base + s(5), true), s(10));
        assert_eq!(schedule.due(base + s(10), true), None, "too soon");
        assert_eq!(
            schedule.due(base + s(14), true),
            Some(Trigger::Devices),
            "a second early"
        );
        assert_eq!(schedule.due(base + s(15), false), None, "never in back");
        assert_eq!(schedule.wait(base + s(15), false), PERIOD, "in back");
        assert!(schedule.should_run(Trigger::Devices, base + s(15), true, true, true));
        assert_eq!(Trigger::Devices.scope(), Scope::State, "the tabs alone");
        // Opening it again at once does not stampede.
        assert!(!schedule.should_run(Trigger::Devices, base + s(17), true, true, true));
        assert!(schedule.should_run(Trigger::Devices, base + s(20), true, true, true));

        schedule.watch(false);
        assert_eq!(
            schedule.due(base + s(40), true),
            None,
            "closed again: a minute"
        );
        assert_eq!(schedule.wait(base + s(40), true), s(40));
        assert_eq!(schedule.due(base + s(80), true), Some(Trigger::Periodic));
    }
}

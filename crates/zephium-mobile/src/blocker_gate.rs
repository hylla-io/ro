//! When a page view may start a load while ad and tracker blocking gets
//! ready, as plain data.
//!
//! WebKit compiles the bundled rule list on the first launch after an
//! install (seconds) and looks the compiled list up on every later launch
//! (asynchronous too). A rule list added to a view after its load started
//! does not stop the requests already made, so with blocking on, a view's
//! load waits here until the list is attached to it. The list is attached to
//! every view ([`Plan::apply_rules`]) before any held load is let go.
//!
//! Which loads wait: only in the launch wait, from launch until the list is
//! attached, the limit passes, the list fails, or blocking is switched off.
//! In it, every address the app loads into a view waits: a new, restored or
//! typed one, a link from another app, an applet, the clean address of a
//! link stripped of tracking codes. Back, forward, reload and pull to
//! refresh step through a view's own history, and in the launch wait that
//! holds no web page (every web address waited), so they fetch nothing a
//! rule could stop; a view whose load waits keeps waiting through them. A
//! link tapped inside a page is not held: WebKit starts it, and holding it
//! would mean cancelling the navigation and loading it again by address,
//! which loses a form's data and its place in history. In the launch wait
//! only an app's built-in page (debug builds) shows links at all. Stop
//! drops a waiting load.
//!
//! After the launch wait ends, nothing waits again: the person has been told
//! blocking is not on, so a retry, or switching blocking on again, makes the
//! list in the background and attaches it to every view when it comes.
//!
//! The wait is bounded: past [`RULES_WAIT`], or when the list cannot be
//! made, held pages load without it and the person is told so, with a way
//! to try again. With blocking off, nothing waits.

use std::time::Duration;

use crate::contract::BlockerStatus;

/// How long pages wait for the rule list before they load without it. On a
/// fresh install in the iOS 27.2 simulator (iPhone 18 Pro, M-series Mac),
/// the held first page was asked for 4.9 to 6.1 s after launch, against 1.2
/// to 1.5 s once the list was compiled: the first compile costs about 3.5 to
/// 4.5 s there. An older phone is slower. The limit leaves several times
/// that, and stays well inside the release smoke check's 40 s.
pub const RULES_WAIT: Duration = Duration::from_secs(20);

/// Whether a load at `url` must wait for the rules: everything but an empty
/// page and the app's own built-in pages, which make no requests a rule
/// could stop. An applet waits as a web page does: its page can reach the
/// network.
pub fn needs_rules(url: &str) -> bool {
    !(url.is_empty()
        || url == crate::model::NEW_TAB_URL
        || url == "about:blank"
        || url == "about:srcdoc"
        || crate::test_pages::builtin_html(url).is_some())
}

/// Where the rule list stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rules {
    /// Looked up or compiled in the launch wait: loads wait for it.
    Waiting,
    /// Here, and attached to every view while blocking is on.
    Ready,
    /// Still being made, past the launch wait: pages load without it.
    Late,
    /// Could not be made: pages load without it until a retry.
    Failed,
}

/// What the person is told, once, as the rules' state changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The limit passed: pages open without blocking for now.
    Late,
    /// The list could not be made: pages open without blocking.
    Failed,
    /// Blocking is on now, after a notice that it was not.
    Active,
}

impl Notice {
    pub fn text(self) -> &'static str {
        match self {
            Notice::Late => {
                "Ad and tracker blocking is not on yet. Pages open without it until it is ready."
            }
            Notice::Failed => {
                "Ad and tracker blocking could not start. Pages open without it. You can try again in Settings."
            }
            Notice::Active => "Ad and tracker blocking is on now.",
        }
    }
}

/// What one change to the gate asks of the caller, in two phases.
///
/// The caller holds its map of views while it changes the gate, and attaches
/// or removes the list there ([`Plan::apply_rules`]): that needs the views.
/// Every other step ([`Plan::then`]) runs after that borrow ends, in order:
/// a load reports at once through key-value observing, and starting the
/// rules or arming the limit can come back into the gate at once (a build
/// with no list fails inside the call), which must find the map free. So the
/// list is always attached before any load the same change lets go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Add the list to every view while blocking is on, remove it while off;
    /// inside the borrow, first.
    pub apply_rules: bool,
    /// The steps after the borrow, in order.
    pub then: Vec<Action>,
}

/// One step after the borrow of the views ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Tell(Notice),
    /// Start view `id` loading `url`.
    Load {
        id: String,
        url: String,
    },
    /// Call [`Gate::deadline`] with this attempt after [`RULES_WAIT`].
    ArmDeadline(u32),
    /// Look the list up, or compile it.
    StartRules,
}

/// The page side of the gate, for [`run`]: the app's views, or a test's.
pub trait Views {
    /// Changes the gate with `change` while the views are borrowed, adds or
    /// removes the list on every view when the plan says so, and ends the
    /// borrow before it returns the plan.
    fn change(&self, change: impl FnOnce(&mut Gate) -> Plan) -> Plan;
    /// Starts view `id` loading `url`, if the view is still there.
    fn load(&self, id: &str, url: &str);
    fn start_rules(&self);
    fn arm_deadline(&self, attempt: u32);
    fn tell(&self, notice: Notice);
    /// Loads were let go: the views that waited show now.
    fn released(&self);
}

/// Changes the gate and runs its plan: the list inside the borrow, every
/// other step after it, so a step may change the gate again at once.
pub fn run(views: &impl Views, change: impl FnOnce(&mut Gate) -> Plan) {
    let plan = views.change(change);
    let mut released = false;
    for action in plan.then {
        match action {
            Action::Tell(notice) => views.tell(notice),
            Action::Load { id, url } => {
                views.load(&id, &url);
                released = true;
            }
            Action::ArmDeadline(attempt) => views.arm_deadline(attempt),
            Action::StartRules => views.start_rules(),
        }
    }
    if released {
        views.released();
    }
}

/// The blocking switch and the rule list, and the loads that wait for them.
#[derive(Debug, Clone)]
pub struct Gate {
    /// `None` until the saved settings are read: loads wait.
    setting: Option<bool>,
    rules: Rules,
    attempt: u32,
    /// Waiting loads, one per view, oldest first.
    held: Vec<(String, String)>,
    /// The person was told blocking is not on: they hear when it is.
    told_off: bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            setting: None,
            rules: Rules::Waiting,
            attempt: 0,
            held: Vec::new(),
            told_off: false,
        }
    }
}

impl Gate {
    /// The rules are attached to views: blocking is on and the list is here.
    pub fn active(&self) -> bool {
        self.setting == Some(true) && self.rules == Rules::Ready
    }

    /// A load may start now without breaking the promise.
    fn open(&self) -> bool {
        match (self.setting, self.rules) {
            (Some(false), _) => true,
            // The launch wait.
            (_, Rules::Waiting) => false,
            // The list is here, but whether to attach it is not known yet.
            (None, Rules::Ready) => false,
            (Some(true), Rules::Ready) => true,
            // Past the launch wait, the setting read or not: nothing waits.
            (_, Rules::Late | Rules::Failed) => true,
        }
    }

    /// What the chrome shows.
    pub fn status(&self) -> BlockerStatus {
        match (self.setting, self.rules) {
            (Some(false), _) => BlockerStatus::Off,
            (_, Rules::Ready) => BlockerStatus::Ready,
            (_, Rules::Waiting) => BlockerStatus::Preparing,
            (_, Rules::Late) => BlockerStatus::Late,
            (_, Rules::Failed) => BlockerStatus::Failed,
        }
    }

    /// What the person is to hear again when the chrome starts: a notice
    /// sent before the chrome listened is lost (a build with no list fails
    /// at launch, before the chrome is up). None while blocking is on or off
    /// as asked.
    pub fn standing_notice(&self) -> Option<Notice> {
        match (self.setting, self.rules) {
            (Some(true), Rules::Late) => Some(Notice::Late),
            (Some(true), Rules::Failed) => Some(Notice::Failed),
            _ => None,
        }
    }

    /// Whether view `id` has a load waiting.
    pub fn holds(&self, id: &str) -> bool {
        self.held.iter().any(|(held, _)| held == id)
    }

    /// Where view `id` shows, given where the layout puts it (`placed`):
    /// nowhere while its load waits; the chrome says why in its place.
    pub fn shown_at<'a, P>(&self, id: &str, placed: Option<&'a P>) -> Option<&'a P> {
        placed.filter(|_| !self.holds(id))
    }

    /// Tells the person blocking is not on, while it is switched on.
    fn tell_off(&mut self, notice: Notice, plan: &mut Plan) {
        if self.setting == Some(true) {
            self.told_off = true;
            plan.then.push(Action::Tell(notice));
        }
    }

    /// Lets every waiting load go, if loads may start now.
    fn release(&mut self, plan: &mut Plan) {
        if !self.open() {
            return;
        }
        plan.then.extend(
            self.held
                .drain(..)
                .map(|(id, url)| Action::Load { id, url }),
        );
    }

    /// View `id` asks to load `url`: true to start it now, false when it
    /// waits until the rules are attached. A newer request from the same
    /// view replaces its waiting one.
    pub fn request(&mut self, id: &str, url: &str) -> bool {
        self.held.retain(|(held, _)| held != id);
        if self.open() || !needs_rules(url) {
            return true;
        }
        self.held.push((id.to_owned(), url.to_owned()));
        false
    }

    /// View `id` is gone, or the person stopped its load: its waiting load
    /// goes. True when one was waiting.
    pub fn forget(&mut self, id: &str) -> bool {
        let before = self.held.len();
        self.held.retain(|(held, _)| held != id);
        self.held.len() != before
    }

    /// The saved setting was read, or the person changed it. Switching off
    /// ends the launch wait.
    pub fn setting(&mut self, on: bool) -> Plan {
        let was = self.setting;
        self.setting = Some(on);
        let mut plan = Plan {
            apply_rules: self.rules == Rules::Ready,
            then: Vec::new(),
        };
        if !on && self.rules == Rules::Waiting {
            self.rules = Rules::Late;
        }
        // Turned on while pages open without the list: say so again.
        if on && was != Some(true) {
            match self.rules {
                Rules::Late => self.tell_off(Notice::Late, &mut plan),
                Rules::Failed => self.tell_off(Notice::Failed, &mut plan),
                Rules::Waiting | Rules::Ready => {}
            }
        }
        self.release(&mut plan);
        plan
    }

    /// The launch's lookup or compile starts: loads wait, up to the limit,
    /// unless blocking is already known to be off.
    pub fn begin(&mut self) -> Plan {
        self.attempt += 1;
        self.rules = if self.setting == Some(false) {
            Rules::Late
        } else {
            Rules::Waiting
        };
        Plan {
            apply_rules: false,
            then: vec![Action::ArmDeadline(self.attempt)],
        }
    }

    /// The list is here, from any attempt. It is attached before any
    /// waiting load starts.
    pub fn ready(&mut self) -> Plan {
        self.rules = Rules::Ready;
        let mut plan = Plan {
            apply_rules: true,
            then: Vec::new(),
        };
        if std::mem::take(&mut self.told_off) && self.setting == Some(true) {
            plan.then.push(Action::Tell(Notice::Active));
        }
        self.release(&mut plan);
        plan
    }

    /// The list cannot be made. Pages load without it, and the person hears.
    /// A list already here stays.
    pub fn failed(&mut self) -> Plan {
        let mut plan = Plan::default();
        if self.rules == Rules::Ready {
            return plan;
        }
        self.rules = Rules::Failed;
        self.tell_off(Notice::Failed, &mut plan);
        self.release(&mut plan);
        plan
    }

    /// The limit for `attempt` passed. If the launch wait still goes on,
    /// it ends: pages load without the list, and the person hears.
    pub fn deadline(&mut self, attempt: u32) -> Plan {
        let mut plan = Plan::default();
        if attempt != self.attempt || self.rules != Rules::Waiting {
            return plan;
        }
        self.rules = Rules::Late;
        self.tell_off(Notice::Late, &mut plan);
        self.release(&mut plan);
        plan
    }

    /// The person asks to try again: after a failure, or while the list is
    /// late (WebKit may never answer). Nothing waits for it; the list is
    /// attached when it comes.
    pub fn retry(&mut self) -> Plan {
        if !matches!(self.rules, Rules::Late | Rules::Failed) {
            return Plan::default();
        }
        self.attempt += 1;
        self.rules = Rules::Late;
        Plan {
            apply_rules: false,
            then: vec![Action::StartRules],
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const PAGE: &str = "https://example.com/";
    const OTHER: &str = "https://example.org/";

    #[derive(Clone, Copy)]
    enum Step {
        Setting(bool),
        Begin,
        Ready,
        Failed,
        Deadline(u32),
        Retry,
        Request(&'static str, &'static str),
        Forget(&'static str),
    }
    use Step::*;

    /// One thing the caller does, as the table writes it: the list inside
    /// the borrow, every other step after it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Out {
        ApplyRules,
        Tell(Notice),
        Load(String, String),
        ArmDeadline(u32),
        StartRules,
    }

    fn load(id: &str, url: &str) -> Out {
        Out::Load(id.into(), url.into())
    }

    fn out(plan: Plan) -> Vec<Out> {
        let mut outs = Vec::new();
        if plan.apply_rules {
            outs.push(Out::ApplyRules);
        }
        outs.extend(plan.then.into_iter().map(|action| match action {
            Action::Tell(notice) => Out::Tell(notice),
            Action::Load { id, url } => Out::Load(id, url),
            Action::ArmDeadline(attempt) => Out::ArmDeadline(attempt),
            Action::StartRules => Out::StartRules,
        }));
        outs
    }

    fn run_steps(gate: &mut Gate, steps: &[Step]) -> Vec<Out> {
        let mut outs = Vec::new();
        for step in steps {
            match *step {
                Setting(on) => outs.extend(out(gate.setting(on))),
                Begin => outs.extend(out(gate.begin())),
                Ready => outs.extend(out(gate.ready())),
                Failed => outs.extend(out(gate.failed())),
                Deadline(attempt) => outs.extend(out(gate.deadline(attempt))),
                Retry => outs.extend(out(gate.retry())),
                Request(id, url) => {
                    if gate.request(id, url) {
                        outs.push(load(id, url));
                    }
                }
                Forget(id) => {
                    gate.forget(id);
                }
            }
        }
        outs
    }

    /// Rules state x load requests -> what the caller does, in order.
    #[test]
    fn loads_wait_for_the_rules_while_blocking_is_on() {
        use Out::{ApplyRules, ArmDeadline, StartRules, Tell};
        let cases: Vec<(&str, Vec<Step>, Vec<Out>)> = vec![
            (
                "first launch: the compile runs, the restored tab waits",
                vec![Begin, Setting(true), Request("a", PAGE)],
                vec![ArmDeadline(1)],
            ),
            (
                "first launch: the list is attached, then the tab loads",
                vec![Begin, Setting(true), Request("a", PAGE), Ready],
                vec![ArmDeadline(1), ApplyRules, load("a", PAGE)],
            ),
            (
                "the settings are not read yet: the load waits",
                vec![Begin, Request("a", PAGE)],
                vec![ArmDeadline(1)],
            ),
            (
                "the settings are not read yet, the list is here: still waits",
                vec![Begin, Ready, Request("a", PAGE)],
                vec![ArmDeadline(1), ApplyRules],
            ),
            (
                "the settings say on: the held load goes with the rules",
                vec![Begin, Ready, Request("a", PAGE), Setting(true)],
                vec![ArmDeadline(1), ApplyRules, ApplyRules, load("a", PAGE)],
            ),
            (
                "the settings are not read by the limit: the held load goes",
                vec![Begin, Request("a", PAGE), Deadline(1)],
                vec![ArmDeadline(1), load("a", PAGE)],
            ),
            (
                "the settings are not read when the list fails: the held load goes",
                vec![Begin, Request("a", PAGE), Failed],
                vec![ArmDeadline(1), load("a", PAGE)],
            ),
            (
                "the settings, read on after the limit: the person hears",
                vec![Begin, Request("a", PAGE), Deadline(1), Setting(true)],
                vec![ArmDeadline(1), load("a", PAGE), Tell(Notice::Late)],
            ),
            (
                "blocking off in the saved settings: nothing waits",
                vec![Begin, Request("a", PAGE), Setting(false)],
                vec![ArmDeadline(1), load("a", PAGE)],
            ),
            (
                "blocking off from the start: a load starts at once",
                vec![Setting(false), Begin, Request("a", PAGE)],
                vec![ArmDeadline(1), load("a", PAGE)],
            ),
            (
                "turned off while a page waits: it loads at once",
                vec![Setting(true), Begin, Request("a", PAGE), Setting(false)],
                vec![ArmDeadline(1), load("a", PAGE)],
            ),
            (
                "on, off, on with a load held: off lets it go, and on holds nothing",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", PAGE),
                    Setting(false),
                    Setting(true),
                    Request("b", OTHER),
                ],
                vec![
                    ArmDeadline(1),
                    load("a", PAGE),
                    Tell(Notice::Late),
                    load("b", OTHER),
                ],
            ),
            (
                "on, off, on with a load held, then the list: attached, and the person hears",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", PAGE),
                    Setting(false),
                    Setting(true),
                    Ready,
                ],
                vec![
                    ArmDeadline(1),
                    load("a", PAGE),
                    Tell(Notice::Late),
                    ApplyRules,
                    Tell(Notice::Active),
                ],
            ),
            (
                "later launch: the lookup ends before the first load",
                vec![Setting(true), Begin, Ready, Request("a", PAGE)],
                vec![ArmDeadline(1), ApplyRules, load("a", PAGE)],
            ),
            (
                "later launch: the first load comes before the lookup ends",
                vec![Setting(true), Begin, Request("a", PAGE), Ready],
                vec![ArmDeadline(1), ApplyRules, load("a", PAGE)],
            ),
            (
                "every waiting view loads, in the order it asked",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", PAGE),
                    Request("b", OTHER),
                    Ready,
                ],
                vec![
                    ArmDeadline(1),
                    ApplyRules,
                    load("a", PAGE),
                    load("b", OTHER),
                ],
            ),
            (
                "a newer address for a waiting view replaces the older",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", PAGE),
                    Request("a", OTHER),
                    Ready,
                ],
                vec![ArmDeadline(1), ApplyRules, load("a", OTHER)],
            ),
            (
                "a waiting view sent to an empty page: that loads, and the address does not",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", PAGE),
                    Request("a", "about:blank"),
                    Ready,
                ],
                vec![ArmDeadline(1), load("a", "about:blank"), ApplyRules],
            ),
            (
                "a closed or stopped view's waiting load goes with it",
                vec![Setting(true), Begin, Request("a", PAGE), Forget("a"), Ready],
                vec![ArmDeadline(1), ApplyRules],
            ),
            (
                "an empty page and a built-in page need no rules",
                vec![
                    Setting(true),
                    Begin,
                    Request("a", "about:blank"),
                    Request("b", crate::test_pages::KEYBOARD_TEST_URL),
                ],
                vec![
                    ArmDeadline(1),
                    load("a", "about:blank"),
                    load("b", crate::test_pages::KEYBOARD_TEST_URL),
                ],
            ),
            (
                "an applet waits as a web page does",
                vec![Setting(true), Begin, Request("a", "applet://notes/")],
                vec![ArmDeadline(1)],
            ),
            (
                "the limit passes: pages load without the rules, and the person hears",
                vec![Setting(true), Begin, Request("a", PAGE), Deadline(1)],
                vec![ArmDeadline(1), Tell(Notice::Late), load("a", PAGE)],
            ),
            (
                "late, then ready: attached to the open views, and the person hears",
                vec![Setting(true), Begin, Request("a", PAGE), Deadline(1), Ready],
                vec![
                    ArmDeadline(1),
                    Tell(Notice::Late),
                    load("a", PAGE),
                    ApplyRules,
                    Tell(Notice::Active),
                ],
            ),
            (
                "late: a new page does not wait",
                vec![Setting(true), Begin, Deadline(1), Request("a", PAGE)],
                vec![ArmDeadline(1), Tell(Notice::Late), load("a", PAGE)],
            ),
            (
                "the compile fails: pages load, and the person hears",
                vec![Setting(true), Begin, Request("a", PAGE), Failed],
                vec![ArmDeadline(1), Tell(Notice::Failed), load("a", PAGE)],
            ),
            (
                "a failure after the list is here is ignored",
                vec![Setting(true), Begin, Ready, Failed, Request("a", PAGE)],
                vec![ArmDeadline(1), ApplyRules, load("a", PAGE)],
            ),
            (
                "a retry after a failure: nothing waits for it, and the old limit is void",
                vec![
                    Setting(true),
                    Begin,
                    Failed,
                    Retry,
                    Request("a", PAGE),
                    Deadline(1),
                ],
                vec![
                    ArmDeadline(1),
                    Tell(Notice::Failed),
                    StartRules,
                    load("a", PAGE),
                ],
            ),
            (
                "a retry that works: attached, and the person hears",
                vec![
                    Setting(true),
                    Begin,
                    Failed,
                    Retry,
                    Request("a", PAGE),
                    Ready,
                ],
                vec![
                    ArmDeadline(1),
                    Tell(Notice::Failed),
                    StartRules,
                    load("a", PAGE),
                    ApplyRules,
                    Tell(Notice::Active),
                ],
            ),
            (
                "a retry that fails again: the person hears again",
                vec![Setting(true), Begin, Failed, Retry, Failed],
                vec![
                    ArmDeadline(1),
                    Tell(Notice::Failed),
                    StartRules,
                    Tell(Notice::Failed),
                ],
            ),
            (
                "a retry while the list is late: it starts again, nothing waits",
                vec![
                    Setting(true),
                    Begin,
                    Deadline(1),
                    Retry,
                    Request("a", PAGE),
                    Ready,
                ],
                vec![
                    ArmDeadline(1),
                    Tell(Notice::Late),
                    StartRules,
                    load("a", PAGE),
                    ApplyRules,
                    Tell(Notice::Active),
                ],
            ),
            (
                "no retry in the launch wait or once the list is here",
                vec![Setting(true), Begin, Retry, Ready, Retry],
                vec![ArmDeadline(1), ApplyRules],
            ),
            (
                "the limit after the list is here changes nothing",
                vec![Setting(true), Begin, Ready, Deadline(1), Request("a", PAGE)],
                vec![ArmDeadline(1), ApplyRules, load("a", PAGE)],
            ),
            (
                "a failure with blocking off is not told",
                vec![Setting(false), Begin, Failed],
                vec![ArmDeadline(1)],
            ),
            (
                "turned on after a failure: the person hears",
                vec![
                    Setting(false),
                    Begin,
                    Failed,
                    Setting(true),
                    Request("a", PAGE),
                ],
                vec![ArmDeadline(1), Tell(Notice::Failed), load("a", PAGE)],
            ),
            (
                "turned on while the list is made, after it was off: nothing waits, and the person hears",
                vec![Setting(false), Begin, Setting(true), Request("a", PAGE)],
                vec![ArmDeadline(1), Tell(Notice::Late), load("a", PAGE)],
            ),
            (
                "turned off and on with the list here: removed, then added",
                vec![Setting(true), Begin, Ready, Setting(false), Setting(true)],
                vec![ArmDeadline(1), ApplyRules, ApplyRules, ApplyRules],
            ),
        ];
        for (name, steps, expected) in cases {
            let mut gate = Gate::default();
            assert_eq!(run_steps(&mut gate, &steps), expected, "{name}");
        }
    }

    #[test]
    fn rules_are_attached_before_any_held_load_starts() {
        let mut gate = Gate::default();
        run_steps(
            &mut gate,
            &[
                Setting(true),
                Begin,
                Request("a", PAGE),
                Request("b", OTHER),
            ],
        );
        let plan = gate.ready();
        // The list goes inside the borrow, every load after it.
        assert!(plan.apply_rules);
        assert!(plan
            .then
            .iter()
            .any(|action| matches!(action, Action::Load { .. })));
        assert!(gate.active());
    }

    #[test]
    fn a_held_view_shows_nowhere_until_its_load_goes() {
        let mut gate = Gate::default();
        run_steps(&mut gate, &[Setting(true), Begin, Request("a", PAGE)]);
        let pane = "the pane's rect";
        assert_eq!(gate.shown_at("a", Some(&pane)), None);
        assert_eq!(gate.shown_at("b", Some(&pane)), Some(&pane));
        assert_eq!(gate.shown_at::<&str>("b", None), None);
        gate.ready();
        assert_eq!(gate.shown_at("a", Some(&pane)), Some(&pane));
        // Stopped: it goes, and shows.
        let mut gate = Gate::default();
        run_steps(&mut gate, &[Setting(true), Begin, Request("a", PAGE)]);
        assert!(gate.forget("a"));
        assert!(!gate.forget("a"));
        assert_eq!(gate.shown_at("a", Some(&pane)), Some(&pane));
    }

    #[test]
    fn the_status_follows_the_setting_and_the_rules() {
        let mut gate = Gate::default();
        assert_eq!(gate.status(), BlockerStatus::Preparing);
        gate.setting(true);
        gate.begin();
        assert_eq!(gate.status(), BlockerStatus::Preparing);
        assert!(!gate.request("a", PAGE));
        assert!(gate.holds("a") && !gate.holds("b"));
        gate.deadline(1);
        assert_eq!(gate.status(), BlockerStatus::Late);
        assert!(!gate.holds("a"));
        gate.failed();
        assert_eq!(gate.status(), BlockerStatus::Failed);
        assert!(!gate.active());
        gate.setting(false);
        assert_eq!(gate.status(), BlockerStatus::Off);
        gate.setting(true);
        gate.retry();
        // Pages open without the list while it is made again.
        assert_eq!(gate.status(), BlockerStatus::Late);
        gate.ready();
        assert_eq!(gate.status(), BlockerStatus::Ready);
        assert!(gate.active());
    }

    #[test]
    fn a_chrome_that_starts_late_hears_that_blocking_is_not_on() {
        let cases: Vec<(&str, Vec<Step>, Option<Notice>)> = vec![
            ("the launch wait", vec![Setting(true), Begin], None),
            ("the list is here", vec![Setting(true), Begin, Ready], None),
            (
                "the list failed at launch",
                vec![Setting(true), Begin, Failed],
                Some(Notice::Failed),
            ),
            (
                "the list is late",
                vec![Setting(true), Begin, Deadline(1)],
                Some(Notice::Late),
            ),
            (
                "a retry is under way",
                vec![Setting(true), Begin, Failed, Retry],
                Some(Notice::Late),
            ),
            ("blocking is off", vec![Setting(false), Begin, Failed], None),
            ("the setting is not read yet", vec![Begin, Failed], None),
        ];
        for (name, steps, expected) in cases {
            let mut gate = Gate::default();
            run_steps(&mut gate, &steps);
            assert_eq!(gate.standing_notice(), expected, "{name}");
        }
    }

    #[test]
    fn notices_say_plainly_that_blocking_is_not_on() {
        assert!(Notice::Late.text().contains("not on"));
        assert!(Notice::Failed.text().contains("Settings"));
        assert!(Notice::Active.text().contains("on now"));
    }

    /// How the fake's rule list answers when it is started.
    #[derive(Clone, Copy)]
    enum Start {
        /// Later, as WebKit's lookup and compile do.
        Later,
        /// Inside the call: a build with no list, or no store.
        FailsAtOnce,
        ReadyAtOnce,
    }

    /// The views as plain data: the gate in a `RefCell`, as the app's map is,
    /// so a step that came back into the gate while the map is borrowed
    /// would panic here as it would in the app.
    struct Fake {
        gate: RefCell<Gate>,
        start: Start,
        /// The limit's thread does not start: the limit counts as passed.
        arm_fails: bool,
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(start: Start, arm_fails: bool) -> Self {
            Self {
                gate: RefCell::new(Gate::default()),
                start,
                arm_fails,
                log: RefCell::new(Vec::new()),
            }
        }

        fn request(&self, id: &str, url: &str) {
            if self.gate.borrow_mut().request(id, url) {
                self.load(id, url);
            }
        }

        fn note(&self, line: String) {
            self.log.borrow_mut().push(line);
        }
    }

    impl Views for Fake {
        fn change(&self, change: impl FnOnce(&mut Gate) -> Plan) -> Plan {
            let mut gate = self.gate.borrow_mut();
            let plan = change(&mut gate);
            if plan.apply_rules {
                self.note("apply".into());
            }
            plan
        }

        fn load(&self, id: &str, url: &str) {
            // A load reports through key-value observing at once, and that
            // handler borrows the map.
            let _map = self.gate.borrow_mut();
            self.note(format!("load {id} {url}"));
        }

        fn start_rules(&self) {
            self.note("start".into());
            match self.start {
                Start::Later => {}
                Start::FailsAtOnce => run(self, Gate::failed),
                Start::ReadyAtOnce => run(self, Gate::ready),
            }
        }

        fn arm_deadline(&self, attempt: u32) {
            self.note(format!("arm {attempt}"));
            if self.arm_fails {
                run(self, |gate| gate.deadline(attempt));
            }
        }

        fn tell(&self, notice: Notice) {
            self.note(format!("tell {notice:?}"));
        }

        fn released(&self) {
            let _map = self.gate.borrow_mut();
            self.note("show".into());
        }
    }

    /// The rule list and the limit may answer inside the call that starts
    /// them; `run` has ended its borrow by then.
    #[test]
    fn steps_that_come_back_into_the_gate_at_once_find_it_free() {
        let cases: Vec<(&str, Start, bool, Vec<&str>)> = vec![
            (
                "try again in a build with no list: it fails again, inside the start",
                Start::FailsAtOnce,
                false,
                vec![
                    "arm 1",
                    "tell Failed",
                    "load a https://example.com/",
                    "show",
                    "start",
                    "tell Failed",
                ],
            ),
            (
                "try again, and the list is here inside the start",
                Start::ReadyAtOnce,
                false,
                vec![
                    "arm 1",
                    "tell Failed",
                    "load a https://example.com/",
                    "show",
                    "start",
                    "apply",
                    "tell Active",
                ],
            ),
        ];
        for (name, start, arm_fails, expected) in cases {
            let fake = Fake::new(start, arm_fails);
            run(&fake, Gate::begin);
            run(&fake, |gate| gate.setting(true));
            fake.request("a", PAGE);
            run(&fake, Gate::failed);
            run(&fake, Gate::retry);
            assert_eq!(*fake.log.borrow(), expected, "{name}");
        }
        // The limit's thread does not start at launch: the held page goes.
        let fake = Fake::new(Start::Later, true);
        run(&fake, |gate| gate.setting(true));
        fake.request("a", PAGE);
        run(&fake, Gate::begin);
        assert_eq!(
            *fake.log.borrow(),
            vec!["arm 1", "tell Late", "load a https://example.com/", "show"],
        );
    }
}

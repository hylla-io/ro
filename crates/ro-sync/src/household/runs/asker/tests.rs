use std::cell::{Cell, RefCell};

use hushall::remote::RunRefused;
use hushall::run::{RunState, Stop};
use hushall::Signer;
use serde_json::{json, Value};

use super::super::test_group::{me, FakeHost, Group, ROOM};
use super::super::{Answered, Runs};
use super::*;
use crate::client::SyncError;
use crate::household::agent_work::set_room;

const TEXT: &str = "read the plan of my-mac";
/// How long an attempt here can last at most: its token's two minutes, its own
/// end of twenty, and one step.
const LONGEST: Duration = Duration::from_secs((2 + 20 + 1) * 60);

/// What happens to a call on its way to Studio.
#[derive(Clone, Debug)]
enum Way {
    Through,
    /// Studio hears it, and its answer is lost.
    AnswerLost,
    Lost,
    /// Something answers with this status.
    Status(u16),
    /// Something answers this, over the link.
    Says(Value),
    /// Another text comes beside Studio's word.
    WrongResult,
}

/// Air asks Studio for work.
struct Office {
    group: Group,
    host: Arc<FakeHost>,
    runs: Arc<Runs>,
    asks: Asks,
    way: RefCell<Way>,
    /// Every ask sent, with whether its text went along.
    sent: RefCell<Vec<(Record, bool)>>,
    /// The starts that were on disk each time a start went out.
    on_disk: Cell<usize>,
}

impl Office {
    fn new() -> Self {
        let group = Group::new();
        let host = FakeHost::new(group.studio_dir.path());
        let runs = Runs::open(group.studio_dir.path(), host.clone(), group.clock()).unwrap();
        let asks = Asks::open(group.air_dir.path(), group.clock()).unwrap();
        Self {
            group,
            host,
            runs,
            asks,
            way: RefCell::new(Way::Through),
            sent: RefCell::default(),
            on_disk: Cell::new(0),
        }
    }

    fn work(&self) -> NewWork {
        NewWork {
            space: ROOM.into(),
            on: self.group.studio_id(),
            kind: "chat".into(),
            text: Zeroizing::new(TEXT.into()),
            limits: Limits {
                micro_usd: 100_000,
                end_ms: 20 * 60 * 1_000,
            },
        }
    }

    /// One call to Studio's `/v1/run`.
    fn call(&self, body: &[u8]) -> Result<Vec<u8>, SyncError> {
        let request: RunRequest = wire::decode(body).unwrap();
        request.validate().unwrap();
        let ask: Record = serde_json::from_value(request.ask.clone()).unwrap();
        let is_start = ask.value["op"] == "start";
        if is_start {
            let rows = AskedLedger::open(self.group.air_dir.path())
                .and_then(|ledger| ledger.rows())
                .unwrap();
            let kept = rows.iter().any(|row| row.start.as_ref() == Some(&ask));
            self.on_disk.set(self.on_disk.get() + usize::from(kept));
        }
        self.sent.borrow_mut().push((ask, request.text.is_some()));
        // Time goes on between two calls.
        self.group.clock.pass(1);
        let way = match (&*self.way.borrow(), is_start) {
            // The question before a start gets through.
            (Way::AnswerLost | Way::Lost | Way::Status(_), false) if self.asks_for_token() => {
                Way::Through
            }
            (way, _) => way.clone(),
        };
        match way {
            Way::Lost => return Err(SyncError::Unreachable),
            Way::Status(401) => return Err(SyncError::Unauthorized),
            Way::Status(status) => return Err(SyncError::MacFailed(status)),
            Way::Says(ran) => {
                return Ok(wire::encode(&response(ran)).unwrap());
            }
            Way::Through | Way::AnswerLost | Way::WrongResult => {}
        }
        let answered = self.runs.answer(&self.group.air_id(), &request).unwrap();
        if matches!(way, Way::AnswerLost) {
            return Err(SyncError::Unreachable);
        }
        match answered {
            Answered::Ran(ran) => Ok(wire::encode(&response(json!(ran))).unwrap()),
            Answered::Result(ran, text) => {
                let wrong = matches!(way, Way::WrongResult);
                let text = if wrong { b"another" } else { text.bytes() };
                Ok(wire::encode(&RunResponse::new(&ran, Some(text)).unwrap()).unwrap())
            }
            Answered::Silent => Err(SyncError::MacFailed(409)),
            Answered::Busy => Err(SyncError::MacFailed(503)),
        }
    }

    fn asks_for_token(&self) -> bool {
        self.sent.borrow().last().unwrap().0.value["op"] == "prepare"
    }

    fn ask(&self) -> Result<RunId, AskError> {
        self.ask_for(self.work())
    }

    fn ask_for(&self, work: NewWork) -> Result<RunId, AskError> {
        self.asks.ask_by(
            &me("Air"),
            work,
            &mut |body, _| self.group.studio_answers(body),
            &mut |body, _| self.call(body),
        )
    }

    fn again(&self, run: &RunId) -> Result<(), AskError> {
        self.asks.again_by(
            &me("Air"),
            run,
            &mut |body, _| self.group.studio_answers(body),
            &mut |body, _| self.call(body),
        )
    }

    fn poll(&self, run: &RunId) -> Result<RunView, AskError> {
        self.asks.poll_by(run, &mut |body, _| self.call(body))
    }

    fn way(&self, way: Way) {
        *self.way.borrow_mut() = way;
    }

    /// What was sent since the last look, by its word.
    fn ops(&self) -> Vec<String> {
        let word = |(ask, _): (Record, bool)| ask.value["op"].as_str().unwrap().to_owned();
        self.sent.borrow_mut().drain(..).map(word).collect()
    }

    fn state(&self) -> RunView {
        let mut states = self.asks.states();
        assert_eq!(states.len(), 1);
        states.remove(0)
    }

    /// Studio's own signed word about `run`, or one in its name by `signer`.
    fn ran(&self, signer: &Signer, runner: DeviceId, run: &RunId, state: RunState) -> Value {
        let key = Key::Ran {
            runner,
            asker: self.group.air_id(),
            run: run.clone(),
        };
        let ran = Ran {
            attempt: 1,
            seq: 9,
            state,
            spent_micro_usd: 0,
            result_sha256: None,
            result_gone: false,
            heard: false,
        };
        json!(self.group.says(Some(signer), key, &ran))
    }

    /// The program on Air starts again.
    fn restart(&mut self) {
        // The one before ends first.
        let aside = tempfile::tempdir().unwrap();
        self.asks = Asks::open(aside.path(), self.group.clock()).unwrap();
        self.asks = Asks::open(self.group.air_dir.path(), self.group.clock()).unwrap();
    }
}

fn response(ran: Value) -> RunResponse {
    RunResponse {
        wire: 1,
        ran,
        result: None,
    }
}

fn may_still_run(result: Result<(), AskError>) -> bool {
    matches!(result, Err(AskError::MayStillRun(_)))
}

#[test]
fn a_start_is_on_disk_before_it_is_sent() {
    let office = Office::new();
    let run = office.ask().unwrap();
    assert_eq!(office.on_disk.get(), 1);
    let texts: Vec<bool> = office.sent.borrow().iter().map(|(_, text)| *text).collect();
    assert_eq!(texts, [false, true], "the text goes with the start alone");
    assert_eq!(office.ops(), ["prepare", "start"]);
    let work = office.host.take();
    assert_eq!((&work.run.run, work.text.as_str()), (&run, TEXT));
    let view = office.poll(&run).unwrap();
    assert_eq!(view.said.unwrap().state, RunState::Running);
    assert_eq!(office.ops(), ["read"]);
}

#[test]
fn a_start_that_cannot_be_saved_is_not_sent() {
    let office = Office::new();
    office.group.air.run_sql(
        "CREATE TRIGGER full BEFORE INSERT ON runs_asked
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    );
    assert!(office.ask().is_err());
    assert_eq!(office.ops(), ["prepare"]);
    assert!(office.asks.states().is_empty());
    assert!(office.host.works.lock().unwrap().is_empty());
}

/// The start was heard. An error would make the person ask anew, and the work
/// would be done twice.
#[test]
fn an_answer_that_cannot_be_saved_still_counts() {
    let mut office = Office::new();
    let full = "CREATE TRIGGER full BEFORE UPDATE ON runs_asked
         BEGIN SELECT RAISE(ABORT, 'full'); END;";
    office.group.air.run_sql(full);
    let run = office.ask().unwrap();
    assert_eq!(office.state().said.unwrap().state, RunState::Running);
    assert!(may_still_run(office.again(&run)));
    let work = office.host.take();
    work.guard.finish(RunState::Done, None, None).unwrap();
    assert!(office.poll(&run).unwrap().over);
    // After a restart it is not known: that only makes the wait longer.
    office.restart();
    let view = office.state();
    assert_eq!((view.over, view.may_run_for), (false, Some(LONGEST)));
}

#[test]
fn the_text_goes_once_no_attempt_can_need_it() {
    let has_text = |office: &Office, run: &RunId| office.asks.state().runs[run].work.is_some();
    // Failed: its person may let it try again, until they stop it.
    let office = Office::new();
    let run = office.ask().unwrap();
    let work = office.host.take();
    let failed = RunState::Failed("no answer".into());
    work.guard.finish(failed, None, None).unwrap();
    assert!(office.poll(&run).unwrap().over && has_text(&office, &run));
    office.asks.stop(&run).unwrap();
    assert!(!has_text(&office, &run), "stopped");
    // Stopped while it runs.
    let office = Office::new();
    let run = office.ask().unwrap();
    office.asks.stop(&run).unwrap();
    assert!(!has_text(&office, &run), "stopped while it runs");
    // Done.
    let office = Office::new();
    let run = office.ask().unwrap();
    let work = office.host.take();
    work.guard.finish(RunState::Done, None, None).unwrap();
    assert!(office.poll(&run).unwrap().over);
    assert!(!has_text(&office, &run), "done");
    assert!(matches!(office.again(&run), Err(AskError::TextGone)));
}

/// The other computer left, say: nobody ever tells how the run ended.
#[test]
fn a_run_nobody_speaks_of_is_forgotten_in_the_end() {
    const DAY: u64 = 24 * 60 * 60;
    let mut office = Office::new();
    office.way(Way::AnswerLost);
    let run = office.ask().unwrap();
    office.group.clock.pass(29 * DAY);
    office.restart();
    assert_eq!(office.state().run, run);
    office.group.clock.pass(2 * DAY);
    office.restart();
    assert!(office.asks.states().is_empty(), "at the start");
    // And in a program that goes on, when something else is asked.
    let old = office.ask().unwrap();
    office.group.clock.pass(31 * DAY);
    let new = office.ask().unwrap();
    assert_ne!(old, new);
    assert_eq!(office.state().run, new);
}

#[test]
fn a_lost_answer_allows_no_second_attempt() {
    for way in [Way::AnswerLost, Way::Lost] {
        let office = Office::new();
        office.way(way.clone());
        let run = office.ask().unwrap();
        let first = office.sent.borrow().last().unwrap().0.clone();
        assert!(may_still_run(office.again(&run)), "{way:?}");
        assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
        office.way(Way::Through);
        // The very same start goes again, and Studio does the work once.
        let view = office.poll(&run).unwrap();
        assert_eq!(view.said.unwrap().state, RunState::Running, "{way:?}");
        assert_eq!(office.sent.borrow().last().unwrap().0, first);
        assert_eq!(office.host.take().run.attempt, 1);
        assert!(may_still_run(office.again(&run)), "{way:?}");
        assert_eq!(office.on_disk.get(), 3, "{way:?}");
    }
}

#[test]
fn a_start_is_not_sent_again_once_its_token_is_old() {
    let office = Office::new();
    office.way(Way::Lost);
    let run = office.ask().unwrap();
    office.group.clock.pass(120);
    office.way(Way::Through);
    office.ops();
    // Studio knows that it gave a token and that none used it.
    let view = office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["read"]);
    let stale = RunState::Refused(RunRefused::Stale);
    assert_eq!(
        (view.said.unwrap().state, view.over, view.may_run_for),
        (stale, true, None)
    );
    office.again(&run).unwrap();
    assert_eq!(office.host.take().run.attempt, 2);
}

#[test]
fn only_a_signed_word_or_the_full_wait_allows_another() {
    // Its word.
    let office = Office::new();
    let failed = RunState::Failed("no answer".into());
    let run = office.ask().unwrap();
    let work = office.host.take();
    work.guard.finish(failed.clone(), Some(5), None).unwrap();
    assert!(
        may_still_run(office.again(&run)),
        "it did not hear that yet"
    );
    let view = office.poll(&run).unwrap();
    assert_eq!(
        (view.over, view.may_run_for, view.said.unwrap().state),
        (true, None, failed)
    );
    office.again(&run).unwrap();
    assert_eq!(office.host.take().run.attempt, 2);
    assert_eq!(office.state().attempt, 2);
    assert!(may_still_run(office.again(&run)));

    // The full wait, and nothing heard.
    let office = Office::new();
    office.way(Way::AnswerLost);
    let run = office.ask().unwrap();
    let left = office.state().may_run_for.unwrap();
    assert!(left <= LONGEST && left > LONGEST - Duration::from_secs(3));
    office.group.clock.pass(left.as_secs() - 2);
    office.way(Way::Lost);
    assert!(may_still_run(office.again(&run)), "{left:?}");
    // The call takes a second: one is left.
    assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
    assert!(may_still_run(office.again(&run)), "{left:?}");
    office.group.clock.pass(1);
    // Studio stopped long ago.
    drop(office.host.take());
    office.way(Way::Through);
    office.again(&run).unwrap();
    assert_eq!(office.host.take().run.attempt, 2);
}

#[test]
fn a_status_code_is_no_word() {
    for status in [400, 401, 404, 409, 410, 413, 500, 503] {
        let office = Office::new();
        office.way(Way::Status(status));
        let run = office.ask().unwrap();
        assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
        assert!(!office.state().over, "{status}");
        assert!(may_still_run(office.again(&run)), "{status}");
    }
}

#[test]
fn another_computers_word_does_not_count() {
    let office = Office::new();
    let mini = office.group.mini();
    let studio = Signer::of(office.group.studio.record_key().unwrap());
    let run = office.ask().unwrap();
    let other = RunId::new("another").unwrap();
    let id = || studio.id().clone();
    let words = [
        office.ran(&mini, id(), &run, RunState::Done),
        office.ran(&mini, mini.id().clone(), &run, RunState::Done),
        office.ran(&studio, id(), &other, RunState::Done),
        json!({}),
    ];
    for word in words {
        office.way(Way::Says(word.clone()));
        let _ = office.poll(&run);
        assert!(!office.state().over, "{word}");
        assert!(may_still_run(office.again(&run)), "{word}");
    }
    office.way(Way::Says(office.ran(&studio, id(), &run, RunState::Done)));
    assert!(office.poll(&run).unwrap().over, "Studio's own word counts");
}

/// A computer that refuses to give a token says that the number is over.
#[test]
fn a_number_told_over_is_never_signed_again() {
    let mut office = Office::new();
    let studio = Signer::of(office.group.studio.record_key().unwrap());
    let refused = RunState::Refused(RunRefused::NoClock);
    let run = {
        let office = &office;
        let answers = |body: &[u8], _| {
            let request: RunRequest = wire::decode(body).unwrap();
            let ask: Record = serde_json::from_value(request.ask).unwrap();
            assert_eq!(ask.value["op"], "prepare", "no start is signed");
            let Key::Ask { run, .. } = ask.key else {
                panic!("no ask");
            };
            let ran = office.ran(&studio, studio.id().clone(), &run, refused.clone());
            Ok(wire::encode(&response(ran)).unwrap())
        };
        let mut exchange = |body: &[u8], _| office.group.studio_answers(body);
        let asked = office
            .asks
            .ask_by(&me("Air"), office.work(), &mut exchange, &mut { answers });
        asked.unwrap()
    };
    let view = office.state();
    assert_eq!((view.over, view.said.unwrap().state), (true, refused));
    let ledger = AskedLedger::open(office.group.air_dir.path()).unwrap();
    let row = ledger.rows().unwrap().remove(0);
    assert_eq!(
        (row.attempt, row.over, row.start.is_none()),
        (1, true, true)
    );
    assert!(ledger.add(&row).is_err(), "its number is taken");
    // The next one takes the next number.
    office.again(&run).unwrap();
    assert_eq!(office.host.take().run.attempt, 2);
    let attempts: Vec<u32> = ledger.rows().unwrap().iter().map(|r| r.attempt).collect();
    assert_eq!(attempts, [1, 2]);
    office.restart();
    assert_eq!(office.state().attempt, 2);
}

#[test]
fn after_a_restart_the_wait_begins_anew_and_nothing_is_sent_again() {
    let mut office = Office::new();
    office.way(Way::AnswerLost);
    let run = office.ask().unwrap();
    office.ops();
    office.group.clock.pass(30);
    office.restart();
    assert_eq!(office.state().may_run_for, Some(LONGEST));
    office.way(Way::Through);
    let view = office.poll(&run).unwrap();
    assert_eq!(view.said.unwrap().state, RunState::Running);
    assert_eq!(office.ops(), ["read"], "though its token is still good");
    let work = office.host.take();
    work.guard.finish(RunState::Done, None, None).unwrap();
    assert!(office.poll(&run).unwrap().over);
    assert!(matches!(office.again(&run), Err(AskError::TextGone)));
    // What was heard stays heard.
    office.restart();
    let view = office.state();
    assert_eq!((view.over, view.may_run_for), (true, None));
    assert_eq!(view.said.unwrap().state, RunState::Done);
    // A week later it is forgotten.
    office.group.clock.pass(8 * 24 * 60 * 60);
    office.restart();
    assert!(office.asks.states().is_empty());
}

#[test]
fn a_stop_is_sent_until_it_is_heard() {
    let mut office = Office::new();
    let run = office.ask().unwrap();
    let work = office.host.take();
    office.asks.stop(&run).unwrap();
    office.ops();
    office.way(Way::Lost);
    assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
    // Also after the program started again.
    office.restart();
    office.way(Way::Through);
    let view = office.poll(&run).unwrap();
    assert_eq!((view.stopping, view.over), (true, false), "it stops");
    assert_eq!(office.host.stops(), 1);
    let stopped = RunState::Stopped(Stop::Cancelled);
    work.guard.finish(stopped.clone(), Some(1), None).unwrap();
    let view = office.poll(&run).unwrap();
    assert_eq!((view.over, view.said.unwrap().state), (true, stopped));
    assert_eq!(office.ops(), ["stop", "stop", "stop"]);
    office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["got"], "it was heard");
    office.poll(&run).unwrap();
    assert!(office.ops().is_empty(), "and Studio knows that");
    assert!(matches!(office.again(&run), Err(AskError::Stopped)));
    let unknown = RunId::new("nothing").unwrap();
    assert!(matches!(office.asks.stop(&unknown), Err(AskError::Unknown)));
}

#[test]
fn a_stop_before_the_start_was_heard_starts_nothing() {
    let office = Office::new();
    office.way(Way::Lost);
    let run = office.ask().unwrap();
    office.asks.stop(&run).unwrap();
    office.way(Way::Through);
    let view = office.poll(&run).unwrap();
    let stopped = RunState::Stopped(Stop::Cancelled);
    assert_eq!((view.over, view.said.unwrap().state), (true, stopped));
    assert!(office.host.works.lock().unwrap().is_empty());
}

#[test]
fn work_goes_only_to_the_first_computer() {
    let office = Office::new();
    let mini = office.group.mini().id().clone();
    let (air, me, clock) = (&office.group.air, me("Air"), &*office.group.clock);
    for on in [mini.clone(), office.group.air_id()] {
        let work = NewWork {
            on,
            ..office.work()
        };
        assert!(matches!(office.ask_for(work), Err(AskError::NotFirst)));
    }
    let long = NewWork {
        text: Zeroizing::new("a".repeat(MAX_BODY_BYTES + 1)),
        ..office.work()
    };
    assert!(matches!(office.ask_for(long), Err(AskError::TooLong)));
    // Its person sends the room's work elsewhere: the text never leaves.
    let to = |on: &DeviceId| {
        set_room(air, &me, ROOM, on.as_str(), hushall::Fallback::None, clock).unwrap();
        clock.pass(1);
    };
    to(&mini);
    assert!(matches!(office.ask(), Err(AskError::NotChosen)));
    to(&office.group.studio_id());
    // The room uses a key set, whose keys work only for their computer.
    let set = key_sets::add(air, &me, "Work keys", clock).unwrap();
    key_sets::set_room(air, &me, ROOM, Some(&set), clock).unwrap();
    assert!(matches!(office.ask(), Err(AskError::Keys)));
    clock.pass(1);
    key_sets::remove(air, &me, &set, clock).unwrap();
    assert!(matches!(office.ask(), Err(AskError::KeysEnded)));
    clock.pass(1);
    key_sets::set_room(air, &me, ROOM, None, clock).unwrap();
    assert!(office.ops().is_empty(), "nothing was sent so far");
    // The choice changes while the start is on its way there again.
    office.way(Way::Lost);
    let run = office.ask().unwrap();
    office.ops();
    clock.pass(1);
    to(&mini);
    let _ = office.poll(&run);
    assert_eq!(office.ops(), ["read"], "without the text");
    to(&office.group.studio_id());
    let kept = air.kept_links().unwrap().remove(0);
    air.forget_link(&kept.link.mac_id).unwrap();
    assert!(matches!(office.ask(), Err(AskError::NotLinked)));
}

/// A screen says before anything is written whether the room's work may go.
#[test]
fn a_look_sends_nothing_and_says_what_ask_would() {
    let office = Office::new();
    let (air, me, clock) = (&office.group.air, me("Air"), &*office.group.clock);
    let look = || office.asks.look(ROOM);
    let same = |why: &str| {
        let (looked, asked) = (look().unwrap_err(), office.ask().unwrap_err());
        assert_eq!(format!("{looked:?}"), why);
        assert_eq!(format!("{asked:?}"), why);
    };
    assert_eq!(look().unwrap(), office.group.studio_id());
    assert!(matches!(office.asks.look(""), Err(AskError::NotARoom)));
    let to = |on: &DeviceId| {
        set_room(air, &me, ROOM, on.as_str(), hushall::Fallback::None, clock).unwrap();
        clock.pass(1);
    };
    to(&office.group.air_id());
    same("NotChosen");
    to(&office.group.studio_id());
    let set = key_sets::add(air, &me, "Work keys", clock).unwrap();
    key_sets::set_room(air, &me, ROOM, Some(&set), clock).unwrap();
    same("Keys");
    clock.pass(1);
    key_sets::remove(air, &me, &set, clock).unwrap();
    same("KeysEnded");
    clock.pass(1);
    key_sets::set_room(air, &me, ROOM, None, clock).unwrap();
    let kept = air.kept_links().unwrap().remove(0);
    air.forget_link(&kept.link.mac_id).unwrap();
    same("NotLinked");
    assert!(office.ops().is_empty(), "nothing was sent");
    // On the first computer itself there is nowhere to send it.
    let own = Asks::open(office.group.studio_dir.path(), office.group.clock()).unwrap();
    assert!(matches!(own.look(ROOM), Err(AskError::NotFirst)));
}

/// "Again" asks first whether the room is still there, also once ro started
/// again.
#[test]
fn a_run_names_its_room_also_after_a_restart() {
    let mut office = Office::new();
    office.ask().unwrap();
    assert_eq!(office.state().space.as_deref(), Some(ROOM));
    office.restart();
    assert_eq!(office.state().space.as_deref(), Some(ROOM));
}

#[test]
fn an_exchange_that_fails_asks_nothing() {
    let office = Office::new();
    let asked = office.asks.ask_by(
        &me("Air"),
        office.work(),
        &mut |_, _| Err(SyncError::Unreachable),
        &mut |body, _| office.call(body),
    );
    assert!(matches!(
        asked,
        Err(AskError::NotSynced(Reach::Unreachable))
    ));
    assert!(office.ops().is_empty() && office.asks.states().is_empty());
}

#[test]
fn the_request_text_is_nowhere_in_the_file() {
    let office = Office::new();
    let run = office.ask().unwrap();
    office.poll(&run).unwrap();
    let work = office.host.take();
    work.guard.finish(RunState::Done, None, None).unwrap();
    office.poll(&run).unwrap();
    let sent = crate::auth::b64(TEXT.as_bytes());
    let mut files = 0;
    for dir in [&office.group.air_dir, &office.group.studio_dir] {
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.starts_with(crate::SIDECAR_FILE) {
                // The lock of the runs, which some systems let nobody read.
                assert_eq!(path.metadata().unwrap().len(), 0, "{name}");
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let has = |text: &str| {
                bytes
                    .windows(text.len())
                    .any(|part| part == text.as_bytes())
            };
            assert!(!has(TEXT) && !has(&sent), "{}", path.display());
            files += usize::from(has(run.as_str()));
        }
    }
    assert_eq!(files, 2, "both keep the run itself");
}

const FOUND: &str = "canary: vendor B is the cheapest";

impl Office {
    /// Asks, and Studio is done with it at once: its result is [`FOUND`].
    fn done(&self) -> RunId {
        let run = self.ask().unwrap();
        self.finds(FOUND);
        run
    }

    fn finds(&self, found: &str) {
        let work = self.host.take();
        let found = Zeroizing::new(found.to_owned());
        let done = work.guard.finish(RunState::Done, Some(7), Some(found));
        done.unwrap();
    }

    fn found(&self, run: &RunId) -> Option<String> {
        let found = self.asks.result(run).unwrap();
        found.map(|found| found.plain().to_string())
    }

    /// The results Studio keeps.
    fn kept_there(&self) -> i64 {
        self.group.studio.rows("runs_results")
    }

    /// Whether any file of the computer with `dir` holds `text`.
    fn in_files(dir: &tempfile::TempDir, text: &str) -> bool {
        let files = std::fs::read_dir(dir.path()).unwrap();
        files
            .filter_map(|entry| std::fs::read(entry.unwrap().path()).ok())
            .any(|bytes| {
                let mut parts = bytes.windows(text.len());
                parts.any(|part| part == text.as_bytes())
            })
    }
}

#[test]
fn the_result_stays_until_the_asker_has_stored_it() {
    let office = Office::new();
    let run = office.done();
    assert_eq!(office.kept_there(), 1);
    office.ops();
    let view = office.poll(&run).unwrap();
    assert_eq!((view.over, view.result), (true, None), "one call each time");
    assert_eq!((office.found(&run), office.kept_there()), (None, 1));
    let view = office.poll(&run).unwrap();
    assert_eq!(view.result, Some(ResultState::Here));
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    assert_eq!(office.kept_there(), 1, "nobody said that it is here");
    assert!(office.host.heard.lock().unwrap().is_empty());
    office.poll(&run).unwrap();
    assert_eq!(office.kept_there(), 0);
    assert_eq!(office.host.heard.lock().unwrap().len(), 1);
    assert_eq!(office.asks.due(), []);
    office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["read", "read", "got"]);
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    // Its person needs it no more.
    office.asks.let_go(&run).unwrap();
    assert_eq!(office.found(&run), None);
    assert_eq!(office.state().result, Some(ResultState::LetGo));
    assert_eq!(office.asks.due(), []);
}

/// Studio deletes its copy once it hears `got`. So that is never said of a
/// result that is not on disk here.
#[test]
fn a_disk_that_refuses_the_result_sends_no_got() {
    let office = Office::new();
    let run = office.done();
    office.group.air.run_sql(
        "CREATE TRIGGER full BEFORE INSERT ON runs_got
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    );
    office.poll(&run).unwrap();
    office.ops();
    for _ in 0..3 {
        let refused = office.poll(&run);
        assert!(
            matches!(refused, Err(AskError::Household(_))),
            "{refused:?}"
        );
        assert_eq!((office.found(&run), office.kept_there()), (None, 1));
    }
    assert_eq!(office.ops(), ["read", "read", "read"]);
    office.group.air.run_sql("DROP TRIGGER full;");
    office.poll(&run).unwrap();
    office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["read", "got"]);
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
}

#[test]
fn a_lost_answer_fetches_the_result_again() {
    let office = Office::new();
    let run = office.done();
    office.poll(&run).unwrap();
    for way in [Way::AnswerLost, Way::Lost, Way::Status(500)] {
        office.way(way);
        assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
        assert_eq!((office.found(&run), office.kept_there()), (None, 1));
    }
    office.way(Way::Through);
    office.poll(&run).unwrap();
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
}

#[test]
fn a_lost_got_is_sent_again() {
    let mut office = Office::new();
    let run = office.done();
    office.poll(&run).unwrap();
    office.poll(&run).unwrap();
    office.ops();
    // Studio hears it and deletes its copy, and nobody learns that.
    for way in [Way::Lost, Way::AnswerLost, Way::AnswerLost] {
        office.way(way);
        assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
        assert_eq!(office.asks.due(), std::slice::from_ref(&run));
    }
    assert_eq!(office.kept_there(), 0);
    // Another word of Studio's about the run is no answer to it.
    let studio = Signer::of(office.group.studio.record_key().unwrap());
    let word = office.ran(&studio, studio.id().clone(), &run, RunState::Done);
    office.way(Way::Says(word));
    assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
    office.restart();
    office.way(Way::Through);
    office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["got"; 5]);
    office.restart();
    assert_eq!(office.asks.due(), [], "that it was heard is on disk");
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
}

#[test]
fn a_result_survives_a_restart_of_either_side() {
    let mut office = Office::new();
    let run = office.done();
    // Studio's program starts again, and later Air's, at each step.
    let restart_studio = |office: &mut Office| {
        let dir = office.group.studio_dir.path().to_path_buf();
        let other = Runs::open(
            office.group.air_dir.path(),
            FakeHost::new(&dir),
            office.group.clock(),
        );
        office.runs = other.unwrap();
        let runs = Runs::open(&dir, office.host.clone(), office.group.clock());
        office.runs = runs.unwrap();
    };
    restart_studio(&mut office);
    assert_eq!(office.runs.owed().unwrap().len(), 1);
    office.restart();
    assert!(office.poll(&run).unwrap().over);
    restart_studio(&mut office);
    office.restart();
    office.poll(&run).unwrap();
    office.restart();
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    restart_studio(&mut office);
    office.poll(&run).unwrap();
    assert_eq!(office.kept_there(), 0);
    assert!(office.runs.owed().unwrap().is_empty());
}

#[test]
fn three_wrong_results_end_as_damaged() {
    let office = Office::new();
    let run = office.done();
    office.poll(&run).unwrap();
    office.way(Way::WrongResult);
    for _ in 0..2 {
        assert_eq!(office.poll(&run).unwrap().result, None);
    }
    // One that never came is none of them.
    office.way(Way::Lost);
    assert!(office.poll(&run).is_err());
    office.way(Way::WrongResult);
    let view = office.poll(&run).unwrap();
    assert_eq!(view.result, Some(ResultState::Damaged));
    assert_eq!((office.found(&run), office.kept_there()), (None, 1));
    // Studio still has the good one, and hears nothing that would delete it.
    office.way(Way::Through);
    office.ops();
    assert_eq!(office.asks.due(), []);
    office.poll(&run).unwrap();
    assert_eq!((office.ops().len(), office.kept_there()), (0, 1));
    // Its person tries once more, also after another that came damaged.
    office.asks.fetch_again(&run).unwrap();
    assert_eq!(office.state().result, None);
    office.way(Way::WrongResult);
    assert_eq!(office.poll(&run).unwrap().result, None);
    office.way(Way::Through);
    office.poll(&run).unwrap();
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    office.poll(&run).unwrap();
    assert_eq!((office.kept_there(), office.asks.due()), (0, vec![]));
    office.asks.fetch_again(&run).unwrap();
    assert_eq!(office.state().result, Some(ResultState::Here));
}

/// Its person does not want it any more: then the other computer hears so.
#[test]
fn a_damaged_result_that_is_let_go_goes_there_too() {
    let mut office = Office::new();
    let run = office.done();
    office.poll(&run).unwrap();
    office.way(Way::WrongResult);
    for _ in 0..3 {
        office.poll(&run).unwrap();
    }
    office.restart();
    assert_eq!(office.state().result, Some(ResultState::Damaged));
    assert_eq!(office.asks.due(), []);
    office.way(Way::Through);
    office.asks.let_go(&run).unwrap();
    office.poll(&run).unwrap();
    assert_eq!((office.kept_there(), office.asks.due()), (0, vec![]));
}

#[test]
fn a_result_that_is_gone_there_is_told_as_gone() {
    let office = Office::new();
    let run = office.done();
    office.poll(&run).unwrap();
    office.group.clock.pass(24 * 60 * 60);
    office.runs.prune().unwrap();
    let view = office.poll(&run).unwrap();
    assert_eq!(view.result, Some(ResultState::Gone));
    office.poll(&run).unwrap();
    assert_eq!(office.asks.due(), []);
}

/// It is paid for, so it comes all the same.
#[test]
fn a_stop_after_the_end_still_brings_the_result() {
    let office = Office::new();
    let run = office.done();
    office.asks.stop(&run).unwrap();
    for _ in 0..3 {
        office.poll(&run).unwrap();
    }
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    assert_eq!(office.asks.due(), []);
}

#[test]
fn a_run_that_ends_as_spent_carries_nothing() {
    for state in [
        RunState::Stopped(Stop::Spent),
        RunState::Stopped(Stop::Cancelled),
        RunState::Failed("model".into()),
    ] {
        let office = Office::new();
        let run = office.ask().unwrap();
        let work = office.host.take();
        let found = Some(Zeroizing::new(FOUND.to_owned()));
        work.guard.finish(state.clone(), Some(9), found).unwrap();
        assert_eq!(office.kept_there(), 0);
        office.ops();
        let view = office.poll(&run).unwrap();
        let said = view.said.unwrap();
        assert_eq!((said.state, said.spent_micro_usd), (state, 9));
        assert_eq!(said.result_sha256, None);
        assert_eq!(view.result, Some(ResultState::None));
        assert!(!Office::in_files(&office.group.studio_dir, FOUND));
        office.poll(&run).unwrap();
        assert_eq!(office.ops(), ["read", "got"]);
        assert_eq!(office.host.heard.lock().unwrap().len(), 1);
    }
}

#[test]
fn stamps_rise_though_the_clock_goes_back() {
    let office = Office::new();
    let run = office.ask().unwrap();
    office.poll(&run).unwrap();
    // A minute back, on both: the next stamps still count.
    office.group.clock.back(60);
    for _ in 0..3 {
        assert!(office.poll(&run).is_ok());
    }
    let sent = office.sent.borrow();
    let stamps: Vec<u64> = sent.iter().map(|(ask, _)| ask.at.wall_ms).collect();
    assert!(stamps[1..].is_sorted_by(|a, b| a < b), "{stamps:?}");
    drop(sent);
    // An hour back: no computer takes a stamp from that far ahead, so the time
    // of now is signed, and counts once that has caught up.
    office.group.clock.back(3_600);
    let _ = office.poll(&run);
    let last = office.sent.borrow().last().unwrap().0.at.wall_ms;
    assert!(last <= office.group.clock.wall_ms());
}

/// A question that got no answer started nothing, and says so. After that no
/// silence begins another run.
#[test]
fn no_word_never_begins_a_new_run() {
    let office = Office::new();
    for word in [json!({}), json!([])] {
        office.way(Way::Says(word));
        assert!(matches!(office.ask(), Err(AskError::NoToken)));
        assert!(office.asks.states().is_empty());
    }
    office.way(Way::AnswerLost);
    let run = office.ask().unwrap();
    for _ in 0..5 {
        assert!(matches!(office.poll(&run), Err(AskError::NoWord)));
        assert!(may_still_run(office.again(&run)));
    }
    // The same work, as another press of the button asks for it.
    let again = office.asks.ask(&me("Air"), office.work());
    assert!(matches!(again, Err(AskError::StillAsked(of)) if of == run));
    let other = NewWork {
        text: Zeroizing::new("something else".into()),
        ..office.work()
    };
    assert_eq!(office.asks.still_asked(&other), None);
    assert_eq!(office.host.works.lock().unwrap().len(), 1);
    // Once it is over the same may be asked for again.
    office.way(Way::Through);
    office.finds(FOUND);
    office.poll(&run).unwrap();
    assert_eq!(office.asks.still_asked(&office.work()), None);
}

#[test]
fn a_deleted_result_is_not_in_the_file() {
    let office = Office::new();
    let run = office.ask().unwrap();
    // As long as it takes many pages of the file.
    let long = FOUND.repeat(2_000);
    office.finds(&long);
    let (air, studio) = (&office.group.air_dir, &office.group.studio_dir);
    assert!(Office::in_files(studio, FOUND) && !Office::in_files(air, FOUND));
    for _ in 0..3 {
        office.poll(&run).unwrap();
    }
    assert!(!Office::in_files(studio, FOUND) && Office::in_files(air, FOUND));
    office.asks.let_go(&run).unwrap();
    assert!(!Office::in_files(air, FOUND));
    // And with its run, a week later.
    let run = office.done();
    office.poll(&run).unwrap();
    office.poll(&run).unwrap();
    assert!(Office::in_files(air, FOUND));
    office.group.clock.pass(8 * 24 * 60 * 60);
    office.asks.forget_old().unwrap();
    assert!(office.asks.states().is_empty() && !Office::in_files(air, FOUND));
    assert_eq!(office.group.air.rows("runs_got"), 0);
}

#[test]
fn a_run_that_may_go_on_cannot_be_let_go() {
    let office = Office::new();
    let run = office.ask().unwrap();
    assert!(may_still_run(office.asks.let_go(&run)));
    // One that is done may be, before its result came. Studio hears that.
    office.finds(FOUND);
    office.poll(&run).unwrap();
    office.asks.let_go(&run).unwrap();
    office.poll(&run).unwrap();
    assert_eq!((office.found(&run), office.kept_there()), (None, 0));
}

impl Office {
    /// Air heard that the run goes on, and then nothing until its time is over.
    /// Studio is done with it meanwhile.
    fn done_unheard(&self) -> RunId {
        let run = self.done();
        self.way(Way::Lost);
        self.group.clock.pass(LONGEST.as_secs());
        assert!(matches!(self.poll(&run), Err(AskError::NoWord)));
        let view = self.state();
        assert_eq!((view.over, view.may_run_for), (false, None));
        self.ops();
        run
    }
}

/// The link is back, and the person presses the button before the next look.
#[test]
fn again_never_destroys_a_result_that_waits_there() {
    // Also when Studio would refuse another attempt.
    for agent in [hushall::remote::Agent::Ready, hushall::remote::Agent::Off] {
        let office = Office::new();
        let run = office.done_unheard();
        *office.host.agent.lock().unwrap() = agent;
        office.way(Way::Through);
        office.again(&run).unwrap();
        assert_eq!(office.ops(), ["read"], "nothing was asked for anew");
        office.runs.prune().unwrap();
        assert_eq!(office.kept_there(), 1);
        assert!(office.host.works.lock().unwrap().is_empty());
        let view = office.state();
        assert_eq!((view.attempt, view.over), (1, true));
        office.poll(&run).unwrap();
        assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    }
}

/// The exchange before gets through, and the one answer that would tell of the
/// result does not.
#[test]
fn again_begins_nothing_while_the_other_does_not_say_where_the_last_one_is() {
    let office = Office::new();
    let run = office.done_unheard();
    for way in [Way::Lost, Way::AnswerLost, Way::Status(409)] {
        office.way(way.clone());
        let again = office.again(&run);
        assert!(matches!(again, Err(AskError::NoWord)), "{way:?} {again:?}");
        assert_eq!(office.ops(), ["read"], "{way:?}");
    }
    assert_eq!((office.state().attempt, office.kept_there()), (1, 1));
    // An older word of Studio's, sent again, is no word that it is over.
    let studio = Signer::of(office.group.studio.record_key().unwrap());
    let running = office.ran(&studio, studio.id().clone(), &run, RunState::Running);
    office.way(Way::Says(running));
    assert!(matches!(office.again(&run), Err(AskError::NoWord)));
    office.way(Way::Through);
    office.again(&run).unwrap();
    assert_eq!((office.state().attempt, office.kept_there()), (1, 1));
}

#[test]
fn again_begins_when_the_last_one_ended_with_nothing_or_is_not_known() {
    // It failed while nobody heard it.
    let office = Office::new();
    let run = office.ask().unwrap();
    let work = office.host.take();
    office.group.clock.pass(LONGEST.as_secs());
    let failed = RunState::Failed("model".into());
    work.guard.finish(failed, Some(7), None).unwrap();
    office.ops();
    office.again(&run).unwrap();
    assert_eq!(office.ops(), ["read", "prepare", "start"]);
    assert_eq!(office.host.take().run.attempt, 2);
    // Studio knows nothing of it any more.
    let office = Office::new();
    let run = office.ask().unwrap();
    drop(office.host.take());
    office.group.clock.pass(LONGEST.as_secs());
    office.group.studio.run_sql("DELETE FROM runs_taken;");
    office.again(&run).unwrap();
    assert_eq!(office.host.take().run.attempt, 2);
}

/// The other computer is gone for good, say.
#[test]
fn a_run_without_an_end_can_be_let_go() {
    let mut office = Office::new();
    let run = office.done_unheard();
    office.asks.let_go(&run).unwrap();
    let view = office.state();
    assert_eq!(
        (view.has_text, view.result),
        (false, Some(ResultState::LetGo))
    );
    assert!(matches!(office.again(&run), Err(AskError::TextGone)));
    office.restart();
    let view = office.state();
    assert_eq!(view.result, Some(ResultState::LetGo), "after a restart too");
    assert_eq!(view.may_run_for, Some(LONGEST));
    office.asks.let_go(&run).unwrap();
    // Once Studio speaks again it hears that nobody needs its result.
    office.way(Way::Through);
    office.ops();
    office.poll(&run).unwrap();
    office.poll(&run).unwrap();
    assert_eq!(office.ops(), ["read", "got"]);
    assert_eq!((office.found(&run), office.kept_there()), (None, 0));
    assert_eq!(office.asks.due(), []);
}

/// The person presses Again, and lets the run go before the token is here.
#[test]
fn a_run_let_go_while_again_is_on_its_way_begins_nothing() {
    let office = Office::new();
    let run = office.ask().unwrap();
    let work = office.host.take();
    let failed = RunState::Failed("model".into());
    work.guard.finish(failed, Some(7), None).unwrap();
    assert!(office.poll(&run).unwrap().over);
    office.ops();
    let again = office.asks.again_by(
        &me("Air"),
        &run,
        &mut |body, _| office.group.studio_answers(body),
        &mut |body, _| {
            let answer = office.call(body);
            if office.asks_for_token() {
                office.asks.let_go(&run).unwrap();
            }
            answer
        },
    );
    assert_eq!(office.ops(), ["prepare"], "no start goes out");
    assert!(matches!(again, Err(AskError::TextGone)), "{again:?}");
    assert!(office.host.works.lock().unwrap().is_empty());
    let view = office.state();
    assert_eq!(
        (view.attempt, view.has_text, view.result),
        (1, false, Some(ResultState::LetGo))
    );
}

/// Studio said that it runs, and then forgot it.
#[test]
fn a_run_not_known_any_more_ends_once_its_time_is_over() {
    for lets_go in [false, true] {
        let office = Office::new();
        let run = office.ask().unwrap();
        assert_eq!(office.state().said.unwrap().state, RunState::Running);
        drop(office.host.take());
        office.group.studio.run_sql("DELETE FROM runs_taken;");
        let view = office.poll(&run).unwrap();
        assert!(!view.over && view.may_run_for.is_some());
        assert_eq!(view.said.unwrap().state, RunState::Running);
        assert!(may_still_run(office.again(&run)));
        office.group.clock.pass(LONGEST.as_secs());
        if lets_go {
            office.asks.let_go(&run).unwrap();
        }
        assert_eq!(office.asks.due(), std::slice::from_ref(&run));
        let view = office.poll(&run).unwrap();
        assert!(view.over);
        assert_eq!(view.said.unwrap().state, RunState::NotKnown);
        assert_eq!(office.asks.due(), [], "it asks no more");
    }
}

/// After a restart the wait of a run that was let go begins anew, but its
/// longest time had passed before.
#[test]
fn a_run_let_go_does_not_block_the_same_request() {
    let mut office = Office::new();
    let run = office.done_unheard();
    office.restart();
    assert_eq!(office.asks.still_asked(&office.work()), Some(run.clone()));
    office.group.clock.pass(LONGEST.as_secs());
    office.asks.let_go(&run).unwrap();
    office.restart();
    assert_eq!(office.state().may_run_for, Some(LONGEST));
    assert_eq!(office.asks.still_asked(&office.work()), None);
}

/// Two would each follow the runs, and one would bring back what a person let
/// go in the other.
#[test]
fn a_second_program_does_not_open_the_same_folder() {
    let office = Office::new();
    let open = || Asks::open(office.group.air_dir.path(), office.group.clock());
    assert!(open().is_err());
    let Office { group, asks, .. } = office;
    drop(asks);
    assert!(Asks::open(group.air_dir.path(), group.clock()).is_ok());
}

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
                return Ok(wire::encode(&RunResponse { wire: 1, ran }).unwrap());
            }
            Way::Through | Way::AnswerLost => {}
        }
        let answered = self.runs.answer(&self.group.air_id(), &request).unwrap();
        if matches!(way, Way::AnswerLost) {
            return Err(SyncError::Unreachable);
        }
        match answered {
            Answered::Ran(ran) => Ok(wire::encode(&RunResponse {
                wire: 1,
                ran: json!(ran),
            })
            .unwrap()),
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
        };
        json!(self.group.says(Some(signer), key, &ran))
    }

    /// The program on Air starts again.
    fn restart(&mut self) {
        self.asks = Asks::open(self.group.air_dir.path(), self.group.clock()).unwrap();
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
            Ok(wire::encode(&RunResponse { wire: 1, ran }).unwrap())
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
    assert!(office.ops().is_empty(), "it was heard");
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

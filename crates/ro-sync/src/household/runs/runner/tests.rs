use hushall::remote::RunRefused;
use hushall::run::{Ask, Ran, Ready, RunId, PROTOCOL};
use hushall::{Choice, Signer};
use serde_json::json;

use super::super::test_group::{
    comes_back, me, prepare, start, state_of, taken_rows, while_an_act_hangs, FakeHost, Group,
    TestClock, ROOM,
};
use super::*;
use crate::household::agent_work::room_work;
use crate::household::first::{start_over, start_over_by};
use crate::household::{library, remove};

const TEXT: &str = "read the plan of my-mac";
const DOLLAR: u64 = 1_000_000;

/// Studio takes work, and Air may ask.
struct Office {
    group: Group,
    host: Arc<FakeHost>,
    runs: Arc<Runs>,
}

impl Office {
    fn new() -> Self {
        Self::of(Group::new())
    }

    fn of(group: Group) -> Self {
        let host = FakeHost::new(group.studio_dir.path());
        let runs = Runs::open(group.studio_dir.path(), host.clone(), group.clock()).unwrap();
        Self { group, host, runs }
    }

    /// What Studio answers Air's `ask` about `run`.
    fn ask(&self, run: &str, ask: &Ask, text: Option<&str>) -> Answered {
        let request = self.group.request(run, ask, text);
        self.runs.answer(&self.group.air_id(), &request).unwrap()
    }

    fn ready(&self, run: &str) -> Ready {
        match self.ask(run, &prepare(1, TEXT), None) {
            Answered::Ran(ran) => serde_json::from_value(ran.value).unwrap(),
            other => panic!("no token: {other:?}"),
        }
    }

    /// Where the attempt is once Air's start of `run` came.
    fn starts(&self, run: &str, micro_usd: u64) -> RunState {
        let ready = self.ready(run);
        self.told(run, &Ask::Start(start(&ready, TEXT, micro_usd)))
    }

    fn told(&self, run: &str, ask: &Ask) -> RunState {
        state_of(&said(self.ask(run, ask, Some(TEXT))))
    }

    /// Work Studio does for Air.
    fn work(&self, run: &str) -> Work {
        assert_eq!(self.starts(run, DOLLAR), RunState::Running);
        self.host.take()
    }

    fn rows(&self) -> Vec<remote::Row> {
        taken_rows(self.group.studio_dir.path())
            .iter()
            .map(|row| serde_json::from_str(row).unwrap())
            .collect()
    }

    /// The disk of Studio's rows is full, or not any more.
    fn full(&self, full: bool) {
        self.group.studio.run_sql(if full {
            "CREATE TRIGGER full BEFORE INSERT ON runs_taken
             BEGIN SELECT RAISE(ABORT, 'full'); END;"
        } else {
            "DROP TRIGGER full;"
        });
    }

    fn pass(&self, secs: u64) {
        self.group.clock.pass(secs);
    }
}

fn said(answered: Answered) -> Record {
    match answered {
        Answered::Ran(ran) => *ran,
        other => panic!("no word: {other:?}"),
    }
}

fn read() -> Ask {
    Ask::Read {
        attempt: 1,
        result: false,
    }
}

fn fetch() -> Ask {
    Ask::Read {
        attempt: 1,
        result: true,
    }
}

const FOUND: &str = "canary: vendor B is the cheapest";

fn found() -> Zeroizing<String> {
    Zeroizing::new(FOUND.into())
}

#[test]
fn a_start_reaches_the_host_only_after_its_row_is_on_disk() {
    let office = Office::new();
    let ready = office.ready("r1");
    assert!(office.host.works.lock().unwrap().is_empty(), "only a token");
    let begin = Ask::Start(start(&ready, TEXT, DOLLAR));
    let ran = said(office.ask("r1", &begin, Some(TEXT)));
    assert_eq!(state_of(&ran), RunState::Running);
    assert_eq!(
        ran.key,
        Key::Ran {
            runner: office.group.studio_id(),
            asker: office.group.air_id(),
            run: RunId::new("r1").unwrap()
        }
    );
    let seen = office.host.rows_at_start.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let row: remote::Row = serde_json::from_str(&seen[0][0]).unwrap();
    assert_eq!((row.state, row.attempt), (RunState::Running, 1));
    let work = office.host.take();
    assert_eq!(work.text.as_str(), TEXT);
    assert_eq!((work.kind.as_str(), work.thing.id()), ("chat", ROOM));
    assert_eq!(work.guard.check(), Ok(()));
    assert_eq!(work.guard.act(|| 7), Ok(7));
    // The text is in no row, and nothing shows it.
    assert!(!format!("{work:?} {ran:?} {seen:?}").contains(TEXT));
    // The same start again starts nothing.
    assert_eq!(office.told("r1", &begin), RunState::Running);
    assert!(office.host.works.lock().unwrap().is_empty());
    work.guard
        .finish(RunState::Done, Some(7), Some(found()))
        .unwrap();
    let ran = said(office.ask("r1", &read(), None));
    let ran: Ran = serde_json::from_value(ran.value).unwrap();
    assert_eq!(
        (ran.state, ran.spent_micro_usd, ran.result_sha256),
        (RunState::Done, 7, Some(body_hash(FOUND.as_bytes())))
    );
}

#[test]
fn a_failed_commit_starts_nothing() {
    let office = Office::new();
    let ready = office.ready("r1");
    office.full(true);
    let begin = Ask::Start(start(&ready, TEXT, DOLLAR));
    let request = office.group.request("r1", &begin, Some(TEXT));
    let air = office.group.air_id();
    assert!(matches!(
        office.runs.answer(&air, &request),
        Err(RunsError::State(_))
    ));
    assert!(office.host.works.lock().unwrap().is_empty());
    assert!(office.rows().is_empty());
    // A row that does not read lets nothing start either.
    office.full(false);
    office
        .group
        .studio
        .run_sql("INSERT INTO runs_taken(asker, run, attempt, row) VALUES ('a', 'later', 1, '{}')");
    assert!(office.runs.answer(&air, &request).is_err());
    assert!(office.host.works.lock().unwrap().is_empty());
    office.group.studio.run_sql("DELETE FROM runs_taken");
    // The start is still good, once.
    assert_eq!(office.told("r1", &begin), RunState::Running);
    assert_eq!(office.host.works.lock().unwrap().len(), 1);
}

#[test]
fn work_spends_by_what_was_set_aside() {
    let office = Office::new();
    let air = office.group.air_id();
    office.runs.set_day_limit(&air, 100_000).unwrap();
    assert_eq!(office.starts("r1", 2 * DOLLAR), RunState::Running);
    assert_eq!(office.host.take().micro_usd, 100_000);
}

#[test]
fn the_runner_reads_its_own_copy_not_the_request() {
    let office = Office::new();
    office.group.allow_air(false);
    let refused = RunState::Refused(RunRefused::NotAllowed);
    assert_eq!(office.starts("r1", DOLLAR), refused);
    office.group.allow_air(true);
    assert_eq!(office.starts("r2", DOLLAR), RunState::Running);
}

/// Air does work for Mini. Studio, the first computer, introduced the two, so
/// it knows the secret of their link and can come over it as Mini.
#[test]
fn the_first_computer_cannot_ask_in_another_devices_name() {
    let group = Group::new();
    let mini = group.mini();
    let host = FakeHost::new(group.air_dir.path());
    let runs = Runs::open(group.air_dir.path(), host, group.clock()).unwrap();
    let studio = Signer::of(group.studio.record_key().unwrap());
    let key = Key::Ask {
        asker: mini.id().clone(),
        runner: group.air_id(),
        run: RunId::new("r1").unwrap(),
    };
    let ask = |signer: &Signer| {
        let record = group.says(Some(signer), key.clone(), &prepare(1, TEXT));
        let request = RunRequest::new(&record, None).unwrap();
        runs.answer(mini.id(), &request).unwrap()
    };
    assert_eq!(ask(&studio), Answered::Silent);
    assert!(matches!(ask(&mini), Answered::Ran(_)), "Mini itself may");
}

#[test]
fn a_link_bound_to_another_member_cannot_ask() {
    let office = Office::new();
    let mini = office.group.mini();
    let request = office.group.request("r1", &prepare(1, TEXT), None);
    let over = |from: &DeviceId| office.runs.answer(from, &request).unwrap();
    assert_eq!(over(mini.id()), Answered::Silent);
    assert!(matches!(over(&office.group.air_id()), Answered::Ran(_)));
}

#[test]
fn only_a_rooms_agent_work_is_taken() {
    let office = Office::new();
    let air = Signer::of(office.group.air.record_key().unwrap());
    let studio = office.group.studio_id();
    for (n, thing) in [
        Thing::new("mail.sort", "inbox").unwrap(),
        library().unwrap(),
    ]
    .into_iter()
    .enumerate()
    {
        // Air's own choice names Studio, as for the room.
        let choice = Key::Own(air.id().clone(), Choice::Runner(thing.clone()));
        let guarded = thing.kind() == "library";
        if !guarded {
            office.group.put(&air, choice, json!(studio.as_str()));
        }
        let run = format!("r{n}");
        let ready = office.ready(&run);
        let mut begin = start(&ready, TEXT, DOLLAR);
        begin.thing = thing;
        // Who keeps the rooms is never a device's own choice.
        let why = if guarded {
            RunRefused::NotSent
        } else {
            RunRefused::KeysNotHere
        };
        assert_eq!(
            office.told(&run, &Ask::Start(begin)),
            RunState::Refused(why)
        );
    }
    let household = Household::load(&office.group.studio).unwrap();
    let keys = |thing: &Thing| keys_for(&household, thing, air.id());
    assert_eq!(keys(&library().unwrap()), Keys::NotHere);
    assert_eq!(keys(&room_work(ROOM).unwrap()), Keys::Here);
    assert!(office.host.works.lock().unwrap().is_empty());
}

/// Air makes a key set and chooses it for the room.
fn choose_set(group: &Group) -> String {
    let (air, me, clock) = (&group.air, me("Air"), &*group.clock);
    let set = key_sets::add(air, &me, "Work keys", clock).unwrap();
    key_sets::set_room(air, &me, ROOM, Some(&set), clock).unwrap();
    group.exchange();
    set
}

#[test]
fn a_room_with_its_own_key_set_is_refused_and_one_that_ended_too() {
    let office = Office::new();
    let group = &office.group;
    let set = choose_set(group);
    let not_here = RunState::Refused(RunRefused::KeysNotHere);
    assert_eq!(office.starts("r1", DOLLAR), not_here);
    key_sets::remove(&group.air, &me("Air"), &set, &*group.clock).unwrap();
    group.exchange();
    let ended = RunState::Refused(RunRefused::KeysEnded);
    assert_eq!(office.starts("r2", DOLLAR), ended);
    assert!(office.host.works.lock().unwrap().is_empty());
}

#[test]
fn a_host_that_refuses_starts_nothing_and_says_off() {
    let office = Office::new();
    for (n, (agent, why)) in [
        (Agent::Off, RunRefused::Off),
        (Agent::NoModel, RunRefused::NoModel),
        (Agent::Proxy, RunRefused::Proxy),
    ]
    .into_iter()
    .enumerate()
    {
        *office.host.agent.lock().unwrap() = agent;
        let state = office.starts(&format!("r{n}"), DOLLAR);
        assert_eq!(state, RunState::Refused(why));
    }
    assert!(office.host.works.lock().unwrap().is_empty());
}

#[test]
fn a_computer_without_the_clock_says_no_clock() {
    let office = Office::of(Group::by(TestClock::new(false)));
    let no_clock = RunState::Refused(RunRefused::NoClock);
    assert_eq!(office.told("r1", &prepare(1, TEXT)), no_clock);
}

/// Work for Air and work for Mini, at once.
fn two_runs(office: &Office) -> [Work; 2] {
    let mini = office.group.mini();
    let first = office.work("r1");
    let key = Key::Ask {
        asker: mini.id().clone(),
        runner: office.group.studio_id(),
        run: RunId::new("r1").unwrap(),
    };
    let ask = |ask: &Ask, text| {
        let record = office.group.says(Some(&mini), key.clone(), ask);
        let request = RunRequest::new(&record, text).unwrap();
        said(office.runs.answer(mini.id(), &request).unwrap())
    };
    let ready = serde_json::from_value(ask(&prepare(1, TEXT), None).value).unwrap();
    let begin = Ask::Start(start(&ready, TEXT, DOLLAR));
    assert_eq!(state_of(&ask(&begin, Some(TEXT))), RunState::Running);
    [first, office.host.take()]
}

#[test]
fn one_near_word_renews_every_run_once() {
    let office = Office::new();
    let works = two_runs(&office);
    office.pass(170);
    let near = office.group.near();
    office.runs.heard(&near);
    office.pass(100);
    for work in &works {
        assert_eq!(work.guard.check(), Ok(()), "{:?}", work.run);
    }
    // The same word again renews nothing.
    office.runs.heard(&near);
    office.pass(100);
    for work in &works {
        assert_eq!(
            work.guard.check(),
            Err(NoStep::Stopped(Stop::Alone)),
            "{:?}",
            work.run
        );
    }
}

#[test]
fn a_run_that_hears_nobody_for_three_minutes_stops_as_alone() {
    let office = Office::new();
    let work = office.work("r1");
    office.pass(179);
    office.runs.tick();
    assert_eq!((work.guard.check(), office.host.stops()), (Ok(()), 0));
    office.pass(2);
    office.runs.tick();
    assert_eq!(office.host.stops(), 1, "its step is cut");
    let alone = Err(NoStep::Stopped(Stop::Alone));
    assert_eq!(work.guard.check(), alone);
    office.runs.heard(&office.group.near());
    assert_eq!(work.guard.check(), alone, "no word brings it back");
    assert_eq!(work.guard.act(|| panic!("an act after its end")), alone);
}

#[test]
fn the_link_secret_alone_is_no_contact() {
    let office = Office::new();
    let work = office.work("r1");
    office.pass(100);
    let near = Key::Near {
        from: office.group.air_id(),
        to: office.group.studio_id(),
    };
    let forger = hushall::testkit::signer("a stranger");
    let forged = office.group.says(Some(&forger), near, &true);
    for word in [json!(forged), json!(true), json!({}), Value::Null] {
        office.runs.heard(&word);
    }
    office.pass(100);
    assert_eq!(work.guard.check(), Err(NoStep::Stopped(Stop::Alone)));
}

#[test]
fn a_tick_stops_a_run_whose_key_set_ended_or_agent_was_turned_off() {
    type Happens = fn(&Office);
    let cases: [(&str, Happens, Stop); 3] = [
        (
            "turned off",
            |office| *office.host.agent.lock().unwrap() = Agent::Off,
            Stop::Off,
        ),
        (
            "other keys were chosen",
            |office| drop(choose_set(&office.group)),
            Stop::KeysEnded,
        ),
        (
            "and that set ended",
            |office| {
                let group = &office.group;
                let set = choose_set(group);
                key_sets::remove(&group.air, &me("Air"), &set, &*group.clock).unwrap();
                group.exchange();
            },
            Stop::KeysEnded,
        ),
    ];
    for (case, happens, why) in cases {
        let office = Office::new();
        let work = office.work("r1");
        office.runs.tick();
        assert_eq!(office.host.stops(), 0, "{case}");
        happens(&office);
        office.runs.tick();
        assert_eq!(office.host.stopped(), vec![work.run.clone()], "{case}");
        assert_eq!(work.guard.check(), Err(NoStep::Stopped(why)), "{case}");
        // It stays stopped when that is undone.
        *office.host.agent.lock().unwrap() = Agent::Ready;
        assert_eq!(work.guard.check(), Err(NoStep::Stopped(why)), "{case}");
    }
}

/// Whether there is a model, and a way out without a proxy, is asked for a new
/// run. One that runs goes on.
#[test]
fn no_model_or_a_proxy_for_a_new_run_stops_none_that_runs() {
    for agent in [Agent::NoModel, Agent::Proxy] {
        let office = Office::new();
        let work = office.work("r1");
        *office.host.agent.lock().unwrap() = agent;
        office.runs.tick();
        assert_eq!(office.host.stops(), 0);
        assert_eq!(work.guard.act(|| 7), Ok(7));
        // Nor while the household cannot be read.
        let studio = &office.group.studio;
        studio.run_sql("PRAGMA user_version = 99");
        office.runs.tick();
        assert_eq!(office.host.stops(), 0);
        assert_eq!(work.guard.check(), Err(NoStep::Unread));
        studio.run_sql("PRAGMA user_version = 4");
        assert_eq!(work.guard.check(), Ok(()));
    }
}

#[test]
fn a_grant_withdrawn_stops_the_next_step() {
    let office = Office::new();
    let work = office.work("r1");
    assert_eq!(work.guard.check(), Ok(()));
    office.group.allow_air(false);
    let stopped = Err(NoStep::Stopped(Stop::NotAllowed));
    assert_eq!(work.guard.check(), stopped);
}

#[test]
fn a_stop_reaches_the_hold_and_the_host() {
    let office = Office::new();
    let work = office.work("r1");
    let state = office.told("r1", &Ask::Stop { attempt: 1 });
    assert_eq!(state, RunState::Running, "until it has stopped");
    assert_eq!(office.host.stopped(), vec![work.run.clone()]);
    let cancelled = Stop::Cancelled;
    assert_eq!(work.guard.check(), Err(NoStep::Stopped(cancelled)));
    let end = RunState::Stopped(cancelled);
    work.guard.finish(end.clone(), Some(5), None).unwrap();
    assert_eq!(office.told("r1", &read()), end);
}

#[test]
fn a_copy_that_cannot_be_read_lets_no_step_be_taken() {
    let office = Office::new();
    let work = office.work("r1");
    let studio = &office.group.studio;
    // As a later build leaves the file.
    studio.run_sql("PRAGMA user_version = 99");
    assert_eq!(work.guard.check(), Err(NoStep::Unread));
    let act = work.guard.act(|| panic!("an act nobody could check"));
    assert_eq!(act, Err(NoStep::Unread));
    studio.run_sql("PRAGMA user_version = 4");
    assert_eq!(work.guard.check(), Ok(()), "nobody stopped it");
}

/// No step is taken then, but the one it is in has to end in time all the same.
#[test]
fn a_run_is_cut_in_time_though_the_copy_cannot_be_read() {
    type Happens = fn(&Office);
    let cases: [(&str, Happens, Option<Stop>); 4] = [
        ("nothing else", |_| (), None),
        (
            "nobody was heard for 45 minutes",
            |office| office.pass(45 * 60),
            Some(Stop::Alone),
        ),
        (
            "agent work was turned off",
            |office| *office.host.agent.lock().unwrap() = Agent::Off,
            Some(Stop::Off),
        ),
        (
            "a stop came that the disk did not take",
            |office| {
                let studio = &office.group.studio;
                studio.run_sql(
                    "PRAGMA user_version = 4;
                     INSERT INTO runs_taken(asker, run, attempt, row) VALUES ('a', 'x', 1, '{}');",
                );
                let stop = office.group.request("r1", &Ask::Stop { attempt: 1 }, None);
                assert!(office.runs.answer(&office.group.air_id(), &stop).is_err());
                studio.run_sql("PRAGMA user_version = 99");
            },
            Some(Stop::Cancelled),
        ),
    ];
    for (case, happens, why) in cases {
        let office = Office::new();
        let work = office.work("r1");
        office.group.studio.run_sql("PRAGMA user_version = 99");
        happens(&office);
        office.runs.tick();
        assert_eq!(office.host.stops(), usize::from(why.is_some()), "{case}");
        let expected = why.map_or(NoStep::Unread, NoStep::Stopped);
        assert_eq!(work.guard.check(), Err(expected), "{case}");
        // What stopped stays stopped once the copy reads again.
        office.group.studio.run_sql("PRAGMA user_version = 4");
        *office.host.agent.lock().unwrap() = Agent::Ready;
        let expected = why.map_or(Ok(()), |why| Err(NoStep::Stopped(why)));
        assert_eq!(work.guard.check(), expected, "{case}");
    }
}

/// Two runs, the one looked at first in front.
fn in_order(office: &Office) -> [Work; 2] {
    let mut works = two_runs(office);
    works.sort_by(|a, b| a.run.cmp(&b.run));
    works
}

#[test]
fn one_act_that_hangs_keeps_no_other_run_from_being_stopped() {
    let office = Office::new();
    let [stuck, other] = in_order(&office);
    std::thread::scope(|scope| {
        while_an_act_hangs(&stuck, || {
            assert!(comes_back(scope, || office.runs.stop_all()));
            let both = [stuck.run.clone(), other.run.clone()];
            assert_eq!(office.host.stopped(), both);
        });
    });
    let cancelled = Err(NoStep::Stopped(Stop::Cancelled));
    assert_eq!(
        (stuck.guard.check(), other.guard.check()),
        (cancelled, cancelled)
    );
}

#[test]
fn a_tick_passes_an_act_that_hangs_until_its_run_is_out_of_time() {
    let office = Office::new();
    let [stuck, other] = in_order(&office);
    std::thread::scope(|scope| {
        while_an_act_hangs(&stuck, || {
            office.pass(200);
            assert!(comes_back(scope, || office.runs.tick()));
            assert_eq!(office.host.stopped(), vec![other.run.clone()]);
            // Nobody can look at its hold, but its end is known: twenty minutes.
            office.pass(20 * 60);
            assert!(comes_back(scope, || office.runs.tick()));
            assert!(office.host.stopped().contains(&stuck.run));
        });
    });
}

#[test]
fn a_run_that_hangs_is_told_to_stop_until_its_guard_is_gone() {
    type Happens = fn(&Arc<Runs>, &DeviceId, &RunRequest);
    let cases: [(&str, Happens); 3] = [
        ("all are stopped", |runs, _, _| runs.stop_all()),
        ("its asker says stop", |runs, air, stop| {
            drop(said(runs.answer(air, stop).unwrap()));
        }),
        ("its asker starts afresh", |runs, air, _| {
            assert_eq!(runs.clear_asker(air).unwrap(), 1);
        }),
    ];
    for (case, happens) in cases {
        let office = Office::new();
        let work = office.work("r1");
        let air = office.group.air_id();
        let stop = office.group.request("r1", &Ask::Stop { attempt: 1 }, None);
        std::thread::scope(|scope| {
            while_an_act_hangs(&work, || {
                office.runs.tick();
                assert_eq!(office.host.stops(), 0, "{case}");
                let runs = &office.runs;
                let happens = move || happens(runs, &air, &stop);
                assert!(comes_back(scope, happens), "{case}");
                for told in 1..5 {
                    assert_eq!(office.host.stops(), told, "{case}");
                    office.runs.tick();
                }
            });
        });
        let before = office.host.stops();
        let cancelled = RunState::Stopped(Stop::Cancelled);
        work.guard.finish(cancelled, Some(0), None).unwrap();
        office.runs.tick();
        assert_eq!(office.host.stops(), before, "{case}: its guard is gone");
    }
}

#[test]
fn a_near_word_waits_for_no_act_and_counts_from_when_it_came() {
    let office = Office::new();
    let [stuck, other] = in_order(&office);
    let mini = hushall::testkit::signer("my-mini");
    let minis = Key::Near {
        from: mini.id().clone(),
        to: office.group.studio_id(),
    };
    std::thread::scope(|scope| {
        while_an_act_hangs(&stuck, || {
            for by in [None, Some(&mini)] {
                office.pass(50);
                let near = by.map_or_else(
                    || office.group.near(),
                    |by| json!(office.group.says(Some(by), minis.clone(), &true)),
                );
                let runs = &office.runs;
                assert!(comes_back(scope, move || runs.heard(&near)));
            }
            // The other run has it already.
            office.pass(50);
            assert_eq!(other.guard.check(), Ok(()));
        });
    });
    // The one that hung takes it in at the next look, as of when it came: 180
    // seconds from 100, not from 150.
    office.runs.tick();
    office.pass(125);
    assert_eq!((stuck.guard.check(), other.guard.check()), (Ok(()), Ok(())));
    office.pass(10);
    let alone = Err(NoStep::Stopped(Stop::Alone));
    assert_eq!((stuck.guard.check(), other.guard.check()), (alone, alone));
}

/// The word came in time, but the next look is later than the time alone that
/// the act began with.
#[test]
fn a_near_word_during_an_act_counts_once_the_act_is_back() {
    let office = Office::new();
    let work = office.work("r1");
    std::thread::scope(|scope| {
        while_an_act_hangs(&work, || {
            office.pass(100);
            let (runs, near) = (&office.runs, office.group.near());
            assert!(comes_back(scope, move || runs.heard(&near)));
            office.pass(75);
        });
    });
    office.pass(6);
    office.runs.tick();
    assert_eq!(work.guard.check(), Ok(()), "181 s, a word at 100 s");
    // As of when it came: 180 seconds from 100, not from 175.
    office.pass(98);
    assert_eq!(work.guard.check(), Ok(()));
    office.pass(2);
    let alone = Err(NoStep::Stopped(Stop::Alone));
    assert_eq!(work.guard.check(), alone);
}

/// Mini says that it is there, and is removed, both while an act of Air's run is
/// not back.
#[test]
fn a_near_word_during_an_act_counts_only_if_its_device_still_belongs() {
    let office = Office::new();
    let mini = office.group.mini();
    let work = office.work("r1");
    let key = Key::Near {
        from: mini.id().clone(),
        to: office.group.studio_id(),
    };
    let (studio, clock) = (&office.group.studio, &*office.group.clock);
    while_an_act_hangs(&work, || {
        office.pass(100);
        let near = json!(office.group.says(Some(&mini), key, &true));
        office.runs.heard(&near);
        remove(studio, &me("Studio"), mini.id().as_str(), clock).unwrap();
        office.pass(75);
    });
    office.pass(6);
    let alone = Err(NoStep::Stopped(Stop::Alone));
    assert_eq!(work.guard.check(), alone);
}

/// Mini's run hangs in an act, and Air stops its own.
#[test]
fn a_stop_does_not_wait_for_an_act_of_another_run() {
    let office = Office::new();
    let [airs, minis] = two_runs(&office);
    let air = office.group.air_id();
    let stop = office.group.request("r1", &Ask::Stop { attempt: 1 }, None);
    std::thread::scope(|scope| {
        while_an_act_hangs(&minis, || {
            let runs = &office.runs;
            assert!(comes_back(scope, move || {
                let answered = runs.answer(&air, &stop).unwrap();
                assert_eq!(state_of(&said(answered)), RunState::Running);
            }));
            assert_eq!(office.host.stopped(), vec![airs.run.clone()]);
            let cancelled = Err(NoStep::Stopped(Stop::Cancelled));
            assert_eq!(airs.guard.check(), cancelled);
        });
    });
    assert_eq!(minis.guard.check(), Ok(()), "nobody stopped it");
}

/// A run hangs in an act, a near word comes, and this computer's person starts
/// over.
#[test]
fn start_over_does_not_wait_for_an_act_that_hangs() {
    let office = Office::new();
    let work = office.work("r1");
    let near = office.group.near();
    let dir = office.group.studio_dir.path();
    std::thread::scope(|scope| {
        while_an_act_hangs(&work, || {
            let (runs, clock) = (&office.runs, &office.group.clock);
            let heard = comes_back(scope, move || runs.heard(&near));
            let over = comes_back(scope, move || {
                runs.stop_all();
                let studio = Sidecar::open(dir).unwrap();
                start_over(&studio, &me("Studio"), None, &**clock).unwrap();
            });
            assert_eq!((heard, over), (true, true));
            assert_eq!(office.host.stopped(), vec![work.run.clone()]);
        });
    });
    let cancelled = Err(NoStep::Stopped(Stop::Cancelled));
    assert_eq!(work.guard.check(), cancelled);
}

#[test]
fn old_rows_go_though_nobody_asks_any_more() {
    let ended = |office: &Office| {
        let work = office.work("r1");
        work.guard.finish(RunState::Done, Some(7), None).unwrap();
        office.runs.tick();
        let (studio, clock) = (&office.group.studio, &*office.group.clock);
        start_over(studio, &me("Studio"), None, clock).unwrap();
        assert_eq!(office.rows().len(), 1);
    };
    // While the program goes on, by its timer.
    let office = Office::new();
    ended(&office);
    office.pass(8 * 24 * 60 * 60);
    office.runs.tick();
    assert!(office.rows().is_empty(), "by the timer");
    // And when it starts.
    let office = Office::new();
    ended(&office);
    let air = office.group.air_id();
    office.runs.set_day_limit(&air, 0).unwrap();
    office.pass(60 * 24 * 60 * 60);
    let Office { group, host, runs } = office;
    drop((host, runs));
    let office = Office::of(group);
    assert!(office.rows().is_empty(), "at the start");
    // What the person chose stays: no device gets more because time passed.
    assert_eq!(office.runs.day_limit(&air).unwrap(), 0);
}

#[test]
fn an_end_that_was_not_kept_is_kept_at_the_next_tick() {
    let office = Office::new();
    let work = office.work("r1");
    office.full(true);
    // It cost more than was set aside, and that counts.
    let spent = 2 * DOLLAR;
    assert!(work
        .guard
        .finish(RunState::Done, Some(spent), None)
        .is_err());
    office.runs.tick();
    assert_eq!(office.rows()[0].state, RunState::Running);
    office.full(false);
    office.runs.tick();
    let row = office.rows().remove(0);
    assert_eq!((row.state, row.spent), (RunState::Done, Some(spent)));
    assert!(!lock(&office.runs.state).busy, "nothing is left to do");
}

#[test]
fn a_dropped_guard_reads_as_restarted_at_full_cost() {
    let office = Office::new();
    drop(office.work("r1"));
    office.runs.tick();
    let row = office.rows().remove(0);
    let restarted = RunState::Stopped(Stop::Restarted);
    assert_eq!((row.cost(), row.state), (DOLLAR, restarted));
}

#[test]
fn a_second_program_on_the_same_folder_gets_no_desk() {
    let office = Office::new();
    let dir = office.group.studio_dir.path().to_path_buf();
    let open = || Runs::open(&dir, FakeHost::new(&dir), office.group.clock());
    assert!(matches!(open(), Err(RunsError::InUse)));
    let work = office.work("r1");
    drop(office.runs);
    assert!(
        matches!(open(), Err(RunsError::InUse)),
        "a hold given out keeps a second desk away"
    );
    assert_eq!(work.guard.check(), Ok(()));
    drop(work);
    assert!(open().is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(LOCK_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn after_a_restart_nothing_goes_on() {
    let office = Office::new();
    let ready = office.ready("r1");
    let begin = Ask::Start(start(&ready, TEXT, DOLLAR));
    assert_eq!(office.told("r1", &begin), RunState::Running);
    let unused = office.ready("r2");
    let Office { group, host, runs } = office;
    drop(host.take());
    drop((host, runs));
    let office = Office::of(group);
    let restarted = RunState::Stopped(Stop::Restarted);
    assert_eq!(office.rows()[0].state, restarted);
    assert_eq!(office.told("r1", &begin), restarted);
    // Nor is a token of before good any more.
    let late = Ask::Start(start(&unused, TEXT, DOLLAR));
    assert_eq!(office.told("r2", &late), RunState::NotKnown);
    assert!(office.host.works.lock().unwrap().is_empty());
}

#[test]
fn three_dollars_a_day_unless_this_computers_person_sets_another() {
    let office = Office::new();
    let air = office.group.air_id();
    assert_eq!(office.runs.day_limit(&air).unwrap(), 3 * DOLLAR);
    assert_eq!(office.starts("r1", 5 * DOLLAR), RunState::Running);
    let work = office.host.take();
    assert_eq!(work.micro_usd, 3 * DOLLAR);
    work.guard.finish(RunState::Done, None, None).unwrap();
    let reached = RunState::Refused(RunRefused::CapReached);
    assert_eq!(office.starts("r2", DOLLAR), reached);
    office.runs.set_day_limit(&air, 4 * DOLLAR).unwrap();
    let work = office.work("r3");
    // Its person lets it start afresh: what runs stops, and nothing counts.
    assert_eq!(office.runs.clear_asker(&air).unwrap(), 1);
    assert_eq!(office.host.stops(), 1);
    let cancelled = Stop::Cancelled;
    assert_eq!(work.guard.check(), Err(NoStep::Stopped(cancelled)));
    work.guard
        .finish(RunState::Stopped(cancelled), Some(0), None)
        .unwrap();
    assert_eq!(office.starts("r4", 3 * DOLLAR), RunState::Running);
    drop(office.host.take());
    let Office { group, runs, host } = office;
    drop((runs, host));
    let office = Office::of(group);
    assert_eq!(office.runs.day_limit(&air).unwrap(), 4 * DOLLAR);
}

/// What this computer's person sees of the work it does for others.
#[test]
fn for_others_lists_each_asker_and_no_text() {
    let office = Office::new();
    let air = office.group.air_id();
    assert_eq!(office.runs.for_others().unwrap(), []);
    let work = office.work("r1");
    let one = |office: &Office| {
        let mut others = office.runs.for_others().unwrap();
        assert_eq!(others.len(), 1);
        others.remove(0)
    };
    let seen = one(&office);
    assert_eq!((&seen.asker, seen.limit_micro_usd), (&air, 3 * DOLLAR));
    assert_eq!(
        (seen.today.spent, seen.today.set_aside, seen.today.starts),
        (0, DOLLAR, 1)
    );
    assert_eq!(seen.runs.len(), 1);
    assert_eq!(
        (&seen.runs[0].state, seen.runs[0].spent),
        (&RunState::Running, None)
    );
    work.guard
        .finish(RunState::Done, Some(7), Some(found()))
        .unwrap();
    // A refused one is shown, and used nothing.
    office.pass(1);
    office.group.allow_air(false);
    let refused = RunState::Refused(RunRefused::NotAllowed);
    assert_eq!(office.starts("r2", DOLLAR), refused);
    // A word about a run nobody knows is none.
    office.told("r9", &Ask::Stop { attempt: 1 });
    office.runs.set_day_limit(&air, 4 * DOLLAR).unwrap();
    let seen = one(&office);
    assert_eq!(seen.limit_micro_usd, 4 * DOLLAR);
    assert_eq!((seen.today.money(), seen.today.starts), (7, 1));
    let runs: Vec<_> = seen
        .runs
        .iter()
        .map(|run| (&run.state, run.set_aside, run.spent))
        .collect();
    assert_eq!(
        runs,
        [(&refused, 0, None), (&RunState::Done, DOLLAR, Some(7))]
    );
    let shown = format!("{seen:?}");
    assert!(!shown.contains(TEXT) && !shown.contains(FOUND), "{shown}");
}

#[test]
fn start_over_stops_what_runs() {
    let office = Office::new();
    let work = office.work("r1");
    office.runs.stop_all();
    assert_eq!(office.host.stopped(), vec![work.run.clone()]);
    let cancelled = Err(NoStep::Stopped(Stop::Cancelled));
    assert_eq!(work.guard.check(), cancelled);
    work.guard
        .finish(RunState::Stopped(Stop::Cancelled), Some(0), None)
        .unwrap();

    // One that slips in before the group is gone ends with it, and no ask is
    // answered meanwhile.
    let work = office.work("r2");
    let late = office.group.request("r3", &prepare(1, TEXT), None);
    let air = office.group.air_id();
    let mut answered = None;
    let (studio, clock) = (&office.group.studio, &*office.group.clock);
    start_over_by(studio, &me("Studio"), None, clock, &mut |_| {
        answered = Some(office.runs.answer(&air, &late).unwrap());
    })
    .unwrap();
    assert_eq!(answered, Some(Answered::Busy));
    office.runs.tick();
    assert_eq!(office.host.stops(), 2);
    let stopped = Err(NoStep::Stopped(Stop::NotAllowed));
    assert_eq!(work.guard.check(), stopped);
    assert_eq!(office.runs.answer(&air, &late).unwrap(), Answered::Silent);
}

#[test]
fn start_over_keeps_the_run_rows() {
    let office = Office::new();
    let air = office.group.air_id();
    let work = office.work("r1");
    work.guard.finish(RunState::Done, Some(7), None).unwrap();
    office.runs.set_day_limit(&air, 7).unwrap();
    let before = office.rows();
    let (studio, clock) = (&office.group.studio, &*office.group.clock);
    start_over(studio, &me("Studio"), None, clock).unwrap();
    assert_eq!(office.rows(), before);
    assert_eq!(office.runs.day_limit(&air).unwrap(), 7);
}

#[test]
fn an_ask_that_does_not_read_gets_no_answer() {
    let office = Office::new();
    let air = office.group.air_id();
    let good = office.group.request("r1", &prepare(1, TEXT), None);
    let near = office.group.near();
    let bad = [
        RunRequest {
            ask: json!({}),
            ..good.clone()
        },
        RunRequest {
            ask: near,
            ..good.clone()
        },
        RunRequest {
            text: Some("not base64!".to_owned().into()),
            ..good
        },
    ];
    for request in bad {
        let answered = office.runs.answer(&air, &request).unwrap();
        assert_eq!(answered, Answered::Silent, "{request:?}");
    }
    // One of another protocol is told so.
    let other = Ask::Prepare {
        v: PROTOCOL + 1,
        attempt: 1,
        body_sha256: "ab".into(),
    };
    let refused = RunState::Refused(RunRefused::BadRequest);
    assert_eq!(office.told("r2", &other), refused);
}

impl Office {
    /// Work for `run` that is done and found [`FOUND`].
    fn done(&self, run: &str) {
        let work = self.work(run);
        work.guard
            .finish(RunState::Done, Some(7), Some(found()))
            .unwrap();
    }

    fn results(&self) -> i64 {
        self.group.studio.rows("runs_results")
    }

    /// The program on Studio starts again.
    fn restart(self) -> Self {
        let Self { group, host, runs } = self;
        drop((host, runs));
        Self::of(group)
    }
}

#[test]
fn the_result_and_its_end_are_one_commit() {
    // The one or the other cannot be written: then neither is.
    for table in ["runs_results", "runs_taken"] {
        let office = Office::new();
        let work = office.work("r1");
        let full = format!(
            "CREATE TRIGGER full BEFORE INSERT ON {table}
             BEGIN SELECT RAISE(ABORT, 'full'); END;"
        );
        office.group.studio.run_sql(&full);
        let noted = work.guard.finish(RunState::Done, Some(7), Some(found()));
        assert!(noted.is_err(), "{table}");
        assert_eq!(office.rows()[0].state, RunState::Running, "{table}");
        assert_eq!(office.results(), 0, "{table}");
        // Nobody hears of an end that is not on disk.
        let ask = office.group.request("r1", &read(), None);
        assert!(office.runs.answer(&office.group.air_id(), &ask).is_err());
    }
    let office = Office::new();
    office.done("r1");
    assert_eq!(office.rows()[0].state, RunState::Done);
    assert_eq!(office.results(), 1);
}

#[test]
fn an_end_that_was_not_kept_keeps_its_result() {
    // It is kept by the timer, or by the next ask.
    for by_timer in [true, false] {
        let office = Office::new();
        let work = office.work("r1");
        office.full(true);
        let noted = work.guard.finish(RunState::Done, Some(7), Some(found()));
        assert!(noted.is_err());
        office.runs.tick();
        office.full(false);
        if by_timer {
            office.runs.tick();
        }
        let Answered::Result(ran, text) = office.ask("r1", &fetch(), None) else {
            panic!("no result");
        };
        assert_eq!(text.bytes(), FOUND.as_bytes());
        assert_eq!(state_of(&ran), RunState::Done);
        assert_eq!(office.results(), 1);
        assert!(!format!("{text:?} {:?}", Answered::Result(ran, text.clone())).contains("canary"));
    }
}

#[test]
fn a_result_too_long_fails_the_run_at_its_true_cost() {
    for (over, state) in [
        (0, RunState::Done),
        (1, RunState::Failed("result_too_long".into())),
    ] {
        let office = Office::new();
        let long = Zeroizing::new("a".repeat(MAX_RESULT_BYTES + over));
        let work = office.work("r1");
        work.guard
            .finish(RunState::Done, Some(7), Some(long))
            .unwrap();
        let row = office.rows().remove(0);
        assert_eq!((row.state, row.spent), (state, Some(7)));
        assert_eq!(row.result_sha256.is_some(), over == 0);
        assert_eq!(office.results(), i64::from(over == 0));
    }
}

#[test]
fn a_result_nobody_fetches_goes_after_a_day() {
    const DAY: u64 = 24 * 60 * 60;
    type Looks = fn(Office) -> Office;
    let looks: [(&str, Looks); 3] = [
        ("a round", |office| {
            office.runs.prune().unwrap();
            office
        }),
        ("the timer", |office| {
            office.runs.tick();
            office
        }),
        ("a start of the program", Office::restart),
    ];
    for (name, look) in looks {
        let mut office = Office::new();
        office.done("r1");
        office.pass(DAY - 60);
        office = look(office);
        assert_eq!(office.results(), 1, "{name}");
        assert_eq!(office.runs.owed().unwrap().len(), 1, "{name}");
        // A tick looks once an hour.
        office.pass(3_600);
        office = look(office);
        assert_eq!(office.results(), 0, "{name}");
        assert!(office.runs.owed().unwrap().is_empty(), "{name}");
        // Its asker hears, signed, that it is gone, and what it cost.
        let ran = said(office.ask("r1", &fetch(), None));
        let ran: Ran = serde_json::from_value(ran.value).unwrap();
        assert!(ran.result_gone && ran.result_sha256.is_some(), "{name}");
        assert_eq!((ran.state, ran.spent_micro_usd), (RunState::Done, 7));
    }
}

#[test]
fn a_removed_asker_leaves_no_result() {
    let office = Office::new();
    office.done("r1");
    let (studio, clock) = (&office.group.studio, &*office.group.clock);
    let air = office.group.air_id();
    // While the copy cannot be read, nobody can tell.
    studio.run_sql("PRAGMA user_version = 99");
    assert!(office.runs.prune().is_err());
    studio.run_sql("PRAGMA user_version = 4");
    office.runs.prune().unwrap();
    assert_eq!(office.results(), 1, "it still belongs");
    remove(studio, &me("Studio"), air.as_str(), clock).unwrap();
    office.runs.prune().unwrap();
    assert_eq!(office.results(), 0);

    // Nor does a group that is no more.
    let office = Office::new();
    office.done("r1");
    let (studio, clock) = (&office.group.studio, &*office.group.clock);
    start_over(studio, &me("Studio"), None, clock).unwrap();
    office.runs.prune().unwrap();
    assert_eq!(office.results(), 0);
}

/// What it owes is an end its asker does not know, of the last attempt, that
/// cost something.
#[test]
fn only_an_end_its_asker_may_wait_for_is_owed() {
    let office = Office::new();
    let owed = || office.runs.owed().unwrap().len();
    office.told("early", &Ask::Stop { attempt: 1 });
    assert_eq!(owed(), 0, "it never started");
    let work = office.work("r1");
    assert_eq!(owed(), 0, "it runs");
    let failed = RunState::Failed("model".into());
    work.guard.finish(failed, Some(7), None).unwrap();
    assert_eq!(owed(), 1, "a failure is an end, too");
    // Its asker begins another attempt, so it knows the end or waited it out.
    let ready = match office.ask("r1", &prepare(2, TEXT), None) {
        Answered::Ran(ran) => serde_json::from_value::<Ready>(ran.value).unwrap(),
        other => panic!("no token: {other:?}"),
    };
    let begin = Ask::Start(start(&ready, TEXT, DOLLAR));
    assert_eq!(office.told("r1", &begin), RunState::Running);
    assert_eq!(owed(), 0);
    let work = office.host.take();
    work.guard
        .finish(RunState::Done, Some(7), Some(found()))
        .unwrap();
    assert_eq!(owed(), 1);
    office.told("r1", &Ask::Got { attempt: 2 });
    assert_eq!((owed(), office.results()), (0, 0));
    assert_eq!(office.host.heard.lock().unwrap().len(), 1);
}

/// Turned off, it starts nothing. What is finished was paid for.
#[test]
fn a_result_is_given_though_agent_work_was_turned_off() {
    let office = Office::new();
    office.done("r1");
    *office.host.agent.lock().unwrap() = Agent::Off;
    let answered = office.ask("r1", &fetch(), None);
    assert!(matches!(answered, Answered::Result(..)), "{answered:?}");
}

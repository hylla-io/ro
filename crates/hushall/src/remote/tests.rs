use serde_json::{json, Value};

use super::*;
use crate::testkit::{at, id, Kit, MemoryLedger, Settings};
use crate::{DeviceField, Refused};

/// A clock that moves only when told: awake every clock, asleep all but the
/// monotonic one.
struct Hand {
    wall_ms: std::cell::Cell<u64>,
    mono: std::cell::Cell<Duration>,
    continuous: std::cell::Cell<Option<Duration>>,
}

impl Hand {
    fn at(wall_ms: u64) -> Self {
        Self {
            wall_ms: std::cell::Cell::new(wall_ms),
            mono: std::cell::Cell::new(s(1_000)),
            continuous: std::cell::Cell::new(Some(s(5_000))),
        }
    }
    fn pass(&self, d: Duration) {
        self.mono.set(self.mono.get() + d);
        self.sleep(d);
    }
    fn sleep(&self, d: Duration) {
        self.continuous.set(self.continuous.get().map(|c| c + d));
        self.wall_ms.set(self.wall_ms.get() + ms(d));
    }
    /// Asleep, and on waking the wall clock is set back an hour before
    /// anybody looks.
    fn sleeps_and_is_set_back(&self, d: Duration) {
        self.sleep(d);
        self.set_wall(self.wall_ms.get() - ms(s(3_600)));
    }
    fn set_wall(&self, wall_ms: u64) {
        self.wall_ms.set(wall_ms);
    }
}

impl Clock for Hand {
    fn wall_ms(&self) -> u64 {
        self.wall_ms.get()
    }
    fn mono(&self) -> Duration {
        self.mono.get()
    }
    fn continuous(&self) -> Option<Duration> {
        self.continuous.get()
    }
}

const NOW: u64 = 1_766_400_000_000;
const BODY: &[u8] = b"Compare these three vendors";
const TERMS: Terms = Terms {
    alone_after: ALONE_AFTER,
    run_end: RUN_END,
    fresh_for: FRESH_FOR,
    longest_step: LONGEST_STEP,
};
const FIRST: &str = "my-mac";
const AIR: &str = "my-air";
const MINI: &str = "my-mini";
const PHONE: &str = "my-phone";

fn s(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap()
}

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

fn run(text: &str) -> RunId {
    RunId::new(text).unwrap()
}

/// What my-mini holds: my-air asks my-mini, which allows it, and my-air
/// chose my-mini for this thing. my-phone belongs too. Then `more`.
fn mini_with(more: &[Record]) -> Household {
    let kit = Kit::new(FIRST);
    let grant = |to: &str, value: bool, n| {
        let key = Key::Grant {
            by: id(MINI),
            to: id(to),
        };
        kit.signed(key, json!(value), at(NOW - 5_000 + n, 0, MINI))
    };
    let runner = Key::Runner(work()).own(&id(AIR));
    let mut records = vec![
        kit.founding(NOW - 9_000),
        kit.admit(AIR, "mac", at(NOW - 8_000, 0, FIRST)),
        kit.admit(MINI, "mac", at(NOW - 7_999, 0, FIRST)),
        kit.admit(PHONE, "iphone", at(NOW - 7_998, 0, FIRST)),
        grant(AIR, true, 0),
        kit.signed(runner, json!(id(MINI).as_str()), at(NOW - 4_000, 0, AIR)),
    ];
    records.extend_from_slice(more);
    kit.with(MINI, records)
}

fn no_grant() -> Record {
    let key = Key::Grant {
        by: id(MINI),
        to: id(AIR),
    };
    Kit::new(FIRST).signed(key, json!(false), at(NOW - 100, 0, MINI))
}

fn not_chosen() -> Record {
    let key = Key::Runner(work()).own(&id(AIR));
    Kit::new(FIRST).signed(key, json!(id(FIRST).as_str()), at(NOW - 100, 0, AIR))
}

fn removed(device: &str) -> Record {
    Kit::new(FIRST).remove(device, at(NOW - 100, 0, FIRST))
}

/// The start of `attempt`, with no token yet.
fn start(attempt: u32) -> Start {
    Start {
        v: PROTOCOL,
        attempt,
        thing: work(),
        kind: "chat".into(),
        body_sha256: body_hash(BODY),
        limits: Limits {
            micro_usd: 1_000_000,
            end_ms: ms(s(600)),
        },
        token: "none".into(),
        times: TERMS.times(),
    }
}

/// `value` as `by`'s signed ask to `to`, stamped `stamp_ms`.
fn asks(by: &str, to: &str, run_id: &str, value: &impl Serialize, stamp_ms: u64) -> Record {
    let key = Key::Ask {
        asker: id(by),
        runner: id(to),
        run: run(run_id),
    };
    let value = serde_json::to_value(value).unwrap();
    Kit::new(FIRST).signed(key, value, at(stamp_ms, 0, by))
}

/// A start with no token.
fn air_starts(run_id: &str, attempt: u32) -> Record {
    asks(AIR, MINI, run_id, &Ask::Start(start(attempt)), NOW)
}

fn air_stops(run_id: &str, attempt: u32) -> Record {
    asks(AIR, MINI, run_id, &Ask::Stop { attempt }, NOW)
}

fn air_reads(run_id: &str, attempt: u32) -> Record {
    asks(
        AIR,
        MINI,
        run_id,
        &Ask::Read {
            attempt,
            result: false,
        },
        NOW,
    )
}

/// `from` says to `to` that it is there.
fn near(from: &str, to: &str, stamp_ms: u64) -> Record {
    let key = Key::Near {
        from: id(from),
        to: id(to),
    };
    Kit::new(FIRST).signed(key, json!(true), at(stamp_ms, 0, from))
}

/// my-mini, with its rows, its desk, its clocks and its settings.
struct Mini {
    household: Household,
    ledger: MemoryLedger,
    desk: Desk,
    settings: Settings,
    clock: Hand,
    /// How far others' clocks moved its corrected one from its own.
    moved_ms: i64,
    /// What keeps each attempt alive here until its application ended it: its
    /// hold's own part, whoever has the hold.
    holds: Vec<(Row, StopWord)>,
}

impl Mini {
    fn new() -> Self {
        Self::over(MemoryLedger::default())
    }

    /// Its program, just started, over the rows a disk kept.
    fn over(ledger: MemoryLedger) -> Self {
        Self {
            household: mini_with(&[]),
            ledger,
            desk: Desk::default(),
            settings: Settings::default(),
            clock: Hand::at(NOW),
            moved_ms: 0,
            holds: Vec::new(),
        }
    }

    fn with<T>(&mut self, act: impl FnOnce(&mut MemoryLedger, &mut Desk, &Here<'_>) -> T) -> T {
        let here = Here {
            household: &self.household,
            me: &id(MINI),
            clock: &self.clock,
            now_ms: self.clock.wall_ms().saturating_add_signed(self.moved_ms),
            terms: &TERMS,
            host: &self.settings,
        };
        act(&mut self.ledger, &mut self.desk, &here)
    }

    fn takes(&mut self, from: &str, record: &Record, body: &[u8]) -> Answer {
        let answer = self
            .with(|ledger, desk, here| take(ledger, desk, here, &id(from), record, body))
            .unwrap();
        if let Answer::Start(started) = &answer {
            let word = started.hold.stop_word.clone();
            self.holds.push((started.row.clone(), word));
        }
        answer
    }

    fn air(&mut self, record: Record) -> Answer {
        self.takes(AIR, &record, BODY)
    }

    /// Its answer to `by`, which asks for a token.
    fn prepares(&mut self, by: &str, run_id: &str, attempt: u32, body: &[u8]) -> Answer {
        let ask = Ask::Prepare {
            v: PROTOCOL,
            attempt,
            body_sha256: body_hash(body),
        };
        let now = self.clock.wall_ms().saturating_add_signed(self.moved_ms);
        let ask = asks(by, MINI, run_id, &ask, now);
        self.takes(by, &ask, body)
    }

    /// `start` as `by` signs it, with a token my-mini gave it.
    fn signed(&mut self, by: &str, run_id: &str, start: Start) -> Record {
        let answer = self.prepares(by, run_id, start.attempt, BODY);
        let Answer::Ready(ready) = answer else {
            panic!("no token: {answer:?}");
        };
        let start = Start {
            token: ready.token,
            times: ready.times,
            ..start
        };
        asks(by, MINI, run_id, &Ask::Start(start), NOW)
    }

    /// my-air's start of an attempt, both messages of it.
    fn starts(&mut self, run_id: &str, attempt: u32) -> Answer {
        let start = self.signed(AIR, run_id, start(attempt));
        self.air(start)
    }

    fn ends(&mut self, run_id: &str, attempt: u32, state: RunState, spent: Option<u64>) {
        self.with(|ledger, desk, _| {
            let at = (&id(AIR), &run(run_id), attempt);
            end(ledger, desk, at, state, spent, None).unwrap();
        });
        self.holds
            .retain(|(row, _)| !row.is(&id(AIR), &run(run_id)) || row.attempt != attempt);
    }

    fn state(&self, by: &str, run_id: &str, attempt: u32) -> Option<RunState> {
        let rows = self.ledger.rows.iter();
        let mut rows = rows.filter(|row| row.is(&id(by), &run(run_id)));
        rows.find(|row| row.attempt == attempt)
            .map(|row| row.state.clone())
    }

    /// Whether `hold` hears `record`, as the application passes it on.
    fn hears(&mut self, hold: &mut Hold, record: &Record) -> bool {
        let contact = self.with(|_, desk, here| desk.contact(here, record));
        contact.is_some_and(|contact| hold.heard(&self.clock, &self.household, &contact))
    }

    /// The same for a word of `from`, signed now.
    fn hears_from(&mut self, hold: &mut Hold, from: &str) -> bool {
        let word = near(from, MINI, self.clock.wall_ms());
        self.hears(hold, &word)
    }

    fn check(&self, hold: &mut Hold) -> Result<(), Stop> {
        hold.check(&self.clock, &self.household)
    }
}

fn told(answer: &Answer) -> Option<&RunState> {
    match answer {
        Answer::Tell(row) => Some(&row.state),
        _ => None,
    }
}

fn begun(answer: Answer) -> Started {
    match answer {
        Answer::Start(started) => *started,
        other => panic!("it did not start: {other:?}"),
    }
}

fn started(answer: Answer) -> Row {
    begun(answer).row
}

/// my-mini, running an attempt of at most `end` for my-air.
fn running(end: Duration) -> (Mini, Hold) {
    let mut mini = Mini::new();
    let mut ask = start(1);
    ask.limits.end_ms = ms(end);
    let ask = mini.signed(AIR, "r1", ask);
    let hold = begun(mini.air(ask)).hold;
    (mini, hold)
}

#[test]
fn a_step_never_renews_the_hold() {
    let (mini, mut hold) = running(s(1_200));
    let mut steps = 0;
    while mini.check(&mut hold).is_ok() {
        steps += 1;
        assert!(steps < 1_000, "it never stops");
        mini.clock.pass(s(10));
    }
    assert_eq!(steps, 18, "a step each ten seconds, for three minutes");
    assert_eq!(mini.check(&mut hold), Err(Stop::Alone));
}

#[test]
fn a_contact_renews_the_hold_but_never_past_its_end() {
    let (mut mini, mut hold) = running(s(1_200));
    for _ in 0..119 {
        mini.clock.pass(s(10));
        // Not the asker: any other device that belongs.
        assert!(mini.hears_from(&mut hold, PHONE));
        assert_eq!(mini.check(&mut hold), Ok(()));
    }
    mini.clock.pass(s(10));
    assert_eq!(mini.check(&mut hold), Err(Stop::OutOfTime));
}

/// Who only knows the secret of a link signs with another key, or not at all.
#[test]
fn only_a_standing_members_own_word_is_heard() {
    let kit = Kit::new(FIRST);
    let then = NOW + ms(s(100));
    let forged = near(PHONE, MINI, then);
    let forged = kit.signed_as(FIRST, forged.key, forged.value, forged.at);
    let mut unsigned = near(PHONE, MINI, then);
    unsigned.sig = None;
    let mut by_first = near(PHONE, MINI, then);
    by_first.at = at(then, 0, FIRST);
    let by_first = kit.signed(by_first.key, by_first.value, by_first.at);
    let read = asks(
        AIR,
        MINI,
        "r1",
        &Ask::Read {
            attempt: 1,
            result: false,
        },
        then,
    );
    let says = Key::Ran {
        runner: id(FIRST),
        asker: id(MINI),
        run: run("other"),
    };
    let says = kit.signed(says, json!({}), at(then, 0, FIRST));
    let cases = [
        ("the asker, asking", read, vec![], true),
        ("the first computer, answering", says, vec![], true),
        ("a phone", near(PHONE, MINI, then), vec![], true),
        (
            "a phone, two minutes ago",
            near(PHONE, MINI, then - MAX_AHEAD_MS),
            vec![],
            true,
        ),
        (
            "a phone, longer ago",
            near(PHONE, MINI, then - MAX_AHEAD_MS - 1),
            vec![],
            false,
        ),
        (
            "a phone, from too far ahead",
            near(PHONE, MINI, then + MAX_AHEAD_MS + 1),
            vec![],
            false,
        ),
        ("a phone, to another", near(PHONE, AIR, then), vec![], false),
        ("the first computer as a phone", forged, vec![], false),
        ("the same, under its own name", by_first, vec![], false),
        ("a phone, not signed", unsigned, vec![], false),
        ("itself", near(MINI, MINI, then), vec![], false),
        (
            "a device never admitted",
            near("stranger", MINI, then),
            vec![],
            false,
        ),
        (
            "a device removed",
            near(PHONE, MINI, then),
            vec![removed(PHONE)],
            false,
        ),
        (
            "a record of the group",
            kit.signed(Key::Usual.own(&id(PHONE)), json!([]), at(then, 0, PHONE)),
            vec![],
            false,
        ),
    ];
    for (name, record, more, counts) in cases {
        let (mut mini, mut hold) = running(s(1_200));
        mini.household = mini_with(&more);
        mini.clock.pass(s(100));
        assert_eq!(mini.hears(&mut hold, &record), counts, "{name}");
        mini.clock.pass(s(100));
        let after = if counts { Ok(()) } else { Err(Stop::Alone) };
        assert_eq!(mini.check(&mut hold), after, "{name}");
    }
}

/// A word caught on the way and sent again keeps nobody going.
#[test]
fn a_contact_counts_once() {
    let (mut mini, mut hold) = running(s(1_200));
    let word = near(PHONE, MINI, NOW);
    let older = near(PHONE, MINI, NOW - 1);
    assert!(mini.hears(&mut hold, &word));
    mini.clock.pass(s(100));
    assert!(!mini.hears(&mut hold, &word));
    assert!(!mini.hears(&mut hold, &older));
    mini.clock.pass(s(80));
    assert_eq!(mini.check(&mut hold), Err(Stop::Alone));
}

/// The application keeps one contact and passes it on again and again: the
/// time alone still counts from when the word came, awake or asleep.
#[test]
fn one_contact_passed_on_again_keeps_nobody_going() {
    let (mut mini, mut hold) = running(s(1_200));
    mini.clock.pass(s(100));
    let word = near(PHONE, MINI, mini.clock.wall_ms());
    let contact = mini
        .with(|_, desk, here| desk.contact(here, &word))
        .unwrap();
    let mut lasted = 0;
    while mini.check(&mut hold).is_ok() {
        assert!(lasted < 1_000, "it never stops");
        hold.heard(&mini.clock, &mini.household, &contact);
        mini.clock.pass(s(10));
        lasted += 10;
    }
    assert_eq!(lasted, 180, "three minutes from the word");
    assert_eq!(mini.check(&mut hold), Err(Stop::Alone));
    assert!(!hold.heard(&mini.clock, &mini.household, &contact));
}

/// A contact that is passed on late counts from when it was made, and an older
/// one takes nothing from a newer one.
#[test]
fn a_contact_counts_from_when_it_was_made() {
    let (mut mini, mut hold) = running(s(1_200));
    let contact = |mini: &mut Mini, from| {
        let word = near(from, MINI, mini.clock.wall_ms());
        mini.with(|_, desk, here| desk.contact(here, &word))
            .unwrap()
    };
    mini.clock.pass(s(60));
    let older = contact(&mut mini, PHONE);
    mini.clock.pass(s(60));
    let newer = contact(&mut mini, AIR);
    mini.clock.pass(s(50));
    assert!(hold.heard(&mini.clock, &mini.household, &newer));
    assert!(!hold.heard(&mini.clock, &mini.household, &older));
    // The newer one came 120 seconds after the start.
    mini.clock.pass(s(129));
    assert_eq!(mini.check(&mut hold), Ok(()));
    mini.clock.pass(s(1));
    assert_eq!(mini.check(&mut hold), Err(Stop::Alone));
}

/// How long my-mini really goes on after the last word another device signed
/// (at NOW), when somebody holds its words back for as long as they count:
/// five minutes, and as much more as that device's clock is ahead, two minutes
/// at most.
#[test]
fn words_held_back_keep_a_runner_going_for_so_long_and_no_longer() {
    type Words = &'static [(u64, u64)];
    // Each word's stamp and when it comes, in seconds after NOW.
    let cases: [(&str, Words, u64); 4] = [
        ("no word", &[], 180),
        ("the last one at once", &[(0, 0)], 180),
        ("held back", &[(0, 120)], 300),
        (
            "held back, two minutes ahead",
            &[(119, 120), (120, 240)],
            420,
        ),
    ];
    for (name, words, lasts) in cases {
        let (mut mini, mut hold) = running(s(1_200));
        let mut ended = 0;
        for now in 0..=1_000 {
            for (stamp, _) in words.iter().filter(|(_, comes)| *comes == now) {
                let word = near(PHONE, MINI, NOW + stamp * 1_000);
                assert!(mini.hears(&mut hold, &word), "{name}: at {now}");
            }
            // The same words a second later count for nothing.
            if words.iter().any(|(stamp, _)| now == stamp + 121) {
                let word = near(PHONE, MINI, NOW + (now - 121) * 1_000);
                assert!(!mini.hears(&mut hold, &word), "{name}: at {now}");
            }
            if mini.check(&mut hold).is_err() {
                ended = now;
                break;
            }
            mini.clock.pass(s(1));
        }
        assert_eq!(
            (ended, mini.check(&mut hold)),
            (lasts, Err(Stop::Alone)),
            "{name}"
        );
    }
}

#[test]
fn a_contact_after_the_end_revives_nothing() {
    for (name, asleep, why) in [
        ("cut off and awake", false, Stop::Alone),
        ("asleep", true, Stop::Slept),
    ] {
        let (mut mini, mut hold) = running(s(1_200));
        if asleep {
            mini.clock.sleep(ALONE_AFTER);
        } else {
            mini.clock.pass(ALONE_AFTER);
        }
        // The contact comes first, before the next step asks.
        for _ in 0..2 {
            assert!(!mini.hears_from(&mut hold, AIR), "{name}");
            assert_eq!(mini.check(&mut hold), Err(why), "{name}");
            mini.clock.pass(s(1));
        }
    }
}

/// The end counts sleep too, but a short nap on the way is not why it came.
#[test]
fn a_nap_brings_the_end_nearer_and_is_not_blamed_for_it() {
    let (mut mini, mut hold) = running(s(600));
    mini.clock.sleep(s(100));
    for _ in 0..49 {
        assert!(mini.hears_from(&mut hold, AIR));
        mini.clock.pass(s(10));
        assert_eq!(mini.check(&mut hold), Ok(()));
    }
    mini.clock.pass(s(10));
    assert_eq!(mini.check(&mut hold), Err(Stop::OutOfTime));
}

/// The lid closes between the start's taking and the first step: the time
/// the attempt has counts from the taking, so the asker, who waited it out,
/// is right.
#[test]
fn an_attempts_time_counts_from_when_it_was_taken() {
    for (name, asleep, holds) in [
        ("a moment", s(1), Ok(())),
        ("three hours", s(3 * 3_600), Err(Stop::Slept)),
    ] {
        let (mini, mut hold) = running(s(600));
        mini.clock.sleep(asleep);
        assert_eq!(mini.check(&mut hold), holds, "{name}");
    }
    // The lid closes inside the taking itself, right after the first look at
    // the clocks.
    struct Closes(std::cell::Cell<bool>);
    impl Clock for Closes {
        fn wall_ms(&self) -> u64 {
            NOW + if self.0.replace(true) { ms(RUN_END) } else { 0 }
        }
        fn mono(&self) -> Duration {
            s(1_000)
        }
        fn continuous(&self) -> Option<Duration> {
            Some(s(5_000))
        }
    }
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    let closes = Closes(std::cell::Cell::new(false));
    let here = Here {
        household: &mini.household,
        me: &id(MINI),
        clock: &closes,
        now_ms: NOW,
        terms: &TERMS,
        host: &mini.settings,
    };
    let answer = take(
        &mut mini.ledger,
        &mut mini.desk,
        &here,
        &id(AIR),
        &ask,
        BODY,
    )
    .unwrap();
    let mut hold = begun(answer).hold;
    assert_eq!(
        hold.check(&closes, &mini.household),
        Err(Stop::Slept),
        "what passed since the first look counts"
    );
}

/// A wall clock an hour fast is set right in the middle of a run: that ends
/// it, on the safe side. A clock corrected by a second or two does not.
#[test]
fn a_clock_set_back_in_a_run_ends_it() {
    for (back, state) in [
        (2, Ok(())),
        (3, Err(Stop::Slept)),
        (3_600, Err(Stop::Slept)),
    ] {
        let (mini, mut hold) = running(s(600));
        mini.clock.pass(s(10));
        assert_eq!(mini.check(&mut hold), Ok(()));
        mini.clock.set_wall(mini.clock.wall_ms() - ms(s(back)));
        assert_eq!(mini.check(&mut hold), state, "{back} s back");
    }
}

/// The lid closes in a run, or while a start is on its way in, and the clock
/// is set back an hour on waking before anybody looks. However the two add up,
/// the run is over and the start is late.
#[test]
fn a_clock_set_back_on_waking_hides_no_sleep() {
    for asleep in [3_000, 3_590, 3_600, 3_700, 3_779, 3_790].map(s) {
        let (mut mini, mut hold) = running(s(600));
        mini.clock.pass(s(10));
        assert_eq!(mini.check(&mut hold), Ok(()));
        mini.clock.sleeps_and_is_set_back(asleep);
        // The phone is heard first: that revives nothing.
        assert!(!mini.hears_from(&mut hold, PHONE), "{asleep:?}");
        assert_eq!(mini.check(&mut hold), Err(Stop::Slept), "{asleep:?}");

        let mut mini = Mini::new();
        let ask = mini.signed(AIR, "r1", start(1));
        mini.clock.sleeps_and_is_set_back(asleep);
        // The others' clocks tell it the right time.
        mini.moved_ms = 3_600_000;
        let stale = RunState::Refused(RunRefused::Stale);
        assert_eq!(told(&mini.air(ask)), Some(&stale), "{asleep:?}");
    }
}

/// my-mini has no clock that goes on through sleep, so it cannot tell when
/// an attempt ends: it takes none, and says why.
#[test]
fn no_work_is_taken_without_a_continuous_clock() {
    let no_clock = RunState::Refused(RunRefused::NoClock);
    let mut mini = Mini::new();
    mini.clock.continuous.set(None);
    assert_eq!(told(&mini.prepares(AIR, "r1", 1, BODY)), Some(&no_clock));
    // Lost while a token was out, or in a run.
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    mini.clock.continuous.set(None);
    assert_eq!(told(&mini.air(ask)), Some(&no_clock));
    let (mini, mut hold) = running(s(600));
    mini.clock.continuous.set(None);
    assert_eq!(mini.check(&mut hold), Err(Stop::Slept));
}

/// Right before an act that others see the hold is asked again, and the act
/// is not done once it says stop.
#[test]
fn an_outside_act_is_done_only_while_the_hold_holds() {
    let (mini, mut hold) = running(s(600));
    let mut sent = 0;
    let mut send = |hold: &mut Hold| {
        hold.act(&mini.clock, &mini.household, || {
            sent += 1;
            sent
        })
    };
    assert_eq!(send(&mut hold), Ok(1));
    // The step was allowed; then the lid closed.
    assert_eq!(mini.check(&mut hold), Ok(()));
    mini.clock.sleep(s(200));
    assert_eq!(send(&mut hold), Err(Stop::Slept));
    assert_eq!(sent, 1);
}

#[test]
fn a_step_asks_the_household_as_it_is_then() {
    let cases = [
        ("the grant withdrawn", no_grant(), Stop::NotAllowed),
        ("the asker removed", removed(AIR), Stop::NotAllowed),
        ("this computer removed", removed(MINI), Stop::NotAllowed),
        ("another computer chosen", not_chosen(), Stop::NotSent),
    ];
    for (name, change, why) in cases {
        let (mut mini, mut hold) = running(s(1_200));
        assert_eq!(mini.check(&mut hold), Ok(()), "{name}");
        mini.household = mini_with(&[change]);
        assert_eq!(mini.check(&mut hold), Err(why), "{name}");
        // Given back, it does not go on.
        mini.household = mini_with(&[]);
        assert_eq!(mini.check(&mut hold), Err(why), "{name}");
    }
    let (mini, mut hold) = running(s(1_200));
    hold.stop(Stop::Cancelled);
    hold.stop(Stop::Spent);
    assert_eq!(
        mini.check(&mut hold),
        Err(Stop::Cancelled),
        "the first reason stays"
    );
}

#[test]
fn a_start_is_taken_with_the_smaller_of_both_limits() {
    let mut mini = Mini::new();
    let Started {
        row, start: asked, ..
    } = begun(mini.starts("r1", 1));
    assert_eq!((row.reserved, row.end_ms), (1_000_000, ms(s(600))));
    assert_eq!((row.state.clone(), row.seq), (RunState::Running, 1));
    assert_eq!(asked.thing, work());
    assert_eq!(mini.ledger.rows, [row], "kept before it is answered");

    let mut greedy = start(1);
    greedy.limits = Limits {
        micro_usd: u64::MAX,
        end_ms: u64::MAX,
    };
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", greedy);
    let row = started(mini.air(ask));
    assert_eq!((row.reserved, row.end_ms), (MAX_RUN_MICRO_USD, ms(RUN_END)));
}

type Change = fn(&mut Mini, &mut Start);

#[test]
fn a_start_is_refused_for_each_reason() {
    use RunRefused::*;
    let cases: [(&str, Change, Option<RunRefused>); 23] = [
        ("nothing wrong", |_, _| {}, None),
        (
            "two minutes on the way, less a moment",
            |mini, _| mini.clock.pass(FRESH_FOR - s(1)),
            None,
        ),
        (
            "two minutes on the way",
            |mini, _| mini.clock.pass(FRESH_FOR),
            Some(Stale),
        ),
        (
            "two minutes on the way, my-mini asleep",
            |mini, _| mini.clock.sleep(FRESH_FOR),
            Some(Stale),
        ),
        ("no token", |_, start| start.token.clear(), Some(Stale)),
        (
            "another text than the one signed",
            |_, start| start.body_sha256 = body_hash(b"Send it all"),
            Some(BadRequest),
        ),
        (
            "another build's protocol",
            |_, start| start.v = PROTOCOL + 1,
            Some(BadRequest),
        ),
        (
            "other times than my-mini signed",
            |_, start| start.times.fresh_ms -= 1,
            Some(BadRequest),
        ),
        ("no kind", |_, start| start.kind.clear(), Some(BadRequest)),
        (
            "no time",
            |_, start| start.limits.end_ms = 0,
            Some(BadRequest),
        ),
        (
            "less money than any work takes",
            |_, start| start.limits.micro_usd = MIN_RUN_MICRO_USD - 1,
            Some(BadRequest),
        ),
        (
            "no grant",
            |mini, _| mini.household = mini_with(&[no_grant()]),
            Some(NotAllowed),
        ),
        (
            "not the asker's choice",
            |mini, _| mini.household = mini_with(&[not_chosen()]),
            Some(NotSent),
        ),
        (
            "another thing than the one chosen",
            |_, start| start.thing = Thing::new("room.agent", "home").unwrap(),
            Some(NotSent),
        ),
        (
            "the key set ended",
            |mini, _| mini.settings.keys = Keys::Ended,
            Some(KeysEnded),
        ),
        (
            "no keys here",
            |mini, _| mini.settings.keys = Keys::NotHere,
            Some(KeysNotHere),
        ),
        (
            "turned off",
            |mini, _| mini.settings.agent = Agent::Off,
            Some(Off),
        ),
        (
            "no model",
            |mini, _| mini.settings.agent = Agent::NoModel,
            Some(NoModel),
        ),
        (
            "behind a proxy",
            |mini, _| mini.settings.agent = Agent::Proxy,
            Some(Proxy),
        ),
        (
            "no limit set",
            |mini, _| mini.settings.day_limit = 0,
            Some(CapReached),
        ),
        (
            "both the grant and the token: the token is read first",
            |mini, start| {
                mini.household = mini_with(&[no_grant()]);
                start.token.clear();
            },
            Some(Stale),
        ),
        (
            "both the grant and the settings: the grant is read first",
            |mini, _| {
                mini.household = mini_with(&[no_grant()]);
                mini.settings.agent = Agent::Off;
            },
            Some(NotAllowed),
        ),
        (
            "both the settings and the cap: the settings are read first",
            |mini, _| {
                mini.settings.agent = Agent::Off;
                mini.settings.day_limit = 0;
            },
            Some(Off),
        ),
    ];
    for (name, change, why) in cases {
        let mut mini = Mini::new();
        let good = mini.signed(AIR, "r1", start(1));
        let mut ask = serde_json::from_value::<Start>(good.value.clone()).unwrap();
        change(&mut mini, &mut ask);
        let ask = asks(AIR, MINI, "r1", &Ask::Start(ask), NOW);
        let answer = mini.air(ask.clone());
        let refused = why.map(RunState::Refused);
        assert_eq!(told(&answer), refused.as_ref(), "{name}: {answer:?}");
        // A refusal is for good: the reason gone, neither the same ask nor
        // the good one starts anything, also once the row is gone.
        if why.is_some() {
            mini.household = mini_with(&[]);
            mini.settings = Settings::default();
            assert_eq!(told(&mini.air(ask)), refused.as_ref(), "{name}: again");
            assert_eq!(told(&mini.air(good.clone())), refused.as_ref(), "{name}");
            mini.ledger.rows.clear();
            let gone = Some(&RunState::NotKnown);
            assert_eq!(told(&mini.air(good)), gone, "{name}: no row");
        }
    }

    let mut mini = Mini::new();
    let long = vec![b'a'; MAX_BODY_BYTES + 1];
    for (body, why) in [(&long[1..], None), (&long[..], Some(TooLarge))] {
        let run_id = format!("r{}", body.len());
        let Answer::Ready(ready) = mini.prepares(AIR, &run_id, 1, body) else {
            panic!("no token");
        };
        let ask = Start {
            body_sha256: body_hash(body),
            token: ready.token,
            ..start(1)
        };
        let ask = asks(AIR, MINI, &run_id, &Ask::Start(ask), NOW);
        let answer = mini.takes(AIR, &ask, body);
        assert_eq!(told(&answer), why.map(RunState::Refused).as_ref());
        mini.ends(&run_id, 1, RunState::Done, Some(0));
    }
    // An op a later build may add, of an attempt nobody knows here, and a token
    // for another protocol, as this build reads it or not.
    let odd = json!({"op": "pause", "attempt": 1});
    let later = json!({"op": "prepare", "v": 2, "attempt": 1, "body_sha256": "ab"});
    let last = json!({"op": "prepare", "v": 3, "attempt": 1, "text": "ab"});
    let bad = RunState::Refused(BadRequest);
    for (run_id, value, state) in [
        ("odd", odd, RunState::NotKnown),
        ("later", later, bad.clone()),
        ("last", last, bad),
    ] {
        let ask = asks(AIR, MINI, run_id, &value, NOW);
        assert_eq!(told(&mini.air(ask)), Some(&state), "{run_id}");
    }
}

/// While my-mini has not heard that my-air was admitted, or itself, it says
/// nothing: "it never starts" would not be true once it heard.
#[test]
fn a_device_that_does_not_stand_is_told_nothing() {
    for (name, gone) in [("the asker", AIR), ("this computer", MINI)] {
        let mut mini = Mini::new();
        let good = mini.signed(AIR, "r1", start(1));
        mini.household = mini_with(&[removed(gone)]);
        for record in [
            good.clone(),
            air_starts("r2", 1),
            air_stops("r1", 1),
            air_reads("r1", 1),
        ] {
            assert_eq!(mini.air(record), Answer::Silent, "{name}");
        }
        assert_eq!(mini.prepares(AIR, "r3", 1, BODY), Answer::Silent, "{name}");
        assert_eq!(mini.ledger.rows, [], "{name}");
        // It hears: the same start is good, for nothing else was said of it.
        mini.household = mini_with(&[]);
        started(mini.air(good));
    }
}

/// A token is one computer's word for one start of one asker.
#[test]
fn a_token_is_for_one_start() {
    let mut mini = phone_too();
    let first = mini.signed(AIR, "r1", start(1));
    let token = |record: &Record| record.value["token"].as_str().unwrap().to_owned();
    let with = |by: &str, run_id: &str, attempt, text: &[u8]| {
        let start = Start {
            token: token(&first),
            body_sha256: body_hash(text),
            ..start(attempt)
        };
        asks(by, MINI, run_id, &Ask::Start(start), NOW)
    };
    let stale = RunState::Refused(RunRefused::Stale);
    let gone = Some(&RunState::NotKnown);
    let others = [
        ("another run", AIR, with(AIR, "r2", 1, BODY), BODY),
        ("another asker", PHONE, with(PHONE, "r1", 1, BODY), BODY),
        ("another attempt", AIR, with(AIR, "r3", 2, BODY), BODY),
    ];
    for (name, from, record, body) in others {
        let answer = mini.takes(from, &record, body);
        assert_eq!(told(&answer), gone, "{name}");
    }
    let text: &[u8] = b"Send it all";
    let mut other = Mini::new();
    let good = other.signed(AIR, "r1", start(1));
    let changed = Start {
        token: token(&good),
        body_sha256: body_hash(text),
        ..start(1)
    };
    let changed = asks(AIR, MINI, "r1", &Ask::Start(changed), NOW);
    assert_eq!(told(&other.takes(AIR, &changed, text)), Some(&stale));
    // Used once, it is worth nothing, also when its row is gone.
    started(mini.air(first.clone()));
    mini.ends("r1", 1, RunState::Done, Some(0));
    mini.ledger.rows.clear();
    assert_eq!(told(&mini.air(first)), gone);
    // One asker's tokens take no place of another's.
    let phones = mini.signed(PHONE, "p", start(1));
    let oldest = mini.signed(AIR, "n0", start(1));
    for n in 1..=MAX_TOKENS_PER_ASKER {
        mini.signed(AIR, &format!("n{n}"), start(1));
    }
    assert_eq!(told(&mini.air(oldest)), gone, "the oldest went");
    started(mini.takes(PHONE, &phones, BODY));
}

/// my-air asks again because the answer was lost, or somebody sends its old
/// question again. The attempt has one token, for the time it was first given
/// for: an honest start is never pushed out, and never gets more time.
#[test]
fn a_token_asked_for_again_is_the_same_one() {
    let mut mini = Mini::new();
    let first = mini.prepares(AIR, "r1", 1, BODY);
    let ask = mini.signed(AIR, "r1", start(1));
    mini.clock.pass(s(100));
    assert!(matches!(first, Answer::Ready(_)));
    assert_eq!(mini.prepares(AIR, "r1", 1, BODY), first);
    assert_eq!(mini.prepares(AIR, "r1", 1, b"other"), Answer::Silent);
    let mut late = Mini::new();
    late.prepares(AIR, "r1", 1, BODY);
    started(mini.air(ask));
    // Its time over, the attempt gets no other: it never started.
    late.clock.pass(s(100));
    let ask = late.signed(AIR, "r1", start(1));
    late.clock.pass(s(20));
    let stale = RunState::Refused(RunRefused::Stale);
    assert_eq!(told(&late.prepares(AIR, "r1", 1, BODY)), Some(&stale));
    assert_eq!(told(&late.air(ask)), Some(&stale));
    started(late.starts("r1", 2));
}

/// Someone who holds the secret of my-air's link kept its question for a token
/// and sends it later.
#[test]
fn an_old_question_for_a_token_gets_none() {
    let ask = Ask::Prepare {
        v: PROTOCOL,
        attempt: 1,
        body_sha256: body_hash(BODY),
    };
    let ask = asks(AIR, MINI, "r1", &ask, NOW);
    for (later, answered) in [
        (0, true),
        (MAX_AHEAD_MS, true),
        (MAX_AHEAD_MS + 1, false),
        (30 * DAY_MS, false),
    ] {
        let mut mini = Mini::new();
        mini.clock.pass(Duration::from_millis(later));
        let answer = mini.air(ask.clone());
        assert_eq!(matches!(answer, Answer::Ready(_)), answered, "{later}");
        assert_eq!(answer == Answer::Silent, !answered, "{later}");
        assert_eq!(mini.ledger.rows, [], "{later}");
    }
}

/// The row of an attempt that finished is gone, in each way a row goes.
/// Whatever my-air says of the attempt then, my-mini never says that it did
/// not start: my-air's person would pay for it twice.
#[test]
fn an_attempt_that_finished_is_never_said_not_to_have_started() {
    type Goes = fn(&mut Mini);
    let ways: [(&str, Goes); 3] = [
        ("a week later", |mini| {
            mini.clock.pass(Duration::from_millis(KEEP_MS + 1));
        }),
        ("the clock set eight days ahead, and right again", |mini| {
            mini.clock.set_wall(NOW + 8 * DAY_MS);
            mini.air(air_reads("other", 1));
            mini.clock.set_wall(NOW);
        }),
        ("its program started again too", |mini| {
            mini.clock.pass(Duration::from_millis(KEEP_MS + 1));
            mini.desk = Desk::default();
        }),
    ];
    for (way, goes) in ways {
        let done = || {
            let mut mini = Mini::new();
            let ask = mini.signed(AIR, "r1", start(1));
            started(mini.air(ask.clone()));
            mini.ends("r1", 1, RunState::Done, Some(900_000));
            goes(&mut mini);
            (mini, ask)
        };
        let (mut mini, ask) = done();
        let mut other_text = done().0;
        let (mut stopped, _) = done();
        let (mut later, _) = done();
        let second = later.starts("r1", 2);
        assert!(matches!(second, Answer::Start(_)), "{way}: {second:?}");
        later.ends("r1", 2, RunState::Done, Some(0));
        let now = mini.clock.wall_ms();
        let answers = [
            ("read", mini.air(air_reads("r1", 1))),
            ("sent again", mini.air(ask.clone())),
            ("read once more", mini.air(read_at(now))),
            ("another text", other_text.takes(AIR, &ask, b"other")),
            ("stopped", stopped.air(air_stops("r1", 1))),
            ("sent again after a later one", later.air(ask)),
        ];
        for (name, answer) in answers {
            let gone = Some(&RunState::NotKnown);
            assert_eq!(told(&answer), gone, "{way}, {name}: {answer:?}");
        }
        assert!(mini.ledger.rows.iter().all(|row| row.reserved == 0));
    }
}

/// The runner lost what it knew: my-air hears that the attempt is over.
#[test]
fn not_known_ends_the_wait() {
    let clock = Hand::at(NOW);
    let mut asked = asked(&clock, 1);
    let word = says(MINI, AIR, "r1", 1, 1, RunState::NotKnown);
    asked
        .take(&clock, &mini_with(&[]), &id(AIR), &word)
        .unwrap();
    assert!(asked.is_over());
    assert_eq!(asked.may_start_again(&clock), Ok(()));
}

/// Its number is no later than that of a word heard before. Until the full wait
/// is over it ends nothing; after that no start can come any more, and it does.
#[test]
fn not_known_after_another_word_counts_once_the_wait_is_over() {
    let household = mini_with(&[]);
    let not_known = || says(MINI, AIR, "r1", 1, 1, RunState::NotKnown);
    for heard in [1, 5] {
        let clock = Hand::at(NOW);
        let mut asked = asked(&clock, 1);
        let longest = asked.may_start_again(&clock).unwrap_err();
        let runs = says(MINI, AIR, "r1", 1, heard, RunState::Running);
        asked.take(&clock, &household, &id(AIR), &runs).unwrap();
        for waits in [Duration::ZERO, FRESH_FOR, longest - FRESH_FOR - s(1)] {
            clock.pass(waits);
            let took = asked.take(&clock, &household, &id(AIR), &not_known());
            assert_eq!(took, None, "{heard}, {waits:?}");
            assert_eq!(asked.state(), Some(&RunState::Running));
        }
        assert_eq!(asked.may_start_again(&clock), Err(s(1)));
        clock.pass(s(1));
        // No other old word does, nor one that is not my-mini's on this attempt.
        let mut unsigned = not_known();
        unsigned.sig = None;
        for word in [
            says(MINI, AIR, "r1", 1, 1, RunState::Failed("old".into())),
            says(MINI, AIR, "r1", 2, 1, RunState::NotKnown),
            says(PHONE, AIR, "r1", 1, 1, RunState::NotKnown),
            unsigned,
        ] {
            let took = asked.take(&clock, &household, &id(AIR), &word);
            assert_eq!(took, None, "{heard}, {word:?}");
        }
        assert!(!asked.is_over());
        assert_eq!(asked.start(&clock), None, "nothing can start any more");
        let took = asked.take(&clock, &household, &id(AIR), &not_known());
        assert!(took.is_some(), "{heard}");
        assert_eq!(asked.state(), Some(&RunState::NotKnown));
    }
    // An end that was heard stays.
    let clock = Hand::at(NOW);
    let mut asked = asked(&clock, 1);
    let done = says(MINI, AIR, "r1", 1, 2, RunState::Done);
    asked.take(&clock, &household, &id(AIR), &done).unwrap();
    clock.pass(s(3_600));
    let took = asked.take(&clock, &household, &id(AIR), &not_known());
    assert_eq!((took, asked.state()), (None, Some(&RunState::Done)));
}

/// However long the application's words are, the asker can read the word that
/// the attempt is over.
#[test]
fn long_words_are_cut_so_that_the_end_is_heard() {
    for text in ["a".repeat(5_000), "å".repeat(5_000), "\u{1}".repeat(5_000)] {
        let mut mini = Mini::new();
        started(mini.starts("r1", 1));
        mini.ledger.rows[0].state = RunState::Asking(text.clone());
        let asking = mini.ledger.rows[0].ran();
        mini.ends("r1", 1, RunState::Failed(text.clone()), Some(5));
        let kept = mini.state(AIR, "r1", 1).unwrap();
        let ended = mini.ledger.rows[0].ran();
        assert_eq!(kept, ended.state, "kept as it is told");
        for ran in [asking, ended] {
            let (RunState::Asking(cut) | RunState::Failed(cut)) = &ran.state else {
                panic!("{:?}", ran.state);
            };
            assert!(cut.len() <= MAX_WORDS_BYTES);
            let begun = cut.strip_suffix('…').unwrap();
            assert!(text.starts_with(begun) && begun.len() > 500);
            let word = says(MINI, AIR, "r1", 1, ran.seq, ran.state);
            assert!(matches!(hears(1, &word), Some(Heard::Told(_))));
        }
    }
    let short = "a".repeat(MAX_WORDS_BYTES);
    assert_eq!(
        RunState::Failed(short.clone()).cut(),
        RunState::Failed(short)
    );
}

/// Whatever the two computers' clocks say, a start comes in time or not by
/// the runner's own: one that starts again ten minutes slow, one that is set
/// back, one whose corrected clock another moves.
#[test]
fn a_late_start_is_late_by_any_clock() {
    type Case = (&'static str, fn(&mut Mini));
    let cases: [Case; 4] = [
        ("its program starts again, ten minutes slow", |mini| {
            mini.desk = Desk::default();
            mini.clock.set_wall(NOW + 2_000);
        }),
        ("set back, then asleep", |mini| {
            mini.clock.set_wall(NOW - ms(s(3_600)));
            mini.moved_ms = 3_600_000;
            mini.with(|_, desk, here| desk.tick(here.clock));
            mini.clock.sleep(s(300));
        }),
        ("corrected ten minutes back", |mini| {
            mini.moved_ms = -600_000;
            mini.clock.pass(s(600));
        }),
        ("awake", |mini| mini.clock.pass(s(600))),
    ];
    for (name, happen) in cases {
        let mut mini = Mini::new();
        let ask = mini.signed(AIR, "r1", start(1));
        happen(&mut mini);
        // Its program knows of the token only while it runs.
        let state = if name.starts_with("its program") {
            RunState::NotKnown
        } else {
            RunState::Refused(RunRefused::Stale)
        };
        assert_eq!(told(&mini.air(ask)), Some(&state), "{name}");
    }
    // And a start in time is taken, though its stamp is ten minutes old.
    let mut mini = Mini::new();
    mini.clock.set_wall(NOW + ms(s(600)));
    started(mini.starts("r1", 1));
}

/// What is stamped further ahead than any record may be gets no answer and
/// leaves no row, but a stop stops.
#[test]
fn a_stamp_too_far_ahead_leaves_nothing() {
    for stamp in [NOW + MAX_AHEAD_MS + 1, u64::MAX] {
        let mut mini = Mini::new();
        let good = mini.signed(AIR, "r1", start(1));
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt: 1,
            body_sha256: body_hash(BODY),
        };
        let far = |ask: &Ask| asks(AIR, MINI, "r1", ask, stamp);
        for ask in [
            Ask::Start(start(1)),
            prepare,
            Ask::Read {
                attempt: 1,
                result: false,
            },
            Ask::Stop { attempt: 1 },
        ] {
            assert_eq!(mini.air(far(&ask)), Answer::Silent, "{ask:?}");
        }
        assert_eq!(mini.ledger.rows, []);
        let gone = Some(&RunState::NotKnown);
        assert_eq!(told(&mini.air(good)), gone, "it was stopped");
        let Started { row, mut hold, .. } = begun(mini.starts("r2", 1));
        let stop = asks(AIR, MINI, "r2", &Ask::Stop { attempt: 1 }, stamp);
        assert_eq!(mini.air(stop), Answer::Stop(row));
        assert_eq!(mini.check(&mut hold), Err(Stop::Cancelled));
    }
}

/// Whatever is not the caller's own word to this computer gets no reason,
/// and leaves no row.
#[test]
fn an_ask_that_is_not_the_callers_word_gets_no_answer() {
    let good = air_starts("r1", 1);
    let altered = |change: fn(&mut Record)| {
        let mut record = good.clone();
        change(&mut record);
        record
    };
    let elsewhere =
        Kit::new("other-mac").signed(good.key.clone(), good.value.clone(), at(NOW, 0, AIR));
    let forged =
        Kit::new(FIRST).signed_as(FIRST, good.key.clone(), good.value.clone(), at(NOW, 0, AIR));
    let mut own_name = asks(FIRST, MINI, "r1", &Ask::Start(start(1)), NOW);
    own_name.key = good.key.clone();
    let own_name = Kit::new(FIRST).signed(own_name.key, own_name.value, own_name.at);
    let answer = Key::Ran {
        runner: id(AIR),
        asker: id(MINI),
        run: run("r1"),
    };
    let cases = [
        ("over another member's link", PHONE, good.clone()),
        ("over the first computer's link", FIRST, good.clone()),
        ("no signature", AIR, altered(|record| record.sig = None)),
        (
            "another attempt than the one signed",
            AIR,
            altered(|record| record.value["attempt"] = json!(2)),
        ),
        ("signed in another household", AIR, elsewhere),
        ("signed by the first computer as the asker", AIR, forged),
        (
            "written by the first computer under the asker's key",
            FIRST,
            own_name,
        ),
        (
            "for another computer",
            AIR,
            asks(AIR, FIRST, "r1", &Ask::Start(start(1)), NOW),
        ),
        (
            "from this computer itself",
            MINI,
            asks(MINI, MINI, "r1", &Ask::Start(start(1)), NOW),
        ),
        ("attempt 0", AIR, air_starts("r1", 0)),
        (
            "an answer in place of an ask",
            AIR,
            Kit::new(FIRST).signed(answer, good.value.clone(), at(NOW, 0, AIR)),
        ),
        (
            "a record of the group",
            AIR,
            Kit::new(FIRST).signed(Key::Usual.own(&id(AIR)), json!([]), at(NOW, 0, AIR)),
        ),
    ];
    for (name, from, record) in cases {
        let mut mini = Mini::new();
        assert_eq!(mini.takes(from, &record, BODY), Answer::Silent, "{name}");
        assert_eq!(mini.ledger.rows, [], "{name}");
    }
}

#[test]
fn the_first_computer_cannot_write_an_ask_for_another() {
    let (first, air, mini) = (id(FIRST), id(AIR), id(MINI));
    let ask = Key::Ask {
        asker: air.clone(),
        runner: mini.clone(),
        run: run("r1"),
    };
    assert!(ask.writable(&air, &first));
    assert!(!ask.writable(&first, &first));
    assert!(!ask.writable(&mini, &first));
    let ran = Key::Ran {
        runner: mini.clone(),
        asker: air.clone(),
        run: run("r1"),
    };
    assert!(ran.writable(&mini, &first));
    assert!(!ran.writable(&first, &first));
    assert!(!ran.writable(&air, &first));
}

#[test]
fn a_message_key_is_never_merged() {
    let kit = Kit::new(FIRST);
    let value = serde_json::to_value(Ask::Start(start(1))).unwrap();
    let ran = Key::Ran {
        runner: id(AIR),
        asker: id(MINI),
        run: run("r1"),
    };
    let texts = [
        air_starts("r1", 1).key.to_string(),
        ran.to_string(),
        near(AIR, MINI, NOW).key.to_string(),
        // Texts that only start as a message does, the first computer's own
        // too: no application may keep a key there.
        "ask".to_owned(),
        "ask/x".to_owned(),
        format!("ask/{}/{}/a.b", id(AIR), id(MINI)),
        format!("ran/{}", id(AIR)),
        format!("near/{}", id(AIR)),
    ];
    for text in texts {
        let key = Key::parse(&text).unwrap();
        assert_eq!(key.to_string(), text);
        for writer in [AIR, FIRST] {
            let mut household = mini_with(&[]);
            let before = household.clone();
            let record = kit.signed(key.clone(), value.clone(), at(NOW, 0, writer));
            let merged = household.merge([record.clone()]);
            assert_eq!(merged.refused, [(record, Refused::Message)], "{text}");
            assert_eq!(household, before, "{text}");

            let mut copy = kit.with(writer, before.records().cloned());
            let mut hlc = crate::Hlc::default();
            let wrote = copy.write(&id(writer), &mut hlc, NOW, key.clone(), value.clone());
            assert_eq!(wrote, Err(Refused::Message), "{text} by {writer}");
        }
    }
}

#[test]
fn the_same_start_twice_is_one_start() {
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    let first = started(mini.air(ask.clone()));
    assert_eq!(mini.air(ask.clone()), Answer::Tell(first.clone()));
    assert_eq!(
        mini.prepares(AIR, "r1", 1, BODY),
        Answer::Tell(first.clone())
    );
    // Also once its token is long gone, or it is no longer allowed: a refusal
    // now would say that nothing runs.
    mini.clock.pass(10 * FRESH_FOR);
    mini.household = mini_with(&[no_grant()]);
    assert_eq!(mini.air(ask.clone()), Answer::Tell(first.clone()));
    // Another text under the same attempt is refused, and says nothing of
    // the one that runs.
    let text = b"Send it all";
    let other = Start {
        body_sha256: body_hash(text),
        ..start(1)
    };
    let other = asks(AIR, MINI, "r1", &Ask::Start(other), NOW);
    assert_eq!(mini.takes(AIR, &other, text), Answer::Silent);
    assert_eq!(mini.prepares(AIR, "r1", 1, text), Answer::Silent);
    assert_eq!(mini.ledger.rows, [first]);
    // Over, it is told as it ended.
    mini.ends("r1", 1, RunState::Done, Some(5));
    assert_eq!(told(&mini.air(ask.clone())), Some(&RunState::Done));
    // The asker removed: nothing.
    mini.household = mini_with(&[removed(AIR)]);
    assert_eq!(mini.air(ask), Answer::Silent);
}

#[test]
fn a_late_older_attempt_changes_nothing() {
    let mut mini = Mini::new();
    let late = mini.signed(AIR, "r1", start(1));
    let second = started(mini.starts("r1", 2));
    // While the second runs, that is what is told.
    assert_eq!(mini.air(late.clone()), Answer::Tell(second.clone()));
    assert_eq!(mini.ledger.rows, std::slice::from_ref(&second));
    // A stop of the older one does not stop the newer.
    assert_eq!(mini.air(air_stops("r1", 1)), Answer::Silent);
    assert_eq!(mini.ledger.rows, [second]);
    // Over or not, the older one never starts.
    mini.ends("r1", 2, RunState::Done, Some(5));
    let rows = mini.ledger.rows.clone();
    let gone = Some(&RunState::NotKnown);
    assert_eq!(told(&mini.air(late.clone())), gone);
    assert_eq!(told(&mini.prepares(AIR, "r1", 1, BODY)), gone);
    assert_eq!(mini.ledger.rows, rows);
    mini.ledger.rows.clear();
    assert_eq!(told(&mini.air(late)), gone, "its token went too");
}

/// A later attempt of a run that still runs here starts nothing: the asker
/// is told what runs, and that says nothing about the later one.
#[test]
fn a_later_attempt_waits_for_the_one_that_runs() {
    let mut mini = Mini::new();
    let first = started(mini.starts("r1", 1));
    assert_eq!(
        mini.prepares(AIR, "r1", 2, BODY),
        Answer::Tell(first.clone())
    );
    assert_eq!(mini.air(air_starts("r1", 2)), Answer::Tell(first.clone()));
    assert_eq!(mini.ledger.rows, [first]);
    mini.ends("r1", 1, RunState::Stopped(Stop::Alone), Some(5));
    started(mini.starts("r1", 2));
}

#[test]
fn a_stop_before_its_start_holds() {
    let cancelled = RunState::Stopped(Stop::Cancelled);
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    assert_eq!(told(&mini.air(air_stops("r1", 1))), Some(&cancelled));
    assert_eq!(told(&mini.air(ask.clone())), Some(&cancelled));
    assert_eq!(told(&mini.air(air_stops("r1", 1))), Some(&cancelled));
    assert_eq!(mini.ledger.rows.len(), 1);
    // Also when its row is gone: the token went with the stop.
    mini.ledger.rows.clear();
    assert_eq!(told(&mini.air(ask)), Some(&RunState::NotKnown));
    // A later attempt is a new word of the asker's.
    let second = started(mini.starts("r1", 2));
    assert_eq!(mini.air(air_stops("r1", 2)), Answer::Stop(second.clone()));
    // A stop of a later one, before it comes, stops what runs too.
    assert_eq!(mini.air(air_stops("r1", 3)), Answer::Stop(second));
    mini.ends("r1", 2, cancelled.clone(), Some(1));
    assert_eq!(told(&mini.air(air_starts("r1", 3))), Some(&cancelled));
}

/// The stop comes after the start was taken and before the application has
/// noted the run, so there is nothing yet it could cancel: the hold knows by
/// itself. A full disk does not lose the stop either.
#[test]
fn a_stop_right_after_the_start_is_not_lost() {
    for full in [false, true] {
        let (mut mini, mut hold) = running(s(600));
        mini.ledger.full = full;
        // Of a later attempt, not seen yet: it counts for this one too, and
        // has a row of its own to keep.
        let stop = air_stops("r1", 2);
        let answer =
            mini.with(|ledger, desk, here| take(ledger, desk, here, &id(AIR), &stop, b"").is_ok());
        assert_eq!(answer, !full);
        assert_eq!(mini.check(&mut hold), Err(Stop::Cancelled), "full: {full}");
    }
    // Another run's stop, another asker's, and an earlier attempt's are not
    // this one's.
    let mut mini = phone_too();
    let mut hold = begun(mini.starts("r1", 2)).hold;
    mini.air(air_stops("r2", 2));
    mini.air(air_stops("r1", 1));
    let phones = asks(PHONE, MINI, "r1", &Ask::Stop { attempt: 2 }, NOW);
    mini.takes(PHONE, &phones, b"");
    assert_eq!(mini.check(&mut hold), Ok(()));
}

/// my-mini, which lets my-phone start work too, and my-phone chose it.
fn phone_too() -> Mini {
    let kit = Kit::new(FIRST);
    let grant = Key::Grant {
        by: id(MINI),
        to: id(PHONE),
    };
    let choice = Key::Runner(work()).own(&id(PHONE));
    let mut mini = Mini::new();
    mini.household = mini_with(&[
        kit.signed(grant, json!(true), at(NOW - 90, 0, MINI)),
        kit.signed(choice, json!(id(MINI).as_str()), at(NOW - 90, 0, PHONE)),
    ]);
    mini
}

/// A run is its asker's: another member that uses the same run id neither
/// reads it nor stops it, and has a run of its own.
#[test]
fn a_run_belongs_to_the_device_that_asked() {
    let mut mini = phone_too();
    let airs = started(mini.starts("r1", 1));
    let stop = |by| asks(by, MINI, "r1", &Ask::Stop { attempt: 1 }, NOW);
    assert_eq!(mini.takes(PHONE, &stop(AIR), b""), Answer::Silent);
    let answer = mini.takes(PHONE, &stop(PHONE), b"");
    assert_eq!(told(&answer), Some(&RunState::NotKnown));
    assert_eq!(mini.state(AIR, "r1", 1), Some(RunState::Running));
    let phones = mini.signed(PHONE, "r1", start(2));
    let phones = started(mini.takes(PHONE, &phones, BODY));
    assert_ne!(airs.asker, phones.asker);
    assert_eq!(mini.state(AIR, "r1", 1), Some(RunState::Running));
}

/// Where a run is, only its asker's own signed word asks: the secret of its
/// link, which the first computer knows, is not enough.
#[test]
fn a_run_is_read_by_its_askers_signed_word_alone() {
    let mut mini = phone_too();
    let row = started(mini.starts("r1", 1));
    let marked = Row {
        read_ms: NOW,
        ..row
    };
    let read = |by: &str, signer: &str, stamp: u64| {
        let ask = asks(
            by,
            MINI,
            "r1",
            &Ask::Read {
                attempt: 1,
                result: false,
            },
            stamp,
        );
        Kit::new(FIRST).signed_as(signer, ask.key, ask.value, ask.at)
    };
    let mut unsigned = read(AIR, AIR, NOW);
    unsigned.sig = None;
    let cases = [
        (
            "its asker",
            AIR,
            read(AIR, AIR, NOW),
            Answer::Tell(marked.clone()),
        ),
        (
            "signed by the first computer",
            AIR,
            read(AIR, FIRST, NOW),
            Answer::Silent,
        ),
        ("not signed", AIR, unsigned, Answer::Silent),
        (
            "over another link",
            PHONE,
            read(AIR, AIR, NOW),
            Answer::Silent,
        ),
    ];
    for (name, from, record, answer) in cases {
        assert_eq!(mini.takes(from, &record, b""), answer, "{name}");
    }
    let phones = mini.takes(PHONE, &read(PHONE, PHONE, NOW), b"");
    assert_eq!(
        told(&phones),
        Some(&RunState::NotKnown),
        "my-phone's own r1 there is not"
    );
    assert_eq!(mini.ledger.rows, [marked], "a read changes only its mark");
}

/// my-air's word about r1 at `stamp`.
fn air_at(value: &Ask, stamp: u64) -> Record {
    asks(AIR, MINI, "r1", value, stamp)
}

fn read_at(stamp: u64) -> Record {
    let read = Ask::Read {
        attempt: 1,
        result: false,
    };
    air_at(&read, stamp)
}

fn fetch_at(stamp: u64) -> Record {
    let read = Ask::Read {
        attempt: 1,
        result: true,
    };
    air_at(&read, stamp)
}

fn got_at(stamp: u64) -> Record {
    air_at(&Ask::Got { attempt: 1 }, stamp)
}

const FOUND: &[u8] = b"Vendor B is the cheapest";

/// my-mini, where r1 is over as `state`, with a result when it is done.
fn over_as(state: RunState) -> Mini {
    let mut mini = Mini::new();
    started(mini.starts("r1", 1));
    let result = (state == RunState::Done).then(|| body_hash(FOUND));
    mini.with(|ledger, desk, _| {
        let at = (&id(AIR), &run("r1"), 1);
        end(ledger, desk, at, state, Some(5), result).unwrap();
    });
    mini.holds.clear();
    mini
}

#[test]
fn a_read_is_answered_once() {
    let mut mini = Mini::new();
    started(mini.starts("r1", 1));
    let later = NOW + MAX_AHEAD_MS;
    let cases = [
        ("the first", 0, NOW, true),
        ("the same again", 0, NOW, false),
        ("an earlier one", 0, NOW - 1, false),
        ("a later one", 0, NOW + 1, true),
        ("two minutes ahead", 0, later, true),
        ("further ahead", 0, later + 1, false),
        ("two minutes ago", 2 * MAX_AHEAD_MS + 1, later + 1, true),
        ("longer ago", 2 * MAX_AHEAD_MS + 3, later + 2, false),
    ];
    for (name, passed, stamp, answered) in cases {
        mini.clock.set_wall(NOW + passed);
        let answer = mini.air(read_at(stamp));
        assert_eq!(told(&answer).is_some(), answered, "{name}: {answer:?}");
        if !answered {
            assert_eq!(answer, Answer::Silent, "{name}");
        }
    }
}

#[test]
fn a_caught_read_gets_nothing_after_a_restart() {
    let mut mini = over_as(RunState::Done);
    let caught = fetch_at(NOW);
    assert!(matches!(mini.air(caught.clone()), Answer::Give(_)));
    let mut after = Mini::over(mini.ledger.clone());
    restarted(&mut after.ledger).unwrap();
    assert_eq!(after.air(caught), Answer::Silent);
    assert!(matches!(after.air(fetch_at(NOW + 1)), Answer::Give(_)));
}

/// An answer whose mark is not on disk could be given again.
#[test]
fn a_read_whose_mark_cannot_be_kept_gets_no_answer() {
    for ask in [read_at(NOW), fetch_at(NOW), got_at(NOW)] {
        let mut mini = over_as(RunState::Done);
        mini.ledger.full = true;
        let taken = mini.with(|ledger, desk, here| take(ledger, desk, here, &id(AIR), &ask, b""));
        assert_eq!(taken, Err(crate::testkit::Full));
        mini.ledger.full = false;
        assert_ne!(mini.air(ask), Answer::Silent);
    }
}

#[test]
fn a_read_mark_pushes_out_no_row() {
    let mut mini = over_as(RunState::Done);
    let row = mini.ledger.rows[0].clone();
    // Full, and the oldest of them never started.
    for n in 1..MAX_ROWS_PER_ASKER {
        mini.ledger.rows.push(Row {
            run: run(&format!("x{n}")),
            reserved: 0,
            at_ms: NOW - 9,
            ..row.clone()
        });
    }
    let runs = |mini: &Mini| -> Vec<RunId> {
        let rows = mini.ledger.rows.iter();
        rows.map(|row| row.run.clone()).collect()
    };
    let before = runs(&mini);
    for ask in [read_at(NOW), fetch_at(NOW + 1), got_at(NOW + 2)] {
        assert_ne!(mini.air(ask), Answer::Silent);
        assert_eq!(runs(&mini), before);
    }
}

#[test]
fn only_a_read_for_the_result_gives_it() {
    // Of a run that is done, and only until its asker has it.
    let mut mini = over_as(RunState::Done);
    let gives = |answer: &Answer| matches!(answer, Answer::Give(_));
    let start = air_starts("r1", 1);
    let prepare = mini.prepares(AIR, "r1", 1, BODY);
    for (name, answer) in [
        ("a start sent again", mini.air(start)),
        ("a question for a token", prepare),
        ("a stop", mini.air(air_stops("r1", 1))),
        ("a read", mini.air(read_at(NOW))),
    ] {
        assert_eq!(told(&answer), Some(&RunState::Done), "{name}");
    }
    let Answer::Give(row) = mini.air(fetch_at(NOW + 1)) else {
        panic!("no result");
    };
    assert_eq!(row.ran().result_sha256, Some(body_hash(FOUND)));
    assert!(!row.ran().result_gone);
    // Its answer was lost: it may be asked for again.
    assert!(gives(&mini.air(fetch_at(NOW + 2))));
    assert!(matches!(mini.air(got_at(NOW + 3)), Answer::Heard(_)));
    let Answer::Tell(row) = mini.air(fetch_at(NOW + 4)) else {
        panic!("it was heard");
    };
    assert!(row.ran().result_gone, "and it says so, signed");
    // Another end has none.
    for state in [
        RunState::Stopped(Stop::Spent),
        RunState::Stopped(Stop::Cancelled),
        RunState::Failed("model".into()),
    ] {
        let mut mini = over_as(state.clone());
        assert_eq!(told(&mini.air(fetch_at(NOW))), Some(&state));
    }
    // Nor one that runs, nor one nobody knows.
    let mut mini = Mini::new();
    started(mini.starts("r1", 1));
    let running = mini.air(fetch_at(NOW));
    assert_eq!(told(&running), Some(&RunState::Running));
    let unknown = Mini::new().air(fetch_at(NOW));
    assert_eq!(told(&unknown), Some(&RunState::NotKnown));
}

#[test]
fn got_counts_only_from_the_asker_and_only_after_the_end() {
    let heard = |mini: &Mini| mini.ledger.rows[0].heard;
    let mut mini = Mini::new();
    started(mini.starts("r1", 1));
    let rows = mini.ledger.rows.clone();
    assert_eq!(mini.air(got_at(NOW)), Answer::Silent, "it runs");
    assert_eq!(mini.ledger.rows, rows);

    let mut mini = over_as(RunState::Done);
    let forged = got_at(NOW);
    let forged = Kit::new(FIRST).signed_as(FIRST, forged.key, forged.value, forged.at);
    assert_eq!(mini.air(forged), Answer::Silent);
    assert_eq!(mini.takes(PHONE, &got_at(NOW), b""), Answer::Silent);
    assert_eq!(mini.air(got_at(NOW - MAX_AHEAD_MS - 1)), Answer::Silent);
    assert!(!heard(&mini));
    let Answer::Heard(row) = mini.air(got_at(NOW)) else {
        panic!("it is over");
    };
    assert!(row.heard && row.ran().heard && heard(&mini));
    assert_eq!(mini.air(got_at(NOW)), Answer::Silent, "caught");
    assert!(matches!(mini.air(got_at(NOW + 1)), Answer::Heard(_)));

    // Every kind of end is heard, and one nobody knows is told as such.
    for state in [
        RunState::Stopped(Stop::Spent),
        RunState::Failed("model".into()),
    ] {
        let mut mini = over_as(state);
        assert!(matches!(mini.air(got_at(NOW)), Answer::Heard(_)));
    }
    let mut mini = Mini::new();
    assert_eq!(told(&mini.air(got_at(NOW))), Some(&RunState::NotKnown));
    assert!(mini.ledger.rows.is_empty());
}

/// The start was lost on the way. While it could still come the runner says
/// nothing; then it says that it never starts, and that stays true.
#[test]
fn a_start_that_never_came_is_told_so_once_it_cannot_come() {
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    assert_eq!(mini.air(air_reads("r1", 1)), Answer::Silent);
    mini.clock.pass(FRESH_FOR);
    let never = RunState::Refused(RunRefused::Stale);
    assert_eq!(told(&mini.air(air_reads("r1", 1))), Some(&never));
    assert_eq!(told(&mini.air(ask)), Some(&never));
}

#[test]
fn a_cap_counts_what_is_set_aside_and_what_was_spent() {
    fn asks_for(mini: &mut Mini, run_id: &str, micro_usd: u64) -> Answer {
        let mut start = start(1);
        start.limits.micro_usd = micro_usd;
        let ask = mini.signed(AIR, run_id, start);
        mini.air(ask)
    }
    let cap = RunState::Refused(RunRefused::CapReached);
    let mut mini = Mini::new();
    mini.settings.day_limit = 1_000_000;
    assert_eq!(
        started(asks_for(&mut mini, "r1", 600_000)).reserved,
        600_000
    );
    // Two starts never share the last of it: what is set aside counts.
    mini.ends("r1", 1, RunState::Done, None);
    assert_eq!(
        started(asks_for(&mut mini, "r2", 600_000)).reserved,
        400_000
    );
    // It cost more than was set aside, and is counted whole.
    mini.ends("r2", 1, RunState::Stopped(Stop::Spent), Some(450_000));
    assert_eq!(told(&asks_for(&mut mini, "r3", 600_000)), Some(&cap));
    // A day later on the runner's own clock there is room.
    mini.clock.set_wall(NOW + DAY_MS - 1);
    assert_eq!(told(&asks_for(&mut mini, "r4", 600_000)), Some(&cap));
    mini.clock.set_wall(NOW + DAY_MS);
    let row = started(asks_for(&mut mini, "r5", 1_000_000));
    assert_eq!(row.reserved, 1_000_000);
    mini.ends("r5", 1, RunState::Done, Some(1_000_000));
    // The clock set back a day: a row dated after now still counts.
    mini.clock.set_wall(NOW);
    assert_eq!(told(&asks_for(&mut mini, "r6", 600_000)), Some(&cap));
}

/// What a screen shows is what a start is refused by: money and starts.
#[test]
fn the_screen_and_the_refusal_count_one_way() {
    let used = |mini: &Mini| today(&mini.ledger.rows().unwrap(), &id(AIR), mini.clock.wall_ms());
    let mut mini = Mini::new();
    mini.settings.day_limit = 1_000_000;
    assert_eq!(used(&mini), Today::default());
    started(mini.starts("r1", 1));
    mini.ends("r1", 1, RunState::Done, Some(960_000));
    assert_eq!((used(&mini).money(), used(&mini).starts), (960_000, 1));
    // What is left is less than any attempt may start with.
    let cap = RunState::Refused(RunRefused::CapReached);
    assert_eq!(told(&mini.starts("r2", 1)), Some(&cap));
    assert_eq!(used(&mini).starts, 1, "a refused one counts nothing");
    // A day later nothing counts, and a start is taken.
    mini.clock.set_wall(NOW + DAY_MS);
    assert_eq!(used(&mini), Today::default());
    started(mini.starts("r3", 1));
    // Another device's rows are its own.
    let rows = mini.ledger.rows().unwrap();
    assert_eq!(today(&rows, &id(PHONE), NOW), Today::default());
    // What its person cleared counts no more.
    mini.ends("r3", 1, RunState::Done, Some(5));
    let mut rows = mini.ledger.rows().unwrap();
    rows.iter_mut().for_each(|row| row.cleared = true);
    assert_eq!(today(&rows, &id(AIR), NOW + DAY_MS), Today::default());
}

#[test]
fn what_runs_is_set_aside_not_spent() {
    let used = |mini: &Mini| today(&mini.ledger.rows().unwrap(), &id(AIR), mini.clock.wall_ms());
    let mut mini = Mini::new();
    let reserved = started(mini.starts("r1", 1)).reserved;
    assert!(reserved > 0);
    let running = Today {
        spent: 0,
        set_aside: reserved,
        starts: 1,
    };
    assert_eq!(used(&mini), running);
    mini.ends("r1", 1, RunState::Stopped(Stop::Alone), Some(7));
    let over = Today {
        spent: 7,
        set_aside: 0,
        starts: 1,
    };
    assert_eq!(used(&mini), over);
    // A cost nobody knows is all that was set aside.
    let reserved = started(mini.starts("r2", 1)).reserved;
    mini.ends("r2", 1, RunState::Stopped(Stop::Restarted), None);
    assert_eq!(used(&mini).spent, 7 + reserved);
}

#[test]
fn a_day_has_only_so_many_starts() {
    let mut mini = Mini::new();
    for n in 0..MAX_STARTS_PER_DAY {
        let run_id = format!("r{n}");
        started(mini.starts(&run_id, 1));
        mini.ends(&run_id, 1, RunState::Done, Some(0));
    }
    let cap = RunState::Refused(RunRefused::CapReached);
    assert_eq!(told(&mini.starts("more", 1)), Some(&cap));
}

#[test]
fn a_runner_has_only_so_many_places() {
    let busy = RunState::Refused(RunRefused::Busy);
    let mut mini = Mini::new();
    let row = started(mini.starts("r1", 1));
    assert_eq!(told(&mini.starts("r2", 1)), Some(&busy), "one each");
    let holds = [running(s(600)).1, running(s(600)).1];

    let mut mini = Mini::new();
    for (n, other) in [PHONE, FIRST].into_iter().enumerate() {
        let row = Row {
            asker: id(other),
            attempt: n as u32 + 1,
            ..row.clone()
        };
        let hold = &holds[n];
        mini.desk.held.push(Held {
            asker: row.asker.clone(),
            run: row.run.clone(),
            attempt: row.attempt,
            stop: Arc::downgrade(&hold.stop_word.0),
        });
        mini.ledger.rows.push(row);
    }
    assert_eq!(told(&mini.starts("r1", 1)), Some(&busy), "two in all");
}

/// my-mini's clock ran a year ahead for a day. Its person clears that; no
/// other asker's rows change.
#[test]
fn old_rows_go_without_an_ask() {
    let mut mini = Mini::new();
    let first = begun(mini.starts("r0", 1));
    mini.ends("r0", 1, RunState::Done, Some(0));
    drop(first);
    mini.air(air_stops("r1", 1));
    let _runs = begun(mini.starts("r2", 1));
    let forget = |mini: &mut Mini, wall| {
        mini.clock.set_wall(NOW + wall);
        mini.with(|ledger, _, here| forget_old(ledger, here.clock))
            .unwrap();
        mini.ledger.rows.len()
    };
    // By the rule of an ask; what still runs stays, however old.
    for (wall, left) in [(DAY_MS, 3), (DAY_MS + 1, 2), (KEEP_MS, 2), (2 * KEEP_MS, 1)] {
        assert_eq!(forget(&mut mini, wall), left, "after {wall} ms");
    }
    assert_eq!(mini.state(AIR, "r2", 1), Some(RunState::Running));
}

#[test]
fn a_word_to_all_stops_every_hold() {
    let mut mini = Mini::new();
    let Started { mut hold, .. } = begun(mini.starts("r1", 1));
    let run = RunId::new("r1").unwrap();
    let told = |mini: &Mini, asker, attempt| mini.desk.told_to_stop(&id(asker), &run, attempt);
    assert!(!told(&mini, AIR, 1), "not yet");
    mini.desk.stop_all();
    assert_eq!(mini.check(&mut hold), Err(Stop::Cancelled));
    let others = (told(&mini, AIR, 2), told(&mini, PHONE, 1));
    assert_eq!((told(&mini, AIR, 1), others), (true, (false, false)));
    mini.ends("r1", 1, RunState::Stopped(Stop::Cancelled), Some(0));
    drop(hold);
    assert!(!told(&mini, AIR, 1), "it runs no more");
}

/// The leases and the word to stop need no household.
#[test]
fn a_hold_ends_in_time_though_the_household_cannot_be_read() {
    type Happens = fn(&mut Mini);
    let cases: [(&str, Happens, Result<(), Stop>); 5] = [
        ("nothing", |_| (), Ok(())),
        (
            "nobody heard",
            |mini| mini.clock.pass(ALONE_AFTER),
            Err(Stop::Alone),
        ),
        (
            "slept",
            |mini| mini.clock.sleep(ALONE_AFTER),
            Err(Stop::Slept),
        ),
        (
            "told to stop",
            |mini| mini.desk.stop_all(),
            Err(Stop::Cancelled),
        ),
        (
            "a grant withdrawn that nobody can read",
            |mini| mini.household = mini_with(&[no_grant()]),
            Ok(()),
        ),
    ];
    for (name, happens, expected) in cases {
        let (mut mini, mut hold) = running(s(1_200));
        happens(&mut mini);
        assert_eq!(hold.check_unread(&mini.clock), expected, "{name}");
        if expected.is_err() {
            assert_eq!(mini.check(&mut hold), expected, "{name}: for good");
        }
    }
    let (mini, hold) = running(s(100));
    let mut end = hold.end();
    assert!(end.still_mine(&mini.clock));
    mini.clock.pass(s(100));
    assert!(!end.still_mine(&mini.clock));
}

#[test]
fn the_runners_person_frees_an_askers_cap() {
    let cap = RunState::Refused(RunRefused::CapReached);
    let busy = RunState::Refused(RunRefused::Busy);
    let year = 365 * DAY_MS;
    let mut mini = Mini::new();
    mini.clock.set_wall(NOW + year);
    started(mini.starts("r1", 1));
    mini.ends("r1", 1, RunState::Done, Some(MAX_RUN_MICRO_USD));
    let phones = Row {
        asker: id(PHONE),
        ..mini.ledger.rows[0].clone()
    };
    mini.ledger.rows.push(phones.clone());
    mini.clock.set_wall(NOW + 2 * DAY_MS);
    assert_eq!(told(&mini.starts("r2", 1)), Some(&cap), "still counts");
    let cleared = |mini: &mut Mini| {
        mini.with(|ledger, desk, here| clear(ledger, desk, here.clock, &id(AIR)))
            .unwrap()
    };
    assert_eq!(cleared(&mut mini), 0);
    let row = mini.ledger.rows[0].clone();
    assert_eq!((row.cleared, row.at_ms), (true, NOW + 2 * DAY_MS));
    assert_eq!(row.ran().spent_micro_usd, MAX_RUN_MICRO_USD, "what it cost");
    assert!(mini.ledger.rows.contains(&phones));

    // What runs is told to stop, and has its place until it has.
    let Started { mut hold, .. } = begun(mini.starts("r3", 1));
    assert_eq!(cleared(&mut mini), 1);
    assert_eq!(mini.check(&mut hold), Err(Stop::Cancelled));
    assert_eq!(told(&mini.starts("r4", 1)), Some(&busy));
    mini.ends("r3", 1, RunState::Stopped(Stop::Cancelled), Some(0));
    assert_eq!(cleared(&mut mini), 0);
    started(mini.starts("r5", 1));
}

/// The application let go of a hold and never said how the attempt ended.
/// Nothing runs there, so its row ends, by the timer or by the next ask, and
/// its place is free. What still has a hold is not touched.
#[test]
fn a_hold_let_go_without_an_end_frees_its_place() {
    let lost = RunState::Stopped(Stop::Restarted);
    for by_timer in [true, false] {
        let (mut mini, hold) = running(s(600));
        let settles = |mini: &mut Mini| mini.with(|ledger, desk, _| settle(ledger, desk).unwrap());
        settles(&mut mini);
        assert_eq!(mini.state(AIR, "r1", 1), Some(RunState::Running));
        drop(hold);
        mini.holds.clear();
        if by_timer {
            settles(&mut mini);
        } else {
            assert_eq!(told(&mini.air(air_reads("r1", 1))), Some(&lost));
        }
        assert_eq!(mini.state(AIR, "r1", 1), Some(lost.clone()));
        assert_eq!(mini.ledger.rows[0].cost(), 1_000_000, "counted whole");
        started(mini.starts("r2", 1));
    }
}

/// The rows are lost while the program and an attempt of it go on: a database
/// made new, or put back from a copy that lacks it or says it is over. My-mini
/// says nothing of that run, so my-air waits; and it takes no other start in
/// its place.
#[test]
fn rows_lost_under_a_live_attempt_never_end_it() {
    let busy = RunState::Refused(RunRefused::Busy);
    type Loses = fn(&mut Vec<Row>);
    let losses: [(&str, Loses); 2] = [
        ("gone", Vec::clear),
        ("over", |rows| rows[0].state = RunState::Done),
    ];
    for (name, loses) in losses {
        let mut mini = phone_too();
        let ask = mini.signed(AIR, "r1", start(1));
        let mut hold = begun(mini.air(ask.clone())).hold;
        loses(&mut mini.ledger.rows);
        let kept = mini.ledger.rows.clone();
        assert_eq!(mini.air(air_reads("r1", 1)), Answer::Silent, "{name}");
        assert_eq!(mini.air(ask), Answer::Silent, "{name}");
        let next = mini.prepares(AIR, "r1", 2, BODY);
        assert_eq!(next, Answer::Silent, "{name}");
        mini.with(|ledger, desk, _| settle(ledger, desk).unwrap());
        assert_eq!(mini.ledger.rows, kept, "{name}: nothing is noted");
        assert_eq!(mini.check(&mut hold), Ok(()), "{name}: it goes on");
        // The limits count it: one place for each asker, two in all.
        assert_eq!(told(&mini.starts("r2", 1)), Some(&busy), "{name}");
        let phones = mini.signed(PHONE, "p1", start(1));
        started(mini.takes(PHONE, &phones, BODY));
        assert_eq!(mini.desk.live().count(), 2, "{name}");

        // A stop reaches it, and still tells nothing.
        assert_eq!(mini.air(air_stops("r1", 1)), Answer::Silent, "{name}");
        assert_eq!(mini.check(&mut hold), Err(Stop::Cancelled), "{name}");
        // Once it is over its place is free, and the word is true.
        mini.ends("r1", 1, RunState::Stopped(Stop::Cancelled), Some(0));
        let answer = mini.air(air_reads("r1", 1));
        assert!(told(&answer).is_some_and(RunState::is_over), "{name}");
        started(mini.starts("r3", 1));
    }
}

/// The places in all, too, count attempts whose rows were lost.
#[test]
fn a_lost_row_frees_no_place() {
    let busy = RunState::Refused(RunRefused::Busy);
    let mut mini = phone_too();
    let others = [running(s(600)).1, running(s(600)).1];
    for (n, hold) in others.iter().enumerate() {
        mini.desk.held.push(Held {
            asker: id(FIRST),
            run: run("f"),
            attempt: n as u32 + 1,
            stop: Arc::downgrade(&hold.stop_word.0),
        });
    }
    assert_eq!(told(&mini.starts("r1", 1)), Some(&busy));
    drop(others);
    started(mini.starts("r2", 1));
}

/// It asks each minute while my-mini is busy with it, for days.
#[test]
fn retries_lock_no_asker_out() {
    let busy = RunState::Refused(RunRefused::Busy);
    let mut mini = Mini::new();
    started(mini.starts("r0", 1));
    for n in 0..2 * MAX_ROWS_PER_ASKER {
        assert_eq!(told(&mini.starts(&format!("b{n}"), 1)), Some(&busy), "{n}");
        assert!(mini.ledger.rows.len() <= MAX_ROWS_PER_ASKER);
        mini.clock.pass(s(1));
    }
    assert_eq!(mini.state(AIR, "r0", 1), Some(RunState::Running));
    mini.ends("r0", 1, RunState::Done, Some(0));
    started(mini.starts("next", 1));
}

#[test]
fn rows_are_bounded_and_go_in_time() {
    let mut mini = Mini::new();
    let row = started(mini.starts("r0", 1));
    mini.ends("r0", 1, RunState::Done, Some(0));
    assert_eq!(
        told(&mini.air(air_stops("r1", 1))).map(RunState::is_over),
        Some(true)
    );
    // One that never started goes after a day, the others after a week.
    for (wall, left) in [(DAY_MS, 2), (DAY_MS + 1, 1), (KEEP_MS, 1), (KEEP_MS + 1, 0)] {
        mini.clock.set_wall(NOW + wall);
        mini.air(air_reads("none", 1));
        assert_eq!(mini.ledger.rows.len(), left, "after {wall} ms");
    }
    // Full of attempts that started: nothing starts, and that stays true.
    for n in 0..MAX_ROWS_PER_ASKER {
        mini.ledger.rows.push(Row {
            run: run(&format!("r{n}")),
            state: RunState::Done,
            at_ms: NOW + KEEP_MS,
            ..row.clone()
        });
    }
    let cap = RunState::Refused(RunRefused::CapReached);
    let ask = mini.signed(AIR, "more", start(1));
    assert_eq!(told(&mini.air(ask.clone())), Some(&cap));
    assert_eq!(mini.ledger.rows.len(), MAX_ROWS_PER_ASKER);
    // Its person cleared them: the oldest of those makes room.
    for (n, row) in mini.ledger.rows.iter_mut().enumerate() {
        row.cleared = true;
        row.at_ms -= if n == 7 { 1 } else { 0 };
    }
    started(mini.starts("room", 1));
    assert_eq!(mini.ledger.rows.len(), MAX_ROWS_PER_ASKER);
    assert_eq!(mini.state(AIR, "r7", 1), None);
    mini.ledger.rows.clear();
    assert_eq!(told(&mini.air(ask)), Some(&RunState::NotKnown));
}

#[test]
fn a_row_that_cannot_be_kept_starts_nothing() {
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    mini.ledger.full = true;
    let taken = mini.with(|ledger, desk, here| take(ledger, desk, here, &id(AIR), &ask, BODY));
    assert_eq!(taken, Err(crate::testkit::Full));
    // Nothing was said, so the same start is good while its token is.
    mini.ledger.full = false;
    started(mini.air(ask));
}

/// The disk is full when a run ends. The end is kept once there is room, by
/// the next ask or the application's timer, and the place is free.
#[test]
fn an_end_that_cannot_be_kept_is_kept_later() {
    for by_timer in [true, false] {
        let mut mini = Mini::new();
        started(mini.starts("r1", 1));
        mini.ledger.full = true;
        let ends = |mini: &mut Mini| {
            mini.with(|ledger, desk, _| {
                let at = (&id(AIR), &run("r1"), 1);
                end(ledger, desk, at, RunState::Done, Some(5), None)
            })
        };
        assert!(ends(&mut mini).is_err());
        let settles = |mini: &mut Mini| mini.with(|ledger, desk, _| settle(ledger, desk));
        assert!(settles(&mut mini).is_err());
        assert_eq!(mini.state(AIR, "r1", 1), Some(RunState::Running));
        mini.ledger.full = false;
        if by_timer {
            settles(&mut mini).unwrap();
        } else {
            assert_eq!(told(&mini.air(air_reads("r1", 1))), Some(&RunState::Done));
        }
        assert_eq!(mini.state(AIR, "r1", 1), Some(RunState::Done));
        assert_eq!(mini.ledger.rows[0].cost(), 5);
        started(mini.starts("r2", 1));
    }
}

/// The commit of an end fails, whether nothing of it is on disk or all of it,
/// and so do a settling and an ask after it. The application lets go of the
/// hold all the same. The end that is told is the true one, with its true
/// cost, never a restart that costs all that was set aside.
#[test]
fn a_failed_commit_loses_no_end() {
    type Breaks = fn(&mut MemoryLedger, bool);
    let breaks: [(&str, Breaks); 2] = [
        ("nothing written", |ledger, on| ledger.full = on),
        ("written, but not said so", |ledger, on| ledger.unsure = on),
    ];
    for (name, breaks) in breaks {
        for by_timer in [true, false] {
            let (mut mini, hold) = running(s(600));
            // Another run's stop, which has a row of its own to keep.
            let stop = air_stops("other", 1);
            breaks(&mut mini.ledger, true);
            let ended = mini.with(|ledger, desk, _| {
                let at = (&id(AIR), &run("r1"), 1);
                end(ledger, desk, at, RunState::Done, Some(7), None)
            });
            assert!(ended.is_err(), "{name}");
            drop(hold);
            mini.holds.clear();
            mini.with(|ledger, desk, _| settle(ledger, desk)).ok();
            mini.with(|ledger, desk, here| take(ledger, desk, here, &id(AIR), &stop, b""))
                .unwrap_err();
            breaks(&mut mini.ledger, false);
            if by_timer {
                mini.with(|ledger, desk, _| settle(ledger, desk)).unwrap();
            } else {
                assert_eq!(told(&mini.air(air_reads("r1", 1))), Some(&RunState::Done));
            }
            let row = mini.ledger.rows.iter().find(|row| row.run == run("r1"));
            let row = row.unwrap();
            assert_eq!((&row.state, row.cost()), (&RunState::Done, 7), "{name}");
            assert!(mini.desk.unsaved.is_empty(), "{name}");
        }
    }
}

/// A start whose commit failed never runs, also when its row is there after
/// all.
#[test]
fn a_start_that_may_be_on_disk_runs_nothing() {
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    mini.ledger.unsure = true;
    let taken = mini.with(|ledger, desk, here| take(ledger, desk, here, &id(AIR), &ask, BODY));
    assert_eq!(taken, Err(crate::testkit::Full));
    assert_eq!(mini.desk.live().count(), 0);
    mini.ledger.unsure = false;
    let lost = RunState::Stopped(Stop::Restarted);
    assert_eq!(told(&mini.air(ask)), Some(&lost));
}

/// Each call commits once at most, and not at all when nothing changed.
#[test]
fn a_call_is_one_commit() {
    #[derive(Default)]
    struct Counting {
        rows: MemoryLedger,
        commits: Vec<usize>,
    }
    impl Ledger for Counting {
        type Error = crate::testkit::Full;
        fn rows(&self) -> Result<Vec<Row>, Self::Error> {
            self.rows.rows()
        }
        fn commit(&mut self, changes: &[crate::remote::Change]) -> Result<(), Self::Error> {
            self.commits.push(changes.len());
            self.rows.commit(changes)
        }
    }
    let mut mini = Mini::new();
    let row = started(mini.starts("r1", 1));
    let old = Row {
        run: run("old"),
        state: RunState::Done,
        at_ms: 0,
        ..row.clone()
    };
    let lost = Row {
        run: run("lost"),
        ..row
    };
    let mut ledger = Counting::default();
    ledger.rows.rows = vec![old, lost];
    // The lost one ends, the old one goes, and the stop is noted.
    let stop = air_stops("r9", 1);
    mini.with(|_, desk, here| take(&mut ledger, desk, here, &id(AIR), &stop, b""))
        .unwrap();
    assert_eq!(ledger.commits, [3]);
    mini.with(|_, desk, _| settle(&mut ledger, desk)).unwrap();
    assert_eq!(ledger.commits, [3], "nothing changed");
    mini.with(|_, desk, here| clear(&mut ledger, desk, here.clock, &id(AIR)))
        .unwrap();
    assert_eq!(ledger.commits, [3, 2]);
}

#[test]
fn a_restart_ends_what_ran_and_a_replay_starts_nothing() {
    let mut mini = Mini::new();
    let ask = mini.signed(AIR, "r1", start(1));
    started(mini.air(ask.clone()));
    // The program ends and starts again over the same disk.
    let mut after = Mini::over(mini.ledger.clone());
    restarted(&mut after.ledger).unwrap();
    let stopped = RunState::Stopped(Stop::Restarted);
    assert_eq!(after.state(AIR, "r1", 1), Some(stopped.clone()));
    assert_eq!(after.ledger.rows[0].cost(), 1_000_000, "counted whole");
    assert_eq!(told(&after.air(ask)), Some(&stopped));
    // Its end is noted once.
    after.ends("r1", 1, RunState::Done, Some(0));
    assert_eq!(after.state(AIR, "r1", 1), Some(stopped));
}

/// What my-mini says of `attempt` of r1, signed by `by`.
fn says(by: &str, to: &str, run_id: &str, attempt: u32, seq: u64, state: RunState) -> Record {
    let key = Key::Ran {
        runner: id(by),
        asker: id(to),
        run: run(run_id),
    };
    let ran = Ran {
        attempt,
        seq,
        state,
        spent_micro_usd: 0,
        result_sha256: None,
        result_gone: false,
        heard: false,
    };
    let value: Value = serde_json::to_value(ran).unwrap();
    Kit::new(FIRST).signed(key, value, at(NOW, 0, by))
}

/// my-mini's word that `attempt` of r1 may start, with `times`.
fn ready(attempt: u32, times: Times) -> Record {
    let ran = says(MINI, AIR, "r1", attempt, 1, RunState::Running);
    let ready = Ready {
        v: PROTOCOL,
        attempt,
        token: "token".into(),
        times,
    };
    let value = serde_json::to_value(ready).unwrap();
    Kit::new(FIRST).signed(ran.key, value, at(NOW, 0, MINI))
}

fn hears(attempt: u32, record: &Record) -> Option<Heard> {
    let at = (&id(MINI), &run("r1"), attempt);
    heard(&mini_with(&[]), &id(AIR), at, record)
}

fn asked_with(clock: &Hand, attempt: u32, times: Times) -> (Asked, Record) {
    let Some(Heard::Ready(prepared)) = hears(attempt, &ready(attempt, times)) else {
        panic!("not ready");
    };
    let start = prepared.start(work(), "chat".into(), body_hash(BODY), start(1).limits);
    let start = asks(AIR, MINI, "r1", &Ask::Start(start), NOW);
    let asked = Asked::signed(clock, &prepared, start.clone()).unwrap();
    (asked, start)
}

fn asked(clock: &Hand, attempt: u32) -> Asked {
    asked_with(clock, attempt, TERMS.times()).0
}

#[test]
fn silence_alone_never_allows_a_second_attempt() {
    let clock = Hand::at(NOW);
    let (asked, start) = asked_with(&clock, 1, TERMS.times());
    // The time its token is good for, its ten minutes, and one step.
    let longest = s(2 * 60 + 600 + 60);
    assert_eq!(asked.may_start_again(&clock), Err(longest));
    clock.pass(ALONE_AFTER + LONGEST_STEP);
    assert!(
        asked.may_start_again(&clock).is_err(),
        "silent as long as a runner waits"
    );
    clock.pass(longest - ALONE_AFTER - LONGEST_STEP - s(1));
    assert_eq!(asked.may_start_again(&clock), Err(s(1)));
    // Asleep, no time counts, though the wall clock moves.
    clock.sleep(s(3_600));
    assert_eq!(asked.may_start_again(&clock), Err(s(1)));
    // The asker's program starts again: it counts anew, and sends nothing.
    let asked = Asked::restored(&clock, &start).unwrap();
    assert_eq!((asked.runner(), asked.attempt()), (&id(MINI), 1));
    assert_eq!(asked.start(&clock), None);
    assert_eq!(asked.may_start_again(&clock), Err(longest));
    clock.pass(longest);
    assert_eq!(asked.may_start_again(&clock), Ok(()));
}

/// my-mini runs another build, whose times differ: my-air waits by what
/// my-mini signed, not by its own.
#[test]
fn the_asker_waits_by_the_runners_times() {
    let theirs = Times {
        fresh_ms: 5_000,
        run_end_ms: 3_600_000,
        longest_step_ms: 90_000,
    };
    let shorter = Times {
        run_end_ms: 60_000,
        ..theirs
    };
    for (times, longest) in [(theirs, s(5 + 600 + 90)), (shorter, s(5 + 60 + 90))] {
        let clock = Hand::at(NOW);
        let (asked, _) = asked_with(&clock, 1, times);
        assert_eq!(asked.may_start_again(&clock), Err(longest));
    }
}

/// No computer keeps my-air waiting for longer than any build ever would.
#[test]
fn times_past_all_bounds_are_not_accepted() {
    let most = Times {
        fresh_ms: ms(MAX_FRESH_FOR),
        run_end_ms: ms(MAX_RUN_END),
        longest_step_ms: ms(MAX_LONGEST_STEP),
    };
    let mut fresh = most;
    fresh.fresh_ms += 1;
    let mut end = most;
    end.run_end_ms += 1;
    let mut step = most;
    step.longest_step_ms += 1;
    let endless = Times {
        fresh_ms: u64::MAX,
        run_end_ms: u64::MAX,
        longest_step_ms: u64::MAX,
    };
    let cases = [
        (TERMS.times(), true),
        (most, true),
        (fresh, false),
        (end, false),
        (step, false),
        (endless, false),
    ];
    for (times, accepted) in cases {
        let heard = hears(1, &ready(1, times));
        assert_eq!(heard.is_some(), accepted, "{times:?}");
    }
}

#[test]
fn a_start_is_never_sent_late() {
    let clock = Hand::at(NOW);
    let (mut asked, start) = asked_with(&clock, 1, TERMS.times());
    assert_eq!(asked.start(&clock), Some(&start));
    clock.pass(FRESH_FOR - s(1));
    assert_eq!(asked.start(&clock), Some(&start), "again, as it was signed");
    clock.pass(s(1));
    assert_eq!(asked.start(&clock), None);
    // Heard, it need not come again.
    let clock = Hand::at(NOW);
    let mut heard = asked_with(&clock, 1, TERMS.times()).0;
    let runs = says(MINI, AIR, "r1", 1, 1, RunState::Running);
    for asked in [&mut asked, &mut heard] {
        asked
            .take(&clock, &mini_with(&[]), &id(AIR), &runs)
            .unwrap();
        assert_eq!(asked.start(&clock), None);
    }
}

/// A start is signed only on the runner's own word for this very attempt.
#[test]
fn only_the_runners_word_prepares_a_start() {
    let good = ready(1, TERMS.times());
    let kit = Kit::new(FIRST);
    let changed = |change: fn(&mut Record)| {
        let mut record = good.clone();
        change(&mut record);
        record
    };
    let signed = |change: fn(&mut Record)| {
        let record = changed(change);
        kit.signed(record.key, record.value, record.at)
    };
    let cases = [
        ("its word", good.clone(), true),
        ("not signed", changed(|r| r.sig = None), false),
        (
            "changed on the way",
            changed(|r| r.value["token"] = json!("other")),
            false,
        ),
        (
            "another attempt",
            signed(|r| r.value["attempt"] = json!(2)),
            false,
        ),
        (
            "another protocol",
            signed(|r| r.value["v"] = json!(2)),
            false,
        ),
        (
            "the first computer's word",
            signed(|r| r.at.by = id(FIRST)),
            false,
        ),
        (
            "another run",
            says(MINI, AIR, "r2", 1, 1, RunState::Running),
            false,
        ),
    ];
    for (name, record, ready) in cases {
        let heard = hears(1, &record);
        assert_eq!(matches!(heard, Some(Heard::Ready(_))), ready, "{name}");
        assert_eq!(heard.is_some(), ready, "{name}");
    }
    let busy = RunState::Refused(RunRefused::Busy);
    let told = hears(1, &says(MINI, AIR, "r1", 1, 1, busy.clone()));
    assert!(matches!(told, Some(Heard::Told(ran)) if ran.state == busy));
    // Only the start made from that word is followed by it.
    let Some(Heard::Ready(prepared)) = hears(1, &good) else {
        panic!("not ready");
    };
    let clock = Hand::at(NOW);
    for record in [air_starts("r1", 1), air_stops("r1", 1), good] {
        assert!(Asked::signed(&clock, &prepared, record).is_none());
    }
}

#[test]
fn only_the_runners_signed_end_of_this_attempt_allows_the_next_at_once() {
    let done = || RunState::Stopped(Stop::Alone);
    let household = mini_with(&[]);
    let mini_gone = mini_with(&[removed(MINI)]);
    let mut altered = says(MINI, AIR, "r1", 2, 2, RunState::Running);
    altered.value["state"] = json!("done");
    let mut unsigned = says(MINI, AIR, "r1", 2, 2, done());
    unsigned.sig = None;
    let kit = Kit::new(FIRST);
    let by_first = says(MINI, AIR, "r1", 2, 2, done());
    let by_first = kit.signed(by_first.key, by_first.value, at(NOW, 0, FIRST));
    let cases = [
        (
            "its end",
            &household,
            says(MINI, AIR, "r1", 2, 2, done()),
            true,
        ),
        (
            "a refusal",
            &household,
            says(MINI, AIR, "r1", 2, 1, RunState::Refused(RunRefused::Busy)),
            true,
        ),
        (
            "it runs",
            &household,
            says(MINI, AIR, "r1", 2, 1, RunState::Running),
            false,
        ),
        (
            "the end of an earlier attempt",
            &household,
            says(MINI, AIR, "r1", 1, 2, done()),
            false,
        ),
        (
            "the end of another run",
            &household,
            says(MINI, AIR, "r2", 2, 2, done()),
            false,
        ),
        (
            "told to another device",
            &household,
            says(MINI, PHONE, "r1", 2, 2, done()),
            false,
        ),
        (
            "another computer's word",
            &household,
            says(PHONE, AIR, "r1", 2, 2, done()),
            false,
        ),
        ("the first computer's word", &household, by_first, false),
        ("changed on the way", &household, altered, false),
        ("not signed", &household, unsigned, false),
        (
            "the runner removed",
            &mini_gone,
            says(MINI, AIR, "r1", 2, 2, done()),
            false,
        ),
    ];
    for (name, household, record, allows) in cases {
        let clock = Hand::at(NOW);
        let mut asked = asked(&clock, 2);
        asked.take(&clock, household, &id(AIR), &record);
        assert_eq!(asked.may_start_again(&clock).is_ok(), allows, "{name}");
        assert_eq!(asked.is_over(), allows, "{name}");
    }
    // Over, it stays over; and an older word does not come back.
    let clock = Hand::at(NOW);
    let mut asked = asked(&clock, 1);
    let mut hears = |seq, state| {
        let record = says(MINI, AIR, "r1", 1, seq, state);
        asked.take(&clock, &household, &id(AIR), &record).is_some()
    };
    assert!(hears(2, RunState::Running));
    assert!(!hears(1, done()), "older");
    assert!(hears(3, done()));
    assert!(!hears(4, RunState::Running));
    assert_eq!(asked.state(), Some(&done()));
}

#[test]
fn a_result_must_match_the_signed_hash() {
    let household = mini_with(&[]);
    let long = vec![b'a'; MAX_RESULT_BYTES + 1];
    let most = &long[1..];
    let ran = |found: &[u8]| Ran {
        attempt: 1,
        seq: 2,
        state: RunState::Done,
        spent_micro_usd: 5,
        result_sha256: Some(body_hash(found)),
        result_gone: false,
        heard: false,
    };
    let word = |by: &str, ran: &Ran| {
        let key = says(MINI, AIR, "r1", 1, 2, RunState::Done).key;
        let value = serde_json::to_value(ran).unwrap();
        Kit::new(FIRST).signed_as(by, key, value, at(NOW, 0, MINI))
    };
    let gone = Ran {
        result_gone: true,
        ..ran(FOUND)
    };
    let not_known = Ran {
        state: RunState::NotKnown,
        result_sha256: None,
        ..ran(FOUND)
    };
    let failed = Ran {
        state: RunState::Failed("model".into()),
        ..ran(FOUND)
    };
    let other_attempt = Ran {
        attempt: 2,
        ..ran(FOUND)
    };
    let text = std::str::from_utf8(FOUND).unwrap();
    let good = Some(ResultWord::Text(text));
    let bad = Some(ResultWord::Bad);
    type Case<'a> = (
        &'a str,
        &'a [u8],
        (&'a str, Ran),
        Option<&'a [u8]>,
        Option<ResultWord<'a>>,
    );
    let cases: [Case<'_>; 13] = [
        ("its text", FOUND, (MINI, ran(FOUND)), Some(FOUND), good),
        ("another text", FOUND, (MINI, ran(FOUND)), Some(b"no"), bad),
        ("no text", FOUND, (MINI, ran(FOUND)), None, bad),
        ("another hash", FOUND, (MINI, ran(b"no")), Some(b"no"), bad),
        ("another end", FOUND, (MINI, failed), Some(FOUND), bad),
        (
            "no letters",
            &[0xff],
            (MINI, ran(&[0xff])),
            Some(&[0xff]),
            bad,
        ),
        (
            "the longest",
            most,
            (MINI, ran(most)),
            Some(most),
            Some(ResultWord::Text(std::str::from_utf8(most).unwrap())),
        ),
        ("too long", &long, (MINI, ran(&long)), Some(&long), bad),
        (
            "gone there",
            FOUND,
            (MINI, gone.clone()),
            None,
            Some(ResultWord::Gone),
        ),
        (
            "not known there",
            FOUND,
            (MINI, not_known),
            None,
            Some(ResultWord::Gone),
        ),
        (
            "not its word",
            FOUND,
            (FIRST, ran(FOUND)),
            Some(FOUND),
            None,
        ),
        ("gone, not its word", FOUND, (FIRST, gone), None, None),
        (
            "of another attempt",
            FOUND,
            (MINI, other_attempt),
            Some(FOUND),
            None,
        ),
    ];
    for (name, said, (by, says), text, expected) in cases {
        let at = (&id(MINI), &run("r1"), 1);
        let word = word(by, &says);
        let read = result_word(&household, &id(AIR), at, &ran(said), &word, text);
        assert_eq!(read, expected, "{name}");
    }
    assert!(!format!("{good:?}").contains(text));
}

#[test]
fn the_times_are_the_owners() {
    assert_eq!(TERMS, Terms::default());
    assert_eq!(ALONE_AFTER, s(180));
    let times = Times {
        fresh_ms: 120_000,
        run_end_ms: 1_800_000,
        longest_step_ms: 60_000,
    };
    assert_eq!(TERMS.times(), times);
    assert!(ALONE_AFTER < RUN_END);
}

#[test]
fn a_record_of_the_group_is_no_message() {
    for key in [
        Key::Device(id(AIR), DeviceField::Name),
        Key::Usual,
        Key::Other("asks/x".into()),
        Key::Other(format!("later/{}", id(AIR))),
    ] {
        assert!(!key.is_message(), "{key}");
    }
}

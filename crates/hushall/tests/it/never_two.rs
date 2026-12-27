//! Two computers run others' work, and everything goes wrong for them: lids
//! close, wall clocks are set, also in the moment of waking, programs start
//! again, disks fill, calls are lost, the newest start comes late, grants come
//! and go, people stop runs, and whoever caught a signed ask or answer sends
//! it again, to anyone, at any time. Whatever happens, an attempt acts on one
//! computer, in one go, two attempts of one run never act at once, and a
//! computer that hears nobody stops in time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::Duration;

use hushall::remote::{
    body_hash, clear, end, heard, restarted, settle, take, Answer, Asked, Desk, Heard, Here, Hold,
    Terms, MIN_RUN_MICRO_USD,
};
use hushall::run::{Ask, Limits, RunId, RunState, PROTOCOL};
use hushall::sim::{Rng, SimClock};
use hushall::testkit::{self, signer, Kit, MemoryLedger, Settings, LABEL};
use hushall::{Clock, DeviceId, Household, Key, Record, Signer, Stamp, Thing};
use serde::Serialize;
use serde_json::json;

const START_MS: u64 = 1_766_400_000_000;
const FRESH: u64 = 30;
const END: u64 = 90;
const STEP: u64 = 5;
const ALONE: u64 = 60;
const TERMS: Terms = Terms {
    alone_after: Duration::from_secs(ALONE),
    run_end: Duration::from_secs(120),
    fresh_for: Duration::from_secs(FRESH),
    longest_step: Duration::from_secs(STEP),
};
const BODY: &[u8] = b"Compare these three vendors";
const PHONE: &str = "iphone";
const NAMES: [&str; 2] = ["studio", "air"];
const SECS: u64 = 900;
const SEEDS: u64 = 400;

fn s(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// The three devices' signers, made once: a key takes its time to make.
static SIGNERS: LazyLock<BTreeMap<&str, Signer>> = LazyLock::new(|| {
    ["studio", "air", PHONE]
        .map(|name| (name, signer(name)))
        .into()
});

fn id(name: &str) -> DeviceId {
    SIGNERS[name].id().clone()
}

fn at(wall_ms: u64, n: u32, by: &str) -> Stamp {
    let by = id(by);
    Stamp { wall_ms, n, by }
}

fn work() -> Thing {
    Thing::new("room.agent", "work").unwrap()
}

/// The time by a clock that is right.
fn right(now: u64) -> u64 {
    START_MS + 1_200_000 + now * 1_000
}

/// What a computer has heard of the household.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copy {
    /// All of it: the iPhone may ask, and chose both computers.
    Whole,
    /// Its person takes the iPhone's grant back.
    NoGrant,
    /// Not yet that the iPhone was admitted.
    Before,
}

struct Copies([Household; 3]);

impl Copies {
    fn new() -> Self {
        let kit = Kit::new("studio");
        // The kit signs as the devices it made the ids of.
        for name in ["studio", "air", PHONE] {
            assert_eq!(testkit::id(name), id(name));
        }
        let before = vec![
            kit.founding(1_000),
            kit.admit("air", "mac", at(1_001, 0, "studio")),
        ];
        let grant = |by: &str, given: bool| {
            let key = Key::Grant {
                by: id(by),
                to: id(PHONE),
            };
            kit.signed(key, json!(given), at(1_003 + u64::from(!given), 0, by))
        };
        let own = |key: Key, value| kit.signed(key.own(&id(PHONE)), value, at(1_004, 0, PHONE));
        let order = json!({ "order": [id("air")] });
        let mut whole = before.clone();
        whole.extend([
            kit.admit(PHONE, "iphone", at(1_002, 0, "studio")),
            grant("studio", true),
            grant("air", true),
            own(Key::Runner(work()), json!(id("studio"))),
            own(Key::Fallback(work()), order),
        ]);
        let mut without = whole.clone();
        without.extend(NAMES.map(|by| grant(by, false)));
        Self([whole, without, before].map(|records| kit.with("studio", records)))
    }

    fn get(&self, copy: Copy) -> &Household {
        &self.0[match copy {
            Copy::Whole => 0,
            Copy::NoGrant => 1,
            Copy::Before => 2,
        }]
    }
}

/// Something that goes wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    Lid,
    ClockSet,
    SetOnWaking,
    ProgramStarts,
    DiskFull,
    Cut,
    CopyChanges,
    Cleared,
    AskAgain,
    AnswerAgain,
    StartHeldBack,
    Stopped,
    AskerRestarts,
    AskerSleeps,
}

const EVENTS: [Event; 14] = [
    Event::Lid,
    Event::ClockSet,
    Event::SetOnWaking,
    Event::ProgramStarts,
    Event::DiskFull,
    Event::Cut,
    Event::CopyChanges,
    Event::Cleared,
    Event::AskAgain,
    Event::AnswerAgain,
    Event::StartHeldBack,
    Event::Stopped,
    Event::AskerRestarts,
    Event::AskerSleeps,
];

/// What goes wrong in one world: only some of it, so that attempts also last
/// to their end.
struct Weather {
    rng: Rng,
    kinds: BTreeSet<Event>,
    met: BTreeSet<Event>,
}

impl Weather {
    /// Whether `event` happens now, `per_mille` times in a thousand where it
    /// happens at all.
    fn strikes(&mut self, event: Event, per_mille: u32) -> bool {
        let strikes = self.kinds.contains(&event) && self.rng.chance(per_mille);
        if strikes {
            self.met.insert(event);
        }
        strikes
    }
}

/// One start taken by one computer: which computer, the number of the start
/// there, and the attempt.
type Taken = (usize, u32, u32);

/// An attempt as its computer's application keeps it.
struct Running {
    taken: Taken,
    hold: Hold,
    /// When it last heard another device, by a clock that is right.
    heard: u64,
    /// The step under way lasts until then.
    step: Option<u64>,
    /// Why it must stop, once the hold said so.
    over: Option<RunState>,
}

struct Computer {
    name: &'static str,
    clock: SimClock,
    /// How far others' clocks moved its corrected one from its own.
    moved_ms: i64,
    copy: Copy,
    ledger: MemoryLedger,
    desk: Desk,
    running: Option<Running>,
    starts: u32,
    /// It took in a stop of every attempt up to this one.
    stopped: u32,
    slept_at: u64,
    asleep_until: u64,
    full_until: u64,
    cut_until: u64,
}

struct World<'a> {
    copies: &'a Copies,
    run: RunId,
    computers: Vec<Computer>,
    /// Each second in which a step went on, and whose.
    acts: Vec<(u64, Taken)>,
    weather: Weather,
}

impl<'a> World<'a> {
    fn new(seed: u64, copies: &'a Copies) -> Self {
        let mut rng = Rng::new(seed);
        let kinds = EVENTS.into_iter().filter(|_| rng.chance(400)).collect();
        let computers = NAMES
            .into_iter()
            .map(|name| Computer {
                name,
                // Up to twenty minutes off.
                clock: SimClock::at(START_MS + rng.below(2_400_000)),
                moved_ms: 0,
                copy: Copy::Whole,
                ledger: MemoryLedger::default(),
                desk: Desk::default(),
                running: None,
                starts: 0,
                stopped: 0,
                slept_at: 0,
                asleep_until: 0,
                full_until: 0,
                cut_until: 0,
            })
            .collect();
        Self {
            copies,
            run: RunId::new("r1").unwrap(),
            computers,
            acts: Vec::new(),
            weather: Weather {
                rng,
                kinds,
                met: BTreeSet::new(),
            },
        }
    }

    fn says(&self, by: &str, key: Key, value: &impl Serialize, wall_ms: u64) -> Record {
        let value = serde_json::to_value(value).unwrap();
        let trust = self.copies.get(Copy::Whole).trust();
        let root = trust.root.as_ref().unwrap();
        SIGNERS[by].sign(LABEL, root.id(), key, value, at(wall_ms, 0, by))
    }

    fn asks(&self, to: usize, ask: &Ask, now: u64) -> Record {
        let key = Key::Ask {
            asker: id(PHONE),
            runner: id(NAMES[to]),
            run: self.run.clone(),
        };
        self.says(PHONE, key, ask, right(now))
    }

    fn reachable(&self, n: usize, now: u64) -> bool {
        let computer = &self.computers[n];
        now >= computer.asleep_until && now >= computer.cut_until
    }

    /// The iPhone's signed `ask` reaches computer `n`, whoever sent it: its
    /// signed answer, unless it sleeps, is cut off, or says nothing.
    fn send(&mut self, n: usize, ask: &Record, now: u64) -> Option<Record> {
        if !self.reachable(n, now) {
            return None;
        }
        let settings = Settings {
            day_limit: u64::MAX,
            ..Settings::default()
        };
        let computer = &mut self.computers[n];
        let me = id(computer.name);
        let here = Here {
            household: self.copies.get(computer.copy),
            me: &me,
            clock: &computer.clock,
            now_ms: computer
                .clock
                .wall_ms()
                .saturating_add_signed(computer.moved_ms),
            terms: &TERMS,
            host: &settings,
        };
        let mine = matches!(&ask.key, Key::Ask { runner, .. } if *runner == me);
        let (ledger, desk) = (&mut computer.ledger, &mut computer.desk);
        let contact = desk.contact(&here, ask);
        if let (Some(contact), Some(running)) = (contact, &mut computer.running) {
            let hold = &mut running.hold;
            hold.heard(&computer.clock, here.household, &contact);
            running.heard = now;
        }
        let answer = take(ledger, desk, &here, &id(PHONE), ask, BODY);
        // A stop counts, whatever the disk does.
        if let Ok(Ask::Stop { attempt }) = serde_json::from_value(ask.value.clone()) {
            if mine && computer.copy != Copy::Before {
                computer.stopped = computer.stopped.max(attempt);
            }
        }
        let answer = answer.ok()?;
        assert!(
            mine || answer == Answer::Silent,
            "{} answers an ask to another: {answer:?}",
            computer.name
        );
        let value = match answer {
            Answer::Ready(ready) => serde_json::to_value(ready),
            Answer::Tell(row) | Answer::Stop(row) | Answer::Give(row) | Answer::Heard(row) => {
                serde_json::to_value(row.ran())
            }
            Answer::Silent => return None,
            Answer::Start(started) => {
                assert!(computer.running.is_none(), "it runs two itself");
                computer.starts += 1;
                computer.running = Some(Running {
                    taken: (n, computer.starts, started.row.attempt),
                    hold: started.hold,
                    heard: now,
                    step: None,
                    over: None,
                });
                serde_json::to_value(started.row.ran())
            }
        };
        let key = Key::Ran {
            runner: me,
            asker: id(PHONE),
            run: self.run.clone(),
        };
        Some(self.says(NAMES[n], key, &value.unwrap(), START_MS))
    }

    /// Computer `n` hears the other one, when both can.
    fn hears_the_other(&mut self, n: usize, now: u64) {
        let other = 1 - n;
        let hears = self.reachable(n, now) && self.reachable(other, now);
        if !hears || self.computers[n].running.is_none() || !self.weather.rng.chance(100) {
            return;
        }
        let key = Key::Near {
            from: id(NAMES[other]),
            to: id(NAMES[n]),
        };
        let word = self.says(NAMES[other], key, &true, right(now));
        let computer = &mut self.computers[n];
        let household = self.copies.get(computer.copy);
        let here = Here {
            household,
            me: &id(computer.name),
            clock: &computer.clock,
            now_ms: computer
                .clock
                .wall_ms()
                .saturating_add_signed(computer.moved_ms),
            terms: &TERMS,
            host: &Settings::default(),
        };
        let contact = computer.desk.contact(&here, &word);
        if let (Some(contact), Some(running)) = (contact, &mut computer.running) {
            let hold = &mut running.hold;
            hold.heard(&computer.clock, household, &contact);
            running.heard = now;
        }
    }

    /// A second passes for computer `n`, with whatever happens in it.
    fn passes(&mut self, n: usize, now: u64) {
        let weather = &mut self.weather;
        let computer = &mut self.computers[n];
        if now < computer.asleep_until {
            computer.clock.sleep(s(1));
            return;
        }
        computer.clock.pass(s(1));
        // It just woke. Before anybody looks, its clock is set back by about as
        // much as it slept.
        let woke = now > 0 && now == computer.asleep_until;
        if woke && weather.strikes(Event::SetOnWaking, 700) {
            let slept = (now - computer.slept_at) * 1_000;
            // The wall clock then says that it slept for a minute at most, or
            // that it went back.
            let back = if weather.rng.chance(700) {
                slept.saturating_sub(weather.rng.below(60_000))
            } else {
                slept + weather.rng.below(150_000)
            };
            let wall_ms = computer.clock.wall_ms().saturating_sub(back);
            computer.clock.set_wall(wall_ms);
        }
        if weather.strikes(Event::ClockSet, 8) {
            // By up to an hour, back or forward.
            let wall_ms = computer.clock.wall_ms() + weather.rng.below(7_200_000) - 3_600_000;
            computer.clock.set_wall(wall_ms);
        }
        // The others' clocks tell it the time, sooner or later.
        if weather.rng.chance(200) {
            let wall_ms = i64::try_from(computer.clock.wall_ms()).unwrap();
            computer.moved_ms = i64::try_from(right(now)).unwrap() - wall_ms;
        }
        if weather.strikes(Event::CopyChanges, 12) {
            let copies = [Copy::Whole, Copy::NoGrant, Copy::Before];
            computer.copy = copies[usize::try_from(weather.rng.below(3)).unwrap()];
        } else if computer.copy != Copy::Whole && weather.rng.chance(50) {
            computer.copy = Copy::Whole;
        }
        computer.desk.tick(&computer.clock);
        computer.ledger.full = now < computer.full_until;
        settle(&mut computer.ledger, &mut computer.desk).ok();
        self.works(n, now);

        let weather = &mut self.weather;
        let computer = &mut self.computers[n];
        if weather.strikes(Event::Cleared, 6) {
            let (ledger, desk) = (&mut computer.ledger, &mut computer.desk);
            if clear(ledger, desk, &computer.clock, &id(PHONE)).is_ok() {
                if let Some(running) = &computer.running {
                    computer.stopped = computer.stopped.max(running.taken.2);
                }
            }
        }
        if weather.strikes(Event::ProgramStarts, 6) {
            computer.running = None;
            computer.desk = Desk::default();
            computer.moved_ms = 0;
            computer.ledger.full = false;
            restarted(&mut computer.ledger).unwrap();
            let mut rows = computer.ledger.rows.iter();
            assert!(rows.all(|row| row.state.is_over()), "nothing runs now");
        }
        if weather.strikes(Event::DiskFull, 20) {
            computer.full_until = now + weather.rng.below(60);
        }
        if weather.strikes(Event::Cut, 6) {
            computer.cut_until = now + weather.rng.below(300);
        }
        // At the end of the second: after a start was taken in it, too, and
        // before its first step. The application cancels the step under way.
        if weather.strikes(Event::Lid, 12) {
            computer.slept_at = now;
            computer.asleep_until = now + 1 + weather.rng.below(400);
            if let Some(running) = &mut computer.running {
                running.step = None;
            }
        }
    }

    /// What the application of computer `n` does in a second: it looks at the
    /// hold, and works on. A step under way when the hold ends goes on for
    /// [`STEP`] seconds at most.
    fn works(&mut self, n: usize, now: u64) {
        let computer = &mut self.computers[n];
        let household = self.copies.get(computer.copy);
        let Some(running) = &mut computer.running else {
            return;
        };
        let attempt = running.taken.2;
        running.step = running.step.filter(|until| now < *until);
        if running.over.is_none() {
            match running.hold.check(&computer.clock, household) {
                Ok(()) if running.step.is_none() && self.weather.rng.chance(500) => {
                    assert!(
                        attempt > computer.stopped,
                        "attempt {attempt} takes a step after its stop"
                    );
                    assert_eq!(computer.copy, Copy::Whole, "a step with no grant");
                    running.step = Some(now + 1 + self.weather.rng.below(15));
                }
                Ok(()) => {}
                Err(why) => {
                    running.over = Some(RunState::Stopped(why));
                    running.step = running.step.map(|until| until.min(now + STEP));
                }
            }
        }
        if running.step.is_some_and(|until| now < until) {
            assert!(
                now < running.heard + ALONE + STEP,
                "attempt {attempt} acts at {now}, alone since {}",
                running.heard
            );
            self.acts.push((now, running.taken));
        } else if let Some(over) = running.over.take() {
            let at = (&id(PHONE), &self.run, attempt);
            let (ledger, desk) = (&mut computer.ledger, &mut computer.desk);
            end(ledger, desk, at, over, Some(0), None).ok();
            computer.running = None;
        }
    }
}

/// The iPhone, which asks.
struct Asker {
    clock: SimClock,
    asleep_until: u64,
    /// The newest attempt: the computer, its signed start, and how it follows
    /// it.
    asked: Option<(usize, Record, Asked)>,
    signed: Duration,
    /// The last attempt it asked for, begun or not.
    number: u32,
    /// The newest start comes late: only then, and to this computer.
    held: Option<u64>,
    /// Everything it ever sent, but a start still held back, and was told.
    asks: Vec<Record>,
    told: Vec<Record>,
}

impl Asker {
    fn lost(world: &mut World<'_>) -> bool {
        world.weather.rng.chance(200)
    }

    /// Its `ask` goes to computer `n`, and the answer comes back, or not.
    fn calls(&mut self, world: &mut World<'_>, n: usize, ask: &Record, now: u64) -> Option<Record> {
        if Self::lost(world) {
            return None;
        }
        let word = world.send(n, ask, now)?;
        self.told.push(word.clone());
        (!Self::lost(world)).then_some(word)
    }

    fn passes(&mut self, world: &mut World<'_>, now: u64) {
        // Its newest start arrives at last, awake or asleep.
        if self.held.is_some_and(|at| now >= at) {
            self.held = None;
            let (n, start, _) = self.asked.as_ref().unwrap();
            self.asks.push(start.clone());
            world.send(*n, start, now);
        }
        if now < self.asleep_until {
            self.clock.sleep(s(1));
            return;
        }
        self.clock.pass(s(1));
        if world.weather.strikes(Event::AskerSleeps, 8) {
            self.asleep_until = now + 1 + world.weather.rng.below(200);
        }
        if let Some((n, start, asked)) = &mut self.asked {
            if world.weather.strikes(Event::AskerRestarts, 15) {
                *asked = Asked::restored(&self.clock, start).unwrap();
            }
            if !self.told.is_empty() && world.weather.strikes(Event::AnswerAgain, 60) {
                let again = world.weather.rng.below(self.told.len() as u64);
                let word = &self.told[usize::try_from(again).unwrap()];
                asked.take(&self.clock, world.copies.get(Copy::Whole), &id(PHONE), word);
            }
            let (n, attempt) = (*n, asked.attempt());
            // More often while the start is still on its way.
            let often = if self.held.is_some() { 60 } else { 12 };
            if world.weather.strikes(Event::Stopped, often) {
                let stop = world.asks(n, &Ask::Stop { attempt }, now);
                self.asks.push(stop.clone());
                self.calls(world, n, &stop, now);
            }
        }
        if world.weather.rng.chance(400) {
            self.follows(world, now);
        }
        let may = match &self.asked {
            Some((_, _, asked)) => asked.may_start_again(&self.clock).is_ok(),
            None => true,
        };
        if may {
            self.starts(world, now);
        }
    }

    /// It sends the newest start again while it may, else asks where it is.
    fn follows(&mut self, world: &mut World<'_>, now: u64) {
        let Some((n, _, asked)) = &self.asked else {
            return;
        };
        let n = *n;
        let next = match asked.start(&self.clock) {
            Some(start) => {
                let waited = self.clock.mono() - self.signed;
                assert!(waited < s(FRESH), "a start sent {waited:?} after signing");
                if self.held.is_some() {
                    return;
                }
                start.clone()
            }
            None => {
                let attempt = asked.attempt();
                let read = world.asks(
                    n,
                    &Ask::Read {
                        attempt,
                        result: false,
                    },
                    now,
                );
                self.asks.push(read.clone());
                read
            }
        };
        if let Some(word) = self.calls(world, n, &next, now) {
            let (_, _, asked) = self.asked.as_mut().unwrap();
            asked.take(
                &self.clock,
                world.copies.get(Copy::Whole),
                &id(PHONE),
                &word,
            );
        }
    }

    /// The next attempt, on either computer.
    fn starts(&mut self, world: &mut World<'_>, now: u64) {
        let n = usize::try_from(world.weather.rng.below(2)).unwrap();
        let attempt = self.number + 1;
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt,
            body_sha256: body_hash(BODY),
        };
        let prepare = world.asks(n, &prepare, now);
        self.asks.push(prepare.clone());
        let Some(word) = self.calls(world, n, &prepare, now) else {
            return;
        };
        let to = (&id(NAMES[n]), &world.run, attempt);
        let prepared = match heard(world.copies.get(Copy::Whole), &id(PHONE), to, &word) {
            Some(Heard::Ready(prepared)) => prepared,
            // This number is used up, and nothing was started by it.
            Some(Heard::Told(ran)) => {
                self.number += u32::from(ran.state.is_over());
                return;
            }
            None => return,
        };
        let limits = Limits {
            micro_usd: MIN_RUN_MICRO_USD,
            end_ms: END * 1_000,
        };
        let start = prepared.start(work(), "chat".into(), body_hash(BODY), limits);
        let start = world.asks(n, &Ask::Start(start), now);
        self.number = attempt;
        self.signed = self.clock.mono();
        let asked = Asked::signed(&self.clock, &prepared, start.clone()).unwrap();
        self.asked = Some((n, start, asked));
        self.held = None;
        if world.weather.strikes(Event::StartHeldBack, 700) {
            // Just in time, just too late, or any time.
            let late = match world.weather.rng.below(4) {
                0 | 1 => FRESH - 1,
                2 => FRESH - 4 + world.weather.rng.below(8),
                _ => 1 + world.weather.rng.below(300),
            };
            self.held = Some(now + late);
        } else {
            let (_, start, _) = self.asked.as_ref().unwrap();
            self.asks.push(start.clone());
            self.follows(world, now);
        }
    }
}

/// How many attempts acted, and what went wrong.
fn run(seed: u64, copies: &Copies) -> (usize, BTreeSet<Event>) {
    let mut world = World::new(seed, copies);
    let mut phone = Asker {
        clock: SimClock::at(START_MS),
        asleep_until: 0,
        asked: None,
        signed: Duration::ZERO,
        number: 0,
        held: None,
        asks: Vec::new(),
        told: Vec::new(),
    };
    for now in 0..SECS {
        for n in 0..NAMES.len() {
            world.passes(n, now);
            world.hears_the_other(n, now);
        }
        // Whatever the iPhone ever sent comes again, to any computer.
        let known = phone.asks.len();
        if known > 0 && world.weather.strikes(Event::AskAgain, 60) {
            let again = world.weather.rng.below(known as u64);
            let to = usize::try_from(world.weather.rng.below(2)).unwrap();
            let again = phone.asks[usize::try_from(again).unwrap()].clone();
            world.send(to, &again, now);
        }
        phone.passes(&mut world, now);
    }
    let mut taken: BTreeMap<u32, Taken> = BTreeMap::new();
    for (now, by) in &world.acts {
        let first = *taken.entry(by.2).or_insert(*by);
        assert_eq!(first, *by, "seed {seed}: at {now} an attempt acts twice");
    }
    for pair in world.acts.windows(2) {
        let ((before, last), (then, next)) = (pair[0], pair[1]);
        assert!(
            last == next || (last.2 < next.2 && before < then),
            "seed {seed}: {last:?} acted at {before}, {next:?} at {then}"
        );
    }
    (taken.len(), world.weather.met)
}

#[test]
fn whatever_goes_wrong_two_attempts_never_act_at_once() {
    const THREADS: u64 = 4;
    let copies = Copies::new();
    let some = |first: u64| {
        let copies = &copies;
        move || {
            let seeds = (first..SEEDS).step_by(THREADS as usize);
            seeds.map(|seed| run(seed, copies)).collect::<Vec<_>>()
        }
    };
    let mut met = BTreeSet::new();
    let mut acted = 0;
    std::thread::scope(|scope| {
        let parts = [0, 1, 2, 3].map(|first| scope.spawn(some(first)));
        for (attempts, events) in parts.into_iter().flat_map(|part| part.join().unwrap()) {
            acted += attempts;
            met.extend(events);
        }
    });
    assert_eq!(met.len(), EVENTS.len(), "{met:?}");
    // The runs did go on, again and again.
    assert!(acted > 700, "{acted} attempts acted");
}

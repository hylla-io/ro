//! The host over real runs: my-mini takes the work, my-air asks for it, over
//! loopback. Only the lead is a fake.
use super::*;
use crate::sync_runs::ask::{ask_by, AskHere, NotAsked};
use crate::sync_runs::tests::all_on;
use ro_app::work_lead::{LeadModel, WorkLeadModels};
use ro_core::work::model::*;
use ro_sync::client::PairingLink;
use ro_sync::household::hushall::{Clock, DeviceId, Fallback, SystemClock};
use ro_sync::household::runs::{scratch as noted, AskError, Asks, RunView, TICK_EVERY};
use ro_sync::household::{agent_work, exchange_all, first, key_sets, Me, Reach};
use ro_sync::server::{serve_fixed_runs, FixedServer};
use ro_sync::sidecar::Sidecar;
use std::collections::BTreeMap as Map;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

const SOON: Duration = Duration::from_secs(20);
const ROOM: &str = "work";
/// Words that may stand in no log and no file here.
const ASKED: &str = "canary-request-7f3a";
const FOUND: &str = "canary-result-91bc";

/// The real time, moved ahead as a test says.
struct TestClock {
    real: SystemClock,
    start: Instant,
    awake_ms: AtomicU64,
    asleep_ms: AtomicU64,
    goes_on: bool,
}
impl TestClock {
    fn new(goes_on: bool) -> Arc<Self> {
        Arc::new(Self {
            real: SystemClock::new(),
            start: Instant::now(),
            awake_ms: AtomicU64::new(0),
            asleep_ms: AtomicU64::new(0),
            goes_on,
        })
    }
    fn sleeps(&self, secs: u64) {
        self.asleep_ms.fetch_add(secs * 1_000, Ordering::SeqCst);
    }
    fn moved(&self) -> u64 {
        self.awake_ms.load(Ordering::SeqCst) + self.asleep_ms.load(Ordering::SeqCst)
    }
}
impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        self.real.wall_ms() + self.moved()
    }
    fn mono(&self) -> Duration {
        self.start.elapsed() + Duration::from_millis(self.awake_ms.load(Ordering::SeqCst))
    }
    fn continuous(&self) -> Option<Duration> {
        self.goes_on
            .then(|| self.start.elapsed() + Duration::from_millis(self.moved()))
    }
}

/// Keeps the group's code in memory.
#[derive(Default)]
struct Keeper(Mutex<Map<String, String>>);
impl first::CodeKeeper for Keeper {
    fn keep(&self, owner: &str, seed: &str) -> Result<(), first::NotKept> {
        lock(&self.0).insert(owner.into(), seed.into());
        Ok(())
    }
    fn read(&self, owner: &str) -> Result<Option<Zeroizing<String>>, first::NotKept> {
        Ok(lock(&self.0).get(owner).cloned().map(Zeroizing::new))
    }
    fn forget(&self, owner: &str) -> Result<(), first::NotKept> {
        lock(&self.0).remove(owner);
        Ok(())
    }
}

/// A model that answers with [`FOUND`] for seven thousand millionths, or never.
struct Model {
    answers: bool,
    open: Arc<AtomicUsize>,
}
struct Counted(Arc<AtomicUsize>);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl WorkModelClient for Model {
    fn call<'a>(
        &'a self,
        _: WorkModelRequest,
        _: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        self.open.fetch_add(1, Ordering::SeqCst);
        let counted = Counted(Arc::clone(&self.open));
        Box::pin(async move {
            let _counted = counted;
            if !self.answers {
                return std::future::pending().await;
            }
            Ok(WorkModelOutcome {
                stop: WorkModelStop::EndTurn,
                usage: WorkModelUsage {
                    cost_micros: Some(7_000),
                    ..WorkModelUsage::default()
                },
                assistant: vec![WorkModelPart::Text(FOUND.into())],
            })
        })
    }
}

/// What the fake lead does with a run.
#[derive(Clone, Copy)]
enum Does {
    /// One call, and the result.
    Finishes,
    Ends(fn() -> RemoteEnd),
    /// One call that never answers, until it is stopped.
    Waits,
    /// Call after call, until it is stopped.
    Calls,
    /// Hears no stop.
    IgnoresTheStop,
    /// One call, and then a panic whose words are the request's.
    Panics,
    /// One call and the result, and then a panic as its work is deleted.
    PanicsAtTheClean,
    /// A call that never answers, and a panic of the supervisor beside it.
    PanicsInTheSupervisor,
}

struct Lead {
    does: Does,
    /// The calls that are open now.
    open: Arc<AtomicUsize>,
    texts: Mutex<Vec<String>>,
    /// How many calls were open at each clean, and whether it was still running.
    cleans: Mutex<Vec<(usize, bool)>>,
    works: Mutex<Vec<WorkId>>,
}
impl Lead {
    async fn call(&self, remote: &RemoteRun, answers: bool) -> bool {
        let entry = ro_agentic::lead::models::builtin()
            .into_iter()
            .next()
            .unwrap();
        let model = LeadModel {
            client: Arc::new(Model {
                answers,
                open: Arc::clone(&self.open),
            }),
            entry,
        };
        let models = remote.gate(&WorkLeadModels {
            lead: model.clone(),
            page: model.clone(),
            light: model,
        });
        let request = WorkModelRequest {
            one_try: None,
            image_fence: None,
            model: models.models().lead.entry.model.clone(),
            system: Vec::new(),
            tools: Vec::new(),
            messages: Vec::new(),
            max_output_tokens: 10,
            reasoning: None,
            native_search: false,
            parallel_tools: false,
            tool_choice: WorkModelToolChoice::Auto,
            volatile_tail: 0,
            cache_key: None,
        };
        let client = models.models().lead.client.clone();
        let answer = client.call(request, &|_| {}).await;
        answer.is_ok()
    }
}
impl RemoteLead for Lead {
    fn run(
        self: Arc<Self>,
        work: WorkId,
        text: Zeroizing<String>,
        remote: RemoteRun,
    ) -> Later<RemoteEnd> {
        lock(&self.texts).push(text.to_string());
        lock(&self.works).push(work);
        if matches!(self.does, Does::PanicsInTheSupervisor) {
            let this = Arc::clone(&self);
            tokio::spawn(async move { this.call(&remote, false).await });
            tokio::task::block_in_place(|| until(|| self.open.load(Ordering::SeqCst) == 1));
            std::panic::resume_unwind(Box::new("a bug"));
        }
        Box::pin(async move {
            match self.does {
                Does::Finishes | Does::PanicsAtTheClean => {
                    assert!(self.call(&remote, true).await);
                    RemoteEnd::Finished {
                        result_sha256: "ab".repeat(32),
                    }
                }
                Does::Ends(end) => end(),
                Does::PanicsInTheSupervisor => unreachable!("it panicked above"),
                Does::Waits => {
                    assert!(!self.call(&remote, false).await);
                    RemoteEnd::Stopped
                }
                Does::Calls => {
                    while self.call(&remote, true).await {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    RemoteEnd::Stopped
                }
                Does::IgnoresTheStop => {
                    let _ = self.call(&remote, true).await;
                    std::future::pending().await
                }
                Does::Panics => {
                    let _ = self.call(&remote, true).await;
                    // As the program's own hook would print it, were it told.
                    std::panic::resume_unwind(Box::new(format!("{ASKED} {FOUND}")));
                }
            }
        })
    }
    fn clean(self: Arc<Self>, running: Running) -> Later<()> {
        let own = lock(&self.works).last().is_some_and(|work| running(*work));
        lock(&self.cleans).push((self.open.load(Ordering::SeqCst), own));
        if matches!(self.does, Does::PanicsAtTheClean) {
            std::panic::resume_unwind(Box::new("a bug"));
        }
        Box::pin(async {})
    }
}

fn me(name: &str) -> Me {
    Me {
        name: name.into(),
        kind: "mac".into(),
        listen: None,
    }
}

struct Office {
    mini_dir: tempfile::TempDir,
    air_dir: tempfile::TempDir,
    mini: Sidecar,
    air: Sidecar,
    clock: Arc<TestClock>,
    switch: Arc<Switch>,
    lead: Arc<Lead>,
    host: Arc<Host>,
    runs: Arc<Runs>,
    asks: Asks,
    log: Arc<Mutex<String>>,
    /// How many tokens that keep the program awake are out.
    awake: Arc<AtomicUsize>,
    _server: FixedServer,
    // Last: the tasks of the others end on it.
    _runtime: tokio::runtime::Runtime,
}

impl Office {
    fn new(does: Does) -> Self {
        Self::with(does, false)
    }

    /// `log_breaks`: the host panics as it notes an end.
    fn with(does: Does, log_breaks: bool) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let clock = TestClock::new(true);
        let (mini_dir, air_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mini = Sidecar::open(mini_dir.path()).unwrap();
        assert!(first::found(&mini, &Keeper::default()).unwrap());
        let air = Sidecar::open(air_dir.path()).unwrap();

        let switch = all_on();
        let log = Arc::new(Mutex::new(String::new()));
        let kept = Arc::clone(&log);
        let awake = Arc::new(AtomicUsize::new(0));
        let tokens = Arc::clone(&awake);
        let shared: Arc<RunClock> = clock.clone();
        let host = Host::new(
            Arc::clone(&switch),
            Arc::clone(&shared),
            runtime.handle().clone(),
            Times {
                cut: Duration::from_millis(100),
                cut_at_quit: Duration::from_millis(10),
            },
            Box::new(move |line| {
                if log_breaks {
                    std::panic::resume_unwind(Box::new("a bug"));
                }
                let mut log = lock(&kept);
                log.push_str(line);
                log.push('\n');
            }),
            Box::new(move || {
                tokens.fetch_add(1, Ordering::SeqCst);
                Box::new(Counted(Arc::clone(&tokens)))
            }),
        );
        let lead = Arc::new(Lead {
            does,
            open: Arc::default(),
            texts: Mutex::default(),
            cleans: Mutex::default(),
            works: Mutex::default(),
        });
        let _ = host.lead.set(lead.clone());
        let runs = Runs::open(mini_dir.path(), host.clone(), Arc::clone(&shared)).unwrap();
        let store = Arc::new(ro_store::SqliteStore::in_memory().unwrap());
        let server = serve_fixed_runs(
            store,
            mini_dir.path(),
            "127.0.0.1:0".parse().unwrap(),
            Arc::clone(&runs),
        )
        .unwrap();
        let device = mini.add_device("my-air", 1).unwrap();
        let link = PairingLink::new(
            mini.mac_id().unwrap(),
            device.id,
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &device.secret,
        )
        .unwrap();
        air.keep_link(&link, 1).unwrap();
        let asks = Asks::open(air_dir.path(), shared).unwrap();
        let office = Self {
            mini_dir,
            air_dir,
            mini,
            air,
            clock,
            switch,
            lead,
            host,
            runs,
            asks,
            log,
            awake,
            _server: server,
            _runtime: runtime,
        };
        office.exchange();
        let mini = office.mini.member_id().unwrap();
        agent_work::set_room(
            &office.air,
            &me("my-air"),
            ROOM,
            &mini,
            Fallback::None,
            &*office.clock,
        )
        .unwrap();
        let air = office.air.member_id().unwrap();
        agent_work::set_allowed(&office.mini, &me("my-mini"), &air, true, &*office.clock).unwrap();
        office.exchange();
        office
    }

    fn exchange(&self) {
        let done = exchange_all(&self.air, &me("my-air"), &*self.clock).unwrap();
        assert_eq!(done[0].1, Reach::Ok);
    }

    fn ask(&self, text: &str) -> Result<ro_sync::household::hushall::run::RunId, NotAsked> {
        let here = AskHere {
            space: ROOM.into(),
            text: Zeroizing::new(text.into()),
            files: 0,
        };
        ask_by(&self.asks, &self.air, &me("my-air"), here)
    }

    /// Asks, and waits until the lead has it and holds as many calls open.
    fn starts(&self, open: usize) -> ro_sync::household::hushall::run::RunId {
        let run = self.ask(ASKED).unwrap();
        until(|| {
            !lock(&self.lead.texts).is_empty() && self.lead.open.load(Ordering::SeqCst) >= open
        });
        run
    }

    fn over(&self, run: &ro_sync::household::hushall::run::RunId) -> RunView {
        let end = Instant::now() + SOON;
        loop {
            let view = self.asks.poll(run).unwrap();
            if view.over {
                return view;
            }
            assert!(Instant::now() < end, "still {:?}", view.said);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The word, the cost and the hash of the end of `run`.
    fn end(
        &self,
        run: &ro_sync::household::hushall::run::RunId,
    ) -> (RunState, u64, Option<String>) {
        let said = self.over(run).said.unwrap();
        (said.state, said.spent_micro_usd, said.result_sha256)
    }
}

fn until(happens: impl Fn() -> bool) {
    let end = Instant::now() + SOON;
    while !happens() {
        assert!(Instant::now() < end, "it did not happen");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn stopped(why: Stop) -> RunState {
    RunState::Stopped(why)
}

#[test]
fn air_asks_mini_and_hears_done() {
    let office = Office::new(Does::Finishes);
    let run = office.ask(ASKED).unwrap();
    assert_eq!(
        office.end(&run),
        (RunState::Done, 7_000, Some("ab".repeat(32)))
    );
    assert_eq!(*lock(&office.lead.texts), [ASKED]);
    until(|| *office.host.count.borrow() == 0);
}

#[test]
fn each_end_has_its_word() {
    let failed = |word: &str| RunState::Failed(word.into());
    let cases: [(fn() -> RemoteEnd, RunState); 5] = [
        (|| RemoteEnd::Spent, stopped(Stop::Spent)),
        (|| RemoteEnd::Stopped, stopped(Stop::Cancelled)),
        (|| RemoteEnd::ModelFailed, failed("model")),
        (|| RemoteEnd::Unfinished, failed("not_finished")),
        (|| RemoteEnd::Failed, failed("could_not_run")),
    ];
    for (end, state) in cases {
        let office = Office::new(Does::Ends(end));
        let run = office.ask(ASKED).unwrap();
        assert_eq!(office.end(&run), (state, 0, None));
    }
}

#[test]
fn offers_only_on_a_real_mac_with_ai_work_and_sync_on() {
    let host = |switch: &Arc<Switch>, goes_on| {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let times = Times {
            cut: CUT_AFTER,
            cut_at_quit: CUT_AT_QUIT,
        };
        let handle = runtime.handle().clone();
        Host::new(
            Arc::clone(switch),
            TestClock::new(goes_on),
            handle,
            times,
            Box::new(|_| {}),
            Box::new(|| Box::new(())),
        )
    };
    let switch = all_on();
    assert!(host(&switch, true).offers());
    // A virtual machine has no clock that goes on through its sleep.
    assert!(!host(&switch, false).offers());
    // Without a model it still offers, and an ask hears that word.
    switch.model.store(false, Ordering::SeqCst);
    assert!(host(&switch, true).offers());
    for flag in [&switch.ready, &switch.ai, &switch.work, &switch.sync] {
        flag.store(false, Ordering::SeqCst);
        assert!(!host(&switch, true).offers());
        flag.store(true, Ordering::SeqCst);
    }
}

#[test]
fn agent_takes_no_lock() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    // Every lock of the host is taken, and the word comes all the same.
    let table = lock(&office.host.table);
    assert_eq!(office.host.agent(), Agent::Ready);
    assert!(office.host.offers());
    drop(table);
    office.asks.stop(&run).unwrap();
    office.over(&run);
}

/// It still offers, starts nothing, and says why in a word of its own.
#[test]
fn without_a_model_or_behind_a_proxy_the_word_says_so() {
    type Need = fn(&Switch) -> &AtomicBool;
    let needs: [(&str, Need); 2] = [
        ("NoModel", |switch| &switch.model),
        ("Proxy", |switch| &switch.direct),
    ];
    for (word, need) in needs {
        let office = Office::new(Does::Finishes);
        need(&office.switch).store(false, Ordering::SeqCst);
        assert!(office.host.offers());
        let said = match office.ask(ASKED) {
            Ok(run) => format!("{:?}", office.end(&run).0),
            Err(NotAsked::Ask(error)) => format!("{error:?}"),
            Err(other) => panic!("{other:?}"),
        };
        assert!(said.contains(word), "{said}");
        assert!(lock(&office.lead.texts).is_empty());
    }
}

#[test]
fn a_stop_drops_an_open_call_and_the_end_says_cancelled() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    office.asks.stop(&run).unwrap();
    let (state, spent, result) = office.end(&run);
    assert_eq!((state, result), (stopped(Stop::Cancelled), None));
    assert!(spent > 0, "a dropped call keeps its estimate");
    assert_eq!(office.lead.open.load(Ordering::SeqCst), 0);
}

#[test]
fn a_stop_before_its_start_holds() {
    let office = Office::new(Does::Finishes);
    let key = |run: &str| RunKey {
        asker: DeviceId::new(office.air.member_id().unwrap()).unwrap(),
        run: ro_sync::household::hushall::run::RunId::new(run).unwrap(),
        attempt: 1,
    };
    let marked = |run: &str| {
        lock(&office.host.table)
            .marks
            .iter()
            .any(|(marked, _)| *marked == key(run))
    };
    office.host.stop(&key("r1"));
    office.host.stop(&key("r1"));
    assert!(marked("r1"));
    assert_eq!(lock(&office.host.table).marks.len(), 1);
    // The table lets such a run in and says that it may not work.
    let hold = Arc::new(GuardHold {
        guard: RwLock::new(None),
        why: Mutex::default(),
        clock: office.clock.clone(),
        ahead: None,
    });
    let live = |hold: &Arc<GuardHold>| Live {
        work: WorkId::generate(),
        remote: RemoteRun::new(hold.clone(), 1),
        hold: hold.clone(),
    };
    assert_eq!(office.host.enter(&key("r1"), live(&hold)), May::Told);
    assert_eq!(office.host.enter(&key("r2"), live(&hold)), May::Work);
    office.host.leave(&key("r1"));
    office.host.leave(&key("r2"));
    // Marks are few, and go with time.
    for n in 0..MARKS + 5 {
        office.host.stop(&key(&format!("x{n}")));
    }
    assert_eq!(lock(&office.host.table).marks.len(), MARKS);
    assert!(!marked("r1"));
    office
        .clock
        .awake_ms
        .fetch_add(MARKS_FOR.as_millis() as u64, Ordering::SeqCst);
    office.host.stop(&key("last"));
    assert_eq!(lock(&office.host.table).marks.len(), 1);
}

#[test]
fn a_stop_said_again_or_after_the_end_does_nothing() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    let key = lock(&office.host.table).live.keys().next().unwrap().clone();
    for _ in 0..3 {
        office.host.stop(&key);
    }
    let end = office.end(&run);
    assert_eq!(end.0, stopped(Stop::Cancelled));
    until(|| *office.host.count.borrow() == 0);
    office.host.stop(&key);
    assert_eq!(office.end(&run), end);
}

#[test]
fn a_step_that_ignores_the_stop_is_cut() {
    let office = Office::new(Does::IgnoresTheStop);
    let run = office.starts(0);
    until(|| {
        lock(&office.host.table)
            .live
            .values()
            .all(|live| live.remote.total() == 7_000)
    });
    office.asks.stop(&run).unwrap();
    assert_eq!(office.end(&run), (stopped(Stop::Cancelled), 7_000, None));
}

#[test]
fn the_longest_parts_of_a_cut_fit_into_a_minute() {
    // The longest of each: hearing the stop, the cut, and a page's close.
    let longest = TICK_EVERY + CUT_AFTER + ro_work_composition::durable_runtime::PAGE_CLOSE_GRACE;
    assert!(longest < ro_sync::household::hushall::remote::LONGEST_STEP);
}

#[test]
fn waking_cancels_open_calls_and_says_slept() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    assert!(!office.host.look_for_sleep(), "it did not sleep");
    office.clock.sleeps(SLEPT_BY.as_secs() + 1);
    // As the watch does.
    assert!(office.host.look_for_sleep());
    office.runs.tick();
    assert!(!office.host.look_for_sleep(), "each run is told once");
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(office.lead.open.load(Ordering::SeqCst), 0);
    assert!(lock(&office.log).contains("state=stopped:Slept"));
    office.exchange();
    assert_eq!(office.end(&run).0, stopped(Stop::Slept));
}

#[test]
fn no_act_begins_after_a_sleep_before_the_watch_looked() {
    let office = Office::new(Does::Calls);
    let run = office.starts(0);
    office.clock.sleeps(SLEPT_BY.as_secs() + 1);
    until(|| *office.host.count.borrow() == 0);
    office.exchange();
    assert_eq!(office.end(&run).0, stopped(Stop::Slept));
}

#[test]
fn calls_are_closed_before_finish() {
    for does in [
        Does::Finishes,
        Does::Waits,
        Does::IgnoresTheStop,
        Does::Panics,
    ] {
        let office = Office::new(does);
        let run = office.starts(0);
        if matches!(does, Does::Waits | Does::IgnoresTheStop) {
            office.asks.stop(&run).unwrap();
        }
        office.over(&run);
        // Its work is deleted with no call open, and as one that is over.
        assert_eq!(*lock(&office.lead.cleans), [(0, false)]);
    }
}

#[test]
fn a_panic_ends_as_failed_with_its_true_cost() {
    let office = Office::new(Does::Panics);
    let run = office.ask(ASKED).unwrap();
    let failed = RunState::Failed("internal".into());
    assert_eq!(office.end(&run), (failed, 7_000, None));
}

#[test]
fn what_is_turned_off_stops_what_runs() {
    use crate::sync_runs::{note_work_of, round_of, set_sync_of};
    // As the settings for AI, Work and sync do it, and a round that finds sync
    // turned off by another program.
    type TurnsOff = fn(&Switch, &Arc<Runs>);
    let cases: [(&str, TurnsOff); 4] = [
        ("ai", |s, runs| note_work_of(s, Some(runs), false, true)),
        ("work", |s, runs| note_work_of(s, Some(runs), true, false)),
        ("sync", |s, runs| set_sync_of(s, Some(runs), false, || ())),
        ("round", |s, runs| round_of(s, Some(runs), || Some(false))),
    ];
    for (case, turn_off) in cases {
        let office = Office::new(Does::Waits);
        let run = office.starts(1);
        // What was on and still is stops nothing, nor what nobody could read.
        note_work_of(&office.switch, Some(&office.runs), true, true);
        set_sync_of(&office.switch, Some(&office.runs), true, || ());
        round_of(&office.switch, Some(&office.runs), || None);
        assert_eq!(*office.host.count.borrow(), 1, "{case}");
        turn_off(&office.switch, &office.runs);
        assert_eq!(office.end(&run).0, stopped(Stop::Off), "{case}");
    }
}

/// The person brings a window to the front whose profile has no model, and sets a
/// proxy.
#[test]
fn a_profile_without_a_model_in_front_or_a_proxy_stops_no_run() {
    let office = Office::new(Does::Calls);
    let run = office.starts(0);
    let spent = || {
        let table = lock(&office.host.table);
        table
            .live
            .values()
            .map(|live| live.remote.total())
            .sum::<u64>()
    };
    for (need, why) in [
        (&office.switch.direct, Agent::Proxy),
        (&office.switch.model, Agent::NoModel),
    ] {
        need.store(false, Ordering::SeqCst);
        assert_eq!(office.host.agent(), why);
        office.runs.tick();
        let before = spent();
        until(|| spent() > before + 14_000);
    }
    assert_eq!(*office.host.count.borrow(), 1, "it goes on");
    office.asks.stop(&run).unwrap();
    assert_eq!(office.end(&run).0, stopped(Stop::Cancelled));
}

/// Start over itself, with a start that comes right before it and one after.
#[test]
fn a_start_between_stop_all_and_start_over_is_refused() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    let said = |asked: Result<_, NotAsked>| match asked {
        Ok(run) => format!("{:?}", office.end(&run).0),
        Err(NotAsked::Ask(error)) => format!("{error:?}"),
        Err(other) => panic!("{other:?}"),
    };
    crate::sync_runs::while_paused_of(
        &office.switch,
        || office.runs.stop_all(),
        || {
            office.over(&run);
            let refused = said(office.ask("another"));
            assert!(refused.contains("Off"), "{refused}");
            let (mini, keeper) = (&office.mini, Keeper::default());
            first::start_over(mini, &me("my-mini"), Some(&keeper), &*office.clock).unwrap();
        },
    );
    assert_eq!(office.host.agent(), Agent::Ready);
    // The one who asks is in the new group no more, so nothing starts for it.
    let _ = office.ask("a third");
    assert_eq!(*lock(&office.lead.texts), [ASKED]);
}

#[test]
fn the_program_is_kept_awake_while_anything_runs() {
    let office = Office::new(Does::Waits);
    let awake = || office.awake.load(Ordering::SeqCst);
    assert_eq!(awake(), 0);
    let run = office.starts(1);
    assert_eq!(awake(), 1);
    office.asks.stop(&run).unwrap();
    office.over(&run);
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(awake(), 0);
    // The real token begins and ends on any thread.
    drop(std::thread::spawn(Activity::begin).join().unwrap());
}

#[test]
fn a_panic_as_the_work_is_deleted_changes_no_end() {
    let office = Office::new(Does::PanicsAtTheClean);
    let run = office.ask(ASKED).unwrap();
    assert_eq!(
        office.end(&run),
        (RunState::Done, 7_000, Some("ab".repeat(32)))
    );
    until(|| *office.host.count.borrow() == 0);
}

#[test]
fn a_panic_of_the_supervisor_leaves_no_run_behind() {
    let office = Office::with(Does::Finishes, true);
    let run = office.ask(ASKED).unwrap();
    until(|| !lock(&office.lead.cleans).is_empty());
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(office.awake.load(Ordering::SeqCst), 0);
    office.runs.tick();
    // Its guard went, so the place is free and the group hears an end.
    assert_eq!(office.end(&run).0, stopped(Stop::Restarted));
}

/// The group hears that such a run is over, so none of its calls may go on.
#[test]
fn a_panic_of_the_supervisor_drops_an_open_call() {
    let office = Office::new(Does::PanicsInTheSupervisor);
    let run = office.ask(ASKED).unwrap();
    until(|| !lock(&office.lead.texts).is_empty());
    until(|| *office.host.count.borrow() == 0);
    until(|| office.lead.open.load(Ordering::SeqCst) == 0);
    office.runs.tick();
    assert_eq!(office.end(&run).0, stopped(Stop::Restarted));
}

#[test]
fn a_look_notes_the_proxy_also_when_nobody_can_tell_of_a_model() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let switch = all_on();
    let look = |direct, model| {
        runtime.block_on(look_by(
            &switch,
            async move { direct },
            || async move { model },
            Duration::ZERO,
        ));
        switch.agent()
    };
    assert_eq!(look(false, None), Agent::Proxy);
    assert_eq!(look(true, None), Agent::Ready);
    assert_eq!(look(true, Some(false)), Agent::NoModel);
    assert_eq!(look(false, Some(true)), Agent::Proxy);
}

#[test]
fn a_look_that_panics_keeps_no_later_look_away() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let looks: &'static Looks = Box::leak(Box::default());
    assert!(looks.ask());
    let broke =
        runtime.spawn(looks.make(|| async { std::panic::resume_unwind(Box::new("a bug")) }));
    assert!(runtime.block_on(broke).is_err());
    // One asked for during a look is made after it, by the same task.
    assert!(looks.ask());
    let made = AtomicUsize::new(0);
    runtime.block_on(looks.make(|| {
        let first = made.fetch_add(1, Ordering::SeqCst) == 0;
        async move {
            if first {
                assert!(!looks.ask());
            }
        }
    }));
    assert_eq!(made.load(Ordering::SeqCst), 2);
    assert!(looks.ask());
}

#[test]
fn only_the_program_that_has_the_runs_deletes_works_that_were_left() {
    let office = Office::new(Does::Finishes);
    let swept = |has_runs| {
        let lead: Arc<dyn RemoteLead> = office.lead.clone();
        office
            ._runtime
            .block_on(sweep(lead, has_runs, Box::new(|_| false)));
        lock(&office.lead.cleans).len()
    };
    assert_eq!(swept(false), 0);
    assert_eq!(swept(true), 1);
}

#[test]
fn a_run_the_core_accepts_has_money_for_a_turn() {
    use ro_sync::household::hushall::remote::MIN_RUN_MICRO_USD;
    const { assert!(MIN_RUN_MICRO_USD > ro_app::work_lead::remote::LEAST_MICRO_USD) };
}

fn choose_set(office: &Office) {
    let (air, clock) = (&office.air, &*office.clock);
    let set = key_sets::add(air, &me("my-air"), "Client", clock).unwrap();
    key_sets::set_room(air, &me("my-air"), ROOM, Some(&set), clock).unwrap();
}

#[test]
fn a_key_set_chosen_during_a_run_stops_it() {
    let office = Office::new(Does::Calls);
    let run = office.starts(0);
    choose_set(&office);
    office.exchange();
    assert_eq!(office.end(&run).0, stopped(Stop::KeysEnded));
}

/// The asker's own copy says so first. The runner's refusal by its copy is
/// tested below the application (`ro-sync`, `KeysNotHere`).
#[test]
fn a_room_with_its_own_key_set_is_refused() {
    let office = Office::new(Does::Finishes);
    choose_set(&office);
    let refused = office.ask(ASKED).unwrap_err();
    assert!(
        matches!(refused, NotAsked::Ask(AskError::Keys)),
        "{refused:?}"
    );
    assert!(lock(&office.lead.texts).is_empty());
}

#[test]
fn quitting_ends_runs_with_their_true_cost() {
    // A call that is open, whose estimate counts, and one that is paid.
    for (does, open, least) in [(Does::Waits, 1, 1), (Does::IgnoresTheStop, 0, 7_000)] {
        let office = Office::new(does);
        let run = office.starts(open);
        until(|| {
            lock(&office.host.table)
                .live
                .values()
                .all(|live| live.remote.total() >= least)
        });
        let started = Instant::now();
        office
            ._runtime
            .block_on(async { tokio::time::timeout(QUIT_WITHIN, office.host.shut_down()).await })
            .expect("within a quit's time");
        assert!(started.elapsed() < QUIT_WITHIN);
        let (state, spent, _) = office.end(&run);
        assert_eq!(state, stopped(Stop::Restarted));
        assert!(spent > 0 && spent < 3_000_000, "{spent}");
    }
    // What comes while it quits does no work.
    let office = Office::new(Does::Finishes);
    office._runtime.block_on(office.host.shut_down());
    let run = office.ask(ASKED).unwrap();
    assert_eq!(office.end(&run).0, stopped(Stop::Restarted));
    assert!(lock(&office.lead.texts).is_empty());
}

#[test]
fn work_this_build_cannot_do_costs_nothing() {
    let office = Office::new(Does::Finishes);
    let on = DeviceId::new(office.mini.member_id().unwrap()).unwrap();
    let asked = |kind: &str, text: String| {
        let work = ro_sync::household::runs::NewWork {
            space: ROOM.into(),
            on: on.clone(),
            kind: kind.into(),
            text: Zeroizing::new(text),
            limits: ro_sync::household::hushall::run::Limits {
                micro_usd: 100_000,
                end_ms: 60_000,
            },
        };
        let run = office.asks.ask(&me("my-air"), work).unwrap();
        office.end(&run)
    };
    let failed = |word: &str| (RunState::Failed(word.into()), 0, None);
    assert_eq!(asked("chat", "hi".into()), failed("kind_unknown"));
    let long = "a".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(asked(RUN_KIND, long), failed("too_long"));
    assert!(lock(&office.lead.texts).is_empty());
}

/// Everything the host writes: its log, what the group hears, and the sync files
/// of both computers.
#[test]
fn no_log_holds_the_request_or_the_result() {
    for does in [Does::Finishes, Does::Panics, Does::Waits] {
        let office = Office::new(does);
        let run = office.starts(0);
        if matches!(does, Does::Waits) {
            office.asks.stop(&run).unwrap();
        }
        let view = office.over(&run);
        until(|| *office.host.count.borrow() == 0);
        let log = lock(&office.log).clone();
        assert!(log.contains(&format!("run={}", run.as_str())), "{log}");
        let mut written = vec![log.into_bytes(), format!("{:?}", view.said).into_bytes()];
        for dir in [office.mini_dir.path(), office.air_dir.path()] {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    written.push(std::fs::read(path).unwrap());
                }
            }
        }
        assert!(written.len() > 3, "the files were read");
        for bytes in written {
            for word in [ASKED, FOUND] {
                let found = bytes
                    .windows(word.len())
                    .any(|piece| piece == word.as_bytes());
                assert!(!found, "{word} was written");
            }
        }
    }
}

#[test]
fn a_noted_work_is_forgotten_by_its_id() {
    let office = Office::new(Does::Finishes);
    let of = noted::ScratchWork {
        work: WorkId::generate().to_string(),
        profile: ro_core::ids::ProfileId::generate().to_string(),
    };
    noted::note(&office.mini, &of).unwrap();
    let left = noted::left(&office.mini).unwrap();
    assert_eq!(left, [of]);
    // The ids read back as they were written.
    assert!(WorkId::parse(&left[0].work).is_some());
    assert!(ro_core::ids::ProfileId::parse(&left[0].profile).is_some());
}

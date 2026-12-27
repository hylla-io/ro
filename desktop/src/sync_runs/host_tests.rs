//! The host over real runs: my-mini takes the work, my-air asks for it, over
//! loopback. Only the lead is a fake.
use super::*;
use crate::sync_runs::ask::{self, ask_by, AskHere, NotAsked};
use crate::sync_runs::tests::all_on;
use ro_app::work_lead::{LeadModel, WorkLeadModels};
use ro_core::work::model::*;
use ro_sync::client::PairingLink;
use ro_sync::household::hushall::remote::body_hash;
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
    /// What it does before each clean.
    at_clean: OnceLock<Box<dyn Fn() + Send + Sync>>,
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
                        text: Zeroizing::new(FOUND.into()),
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
        if let Some(at_clean) = self.at_clean.get() {
            at_clean();
        }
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
    server: Option<FixedServer>,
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
            at_clean: OnceLock::new(),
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
            server: Some(server),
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
        ask_by(&self.asks, &self.air, &me("my-air"), here, |room| {
            room == ROOM
        })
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

    /// Goes on until this computer has nothing more to say about `run`.
    fn settles(&self, run: &ro_sync::household::hushall::run::RunId) {
        until(|| {
            let _ = self.asks.poll(run);
            self.asks.due().is_empty()
        });
    }

    fn found(&self, run: &ro_sync::household::hushall::run::RunId) -> Option<String> {
        let found = self.asks.result(run).unwrap();
        found.map(|found| found.plain().to_string())
    }

    fn awake(&self) -> usize {
        self.awake.load(Ordering::SeqCst)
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
        (RunState::Done, 7_000, Some(body_hash(FOUND.as_bytes())))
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
        until(|| !lock(&office.lead.cleans).is_empty());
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
    office.settles(&run);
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
        (RunState::Done, 7_000, Some(body_hash(FOUND.as_bytes())))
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

/// Everything the program writes but the result itself, on its way and at its
/// end: the host's log, every `Debug`, and the sync files of both computers.
/// The request is in none of them at any time, the result in the files until it
/// is let go.
#[test]
fn no_log_holds_the_request_or_the_result() {
    use crate::sync_runs::why::now_of;
    for does in [Does::Finishes, Does::Panics, Does::Waits] {
        let office = Office::new(does);
        let run = office.starts(0);
        if matches!(does, Does::Waits) {
            office.asks.stop(&run).unwrap();
        }
        let shown = || {
            let view = office.asks.states().remove(0);
            let log = lock(&office.log).clone();
            format!(
                "{log} {view:?} {:?} {:?} {:?}",
                now_of(&view),
                office.asks.result(&run).unwrap(),
                office.runs.owed().unwrap(),
            )
        };
        let files = || {
            let mut files = Vec::new();
            for dir in [office.mini_dir.path(), office.air_dir.path()] {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_file() {
                        files.push(std::fs::read(path).unwrap());
                    }
                }
            }
            assert!(files.len() > 1, "the files were read");
            files
        };
        let holds = |bytes: &[u8], word: &str| {
            let mut pieces = bytes.windows(word.len());
            pieces.any(|piece| piece == word.as_bytes())
        };
        let nowhere = || {
            for word in [ASKED, FOUND] {
                assert!(!shown().contains(word), "{word} was shown");
            }
            for file in files() {
                assert!(!holds(&file, ASKED), "the request was written");
            }
        };
        nowhere();
        office.over(&run);
        nowhere();
        office.settles(&run);
        until(|| *office.host.count.borrow() == 0);
        nowhere();
        assert!(shown().contains(&format!("run={}", run.as_str())));
        office.asks.let_go(&run).unwrap();
        nowhere();
        for file in files() {
            assert!(!holds(&file, FOUND), "the result is still there");
        }
    }
}

#[test]
fn air_reads_what_mini_found() {
    use crate::sync_runs::why::{now_of, Phase};
    let office = Office::new(Does::Finishes);
    let run = office.ask(ASKED).unwrap();
    office.settles(&run);
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
    let now = now_of(&office.asks.states()[0]);
    assert_eq!(
        (now.phase, now.counts_micro_usd),
        (Phase::Found, Some(7_000))
    );
}

/// A run that is done, one that failed and one whose money ran out.
#[test]
fn ro_stays_awake_until_the_asker_heard_the_end() {
    for does in [
        Does::Finishes,
        Does::Ends(|| RemoteEnd::ModelFailed),
        Does::Ends(|| RemoteEnd::Spent),
    ] {
        let office = Office::new(does);
        let run = office.starts(0);
        until(|| *office.host.count.borrow() == 0);
        assert_eq!(office.awake(), 1, "nobody heard it yet");
        // As at each round: what is owed still is.
        office.host.look_who_waits(|| office.runs.owed());
        assert_eq!(office.awake(), 1);
        office.over(&run);
        assert_eq!(office.awake(), 1, "it heard the word, and has not said so");
        office.settles(&run);
        assert_eq!(office.awake(), 0);
        office.host.look_who_waits(|| office.runs.owed());
        assert_eq!(office.awake(), 0);
    }
    // Nobody asks for a day.
    let office = Office::new(Does::Finishes);
    office.starts(0);
    until(|| *office.host.count.borrow() == 0);
    office
        .clock
        .awake_ms
        .fetch_add(24 * 60 * 60 * 1_000, Ordering::SeqCst);
    office.runs.prune().unwrap();
    office.host.look_who_waits(|| office.runs.owed());
    assert_eq!(office.awake(), 0);
}

#[test]
fn a_restart_reads_who_still_waits() {
    let office = Office::new(Does::Finishes);
    let run = office.starts(0);
    until(|| *office.host.count.borrow() == 0);
    // As the program that starts again has it: nothing in its table.
    let host = || {
        let awake = Arc::clone(&office.awake);
        let shared: Arc<RunClock> = office.clock.clone();
        Host::new(
            Arc::clone(&office.switch),
            shared,
            office._runtime.handle().clone(),
            office.host.times,
            Box::new(|_| {}),
            Box::new(move || {
                awake.fetch_add(1, Ordering::SeqCst);
                Box::new(Counted(Arc::clone(&awake)))
            }),
        )
    };
    let next = host();
    assert_eq!(office.awake(), 1, "the first one's");
    next.look_who_waits(|| office.runs.owed());
    assert_eq!(office.awake(), 2);
    let key = office.runs.owed().unwrap().first().unwrap().clone();
    // One is heard while the disk is read: that look counts for nothing.
    let looks = AtomicUsize::new(0);
    next.look_who_waits(|| {
        let owed = office.runs.owed();
        if looks.fetch_add(1, Ordering::SeqCst) == 0 {
            next.heard(&key);
            return owed;
        }
        Ok(BTreeSet::new())
    });
    assert_eq!((looks.load(Ordering::SeqCst), office.awake()), (2, 1));
    office.settles(&run);
    let last = host();
    last.look_who_waits(|| office.runs.owed());
    assert_eq!(office.awake(), 0);
}

#[test]
fn a_got_before_the_cleanup_is_not_forgotten() {
    let office = Office::new(Does::Finishes);
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let held = office.lead.at_clean.set(Box::new(move || {
        tokio::task::block_in_place(|| {
            let _ = lock(&wait).recv_timeout(SOON);
        });
    }));
    assert!(held.is_ok());
    let run = office.ask(ASKED).unwrap();
    // Air hears it all, and says so, while Mini still deletes the work.
    office.settles(&run);
    assert_eq!(*office.host.count.borrow(), 1);
    assert_eq!(office.awake(), 1);
    office.host.look_who_waits(|| office.runs.owed());
    go.send(()).unwrap();
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(office.awake(), 0);
    assert!(lock(&office.host.table).unheard.is_empty());
}

/// A disk that refuses the end keeps nobody: the work goes all the same, and the
/// end and the result wait in memory for a later look.
#[test]
fn a_disk_that_refuses_the_end_gets_it_later() {
    let office = Office::new(Does::Finishes);
    // By the system's own tool: this crate has no SQL.
    let path = office.mini_dir.path().join("sync.sqlite");
    let sql = |sql: &str| {
        let mut tool = std::process::Command::new("/usr/bin/sqlite3");
        assert!(tool.arg(&path).arg(sql).status().unwrap().success());
    };
    sql("CREATE TRIGGER full BEFORE INSERT ON runs_results
             BEGIN SELECT RAISE(ABORT, 'full'); END;");
    let run = office.starts(0);
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(lock(&office.lead.cleans).len(), 1, "the work is gone");
    assert!(!office.asks.poll(&run).is_ok_and(|view| view.over));
    office.runs.tick();
    assert!(!office.asks.poll(&run).is_ok_and(|view| view.over));
    sql("DROP TRIGGER full;");
    office.runs.tick();
    office.settles(&run);
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
}

/// No asker can reach this Mac then.
#[test]
fn ro_is_not_held_awake_for_an_end_while_sync_is_off() {
    let office = Office::new(Does::Finishes);
    let run = office.starts(0);
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(office.awake(), 1);
    let sync = |on| office.switch.sync.store(on, Ordering::SeqCst);
    sync(false);
    office.host.sync_changed();
    assert_eq!(office.awake(), 0);
    // As at each round.
    office.host.look_who_waits(|| office.runs.owed());
    assert_eq!(office.awake(), 0);
    sync(true);
    office.host.sync_changed();
    assert_eq!(office.awake(), 1, "it is still owed");
    office.settles(&run);
    assert_eq!(office.awake(), 0);
}

#[test]
fn the_work_goes_only_after_the_result_is_kept() {
    let office = Office::new(Does::Finishes);
    let dir = office.mini_dir.path().to_path_buf();
    let kept = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&kept);
    let set = office.lead.at_clean.set(Box::new(move || {
        let path = dir.join("sync.sqlite");
        let file = std::fs::read(path).unwrap();
        let mut pieces = file.windows(FOUND.len());
        lock(&seen).push(pieces.any(|piece| piece == FOUND.as_bytes()));
    }));
    assert!(set.is_ok());
    office.ask(ASKED).unwrap();
    until(|| *office.host.count.borrow() == 0);
    assert_eq!(*lock(&kept), [true]);
}

/// It is paid for. Turned off, this computer only takes nothing new.
#[test]
fn a_finished_result_can_be_fetched_with_work_turned_off() {
    let office = Office::new(Does::Finishes);
    let run = office.starts(0);
    until(|| *office.host.count.borrow() == 0);
    for flag in [&office.switch.ai, &office.switch.work, &office.switch.model] {
        flag.store(false, Ordering::SeqCst);
    }
    assert_eq!(office.host.agent(), Agent::Off);
    office.settles(&run);
    assert_eq!(office.found(&run).as_deref(), Some(FOUND));
}

#[test]
fn the_two_result_limits_are_one() {
    use ro_sync::household::hushall::remote::MAX_RESULT_BYTES;
    assert_eq!(
        ro_app::work_lead::remote::MAX_RESULT_BYTES,
        MAX_RESULT_BYTES
    );
}

/// The other computer listens no more here, so anything sent would end in a word
/// about that, as it does when every check is passed.
#[test]
fn each_check_comes_before_anything_is_sent() {
    type Change = fn(&Office);
    let cases: [(&str, Change); 7] = [
        ("Ask(NotSynced(Unreachable))", |_| ()),
        ("SyncOff", |office| office.air.set_enabled(false).unwrap()),
        ("NoRoom", |_| ()),
        ("Ask(Keys)", choose_set),
        ("Ask(KeysEnded)", |office| {
            choose_set(office);
            let set = key_sets::add(&office.air, &me("my-air"), "Other", &*office.clock).unwrap();
            let (air, clock) = (&office.air, &*office.clock);
            key_sets::set_room(air, &me("my-air"), ROOM, Some(&set), clock).unwrap();
            key_sets::remove(air, &me("my-air"), &set, clock).unwrap();
        }),
        ("Ask(NotChosen)", |office| {
            let own = office.air.member_id().unwrap();
            let clock = &*office.clock;
            let none = Fallback::None;
            agent_work::set_room(&office.air, &me("my-air"), ROOM, &own, none, clock).unwrap();
        }),
        ("Ask(NotLinked)", |office| {
            let link = office.air.kept_links().unwrap().remove(0).link;
            office.air.forget_link(&link.mac_id).unwrap();
        }),
    ];
    for (word, change) in cases {
        let mut office = Office::new(Does::Finishes);
        change(&office);
        drop(office.server.take());
        let here = AskHere {
            space: if word == "NoRoom" { "gone" } else { ROOM }.into(),
            text: Zeroizing::new(ASKED.into()),
            files: 0,
        };
        let refused = ask_by(&office.asks, &office.air, &me("my-air"), here, |room| {
            room == ROOM
        });
        assert_eq!(format!("{:?}", refused.unwrap_err()), word);
        assert!(office.asks.states().is_empty() && lock(&office.lead.texts).is_empty());
    }
}

/// A second press of the button while the first may still go on.
#[test]
fn the_same_request_is_not_asked_twice() {
    let office = Office::new(Does::Waits);
    let run = office.starts(1);
    let again = office.ask(ASKED);
    assert!(
        matches!(&again, Err(NotAsked::Ask(AskError::StillAsked(of))) if *of == run),
        "{again:?}"
    );
    assert_eq!(*lock(&office.lead.texts), [ASKED]);
    // Stopped and over, it may be asked for anew.
    office.asks.stop(&run).unwrap();
    office.settles(&run);
    let anew = office.ask(ASKED).unwrap();
    assert_ne!(anew, run);
    office.asks.stop(&anew).unwrap();
    office.settles(&anew);
}

/// The room may be deleted since, or the window in front may be private, which has
/// none.
#[test]
fn again_checks_the_room_first() {
    let mut office = Office::new(Does::Ends(|| RemoteEnd::ModelFailed));
    let run = office.ask(ASKED).unwrap();
    office.settles(&run);
    // Anything that is sent from here on ends in another word.
    drop(office.server.take());
    let again = |has_room: fn(&str) -> bool| {
        let me = me("my-air");
        ask::again_by(&office.asks, &office.air, &me, &run, has_room).unwrap_err()
    };
    let nothing_there = again(|_| false);
    assert!(
        matches!(nothing_there, NotAsked::NoRoom),
        "{nothing_there:?}"
    );
    assert!(matches!(
        again(|room| room == ROOM),
        NotAsked::Ask(AskError::NotSynced(Reach::Unreachable))
    ));
    office.air.set_enabled(false).unwrap();
    assert!(matches!(again(|_| true), NotAsked::SyncOff));
    let states = office.asks.states();
    assert_eq!((states.len(), states[0].attempt), (1, 1));
    assert_eq!(lock(&office.lead.texts).len(), 1);
}

#[test]
fn a_window_without_the_room_reads_no_result() {
    let office = Office::new(Does::Finishes);
    let run = office.ask(ASKED).unwrap();
    office.settles(&run);
    let read = |has_room: fn(&str) -> bool| ask::result_by(&office.asks, &run, has_room);
    assert!(matches!(read(|_| false), Err(NotAsked::NoRoom)));
    let found = read(|room| room == ROOM).unwrap().unwrap();
    assert_eq!(found.plain().as_str(), FOUND);
}

/// Nothing a screen reads shows either text in a log.
#[test]
fn no_answer_prints_the_request_or_the_result() {
    let office = Office::new(Does::Finishes);
    let run = office.ask(ASKED).unwrap();
    office.settles(&run);
    let now = crate::sync_runs::why::now_of(&office.asks.states()[0]);
    let found = ask::result_by(&office.asks, &run, |_| true).unwrap();
    let done = office.runs.for_others().unwrap();
    let shown = format!("{now:?} {found:?} {done:?}");
    assert!(!shown.contains(ASKED) && !shown.contains(FOUND), "{shown}");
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

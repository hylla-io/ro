//! Studio, a group's first computer, and Air, which joined it: two data folders
//! on disk, for the tests of both sides of a run and of the listener.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hushall::remote::{body_hash, Agent};
use hushall::run::{Ask, Limits, Ran, Ready, RunId, RunState, PROTOCOL};
use hushall::sim::SimClock;
use hushall::{Clock, DeviceId, Fallback, Household, Key, Record, Signer};
use serde_json::{json, Value};

use super::{RunClock, RunHost, RunKey, Work};
use crate::client::{PairingLink, SyncError};
use crate::household::first::found;
use crate::household::test_keeper::FakeKeeper;
use crate::household::{agent_work, answer, exchange_by, sign_message, Me, Reach};
use crate::sidecar::Sidecar;
use crate::wire::RunRequest;

pub(crate) const START_MS: u64 = 1_800_000_000_000;
/// The room all the work here is for.
pub(crate) const ROOM: &str = "work";

/// A simulated clock two threads may read, with or without a time that goes on
/// through sleep.
pub(crate) struct TestClock {
    clock: Mutex<SimClock>,
    goes_on: bool,
}

impl TestClock {
    pub(crate) fn new(goes_on: bool) -> Arc<Self> {
        Self::at(START_MS, goes_on)
    }

    pub(crate) fn at(wall_ms: u64, goes_on: bool) -> Arc<Self> {
        Arc::new(Self {
            clock: Mutex::new(SimClock::at(wall_ms)),
            goes_on,
        })
    }

    /// The wall clock is set back.
    pub(crate) fn back(&self, secs: u64) {
        let clock = self.clock.lock().unwrap();
        let wall_ms = clock.wall_ms() - secs * 1_000;
        clock.set_wall(wall_ms);
    }

    pub(crate) fn pass(&self, secs: u64) {
        self.clock.lock().unwrap().pass(Duration::from_secs(secs));
    }
}

impl Clock for TestClock {
    fn wall_ms(&self) -> u64 {
        self.clock.lock().unwrap().wall_ms()
    }
    fn mono(&self) -> Duration {
        self.clock.lock().unwrap().mono()
    }
    fn continuous(&self) -> Option<Duration> {
        let clock = self.clock.lock().unwrap();
        self.goes_on.then(|| clock.continuous()).flatten()
    }
}

/// An application that keeps what it is given and does nothing with it.
pub(crate) struct FakeHost {
    pub(crate) offers: Mutex<bool>,
    pub(crate) agent: Mutex<Agent>,
    pub(crate) works: Mutex<Vec<Work>>,
    stops: Mutex<Vec<RunKey>>,
    pub(crate) heard: Mutex<Vec<RunKey>>,
    /// The data folder it works in, and the rows that were on disk there each
    /// time work came.
    dir: std::path::PathBuf,
    pub(crate) rows_at_start: Mutex<Vec<Vec<String>>>,
}

impl FakeHost {
    pub(crate) fn new(dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            offers: Mutex::new(true),
            agent: Mutex::new(Agent::Ready),
            works: Mutex::default(),
            stops: Mutex::default(),
            heard: Mutex::default(),
            dir: dir.to_path_buf(),
            rows_at_start: Mutex::default(),
        })
    }

    /// The one piece of work it holds.
    pub(crate) fn take(&self) -> Work {
        let mut works = self.works.lock().unwrap();
        assert_eq!(works.len(), 1, "one piece of work");
        works.remove(0)
    }

    /// Every attempt it was told to stop, as often as it was.
    pub(crate) fn stopped(&self) -> Vec<RunKey> {
        self.stops.lock().unwrap().clone()
    }

    pub(crate) fn stops(&self) -> usize {
        self.stops.lock().unwrap().len()
    }
}

impl RunHost for FakeHost {
    fn offers(&self) -> bool {
        *self.offers.lock().unwrap()
    }
    fn agent(&self) -> Agent {
        *self.agent.lock().unwrap()
    }
    fn start(&self, work: Work) {
        self.rows_at_start
            .lock()
            .unwrap()
            .push(taken_rows(&self.dir));
        self.works.lock().unwrap().push(work);
    }
    fn stop(&self, run: &RunKey) {
        self.stops.lock().unwrap().push(run.clone());
    }
    fn heard(&self, run: &RunKey) {
        self.heard.lock().unwrap().push(run.clone());
    }
}

/// The rows of taken attempts, as another connection reads them.
pub(crate) fn taken_rows(dir: &Path) -> Vec<String> {
    let sidecar = Sidecar::open(dir).unwrap();
    let mut statement = sidecar
        .connection()
        .prepare("SELECT row FROM runs_taken ORDER BY rowid")
        .unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Runs `then` while an act of `stuck` does not come back.
pub(crate) fn while_an_act_hangs(stuck: &Work, then: impl FnOnce()) {
    std::thread::scope(|scope| {
        // Dropped at the end, also by a panic: then the act comes back.
        let (_hangs, comes_back) = std::sync::mpsc::channel::<()>();
        let (inside, is_inside) = std::sync::mpsc::channel();
        scope.spawn(move || {
            stuck.guard.act(|| {
                inside.send(()).unwrap();
                let _ = comes_back.recv();
            })
        });
        is_inside.recv().unwrap();
        then();
    });
}

/// Whether `act` comes back by itself.
pub(crate) fn comes_back<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    act: impl FnOnce() + Send + 'scope,
) -> bool {
    let (done, is_done) = std::sync::mpsc::channel();
    scope.spawn(move || {
        act();
        let _ = done.send(());
    });
    is_done.recv_timeout(Duration::from_secs(10)).is_ok()
}

pub(crate) fn me(name: &str) -> Me {
    Me {
        name: name.into(),
        kind: "mac".into(),
        listen: None,
    }
}

/// The word of a signed answer.
pub(crate) fn state_of(record: &Record) -> RunState {
    serde_json::from_value::<Ran>(record.value.clone())
        .unwrap()
        .state
}

pub(crate) struct Group {
    pub(crate) studio_dir: tempfile::TempDir,
    pub(crate) air_dir: tempfile::TempDir,
    pub(crate) studio: Sidecar,
    pub(crate) air: Sidecar,
    /// The device id Air was linked under on Studio.
    pub(crate) air_device: String,
    /// One time for both.
    pub(crate) clock: Arc<TestClock>,
}

impl Group {
    /// Air joined Studio, chose it for the room, and Studio lets it start work.
    pub(crate) fn new() -> Self {
        Self::by(TestClock::new(true))
    }

    /// [`Group::new`], with `clock`.
    pub(crate) fn by(clock: Arc<TestClock>) -> Self {
        let group = Self::joined(clock);
        group.choose_studio();
        group.allow_air(true);
        group.exchange();
        group
    }

    pub(crate) fn joined(clock: Arc<TestClock>) -> Self {
        let (studio_dir, air_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let studio = Sidecar::open(studio_dir.path()).unwrap();
        assert!(found(&studio, &FakeKeeper::default()).unwrap());
        let air = Sidecar::open(air_dir.path()).unwrap();
        let linked = studio.add_device("Air", 1).unwrap();
        studio.note_model(&linked.id, "Mac").unwrap();
        let link = PairingLink::new(
            studio.mac_id().unwrap(),
            linked.id.clone(),
            None,
            vec!["100.64.0.1".parse().unwrap()],
            crate::DEFAULT_PORT,
            &linked.secret,
        )
        .unwrap();
        air.keep_link(&link, 1).unwrap();
        let group = Self {
            studio_dir,
            air_dir,
            studio,
            air,
            air_device: linked.id,
            clock,
        };
        group.exchange();
        group
    }

    /// The room's work of Air goes to Studio, as Air's person chose.
    pub(crate) fn choose_studio(&self) {
        agent_work::set_room(
            &self.air,
            &me("Air"),
            ROOM,
            self.studio_id().as_str(),
            Fallback::None,
            &*self.clock,
        )
        .unwrap();
    }

    pub(crate) fn allow_air(&self, allowed: bool) {
        let air = self.air_id();
        agent_work::set_allowed(
            &self.studio,
            &me("Studio"),
            air.as_str(),
            allowed,
            &*self.clock,
        )
        .unwrap();
    }

    /// Studio's side of a household exchange.
    pub(crate) fn studio_answers(&self, body: &[u8]) -> Result<Vec<u8>, SyncError> {
        answer(
            &self.studio,
            &me("Studio"),
            &self.air_device,
            body,
            &*self.clock,
        )
        .map_err(|_| SyncError::MacFailed(400))
    }

    /// Air exchanges with Studio. Both know the same after it.
    pub(crate) fn exchange(&self) {
        self.clock.pass(1);
        let kept = self.air.kept_links().unwrap().remove(0);
        let reach = exchange_by(
            &self.air,
            &me("Air"),
            &kept,
            &*self.clock,
            &mut |body, _| self.studio_answers(body),
        );
        assert_eq!(reach.unwrap(), Reach::Ok);
    }

    /// `key` = `value` as `signer` writes it, on Studio.
    pub(crate) fn put(&self, signer: &Signer, key: Key, value: Value) {
        self.clock.pass(1);
        let mut household = Household::load(&self.studio).unwrap();
        let record = household
            .write_as(
                signer,
                &mut hushall::Hlc::default(),
                self.clock.wall_ms(),
                key,
                value,
            )
            .unwrap();
        hushall::Store::keep(&self.studio, &[record]).unwrap();
    }

    /// One more computer of the group, whose room's work goes to Studio, which
    /// lets it.
    pub(crate) fn mini(&self) -> Signer {
        let mini = hushall::testkit::signer("my-mini");
        let studio = Signer::of(self.studio.record_key().unwrap());
        let joined = Key::Device(mini.id().clone(), hushall::DeviceField::Joined);
        self.put(&studio, joined, json!({ "kind": "mac" }));
        let grant = Key::Grant {
            by: self.studio_id(),
            to: mini.id().clone(),
        };
        self.put(&studio, grant, json!(true));
        let runner = Key::Runner(agent_work::room_work(ROOM).unwrap()).own(mini.id());
        self.put(&mini, runner, json!(self.studio_id().as_str()));
        self.exchange();
        mini
    }

    pub(crate) fn studio_id(&self) -> DeviceId {
        DeviceId::new(self.studio.member_id().unwrap()).unwrap()
    }

    pub(crate) fn air_id(&self) -> DeviceId {
        DeviceId::new(self.air.member_id().unwrap()).unwrap()
    }

    /// A message Air signs, now.
    pub(crate) fn air_says(&self, key: Key, value: &impl serde::Serialize) -> Record {
        self.says(None, key, value)
    }

    /// A message signed by `signer`, or by Air.
    pub(crate) fn says(
        &self,
        signer: Option<&Signer>,
        key: Key,
        value: &impl serde::Serialize,
    ) -> Record {
        let mut trust = Household::load(&self.air).unwrap().trust().clone();
        if let Some(signer) = signer {
            trust.signer = Some(signer.clone());
        }
        // Two messages of one moment would be one contact.
        self.clock
            .clock
            .lock()
            .unwrap()
            .pass(Duration::from_millis(1));
        sign_message(
            &trust,
            &*self.clock,
            key,
            serde_json::to_value(value).unwrap(),
        )
        .unwrap()
    }

    /// Air's word to Studio that it is there.
    pub(crate) fn near(&self) -> Value {
        let key = Key::Near {
            from: self.air_id(),
            to: self.studio_id(),
        };
        json!(self.air_says(key, &true))
    }

    /// The key of what Air asks Studio about `run`.
    pub(crate) fn ask_key(&self, run: &str) -> Key {
        Key::Ask {
            asker: self.air_id(),
            runner: self.studio_id(),
            run: RunId::new(run).unwrap(),
        }
    }

    /// Air's request to Studio about `run`.
    pub(crate) fn request(&self, run: &str, ask: &Ask, text: Option<&str>) -> RunRequest {
        RunRequest::new(&self.air_says(self.ask_key(run), ask), text).unwrap()
    }

    pub(crate) fn clock(&self) -> Arc<RunClock> {
        self.clock.clone()
    }
}

pub(crate) fn prepare(attempt: u32, text: &str) -> Ask {
    Ask::Prepare {
        v: PROTOCOL,
        attempt,
        body_sha256: body_hash(text.as_bytes()),
    }
}

/// The start `ready` lets come, for the room's work.
pub(crate) fn start(ready: &Ready, text: &str, micro_usd: u64) -> hushall::run::Start {
    hushall::run::Start {
        v: PROTOCOL,
        attempt: ready.attempt,
        thing: agent_work::room_work(ROOM).unwrap(),
        kind: "chat".into(),
        body_sha256: body_hash(text.as_bytes()),
        limits: Limits {
            micro_usd,
            end_ms: 20 * 60 * 1_000,
        },
        token: ready.token.clone(),
        times: ready.times,
    }
}

//! One household member as a process: its household listener, its control
//! listener, and the threads that exchange with its peers and follow the
//! runs it asked for.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use hushall::introduce::{self, Introduction};
use hushall::remote::{
    self, body_hash, Agent, Answer, Asked, Contact, Desk, Heard, Here, Host, Keys, Row, Terms,
    MAX_RUN_MICRO_USD,
};
use hushall::run::{Ran, RunId, RunState, Stop, PROTOCOL};
use hushall::{
    choose, key_of_code, run, Ask, Choice, Chosen, Clock, Corrected, DeviceId, ExchangeError,
    Household, Key, Live, Member, NoRunner, PublicKey, Record, RecordKey, Root, Seen, Signer,
    Stamp, Thing, Transport, TransportError, Trust, Unavailable, Why, EXCHANGE_PATH,
    MAX_MESSAGE_BYTES,
};
use hushall_http::{Handler, HttpTransport, Limits, Listener, PeerRule, Refusal, Secrets, Wire};
use serde::Deserialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::clock::{real_ms, NodeClock};
use crate::runner::Attempt;
use crate::store::{FileLedger, FileStore};
use crate::{BENCH_ID, INTRODUCTIONS_PATH, NEAR_PATH, PING_PATH, RUN_ASK_PATH, SCHEME};

/// How a node runs.
#[derive(Clone, Debug)]
pub struct Config {
    /// Its name, for the bench's logs. Its id in the household is its
    /// record key ([`DeviceId::of_key`]), never this.
    pub name: String,
    /// Where it serves the household; None for a device that only calls
    /// (a phone).
    pub listen: Option<SocketAddr>,
    /// Where it takes commands; a loopback address.
    pub control: SocketAddr,
    /// Its folder.
    pub state: PathBuf,
    /// How far its wall clock is set off.
    pub clock_offset_ms: i64,
    /// The times of the runs others ask this node for.
    pub terms: Terms,
    /// The time between two steps of a run.
    pub step: Duration,
    /// How often it exchanges with its peers and asks after its runs.
    pub tick: Duration,
    /// How long a call may take.
    pub call_timeout: Duration,
    /// How long a liveness probe may take.
    pub probe_timeout: Duration,
    /// What it says it can do.
    pub abilities: Vec<String>,
    /// Whom it speaks to and serves.
    pub rule: PeerRule,
    /// Where its peers listen.
    pub peers: Vec<(DeviceId, String)>,
}

/// The secret shared with each device.
#[derive(Default)]
pub struct PairSecrets(Mutex<BTreeMap<DeviceId, Zeroizing<Vec<u8>>>>);

impl PairSecrets {
    /// Shares `secret` with `device`.
    pub fn set(&self, device: DeviceId, secret: Vec<u8>) {
        lock(&self.0).insert(device, Zeroizing::new(secret));
    }

    /// Forgets the secret shared with `device`.
    pub fn remove(&self, device: &DeviceId) {
        lock(&self.0).remove(device);
    }

    /// Forgets every secret.
    pub fn clear(&self) {
        lock(&self.0).clear();
    }

    /// The devices it shares a secret with.
    pub fn devices(&self) -> Vec<DeviceId> {
        lock(&self.0).keys().cloned().collect()
    }
}

impl Secrets for PairSecrets {
    fn secret(&self, device: &DeviceId) -> Option<Zeroizing<Vec<u8>>> {
        lock(&self.0).get(device).cloned()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The wire of a node: the bench's scheme, with connections enough for
/// every node of a bench on one address, and room for the largest exchange
/// message.
pub fn wire(rule: PeerRule) -> Wire {
    Wire {
        scheme: SCHEME,
        rule,
        limits: Limits {
            max_body: MAX_MESSAGE_BYTES,
            io_timeout: Duration::from_secs(5),
            deadline: Duration::from_secs(10),
            max_connections: 64,
            max_per_peer: 32,
            ..Limits::default()
        },
    }
}

/// One attempt of a run on this computer, by asker, run and attempt.
type RunKey = (DeviceId, RunId, u32);

/// What the bench reads of one. What an asker is told is the row in the
/// ledger, never this.
#[derive(Debug)]
struct RunLog {
    attempt: Arc<Mutex<Attempt>>,
    state: RunState,
    steps_real_ms: Vec<u64>,
}

/// One run this device asked for, as it follows it.
#[derive(Debug)]
struct Follow {
    thing: Thing,
    needs: BTreeSet<String>,
    count: u64,
    limits: run::Limits,
    /// The last attempt begun; 0 before the first.
    attempt: u32,
    on: DeviceId,
    /// Its first attempt is on its way out: nobody else acts on it.
    asking: bool,
    /// What the runner said, and how long this device must wait without its
    /// word. None while the run is on this device itself.
    asked: Option<Asked>,
    latest: Option<RunState>,
    history: Vec<(u32, DeviceId)>,
    /// How each attempt ended, as this device learned it.
    ended: Vec<(u32, RunState)>,
    passed: Vec<(DeviceId, String)>,
    waiting: Option<String>,
    /// The person stopped it: it never starts again.
    stopping: bool,
    /// It never starts again.
    finished: bool,
}

/// What a node keeps of the runs others asked for: its rows on disk, and what
/// is in memory only. One lock holds both, so one ask is dealt with at a time.
struct Office {
    ledger: FileLedger,
    desk: Desk,
}

/// The node's own settings for work others ask of it.
struct Settings {
    limits: BTreeMap<DeviceId, u64>,
}

impl Host for Settings {
    fn keys(&self, _: &Thing) -> Keys {
        Keys::Here
    }
    fn agent(&self) -> Agent {
        Agent::Ready
    }
    fn day_limit(&self, asker: &DeviceId) -> u64 {
        self.limits.get(asker).copied().unwrap_or(MAX_RUN_MICRO_USD)
    }
}

#[derive(Debug, Default)]
struct Stats {
    /// The peers a call of this node went through to: what its transport
    /// holds for each is what their signed clocks said, 0 when they agree.
    heard: BTreeSet<DeviceId>,
    held_back: usize,
    refused: usize,
    unreadable: usize,
    /// Asks that got no answer ([`Answer::Silent`]).
    unanswered: usize,
    exchanges: BTreeMap<DeviceId, String>,
    /// Refused records by why, as the core words it.
    refused_why: BTreeMap<String, usize>,
}

impl Stats {
    fn count(&mut self, done: &hushall::Exchanged) {
        self.held_back += done.held_back;
        self.refused += done.refused.len();
        self.unreadable += done.unreadable;
        for (_, why) in &done.refused {
            *self.refused_why.entry(format!("{why:?}")).or_default() += 1;
        }
    }
}

/// Who a node is now: its id, which is its key, what it signs with, and
/// the transport that speaks as it. Starting over makes all three new.
struct Identity {
    me: DeviceId,
    signer: Signer,
    transport: Arc<HttpTransport>,
}

struct Inner {
    /// Itself, for the listener it binds again after going offline.
    this: Weak<Inner>,
    config: Config,
    identity: Mutex<Identity>,
    clock: Arc<NodeClock>,
    member: Mutex<Member>,
    store: FileStore,
    secrets: Arc<PairSecrets>,
    offline: AtomicBool,
    listener: Mutex<Option<Listener>>,
    bound: Option<SocketAddr>,
    runs: Mutex<BTreeMap<RunKey, RunLog>>,
    /// Whoever takes an ask, or notes an end, holds it throughout.
    office: Mutex<Office>,
    settings: Mutex<Settings>,
    /// The answer to the next start it sends is lost on the way.
    lose_answer: AtomicBool,
    /// Devices this one can neither call nor be called by, as when one path
    /// of a network is down.
    cut: Mutex<BTreeSet<DeviceId>>,
    asks: Mutex<BTreeMap<RunId, Follow>>,
    stats: Mutex<Stats>,
    /// The introductions this device made, waiting for each side to call.
    outbox: Mutex<BTreeMap<DeviceId, Vec<Introduction>>>,
    /// The devices it was introduced to: the introduction and who made it.
    introduced: Mutex<BTreeMap<DeviceId, (String, DeviceId)>>,
}

/// A running node.
pub struct Node {
    inner: Arc<Inner>,
    control: Listener,
}

/// The control key's file in the state folder.
pub const CONTROL_KEY_FILE: &str = "control.key";
/// The control address's file in the state folder.
pub const CONTROL_ADDR_FILE: &str = "control.addr";

impl Node {
    /// Starts a node: loads its household, binds its listeners and starts
    /// its threads. The control key is written to its state folder.
    pub fn start(config: Config) -> std::io::Result<Self> {
        let store = FileStore::open(&config.state)?;
        let signer = signer_of(store.record_key()?)?;
        let me = signer.id().clone();
        let household = store.load(trust(store.root()?, &signer))?;
        let mut ledger = FileLedger::open(&config.state)?;
        remote::restarted(&mut ledger)?;
        let clock = Arc::new(NodeClock::new(config.clock_offset_ms));
        let secrets = Arc::new(PairSecrets::default());
        let transport = Arc::new(transport_of(me.clone(), config.rule, &secrets, &clock));
        for (peer, address) in &config.peers {
            transport.set_addresses(peer.clone(), vec![address.clone()]);
        }
        let inner = Arc::new_cyclic(|weak: &Weak<Inner>| {
            let listener = config.listen.and_then(|addr| {
                bind_household(addr, weak.clone(), &config, &secrets, &clock).ok()
            });
            let bound = listener.as_ref().map(Listener::local_addr);
            Inner {
                this: weak.clone(),
                identity: Mutex::new(Identity {
                    me: me.clone(),
                    signer,
                    transport,
                }),
                member: Mutex::new(Member::new(me, household)),
                config: config.clone(),
                clock: Arc::clone(&clock),
                store,
                secrets: Arc::clone(&secrets),
                offline: AtomicBool::new(false),
                listener: Mutex::new(listener),
                bound,
                runs: Mutex::new(BTreeMap::new()),
                office: Mutex::new(Office {
                    ledger,
                    desk: Desk::default(),
                }),
                settings: Mutex::new(Settings {
                    limits: BTreeMap::new(),
                }),
                lose_answer: AtomicBool::new(false),
                cut: Mutex::new(BTreeSet::new()),
                asks: Mutex::new(BTreeMap::new()),
                stats: Mutex::new(Stats::default()),
                outbox: Mutex::new(BTreeMap::new()),
                introduced: Mutex::new(BTreeMap::new()),
            }
        });
        if config.listen.is_some() && inner.bound.is_none() {
            return Err(std::io::Error::other(
                "cannot listen on the household address",
            ));
        }
        let key = hushall_auth::random_bytes::<32>()
            .map_err(|_| std::io::Error::other("no random numbers"))?;
        let control_secrets = Arc::new(PairSecrets::default());
        control_secrets.set(bench_id(), key.to_vec());
        let weak = Arc::downgrade(&inner);
        let handler: Handler = Arc::new(move |from, path, body| {
            let inner = weak
                .upgrade()
                .ok_or_else(|| Refusal::new(503, "stopping"))?;
            inner.control(from, path, body)
        });
        let control = Listener::bind(
            config.control,
            wire(PeerRule::TailnetOrLoopback),
            control_secrets,
            Arc::clone(&clock) as hushall_http::SharedClock,
            handler,
        )?;
        write_private(
            &config.state.join(CONTROL_KEY_FILE),
            hushall_auth::b64(&key).as_bytes(),
        )?;
        std::fs::write(
            config.state.join(CONTROL_ADDR_FILE),
            control.local_addr().to_string(),
        )?;
        for (name, work) in [
            ("hushall-exchange", Inner::exchange_all as fn(&Inner)),
            ("hushall-follow", Inner::follow_all),
        ] {
            let weak = Arc::downgrade(&inner);
            let tick = config.tick;
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || loop {
                    std::thread::sleep(tick);
                    match weak.upgrade() {
                        Some(inner) => work(&inner),
                        None => break,
                    }
                })?;
        }
        Ok(Self { inner, control })
    }

    /// Where it serves the household.
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.inner.bound
    }

    /// Where it takes commands.
    pub fn control_addr(&self) -> SocketAddr {
        self.control.local_addr()
    }
}

/// The id the control caller signs as.
pub fn bench_id() -> DeviceId {
    DeviceId::new(BENCH_ID).unwrap_or_else(|_| unreachable!("a fixed valid id"))
}

/// The signer of a record key: its id is the key itself.
pub fn signer_of(key: RecordKey) -> std::io::Result<Signer> {
    let public = PublicKey::from_bytes(&key.public())
        .ok_or_else(|| std::io::Error::other("a record key of the wrong length"))?;
    Ok(Signer::new(DeviceId::of_key(&public), key))
}

/// The transport that speaks as `me`.
fn transport_of(
    me: DeviceId,
    rule: PeerRule,
    secrets: &Arc<PairSecrets>,
    clock: &Arc<NodeClock>,
) -> HttpTransport {
    HttpTransport::new(
        me,
        wire(rule),
        Arc::clone(secrets) as Arc<dyn Secrets>,
        Arc::clone(clock) as hushall_http::SharedClock,
    )
}

/// What a node trusts: the household's first computer, once the bench told
/// it, and its own key to sign with.
fn trust(root: Option<Root>, signer: &Signer) -> Trust {
    Trust {
        label: SCHEME.record_label,
        root,
        signer: Some(signer.clone()),
        families: &[],
        guarded: &[],
        heavy: &[],
    }
}

pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, bytes)
}

fn bind_household(
    addr: SocketAddr,
    weak: Weak<Inner>,
    config: &Config,
    secrets: &Arc<PairSecrets>,
    clock: &Arc<NodeClock>,
) -> std::io::Result<Listener> {
    let handler: Handler = Arc::new(move |from, path, body| {
        let inner = weak
            .upgrade()
            .ok_or_else(|| Refusal::new(503, "stopping"))?;
        inner.serve(from, path, body)
    });
    Listener::bind(
        addr,
        wire(config.rule),
        Arc::clone(secrets) as Arc<dyn Secrets>,
        Arc::clone(clock) as hushall_http::SharedClock,
        handler,
    )
}

fn bad(error: impl std::fmt::Display) -> Refusal {
    Refusal::new(400, error.to_string())
}

fn parse<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, Refusal> {
    serde_json::from_slice(body).map_err(bad)
}

fn ok(value: &Value) -> Result<Vec<u8>, Refusal> {
    Ok(value.to_string().into_bytes())
}

fn unavailable(why: &Unavailable) -> String {
    match why {
        Unavailable::Unknown => "unknown".into(),
        Unavailable::Removed => "removed".into(),
        Unavailable::Down => "down".into(),
        Unavailable::NotHeard => "not heard".into(),
        Unavailable::NotAllowed => "not allowed".into(),
        Unavailable::NotSent => "not sent to".into(),
        Unavailable::Missing(need) => format!("missing {need}"),
    }
}

fn no_runner(why: &NoRunner) -> String {
    match why {
        NoRunner::AskerUnknown => "this device is not in the household".into(),
        NoRunner::AskerRemoved => "this device was removed".into(),
        NoRunner::Unassigned => "nothing names a runner".into(),
        NoRunner::NoneAvailable { tried, waits } => {
            let tried: Vec<String> = tried
                .iter()
                .map(|(device, why)| format!("{device} {}", unavailable(why)))
                .collect();
            let waits = if *waits {
                ", it waits for its runner"
            } else {
                ""
            };
            format!("no computer is free ({}){waits}", tried.join(", "))
        }
    }
}

/// The text of the bench's work: how far to count.
fn text_of(count: u64) -> String {
    json!({ "count": count }).to_string()
}

fn word(state: &RunState) -> String {
    serde_json::to_string(state).unwrap_or_default()
}

fn transport_error(error: &TransportError) -> String {
    error.to_string()
}

/// What a runner is asked: the signed ask, and the text a start binds.
#[derive(Deserialize)]
struct AskBody {
    ask: Record,
    #[serde(default)]
    text: String,
}

/// The answer: the runner's signed word.
#[derive(Deserialize)]
struct RanBody {
    ran: Record,
}

/// One device's signed word that it is there, and the other's in answer.
#[derive(Deserialize)]
struct NearBody {
    near: Record,
}

/// Records a lying member sends: each stamped `by` whoever it names,
/// `shift_ms` from now, and signed with the liar's own key.
#[derive(Deserialize)]
struct Lie {
    peer: DeviceId,
    records: Vec<Told>,
}

#[derive(Deserialize)]
struct Told {
    key: String,
    value: Value,
    by: DeviceId,
    #[serde(default)]
    shift_ms: i64,
}

/// An ask a bench has a node sign, honest or not.
#[derive(Deserialize)]
struct Forged {
    to: DeviceId,
    run: RunId,
    /// The ask itself.
    value: Value,
    /// The text it binds: its hash goes into the value.
    #[serde(default)]
    text: Option<String>,
    /// In whose name; the node's own when it does not say.
    #[serde(default)]
    asker: Option<DeviceId>,
    #[serde(default)]
    shift_ms: i64,
    /// Another household's root, to sign for that one.
    #[serde(default)]
    root: Option<Root>,
}

#[derive(Deserialize)]
struct AskCommand {
    run_id: RunId,
    thing: Thing,
    #[serde(default)]
    needs: BTreeSet<String>,
    count: u64,
    /// What it allows: the node's own run end and a third of the most money
    /// one attempt may take, unless it says.
    #[serde(default)]
    end_ms: Option<u64>,
    #[serde(default)]
    micro_usd: Option<u64>,
    /// Start on this computer, without choosing.
    #[serde(default)]
    to: Option<DeviceId>,
}

/// The clock a node stamps its household records by, and takes in others'
/// by: its own, with the wall clock moved by the correction over the
/// offsets, in seconds, that signed clock answers taught it, one for each
/// peer it has heard from. Leases keep reading its own clock.
pub fn household_clock<C: Clock>(
    clock: C,
    learned_secs: impl IntoIterator<Item = i64>,
) -> Corrected<C> {
    let offsets_ms = learned_secs
        .into_iter()
        .map(|secs| secs.saturating_mul(1_000));
    Corrected::new(clock, hushall::correction(offsets_ms))
}

/// A short, stable digest of a household: equal households give equal
/// digests on every device.
pub fn digest(household: &Household) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for record in household.records() {
        for byte in serde_json::to_vec(record).unwrap_or_default() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

impl Inner {
    fn me(&self) -> DeviceId {
        lock(&self.identity).me.clone()
    }

    fn signer(&self) -> Signer {
        lock(&self.identity).signer.clone()
    }

    fn transport(&self) -> Arc<HttpTransport> {
        Arc::clone(&lock(&self.identity).transport)
    }

    /// The clock its household records are stamped and taken in by:
    /// corrected by what the peers it heard from said.
    fn household_clock(&self) -> Corrected<&NodeClock> {
        let heard: Vec<DeviceId> = lock(&self.stats).heard.iter().cloned().collect();
        let transport = self.transport();
        household_clock(
            &*self.clock,
            heard.iter().map(|peer| transport.clock_offset(peer)),
        )
    }

    fn household(&self) -> Household {
        lock(&self.member).household().clone()
    }

    fn save(&self, member: &Member) {
        let root = member.household().trust().root.as_ref();
        let kept = root.map_or(Ok(()), |root| self.store.set_root(root));
        if let Err(error) = kept.and_then(|()| self.store.save(member.household())) {
            lock(&self.stats)
                .exchanges
                .insert(self.me(), format!("cannot save: {error}"));
        }
        // A device gone for good (removed, or left) loses every link: its
        // secret, its address, the introductions made to it or of it.
        let household = member.household();
        let transport = self.transport();
        for gone in household.gone() {
            self.secrets.remove(&gone.id);
            transport.set_addresses(gone.id, Vec::new());
        }
        lock(&self.introduced)
            .retain(|with, (_, by)| !household.is_removed(with) && !household.is_removed(by));
        lock(&self.outbox).retain(|to, waiting| {
            waiting.retain(|introduction| !household.is_removed(&introduction.with));
            !household.is_removed(to)
        });
    }

    /// Introduces `a` and `b`, which both share a secret with this device:
    /// a new secret for the two, sealed for each, waits for each to collect.
    fn introduce(&self, a: &DeviceId, b: &DeviceId) -> Result<String, String> {
        let me = self.me();
        if a == b || *a == me || *b == me {
            return Err("an introduction is of two other devices".into());
        }
        let id = hushall_auth::new_id().map_err(|e| e.to_string())?;
        let secret = Zeroizing::new(hushall_auth::random_bytes::<32>().map_err(|e| e.to_string())?);
        let mut made = Vec::new();
        for (to, with) in [(a, b), (b, a)] {
            let key = self
                .secrets
                .secret(to)
                .ok_or_else(|| format!("no secret shared with {to}"))?;
            let label = introduce::seal_label(&id, to, with);
            let sealed =
                hushall_auth::seal(&key, &label, secret.as_slice()).map_err(|e| e.to_string())?;
            made.push((
                to.clone(),
                Introduction {
                    id: id.clone(),
                    with: with.clone(),
                    by: me.clone(),
                    sealed: hushall_auth::b64(&sealed),
                },
            ));
        }
        let mut outbox = lock(&self.outbox);
        for (to, introduction) in made {
            outbox.entry(to).or_default().push(introduction);
        }
        Ok(id)
    }

    /// Asks `from` for the introductions waiting for this device, and takes
    /// those [`introduce::check`] allows and that open. Returns how many.
    fn collect(&self, from: &DeviceId) -> Result<usize, String> {
        let have: Vec<String> = lock(&self.introduced)
            .values()
            .filter(|(_, by)| by == from)
            .map(|(id, _)| id.clone())
            .collect();
        let body = serde_json::to_vec(&json!({ "have": have })).map_err(|e| e.to_string())?;
        let answer = self
            .call(from, INTRODUCTIONS_PATH, &body, self.config.call_timeout)
            .map_err(|error| transport_error(&error))?;
        let waiting: Vec<Introduction> =
            serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
        let key = self
            .secrets
            .secret(from)
            .ok_or_else(|| format!("no secret shared with {from}"))?;
        let household = self.household();
        let me = self.me();
        let mut taken = 0;
        for introduction in waiting.iter().take(introduce::MAX_INTRODUCTIONS) {
            if introduce::check(&household, &me, from, introduction).is_err() {
                continue;
            }
            let label = introduce::seal_label(&introduction.id, &me, &introduction.with);
            let Some(secret) = hushall_auth::unb64(&introduction.sealed)
                .and_then(|sealed| hushall_auth::open(&key, &label, &sealed))
            else {
                continue;
            };
            self.secrets.set(introduction.with.clone(), secret.to_vec());
            lock(&self.introduced).insert(
                introduction.with.clone(),
                (introduction.id.clone(), from.clone()),
            );
            taken += 1;
        }
        Ok(taken)
    }

    /// A call to another device, unless this one is offline.
    fn call(
        &self,
        to: &DeviceId,
        path: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, TransportError> {
        if self.offline.load(Ordering::Acquire) || lock(&self.cut).contains(to) {
            return Err(TransportError::Unreachable);
        }
        let answer = self.transport().call(to, path, body, timeout)?;
        // Cut off while the call was on its way: its answer never came.
        if self.offline.load(Ordering::Acquire) {
            return Err(TransportError::Unreachable);
        }
        lock(&self.stats).heard.insert(to.clone());
        Ok(answer)
    }

    /// The runner's side of a message: `act` with what it keeps of runs and
    /// what it knows now.
    fn as_runner<T>(&self, act: impl FnOnce(&mut Office, &Here<'_>) -> T) -> T {
        let (household, me) = (self.household(), self.me());
        let now_ms = self.household_clock().wall_ms();
        let mut office = lock(&self.office);
        let settings = lock(&self.settings);
        let here = Here {
            household: &household,
            me: &me,
            clock: &*self.clock,
            now_ms,
            terms: &self.config.terms,
            host: &*settings,
        };
        act(&mut office, &here)
    }

    /// Takes in `record` as a contact, which the runs of others here live by,
    /// when it is one ([`Desk::contact`]). The secret of the link it came over
    /// proves none: whoever introduced the two knows it.
    fn heard(&self, record: &Record) -> Option<Contact> {
        let contact = self.as_runner(|office, here| office.desk.contact(here, record))?;
        self.heard_from(&contact);
        Some(contact)
    }

    fn heard_from(&self, contact: &Contact) {
        let attempts: Vec<Arc<Mutex<Attempt>>> = lock(&self.runs)
            .values()
            .filter(|log| !log.state.is_over())
            .map(|log| Arc::clone(&log.attempt))
            .collect();
        if attempts.is_empty() {
            return;
        }
        let household = self.household();
        for attempt in attempts {
            lock(&attempt).heard(&*self.clock, &household, contact);
        }
    }

    /// This device's signed word to `to` that it is there.
    fn near(&self, to: &DeviceId) -> Result<Value, String> {
        let key = Key::Near {
            from: self.me(),
            to: to.clone(),
        };
        let near = self.sign_message(None, key, json!(true), 0)?;
        Ok(json!({ "near": near }))
    }

    /// Tells `peer` that this device is there, and hears the same of it.
    fn greet(&self, peer: &DeviceId) -> Result<(), String> {
        let word = self.near(peer)?.to_string();
        let answer = self
            .call(peer, NEAR_PATH, word.as_bytes(), self.config.call_timeout)
            .map_err(|error| transport_error(&error))?;
        let answer: NearBody = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
        self.heard(&answer.near);
        Ok(())
    }

    /// The household paths.
    fn serve(&self, from: &DeviceId, path: &str, body: &[u8]) -> Result<Vec<u8>, Refusal> {
        // A request taken in just before the cut is not acted on after it.
        if self.offline.load(Ordering::Acquire) || lock(&self.cut).contains(from) {
            return Err(Refusal::new(503, "this device is offline"));
        }
        if lock(&self.member).household().is_removed(from) {
            return Err(Refusal::new(403, "that device was removed"));
        }
        match path {
            EXCHANGE_PATH => {
                let clock = self.household_clock();
                let mut member = lock(&self.member);
                let answered = member.answer(&clock, from, body);
                match answered {
                    Ok((answer, done)) => {
                        if !done.kept.is_empty() || done.root.is_some() {
                            self.save(&member);
                        }
                        lock(&self.stats).count(&done);
                        Ok(answer)
                    }
                    Err(ExchangeError::Removed) => {
                        Err(Refusal::new(403, "that device was removed"))
                    }
                    Err(error) => Err(bad(error)),
                }
            }
            PING_PATH => ok(&json!({ "abilities": self.config.abilities })),
            INTRODUCTIONS_PATH => {
                #[derive(Deserialize)]
                struct Have {
                    have: Vec<String>,
                }
                let have: Have = parse(body)?;
                let waiting: Vec<Introduction> = lock(&self.outbox)
                    .get(from)
                    .map(|waiting| {
                        waiting
                            .iter()
                            .filter(|introduction| !have.have.contains(&introduction.id))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                ok(&json!(waiting))
            }
            RUN_ASK_PATH => {
                let body: AskBody = parse(body)?;
                self.take_ask(from, body)
            }
            NEAR_PATH => {
                let word: NearBody = parse(body)?;
                // Its own word goes only to a device whose word counted, never
                // to whoever just holds the secret of the link.
                let contact = self
                    .heard(&word.near)
                    .filter(|contact| contact.device() == from)
                    .ok_or_else(|| Refusal::new(409, "not taken"))?;
                let back = self.near(contact.device());
                ok(&back.map_err(|e| Refusal::new(500, e))?)
            }
            _ => Err(Refusal::new(404, "no such path")),
        }
    }

    /// `key` = `value` signed as this device's message, now, in the
    /// household `root` begins (its own, but for a bench's forgery).
    fn sign_message(
        &self,
        root: Option<&Root>,
        key: Key,
        value: Value,
        shift_ms: i64,
    ) -> Result<Record, String> {
        let household = self.household();
        let root = root
            .or(household.trust().root.as_ref())
            .ok_or("no household yet")?;
        let signer = self.signer();
        let at = Stamp {
            wall_ms: self
                .household_clock()
                .wall_ms()
                .saturating_add_signed(shift_ms),
            n: 0,
            by: signer.id().clone(),
        };
        Ok(signer.sign(SCHEME.record_label, root.id(), key, value, at))
    }

    /// What this runner says, to the device that asked.
    fn sign_ran(
        &self,
        asker: &DeviceId,
        run: &RunId,
        says: &impl serde::Serialize,
    ) -> Result<Vec<u8>, Refusal> {
        let key = Key::Ran {
            runner: self.me(),
            asker: asker.clone(),
            run: run.clone(),
        };
        let fail = |why: String| Refusal::new(500, why);
        let value = serde_json::to_value(says).map_err(|e| fail(e.to_string()))?;
        let ran = self.sign_message(None, key, value, 0).map_err(fail)?;
        ok(&json!({ "ran": ran }))
    }

    fn sign_row(&self, row: &Row) -> Result<Vec<u8>, Refusal> {
        self.sign_ran(&row.asker, &row.run, &row.ran())
    }

    /// An ask that came over the link bound to `from`: every check is the
    /// core's ([`remote::take`]).
    fn take_ask(&self, from: &DeviceId, body: AskBody) -> Result<Vec<u8>, Refusal> {
        self.heard(&body.ask);
        let answer = self
            .as_runner(|office, here| {
                let Office { ledger, desk } = office;
                remote::take(ledger, desk, here, from, &body.ask, body.text.as_bytes())
            })
            .map_err(|e| Refusal::new(500, e.to_string()))?;
        match answer {
            Answer::Ready(ready) => match &body.ask.key {
                Key::Ask { run, .. } => self.sign_ran(from, run, &ready),
                _ => Err(Refusal::new(500, "not an ask")),
            },
            // A run here makes no result, so there is no text to give or drop.
            Answer::Tell(row) | Answer::Give(row) | Answer::Heard(row) => self.sign_row(&row),
            Answer::Start(started) => {
                let count = serde_json::from_str::<Value>(&body.text)
                    .ok()
                    .and_then(|text| text["count"].as_u64())
                    .unwrap_or(10);
                let row = started.row;
                let attempt = Attempt::remote(started.hold, row.reserved, count);
                let key = (row.asker.clone(), row.run.clone(), row.attempt);
                if let Err(error) = self.begin(key.clone(), attempt) {
                    self.note_end(&key, RunState::Failed(error.to_string()), 0);
                }
                self.sign_row(&row)
            }
            // Its hold knows already, and no step of this runner is long
            // enough to cut short.
            Answer::Stop(row) => self.sign_row(&row),
            Answer::Silent => {
                lock(&self.stats).unanswered += 1;
                Err(Refusal::new(409, "not taken"))
            }
        }
    }

    /// Stops an attempt here before its next step.
    fn cancel(&self, key: &RunKey) {
        let attempt = lock(&self.runs)
            .get(key)
            .map(|log| Arc::clone(&log.attempt));
        if let Some(attempt) = attempt {
            lock(&attempt).cancel();
        }
    }

    /// Runs `attempt` on a thread of its own.
    fn begin(&self, key: RunKey, attempt: Attempt) -> std::io::Result<()> {
        let log = RunLog {
            attempt: Arc::new(Mutex::new(attempt)),
            state: RunState::Running,
            steps_real_ms: Vec::new(),
        };
        lock(&self.runs).insert(key.clone(), log);
        let (weak, step) = (self.this.clone(), self.config.step);
        std::thread::Builder::new()
            .name("hushall-run".into())
            .spawn(move || loop {
                std::thread::sleep(step);
                match weak.upgrade() {
                    Some(inner) if inner.step(&key) => {}
                    _ => break,
                }
            })
            .map(|_| ())
    }

    /// One step of an attempt here; false when there is none after it.
    fn step(&self, key: &RunKey) -> bool {
        let attempt = lock(&self.runs)
            .get(key)
            .map(|log| Arc::clone(&log.attempt));
        let Some(attempt) = attempt else {
            return false;
        };
        let household = self.household();
        // When the step begins: a process stopped inside one is not a step
        // after it wakes.
        let began = real_ms();
        let (state, spent) = {
            let mut attempt = lock(&attempt);
            (attempt.step(&*self.clock, &household), attempt.spent())
        };
        let over = state.is_over();
        if over && key.0 != self.me() {
            self.note_end(key, state.clone(), spent);
        }
        if let Some(log) = lock(&self.runs).get_mut(key) {
            if matches!(state, RunState::Running | RunState::Done) {
                log.steps_real_ms.push(began);
            }
            log.state = state;
        }
        !over
    }

    /// Notes how an attempt asked for by another device ended. The asker is
    /// told what is on disk; an end that cannot be kept now is kept later
    /// ([`remote::settle`]).
    fn note_end(&self, (asker, run, attempt): &RunKey, state: RunState, spent: u64) {
        let Office { ledger, desk } = &mut *lock(&self.office);
        let at = (asker, run, *attempt);
        remote::end(ledger, desk, at, state, Some(spent), None).ok();
    }

    /// What each computer is now, as this one can tell: it asks each in
    /// turn at once, each for at most the probe time.
    fn liveness(&self, household: &Household) -> BTreeMap<DeviceId, Live> {
        let me = self.me();
        let others: Vec<DeviceId> = household
            .devices()
            .into_iter()
            .map(|device| device.id)
            .filter(|id| *id != me)
            .collect();
        let mut live: BTreeMap<DeviceId, Live> = std::thread::scope(|scope| {
            let probes: Vec<_> = others
                .iter()
                .map(|device| {
                    scope.spawn(move || {
                        let answer = self.call(device, PING_PATH, b"{}", self.config.probe_timeout);
                        let has = answer.ok().and_then(|bytes| {
                            let value: Value = serde_json::from_slice(&bytes).ok()?;
                            serde_json::from_value::<BTreeSet<String>>(
                                value.get("abilities")?.clone(),
                            )
                            .ok()
                        });
                        (device.clone(), has.map_or(Live::Down, Live::Up))
                    })
                })
                .collect();
            probes
                .into_iter()
                .filter_map(|probe| probe.join().ok())
                .collect()
        });
        live.insert(
            me,
            Live::Up(self.config.abilities.iter().cloned().collect()),
        );
        live
    }

    /// The computer that serves `thing` now.
    fn choose_for(&self, thing: &Thing, needs: &BTreeSet<String>) -> Result<Chosen, String> {
        let household = self.household();
        let live = self.liveness(&household);
        let me = self.me();
        choose(
            &household,
            Ask {
                thing,
                asker: &me,
                needs,
            },
            &live,
        )
        .map_err(|why| no_runner(&why))
    }

    /// Sends `ask` to `on` and returns the signed word it answers with.
    fn send_ask(&self, on: &DeviceId, ask: &Record, text: &str) -> Result<Record, TransportError> {
        let body = json!({ "ask": ask, "text": text }).to_string();
        let answer = self.call(on, RUN_ASK_PATH, body.as_bytes(), self.config.call_timeout)?;
        serde_json::from_slice::<RanBody>(&answer)
            .map(|body| body.ran)
            .map_err(|_| TransportError::TimedOut)
            .inspect(|ran| {
                self.heard(ran);
            })
    }

    /// This device's ask to `on` about `run`, signed.
    fn sign_ask(&self, on: &DeviceId, run: &RunId, ask: &run::Ask) -> Result<Record, String> {
        let key = Key::Ask {
            asker: self.me(),
            runner: on.clone(),
            run: run.clone(),
        };
        let value = serde_json::to_value(ask).map_err(|e| e.to_string())?;
        self.sign_message(None, key, value, 0)
    }

    /// Begins the next attempt of `run` on `on`. For another computer: asks for
    /// its token, then signs the start and sends it. An error before the start
    /// is signed means that no attempt began; after it, that it may have.
    fn send_start(&self, run: &RunId, on: &DeviceId) -> Result<(), TransportError> {
        let refused = |why: String| TransportError::Refused(why);
        let me = self.me();
        let (attempt, text) = {
            let asks = lock(&self.asks);
            let follow = asks.get(run).ok_or(TransportError::Unreachable)?;
            (follow.attempt + 1, text_of(follow.count))
        };
        let body_sha256 = body_hash(text.as_bytes());
        let prepared = if *on == me {
            None
        } else {
            let prepare = run::Ask::Prepare {
                v: PROTOCOL,
                attempt,
                body_sha256: body_sha256.clone(),
            };
            let ask = self.sign_ask(on, run, &prepare).map_err(refused)?;
            let answer = self.send_ask(on, &ask, "")?;
            match remote::heard(&self.household(), &me, (on, run, attempt), &answer) {
                Some(Heard::Ready(prepared)) => Some(prepared),
                Some(Heard::Told(ran)) => return Err(refused(word(&ran.state))),
                None => return Err(refused("an answer this device cannot use".into())),
            }
        };
        let start = {
            let mut asks = lock(&self.asks);
            let follow = asks.get_mut(run).ok_or(TransportError::Unreachable)?;
            if follow.stopping {
                return Err(refused("the person stopped it".into()));
            }
            let start = match &prepared {
                None => {
                    if self.household().is_removed(&me) {
                        return Err(refused("this computer was removed".into()));
                    }
                    let key = (me.clone(), run.clone(), attempt);
                    self.begin(key, Attempt::own(follow.count))
                        .map_err(|e| refused(e.to_string()))?;
                    follow.asked = None;
                    None
                }
                Some(prepared) => {
                    let start = prepared.start(
                        follow.thing.clone(),
                        "count".into(),
                        body_sha256,
                        follow.limits,
                    );
                    let start = self
                        .sign_ask(on, run, &run::Ask::Start(start))
                        .map_err(refused)?;
                    // Noted before it is sent: a call with no answer may have
                    // been heard.
                    let asked = Asked::signed(&*self.clock, prepared, start.clone())
                        .ok_or_else(|| refused("not the start it prepared".into()))?;
                    follow.asked = Some(asked);
                    Some(start)
                }
            };
            follow.attempt = attempt;
            follow.on = on.clone();
            follow.history.push((attempt, on.clone()));
            follow.latest = None;
            start
        };
        if let Some(start) = start {
            let ran = self.send_ask(on, &start, &text)?;
            if self.lose_answer.swap(false, Ordering::AcqRel) {
                return Err(TransportError::Unreachable);
            }
            self.hear(run, &ran);
        }
        Ok(())
    }

    /// Takes in a runner's word on a run this device asked for.
    fn hear(&self, run: &RunId, record: &Record) -> Option<Ran> {
        let (household, me) = (self.household(), self.me());
        let mut asks = lock(&self.asks);
        let follow = asks.get_mut(run)?;
        let ran = follow
            .asked
            .as_mut()?
            .take(&*self.clock, &household, &me, record)?;
        follow.latest = Some(ran.state.clone());
        if ran.state.is_over() {
            follow.ended.push((follow.attempt, ran.state.clone()));
        }
        Some(ran)
    }

    /// A run this device asks for: the computer chosen now, or the one named.
    fn ask(&self, command: AskCommand) -> Result<Value, String> {
        let run = command.run_id;
        if lock(&self.asks).contains_key(&run) {
            return Err("this run was asked for already".into());
        }
        let (on, passed) = match &command.to {
            Some(to) => (to.clone(), Vec::new()),
            None => {
                let chosen = self.choose_for(&command.thing, &command.needs)?;
                (chosen.device, chosen.passed)
            }
        };
        let passed: Vec<(DeviceId, String)> = passed
            .iter()
            .map(|(device, why)| (device.clone(), unavailable(why)))
            .collect();
        // The runner reads its own copy: it hears of this device's choice
        // first.
        if on != self.me() {
            self.exchange_with(&on).ok();
        }
        let run_end = self.config.terms.run_end.as_millis();
        let follow = Follow {
            thing: command.thing,
            needs: command.needs,
            count: command.count,
            limits: run::Limits {
                micro_usd: command.micro_usd.unwrap_or(MAX_RUN_MICRO_USD / 3),
                end_ms: command
                    .end_ms
                    .unwrap_or(u64::try_from(run_end).unwrap_or(u64::MAX)),
            },
            attempt: 0,
            on: on.clone(),
            asking: true,
            asked: None,
            latest: None,
            history: Vec::new(),
            ended: Vec::new(),
            passed: passed.clone(),
            waiting: None,
            stopping: false,
            finished: false,
        };
        lock(&self.asks).insert(run.clone(), follow);
        let sent = self.send_start(&run, &on);
        let mut asks = lock(&self.asks);
        let follow = asks.get_mut(&run).ok_or("no such run")?;
        follow.asking = false;
        let failed = match (sent, &follow.latest) {
            (_, Some(RunState::Refused(why))) => {
                Some(serde_json::to_string(why).unwrap_or_default())
            }
            (Err(error), _) if follow.attempt == 0 => Some(transport_error(&error)),
            // Its start was signed. Whatever became of the call, only the
            // runner's signed word or the whole wait ends the attempt.
            _ => None,
        };
        if let Some(why) = failed {
            asks.remove(&run);
            return Err(why);
        }
        Ok(json!({ "on": on, "attempt": 1, "passed": passed }))
    }

    /// The person stops a run this device asked for: it never starts again,
    /// and its computer is told until it says the run is over.
    fn stop_run(&self, run: &RunId) -> Result<(), String> {
        let mut asks = lock(&self.asks);
        let follow = asks.get_mut(run).ok_or("no such run")?;
        follow.stopping = true;
        let key = (follow.on.clone(), run.clone(), follow.attempt);
        drop(asks);
        if key.0 == self.me() {
            self.cancel(&key);
        }
        Ok(())
    }

    /// Asks after each run it asked for, and starts the next attempt once
    /// the core says one may start ([`Asked::may_start_again`]).
    fn follow_all(&self) {
        {
            let Office { ledger, desk } = &mut *lock(&self.office);
            desk.tick(&*self.clock);
            remote::settle(ledger, desk).ok();
        }
        let runs: Vec<RunId> = lock(&self.asks)
            .iter()
            .filter(|(_, follow)| !follow.finished && !follow.asking)
            .map(|(run, _)| run.clone())
            .collect();
        for run in runs {
            self.follow(&run);
        }
    }

    fn follow(&self, run: &RunId) {
        let Some((on, attempt, stopping)) = lock(&self.asks)
            .get(run)
            .map(|follow| (follow.on.clone(), follow.attempt, follow.stopping))
        else {
            return;
        };
        if on == self.me() {
            let key = (on.clone(), run.clone(), attempt);
            let state = lock(&self.runs).get(&key).map(|log| log.state.clone());
            if let Some(follow) = lock(&self.asks).get_mut(run) {
                if let Some(over) = state.as_ref().filter(|state| state.is_over()) {
                    follow.ended.push((attempt, over.clone()));
                }
                follow.latest = state;
            }
        } else {
            // Its start again, while that may still be taken; else the
            // question where it is. A stop comes before both.
            let (start, text) = {
                let asks = lock(&self.asks);
                let follow = asks.get(run);
                let asked = follow.and_then(|follow| follow.asked.as_ref());
                let start = asked.and_then(|asked| asked.start(&*self.clock).cloned());
                (start, text_of(follow.map_or(0, |follow| follow.count)))
            };
            let ask = if stopping {
                self.sign_ask(&on, run, &run::Ask::Stop { attempt })
            } else if let Some(start) = start {
                Ok(start)
            } else {
                self.sign_ask(
                    &on,
                    run,
                    &run::Ask::Read {
                        attempt,
                        result: false,
                    },
                )
            };
            let ran = ask
                .ok()
                .and_then(|ask| self.send_ask(&on, &ask, &text).ok());
            if let Some(ran) = ran {
                self.hear(run, &ran);
            }
        }
        let (thing, needs, spoke) = {
            let mut asks = lock(&self.asks);
            let Some(follow) = asks.get_mut(run) else {
                return;
            };
            let may = match &follow.asked {
                Some(asked) => asked.may_start_again(&*self.clock).is_ok(),
                None => follow.latest.as_ref().is_some_and(RunState::is_over),
            };
            if !may {
                return;
            }
            // Finished, or stopped for good: by the person, or by its own
            // limits. A refusal is for the person to read.
            let good = matches!(
                follow.latest,
                Some(
                    RunState::Done
                        | RunState::Failed(_)
                        | RunState::Refused(_)
                        | RunState::Stopped(Stop::Cancelled | Stop::OutOfTime | Stop::Spent)
                )
            );
            if good || follow.stopping {
                follow.finished = true;
                return;
            }
            let spoke = follow.asked.as_ref().is_some_and(Asked::is_over);
            (follow.thing.clone(), follow.needs.clone(), spoke)
        };
        // What that computer changed, such as its grant, is read first, when
        // it is there to be read from.
        if spoke {
            self.exchange_with(&on).ok();
        }
        let chosen = self.choose_for(&thing, &needs);
        let on = {
            let mut asks = lock(&self.asks);
            let Some(follow) = asks.get_mut(run) else {
                return;
            };
            let chosen = match chosen {
                Ok(chosen) => chosen,
                Err(why) => {
                    follow.waiting = Some(why);
                    return;
                }
            };
            follow.passed = chosen
                .passed
                .iter()
                .map(|(device, why)| (device.clone(), unavailable(why)))
                .collect();
            chosen.device
        };
        // An error before the start was signed leaves the run where it was:
        // the next look asks again.
        let failed = self.send_start(run, &on).err();
        if let Some(follow) = lock(&self.asks).get_mut(run) {
            follow.waiting = failed.as_ref().map(transport_error);
        }
    }

    /// One exchange with each peer it knows an address for.
    fn exchange_all(&self) {
        for peer in self.transport().known() {
            if self.exchange_with(&peer).is_ok() {
                self.greet(&peer).ok();
            }
        }
    }

    fn exchange_with(&self, peer: &DeviceId) -> Result<usize, String> {
        let offer = lock(&self.member).offer(peer).map_err(|e| e.to_string());
        let result = offer.and_then(|offer| {
            let answer = self
                .call(peer, EXCHANGE_PATH, &offer.body, self.config.call_timeout)
                .map_err(|error| transport_error(&error))?;
            let clock = self.household_clock();
            let mut member = lock(&self.member);
            let done = member
                .take_answer(&clock, peer, &offer, &answer)
                .map_err(|e| e.to_string())?;
            if !done.kept.is_empty() || done.root.is_some() {
                self.save(&member);
            }
            drop(member);
            lock(&self.stats).count(&done);
            Ok(done.kept.len())
        });
        let word = match &result {
            Ok(_) => "ok".to_owned(),
            Err(why) => why.clone(),
        };
        lock(&self.stats).exchanges.insert(peer.clone(), word);
        result
    }

    /// Goes offline (its listener closes, its calls fail) or back online.
    fn set_offline(&self, offline: bool) -> Result<(), String> {
        self.offline.store(offline, Ordering::Release);
        let mut listener = lock(&self.listener);
        match (offline, self.bound) {
            (true, _) => {
                if let Some(listener) = listener.take() {
                    listener.stop();
                }
            }
            (false, Some(addr)) if listener.is_none() => {
                let weak = self.this.clone();
                *listener = Some(
                    bind_household(addr, weak, &self.config, &self.secrets, &self.clock)
                        .map_err(|e| e.to_string())?,
                );
            }
            (false, _) => {}
        }
        Ok(())
    }

    /// The control paths, for the bench alone.
    fn control(&self, from: &DeviceId, path: &str, body: &[u8]) -> Result<Vec<u8>, Refusal> {
        if *from != bench_id() {
            return Err(Refusal::new(403, "not the bench"));
        }
        let fail = |why: String| Refusal::new(409, why);
        match path {
            "/control/state" => ok(&self.state()),
            "/control/edit" => {
                #[derive(Deserialize)]
                struct Edit {
                    key: String,
                    value: Value,
                }
                let edit: Edit = parse(body)?;
                let key = Key::parse(&edit.key).ok_or_else(|| bad("no such key"))?;
                let clock = self.household_clock();
                let mut member = lock(&self.member);
                let record = member
                    .edit(&clock, key, edit.value)
                    .map_err(|e| fail(e.to_string()))?;
                self.save(&member);
                ok(&json!({ "at": record.at }))
            }
            "/control/trust" => {
                #[derive(Deserialize)]
                struct Told {
                    root: Root,
                }
                let told: Told = parse(body)?;
                self.store
                    .set_root(&told.root)
                    .map_err(|e| fail(e.to_string()))?;
                let mut member = lock(&self.member);
                let records = member.household().since(&Seen::default());
                let mut household = Household::trusting(trust(Some(told.root), &self.signer()));
                household.merge(records);
                *member = Member::new(self.me(), household);
                self.save(&member);
                ok(&json!({}))
            }
            "/control/become-first" => {
                #[derive(Deserialize)]
                struct Move {
                    code: String,
                    /// The code of the owner key from now on, which signs too.
                    next: String,
                    keep: Vec<DeviceId>,
                    out: Vec<DeviceId>,
                }
                let told: Move = parse(body)?;
                let code = key_of_code(&told.code).map_err(bad)?;
                let next = key_of_code(&told.next).map_err(bad)?;
                let clock = self.household_clock();
                let me = self.me();
                let mut member = lock(&self.member);
                let household = member.household();
                let root = household
                    .trust()
                    .root
                    .as_ref()
                    .ok_or_else(|| fail("no household yet".into()))?
                    .move_to(&code, &me, &next)
                    .map_err(|e| fail(e.to_string()))?;
                let keep: Vec<(DeviceId, String)> = told
                    .keep
                    .into_iter()
                    .map(|id| {
                        let kind = household.device(&id).and_then(|device| device.kind);
                        (id, kind.unwrap_or_default())
                    })
                    .collect();
                let done = member
                    .become_first(&clock, &root, "mac", &keep, &told.out)
                    .map_err(|e| fail(e.to_string()))?;
                self.save(&member);
                ok(&json!({ "kept": done.kept.len() }))
            }
            "/control/start-over" => {
                #[derive(Deserialize)]
                struct Owned {
                    owner: PublicKey,
                }
                let owned: Owned = parse(body)?;
                let id = self
                    .start_over(owned.owner)
                    .map_err(|e| fail(e.to_string()))?;
                ok(&json!({ "id": id }))
            }
            "/control/lie" => {
                let lie: Lie = parse(body)?;
                self.lie(lie).map_err(fail).and_then(|value| ok(&value))
            }
            "/control/peer" => {
                #[derive(Deserialize)]
                struct Peer {
                    id: DeviceId,
                    address: String,
                }
                let peer: Peer = parse(body)?;
                self.transport().set_addresses(peer.id, vec![peer.address]);
                ok(&json!({}))
            }
            "/control/secret" => {
                #[derive(Deserialize)]
                struct Shared {
                    peer: DeviceId,
                    key: String,
                }
                let shared: Shared = parse(body)?;
                let key = hushall_auth::unb64(&shared.key)
                    .filter(|key| key.len() >= 16)
                    .ok_or_else(|| bad("the key is not base64 of 16 bytes or more"))?;
                self.secrets.set(shared.peer, key);
                ok(&json!({}))
            }
            "/control/lid" => {
                #[derive(Deserialize)]
                struct Lid {
                    closed: bool,
                }
                if parse::<Lid>(body)?.closed {
                    self.clock.close_lid();
                } else {
                    self.clock.open_lid();
                }
                ok(&json!({}))
            }
            "/control/clock" => {
                #[derive(Deserialize)]
                struct Offset {
                    offset_ms: i64,
                }
                self.clock.set_offset(parse::<Offset>(body)?.offset_ms);
                ok(&json!({}))
            }
            "/control/offline" => {
                #[derive(Deserialize)]
                struct Offline {
                    offline: bool,
                }
                self.set_offline(parse::<Offline>(body)?.offline)
                    .map_err(fail)?;
                ok(&json!({}))
            }
            "/control/ask" => {
                let command: AskCommand = parse(body)?;
                self.ask(command).map_err(fail).and_then(|value| ok(&value))
            }
            "/control/stop" => {
                #[derive(Deserialize)]
                struct Which {
                    run_id: RunId,
                }
                let which: Which = parse(body)?;
                self.stop_run(&which.run_id).map_err(fail)?;
                ok(&json!({}))
            }
            "/control/sign-ask" => {
                let told: Forged = parse(body)?;
                let ask = self.forge(told).map_err(fail)?;
                ok(&json!({ "ask": ask }))
            }
            "/control/send-ask" => {
                #[derive(Deserialize)]
                struct Send {
                    peer: DeviceId,
                    ask: Record,
                    #[serde(default)]
                    text: String,
                }
                let send: Send = parse(body)?;
                let ran = self
                    .send_ask(&send.peer, &send.ask, &send.text)
                    .map_err(|e| fail(transport_error(&e)))?;
                ok(&json!({ "ran": ran.value }))
            }
            "/control/lose-answer" => {
                self.lose_answer.store(true, Ordering::Release);
                ok(&json!({}))
            }
            "/control/run-cap" => {
                #[derive(Deserialize)]
                struct Cap {
                    asker: DeviceId,
                    micro_usd: u64,
                }
                let cap: Cap = parse(body)?;
                lock(&self.settings).limits.insert(cap.asker, cap.micro_usd);
                ok(&json!({}))
            }
            "/control/cut" => {
                #[derive(Deserialize)]
                struct Cut {
                    peer: DeviceId,
                    cut: bool,
                }
                let told: Cut = parse(body)?;
                let mut cut = lock(&self.cut);
                if told.cut {
                    cut.insert(told.peer);
                } else {
                    cut.remove(&told.peer);
                }
                ok(&json!({}))
            }
            "/control/introduce" => {
                #[derive(Deserialize)]
                struct Pair {
                    a: DeviceId,
                    b: DeviceId,
                }
                let pair: Pair = parse(body)?;
                let id = self.introduce(&pair.a, &pair.b).map_err(fail)?;
                ok(&json!({ "id": id }))
            }
            "/control/collect" => {
                #[derive(Deserialize)]
                struct From {
                    from: DeviceId,
                }
                let from: From = parse(body)?;
                let taken = self.collect(&from.from).map_err(fail)?;
                ok(&json!({ "taken": taken }))
            }
            "/control/exchange" => {
                #[derive(Deserialize)]
                struct With {
                    peer: DeviceId,
                }
                let with: With = parse(body)?;
                let kept = self.exchange_with(&with.peer).map_err(fail)?;
                ok(&json!({ "kept": kept }))
            }
            _ => Err(Refusal::new(404, "no such path")),
        }
    }

    /// Starts over, as a computer does when the household's first computer
    /// is lost for good: a new record key, so a new id, an empty household
    /// whose first computer is itself and whose owner key is `owner`, and no
    /// links, introductions, runs or peers from before. Returns the new id.
    fn start_over(&self, owner: PublicKey) -> std::io::Result<DeviceId> {
        let signer = signer_of(self.store.new_record_key()?)?;
        let me = signer.id().clone();
        let root = Root::found(me.clone(), owner);
        self.store.set_root(&root)?;
        let mut member = lock(&self.member);
        *member = Member::new(me.clone(), Household::trusting(trust(Some(root), &signer)));
        self.store.save(member.household())?;
        self.secrets.clear();
        *lock(&self.identity) = Identity {
            me: me.clone(),
            signer,
            transport: Arc::new(transport_of(
                me.clone(),
                self.config.rule,
                &self.secrets,
                &self.clock,
            )),
        };
        *lock(&self.stats) = Stats::default();
        lock(&self.outbox).clear();
        lock(&self.introduced).clear();
        lock(&self.asks).clear();
        // No hold of the old desk takes a step once there is a new one.
        for log in std::mem::take(&mut *lock(&self.runs)).values() {
            lock(&log.attempt).cancel();
        }
        let mut office = lock(&self.office);
        office.desk = Desk::default();
        remote::restarted(&mut office.ledger)?;
        Ok(me)
    }

    /// Sends `peer` records this node signs with its own key but stamps as
    /// it likes, as a member that lies would: in another's name, or long
    /// ago. They go straight onto the wire; its own copy never holds them.
    fn lie(&self, lie: Lie) -> Result<Value, String> {
        let now = self.household_clock().wall_ms();
        let signer = self.signer();
        let house = self
            .household()
            .trust()
            .root
            .as_ref()
            .map(|root| *root.id())
            .ok_or_else(|| "no household yet".to_owned())?;
        let records: Vec<Value> = lie
            .records
            .into_iter()
            .map(|told| {
                let key = Key::parse(&told.key).ok_or_else(|| "no such key".to_owned())?;
                let at = Stamp {
                    wall_ms: now.saturating_add_signed(told.shift_ms),
                    n: 0,
                    by: told.by,
                };
                let record = signer.sign(SCHEME.record_label, &house, key, told.value, at);
                serde_json::to_value(record).map_err(|e| e.to_string())
            })
            .collect::<Result<_, String>>()?;
        let seen = self.household().seen();
        let body = json!({ "seen": seen, "records": records }).to_string();
        self.transport()
            .call(
                &lie.peer,
                EXCHANGE_PATH,
                body.as_bytes(),
                self.config.call_timeout,
            )
            .map_err(|e| transport_error(&e))?;
        Ok(json!({ "sent": records.len() }))
    }

    /// Signs an ask as a bench tells it to, with this node's own key.
    fn forge(&self, told: Forged) -> Result<Record, String> {
        let mut value = told.value;
        if let Some(text) = &told.text {
            value["body_sha256"] = json!(body_hash(text.as_bytes()));
        }
        let key = Key::Ask {
            asker: told.asker.unwrap_or_else(|| self.me()),
            runner: told.to,
            run: told.run,
        };
        self.sign_message(told.root.as_ref(), key, value, told.shift_ms)
    }

    /// What the bench reads of this node.
    fn state(&self) -> Value {
        let household = self.household();
        let me = self.me();
        let gone: Vec<Value> = household
            .gone()
            .into_iter()
            .map(|gone| {
                let why = match gone.why {
                    Why::Removed => "removed",
                    Why::Left => "left",
                };
                json!({ "id": gone.id, "why": why })
            })
            .collect();
        // Where this device's own work for each thing goes: its own say or
        // the first computer's.
        let runners: BTreeMap<String, DeviceId> = household
            .records()
            .filter_map(|record| match &record.key {
                Key::Runner(thing) | Key::Own(_, Choice::Runner(thing)) => household
                    .assignment_for(thing, &me)
                    .map(|a| (format!("{}/{}", thing.kind(), thing.id()), a.runner)),
                _ => None,
            })
            .collect();
        // Where each writer's own work goes, as this copy reads it: every
        // copy agrees.
        let mut runners_for: BTreeMap<String, BTreeMap<DeviceId, DeviceId>> = BTreeMap::new();
        for record in household.records() {
            if let Key::Runner(thing) | Key::Own(_, Choice::Runner(thing)) = &record.key {
                if let Some(a) = household.assignment_for(thing, &record.at.by) {
                    runners_for
                        .entry(format!("{}/{}", thing.kind(), thing.id()))
                        .or_default()
                        .insert(record.at.by.clone(), a.runner);
                }
            }
        }
        let devices: Vec<Value> = household
            .devices()
            .into_iter()
            .map(|device| json!({ "id": device.id, "name": device.name, "label": device.label }))
            .collect();
        let runs: Vec<Value> = lock(&self.runs)
            .iter()
            .map(|((from, run_id, attempt), log)| {
                json!({
                    "run_id": run_id,
                    "attempt": attempt,
                    "from": from,
                    "state": log.state,
                    "steps": log.steps_real_ms,
                })
            })
            .collect();
        let asks: Vec<Value> = lock(&self.asks)
            .iter()
            .map(|(run_id, asked)| {
                json!({
                    "run_id": run_id,
                    "attempt": asked.attempt,
                    "on": asked.on,
                    "history": asked.history,
                    "ended": asked.ended,
                    "finished": asked.finished,
                    "passed": asked.passed,
                    "latest": asked.latest,
                    "waiting": asked.waiting,
                })
            })
            .collect();
        let rows = remote::Ledger::rows(&lock(&self.office).ledger).unwrap_or_default();
        let correction_ms = self.household_clock().offset_ms();
        let introduced: BTreeMap<DeviceId, DeviceId> = lock(&self.introduced)
            .iter()
            .map(|(with, (_, by))| (with.clone(), by.clone()))
            .collect();
        let grants: Vec<(&DeviceId, &DeviceId)> = household
            .records()
            .filter_map(|record| match &record.key {
                Key::Grant { by, to } if household.granted(by, to) => Some((by, to)),
                _ => None,
            })
            .collect();
        let outbox: BTreeMap<DeviceId, usize> = lock(&self.outbox)
            .iter()
            .map(|(to, waiting)| (to.clone(), waiting.len()))
            .collect();
        let links = self.secrets.devices();
        let stats = lock(&self.stats);
        json!({
            "id": me,
            "name": self.config.name,
            "key": self.signer().public(),
            "first": household.first(),
            "admitted": household.admission(&me).is_some(),
            "member": household.is_member(&me),
            "grants": grants,
            "digest": digest(&household),
            "records": household.records().count(),
            "devices": devices,
            "gone": gone,
            "links": links,
            "outbox": outbox,
            "runners": runners,
            "runners_for": runners_for,
            "clock_correction_ms": correction_ms,
            "held_back": stats.held_back,
            "refused": stats.refused,
            "refused_why": stats.refused_why,
            "unreadable": stats.unreadable,
            "unanswered": stats.unanswered,
            "exchanges": stats.exchanges,
            "lid_closed_real_ms": self.clock.closed_real_ms(),
            "runs": runs,
            "rows": rows,
            "asks": asks,
            "introduced": introduced,
        })
    }
}

#[cfg(test)]
mod tests {
    use hushall::{Member, MAX_AHEAD_MS};

    use super::*;

    use hushall::testkit::id;
    use hushall::DeviceField;

    /// Whoever only holds the secret of a link gets no word of this node's that
    /// it is there, to pass on to a computer that is cut off.
    #[test]
    fn only_a_devices_own_word_is_answered() {
        let state = std::env::temp_dir().join(format!("hushall-near-{}", std::process::id()));
        std::fs::create_dir_all(&state).unwrap();
        let ms = Duration::from_millis;
        let node = Node::start(Config {
            name: "phone".into(),
            listen: None,
            control: SocketAddr::from(([127, 0, 0, 1], 0)),
            state: state.clone(),
            clock_offset_ms: 0,
            terms: Terms::default(),
            step: ms(1_000),
            tick: Duration::from_secs(3_600),
            call_timeout: ms(100),
            probe_timeout: ms(100),
            abilities: Vec::new(),
            rule: PeerRule::Tailnet,
            peers: Vec::new(),
        })
        .unwrap();
        let inner = &node.inner;
        let me = inner.me();
        let kit = hushall::testkit::Kit::new("studio");
        let now = real_ms();
        let at = |shift: u64, by: &str| hushall::testkit::at(now + shift, 0, by);
        let joined = Key::Device(me.clone(), DeviceField::Joined);
        let household = kit.with(
            "studio",
            [
                kit.founding(now - 9_000),
                kit.admit("air", "mac", hushall::testkit::at(now - 8_000, 0, "studio")),
                kit.signed(joined, json!({ "kind": "iphone" }), at(0, "studio")),
            ],
        );
        *lock(&inner.member) = Member::new(me.clone(), household);

        let near = |from: &str| Key::Near {
            from: id(from),
            to: me.clone(),
        };
        let yes = json!(true);
        let own = kit.signed(near("air"), yes.clone(), at(1, "air"));
        let forged = kit.signed_as("studio", near("air"), yes.clone(), at(2, "air"));
        let studios = kit.signed(near("studio"), yes.clone(), at(3, "studio"));
        let old = kit.signed(
            near("air"),
            yes,
            hushall::testkit::at(now - 200_000, 0, "air"),
        );
        let cases = [
            ("signed by the first computer as Air", &forged, false),
            ("too old", &old, false),
            ("another member's, over Air's link", &studios, false),
            ("Air's own", &own, true),
            ("the same again", &own, false),
        ];
        for (name, word, answered) in cases {
            let body = json!({ "near": word }).to_string();
            let answer = inner.serve(&id("air"), NEAR_PATH, body.as_bytes());
            assert_eq!(answer.is_ok(), answered, "{name}");
        }
        drop(node);
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn a_node_signs_as_its_key() {
        let key = hushall::testkit::key("air");
        let signer = signer_of(key).unwrap();
        assert_eq!(*signer.id(), id("air"));
        assert_eq!(signer.id().key(), Some(signer.public()));
    }

    #[test]
    fn a_fast_node_that_learned_its_offset_stamps_edits_a_right_clock_takes_at_once() {
        let (fast_id, studio_id) = (id("fast"), id("studio"));
        let fast_clock = NodeClock::new(600_000);
        let right_clock = NodeClock::new(0);
        let kit = hushall::testkit::Kit::new("studio");
        let start = right_clock.wall_ms() - 60_000;
        let joined = [
            kit.founding(start),
            kit.admit("fast", "mac", hushall::testkit::at(start + 1, 0, "studio")),
        ];
        let mut fast = Member::new(fast_id.clone(), kit.with("fast", joined.clone()));
        let mut studio = Member::new(studio_id.clone(), kit.with("studio", joined));
        // Three peers' signed clocks said they read ten minutes behind it
        // (one a second off); a fourth, far off, is outvoted.
        let clock = household_clock(&fast_clock, [-600, -601, -600, -1_200]);
        let record = fast
            .edit(
                &clock,
                Key::Device(fast_id.clone(), DeviceField::Name),
                json!("Fast"),
            )
            .unwrap();
        let ahead = record.at.wall_ms.saturating_sub(right_clock.wall_ms());
        assert!(ahead < MAX_AHEAD_MS, "stamped {ahead} ms ahead");
        fast_clock.close_lid();
        assert_eq!(clock.mono(), fast_clock.mono(), "leases read its own clock");

        let offer = fast.offer(&studio_id).unwrap();
        let (_, done) = studio.answer(&right_clock, &fast_id, &offer.body).unwrap();
        assert_eq!(done.held_back, 0);
        assert_eq!(done.kept, vec![record]);
        assert_eq!(studio.household().records().count(), 3);
    }

    #[test]
    fn a_node_that_learned_nothing_keeps_its_own_clock() {
        let fast_clock = NodeClock::new(600_000);
        let clock = household_clock(&fast_clock, []);
        assert_eq!(clock.offset_ms(), 0);
        let slow = household_clock(&fast_clock, [600, 0, 600]);
        assert_eq!(slow.offset_ms(), 600_000, "seconds become milliseconds");
    }
}

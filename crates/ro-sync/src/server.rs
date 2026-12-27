//! The Mac's sync listener.
//!
//! [`start`] runs one supervisor thread for the life of the app. Every
//! [`RESCAN`] it reads the sidecar and the Mac's tailnet addresses: while a
//! device is paired and sync is on, it keeps one listener on each tailnet
//! address at [`DEFAULT_PORT`](crate::DEFAULT_PORT); otherwise none. It
//! never binds a wildcard or a LAN address. Pairing, revoking and turning
//! sync off or on from the command line take effect at the next scan;
//! [`rescan_now`] lets the app's own Settings skip the wait. A pairing left
//! unused, or unapproved, for
//! [`LINK_TTL_SECS`](crate::sidecar::LINK_TTL_SECS) is refused and removed.
//!
//! Linking: a device that scanned its code asks with `POST /v1/link`, signed
//! with the code's secret and carrying its random share. The Mac answers a
//! signed 403 with its own random value; from then on the device signs with
//! the key both derive ([`auth::linked_secret`]) and gets a signed 403 to
//! every request until the owner approves it on the Mac, after comparing the
//! code both screens show ([`auth::pairing_code`]). A device whose person
//! cancels before that withdraws its request ([`wire::WITHDRAW_PATH`]), so
//! the owner cannot approve a device that went away.
//!
//! A computer that joined this Mac exchanges the household record at
//! [`wire::HOUSEHOLD_PATH`] ([`crate::household`]). A request signed right
//! but stamped more than two minutes off gets this Mac's time back, signed
//! ([`wire::CLOCK_REFUSAL`]), so the sender can stamp by it; any other
//! device reads that answer as the plain refusal it always got.
//!
//! A device of the group may ask this Mac for agent work at [`wire::RUN_PATH`]
//! ([`crate::household::runs`]), when the application takes any
//! ([`start_with_runs`]).
//!
//! Each connection carries one signed request and one signed reply. Nothing
//! is read past the head until the device and its clock check out, and a
//! panic would end the browser, so no path here unwraps.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufReader, Read};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::auth::{self, ReplayGuard};
use crate::household;
use crate::household::runs::{Answered, Runs};
use crate::http::{self, Head, HttpError};
use crate::hub::{self, HubError};
use crate::library::LibraryHost;
use crate::sidecar::{AskOutcome, LinkState, Sidecar};
use crate::wire::{
    self, LinkRequest, NotApproved, RunRequest, RunResponse, StateRequest, SyncRequest,
    MAX_BODY_BYTES, MAX_ID_CHARS,
};
use crate::{tailnet, SharedStore, DEFAULT_PORT, SIDECAR_FILE};

/// How often the supervisor re-reads the sidecar and the addresses.
pub const RESCAN: Duration = Duration::from_secs(10);
/// How long an accept wait lasts before the stop flag is checked again.
const ACCEPT_WAIT_MS: libc::c_int = 1000;
/// Connections whose head has not yet proven a device, held at once; more
/// are closed unanswered. Every connection starts here, on the short
/// [`HEAD_WAIT`], and a stranger never leaves it. A tailnet node has an IPv4
/// and an IPv6 address, so filling it takes
/// `MAX_UNPROVEN / MAX_UNPROVEN_PER_PEER / 2` = 8 nodes.
const MAX_UNPROVEN: usize = 64;
/// What one connection may take of this process's open files: its socket,
/// and the state file with its two companions while it is read.
const FILES_PER_CONNECTION: usize = 4;
/// The least the unproven pool is cut to on a small open-file limit: two
/// peers' worth.
const LEAST_UNPROVEN: usize = 2 * MAX_UNPROVEN_PER_PEER;
/// Unproven connections one peer address may hold at once. A device's own
/// stay here lasts as long as its head takes to arrive, and it has at most
/// [`MAX_CONNECTIONS_PER_PEER`] working connections, so four is plenty.
const MAX_UNPROVEN_PER_PEER: usize = 4;
/// Unproven places beside the pool, only for an address a linked device last
/// proved itself from ([`Shared::heard`]): however many strangers fill the
/// pool, such a device still gets in to prove itself again. One address's
/// worth, for a head that proves its device leaves its place at once.
const KEPT_FOR_PROVEN: usize = MAX_UNPROVEN_PER_PEER;
/// Working connections: those whose head proved a linked device (or, from a
/// device built before head signatures, came from where it last proved
/// itself), or whose whole request then proved it. A device its person has
/// not allowed yet holds only what its code carried: it never gets one, and
/// is answered in its unproven place. Only these get the longer
/// [`EXCHANGE_DEADLINE`]; when all are taken, the next proven connection is
/// closed unanswered and its device tries again at its next round.
const MAX_CONNECTIONS: usize = 8;
/// Working connections one peer address may hold at once, so one device
/// cannot take every slot.
const MAX_CONNECTIONS_PER_PEER: usize = 2;
/// Working connections one linked device may hold at once, from however
/// many addresses: one key cannot take every slot.
const MAX_CONNECTIONS_PER_DEVICE: usize = 2;
/// How long a read or write may stall.
const IO_TIMEOUT: Duration = Duration::from_secs(15);
/// How long one whole exchange may take.
const EXCHANGE_DEADLINE: Duration = Duration::from_secs(60);
/// How long an unproven connection may take to send its whole request. A
/// device id alone never makes it longer (the id is in the QR); only a head
/// that proves the device does. A stranger on the tailnet holds an unproven
/// place no longer than this, and never a working slot.
const HEAD_WAIT: Duration = Duration::from_secs(5);
/// The longest body read for a request that carries little: a request to
/// link, a withdrawal, a GET. Read before the signature can be checked, so
/// kept small.
const SMALL_BODY_BYTES: usize = 16 * 1024;
/// How long the address a device last proved itself from counts as where it
/// is. A device built before head signatures sends a large body only from
/// there, or when it has not been heard from for this long (just after this
/// computer started, or after it moved), so it is never shut out for good.
const HEARD_FOR_SECS: i64 = 10 * 60;
/// Devices whose last address is remembered; past this the oldest go.
const MAX_HEARD: usize = 64;
/// The saved session is read from the store at most this often.
const SESSION_MIN_INTERVAL: Duration = Duration::from_secs(30);

/// Wakes the supervisor before its next [`RESCAN`].
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Has the supervisor read the sidecar and the addresses again now, as after
/// a pairing, a removal or the sync switch in Settings.
pub fn rescan_now() {
    *lock(&WAKE.0) = true;
    WAKE.1.notify_all();
}

/// Sleeps up to `timeout`, or until [`rescan_now`].
fn wait_for_rescan(timeout: Duration) {
    let mut woken = lock(&WAKE.0);
    let deadline = Instant::now() + timeout;
    while !*woken {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        woken = WAKE
            .1
            .wait_timeout(woken, left)
            .map_or_else(|poisoned| poisoned.into_inner().0, |(guard, _)| guard);
    }
    *woken = false;
}

/// Starts the supervisor thread for `data_dir`, the folder that holds the
/// store and `sync.sqlite`. Returns at once; the thread runs until exit.
pub fn start(store: SharedStore, data_dir: &Path) {
    start_with_library(store, data_dir, None);
}

/// [`start`], also answering the library and presence exchange
/// ([`wire::STATE_PATH`]) through `library`. Without one, that path answers
/// 404 as a Mac from before it does, and phones go on with history alone.
pub fn start_with_library(
    store: SharedStore,
    data_dir: &Path,
    library: Option<Arc<dyn LibraryHost>>,
) {
    start_with_runs(store, data_dir, library, None);
}

/// [`start_with_library`], also taking agent work of the group's other devices
/// ([`wire::RUN_PATH`]) through `runs`. Without it, that path answers 404 as a
/// Mac from before it does.
pub fn start_with_runs(
    store: SharedStore,
    data_dir: &Path,
    library: Option<Arc<dyn LibraryHost>>,
    runs: Option<Arc<Runs>>,
) {
    let shared = Arc::new(Shared {
        household: true,
        runs,
        ..Shared::new(store, data_dir.to_path_buf(), library)
    });
    let spawned = std::thread::Builder::new()
        .name("ro-sync".into())
        .spawn(move || supervise(&shared));
    if spawned.is_err() {
        eprintln!("sync: the listener thread could not start");
    }
}

/// A listener on one fixed address, for local tests and `ro-sync serve
/// --test-bind`. It stops when dropped.
pub struct FixedServer {
    addr: SocketAddr,
    listener: Option<Listener>,
}

impl FixedServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for FixedServer {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.stop();
        }
    }
}

/// Listens on `addr` at once, paired devices or not; each request still
/// needs a paired device and sync on. Only loopback addresses are taken.
pub fn serve_fixed(
    store: SharedStore,
    data_dir: &Path,
    addr: SocketAddr,
) -> std::io::Result<FixedServer> {
    serve_fixed_with_library(store, data_dir, addr, None)
}

/// [`serve_fixed`] with a library host, as [`start_with_library`].
pub fn serve_fixed_with_library(
    store: SharedStore,
    data_dir: &Path,
    addr: SocketAddr,
    library: Option<Arc<dyn LibraryHost>>,
) -> std::io::Result<FixedServer> {
    serve_fixed_as(store, data_dir, addr, library, false, None)
}

/// [`serve_fixed_with_library`] that also answers household exchanges
/// ([`wire::HOUSEHOLD_PATH`]), as the app's listener does.
pub fn serve_fixed_household(
    store: SharedStore,
    data_dir: &Path,
    addr: SocketAddr,
    library: Option<Arc<dyn LibraryHost>>,
) -> std::io::Result<FixedServer> {
    serve_fixed_as(store, data_dir, addr, library, true, None)
}

/// [`serve_fixed_household`] that also takes agent work, as
/// [`start_with_runs`]. For local tests: loopback alone, as all of these.
#[doc(hidden)]
pub fn serve_fixed_runs(
    store: SharedStore,
    data_dir: &Path,
    addr: SocketAddr,
    runs: Arc<Runs>,
) -> std::io::Result<FixedServer> {
    serve_fixed_as(store, data_dir, addr, None, true, Some(runs))
}

fn serve_fixed_as(
    store: SharedStore,
    data_dir: &Path,
    addr: SocketAddr,
    library: Option<Arc<dyn LibraryHost>>,
    household: bool,
    runs: Option<Arc<Runs>>,
) -> std::io::Result<FixedServer> {
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a fixed test address must be loopback",
        ));
    }
    let shared = Arc::new(Shared {
        loopback: true,
        household,
        runs,
        ..Shared::new(store, data_dir.to_path_buf(), library)
    });
    let listener = Listener::bind(addr, shared)?;
    Ok(FixedServer {
        addr: listener.addr,
        listener: Some(listener),
    })
}

struct Shared {
    store: SharedStore,
    data_dir: PathBuf,
    /// The browser's live library, when this Mac serves it.
    library: Option<Arc<dyn LibraryHost>>,
    /// One sync exchange at a time, so two never interleave their writes.
    sync_lock: Mutex<()>,
    replay: Mutex<ReplayGuard>,
    /// Who asked who is first ([`who_is_first`]).
    asks: Mutex<Asks>,
    session: Mutex<Option<(Instant, Vec<u8>)>>,
    /// The unproven connections and the working slots, by address.
    pools: Mutex<Pools>,
    /// The unproven connections held at once at most ([`unproven_for`]).
    max_unproven: usize,
    /// [`HEAD_WAIT`]; tests make it short.
    head_wait: Duration,
    /// The addresses whose large body is being read or answered now: each
    /// sends one at a time. Kept by address, never by the device a request
    /// names, so a stranger who knows a device's id holds a place only at
    /// its own address and never shuts the device out.
    large: Mutex<HashSet<IpAddr>>,
    /// Each linked device's address and time of its last proven request.
    heard: Mutex<HashMap<String, (IpAddr, i64)>>,
    /// Peers on loopback are served too: only the fixed test listener,
    /// which binds loopback alone, sets this.
    loopback: bool,
    /// Household exchanges are answered, and the hello names them.
    household: bool,
    /// The agent work of others here, when this Mac takes any.
    runs: Option<Arc<Runs>>,
}

/// How many files this process may have open, by its soft limit; None when
/// the system does not say.
fn open_files() -> Option<usize> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is one valid rlimit the call fills, and outlives it.
    let read = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    (read == 0).then(|| usize::try_from(limit.rlim_cur).unwrap_or(usize::MAX))
}

/// The unproven connections to hold at once when this process may open
/// `files` files: [`MAX_UNPROVEN`], or fewer so that strangers never take
/// more than half of them. A Mac app starts with 256 unless it asks for
/// more, and ro asks for none.
fn unproven_for(files: Option<usize>) -> usize {
    files
        .map_or(MAX_UNPROVEN, |files| files / 2 / FILES_PER_CONNECTION)
        .clamp(LEAST_UNPROVEN, MAX_UNPROVEN)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    fn new(store: SharedStore, data_dir: PathBuf, library: Option<Arc<dyn LibraryHost>>) -> Self {
        Self {
            store,
            data_dir,
            library,
            sync_lock: Mutex::new(()),
            replay: Mutex::new(ReplayGuard::default()),
            asks: Mutex::default(),
            session: Mutex::new(None),
            pools: Mutex::new(Pools::default()),
            max_unproven: unproven_for(open_files()),
            head_wait: HEAD_WAIT,
            large: Mutex::new(HashSet::new()),
            heard: Mutex::new(HashMap::new()),
            loopback: false,
            household: false,
            runs: None,
        }
    }

    /// The sidecar, or None before anything was ever paired.
    fn sidecar(&self) -> Option<Sidecar> {
        if !self.data_dir.join(SIDECAR_FILE).is_file() {
            return None;
        }
        Sidecar::open(&self.data_dir).ok()
    }

    /// Listen only while a device is paired and sync is on, or while this
    /// computer became its group's first one: the devices it keeps have no
    /// link to it yet. Pairings left unused too long go first.
    fn should_listen(&self, now: i64) -> bool {
        self.sidecar().is_some_and(|sidecar| {
            let _ = sidecar.purge_expired_links(now);
            sidecar.enabled().unwrap_or(false)
                && (sidecar.has_devices().unwrap_or(false)
                    || household::relink::awaits_devices(&sidecar).unwrap_or(false))
        })
    }
}

/// What the listener remembers of who asked who is first.
struct Asks {
    replay: ReplayGuard,
    /// Questions put to this computer's own addresses, by address and by asker.
    limit: household::relink::AskLimit,
    /// Every question read, by address.
    read: household::relink::AskLimit,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            replay: ReplayGuard::default(),
            limit: household::relink::AskLimit::default(),
            read: household::relink::AskLimit::of(household::relink::MAX_READ_A_MINUTE),
        }
    }
}

fn supervise(shared: &Arc<Shared>) {
    let mut listeners: BTreeMap<SocketAddr, Listener> = BTreeMap::new();
    // Addresses whose bind failure was already reported.
    let mut failed: BTreeSet<SocketAddr> = BTreeSet::new();
    loop {
        let wanted: Vec<SocketAddr> = if shared.should_listen(auth::now_unix()) {
            tailnet::local_addresses()
                .into_iter()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
                .collect()
        } else {
            Vec::new()
        };
        let gone: Vec<SocketAddr> = listeners
            .keys()
            .filter(|addr| !wanted.contains(addr))
            .copied()
            .collect();
        for addr in gone {
            if let Some(listener) = listeners.remove(&addr) {
                listener.stop();
            }
        }
        failed.retain(|addr| wanted.contains(addr));
        for addr in wanted {
            if listeners.contains_key(&addr) {
                continue;
            }
            match Listener::bind(addr, Arc::clone(shared)) {
                Ok(listener) => {
                    failed.remove(&addr);
                    listeners.insert(addr, listener);
                }
                Err(error) => {
                    if failed.insert(addr) {
                        eprintln!("sync: cannot listen on a tailnet address: {error}");
                    }
                }
            }
        }
        wait_for_rescan(RESCAN);
    }
}

struct Listener {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Listener {
    fn bind(addr: SocketAddr, shared: Arc<Shared>) -> std::io::Result<Self> {
        let socket = TcpListener::bind(addr)?;
        socket.set_nonblocking(true)?;
        let addr = socket.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("ro-sync-accept".into())
            .spawn(move || accept_loop(&socket, &shared, &flag))?;
        Ok(Self { addr, stop, thread })
    }

    /// Stops accepting and waits for the accept thread, at most one wait.
    fn stop(self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.thread.join();
    }
}

enum Wait {
    Readable,
    TimedOut,
    Failed,
}

/// Waits up to `ACCEPT_WAIT_MS` for a connection on `listener`.
fn wait_readable(listener: &TcpListener) -> Wait {
    let mut poll = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `poll` is one valid pollfd naming the listener's descriptor,
    // which stays open for the whole call.
    let ready = unsafe { libc::poll(&mut poll, 1, ACCEPT_WAIT_MS) };
    match ready {
        0 => Wait::TimedOut,
        1.. if poll.revents & libc::POLLIN != 0 => Wait::Readable,
        _ => Wait::Failed,
    }
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        match wait_readable(listener) {
            Wait::Readable => {}
            Wait::TimedOut => continue,
            // An interrupted wait or a socket error: pause instead of spinning.
            Wait::Failed => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        }
        match listener.accept() {
            Ok((stream, peer)) => dispatch(stream, peer.ip(), shared),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            // Out of descriptors or similar: wait instead of spinning.
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// An address's one large body at a time: let go when dropped.
struct LargeBody<'a> {
    shared: &'a Shared,
    peer: IpAddr,
}

impl Drop for LargeBody<'_> {
    fn drop(&mut self) {
        lock(&self.shared.large).remove(&self.peer);
    }
}

impl Shared {
    /// Takes the large-body place of `peer`; None when a large body from
    /// it is already being read or answered.
    fn take_large(&self, peer: IpAddr) -> Option<LargeBody<'_>> {
        if !lock(&self.large).insert(peer) {
            return None;
        }
        Some(LargeBody { shared: self, peer })
    }

    /// Remembers that `device` proved a request from `peer` at `now`.
    fn heard_from(&self, device: &str, peer: IpAddr, now: i64) {
        let mut heard = lock(&self.heard);
        if !heard.contains_key(device) && heard.len() >= MAX_HEARD {
            if let Some(oldest) = heard
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(id, _)| id.clone())
            {
                heard.remove(&oldest);
            }
        }
        heard.insert(device.to_owned(), (peer, now));
    }

    /// Whether a large body whose head is not proven may be read from
    /// `peer` for `device`: from the address the device last proved itself
    /// from, or from anywhere when that was longer than [`HEARD_FOR_SECS`]
    /// ago or never since this computer started. Only devices built before
    /// head signatures send such a body.
    fn may_send_unproven(&self, device: &str, peer: IpAddr, now: i64) -> bool {
        match lock(&self.heard).get(device) {
            Some((at, when)) if now.saturating_sub(*when) <= HEARD_FOR_SECS => *at == peer,
            _ => true,
        }
    }

    /// Whether `device` proved a request from `peer` within
    /// [`HEARD_FOR_SECS`]: a device built before head signatures, at that
    /// address, gets a working slot and the longer wait.
    fn last_proven_from(&self, device: &str, peer: IpAddr, now: i64) -> bool {
        lock(&self.heard)
            .get(device)
            .is_some_and(|(at, when)| *at == peer && now.saturating_sub(*when) <= HEARD_FOR_SECS)
    }

    /// Whether a device last proved itself from `peer`, however long ago
    /// since this computer started. It earns only a place to prove itself in.
    fn proved_from(&self, peer: IpAddr) -> bool {
        lock(&self.heard).values().any(|(at, _)| *at == peer)
    }

    /// Takes an unproven place for a new connection from `peer`; false
    /// when none is free. The places past the pool are for an address a
    /// device proved itself from ([`KEPT_FOR_PROVEN`]).
    fn admit(&self, peer: IpAddr) -> bool {
        let kept = if self.proved_from(peer) {
            KEPT_FOR_PROVEN
        } else {
            0
        };
        lock(&self.pools).enter(peer, self.max_unproven + kept)
    }

    /// Moves a connection from `peer` that proved linked `device` to a
    /// working slot; false when none is free, and its seat is unchanged.
    fn promote(&self, peer: IpAddr, device: &str, seat: &mut Seat) -> bool {
        lock(&self.pools).promote(peer, device, seat)
    }

    fn release(&self, peer: IpAddr, seat: Seat) {
        lock(&self.pools).leave(peer, seat);
    }
}

/// Where a connection sits: unproven, or in a working slot.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seat {
    Unproven,
    /// In a working slot, for this linked device.
    Working(String),
}

/// The connections held now, as plain counts: the unproven pool
/// ([`MAX_UNPROVEN`], [`MAX_UNPROVEN_PER_PEER`]) and the working slots
/// ([`MAX_CONNECTIONS`], [`MAX_CONNECTIONS_PER_PEER`],
/// [`MAX_CONNECTIONS_PER_DEVICE`]).
#[derive(Default)]
struct Pools {
    unproven: Pool,
    working: Pool,
    /// The working slots each linked device holds.
    by_device: HashMap<String, usize>,
}

#[derive(Default)]
struct Pool {
    held: usize,
    by_peer: HashMap<IpAddr, usize>,
}

impl Pool {
    fn take(&mut self, peer: IpAddr, most: usize, most_per_peer: usize) -> bool {
        let at_peer = self.by_peer.get(&peer).copied().unwrap_or(0);
        if self.held >= most || at_peer >= most_per_peer {
            return false;
        }
        self.held += 1;
        self.by_peer.insert(peer, at_peer + 1);
        true
    }

    fn give_back(&mut self, peer: IpAddr) {
        if let Some(at_peer) = self.by_peer.get_mut(&peer) {
            *at_peer = at_peer.saturating_sub(1);
            if *at_peer == 0 {
                self.by_peer.remove(&peer);
            }
            self.held = self.held.saturating_sub(1);
        }
    }
}

impl Pools {
    fn enter(&mut self, peer: IpAddr, most: usize) -> bool {
        self.unproven.take(peer, most, MAX_UNPROVEN_PER_PEER)
    }

    fn promote(&mut self, peer: IpAddr, device: &str, seat: &mut Seat) -> bool {
        if matches!(seat, Seat::Working(_)) {
            return true;
        }
        let held = self.by_device.get(device).copied().unwrap_or(0);
        if held >= MAX_CONNECTIONS_PER_DEVICE
            || !self
                .working
                .take(peer, MAX_CONNECTIONS, MAX_CONNECTIONS_PER_PEER)
        {
            return false;
        }
        self.by_device.insert(device.to_owned(), held + 1);
        self.unproven.give_back(peer);
        *seat = Seat::Working(device.to_owned());
        true
    }

    fn leave(&mut self, peer: IpAddr, seat: Seat) {
        match seat {
            Seat::Unproven => self.unproven.give_back(peer),
            Seat::Working(device) => {
                self.working.give_back(peer);
                if let Some(held) = self.by_device.get_mut(&device) {
                    *held = held.saturating_sub(1);
                    if *held == 0 {
                        self.by_device.remove(&device);
                    }
                }
            }
        }
    }
}

/// Whether a connection from `peer` is served at all. The listeners bind
/// tailnet addresses only and every request is signed; this is one more
/// wall, so a peer that is not on the tailnet is closed before a byte of
/// its request is read.
fn peer_allowed(peer: IpAddr, loopback: bool) -> bool {
    tailnet::is_tailnet(peer) || (loopback && peer.to_canonical().is_loopback())
}

fn dispatch(stream: TcpStream, peer: IpAddr, shared: &Arc<Shared>) {
    if !peer_allowed(peer, shared.loopback) {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    if !shared.admit(peer) {
        return;
    }
    let worker = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("ro-sync-request".into())
        .spawn(move || {
            let seat = serve_connection(&stream, peer, &worker);
            worker.release(peer, seat);
        });
    if spawned.is_err() {
        shared.release(peer, Seat::Unproven);
    }
}

/// Serves one connection that holds an unproven place; returns the seat it
/// holds at the end, for the caller to release.
fn serve_connection(stream: &TcpStream, peer: IpAddr, shared: &Shared) -> Seat {
    let mut seat = Seat::Unproven;
    let configured = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(IO_TIMEOUT)))
        .and_then(|()| stream.set_write_timeout(Some(IO_TIMEOUT)));
    if configured.is_ok() {
        let deadline = Instant::now() + EXCHANGE_DEADLINE;
        // Short waits until the request proves its device.
        let head_deadline = Instant::now() + shared.head_wait;
        let mut reader = BufReader::new(http::DeadlineStream::new(
            stream,
            head_deadline,
            shared.head_wait,
        ));
        let here = stream.local_addr().ok().map(|at| at.ip());
        if let Some(reply) = respond(
            shared,
            (peer, here),
            &mut seat,
            &mut reader,
            deadline,
            auth::now_unix(),
        ) {
            let mut writer = stream;
            let reply_ts = auth::now_unix();
            let ts = reply_ts.to_string();
            let signature;
            let mut headers = Vec::new();
            if let Some(signer) = &reply.signer {
                signature = auth::sign(
                    &signer.secret,
                    auth::REPLY_METHOD,
                    &signer.path,
                    reply_ts,
                    &signer.nonce,
                    &reply.body,
                );
                headers.push((auth::HEADER_TS, ts.as_str()));
                headers.push((auth::HEADER_SIG, signature.as_str()));
            }
            let _ = http::write_response(&mut writer, reply.status, &headers, &reply.body);
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    seat
}

struct Signer {
    secret: zeroize::Zeroizing<Vec<u8>>,
    path: String,
    nonce: String,
}

struct Reply {
    status: u16,
    /// Wiped when it goes: it may hold the result of a run.
    body: zeroize::Zeroizing<Vec<u8>>,
    /// Set once the request proved its device; the reply is then signed.
    signer: Option<Signer>,
}

fn plain(status: u16, error: &str) -> Reply {
    Reply {
        status,
        body: format!(r#"{{"error":"{error}"}}"#).into_bytes().into(),
        signer: None,
    }
}

fn unauthorized() -> Reply {
    plain(401, "unauthorized")
}

fn http_failure(error: &HttpError) -> Option<Reply> {
    match error {
        HttpError::Malformed => Some(plain(400, "malformed")),
        HttpError::TooLarge => Some(plain(413, "too_large")),
        HttpError::TimedOut => Some(plain(408, "timed_out")),
        HttpError::Io => None,
    }
}

/// The request's auth headers, when each is present and well formed.
struct Claim<'a> {
    device: &'a str,
    ts: i64,
    nonce: &'a str,
    signature: &'a str,
}

fn claim(head: &Head) -> Option<Claim<'_>> {
    let short_token = |text: &&str| {
        !text.is_empty()
            && text.len() <= MAX_ID_CHARS
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    Some(Claim {
        device: head.header(auth::HEADER_DEVICE).filter(short_token)?,
        ts: head.header(auth::HEADER_TS)?.parse().ok()?,
        nonce: head.header(auth::HEADER_NONCE).filter(short_token)?,
        signature: head.header(auth::HEADER_SIG).filter(short_token)?,
    })
}

/// Reads and answers one request; None when the peer went away or no
/// working slot was free. The reader's waits stay short until the request
/// proves its device; then it takes a working slot (`seat`) and its waits
/// last until `deadline` ([`http::Lengthen`]). Naming a known device is
/// not proof: its id is in the QR.
///
/// `here` is this computer's address the connection came in at, when known.
fn respond<R: Read + http::Lengthen>(
    shared: &Shared,
    (peer, here): (IpAddr, Option<IpAddr>),
    seat: &mut Seat,
    reader: &mut BufReader<R>,
    deadline: Instant,
    now: i64,
) -> Option<Reply> {
    let head = match http::read_head(reader, deadline) {
        Ok(head) => head,
        Err(error) => return http_failure(&error),
    };
    let [method, path, version] = &head.start;
    if version != "HTTP/1.1" {
        return Some(plain(400, "malformed"));
    }
    // A device of the group that has no link here asks who is first: read
    // on the short wait, in an unproven place, and only when it is short. It
    // proves itself by its record key.
    if shared.household && (method.as_str(), path.as_str()) == ("POST", wire::RELINK_PATH) {
        return Some(who_is_first(
            shared,
            (peer, here),
            &head,
            reader,
            deadline,
            now,
        ));
    }
    let Some(claim) = claim(&head) else {
        return Some(unauthorized());
    };
    // A request stamped outside the window is read only to answer it with
    // this computer's time, signed, and only when it is short.
    let fresh = auth::timestamp_fresh(claim.ts, now);
    if !fresh
        && !matches!(
            head.content_length(MAX_BODY_BYTES),
            Ok(length) if length <= wire::MAX_CLOCK_ANSWERED_BYTES
        )
    {
        return Some(unauthorized());
    }
    let Some(sidecar) = shared.sidecar() else {
        return Some(unauthorized());
    };
    // An expired pairing is removed here and never answered. A device the
    // owner has not approved signs with the secret its code carried until it
    // asked to link, and with the key its request made after that.
    let stage = match sidecar.link_state(claim.device, now) {
        Ok(LinkState::Linked) => Stage::Linked,
        Ok(LinkState::Waiting { .. }) => Stage::Waiting,
        Ok(LinkState::Asking(asking)) => Stage::Asking {
            expires_at: asking.expires_at,
        },
        Ok(LinkState::Expired | LinkState::Gone) => {
            let asks_household = shared.household
                && (method.as_str(), path.as_str()) == ("POST", wire::HOUSEHOLD_PATH);
            return Some(match asks_household {
                true => turned_away(&sidecar, &head, reader, deadline),
                false => unauthorized(),
            });
        }
        Err(_) => return Some(plain(500, "state")),
    };
    let secret = match sidecar.device_secret(claim.device) {
        Ok(Some(secret)) => secret,
        Ok(None) => return Some(unauthorized()),
        Err(_) => return Some(plain(500, "state")),
    };
    let asking_key = match stage {
        Stage::Asking { .. } => match sidecar.asking_secret(claim.device) {
            Ok(Some(key)) => Some(key),
            Ok(None) => return Some(unauthorized()),
            Err(_) => return Some(plain(500, "state")),
        },
        Stage::Linked | Stage::Waiting => None,
    };
    // The body is read before its signature can be checked, so only the
    // routes that carry much may send much.
    let linked = matches!(stage, Stage::Linked);
    let carries_much = linked
        && method.as_str() == "POST"
        && matches!(
            path.as_str(),
            "/v1/sync" | wire::STATE_PATH | wire::HOUSEHOLD_PATH
        );
    let is_run = (method.as_str(), path.as_str()) == ("POST", wire::RUN_PATH);
    let cap = if carries_much {
        MAX_BODY_BYTES
    } else if linked && is_run {
        wire::MAX_RUN_BODY_BYTES
    } else {
        SMALL_BODY_BYTES
    };
    let length = match head.content_length(cap) {
        Ok(length) => length,
        Err(error) => return http_failure(&error),
    };
    // A head signature proves the device before its body is read: None
    // when there is none (a device built before head signatures).
    let head_proven = head.header(auth::HEADER_HEAD_SIG).map(|head_signature| {
        let by = |key: &[u8]| {
            auth::verify_head(
                key,
                method,
                path,
                claim.ts,
                claim.nonce,
                length as u64,
                head_signature,
            )
        };
        by(&secret) || asking_key.as_ref().is_some_and(|key| by(key))
    });
    // A linked device's proven head, or one built before head signatures at
    // the address it last proved itself from, takes a working slot and the
    // usual time. Anything else is read on the short wait it started with,
    // in its unproven place: also a device not allowed yet, whose secret is
    // in the code anyone may have seen.
    let trusted = linked
        && match head_proven {
            Some(proven) => proven,
            None => shared.last_proven_from(claim.device, peer, now),
        };
    if trusted {
        if !shared.promote(peer, claim.device, seat) {
            return None;
        }
        reader.get_mut().lengthen(deadline, IO_TIMEOUT);
    }
    // A large body takes memory until it is answered, so it is read only
    // for a head that proves its device (or, from a device built before
    // head signatures, from where that device was last heard), and one at a
    // time for each address. Another is refused unread, as if the route
    // carried little; the device sends it again at its next round.
    let _large = if length > SMALL_BODY_BYTES {
        let proven = match head_proven {
            Some(true) => true,
            Some(false) => return Some(unauthorized()),
            None => shared.may_send_unproven(claim.device, peer, now),
        };
        if !proven {
            return http_failure(&HttpError::TooLarge);
        }
        match shared.take_large(peer) {
            Some(place) => Some(place),
            None => return http_failure(&HttpError::TooLarge),
        }
    } else {
        None
    };
    // It may hold the request of a run: wiped when it goes.
    let body = match http::read_body(reader, length, deadline) {
        Ok(body) => zeroize::Zeroizing::new(body),
        Err(error) => return http_failure(&error),
    };
    let proves = |key: &[u8]| {
        auth::verify(
            key,
            method,
            path,
            claim.ts,
            claim.nonce,
            &body,
            claim.signature,
        )
    };
    // The key that proved the request signs the reply.
    let (key, by_asking_key) = match asking_key {
        Some(key) if proves(&key) => (key, true),
        _ if proves(&secret) => (secret, false),
        _ => return Some(unauthorized()),
    };
    // The whole request proved a linked device: it is answered from a
    // working slot, as a proven head would have been.
    if linked && !shared.promote(peer, claim.device, seat) {
        return None;
    }
    if !fresh {
        let refusal = wire::ClockRefusal {
            error: wire::CLOCK_REFUSAL.to_owned(),
            now,
        };
        return Some(Reply {
            status: 401,
            body: wire::encode(&refusal).unwrap_or_default().into(),
            signer: Some(Signer {
                secret: key,
                path: path.clone(),
                nonce: claim.nonce.to_owned(),
            }),
        });
    }
    if !lock(&shared.replay).admit(claim.signature, claim.ts, now) {
        return Some(unauthorized());
    }
    let signer = Signer {
        secret: key,
        path: path.clone(),
        nonce: claim.nonce.to_owned(),
    };
    let signed = |status: u16, body: Vec<u8>| Reply {
        status,
        body: body.into(),
        signer: Some(signer),
    };
    match stage {
        Stage::Linked => {}
        // Asked already and signed with the key the request made: it waits
        // for the owner, and nothing else is answered.
        Stage::Asking { expires_at } if by_asking_key => {
            if (method.as_str(), path.as_str()) == ("POST", wire::WITHDRAW_PATH) {
                return Some(withdraw(&sidecar, claim.device, signed));
            }
            return Some(signed(403, not_approved(None, Some(expires_at))));
        }
        // Before any device asked, the code's secret may withdraw the code.
        // Once one asked, only its new key may: another holder of the code
        // must not make a contested request quietly go away.
        Stage::Waiting if (method.as_str(), path.as_str()) == ("POST", wire::WITHDRAW_PATH) => {
            return Some(withdraw(&sidecar, claim.device, signed));
        }
        Stage::Waiting | Stage::Asking { .. } => {
            if (method.as_str(), path.as_str()) != ("POST", "/v1/link") {
                return Some(signed(403, not_approved(None, None)));
            }
            let request = match wire::decode::<LinkRequest>(&body) {
                Ok(request) if request.validate().is_ok() && request.device_id == claim.device => {
                    request
                }
                _ => return Some(signed(400, br#"{"error":"refused"}"#.to_vec())),
            };
            return Some(
                match sidecar.ask_to_link(
                    claim.device,
                    &request.share,
                    request.model.as_deref(),
                    now,
                ) {
                    Ok(AskOutcome::Asked { value, expires_at }) => {
                        signed(403, not_approved(Some(value), Some(expires_at)))
                    }
                    Ok(AskOutcome::Used) => signed(409, hub::CODE_USED_BODY.to_vec()),
                    Ok(AskOutcome::NotWaiting) => unauthorized(),
                    Err(_) => plain(500, "state"),
                },
            );
        }
    }
    // The device may have been removed while the request was read: only a
    // device that is linked now is answered.
    match sidecar.link_state(claim.device, now) {
        Ok(LinkState::Linked) => shared.heard_from(claim.device, peer, now),
        Ok(_) => return Some(unauthorized()),
        Err(_) => return Some(plain(500, "state")),
    }
    if !sidecar.enabled().unwrap_or(false) {
        return Some(signed(503, hub::SYNC_OFF_BODY.to_vec()));
    }
    let result = match (method.as_str(), path.as_str()) {
        // The first request a newly approved device makes: from now on the
        // Mac has heard from it, and no longer says it waits for it.
        ("GET", "/v1/hello") => sidecar
            .record_contact(claim.device, now, None)
            .map_err(HubError::from)
            .and_then(|()| hub::hello(shared.store.as_ref(), &sidecar, shared.library.as_deref()))
            .map(|mut hello| {
                if shared.household {
                    hello
                        .features
                        .extend(wire::HOUSEHOLD_FEATURES.map(str::to_owned));
                }
                // Read each time: the application may take work now and not later.
                if shared.runs.as_ref().is_some_and(|runs| runs.offers()) {
                    hello.features.push(wire::FEATURE_HOUSEHOLD_RUN.to_owned());
                }
                hello
            })
            .and_then(|hello| encode(&hello)),
        ("POST", "/v1/sync") => wire::decode::<SyncRequest>(&body)
            .map_err(HubError::from)
            .and_then(|request| {
                let _one_at_a_time = lock(&shared.sync_lock);
                hub::handle_sync(shared.store.as_ref(), &sidecar, claim.device, request, now)
            })
            .and_then(|response| encode(&response)),
        ("GET", "/v1/session") => session(shared),
        // A Mac without a library answers as one from before it.
        ("POST", wire::STATE_PATH) => match shared.library.as_deref() {
            Some(host) => wire::decode::<StateRequest>(&body)
                .map_err(HubError::from)
                .and_then(|request| {
                    let _one_at_a_time = lock(&shared.sync_lock);
                    hub::handle_state(host, &sidecar, claim.device, request, now)
                })
                .and_then(|exchange| encode(&exchange.response)),
            None => return Some(signed(404, br#"{"error":"not_found"}"#.to_vec())),
        },
        ("POST", wire::RUN_PATH) => {
            return Some(match &shared.runs {
                Some(runs) => answer_run(runs, &sidecar, claim.device, &body, signed),
                // As a Mac from before runs answers.
                None => signed(404, br#"{"error":"not_found"}"#.to_vec()),
            });
        }
        (_, wire::RUN_PATH) if shared.runs.is_some() => {
            return Some(signed(405, br#"{"error":"method"}"#.to_vec()))
        }
        ("POST", wire::HOUSEHOLD_PATH) if shared.household => {
            // The caller's word that it is there counts from now, and not from
            // when the exchange before this one is done.
            if let Some(runs) = &shared.runs {
                if let Ok(NearWord { near: Some(near) }) = wire::decode(&body) {
                    runs.heard(&near);
                }
            }
            let me = household::Me {
                name: hub::own_name(&sidecar, shared.library.as_deref())
                    .unwrap_or_else(|| household::model_word(&own_kind()).to_owned()),
                kind: own_kind(),
                listen: None,
            };
            let answered = {
                let _one_at_a_time = lock(&shared.sync_lock);
                household::answer(
                    &sidecar,
                    &me,
                    claim.device,
                    &body,
                    &hushall::SystemClock::new(),
                )
            };
            return Some(match answered {
                // Heard from: the computer reads as awake on this one. A
                // failure here costs only that word, never the exchange.
                Ok(body) => {
                    let _ = sidecar.record_contact(claim.device, now, None);
                    signed(200, body)
                }
                Err(household::HouseholdError::Removed) => signed(
                    410,
                    household::gone_answer(&sidecar, &body)
                        .unwrap_or_else(|| br#"{"error":"removed"}"#.to_vec()),
                ),
                Err(household::HouseholdError::NotThatMember) => {
                    signed(409, br#"{"error":"member"}"#.to_vec())
                }
                Err(household::HouseholdError::Unreadable) => {
                    signed(400, br#"{"error":"refused"}"#.to_vec())
                }
                // A build from before a device's id was its key: it is told
                // to update, and nothing it sent is kept.
                Err(household::HouseholdError::Outdated) => signed(
                    426,
                    format!(r#"{{"error":"{}"}}"#, wire::UPDATE_REFUSAL).into_bytes(),
                ),
                // It is in another group, or follows another code.
                Err(household::HouseholdError::OtherGroup) => {
                    signed(409, br#"{"error":"group"}"#.to_vec())
                }
                // Start over runs, or this computer has not founded its
                // group yet: the caller tries again at its next round.
                Err(household::HouseholdError::Busy) => {
                    signed(503, br#"{"error":"busy"}"#.to_vec())
                }
                Err(household::HouseholdError::Sidecar(_)) => plain(500, "state"),
            });
        }
        (_, "/v1/hello" | "/v1/sync" | "/v1/session" | wire::STATE_PATH) => {
            return Some(signed(405, br#"{"error":"method"}"#.to_vec()))
        }
        _ => return Some(signed(404, br#"{"error":"not_found"}"#.to_vec())),
    };
    Some(match result {
        Ok(body) => signed(200, body),
        Err(error) => signed(error.status(), br#"{"error":"refused"}"#.to_vec()),
    })
}

/// The answer to a household request over a link that is gone: when the
/// member it names left or was removed, this computer's own signed word that
/// it did ([`household::gone_answer`]), so a device whose leave arrived and
/// whose answer was lost learns it; else the plain refusal. Read on the
/// short wait, in an unproven place, and only when it is short.
fn turned_away<R: Read>(
    sidecar: &Sidecar,
    head: &Head,
    reader: &mut BufReader<R>,
    deadline: Instant,
) -> Reply {
    let body = head
        .content_length(SMALL_BODY_BYTES)
        .ok()
        .and_then(|length| http::read_body(reader, length, deadline).ok());
    match body.and_then(|body| household::gone_answer(sidecar, &body)) {
        Some(body) => Reply {
            status: 410,
            body: body.into(),
            signer: None,
        },
        None => unauthorized(),
    }
}

/// The answer to a device that asks who is first ([`household::relink`]).
/// `here` is the address the question came in at. Only a question put to an
/// address of this computer counts against what its asker may ask: many names
/// that lead here use up none of it.
fn who_is_first<R: Read>(
    shared: &Shared,
    (peer, here): (IpAddr, Option<IpAddr>),
    head: &Head,
    reader: &mut BufReader<R>,
    deadline: Instant,
    now: i64,
) -> Reply {
    let may_ask = |who: &str| lock(&shared.asks).limit.admit(who, now);
    let peer = peer.to_canonical().to_string();
    if !lock(&shared.asks).read.admit(&peer, now) {
        return plain(429, "too_often");
    }
    let Some(sidecar) = shared.sidecar() else {
        return unauthorized();
    };
    if !sidecar.enabled().unwrap_or(false) {
        return unauthorized();
    }
    let Some(body) = head
        .content_length(wire::MAX_RELINK_BYTES)
        .ok()
        .and_then(|length| http::read_body(reader, length, deadline).ok())
    else {
        return unauthorized();
    };
    match household::relink::is_put_here(&sidecar, here, &body) {
        Ok(true) if may_ask(&peer) => {}
        Ok(true) => return plain(429, "too_often"),
        Ok(false) => return unauthorized(),
        Err(_) => return plain(500, "state"),
    }
    // By a memory of its own: these questions push no real request out of the
    // one that keeps a signed request from being sent twice.
    let mut fresh = |asker: &hushall::DeviceId, signature: &str, at: i64| {
        may_ask(asker.as_str())
            && (!auth::timestamp_fresh(at, now)
                || lock(&shared.asks).replay.admit(signature, at, now))
    };
    let answered = {
        let _one_at_a_time = lock(&shared.sync_lock);
        household::relink::answer(&sidecar, here, &body, now, &mut fresh)
    };
    match answered {
        Ok(Some(body)) => Reply {
            status: 200,
            body: body.into(),
            signer: None,
        },
        Ok(None) => unauthorized(),
        Err(household::HouseholdError::Busy) => plain(503, "busy"),
        Err(_) => plain(500, "state"),
    }
}

/// What a household request says of its sender being there
/// ([`wire::HouseholdRequest::near`]); the exchange reads the rest.
#[derive(serde::Deserialize)]
struct NearWord {
    #[serde(default)]
    near: Option<serde_json::Value>,
}

/// Answers an ask about agent work here ([`wire::RunRequest`]) from linked
/// device `device`, which proved the request. It waits for no exchange: a start
/// is good for two minutes only.
fn answer_run(
    runs: &Arc<Runs>,
    sidecar: &Sidecar,
    device: &str,
    body: &[u8],
    signed: impl FnOnce(u16, Vec<u8>) -> Reply,
) -> Reply {
    let request = match wire::decode::<RunRequest>(body) {
        Ok(request) if request.validate().is_ok() => request,
        _ => return signed(400, br#"{"error":"refused"}"#.to_vec()),
    };
    // Whose link it is, as its first household exchange bound it.
    let from = match sidecar.household_members() {
        Ok(members) => members
            .get(device)
            .and_then(|member| hushall::DeviceId::new(member.as_str()).ok()),
        Err(_) => return plain(500, "state"),
    };
    let Some(from) = from else {
        return signed(409, br#"{"error":"member"}"#.to_vec());
    };
    let response = match runs.answer(&from, &request) {
        Ok(Answered::Ran(ran)) => RunResponse::new(&ran, None),
        Ok(Answered::Result(ran, text)) => RunResponse::new(&ran, Some(text.bytes())),
        // With no reason: nothing sure can be said.
        Ok(Answered::Silent) => return signed(409, br#"{"error":"run"}"#.to_vec()),
        Ok(Answered::Busy) => return signed(503, br#"{"error":"busy"}"#.to_vec()),
        Err(_) => return plain(500, "state"),
    };
    match response.and_then(|response| wire::encode(&response)) {
        Ok(body) => signed(200, body),
        Err(_) => plain(500, "state"),
    }
}

/// This computer's kind, as the household records it.
fn own_kind() -> String {
    crate::identity::DeviceKind::this_computer()
        .unwrap_or(crate::identity::DeviceKind::Mac)
        .as_str()
        .to_owned()
}

/// Drops the request (or the unused code) of a device that withdrew it. One
/// the owner approved in the meantime stays: removing it is his.
fn withdraw(sidecar: &Sidecar, device: &str, signed: impl FnOnce(u16, Vec<u8>) -> Reply) -> Reply {
    match sidecar.cancel_link(device) {
        Ok(true) => signed(200, b"{}".to_vec()),
        Ok(false) => unauthorized(),
        Err(_) => plain(500, "state"),
    }
}

/// How far the requesting device's pairing has come.
#[derive(Clone, Copy)]
enum Stage {
    Linked,
    Waiting,
    Asking { expires_at: i64 },
}

/// The body of the signed refusal a device the owner has not approved gets.
fn not_approved(value: Option<String>, expires_at: Option<i64>) -> Vec<u8> {
    wire::encode(&NotApproved::new(value, expires_at))
        .unwrap_or_else(|_| br#"{"error":"not_approved"}"#.to_vec())
}

fn encode<T: serde::Serialize>(message: &T) -> Result<Vec<u8>, HubError> {
    Ok(wire::encode(message)?)
}

/// The session view, read from the store at most every
/// [`SESSION_MIN_INTERVAL`]: reading it flushes and re-checks the store.
fn session(shared: &Shared) -> Result<Vec<u8>, HubError> {
    let mut cached = lock(&shared.session);
    if let Some((read_at, body)) = cached.as_ref() {
        if read_at.elapsed() < SESSION_MIN_INTERVAL {
            return Ok(body.clone());
        }
    }
    let body = encode(&hub::mac_session(shared.store.as_ref())?)?;
    *cached = Some((Instant::now(), body.clone()));
    Ok(body)
}

#[cfg(test)]
mod tests {
    mod runs;

    use super::*;
    use crate::client::{self, Introduction, PairingLink, SyncError};
    use crate::test_support::{add, set, store_with_profile, visits};
    use std::io::Write;
    use std::sync::atomic::AtomicUsize;

    struct Fixture {
        _dir: tempfile::TempDir,
        dir: PathBuf,
        mac_store: SharedStore,
        mac_profile: ro_core::ids::ProfileId,
        server: FixedServer,
        link: PairingLink,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let (mac_store, mac_profile) = store_with_profile();
        let sidecar = Sidecar::open(&path).unwrap();
        let device = sidecar.add_device("iphone", 1).unwrap();
        let server = serve_fixed(
            Arc::clone(&mac_store),
            &path,
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        let link = PairingLink::new(
            sidecar.mac_id().unwrap(),
            device.id,
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &device.secret,
        )
        .unwrap();
        Fixture {
            _dir: dir,
            dir: path,
            mac_store,
            mac_profile,
            server,
            link,
        }
    }

    /// Sends raw bytes and returns the reply's status.
    fn raw(addr: SocketAddr, request: &[u8]) -> u16 {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(request).unwrap();
        let mut reader = BufReader::new(&stream);
        let head = http::read_head(&mut reader, Instant::now() + Duration::from_secs(10)).unwrap();
        head.start[1].parse().unwrap()
    }

    fn signed_request(
        link: &PairingLink,
        secret: &[u8],
        path: &str,
        ts: i64,
        nonce: &str,
        body: &[u8],
        length: Option<usize>,
    ) -> Vec<u8> {
        let sig = auth::sign(secret, "POST", path, ts, nonce, body);
        let length = length.unwrap_or(body.len());
        let mut out = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\nX-ZS-Device: {}\r\nX-ZS-Ts: {ts}\r\nX-ZS-Nonce: {nonce}\r\nX-ZS-Sig: {sig}\r\n\r\n",
            link.device_id
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn a_phone_syncs_over_loopback_and_reads_the_session() {
        let fx = fixture();
        let (phone_store, phone_profile) = store_with_profile();
        let phone_dir = tempfile::tempdir().unwrap();
        add(
            fx.mac_store.as_ref(),
            fx.mac_profile,
            &[("https://mac.example/", 1000)],
        );
        add(
            phone_store.as_ref(),
            phone_profile,
            &[("https://phone.example/", 2000)],
        );

        let hello = client::hello(&fx.link).unwrap();
        assert_eq!(hello.mac_id, fx.link.mac_id);
        assert_eq!(hello.profile, Some(fx.mac_profile.to_string()));

        let report =
            client::sync_once(Arc::clone(&phone_store), phone_dir.path(), &fx.link).unwrap();
        assert!(report.complete);
        let expected = set(&[
            ("https://mac.example/", 1000),
            ("https://phone.example/", 2000),
        ]);
        assert_eq!(visits(fx.mac_store.as_ref(), fx.mac_profile), expected);
        assert_eq!(visits(phone_store.as_ref(), phone_profile), expected);
        assert_eq!(
            client::last_sync_at(phone_dir.path(), &fx.link).unwrap(),
            Some(report.synced_at)
        );

        let session = client::fetch_mac_session(&fx.link).unwrap();
        assert_eq!(session.spaces.len(), 1);
        assert_eq!(session.spaces[0].name, "Space");
    }

    #[test]
    fn a_phone_exchanges_the_library_over_loopback() {
        use crate::library::tests::{id, library};
        use crate::library::{Op, PhoneLibrary, Section};
        use crate::presence::{Presence, PresenceTab};
        let dir = tempfile::tempdir().unwrap();
        let (mac_store, _) = store_with_profile();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let device = sidecar.add_device("iPad", 1).unwrap();
        let host = Arc::new(crate::test_support::MemoryHost::new(library(), Vec::new()));
        let server = serve_fixed_with_library(
            Arc::clone(&mac_store),
            dir.path(),
            "127.0.0.1:0".parse().unwrap(),
            Some(Arc::clone(&host) as Arc<dyn LibraryHost>),
        )
        .unwrap();
        let link = PairingLink::new(
            sidecar.mac_id().unwrap(),
            device.id,
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &device.secret,
        )
        .unwrap();
        assert_eq!(
            client::hello(&link).unwrap().features,
            [wire::FEATURE_STATE]
        );

        let mut lib = PhoneLibrary::default();
        let presence = Presence::bounded([PresenceTab {
            url: "https://reading.example/".into(),
            title: "Reading".into(),
            space: Some(id(2)),
            active: true,
        }]);
        let outcome = client::sync_state(
            &link,
            &mut lib,
            Some(presence),
            Introduction {
                kind: Some("iPad"),
                name: None,
            },
            &[],
        )
        .unwrap();
        let client::StateSync::Synced { devices, .. } = outcome else {
            panic!("this Mac serves the library");
        };
        assert_eq!(devices.len(), 1, "only the Mac: the asker is not listed");
        assert_eq!(lib.view().spaces, host.library().spaces);
        assert_eq!(host.changes(), 1, "its open tabs are new");

        let added = lib.edit(Op::ItemAdd {
            id: id(40),
            space: id(2),
            section: Section::Essentials,
            url: "https://pad.example/".into(),
            title: "Pad".into(),
            before: None,
            folder: None,
        });
        assert_eq!(added, Ok(crate::library::Outcome::Applied));
        client::sync_state(&link, &mut lib, None, Introduction::default(), &[]).unwrap();
        assert!(lib.queue.is_empty());
        assert_eq!(host.library().spaces[1].essentials.len(), 2);
        assert_eq!(lib.view().spaces, host.library().spaces);
        assert_eq!(host.changes(), 2);
        // Nothing changed: no document comes back.
        let version = lib.version.clone();
        client::sync_state(&link, &mut lib, None, Introduction::default(), &[]).unwrap();
        assert_eq!(lib.version, version);
    }

    #[test]
    fn an_old_mac_answers_not_found_and_history_still_syncs() {
        let fx = fixture();
        let (phone_store, _) = store_with_profile();
        let phone_dir = tempfile::tempdir().unwrap();
        assert!(client::hello(&fx.link).unwrap().features.is_empty());
        let mut lib = crate::library::PhoneLibrary::default();
        assert_eq!(
            client::sync_state(&fx.link, &mut lib, None, Introduction::default(), &[]).unwrap(),
            client::StateSync::Unsupported
        );
        let report = client::sync_once(phone_store, phone_dir.path(), &fx.link).unwrap();
        assert!(report.complete);
    }

    #[test]
    fn a_device_waiting_for_approval_gets_no_library() {
        let dir = tempfile::tempdir().unwrap();
        let (mac_store, _) = store_with_profile();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let waiting = sidecar
            .add_pending_device("iPad", auth::now_unix())
            .unwrap();
        let host = Arc::new(crate::test_support::MemoryHost::new(
            crate::library::tests::library(),
            Vec::new(),
        ));
        let server = serve_fixed_with_library(
            mac_store,
            dir.path(),
            "127.0.0.1:0".parse().unwrap(),
            Some(Arc::clone(&host) as Arc<dyn LibraryHost>),
        )
        .unwrap();
        let link = PairingLink::new(
            sidecar.mac_id().unwrap(),
            waiting.id,
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &waiting.secret,
        )
        .unwrap();
        let mut lib = crate::library::PhoneLibrary::default();
        assert!(matches!(
            client::sync_state(&link, &mut lib, None, Introduction::default(), &[]),
            Err(SyncError::NotApproved { .. })
        ));
        assert_eq!(lib.version, None);
        assert_eq!(host.changes(), 0);
    }

    #[test]
    fn requests_that_do_not_prove_their_device_are_refused() {
        let fx = fixture();
        let addr = fx.server.local_addr();
        let secret = fx.link.secret().to_vec();
        let now = auth::now_unix();
        let body = br#"{}"#;
        let sync = "/v1/sync";
        let cases: [(&str, Vec<u8>, u16); 8] = [
            (
                "no signature",
                b"GET /v1/hello HTTP/1.1\r\nHost: x\r\n\r\n".to_vec(),
                401,
            ),
            (
                "bad signature",
                signed_request(&fx.link, &[0u8; 32], sync, now, "n1", body, None),
                401,
            ),
            (
                "skewed time",
                signed_request(&fx.link, &secret, sync, now - 121, "n2", body, None),
                401,
            ),
            (
                "future time",
                signed_request(&fx.link, &secret, sync, now + 121, "n3", body, None),
                401,
            ),
            (
                "oversize body",
                signed_request(
                    &fx.link,
                    &secret,
                    sync,
                    now,
                    "n4",
                    b"",
                    Some(MAX_BODY_BYTES + 1),
                ),
                413,
            ),
            (
                "body changed after signing",
                {
                    let mut request =
                        signed_request(&fx.link, &secret, sync, now, "n5", b"{1}", None);
                    let last = request.len() - 2;
                    request[last] = b'2';
                    request
                },
                401,
            ),
            (
                "malformed but signed",
                signed_request(&fx.link, &secret, sync, now, "n6", body, None),
                400,
            ),
            (
                "unknown path",
                signed_request(&fx.link, &secret, "/v1/other", now, "n7", body, None),
                404,
            ),
        ];
        for (name, request, expected) in cases {
            assert_eq!(raw(addr, &request), expected, "{name}");
        }
        // The same signed request twice: the second is a replay.
        let replayed = signed_request(&fx.link, &secret, sync, now, "n8", body, None);
        assert_eq!(raw(addr, &replayed), 400);
        assert_eq!(raw(addr, &replayed), 401, "replay");
    }

    /// The verifier's eighth finding: a body is read before its signature
    /// can be checked, so only a known device on a route that carries much
    /// may send much, and a connection that names no device is not waited
    /// for long.
    #[test]
    fn a_large_body_is_read_only_where_a_known_device_may_send_one() {
        let fx = fixture();
        let addr = fx.server.local_addr();
        let secret = fx.link.secret().to_vec();
        let now = auth::now_unix();
        let large = Some(SMALL_BODY_BYTES + 1);
        // Unread and refused at once: the body never comes.
        assert_eq!(
            raw(
                addr,
                &signed_request(&fx.link, &secret, "/v1/other", now, "b1", b"", large)
            ),
            413,
            "a route that carries little"
        );
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        let waiting = sidecar.add_pending_device("iPad", now).unwrap();
        let waiting_link = PairingLink::new(
            sidecar.mac_id().unwrap(),
            waiting.id,
            None,
            vec![addr.ip()],
            addr.port(),
            &waiting.secret,
        )
        .unwrap();
        assert_eq!(
            raw(
                addr,
                &signed_request(
                    &waiting_link,
                    &waiting.secret,
                    "/v1/link",
                    now,
                    "b2",
                    b"",
                    large
                )
            ),
            413,
            "a device not allowed yet"
        );
        // A known device's sync may be as large as ever: it is read (and
        // then found unsigned for what came).
        let mut stream = TcpStream::connect(addr).unwrap();
        let head = signed_request(&fx.link, &secret, "/v1/sync", now, "b3", b"", large);
        stream.write_all(&head).unwrap();
        stream.write_all(&vec![b' '; SMALL_BODY_BYTES + 1]).unwrap();
        let mut reader = BufReader::new(&stream);
        let reply = http::read_head(&mut reader, Instant::now() + Duration::from_secs(10)).unwrap();
        assert_eq!(reply.start[1], "401");
        // A connection that sends nothing is let go after the short wait,
        // not the fifteen seconds a known device gets per read.
        let started = Instant::now();
        let silent = TcpStream::connect(addr).unwrap();
        let mut reader = BufReader::new(&silent);
        let reply = http::read_head(&mut reader, Instant::now() + Duration::from_secs(30));
        assert!(started.elapsed() < IO_TIMEOUT, "{:?}", started.elapsed());
        assert!(reply.is_err() || reply.unwrap().start[1] == "408");
    }

    /// The verifier's third round, finding 10: an address sends one large
    /// body at a time. Two come at once, each
    /// half sent: one is refused unread at once, the other is read once it
    /// is whole. Which one is refused depends on which head the server
    /// reads first; it is always exactly one.
    #[test]
    fn a_device_sends_one_large_body_at_a_time() {
        let fx = fixture();
        let addr = fx.server.local_addr();
        let secret = fx.link.secret().to_vec();
        let now = auth::now_unix();
        let large = Some(SMALL_BODY_BYTES + 1);
        let streams: Vec<TcpStream> = ["l1", "l2"]
            .into_iter()
            .map(|nonce| {
                let mut stream = TcpStream::connect(addr).unwrap();
                stream
                    .write_all(&signed_request(
                        &fx.link, &secret, "/v1/sync", now, nonce, b"", large,
                    ))
                    .unwrap();
                stream.write_all(&vec![b' '; SMALL_BODY_BYTES / 2]).unwrap();
                stream
            })
            .collect();
        // Each answer is awaited at once, for at most three seconds: the
        // refusal comes at once, the half-sent body is still waited for.
        let statuses: Vec<String> = std::thread::scope(|scope| {
            let waits: Vec<_> = streams
                .iter()
                .map(|stream| {
                    scope.spawn(move || {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        let mut reader = BufReader::new(stream);
                        http::read_head(&mut reader, Instant::now() + Duration::from_secs(5))
                            .map(|head| head.start[1].clone())
                            .unwrap_or_default()
                    })
                })
                .collect();
            waits.into_iter().map(|wait| wait.join().unwrap()).collect()
        });
        let refused: Vec<usize> = (0..2).filter(|n| statuses[*n] == "413").collect();
        assert_eq!(refused.len(), 1, "exactly one refused: {statuses:?}");
        let read = 1 - refused[0];
        assert_eq!(statuses[read], "", "the other is still being read");
        // The one being read ends: it is read (and found unsigned for what
        // came).
        streams[read].set_read_timeout(None).unwrap();
        let mut writer = &streams[read];
        writer
            .write_all(&vec![b' '; SMALL_BODY_BYTES / 2 + 1])
            .unwrap();
        let mut reader = BufReader::new(&streams[read]);
        let reply = http::read_head(&mut reader, Instant::now() + Duration::from_secs(10)).unwrap();
        assert_eq!(reply.start[1], "401");
    }

    /// Serves one connection as if it came from `peer`, on its own thread,
    /// holding and then releasing its place as [`dispatch`] does; returns
    /// the client end and the thread.
    fn served_from(shared: &Arc<Shared>, peer: &str) -> (TcpStream, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let peer: IpAddr = peer.parse().unwrap();
        assert!(shared.admit(peer), "{peer} has a place");
        let shared = Arc::clone(shared);
        let thread = std::thread::spawn(move || {
            let seat = serve_connection(&accepted, peer, &shared);
            shared.release(peer, seat);
        });
        (client, thread)
    }

    fn status_of(stream: &TcpStream) -> String {
        let mut reader = BufReader::new(stream);
        http::read_head(&mut reader, Instant::now() + Duration::from_secs(10))
            .map(|head| head.start[1].clone())
            .unwrap_or_default()
    }

    /// The verifier's fourth finding: anyone on the tailnet who knows a
    /// linked device's id sends a head that names it with a large length,
    /// then trickles the body. That must not hold the device's large-body
    /// place: the device, at its own address, still sends its large sync.
    #[test]
    fn a_stranger_who_knows_a_device_id_cannot_hold_its_large_body_place() {
        let fx = fixture();
        let secret = fx.link.secret().to_vec();
        let shared = Arc::new(Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None));
        let now = auth::now_unix();
        let device_at = "100.64.0.2";
        // The device is heard from its address first: a small signed hello.
        let (hello, served) = served_from(&shared, device_at);
        let hello_sig = auth::sign(&secret, "GET", "/v1/hello", now, "s0", b"");
        let mut writer = &hello;
        writer
            .write_all(
                format!(
                    "GET /v1/hello HTTP/1.1\r\nHost: x\r\nX-ZS-Device: {}\r\nX-ZS-Ts: {now}\r\nX-ZS-Nonce: s0\r\nX-ZS-Sig: {hello_sig}\r\n\r\n",
                    fx.link.device_id
                )
                .as_bytes(),
            )
            .unwrap();
        assert_eq!(status_of(&hello), "200");
        served.join().unwrap();
        // The stranger, at another address, names the device with a large
        // length and an unproven signature, and sends half the body.
        let (stranger, stranger_served) = served_from(&shared, "100.64.0.66");
        let mut writer = &stranger;
        writer
            .write_all(&signed_request(
                &fx.link,
                &[0u8; 32],
                "/v1/sync",
                now,
                "s1",
                b"",
                Some(SMALL_BODY_BYTES + 1),
            ))
            .unwrap();
        writer.write_all(&vec![b' '; SMALL_BODY_BYTES / 2]).unwrap();
        // Until the stranger's head is read: it holds a place, or it was
        // answered.
        let waited = Instant::now();
        while !stranger_served.is_finished()
            && lock(&shared.large).is_empty()
            && waited.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        // The device's own large sync, signed, from its address: it is read
        // (and refused only as a sync that does not decode), never 413.
        let body = vec![b' '; SMALL_BODY_BYTES + 1];
        let (device, device_served) = served_from(&shared, device_at);
        let mut writer = &device;
        writer
            .write_all(&signed_request(
                &fx.link, &secret, "/v1/sync", now, "s2", &body, None,
            ))
            .unwrap();
        assert_eq!(status_of(&device), "400", "the device's sync was read");
        device_served.join().unwrap();
        // The stranger proved nothing and is not where the device was
        // heard: refused unread.
        assert_eq!(status_of(&stranger), "413", "the stranger is refused");
        stranger_served.join().unwrap();
    }

    /// A sync with a head signature under `head_secret`.
    fn head_signed_request(
        link: &PairingLink,
        secret: &[u8],
        head_secret: &[u8],
        ts: i64,
        nonce: &str,
        body: &[u8],
    ) -> Vec<u8> {
        head_signed_to("/v1/sync", link, secret, head_secret, ts, nonce, body)
    }

    /// `signed_request` with a head signature under `head_secret`.
    fn head_signed_to(
        path: &str,
        link: &PairingLink,
        secret: &[u8],
        head_secret: &[u8],
        ts: i64,
        nonce: &str,
        body: &[u8],
    ) -> Vec<u8> {
        let head = auth::sign_head(head_secret, "POST", path, ts, nonce, body.len() as u64);
        let mut out = signed_request(link, secret, path, ts, nonce, body, None);
        let at = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        out.splice(
            at..at,
            format!("\r\n{}: {head}", auth::HEADER_HEAD_SIG).into_bytes(),
        );
        out
    }

    /// Who may send a large body: a head that proves its device, from any
    /// address; without one (a device built before head signatures), only
    /// from where the device was last heard, or from anywhere when it has
    /// not been heard lately. A head signature that does not prove is
    /// refused unread.
    #[test]
    fn a_large_body_needs_a_proven_head_or_the_devices_own_address() {
        let fx = fixture();
        let secret = fx.link.secret().to_vec();
        let shared = Arc::new(Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None));
        let now = auth::now_unix();
        let body = vec![b' '; SMALL_BODY_BYTES + 1];
        let send = |peer: &str, request: Vec<u8>| {
            let (stream, served) = served_from(&shared, peer);
            let mut writer = &stream;
            // A refusal comes before the body is read: the write may break.
            let _ = writer.write_all(&request);
            let status = status_of(&stream);
            served.join().unwrap();
            status
        };
        let unproven =
            |nonce: &str| signed_request(&fx.link, &secret, "/v1/sync", now, nonce, &body, None);
        // Just after this computer started: an old device is read anywhere.
        assert_eq!(send("100.64.0.7", unproven("h1")), "400", "never heard");
        // Now heard at .7: an old device's large body from elsewhere waits
        // for its address.
        assert_eq!(send("100.64.0.8", unproven("h2")), "413", "elsewhere");
        assert_eq!(send("100.64.0.7", unproven("h3")), "400", "its address");
        // A new device proves its head and is read from anywhere.
        assert_eq!(
            send(
                "100.64.0.8",
                head_signed_request(&fx.link, &secret, &secret, now, "h4", &body)
            ),
            "400",
            "a proven head"
        );
        // A head signature that does not prove: refused unread.
        assert_eq!(
            send(
                "100.64.0.7",
                head_signed_request(&fx.link, &secret, &[0u8; 32], now, "h5", &body)
            ),
            "401",
            "a wrong head signature"
        );
        // A small request carries no large body: its head is not asked for.
        assert_eq!(
            send(
                "100.64.0.9",
                head_signed_request(&fx.link, &secret, &[0u8; 32], now, "h6", b"{}")
            ),
            "400",
            "a small request"
        );
    }

    #[test]
    fn where_a_device_was_heard_counts_for_a_while() {
        let (store, _) = store_with_profile();
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::new(store, dir.path().to_path_buf(), None);
        let home: IpAddr = "100.64.0.2".parse().unwrap();
        let away: IpAddr = "100.64.0.3".parse().unwrap();
        let now = 10_000;
        assert!(shared.may_send_unproven("d", away, now), "never heard");
        shared.heard_from("d", home, now);
        let cases = [
            (home, now, true),
            (away, now, false),
            (away, now + HEARD_FOR_SECS, false),
            (away, now + HEARD_FOR_SECS + 1, true),
            (home, now + HEARD_FOR_SECS + 1, true),
        ];
        for (peer, at, may) in cases {
            assert_eq!(shared.may_send_unproven("d", peer, at), may, "{peer} {at}");
        }
        assert!(
            shared.may_send_unproven("other", away, now),
            "another device"
        );
        // Bounded: past the limit the device heard longest ago goes.
        for n in 0..MAX_HEARD {
            shared.heard_from(&format!("e{n}"), home, now + 1 + n as i64);
        }
        assert_eq!(lock(&shared.heard).len(), MAX_HEARD);
        assert!(!lock(&shared.heard).contains_key("d"));
        assert!(shared.may_send_unproven("d", away, now));
    }

    #[test]
    fn revoked_devices_and_sync_off_are_refused() {
        let fx = fixture();
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        sidecar.set_enabled(false).unwrap();
        assert!(matches!(
            client::hello(&fx.link),
            Err(SyncError::MacSyncOff)
        ));
        sidecar.set_enabled(true).unwrap();
        assert!(client::hello(&fx.link).is_ok());
        assert_eq!(sidecar.revoke("iphone").unwrap(), 1);
        assert!(matches!(
            client::hello(&fx.link),
            Err(SyncError::Unauthorized)
        ));
    }

    #[test]
    fn a_reply_not_signed_with_the_device_secret_is_refused() {
        // A peer that answers 200 without knowing the secret.
        let impostor = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = impostor.local_addr().unwrap();
        let answer = std::thread::spawn(move || {
            for sig in ["", "AAAA"] {
                let (stream, _) = impostor.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let head =
                    http::read_head(&mut reader, Instant::now() + Duration::from_secs(10)).unwrap();
                let length = head.content_length(1024).unwrap();
                http::read_body(
                    &mut reader,
                    length,
                    Instant::now() + Duration::from_secs(10),
                )
                .unwrap();
                let hello = br#"{"wire":1,"mac_id":"mac_1","profile":null}"#;
                let ts = auth::now_unix().to_string();
                let mut headers = vec![(auth::HEADER_TS, ts.as_str())];
                if !sig.is_empty() {
                    headers.push((auth::HEADER_SIG, sig));
                }
                let mut writer = &stream;
                http::write_response(&mut writer, 200, &headers, hello).unwrap();
            }
        });
        let link = PairingLink::new(
            "mac_1".into(),
            "dev_1".into(),
            None,
            vec![addr.ip()],
            addr.port(),
            &[3u8; 32],
        )
        .unwrap();
        assert!(
            matches!(client::hello(&link), Err(SyncError::Protocol)),
            "unsigned"
        );
        assert!(
            matches!(client::hello(&link), Err(SyncError::Protocol)),
            "wrong signature"
        );
        answer.join().unwrap();
    }

    /// A pairing made the way Settings makes one, with its link.
    fn pending_link(dir: &Path, server: &FixedServer, name: &str, now: i64) -> PairingLink {
        let sidecar = Sidecar::open(dir).unwrap();
        let device = sidecar.add_pending_device(name, now).unwrap();
        PairingLink::new(
            sidecar.mac_id().unwrap(),
            device.id,
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &device.secret,
        )
        .unwrap()
    }

    fn not_approved(result: Result<impl std::fmt::Debug, SyncError>) -> bool {
        matches!(result, Err(SyncError::NotApproved { .. }))
    }

    fn mac_code(dir: &Path, device_id: &str) -> crate::sidecar::Asking {
        match Sidecar::open(dir)
            .unwrap()
            .link_state(device_id, auth::now_unix())
            .unwrap()
        {
            LinkState::Asking(asking) => asking,
            other => panic!("not asking: {other:?}"),
        }
    }

    #[test]
    fn a_new_device_asks_shows_one_code_on_both_sides_and_syncs_only_once_approved() {
        let fx = fixture();
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        let now = auth::now_unix();
        let (phone_store, phone_profile) = store_with_profile();
        let phone_dir = tempfile::tempdir().unwrap();
        add(
            fx.mac_store.as_ref(),
            fx.mac_profile,
            &[("https://mac.example/", 1000)],
        );
        add(
            phone_store.as_ref(),
            phone_profile,
            &[("https://phone.example/", 2000)],
        );
        let mac_before = visits(fx.mac_store.as_ref(), fx.mac_profile);
        let phone_before = visits(phone_store.as_ref(), phone_profile);

        let phone = pending_link(&fx.dir, &fx.server, "iPhone", now);
        // Scanned but not asked: every endpoint refuses, signed.
        assert!(not_approved(client::hello(&phone)));
        assert!(not_approved(client::sync_once(
            Arc::clone(&phone_store),
            phone_dir.path(),
            &phone
        )));
        assert!(matches!(
            sidecar.link_state(&phone.device_id, now).unwrap(),
            LinkState::Waiting { .. }
        ));

        // It asks: both sides compute the same code.
        let share = client::new_share().unwrap();
        let asked = client::ask_to_link(&phone, &share, Some("iPhone")).unwrap();
        let shown = mac_code(&fx.dir, &phone.device_id);
        assert_eq!(phone.pairing_code(&share, &asked.value), shown.code);
        assert_eq!(shown.model.as_deref(), Some("iPhone"));
        assert!(!shown.contested);
        assert_eq!(asked.expires_at, Some(shown.expires_at));
        // Asking again (a lost reply) answers the same value.
        assert_eq!(client::ask_to_link(&phone, &share, None).unwrap(), asked);

        // Until approved, nothing goes either way, with the new key or the old.
        let linked = phone.linked(&share, &asked.value);
        assert!(not_approved(client::hello(&linked)));
        assert!(not_approved(client::sync_once(
            Arc::clone(&phone_store),
            phone_dir.path(),
            &linked
        )));
        assert!(not_approved(client::fetch_mac_session(&linked)));
        assert!(not_approved(client::hello(&phone)));
        assert_eq!(visits(fx.mac_store.as_ref(), fx.mac_profile), mac_before);
        assert_eq!(visits(phone_store.as_ref(), phone_profile), phone_before);
        let listed = sidecar.devices().unwrap();
        let row = listed
            .iter()
            .find(|device| device.id == phone.device_id)
            .unwrap();
        assert!(
            !row.linked() && row.last_seen.is_none(),
            "no contact is recorded"
        );

        // Approved: the device syncs with its new key; the code's secret is dead.
        assert_eq!(
            sidecar.approve(&phone.device_id, auth::now_unix()).unwrap(),
            crate::sidecar::ApproveOutcome::Approved
        );
        let heard_from = |sidecar: &Sidecar| {
            sidecar
                .devices()
                .unwrap()
                .into_iter()
                .find(|device| device.id == phone.device_id)
                .unwrap()
                .last_seen
        };
        assert_eq!(heard_from(&sidecar), None, "approved, not heard from yet");
        client::hello(&linked).unwrap();
        assert!(
            heard_from(&sidecar).is_some(),
            "its first accepted request is recorded"
        );
        let report =
            client::sync_once(Arc::clone(&phone_store), phone_dir.path(), &linked).unwrap();
        assert!(report.complete);
        let both = set(&[
            ("https://mac.example/", 1000),
            ("https://phone.example/", 2000),
        ]);
        assert_eq!(visits(fx.mac_store.as_ref(), fx.mac_profile), both);
        assert_eq!(visits(phone_store.as_ref(), phone_profile), both);
        assert!(matches!(
            client::hello(&phone),
            Err(SyncError::Unauthorized)
        ));
        assert!(matches!(
            client::ask_to_link(&phone, &share, None),
            Err(SyncError::Unauthorized)
        ));
    }

    #[test]
    fn a_rejected_expired_or_withdrawn_pairing_is_refused() {
        let fx = fixture();
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        let now = auth::now_unix();
        let ttl = crate::sidecar::LINK_TTL_SECS;

        // Rejected while it asks: refused at once, and gone.
        let rejected = pending_link(&fx.dir, &fx.server, "iPhone", now);
        let share = client::new_share().unwrap();
        let asked = client::ask_to_link(&rejected, &share, None).unwrap();
        assert!(sidecar.cancel_link(&rejected.device_id).unwrap());
        assert!(matches!(
            client::hello(&rejected.linked(&share, &asked.value)),
            Err(SyncError::Unauthorized)
        ));
        assert_eq!(
            sidecar.link_state(&rejected.device_id, now).unwrap(),
            LinkState::Gone
        );

        // A code left unused for ten minutes is refused, and its device goes.
        let late = pending_link(&fx.dir, &fx.server, "iPad", now - ttl);
        assert!(matches!(
            client::ask_to_link(&late, &share, None),
            Err(SyncError::Unauthorized)
        ));
        assert!(sidecar.device_secret(&late.device_id).unwrap().is_none());

        // A request left unapproved for ten minutes goes the same way.
        let unanswered = pending_link(&fx.dir, &fx.server, "iPad", now - ttl - 5);
        let crate::sidecar::AskOutcome::Asked { value, .. } = sidecar
            .ask_to_link(&unanswered.device_id, &share, None, now - ttl - 1)
            .unwrap()
        else {
            panic!("not asked");
        };
        assert!(matches!(
            client::hello(&unanswered.linked(&share, &value)),
            Err(SyncError::Unauthorized)
        ));
        assert_eq!(
            sidecar.link_state(&unanswered.device_id, now).unwrap(),
            LinkState::Gone
        );

        // A code whose dialog closed before the device used it is refused.
        let cancelled = pending_link(&fx.dir, &fx.server, "iPad", now);
        assert!(sidecar.cancel_link(&cancelled.device_id).unwrap());
        assert!(matches!(
            client::ask_to_link(&cancelled, &share, None),
            Err(SyncError::Unauthorized)
        ));

        // Removing a linked device cuts it off the same way.
        assert_eq!(sidecar.revoke("iphone").unwrap(), 1);
        assert!(matches!(
            client::hello(&fx.link),
            Err(SyncError::Unauthorized)
        ));
    }

    #[test]
    fn a_device_that_cancels_withdraws_its_request_so_it_cannot_be_approved() {
        let fx = fixture();
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        let now = auth::now_unix();
        let share = client::new_share().unwrap();

        // Asked, then cancelled on the phone: signed with its new key.
        let phone = pending_link(&fx.dir, &fx.server, "iPhone", now);
        let asked = client::ask_to_link(&phone, &share, None).unwrap();
        // Someone else holding the code cannot make the request go away.
        assert!(not_approved(client::withdraw_link(&phone)));
        assert!(matches!(
            sidecar.link_state(&phone.device_id, now).unwrap(),
            LinkState::Asking(_)
        ));
        client::withdraw_link(&phone.linked(&share, &asked.value)).unwrap();
        assert_eq!(
            sidecar.link_state(&phone.device_id, now).unwrap(),
            LinkState::Gone
        );
        assert_eq!(
            sidecar.approve(&phone.device_id, now).unwrap(),
            crate::sidecar::ApproveOutcome::NotAsking
        );

        // Cancelled before the Mac answered: the code's secret withdraws it.
        let pad = pending_link(&fx.dir, &fx.server, "iPad", now);
        client::withdraw_link(&pad).unwrap();
        assert_eq!(
            sidecar.link_state(&pad.device_id, now).unwrap(),
            LinkState::Gone
        );

        // A linked device cannot withdraw itself: removing it is the owner's.
        assert!(matches!(
            client::withdraw_link(&fx.link),
            Err(SyncError::MacFailed(404))
        ));
        assert_eq!(
            sidecar.link_state(&fx.link.device_id, now).unwrap(),
            LinkState::Linked
        );
    }

    #[test]
    fn two_devices_waiting_at_once_keep_their_own_codes() {
        let fx = fixture();
        let sidecar = Sidecar::open(&fx.dir).unwrap();
        let now = auth::now_unix();
        let phone = pending_link(&fx.dir, &fx.server, "iPhone", now);
        let pad = pending_link(&fx.dir, &fx.server, "iPad", now);
        let phone_share = client::new_share().unwrap();
        let pad_share = client::new_share().unwrap();
        let phone_asked = client::ask_to_link(&phone, &phone_share, Some("iPhone")).unwrap();
        let pad_asked = client::ask_to_link(&pad, &pad_share, Some("iPad")).unwrap();
        let phone_code = phone.pairing_code(&phone_share, &phone_asked.value);
        let pad_code = pad.pairing_code(&pad_share, &pad_asked.value);
        assert_eq!(mac_code(&fx.dir, &phone.device_id).code, phone_code);
        assert_eq!(mac_code(&fx.dir, &pad.device_id).code, pad_code);
        assert_ne!(phone_code, pad_code);

        // Someone else with the iPhone's code is refused, and the iPhone's
        // request can no longer be approved.
        let stranger = client::new_share().unwrap();
        assert!(matches!(
            client::ask_to_link(&phone, &stranger, None),
            Err(SyncError::CodeUsed)
        ));
        assert!(mac_code(&fx.dir, &phone.device_id).contested);
        assert_eq!(
            sidecar.approve(&phone.device_id, auth::now_unix()).unwrap(),
            crate::sidecar::ApproveOutcome::Contested
        );

        // Approving the iPad leaves the iPhone waiting.
        assert_eq!(
            sidecar.approve(&pad.device_id, auth::now_unix()).unwrap(),
            crate::sidecar::ApproveOutcome::Approved
        );
        client::hello(&pad.linked(&pad_share, &pad_asked.value)).unwrap();
        assert!(not_approved(client::hello(
            &phone.linked(&phone_share, &phone_asked.value)
        )));
    }

    #[test]
    fn a_device_linked_in_version_3_still_syncs_after_the_migration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let secret = [5u8; 32];
        {
            let conn = rusqlite::Connection::open(path.join(SIDECAR_FILE)).unwrap();
            conn.execute_batch(crate::sidecar::VERSION_3_SCHEMA)
                .unwrap();
            conn.execute(
                "INSERT INTO meta(key, value) VALUES ('mac_id', 'mac-before')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO devices(id, name, secret, created_at, last_seen, history_cursor)
                 VALUES ('iphone-before', 'iPhone', ?1, 10, 50, 0)",
                [secret.as_slice()],
            )
            .unwrap();
        }
        let (mac_store, mac_profile) = store_with_profile();
        add(
            mac_store.as_ref(),
            mac_profile,
            &[("https://mac.example/", 1000)],
        );
        let server = serve_fixed(
            Arc::clone(&mac_store),
            &path,
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        // The link the phone kept when it paired, unchanged.
        let kept = PairingLink::new(
            "mac-before".into(),
            "iphone-before".into(),
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &secret,
        )
        .unwrap();
        let (phone_store, phone_profile) = store_with_profile();
        let phone_dir = tempfile::tempdir().unwrap();
        add(
            phone_store.as_ref(),
            phone_profile,
            &[("https://phone.example/", 2000)],
        );
        client::hello(&kept).unwrap();
        client::sync_once(Arc::clone(&phone_store), phone_dir.path(), &kept).unwrap();
        let both = set(&[
            ("https://mac.example/", 1000),
            ("https://phone.example/", 2000),
        ]);
        assert_eq!(visits(mac_store.as_ref(), mac_profile), both);
        assert_eq!(visits(phone_store.as_ref(), phone_profile), both);
        let sidecar = Sidecar::open(&path).unwrap();
        assert_eq!(
            sidecar
                .link_state("iphone-before", auth::now_unix())
                .unwrap(),
            LinkState::Linked
        );
    }

    #[test]
    fn only_loopback_is_taken_as_a_fixed_address() {
        let (store, _) = store_with_profile();
        let dir = tempfile::tempdir().unwrap();
        assert!(serve_fixed(store, dir.path(), "0.0.0.0:0".parse().unwrap()).is_err());
    }

    #[test]
    fn nothing_listens_until_a_device_is_paired_and_sync_is_on() {
        let (store, _) = store_with_profile();
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::new(store, dir.path().to_path_buf(), None);
        assert!(!shared.should_listen(1), "no sidecar");
        let sidecar = Sidecar::open(dir.path()).unwrap();
        assert!(!shared.should_listen(1), "no device");
        sidecar.add_device("iphone", 1).unwrap();
        assert!(shared.should_listen(1));
        sidecar.set_enabled(false).unwrap();
        assert!(!shared.should_listen(1), "sync off");
        sidecar.set_enabled(true).unwrap();
        sidecar.revoke("iphone").unwrap();
        sidecar.add_pending_device("ipad", 100).unwrap();
        assert!(shared.should_listen(100), "a waiting pairing listens");
        let expired = 100 + crate::sidecar::LINK_TTL_SECS;
        assert!(!shared.should_listen(expired), "an unused pairing goes");
        assert!(!sidecar.has_devices().unwrap());
    }

    #[test]
    fn only_tailnet_peers_are_served_and_loopback_only_by_the_test_listener() {
        let cases = [
            ("100.64.0.1", false, true),
            ("100.127.255.254", false, true),
            ("fd7a:115c:a1e0::1", false, true),
            ("::ffff:100.64.0.1", false, true),
            ("127.0.0.1", false, false),
            ("::1", false, false),
            ("127.0.0.1", true, true),
            ("::1", true, true),
            ("::ffff:127.0.0.1", true, true),
            ("192.168.1.2", false, false),
            ("192.168.1.2", true, false),
            ("100.128.0.1", true, false),
            ("10.0.0.1", false, false),
            ("93.184.216.34", false, false),
            ("2001:db8::1", true, false),
        ];
        for (peer, loopback, expected) in cases {
            let ip: IpAddr = peer.parse().unwrap();
            assert_eq!(peer_allowed(ip, loopback), expected, "{peer} {loopback}");
        }
    }

    /// A device of the group with no link here asks who is first, over the
    /// listener: it is answered with no link's signature. With sync off, or
    /// from a listener without the household, it gets the plain refusal.
    #[test]
    fn a_device_with_no_link_here_asks_who_is_first() {
        use crate::household::{first, relink, test_keeper::FakeKeeper};
        use hushall::testkit::{id, key};

        let dir = tempfile::tempdir().unwrap();
        let (store, _) = store_with_profile();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        first::found(&sidecar, &FakeKeeper::default()).unwrap();
        let own = hushall::DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let ask_as = |name: &str, addr: SocketAddr| {
            let household = household::read(&sidecar).unwrap();
            let link = PairingLink::new(
                "m".into(),
                "d".into(),
                None,
                vec![addr.ip()],
                addr.port(),
                &[0; auth::SECRET_BYTES],
            )
            .unwrap();
            let refused = std::cell::RefCell::new(None);
            let heard = relink::ask(
                &household,
                &hushall::Signer::of(key(name)),
                &own,
                ("127.0.0.1", &relink::Place::default()),
                &hushall::SystemClock::new(),
                &mut |_, body| {
                    client::ask_unlinked(&link, wire::RELINK_PATH, body).inspect_err(|error| {
                        *refused.borrow_mut() = Some(error.to_string());
                    })
                },
            );
            (heard, refused.into_inner())
        };
        let ask = |addr| ask_as("my-phone", addr);
        let local = "127.0.0.1:0".parse().unwrap();
        let server = serve_fixed_household(store.clone(), dir.path(), local, None).unwrap();
        let (heard, refused) = ask(server.local_addr());
        assert_eq!(refused, None);
        let heard = heard.expect("answered");
        assert!(heard.link.is_none(), "no member gets no link");
        assert!(heard.records.is_empty(), "a stranger learns ids alone");
        assert!(sidecar.devices().unwrap().is_empty());
        assert_ne!(own, id("my-phone"));
        // One address is answered so often in a minute, and then no more, also
        // when it asks under a new key each time.
        let answered = (0..relink::MAX_ASKS_A_MINUTE + 20)
            .filter(|n| {
                ask_as(&format!("stranger {n}"), server.local_addr())
                    .1
                    .is_none()
            })
            .count();
        // One was asked before; a minute may end in between.
        let most = relink::MAX_ASKS_A_MINUTE - 1;
        assert!((most..most + 20).contains(&answered), "{answered}");
        let server = serve_fixed_household(store.clone(), dir.path(), local, None).unwrap();
        sidecar.set_enabled(false).unwrap();
        assert!(ask(server.local_addr()).1.is_some(), "sync is off");
        sidecar.set_enabled(true).unwrap();
        let plain = serve_fixed(store, dir.path(), local).unwrap();
        assert!(ask(plain.local_addr()).1.is_some(), "no household here");
    }

    /// A computer that became first listens for the devices it keeps, which
    /// have no link to it yet.
    #[test]
    fn a_new_first_computer_listens_before_any_device_is_linked() {
        use hushall::testkit::{id, root_of};

        let fx = fixture();
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let shared = Shared::new(Arc::clone(&fx.mac_store), dir.path().to_path_buf(), None);
        let own = hushall::DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let root = root_of(&id("my-mac"));
        sidecar.set_household_root(&root).unwrap();
        assert!(!shared.should_listen(1));
        let moved = root
            .move_to(
                &hushall::testkit::owner(id("my-mac").as_str()),
                &own,
                &hushall::testkit::key("code 1"),
            )
            .unwrap();
        sidecar.set_household_root(&moved).unwrap();
        assert!(shared.should_listen(1));
        sidecar.set_enabled(false).unwrap();
        assert!(!shared.should_listen(1));
    }

    /// A build from before a device's id was its key calls the household
    /// path with no key, or naming a member that is not its key: the
    /// listener answers a signed 426 whose body says to update, and keeps
    /// nothing it sent.
    #[test]
    fn a_household_call_from_a_build_before_gets_a_signed_426_update() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = store_with_profile();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let device = sidecar.add_device("my-phone", 1).unwrap();
        let server =
            serve_fixed_household(store, dir.path(), "127.0.0.1:0".parse().unwrap(), None).unwrap();
        let link = PairingLink::new(
            sidecar.mac_id().unwrap(),
            device.id.clone(),
            None,
            vec![server.local_addr().ip()],
            server.local_addr().port(),
            &device.secret,
        )
        .unwrap();
        let other = hushall::testkit::signer("my-air");
        let bodies = [
            serde_json::json!({
                "wire": 1, "device_id": device.id, "member": device.id,
                "seen": {}, "records": []
            }),
            serde_json::json!({
                "wire": 1, "device_id": device.id, "member": device.id,
                "key": other.public(), "seen": {}, "records": []
            }),
        ];
        for (n, body) in bodies.iter().enumerate() {
            let body = serde_json::to_vec(body).unwrap();
            let request = signed_request(
                &link,
                &device.secret,
                wire::HOUSEHOLD_PATH,
                auth::now_unix(),
                &format!("n{n}"),
                &body,
                None,
            );
            let stream = TcpStream::connect(server.local_addr()).unwrap();
            (&stream).write_all(&request).unwrap();
            let mut reader = BufReader::new(&stream);
            let deadline = Instant::now() + Duration::from_secs(10);
            let head = http::read_head(&mut reader, deadline).unwrap();
            assert_eq!(head.start[1], "426", "body {n}");
            assert!(head.header(auth::HEADER_SIG).is_some(), "signed");
            let length = head.content_length(1024).unwrap();
            let reply = http::read_body(&mut reader, length, deadline).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&reply).unwrap(),
                serde_json::json!({ "error": wire::UPDATE_REFUSAL })
            );
        }
        assert_eq!(wire::UPDATE_REFUSAL, "update");
        assert!(sidecar.household_members().unwrap().is_empty());
        assert!(crate::household::read(&sidecar)
            .unwrap()
            .records()
            .next()
            .is_none());
    }

    /// A connection accepted on loopback, handed to `dispatch` as if it came
    /// from `peer`; returns what the client end reads back.
    fn dispatched_from(shared: &Arc<Shared>, peer: &str, request: &[u8]) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        // Set before the dispatch: macOS refuses options on a socket its peer
        // has already reset.
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client.write_all(request).unwrap();
        dispatch(accepted, peer.parse().unwrap(), shared);
        let mut answer = Vec::new();
        let _ = client.read_to_end(&mut answer);
        answer
    }

    #[test]
    fn a_peer_off_the_tailnet_is_closed_unanswered() {
        let (store, _) = store_with_profile();
        let dir = tempfile::tempdir().unwrap();
        let shared = Arc::new(Shared::new(store, dir.path().to_path_buf(), None));
        let request = b"POST /v1/sync HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\n{}";
        for peer in [
            "192.168.1.2",
            "93.184.216.34",
            "127.0.0.1",
            "::1",
            "2001:db8::1",
        ] {
            assert!(
                dispatched_from(&shared, peer, request).is_empty(),
                "{peer} got an answer"
            );
            let pools = lock(&shared.pools);
            assert_eq!(pools.unproven.held + pools.working.held, 0, "{peer}");
            assert!(pools.unproven.by_peer.is_empty(), "{peer}");
            assert!(pools.working.by_peer.is_empty(), "{peer}");
        }
        let answer = dispatched_from(&shared, "100.64.0.9", request);
        assert!(
            answer.starts_with(b"HTTP/1.1 401"),
            "a tailnet peer is heard and refused only for its missing signature: {:?}",
            String::from_utf8_lossy(&answer)
        );
    }

    /// A signed hello whose head is proven too, as a device sends it now.
    fn proven_hello(link: &PairingLink, secret: &[u8], ts: i64, nonce: &str) -> Vec<u8> {
        let sig = auth::sign(secret, "GET", "/v1/hello", ts, nonce, b"");
        let head = auth::sign_head(secret, "GET", "/v1/hello", ts, nonce, 0);
        format!(
            "GET /v1/hello HTTP/1.1\r\nHost: x\r\nX-ZS-Device: {}\r\nX-ZS-Ts: {ts}\r\nX-ZS-Nonce: {nonce}\r\nX-ZS-Sig: {sig}\r\n{}: {head}\r\n\r\n",
            link.device_id,
            auth::HEADER_HEAD_SIG
        )
        .into_bytes()
    }

    /// The security review's sixth finding: two strangers on the tailnet,
    /// each with an IPv4 and an IPv6 address, hold every socket they can.
    /// Half trickle a head that never ends; half send a whole head that names
    /// the device (its id is in the QR) and trickle the body. They reconnect
    /// as fast as they are let go. The device's exchange is still answered,
    /// every time.
    #[test]
    fn strangers_on_four_addresses_cannot_starve_a_proven_device() {
        let fx = fixture();
        let secret = fx.link.secret().to_vec();
        let shared = Arc::new(Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None));
        let now = auth::now_unix();
        let strangers: [IpAddr; 4] = [
            "100.64.0.66".parse().unwrap(),
            "fd7a:115c:a1e0::66".parse().unwrap(),
            "100.64.0.67".parse().unwrap(),
            "fd7a:115c:a1e0::67".parse().unwrap(),
        ];
        let stop = Arc::new(AtomicBool::new(false));
        let rounds = Arc::new(AtomicUsize::new(0));
        let flood = std::thread::spawn({
            let (shared, stop, rounds) =
                (Arc::clone(&shared), Arc::clone(&stop), Arc::clone(&rounds));
            let link = fx.link.clone();
            move || {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let at = listener.local_addr().unwrap();
                let mut held: Vec<TcpStream> = Vec::new();
                let mut n = 0usize;
                while !stop.load(Ordering::Acquire) {
                    for peer in strangers {
                        // More than any per-address bound, each round.
                        for _ in 0..12 {
                            let mut client = TcpStream::connect(at).unwrap();
                            let (accepted, _) = listener.accept().unwrap();
                            let request = if n.is_multiple_of(2) {
                                b"POST /v1/sync HTTP/1.1\r\nHost: x".to_vec()
                            } else {
                                let mut request = signed_request(
                                    &link,
                                    &[0u8; 32],
                                    "/v1/sync",
                                    now,
                                    &format!("x{n}"),
                                    b"",
                                    Some(SMALL_BODY_BYTES),
                                );
                                request.push(b' ');
                                request
                            };
                            n += 1;
                            let _ = client.write_all(&request);
                            dispatch(accepted, peer, &shared);
                            held.push(client);
                        }
                    }
                    // Trickle a byte on each; drop those the server let go.
                    held.retain(|stream| {
                        let mut writer = stream;
                        writer.write_all(b" ").is_ok()
                    });
                    rounds.fetch_add(1, Ordering::AcqRel);
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        while rounds.load(Ordering::Acquire) < 5 {
            std::thread::sleep(Duration::from_millis(10));
        }
        for n in 0..3 {
            let answer = dispatched_from(
                &shared,
                "100.64.0.2",
                &proven_hello(&fx.link, &secret, now, &format!("ok{n}")),
            );
            assert!(
                answer.starts_with(b"HTTP/1.1 200"),
                "exchange {n} answered: {:?}",
                String::from_utf8_lossy(&answer)
            );
        }
        stop.store(true, Ordering::Release);
        flood.join().unwrap();
    }

    /// The unproven pool and the working slots, as plain data: each has a
    /// bound for all and one for each address, a promotion frees the
    /// unproven place only when a working slot was free, and what is given
    /// back is free again.
    #[test]
    fn the_unproven_pool_and_the_working_slots_each_bound_one_address() {
        let ip = |last: u8| IpAddr::from([100, 64, 0, last]);
        let mut pools = Pools::default();
        // Unproven: a bound for each address, then one for all.
        for _ in 0..MAX_UNPROVEN_PER_PEER {
            assert!(pools.enter(ip(1), MAX_UNPROVEN));
        }
        assert!(!pools.enter(ip(1), MAX_UNPROVEN), "unproven, per address");
        let mut others = 0;
        for last in 2..=60u8 {
            for _ in 0..MAX_UNPROVEN_PER_PEER {
                if pools.enter(ip(last), MAX_UNPROVEN) {
                    others += 1;
                }
            }
        }
        assert_eq!(
            others,
            MAX_UNPROVEN - MAX_UNPROVEN_PER_PEER,
            "unproven, all"
        );
        // Working: a bound for each address.
        let mut seats = Vec::new();
        for n in 0..MAX_CONNECTIONS_PER_PEER {
            let mut seat = Seat::Unproven;
            assert!(pools.promote(ip(1), &format!("one-{n}"), &mut seat));
            assert_eq!(seat, Seat::Working(format!("one-{n}")));
            seats.push(seat);
        }
        let mut last = Seat::Unproven;
        assert!(
            !pools.promote(ip(1), "one-more", &mut last),
            "working, per address"
        );
        assert_eq!(last, Seat::Unproven, "a refused promotion keeps its place");
        assert_eq!(pools.unproven.held, MAX_UNPROVEN - MAX_CONNECTIONS_PER_PEER);
        // A working seat promoted again takes nothing more.
        assert!(pools.promote(ip(1), "one-0", &mut seats[0]));
        assert_eq!(pools.working.held, MAX_CONNECTIONS_PER_PEER);
        // Working: a bound for all.
        let mut promoted = 0;
        for last in 2..=60u8 {
            for n in 0..MAX_CONNECTIONS_PER_PEER {
                if pools.promote(ip(last), &format!("{last}-{n}"), &mut Seat::Unproven) {
                    promoted += 1;
                }
            }
        }
        assert_eq!(
            promoted,
            MAX_CONNECTIONS - MAX_CONNECTIONS_PER_PEER,
            "working, all"
        );
        // Given back: free again.
        pools.leave(ip(1), seats.remove(0));
        assert!(
            pools.promote(ip(1), "one-0", &mut Seat::Unproven),
            "a working slot"
        );
        pools.leave(ip(1), Seat::Unproven);
        assert!(pools.enter(ip(1), MAX_UNPROVEN), "an unproven place");
        // A strange give back never goes below zero.
        let mut empty = Pools::default();
        empty.leave(ip(9), Seat::Working("none".into()));
        empty.leave(ip(9), Seat::Unproven);
        assert_eq!((empty.unproven.held, empty.working.held), (0, 0));
    }

    /// Sixteen addresses fill the whole unproven pool, each at its own bound.
    /// A new address waits until one lets go; the address a linked device
    /// last proved itself from still gets in, and is answered, though no
    /// further than its own bound.
    #[test]
    fn a_full_unproven_pool_still_lets_a_proven_devices_address_in() {
        let fx = fixture();
        let secret = fx.link.secret().to_vec();
        let shared = Arc::new(Shared {
            max_unproven: MAX_UNPROVEN,
            ..Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None)
        });
        let now = auth::now_unix();
        let home = "100.64.0.2";
        let stranger = |n: usize| IpAddr::from([100, 64, 1, u8::try_from(n).unwrap()]);
        let hello = |nonce: &str| {
            let request = proven_hello(&fx.link, &secret, now, nonce);
            let answer = dispatched_from(&shared, home, &request);
            // The answer ends a moment before its slot is given back.
            while lock(&shared.pools).working.held > 0 {
                std::thread::yield_now();
            }
            answer
        };
        assert!(hello("p0").starts_with(b"HTTP/1.1 200"));
        let addresses = MAX_UNPROVEN / MAX_UNPROVEN_PER_PEER;
        for n in 0..addresses {
            for _ in 0..MAX_UNPROVEN_PER_PEER {
                assert!(shared.admit(stranger(n)), "{n}");
            }
            assert!(!shared.admit(stranger(n)), "{n} is at its bound");
        }
        assert!(!shared.admit(stranger(addresses)), "the pool is full");
        for n in 1..4 {
            let answer = hello(&format!("p{n}"));
            assert!(answer.starts_with(b"HTTP/1.1 200"), "exchange {n}");
        }
        // The kept places end at one address's worth.
        let home: IpAddr = home.parse().unwrap();
        for _ in 0..KEPT_FOR_PROVEN {
            assert!(shared.admit(home));
        }
        assert!(!shared.admit(home), "its own bound");
        for _ in 0..KEPT_FOR_PROVEN {
            shared.release(home, Seat::Unproven);
        }
        // One place let go is one place for a new address.
        shared.release(stranger(0), Seat::Unproven);
        assert!(shared.admit(stranger(addresses)));
        assert!(!shared.admit(stranger(addresses)), "full again");
    }

    /// One device's key holds two working slots at most, from however many
    /// addresses, so one linked device cannot shut the others out.
    #[test]
    fn one_device_holds_two_working_slots_from_any_address() {
        let ip = |last: u8| IpAddr::from([100, 64, 0, last]);
        let mut pools = Pools::default();
        let mut seats = Vec::new();
        for last in 1..=20u8 {
            let mut seat = Seat::Unproven;
            assert!(pools.enter(ip(last), MAX_UNPROVEN));
            if pools.promote(ip(last), "greedy", &mut seat) {
                seats.push((ip(last), seat));
            }
        }
        assert_eq!(seats.len(), MAX_CONNECTIONS_PER_DEVICE);
        assert!(pools.promote(ip(30), "honest", &mut Seat::Unproven));
        let (at, seat) = seats.remove(0);
        pools.leave(at, seat);
        assert!(
            pools.promote(ip(9), "greedy", &mut Seat::Unproven),
            "given back"
        );
        assert!(!pools.promote(ip(10), "greedy", &mut Seat::Unproven));
    }

    /// Strangers' connections never take more than half the files this
    /// process may open, and the pool is never cut to nothing.
    #[test]
    fn the_unproven_pool_follows_the_open_file_limit() {
        let cases = [
            (None, MAX_UNPROVEN),
            (Some(0), LEAST_UNPROVEN),
            (Some(64), LEAST_UNPROVEN),
            (Some(256), 32),
            (Some(512), 64),
            (Some(1_048_576), MAX_UNPROVEN),
            (Some(usize::MAX), MAX_UNPROVEN),
        ];
        for (files, want) in cases {
            assert_eq!(unproven_for(files), want, "{files:?}");
        }
        assert!(open_files().is_some_and(|files| files > 0));
        // And the server keeps to it.
        let ip = |last: u8| IpAddr::from([100, 64, 0, last]);
        let mut pools = Pools::default();
        let let_in = (1..=60u8).filter(|last| pools.enter(ip(*last), 32)).count();
        assert_eq!(let_in, 32);
    }

    /// The secret of a device not allowed yet is in the code anyone nearby
    /// may have seen: proving it takes no working slot and no longer wait.
    #[test]
    fn a_code_alone_gets_no_working_slot_and_no_longer_wait() {
        let fx = fixture();
        let head_wait = Duration::from_millis(300);
        let shared = Arc::new(Shared {
            head_wait,
            ..Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None)
        });
        let now = auth::now_unix();
        let waiting = pending_link(&fx.dir, &fx.server, "iPad", now);
        let secret = waiting.secret().to_vec();
        // Its head is proven, its body comes past the short wait: let go.
        let request = head_signed_request(&waiting, &secret, &secret, now, "q1", b"{}");
        let at = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let (stream, served) = served_from(&shared, "100.64.0.5");
        let mut writer = &stream;
        writer.write_all(&request[..at]).unwrap();
        std::thread::sleep(head_wait / 2);
        assert_eq!(lock(&shared.pools).working.held, 0, "no working slot");
        std::thread::sleep(head_wait * 2);
        let _ = writer.write_all(&request[at..]);
        assert_eq!(status_of(&stream), "408");
        served.join().unwrap();
        // With every working slot taken, it is still answered.
        {
            let mut pools = lock(&shared.pools);
            for n in 0..MAX_CONNECTIONS {
                let peer = IpAddr::from([100, 64, 1, u8::try_from(n).unwrap()]);
                assert!(pools.promote(peer, &format!("d{n}"), &mut Seat::Unproven));
            }
        }
        let (stream, served) = served_from(&shared, "100.64.0.5");
        (&stream)
            .write_all(&proven_hello(&waiting, &secret, now, "q2"))
            .unwrap();
        assert_eq!(status_of(&stream), "403", "told that it waits");
        served.join().unwrap();
    }

    /// The finding's second half: a whole head that names a known device is
    /// no proof, so its body is read on the short wait and let go at its
    /// end. A head that proves the device, or a device built before head
    /// signatures at the address it last proved itself from, gets the
    /// longer wait.
    #[test]
    fn only_a_proven_head_lengthens_the_wait() {
        let fx = fixture();
        let secret = fx.link.secret().to_vec();
        let head_wait = Duration::from_millis(300);
        let shared = Arc::new(Shared {
            head_wait,
            ..Shared::new(Arc::clone(&fx.mac_store), fx.dir.clone(), None)
        });
        let now = auth::now_unix();
        let device_at = "100.64.0.2";
        let (hello, served) = served_from(&shared, device_at);
        (&hello)
            .write_all(&proven_hello(&fx.link, &secret, now, "w0"))
            .unwrap();
        assert_eq!(status_of(&hello), "200");
        served.join().unwrap();
        // Sends the head, waits past the short wait, then the body.
        let late = |peer: &str, request: Vec<u8>| {
            let at = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let (stream, served) = served_from(&shared, peer);
            let mut writer = &stream;
            writer.write_all(&request[..at]).unwrap();
            std::thread::sleep(head_wait * 2);
            let _ = writer.write_all(&request[at..]);
            let status = status_of(&stream);
            served.join().unwrap();
            status
        };
        let old =
            |nonce: &str| signed_request(&fx.link, &secret, "/v1/sync", now, nonce, b"{}", None);
        let new = |nonce: &str| head_signed_request(&fx.link, &secret, &secret, now, nonce, b"{}");
        // A whole sync that does not decode is read: 400. Let go: 408.
        assert_eq!(
            late("100.64.0.66", old("w1")),
            "408",
            "an id alone, elsewhere"
        );
        assert_eq!(
            late(device_at, old("w2")),
            "400",
            "an old device at its address"
        );
        assert_eq!(
            late("100.64.0.66", new("w3")),
            "400",
            "a proven head, anywhere"
        );
        assert_eq!(
            late(
                device_at,
                head_signed_request(&fx.link, &secret, &[0u8; 32], now, "w4", b"{}")
            ),
            "408",
            "a head signature that does not prove"
        );
    }
}

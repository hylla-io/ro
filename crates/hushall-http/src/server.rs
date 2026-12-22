//! The listening end: one thread accepts, and each connection gets a thread
//! of its own, up to [`Limits::max_connections`]. Each connection carries
//! one signed request and one signed answer. Nothing past the head is read
//! until the sender names a device this one shares a secret with, and the
//! application sees nothing until the signature checks out.

use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hushall::DeviceId;
use hushall_auth::{ReplayGuard, REPLY_METHOD};
use zeroize::Zeroizing;

use crate::frame::{self, Head, HttpError};
use crate::{error_body, lock, unix_secs, Refusal, Secrets, SharedClock, Wire, CLOCK_REFUSAL};

/// What an application does with a proven request: the sending device, the
/// path and the body in; its answer, or a refusal, out. Both travel signed.
pub type Handler = Arc<dyn Fn(&DeviceId, &str, &[u8]) -> Result<Vec<u8>, Refusal> + Send + Sync>;

/// Longest nonce or signature header taken.
const MAX_TOKEN_CHARS: usize = 64;
/// How long stopping waits for the accept thread to be woken.
const WAKE_TIMEOUT: Duration = Duration::from_secs(1);

/// A listener on one address. It stops when dropped.
pub struct Listener {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    wire: Wire,
    secrets: Arc<dyn Secrets>,
    clock: SharedClock,
    handler: Handler,
    replay: Mutex<ReplayGuard>,
    connections: AtomicUsize,
    per_peer: Mutex<HashMap<IpAddr, usize>>,
}

impl Listener {
    /// Listens on `addr` (port 0 lets the system choose; see
    /// [`Listener::local_addr`]) and serves peers [`Wire::rule`] allows.
    pub fn bind(
        addr: SocketAddr,
        wire: Wire,
        secrets: Arc<dyn Secrets>,
        clock: SharedClock,
        handler: Handler,
    ) -> std::io::Result<Self> {
        let socket = TcpListener::bind(addr)?;
        let addr = socket.local_addr()?;
        let shared = Arc::new(Shared {
            wire,
            secrets,
            clock,
            handler,
            replay: Mutex::new(ReplayGuard::default()),
            connections: AtomicUsize::new(0),
            per_peer: Mutex::new(HashMap::new()),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("hushall-accept".into())
            .spawn(move || accept_loop(&socket, &shared, &flag))?;
        Ok(Self {
            addr,
            stop,
            thread: Some(thread),
        })
    }

    /// The address it listens on.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops accepting and waits for the accept thread. Connections already
    /// taken finish on their own threads, within their deadline.
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.stop.store(true, Ordering::Release);
        // The accept thread waits in a blocking accept: one connection of
        // its own wakes it, and it sees the flag before it serves anything.
        let wake = SocketAddr::new(wake_ip(self.addr.ip()), self.addr.port());
        let woken = TcpStream::connect_timeout(&wake, WAKE_TIMEOUT).is_ok();
        // The waking connection is closed by now: joining waits at most
        // for the accept thread to read its end.
        if woken {
            let _ = thread.join();
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Where to reach a listener bound to `ip` from this computer.
fn wake_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    }
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>, stop: &AtomicBool) {
    for incoming in listener.incoming() {
        if stop.load(Ordering::Acquire) {
            // The waking connection: let its side close first, so no
            // closed connection holds the address on any system.
            if let Ok(mut stream) = incoming {
                let _ = stream.set_read_timeout(Some(WAKE_TIMEOUT));
                let _ = stream.read(&mut [0u8; 1]);
            }
            break;
        }
        match incoming {
            Ok(stream) => {
                if let Ok(peer) = stream.peer_addr() {
                    dispatch(stream, peer.ip(), shared);
                }
            }
            // Out of descriptors or similar: wait instead of spinning.
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

impl Shared {
    /// Takes a connection slot for `peer`; false when none is free.
    fn admit(&self, peer: IpAddr) -> bool {
        let mut per_peer = lock(&self.per_peer);
        let held = per_peer.get(&peer).copied().unwrap_or(0);
        if held >= self.wire.limits.max_per_peer {
            return false;
        }
        if self.connections.fetch_add(1, Ordering::AcqRel) >= self.wire.limits.max_connections {
            self.connections.fetch_sub(1, Ordering::AcqRel);
            return false;
        }
        per_peer.insert(peer, held + 1);
        true
    }

    fn release(&self, peer: IpAddr) {
        let mut per_peer = lock(&self.per_peer);
        if let Some(held) = per_peer.get_mut(&peer) {
            *held = held.saturating_sub(1);
            if *held == 0 {
                per_peer.remove(&peer);
            }
        }
        self.connections.fetch_sub(1, Ordering::AcqRel);
    }
}

fn dispatch(stream: TcpStream, peer: IpAddr, shared: &Arc<Shared>) {
    // A peer the rule does not allow is closed before a byte is read.
    if !shared.wire.rule.allows(peer) || !shared.admit(peer) {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    let worker = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("hushall-request".into())
        .spawn(move || {
            serve_connection(&stream, &worker);
            worker.release(peer);
        });
    if spawned.is_err() {
        shared.release(peer);
    }
}

fn serve_connection(stream: &TcpStream, shared: &Shared) {
    let io_timeout = shared.wire.limits.io_timeout;
    let configured = stream
        .set_read_timeout(Some(io_timeout))
        .and_then(|()| stream.set_write_timeout(Some(io_timeout)));
    if configured.is_ok() {
        let deadline = Instant::now() + shared.wire.limits.deadline;
        let mut reader = BufReader::new(frame::DeadlineStream::new(stream, deadline, io_timeout));
        if let Some(reply) = respond(shared, &mut reader, deadline) {
            let mut writer = stream;
            let ts = unix_secs(&*shared.clock);
            let ts_text = ts.to_string();
            let signature;
            let mut headers = Vec::new();
            if let Some(signer) = &reply.signer {
                signature = hushall_auth::sign(
                    &signer.secret,
                    REPLY_METHOD,
                    &signer.path,
                    ts,
                    &signer.nonce,
                    &reply.body,
                );
                let names = shared.wire.scheme.headers;
                headers.push((names.ts, ts_text.as_str()));
                headers.push((names.sig, signature.as_str()));
            }
            let _ = frame::write_response(&mut writer, reply.status, &headers, &reply.body);
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// What signs an answer: set once the request proved its device.
struct Signer {
    secret: Zeroizing<Vec<u8>>,
    path: String,
    nonce: String,
}

struct Reply {
    status: u16,
    body: Vec<u8>,
    signer: Option<Signer>,
}

fn plain(status: u16, error: &str) -> Reply {
    Reply {
        status,
        body: error_body(error),
        signer: None,
    }
}

fn signed(status: u16, body: Vec<u8>, signer: Signer) -> Reply {
    Reply {
        status,
        body,
        signer: Some(signer),
    }
}

fn http_failure(error: &HttpError) -> Option<Reply> {
    match error {
        HttpError::Malformed => Some(plain(400, "malformed")),
        HttpError::TooLarge => Some(plain(413, "too_large")),
        HttpError::TimedOut => Some(plain(408, "timed_out")),
        HttpError::Io => None,
    }
}

/// The request's signing headers, when each is present and well formed.
struct Claim {
    device: DeviceId,
    ts: i64,
    nonce: String,
    signature: String,
}

fn claim(head: &Head, wire: &Wire) -> Option<Claim> {
    let names = wire.scheme.headers;
    let header = |name: &str| head.header(&name.to_ascii_lowercase());
    let token = |text: &&str| {
        !text.is_empty()
            && text.len() <= MAX_TOKEN_CHARS
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    Some(Claim {
        device: DeviceId::new(header(names.device)?).ok()?,
        ts: header(names.ts)?.parse().ok()?,
        nonce: header(names.nonce).filter(token)?.to_owned(),
        signature: header(names.sig).filter(token)?.to_owned(),
    })
}

/// Reads and answers one request; None when the peer went away.
fn respond<R: Read>(
    shared: &Shared,
    reader: &mut BufReader<R>,
    deadline: Instant,
) -> Option<Reply> {
    let head = match frame::read_head(reader, deadline) {
        Ok(head) => head,
        Err(error) => return http_failure(&error),
    };
    let [method, path, version] = &head.start;
    if version != "HTTP/1.1" {
        return Some(plain(400, "malformed"));
    }
    if method != "POST" {
        return Some(plain(405, "method"));
    }
    let Some(claim) = claim(&head, &shared.wire) else {
        return Some(plain(401, "unauthorized"));
    };
    let Some(secret) = shared.secrets.secret(&claim.device) else {
        return Some(plain(401, "unauthorized"));
    };
    let body = match head
        .content_length(shared.wire.limits.max_body)
        .and_then(|length| frame::read_body(reader, length, deadline))
    {
        Ok(body) => body,
        Err(error) => return http_failure(&error),
    };
    let genuine = hushall_auth::verify(
        &secret,
        method,
        path,
        claim.ts,
        &claim.nonce,
        &body,
        &claim.signature,
    );
    if !genuine {
        return Some(plain(401, "unauthorized"));
    }
    let signer = Signer {
        secret,
        path: path.clone(),
        nonce: claim.nonce,
    };
    let now = unix_secs(&*shared.clock);
    if !hushall_auth::timestamp_fresh(claim.ts, now) {
        // Signed right, stamped too far off: the device's clock is off. It
        // is told this listener's time, signed, and may send once more.
        let body = serde_json::json!({ "error": CLOCK_REFUSAL, "now": now });
        return Some(signed(401, body.to_string().into_bytes(), signer));
    }
    if !lock(&shared.replay).admit(&claim.signature, claim.ts, now) {
        return Some(signed(401, error_body("replayed"), signer));
    }
    let handled = catch_unwind(AssertUnwindSafe(|| {
        (shared.handler)(&claim.device, path, &body)
    }));
    Some(match handled {
        Ok(Ok(answer)) => signed(200, answer, signer),
        Ok(Err(refusal)) => signed(
            refusal.status.clamp(400, 599),
            error_body(&refusal.reason),
            signer,
        ),
        Err(_) => signed(500, error_body("failed"), signer),
    })
}

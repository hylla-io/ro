//! The one place an applet's sockets are made: by name, to a server, and
//! under TLS. `cargo xtask check-outbound-clients` fails on any other.
//!
//! An applet's own server is always reached directly, at tailnet addresses
//! only. An outside connection's server is reached by the [`OutsideRoute`]
//! its host chose: ro's rule for its own requests lives in
//! `ro_public_fetch::outbound`, which this crate does not know, so the
//! answer comes in as a value. With no route, nothing is dialed.

use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::link::Base;
use super::net::{read_head, Closer, NetError};

/// Longest wait to connect to one address.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for a proxy to take the connection and open its tunnel, so
/// a silent one does not hold a request for all the time its answer has.
/// The proxy's name lookup comes before it and is the system's to end.
const TUNNEL_TIME: Duration = Duration::from_secs(30);

/// How an outside connection's server is reached. Under a proxy ro cannot
/// use there is no route, and the host refuses the request before this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutsideRoute {
    /// No proxy is in use.
    Direct,
    /// A tunnel (HTTP CONNECT) through this proxy, TLS to the server inside
    /// it. The proxy resolves the server's name; this device never does.
    HttpProxy { host: String, port: u16 },
}

/// Names and sockets, so a test sees each one asked for.
pub(crate) trait Net {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>>;
    fn connect(&self, addr: SocketAddr, deadline: Instant) -> Result<DeadlineSocket, NetError>;

    /// How long a proxy may take to open its tunnel.
    fn tunnel_time(&self) -> Duration {
        TUNNEL_TIME
    }
}

/// The system's names and sockets.
pub(crate) struct SystemNet;

impl Net for SystemNet {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        Ok((host, port).to_socket_addrs()?.collect())
    }

    fn connect(&self, addr: SocketAddr, deadline: Instant) -> Result<DeadlineSocket, NetError> {
        connect(addr, deadline, Waiting::here())
    }
}

/// How a read or write waits for its socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waiting {
    /// Inside the socket call, which ends at the deadline: no wake-ups and
    /// no delay. Unix promises that a shutdown wakes such a call.
    Blocking,
    /// On [`Line::wake`], with looks at a socket that never blocks. Windows
    /// does not promise that a shutdown wakes a call already in the socket.
    Polling,
}

impl Waiting {
    /// The way this system needs.
    pub(crate) const fn here() -> Self {
        if cfg!(windows) {
            Self::Polling
        } else {
            Self::Blocking
        }
    }
}

/// First pause between two looks at a polled socket; each pause is twice the
/// one before, up to a limit that is higher once a wait is no longer short.
const FIRST_PAUSE: Duration = Duration::from_millis(1);
const SHORT_WAIT: Duration = Duration::from_secs(1);
const LONGEST_PAUSE_OF_A_SHORT_WAIT: Duration = Duration::from_millis(20);
const LONGEST_PAUSE: Duration = Duration::from_millis(100);

/// The pause after `pause`, in a wait that has lasted `waited`.
fn next_pause(pause: Duration, waited: Duration) -> Duration {
    let longest = if waited < SHORT_WAIT {
        LONGEST_PAUSE_OF_A_SHORT_WAIT
    } else {
        LONGEST_PAUSE
    };
    (pause * 2).min(longest)
}

/// A connected socket and whether its request was ended.
pub(crate) struct Line {
    stream: TcpStream,
    waiting: Waiting,
    ended: Mutex<bool>,
    wake: Condvar,
    /// How many waits have begun, so a test ends one that is under way. A
    /// blocking socket call counts as one, for it may wait.
    #[cfg(test)]
    waits: std::sync::atomic::AtomicUsize,
}

impl Line {
    fn ended(&self) -> MutexGuard<'_, bool> {
        self.ended.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Raises the flag and wakes a polling wait. The socket itself is not
    /// touched, so a call already blocked in it stays there.
    pub(crate) fn end_waits(&self) {
        *self.ended() = true;
        self.wake.notify_all();
    }

    /// Ends every wait on this socket, now and later, and tells the other
    /// side. The flag is up before the shutdown, so a call that the shutdown
    /// wakes finds it.
    pub(crate) fn close(&self) {
        self.end_waits();
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    /// Makes `attempt` until it is done, the request is ended or the
    /// deadline passes. `attempt` is given the longest time its socket call
    /// may block, or none for a socket that never blocks.
    fn until(
        &self,
        deadline: Instant,
        mut attempt: impl FnMut(&TcpStream, Option<Duration>) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let began = Instant::now();
        let mut pause = FIRST_PAUSE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if *self.ended() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let done = match self.waiting {
                Waiting::Blocking => {
                    self.count_wait();
                    attempt(&self.stream, Some(left))
                }
                Waiting::Polling => attempt(&self.stream, None),
            };
            // Held from this look to the wait, so an end between them is seen.
            let ended = self.ended();
            if *ended {
                // The end of a socket closed here is not the answer's end.
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            match (done, self.waiting) {
                (Err(error), Waiting::Polling) if error.kind() == io::ErrorKind::WouldBlock => {}
                // Unix's word for a socket call that ran out of its time.
                (Err(error), Waiting::Blocking) if error.kind() == io::ErrorKind::WouldBlock => {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                (done, _) => return done,
            }
            self.count_wait();
            drop(
                self.wake
                    .wait_timeout(ended, pause.min(left))
                    .unwrap_or_else(PoisonError::into_inner),
            );
            pause = next_pause(pause, began.elapsed());
        }
    }

    fn count_wait(&self) {
        #[cfg(test)]
        self.waits.fetch_add(1, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn waits(&self) -> usize {
        self.waits.load(Ordering::Acquire)
    }
}

/// A socket whose every read and write waits no longer than the request
/// has left, and no longer than until its [`Closer`] ends it.
pub(crate) struct DeadlineSocket {
    line: Arc<Line>,
    deadline: Instant,
}

impl DeadlineSocket {
    pub(crate) fn new(stream: TcpStream, deadline: Instant, waiting: Waiting) -> io::Result<Self> {
        if waiting == Waiting::Polling {
            stream.set_nonblocking(true)?;
        }
        Ok(Self {
            line: Arc::new(Line {
                stream,
                waiting,
                ended: Mutex::new(false),
                wake: Condvar::new(),
                #[cfg(test)]
                waits: std::sync::atomic::AtomicUsize::new(0),
            }),
            deadline,
        })
    }

    /// Ends this socket from another thread.
    pub(crate) fn closer(&self) -> Closer {
        Closer(self.line.clone())
    }
}

impl Read for DeadlineSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.line.until(self.deadline, |mut stream, longest| {
            if longest.is_some() {
                stream.set_read_timeout(longest)?;
            }
            stream.read(buf)
        })
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.line.until(self.deadline, |mut stream, longest| {
            if longest.is_some() {
                stream.set_write_timeout(longest)?;
            }
            stream.write(buf)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        // A TCP socket holds nothing back.
        Ok(())
    }
}

/// Connects to one address.
pub(crate) fn connect(
    addr: SocketAddr,
    deadline: Instant,
    waiting: Waiting,
) -> Result<DeadlineSocket, NetError> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(NetError::TimedOut);
    }
    match TcpStream::connect_timeout(&addr, left.min(CONNECT_TIMEOUT)) {
        Ok(stream) => {
            let _ = stream.set_nodelay(true);
            DeadlineSocket::new(stream, deadline, waiting).map_err(|_| NetError::Unreachable)
        }
        Err(error) if error.kind() == io::ErrorKind::TimedOut => Err(NetError::TimedOut),
        Err(_) => Err(NetError::Unreachable),
    }
}

/// Whether the request was ended before its socket was there to close. The
/// flag is raised after the setting changed, so a route read before the
/// change dials nothing once the flag is up.
pub(crate) type Cancelled<'a> = Option<&'a AtomicBool>;

fn going(cancelled: Cancelled<'_>) -> Result<(), NetError> {
    match cancelled {
        Some(flag) if flag.load(Ordering::Acquire) => Err(NetError::Cancelled),
        _ => Ok(()),
    }
}

/// Connects to the first of `addrs` that answers; each is dialed only while
/// the request still goes on.
fn first_of(
    net: &dyn Net,
    addrs: &[SocketAddr],
    deadline: Instant,
    cancelled: Cancelled<'_>,
) -> Result<DeadlineSocket, NetError> {
    let mut last = NetError::Unreachable;
    for addr in addrs {
        going(cancelled)?;
        if Instant::now() >= deadline {
            return Err(NetError::TimedOut);
        }
        match net.connect(*addr, deadline) {
            Ok(socket) => return Ok(socket),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// The resolved addresses `base` may be connected at. An applet's server
/// is only ever reached on the tailnet, as the phone reaches the Mac
/// (`ro_sync::tailnet::tailnet_addrs`): a `.ts.net` name that resolves
/// anywhere else is refused rather than followed. An outside connection's
/// server takes what its name resolves to.
fn admitted(base: &Base, resolved: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, NetError> {
    if !base.tailnet_only() {
        return Ok(resolved);
    }
    let kept = ro_sync::tailnet::tailnet_addrs(resolved);
    if kept.is_empty() {
        return Err(NetError::OffTailnet);
    }
    Ok(kept)
}

/// A socket that speaks to `base`'s server: straight to it, or through the
/// proxy's tunnel. `connected` gets the closer as soon as the socket is
/// connected, before the proxy answers. `route` counts only for an outside
/// connection's server, which has none unless its host gave one. A cancelled
/// request looks up and dials nothing more.
fn reach(
    net: &dyn Net,
    base: &Base,
    route: Option<&OutsideRoute>,
    deadline: Instant,
    cancelled: Cancelled<'_>,
    connected: &mut dyn FnMut(Closer),
) -> Result<DeadlineSocket, NetError> {
    going(cancelled)?;
    let proxy = match route {
        _ if base.tailnet_only() => None,
        None => return Err(NetError::NoRoute),
        Some(OutsideRoute::Direct) => None,
        Some(OutsideRoute::HttpProxy { host, port }) => Some((host.as_str(), *port)),
    };
    let Some((host, port)) = proxy else {
        let resolved = net
            .resolve(base.host(), base.port())
            .map_err(|_| NetError::Unreachable)?;
        let socket = first_of(net, &admitted(base, resolved)?, deadline, cancelled)?;
        connected(socket.closer());
        return Ok(socket);
    };
    let resolved = net.resolve(host, port).map_err(|_| NetError::Proxy)?;
    let opened_by = deadline.min(Instant::now() + net.tunnel_time());
    let mut socket = first_of(net, &resolved, opened_by, cancelled)
        .map_err(|error| proxy_error(error, deadline))?;
    connected(socket.closer());
    open_tunnel(&mut socket, base, opened_by).map_err(|error| proxy_error(error, deadline))?;
    // The tunnel is open: the request has all its own time again.
    socket.deadline = deadline;
    Ok(socket)
}

/// A failure before the tunnel is open is the proxy's, unless the request
/// itself is out of time.
fn proxy_error(error: NetError, deadline: Instant) -> NetError {
    match error {
        NetError::Cancelled => NetError::Cancelled,
        NetError::TimedOut if Instant::now() >= deadline => NetError::TimedOut,
        _ => NetError::Proxy,
    }
}

/// Asks the proxy for a tunnel to `base`'s server. ro's proxy setting holds
/// no name or password, so a proxy that asks for one (407) refuses.
fn open_tunnel<S: Read + Write>(
    socket: &mut S,
    base: &Base,
    deadline: Instant,
) -> Result<(), NetError> {
    let target = format!("{}:{}", base.host(), base.port());
    socket.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())?;
    socket.flush()?;
    // One byte at a time: what follows the head belongs to the tunnel.
    let (status, _) = read_head(&mut BufReader::with_capacity(1, socket), deadline)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(NetError::Proxy)
    }
}

fn tls_config() -> Result<Arc<rustls::ClientConfig>, NetError> {
    static CONFIG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            // rustls 0.23.48 deprecates the ring provider because ring has no
            // post-quantum key exchange. The aws-lc-rs provider would add a C
            // build to the iPhone and iPad binary; moving to it is its own change.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let verifier = rustls_platform_verifier::Verifier::new(provider.clone()).ok()?;
            let mut config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            Some(Arc::new(config))
        })
        .clone()
        .ok_or(NetError::Tls)
}

/// TLS to a server, on the socket that reached it.
pub(crate) type TlsSocket = rustls::StreamOwned<rustls::ClientConnection, DeadlineSocket>;

/// Reaches `base`'s server and starts TLS with it; see [`reach`].
pub(crate) fn tls(
    net: &dyn Net,
    base: &Base,
    route: Option<&OutsideRoute>,
    deadline: Instant,
    cancelled: Cancelled<'_>,
    connected: &mut dyn FnMut(Closer),
) -> Result<TlsSocket, NetError> {
    tls_with(tls_config, net, base, route, deadline, cancelled, connected)
}

/// [`tls`] with the trust `config` gives; a test trusts its own server.
fn tls_with(
    config: impl FnOnce() -> Result<Arc<rustls::ClientConfig>, NetError>,
    net: &dyn Net,
    base: &Base,
    route: Option<&OutsideRoute>,
    deadline: Instant,
    cancelled: Cancelled<'_>,
    connected: &mut dyn FnMut(Closer),
) -> Result<TlsSocket, NetError> {
    let socket = reach(net, base, route, deadline, cancelled, connected)?;
    let name = rustls::pki_types::ServerName::try_from(base.host().to_owned())
        .map_err(|_| NetError::Tls)?;
    let connection = rustls::ClientConnection::new(config()?, name).map_err(|_| NetError::Tls)?;
    Ok(rustls::StreamOwned::new(connection, socket))
}

#[cfg(test)]
mod tests {
    use super::super::net::tests::WAYS_TO_END;
    use super::super::net::{open_on, Limits, Request};
    use super::*;
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    fn addrs(list: &[&str]) -> Vec<SocketAddr> {
        list.iter().map(|addr| addr.parse().unwrap()).collect()
    }

    /// Answers names from a table, records every name and address asked for,
    /// and gives each connection to one listener on this device.
    struct FakeNet {
        names: Vec<(&'static str, &'static str)>,
        listener: SocketAddr,
        resolved: Mutex<Vec<String>>,
        dialed: Mutex<Vec<SocketAddr>>,
        tunnel_time: Duration,
        waiting: Waiting,
        /// The person's setting changes at this step: the request is ended
        /// while it runs, and an address dialed then gives no socket.
        ended_at: Option<Step>,
        ended: AtomicBool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Before,
        Lookup,
        Dial,
    }

    impl Net for FakeNet {
        fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
            self.resolved.lock().unwrap().push(format!("{host}:{port}"));
            self.at(Step::Lookup);
            let found: Vec<SocketAddr> = self
                .names
                .iter()
                .filter(|(name, _)| *name == host)
                .map(|(_, ip)| SocketAddr::new(ip.parse().unwrap(), port))
                .collect();
            if found.is_empty() {
                return Err(io::ErrorKind::NotFound.into());
            }
            Ok(found)
        }

        fn connect(&self, addr: SocketAddr, deadline: Instant) -> Result<DeadlineSocket, NetError> {
            self.dialed.lock().unwrap().push(addr);
            if self.at(Step::Dial) {
                return Err(NetError::Unreachable);
            }
            connect(self.listener, deadline, self.waiting)
        }

        fn tunnel_time(&self) -> Duration {
            self.tunnel_time
        }
    }

    const PROVIDER: &str = "api.example.com";
    const PROXY: &str = "proxy.example.com";
    const OWN: &str = "my-mac.example.ts.net";

    fn fake(listener: SocketAddr) -> FakeNet {
        FakeNet {
            names: vec![
                (PROVIDER, "203.0.113.7"),
                (PROXY, "198.51.100.9"),
                (OWN, "100.64.0.1"),
            ],
            listener,
            resolved: Mutex::default(),
            dialed: Mutex::default(),
            tunnel_time: TUNNEL_TIME,
            waiting: Waiting::here(),
            ended_at: None,
            ended: AtomicBool::new(false),
        }
    }

    impl FakeNet {
        /// Whether the request ends at `step`; its flag is up from then on.
        fn at(&self, step: Step) -> bool {
            let ends = self.ended_at == Some(step);
            if ends {
                self.ended.store(true, Ordering::Release);
            }
            ends
        }

        fn asked(&self) -> (Vec<String>, Vec<SocketAddr>) {
            (
                self.resolved.lock().unwrap().clone(),
                self.dialed.lock().unwrap().clone(),
            )
        }
    }

    /// Takes one connection, reads one head from it and sends `answer`.
    fn answers(answer: &'static [u8]) -> (SocketAddr, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let _ = stream.write_all(answer);
            String::from_utf8(head).unwrap()
        });
        (addr, server)
    }

    /// A listener nobody should need: it only gives a socket somewhere to go.
    fn quiet() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (listener, addr)
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    fn through_proxy() -> OutsideRoute {
        OutsideRoute::HttpProxy {
            host: PROXY.into(),
            port: 3128,
        }
    }

    #[test]
    fn under_an_http_proxy_an_outside_server_is_asked_of_the_proxy_and_never_dialed() {
        for (port, target) in [
            (None, "api.example.com:443"),
            (Some(8443), "api.example.com:8443"),
        ] {
            // The byte after the head is the tunnel's and must still be there.
            let (addr, server) = answers(b"HTTP/1.1 200 Connection established\r\nVia: p\r\n\r\nT");
            let net = fake(addr);
            let base = Base::outside(PROVIDER.into(), port);
            let mut closers = 0;
            let mut socket = reach(
                &net,
                &base,
                Some(&through_proxy()),
                soon(),
                None,
                &mut |_| {
                    closers += 1;
                },
            )
            .unwrap();
            let mut first = [0u8; 1];
            socket.read_exact(&mut first).unwrap();
            assert_eq!((&first, closers), (b"T", 1));
            assert_eq!(
                server.join().unwrap(),
                format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")
            );
            assert_eq!(
                net.asked(),
                (
                    vec!["proxy.example.com:3128".to_owned()],
                    addrs(&["198.51.100.9:3128"])
                ),
                "the provider's name is not even looked up here"
            );
        }
    }

    /// The wait for the proxy's answer, and the wait inside the TLS
    /// handshake, on a server that takes the connection and says nothing.
    #[test]
    fn a_closer_ends_the_wait_for_the_proxy_and_for_the_handshake() {
        for end in WAYS_TO_END {
            for (route, want) in [
                (through_proxy(), NetError::Proxy),
                (OutsideRoute::Direct, NetError::Broken),
            ] {
                let (_listener, addr) = quiet();
                let (closer_tx, closer_rx) = std::sync::mpsc::channel();
                let started = Instant::now();
                let opening = std::thread::spawn(move || {
                    let base = Base::outside(PROVIDER.into(), None);
                    let request = Request {
                        method: "GET".into(),
                        target: "/".into(),
                        headers: Vec::new(),
                        body: Vec::new(),
                    };
                    let limits = Limits {
                        max_response_bytes: 1024,
                        deadline: Duration::from_secs(30),
                    };
                    let deadline = Instant::now() + limits.deadline;
                    let mut net = fake(addr);
                    net.waiting = end.waiting;
                    tls(&net, &base, Some(&route), deadline, None, &mut |c| {
                        let _ = closer_tx.send(c);
                    })
                    .and_then(|tls| open_on(tls, &base.authority(), &request, limits, deadline))
                    .err()
                });
                let closer = closer_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                end.once_waiting(&closer, 0);
                assert_eq!(opening.join().unwrap(), Some(want), "{end:?}");
                assert!(started.elapsed() < Duration::from_secs(10), "{end:?}");
            }
        }
    }

    #[test]
    fn a_polled_socket_is_looked_at_less_often_once_the_wait_is_long() {
        let ms = Duration::from_millis;
        for (pause, waited, next) in [
            (1, 1, 2),
            (16, 31, 20),
            (20, 999, 20),
            (20, 1000, 40),
            (80, 1200, 100),
            (100, 600_000, 100),
        ] {
            assert_eq!(next_pause(ms(pause), ms(waited)), ms(next), "{waited} ms");
        }
    }

    #[test]
    fn a_proxy_that_opens_no_tunnel_is_never_passed_by() {
        let base = Base::outside(PROVIDER.into(), None);
        for answer in [
            &b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n"[..],
            b"HTTP/1.1 502 Bad Gateway\r\n\r\n",
            b"SSH-2.0\r\n\r\n",
            b"",
        ] {
            let (addr, server) = answers(answer);
            let net = fake(addr);
            let error = reach(
                &net,
                &base,
                Some(&through_proxy()),
                soon(),
                None,
                &mut |_| {},
            )
            .err();
            assert_eq!(error, Some(NetError::Proxy));
            server.join().unwrap();
            assert_eq!(net.asked().1, addrs(&["198.51.100.9:3128"]));
        }
        // A proxy whose name is not known: nothing is dialed.
        let (_listener, addr) = quiet();
        let net = fake(addr);
        let lost = OutsideRoute::HttpProxy {
            host: "gone.example.com".into(),
            port: 3128,
        };
        let error = reach(&net, &base, Some(&lost), soon(), None, &mut |_| {}).err();
        assert_eq!(error, Some(NetError::Proxy));
        assert_eq!(net.asked().1, []);
    }

    #[test]
    fn a_silent_proxy_is_given_up_long_before_the_request_is() {
        // It takes the connection and never answers.
        let (_listener, addr) = quiet();
        let mut net = fake(addr);
        net.tunnel_time = Duration::from_millis(20);
        let base = Base::outside(PROVIDER.into(), None);
        let deadline = Instant::now() + Duration::from_secs(600);
        let error = reach(
            &net,
            &base,
            Some(&through_proxy()),
            deadline,
            None,
            &mut |_| {},
        )
        .err();
        assert_eq!(error, Some(NetError::Proxy));
        assert_eq!(net.asked().1, addrs(&["198.51.100.9:3128"]));
        // A request with less time than that ends as out of time.
        net.tunnel_time = TUNNEL_TIME;
        let deadline = Instant::now() + Duration::from_millis(20);
        let error = reach(
            &net,
            &base,
            Some(&through_proxy()),
            deadline,
            None,
            &mut |_| {},
        )
        .err();
        assert_eq!(error, Some(NetError::TimedOut));
    }

    #[test]
    fn an_open_tunnel_has_all_the_request_s_time() {
        let (addr, server) = answers(b"HTTP/1.1 200 OK\r\n\r\n");
        let net = fake(addr);
        let base = Base::outside(PROVIDER.into(), None);
        let deadline = Instant::now() + Duration::from_secs(600);
        let socket = reach(
            &net,
            &base,
            Some(&through_proxy()),
            deadline,
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(socket.deadline, deadline);
        server.join().unwrap();
    }

    /// One DER value.
    fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let mut out = vec![tag];
        match body.len() {
            len @ 0..=0x7f => out.push(len as u8),
            len @ 0x80..=0xff => out.extend([0x81, len as u8]),
            len => {
                out.push(0x82);
                out.extend((len as u16).to_be_bytes());
            }
        }
        out.extend(body);
        out
    }

    /// A certificate for `name` alone, signed with its own new key, and
    /// that key. Made for each test, so no key is kept in the repository.
    fn certificate(name: &str) -> (Vec<u8>, Vec<u8>) {
        use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
        let random = ring::rand::SystemRandom::new();
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, key.as_ref(), &random)
            .unwrap();
        // ecdsa-with-SHA256
        let signed_by = der(
            0x30,
            &[&der(
                0x06,
                &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]],
            )],
        );
        let common_name = der(
            0x30,
            &[&der(0x06, &[&[0x55, 0x04, 0x03]]), &der(0x0c, &[b"test"])],
        );
        let who = der(0x30, &[&der(0x31, &[&common_name])]);
        let when = der(
            0x30,
            &[
                &der(0x17, &[b"200101000000Z"]),
                &der(0x17, &[b"491231235959Z"]),
            ],
        );
        // id-ecPublicKey on prime256v1
        let curve = der(
            0x30,
            &[
                &der(0x06, &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]]),
                &der(0x06, &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]]),
            ],
        );
        let public = der(
            0x30,
            &[&curve, &der(0x03, &[&[0], pair.public_key().as_ref()])],
        );
        // subjectAltName with one DNS name
        let names = der(0x30, &[&der(0x82, &[name.as_bytes()])]);
        let extension = der(
            0x30,
            &[&der(0x06, &[&[0x55, 0x1d, 0x11]]), &der(0x04, &[&names])],
        );
        let extensions = der(0xa3, &[&der(0x30, &[&extension])]);
        let body = der(
            0x30,
            &[
                &der(0xa0, &[&der(0x02, &[&[2]])]),
                &der(0x02, &[&[1]]),
                &signed_by,
                &who,
                &when,
                &who,
                &public,
                &extensions,
            ],
        );
        let signature = pair.sign(&random, &body).unwrap();
        let whole = der(
            0x30,
            &[&body, &signed_by, &der(0x03, &[&[0], signature.as_ref()])],
        );
        (whole, key.as_ref().to_vec())
    }

    #[allow(deprecated)]
    fn provider() -> Arc<rustls::crypto::CryptoProvider> {
        Arc::new(rustls::crypto::ring::default_provider())
    }

    /// Bytes up to and with the blank line that ends a head.
    fn head_of(stream: &mut impl Read) -> String {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            head.push(byte[0]);
        }
        String::from_utf8(head).unwrap()
    }

    /// What the proxy read, the TLS name asked for, and what the server read
    /// inside the tunnel.
    type Heard = (String, Option<String>, String);

    /// A proxy that opens the tunnel, and behind it a TLS server whose
    /// certificate is for `name`; and a trust in that certificate alone.
    fn tunnel_to(
        name: &str,
        answer: &'static [u8],
    ) -> (SocketAddr, JoinHandle<Heard>, Arc<rustls::ClientConfig>) {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let (certificate, key) = certificate(name);
        let certificate = CertificateDer::from(certificate);
        let mut roots = rustls::RootCertStore::empty();
        roots.add(certificate.clone()).unwrap();
        let client = rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server = rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![certificate],
                PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key)),
            )
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let asked = head_of(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            let connection = rustls::ServerConnection::new(Arc::new(server)).unwrap();
            let mut tls = rustls::StreamOwned::new(connection, stream);
            let inside = head_of(&mut tls);
            if !inside.is_empty() {
                tls.write_all(answer).unwrap();
                tls.conn.send_close_notify();
                let _ = tls.flush();
            }
            (asked, tls.conn.server_name().map(str::to_owned), inside)
        });
        (addr, thread, Arc::new(client))
    }

    fn get() -> Request {
        Request {
            method: "GET".into(),
            target: "/v1/models".into(),
            headers: vec![("Authorization".into(), "Bearer made-up-key".into())],
            body: Vec::new(),
        }
    }

    const LIMITS: Limits = Limits {
        max_response_bytes: 1024,
        deadline: Duration::from_secs(5),
    };

    #[test]
    fn a_streamed_answer_comes_through_the_tunnel_under_the_server_s_own_tls() {
        let (addr, server, trust) = tunnel_to(
            PROVIDER,
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello",
        );
        let net = fake(addr);
        let base = Base::outside(PROVIDER.into(), None);
        let deadline = soon();
        let tls = tls_with(
            || Ok(trust),
            &net,
            &base,
            Some(&through_proxy()),
            deadline,
            None,
            &mut |_| {},
        )
        .unwrap();
        let mut open = open_on(tls, &base.authority(), &get(), LIMITS, deadline).unwrap();
        assert_eq!(open.status, 200);
        let mut body = Vec::new();
        while let Some(part) = open.parts.next_part(1024).unwrap() {
            body.extend(part);
        }
        assert_eq!(body, b"hello");
        let (asked, name, inside) = server.join().unwrap();
        assert_eq!(
            asked,
            "CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n"
        );
        assert_eq!(name.as_deref(), Some(PROVIDER));
        assert!(
            inside.starts_with("GET /v1/models HTTP/1.1\r\n"),
            "{inside}"
        );
        assert!(inside.contains("made-up-key"), "{inside}");
    }

    #[test]
    fn a_tunnel_to_a_server_with_another_name_gets_no_request() {
        let (addr, server, trust) = tunnel_to("other.example.com", b"");
        let net = fake(addr);
        let base = Base::outside(PROVIDER.into(), None);
        let deadline = soon();
        let error = tls_with(
            || Ok(trust),
            &net,
            &base,
            Some(&through_proxy()),
            deadline,
            None,
            &mut |_| {},
        )
        .and_then(|tls| open_on(tls, &base.authority(), &get(), LIMITS, deadline))
        .err();
        assert_eq!(error, Some(NetError::Tls));
        assert_eq!(server.join().unwrap().2, "", "nothing was sent inside");
    }

    #[test]
    fn a_cancelled_request_looks_up_and_dials_nothing_more() {
        let base = Base::outside(PROVIDER.into(), None);
        for (route, name, first) in [
            (
                OutsideRoute::Direct,
                "api.example.com:443",
                "203.0.113.7:443",
            ),
            (
                through_proxy(),
                "proxy.example.com:3128",
                "198.51.100.9:3128",
            ),
        ] {
            for (step, looked_up, dialed) in [
                (Step::Before, vec![], vec![]),
                (Step::Lookup, vec![name.to_owned()], vec![]),
                // Both names have a second address, which is left alone.
                (Step::Dial, vec![name.to_owned()], addrs(&[first])),
            ] {
                let (_listener, addr) = quiet();
                let mut net = fake(addr);
                net.names.push((PROVIDER, "203.0.113.8"));
                net.names.push((PROXY, "198.51.100.10"));
                net.ended_at = Some(step);
                net.at(Step::Before);
                let mut closers = 0;
                let error = reach(
                    &net,
                    &base,
                    Some(&route),
                    soon(),
                    Some(&net.ended),
                    &mut |_| closers += 1,
                )
                .err();
                assert_eq!(error, Some(NetError::Cancelled), "{route:?} {step:?}");
                assert_eq!(net.asked(), (looked_up, dialed), "{route:?} {step:?}");
                assert_eq!(closers, 0);
            }
        }
    }

    #[test]
    fn an_outside_server_with_no_route_is_refused_and_nothing_is_dialed() {
        let (_listener, addr) = quiet();
        let net = fake(addr);
        let base = Base::outside(PROVIDER.into(), None);
        let error = reach(&net, &base, None, soon(), None, &mut |_| {}).err();
        assert_eq!(error, Some(NetError::NoRoute));
        assert_eq!(net.asked(), (vec![], vec![]));
    }

    #[test]
    fn with_no_proxy_an_outside_server_is_dialed_directly() {
        let (_listener, addr) = quiet();
        let net = fake(addr);
        let base = Base::outside(PROVIDER.into(), None);
        assert!(reach(
            &net,
            &base,
            Some(&OutsideRoute::Direct),
            soon(),
            None,
            &mut |_| {}
        )
        .is_ok());
        assert_eq!(
            net.asked(),
            (
                vec!["api.example.com:443".to_owned()],
                addrs(&["203.0.113.7:443"])
            )
        );
    }

    #[test]
    fn an_applets_own_server_is_dialed_directly_whatever_the_route() {
        let base = Base::parse("https://my-mac.example.ts.net").unwrap();
        for route in [None, Some(OutsideRoute::Direct), Some(through_proxy())] {
            let (_listener, addr) = quiet();
            let net = fake(addr);
            assert!(reach(&net, &base, route.as_ref(), soon(), None, &mut |_| {}).is_ok());
            assert_eq!(
                net.asked(),
                (
                    vec!["my-mac.example.ts.net:443".to_owned()],
                    addrs(&["100.64.0.1:443"])
                ),
                "{route:?}"
            );
        }
    }

    #[test]
    fn an_applet_server_is_reached_only_at_its_tailnet_addresses() {
        let applet = Base::parse("https://mac.tail1.ts.net").unwrap();
        let mixed = addrs(&[
            "93.184.216.34:443",
            "100.101.102.103:443",
            "192.168.1.2:443",
            "[fd7a:115c:a1e0::1]:443",
        ]);
        assert_eq!(
            admitted(&applet, mixed).unwrap(),
            addrs(&["100.101.102.103:443", "[fd7a:115c:a1e0::1]:443"])
        );
        for elsewhere in [
            addrs(&["93.184.216.34:443"]),
            addrs(&["127.0.0.1:443", "[::1]:443"]),
            addrs(&["10.0.0.1:443", "100.128.0.1:443"]),
            Vec::new(),
        ] {
            assert_eq!(
                admitted(&applet, elsewhere.clone()),
                Err(NetError::OffTailnet),
                "{elsewhere:?}"
            );
        }
        assert!(NetError::OffTailnet.to_string().contains("Tailscale"));
    }

    #[test]
    fn an_outside_server_takes_what_its_name_resolves_to() {
        let outside = Base::outside("api.example.com".into(), None);
        let public = addrs(&["93.184.216.34:443", "[2001:db8::1]:443"]);
        assert_eq!(admitted(&outside, public.clone()).unwrap(), public);
    }

    #[test]
    fn the_tls_config_builds_with_the_system_trust() {
        assert!(tls_config().is_ok());
    }
}

//! Each test runs a real listener and a real transport on loopback.

use std::collections::BTreeMap;
use std::io::{BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hushall::{
    Clock, DeviceField, DeviceId, Key, Member, SystemClock, Transport, TransportError,
    EXCHANGE_PATH,
};
use hushall_auth::{Headers, Scheme};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::frame;
use crate::{
    Handler, HttpTransport, Limits, Listener, PeerRule, Refusal, Secrets, SharedClock, Wire,
};

const SCHEME: Scheme = Scheme {
    code_label: "test code v1",
    key_label: "test key v1",
    record_label: "test record v1",
    headers: Headers {
        device: "X-Device",
        ts: "X-Ts",
        nonce: "X-Nonce",
        sig: "X-Sig",
    },
};
const SECRET: &[u8] = b"a secret only air and studio hold";
const T: Duration = Duration::from_secs(5);

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

struct Keys(BTreeMap<DeviceId, Vec<u8>>);

impl Secrets for Keys {
    fn secret(&self, device: &DeviceId) -> Option<Zeroizing<Vec<u8>>> {
        self.0.get(device).cloned().map(Zeroizing::new)
    }
}

fn keys(pairs: &[(&str, &[u8])]) -> Arc<Keys> {
    Arc::new(Keys(
        pairs
            .iter()
            .map(|(device, secret)| (id(device), secret.to_vec()))
            .collect(),
    ))
}

/// The system's clocks, with the wall clock set off by a number of
/// milliseconds.
#[derive(Default)]
struct Off {
    system: SystemClock,
    by_ms: AtomicI64,
}

impl Clock for Off {
    fn wall_ms(&self) -> u64 {
        self.system
            .wall_ms()
            .saturating_add_signed(self.by_ms.load(Ordering::Relaxed))
    }
    fn mono(&self) -> Duration {
        self.system.mono()
    }
}

fn clock(by_ms: i64) -> SharedClock {
    let clock = Off::default();
    clock.by_ms.store(by_ms, Ordering::Relaxed);
    Arc::new(clock)
}

fn wire(rule: PeerRule) -> Wire {
    Wire {
        scheme: SCHEME,
        rule,
        limits: Limits {
            io_timeout: Duration::from_secs(2),
            deadline: Duration::from_secs(5),
            ..Limits::default()
        },
    }
}

fn loopback() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

/// Studio's listener: it shares SECRET with Air, and counts what its
/// handler is given.
fn studio(rule: PeerRule, handler: Handler) -> Listener {
    Listener::bind(
        loopback(),
        wire(rule),
        keys(&[("air", SECRET)]),
        clock(0),
        handler,
    )
    .unwrap()
}

fn echo(calls: &Arc<AtomicUsize>) -> Handler {
    let calls = Arc::clone(calls);
    Arc::new(move |from, path, body| {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(format!("{from} {path} {}", String::from_utf8_lossy(body)).into_bytes())
    })
}

/// Air's transport, with Studio at `addr`.
fn air(addr: SocketAddr, rule: PeerRule, secret: &[u8], by_ms: i64) -> HttpTransport {
    let transport = HttpTransport::new(
        id("air"),
        wire(rule),
        keys(&[("studio", secret)]),
        clock(by_ms),
    );
    transport.set_addresses(id("studio"), vec![addr.to_string()]);
    transport
}

/// The bytes of one signed request.
fn request(
    device: &str,
    secret: &[u8],
    method: &str,
    ts: i64,
    nonce: &str,
    body: &[u8],
) -> Vec<u8> {
    let path = "/v1/x";
    let sig = hushall_auth::sign(secret, method, path, ts, nonce, body);
    let mut bytes = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\nX-Device: {device}\r\nX-Ts: {ts}\r\nX-Nonce: {nonce}\r\nX-Sig: {sig}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

/// Sends raw bytes; returns the status, the body and whether the answer was
/// signed for `nonce` with SECRET.
fn raw(addr: SocketAddr, bytes: &[u8], nonce: &str) -> (u16, Value, bool) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.write_all(bytes).unwrap();
    let deadline = Instant::now() + T;
    let mut reader = BufReader::new(frame::DeadlineStream::new(&stream, deadline, T));
    let head = frame::read_head(&mut reader, deadline).unwrap();
    let length = head.content_length(1 << 20).unwrap();
    let body = frame::read_body(&mut reader, length, deadline).unwrap();
    let signed = match (head.header("x-ts"), head.header("x-sig")) {
        (Some(ts), Some(sig)) => hushall_auth::verify(
            SECRET,
            hushall_auth::REPLY_METHOD,
            "/v1/x",
            ts.parse().unwrap(),
            nonce,
            &body,
            sig,
        ),
        _ => false,
    };
    let status = head.start[1].parse().unwrap();
    (
        status,
        serde_json::from_slice(&body).unwrap_or(Value::Null),
        signed,
    )
}

fn now() -> i64 {
    hushall_auth::now_unix()
}

#[test]
fn a_signed_call_is_answered_and_the_handler_sees_the_proven_sender() {
    let calls = Arc::new(AtomicUsize::new(0));
    let listener = studio(PeerRule::TailnetOrLoopback, echo(&calls));
    let transport = air(
        listener.local_addr(),
        PeerRule::TailnetOrLoopback,
        SECRET,
        0,
    );
    let answer = transport
        .call(&id("studio"), "/v1/x", b"{\"a\":1}", T)
        .unwrap();
    assert_eq!(answer, b"air /v1/x {\"a\":1}");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(transport.clock_offset(&id("studio")), 0);
}

#[test]
fn requests_that_do_not_prove_their_device_never_reach_the_handler() {
    let calls = Arc::new(AtomicUsize::new(0));
    let listener = studio(PeerRule::TailnetOrLoopback, echo(&calls));
    let addr = listener.local_addr();
    let body = b"{}";
    // Name, bytes, status, error word, whether the answer is signed.
    type Case = (&'static str, Vec<u8>, u16, Option<&'static str>, bool);
    let cases: [Case; 6] = [
        (
            "no signing headers",
            b"POST /v1/x HTTP/1.1\r\nX-Nonce: n0\r\nContent-Length: 2\r\n\r\n{}".to_vec(),
            401,
            Some("unauthorized"),
            false,
        ),
        (
            "a device it does not know",
            request("phone", SECRET, "POST", now(), "n1", body),
            401,
            Some("unauthorized"),
            false,
        ),
        (
            "signed with another secret",
            request("air", b"another secret", "POST", now(), "n2", body),
            401,
            Some("unauthorized"),
            false,
        ),
        (
            "another method",
            request("air", SECRET, "GET", now(), "n3", body),
            405,
            Some("method"),
            false,
        ),
        (
            "signed right, stamped ten minutes back",
            request("air", SECRET, "POST", now() - 600, "n4", body),
            401,
            Some("clock"),
            true,
        ),
        (
            "signed right, stamped ten minutes ahead",
            request("air", SECRET, "POST", now() + 600, "n5", body),
            401,
            Some("clock"),
            true,
        ),
    ];
    for (n, (name, bytes, status, error, signed)) in cases.into_iter().enumerate() {
        let (got, answer, was_signed) = raw(addr, &bytes, &format!("n{n}"));
        assert_eq!(got, status, "{name}");
        assert_eq!(answer["error"].as_str(), error, "{name}");
        assert_eq!(was_signed, signed, "{name}");
        if error == Some("clock") {
            let told = answer["now"].as_i64().unwrap();
            assert!((told - now()).abs() <= 2, "{name}: it tells its time");
        }
    }
    // The same signed request twice: the second is a replay.
    let once = request("air", SECRET, "POST", now(), "n6", body);
    assert_eq!(raw(addr, &once, "n6").0, 200);
    let (status, answer, signed) = raw(addr, &once, "n6");
    assert_eq!(
        (status, answer["error"].as_str(), signed),
        (401, Some("replayed"), true)
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "only the first one was handled"
    );
}

#[test]
fn a_device_whose_clock_is_ten_minutes_off_is_heard_after_one_clock_answer() {
    for by_ms in [-600_000, 600_000] {
        let calls = Arc::new(AtomicUsize::new(0));
        let listener = studio(PeerRule::TailnetOrLoopback, echo(&calls));
        let transport = air(
            listener.local_addr(),
            PeerRule::TailnetOrLoopback,
            SECRET,
            by_ms,
        );
        assert!(
            transport.call(&id("studio"), "/v1/x", b"", T).is_ok(),
            "{by_ms}"
        );
        let learned = transport.clock_offset(&id("studio"));
        assert!(
            (learned + by_ms / 1000).abs() <= 2,
            "{by_ms}: learned {learned}"
        );
        // The next call goes through at once.
        assert!(transport.call(&id("studio"), "/v1/x", b"", T).is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 2, "{by_ms}");
    }
}

#[test]
fn a_refusal_travels_signed_and_an_answer_it_did_not_sign_is_not_believed() {
    let refuse: Handler = Arc::new(|_, _, _| Err(Refusal::new(403, "that device was removed")));
    let listener = studio(PeerRule::TailnetOrLoopback, refuse);
    let transport = air(
        listener.local_addr(),
        PeerRule::TailnetOrLoopback,
        SECRET,
        0,
    );
    assert_eq!(
        transport.call(&id("studio"), "/v1/x", b"", T),
        Err(TransportError::Refused("that device was removed".into()))
    );
    // Something else answers at Studio's address.
    let impostor = TcpListener::bind(loopback()).unwrap();
    let addr = impostor.local_addr().unwrap();
    let answering = std::thread::spawn(move || {
        let (mut stream, _) = impostor.accept().unwrap();
        let mut buffer = [0u8; 2048];
        let _ = stream.read(&mut buffer);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            .unwrap();
    });
    let fooled = air(addr, PeerRule::TailnetOrLoopback, SECRET, 0);
    let result = fooled.call(&id("studio"), "/v1/x", b"", T);
    answering.join().unwrap();
    assert_eq!(
        result,
        Err(TransportError::Refused(
            "an answer it did not sign (200)".into()
        ))
    );
}

#[test]
fn a_call_that_cannot_go_out_is_unreachable_and_one_left_unanswered_times_out() {
    let closed = TcpListener::bind(loopback()).unwrap().local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let listener = studio(PeerRule::TailnetOrLoopback, echo(&calls));
    let nobody = HttpTransport::new(
        id("air"),
        wire(PeerRule::TailnetOrLoopback),
        keys(&[("studio", SECRET)]),
        clock(0),
    );
    let cases = [
        (
            "a closed port",
            air(closed, PeerRule::TailnetOrLoopback, SECRET, 0),
        ),
        (
            "loopback under the tailnet rule",
            air(listener.local_addr(), PeerRule::Tailnet, SECRET, 0),
        ),
        ("no address", nobody),
    ];
    for (name, transport) in cases {
        assert_eq!(
            transport.call(&id("studio"), "/v1/x", b"", T),
            Err(TransportError::Unreachable),
            "{name}"
        );
    }
    let no_secret = air(
        listener.local_addr(),
        PeerRule::TailnetOrLoopback,
        SECRET,
        0,
    );
    assert!(matches!(
        no_secret.call(&id("phone"), "/v1/x", b"", T),
        Err(TransportError::Refused(_))
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // It takes the request and never answers, as a computer whose process
    // is stopped: the call ends at its time-out, and reads as timed out.
    let silent = TcpListener::bind(loopback()).unwrap();
    let transport = air(
        silent.local_addr().unwrap(),
        PeerRule::TailnetOrLoopback,
        SECRET,
        0,
    );
    let started = Instant::now();
    assert_eq!(
        transport.call(&id("studio"), "/v1/x", b"", Duration::from_millis(300)),
        Err(TransportError::TimedOut)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(silent);
}

#[test]
fn a_peer_the_rule_does_not_allow_is_closed_unanswered() {
    let calls = Arc::new(AtomicUsize::new(0));
    // Loopback is not on the tailnet.
    let listener = studio(PeerRule::Tailnet, echo(&calls));
    let mut stream = TcpStream::connect(listener.local_addr()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let _ = stream.write_all(&request("air", SECRET, "POST", now(), "n7", b"{}"));
    let mut answer = Vec::new();
    let read = stream.read_to_end(&mut answer);
    assert!(
        read.is_err() || answer.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&answer)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn bodies_past_the_bound_are_refused_at_both_ends() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut small = wire(PeerRule::TailnetOrLoopback);
    small.limits.max_body = 8;
    let listener = Listener::bind(
        loopback(),
        small,
        keys(&[("air", SECRET)]),
        clock(0),
        echo(&calls),
    )
    .unwrap();
    let addr = listener.local_addr();
    let (status, answer, _) = raw(
        addr,
        &request("air", SECRET, "POST", now(), "n8", b"0123456789"),
        "n8",
    );
    assert_eq!((status, answer["error"].as_str()), (413, Some("too_large")));
    let transport = HttpTransport::new(id("air"), small, keys(&[("studio", SECRET)]), clock(0));
    transport.set_addresses(id("studio"), vec![addr.to_string()]);
    assert_eq!(
        transport.call(&id("studio"), "/v1/x", b"0123456789", T),
        Err(TransportError::Refused("the message is too long".into()))
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_peer_holds_at_most_its_share_of_connections() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut one = wire(PeerRule::TailnetOrLoopback);
    one.limits.max_per_peer = 1;
    let listener = Listener::bind(
        loopback(),
        one,
        keys(&[("air", SECRET)]),
        clock(0),
        echo(&calls),
    )
    .unwrap();
    let transport = air(
        listener.local_addr(),
        PeerRule::TailnetOrLoopback,
        SECRET,
        0,
    );
    // A connection that sends nothing holds the one slot.
    let holder = TcpStream::connect(listener.local_addr()).unwrap();
    // The holder is admitted first; then a call finds no slot.
    std::thread::sleep(Duration::from_millis(100));
    assert!(transport
        .call(&id("studio"), "/v1/x", b"", Duration::from_secs(2))
        .is_err());
    drop(holder);
    let deadline = Instant::now() + T;
    while transport.call(&id("studio"), "/v1/x", b"", T).is_err() {
        assert!(Instant::now() < deadline, "the slot came back");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn stopping_frees_the_address() {
    let calls = Arc::new(AtomicUsize::new(0));
    let listener = studio(PeerRule::TailnetOrLoopback, echo(&calls));
    let addr = listener.local_addr();
    let started = Instant::now();
    listener.stop();
    assert!(started.elapsed() < Duration::from_secs(2));
    let again = Listener::bind(
        addr,
        wire(PeerRule::TailnetOrLoopback),
        keys(&[]),
        clock(0),
        echo(&calls),
    )
    .unwrap();
    assert_eq!(again.local_addr(), addr);
}

#[test]
fn two_members_keep_one_household_over_http() {
    let system: SharedClock = Arc::new(SystemClock::new());
    let (studio_id, air_id) = (id("studio"), id("air"));
    // Air is the first device here, so it may remove Studio.
    let kit = hushall::testkit::Kit::new("air");
    let air_member = Arc::new(Mutex::new(Member::new(
        air_id.clone(),
        kit.household("air"),
    )));
    let served = Arc::clone(&air_member);
    let answer_clock = Arc::clone(&system);
    let handler: Handler = Arc::new(move |from, path, body| {
        if path != EXCHANGE_PATH {
            return Err(Refusal::new(404, "no such path"));
        }
        let mut member = served.lock().unwrap();
        member
            .answer(&*answer_clock, from, body)
            .map(|(answer, _)| answer)
            .map_err(|error| Refusal::new(403, error.to_string()))
    });
    let listener = Listener::bind(
        loopback(),
        wire(PeerRule::TailnetOrLoopback),
        keys(&[("studio", SECRET)]),
        Arc::clone(&system),
        handler,
    )
    .unwrap();
    let transport = HttpTransport::new(
        studio_id.clone(),
        wire(PeerRule::TailnetOrLoopback),
        keys(&[("air", SECRET)]),
        Arc::clone(&system),
    );
    transport.set_addresses(air_id.clone(), vec![listener.local_addr().to_string()]);

    let mut studio_member = Member::new(studio_id.clone(), kit.household("studio"));
    {
        let mut air = air_member.lock().unwrap();
        for device in [&air_id, &studio_id] {
            air.edit(
                &*system,
                Key::Device(device.clone(), DeviceField::Joined),
                json!({"key": hushall::testkit::public(device.as_str()), "kind": "mac", "admits": true}),
            )
            .unwrap();
        }
        air.edit(
            &*system,
            Key::Device(air_id.clone(), DeviceField::Name),
            json!("Air"),
        )
        .unwrap();
    }
    let done = studio_member
        .exchange(&transport, &*system, &air_id, T)
        .unwrap();
    assert_eq!((done.sent, done.kept.len()), (0, 3));
    assert_eq!(
        studio_member.household(),
        air_member.lock().unwrap().household()
    );

    // Air, the first, removes Studio: Studio's next exchange is refused,
    // signed.
    air_member
        .lock()
        .unwrap()
        .edit(
            &*system,
            Key::Device(studio_id.clone(), DeviceField::Removed),
            json!(true),
        )
        .unwrap();
    assert_eq!(
        studio_member.exchange(&transport, &*system, &air_id, T),
        Err(hushall::ExchangeError::Transport(TransportError::Refused(
            "that device was removed".into()
        )))
    );
}

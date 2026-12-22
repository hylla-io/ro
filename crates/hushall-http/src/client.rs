//! The calling end: [`HttpTransport`].

use std::collections::BTreeMap;
use std::io::BufReader;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hushall::{DeviceId, Transport, TransportError};
use hushall_auth::{NONCE_BYTES, REPLY_METHOD};
use serde_json::Value;

use crate::frame::{self, HttpError};
use crate::{lock, unix_secs, Secrets, SharedClock, Wire, CLOCK_REFUSAL};

/// hushåll's [`Transport`] over HTTP/1.1. Each call opens one connection to
/// the first address of the device that answers, sends one signed `POST`
/// and reads one answer, whose signature it checks before it believes it.
///
/// How a failure reads:
/// - [`TransportError::Unreachable`]: no address, none allowed by the rule,
///   or none took the connection and the request. The other device did not
///   act.
/// - [`TransportError::TimedOut`]: the request went out and no whole answer
///   came. The other device may have acted.
/// - [`TransportError::Refused`]: the other device answered with a refusal,
///   or with an answer that was not signed by it.
pub struct HttpTransport {
    me: DeviceId,
    wire: Wire,
    secrets: Arc<dyn Secrets>,
    clock: SharedClock,
    /// Where each device listens: `host:port` texts, tried in order.
    book: Mutex<BTreeMap<DeviceId, Vec<String>>>,
    /// Seconds to add to this clock when stamping a request for each device,
    /// learned from its signed clock answer.
    offsets: Mutex<BTreeMap<DeviceId, i64>>,
}

/// Why one try failed.
enum Failure {
    Transport(TransportError),
    /// The other device's signed answer: its clock reads this.
    Clock(i64),
}

impl From<TransportError> for Failure {
    fn from(error: TransportError) -> Self {
        Self::Transport(error)
    }
}

fn refused(reason: &str) -> TransportError {
    TransportError::Refused(reason.to_owned())
}

impl HttpTransport {
    /// The transport of device `me`.
    pub fn new(me: DeviceId, wire: Wire, secrets: Arc<dyn Secrets>, clock: SharedClock) -> Self {
        Self {
            me,
            wire,
            secrets,
            clock,
            book: Mutex::new(BTreeMap::new()),
            offsets: Mutex::new(BTreeMap::new()),
        }
    }

    /// Where `device` listens, as `host:port` texts; an empty list
    /// forgets it.
    pub fn set_addresses(&self, device: DeviceId, addresses: Vec<String>) {
        let mut book = lock(&self.book);
        if addresses.is_empty() {
            book.remove(&device);
        } else {
            book.insert(device, addresses);
        }
    }

    /// The devices it has an address for.
    pub fn known(&self) -> Vec<DeviceId> {
        lock(&self.book).keys().cloned().collect()
    }

    /// The seconds this device adds to its clock for `device`: 0 until a
    /// signed clock answer said the two clocks differ by more than the
    /// signing window.
    pub fn clock_offset(&self, device: &DeviceId) -> i64 {
        lock(&self.offsets).get(device).copied().unwrap_or(0)
    }

    fn connect(&self, to: &DeviceId, deadline: Instant) -> Result<TcpStream, TransportError> {
        let addresses = lock(&self.book).get(to).cloned().unwrap_or_default();
        for text in addresses {
            let Ok(resolved) = text.to_socket_addrs() else {
                continue;
            };
            let allowed: Vec<SocketAddr> = resolved
                .filter(|addr| self.wire.rule.allows(addr.ip()))
                .collect();
            for addr in allowed {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(TransportError::Unreachable);
                }
                let wait = left.min(self.wire.limits.connect_timeout);
                if let Ok(stream) = TcpStream::connect_timeout(&addr, wait) {
                    return Ok(stream);
                }
            }
        }
        Err(TransportError::Unreachable)
    }

    /// One try: one connection, one request, one answer.
    fn once(
        &self,
        to: &DeviceId,
        path: &str,
        body: &[u8],
        secret: &[u8],
        deadline: Instant,
    ) -> Result<Vec<u8>, Failure> {
        let stream = self.connect(to, deadline)?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(TransportError::Unreachable.into());
        }
        let io_timeout = self.wire.limits.io_timeout;
        stream
            .set_read_timeout(Some(left.min(io_timeout)))
            .and_then(|()| stream.set_write_timeout(Some(left.min(io_timeout))))
            .map_err(|_| TransportError::Unreachable)?;
        let ts = unix_secs(&*self.clock).saturating_add(self.clock_offset(to));
        let nonce = hushall_auth::random_bytes::<NONCE_BYTES>()
            .map(|bytes| hushall_auth::b64(&bytes))
            .map_err(|_| refused("no random numbers"))?;
        let signature = hushall_auth::sign(secret, "POST", path, ts, &nonce, body);
        let ts_text = ts.to_string();
        let names = self.wire.scheme.headers;
        let headers = [
            (names.device, self.me.as_str()),
            (names.ts, ts_text.as_str()),
            (names.nonce, nonce.as_str()),
            (names.sig, signature.as_str()),
        ];
        let host = stream
            .peer_addr()
            .map(|addr| addr.to_string())
            .unwrap_or_default();
        let mut writer = &stream;
        frame::write_request(&mut writer, "POST", path, &host, &headers, body)
            .map_err(|_| TransportError::Unreachable)?;
        // From here on the other device may have acted.
        let mut reader = BufReader::new(frame::DeadlineStream::new(&stream, deadline, io_timeout));
        let late = |_| TransportError::TimedOut;
        let head = frame::read_head(&mut reader, deadline).map_err(late)?;
        let status: u16 = head.start[1]
            .parse()
            .map_err(|_| TransportError::TimedOut)?;
        let length =
            head.content_length(self.wire.limits.max_body)
                .map_err(|error| match error {
                    HttpError::TooLarge => refused("the answer is too long"),
                    _ => TransportError::TimedOut,
                })?;
        let answer = frame::read_body(&mut reader, length, deadline).map_err(late)?;
        let reply_ts = head
            .header(&names.ts.to_ascii_lowercase())
            .and_then(|ts| ts.parse::<i64>().ok());
        let reply_sig = head.header(&names.sig.to_ascii_lowercase());
        let genuine = match (reply_ts, reply_sig) {
            (Some(ts), Some(sig)) => {
                hushall_auth::verify(secret, REPLY_METHOD, path, ts, &nonce, &answer, sig)
            }
            _ => false,
        };
        if !genuine {
            return Err(
                TransportError::Refused(format!("an answer it did not sign ({status})")).into(),
            );
        }
        if status == 200 {
            return Ok(answer);
        }
        let error: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
        let reason = error.get("error").and_then(Value::as_str);
        if let (401, Some(CLOCK_REFUSAL), Some(now)) =
            (status, reason, error.get("now").and_then(Value::as_i64))
        {
            return Err(Failure::Clock(now));
        }
        Err(TransportError::Refused(
            reason.map_or_else(|| format!("status {status}"), str::to_owned),
        )
        .into())
    }
}

impl Transport for HttpTransport {
    fn call(
        &self,
        to: &DeviceId,
        path: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, TransportError> {
        if body.len() > self.wire.limits.max_body {
            return Err(refused("the message is too long"));
        }
        let secret = self
            .secrets
            .secret(to)
            .ok_or_else(|| refused("no secret is shared with that device"))?;
        let deadline = Instant::now() + timeout;
        match self.once(to, path, body, &secret, deadline) {
            Ok(answer) => Ok(answer),
            Err(Failure::Transport(error)) => Err(error),
            Err(Failure::Clock(their_now)) => {
                // Its time came signed by it: stamp by its clock from now on,
                // and send once more. The first request was refused before
                // anything acted on it.
                let offset = their_now.saturating_sub(unix_secs(&*self.clock));
                lock(&self.offsets).insert(to.clone(), offset);
                match self.once(to, path, body, &secret, deadline) {
                    Ok(answer) => Ok(answer),
                    Err(Failure::Transport(error)) => Err(error),
                    Err(Failure::Clock(_)) => Err(refused("the two clocks do not agree")),
                }
            }
        }
    }
}

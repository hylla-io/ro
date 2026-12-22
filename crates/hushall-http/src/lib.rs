//! hushåll over plain HTTP/1.1: how the devices of one household reach each
//! other on a private network such as a tailnet.
//!
//! - [`HttpTransport`]: hushåll's [`Transport`](hushall::Transport). Each call
//!   is one connection, one signed request and one signed answer
//!   ([`hushall_auth::sign`] with the application's [`Scheme`]).
//! - [`Listener`]: the other end. It proves which device sent a request
//!   before it reads on, then hands the device, the path and the body to the
//!   application's [`Handler`], for example `Member::answer` on
//!   [`hushall::EXCHANGE_PATH`].
//! - [`PeerRule`]: which addresses are spoken to and served at all.
//! - [`Limits`]: every size and every wait is bounded.
//!
//! Plain blocking sockets and threads, as the rest of the household code:
//! no async runtime.
//!
//! A device whose clock is off by more than the signing window is not
//! refused for good. The listener answers a request that is signed right but
//! stamped too far off with its own time, signed; the transport learns the
//! difference for that device and sends once more.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::dbg_macro, clippy::print_stderr, clippy::print_stdout)]

use std::net::IpAddr;
use std::time::Duration;

use hushall::{Clock, DeviceId};
use zeroize::Zeroizing;

mod client;
mod frame;
mod server;
mod tailnet;
#[cfg(test)]
mod tests;

pub use client::HttpTransport;
pub use hushall_auth::Scheme;
pub use server::{Handler, Listener};
pub use tailnet::is_tailnet;

/// The error word of the signed answer to a request stamped too far from the
/// listener's clock. The answer also carries the listener's time as `now`.
pub const CLOCK_REFUSAL: &str = "clock";

/// Bounds on one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The largest body read or sent.
    pub max_body: usize,
    /// How long a connection may take to open.
    pub connect_timeout: Duration,
    /// How long one read or write may stall.
    pub io_timeout: Duration,
    /// How long one whole exchange may take on the listener.
    pub deadline: Duration,
    /// Connections a listener serves at once; more are closed unanswered.
    pub max_connections: usize,
    /// Connections one peer address may hold at once.
    pub max_per_peer: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body: 4 * 1024 * 1024,
            connect_timeout: Duration::from_secs(3),
            io_timeout: Duration::from_secs(15),
            deadline: Duration::from_secs(60),
            max_connections: 16,
            max_per_peer: 4,
        }
    }
}

/// How one application's devices speak: its signing words, which addresses
/// it speaks to and serves, and its bounds. Both ends of a call use the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wire {
    /// The application's header names (and pairing labels).
    pub scheme: Scheme,
    /// Which addresses are spoken to and served.
    pub rule: PeerRule,
    /// Bounds on each connection.
    pub limits: Limits,
}

/// Which addresses are spoken to, and which peers are served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerRule {
    /// Tailnet addresses only ([`is_tailnet`]).
    Tailnet,
    /// Tailnet addresses, and this computer's own loopback addresses: for
    /// tests and benches that run every device on one computer.
    TailnetOrLoopback,
}

impl PeerRule {
    /// Whether `ip` may be spoken to or served.
    pub fn allows(self, ip: IpAddr) -> bool {
        is_tailnet(ip) || (self == Self::TailnetOrLoopback && ip.to_canonical().is_loopback())
    }
}

/// The secret this device shares with each other device: what proves a
/// request came from it, and an answer from the device asked.
pub trait Secrets: Send + Sync {
    /// The secret shared with `device`, or None for a device this one does
    /// not know.
    fn secret(&self, device: &DeviceId) -> Option<Zeroizing<Vec<u8>>>;
}

/// An application's refusal of a proven request: a status and a short
/// reason, which travel signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The HTTP status, 400 to 599.
    pub status: u16,
    /// Why, in the application's words.
    pub reason: String,
}

impl Refusal {
    /// A refusal with `status` and `reason`.
    pub fn new(status: u16, reason: impl Into<String>) -> Self {
        Self {
            status,
            reason: reason.into(),
        }
    }
}

/// The clocks a transport or listener reads its time from: the
/// application's, so a test can set it.
pub type SharedClock = std::sync::Arc<dyn Clock + Send + Sync>;

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Unix seconds on `clock`.
fn unix_secs(clock: &dyn Clock) -> i64 {
    i64::try_from(clock.wall_ms() / 1000).unwrap_or(i64::MAX)
}

/// The body of an error answer.
fn error_body(reason: &str) -> Vec<u8> {
    serde_json::json!({ "error": reason })
        .to_string()
        .into_bytes()
}

//! How one device reaches another.

use std::time::Duration;

use crate::DeviceId;

/// Why a call got no answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// The other device could not be reached: asleep, off, or out of reach.
    #[error("the device could not be reached")]
    Unreachable,
    /// No answer came in time. The other device may have acted on the
    /// request: a call is safe to repeat only when its handler is.
    #[error("no answer came in time")]
    TimedOut,
    /// The other device answered with a refusal.
    #[error("the device refused: {0}")]
    Refused(String),
}

/// One request and one answer to another device, signed and checked by the
/// implementation. The core gives it bytes and a path; an adapter (HTTP on a
/// tailnet, or the simulated network of the `sim` feature) carries them.
pub trait Transport {
    /// Sends `body` to `path` on `to` and returns its answer.
    fn call(
        &self,
        to: &DeviceId,
        path: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, TransportError>;
}

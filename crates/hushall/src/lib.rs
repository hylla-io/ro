//! hushåll: the devices of one household, which computer runs each thing,
//! and who may ask whom. Plain data and pure rules, with no network, no
//! threads and no system clock: an application brings those in through the
//! [`Transport`] and [`Clock`] traits.
//!
//! - [`Household`]: the record every device keeps a full copy of, and the
//!   merge that keeps copies alike with no device in charge.
//! - [`Signer`], [`Trust`]: every record is signed by the device that wrote
//!   it, and counts only under the key that device was admitted with.
//! - [`Hlc`] and [`Stamp`]: the hybrid clock that orders edits.
//! - [`choose`]: which computer serves a thing now, from its runner and its
//!   fallback order.
//! - [`Lease`]: how long a runner may go on unheard, sleep included.
//! - [`Member`]: one device's copy and the exchange between two devices.
//! - [`run`]: the messages of running work on another computer.
//! - [`introduce`]: a device two others trust gives them a secret for each
//!   other.
//! - `sim` (feature `sim`): a seeded simulated network and clock.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::dbg_macro, clippy::print_stderr, clippy::print_stdout)]

mod choose;
mod clock;
mod household;
mod id;
pub mod introduce;
mod lease;
mod member;
#[cfg(any(test, feature = "sim"))]
mod rng;
pub mod run;
mod sign;
mod stamp;
mod store;
mod transport;

#[cfg(feature = "sim")]
pub mod sim;
#[cfg(any(test, feature = "sim"))]
pub mod testkit;

pub use choose::{choose, Ask, Chosen, Live, Liveness, NoRunner, Unavailable};
#[cfg(feature = "system-clock")]
pub use clock::SystemClock;
pub use clock::{correction, minutes_off, Clock, Corrected, OFF_AFTER_MS};
pub use household::{
    may_remove, Absence, Absent, Admission, Admit, Assignment, Device, DeviceField, Digest,
    Digests, Fallback, Family, Holds, Household, Key, Label, Merged, Part, Record, Refused,
    Removal, Seen, MAX_BYTES_PER_WRITER, MAX_HOLDS, MAX_KEY_BYTES, MAX_KIND_CHARS, MAX_MEMBERS,
    MAX_OTHER_PER_WRITER, MAX_PER_WRITER, MAX_RECORDS, MAX_VALUE_BYTES,
};
pub use hushall_auth::RecordKey;
pub use id::{DeviceId, IdError, Thing, MAX_ID_CHARS, MAX_THING_CHARS};
pub use lease::{takeover_after, Ended, Lease, LeaseState};
pub use member::{
    ExchangeError, Exchanged, Member, Offer, Peer, EXCHANGE_PATH, MAX_AHEAD_MS, MAX_PAGE_BYTES,
    MAX_PAGE_RECORDS,
};
pub use sign::{signing_input, PublicKey, Root, Signer, Trust};
pub use stamp::{Hlc, Stamp};
pub use store::Store;
pub use transport::{Transport, TransportError};

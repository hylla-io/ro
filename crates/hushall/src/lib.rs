//! hushåll: the devices of one household, which computer runs each thing,
//! and who may ask whom. Plain data and pure rules, with no network, no
//! threads and no system clock: an application brings those in through the
//! [`Transport`] and [`Clock`] traits.
//!
//! - [`Household`]: the record every device keeps a full copy of, and the
//!   one rule of who belongs: the first computer, plus every device it
//!   admitted that it did not remove and that did not leave.
//! - [`Root`]: which computer is the first, and the one key that may name
//!   another: the recovery code its person keeps.
//! - [`Signer`], [`Trust`]: every record is signed by the device that wrote
//!   it; a device's id is its key, so the signature checks against the id.
//! - [`Hlc`] and [`Stamp`]: the hybrid clock that orders edits.
//! - [`choose`]: which computer serves a thing now, from its runner and its
//!   fallback order.
//! - [`Lease`]: how long a runner may go on, sleep included.
//! - [`Member`]: one device's copy and the exchange between two devices.
//! - [`run`]: the messages of running work on another computer.
//! - [`remote`]: what the asker and the runner of such work each decide:
//!   whether it may start, when it must stop, and when it may start again.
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
pub mod remote;
#[cfg(any(test, feature = "sim"))]
mod rng;
mod root;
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
    hidden_in_a_name, readable_name, Admission, Admit, Assignment, Choice, Device, DeviceField,
    Digest, Digests, Fallback, Family, Gone, Holds, Household, Key, Label, Merged, Part, Record,
    Refused, Seen, Suggestion, Why, MAX_ADMITTED, MAX_BYTES_PER_HEAVY_WRITER, MAX_BYTES_PER_WRITER,
    MAX_HEAVY, MAX_HOLDS, MAX_HOUSEHOLD_BYTES, MAX_KEY_BYTES, MAX_KIND_CHARS, MAX_LEDGER_BYTES,
    MAX_LEDGER_RECORDS, MAX_LEDGER_VALUE_BYTES, MAX_MEMBERS, MAX_NAME_CHARS, MAX_OTHER_PER_WRITER,
    MAX_PER_HEAVY_WRITER, MAX_PER_WRITER, MAX_RECORDS, MAX_VALUE_BYTES,
};
pub use hushall_auth::{key_of_code, recovery_code, CodeError, RecordKey, CODE_GROUP};
pub use id::{DeviceId, IdError, Thing, MAX_ID_CHARS, MAX_THING_CHARS};
pub use lease::{Ended, Lease, LeaseState, SET_BACK};
pub use member::{
    ExchangeError, Exchanged, Member, Offer, Peer, EXCHANGE_PATH, MAX_AHEAD_MS, MAX_MESSAGE_BYTES,
    MAX_PAGE_BYTES, MAX_PAGE_RECORDS, MAX_PEER_BYTES,
};
pub use root::{BadRoot, HouseholdId, Learned, NotMoved, Root, MAX_MOVES, MAX_ROOT_BYTES};
pub use sign::{signing_input, Proven, PublicKey, Signer, Trust, Unproven};
pub use stamp::{Hlc, Stamp};
pub use store::Store;
pub use transport::{Transport, TransportError};

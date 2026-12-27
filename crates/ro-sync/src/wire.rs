//! The sync protocol's JSON messages (wire version 1) and their bounds.
//!
//! Times are Unix seconds. A `ClearRange` covers `start <= visited_at < end`,
//! as the store's own range removal does.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::library::{Library, OpResult, QueuedOp, MAX_OPS_PER_MESSAGE};
use crate::presence::{DeviceView, Presence};

/// The only wire version this build speaks.
pub const WIRE_VERSION: u32 = 1;
/// Largest request or response body either side accepts.
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// Visits one message carries at most; the client repeats while more remain.
pub const MAX_VISITS_PER_MESSAGE: usize = 5_000;
/// Tombstones one message carries at most.
pub const MAX_TOMBSTONES_PER_MESSAGE: usize = 1_000;
/// Longest address the store keeps in history.
pub const MAX_URL_BYTES: usize = 8 * 1024;
/// Longest page title the store keeps.
pub const MAX_TITLE_BYTES: usize = ro_core::item::MAX_PAGE_TITLE_CHARS * 4;
/// Serialized visit bytes one message fills before it stops, so a full
/// message with its tombstones stays under [`MAX_BODY_BYTES`].
pub(crate) const VISIT_BYTES_BUDGET: usize = 6 * 1024 * 1024;
/// Serialized tombstone bytes one message fills before it stops.
pub(crate) const TOMBSTONE_BYTES_BUDGET: usize = 1024 * 1024;
/// Spaces and tabs one session view may hold.
pub const MAX_SESSION_SPACES: usize = ro_core::session::MAX_SESSION_SPACES;
pub const MAX_SESSION_TABS: usize = ro_core::session::MAX_SESSION_ITEMS;
/// Longest id the protocol accepts (device and Mac ids are 22 characters).
pub const MAX_ID_CHARS: usize = 64;
/// Site icons one state exchange asks for, or carries, at most.
pub const MAX_ICONS_PER_MESSAGE: usize = 64;
/// Longest origin a site icon is named by.
pub const MAX_ICON_ORIGIN_BYTES: usize = 256;

/// Whether `origin` is a web origin as a URL parser serializes it, the key
/// site icons are held by on every device.
pub fn valid_icon_origin(origin: &str) -> bool {
    origin.len() <= MAX_ICON_ORIGIN_BYTES
        && url::Url::parse(origin).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.origin().ascii_serialization() == origin
        })
}

/// One site's icon: the fixed 32x32 RGBA raster (`ro_core::icon`),
/// base64, by origin. Pixels only: no device decodes a page's image file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteIcon {
    pub origin: String,
    pub rgba: String,
}

impl SiteIcon {
    pub fn is_valid(&self) -> bool {
        valid_icon_origin(&self.origin) && ro_core::icon::decode_rgba32(&self.rgba).is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireVisit {
    pub url: String,
    pub title: String,
    pub visited_at: i64,
    /// The sign-in set the visit was made with, by its id; absent for Main.
    /// An older peer ignores it, and an older peer's visits are Main. The
    /// receiver keeps the set even when it does not know it, so the visit
    /// never reaches its extensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_set: Option<String>,
}

impl WireVisit {
    fn is_valid(&self) -> bool {
        !self.url.is_empty()
            && self.url.len() <= MAX_URL_BYTES
            && self.title.len() <= MAX_TITLE_BYTES
            && self.visited_at > 0
            && self
                .login_set
                .as_deref()
                .is_none_or(|set| login_set_id(set).is_some())
    }

    /// The visit's sign-in set; None for Main. Only a valid visit is read.
    pub(crate) fn set(&self) -> Option<ro_core::ids::LoginSetId> {
        self.login_set.as_deref().and_then(login_set_id)
    }

    /// Bytes this visit adds to a message, an upper bound for budgets.
    pub(crate) fn wire_bytes(&self) -> usize {
        // Escaping can at most double plain text; 64 covers keys and digits.
        2 * (self.url.len() + self.title.len())
            + 64
            + self.login_set.as_ref().map_or(0, |set| set.len() + 16)
    }
}

/// A sign-in set's id as the wire carries it: a ULID in its own spelling,
/// within the protocol's id bound. Any other text names no set and makes the
/// message invalid, so a visit is never taken in as Main by mistake.
fn login_set_id(text: &str) -> Option<ro_core::ids::LoginSetId> {
    if !valid_id(text) {
        return None;
    }
    ro_core::ids::LoginSetId::parse(text).filter(|id| id.to_string() == text)
}

/// A deletion one side made that the other must repeat.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tombstone {
    /// Every visit to `url` at or before `at` is gone.
    ForgetUrl { url: String, at: i64 },
    /// Every visit with `start <= visited_at < end` is gone.
    ClearRange { start: i64, end: i64 },
}

impl Tombstone {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::ForgetUrl { url, at } => !url.is_empty() && url.len() <= MAX_URL_BYTES && *at > 0,
            Self::ClearRange { start, end } => *start >= 0 && start <= end,
        }
    }

    /// The tombstone with no time past `latest`, or None when nothing of it
    /// is left. A deletion dated in the future would drop new visits.
    pub fn clamped(self, latest: i64) -> Option<Self> {
        let clamped = match self {
            Self::ForgetUrl { url, at } => Self::ForgetUrl {
                url,
                at: at.min(latest),
            },
            Self::ClearRange { start, end } => Self::ClearRange {
                start,
                end: end.min(latest),
            },
        };
        clamped.is_valid().then_some(clamped)
    }

    pub fn covers(&self, visit: &WireVisit) -> bool {
        match self {
            Self::ForgetUrl { url, at } => visit.url == *url && visit.visited_at <= *at,
            Self::ClearRange { start, end } => {
                *start <= visit.visited_at && visit.visited_at < *end
            }
        }
    }

    pub(crate) fn wire_bytes(&self) -> usize {
        match self {
            Self::ForgetUrl { url, .. } => 2 * url.len() + 64,
            Self::ClearRange { .. } => 64,
        }
    }
}

/// Every tombstone one side knows, for dropping incoming visits they cover.
#[derive(Default, Debug)]
pub struct Coverage {
    forgets: HashMap<String, i64>,
    ranges: Vec<(i64, i64)>,
}

impl Coverage {
    pub fn add(&mut self, tombstone: &Tombstone) {
        match tombstone {
            Tombstone::ForgetUrl { url, at } => {
                let latest = self.forgets.entry(url.clone()).or_insert(*at);
                *latest = (*latest).max(*at);
            }
            Tombstone::ClearRange { start, end } => self.ranges.push((*start, *end)),
        }
    }

    pub fn covers(&self, visit: &WireVisit) -> bool {
        self.forgets
            .get(&visit.url)
            .is_some_and(|at| visit.visited_at <= *at)
            || self
                .ranges
                .iter()
                .any(|(start, end)| *start <= visit.visited_at && visit.visited_at < *end)
    }
}

/// `GET /v1/hello`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub wire: u32,
    pub mac_id: String,
    /// The Mac profile phones sync with, when it has one.
    pub profile: Option<String>,
    /// What this Mac serves beyond history, such as [`FEATURE_STATE`].
    /// Absent from older Macs; older phones ignore it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// What the Mac is called: the name its person chose, or else its
    /// system name. Absent from older Macs; older phones ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What it is, as [`DeviceKind::as_str`](crate::identity::DeviceKind)
    /// says ("mac"). Absent from older Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The part it plays, as [`DeviceRole::as_str`](crate::identity::DeviceRole)
    /// says ("main"). Absent from older Macs, which are all the main one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// The feature a Mac that answers [`STATE_PATH`] names in its [`Hello`].
pub const FEATURE_STATE: &str = "state";
/// `POST` here: the library and presence exchange ([`StateRequest`]).
pub const STATE_PATH: &str = "/v1/state";
/// Features one hello names at most.
const MAX_FEATURES: usize = 16;

/// The feature a computer that answers [`HOUSEHOLD_PATH`] names in its
/// [`Hello`]. A computer without it runs an older ro and cannot be joined.
pub const FEATURE_HOUSEHOLD: &str = "household";
/// The feature a computer names beside [`FEATURE_HOUSEHOLD`] when every
/// household record it keeps and sends is signed by its writer
/// ([`hushall::Record::sig`]). A computer without it keeps unsigned
/// records, which this build does not take: it is too old to join, and a
/// phone does not exchange with it.
pub const FEATURE_HOUSEHOLD_SIGNED: &str = "household-signed";
/// The feature a computer names beside [`FEATURE_HOUSEHOLD_SIGNED`] when a
/// device's household id is its record key and only the household's first
/// computer admits and removes devices. A computer without it runs a build
/// from before: it cannot be joined, and a phone does not exchange with it.
pub const FEATURE_HOUSEHOLD_FIRST: &str = "household-first";
/// The feature a computer names beside [`FEATURE_HOUSEHOLD_FIRST`] when its
/// group has a recovery code: who is first proves itself
/// ([`hushall::Root`]) and can move. A computer without it runs a build from
/// before: it cannot be joined, and a phone does not exchange with it.
pub const FEATURE_HOUSEHOLD_OWNER: &str = "household-owner";
/// Every feature a computer must name to be joined, or for a phone to take
/// part in its group.
pub const HOUSEHOLD_FEATURES: [&str; 4] = [
    FEATURE_HOUSEHOLD,
    FEATURE_HOUSEHOLD_SIGNED,
    FEATURE_HOUSEHOLD_FIRST,
    FEATURE_HOUSEHOLD_OWNER,
];
/// The feature a computer names while it takes agent work of the group's other
/// devices ([`RUN_PATH`]). It is not needed to join a computer.
pub const FEATURE_HOUSEHOLD_RUN: &str = "household-run";
/// `POST` here: an ask about agent work on this computer ([`RunRequest`]). A
/// computer that takes none answers 404, as one from before does.
pub const RUN_PATH: &str = "/v1/run";
/// Bytes of a [`RunRequest`] at most: a text of
/// [`hushall::remote::MAX_BODY_BYTES`] as base64, and its signed ask.
pub const MAX_RUN_BODY_BYTES: usize = 24 * 1024;
/// Bytes of a [`RunResponse`] at most: a result of
/// [`hushall::remote::MAX_RESULT_BYTES`] as base64, and the signed word about it.
pub const MAX_RUN_ANSWER_BYTES: usize = 360 * 1024;
/// What a household request says it is made as
/// ([`HouseholdRequest::format`]): 2 since groups have a recovery code.
pub const HOUSEHOLD_FORMAT: u32 = 2;
/// `POST` here, with no link: a device of the group asks who is first
/// ([`RelinkAsk`]). A computer from before answers 401.
pub const RELINK_PATH: &str = "/v1/household/first";
/// Bytes of a [`RelinkAsk`] at most.
pub const MAX_RELINK_BYTES: usize = 4 * 1024;
/// Records in a [`RelinkAnswer`] at most: the name and the place of every
/// computer that can have been first.
pub const MAX_RELINK_RECORDS: usize = 2 * (hushall::MAX_MOVES + 1);
/// `POST` here: a household exchange ([`HouseholdRequest`]), sent by a
/// computer that joined this one.
pub const HOUSEHOLD_PATH: &str = hushall::EXCHANGE_PATH;
/// Household records one exchange carries at most: one page
/// ([`hushall::MAX_PAGE_RECORDS`]).
pub const MAX_HOUSEHOLD_RECORDS: usize = hushall::MAX_PAGE_RECORDS;
/// The `error` of a refusal (HTTP 426) to a household exchange from a
/// build from before a device's household id was its key: it sends no key
/// ([`HouseholdRequest::key`]), or a member id that is not that key.
pub const UPDATE_REFUSAL: &str = "update";
/// Characters one sealed secret in an introduction takes at most, as
/// base64: far above a sealed 32-byte secret.
pub const MAX_SEALED_CHARS: usize = 256;
/// The `error` of a signed refusal (HTTP 401) to a request that was signed
/// right but stamped outside the clock window: it carries this computer's
/// time ([`ClockRefusal`]), so the sender can stamp by it and send again.
/// A device from before reads it as any 401.
pub const CLOCK_REFUSAL: &str = "clock";
/// Bodies a request stamped outside the clock window may carry and still
/// get a clock answer; a longer one is refused unread.
pub const MAX_CLOCK_ANSWERED_BYTES: usize = 64 * 1024;

/// The error word of a [`GoneAnswer`].
pub const GONE_REFUSAL: &str = "removed";

/// Whether `text` can be a signature as it travels: base64 of 64 bytes.
fn valid_proof(text: &str) -> bool {
    text.len() == 86
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `POST /v1/household` body: one side of a household exchange. Its
/// `seen` and `records` are hushåll's exchange message, so the body reads
/// as one as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdRequest {
    pub wire: u32,
    /// The device id the sender was linked under.
    pub device_id: String,
    /// The sender's own lasting id: its member id in the household, which is
    /// [`HouseholdRequest::key`] written as text.
    pub member: String,
    pub seen: serde_json::Value,
    pub records: Vec<serde_json::Value>,
    /// The ids of the introductions the sender already holds from the
    /// computer it calls, so that one sends only the others. Absent from
    /// builds before introductions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub introduced: Vec<String>,
    /// The public half of the key the sender signs its household records
    /// with, which is its id. The first call over a link binds the link to
    /// it for good; the first computer admits it then. Absent from builds
    /// before signed records, which are refused with [`UPDATE_REFUSAL`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// A fresh random value, which the answering computer signs with its own
    /// record key ([`HouseholdResponse::proof`]). Absent from builds before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    /// [`HOUSEHOLD_FORMAT`]. Absent from builds before, whose records name
    /// a household another way: they are refused with [`UPDATE_REFUSAL`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<u32>,
    /// Who the sender knows as the first computer; it proves itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charter: Option<hushall::Root>,
    /// The sender's signed word that it is there, now
    /// ([`hushall::Key::Near`]): what lets work the answering computer does for
    /// others go on. Used once and never kept. A build from before reads past
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<serde_json::Value>,
}

impl HouseholdRequest {
    /// A request of a few bytes from `member`, over the link `device_id`,
    /// that carries no record.
    pub(crate) fn bare(device_id: &str, member: &hushall::DeviceId) -> Self {
        Self {
            wire: WIRE_VERSION,
            device_id: device_id.to_owned(),
            member: member.to_string(),
            seen: serde_json::json!({}),
            records: Vec::new(),
            introduced: Vec::new(),
            key: member.key().map(|key| key.to_string()),
            nonce: None,
            format: Some(HOUSEHOLD_FORMAT),
            charter: None,
            near: None,
        }
    }
}

/// `POST /v1/run` body: one signed ask ([`hushall::run::Ask`]) and the text it
/// binds by its hash.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRequest {
    pub wire: u32,
    /// The signed record of the ask.
    pub ask: serde_json::Value,
    /// The text of the work, as base64 of its UTF-8, beside a start only. No
    /// error and no debug output shows it.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "wiped")]
    pub text: Option<Zeroizing<String>>,
}

/// A text of a run in a message: its memory is wiped when it goes.
mod wiped {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use zeroize::Zeroizing;

    #[allow(clippy::ref_option)] // serde hands over the field.
    pub(super) fn serialize<S: Serializer>(
        text: &Option<Zeroizing<String>>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        text.as_deref().map(String::as_str).serialize(to)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<Zeroizing<String>>, D::Error> {
        Ok(Option::<String>::deserialize(from)?.map(Zeroizing::new))
    }
}

/// Without the ask, whose token starts the work, and without the text.
impl std::fmt::Debug for RunRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunRequest")
            .field("wire", &self.wire)
            .field("has_text", &self.text.is_some())
            .finish_non_exhaustive()
    }
}

impl RunRequest {
    /// The request that carries `ask`, and `text` when there is any.
    pub fn new(ask: &hushall::Record, text: Option<&str>) -> Result<Self, WireError> {
        Ok(Self {
            wire: WIRE_VERSION,
            ask: serde_json::to_value(ask).map_err(|_| WireError::Invalid)?,
            text: text.map(|text| Zeroizing::new(crate::auth::b64(text.as_bytes()))),
        })
    }

    /// The text it carries; empty when it carries none.
    pub fn read_text(&self) -> Result<Zeroizing<String>, WireError> {
        let Some(text) = &self.text else {
            return Ok(Zeroizing::default());
        };
        let bytes = Zeroizing::new(crate::auth::unb64(text).ok_or(WireError::Invalid)?);
        std::str::from_utf8(&bytes)
            .map(|text| Zeroizing::new(text.to_owned()))
            .map_err(|_| WireError::Invalid)
    }

    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if !self.ask.is_object() {
            return Err(WireError::Invalid);
        }
        self.read_text().map(|_| ())
    }
}

/// `POST /v1/run` reply: the signed record of the answering computer's word, a
/// [`hushall::run::Ready`] or a [`hushall::run::Ran`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunResponse {
    pub wire: u32,
    pub ran: serde_json::Value,
    /// The text of the result `ran` signs the hash of, as base64 of its UTF-8,
    /// beside the answer to a read that asks for it only. No error and no debug
    /// output shows it.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "wiped")]
    pub result: Option<Zeroizing<String>>,
}

/// Without the result.
impl std::fmt::Debug for RunResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunResponse")
            .field("wire", &self.wire)
            .field("ran", &self.ran)
            .field("has_result", &self.result.is_some())
            .finish()
    }
}

impl RunResponse {
    /// The answer that carries `ran`, and `result` when it was asked for.
    pub fn new(ran: &hushall::Record, result: Option<&[u8]>) -> Result<Self, WireError> {
        Ok(Self {
            wire: WIRE_VERSION,
            ran: serde_json::to_value(ran).map_err(|_| WireError::Invalid)?,
            result: result.map(|text| Zeroizing::new(crate::auth::b64(text))),
        })
    }

    /// The bytes of the result it carries. Whoever takes them checks them against
    /// the signed hash ([`hushall::remote::result_word`]).
    pub fn read_result(&self) -> Result<Option<Zeroizing<Vec<u8>>>, WireError> {
        self.result
            .as_ref()
            .map(|text| crate::auth::unb64(text).ok_or(WireError::Invalid))
            .transpose()
            .map(|bytes| bytes.map(Zeroizing::new))
    }

    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if !self.ran.is_object() {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// A device's question to a computer of its group it has no link with: who
/// is first, or, with `link`, a new link with the first computer
/// (`crate::household::relink`). It proves itself by the asker's record key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelinkAsk {
    pub wire: u32,
    /// The asker's member id, which is its record key.
    pub member: String,
    /// The address it is put to: a computer answers only for its own.
    pub address: String,
    /// The link it asks for; none in a question who is first, which any
    /// computer of the group answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkAsk>,
    /// When it asks, in Unix seconds.
    pub at: i64,
    pub nonce: String,
    /// The asker's signature over all of it and the household's id.
    pub proof: String,
}

/// The link a [`RelinkAsk`] asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkAsk {
    /// The member id of the first computer, which alone gives one.
    pub to: String,
    /// The asker's half of the new link secret, base64.
    pub half: String,
}

/// The answer to a [`RelinkAsk`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelinkAnswer {
    pub wire: u32,
    /// The answering computer's time, in Unix seconds.
    pub now: i64,
    /// Who the answering computer knows as the first one; it proves itself.
    pub charter: hushall::Root,
    /// To who is first: what the computers `charter` names say of their names
    /// and places, each signed by that computer. To a link: the first
    /// computer's own records about itself and the asker.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<serde_json::Value>,
    /// The new link, from the first computer to a device its person kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<RelinkLink>,
    /// The answering computer's signature, over the asker's nonce, its own
    /// time and the link. Only the answer to a question for a link has one:
    /// any other proves itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

/// A new link in a [`RelinkAnswer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelinkLink {
    /// The answering computer's half of the new link secret, base64.
    pub half: String,
    /// The device id the asker is linked under from now on.
    pub device_id: String,
    pub mac_id: String,
}

/// Characters of an address in a [`RelinkAsk`] at most: a DNS name.
const MAX_ADDRESS_CHARS: usize = 253;

/// Whether `text` can be 32 bytes as they travel: base64.
fn valid_half(text: &str) -> bool {
    text.len() == 43 && valid_id(text)
}

impl RelinkAsk {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if hushall::DeviceId::new(self.member.as_str()).is_err()
            || self.address.is_empty()
            || self.address.len() > MAX_ADDRESS_CHARS
            || self.link.as_ref().is_some_and(|link| {
                hushall::DeviceId::new(link.to.as_str()).is_err() || !valid_half(&link.half)
            })
            || !valid_id(&self.nonce)
            || !valid_proof(&self.proof)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl RelinkAnswer {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if self.records.len() > MAX_RELINK_RECORDS
            || self
                .proof
                .as_deref()
                .is_some_and(|proof| !valid_proof(proof))
            || self.link.as_ref().is_some_and(|link| {
                !valid_half(&link.half) || !valid_id(&link.device_id) || !valid_id(&link.mac_id)
            })
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// The body of the 410 a computer gives a device that no longer belongs:
/// removed, or gone after its own leave. The link's secret may be gone too,
/// so this answer proves itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoneAnswer {
    /// Always [`GONE_REFUSAL`].
    pub error: String,
    /// The answering computer's member id.
    pub member: String,
    /// Its signature, by the key that id is, that the asker no longer
    /// belongs, over the nonce the asker sent.
    pub proof: String,
}

/// `POST /v1/household` reply: the other side of the exchange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdResponse {
    pub wire: u32,
    /// The answering computer's member id in the household.
    pub member: String,
    pub seen: serde_json::Value,
    pub records: Vec<serde_json::Value>,
    /// The introductions waiting for the caller: for each device the
    /// answering computer introduces it to, their shared secret, sealed for
    /// the caller. Absent from builds before introductions; such a caller
    /// reads past it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub introductions: Vec<hushall::introduce::Introduction>,
    /// Who is the household's first computer, which alone admits and removes
    /// devices, with every move that made it so: it proves itself. The
    /// caller learns its household here, over the link its person allowed.
    /// Absent from builds before a group had a recovery code, and while the
    /// answering computer has not learned it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charter: Option<hushall::Root>,
    /// The signature, by the key [`HouseholdResponse::member`] is, over the
    /// caller's nonce, the caller and the link: proof that this answer comes
    /// from the member it names. Without it the name is not believed.
    /// Absent from builds before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

impl HouseholdRequest {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if !valid_id(&self.device_id)
            || hushall::DeviceId::new(self.member.as_str()).is_err()
            || !self.seen.is_object()
            || self.records.len() > MAX_HOUSEHOLD_RECORDS
            || self.introduced.len() > hushall::introduce::MAX_INTRODUCTIONS
            || !self.introduced.iter().all(|id| valid_id(id))
            || self
                .key
                .as_deref()
                .is_some_and(|key| hushall::PublicKey::parse(key).is_none())
            || !self.nonce.as_deref().is_none_or(valid_id)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl HouseholdResponse {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if hushall::DeviceId::new(self.member.as_str()).is_err()
            || !self.seen.is_object()
            || self.records.len() > MAX_HOUSEHOLD_RECORDS
            || self.introductions.len() > hushall::introduce::MAX_INTRODUCTIONS
            || self
                .introductions
                .iter()
                .any(|introduction| introduction.sealed.len() > MAX_SEALED_CHARS)
            || !self.proof.as_deref().is_none_or(valid_proof)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// The signed body of a [`CLOCK_REFUSAL`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockRefusal {
    /// Always [`CLOCK_REFUSAL`].
    pub error: String,
    /// The answering computer's time, in Unix seconds.
    pub now: i64,
}

/// `POST /v1/state` body: this device's queued library edits, in order,
/// and its open tabs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateRequest {
    pub wire: u32,
    pub device_id: String,
    /// The library version this device holds; an unchanged library is then
    /// not sent again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub have: Option<String>,
    #[serde(default)]
    pub ops: Vec<QueuedOp>,
    /// This device's open tabs; None keeps what the Mac has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<Presence>,
    /// What this device is, as UIKit names it ("iPhone", "iPad").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The name this device's person chose for it; None when they chose
    /// none, and the Mac keeps the name it was linked under. An older Mac
    /// ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Origins of pages this device lists (Essentials, kept tabs, other
    /// devices' tabs) whose icon it lacks, best first. An older Mac ignores
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons_wanted: Vec<String>,
}

/// `POST /v1/state` reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateResponse {
    pub wire: u32,
    /// The version of the Mac's library now.
    pub version: String,
    /// The library, left out when the request already had this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<Library>,
    /// One answer for each edit the request carried, in order.
    pub results: Vec<OpResult>,
    /// Every other linked device, the Mac first, with its open tabs.
    pub devices: Vec<DeviceView>,
    /// The icons the Mac holds of those the request wanted. An older phone
    /// ignores them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<SiteIcon>,
    /// Which computer runs each room's agent work, in names, for rooms one
    /// is named for; empty while there is one computer. An older phone
    /// ignores it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs_on: Vec<RoomRunsOn>,
}

/// Which computer runs one room's agent work, as a phone shows it: names
/// only, read from the household on the Mac.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomRunsOn {
    /// The room's id.
    pub space: String,
    /// The computer's name.
    pub on: String,
    /// Its kind word ("mac", "windows", "linux"), when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Where the work goes when that computer is off: "usual" (the usual
    /// order), "none" (it waits) or "order" (the computers in `order`). A
    /// word this build does not know is shown as nothing.
    pub fallback: String,
    /// The computers to try, in order, by name, for "order".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// The name of the room's key set; None: each computer's own keys,
    /// unless `keys_state` says otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// The computers that hold that set's keys, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys_on: Vec<String>,
    /// More about the room's keys: "ended" (its key set ended, so its work
    /// waits for another choice), "unnamed" (it uses a key set whose name
    /// does not read) or "holder-unnamed" (only a computer whose name does not
    /// read holds the keys). Absent otherwise, and from builds before it; a word
    /// this build does not know is shown as nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys_state: Option<String>,
    /// Those of these names the answering computer did not give: what a
    /// computer calls itself, or what another computer called its key set.
    /// Absent from builds before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claimed: Vec<String>,
}

impl RoomRunsOn {
    pub fn is_valid(&self) -> bool {
        valid_id(&self.space)
            && crate::identity::readable_name(&self.on)
            && self.kind.as_deref().is_none_or(crate::identity::valid_word)
            && crate::identity::valid_word(&self.fallback)
            && self.order.len() <= crate::sidecar::MAX_DEVICES
            && self
                .order
                .iter()
                .all(|name| crate::identity::readable_name(name))
            && self
                .keys
                .as_deref()
                .is_none_or(crate::identity::readable_name)
            && self
                .keys_state
                .as_deref()
                .is_none_or(crate::identity::valid_word)
            && self.keys_on.len() <= crate::sidecar::MAX_DEVICES
            && self
                .keys_on
                .iter()
                .all(|name| crate::identity::readable_name(name))
            && self.claimed.len() <= 2 * crate::sidecar::MAX_DEVICES + 2
            && self
                .claimed
                .iter()
                .all(|name| crate::identity::readable_name(name))
    }
}

impl StateRequest {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        let mut op_ids = std::collections::HashSet::new();
        if !valid_id(&self.device_id)
            || !self.have.as_deref().is_none_or(valid_id)
            || self.ops.len() > MAX_OPS_PER_MESSAGE
            || !self
                .ops
                .iter()
                .all(|op| op.is_valid() && op_ids.insert(op.id.as_str()))
            || !self.presence.as_ref().is_none_or(Presence::is_valid)
            || !self.kind.as_deref().is_none_or(crate::presence::valid_kind)
            || !self
                .name
                .as_deref()
                .is_none_or(crate::identity::readable_name)
            || self.icons_wanted.len() > MAX_ICONS_PER_MESSAGE
            || !self
                .icons_wanted
                .iter()
                .all(|origin| valid_icon_origin(origin))
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl StateResponse {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if !valid_id(&self.version)
            || !self.library.as_ref().is_none_or(Library::is_valid)
            || self.results.len() > MAX_OPS_PER_MESSAGE
            || !self.results.iter().all(|result| valid_id(&result.id))
            || self.devices.len() > crate::sidecar::MAX_DEVICES + 1
            || !self.devices.iter().all(DeviceView::is_valid)
            || self.icons.len() > MAX_ICONS_PER_MESSAGE
            || !self.icons.iter().all(SiteIcon::is_valid)
            || self.runs_on.len() > crate::library::MAX_LIBRARY_SPACES
            || !self.runs_on.iter().all(RoomRunsOn::is_valid)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// `POST /v1/sync` body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRequest {
    pub wire: u32,
    pub device_id: String,
    /// The Mac profile `mac_cursor` belongs to; another profile restarts at 0.
    pub mac_profile: Option<String>,
    /// The highest Mac `history.id` this device has already taken in.
    pub mac_cursor: i64,
    /// The highest Mac tombstone sequence this device has already taken in.
    pub tombstone_cursor: i64,
    pub visits: Vec<WireVisit>,
    pub tombstones: Vec<Tombstone>,
}

/// `POST /v1/sync` reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResponse {
    pub wire: u32,
    pub profile: String,
    pub visits: Vec<WireVisit>,
    pub tombstones: Vec<Tombstone>,
    pub mac_cursor: i64,
    pub tombstone_cursor: i64,
    /// More visits or tombstones wait past these cursors.
    pub more: bool,
}

/// One tab of the Mac's saved session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacTab {
    pub url: String,
    pub title: String,
}

/// One space of the Mac's saved session, its tabs in sidebar order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacSpace {
    pub id: String,
    pub name: String,
    pub favorites: Vec<MacTab>,
    pub pinned: Vec<MacTab>,
    pub today: Vec<MacTab>,
}

/// `GET /v1/session`: a read-only view of the Mac's saved session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacSession {
    pub wire: u32,
    pub spaces: Vec<MacSpace>,
}

/// Longest device model a phone names when it asks to link.
pub const MAX_MODEL_CHARS: usize = 32;

/// `POST` here, empty, signed by a device that asked to link and was not
/// approved yet: the person cancelled on the device, so the Mac drops the
/// request. Signed with the key the request made, or, before the device
/// asked, with the secret its code carried.
pub const WITHDRAW_PATH: &str = "/v1/link/withdraw";

/// `POST /v1/link`: a phone that scanned a code asks to link, with its
/// random share of the key it will sign with once the owner approves it.
/// Signed with the secret the code carried.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRequest {
    pub wire: u32,
    pub device_id: String,
    /// [`SHARE_BYTES`](crate::auth::SHARE_BYTES) random bytes, base64.
    pub share: String,
    /// What the phone is, as UIKit names it ("iPhone", "iPad"), so the Mac
    /// can say which device asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl LinkRequest {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        let model_ok = self.model.as_deref().is_none_or(|model| {
            !model.is_empty()
                && model.chars().count() <= MAX_MODEL_CHARS
                && !model.chars().any(char::is_control)
        });
        if !valid_id(&self.device_id) || !crate::auth::valid_share(&self.share) || !model_ok {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// The signed body of the Mac's answer (HTTP 403) to a device the owner has
/// not approved yet. No history goes either way until then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotApproved {
    /// Always `"not_approved"`.
    pub error: String,
    /// The Mac's random value, in the answer to `POST /v1/link`: with the
    /// phone's share it makes the code and the device key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// When the request stops waiting, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

impl NotApproved {
    pub const ERROR: &'static str = "not_approved";

    pub fn new(value: Option<String>, expires_at: Option<i64>) -> Self {
        Self {
            error: Self::ERROR.to_owned(),
            value,
            expires_at,
        }
    }

    pub fn validate(&self) -> Result<(), WireError> {
        if self.error != Self::ERROR || !self.value.as_deref().is_none_or(crate::auth::valid_share)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("message is too large")]
    TooLarge,
    #[error("message is not valid JSON for this endpoint")]
    Malformed,
    #[error("unsupported wire version")]
    Version,
    #[error("message breaks a protocol bound")]
    Invalid,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_visits(visits: &[WireVisit]) -> bool {
    visits.len() <= MAX_VISITS_PER_MESSAGE && visits.iter().all(WireVisit::is_valid)
}

fn valid_tombstones(tombstones: &[Tombstone]) -> bool {
    tombstones.len() <= MAX_TOMBSTONES_PER_MESSAGE && tombstones.iter().all(Tombstone::is_valid)
}

impl SyncRequest {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        let profile_ok = self.mac_profile.as_deref().is_none_or(valid_id);
        if !valid_id(&self.device_id)
            || !profile_ok
            || self.mac_cursor < 0
            || self.tombstone_cursor < 0
            || !valid_visits(&self.visits)
            || !valid_tombstones(&self.tombstones)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl SyncResponse {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        if !valid_id(&self.profile)
            || self.mac_cursor < 0
            || self.tombstone_cursor < 0
            || !valid_visits(&self.visits)
            || !valid_tombstones(&self.tombstones)
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl Hello {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        let features_ok = self.features.len() <= MAX_FEATURES
            && self.features.iter().all(|feature| valid_id(feature));
        let identity_ok = self
            .name
            .as_deref()
            .is_none_or(crate::identity::readable_name)
            && [&self.kind, &self.role]
                .into_iter()
                .all(|word| word.as_deref().is_none_or(crate::identity::valid_word));
        if !valid_id(&self.mac_id)
            || !self.profile.as_deref().is_none_or(valid_id)
            || !features_ok
            || !identity_ok
        {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

impl MacSession {
    pub fn validate(&self) -> Result<(), WireError> {
        if self.wire != WIRE_VERSION {
            return Err(WireError::Version);
        }
        let tabs: usize = self
            .spaces
            .iter()
            .map(|space| space.favorites.len() + space.pinned.len() + space.today.len())
            .sum();
        let fields_ok = self.spaces.iter().all(|space| {
            valid_id(&space.id)
                && space.name.len() <= MAX_TITLE_BYTES
                && [&space.favorites, &space.pinned, &space.today]
                    .into_iter()
                    .flatten()
                    .all(|tab| {
                        !tab.url.is_empty()
                            && tab.url.len() <= MAX_URL_BYTES
                            && tab.title.len() <= MAX_TITLE_BYTES
                    })
        });
        if self.spaces.len() > MAX_SESSION_SPACES || tabs > MAX_SESSION_TABS || !fields_ok {
            return Err(WireError::Invalid);
        }
        Ok(())
    }
}

/// Parses one bounded message body.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, WireError> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err(WireError::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|_| WireError::Malformed)
}

/// Serializes one message, refusing one past the body bound.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, WireError> {
    let bytes = serde_json::to_vec(message).map_err(|_| WireError::Malformed)?;
    if bytes.len() > MAX_BODY_BYTES {
        return Err(WireError::TooLarge);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(url: &str, visited_at: i64) -> WireVisit {
        WireVisit {
            url: url.into(),
            title: "T".into(),
            visited_at,
            login_set: None,
        }
    }

    const SET: &str = "01JG0000000000000000000041";

    #[test]
    fn a_visits_sign_in_set_travels_and_older_peers_still_read_each_other() {
        // A Main visit is written as an older build wrote it.
        let main = visit("https://a.example/", 10);
        let written = serde_json::to_value(&main).unwrap();
        assert!(written.get("login_set").is_none(), "{written}");
        // An older peer's visit, which carries no set, is Main here.
        let older: WireVisit =
            serde_json::from_str(r#"{"url":"https://a.example/","title":"T","visited_at":10}"#)
                .unwrap();
        assert_eq!((older.login_set.clone(), older.set()), (None, None));
        // A set's visit keeps its set across the wire.
        let banks = WireVisit {
            login_set: Some(SET.into()),
            ..visit("https://bank.example/", 11)
        };
        let read: WireVisit =
            serde_json::from_str(&serde_json::to_string(&banks).unwrap()).unwrap();
        assert_eq!(read, banks);
        assert_eq!(
            read.set(),
            Some(ro_core::ids::LoginSetId::parse(SET).unwrap())
        );
        // An older peer reads a newer message: it does not know the field
        // and ignores it, as it ignores every unknown one.
        #[derive(serde::Deserialize)]
        struct OlderVisit {
            url: String,
            visited_at: i64,
        }
        let older: OlderVisit = serde_json::from_str(&serde_json::to_string(&banks).unwrap())
            .expect("an older peer reads a set's visit");
        assert_eq!(
            (older.url.as_str(), older.visited_at),
            ("https://bank.example/", 11)
        );
        let request = SyncRequest {
            visits: vec![main, banks],
            ..request()
        };
        assert!(request.validate().is_ok());
    }

    #[test]
    fn a_visit_naming_no_well_formed_set_makes_the_message_invalid() {
        for bad in [
            "",
            "bank",
            "01jg0000000000000000000041",
            "01JG00000000000000000000411",
            "8ZZZZZZZZZZZZZZZZZZZZZZZZZ",
            "01JG000000000000000000004!",
        ] {
            let request = SyncRequest {
                visits: vec![WireVisit {
                    login_set: Some(bad.into()),
                    ..visit("https://bank.example/", 11)
                }],
                ..request()
            };
            assert_eq!(request.validate(), Err(WireError::Invalid), "{bad:?}");
        }
    }

    fn request() -> SyncRequest {
        SyncRequest {
            wire: WIRE_VERSION,
            device_id: "device_1".into(),
            mac_profile: None,
            mac_cursor: 0,
            tombstone_cursor: 0,
            visits: vec![visit("https://a.example/", 10)],
            tombstones: vec![],
        }
    }

    #[test]
    fn link_requests_and_refusals_keep_their_bounds() {
        let share = crate::auth::b64(&[1u8; crate::auth::SHARE_BYTES]);
        let ok = LinkRequest {
            wire: WIRE_VERSION,
            device_id: "device_1".into(),
            share: share.clone(),
            model: Some("iPad".into()),
        };
        assert!(ok.validate().is_ok());
        let bad = [
            (
                "wire",
                LinkRequest {
                    wire: 2,
                    ..ok.clone()
                },
            ),
            (
                "device",
                LinkRequest {
                    device_id: "a b".into(),
                    ..ok.clone()
                },
            ),
            (
                "short share",
                LinkRequest {
                    share: "AQEB".into(),
                    ..ok.clone()
                },
            ),
            (
                "empty model",
                LinkRequest {
                    model: Some(String::new()),
                    ..ok.clone()
                },
            ),
            (
                "long model",
                LinkRequest {
                    model: Some("x".repeat(MAX_MODEL_CHARS + 1)),
                    ..ok.clone()
                },
            ),
            (
                "control model",
                LinkRequest {
                    model: Some("i\nPad".into()),
                    ..ok.clone()
                },
            ),
        ];
        for (name, request) in bad {
            assert!(request.validate().is_err(), "{name}");
        }
        assert!(NotApproved::new(Some(share), Some(5)).validate().is_ok());
        assert!(NotApproved::new(None, None).validate().is_ok());
        assert!(NotApproved::new(Some("x".into()), None).validate().is_err());
        let wrong = NotApproved {
            error: "other".into(),
            value: None,
            expires_at: None,
        };
        assert!(wrong.validate().is_err());
    }

    #[test]
    fn tombstones_never_reach_past_the_latest_time() {
        let cases = [
            (
                "future forget",
                Tombstone::ForgetUrl {
                    url: "https://a.example/".into(),
                    at: 900,
                },
                Some(Tombstone::ForgetUrl {
                    url: "https://a.example/".into(),
                    at: 500,
                }),
            ),
            (
                "future range end",
                Tombstone::ClearRange { start: 0, end: 900 },
                Some(Tombstone::ClearRange { start: 0, end: 500 }),
            ),
            (
                "range wholly in the future",
                Tombstone::ClearRange {
                    start: 600,
                    end: 900,
                },
                None,
            ),
            (
                "past range",
                Tombstone::ClearRange { start: 0, end: 10 },
                Some(Tombstone::ClearRange { start: 0, end: 10 }),
            ),
        ];
        for (name, tombstone, expected) in cases {
            assert_eq!(tombstone.clamped(500), expected, "{name}");
        }
    }

    #[test]
    fn tombstone_coverage_is_bounded_by_its_time() {
        let forget = Tombstone::ForgetUrl {
            url: "https://a.example/".into(),
            at: 100,
        };
        let range = Tombstone::ClearRange {
            start: 200,
            end: 300,
        };
        let cases = [
            (
                "forgotten before",
                &forget,
                visit("https://a.example/", 99),
                true,
            ),
            (
                "forgotten at",
                &forget,
                visit("https://a.example/", 100),
                true,
            ),
            (
                "visited again after",
                &forget,
                visit("https://a.example/", 101),
                false,
            ),
            (
                "other address",
                &forget,
                visit("https://b.example/", 50),
                false,
            ),
            (
                "range start",
                &range,
                visit("https://a.example/", 200),
                true,
            ),
            (
                "range inside",
                &range,
                visit("https://a.example/", 299),
                true,
            ),
            (
                "range end is open",
                &range,
                visit("https://a.example/", 300),
                false,
            ),
            (
                "before range",
                &range,
                visit("https://a.example/", 199),
                false,
            ),
        ];
        for (name, tombstone, visit, expected) in cases {
            assert_eq!(tombstone.covers(&visit), expected, "{name}");
            let mut coverage = Coverage::default();
            coverage.add(tombstone);
            assert_eq!(coverage.covers(&visit), expected, "{name} (coverage)");
        }
    }

    /// A case name, the change that breaks a request, and the refusal.
    type BrokenRequest = (&'static str, fn(&mut SyncRequest), WireError);

    #[test]
    fn requests_out_of_bounds_are_refused() {
        let cases: [BrokenRequest; 8] = [
            ("wire version", |r| r.wire = 2, WireError::Version),
            ("empty device", |r| r.device_id.clear(), WireError::Invalid),
            (
                "device charset",
                |r| r.device_id = "a b".into(),
                WireError::Invalid,
            ),
            ("negative cursor", |r| r.mac_cursor = -1, WireError::Invalid),
            (
                "url too long",
                |r| r.visits[0].url = "x".repeat(MAX_URL_BYTES + 1),
                WireError::Invalid,
            ),
            (
                "zero time",
                |r| r.visits[0].visited_at = 0,
                WireError::Invalid,
            ),
            (
                "too many visits",
                |r| r.visits = vec![visit("https://a.example/", 1); MAX_VISITS_PER_MESSAGE + 1],
                WireError::Invalid,
            ),
            (
                "inverted range",
                |r| r.tombstones = vec![Tombstone::ClearRange { start: 5, end: 4 }],
                WireError::Invalid,
            ),
        ];
        assert_eq!(request().validate(), Ok(()));
        for (name, change, expected) in cases {
            let mut request = request();
            change(&mut request);
            assert_eq!(request.validate(), Err(expected), "{name}");
        }
    }

    #[test]
    fn decode_refuses_malformed_and_oversize_bodies() {
        assert_eq!(decode::<SyncRequest>(b"{"), Err(WireError::Malformed));
        assert_eq!(
            decode::<SyncRequest>(br#"{"wire":1}"#),
            Err(WireError::Malformed)
        );
        let huge = vec![b' '; MAX_BODY_BYTES + 1];
        assert_eq!(decode::<SyncRequest>(&huge), Err(WireError::TooLarge));
        let bytes = encode(&request()).unwrap();
        assert_eq!(decode::<SyncRequest>(&bytes), Ok(request()));
    }

    #[test]
    fn hellos_read_across_old_and_new_builds() {
        /// The greeting as a phone from before the library reads it.
        #[derive(Deserialize)]
        struct OldHello {
            wire: u32,
            mac_id: String,
            profile: Option<String>,
        }
        let new = Hello {
            wire: WIRE_VERSION,
            mac_id: "mac_1".into(),
            profile: None,
            features: vec![FEATURE_STATE.into()],
            name: None,
            kind: None,
            role: None,
        };
        let bytes = encode(&new).unwrap();
        let old: OldHello = decode(&bytes).unwrap();
        assert_eq!(
            (old.wire, old.mac_id.as_str(), old.profile),
            (1, "mac_1", None)
        );
        // An older Mac names no features.
        let from_old: Hello = decode(br#"{"wire":1,"mac_id":"mac_1","profile":null}"#).unwrap();
        assert!(from_old.features.is_empty());
        assert!(from_old.validate().is_ok());
        let bad = Hello {
            features: vec!["no spaces".into()],
            ..new
        };
        assert_eq!(bad.validate(), Err(WireError::Invalid));
    }

    /// The greeting exactly as a Mac of today (before names) writes it.
    const TODAYS_HELLO: &[u8] =
        br#"{"wire":1,"mac_id":"mac_1","profile":"01JG0000000000000000000041","features":["state"]}"#;

    /// [`Hello`] as a build from before names has it, field for field.
    #[derive(Debug, Deserialize)]
    struct TodaysHello {
        wire: u32,
        mac_id: String,
        profile: Option<String>,
        #[serde(default)]
        features: Vec<String>,
    }

    fn named_hello() -> Hello {
        Hello {
            wire: WIRE_VERSION,
            mac_id: "mac_1".into(),
            profile: None,
            features: vec![FEATURE_STATE.into()],
            name: Some("Studio".into()),
            kind: Some("mac".into()),
            role: Some("main".into()),
        }
    }

    #[test]
    fn a_hello_names_the_computer_and_older_builds_read_it_both_ways() {
        // A new phone reads a Mac of today: no name, kind or role.
        let from_today: Hello = decode(TODAYS_HELLO).unwrap();
        assert_eq!(
            (from_today.name, from_today.kind, from_today.role),
            (None, None, None)
        );
        assert_eq!(from_today.features, [FEATURE_STATE]);
        // A new Mac with no name of its own writes today's bytes.
        let unnamed = Hello {
            profile: Some("01JG0000000000000000000041".into()),
            name: None,
            kind: None,
            role: None,
            ..named_hello()
        };
        assert_eq!(encode(&unnamed).unwrap(), TODAYS_HELLO);
        // A phone of today reads a new Mac's hello and ignores the rest.
        let bytes = encode(&named_hello()).unwrap();
        assert_eq!(
            std::str::from_utf8(&bytes).unwrap(),
            r#"{"wire":1,"mac_id":"mac_1","profile":null,"features":["state"],"name":"Studio","kind":"mac","role":"main"}"#
        );
        let today: TodaysHello = decode(&bytes).unwrap();
        assert_eq!(
            (
                today.wire,
                today.mac_id.as_str(),
                today.profile,
                today.features
            ),
            (1, "mac_1", None, vec![FEATURE_STATE.to_owned()])
        );
        let read: Hello = decode(&bytes).unwrap();
        assert_eq!(read, named_hello());
        assert!(read.validate().is_ok());
    }

    #[test]
    fn a_hello_with_a_word_this_build_does_not_know_still_reads() {
        let later = Hello {
            kind: Some("android".into()),
            role: Some("relay".into()),
            name: Some("a".repeat(crate::identity::MAX_READ_NAME_CHARS)),
            ..named_hello()
        };
        assert_eq!(later.validate(), Ok(()));
        let bad: [(&str, Hello); 5] = [
            (
                "name with a line break",
                Hello {
                    name: Some("Stu\ndio".into()),
                    ..named_hello()
                },
            ),
            (
                "empty name",
                Hello {
                    name: Some(String::new()),
                    ..named_hello()
                },
            ),
            (
                "name too long for any build",
                Hello {
                    name: Some("a".repeat(crate::identity::MAX_READ_NAME_CHARS + 1)),
                    ..named_hello()
                },
            ),
            (
                "kind with a space",
                Hello {
                    kind: Some("a mac".into()),
                    ..named_hello()
                },
            ),
            (
                "role in capitals",
                Hello {
                    role: Some("MAIN".into()),
                    ..named_hello()
                },
            ),
        ];
        for (name, hello) in bad {
            assert_eq!(hello.validate(), Err(WireError::Invalid), "{name}");
        }
    }

    /// A state request exactly as a phone of today (before names) writes it.
    const TODAYS_STATE_REQUEST: &[u8] = br#"{"wire":1,"device_id":"device_1","have":"v1","ops":[],"presence":{"tabs":[{"url":"https://a.example/","title":"A","active":true}]},"kind":"iPhone","icons_wanted":["https://a.example"]}"#;

    /// [`StateRequest`] as a Mac from before names has it, field for field.
    #[derive(Debug, Deserialize)]
    struct TodaysStateRequest {
        wire: u32,
        device_id: String,
        #[serde(default)]
        have: Option<String>,
        #[serde(default)]
        ops: Vec<QueuedOp>,
        #[serde(default)]
        presence: Option<Presence>,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        icons_wanted: Vec<String>,
    }

    #[test]
    fn a_state_request_names_the_phone_and_older_builds_read_it_both_ways() {
        // A new Mac reads a phone of today: no name, the rest as before.
        let from_today: StateRequest = decode(TODAYS_STATE_REQUEST).unwrap();
        assert_eq!(from_today.name, None);
        assert_eq!(from_today.kind.as_deref(), Some("iPhone"));
        assert!(from_today.validate().is_ok());
        // A phone whose person chose no name writes today's bytes.
        assert_eq!(encode(&from_today).unwrap(), TODAYS_STATE_REQUEST);
        // A Mac of today reads a named phone's request and ignores the name.
        let named = StateRequest {
            name: Some("Kitchen iPad".into()),
            ..from_today.clone()
        };
        assert!(named.validate().is_ok());
        let bytes = encode(&named).unwrap();
        let today: TodaysStateRequest = decode(&bytes).unwrap();
        assert_eq!(
            (
                today.wire,
                today.device_id.as_str(),
                today.have.as_deref(),
                today.ops.len(),
                today.presence.map(|presence| presence.tabs.len()),
                today.kind.as_deref(),
                today.icons_wanted.len(),
            ),
            (1, "device_1", Some("v1"), 0, Some(1), Some("iPhone"), 1)
        );
        assert_eq!(decode::<StateRequest>(&bytes).unwrap(), named);
        for bad in ["", " Kitchen", "Kit\nchen"] {
            let request = StateRequest {
                name: Some(bad.into()),
                ..from_today.clone()
            };
            assert_eq!(request.validate(), Err(WireError::Invalid), "{bad:?}");
        }
    }

    #[test]
    fn tombstones_use_tagged_json() {
        let json = serde_json::to_string(&Tombstone::ForgetUrl {
            url: "https://a.example/".into(),
            at: 5,
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"kind":"forget_url","url":"https://a.example/","at":5}"#
        );
        let range: Tombstone =
            serde_json::from_str(r#"{"kind":"clear_range","start":1,"end":2}"#).unwrap();
        assert_eq!(range, Tombstone::ClearRange { start: 1, end: 2 });
    }

    /// A household exchange as it travels, fixed: a change to these bytes
    /// is a change to the wire.
    const HOUSEHOLD_REQUEST: &[u8] = br#"{"wire":1,"device_id":"device_1","member":"air","seen":{"air":{"wall_ms":5,"n":0,"by":"air"}},"records":[{"key":"device/air/name","value":"Air","at":{"wall_ms":5,"n":0,"by":"air"}}]}"#;
    const HOUSEHOLD_RESPONSE: &[u8] = br#"{"wire":1,"member":"studio","seen":{},"records":[]}"#;
    const CLOCK_ANSWER: &[u8] = br#"{"error":"clock","now":1800000000}"#;

    #[test]
    fn household_messages_keep_their_bytes_and_their_bounds() {
        let request: HouseholdRequest = decode(HOUSEHOLD_REQUEST).unwrap();
        request.validate().unwrap();
        let as_value = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
        assert_eq!(
            as_value(&encode(&request).unwrap()),
            as_value(HOUSEHOLD_REQUEST),
            "nothing is lost on the way through"
        );
        assert_eq!((request.member.as_str(), request.records.len()), ("air", 1));
        let response: HouseholdResponse = decode(HOUSEHOLD_RESPONSE).unwrap();
        response.validate().unwrap();
        assert_eq!(encode(&response).unwrap(), HOUSEHOLD_RESPONSE);
        let refusal: ClockRefusal = decode(CLOCK_ANSWER).unwrap();
        assert_eq!(
            (refusal.error.as_str(), refusal.now),
            (CLOCK_REFUSAL, 1_800_000_000)
        );
        assert_eq!(encode(&refusal).unwrap(), CLOCK_ANSWER);
        assert_eq!(HOUSEHOLD_PATH, "/v1/household");

        type Breaks = fn(&mut HouseholdRequest);
        let broken: [(&str, Breaks); 5] = [
            ("wire", |r| r.wire = 2),
            ("device id", |r| r.device_id = "a b".into()),
            ("member", |r| r.member = String::new()),
            ("seen", |r| r.seen = serde_json::json!([])),
            ("records", |r| {
                r.records = vec![serde_json::Value::Null; MAX_HOUSEHOLD_RECORDS + 1];
            }),
        ];
        for (name, breaks) in broken {
            let mut request = request.clone();
            breaks(&mut request);
            assert!(request.validate().is_err(), "{name}");
        }
        let mut response = response;
        response.member = "a/b".into();
        assert_eq!(response.validate(), Err(WireError::Invalid));
    }

    /// The words a computer names when a device's id is its key, and the
    /// word a build from before is refused with: part of the wire.
    #[test]
    fn the_household_first_words_are_fixed_and_a_key_must_be_a_key() {
        assert_eq!(FEATURE_HOUSEHOLD_FIRST, "household-first");
        assert_eq!(UPDATE_REFUSAL, "update");
        let mut request: HouseholdRequest = decode(HOUSEHOLD_REQUEST).unwrap();
        request.key = Some(hushall::testkit::public("my-air").to_string());
        request.validate().unwrap();
        request.key = Some("AAAA".into());
        assert_eq!(request.validate(), Err(WireError::Invalid));
        // No key reads: the household answers it as a build from before.
        request.key = None;
        request.validate().unwrap();
    }

    #[test]
    fn a_household_request_without_a_near_word_keeps_its_bytes() {
        const BARE: &[u8] =
            br#"{"wire":1,"device_id":"dev_1","member":"dev_1","seen":{},"records":[]}"#;
        let request: HouseholdRequest = decode(BARE).unwrap();
        assert_eq!(request.near, None);
        assert_eq!(encode(&request).unwrap(), BARE);
    }

    #[test]
    fn a_build_from_before_reads_past_a_near_word() {
        const NEAR: &[u8] = br#"{"wire":1,"device_id":"dev_1","member":"dev_1","seen":{},"records":[],"near":{"key":"near/air/studio"}}"#;
        let request: HouseholdRequest = decode(NEAR).unwrap();
        request.validate().unwrap();
        assert_eq!(encode(&request).unwrap(), NEAR);
        // The fields a build from before near words reads, and how it does.
        #[derive(Deserialize)]
        struct Before {
            wire: u32,
            member: String,
        }
        let before: Before = decode(NEAR).unwrap();
        assert_eq!((before.wire, before.member.as_str()), (1, "dev_1"));
        // The exchange itself, which reads the same body, reads past it too.
        let read: serde_json::Value = decode(NEAR).unwrap();
        assert!(read["seen"].is_object() && read["records"].is_array());
    }

    /// An ask as it is signed, about the longest one there is: the longest run
    /// id, room id and kind, and real key ids.
    fn long_ask() -> hushall::Record {
        use hushall::run::{Ask, Limits, RunId, Start, Times, MAX_RUN_CHARS, PROTOCOL};
        use hushall::testkit::{at, id, Kit};
        let start = Ask::Start(Start {
            v: PROTOCOL,
            attempt: u32::MAX,
            thing: hushall::Thing::new("room.agent", "r".repeat(64)).unwrap(),
            kind: "k".repeat(hushall::MAX_KIND_CHARS),
            body_sha256: "a".repeat(64),
            limits: Limits {
                micro_usd: u64::MAX,
                end_ms: u64::MAX,
            },
            token: "t".repeat(22),
            times: Times {
                fresh_ms: u64::MAX,
                run_end_ms: u64::MAX,
                longest_step_ms: u64::MAX,
            },
        });
        let key = hushall::Key::Ask {
            asker: id("my-air"),
            runner: id("my-mac"),
            run: RunId::new("r".repeat(MAX_RUN_CHARS)).unwrap(),
        };
        let value = serde_json::to_value(&start).unwrap();
        Kit::new("my-mac").signed(key, value, at(1_800_000_000_000, 0, "my-air"))
    }

    #[test]
    fn run_messages_keep_their_bytes_and_their_bounds() {
        const ASK: &[u8] = br#"{"wire":1,"ask":{"key":"ask/a/b/r"},"text":"aGk"}"#;
        const READ: &[u8] = br#"{"wire":1,"ask":{"key":"ask/a/b/r"}}"#;
        const RAN: &[u8] = br#"{"wire":1,"ran":{"key":"ran/b/a/r"}}"#;
        let ask: RunRequest = decode(ASK).unwrap();
        ask.validate().unwrap();
        assert_eq!(ask.read_text().unwrap().as_str(), "hi");
        assert_eq!(encode(&ask).unwrap(), ASK);
        let read: RunRequest = decode(READ).unwrap();
        read.validate().unwrap();
        assert_eq!(read.read_text().unwrap().as_str(), "");
        assert_eq!(encode(&read).unwrap(), READ);
        let ran: RunResponse = decode(RAN).unwrap();
        ran.validate().unwrap();
        assert_eq!(encode(&ran).unwrap(), RAN);
        assert_eq!(
            (RUN_PATH, FEATURE_HOUSEHOLD_RUN),
            ("/v1/run", "household-run")
        );
        const FOUND: &[u8] = br#"{"wire":1,"ran":{"key":"ran/b/a/r"},"result":"aGk"}"#;
        let found: RunResponse = decode(FOUND).unwrap();
        found.validate().unwrap();
        assert_eq!(found.read_result().unwrap().unwrap().as_slice(), b"hi");
        assert_eq!(encode(&found).unwrap(), FOUND);
        let shown = format!("{found:?}");
        assert!(shown.contains("has_result: true") && !shown.contains("aGk"));
        let no_base64 = RunResponse {
            result: Some("a b".to_owned().into()),
            ..found
        };
        assert_eq!(no_base64.read_result(), Err(WireError::Invalid));
        assert_eq!(ran.read_result(), Ok(None));

        type Breaks = fn(&mut RunRequest);
        let broken: [(&str, Breaks, WireError); 4] = [
            ("wire", |r| r.wire = 2, WireError::Version),
            (
                "ask",
                |r| r.ask = serde_json::json!("ask"),
                WireError::Invalid,
            ),
            (
                "no base64",
                |r| r.text = Some("a b".to_owned().into()),
                WireError::Invalid,
            ),
            (
                "no UTF-8",
                |r| r.text = Some(crate::auth::b64(&[0xff]).into()),
                WireError::Invalid,
            ),
        ];
        for (name, breaks, error) in broken {
            let mut request = ask.clone();
            breaks(&mut request);
            assert_eq!(request.validate(), Err(error), "{name}");
        }
        let bad = [
            RunResponse {
                wire: 2,
                ..ran.clone()
            },
            RunResponse {
                ran: serde_json::Value::Null,
                ..ran
            },
        ];
        for bad in bad {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_longest_text_fits_the_run_body() {
        // The byte JSON would write as six.
        let text = "\u{1}".repeat(hushall::remote::MAX_BODY_BYTES);
        let request = RunRequest::new(&long_ask(), Some(&text)).unwrap();
        let body = encode(&request).unwrap();
        assert!(body.len() <= MAX_RUN_BODY_BYTES, "{}", body.len());
        let read: RunRequest = decode(&body).unwrap();
        assert_eq!(read.read_text().unwrap().as_str(), text);
    }

    #[test]
    fn the_largest_result_fits_the_run_answer() {
        let text = vec![1; hushall::remote::MAX_RESULT_BYTES];
        // No word of a runner is longer than any message's value may be.
        let mut word = long_ask();
        word.value = serde_json::json!("w".repeat(hushall::MAX_VALUE_BYTES));
        let body = encode(&RunResponse::new(&word, Some(&text)).unwrap()).unwrap();
        assert!(body.len() <= MAX_RUN_ANSWER_BYTES, "{}", body.len());
    }

    #[test]
    fn the_run_feature_is_not_needed_to_join() {
        assert!(!HOUSEHOLD_FEATURES.contains(&FEATURE_HOUSEHOLD_RUN));
    }

    #[test]
    fn the_request_text_shows_in_no_debug_or_error() {
        let text = "the plan for my-mac";
        let sent = crate::auth::b64(text.as_bytes());
        let request = RunRequest::new(&long_ask(), Some(text)).unwrap();
        let token = "t".repeat(22);
        let shown = format!("{request:?}");
        let mut body = encode(&request).unwrap();
        body.truncate(body.len() - 1);
        let malformed = decode::<RunRequest>(&body).unwrap_err();
        let mut broken = request;
        broken.text = Some(format!("{sent} ").into());
        let invalid = broken.validate().unwrap_err();
        for said in [
            shown,
            format!("{malformed} {malformed:?}"),
            format!("{invalid} {invalid:?}"),
        ] {
            for secret in [text, &sent, &token] {
                assert!(!said.contains(secret), "{said}");
            }
        }
    }

    #[test]
    fn introductions_ride_household_messages_that_builds_from_before_read_past() {
        const INTRODUCED_REQUEST: &[u8] = br#"{"wire":1,"device_id":"dev_1","member":"dev_1","seen":{},"records":[],"introduced":["i_1"]}"#;
        const INTRODUCING_RESPONSE: &[u8] = br#"{"wire":1,"member":"studio","seen":{},"records":[],"introductions":[{"id":"i_1","with":"air","by":"studio","sealed":"AAAA"}]}"#;
        let request: HouseholdRequest = decode(INTRODUCED_REQUEST).unwrap();
        request.validate().unwrap();
        assert_eq!(request.introduced, ["i_1"]);
        assert_eq!(encode(&request).unwrap(), INTRODUCED_REQUEST);
        let response: HouseholdResponse = decode(INTRODUCING_RESPONSE).unwrap();
        response.validate().unwrap();
        assert_eq!(response.introductions[0].with.as_str(), "air");
        assert_eq!(encode(&response).unwrap(), INTRODUCING_RESPONSE);
        // A computer that joined with a build from before introductions reads
        // the answer with this struct, field for field, and reads past them.
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct Before {
            wire: u32,
            member: String,
            seen: serde_json::Value,
            records: Vec<serde_json::Value>,
        }
        let before: Before = decode(INTRODUCING_RESPONSE).unwrap();
        assert_eq!((before.wire, before.member.as_str()), (1, "studio"));
        // Its requests, with no list of what it holds, read as holding none.
        let from_before: HouseholdRequest = decode(HOUSEHOLD_REQUEST).unwrap();
        assert!(from_before.introduced.is_empty());

        let mut many = request.clone();
        many.introduced = vec!["i".into(); hushall::introduce::MAX_INTRODUCTIONS + 1];
        assert_eq!(many.validate(), Err(WireError::Invalid));
        let mut odd = request;
        odd.introduced = vec!["a/b".into()];
        assert_eq!(odd.validate(), Err(WireError::Invalid));
        let mut long = response.clone();
        long.introductions[0].sealed = "A".repeat(MAX_SEALED_CHARS + 1);
        assert_eq!(long.validate(), Err(WireError::Invalid));
        let mut flood = response.clone();
        flood.introductions =
            vec![response.introductions[0].clone(); hushall::introduce::MAX_INTRODUCTIONS + 1];
        assert_eq!(flood.validate(), Err(WireError::Invalid));
    }

    #[test]
    fn a_hello_naming_the_household_reads_in_todays_struct_and_an_older_one() {
        const NEW_HELLO: &[u8] = br#"{"wire":1,"mac_id":"mac_1","profile":null,"features":["state","household"],"name":"Studio","kind":"mac","role":"main"}"#;
        // The struct phones paired today read with: it is unchanged.
        let today: Hello = decode(NEW_HELLO).unwrap();
        today.validate().unwrap();
        assert!(today.features.iter().any(|f| f == FEATURE_STATE));
        assert!(today.features.iter().any(|f| f == FEATURE_HOUSEHOLD));
        #[derive(Deserialize)]
        struct Older {
            wire: u32,
            mac_id: String,
        }
        let older: Older = decode(NEW_HELLO).unwrap();
        assert_eq!((older.wire, older.mac_id.as_str()), (1, "mac_1"));
    }

    /// A state reply of today, fixed: no room names a computer.
    const TODAYS_STATE_RESPONSE: &[u8] = br#"{"wire":1,"version":"v1","results":[],"devices":[]}"#;

    /// A phone of today reads a state reply as this copy of its struct does.
    #[derive(Deserialize)]
    struct TodaysStateResponse {
        wire: u32,
        version: String,
        results: Vec<OpResult>,
        devices: Vec<crate::presence::DeviceView>,
    }

    #[test]
    fn a_state_reply_says_where_rooms_run_and_older_phones_read_it_both_ways() {
        let today: StateResponse = decode(TODAYS_STATE_RESPONSE).unwrap();
        assert!(today.runs_on.is_empty());
        assert!(today.validate().is_ok());
        assert_eq!(encode(&today).unwrap(), TODAYS_STATE_RESPONSE);
        let runs = RoomRunsOn {
            space: "01JG0000000000000000000041".into(),
            on: "my-mac".into(),
            kind: Some("mac".into()),
            fallback: "order".into(),
            order: vec!["my-air".into()],
            keys: Some("Work keys".into()),
            keys_on: vec!["my-mac".into()],
            keys_state: Some("ended".into()),
            claimed: vec!["my-air".into()],
        };
        let with = StateResponse {
            runs_on: vec![runs.clone()],
            ..today.clone()
        };
        assert!(with.validate().is_ok());
        let bytes = encode(&with).unwrap();
        let older: TodaysStateResponse = decode(&bytes).unwrap();
        assert_eq!(
            (
                older.wire,
                older.version.as_str(),
                older.results.len(),
                older.devices.len()
            ),
            (1, "v1", 0, 0)
        );
        assert_eq!(decode::<StateResponse>(&bytes).unwrap(), with);
        let bad = [
            RoomRunsOn {
                space: "no spaces".into(),
                ..runs.clone()
            },
            RoomRunsOn {
                on: String::new(),
                ..runs.clone()
            },
            RoomRunsOn {
                on: "my\nmac".into(),
                ..runs.clone()
            },
            RoomRunsOn {
                kind: Some("Mac".into()),
                ..runs.clone()
            },
            RoomRunsOn {
                fallback: String::new(),
                ..runs.clone()
            },
            RoomRunsOn {
                order: vec![" my-air".into()],
                ..runs.clone()
            },
            RoomRunsOn {
                order: vec!["my-air".into(); crate::sidecar::MAX_DEVICES + 1],
                ..runs.clone()
            },
            RoomRunsOn {
                keys: Some(String::new()),
                ..runs.clone()
            },
            RoomRunsOn {
                keys: Some("Work\nkeys".into()),
                ..runs.clone()
            },
            RoomRunsOn {
                keys_state: Some("Two words".into()),
                ..runs.clone()
            },
            RoomRunsOn {
                keys_on: vec![" my-mac".into()],
                ..runs.clone()
            },
            RoomRunsOn {
                keys_on: vec!["my-mac".into(); crate::sidecar::MAX_DEVICES + 1],
                ..runs.clone()
            },
        ];
        for each in bad {
            let reply = StateResponse {
                runs_on: vec![each.clone()],
                ..today.clone()
            };
            assert_eq!(reply.validate(), Err(WireError::Invalid), "{each:?}");
        }
        // A fallback word this build does not know still reads.
        let newer = StateResponse {
            runs_on: vec![RoomRunsOn {
                fallback: "nearest".into(),
                ..runs
            }],
            ..today
        };
        assert!(newer.validate().is_ok());
    }
}

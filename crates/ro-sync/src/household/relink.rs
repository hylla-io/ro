//! How a device finds its group's first computer after it changed, with no
//! new link by its person.
//!
//! A device calls one computer: the one it was linked to. When another
//! computer becomes the first one ([`super::first`]), that link leads to the
//! wrong place, and the computer that was first may be stolen, asleep or
//! unwilling to say so. So a device keeps where each computer of its group
//! said it listens ([`Places`]) and searches there itself ([`look`]): when its
//! own computer does not answer, when it heard that another one is first,
//! and now and then all the same. There are two questions.
//!
//! **Who is first?** ([`ask_who`]) goes to an *address*, and to no computer by
//! name. The answer is the group's founding and its moves, which prove
//! themselves whoever hands them over ([`hushall::Root`]), and what the
//! computers it names say of where they listen, signed by each of them. So it
//! does not matter which computer of the group answers, and one address is
//! asked once in a look however many places name it: made-up computers that
//! give an honest computer's address cost that one no more questions.
//!
//! **Will you link with me?** ([`ask`]) goes to the first computer alone. The
//! two hold no secret together, and none that the old first computer
//! made may be used: it knows them all. They prove themselves by their
//! record keys, which are their ids: the one who asks signs its question,
//! the one who answers signs its answer over the question's nonce, with its
//! own records about the asker. When its person kept the asker, both make
//! a new link secret from two fresh halves, signed with the rest
//! ([`hushall_auth::Agreement`]).
//!
//! Each question names the address it is put to, under its signature, and a
//! computer answers only for its own. So nobody passes a question on, to use
//! up the asker's limit there or to stand between the two.
//!
//! Only a member the person kept gets a link. A device the group admitted or
//! removed learns where it stands and the first computers' names and places.
//! Any other device that knows the group's id learns who is first, by id, and
//! nothing else.
//!
//! No computer's word ends a search by itself but that of a first computer
//! this device did not know of ([`Search`]): a stolen one answers here that it
//! is still first, and goes on saying so. A device that heard of a move knows
//! it from then on: each look first asks the new first computer for a link.
//!
//! A stolen first computer writes who belongs, so it can add any number of
//! computers that never answer, let them leave, and remove or admit again the
//! honest one, in any order. The search does not rest on it:
//!
//! - [`Places`] is this device's own table. A place enters it once, at the end,
//!   and nothing the first computer of now or any member says takes it out or
//!   moves it. It holds [`MAX_PLACES`]; past that a new one is not taken. Only
//!   the computer itself says where it listens, and its newest word stays.
//! - Each look goes on round the table from where the last one stopped
//!   ([`Ring`]), which is kept on disk. It passes a place whose addresses were
//!   all asked in this look, asks at least [`RING_AT_LEAST`] others, however
//!   slowly they answer, or goes round once.
//!
//! So between two turns of one computer there are at most
//! [`MAX_PLACES`] - 1 others on the ring, and each address of each place is
//! asked at least once in any [`LOOKS_AT_MOST`] looks that ran to their end. A
//! look that was cut short puts fewer; the next one then begins with the ring.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use hushall::{
    Clock, DeviceField, DeviceId, Household, Key, Learned, Record, RecordKey, Root, Signer, Store,
};
use hushall_auth::Agreement;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{clock_secs, id, share_gate, HouseholdError};
use crate::client::{PairingLink, SyncError};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{self, HouseholdRequest, LinkAsk, RelinkAnswer, RelinkAsk, RelinkLink};

/// The label of what the two sides sign; part of the wire.
const LABEL: &str = "ro-sync relink v2";
/// The label of the link secret the two derive; part of the wire.
const SECRET_LABEL: &str = "ro-sync relink secret v1";
/// Strings one computer may say it listens at.
pub const MAX_LISTEN: usize = 8;
/// Of them, those that are asked: one tailnet address of each kind and one
/// name, which is all a computer on a tailnet has.
pub const ASKED_AT_MOST: usize = 3;
/// How often a device whose own computer answers still asks the others
/// whether it is still the first one.
pub const LOOK_EVERY: Duration = Duration::from_secs(10 * 60);
/// How long one look puts questions to the computers known here for longer
/// than a week.
pub const LOOK_AT_KNOWN: Duration = Duration::from_secs(60);
/// How long one look puts questions at most, the last one's answer aside
/// ([`crate::client::QUESTION_FOR`]): so the others always have half of it,
/// however slowly the known ones answer.
pub const LOOK_FOR: Duration = Duration::from_secs(120);
/// Places one look asks on the ring at most.
pub const RING_AT_MOST: usize = 24;
/// Places one look asks on the ring at least, unless it went round: as
/// many as fit after [`LOOK_AT_KNOWN`] when each takes ten seconds. Places
/// count, not the time: a clock that jumps takes none away, and one with
/// [`ASKED_AT_MOST`] silent addresses takes three times as long.
pub const RING_AT_LEAST: usize = 6;
/// Places kept at most ([`Places`]).
pub const MAX_PLACES: usize = 512;
/// Of them, those kept free for computers that were first: each was named by
/// the owner's key, so a thief at the first computer cannot fill them.
const FOR_FIRSTS: usize = hushall::MAX_MOVES + 1;
/// The looks within which every computer with a place is asked at least once,
/// whatever any computer writes and however slowly any answers.
pub const LOOKS_AT_MOST: usize = MAX_PLACES.div_ceil(RING_AT_LEAST);
/// Places kept through a move of computers known longest ([`Places`]).
const KNOWN_LONGEST: usize = 16;
/// A second question to one computer, by its clock, only when the first was
/// answered this soon: one that lies about its clock costs no more time.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(2);

/// Where one computer was last known to listen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Tailnet addresses and one MagicDNS name, as text.
    #[serde(default)]
    pub listen: Vec<String>,
    /// When this device first knew a place of it, by its own clock, in Unix
    /// seconds. None: before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Its turn on the ring: a place learned later has a higher one, and none
    /// ever changes. None in a table from before there was a ring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u64>,
    /// The computer's own stamp of what it said in `listen`: its wall time in
    /// milliseconds, and the counter. An older word never takes a newer one's
    /// place. None in a table from before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<(u64, u32)>,
}

impl Place {
    /// The addresses to ask it at, each written the one way: the first of
    /// each kind.
    pub(crate) fn addresses(&self) -> Vec<String> {
        let mut kinds = [None, None, None];
        for text in &self.listen {
            let Some(at) = read_place(text) else {
                continue;
            };
            let kind = match at {
                At::Ip(IpAddr::V4(_)) => 0,
                At::Ip(IpAddr::V6(_)) => 1,
                At::Host(_) => 2,
            };
            kinds[kind].get_or_insert_with(|| at.to_string());
        }
        kinds.into_iter().flatten().collect()
    }
}

/// How long this device knows the first computer of now as the first
/// ([`Places::noted`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstSince {
    /// Its time as the first ([`Root::run`]).
    run: String,
    /// Since when, by this device's clock in Unix seconds. The least there is
    /// once this device's person typed the code that is that branch's now.
    at: i64,
}

/// Which places a move ended, as a device keeps it beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tenure {
    /// The time as the first ([`Root::run`]) whose first computer's answer
    /// settled which places stay.
    pub(crate) settled: Option<String>,
    pub(crate) first: Option<FirstSince>,
}

impl Tenure {
    /// This device's person typed the code of now of `root`: its first
    /// computer is theirs, with no wait.
    pub(crate) fn typed(&mut self, root: &Root) {
        if !root.run().is_empty() {
            self.first = Some(FirstSince {
                run: root.run().to_owned(),
                at: i64::MIN,
            });
        }
    }

    /// Whether the first computer of `root` has stood for a week at `now`.
    /// Notes it when it is new here.
    fn stood_long(&mut self, root: &Root, now: i64) -> bool {
        let first = self
            .first
            .take()
            .filter(|first| first.run == root.run())
            .unwrap_or(FirstSince {
                run: root.run().to_owned(),
                at: now,
            });
        // A clock that was set back does not make the wait longer.
        let at = first.at.min(now);
        self.first = Some(FirstSince { at, ..first });
        now.saturating_sub(at) >= super::known::NEW_FOR_SECS
    }

    fn read(sidecar: &Sidecar) -> Result<Self, SidecarError> {
        Ok(Self {
            settled: sidecar.places_settled()?,
            first: sidecar
                .places_first()?
                .and_then(|text| serde_json::from_str(&text).ok()),
        })
    }

    fn keep(&self, sidecar: &Sidecar) -> Result<(), SidecarError> {
        if let Some(run) = &self.settled {
            sidecar.set_places_settled(run)?;
        }
        if let Some(first) = &self.first {
            let text = serde_json::to_string(first)
                .map_err(|_| SidecarError::Invalid("the places could not be kept"))?;
            sidecar.set_places_first(&text)?;
        }
        Ok(())
    }
}

/// Where the group's computers were last known to listen, by id. Kept apart
/// from the records, which the first computer writes: this table only this
/// device changes. A place goes only when this device's person removes that
/// computer here, when a *new* first computer answered that stood for a week
/// or whose code the person typed here ([`Self::noted`]), or with the whole
/// table, when this device leaves its group or starts over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Places(pub BTreeMap<String, Place>);

/// Whether this device has known `place` for a week. One with no time was
/// known before times were kept.
fn known_for_long(place: &Place, now: i64) -> bool {
    place
        .since
        .is_none_or(|since| now.saturating_sub(since) >= super::known::NEW_FOR_SECS)
}

impl Places {
    /// This table with a turn for every place, in the order they were learned.
    /// Only a table from before there was a ring lacks one.
    fn numbered(mut self) -> Self {
        let turns: BTreeSet<u64> = self.0.values().filter_map(|place| place.turn).collect();
        if turns.len() < self.0.len() || turns.last() == Some(&u64::MAX) {
            let mut order: Vec<_> = self
                .0
                .iter()
                .map(|(id, place)| (place.turn.is_none(), place.turn, place.since, id.clone()))
                .collect();
            order.sort();
            for (turn, (_, _, _, id)) in (1..).zip(order) {
                if let Some(place) = self.0.get_mut(&id) {
                    place.turn = Some(turn);
                }
            }
        }
        self
    }

    /// This table with what the computers of `household` but `own` say of
    /// where they listen: a known one's new address and name, and each new
    /// computer at the end. No place goes, whatever `household` says of its
    /// computer. When there is no room, a new one is not taken; only one that
    /// is or was first still has the places kept free for it. The moves name
    /// that one, so it counts as a computer before any admission of it came.
    pub fn updated(&self, household: &Household, own: &DeviceId, now: i64) -> Self {
        let mut places = self.clone().numbered();
        let root = household.trust().root.as_ref();
        for device in household.devices() {
            let was_first = root.is_some_and(|root| root.was_first(&device.id));
            if device.id == *own || !(super::is_computer(&device) || was_first) {
                continue;
            }
            let said = household
                .counted(&Key::Device(device.id.clone(), DeviceField::Listen))
                .last()
                .map(|record| (record.at.wall_ms, record.at.n));
            let name = device.shown_name().map(str::to_owned);
            places.hear(&device.id, name, (&device.listen, said), was_first, now);
        }
        places
    }

    /// Takes in what `records` say of where the computers listen that `root`
    /// names as a first one, each in its own word ([`own_words`]).
    pub(crate) fn told(&self, root: &Root, records: &[Record], own: &DeviceId, now: i64) -> Self {
        let mut places = self.clone().numbered();
        for record in records {
            let Key::Device(device, DeviceField::Listen) = &record.key else {
                continue;
            };
            if device == own || record.at.by != *device || !root.was_first(device) {
                continue;
            }
            let said = Some((record.at.wall_ms, record.at.n));
            places.hear(device, None, (&strings(&record.value), said), true, now);
        }
        places
    }

    /// Computer `id` says it listens at `listen`, by its stamp `said`.
    fn hear(
        &mut self,
        id: &DeviceId,
        name: Option<String>,
        (listen, said): (&[String], Option<(u64, u32)>),
        was_first: bool,
        now: i64,
    ) {
        let listen: Vec<String> = listen
            .iter()
            .filter_map(|text| read_place(text))
            .map(|at| at.to_string())
            .take(MAX_LISTEN)
            .collect();
        if listen.is_empty() {
            return;
        }
        if let Some(held) = self.0.get_mut(id.as_str()) {
            if name.is_some() {
                held.name = name;
            }
            if said >= held.said {
                (held.listen, held.said) = (listen, said);
            }
            return;
        }
        let place = Place {
            name,
            listen,
            since: Some(now),
            turn: None,
            said,
        };
        self.add(id.to_string(), place, was_first);
    }

    /// This device's person typed the code of now of `root`, which parts from
    /// `left`, the branch followed until now. The places kept free for first
    /// computers are for those of `root`: when some are taken, those only
    /// `left` names give them back.
    pub(crate) fn followed(&self, left: &Root, root: &Root) -> Self {
        let mut places = self.clone();
        if places.0.len() > MAX_PLACES - FOR_FIRSTS {
            places.0.retain(|text, _| {
                DeviceId::new(text.as_str())
                    .is_ok_and(|id| root.was_first(&id) || !left.was_first(&id))
            });
        }
        places
    }

    /// Adds the place of a computer that has none, at the end of the ring,
    /// when there is room.
    fn add(&mut self, id: String, place: Place, was_first: bool) {
        let room = if was_first {
            MAX_PLACES
        } else {
            MAX_PLACES - FOR_FIRSTS
        };
        if self.0.len() >= room {
            return;
        }
        let last = self.0.values().filter_map(|place| place.turn).max();
        let turn = Some(last.unwrap_or(0) + 1);
        self.0.insert(id, Place { turn, ..place });
    }

    /// [`Self::updated`] after an answer. `from_first`: the first computer of
    /// `household` itself gave it, so it is all that one says of who belongs.
    ///
    /// A move ends no place at once: it may be a thief's, with an old code
    /// ([`super::branch`]), and the places of before are the way back. The
    /// places of devices that do not stand under the new first computer end
    /// with its first such answer after it stood for a week by this device's
    /// clock, or after this device's person typed the code of now
    /// ([`Tenure::typed`]). `tenure` keeps for which time as the first
    /// ([`Root::run`]) that was done, so no later answer of the same computer
    /// takes a place away.
    ///
    /// Two kinds stay all the same: each that was first at any time, and the
    /// few this device knew longest, when that is longer than a week.
    pub(crate) fn noted(
        &self,
        household: &Household,
        own: &DeviceId,
        now: i64,
        tenure: &mut Tenure,
        from_first: bool,
    ) -> Self {
        let mut places = self.clone();
        let root = household.trust().root.as_ref().filter(|root| {
            !root.run().is_empty()
                && tenure.settled.as_deref() != Some(root.run())
                && tenure.stood_long(root, now)
                && from_first
                && household.is_member(own)
        });
        if let Some(root) = root {
            tenure.settled = Some(root.run().to_owned());
            let mut longest: Vec<_> = places
                .0
                .iter()
                .filter(|(_, place)| known_for_long(place, now))
                .map(|(id, place)| (place.since, place.turn, id.clone()))
                .collect();
            longest.sort();
            longest.truncate(KNOWN_LONGEST);
            places.0.retain(|text, _| {
                longest.iter().any(|(_, _, held)| held == text)
                    || DeviceId::new(text.as_str())
                        .is_ok_and(|id| household.is_member(&id) || root.was_first(&id))
            });
        }
        places.updated(household, own, now)
    }

    pub fn name_of(&self, device: &DeviceId) -> Option<String> {
        self.0.get(device.as_str())?.name.clone()
    }

    pub(crate) fn read(sidecar: &Sidecar) -> Self {
        sidecar
            .places()
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Keeps where `household`'s computers listen, when that changed
    /// ([`Self::noted`]).
    pub(crate) fn note(
        sidecar: &Sidecar,
        household: &Household,
        own: &DeviceId,
        now: i64,
        from_first: bool,
    ) -> Result<(), SidecarError> {
        let held = Self::read(sidecar);
        let before = Tenure::read(sidecar)?;
        let mut tenure = before.clone();
        let next = held.noted(household, own, now, &mut tenure, from_first);
        if next == held && tenure == before {
            return Ok(());
        }
        sidecar.atomically(|| {
            next.keep(sidecar)?;
            tenure.keep(sidecar)
        })
    }

    /// Keeps what `records` say of the first computers `root` names
    /// ([`Self::told`]).
    fn tell(
        sidecar: &Sidecar,
        root: &Root,
        records: &[Record],
        own: &DeviceId,
        now: i64,
    ) -> Result<(), SidecarError> {
        let held = Self::read(sidecar);
        let next = held.told(root, records, own, now);
        if next == held {
            return Ok(());
        }
        next.keep(sidecar)
    }

    /// This computer's person typed the code of now of `root`, while it
    /// followed `left`: what `found` brought of its first computers is kept.
    pub(crate) fn typed(
        sidecar: &Sidecar,
        (left, root): (&Root, &Root),
        records: &[Record],
        own: &DeviceId,
        now: i64,
    ) -> Result<(), SidecarError> {
        Self::read(sidecar)
            .followed(left, root)
            .told(root, records, own, now)
            .keep(sidecar)?;
        let mut tenure = Tenure::read(sidecar)?;
        tenure.typed(root);
        tenure.keep(sidecar)
    }

    fn keep(&self, sidecar: &Sidecar) -> Result<(), SidecarError> {
        let text = serde_json::to_string(self)
            .map_err(|_| SidecarError::Invalid("the places could not be kept"))?;
        sidecar.set_places(&text)
    }

    /// This computer's person removed `devices` here: their places go.
    pub(crate) fn forget(sidecar: &Sidecar, devices: &[DeviceId]) -> Result<(), SidecarError> {
        let held = Self::read(sidecar);
        let mut next = held.clone();
        for device in devices {
            next.0.remove(device.as_str());
        }
        if next == held {
            return Ok(());
        }
        next.keep(sidecar)
    }
}

/// One listen text: a tailnet address or a MagicDNS name, each in the one way
/// it is written here, so two that lead to one address by the same text are
/// one.
enum At {
    Ip(IpAddr),
    Host(String),
}

impl std::fmt::Display for At {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(ip) => ip.fmt(f),
            Self::Host(host) => f.write_str(host),
        }
    }
}

fn read_place(text: &str) -> Option<At> {
    if let Ok(ip) = text.parse::<IpAddr>() {
        return crate::tailnet::is_tailnet(ip).then(|| At::Ip(ip.to_canonical()));
    }
    crate::tailnet::is_magicdns_name(text).then(|| {
        let host = text.strip_suffix('.').unwrap_or(text);
        At::Host(host.to_ascii_lowercase())
    })
}

/// The texts of a `listen` record; none for a value of another shape.
fn strings(value: &Value) -> Vec<String> {
    Vec::<String>::deserialize(value).unwrap_or_default()
}

/// What this computer says of where it listens, from its tailnet addresses
/// and name.
pub fn listen_words(ips: &[IpAddr], host: Option<&str>) -> Vec<String> {
    let mut words: Vec<String> = ips
        .iter()
        .filter(|ip| crate::tailnet::is_tailnet(**ip))
        .map(IpAddr::to_string)
        .take(MAX_LISTEN - 1)
        .collect();
    words.extend(
        host.filter(|host| crate::tailnet::is_magicdns_name(host))
            .map(str::to_owned),
    );
    words
}

/// The link to a computer at `listen`, with `device_id` and `secret`.
fn link_to(listen: &[String], mac_id: &str, device_id: &str, secret: &[u8]) -> Option<PairingLink> {
    let (mut ips, mut host) = (Vec::new(), None);
    for text in listen {
        match read_place(text)? {
            At::Ip(ip) => ips.push(ip),
            At::Host(name) => {
                host.get_or_insert(name);
            }
        }
    }
    PairingLink::new(
        mac_id.to_owned(),
        device_id.to_owned(),
        host,
        ips,
        crate::DEFAULT_PORT,
        secret,
    )
    .ok()
}

/// Sends one question: the one address it goes to, and the body; the answer.
pub type AskSender<'a> = dyn FnMut(&str, &[u8]) -> Result<Vec<u8>, SyncError> + 'a;

/// [`AskSender`] over the tailnet.
pub fn send(at: &str, body: &[u8]) -> Result<Vec<u8>, SyncError> {
    // The link carries only where to connect: the question proves itself.
    let nobody = [0; crate::auth::SECRET_BYTES];
    let link =
        link_to(&[at.to_owned()], "relink", "relink", &nobody).ok_or(SyncError::Unreachable)?;
    crate::client::ask_unlinked(&link, wire::RELINK_PATH, body)
}

/// What a question signs: which of the two it is, the group, who asks, the
/// address it is put to, and for a link the computer it is for and the
/// asker's half.
fn ask_parts<'a>(root: &'a Root, ask: &'a RelinkAsk, at: &'a [u8; 8]) -> Vec<&'a [u8]> {
    let word: &[u8] = if ask.link.is_some() { b"link" } else { b"who" };
    let mut parts = vec![
        word,
        root.id().as_bytes(),
        ask.member.as_bytes(),
        ask.address.as_bytes(),
        at,
        ask.nonce.as_bytes(),
    ];
    if let Some(link) = &ask.link {
        parts.extend([link.to.as_bytes(), link.half.as_bytes()]);
    }
    parts
}

/// What the answer signs: the question's nonce, both sides, its own time,
/// and the new link, when it gives one.
fn answer_parts<'a>(
    root: &'a Root,
    nonce: &'a str,
    asker: &'a str,
    now: &'a [u8; 8],
    link: Option<&'a RelinkLink>,
) -> Vec<&'a [u8]> {
    let mut parts: Vec<&[u8]> = vec![
        b"answer",
        root.id().as_bytes(),
        nonce.as_bytes(),
        asker.as_bytes(),
        now,
    ];
    if let Some(link) = link {
        parts.extend([
            link.half.as_bytes(),
            link.device_id.as_bytes(),
            link.mac_id.as_bytes(),
        ]);
    }
    parts
}

fn secret_of(
    root: &Root,
    agreement: Agreement,
    theirs: &str,
    (ask, wants): (&RelinkAsk, &LinkAsk),
    link: &RelinkLink,
) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let theirs = crate::auth::unb64(theirs)?;
    agreement.secret(
        &theirs,
        SECRET_LABEL,
        &[
            root.id().as_bytes(),
            ask.member.as_bytes(),
            wants.to.as_bytes(),
            wants.half.as_bytes(),
            link.half.as_bytes(),
            ask.nonce.as_bytes(),
            link.device_id.as_bytes(),
            link.mac_id.as_bytes(),
        ],
    )
}

/// Answers one question from a device that proved nothing but its key; None
/// for one that is not from this group or not to this computer. `here` is
/// the address it came in at, when known. `fresh` is
/// asked once, when the question proved its asker, with the asker and the
/// question's signature and time: whether it was not seen before, and the
/// asker has not asked too often ([`AskLimit`]).
///
/// The asker is checked before anything of the group is read, and then only
/// what is kept of the asker, of this computer and of the first ones: a
/// stranger, or a device that was removed, costs little however large the
/// group is.
pub fn answer(
    sidecar: &Sidecar,
    here: Option<IpAddr>,
    body: &[u8],
    now: i64,
    fresh: &mut dyn FnMut(&DeviceId, &str, i64) -> bool,
) -> Result<Option<Vec<u8>>, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let Some(ask) = wire::decode::<RelinkAsk>(body)
        .ok()
        .filter(|ask| ask.validate().is_ok())
    else {
        return Ok(None);
    };
    let Some(root) = sidecar.household_root()? else {
        return Ok(None);
    };
    let signer = Signer::of(sidecar.record_key()?);
    let own = signer.id();
    let asker = id(&ask.member)?;
    let for_another = ask
        .link
        .as_ref()
        .is_some_and(|link| link.to != own.as_str());
    if for_another || asker == *own || !listens_at(sidecar, own, here, &ask.address)? {
        return Ok(None);
    }
    let at = ask.at.to_be_bytes();
    let proven = asker
        .key()
        .is_some_and(|key| key.stated(LABEL, &ask_parts(&root, &ask, &at), &ask.proof));
    if !proven || !fresh(&asker, &ask.proof, ask.at) {
        return Ok(None);
    }
    let household = known_of(sidecar, own, &asker)?;
    let known = household.is_member(&asker)
        || household.was_admitted(&asker)
        || household.is_removed(&asker);
    let (mut records, mut link) = (Vec::new(), None);
    match &ask.link {
        None if known => records = of_firsts(sidecar, &root)?,
        Some(wants) if crate::auth::timestamp_fresh(ask.at, now) && root.first() == own => {
            if known {
                records = about(&household, own, &asker);
            }
            if household.is_member(&asker) {
                link = new_link(sidecar, &household, &root, (&ask, wants), &asker, now)?;
            }
        }
        _ => {}
    }
    // The answer to who is first proves itself, by the moves it carries.
    let proof = ask.link.is_some().then(|| {
        signer.state(
            LABEL,
            &answer_parts(
                &root,
                &ask.nonce,
                &ask.member,
                &now.to_be_bytes(),
                link.as_ref(),
            ),
        )
    });
    let answer = RelinkAnswer {
        wire: wire::WIRE_VERSION,
        now,
        charter: root,
        records: records
            .iter()
            .filter_map(|record| serde_json::to_value(record).ok())
            .collect(),
        link,
        proof,
    };
    wire::encode(&answer)
        .map(Some)
        .map_err(|_| HouseholdError::Unreadable)
}

/// Whether `address` is one of this computer's: the one the question came in
/// at (`here`), or one this computer says it listens at.
fn listens_at(
    sidecar: &Sidecar,
    own: &DeviceId,
    here: Option<IpAddr>,
    address: &str,
) -> Result<bool, HouseholdError> {
    if here.is_some_and(|here| here.to_canonical().to_string() == address) {
        return Ok(true);
    }
    Ok(sidecar
        .records_about(own, &[DeviceField::Listen])?
        .iter()
        .flat_map(|record| strings(&record.value))
        .filter_map(|text| read_place(&text))
        .any(|at| at.to_string() == address))
}

/// What the computers that are or were first say of their names and where they
/// listen, as far as it is kept here: the first one of now, then the others,
/// the latest first, while they fit [`MAX_FIRSTS_BYTES`].
fn of_firsts(sidecar: &Sidecar, root: &Root) -> Result<Vec<Record>, HouseholdError> {
    let mut seen = BTreeSet::new();
    let (mut out, mut bytes) = (Vec::new(), 0);
    for first in root.firsts() {
        if !seen.insert(first) {
            continue;
        }
        for record in sidecar.records_about(first, &[DeviceField::Listen, DeviceField::Name])? {
            if record.at.by != *first || out.len() >= wire::MAX_RELINK_RECORDS {
                continue;
            }
            bytes += serde_json::to_string(&record).map_or(0, |text| text.len());
            if bytes > MAX_FIRSTS_BYTES && first != root.first() {
                return Ok(out);
            }
            out.push(record);
        }
    }
    Ok(out)
}

/// Those of `values` that are what a computer `root` names as a first one
/// says of its own name or place, signed by that computer: whoever passes them
/// on, they prove themselves.
fn own_words(root: &Root, values: Vec<Value>) -> Vec<Record> {
    values
        .into_iter()
        .filter_map(|value| serde_json::from_value::<Record>(value).ok())
        .filter(|record| match &record.key {
            Key::Device(device, DeviceField::Listen | DeviceField::Name) => {
                record.at.by == *device
                    && root.was_first(device)
                    && record.signed_in(crate::auth::SCHEME.record_label, root.id())
            }
            _ => false,
        })
        .collect()
}

/// The household as far as it speaks of `own` and `asker`: read without the
/// rest.
fn known_of(
    sidecar: &Sidecar,
    own: &DeviceId,
    asker: &DeviceId,
) -> Result<Household, HouseholdError> {
    use DeviceField::{Joined, Label, Listen, Name, Removed};
    let mut household = Household::trusting(Store::trust(sidecar)?);
    let mut records = sidecar.records_about(own, &[Joined, Name, Listen])?;
    records.extend(sidecar.records_about(asker, &[Joined, Removed, Name, Label])?);
    household.merge(records);
    Ok(household)
}

/// Bytes [`of_firsts`] takes at most past the first computer of now: those of
/// before may be a thief's, and say as much as a record holds.
const MAX_FIRSTS_BYTES: usize = 64 * 1024;
/// Questions one look puts to one computer at most, whatever anybody writes:
/// who is first, once at each of its addresses ([`ASKED_AT_MOST`]); and for a
/// link, when it is the first computer, once at each of them and at the one
/// that brought the news, each a second time by its clock.
const ASKS_A_LOOK: usize = ASKED_AT_MOST + 2 * (ASKED_AT_MOST + 1);
/// Questions one asker may put in a minute: those of ten looks. A device looks
/// by itself once a minute at most, and each time its person syncs.
pub(crate) const MAX_ASKS_A_MINUTE: usize = 10 * ASKS_A_LOOK;
/// Askers counted at once.
const MAX_ASKERS: usize = 1024;

/// How often each asker asked lately: by the address it asks from, before
/// anything is read, and by its key once it proved it.
///
/// Its size is bounded, and a full one refuses nobody: the asker that has been
/// quiet longest is forgotten for a new one. So many askers together shut no
/// other out; one that is forgotten may only ask afresh.
#[derive(Debug, Default)]
pub struct AskLimit {
    askers: HashMap<String, Asker>,
    /// Questions counted, which orders the askers by their last one.
    turn: u64,
}

#[derive(Debug)]
struct Asker {
    /// When its minute began, in Unix seconds.
    since: i64,
    asked: usize,
    /// The turn of its last question.
    last: u64,
}

impl AskLimit {
    /// Whether `who` may ask at `now` (Unix seconds); counts the question.
    pub fn admit(&mut self, who: &str, now: i64) -> bool {
        self.turn += 1;
        if self.askers.len() >= MAX_ASKERS && !self.askers.contains_key(who) {
            let idle = self.askers.iter().min_by_key(|(_, asker)| asker.last);
            if let Some(idle) = idle.map(|(who, _)| who.clone()) {
                self.askers.remove(&idle);
            }
        }
        let asker = self.askers.entry(who.to_owned()).or_insert(Asker {
            since: now,
            asked: 0,
            last: 0,
        });
        if now.saturating_sub(asker.since) >= 60 || now < asker.since {
            (asker.since, asker.asked) = (now, 0);
        }
        asker.last = self.turn;
        asker.asked = asker.asked.saturating_add(1);
        asker.asked <= MAX_ASKS_A_MINUTE
    }
}

/// The first computer's records that tell `asker` where it stands: its own
/// admission, name and places, and what it says of the asker.
fn about(household: &Household, own: &DeviceId, asker: &DeviceId) -> Vec<Record> {
    let of_own = [DeviceField::Joined, DeviceField::Name, DeviceField::Listen];
    let of_asker = [DeviceField::Joined, DeviceField::Removed];
    let wanted: Vec<Key> = of_own
        .iter()
        .map(|field| Key::Device(own.clone(), *field))
        .chain(
            of_asker
                .iter()
                .map(|field| Key::Device(asker.clone(), *field)),
        )
        .collect();
    household
        .records()
        .filter(|record| record.at.by == *own && wanted.contains(&record.key))
        .cloned()
        .collect()
}

/// A new link for `asker`, whose person kept it; None when no more devices
/// fit here.
fn new_link(
    sidecar: &Sidecar,
    household: &Household,
    root: &Root,
    (ask, wants): (&RelinkAsk, &LinkAsk),
    asker: &DeviceId,
    now: i64,
) -> Result<Option<RelinkLink>, HouseholdError> {
    let agreement = Agreement::new().map_err(crate::sidecar::SidecarError::from)?;
    let device = household.device(asker);
    let kind = household
        .admission(asker)
        .and_then(|admission| crate::identity::DeviceKind::parse(&admission.kind));
    let model = kind.map_or("Mac", word_of);
    // Only a name this computer's person gave is a name it links under;
    // what the device calls itself stays its claim.
    let name = device
        .as_ref()
        .and_then(|device| device.label.as_ref())
        .and_then(|label| label.name.clone())
        .filter(|name| crate::identity::readable_name(name))
        .unwrap_or_else(|| model.to_owned());
    // The id is part of what both derive the secret from, so the row is
    // made first, with a secret nobody has, and gets the real one after.
    let nobody = crate::auth::random_bytes::<{ crate::auth::SECRET_BYTES }>()
        .map_err(crate::sidecar::SidecarError::from)?;
    let Some(device_id) = sidecar.relink_member(asker.as_str(), &name, model, &nobody, now)? else {
        return Ok(None);
    };
    let link = RelinkLink {
        half: crate::auth::b64(agreement.half()),
        device_id: device_id.clone(),
        mac_id: sidecar.mac_id()?,
    };
    let Some(secret) = secret_of(root, agreement, &wants.half, (ask, wants), &link) else {
        sidecar.revoke(&device_id)?;
        return Ok(None);
    };
    sidecar.set_device_secret(&device_id, &secret)?;
    if let Some(claimed) = device.and_then(|device| device.name) {
        // A name no device would show is not kept.
        let _ = sidecar.set_chosen_name(&device_id, &claimed);
    }
    Ok(Some(link))
}

fn word_of(kind: crate::identity::DeviceKind) -> &'static str {
    match kind.as_str() {
        "iphone" => "iPhone",
        "ipad" => "iPad",
        other => super::model_word(other),
    }
}

/// What one computer answered.
pub struct Heard {
    /// Who is first, when that is news here.
    pub root: Option<Root>,
    /// The branch it follows, when that is another than the one held here
    /// ([`super::branch`]).
    pub rival: Option<Root>,
    /// What it passed on that proves itself: what the first computers say of
    /// their names and places ([`ask_who`]), or the first computer's records
    /// about this device ([`ask`]).
    pub records: Vec<Record>,
    /// The new link to it, when it is the first computer and keeps this
    /// device.
    pub link: Option<PairingLink>,
    /// Its time against this clock, in seconds.
    pub offset_secs: i64,
}

/// A question put to `at`, signed.
fn question(
    root: &Root,
    signer: &Signer,
    address: &str,
    at: i64,
    link: Option<LinkAsk>,
) -> Option<RelinkAsk> {
    let mut asked = RelinkAsk {
        wire: wire::WIRE_VERSION,
        member: signer.id().to_string(),
        address: address.to_owned(),
        at,
        nonce: crate::auth::new_id().ok()?,
        link,
        proof: String::new(),
    };
    asked.proof = signer.state(LABEL, &ask_parts(root, &asked, &at.to_be_bytes()));
    Some(asked)
}

/// Asks whatever computer of the group listens at `address` who is first, as
/// `household`'s member that signs with `signer`. None when none answered
/// with a founding and moves that hold. Who answered is not known, and does
/// not matter: all that is taken proves itself.
pub fn ask_who(
    household: &Household,
    signer: &Signer,
    address: &str,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<Heard> {
    let root = household.trust().root.as_ref()?;
    let asked = question(root, signer, address, clock_secs(clock), None)?;
    let reply = send(address, &wire::encode(&asked).ok()?).ok()?;
    let reply: RelinkAnswer = wire::decode(&reply).ok()?;
    reply.validate().ok()?;
    let mut held = root.clone();
    let learned = held.learn(&reply.charter);
    if learned == Learned::Another {
        return None;
    }
    Some(Heard {
        records: own_words(&reply.charter, reply.records),
        root: (learned == Learned::Newer).then_some(held),
        rival: (learned == Learned::Fork).then_some(reply.charter),
        link: None,
        offset_secs: 0,
    })
}

/// Asks `computer`, which `household` names as the first one, at `address`,
/// for a link and for what it says of this device. `place` is where it says it
/// listens: the link leads there too. None when it did not answer, or not as
/// it should.
pub fn ask(
    household: &Household,
    signer: &Signer,
    computer: &DeviceId,
    (address, place): (&str, &Place),
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<Heard> {
    let root = household.trust().root.as_ref()?;
    let mut offset = 0;
    let began = clock.mono();
    for _ in 0..2 {
        let agreement = Agreement::new().ok()?;
        let at = clock_secs(clock).saturating_add(offset);
        let wants = LinkAsk {
            to: computer.to_string(),
            half: crate::auth::b64(agreement.half()),
        };
        let asked = question(root, signer, address, at, Some(wants.clone()))?;
        let reply = send(address, &wire::encode(&asked).ok()?).ok()?;
        let reply: RelinkAnswer = wire::decode(&reply).ok()?;
        reply.validate().ok()?;
        let time = reply.now.to_be_bytes();
        let proven = computer.key()?.stated(
            LABEL,
            &answer_parts(
                root,
                &asked.nonce,
                &asked.member,
                &time,
                reply.link.as_ref(),
            ),
            reply.proof.as_deref()?,
        );
        if !proven {
            return None;
        }
        // Asked by a clock too far off: it says its time, and is asked again.
        if !crate::auth::timestamp_fresh(at, reply.now) && offset == 0 {
            if clock.mono().saturating_sub(began) > ASK_AGAIN_WITHIN {
                return None;
            }
            offset = reply.now.saturating_sub(clock_secs(clock));
            continue;
        }
        let mut held = root.clone();
        let learned = held.learn(&reply.charter);
        let news = learned == Learned::Newer;
        // Only the first computer's word gives a link, and only as the root
        // this device itself holds now says who that is.
        let from_first = held.first() == computer && held == reply.charter;
        let link = reply
            .link
            .as_ref()
            .filter(|_| from_first)
            .and_then(|given| {
                let secret = secret_of(root, agreement, &given.half, (&asked, &wants), given)?;
                let mut listen = vec![address.to_owned()];
                listen.extend(place.listen.iter().filter(|text| *text != address).cloned());
                listen.truncate(MAX_LISTEN);
                link_to(&listen, &given.mac_id, &given.device_id, &secret)
            });
        return Some(Heard {
            root: news.then_some(held),
            rival: (learned == Learned::Fork).then_some(reply.charter),
            records: reply
                .records
                .into_iter()
                .filter(|_| from_first)
                .filter_map(|value| serde_json::from_value(value).ok())
                .collect(),
            link,
            offset_secs: offset,
        });
    }
    None
}

/// Where the search stands on the ring of [`Places`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Ring {
    /// The turn of the place it passed last.
    #[serde(default)]
    after: u64,
    /// The last look began with the computers known for long and did not get
    /// to put [`RING_AT_LEAST`] questions here, as when the app closed: the
    /// next one begins here.
    #[serde(default)]
    owed: bool,
    /// The turn of the place it stands at and how many of that one's addresses
    /// had their question, when the last look was cut short among them: the
    /// next one goes on with the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part: Option<(u64, usize)>,
}

/// Where each kind of search stands, as a device keeps it beside its places.
/// A search for a typed code asks for something else, so it does not take a
/// look's turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rings {
    #[serde(default)]
    look: Ring,
    #[serde(default)]
    code: Ring,
}

impl Rings {
    fn ring(&self, which: For) -> &Ring {
        match which {
            For::Look => &self.look,
            For::Code => &self.code,
        }
    }

    fn ring_mut(&mut self, which: For) -> &mut Ring {
        match which {
            For::Look => &mut self.look,
            For::Code => &mut self.code,
        }
    }
}

/// Which search it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum For {
    /// A look for the first computer.
    Look,
    /// The computer that knows the branch of a code its person typed.
    Code,
}

/// [`Rings`], and where they are kept. They are kept before each question is
/// put: an app that closes in the middle of one goes on with the next.
#[derive(Default)]
pub struct Turns<'a> {
    rings: Rings,
    held: Option<&'a HeldRings>,
    keep: Option<Box<dyn FnMut(Rings) + 'a>>,
}

/// [`Rings`] as the running app holds them between its searches: a disk that
/// refuses writes does not hold the ring still.
#[derive(Default)]
pub struct HeldRings(Mutex<Option<Rings>>);

impl HeldRings {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn lock(&self) -> MutexGuard<'_, Option<Rings>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<'a> Turns<'a> {
    pub fn new(rings: Rings, keep: impl FnMut(Rings) + 'a) -> Self {
        Self {
            rings,
            held: None,
            keep: Some(Box::new(keep)),
        }
    }

    /// Those this computer keeps, in `held` while ro runs and on disk for the
    /// next start.
    pub fn of(sidecar: &'a Sidecar, held: &'a HeldRings) -> Self {
        let in_memory = *held.lock();
        let rings = in_memory.unwrap_or_else(|| {
            sidecar
                .rings()
                .ok()
                .flatten()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        });
        let turns = Self::new(rings, |rings| {
            // Not kept, the next start only asks some computers again.
            if let Ok(text) = serde_json::to_string(&rings) {
                let _ = sidecar.set_rings(&text);
            }
        });
        Self {
            held: Some(held),
            ..turns
        }
    }

    fn ring(&self, which: For) -> &Ring {
        self.rings.ring(which)
    }

    fn put(&mut self, which: For, ring: Ring) {
        if *self.ring(which) == ring {
            return;
        }
        match self.held {
            // The other kind of search may run beside this one: only this
            // one's ring is this one's to write.
            Some(held) => {
                let mut held = held.lock();
                let rings = held.get_or_insert(self.rings);
                *rings.ring_mut(which) = ring;
                self.rings = *rings;
            }
            None => *self.rings.ring_mut(which) = ring,
        }
        if let Some(keep) = &mut self.keep {
            keep(self.rings);
        }
    }
}

/// One search for the group's first computer: which address to ask next, and
/// when it is over.
///
/// The first computer as known now is asked for a link before anything else,
/// at each of its addresses, unless this device has one ([`Self::meet`]): also
/// at once when an answer named another one. A device that knows of a move thus
/// waits for no turn.
///
/// Then comes who is first, one address after another, each once. The places
/// known here for longer than a week go first, the one known
/// longest before the others, for [`LOOK_AT_KNOWN`]. That is only the fast
/// way: a thief who held the first computer for weeks can have planted some
/// that this device knew even longer. Then the search goes on round the ring
/// of all places from where the last one stopped ([`Ring`]), and this is what
/// the bound rests on: see the module's notes.
///
/// It is over when a first computer this device did not know of at the start
/// answered, or it went round, or the time is up ([`LOOK_FOR`]) and the ring
/// had its places ([`RING_AT_LEAST`]). The one this device already believes
/// is first does not end it: that one may be stolen, and its answer brings no
/// news. The link such a one gives is taken only when the search ends without
/// news.
pub(crate) struct Search<'s, 'k> {
    /// Known for long, the one known longest first.
    known: VecDeque<(DeviceId, Place)>,
    /// Every place, from where the last search stopped, with its turn.
    ring: VecDeque<(u64, DeviceId, Place)>,
    /// What is left of the addresses of the place whose turn it is, each with
    /// its number there.
    here: VecDeque<(usize, String)>,
    /// That place's turn, when it is asked on the ring.
    here_turn: Option<u64>,
    /// [`Ring::part`] as this search began.
    part: Option<(u64, usize)>,
    /// Addresses asked who is first, whichever places name them.
    asked: HashSet<String>,
    /// The computer whose last answer was good: the exchange asks it.
    called: Option<DeviceId>,
    /// Addresses the first computer of now was asked at for a link.
    met: HashSet<String>,
    /// The first computer, once it answered that.
    answered: Option<DeviceId>,
    /// The address that brought the news of the first computer of now.
    brought: Option<String>,
    /// Places asked on the ring.
    on_ring: usize,
    /// The ring goes before the known ones, until it had its places.
    ring_first: bool,
    turns: &'s mut Turns<'k>,
    which: For,
    known_until: Duration,
    until: Duration,
    news: bool,
    link: Option<(DeviceId, PairingLink, i64)>,
}

impl<'s, 'k> Search<'s, 'k> {
    /// Over the computers of `places` but `called`, the one this device
    /// calls and just heard. Only that one's own place is passed: an address
    /// it names may be another's.
    pub(crate) fn new(
        places: &Places,
        called: Option<&str>,
        turns: &'s mut Turns<'k>,
        which: For,
        clock: &dyn Clock,
    ) -> Self {
        let now = clock_secs(clock);
        let mut ring: Vec<(u64, DeviceId, Place)> = places
            .clone()
            .numbered()
            .0
            .into_iter()
            .filter(|(text, _)| Some(text.as_str()) != called)
            .filter_map(|(text, place)| Some((place.turn?, DeviceId::new(text).ok()?, place)))
            .collect();
        ring.sort_by_key(|(turn, _, _)| *turn);
        let mut known: Vec<(DeviceId, Place)> = ring
            .iter()
            .filter(|(_, _, place)| known_for_long(place, now))
            .map(|(_, computer, place)| (computer.clone(), place.clone()))
            .collect();
        known.sort_by_key(|(_, place)| (place.since, place.turn));
        let mut at = *turns.ring(which);
        let passed = ring.partition_point(|(turn, _, _)| *turn <= at.after);
        ring.rotate_left(passed);
        let ring_first = at.owed;
        // Kept now: this search may be cut short among the known ones.
        at.owed = at.owed || !known.is_empty();
        turns.put(which, at);
        Self {
            known: known.into(),
            ring: ring.into(),
            here: VecDeque::new(),
            here_turn: None,
            part: at.part,
            asked: HashSet::new(),
            called: called.and_then(|called| DeviceId::new(called).ok()),
            met: HashSet::new(),
            answered: None,
            brought: None,
            on_ring: 0,
            ring_first,
            turns,
            which,
            known_until: clock.mono().saturating_add(LOOK_AT_KNOWN),
            until: clock.mono().saturating_add(LOOK_FOR),
            news: false,
            link: None,
        }
    }

    /// Where to ask `first`, the first computer as known now, for a link next:
    /// each address of its `place`, then the one that brought the news of it,
    /// each once. None when it has answered, or its last exchange was good.
    pub(crate) fn meet(&mut self, first: &DeviceId, place: &Place) -> Option<String> {
        if self.called.as_ref() == Some(first) || self.answered.as_ref() == Some(first) {
            return None;
        }
        let mut addresses = place.addresses();
        addresses.extend(self.brought.clone());
        addresses.into_iter().find(|at| self.met.insert(at.clone()))
    }

    /// Where to ask who is first now. None when the search is over.
    pub(crate) fn next(&mut self, clock: &dyn Clock) -> Option<String> {
        if self.here.is_empty() {
            self.here_turn = None;
            let addresses = self.next_in_turn(clock.mono())?;
            self.asked
                .extend(addresses.iter().map(|(_, at)| at.clone()));
            self.here = addresses.into();
        }
        let (n, address) = self.here.pop_front()?;
        if let Some(turn) = self.here_turn {
            if self.here.is_empty() {
                self.stand_after(turn);
            } else {
                let mut at = *self.turns.ring(self.which);
                at.part = Some((turn, n + 1));
                self.turns.put(self.which, at);
            }
        }
        Some(address)
    }

    /// The addresses of `computer` that this search did not ask yet; none for
    /// the first computer once it answered.
    fn left_of(&self, computer: &DeviceId, place: &Place) -> Vec<(usize, String)> {
        if self.answered.as_ref() == Some(computer) {
            return Vec::new();
        }
        let addresses = place.addresses().into_iter().enumerate();
        addresses
            .filter(|(_, at)| !self.asked.contains(at))
            .collect()
    }

    /// [`Self::left_of`] for the place with `turn` on the ring: without those
    /// that the search before asked when it was cut short there.
    fn left_on_ring(&self, turn: u64, computer: &DeviceId, place: &Place) -> Vec<(usize, String)> {
        let mut left = self.left_of(computer, place);
        if let Some((_, asked)) = self.part.filter(|(at, _)| *at == turn) {
            left.retain(|(n, _)| *n >= asked);
        }
        left
    }

    fn next_in_turn(&mut self, now: Duration) -> Option<Vec<(usize, String)>> {
        self.pass_asked();
        let due = self.on_ring < RING_AT_LEAST && !self.ring.is_empty();
        if now < self.known_until && !(self.ring_first && due) {
            while let Some((computer, place)) = self.known.pop_front() {
                let addresses = self.left_of(&computer, &place);
                if !addresses.is_empty() {
                    return Some(addresses);
                }
            }
        }
        if !due && (now >= self.until || self.on_ring >= RING_AT_MOST) {
            return None;
        }
        let (turn, computer, place) = self.ring.pop_front()?;
        self.on_ring += 1;
        self.here_turn = Some(turn);
        Some(self.left_on_ring(turn, &computer, &place))
    }

    /// Goes past the places with no address left that this search did not ask.
    fn pass_asked(&mut self) {
        let mut passed = None;
        while let Some((turn, computer, place)) = self.ring.front() {
            if !self.left_on_ring(*turn, computer, place).is_empty() {
                break;
            }
            passed = Some(*turn);
            self.ring.pop_front();
        }
        if let Some(turn) = passed {
            self.stand_after(turn);
        }
    }

    /// The ring stands after `turn`.
    fn stand_after(&mut self, turn: u64) {
        let mut at = *self.turns.ring(self.which);
        (at.after, at.part) = (turn, None);
        at.owed = at.owed && self.on_ring < RING_AT_LEAST && !self.ring.is_empty();
        self.turns.put(self.which, at);
    }

    /// The answer from `address` brought a newer word on who is first: that
    /// one is asked for a link now, there too. A link given before is of one
    /// that is not first any more.
    fn brought_news(&mut self, address: &str) {
        self.news = true;
        self.link = None;
        self.answered = None;
        self.met.clear();
        self.brought = Some(address.to_owned());
    }

    /// The first computer of now, `first`, answered, with the link it gave.
    fn met_first(&mut self, first: &DeviceId, link: Option<(PairingLink, i64)>) {
        self.answered = Some(first.clone());
        self.link = link.map(|(link, offset)| (first.clone(), link, offset));
        if self.news {
            self.known.clear();
            self.ring.clear();
            self.here.clear();
        }
    }

    /// The link to the first computer, with its id and its time against this
    /// clock, once the search is over.
    fn link(self) -> Option<(DeviceId, PairingLink, i64)> {
        self.link
    }
}

/// What a device keeps between the answers of a search.
pub(crate) trait Seeker {
    /// The household as known now; None when the search is to stop.
    fn household(&mut self) -> Result<Option<Household>, HouseholdError>;
    /// Where `computer` was last known to listen.
    fn place(&mut self, computer: &DeviceId) -> Place;
    /// Keeps what an answer brought, asked as `as_of` knew it; the household
    /// after it, or None when the search is to stop.
    fn take(
        &mut self,
        as_of: &Household,
        heard: &mut Heard,
    ) -> Result<Option<Household>, HouseholdError>;
}

/// Runs one search for `seeker`: the link the first computer gave, with that
/// computer and its time against this clock.
pub(crate) fn search(
    seeker: &mut dyn Seeker,
    signer: &Signer,
    mut search: Search<'_, '_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Result<Option<(DeviceId, PairingLink, i64)>, HouseholdError> {
    let Some(mut household) = seeker.household()? else {
        return Ok(None);
    };
    loop {
        let first = household.first().filter(|first| *first != signer.id());
        let met = first.cloned().and_then(|first| {
            let place = seeker.place(&first);
            let address = search.meet(&first, &place)?;
            Some((first, address, place))
        });
        if let Some((first, address, place)) = met {
            let at = (address.as_str(), &place);
            let Some(mut heard) = ask(&household, signer, &first, at, clock, send) else {
                continue;
            };
            let Some(now) = seeker.take(&household, &mut heard)? else {
                return Ok(None);
            };
            household = now;
            if heard.root.is_some() {
                search.brought_news(&address);
            }
            if household.is_first(&first) {
                let link = heard.link.take().map(|link| (link, heard.offset_secs));
                search.met_first(&first, link);
            }
            continue;
        }
        let Some(address) = search.next(clock) else {
            break;
        };
        let Some(mut heard) = ask_who(&household, signer, &address, clock, send) else {
            continue;
        };
        let Some(now) = seeker.take(&household, &mut heard)? else {
            return Ok(None);
        };
        household = now;
        if heard.root.is_some() {
            search.brought_news(&address);
        }
    }
    Ok(search.link())
}

/// Asks the group's computers for the branch `key` owns, for a person who
/// typed the code of now ([`super::branch`]), and what they passed on of where
/// its first computers listen. Typed again, the search goes on
/// where it stopped.
pub(crate) fn find(
    household: &Household,
    signer: &Signer,
    places: &Places,
    key: &RecordKey,
    turns: &mut Turns<'_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<(Root, Vec<Record>)> {
    let mut search = Search::new(places, None, turns, For::Code, clock);
    while let Some(address) = search.next(clock) {
        let Some(heard) = ask_who(household, signer, &address, clock, send) else {
            continue;
        };
        let theirs = heard.root.or(heard.rival);
        if let Some(root) = theirs.filter(|root| super::branch::owns(key, root)) {
            return Some((root, heard.records));
        }
    }
    None
}

/// This computer, as it searches.
struct ThisComputer<'a> {
    sidecar: &'a Sidecar,
    own: &'a DeviceId,
    now: i64,
}

impl Seeker for ThisComputer<'_> {
    fn household(&mut self) -> Result<Option<Household>, HouseholdError> {
        Ok(Some(super::read(self.sidecar)?))
    }

    fn place(&mut self, computer: &DeviceId) -> Place {
        let mut places = Places::read(self.sidecar);
        places.0.remove(computer.as_str()).unwrap_or_default()
    }

    fn take(
        &mut self,
        as_of: &Household,
        heard: &mut Heard,
    ) -> Result<Option<Household>, HouseholdError> {
        let sidecar = self.sidecar;
        let Some(_open) = share_gate(sidecar) else {
            return Ok(None);
        };
        // The group may have changed while it was asked.
        if sidecar.household_root()? != as_of.trust().root {
            return Ok(None);
        }
        if let Some(rival) = &heard.rival {
            super::branch::note(sidecar, rival)?;
        }
        let mut household = super::read(sidecar)?;
        let root = heard
            .root
            .clone()
            .or_else(|| household.trust().root.clone())
            .ok_or(HouseholdError::Unreadable)?;
        let records = std::mem::take(&mut heard.records);
        Places::tell(sidecar, &root, &records, self.own, self.now)?;
        let (_, merged) = household.learn(&root, records);
        sidecar.take_household(Some(&root), &merged.kept, &merged.dropped)?;
        super::apply_removals(sidecar, &household)?;
        super::noted(sidecar, &household, self.own, self.now, false)?;
        Ok(Some(household))
    }
}

/// Looks for the first computer from this computer: asks the others, and the
/// one it calls when that one's last answer was none ([`Search`]). What it
/// hears is kept: who is first, whether this computer stays, another branch,
/// and its new link. True when it linked anew. `turns`: [`Turns::of`] this
/// computer.
pub fn look(
    sidecar: &Sidecar,
    turns: &mut Turns<'_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let called = sidecar
        .kept_links()?
        .into_iter()
        .filter(|kept| super::Reach::parse(&kept.state) == super::Reach::Ok)
        .find_map(|kept| kept.member);
    let household = super::read(sidecar)?;
    if household.trust().root.is_none() || household.left(&own) {
        return Ok(false);
    }
    let signer = Signer::of(sidecar.record_key()?);
    let mut this = ThisComputer {
        sidecar,
        own: &own,
        now: clock_secs(clock),
    };
    // Asked with no gate held: a slow answer holds up nothing.
    let asked = Search::new(
        &Places::read(sidecar),
        called.as_deref(),
        turns,
        For::Look,
        clock,
    );
    let Some((computer, link, offset_secs)) = search(&mut this, &signer, asked, clock, send)?
    else {
        return Ok(false);
    };
    let Some(_open) = share_gate(sidecar) else {
        return Ok(false);
    };
    if !super::read(sidecar)?.is_first(&computer) {
        return Ok(false);
    }
    sidecar.replace_links(&link, computer.as_str(), clock_secs(clock))?;
    sidecar.note_link(
        &link.mac_id,
        Some(computer.as_str()),
        super::Reach::Unreachable.as_str(),
        None,
        offset_secs,
    )?;
    Ok(true)
}

/// Whether this computer should look for the first computer now, whatever
/// the time ([`LOOK_EVERY`]): the computer it calls did not answer, or is
/// not the first one.
pub fn must_look(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let Some(root) = sidecar.household_root()? else {
        return Ok(false);
    };
    if *root.first() == own {
        return Ok(false);
    }
    Ok(!sidecar.kept_links()?.iter().any(|kept| {
        kept.member.as_deref() == Some(root.first().as_str())
            && super::Reach::parse(&kept.state) == super::Reach::Ok
    }))
}

/// Whether this computer looks for its group's first computer: it knows that
/// another one than the one it is linked to is first now, sends that one
/// nothing more, and has no link to the new one yet.
pub fn looks_for_first(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    if super::first::out(sidecar)?.is_some() {
        return Ok(false);
    }
    for kept in sidecar.kept_links()? {
        if super::cut_off(sidecar, &kept)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether devices that hold no link to this computer may ask it: it became
/// the first one after another, and keeps other devices.
pub fn awaits_devices(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    Ok(sidecar
        .household_root()?
        .is_some_and(|root| root.moved() && *root.first() == own))
}

/// [`tell`] over the tailnet.
pub fn tell_over_the_net(sidecar: &Sidecar, kept: &KeptLink) -> Result<bool, HouseholdError> {
    tell(sidecar, kept, &mut |body, offset_secs| {
        crate::client::Connection::by_their_clock(&kept.link, offset_secs).exchange(
            "POST",
            wire::HOUSEHOLD_PATH,
            body,
        )
    })
}

/// Tells the computer that was first, over the link this one had to it, who
/// is first now: once, best effort. It proves itself, so that computer
/// need trust nobody.
pub fn tell(
    sidecar: &Sidecar,
    kept: &KeptLink,
    send: &mut super::Sender<'_>,
) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let body = wire::encode(&HouseholdRequest {
        charter: sidecar.household_root()?,
        ..HouseholdRequest::bare(&kept.link.device_id, &own)
    })
    .map_err(|_| HouseholdError::Unreadable)?;
    Ok(send(&body, kept.offset_secs).is_ok())
}

/// The records `household` keeps, as the phone's file holds them.
pub(crate) fn values(household: &Household) -> Vec<Value> {
    household
        .records()
        .filter_map(|record| serde_json::to_value(record).ok())
        .collect()
}

#[cfg(test)]
mod tests;

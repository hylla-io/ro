//! How a device finds its group's first computer after it changed, with no
//! new link by its person.
//!
//! A device calls one computer: the one it was linked to. When another
//! computer becomes the first one ([`super::first`]), that link leads to the
//! wrong place, and the computer that was first may be stolen, asleep or
//! unwilling to say so. So a device keeps where each computer of its group
//! said it listens ([`Places`]) and asks them itself ([`ask`]): when its
//! own computer does not answer, when it heard that another one is first,
//! and now and then all the same.
//!
//! The two hold no secret together, and none that the old first computer
//! made may be used: it knows them all. They prove themselves by their
//! record keys, which are their ids: the one who asks signs its question,
//! the one who answers signs its answer over the question's nonce. The
//! answer carries who is first, which proves itself whoever sends it
//! ([`hushall::Root`]), and that computer's own records about the asker.
//! When the first computer answers and its person kept the asker, both make
//! a new link secret from two fresh halves, signed with the rest
//! ([`hushall_auth::Agreement`]).
//!
//! Only a member the person kept gets a link. A device the group admitted or
//! removed learns where it stands and the first computer's name and places.
//! Any other device that knows the group's id learns who is first, by id, and
//! nothing else.
//!
//! No computer's word ends a search by itself but that of a first computer
//! this device did not know of ([`Search`]): a stolen one answers here that it
//! is still first, and goes on saying so.
//!
//! A stolen first computer writes who belongs, so it can add any number of
//! computers that never answer, let them leave, and remove or admit again the
//! honest one, in any order. The search does not rest on what it writes:
//!
//! - [`Places`] is this device's own table. A place enters it once, at the end,
//!   and nothing the first computer of now or any member says takes it out or
//!   moves it. It holds [`MAX_PLACES`]; past that a new one is not taken.
//! - Each look goes on round the table from where the last one stopped
//!   ([`Ring`]), which is kept on disk. It puts at least [`RING_AT_LEAST`]
//!   questions there, however slowly others answer, or goes round once.
//!
//! So between two questions to one computer there are at most
//! [`MAX_PLACES`] - 1 others on the ring, and each is asked at least once in
//! any [`LOOKS_AT_MOST`] looks that ran to their end. A look that was cut short
//! puts fewer; the next one then begins with the ring.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::IpAddr;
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
use crate::wire::{self, HouseholdRequest, RelinkAnswer, RelinkAsk, RelinkLink};

/// The label of what the two sides sign; part of the wire.
const LABEL: &str = "ro-sync relink v1";
/// The label of the link secret the two derive; part of the wire.
const SECRET_LABEL: &str = "ro-sync relink secret v1";
/// Strings one computer may say it listens at.
pub const MAX_LISTEN: usize = 8;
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
/// Questions one look puts on the ring at most.
pub const RING_AT_MOST: usize = 24;
/// Questions one look puts on the ring at least, unless it went round: as
/// many as fit after [`LOOK_AT_KNOWN`] when each takes ten seconds, the most a
/// question and a second one by the other's clock take. They count, not the
/// time: a clock that jumps takes none away.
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
}

/// Where the group's computers were last known to listen, by id. Kept apart
/// from the records, which the first computer writes: this table only this
/// device changes. A place goes only when this device's person removes that
/// computer here, when a *new* first computer's first whole answer came
/// ([`Self::noted`]), or with the whole table, when this device leaves its
/// group or starts over.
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
    /// is or was first still has the places kept free for it.
    pub fn updated(&self, household: &Household, own: &DeviceId, now: i64) -> Self {
        let mut places = self.clone().numbered();
        let root = household.trust().root.as_ref();
        for device in household.devices() {
            if device.id == *own || !super::is_computer(&device) {
                continue;
            }
            let listen: Vec<String> = device
                .listen
                .iter()
                .filter(|text| read_place(text).is_some())
                .take(MAX_LISTEN)
                .cloned()
                .collect();
            if listen.is_empty() {
                continue;
            }
            let name = device.shown_name().map(str::to_owned);
            let id = device.id.to_string();
            if let Some(held) = places.0.get_mut(&id) {
                (held.name, held.listen) = (name, listen);
                continue;
            }
            let place = Place {
                name,
                listen,
                since: Some(now),
                turn: None,
            };
            places.add(
                id,
                place,
                root.is_some_and(|root| root.was_first(&device.id)),
            );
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
    /// The first such answer after another computer became first ends the
    /// places of devices that do not stand under it: the one before it may
    /// have added them. `settled` keeps for which time as the first
    /// ([`Root::run`]) that was done, so no later answer of the same computer
    /// takes a place away.
    ///
    /// Two kinds stay all the same, since the move itself may be a thief's,
    /// with an old code ([`super::branch`]): each that was first at any time,
    /// and the few this device knew longest, when that is longer than a week.
    pub(crate) fn noted(
        &self,
        household: &Household,
        own: &DeviceId,
        now: i64,
        settled: &mut Option<String>,
        from_first: bool,
    ) -> Self {
        let mut places = self.clone();
        let root = household.trust().root.as_ref().filter(|root| {
            from_first
                && household.is_member(own)
                && !root.run().is_empty()
                && settled.as_deref() != Some(root.run())
        });
        if let Some(root) = root {
            *settled = Some(root.run().to_owned());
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
        let before = sidecar.places_settled()?;
        let mut settled = before.clone();
        let next = held.noted(household, own, now, &mut settled, from_first);
        if next == held && settled == before {
            return Ok(());
        }
        sidecar.atomically(|| {
            next.keep(sidecar)?;
            settled
                .as_deref()
                .map_or(Ok(()), |run| sidecar.set_places_settled(run))
        })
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

/// One listen text: a tailnet address or a MagicDNS name.
enum At {
    Ip(IpAddr),
    Host(String),
}

fn read_place(text: &str) -> Option<At> {
    if let Ok(ip) = text.parse::<IpAddr>() {
        return crate::tailnet::is_tailnet(ip).then_some(At::Ip(ip));
    }
    crate::tailnet::is_magicdns_name(text).then(|| At::Host(text.to_owned()))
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

/// The link to a computer at `place`, with `device_id` and `secret`.
fn link_to(place: &Place, mac_id: &str, device_id: &str, secret: &[u8]) -> Option<PairingLink> {
    let (mut ips, mut host) = (Vec::new(), None);
    for text in &place.listen {
        match read_place(text)? {
            At::Ip(ip) => ips.push(ip),
            At::Host(name) => host = Some(name),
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

/// Sends one question to a computer: the place it listens at and the body;
/// its answer.
pub type AskSender<'a> = dyn FnMut(&Place, &[u8]) -> Result<Vec<u8>, SyncError> + 'a;

/// [`AskSender`] over the tailnet.
pub fn send(place: &Place, body: &[u8]) -> Result<Vec<u8>, SyncError> {
    // The link carries only where to connect: the question proves itself.
    let link = link_to(place, "relink", "relink", &[0; crate::auth::SECRET_BYTES])
        .ok_or(SyncError::Unreachable)?;
    crate::client::ask_unlinked(&link, wire::RELINK_PATH, body)
}

fn ask_parts<'a>(root: &'a Root, ask: &'a RelinkAsk, at: &'a [u8; 8]) -> [&'a [u8]; 7] {
    [
        b"ask",
        root.id().as_bytes(),
        ask.member.as_bytes(),
        ask.to.as_bytes(),
        ask.half.as_bytes(),
        at,
        ask.nonce.as_bytes(),
    ]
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
    ask: &RelinkAsk,
    link: &RelinkLink,
) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let theirs = crate::auth::unb64(theirs)?;
    agreement.secret(
        &theirs,
        SECRET_LABEL,
        &[
            root.id().as_bytes(),
            ask.member.as_bytes(),
            ask.to.as_bytes(),
            ask.half.as_bytes(),
            link.half.as_bytes(),
            ask.nonce.as_bytes(),
            link.device_id.as_bytes(),
            link.mac_id.as_bytes(),
        ],
    )
}

/// Answers one question from a device that proved nothing but its key; None
/// for one that is not from this group or not to this computer. `fresh` is
/// asked once, when the question proved its asker, with the asker and the
/// question's signature and time: whether it was not seen before, and the
/// asker has not asked too often ([`AskLimit`]).
///
/// The asker is checked before anything of the group is read, and then only
/// what is kept of the asker and of this computer: a stranger, or a device
/// that was removed, costs little however large the group is.
pub fn answer(
    sidecar: &Sidecar,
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
    let asker = id(&ask.member)?;
    let at = ask.at.to_be_bytes();
    let proven = asker
        .key()
        .is_some_and(|key| key.stated(LABEL, &ask_parts(&root, &ask, &at), &ask.proof));
    if !proven || ask.to != signer.id().as_str() || asker == *signer.id() {
        return Ok(None);
    }
    if !fresh(&asker, &ask.proof, ask.at) {
        return Ok(None);
    }
    let (mut records, mut link) = (Vec::new(), None);
    if crate::auth::timestamp_fresh(ask.at, now) && root.first() == signer.id() {
        let household = known_of(sidecar, signer.id(), &asker)?;
        if household.was_admitted(&asker) || household.is_removed(&asker) {
            records = about(&household, signer.id(), &asker);
        }
        if household.is_member(&asker) {
            link = new_link(sidecar, &household, &root, &ask, &asker, now)?;
        }
    }
    let time = now.to_be_bytes();
    let proof = signer.state(
        LABEL,
        &answer_parts(&root, &ask.nonce, &ask.member, &time, link.as_ref()),
    );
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

/// Questions one asker may put in a minute: a device that looks each minute
/// puts at most two to one computer (the second by its clock).
const MAX_ASKS_A_MINUTE: u32 = 20;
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
    asked: u32,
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
    ask: &RelinkAsk,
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
    let Some(secret) = secret_of(root, agreement, &ask.half, ask, &link) else {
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
    /// Its records about this device, when it is the first computer.
    pub records: Vec<Record>,
    /// The new link to it, when it is the first computer and keeps this
    /// device.
    pub link: Option<PairingLink>,
    /// Its time against this clock, in seconds.
    pub offset_secs: i64,
}

/// Asks `computer`, at `place`, who is first, as `household`'s member that
/// signs with `signer`. None when it did not answer, or not as it should.
pub fn ask(
    household: &Household,
    signer: &Signer,
    computer: &DeviceId,
    place: &Place,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<Heard> {
    let root = household.trust().root.as_ref()?;
    let mut offset = 0;
    let began = clock.mono();
    for _ in 0..2 {
        let agreement = Agreement::new().ok()?;
        let at = clock_secs(clock).saturating_add(offset);
        let mut asked = RelinkAsk {
            wire: wire::WIRE_VERSION,
            member: signer.id().to_string(),
            to: computer.to_string(),
            half: crate::auth::b64(agreement.half()),
            at,
            nonce: crate::auth::new_id().ok()?,
            proof: String::new(),
        };
        asked.proof = signer.state(LABEL, &ask_parts(root, &asked, &at.to_be_bytes()));
        let reply = send(place, &wire::encode(&asked).ok()?).ok()?;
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
            &reply.proof,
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
                let secret = secret_of(root, agreement, &given.half, &asked, given)?;
                link_to(place, &given.mac_id, &given.device_id, &secret)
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
    keep: Option<Box<dyn FnMut(Rings) + 'a>>,
}

impl<'a> Turns<'a> {
    pub fn new(rings: Rings, keep: impl FnMut(Rings) + 'a) -> Self {
        Self {
            rings,
            keep: Some(Box::new(keep)),
        }
    }

    /// Those this computer keeps.
    pub fn of(sidecar: &'a Sidecar) -> Self {
        let rings = sidecar
            .rings()
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self::new(rings, |rings| {
            // Not kept, the next look only asks some computers again.
            if let Ok(text) = serde_json::to_string(&rings) {
                let _ = sidecar.set_rings(&text);
            }
        })
    }

    fn ring(&mut self, which: For) -> &mut Ring {
        match which {
            For::Look => &mut self.rings.look,
            For::Code => &mut self.rings.code,
        }
    }

    fn put(&mut self, which: For, ring: Ring) {
        if *self.ring(which) == ring {
            return;
        }
        *self.ring(which) = ring;
        if let Some(keep) = &mut self.keep {
            keep(self.rings);
        }
    }
}

/// One search for the group's first computer: whom to ask next, and when it
/// is over.
///
/// The computers known here for longer than a week go first, the one known
/// longest before the others, for [`LOOK_AT_KNOWN`]. That is only the fast
/// way: a thief who held the first computer for weeks can have planted some
/// that this device knew even longer. Then the search goes on round the ring
/// of all places from where the last one stopped ([`Ring`]), and this is what
/// the bound rests on: see the module's notes.
///
/// It is over when a first computer this device did not know of at the start
/// answered, or it went round, or the time is up ([`LOOK_FOR`]) and the ring
/// had its questions ([`RING_AT_LEAST`]). The one this device already believes
/// is first does not end it: that one may be stolen, and its answer brings no
/// news. The link such a one gives is taken only when the search ends without
/// news.
pub(crate) struct Search<'s, 'k> {
    /// Known for long, the one known longest first.
    known: VecDeque<(DeviceId, Place)>,
    /// Every place, from where the last search stopped, with its turn.
    ring: VecDeque<(u64, DeviceId, Place)>,
    asked: HashSet<DeviceId>,
    /// Questions put on the ring.
    on_ring: usize,
    /// The ring goes before the known ones, until it had its questions.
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
    /// calls and just heard.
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
            asked: HashSet::new(),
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

    /// Whom to ask now, with `first` the first computer as known now: that
    /// one before any other, once. None when the search is over.
    pub(crate) fn next(
        &mut self,
        first: Option<&DeviceId>,
        clock: &dyn Clock,
    ) -> Option<(DeviceId, Place)> {
        let now = clock.mono();
        let next = self
            .first_unasked(first)
            .or_else(|| self.next_in_turn(now))?;
        self.asked.insert(next.0.clone());
        Some(next)
    }

    /// The first computer, when it has a place and was not asked yet.
    fn first_unasked(&self, first: Option<&DeviceId>) -> Option<(DeviceId, Place)> {
        let first = first.filter(|first| !self.asked.contains(first))?;
        self.ring
            .iter()
            .find(|(_, computer, _)| computer == first)
            .map(|(_, computer, place)| (computer.clone(), place.clone()))
    }

    fn next_in_turn(&mut self, now: Duration) -> Option<(DeviceId, Place)> {
        self.pass_asked();
        let due = self.on_ring < RING_AT_LEAST && !self.ring.is_empty();
        if now < self.known_until && !(self.ring_first && due) {
            while let Some(known) = self.known.pop_front() {
                if !self.asked.contains(&known.0) {
                    return Some(known);
                }
            }
        }
        if !due && (now >= self.until || self.on_ring >= RING_AT_MOST) {
            return None;
        }
        let (turn, computer, place) = self.ring.pop_front()?;
        self.on_ring += 1;
        self.stand_after(turn);
        Some((computer, place))
    }

    /// Goes past the places this search asked already.
    fn pass_asked(&mut self) {
        let mut passed = None;
        while let Some((turn, computer, _)) = self.ring.front() {
            if !self.asked.contains(computer) {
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
        at.after = turn;
        at.owed = at.owed && self.on_ring < RING_AT_LEAST && !self.ring.is_empty();
        self.turns.put(self.which, at);
    }

    /// Takes in that `computer` answered, with `news` when it brought a newer
    /// word on who is first, `is_first` when it is that one now, and the link
    /// it gave.
    fn heard(
        &mut self,
        computer: &DeviceId,
        (news, is_first): (bool, bool),
        link: Option<(PairingLink, i64)>,
    ) {
        if news {
            self.news = true;
            // Given by one that is not first any more.
            self.link = None;
        }
        if let Some((link, offset)) = link {
            self.link = Some((computer.clone(), link, offset));
        }
        if self.news && is_first {
            self.known.clear();
            self.ring.clear();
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
    while let Some((computer, place)) = search.next(household.first(), clock) {
        let Some(mut heard) = ask(&household, signer, &computer, &place, clock, send) else {
            continue;
        };
        let Some(now) = seeker.take(&household, &mut heard)? else {
            return Ok(None);
        };
        household = now;
        let link = heard.link.take().map(|link| (link, heard.offset_secs));
        let is_first = household.is_first(&computer);
        search.heard(&computer, (heard.root.is_some(), is_first), link);
    }
    Ok(search.link())
}

/// Asks the group's computers for the branch `key` owns, for a person who
/// typed the code of now ([`super::branch`]). Typed again, the search goes on
/// where it stopped.
pub(crate) fn find(
    household: &Household,
    signer: &Signer,
    places: &Places,
    key: &RecordKey,
    turns: &mut Turns<'_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<Root> {
    let mut search = Search::new(places, None, turns, For::Code, clock);
    while let Some((computer, place)) = search.next(household.first(), clock) {
        let heard = ask(household, signer, &computer, &place, clock, send);
        let theirs = heard.and_then(|heard| heard.root.or(heard.rival));
        if let Some(root) = theirs.filter(|root| super::branch::owns(key, root)) {
            return Some(root);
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
        let (_, merged) = household.learn(&root, std::mem::take(&mut heard.records));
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

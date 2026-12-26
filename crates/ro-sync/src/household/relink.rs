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

use std::collections::{BTreeMap, HashMap, VecDeque};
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
use crate::sidecar::{KeptLink, Sidecar};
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
/// Computers of the others asked in one look at most.
pub const MAX_SAMPLED: usize = 24;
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
}

/// Where the group's computers were last known to listen, by id. Kept apart
/// from the records: once another computer is first, the records that said
/// so count for nothing until the first computer's own word comes.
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
    /// The computers of `household` that say where they listen, but for
    /// `own`; and the ones known before that it no longer says anything of,
    /// until they leave by themselves. One the first computer removed stays:
    /// a stolen first computer may have removed the very one that takes the
    /// group back. When there is no room, a new one is not taken: none known
    /// before goes for it.
    ///
    /// `whole`: `household` holds all the first computer says of who belongs,
    /// as after an exchange. Then, once the group moved, a computer the new
    /// first one never admitted goes: the one before it may have added it.
    /// Two kinds stay, since the move itself may be a thief's, with an old
    /// code ([`super::branch`]): each that was first at any time, and the few
    /// this device knew longest, when that is longer than a week.
    pub fn updated(&self, household: &Household, own: &DeviceId, now: i64, whole: bool) -> Self {
        let mut places = self.clone();
        places
            .0
            .retain(|text, _| DeviceId::new(text.as_str()).is_ok_and(|id| !household.left(&id)));
        let root = household.trust().root.as_ref();
        if let Some(root) = root.filter(|root| whole && root.moved() && household.is_member(own)) {
            let mut longest: Vec<(Option<i64>, String)> = places
                .0
                .iter()
                .filter(|(_, place)| known_for_long(place, now))
                .map(|(text, place)| (place.since, text.clone()))
                .collect();
            longest.sort();
            longest.truncate(KNOWN_LONGEST);
            places.0.retain(|text, _| {
                longest.iter().any(|(_, held)| held == text)
                    || DeviceId::new(text.as_str())
                        .is_ok_and(|id| household.was_admitted(&id) || root.was_first(&id))
            });
        }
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
            match places.0.get_mut(&id) {
                Some(held) => (held.name, held.listen) = (name, listen),
                // The first computer always has a place: the one known for the
                // shortest time goes for it.
                None => {
                    if places.0.len() >= hushall::MAX_MEMBERS {
                        if !household.is_first(&device.id) {
                            continue;
                        }
                        let newest = places.0.iter().max_by_key(|(_, place)| place.since);
                        if let Some(newest) = newest.map(|(id, _)| id.clone()) {
                            places.0.remove(&newest);
                        }
                    }
                    let since = Some(now);
                    places.0.insert(
                        id,
                        Place {
                            name,
                            listen,
                            since,
                        },
                    );
                }
            }
        }
        places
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

    /// Keeps where `household`'s computers listen, when that changed.
    pub(crate) fn note(
        sidecar: &Sidecar,
        household: &Household,
        own: &DeviceId,
        now: i64,
        whole: bool,
    ) -> Result<(), crate::sidecar::SidecarError> {
        let held = Self::read(sidecar);
        let next = held.updated(household, own, now, whole);
        if next != held {
            if let Ok(text) = serde_json::to_string(&next) {
                sidecar.set_places(&text)?;
            }
        }
        Ok(())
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

/// Whose turn it is among the computers one look cannot all ask: the look in
/// which each was asked last. The caller keeps it from one look to the next,
/// in memory alone.
#[derive(Clone, Debug, Default)]
pub struct Turns {
    look: u64,
    asked: HashMap<DeviceId, u64>,
}

/// One search for the group's first computer: whom to ask next, and when it
/// is over.
///
/// The computers known here for longer than a week go first, the one known
/// longest before the others, for [`LOOK_AT_KNOWN`]: a stolen first computer
/// can add many that answer slowly or never, and cannot make this device have
/// known them longer. Then the rest, [`MAX_SAMPLED`] at most: those asked
/// longest ago first ([`Turns`]), in an order drawn anew each time among
/// equals. So each computer is asked again and again, whatever the others do:
/// with N computers, at least once in N / 6 looks when every one takes all
/// its time, and in N / [`MAX_SAMPLED`] when they answer within two seconds.
///
/// It is over when a first computer this device did not know of at the start
/// answered, or everyone whose turn it is was asked, or the time is up
/// ([`LOOK_FOR`]). The one this device already believes is first does not end
/// it: that one may be stolen, and its answer brings no news. The link such a
/// one gives is taken only when the search ends without news.
pub(crate) struct Search<'a> {
    /// Known for long, the one known longest first.
    known: VecDeque<(DeviceId, Place)>,
    others: Vec<(DeviceId, Place)>,
    sampled: usize,
    turns: &'a mut Turns,
    known_until: Duration,
    until: Duration,
    news: bool,
    link: Option<(DeviceId, PairingLink, i64)>,
}

impl<'a> Search<'a> {
    /// Over the computers of `places` but `called`, the one this device
    /// calls and just heard.
    pub(crate) fn new(
        places: &Places,
        called: Option<&str>,
        turns: &'a mut Turns,
        clock: &dyn Clock,
    ) -> Self {
        let now = clock_secs(clock);
        let computers: Vec<(DeviceId, Place)> = places
            .0
            .iter()
            .filter(|(text, _)| Some(text.as_str()) != called)
            .filter_map(|(text, place)| Some((DeviceId::new(text.as_str()).ok()?, place.clone())))
            .collect();
        turns.look += 1;
        turns
            .asked
            .retain(|computer, _| places.0.contains_key(computer.as_str()));
        let (mut known, others): (Vec<_>, Vec<_>) = computers
            .into_iter()
            .partition(|(_, place)| known_for_long(place, now));
        known.sort_by_key(|(_, place)| place.since);
        let mut search = Self {
            known: known.into(),
            others: Vec::new(),
            sampled: 0,
            turns,
            known_until: clock.mono().saturating_add(LOOK_AT_KNOWN),
            until: clock.mono().saturating_add(LOOK_FOR),
            news: false,
            link: None,
        };
        search.wait_in_turn(others);
        search
    }

    /// Puts `more` among the others, all in the order of their turns.
    fn wait_in_turn(&mut self, more: impl IntoIterator<Item = (DeviceId, Place)>) {
        self.others.extend(more);
        let asked = &self.turns.asked;
        self.others.sort_by_cached_key(|(computer, _)| {
            let draw = hushall_auth::random_bytes().map_or(0, u64::from_le_bytes);
            (asked.get(computer).copied().unwrap_or(0), draw)
        });
    }

    /// Whom to ask now, with `first` the first computer as known now: that
    /// one before any other, once. None when the search is over.
    pub(crate) fn next(
        &mut self,
        first: Option<&DeviceId>,
        clock: &dyn Clock,
    ) -> Option<(DeviceId, Place)> {
        let now = clock.mono();
        if now >= self.until {
            return None;
        }
        let is_first = |(computer, _): &(DeviceId, Place)| Some(computer) == first;
        let next = if let Some(at) = self.known.iter().position(is_first) {
            self.known.remove(at)
        } else if let Some(at) = self.others.iter().position(is_first) {
            Some(self.others.remove(at))
        } else if now < self.known_until && !self.known.is_empty() {
            self.known.pop_front()
        } else {
            // Those known for long that got no turn wait with the others.
            if !self.known.is_empty() {
                let left = std::mem::take(&mut self.known);
                self.wait_in_turn(left);
            }
            self.sampled += 1;
            (self.sampled <= MAX_SAMPLED && !self.others.is_empty()).then(|| self.others.remove(0))
        };
        if let Some((computer, _)) = &next {
            self.turns.asked.insert(computer.clone(), self.turns.look);
        }
        next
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
            self.others.clear();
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
    mut search: Search<'_>,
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
/// typed the code of now ([`super::branch`]).
pub(crate) fn find(
    household: &Household,
    signer: &Signer,
    places: &Places,
    key: &RecordKey,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Option<Root> {
    let mut turns = Turns::default();
    let mut search = Search::new(places, None, &mut turns, clock);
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
/// and its new link. True when it linked anew.
pub fn look(
    sidecar: &Sidecar,
    turns: &mut Turns,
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
    let asked = Search::new(&Places::read(sidecar), called.as_deref(), turns, clock);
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

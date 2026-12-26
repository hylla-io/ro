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
//! Only a member the person kept gets a link. Any other device that knows
//! the group learns at most who is first and that it is out.

use std::collections::BTreeMap;
use std::net::IpAddr;

use hushall::{Clock, DeviceField, DeviceId, Household, Key, Learned, Record, Root, Signer};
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
pub const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Where one computer was last known to listen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Tailnet addresses and one MagicDNS name, as text.
    #[serde(default)]
    pub listen: Vec<String>,
}

/// Where the group's computers were last known to listen, by id. Kept apart
/// from the records: once another computer is first, the records that said
/// so count for nothing until the first computer's own word comes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Places(pub BTreeMap<String, Place>);

impl Places {
    /// The computers of `household` that say where they listen, but for
    /// `own`; and the ones known before that it no longer says anything of,
    /// until they leave by themselves. One the first computer removed stays:
    /// a stolen first computer may have removed the very one that takes the
    /// group back.
    pub fn updated(&self, household: &Household, own: &DeviceId) -> Self {
        let mut places = self.clone();
        places
            .0
            .retain(|text, _| DeviceId::new(text.as_str()).is_ok_and(|id| !household.left(&id)));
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
            places.0.insert(
                device.id.to_string(),
                Place {
                    name: device.shown_name().map(str::to_owned),
                    listen,
                },
            );
        }
        // Never more than a group has members.
        while places.0.len() > hushall::MAX_MEMBERS {
            places.0.pop_first();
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
    ) -> Result<(), crate::sidecar::SidecarError> {
        let held = Self::read(sidecar);
        let now = held.updated(household, own);
        if now != held {
            if let Ok(text) = serde_json::to_string(&now) {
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
/// asked once for the question's signature and time, and says whether it was
/// not seen before.
pub fn answer(
    sidecar: &Sidecar,
    body: &[u8],
    now: i64,
    fresh: &mut dyn FnMut(&str, i64) -> bool,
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
    let in_time = crate::auth::timestamp_fresh(ask.at, now);
    if in_time && !fresh(&ask.proof, ask.at) {
        return Ok(None);
    }
    let (mut records, mut link) = (Vec::new(), None);
    if in_time && root.first() == signer.id() {
        let household = super::read(sidecar)?;
        records = about(&household, signer.id(), &asker);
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
            offset = reply.now.saturating_sub(clock_secs(clock));
            continue;
        }
        let mut held = root.clone();
        let news = held.learn(&reply.charter) == Learned::Newer;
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

/// Computers asked in one look at most: a stolen first computer can add
/// many that never answer.
pub const MAX_ASKED: usize = 8;

/// Who is asked in one look: the first computer, then others whose place is
/// known, picked at random, [`MAX_ASKED`] in all; never the one this device
/// calls (`called`).
pub fn whom(
    household: &Household,
    places: &Places,
    called: Option<&str>,
) -> Vec<(DeviceId, Place)> {
    let mut computers: Vec<(bool, u64, DeviceId, Place)> = places
        .0
        .iter()
        .filter(|(text, _)| Some(text.as_str()) != called)
        .filter_map(|(text, place)| {
            let computer = DeviceId::new(text.as_str()).ok()?;
            let turn = hushall_auth::random_bytes().map_or(0, u64::from_le_bytes);
            Some((
                !household.is_first(&computer),
                turn,
                computer,
                place.clone(),
            ))
        })
        .collect();
    computers.sort_by_key(|(other, turn, ..)| (*other, *turn));
    computers.truncate(MAX_ASKED);
    computers
        .into_iter()
        .map(|(_, _, computer, place)| (computer, place))
        .collect()
}

/// Looks for the first computer from this computer, unless it is that one
/// by the group it knows and nobody says otherwise: asks each other
/// computer, and the one it calls when that one's last answer was none,
/// until the first one answers. What it hears is kept: who is
/// first, whether this computer stays, and its new link. True when it
/// linked anew.
pub fn look(
    sidecar: &Sidecar,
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
    for (computer, place) in whom(&household, &Places::read(sidecar), called.as_deref()) {
        // Asked with no gate held: a slow answer holds up nothing.
        let now = super::read(sidecar)?;
        let Some(heard) = ask(&now, &signer, &computer, &place, clock, send) else {
            continue;
        };
        let Some(_open) = share_gate(sidecar) else {
            return Ok(false);
        };
        // The group may have changed while it was asked.
        if sidecar.household_root()? != now.trust().root {
            return Ok(false);
        }
        let mut household = super::read(sidecar)?;
        let root = heard
            .root
            .or_else(|| household.trust().root.clone())
            .ok_or(HouseholdError::Unreadable)?;
        let (_, merged) = household.learn(&root, heard.records);
        sidecar.take_household(Some(&root), &merged.kept, &merged.dropped)?;
        super::apply_removals(sidecar, &household)?;
        if let Some(link) = heard.link {
            sidecar.replace_links(&link, computer.as_str(), clock_secs(clock))?;
            sidecar.note_link(
                &link.mac_id,
                Some(computer.as_str()),
                super::Reach::Unreachable.as_str(),
                None,
                heard.offset_secs,
            )?;
            return Ok(true);
        }
        if household.is_first(&computer) {
            return Ok(false);
        }
    }
    Ok(false)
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

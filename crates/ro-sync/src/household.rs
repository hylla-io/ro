//! The household (hushåll) in ro: each computer's copy of which devices
//! belong together, what each is called, and which computer keeps the
//! rooms.
//!
//! A computer joins another with the other's link and code, as a phone
//! links, and the person allows it on the other computer. From then on the
//! computer that joined calls the other one ([`exchange`]) about once a
//! minute: one signed [`HOUSEHOLD_PATH`] request carries what it has and
//! brings back what it lacks. The computer that was joined answers
//! ([`answer`]) on its sync listener. Only the computer that joined calls,
//! so it needs no listener of its own, and a computer joined by several
//! passes each one's records on to the rest.
//!
//! What the record holds here: every device (a computer by its household
//! id, a phone by the id it was linked under, labelled by the computer that
//! linked it), names and kinds, removals, and the runner of the library,
//! which people read as "keeps your rooms". Rooms do not move: each computer
//! keeps its own.
//!
//! A removal made on any computer spreads with the next exchange. A
//! computer that learns of one stops answering that device at once
//! ([`apply_removals`]).

use std::collections::HashMap;
use std::time::Duration;

use hushall::{
    Clock, Corrected, DeviceField, DeviceId, ExchangeError, Household, Key, Label, Member, Record,
    Store, Thing,
};
use serde_json::{json, Value};

use crate::client::{self, Connection, PairingLink, SyncError};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{self, HouseholdRequest, HouseholdResponse, FEATURE_HOUSEHOLD, HOUSEHOLD_PATH};

/// The household core, for the app's glue.
pub use hushall;

pub mod agent_work;

/// How often a computer that joined another exchanges with it.
pub const EXCHANGE_EVERY: Duration = Duration::from_secs(60);
/// The kind and id of the thing whose runner keeps the rooms.
pub const LIBRARY: (&str, &str) = ("library", "rooms");

/// The thing "library": the rooms, Essentials and kept tabs one computer
/// keeps and orders for every device.
pub fn library() -> Option<Thing> {
    Thing::new(LIBRARY.0, LIBRARY.1).ok()
}

/// This computer as it names itself to the household.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Me {
    /// The name its person chose, or its system name.
    pub name: String,
    /// Its kind as [`DeviceKind::as_str`](crate::identity::DeviceKind) says.
    pub kind: String,
}

#[derive(Debug, thiserror::Error)]
pub enum HouseholdError {
    #[error(transparent)]
    Sidecar(#[from] SidecarError),
    #[error("the household message could not be read")]
    Unreadable,
    /// The device is linked as another member, or names this computer.
    #[error("that device is another member of the household")]
    NotThatMember,
    /// The device was removed from the household.
    #[error("that device was removed")]
    Removed,
}

/// How the last exchange with a joined computer went, as kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// It answered.
    Ok,
    /// It did not answer: asleep, off or away from the tailnet.
    Unreachable,
    /// It no longer accepts this computer: it removed it.
    Refused,
    /// It has sync turned off.
    SyncOff,
    /// Its clock and this one disagree even by its own signed time.
    Clock,
}

impl Reach {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unreachable => "unreachable",
            Self::Refused => "refused",
            Self::SyncOff => "sync_off",
            Self::Clock => "clock",
        }
    }

    /// The state a kept text names; an unknown word reads as unreachable.
    pub fn parse(text: &str) -> Self {
        match text {
            "ok" => Self::Ok,
            "refused" => Self::Refused,
            "sync_off" => Self::SyncOff,
            "clock" => Self::Clock,
            _ => Self::Unreachable,
        }
    }
}

/// The word a computer names itself by when it asks to join, shown to the
/// person who allows it: "Air (Mac) asks to join".
pub fn model_word(kind: &str) -> &'static str {
    match kind {
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "Mac",
    }
}

/// Whether a device that asked to link named itself as a computer.
pub fn is_computer_model(model: &str) -> bool {
    matches!(model, "Mac" | "Windows" | "Linux")
}

fn id(text: &str) -> Result<DeviceId, HouseholdError> {
    DeviceId::new(text).map_err(|_| HouseholdError::Unreadable)
}

/// This computer's household copy, as kept.
pub fn read(sidecar: &Sidecar) -> Result<Household, SidecarError> {
    Household::load(sidecar)
}

/// The milliseconds this computer's clock is set right by, from the signed
/// clocks of the computers it joined.
pub fn correction_ms(sidecar: &Sidecar) -> Result<i64, SidecarError> {
    Ok(hushall::correction(
        sidecar
            .kept_links()?
            .iter()
            .map(|kept| kept.offset_secs.saturating_mul(1000)),
    ))
}

/// The whole minutes this computer's clock is off by, when more than two.
pub fn clock_off_minutes(sidecar: &Sidecar) -> Result<Option<u64>, SidecarError> {
    Ok(hushall::minutes_off(correction_ms(sidecar)?))
}

/// Writes this computer's own facts where its copy lacks them or has them
/// otherwise; returns the records to keep.
fn tend(member: &mut Member, clock: &dyn Clock, me: &Me) -> Vec<Record> {
    let own = member.me().clone();
    let mut made = Vec::new();
    let mut put = |member: &mut Member, field, value: Value| {
        if let Ok(record) = member.edit(clock, Key::Device(own.clone(), field), value) {
            made.push(record);
        }
    };
    if !member.household().is_member(&own) {
        put(member, DeviceField::Joined, json!(true));
    }
    let device = member.household().device(&own);
    if device.as_ref().and_then(|d| d.name.as_deref()) != Some(me.name.as_str()) {
        put(member, DeviceField::Name, json!(me.name));
    }
    if device.as_ref().and_then(|d| d.kind.as_deref()) != Some(me.kind.as_str()) {
        put(member, DeviceField::Kind, json!(me.kind));
    }
    made
}

/// What a computer that others joined adds: itself as the runner of the
/// library while none is named, and the phones it linked, labelled by the
/// name they were linked under and the kind they said.
fn tend_keeper(
    member: &mut Member,
    clock: &dyn Clock,
    sidecar: &Sidecar,
) -> Result<Vec<Record>, SidecarError> {
    let own = member.me().clone();
    let mut made = Vec::new();
    if let Some(library) = library() {
        let named = member
            .household()
            .assignment(&library)
            .is_some_and(|assignment| member.household().is_member(&assignment.runner));
        if !named {
            if let Ok(record) = member.edit(clock, Key::Runner(library), json!(own.as_str())) {
                made.push(record);
            }
        }
    }
    let members = sidecar.household_members()?;
    let kinds = sidecar.device_kinds()?;
    let names = sidecar.chosen_names()?;
    for device in sidecar.devices()? {
        // A computer speaks for itself; a phone that never said its kind is
        // listed once it does.
        let (true, None, Some(kind)) = (
            device.linked(),
            members.get(&device.id),
            kinds.get(&device.id),
        ) else {
            continue;
        };
        let Ok(phone) = DeviceId::new(device.id.as_str()) else {
            continue;
        };
        if member.household().is_removed(&phone) {
            continue;
        }
        if !member.household().is_member(&phone) {
            if let Ok(record) = member.edit(
                clock,
                Key::Device(phone.clone(), DeviceField::Joined),
                json!(true),
            ) {
                made.push(record);
            }
        }
        let label = Label {
            name: Some(names.get(&device.id).unwrap_or(&device.name).clone()),
            kind: Some(kind.clone()),
        };
        let held = member.household().device(&phone).and_then(|d| d.label);
        if held.as_ref() != Some(&label) {
            if let Ok(value) = serde_json::to_value(&label) {
                if let Ok(record) =
                    member.edit(clock, Key::Device(phone, DeviceField::Label), value)
                {
                    made.push(record);
                }
            }
        }
    }
    Ok(made)
}

/// Stops answering every device the household says was removed: its link
/// here is revoked, and a computer this one joined is no longer called.
/// Returns how many went.
pub fn apply_removals(sidecar: &Sidecar, household: &Household) -> Result<usize, SidecarError> {
    let removed = |text: &str| DeviceId::new(text).is_ok_and(|d| household.is_removed(&d));
    let members = sidecar.household_members()?;
    let mut gone = 0;
    for device in sidecar.devices()? {
        let as_member = members
            .get(&device.id)
            .is_some_and(|member| removed(member));
        if as_member || removed(&device.id) {
            gone += sidecar.revoke(&device.id)?;
        }
    }
    for kept in sidecar.kept_links()? {
        if kept.member.as_deref().is_some_and(removed) && sidecar.forget_link(&kept.link.mac_id)? {
            gone += 1;
        }
    }
    Ok(gone)
}

/// Answers a household exchange from linked device `device_id`, whose
/// signature the caller checked. Returns the body to send back.
pub fn answer(
    sidecar: &Sidecar,
    me: &Me,
    device_id: &str,
    body: &[u8],
    clock: &dyn Clock,
) -> Result<Vec<u8>, HouseholdError> {
    let request: HouseholdRequest = wire::decode(body).map_err(|_| HouseholdError::Unreadable)?;
    if request.validate().is_err() || request.device_id != device_id {
        return Err(HouseholdError::Unreadable);
    }
    let own = id(&sidecar.member_id()?)?;
    let from = id(&request.member)?;
    if from == own || !sidecar.bind_member(device_id, from.as_str())? {
        return Err(HouseholdError::NotThatMember);
    }
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let mut made = tend(&mut member, clock, me);
    made.extend(tend_keeper(&mut member, clock, sidecar)?);
    if member.household().is_removed(&from) {
        sidecar.keep(&made)?;
        apply_removals(sidecar, member.household())?;
        return Err(HouseholdError::Removed);
    }
    // This computer linked it: it joins.
    if !member.household().is_member(&from) {
        if let Ok(record) = member.edit(
            clock,
            Key::Device(from.clone(), DeviceField::Joined),
            json!(true),
        ) {
            made.push(record);
        }
    }
    let (reply, exchanged) = member
        .answer(clock, &from, body)
        .map_err(|error| match error {
            ExchangeError::Removed => HouseholdError::Removed,
            _ => HouseholdError::Unreadable,
        })?;
    sidecar.keep(&made)?;
    sidecar.keep(&exchanged.kept)?;
    apply_removals(sidecar, member.household())?;
    let mut reply: Value =
        serde_json::from_slice(&reply).map_err(|_| HouseholdError::Unreadable)?;
    let Some(fields) = reply.as_object_mut() else {
        return Err(HouseholdError::Unreadable);
    };
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("member".into(), json!(own.as_str()));
    serde_json::to_vec(&reply).map_err(|_| HouseholdError::Unreadable)
}

/// Removes `target` from the household, as its person asked on this
/// computer: a phone or computer linked here (by the id it was linked
/// under), or any device the household lists (by its household id). This
/// computer stops answering it at once; the others learn at their next
/// exchange. False when nothing by that id is known, or it is this computer.
pub fn remove(
    sidecar: &Sidecar,
    me: &Me,
    target: &str,
    clock: &dyn Clock,
) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let members = sidecar.household_members()?;
    let linked = sidecar.devices()?.iter().any(|device| device.id == target);
    let kept = sidecar
        .kept_links()?
        .into_iter()
        .find(|kept| kept.member.as_deref() == Some(target) || kept.link.mac_id == target);
    let target_id = match members.get(target) {
        Some(member) => id(member)?,
        None => id(target)?,
    };
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let listed = member.household().is_member(&target_id);
    if target_id == own || !(linked || listed || kept.is_some()) {
        return Ok(false);
    }
    let mut made = tend(&mut member, &corrected, me);
    if listed || linked {
        if let Ok(record) = member.edit(
            &corrected,
            Key::Device(target_id, DeviceField::Removed),
            json!(true),
        ) {
            made.push(record);
        }
    }
    sidecar.keep(&made)?;
    if linked {
        sidecar.revoke(target)?;
    }
    if let Some(kept) = kept {
        sidecar.forget_link(&kept.link.mac_id)?;
    }
    apply_removals(sidecar, member.household())?;
    Ok(true)
}

/// Where a request to join another computer stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinCheck {
    /// The other computer has not allowed it yet.
    Waiting,
    /// Allowed: the link is kept and the computers exchange from now on.
    Joined { name: Option<String> },
    /// Allowed, but the other computer runs an older ro that keeps no
    /// household; nothing was kept.
    OldVersion { name: Option<String> },
    /// Not allowed, gone past its time, or removed.
    Refused,
    /// The other computer did not answer; ask again.
    Unreachable,
}

/// Whether the computer `linked` names has allowed this one, signed with
/// the key the request to join made ([`PairingLink::linked`]). Once it has,
/// the link is kept. A computer that joins after it was removed joins as a
/// new member ([`Sidecar::renew_member_id`]).
pub fn check_join(
    sidecar: &Sidecar,
    linked: &PairingLink,
    now: i64,
) -> Result<JoinCheck, HouseholdError> {
    let hello = match client::hello(linked) {
        Ok(hello) => hello,
        Err(SyncError::NotApproved { .. }) => return Ok(JoinCheck::Waiting),
        Err(SyncError::Unauthorized | SyncError::CodeUsed) => return Ok(JoinCheck::Refused),
        Err(_) => return Ok(JoinCheck::Unreachable),
    };
    if !hello
        .features
        .iter()
        .any(|feature| feature == FEATURE_HOUSEHOLD)
    {
        return Ok(JoinCheck::OldVersion { name: hello.name });
    }
    let own = id(&sidecar.member_id()?)?;
    let links = sidecar.kept_links()?;
    let shut_out = !links.is_empty()
        && links
            .iter()
            .all(|kept| Reach::parse(&kept.state) == Reach::Refused);
    if shut_out || Household::load(sidecar)?.is_removed(&own) {
        sidecar.renew_member_id()?;
    }
    sidecar.keep_link(linked, now)?;
    Ok(JoinCheck::Joined { name: hello.name })
}

/// One exchange with a computer this one joined. Errors only when this
/// computer's own state fails; how the other answered is the [`Reach`].
pub fn exchange(
    sidecar: &Sidecar,
    me: &Me,
    kept: &KeptLink,
    clock: &dyn Clock,
) -> Result<Reach, HouseholdError> {
    exchange_by(sidecar, me, kept, clock, &mut |body, offset_secs| {
        Connection::by_their_clock(&kept.link, offset_secs).exchange("POST", HOUSEHOLD_PATH, body)
    })
}

/// What one exchange offers: the member it was made from, the offer, and
/// the records made for it, which are kept only once the other took them.
struct Prepared {
    member: Member,
    offer: hushall::Offer,
    made: Vec<Record>,
    body: Vec<u8>,
}

fn prepare(
    sidecar: &Sidecar,
    me: &Me,
    kept: &KeptLink,
    clock: &dyn Clock,
    offset_secs: i64,
) -> Result<Result<Prepared, Reach>, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    // Stamped by the time the joined computers keep, including the offset
    // this try learned: an edit stamped ahead would wait on every other
    // computer, and stay ahead.
    let offsets = sidecar.kept_links()?.into_iter().map(|other| {
        if other.link.mac_id == kept.link.mac_id {
            offset_secs.saturating_mul(1000)
        } else {
            other.offset_secs.saturating_mul(1000)
        }
    });
    let corrected = Corrected::new(clock, hushall::correction(offsets));
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let made = tend(&mut member, &corrected, me);
    let peer = id(kept.member.as_deref().unwrap_or(&kept.link.mac_id))?;
    let offer = match member.offer(&peer) {
        Ok(offer) => offer,
        Err(ExchangeError::Removed) => return Ok(Err(Reach::Refused)),
        Err(_) => return Err(HouseholdError::Unreadable),
    };
    let mut body: Value =
        serde_json::from_slice(&offer.body).map_err(|_| HouseholdError::Unreadable)?;
    let Some(fields) = body.as_object_mut() else {
        return Err(HouseholdError::Unreadable);
    };
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("device_id".into(), json!(kept.link.device_id));
    fields.insert("member".into(), json!(own.as_str()));
    let body = serde_json::to_vec(&body).map_err(|_| HouseholdError::Unreadable)?;
    Ok(Ok(Prepared {
        member,
        offer,
        made,
        body,
    }))
}

/// Sends one household request: given the body and the seconds to add to
/// this clock when stamping it, the verified answer.
pub(crate) type Sender<'a> = dyn FnMut(&[u8], i64) -> Result<Vec<u8>, SyncError> + 'a;

/// What a linked computer says of itself: its name and kind.
pub type SaidOfItself = (Option<String>, Option<String>);

/// [`exchange`] with the request sent by `send`.
pub(crate) fn exchange_by(
    sidecar: &Sidecar,
    me: &Me,
    kept: &KeptLink,
    clock: &dyn Clock,
    send: &mut Sender<'_>,
) -> Result<Reach, HouseholdError> {
    let mac_id = kept.link.mac_id.as_str();
    let mut offset = kept.offset_secs;
    let mut asked_clock = false;
    let (prepared, reply) = loop {
        let prepared = match prepare(sidecar, me, kept, clock, offset)? {
            Ok(prepared) => prepared,
            // Removed here: it is no longer called.
            Err(reach) => {
                sidecar.forget_link(mac_id)?;
                return Ok(reach);
            }
        };
        let reach = match send(&prepared.body, offset) {
            Ok(reply) => break (prepared, reply),
            // Its time came signed by it: stamp by it from now on and make
            // the offer again. The first request was refused before anything
            // acted on it, and nothing stamped for it was kept.
            Err(SyncError::Clock { now }) if !asked_clock => {
                asked_clock = true;
                offset = now.saturating_sub(clock_secs(clock));
                continue;
            }
            Err(SyncError::Clock { .. }) => Reach::Clock,
            Err(SyncError::Unauthorized | SyncError::MacFailed(410)) => Reach::Refused,
            Err(SyncError::MacSyncOff) => Reach::SyncOff,
            Err(_) => Reach::Unreachable,
        };
        sidecar.note_link(mac_id, None, reach.as_str(), None, offset)?;
        return Ok(reach);
    };
    let Prepared {
        mut member,
        offer,
        made,
        ..
    } = prepared;
    let response: HouseholdResponse =
        wire::decode(&reply).map_err(|_| HouseholdError::Unreadable)?;
    response
        .validate()
        .map_err(|_| HouseholdError::Unreadable)?;
    let keeper = id(&response.member)?;
    sidecar.keep(&made)?;
    sidecar.note_link(
        mac_id,
        Some(keeper.as_str()),
        Reach::Ok.as_str(),
        Some(clock_secs(clock)),
        offset,
    )?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let exchanged = member
        .take_answer(&corrected, &keeper, &offer, &reply)
        .map_err(|_| HouseholdError::Unreadable)?;
    sidecar.keep(&exchanged.kept)?;
    apply_removals(sidecar, member.household())?;
    Ok(Reach::Ok)
}

/// A clock's wall time in Unix seconds.
fn clock_secs(clock: &dyn Clock) -> i64 {
    i64::try_from(clock.wall_ms() / 1000).unwrap_or(i64::MAX)
}

/// One exchange with every computer this one joined, in turn.
pub fn exchange_all(
    sidecar: &Sidecar,
    me: &Me,
    clock: &dyn Clock,
) -> Result<Vec<(String, Reach)>, HouseholdError> {
    let mut done = Vec::new();
    for kept in sidecar.kept_links()? {
        let reach = exchange(sidecar, me, &kept, clock)?;
        done.push((kept.link.mac_id.clone(), reach));
    }
    Ok(done)
}

/// What each linked computer calls itself in the household, by the device
/// id it was linked under: its name and kind, where it said them.
pub fn linked_computers(sidecar: &Sidecar) -> Result<HashMap<String, SaidOfItself>, SidecarError> {
    let household = Household::load(sidecar)?;
    Ok(sidecar
        .household_members()?
        .into_iter()
        .filter_map(|(device_id, member)| {
            let device = household.device(&DeviceId::new(member).ok()?)?;
            Some((device_id, (device.name, device.kind)))
        })
        .collect())
}

#[cfg(test)]
mod tests;

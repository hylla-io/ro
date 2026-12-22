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
//!
//! Phones take part too ([`phone`]): a phone that sees the feature in the
//! hello exchanges with the computer it is paired with, names itself, and
//! reads the whole record. That computer introduces each phone that takes
//! part to each other computer that does ([`hushall::introduce`]): it makes
//! a secret for the two and hands it to each, sealed with the key that side
//! signs with, in the answer to its next exchange. Neither side is asked
//! again; a removal of either side, or of the computer that introduced
//! them, ends it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use hushall::introduce::{self, Introduction, Pair};
use hushall::{
    Absence, Clock, Corrected, DeviceField, DeviceId, ExchangeError, Household, Key, Label, Member,
    Peer, PublicKey, Record, Seen, Signer, Store, Thing, Trust,
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::client::{self, Connection, PairingLink, SyncError};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{
    self, HouseholdRequest, HouseholdResponse, FEATURE_HOUSEHOLD, FEATURE_HOUSEHOLD_SIGNED,
    HOUSEHOLD_PATH,
};

pub mod phone;

/// The household core, for the app's glue.
pub use hushall;

pub mod agent_work;
pub mod key_sets;
#[cfg(test)]
mod test_book;

/// How often a computer that joined another exchanges with it.
pub const EXCHANGE_EVERY: Duration = Duration::from_secs(60);
/// The kind and id of the thing whose runner keeps the rooms.
pub const LIBRARY: (&str, &str) = ("library", "rooms");
/// Who may remove whom: a device added earlier removes one added later,
/// never the other way round, so the first computer always stands. The
/// other policy, [`hushall::Removal::AnyRemovesAny`], is the owner's to
/// choose; it is one word here.
pub const REMOVAL: hushall::Removal = hushall::Removal::OlderRemovesNewer;
/// The things whose runner a device added later never takes from one
/// added earlier: which computer keeps the rooms.
pub const GUARDED: &[&str] = &[LIBRARY.0];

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
    /// The device runs a build from before signed records: it sends no key.
    #[error("that device runs an older ro")]
    Outdated,
    /// This computer is starting over: household requests wait until it is
    /// done.
    #[error("this computer is starting over")]
    Busy,
}

/// Shares the household gate of `sidecar` for one request: None while
/// Start over holds it.
fn share_gate(sidecar: &Sidecar) -> Option<std::sync::RwLockReadGuard<'_, ()>> {
    match sidecar.household_gate().try_read() {
        Ok(open) => Some(open),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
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
/// otherwise; returns the records to keep. The household's first device
/// admits itself; any other computer is admitted by the one it joined.
fn tend(member: &mut Member, clock: &dyn Clock, me: &Me) -> Vec<Record> {
    let own = member.me().clone();
    let mut made = Vec::new();
    let mut put = |member: &mut Member, field, value: Value| {
        if let Ok(record) = member.edit(clock, Key::Device(own.clone(), field), value) {
            made.push(record);
        }
    };
    let trust = member.household().trust();
    let first = trust.root.as_ref().is_some_and(|root| root.id == own);
    let key = trust.signer.as_ref().map(Signer::public);
    if let (true, Some(key)) = (first, key) {
        if member.household().admission(&own).is_none() {
            put(
                member,
                DeviceField::Joined,
                json!({"key": key, "kind": me.kind, "admits": true}),
            );
        }
    }
    let device = member.household().device(&own);
    if device.as_ref().and_then(|d| d.name.as_deref()) != Some(me.name.as_str()) {
        put(member, DeviceField::Name, json!(me.name));
    }
    made
}

/// The kind a computer linked here as `device_id` asked to link as ("mac"),
/// kept when its person allowed it.
fn computer_kind(sidecar: &Sidecar, device_id: &str) -> Result<Option<String>, SidecarError> {
    Ok(sidecar
        .device_model(device_id)?
        .and_then(|model| crate::identity::DeviceKind::parse(&model))
        .filter(|kind| !kind.is_handheld())
        .map(|kind| kind.as_str().to_owned()))
}

/// Whether the device linked here as `device_id` joins as a computer: it
/// asked to link as one. A computer allowed before the model was kept is
/// known by the member id it took that is not its device id.
fn linked_as_computer(
    sidecar: &Sidecar,
    device_id: &str,
    members: &HashMap<String, String>,
) -> Result<bool, SidecarError> {
    if sidecar.device_model(device_id)?.is_some() {
        return Ok(computer_kind(sidecar, device_id)?.is_some());
    }
    Ok(members
        .get(device_id)
        .is_some_and(|member| member != device_id))
}

/// What a phone linked here is, as it asked to link ("iPhone") or as its
/// open tabs said; None while neither said a phone's kind.
fn phone_kind(
    sidecar: &Sidecar,
    device_id: &str,
    presence: Option<&String>,
) -> Result<Option<String>, SidecarError> {
    let handheld = |text: &String| {
        crate::identity::DeviceKind::parse(text)
            .is_some_and(crate::identity::DeviceKind::is_handheld)
    };
    Ok(sidecar
        .device_model(device_id)?
        .filter(handheld)
        .or_else(|| presence.filter(|kind| handheld(kind)).cloned()))
}

/// What a computer that others joined adds: itself as the runner of the
/// library while none is named, and a label for each phone it admitted:
/// the name it was linked under and the kind it said.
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
        // listed once it does. A phone is the member it was linked as; it
        // keeps its label until it names itself.
        if !device.linked() || linked_as_computer(sidecar, &device.id, &members)? {
            continue;
        }
        let Some(kind) = phone_kind(sidecar, &device.id, kinds.get(&device.id))? else {
            continue;
        };
        let Ok(phone) = DeviceId::new(device.id.as_str()) else {
            continue;
        };
        // A phone that has not sent its key yet is not in the record at
        // all: this computer lists it from its own links until it does.
        // Only the computer whose admission of it counts labels it.
        let admitted_here = member
            .household()
            .admission(&phone)
            .is_some_and(|admission| admission.by == own);
        if !admitted_here {
            continue;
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
    // Removed, or out of the household with a removal written by a device
    // that stands: what was added from a removed device and not kept.
    let cut: BTreeSet<&DeviceId> = household
        .records()
        .filter(|record| household.is_member(&record.at.by))
        .filter_map(|record| match &record.key {
            Key::Device(device, DeviceField::Removed) if !household.is_member(device) => {
                Some(device)
            }
            _ => None,
        })
        .collect();
    let removed = |text: &str| {
        DeviceId::new(text).is_ok_and(|d| household.is_removed(&d) || cut.contains(&d))
    };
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
    // An introduction ends with either side, and with the computer that
    // made it: that one knows the secret too.
    for kept in sidecar.pair_secrets()? {
        if (removed(&kept.device) || removed(&kept.introduced_by))
            && sidecar.forget_pair_secret(&kept.device)?
        {
            gone += 1;
        }
    }
    for made in sidecar.introductions()? {
        if removed(&made.a) || removed(&made.b) {
            sidecar.drop_introduction(&made.id)?;
        }
    }
    Ok(gone)
}

/// Whether a device in the household is a computer, by the kind it says
/// or was linked as. Only a computer and a phone are introduced.
pub fn is_computer(device: &hushall::Device) -> bool {
    device
        .shown_kind()
        .and_then(crate::identity::DeviceKind::parse)
        .is_some_and(|kind| !kind.is_handheld())
}

/// The devices linked here that take part in the household themselves
/// (each has exchanged it once), by member id.
fn taking_part(sidecar: &Sidecar) -> Result<BTreeSet<DeviceId>, SidecarError> {
    let linked: HashSet<String> = sidecar
        .devices()?
        .into_iter()
        .filter(crate::sidecar::Device::linked)
        .map(|device| device.id)
        .collect();
    Ok(sidecar
        .household_members()?
        .into_iter()
        .filter(|(device, _)| linked.contains(device))
        .filter_map(|(_, member)| DeviceId::new(member).ok())
        .collect())
}

/// Makes a secret for each phone and computer this computer introduces and
/// holds none for yet, and forgets those of pairs it no longer introduces.
fn introduce_pairs(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    now: i64,
) -> Result<(), SidecarError> {
    let wanted = introduce::wanted(household, own, &taking_part(sidecar)?, |x, y| {
        is_computer(x) != is_computer(y)
    });
    let mut held = BTreeSet::new();
    for made in sidecar.introductions()? {
        match made_pair(&made.a, &made.b) {
            Some(pair) if wanted.contains(&pair) => {
                held.insert(pair);
            }
            _ => {
                sidecar.drop_introduction(&made.id)?;
            }
        }
    }
    for pair in wanted.difference(&held) {
        let id = crate::auth::new_id()?;
        let secret = Zeroizing::new(crate::auth::random_bytes::<{ crate::auth::SECRET_BYTES }>()?);
        sidecar.add_introduction(
            &id,
            pair.a().as_str(),
            pair.b().as_str(),
            secret.as_slice(),
            now,
        )?;
    }
    Ok(())
}

fn made_pair(a: &str, b: &str) -> Option<Pair> {
    Pair::new(DeviceId::new(a).ok()?, DeviceId::new(b).ok()?)
}

/// The introductions waiting for member `to`, each sealed with `key`, the
/// secret `to` signs with here; those it says it holds (`have`) stay out.
fn introductions_for(
    sidecar: &Sidecar,
    own: &DeviceId,
    to: &DeviceId,
    key: &[u8],
    have: &[String],
) -> Result<Vec<Introduction>, SidecarError> {
    let mut waiting = Vec::new();
    for made in sidecar.introductions()? {
        if waiting.len() == introduce::MAX_INTRODUCTIONS {
            break;
        }
        let Some(pair) = made_pair(&made.a, &made.b) else {
            continue;
        };
        let Some(with) = pair.other(to) else {
            continue;
        };
        if have.contains(&made.id) {
            continue;
        }
        let label = introduce::seal_label(&made.id, to, with);
        let sealed = hushall_auth::seal(key, &label, &made.secret)?;
        waiting.push(Introduction {
            id: made.id,
            with: with.clone(),
            by: own.clone(),
            sealed: crate::auth::b64(&sealed),
        });
    }
    Ok(waiting)
}

/// The secret in an introduction for `me` that came from `from`, opened
/// with `key`, the secret `me` signs with there; None when `me` does not
/// take it ([`introduce::check`]) or the box does not open.
pub(crate) fn opened(
    household: &Household,
    me: &DeviceId,
    from: &DeviceId,
    key: &[u8],
    introduction: &Introduction,
) -> Option<Zeroizing<Vec<u8>>> {
    introduce::check(household, me, from, introduction).ok()?;
    let sealed = crate::auth::unb64(&introduction.sealed)?;
    let label = introduce::seal_label(&introduction.id, me, &introduction.with);
    let secret = hushall_auth::open(key, &label, &sealed)?;
    (secret.len() == crate::auth::SECRET_BYTES).then_some(secret)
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
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let request: HouseholdRequest = wire::decode(body).map_err(|_| HouseholdError::Unreadable)?;
    if request.validate().is_err() || request.device_id != device_id {
        return Err(HouseholdError::Unreadable);
    }
    // A build from before signed records: nothing it sends would count.
    let Some(key) = request.key.as_deref().and_then(PublicKey::parse) else {
        return Err(HouseholdError::Outdated);
    };
    let own = id(&sidecar.member_id()?)?;
    let from = id(&request.member)?;
    // Who it is was fixed when its person allowed it: a phone is the id it
    // was linked under; a computer names its own id once, and never one
    // another device here holds.
    let members = sidecar.household_members()?;
    let computer = linked_as_computer(sidecar, device_id, &members)?;
    let squats = || -> Result<bool, SidecarError> {
        Ok(sidecar
            .devices()?
            .iter()
            .any(|device| device.id != device_id && device.id == from.as_str()))
    };
    let named_right = if computer {
        from.as_str() != device_id && !squats()?
    } else {
        from.as_str() == device_id
    };
    if from == own || !named_right || !sidecar.bind_member(device_id, from.as_str())? {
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
    // This computer linked it: it admits it, under the key it sent over
    // this link, as what it was allowed as. A key that differs from the one
    // it was admitted with is not this device.
    let held = member.household().admission(&from).cloned();
    let admit = match held {
        None => true,
        Some(held) if held.key == Some(key) => false,
        Some(_) => return Err(HouseholdError::NotThatMember),
    };
    if admit {
        let kind = if computer {
            computer_kind(sidecar, device_id)?.unwrap_or_else(|| "mac".to_owned())
        } else {
            let kinds = sidecar.device_kinds()?;
            phone_kind(sidecar, device_id, kinds.get(device_id))?
                .unwrap_or_else(|| "iPhone".to_owned())
        };
        if let Ok(record) = member.edit(
            clock,
            Key::Device(from.clone(), DeviceField::Joined),
            json!({"key": key, "kind": kind, "admits": computer}),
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
    sidecar.forget(&exchanged.dropped)?;
    apply_removals(sidecar, member.household())?;
    introduce_pairs(sidecar, member.household(), &own, clock_secs(clock))?;
    let key = sidecar
        .device_secret(device_id)?
        .ok_or(HouseholdError::NotThatMember)?;
    let introductions = introductions_for(sidecar, &own, &from, &key, &request.introduced)?;
    let mut reply: Value =
        serde_json::from_slice(&reply).map_err(|_| HouseholdError::Unreadable)?;
    let Some(fields) = reply.as_object_mut() else {
        return Err(HouseholdError::Unreadable);
    };
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("member".into(), json!(own.as_str()));
    if !introductions.is_empty() {
        fields.insert("introductions".into(), json!(introductions));
    }
    if let Some(root) = &member.household().trust().root {
        fields.insert("root".into(), json!(root));
    }
    serde_json::to_vec(&reply).map_err(|_| HouseholdError::Unreadable)
}

/// What removing a device here did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// It is removed here at once; the others learn at their next exchange.
    Done,
    /// The rule forbids it ([`REMOVAL`]): it was here before this
    /// computer. Nothing changed. Its name, when it said one.
    HereFirst { name: Option<String> },
    /// Nothing by that id is known here, or it is this computer.
    Unknown,
}

/// A device added from the one a removal would take: it goes too, unless
/// it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedFrom {
    /// Its id in the household.
    pub id: String,
    /// The name to show: this computer's own name for it when it has one
    /// (`vouched`), else the name the device gives itself or was given by
    /// the device that added it.
    pub name: Option<String>,
    /// The name is this computer's own: it linked the device or added it.
    pub vouched: bool,
    /// What it is, as it was added.
    pub kind: Option<String>,
    /// The name of the device that added it.
    pub by: Option<String>,
    /// That name is this computer's own.
    pub by_vouched: bool,
    /// When it was added, in Unix milliseconds.
    pub added_at_ms: Option<u64>,
}

/// A device the one a removal would take (or one added from it) had
/// removed, whose removal stops counting with it: it comes back unless
/// this computer keeps it removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HadRemoved {
    /// Its id in the household.
    pub id: String,
    pub name: Option<String>,
    /// The name is this computer's own.
    pub vouched: bool,
    pub kind: Option<String>,
    /// The name of the device that removed it.
    pub by: Option<String>,
    /// That name is this computer's own.
    pub by_vouched: bool,
    /// This computer can keep it removed, with its own removal.
    pub can_keep_removed: bool,
}

/// What removing a device here would do, for the dialog that asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemovePlan {
    /// This computer may remove it.
    pub allowed: bool,
    /// The devices added from it, and so on down, that would go with it,
    /// oldest first.
    pub added: Vec<AddedFrom>,
    /// The devices it, or one added from it, had removed that would come
    /// back once it is removed, as a copy with the removal written reads,
    /// oldest first.
    pub had_removed: Vec<HadRemoved>,
}

/// The household id `target` names here: the member a device linked here
/// was bound to, else the id itself.
fn member_of(members: &HashMap<String, String>, target: &str) -> Result<DeviceId, HouseholdError> {
    match members.get(target) {
        Some(member) => id(member),
        None => id(target),
    }
}

/// The name this computer gave `device` itself: the one a device linked
/// here was linked under (or renamed to here), else its own label for a
/// device it added.
fn own_name_for(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    device: &DeviceId,
) -> Result<Option<String>, SidecarError> {
    let members = sidecar.household_members()?;
    let names = sidecar.chosen_names()?;
    for linked in sidecar.devices()? {
        let is_it = linked.id == device.as_str()
            || members
                .get(&linked.id)
                .is_some_and(|member| member == device.as_str());
        if linked.linked() && is_it {
            return Ok(Some(names.get(&linked.id).unwrap_or(&linked.name).clone()));
        }
    }
    let ours = household
        .admission(device)
        .or_else(|| household.removed_admission(device))
        .is_some_and(|admission| admission.by == *own);
    Ok(ours
        .then(|| household.label_of(device).and_then(|label| label.name))
        .flatten())
}

/// The name a device shows here, said or not: this computer's own name for
/// it, else what the household says, else, for a device that no longer
/// stands, what it last called itself.
fn shown_name_of(household: &Household, device: &DeviceId) -> Option<String> {
    household
        .device(device)
        .and_then(|d| d.shown_name().map(str::to_owned))
        .or_else(|| household.label_of(device).and_then(|label| label.name))
        .or_else(|| household.said_name(device))
}

/// The name a device shows here and whether it is this computer's own:
/// this computer's name for itself, or for a device it linked or added;
/// else what the device calls itself, or its label, which it is not.
fn named(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    device: &DeviceId,
) -> (Option<String>, bool) {
    if device == own {
        return (shown_name_of(household, device), true);
    }
    match own_name_for(sidecar, household, own, device).ok().flatten() {
        Some(name) => (Some(name), true),
        None => (shown_name_of(household, device), false),
    }
}

/// The devices `household` reads as removed by another device that a copy
/// with one more removal (`after`) no longer does: what that removal
/// brings back, by id with its remover.
fn coming_back(household: &Household, after: &Household) -> Vec<(DeviceId, DeviceId)> {
    household
        .absent()
        .into_iter()
        .filter_map(|absent| match absent.why {
            Absence::Removed { by, .. } if after.removed_by(&absent.id) != Some(&by) => {
                Some((absent.id, by))
            }
            _ => None,
        })
        .collect()
}

/// What removing `target` (as [`remove`] takes it) would do.
pub fn remove_plan(
    sidecar: &Sidecar,
    target: &str,
    clock: &dyn Clock,
) -> Result<RemovePlan, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let target = member_of(&sidecar.household_members()?, target)?;
    let household = Household::load(sidecar)?;
    if target == own {
        return Ok(RemovePlan::default());
    }
    let allowed = !household.is_member(&target) || household.may_remove(&own, &target);
    if !allowed {
        return Ok(RemovePlan::default());
    }
    let hanging = household.hangs_on(&target);
    let mut added = Vec::new();
    for device in &hanging {
        let admission = household.admission(device);
        let (name, vouched) = named(sidecar, &household, &own, device);
        let (by, by_vouched) = admission
            .map(|admission| named(sidecar, &household, &own, &admission.by))
            .unwrap_or((None, false));
        added.push(AddedFrom {
            id: device.to_string(),
            name,
            vouched,
            kind: admission.map(|admission| admission.kind.clone()),
            by,
            by_vouched,
            added_at_ms: admission.map(|admission| admission.at.wall_ms),
        });
    }
    // What it, and what goes with it, had removed that comes back: read
    // from a copy with the removal written, as it will be.
    let mut trial = Member::new(own.clone(), household.clone());
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let _ = trial.edit(
        &corrected,
        Key::Device(target.clone(), DeviceField::Removed),
        json!(true),
    );
    let had_removed = coming_back(&household, trial.household())
        .into_iter()
        .filter(|(device, _)| *device != target && !hanging.contains(device))
        .map(|(device, remover)| {
            let admission = household.removed_admission(&device);
            let (name, vouched) = named(sidecar, &household, &own, &device);
            let (by, by_vouched) = named(sidecar, &household, &own, &remover);
            HadRemoved {
                id: device.to_string(),
                name,
                vouched,
                kind: admission.map(|admission| admission.kind.clone()),
                by,
                by_vouched,
                can_keep_removed: trial.household().may_remove(&own, &device),
            }
        })
        .collect();
    Ok(RemovePlan {
        allowed,
        added,
        had_removed,
    })
}

/// Removes `target` from the household, as its person asked on this
/// computer: a phone or computer linked here (by the id it was linked
/// under), or any device the household lists (by its household id). This
/// computer stops answering it at once; the others learn at their next
/// exchange.
///
/// What was added from it goes with it, but for the devices in `keep`:
/// this computer admits each of those itself, so they stay, and none of
/// them may add devices until it is allowed again ([`allow`]). The rest
/// are removed for good, so a link elsewhere cannot bring one back.
///
/// What it (or what goes with it) had removed comes back once it goes (a
/// device that does not stand removes no one), but for the devices in
/// `keep_removed`: this computer writes its own removal of each of those
/// ([`remove_plan`] lists them).
///
/// Only a device added after this computer may be removed here
/// ([`REMOVAL`]); a refusal changes nothing and says why.
pub fn remove(
    sidecar: &Sidecar,
    me: &Me,
    target: &str,
    keep: &[String],
    keep_removed: &[String],
    clock: &dyn Clock,
) -> Result<RemoveOutcome, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let own = id(&sidecar.member_id()?)?;
    let members = sidecar.household_members()?;
    let linked = sidecar.devices()?.iter().any(|device| device.id == target);
    let kept = sidecar
        .kept_links()?
        .into_iter()
        .find(|kept| kept.member.as_deref() == Some(target) || kept.link.mac_id == target);
    let target_id = member_of(&members, target)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let listed = member.household().is_member(&target_id);
    if target_id == own || !(linked || listed || kept.is_some()) {
        return Ok(RemoveOutcome::Unknown);
    }
    if listed && !member.household().may_remove(&own, &target_id) {
        let name = member
            .household()
            .device(&target_id)
            .and_then(|device| device.shown_name().map(str::to_owned));
        return Ok(RemoveOutcome::HereFirst { name });
    }
    let mut made = tend(&mut member, &corrected, me);
    let added: Vec<(DeviceId, Option<hushall::Admission>)> = member
        .household()
        .hangs_on(&target_id)
        .into_iter()
        .map(|device| {
            let admission = member.household().admission(&device).cloned();
            (device, admission)
        })
        .collect();
    let before = member.household().clone();
    if listed || linked {
        match member.edit(
            &corrected,
            Key::Device(target_id.clone(), DeviceField::Removed),
            json!(true),
        ) {
            Ok(record) => made.push(record),
            Err(hushall::Refused::Senior) => {
                let name = member
                    .household()
                    .device(&target_id)
                    .and_then(|device| device.shown_name().map(str::to_owned));
                return Ok(RemoveOutcome::HereFirst { name });
            }
            // Not in the record (a phone that never sent its key): its
            // link here goes all the same.
            Err(_) => {}
        }
    }
    // What was added from it: kept ones admitted here, with the key and
    // kind they had, and none may add devices; the rest removed for good.
    for (device, admission) in added {
        let edit = match admission {
            Some(admission) if keep.iter().any(|id| id == device.as_str()) => member.edit(
                &corrected,
                Key::Device(device, DeviceField::Joined),
                json!({"key": admission.key, "kind": admission.kind, "admits": false}),
            ),
            _ => member.edit(
                &corrected,
                Key::Device(device, DeviceField::Removed),
                json!(true),
            ),
        };
        if let Ok(record) = edit {
            made.push(record);
        }
    }
    // What it had removed that comes back now, and the person keeps
    // removed: removed here, by this computer, which stands.
    for (device, _) in coming_back(&before, member.household()) {
        if !keep_removed.iter().any(|id| id == device.as_str()) {
            continue;
        }
        if let Ok(record) = member.edit(
            &corrected,
            Key::Device(device, DeviceField::Removed),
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
    Ok(RemoveOutcome::Done)
}

/// Lets a computer that can no longer add devices add them again: this
/// computer renews its admission ([`DeviceField::Renewed`]), as the
/// computer that added it or one added before that one. True when it did;
/// false when the device is no such computer or this one may not.
pub fn allow(
    sidecar: &Sidecar,
    me: &Me,
    target: &str,
    clock: &dyn Clock,
) -> Result<bool, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let own = id(&sidecar.member_id()?)?;
    let target = member_of(&sidecar.household_members()?, target)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    if !may_allow_again(member.household(), &own, &target) {
        return Ok(false);
    }
    let mut made = tend(&mut member, &corrected, me);
    let Ok(record) = member.edit(
        &corrected,
        Key::Device(target, DeviceField::Renewed),
        json!({"admits": true}),
    ) else {
        return Ok(false);
    };
    made.push(record);
    sidecar.keep(&made)?;
    Ok(true)
}

/// Whether `own` may let `device` add devices again: it is a computer that
/// stands and may not, and `own` added it or was added before the one
/// that did.
pub fn may_allow_again(household: &Household, own: &DeviceId, device: &DeviceId) -> bool {
    household
        .device(device)
        .is_some_and(|shown| is_computer(&shown))
        && household
            .admission(device)
            .is_some_and(|admission| !admission.admits)
        && household.may_renew(own, device)
}

/// Brings back `target`, a device added from one that no longer stands:
/// this computer renews it, as a computer added before the one that added
/// it ([`Household::may_renew`]), with the right to add devices its own
/// admission gave it. It stands again with its own rank and key, and what
/// it had added stands again unless removed. True when it did.
pub fn bring_back(
    sidecar: &Sidecar,
    me: &Me,
    target: &str,
    clock: &dyn Clock,
) -> Result<bool, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let own = id(&sidecar.member_id()?)?;
    let target = member_of(&sidecar.household_members()?, target)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    if member.household().is_member(&target) || !member.household().may_renew(&own, &target) {
        return Ok(false);
    }
    let Some(admits) = member
        .household()
        .absent()
        .into_iter()
        .find(|absent| absent.id == target)
        .map(|absent| absent.admission.admits)
    else {
        return Ok(false);
    };
    let mut made = tend(&mut member, &corrected, me);
    let Ok(record) = member.edit(
        &corrected,
        Key::Device(target.clone(), DeviceField::Renewed),
        json!({ "admits": admits }),
    ) else {
        return Ok(false);
    };
    made.push(record);
    sidecar.keep(&made)?;
    Ok(member.household().is_member(&target))
}

/// Why a device that had a place does not stand, in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AwayWhy {
    /// It removed itself.
    Left,
    /// A device that stands removed it.
    Removed,
    /// The device that added it no longer stands.
    AdderGone,
    /// Another device holds the key it was added with.
    KeyHeld,
}

/// A name in the list, and whether it is this computer's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its id in the household.
    pub id: String,
    pub name: Option<String>,
    /// The name is this computer's own: it is this computer, or it linked
    /// or added the device.
    pub vouched: bool,
}

/// A device that had a place and does not stand now, as Your devices
/// lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Away {
    pub device: Named,
    /// What it is, as it was added.
    pub kind: Option<String>,
    pub why: AwayWhy,
    /// The device that removed it, added it, or holds its key.
    pub by: Option<Named>,
    /// Why that one does not stand, when it does not.
    pub by_away: Option<AwayWhy>,
    /// When it left or was removed, in Unix milliseconds, as the remover
    /// stamped it.
    pub at_ms: Option<u64>,
    /// This computer may bring it back ([`bring_back`]).
    pub can_bring_back: bool,
    /// The devices it had removed, whose removal no longer counts.
    pub had_removed: Vec<Named>,
}

fn away_why(why: &Absence) -> AwayWhy {
    match why {
        Absence::Left { .. } => AwayWhy::Left,
        Absence::Removed { .. } => AwayWhy::Removed,
        Absence::AdderGone { .. } => AwayWhy::AdderGone,
        Absence::KeyHeld { .. } => AwayWhy::KeyHeld,
    }
}

/// Every device that had a place in the household and does not stand now,
/// with why, oldest first: removed (by whom and when), left, added from a
/// device that no longer stands, or kept out by a device that holds its
/// key. What this computer may bring back says so.
pub fn away(sidecar: &Sidecar) -> Result<Vec<Away>, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let household = Household::load(sidecar)?;
    let absent = household.absent();
    let named_id = |device: &DeviceId| {
        let (name, vouched) = named(sidecar, &household, &own, device);
        Named {
            id: device.to_string(),
            name,
            vouched,
        }
    };
    Ok(absent
        .iter()
        .map(|each| {
            let (by, at_ms) = match &each.why {
                Absence::Left { at } => (None, Some(at.wall_ms)),
                Absence::Removed { by, at } => (Some(by), Some(at.wall_ms)),
                Absence::AdderGone { by } | Absence::KeyHeld { by } => (Some(by), None),
            };
            let by_away = by.and_then(|by| {
                absent
                    .iter()
                    .find(|other| other.id == *by)
                    .map(|other| away_why(&other.why))
            });
            let had_removed = if matches!(each.why, Absence::Left { .. } | Absence::Removed { .. })
            {
                household
                    .removals_by(&each.id)
                    .iter()
                    .map(named_id)
                    .collect()
            } else {
                Vec::new()
            };
            Away {
                device: named_id(&each.id),
                kind: Some(each.admission.kind.clone()),
                why: away_why(&each.why),
                by: by.map(named_id),
                by_away,
                at_ms,
                can_bring_back: household.may_renew(&own, &each.id),
                had_removed,
            }
        })
        .collect())
}

/// Starts over on this computer: a new household with only this computer
/// in it, under a new id and a new key. Every household record, every
/// link to a computer it joined, every introduction and every device
/// linked here goes, so a device that held an old link secret is refused
/// here at once. Rooms and history stay. Local authority: no other device
/// is asked.
pub fn start_over(sidecar: &Sidecar, me: &Me, clock: &dyn Clock) -> Result<(), HouseholdError> {
    start_over_by(sidecar, me, clock, &mut |_| {})
}

/// [`start_over`], calling `between` once the old group is gone and before
/// this computer founds the new one (a test asks the household then). No
/// household request is answered or made until it returns.
pub(crate) fn start_over_by(
    sidecar: &Sidecar,
    me: &Me,
    clock: &dyn Clock,
    between: &mut dyn FnMut(&Sidecar),
) -> Result<(), HouseholdError> {
    let _alone = sidecar
        .household_gate()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sidecar.start_over()?;
    between(sidecar);
    let own = id(&sidecar.member_id()?)?;
    let mut member = Member::new(own, Household::load(sidecar)?);
    let made = tend(&mut member, clock, me);
    sidecar.keep(&made)?;
    Ok(())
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
    let offers = |word: &str| hello.features.iter().any(|feature| feature == word);
    if !offers(FEATURE_HOUSEHOLD) || !offers(FEATURE_HOUSEHOLD_SIGNED) {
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
    let peer = id(kept.member.as_deref().unwrap_or(&kept.link.mac_id))?;
    // What it was last known to keep: the offer starts from there, not
    // from the oldest records.
    let known: Option<Peer> = sidecar
        .household_peer(&kept.link.mac_id)?
        .and_then(|text| serde_json::from_str(&text).ok());
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    if let Some(known) = known {
        member = member.knowing(peer.clone(), known);
    }
    let made = tend(&mut member, &corrected, me);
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
    if let Some(signer) = &member.household().trust().signer {
        fields.insert("key".into(), json!(signer.public()));
    }
    let introduced: Vec<String> = sidecar
        .pair_secrets()?
        .into_iter()
        .filter(|held| held.introduced_by == peer.as_str())
        .map(|held| held.id)
        .take(introduce::MAX_INTRODUCTIONS)
        .collect();
    if !introduced.is_empty() {
        fields.insert("introduced".into(), json!(introduced));
    }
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

/// [`exchange`] with the request sent by `send`. A computer that learns
/// the household's first device in this answer exchanges once more at
/// once: it could sign nothing before, so its own records go now.
pub(crate) fn exchange_by(
    sidecar: &Sidecar,
    me: &Me,
    kept: &KeptLink,
    clock: &dyn Clock,
    send: &mut Sender<'_>,
) -> Result<Reach, HouseholdError> {
    let Some(_open) = share_gate(sidecar) else {
        return Ok(Reach::Unreachable);
    };
    let rooted = Store::trust(sidecar)?.root.is_some();
    let reach = exchange_once(sidecar, me, kept, clock, send)?;
    if reach == Reach::Ok && !rooted && Store::trust(sidecar)?.root.is_some() {
        let kept = sidecar
            .kept_links()?
            .into_iter()
            .find(|held| held.link.mac_id == kept.link.mac_id)
            .unwrap_or_else(|| kept.clone());
        return exchange_once(sidecar, me, &kept, clock, send);
    }
    Ok(reach)
}

fn exchange_once(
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
        member,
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
    // The household's first device, as the computer this one joined says
    // it over the link its person allowed: learned once, the same after.
    match (sidecar.household_root()?, &response.root) {
        (None, Some(root)) => sidecar.set_household_root(root)?,
        (Some(held), Some(root)) if held != *root => {
            sidecar.note_link(mac_id, None, Reach::Refused.as_str(), None, offset)?;
            return Ok(Reach::Refused);
        }
        _ => {}
    }
    let member = retrust(member, Store::trust(sidecar)?);
    sidecar.keep(&made)?;
    sidecar.note_link(
        mac_id,
        Some(keeper.as_str()),
        Reach::Ok.as_str(),
        Some(clock_secs(clock)),
        offset,
    )?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = member;
    let exchanged = member
        .take_answer(&corrected, &keeper, &offer, &reply)
        .map_err(|_| HouseholdError::Unreadable)?;
    sidecar.keep(&exchanged.kept)?;
    sidecar.forget(&exchanged.dropped)?;
    if let Some(text) = member
        .peer(&keeper)
        .and_then(|known| serde_json::to_string(known).ok())
    {
        sidecar.keep_household_peer(mac_id, &text)?;
    }
    apply_removals(sidecar, member.household())?;
    let own = member.me().clone();
    for introduction in &response.introductions {
        if let Some(secret) = opened(
            member.household(),
            &own,
            &keeper,
            kept.link.secret(),
            introduction,
        ) {
            sidecar.keep_pair_secret(
                introduction.with.as_str(),
                &introduction.id,
                &secret,
                keeper.as_str(),
                clock_secs(clock),
            )?;
        }
    }
    Ok(Reach::Ok)
}

/// `member` again, trusting `trust`: what it kept and its own records
/// that wait, taken in afresh, as when it learns the household's first
/// device.
pub(crate) fn retrust(member: Member, trust: Trust) -> Member {
    let own = member.me().clone();
    let records = member.household().since(&Seen::default());
    let mut household = Household::trusting(trust);
    household.merge(records);
    Member::new(own, household)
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
            // A phone that takes part is a member too, but no computer.
            is_computer(&device).then_some((device_id, (device.name, device.kind)))
        })
        .collect())
}

#[cfg(test)]
mod tests;

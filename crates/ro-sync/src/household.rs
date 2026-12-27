//! The household (hushåll) in ro: which devices belong together, what each
//! is called, and which computer keeps the rooms.
//!
//! One rule decides who belongs. The household's first computer, whose id
//! is the household's id, admits each device and removes it; a device may
//! leave by itself; nothing else changes who belongs ([`hushall::Household`]).
//! A device's id is its record key, so a device that left or was removed
//! comes back only with a new key: linked again, as a new device.
//!
//! Devices are added on the first computer only, with today's link and code.
//! A computer linked there calls it ([`exchange`]) about once a minute: one
//! signed [`HOUSEHOLD_PATH`] request carries what it has and brings back
//! what it lacks. The first computer answers ([`answer`]) on its sync
//! listener and, at a device's first call over the link its person
//! allowed, admits the key that call names. A phone linked to another
//! computer before this rule syncs with that computer as before; it is no
//! member, and is listed only there.
//!
//! What the record holds here: every device by its key, names and kinds,
//! removals and leaves, the runner of the library ("keeps your rooms"),
//! and the choices each room's agent work reads. A device that
//! learns of a removal or a leave stops answering that device at once
//! ([`apply_removals`]).
//!
//! Phones take part too ([`phone`]). The first computer introduces each
//! phone that takes part to each other computer that does
//! ([`hushall::introduce`]): it makes a secret for the two and hands it to
//! each, sealed with the link secret that side signs with, in the answer
//! to its next exchange. A removal or a leave of either side ends it.
//!
//! An answer names the member that gave it, and proves it: its own record
//! key signs the caller's fresh nonce, the caller and the link
//! ([`proven`]). So a computer this one joined cannot pass for the first
//! computer: not to introduce a device, and not to say that a leave
//! arrived, which the first computer alone says ([`gone_answer`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use hushall::introduce::{self, Introduction, Pair};
use hushall::{
    Clock, Corrected, DeviceField, DeviceId, ExchangeError, Household, Key, Label, Member, Peer,
    PublicKey, Record, Seen, Signer, Stamp, Store, Thing, Trust, Why,
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::client::{self, Connection, PairingLink, SyncError};
use crate::sidecar::{KeptLink, Sidecar, SidecarError};
use crate::wire::{
    self, HouseholdRequest, HouseholdResponse, HOUSEHOLD_FEATURES, HOUSEHOLD_FORMAT, HOUSEHOLD_PATH,
};

pub mod branch;
pub mod first;
mod known;
pub mod phone;
pub mod relink;

/// The household core, for the app's glue.
pub use hushall;

pub mod agent_work;
pub mod key_sets;
pub mod runs;
#[cfg(test)]
mod test_book;
#[cfg(test)]
pub(crate) mod test_keeper;

/// The label of the statements an answer is proven by; part of the wire.
const PROOF_LABEL: &str = "ro-sync household answer v1";
/// How long a computer that joined another waits for the first word of its
/// first computer before Settings says what else can be done.
pub const FIRST_ANSWER_SECS: i64 = 10 * 60;
/// How often a computer linked to the first computer exchanges with it.
pub const EXCHANGE_EVERY: Duration = Duration::from_secs(60);
/// The kind and id of the thing whose runner keeps the rooms.
pub const LIBRARY: (&str, &str) = ("library", "rooms");
/// The things whose runner only the first computer names: which computer
/// keeps the rooms.
pub const GUARDED: &[&str] = &[LIBRARY.0];
/// The kinds of device that keep a heavy writer's bound in the household
/// (`hushall::MAX_BYTES_PER_HEAVY_WRITER`): computers, which write where each
/// room's agent work goes and which key set it uses. A phone writes only
/// about itself.
pub const HEAVY: &[&str] = &["mac", "windows", "linux"];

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
    /// Where it listens ([`relink::listen_words`]); None leaves what it
    /// said before.
    pub listen: Option<Vec<String>>,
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
    /// The device was removed from the household, or left it.
    #[error("that device was removed")]
    Removed,
    /// The device runs a build from before a device's id was its key.
    #[error("that device runs an older ro")]
    Outdated,
    /// The device is in another group than this computer, or follows
    /// another recovery code ([`hushall::Learned::Fork`]).
    #[error("that device is in another group")]
    OtherGroup,
    /// This computer is starting over, or has not founded its group yet:
    /// household requests wait until it is done.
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

/// How the last exchange with the first computer went, as kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// It answered.
    Ok,
    /// It did not answer: asleep, off or away from the tailnet.
    Unreachable,
    /// The first computer itself says, signed, that this computer no longer
    /// belongs. Nothing else makes it so.
    Removed,
    /// It turned this computer away without such a word: this could not sync,
    /// and nothing else is known. Nothing changes for it.
    NotSynced,
    /// It has sync turned off.
    SyncOff,
    /// Its clock and this one disagree even by its own signed time.
    Clock,
    /// It runs an older ro, from before a device's id was its key.
    Outdated,
}

impl Reach {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unreachable => "unreachable",
            Self::Removed => "removed",
            Self::NotSynced => "not_synced",
            Self::SyncOff => "sync_off",
            Self::Clock => "clock",
            Self::Outdated => "outdated",
        }
    }

    /// The state a kept text names; an unknown word reads as unreachable.
    pub fn parse(text: &str) -> Self {
        match text {
            "ok" => Self::Ok,
            "removed" => Self::Removed,
            "not_synced" => Self::NotSynced,
            "sync_off" => Self::SyncOff,
            "clock" => Self::Clock,
            "outdated" => Self::Outdated,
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
/// otherwise; returns the records to keep. The first computer admits
/// itself; any other computer is admitted by the first one. A computer
/// that left says nothing more.
fn tend(member: &mut Member, clock: &dyn Clock, me: &Me) -> Vec<Record> {
    let own = member.me().clone();
    let mut made = Vec::new();
    let mut put = |member: &mut Member, field, value: Value| {
        if let Ok(record) = member.edit(clock, Key::Device(own.clone(), field), value) {
            made.push(record);
        }
    };
    if member.household().is_removed(&own) {
        return made;
    }
    if member.household().is_first(&own) && member.household().admission(&own).is_none() {
        put(member, DeviceField::Joined, json!({"kind": me.kind}));
    }
    let device = member.household().device(&own);
    // A name no device would read (a system name can be one) is not said.
    if crate::identity::readable_name(&me.name)
        && device.as_ref().and_then(|d| d.name.as_deref()) != Some(me.name.as_str())
    {
        put(member, DeviceField::Name, json!(me.name));
    }
    if let Some(listen) = &me.listen {
        if device.map(|d| d.listen).unwrap_or_default() != *listen {
            put(member, DeviceField::Listen, json!(listen));
        }
    }
    made
}

/// Writes what this computer says of itself where its copy lacks it, and
/// notes where the group's other computers listen. The app calls it at each
/// round, also on the first computer, which calls no other.
pub fn tend_own(sidecar: &Sidecar, me: &Me, clock: &dyn Clock) -> Result<(), HouseholdError> {
    let Some(_open) = share_gate(sidecar) else {
        return Ok(());
    };
    let own = id(&sidecar.member_id()?)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let mut made = tend(&mut member, &corrected, me);
    made.extend(tend_first(&mut member, &corrected, sidecar)?);
    if !made.is_empty() {
        sidecar.keep(&made)?;
    }
    noted(sidecar, member.household(), &own, clock_secs(clock), false)
}

/// Keeps on this computer what `household` shows of the others, at `now` by
/// this clock: when each was first heard of, where each computer listens, and
/// that this computer is a member. `from_first`: as [`relink::Places::noted`]
/// says.
fn noted(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    now: i64,
    from_first: bool,
) -> Result<(), HouseholdError> {
    known::note(sidecar, household, now)?;
    relink::Places::note(sidecar, household, own, now, from_first)?;
    if household.is_member(own) {
        sidecar.note_joined_group()?;
    }
    Ok(())
}

/// Whether nothing goes over `kept` any more: this computer was a member, and
/// knows that another computer than the one `kept` leads to is first now.
/// That one may be in the wrong hands. A computer that joined one that never
/// was the first is no member, and goes on with it.
pub fn cut_off(sidecar: &Sidecar, kept: &KeptLink) -> Result<bool, SidecarError> {
    let Some(root) = sidecar.household_root()? else {
        return Ok(false);
    };
    Ok(root.moved()
        && sidecar.joined_group()?
        && kept
            .member
            .as_deref()
            .is_some_and(|member| member != root.first().as_str()))
}

/// Whether rooms may go over `kept`: a member sends them only to a computer
/// that is first as far as it knows and whose last household answer was good.
/// One that refuses the household does not prove that it is still first.
pub fn may_send_rooms(sidecar: &Sidecar, kept: &KeptLink) -> Result<bool, SidecarError> {
    Ok(!sidecar.joined_group()?
        || (Reach::parse(&kept.state) == Reach::Ok && !cut_off(sidecar, kept)?))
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

/// What the device linked here as `device_id` is admitted as: the kind it
/// asked to link as, else the phone kind its open tabs said, else a Mac.
/// Fixed in its admission: what it says of itself later changes nothing.
fn admitted_kind(sidecar: &Sidecar, device_id: &str) -> Result<String, SidecarError> {
    if let Some(kind) = computer_kind(sidecar, device_id)? {
        return Ok(kind);
    }
    let kinds = sidecar.device_kinds()?;
    Ok(phone_kind(sidecar, device_id, kinds.get(device_id))?.unwrap_or_else(|| "mac".to_owned()))
}

/// What the first computer adds: itself as the runner of the library while
/// none that stands is named, and a label for each phone linked here: the
/// name it was linked under and the kind it said.
fn tend_first(
    member: &mut Member,
    clock: &dyn Clock,
    sidecar: &Sidecar,
) -> Result<Vec<Record>, SidecarError> {
    let own = member.me().clone();
    let mut made = Vec::new();
    if !member.household().is_first(&own) {
        return Ok(made);
    }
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
    for device in sidecar.devices()? {
        // A computer speaks for itself; a phone keeps its label until it
        // names itself.
        if !device.linked() || computer_kind(sidecar, &device.id)?.is_some() {
            continue;
        }
        let Some(kind) = phone_kind(sidecar, &device.id, kinds.get(&device.id))? else {
            continue;
        };
        let Some(phone) = members
            .get(&device.id)
            .and_then(|member| DeviceId::new(member.as_str()).ok())
        else {
            continue;
        };
        if !member.household().is_member(&phone) {
            continue;
        }
        let label = Label {
            // The name this computer gave it, never one it gave itself: the
            // others read a label as this computer's word.
            name: Some(device.name.clone()).filter(|name| crate::identity::readable_name(name)),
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

/// Stops answering every device the household says was removed or left:
/// its link here is revoked, a computer this one joined is no longer
/// called, and every introduction with it ends. Returns how many went.
pub fn apply_removals(sidecar: &Sidecar, household: &Household) -> Result<usize, SidecarError> {
    let removed = |text: &str| DeviceId::new(text).is_ok_and(|d| household.is_removed(&d));
    let members = sidecar.household_members()?;
    let mut gone = 0;
    for device in sidecar.devices()? {
        let as_member = members
            .get(&device.id)
            .is_some_and(|member| removed(member));
        if as_member {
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

/// Whether a device in the household is a computer, by the kind it was
/// admitted as. Only a computer and a phone are introduced.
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
///
/// The key the call names is the device: its id is that key, and the first
/// call over this link binds the link to it for good
/// ([`Sidecar::bind_member`]). On the first computer, a device not admitted
/// yet is admitted then, as what it was allowed as; no other computer
/// admits anyone.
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
    // A build from before: its group has no recovery code, or it sends no
    // key, or names itself otherwise.
    if request.format != Some(HOUSEHOLD_FORMAT) {
        return Err(HouseholdError::Outdated);
    }
    let Some(key) = request.key.as_deref().and_then(PublicKey::parse) else {
        return Err(HouseholdError::Outdated);
    };
    let from = id(&request.member)?;
    if from != DeviceId::of_key(&key) {
        return Err(HouseholdError::Outdated);
    }
    // This computer has not founded its group yet: nothing is bound.
    if sidecar.household_root()?.is_none() && sidecar.kept_links()?.is_empty() {
        return Err(HouseholdError::Busy);
    }
    let own = id(&sidecar.member_id()?)?;
    if from == own || !sidecar.bind_member(device_id, from.as_str())? {
        return Err(HouseholdError::NotThatMember);
    }
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let mut made = tend(&mut member, clock, me);
    made.extend(tend_first(&mut member, clock, sidecar)?);
    if member.household().is_removed(&from) {
        sidecar.keep(&made)?;
        apply_removals(sidecar, member.household())?;
        return Err(HouseholdError::Removed);
    }
    if member.household().is_first(&own) && !member.household().was_admitted(&from) {
        let kind = admitted_kind(sidecar, device_id)?;
        // Past the most a group admits, it is not admitted: it syncs with
        // this computer and is listed here as linked to it only.
        if let Ok(record) = member.edit(
            clock,
            Key::Device(from.clone(), DeviceField::Joined),
            json!({ "kind": kind }),
        ) {
            made.push(record);
        }
    }
    let signer = Signer::of(sidecar.record_key()?);
    let (reply, exchanged) = member
        .answer(clock, &from, body)
        .map_err(|error| match error {
            ExchangeError::Removed => HouseholdError::Removed,
            ExchangeError::Another => HouseholdError::OtherGroup,
            ExchangeError::Fork(theirs) => match branch::note(sidecar, &theirs) {
                Ok(()) => HouseholdError::OtherGroup,
                Err(error) => error,
            },
            _ => HouseholdError::Unreadable,
        })?;
    // Read before what this call carried is applied: a device whose own
    // leave this call carries still gets its answer, and its link goes after.
    let key = sidecar
        .device_secret(device_id)?
        .ok_or(HouseholdError::NotThatMember)?;
    // What was made before this call counts only while the same computer is
    // first: the exchange says what it dropped.
    sidecar.keep(&made)?;
    sidecar.take_household(exchanged.root.as_ref(), &exchanged.kept, &exchanged.dropped)?;
    apply_removals(sidecar, member.household())?;
    noted(sidecar, member.household(), &own, clock_secs(clock), false)?;
    introduce_pairs(sidecar, member.household(), &own, clock_secs(clock))?;
    let introductions = introductions_for(sidecar, &own, &from, &key, &request.introduced)?;
    let mut reply: Value =
        serde_json::from_slice(&reply).map_err(|_| HouseholdError::Unreadable)?;
    let Some(fields) = reply.as_object_mut() else {
        return Err(HouseholdError::Unreadable);
    };
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("member".into(), json!(own.as_str()));
    if let Some(nonce) = &request.nonce {
        let proof = signer.state(PROOF_LABEL, &answered(nonce, &from, &link_mark(&key)));
        fields.insert("proof".into(), json!(proof));
    }
    if !introductions.is_empty() {
        fields.insert("introductions".into(), json!(introductions));
    }
    serde_json::to_vec(&reply).map_err(|_| HouseholdError::Unreadable)
}

/// A mark of the link two devices share, for a statement made over it: the
/// SHA-256 of its secret, so an answer given over one link proves nothing
/// on another.
fn link_mark(secret: &[u8]) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA256, secret)
        .as_ref()
        .to_vec()
}

/// What a member signs in its answer to `asker`.
fn answered<'a>(nonce: &'a str, asker: &'a DeviceId, link: &'a [u8]) -> [&'a [u8]; 4] {
    [b"answer", nonce.as_bytes(), asker.as_str().as_bytes(), link]
}

/// What a member signs to say that `asker` no longer belongs.
fn gone_from<'a>(nonce: &'a str, asker: &'a DeviceId) -> [&'a [u8]; 3] {
    [b"gone", nonce.as_bytes(), asker.as_str().as_bytes()]
}

/// Whether `response` proves that `keeper`, the member it names, gave it to
/// `asker`, for the request that carried `nonce`, over the link with
/// `secret`.
pub(crate) fn proven(
    keeper: &DeviceId,
    response: &HouseholdResponse,
    nonce: &str,
    asker: &DeviceId,
    secret: &[u8],
) -> bool {
    let (Some(key), Some(proof)) = (keeper.key(), response.proof.as_deref()) else {
        return false;
    };
    key.stated(
        PROOF_LABEL,
        &answered(nonce, asker, &link_mark(secret)),
        proof,
    )
}

/// The body of the 410 for the household request `body`, when the member it
/// names was removed from this computer's household or left it: this
/// computer's own signed word, over the request's nonce. It needs no link,
/// since the link went with the member, and it reads only what is kept
/// about that one member, since the asker proved nothing. None when the
/// member did not go, or asked with no nonce (a build from before).
pub fn gone_answer(sidecar: &Sidecar, body: &[u8]) -> Option<Vec<u8>> {
    let request: HouseholdRequest = wire::decode(body).ok()?;
    request.validate().ok()?;
    let nonce = request.nonce.as_deref()?;
    let asker = id(&request.member).ok()?;
    let mut household = Household::trusting(Store::trust(sidecar).ok()?);
    household.merge(sidecar.membership_of(&asker).ok()?);
    if !household.is_removed(&asker) {
        return None;
    }
    let signer = Signer::of(sidecar.record_key().ok()?);
    wire::encode(&wire::GoneAnswer {
        error: wire::GONE_REFUSAL.to_owned(),
        member: signer.id().to_string(),
        proof: signer.state(PROOF_LABEL, &gone_from(nonce, &asker)),
    })
    .ok()
}

/// Whether `error` is the first computer's own word that `asker` no longer
/// belongs, for the request that carried `nonce`.
fn says_gone(household: &Household, error: &SyncError, nonce: &str, asker: &DeviceId) -> bool {
    let SyncError::Gone { member, proof } = error else {
        return false;
    };
    household
        .first()
        .filter(|first| first.as_str() == member)
        .and_then(DeviceId::key)
        .is_some_and(|key| key.stated(PROOF_LABEL, &gone_from(nonce, asker), proof))
}

/// What removing a device here did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// It is removed: this computer stops answering it at once, and the
    /// others at their next exchange.
    Done,
    /// Only the first computer removes devices; this is another one.
    NotFirst,
    /// Nothing by that id is known here, or it is this computer.
    Unknown,
}

/// The household id `target` names here: the member a device linked here
/// was bound to, else the id itself.
fn member_of(members: &HashMap<String, String>, target: &str) -> Result<DeviceId, HouseholdError> {
    match members.get(target) {
        Some(member) => id(member),
        None => id(target),
    }
}

/// The name a device linked here shows, and whether this computer gave it:
/// the one it was linked under, which its person here chose. A device that
/// renamed itself since shows its own name, which this computer did not
/// give.
fn own_name_for(
    sidecar: &Sidecar,
    device: &DeviceId,
) -> Result<Option<(String, bool)>, SidecarError> {
    let members = sidecar.household_members()?;
    let names = sidecar.chosen_names()?;
    for linked in sidecar.devices()? {
        let is_it = members
            .get(&linked.id)
            .is_some_and(|member| member == device.as_str());
        if linked.linked() && is_it {
            let name = names.get(&linked.id).unwrap_or(&linked.name).clone();
            let given = name == linked.name;
            return Ok(Some((name, given)));
        }
    }
    Ok(None)
}

/// Whether computer `own` gave the name `device` shows in the household: its
/// own name for itself, or on the first computer its label for a device that
/// named itself nothing. Any other name is one the device gave itself.
pub fn vouched(household: &Household, own: &DeviceId, device: &DeviceId) -> bool {
    device == own
        || (household.is_first(own)
            && household
                .device(device)
                .is_some_and(|device| device.name.is_none() && device.label.is_some()))
}

/// The name a device shows here and whether this computer gave it: its
/// own name for itself, the name a device linked here was linked under, or
/// (on the first computer) its label for a phone; else what the device
/// calls itself, which it did not give.
pub fn named(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    device: &DeviceId,
) -> (Option<String>, bool) {
    let shown = || {
        household
            .device(device)
            .and_then(|d| d.name)
            .or_else(|| household.said_name(device))
    };
    if device == own {
        return (shown(), true);
    }
    if let Some((name, given)) = own_name_for(sidecar, device).ok().flatten() {
        return (Some(name), given);
    }
    let label = household.label_of(device).and_then(|label| label.name);
    match (household.device(device).and_then(|d| d.name), label) {
        (Some(name), _) => (Some(name), false),
        (None, Some(label)) => (Some(label), household.is_first(own)),
        (None, None) => (household.said_name(device), false),
    }
}

/// Removes `target` from the household, as its person asked on the first
/// computer: a device linked here (by the id it was linked under) or any
/// device the household lists (by its household id). For good: to add it
/// again, its person links it again, as a new device. This computer stops
/// answering it at once; the others learn at their next exchange.
pub fn remove(
    sidecar: &Sidecar,
    me: &Me,
    target: &str,
    clock: &dyn Clock,
) -> Result<RemoveOutcome, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let own = id(&sidecar.member_id()?)?;
    let members = sidecar.household_members()?;
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    if !member.household().is_first(&own) {
        return Ok(RemoveOutcome::NotFirst);
    }
    let linked = sidecar.devices()?.iter().any(|device| device.id == target);
    let target_id = member_of(&members, target)?;
    let listed = member.household().is_member(&target_id);
    if target_id == own || !(linked || listed) {
        return Ok(RemoveOutcome::Unknown);
    }
    let mut made = tend(&mut member, clock, me);
    if listed {
        if let Ok(record) = member.edit(
            clock,
            Key::Device(target_id.clone(), DeviceField::Removed),
            json!(true),
        ) {
            made.push(record);
        }
    }
    sidecar.keep(&made)?;
    if linked {
        sidecar.revoke(target)?;
    }
    apply_removals(sidecar, member.household())?;
    relink::Places::forget(sidecar, &[target_id])?;
    Ok(RemoveOutcome::Done)
}

/// Leaves the household, as this computer's person asked here: it writes
/// its own leave, which goes to the first computer with the next exchange.
/// Once that one has it, this computer takes a new key and forgets the
/// household ([`exchange`]); devices linked here stay linked. False on the
/// first computer, which does not leave (Start over is its way out), and on
/// a computer that left already.
pub fn leave(sidecar: &Sidecar, me: &Me, clock: &dyn Clock) -> Result<bool, HouseholdError> {
    let _open = share_gate(sidecar).ok_or(HouseholdError::Busy)?;
    let own = id(&sidecar.member_id()?)?;
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = Member::new(own.clone(), Household::load(sidecar)?);
    let household = member.household();
    if household.is_first(&own) || household.is_removed(&own) || sidecar.kept_links()?.is_empty() {
        return Ok(false);
    }
    // Linked to a computer of a group whose first computer never admitted
    // this one: no one has to hear of it.
    if household.first().is_some() && !household.was_admitted(&own) {
        sidecar.renew_member_id()?;
        return Ok(true);
    }
    let mut made = tend(&mut member, &corrected, me);
    match member.edit(
        &corrected,
        Key::Device(own, DeviceField::Removed),
        json!(true),
    ) {
        Ok(record) => made.push(record),
        Err(_) => return Ok(false),
    }
    sidecar.keep(&made)?;
    Ok(true)
}

/// Whether this computer wrote its leave and the first computer has not
/// taken it yet.
pub fn leaving(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    Ok(Household::load(sidecar)?.left(&own))
}

/// Stops syncing with `target` here, on a computer that is not the first:
/// its link here is revoked at once, and any secret an introduction gave
/// for it is forgotten. Its place in the household does not change: only
/// the first computer removes it. True when something went.
pub fn stop_here(sidecar: &Sidecar, target: &str) -> Result<bool, HouseholdError> {
    let members = sidecar.household_members()?;
    let target_id = member_of(&members, target)?;
    let mut gone = 0;
    for device in sidecar.devices()? {
        let is_it = device.id == target
            || members
                .get(&device.id)
                .is_some_and(|member| member == target_id.as_str());
        if is_it {
            gone += sidecar.revoke(&device.id)?;
        }
    }
    if sidecar.forget_pair_secret(target_id.as_str())? {
        gone += 1;
    }
    // One that stands in the group keeps its place: this computer may have to
    // ask it who is first.
    if !Household::load(sidecar)?.is_member(&target_id) {
        relink::Places::forget(sidecar, &[target_id])?;
    }
    Ok(gone > 0)
}

/// A device that left or was removed, as the plain list names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoneDevice {
    /// Its id in the household, which no device takes again.
    pub id: String,
    /// The name it shows: this computer's own for it (`vouched`), else the
    /// last name it gave itself.
    pub name: Option<String>,
    /// This computer gave the name.
    pub vouched: bool,
    /// What it was admitted as, when that is a kind this build knows.
    pub kind: Option<String>,
    /// It left by itself; else the first computer removed it.
    pub left: bool,
    /// When, in Unix milliseconds, as its writer stamped it.
    pub at_ms: u64,
}

/// Every device that left or was removed, oldest first.
pub fn gone(sidecar: &Sidecar) -> Result<Vec<GoneDevice>, HouseholdError> {
    let household = Household::load(sidecar)?;
    let mut list: Vec<GoneDevice> = household
        .gone()
        .into_iter()
        .map(|gone| {
            let (name, vouched) = match own_name_for(sidecar, &gone.id).ok().flatten() {
                Some((name, given)) => (Some(name), given),
                None => (gone.name.clone(), false),
            };
            GoneDevice {
                id: gone.id.to_string(),
                name,
                vouched,
                kind: crate::identity::DeviceKind::parse(&gone.kind)
                    .map(|kind| kind.as_str().to_owned()),
                left: gone.why == Why::Left,
                at_ms: gone.at.wall_ms,
            }
        })
        .collect();
    list.sort_by(|x, y| (x.at_ms, &x.id).cmp(&(y.at_ms, &y.id)));
    Ok(list)
}

/// The devices whose group ends if this computer joins another: on the
/// first computer, every other device that stands (it must be added again
/// on the computer this one joins). Empty on any other computer, or on a
/// first computer alone.
pub fn group_a_join_ends(sidecar: &Sidecar) -> Result<Vec<DeviceId>, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let household = Household::load(sidecar)?;
    if !household.is_first(&own) {
        return Ok(Vec::new());
    }
    Ok(household
        .devices()
        .into_iter()
        .map(|device| device.id)
        .filter(|device| *device != own)
        .collect())
}

/// Whether this computer is in another computer's group, so it must leave
/// that group before it joins another: it keeps a link to a computer it
/// joined, and no signed word of the first computer says it was removed. A
/// leave still on its way counts: joining would drop it undelivered. The
/// first computer of a group is asked otherwise ([`group_a_join_ends`]).
pub fn must_leave_first(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let linked = sidecar
        .kept_links()?
        .iter()
        .any(|kept| Reach::parse(&kept.state) != Reach::Removed);
    let removed = Household::load(sidecar)?
        .gone()
        .iter()
        .any(|gone| gone.id == own && gone.why == Why::Removed);
    Ok(linked && !removed)
}

/// What a computer that joined another has heard of its first computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstAnswer {
    /// Nothing to wait for: it knows its first computer, or joined none, or
    /// the computers it joined answered that they have none ([`no_first`]).
    Settled,
    /// It joined less than [`FIRST_ANSWER_SECS`] ago.
    Waiting,
    /// None in that long. A leave cannot reach a first computer it does not
    /// know: the way out is Start over.
    Never,
}

/// What this computer heard of its first computer, at `now` (Unix seconds).
pub fn first_answer(sidecar: &Sidecar, now: i64) -> Result<FirstAnswer, SidecarError> {
    let links = sidecar.kept_links()?;
    let Some(joined) = links.iter().map(|kept| kept.joined_at).max() else {
        return Ok(FirstAnswer::Settled);
    };
    if sidecar.household_root()?.is_some() || links.iter().any(|kept| kept.last_ok.is_some()) {
        return Ok(FirstAnswer::Settled);
    }
    Ok(if now.saturating_sub(joined) < FIRST_ANSWER_SECS {
        FirstAnswer::Waiting
    } else {
        FirstAnswer::Never
    })
}

/// Whether this computer joined other computers and none of them, nor
/// this one, names a first computer: computers that had joined each other
/// both ways before there was one first computer. The way out is Start
/// over on the one that should be first, then adding the others there.
pub fn no_first(sidecar: &Sidecar) -> Result<bool, SidecarError> {
    if sidecar.household_root()?.is_some() || sidecar.moved_by_older()? {
        return Ok(false);
    }
    // One answered once, and named no first computer: it has none either.
    Ok(sidecar
        .kept_links()?
        .iter()
        .any(|kept| kept.last_ok.is_some()))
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
    /// This is the first computer and other devices belong to its group:
    /// joining would end it. Nothing was asked or kept; the person must
    /// agree first to end it for exactly these devices ([`check_join`]'s
    /// `agreed`).
    EndsGroup,
    /// This computer is in another computer's group: it leaves that one
    /// first. Nothing was asked or kept, whatever its person agreed to.
    LeaveFirst,
    /// Its person took the request back while the other computer was asked:
    /// nothing was kept.
    Cancelled,
}

/// Whether joining may go ahead for a person who agreed to end the group for
/// the devices `agreed`: it ends no group, or it ends it for exactly those.
pub fn agreed_to_end(sidecar: &Sidecar, agreed: &[String]) -> Result<bool, HouseholdError> {
    let ends = group_a_join_ends(sidecar)?;
    let agreed: BTreeSet<&str> = agreed.iter().map(String::as_str).collect();
    Ok(ends.is_empty() || agreed == ends.iter().map(DeviceId::as_str).collect())
}

/// Whether the computer `linked` names has allowed this one, signed with
/// the key the request to join made ([`PairingLink::linked`]). Once it has,
/// the link is kept. A computer that joins after it was removed, or left,
/// joins under a new key, as a new device ([`Sidecar::renew_member_id`]).
/// Only a computer that keeps devices by their keys can be joined. On the
/// first computer of a group with other devices, joining ends that group:
/// it goes ahead only when `agreed`, the devices its person was shown and
/// agreed to, is exactly the devices it ends now. A
/// computer in another's group leaves that one first ([`must_leave_first`]).
///
/// The group is checked again once the other computer answered, with the
/// household held alone: a device admitted while it was asked means its
/// person is asked again. `claim` is called last, just before the link is
/// kept: it takes the request, and false says its person cancelled it.
pub fn check_join(
    sidecar: &Sidecar,
    linked: &PairingLink,
    now: i64,
    agreed: &[String],
    claim: &mut dyn FnMut() -> bool,
) -> Result<JoinCheck, HouseholdError> {
    check_join_by(sidecar, linked, now, agreed, claim, &mut || {
        client::hello(linked)
    })
}

/// Whether a computer whose hello names `features` keeps a household this
/// build takes part in.
pub fn offers_household(features: &[String]) -> bool {
    HOUSEHOLD_FEATURES
        .iter()
        .all(|word| features.iter().any(|feature| feature == word))
}

/// Why this computer may not join now, whatever the other one says; None
/// when it may.
fn join_blocked(sidecar: &Sidecar, agreed: &[String]) -> Result<Option<JoinCheck>, HouseholdError> {
    if !agreed_to_end(sidecar, agreed)? {
        return Ok(Some(JoinCheck::EndsGroup));
    }
    Ok(must_leave_first(sidecar)?.then_some(JoinCheck::LeaveFirst))
}

/// [`check_join`] with the other computer asked by `ask`.
pub(crate) fn check_join_by(
    sidecar: &Sidecar,
    linked: &PairingLink,
    now: i64,
    agreed: &[String],
    claim: &mut dyn FnMut() -> bool,
    ask: &mut dyn FnMut() -> Result<wire::Hello, SyncError>,
) -> Result<JoinCheck, HouseholdError> {
    if let Some(blocked) = join_blocked(sidecar, agreed)? {
        return Ok(blocked);
    }
    let hello = match ask() {
        Ok(hello) => hello,
        Err(SyncError::NotApproved { .. }) => return Ok(JoinCheck::Waiting),
        Err(SyncError::Unauthorized | SyncError::CodeUsed) => return Ok(JoinCheck::Refused),
        Err(_) => return Ok(JoinCheck::Unreachable),
    };
    if !offers_household(&hello.features) {
        return Ok(JoinCheck::OldVersion { name: hello.name });
    }
    // Alone, so no device is admitted between this check and the link.
    let _alone = sidecar
        .household_gate()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(blocked) = join_blocked(sidecar, agreed)? {
        return Ok(blocked);
    }
    if !claim() {
        return Ok(JoinCheck::Cancelled);
    }
    let own = id(&sidecar.member_id()?)?;
    let links = sidecar.kept_links()?;
    let shut_out = !links.is_empty()
        && links
            .iter()
            .all(|kept| Reach::parse(&kept.state) == Reach::Removed);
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
    /// The fresh value this body asks the other to sign.
    nonce: String,
    /// The records in this body include this computer's own leave.
    leaves: bool,
}

/// `key` = `value` as this device's own message, a record used once and never
/// kept: signed now, stamped by `clock`, its clock as the others corrected it
/// ([`Corrected`]). None while it knows no group.
fn sign_message(trust: &Trust, clock: &dyn Clock, key: Key, value: Value) -> Option<Record> {
    let (root, signer) = (trust.root.as_ref()?, trust.signer.as_ref()?);
    let at = Stamp {
        wall_ms: clock.wall_ms(),
        n: 0,
        by: signer.id().clone(),
    };
    Some(signer.sign(trust.label, root.id(), key, value, at))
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
        Err(ExchangeError::Removed) => return Ok(Err(Reach::Removed)),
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
    fields.insert("format".into(), json!(HOUSEHOLD_FORMAT));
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
    // Its own word that it is there, new each round: once it knows the group,
    // and which member this link leads to.
    if kept.member.is_some() {
        let near = Key::Near {
            from: own.clone(),
            to: peer.clone(),
        };
        let trust = member.household().trust();
        if let Some(near) = sign_message(trust, &corrected, near, json!(true)) {
            fields.insert("near".into(), json!(near));
        }
    }
    let nonce = crate::auth::new_id().map_err(SidecarError::from)?;
    fields.insert("nonce".into(), json!(nonce));
    let leave = json!(Key::Device(own, DeviceField::Removed));
    let leaves = fields
        .get("records")
        .and_then(Value::as_array)
        .is_some_and(|records| records.iter().any(|record| record["key"] == leave));
    let body = serde_json::to_vec(&body).map_err(|_| HouseholdError::Unreadable)?;
    Ok(Ok(Prepared {
        member,
        offer,
        made,
        body,
        nonce,
        leaves,
    }))
}

/// Asks over the link `device_id`, in a few bytes, whether this device still
/// belongs: what a device sends when it is turned away, since a refused
/// request may not have been read. True only when the first computer itself
/// says it is gone ([`gone_answer`]).
fn hears_it_is_gone(
    household: &Household,
    own: &DeviceId,
    device_id: &str,
    offset_secs: i64,
    send: &mut Sender<'_>,
) -> Result<bool, SidecarError> {
    let nonce = crate::auth::new_id()?;
    let body = wire::encode(&HouseholdRequest {
        nonce: Some(nonce.clone()),
        ..HouseholdRequest::bare(device_id, own)
    })
    .map_err(|_| SidecarError::Invalid("a household request could not be made"))?;
    Ok(send(&body, offset_secs).is_err_and(|error| says_gone(household, &error, &nonce, own)))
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
    if cut_off(sidecar, kept)? {
        let (mac_id, reach) = (&kept.link.mac_id, Reach::NotSynced);
        sidecar.note_link(mac_id, None, reach.as_str(), None, kept.offset_secs)?;
        return Ok(reach);
    }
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
            Err(
                error @ (SyncError::Unauthorized
                | SyncError::MacFailed(410)
                | SyncError::Gone { .. }),
            ) => {
                // Turned away. Only the first computer's own signed word says
                // that this one no longer belongs; any other refusal
                // (another computer's, a state that would not open, a clock)
                // says nothing, and nothing changes for it. When this
                // computer wrote its leave, that word finishes it: a new key,
                // and the group forgotten. Devices linked here stay.
                let household = prepared.member.household();
                let own = prepared.member.me();
                let gone = says_gone(household, &error, &prepared.nonce, own)
                    || hears_it_is_gone(household, own, &kept.link.device_id, offset, send)?;
                if gone && household.left(own) {
                    sidecar.renew_member_id()?;
                    return Ok(Reach::Removed);
                }
                if gone {
                    Reach::Removed
                } else {
                    Reach::NotSynced
                }
            }
            Err(SyncError::MacFailed(426)) => Reach::Outdated,
            // It answered, and not with the household: whatever its reason, it
            // did not prove who it is.
            Err(SyncError::MacFailed(_) | SyncError::Protocol | SyncError::WrongMac) => {
                Reach::NotSynced
            }
            Err(SyncError::MacSyncOff) => Reach::SyncOff,
            Err(_) => Reach::Unreachable,
        };
        // Its signed word stands until it answers again.
        let reach = match Reach::parse(&kept.state) {
            Reach::Removed => Reach::Removed,
            _ => reach,
        };
        sidecar.note_link(mac_id, None, reach.as_str(), None, offset)?;
        return Ok(reach);
    };
    let Prepared {
        member,
        offer,
        made,
        nonce,
        leaves,
        ..
    } = prepared;
    let read = wire::decode::<HouseholdResponse>(&reply)
        .ok()
        .filter(|response| response.validate().is_ok())
        .and_then(|response| Some((id(&response.member).ok()?, response)));
    // An answer that is none proves nothing either.
    let Some((keeper, response)) = read else {
        sidecar.note_link(mac_id, None, Reach::NotSynced.as_str(), None, offset)?;
        return Ok(Reach::NotSynced);
    };
    // An answer is believed only from the member it names. A build from
    // before gives no proof: it is told apart as an older ro, and nothing it
    // says is taken.
    if !proven(&keeper, &response, &nonce, member.me(), kept.link.secret()) {
        sidecar.note_link(mac_id, None, Reach::Outdated.as_str(), None, offset)?;
        return Ok(Reach::Outdated);
    }
    // The household, as the computer this one joined says it over the link
    // its person allowed: learned once. After that only a move the owner's
    // key signed changes who is first.
    let held = sidecar.household_root()?;
    if held.is_none() {
        if let Some(root) = &response.charter {
            sidecar.set_household_root(root)?;
        }
    }
    let member = retrust(member, Store::trust(sidecar)?);
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let mut member = member;
    let exchanged = match member.take_answer(&corrected, &keeper, &offer, &reply) {
        Ok(exchanged) => exchanged,
        // It is in another group now, or follows another code. That is its
        // word, not this computer's first computer's: it changes nothing.
        Err(error @ (ExchangeError::Another | ExchangeError::Fork(_))) => {
            if let ExchangeError::Fork(theirs) = &error {
                branch::note(sidecar, theirs)?;
            }
            sidecar.note_link(mac_id, None, Reach::NotSynced.as_str(), None, offset)?;
            return Ok(Reach::NotSynced);
        }
        // Signed, and it cannot be read: it did not take part. The state of
        // before must not stand, or rooms would go on to it.
        Err(_) => {
            sidecar.note_link(mac_id, None, Reach::NotSynced.as_str(), None, offset)?;
            return Ok(Reach::NotSynced);
        }
    };
    sidecar.keep(&made)?;
    sidecar.note_link(
        mac_id,
        Some(keeper.as_str()),
        Reach::Ok.as_str(),
        Some(clock_secs(clock)),
        offset,
    )?;
    sidecar.take_household(exchanged.root.as_ref(), &exchanged.kept, &exchanged.dropped)?;
    if let Some(text) = member
        .peer(&keeper)
        .and_then(|known| serde_json::to_string(known).ok())
    {
        sidecar.keep_household_peer(mac_id, &text)?;
    }
    apply_removals(sidecar, member.household())?;
    let own = member.me().clone();
    let from_first = member.household().is_first(&keeper);
    noted(
        sidecar,
        member.household(),
        &own,
        clock_secs(clock),
        from_first,
    )?;
    // It left, and the first computer took the request that carried the
    // leave: a new key, and the household forgotten. Devices linked here
    // stay. Any other answer leaves the leave waiting.
    let first_took_it = leaves && member.household().is_first(&keeper);
    if first_took_it && member.household().left(&own) {
        sidecar.renew_member_id()?;
        return Ok(Reach::Removed);
    }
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

//! Which computer is the first one, and the recovery code that says so.
//!
//! A group has one owner: a key whose seed is the recovery code
//! ([`hushall::recovery_code`]). The computer that founds the group makes it
//! ([`found`]), keeps the seed in the system's secret store
//! ([`CodeKeeper`]) only until its person says they saved the code
//! ([`saved`]), and has no copy after. With the code, typed on any computer
//! of the group, that computer becomes the first one ([`check_code`], then
//! [`become_first`]): its person sees every device it knows, says which
//! stay, and only then is anything signed. The first computer makes a new
//! code any time ([`new_code`]), with the code of now or the seed it still
//! holds; the old code opens nothing from then on, on every device that
//! heard of the new one.
//!
//! A typed code is used in memory and kept nowhere. Nothing here logs one.

use std::collections::BTreeSet;

use hushall::{
    Clock, CodeError, Corrected, DeviceField, DeviceId, Household, Key, Label, Member, NotMoved,
    PublicKey, RecordKey, Root,
};
use serde_json::json;
use zeroize::Zeroizing;

use super::{apply_removals, correction_ms, id, named, HouseholdError, Me};
use crate::sidecar::{KeptLink, NewGroup, Sidecar};

/// The system's secret store did not take, give or drop a seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the secret store refused")]
pub struct NotKept;

/// The system's secret store, for the seed of an owner key whose code its
/// person has not saved yet. `owner` is the key's public half: it names the
/// entry, and is no secret. `seed` is base64.
pub trait CodeKeeper: Send + Sync {
    fn keep(&self, owner: &str, seed: &str) -> Result<(), NotKept>;
    /// None when there is none.
    fn read(&self, owner: &str) -> Result<Option<Zeroizing<String>>, NotKept>;
    /// Dropping one that is not there succeeds.
    fn forget(&self, owner: &str) -> Result<(), NotKept>;
}

#[derive(Debug, thiserror::Error)]
pub enum FirstError {
    #[error(transparent)]
    Household(#[from] HouseholdError),
    #[error(transparent)]
    NotKept(#[from] NotKept),
}

impl From<crate::sidecar::SidecarError> for FirstError {
    fn from(error: crate::sidecar::SidecarError) -> Self {
        Self::Household(error.into())
    }
}

/// Holds the household alone: no request is answered or made meanwhile.
fn alone(sidecar: &Sidecar) -> std::sync::RwLockWriteGuard<'_, ()> {
    sidecar
        .household_gate()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A new owner key, and its name in the secret store. Its seed is kept there
/// first, noted to be dropped until the group that names it is kept: a crash
/// in between leaves no seed behind.
fn new_owner(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
) -> Result<(PublicKey, String), FirstError> {
    let key = RecordKey::generate().map_err(crate::sidecar::SidecarError::from)?;
    let owner = PublicKey::of(&key);
    let name = owner.to_string();
    sidecar.drop_code(&name, true)?;
    let seed = Zeroizing::new(crate::auth::b64(key.seed()));
    keeper.keep(&name, &seed)?;
    Ok((owner, name))
}

/// Drops the seeds that are to go; one the secret store refuses to drop now
/// is tried again at the next call.
fn tidy(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<(), FirstError> {
    for owner in sidecar.codes_to_drop()? {
        if keeper.forget(&owner).is_ok() {
            sidecar.drop_code(&owner, false)?;
        }
    }
    Ok(())
}

/// Founds this computer's own group, with it as the first computer, unless
/// it is in one or joined a computer: true when it did. Its code waits to
/// be saved ([`code`]). A computer alone needs no group: the app calls this
/// before it makes a link for a device, and at each round while devices are
/// linked here. It also drops the seeds that are to go.
pub fn found(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<bool, FirstError> {
    let _alone = alone(sidecar);
    tidy(sidecar, keeper)?;
    if sidecar.household_root()?.is_some() || !sidecar.kept_links()?.is_empty() {
        return Ok(false);
    }
    let own = id(&sidecar.member_id()?)?;
    let (owner, waits) = new_owner(sidecar, keeper)?;
    Ok(sidecar.found_household(&Root::found(own, owner), &waits)?)
}

/// Keeps this computer's part in the secret store up: drops the seeds that
/// are to go, and founds the group of a computer that has devices and none
/// yet (one updated from a build before groups had a code). The app calls it
/// at each round; it asks the secret store only when there is something to
/// do. True when it founded the group.
pub fn keep_up(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<bool, FirstError> {
    if sidecar.household_root()?.is_none()
        && sidecar.kept_links()?.is_empty()
        && sidecar.has_devices()?
    {
        return found(sidecar, keeper);
    }
    if !sidecar.codes_to_drop()?.is_empty() {
        let _alone = alone(sidecar);
        tidy(sidecar, keeper)?;
    }
    Ok(false)
}

/// Starts over on this computer: a new group with only this computer in it,
/// as its first computer, under a new key, so a new id, and with a new
/// code. Every household record, every link to a computer it joined, every
/// introduction and every device linked here goes, so a device that held an
/// old link secret is refused here at once. Rooms and history stay. Local
/// authority: no other device is asked. With no `keeper` (a computer that
/// never adds devices) it is alone, in no group, until it joins one. No household request is answered or
/// made until it returns.
pub fn start_over(
    sidecar: &Sidecar,
    me: &Me,
    keeper: Option<&dyn CodeKeeper>,
    clock: &dyn Clock,
) -> Result<(), FirstError> {
    start_over_by(sidecar, me, keeper, clock, &mut |_| {})
}

/// [`start_over`], calling `between` once the old group is gone and the
/// household is still held alone (a test asks it then).
pub(crate) fn start_over_by(
    sidecar: &Sidecar,
    me: &Me,
    keeper: Option<&dyn CodeKeeper>,
    clock: &dyn Clock,
    between: &mut dyn FnMut(&Sidecar),
) -> Result<(), FirstError> {
    let _alone = alone(sidecar);
    let key = RecordKey::generate().map_err(crate::sidecar::SidecarError::from)?;
    let own = DeviceId::of_key(&PublicKey::of(&key));
    let founded = match keeper {
        Some(keeper) => {
            let (owner, waits) = new_owner(sidecar, keeper)?;
            Some((Root::found(own.clone(), owner), waits))
        }
        None => None,
    };
    sidecar.start_over(&NewGroup { key, founded })?;
    between(sidecar);
    let mut member = Member::new(own, super::read(sidecar)?);
    let made = super::tend(&mut member, clock, me);
    sidecar.take_household(None, &made, &[])?;
    // The group stands whatever the secret store says now.
    if let Some(keeper) = keeper {
        let _ = tidy(sidecar, keeper);
    }
    Ok(())
}

/// The seed kept here of the group's owner key of now; None when this
/// computer holds none.
fn held(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<Option<RecordKey>, FirstError> {
    let (Some(waits), Some(root)) = (sidecar.code_waits()?, sidecar.household_root()?) else {
        return Ok(None);
    };
    if root.owner().to_string() != waits {
        return Ok(None);
    }
    Ok(keeper
        .read(&waits)?
        .and_then(|seed| crate::auth::unb64(&seed).map(Zeroizing::new))
        .and_then(|seed| RecordKey::from_seed(&seed))
        .filter(|key| PublicKey::of(key) == *root.owner()))
}

/// Whether this computer still holds a code its person has not saved.
pub fn unsaved(sidecar: &Sidecar) -> Result<bool, HouseholdError> {
    Ok(sidecar.code_waits()?.is_some())
}

/// The recovery code, while this computer still holds it.
pub fn code(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
) -> Result<Option<Zeroizing<String>>, FirstError> {
    Ok(held(sidecar, keeper)?.map(|key| hushall::recovery_code(&key)))
}

/// The person says they saved the code: this computer's copy goes. An error
/// means the copy is still there, and the code still shows.
pub fn saved(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<(), FirstError> {
    let _alone = alone(sidecar);
    let Some(waits) = sidecar.code_waits()? else {
        return Ok(());
    };
    keeper.forget(&waits)?;
    Ok(sidecar.code_saved(&waits)?)
}

/// Why a typed code does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeRefusal {
    /// It is no recovery code as typed: a letter that is in none, too short
    /// or long, or a slip its last letters show.
    Typed(CodeError),
    /// It is a recovery code, but not this group's as this computer knows
    /// it: another group's, or one newer than this computer heard of.
    Wrong,
    /// It was this group's code before a newer one was made.
    Replaced,
    /// This computer is the first one already.
    AlreadyFirst,
    /// This computer is not the first one, which alone makes a new code.
    NotFirst,
    /// The group changed its first computer and its code as often as it may:
    /// Start over is the way on.
    Full,
    /// This computer is in no group it knows, or it left the one it was in.
    NoGroup,
}

fn refusal(error: NotMoved) -> CodeRefusal {
    match error {
        NotMoved::WrongKey | NotMoved::NotAKey => CodeRefusal::Wrong,
        NotMoved::OldKey => CodeRefusal::Replaced,
        NotMoved::AlreadyFirst => CodeRefusal::AlreadyFirst,
        NotMoved::Full => CodeRefusal::Full,
    }
}

/// One device as the person decides whether it stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub id: String,
    /// The name it shows here, and whether this computer gave it.
    pub name: Option<String>,
    pub vouched: bool,
    pub kind: Option<String>,
    /// When this computer itself last synced with it, in Unix seconds; None
    /// when it never did (it knows it through the group's list).
    pub last_synced: Option<i64>,
}

/// What this computer's person is shown before it becomes the first one.
/// Nothing is signed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    /// Every device that stands in this computer's copy, but for itself and
    /// the first computer of now: each stays only if its person says so.
    pub devices: Vec<Standing>,
    /// The first computer of now. It is out.
    pub old_first: Standing,
}

impl MovePlan {
    fn ids(&self) -> BTreeSet<&str> {
        self.devices
            .iter()
            .map(|device| device.id.as_str())
            .collect()
    }
}

fn standing(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    device: &DeviceId,
) -> Result<Standing, HouseholdError> {
    let (name, vouched) = named(sidecar, household, own, device);
    let members = sidecar.household_members()?;
    let linked = sidecar
        .devices()?
        .into_iter()
        .filter(|linked| {
            members
                .get(&linked.id)
                .is_some_and(|member| member == device.as_str())
        })
        .find_map(|linked| linked.last_seen);
    let called = sidecar
        .kept_links()?
        .into_iter()
        .filter(|kept| kept.member.as_deref() == Some(device.as_str()))
        .find_map(|kept| kept.last_ok);
    Ok(Standing {
        id: device.to_string(),
        name,
        vouched,
        kind: household
            .device(device)
            .and_then(|device| device.shown_kind().map(str::to_owned)),
        last_synced: linked.max(called),
    })
}

fn plan(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    old_first: &DeviceId,
) -> Result<MovePlan, HouseholdError> {
    let mut devices = Vec::new();
    for device in household.devices() {
        if device.id != *own && device.id != *old_first {
            devices.push(standing(sidecar, household, own, &device.id)?);
        }
    }
    Ok(MovePlan {
        devices,
        old_first: standing(sidecar, household, own, old_first)?,
    })
}

/// What a typed code may do here: the group as it would be with this
/// computer first, and its copy of the group of now.
fn opened_by(
    sidecar: &Sidecar,
    typed: &str,
) -> Result<Result<(Root, Household, DeviceId), CodeRefusal>, HouseholdError> {
    let key = match hushall::key_of_code(typed) {
        Ok(key) => key,
        Err(error) => return Ok(Err(CodeRefusal::Typed(error))),
    };
    let own = id(&sidecar.member_id()?)?;
    let household = super::read(sidecar)?;
    let Some(root) = household.trust().root.clone() else {
        return Ok(Err(CodeRefusal::NoGroup));
    };
    if household.left(&own) {
        return Ok(Err(CodeRefusal::NoGroup));
    }
    Ok(match root.move_to(&key, &own, None) {
        Ok(root) => Ok((root, household, own)),
        Err(error) => Err(refusal(error)),
    })
}

/// Checks a typed code on a computer that is not the first one: what its
/// person decides next, or why the code does nothing. Signs and keeps
/// nothing.
pub fn check_code(
    sidecar: &Sidecar,
    typed: &str,
) -> Result<Result<MovePlan, CodeRefusal>, HouseholdError> {
    let (_, household, own) = match opened_by(sidecar, typed)? {
        Ok(opened) => opened,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let old_first = household
        .first()
        .cloned()
        .ok_or(HouseholdError::Unreadable)?;
    Ok(Ok(plan(sidecar, &household, &own, &old_first)?))
}

/// What [`become_first`] did.
#[derive(Debug)]
pub enum Moved {
    /// This computer is the first one. The link it had to the computer that
    /// was, to tell it once ([`super::relink::tell`]).
    Done { old_first: Option<Box<KeptLink>> },
    /// The devices are not the ones its person was shown: they are asked
    /// again. Nothing was signed.
    Changed(MovePlan),
    /// The code does nothing here. Nothing was signed.
    Refused(CodeRefusal),
}

/// Makes this computer the first one of its group, as its person typed the
/// code `typed`, was shown the devices `shown` and said that `keep` stay.
/// Signed and kept in one step: who is first now; an admission of this
/// computer and of each device that stays; and the removal of every other
/// device shown and of the computer that was first. A device linked here
/// that does not stay is refused at once.
pub fn become_first(
    sidecar: &Sidecar,
    me: &Me,
    typed: &str,
    keep: &[String],
    shown: &[String],
    clock: &dyn Clock,
) -> Result<Moved, HouseholdError> {
    let _alone = alone(sidecar);
    let (root, household, own) = match opened_by(sidecar, typed)? {
        Ok(opened) => opened,
        Err(refusal) => return Ok(Moved::Refused(refusal)),
    };
    let old_first = household
        .first()
        .cloned()
        .ok_or(HouseholdError::Unreadable)?;
    let plan = plan(sidecar, &household, &own, &old_first)?;
    let shown: BTreeSet<&str> = shown.iter().map(String::as_str).collect();
    let keep: BTreeSet<&str> = keep.iter().map(String::as_str).collect();
    if plan.ids() != shown || !keep.is_subset(&shown) {
        return Ok(Moved::Changed(plan));
    }
    let corrected = Corrected::new(clock, correction_ms(sidecar)?);
    let (mut kept, mut out, mut labels) = (Vec::new(), vec![old_first.clone()], Vec::new());
    for device in household.devices() {
        if device.id == own || device.id == old_first {
            continue;
        }
        if !keep.contains(device.id.as_str()) {
            out.push(device.id);
            continue;
        }
        let kind = household
            .admission(&device.id)
            .map(|admission| admission.kind.clone())
            .unwrap_or_default();
        // A device that gave itself no name keeps the one its person saw
        // and said yes to, now as this computer's word.
        if let (None, Some(label)) = (&device.name, &device.label) {
            let label = Label {
                name: label
                    .name
                    .clone()
                    .filter(|name| crate::identity::readable_name(name)),
                kind: label.kind.clone(),
            };
            labels.push((device.id.clone(), label));
        }
        kept.push((device.id, kind));
    }
    let links = sidecar.kept_links()?;
    let mut member = Member::new(own.clone(), household);
    let mut done = member
        .become_first(&corrected, &root, &me.kind, &kept, &out)
        .map_err(|_| HouseholdError::Unreadable)?;
    for (device, label) in labels {
        let value = json!(label);
        if let Ok(record) = member.edit(&corrected, Key::Device(device, DeviceField::Label), value)
        {
            done.kept.push(record);
        }
    }
    done.kept.extend(super::tend(&mut member, &corrected, me));
    sidecar.take_household(Some(&root), &done.kept, &done.dropped)?;
    apply_removals(sidecar, member.household())?;
    // The first computer calls no other: they call it.
    for link in &links {
        sidecar.forget_link(&link.link.mac_id)?;
    }
    Ok(Moved::Done {
        old_first: links
            .into_iter()
            .find(|link| link.member.as_deref() == Some(old_first.as_str()))
            .map(Box::new),
    })
}

/// Makes a new code on the first computer, with the code of now as `typed`,
/// or with the seed this computer still holds when none was typed. The new
/// one waits to be saved; the old one opens nothing on any device that
/// hears of it. Who belongs does not change. An error means nothing changed.
pub fn new_code(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
    typed: Option<&str>,
) -> Result<Result<(), CodeRefusal>, FirstError> {
    let _alone = alone(sidecar);
    let Some(root) = sidecar.household_root()? else {
        return Ok(Err(CodeRefusal::NoGroup));
    };
    let own = id(&sidecar.member_id()?)?;
    if *root.first() != own {
        return Ok(Err(CodeRefusal::NotFirst));
    }
    let key = match typed {
        Some(typed) => match hushall::key_of_code(typed) {
            Ok(key) => key,
            Err(error) => return Ok(Err(CodeRefusal::Typed(error))),
        },
        None => match held(sidecar, keeper)? {
            Some(key) => key,
            None => return Ok(Err(CodeRefusal::Wrong)),
        },
    };
    // The code of now is checked before a new one is made.
    if PublicKey::of(&key) != *root.owner() {
        return Ok(Err(match root.move_to(&key, &own, None) {
            Err(error) => refusal(error),
            Ok(_) => CodeRefusal::Wrong,
        }));
    }
    if !root.may_move() {
        return Ok(Err(CodeRefusal::Full));
    }
    let (owner, waits) = new_owner(sidecar, keeper)?;
    let root = match root.move_to(&key, &own, Some(&owner)) {
        Ok(root) => root,
        Err(error) => return Ok(Err(refusal(error))),
    };
    sidecar.renew_code(&root, &waits)?;
    let _ = tidy(sidecar, keeper);
    Ok(Ok(()))
}

/// Whether this computer is out of its group: the group has another first
/// computer now, which did not keep this one. The name that one shows here,
/// when it is known.
pub fn out(sidecar: &Sidecar) -> Result<Option<Option<String>>, HouseholdError> {
    let own = id(&sidecar.member_id()?)?;
    let household = super::read(sidecar)?;
    let Some(root) = household.trust().root.as_ref() else {
        return Ok(None);
    };
    let first = root.first().clone();
    if !root.moved() || first == own || household.is_member(&own) || household.left(&own) {
        return Ok(None);
    }
    // Not heard from the first computer itself yet: it may have kept this
    // one, which still calls another computer.
    if !household.is_removed(&own) && !sidecar.kept_links()?.is_empty() {
        return Ok(None);
    }
    let name = named(sidecar, &household, &own, &first)
        .0
        .or_else(|| super::relink::Places::read(sidecar).name_of(&first));
    Ok(Some(name))
}

#[cfg(test)]
mod tests;

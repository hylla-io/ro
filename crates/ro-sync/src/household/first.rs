//! Which computer is the first one, and the recovery code that says so.
//!
//! A group has one owner: a key whose seed is the recovery code
//! ([`hushall::recovery_code`]). The computer that founds the group makes it
//! ([`found`]), keeps the seed in the system's secret store
//! ([`CodeKeeper`]) only until its person says they saved the code
//! ([`saved`]), and has no copy after. With the code, typed on any computer
//! of the group, that computer becomes the first one ([`check_code`], then
//! [`become_first`]): its person sees every device it knows, says which
//! stay, sees the new code ([`NextCode`]) and says they saved it, and only
//! then is anything signed. A code is used once: the same signed step puts
//! the new one in its place. The first computer also makes a new code alone,
//! any time ([`new_code`]), with the code of now or the seed it still holds,
//! and in the same order: shown, saved, signed. So a computer that breaks or
//! is stolen in between leaves its person a code that works, the old one.
//!
//! The code before opens nothing from then on, on every device that heard of
//! the new one. A computer that hears that another one is first drops the
//! seed it still holds.
//!
//! A typed code, and one to come, are used in memory and kept nowhere.
//! Nothing here logs one.

use std::collections::BTreeSet;

use hushall::{
    Clock, CodeError, Corrected, DeviceField, DeviceId, Household, Key, Label, Member, NotMoved,
    PublicKey, RecordKey, Root,
};
use serde_json::json;
use zeroize::Zeroizing;

use super::branch::Rivals;
use super::known::{Heard, NEW_FOR_SECS};
use super::{
    admitted_kind, apply_removals, clock_secs, correction_ms, id, named, HouseholdError, Me,
};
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

/// Whether `root`, a kept word on who is first, holds a move in the form of an
/// older build, which no next key signed. Nothing proves such a move to this
/// build or to another device's, so the group cannot go on: its person starts
/// over, and has to be told.
pub fn older_move(root: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(root).is_ok_and(|root| {
        root["moves"].as_array().is_some_and(|moves| {
            moves
                .iter()
                .any(|step| step["sig"].is_string() && step.get("held").is_none())
        })
    })
}

/// Holds the household alone: no request is answered or made meanwhile.
pub(super) fn alone(sidecar: &Sidecar) -> std::sync::RwLockWriteGuard<'_, ()> {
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

/// The code to come of a move or of a new code: in memory alone, never in the
/// secret store and never in the sync file. Its person sees it first; it owns
/// nothing until they say they saved it. Its seed is wiped with it.
pub struct NextCode(RecordKey);

impl NextCode {
    pub fn new() -> Result<Self, HouseholdError> {
        let key = RecordKey::generate().map_err(crate::sidecar::SidecarError::from)?;
        Ok(Self(key))
    }

    /// The code, to show and to copy.
    pub fn code(&self) -> Zeroizing<String> {
        hushall::recovery_code(&self.0)
    }
}

impl std::fmt::Debug for NextCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NextCode(..)")
    }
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
/// it is in one, joined a computer, or was in a group an older ro moved
/// ([`older_move`]): true when it did. Its code waits to
/// be saved ([`code`]). A computer alone needs no group: the app calls this
/// before it makes a link for a device, and at each round while devices are
/// linked here. It also drops the seeds that are to go.
pub fn found(sidecar: &Sidecar, keeper: &dyn CodeKeeper) -> Result<bool, FirstError> {
    let _alone = alone(sidecar);
    tidy(sidecar, keeper)?;
    if sidecar.household_root()?.is_some()
        || !sidecar.kept_links()?.is_empty()
        || sidecar.moved_by_older()?
    {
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
    /// The group changed its first computer or its code
    /// [`hushall::MAX_MOVES`] times, the most it may: only Start over is
    /// left.
    Full,
    /// This computer is in no group it knows, or it left the one it was in.
    NoGroup,
}

fn refusal(error: NotMoved) -> CodeRefusal {
    match error {
        NotMoved::WrongKey | NotMoved::NotAKey | NotMoved::UsedKey => CodeRefusal::Wrong,
        NotMoved::OldKey => CodeRefusal::Replaced,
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
    /// When this computer first heard of it, by its own clock, in Unix
    /// seconds; None when it kept no time.
    pub known_since: Option<i64>,
    /// This computer first heard of it less than a week ago, or cannot say
    /// when: a stolen first computer could have added it.
    pub new: bool,
    /// Another device in the list, this computer, or the first computer until
    /// now has the same name.
    pub same_name: bool,
    /// It is linked to this computer only: it is no member of the group.
    pub local_only: bool,
}

impl Standing {
    /// The person looks at it twice before they keep it.
    pub fn doubtful(&self) -> bool {
        self.new || self.same_name
    }
}

/// What this computer's person is shown before it becomes the first one.
/// Nothing is signed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    /// Every device that stands in this computer's copy, but for itself and
    /// the first computer of now, and every device linked to this computer
    /// alone: each stays only if its person says so.
    pub devices: Vec<Standing>,
    /// The first computer of now. It is out.
    pub old_first: Standing,
}

impl MovePlan {
    /// Whether these are the devices `shown`, and `keep` are some of them.
    fn is_as_shown(&self, keep: &[String], shown: &[String]) -> bool {
        let ids: BTreeSet<&str> = self.devices.iter().map(|d| d.id.as_str()).collect();
        ids == shown.iter().map(String::as_str).collect()
            && keep.iter().all(|device| ids.contains(device.as_str()))
    }
}

/// What this computer keeps of the devices it lists: read once for a list.
struct Kept {
    heard: Heard,
    members: std::collections::HashMap<String, String>,
    devices: Vec<crate::sidecar::Device>,
    links: Vec<KeptLink>,
    now: i64,
}

impl Kept {
    fn read(sidecar: &Sidecar, now: i64) -> Result<Self, HouseholdError> {
        Ok(Self {
            heard: Heard::read(sidecar),
            members: sidecar.household_members()?,
            devices: sidecar
                .devices()?
                .into_iter()
                .filter(crate::sidecar::Device::linked)
                .collect(),
            links: sidecar.kept_links()?,
            now,
        })
    }

    /// The household id a device linked here has, or its link's id while it
    /// said none.
    fn id_of(&self, linked: &crate::sidecar::Device) -> String {
        self.members.get(&linked.id).unwrap_or(&linked.id).clone()
    }

    fn standing(
        &self,
        sidecar: &Sidecar,
        household: &Household,
        own: &DeviceId,
        device: &DeviceId,
    ) -> Standing {
        let (name, vouched) = named(sidecar, household, own, device);
        let linked = self
            .devices
            .iter()
            .find(|linked| self.id_of(linked) == device.as_str());
        let called = self
            .links
            .iter()
            .find(|kept| kept.member.as_deref() == Some(device.as_str()));
        // All by this computer's clock: a link here is as old as it is.
        let known_since = [
            self.heard.since(device.as_str()),
            linked.map(|linked| linked.created_at),
            called.map(|kept| kept.joined_at),
        ]
        .into_iter()
        .flatten()
        .min();
        Standing {
            id: device.to_string(),
            name,
            vouched,
            kind: household
                .device(device)
                .and_then(|device| device.shown_kind().map(str::to_owned)),
            last_synced: linked
                .and_then(|linked| linked.last_seen)
                .max(called.and_then(|kept| kept.last_ok)),
            known_since,
            new: known_since.is_none_or(|since| self.now.saturating_sub(since) < NEW_FOR_SECS),
            same_name: false,
            local_only: false,
        }
    }
}

/// A name as a person tells two apart: no case, and no space more than one.
fn alike(name: &str) -> String {
    let words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

fn plan(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    old_first: &DeviceId,
    now: i64,
) -> Result<MovePlan, HouseholdError> {
    let kept = Kept::read(sidecar, now)?;
    let mut devices: Vec<Standing> = household
        .devices()
        .iter()
        .filter(|device| device.id != *own && device.id != *old_first)
        .map(|device| kept.standing(sidecar, household, own, &device.id))
        .collect();
    let mut old_first = kept.standing(sidecar, household, own, old_first);
    for linked in &kept.devices {
        let id = kept.id_of(linked);
        if id == old_first.id || devices.iter().any(|device| device.id == id) {
            continue;
        }
        let mut standing = match DeviceId::new(id.as_str()) {
            Ok(device) => kept.standing(sidecar, household, own, &device),
            Err(_) => continue,
        };
        standing.name.get_or_insert_with(|| linked.name.clone());
        standing.kind = Some(admitted_kind(sidecar, &linked.id)?);
        standing.local_only = true;
        devices.push(standing);
    }
    let mut names: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let own_name = named(sidecar, household, own, own).0;
    for name in devices
        .iter()
        .chain([&old_first])
        .filter_map(|device| device.name.as_ref())
        .chain(&own_name)
    {
        *names.entry(alike(name)).or_default() += 1;
    }
    for device in devices.iter_mut().chain([&mut old_first]) {
        device.same_name = device
            .name
            .as_ref()
            .is_some_and(|name| names.get(&alike(name)).is_some_and(|held| *held > 1));
    }
    Ok(MovePlan { devices, old_first })
}

/// What a typed code opens here.
struct Opened {
    key: RecordKey,
    root: Root,
    household: Household,
    own: DeviceId,
    old_first: DeviceId,
}

/// Checks a typed code on a computer that is not the first one.
fn opened_by(
    sidecar: &Sidecar,
    typed: &str,
) -> Result<Result<Opened, CodeRefusal>, HouseholdError> {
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
    if let Err(error) = root.opens_with(&key) {
        return Ok(Err(refusal(error)));
    }
    let old_first = root.first().clone();
    if old_first == own {
        return Ok(Err(CodeRefusal::AlreadyFirst));
    }
    Ok(Ok(Opened {
        key,
        root,
        household,
        own,
        old_first,
    }))
}

/// Checks a typed code on a computer that is not the first one: what its
/// person decides next, or why the code does nothing. Signs and keeps
/// nothing. `now` is this computer's own clock, in Unix seconds.
pub fn check_code(
    sidecar: &Sidecar,
    typed: &str,
    now: i64,
) -> Result<Result<MovePlan, CodeRefusal>, HouseholdError> {
    Ok(match opened_by(sidecar, typed)? {
        Ok(opened) => Ok(plan(
            sidecar,
            &opened.household,
            &opened.own,
            &opened.old_first,
            now,
        )?),
        Err(refusal) => Err(refusal),
    })
}

/// Whether a move may be made as its person said, before they see the new
/// code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MayMove {
    Yes,
    /// The devices are not the ones its person was shown: they are asked
    /// again.
    Changed(MovePlan),
    /// The code does nothing here.
    Refused(CodeRefusal),
}

/// Checks a move as [`become_first`] does, for the devices `keep` of those
/// `shown`. Signs and keeps nothing.
pub fn may_move(
    sidecar: &Sidecar,
    typed: &str,
    (keep, shown): (&[String], &[String]),
    now: i64,
) -> Result<MayMove, HouseholdError> {
    let opened = match opened_by(sidecar, typed)? {
        Ok(opened) => opened,
        Err(refusal) => return Ok(MayMove::Refused(refusal)),
    };
    let plan = plan(
        sidecar,
        &opened.household,
        &opened.own,
        &opened.old_first,
        now,
    )?;
    Ok(if plan.is_as_shown(keep, shown) {
        MayMove::Yes
    } else {
        MayMove::Changed(plan)
    })
}

/// What [`become_first`] did.
#[derive(Debug)]
pub enum Moved {
    /// This computer is the first one, and the new code is the group's. The
    /// link it had to the computer that was, to tell it once
    /// ([`super::relink::tell`]).
    Done { old_first: Option<Box<KeptLink>> },
    /// The devices are not the ones its person was shown: they are asked
    /// again. Nothing was signed.
    Changed(MovePlan),
    /// The code does nothing here. Nothing was signed.
    Refused(CodeRefusal),
}

/// Makes this computer the first one of its group, as its person typed the
/// code `typed`, was shown the devices `shown`, said that `keep` stay, and
/// said that they saved `next`, the code to come. Signed and kept in one step:
/// who is first now, with `next` as the owner key from then on; an admission
/// of this computer and of each device that stays; and the removal of every
/// other device shown and of the computer that was first. A device linked here that does not stay is refused at once, one
/// that was linked here only too. The caller lets go of `next` after: no copy
/// of it is kept here. All is kept in one transaction: an error means that
/// nothing changed.
pub fn become_first(
    sidecar: &Sidecar,
    me: &Me,
    typed: &str,
    next: &NextCode,
    (keep, shown): (&[String], &[String]),
    clock: &dyn Clock,
) -> Result<Moved, FirstError> {
    let _alone = alone(sidecar);
    let Opened {
        key,
        root,
        household,
        own,
        old_first,
    } = match opened_by(sidecar, typed)? {
        Ok(opened) => opened,
        Err(refusal) => return Ok(Moved::Refused(refusal)),
    };
    let plan = plan(sidecar, &household, &own, &old_first, clock_secs(clock))?;
    if !plan.is_as_shown(keep, shown) {
        return Ok(Moved::Changed(plan));
    }
    let keep: BTreeSet<&str> = keep.iter().map(String::as_str).collect();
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
    // The devices linked to this computer only: one that stays and said its
    // key is admitted now, one that said none at its next call.
    let members = sidecar.household_members()?;
    let mut unlinked = Vec::new();
    for linked in sidecar.devices()? {
        let member = members.get(&linked.id);
        let shown_as = member.unwrap_or(&linked.id);
        let local = plan
            .devices
            .iter()
            .any(|device| device.local_only && device.id == *shown_as);
        if !local {
            continue;
        }
        if !keep.contains(shown_as.as_str()) {
            unlinked.push(linked.id);
        } else if let Some(member) = member {
            kept.push((id(member)?, admitted_kind(sidecar, &linked.id)?));
        }
    }
    let links = sidecar.kept_links()?;
    let root = match root.move_to(&key, &own, &next.0) {
        Ok(root) => root,
        Err(error) => return Ok(Moved::Refused(refusal(error))),
    };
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
    // All of it or nothing: once the move is kept, the code typed is used up.
    sidecar.atomically(|| {
        sidecar.take_household(Some(&root), &done.kept, &done.dropped)?;
        settled(sidecar, &root)?;
        for device in unlinked {
            sidecar.revoke(&device)?;
        }
        apply_removals(sidecar, member.household())?;
        // Its person said that these go.
        super::relink::Places::forget(sidecar, &out)?;
        // The first computer calls no other: they call it.
        for link in &links {
            sidecar.forget_link(&link.link.mac_id)?;
        }
        Ok::<_, HouseholdError>(())
    })?;
    Ok(Moved::Done {
        old_first: links
            .into_iter()
            .find(|link| link.member.as_deref() == Some(old_first.as_str()))
            .map(Box::new),
    })
}

/// The person typed the code of now here: no other branch heard of before is
/// theirs.
fn settled(sidecar: &Sidecar, root: &Root) -> Result<(), HouseholdError> {
    let mut rivals = Rivals::read(sidecar);
    rivals.settle(root);
    rivals.keep(sidecar)
}

/// The key that makes a new code on the first computer: the code of now as
/// `typed`, or the seed this computer still holds when none was typed.
fn renews(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
    typed: Option<&str>,
) -> Result<Result<(RecordKey, Root), CodeRefusal>, FirstError> {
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
    Ok(match root.opens_with(&key) {
        Ok(()) => Ok((key, root)),
        Err(error) => Err(refusal(error)),
    })
}

/// Whether [`new_code`] would make a new code now, before its person sees it.
/// Signs and keeps nothing.
pub fn may_renew(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
    typed: Option<&str>,
) -> Result<Result<(), CodeRefusal>, FirstError> {
    Ok(renews(sidecar, keeper, typed)?.map(|_| ()))
}

/// Makes `next`, which its person said they saved, the group's code, on the
/// first computer: with the code of now as `typed`, or with the seed this
/// computer still holds when none was typed. The old one opens nothing on any
/// device that hears of it, and no copy of either stays here. Who belongs
/// does not change. An error means nothing changed.
pub fn new_code(
    sidecar: &Sidecar,
    keeper: &dyn CodeKeeper,
    typed: Option<&str>,
    next: &NextCode,
) -> Result<Result<(), CodeRefusal>, FirstError> {
    let _alone = alone(sidecar);
    let (key, root) = match renews(sidecar, keeper, typed)? {
        Ok(opened) => opened,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let root = match root.move_to(&key, root.first(), &next.0) {
        Ok(root) => root,
        Err(error) => return Ok(Err(refusal(error))),
    };
    // Both or neither: once the move is kept, the old code is used up.
    sidecar.atomically(|| {
        sidecar.take_household(Some(&root), &[], &[])?;
        if typed.is_some() {
            settled(sidecar, &root)?;
        }
        Ok::<_, HouseholdError>(())
    })?;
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
        .or_else(|| super::relink::Places::stored(sidecar).name_of(&first));
    Ok(Some(name))
}

#[cfg(test)]
mod tests;

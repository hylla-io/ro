//! The household's part in a sync run: [`HouseholdService`] holds this
//! device's copy of the record (`household.json`) and exchanges it with the
//! Mac it is paired with, but only when that Mac's hello names the feature.
//! A Mac from before never sees the call.
//!
//! Nothing here changes which Mac the rooms and tabs come from: that stays
//! the Mac this device is paired with. The record only lets it list every
//! device, and keeps the introductions the Mac makes, for later.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ro_sync::client::{self, PairingLink, SyncError};
use ro_sync::household::branch::Chosen;
use ro_sync::household::first::{older_move, CodeRefusal};
use ro_sync::household::hushall::{Clock, CodeError, SystemClock};
use ro_sync::household::phone::{self, PhoneExchanged, PhoneHousehold, PhoneMe};
use ro_sync::household::relink::{AskSender, Rings, Turns, LOOK_EVERY};
use serde::{Deserialize, Serialize};

use crate::backend::{HOUSEHOLD_FILE, RINGS_FILE};
use crate::contract::{FirstChoice, GroupMoved, GroupSplit, HouseholdDevice};
use crate::files;

/// How long a Mac's answer that it has no household holds before its hello
/// is read again: it may have been updated since.
pub const RECHECK_AFTER: Duration = Duration::from_secs(60 * 60);
/// The largest household file read: a copy at every one of its limits at
/// once ([`phone::MAX_PHONE_BYTES`]), the Mac's id beside it, and a MiB to
/// spare. A household within its limits never reads as empty. About 69 MiB.
pub(crate) const MAX_FILE_BYTES: u64 = (phone::MAX_PHONE_BYTES + 1024 + 1024 * 1024) as u64;

/// The largest file of [`Rings`] read.
const MAX_RINGS_BYTES: u64 = 1024;

/// How soon this device looks again for the first computer while its Mac
/// refuses the household.
pub const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// The household calls to one Mac.
pub trait HouseholdMac {
    /// The Mac these calls go to.
    fn mac_id(&self) -> &str;
    /// Whether its hello names the household.
    fn offers_household(&mut self) -> Result<bool, SyncError>;
    /// One household exchange ([`phone::exchange`]).
    fn exchange(
        &mut self,
        kept: &mut PhoneHousehold,
        me: PhoneMe<'_>,
    ) -> Result<PhoneExchanged, SyncError>;
    /// This phone's leave, sent in one exchange ([`phone::leave`]).
    fn leave(&mut self, kept: &mut PhoneHousehold, me: PhoneMe<'_>) -> Result<(), SyncError>;
}

/// The real calls, over the pairing's tailnet path.
pub struct LinkHousehold<'a> {
    pub link: &'a PairingLink,
}

impl HouseholdMac for LinkHousehold<'_> {
    fn mac_id(&self) -> &str {
        &self.link.mac_id
    }

    /// A Mac from before a device's id was its key runs a build from
    /// before: this phone does not exchange with it.
    fn offers_household(&mut self) -> Result<bool, SyncError> {
        Ok(ro_sync::household::offers_household(
            &client::hello(self.link)?.features,
        ))
    }

    fn exchange(
        &mut self,
        kept: &mut PhoneHousehold,
        me: PhoneMe<'_>,
    ) -> Result<PhoneExchanged, SyncError> {
        phone::exchange(self.link, kept, me, &SystemClock::new())
    }

    fn leave(&mut self, kept: &mut PhoneHousehold, me: PhoneMe<'_>) -> Result<(), SyncError> {
        phone::leave(self.link, kept, me, &SystemClock::new())
    }
}

/// The file: the copy, and the Mac it came through.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    mac: Option<String>,
    /// The Mac it came through before the group's first computer changed,
    /// until the new pairing is kept: a phone stopped between the two finds
    /// its copy, and finishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was: Option<String>,
    #[serde(default)]
    household: PhoneHousehold,
}

struct Inner {
    saved: Saved,
    /// What the Mac's hello said, and when it was read.
    offered: Option<(String, bool, Instant)>,
    /// The last exchange found the Mac in another group than the one this
    /// device first learned ([`SyncError::GroupChanged`]): it must pair
    /// again.
    group_changed: bool,
    /// When this device last looked for the first computer.
    looked: Option<Instant>,
    /// Where the searches for the first computer stand on the ring of places.
    /// They have a small file of their own: it is written at each question, so
    /// an app that closes in the middle of a look goes on from there.
    rings: Rings,
    /// The file that was read holds a group an older ro moved.
    moved_by_older: bool,
    /// How the Mac answered the household last, since the app started.
    proof: Option<(String, Proof)>,
}

/// What a Mac's last answer to the household says of whether it is still the
/// group's first computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proof {
    /// It took part, as the member it is.
    Given,
    /// It did not answer, or said why itself: nothing to add.
    Silent,
    /// It answered, and did not take part.
    Refused,
}

impl Proof {
    fn of(result: &Result<Option<PhoneExchanged>, SyncError>) -> Self {
        match result {
            Ok(Some(_)) => Self::Given,
            // Its hello no longer names the household.
            Ok(None) => Self::Refused,
            Err(error) if speaks_for_itself(error) => Self::Silent,
            Err(_) => Self::Refused,
        }
    }
}

/// Whether `error`, from a household exchange, tells the person all there is
/// to tell: the Mac is out of reach, its sync is off, a clock is wrong, this
/// device was removed by the first computer's signed word, or this device's
/// own state failed.
pub fn speaks_for_itself(error: &SyncError) -> bool {
    matches!(
        error,
        SyncError::Unreachable
            | SyncError::MacSyncOff
            | SyncError::Clock { .. }
            | SyncError::MacFailed(410)
            | SyncError::Store
            | SyncError::Profile(_)
            | SyncError::State(_)
            | SyncError::Random(_)
    )
}

/// What the household's part of a run brought ([`HouseholdService::prepare`]).
#[derive(Debug)]
pub struct Prepared {
    /// The pairing with the group's new first computer.
    pub linked: Option<PairingLink>,
    /// Why the Mac did not take part, when that tells the person all there is
    /// to tell.
    pub said: Option<SyncError>,
    /// Whether history, tabs and rooms go to that Mac in this run.
    pub may_send: bool,
}

/// This device's copy of the household behind a lock.
pub struct HouseholdService {
    dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    /// One exchange at a time.
    exchanging: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// See [`HouseholdService::cut_off`].
fn cut_off(saved: &Saved, mac_id: &str) -> bool {
    if saved.mac.as_deref() == Some(mac_id) {
        saved.household.first_elsewhere().is_some() || saved.household.out().is_some()
    } else {
        saved.was.as_deref() == Some(mac_id)
    }
}

impl HouseholdService {
    /// Reads `household.json` from `dir`; missing or unreadable reads as
    /// empty, and the next exchange brings the record again.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(HOUSEHOLD_FILE);
        let saved: Saved = files::read_json(&path, MAX_FILE_BYTES).unwrap_or_default();
        let service = Self::with(saved, Some(dir.to_owned()));
        {
            let mut inner = lock(&service.inner);
            inner.rings =
                files::read_json(&dir.join(RINGS_FILE), MAX_RINGS_BYTES).unwrap_or_default();
            // Read apart, and only when no first computer could be read.
            inner.moved_by_older = inner.saved.household.root.is_none()
                && files::read_json::<serde_json::Value>(&path, MAX_FILE_BYTES)
                    .is_some_and(|file| older_move(&file["household"]["root"].to_string()));
        }
        service
    }

    /// A service that writes nothing (tests).
    pub fn in_memory() -> Self {
        Self::with(Saved::default(), None)
    }

    fn with(saved: Saved, dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            inner: Mutex::new(Inner {
                saved,
                offered: None,
                group_changed: false,
                looked: None,
                rings: Rings::default(),
                moved_by_older: false,
                proof: None,
            }),
            exchanging: Mutex::new(()),
        }
    }

    fn save(&self, saved: &Saved) {
        let Some(dir) = &self.dir else {
            return;
        };
        let written = serde_json::to_vec(saved)
            .map_err(std::io::Error::other)
            .and_then(|bytes| files::write_private(&dir.join(HOUSEHOLD_FILE), &bytes));
        if let Err(error) = written {
            eprintln!("ro-mobile: the household was not saved: {error}");
        }
    }

    /// Keeps where the searches stand.
    fn keep_rings(&self, rings: Rings) {
        lock(&self.inner).rings = rings;
        let Some(dir) = &self.dir else {
            return;
        };
        let written = serde_json::to_vec(&rings)
            .map_err(std::io::Error::other)
            .and_then(|bytes| files::write_private(&dir.join(RINGS_FILE), &bytes));
        if let Err(error) = written {
            eprintln!("ro-mobile: the search was not saved: {error}");
        }
    }

    /// The group this device is in was moved by an older ro, in a form this
    /// one cannot check: it is in no group until its person starts over.
    pub fn moved_by_older(&self) -> bool {
        let inner = lock(&self.inner);
        inner.moved_by_older && inner.saved.household.root.is_none()
    }

    /// One household exchange with `mac`, when its hello names the
    /// household. Its hello is read once, and again after
    /// [`RECHECK_AFTER`] while it said no. Ok(None): the Mac has none.
    pub fn sync(
        &self,
        mac: &mut dyn HouseholdMac,
        me: PhoneMe<'_>,
        now: Instant,
    ) -> Result<Option<PhoneExchanged>, SyncError> {
        let _one = lock(&self.exchanging);
        let result = self.sync_one(mac, me, now);
        let proof = Proof::of(&result);
        lock(&self.inner).proof = Some((mac.mac_id().to_owned(), proof));
        result
    }

    fn sync_one(
        &self,
        mac: &mut dyn HouseholdMac,
        me: PhoneMe<'_>,
        now: Instant,
    ) -> Result<Option<PhoneExchanged>, SyncError> {
        let mac_id = mac.mac_id().to_owned();
        let known = lock(&self.inner)
            .offered
            .as_ref()
            .filter(|(id, offers, at)| {
                *id == mac_id && (*offers || now.saturating_duration_since(*at) < RECHECK_AFTER)
            })
            .map(|(_, offers, _)| *offers);
        let offers = match known {
            Some(offers) => offers,
            None => {
                let offers = mac.offers_household()?;
                lock(&self.inner).offered = Some((mac_id.clone(), offers, now));
                offers
            }
        };
        if !offers {
            return Ok(None);
        }
        let mut household = {
            let inner = lock(&self.inner);
            match inner.saved.mac.as_deref() {
                Some(mac) if mac == mac_id => inner.saved.household.clone(),
                // A copy that came through another Mac is not this one's.
                _ => PhoneHousehold::default(),
            }
        };
        let before = household.rivals.clone();
        let result = mac.exchange(&mut household, me);
        if let Err(SyncError::MacFailed(404)) = result {
            // An older build again: read its hello next time.
            lock(&self.inner).offered = None;
        }
        lock(&self.inner).group_changed = matches!(result, Err(SyncError::GroupChanged));
        let changed = match &result {
            Ok(_) => true,
            // The first computer itself said this phone no longer belongs:
            // what it introduced is gone. No other refusal changes anything.
            Err(SyncError::MacFailed(410)) => true,
            // It follows another branch of the group: kept, so the person is
            // asked.
            Err(_) => household.rivals != before,
        };
        if changed {
            let mut inner = lock(&self.inner);
            inner.saved = Saved {
                mac: Some(mac_id),
                was: None,
                household,
            };
            self.save(&inner.saved);
        }
        result.map(Some)
    }

    /// Whether nothing goes to Mac `mac_id` any more, though this device is
    /// paired with it: another computer is the group's first one now. That
    /// Mac may be in the wrong hands.
    pub fn cut_off(&self, mac_id: &str) -> bool {
        cut_off(&lock(&self.inner).saved, mac_id)
    }

    /// Whether this device is a member that took part through Mac `mac_id`.
    fn is_member_through(inner: &Inner, mac_id: &str) -> bool {
        inner.saved.mac.as_deref() == Some(mac_id) && inner.saved.household.joined
    }

    /// Whether history, tabs and rooms may go to Mac `mac_id`. A member sends
    /// them only while that Mac is first as far as it knows, and took part in
    /// the last household exchange since the app started: one that does not
    /// did not prove that it is still first. A device that is no member
    /// (paired with a computer that is not the first) syncs as it did.
    pub fn may_send(&self, mac_id: &str) -> bool {
        let inner = lock(&self.inner);
        if cut_off(&inner.saved, mac_id) {
            return false;
        }
        !Self::is_member_through(&inner, mac_id)
            || matches!(&inner.proof, Some((mac, Proof::Given)) if mac == mac_id)
    }

    /// Whether Mac `mac_id` answers but does not prove that it is still the
    /// first computer: nothing goes to it, and the person is told.
    pub fn unproven(&self, mac_id: &str) -> bool {
        let inner = lock(&self.inner);
        Self::is_member_through(&inner, mac_id)
            && matches!(&inner.proof, Some((mac, Proof::Refused)) if mac == mac_id)
    }

    /// The household's part of a run, before any history, tab or room goes
    /// out. A look for the first computer that is due comes first of all: the
    /// Mac this device is paired with may be stolen and answer as before, and
    /// another one that is awake knows better. Then the exchange with that Mac
    /// (on a full run, and before a change goes to a Mac that has not proved
    /// itself since the app started), unless another computer is first now;
    /// and a look at once when the exchange said so. The caller keeps the new
    /// pairing and says so ([`Self::relinked`]), and sends this Mac nothing
    /// more unless [`Prepared::may_send`].
    pub fn prepare(
        &self,
        mac: &mut dyn HouseholdMac,
        me: PhoneMe<'_>,
        full: bool,
        now: Instant,
        clock: &dyn Clock,
        send: &mut AskSender<'_>,
    ) -> Prepared {
        let mac_id = mac.mac_id().to_owned();
        let linked = self.look(&mac_id, now, clock, send);
        if linked.is_some() {
            return Prepared {
                linked,
                said: None,
                may_send: false,
            };
        }
        let mut said = None;
        if !self.cut_off(&mac_id) && (full || !self.may_send(&mac_id)) {
            said = match self.sync(mac, me, now) {
                Ok(_) => None,
                Err(SyncError::MacFailed(410)) => Some(SyncError::Unauthorized),
                Err(error) => Some(error).filter(speaks_for_itself),
            };
        }
        let linked = self.look(&mac_id, now, clock, send);
        // Out of reach for the household is out of reach for all.
        let may_send = linked.is_none()
            && !matches!(said, Some(SyncError::Unreachable))
            && self.may_send(&mac_id);
        Prepared {
            linked,
            said,
            may_send,
        }
    }

    /// Looks for the group's first computer when it is time: at once when
    /// this device knows that another one than Mac `mac_id` is first, every
    /// [`LOOK_AGAIN`] while that Mac refuses the household, else every
    /// [`LOOK_EVERY`]. That Mac is asked too only when it did not take part
    /// in the last exchange: else the exchange asks it. The pairing with the
    /// first computer, when it kept this device: the caller keeps it, then
    /// says so ([`Self::relinked`]). Nobody links again.
    fn look(
        &self,
        mac_id: &str,
        now: Instant,
        clock: &dyn Clock,
        send: &mut AskSender<'_>,
    ) -> Option<PairingLink> {
        let _one = lock(&self.exchanging);
        let (mut household, rings, skips_own) = {
            let mut inner = lock(&self.inner);
            let cut = cut_off(&inner.saved, mac_id);
            if !cut && inner.saved.mac.as_deref() != Some(mac_id) {
                return None;
            }
            let interrupted = inner.saved.mac.as_deref() != Some(mac_id);
            let refused = matches!(&inner.proof, Some((_, Proof::Refused)));
            let every = if refused { LOOK_AGAIN } else { LOOK_EVERY };
            let due = inner
                .looked
                .is_none_or(|at| now.saturating_duration_since(at) >= every);
            if !(due || interrupted || phone::must_look(&inner.saved.household)) {
                return None;
            }
            inner.looked = Some(now);
            let failed = matches!(
                &inner.proof,
                Some((mac, Proof::Refused | Proof::Silent)) if mac == mac_id
            );
            (inner.saved.household.clone(), inner.rings, !failed && !cut)
        };
        let before = household.clone();
        let mut turns = Turns::new(rings, |rings| self.keep_rings(rings));
        // Each piece of news is on the disk before the next question is put.
        let mut keep = |heard: &PhoneHousehold| {
            let mut inner = lock(&self.inner);
            inner.saved.household = heard.clone();
            self.save(&inner.saved);
        };
        let link = phone::look(
            &mut household,
            &mut turns,
            skips_own,
            clock,
            send,
            &mut keep,
        );
        if household != before {
            let mut inner = lock(&self.inner);
            inner.saved.household = household;
            if let Some(link) = &link {
                let was = inner.saved.mac.replace(link.mac_id.clone());
                // Two in a row, neither kept: the pairing is the first one's.
                if inner.saved.was.is_none() {
                    inner.saved.was = was;
                }
                inner.offered = None;
                inner.group_changed = false;
            }
            self.save(&inner.saved);
        }
        link
    }

    /// Two computers say that they are first, by name.
    pub fn split(&self) -> Option<GroupSplit> {
        let inner = lock(&self.inner);
        inner.saved.household.split().map(|split| GroupSplit {
            followed: split.followed,
            other: split.other,
        })
    }

    /// The person typed the code of now to say which of two first computers
    /// is theirs ([`phone::choose`]). The code is not kept. After
    /// [`FirstChoice::Switched`] and [`FirstChoice::Looking`] the next run
    /// looks for that computer.
    pub fn choose(&self, typed: &str, clock: &dyn Clock, send: &mut AskSender<'_>) -> FirstChoice {
        let _one = lock(&self.exchanging);
        let (mut household, rings) = {
            let inner = lock(&self.inner);
            (inner.saved.household.clone(), inner.rings)
        };
        let mut turns = Turns::new(rings, |rings| self.keep_rings(rings));
        let chosen = phone::choose(&mut household, typed, &mut turns, clock, send);
        let mut inner = lock(&self.inner);
        if inner.saved.household != household {
            inner.saved.household = household;
            self.save(&inner.saved);
        }
        if matches!(chosen, Chosen::Switched | Chosen::Looking) {
            inner.looked = None;
            inner.group_changed = false;
        }
        match chosen {
            Chosen::Switched => FirstChoice::Switched,
            Chosen::Kept => FirstChoice::Kept,
            Chosen::Looking => FirstChoice::Looking,
            Chosen::Refused(CodeRefusal::Typed(CodeError::Character)) => FirstChoice::Character,
            Chosen::Refused(CodeRefusal::Typed(CodeError::Length)) => FirstChoice::Length,
            Chosen::Refused(CodeRefusal::Typed(CodeError::Check)) => FirstChoice::Slip,
            Chosen::Refused(CodeRefusal::Replaced) => FirstChoice::Replaced,
            Chosen::Refused(_) => FirstChoice::Wrong,
        }
    }

    /// The pairing [`Self::look`] gave is kept.
    pub fn relinked(&self) {
        let mut inner = lock(&self.inner);
        if inner.saved.was.take().is_some() {
            self.save(&inner.saved);
        }
    }

    /// Another computer than the one this device is paired with is first
    /// now, or it is and did not keep this device. `now` in Unix seconds.
    pub fn moved(&self, now: i64) -> Option<GroupMoved> {
        let inner = lock(&self.inner);
        let household = &inner.saved.household;
        let out = household.out();
        let kept_out = out.is_some();
        out.or_else(|| household.first_elsewhere())
            .map(|name| GroupMoved {
                name,
                out: kept_out,
                long: !kept_out && household.looks_long(now),
            })
    }

    /// Whether the last exchange found the Mac in another group: this
    /// device must pair again ([`SyncError::GroupChanged`]).
    pub fn group_changed(&self) -> bool {
        lock(&self.inner).group_changed
    }

    /// Every device of the household while this device is paired with Mac
    /// `mac_id`, for Settings; `last_seen` says when the Mac last heard
    /// from a device, where it said.
    pub fn devices(
        &self,
        mac_id: &str,
        last_seen: impl Fn(&str) -> Option<i64>,
    ) -> Vec<HouseholdDevice> {
        let inner = lock(&self.inner);
        if inner.saved.mac.as_deref() != Some(mac_id) {
            return Vec::new();
        }
        inner
            .saved
            .household
            .devices()
            .into_iter()
            .map(|device| HouseholdDevice {
                last_seen: last_seen(&device.id),
                id: device.id,
                name: device.name,
                kind: device.kind,
                this_device: device.this_device,
                keeps_rooms: device.keeps_rooms,
                known_through: device.known_through,
                first: device.first,
                calls_itself: device.calls_itself,
            })
            .collect()
    }

    /// Leaves the group from this phone, as its person unpairs it: its
    /// leave goes to `mac` in one exchange, when this phone is a member
    /// there. Best effort: the phone unpairs whatever this returns, and the
    /// first computer can remove it all the same.
    pub fn leave(&self, mac: &mut dyn HouseholdMac, me: PhoneMe<'_>) -> Result<(), SyncError> {
        let _one = lock(&self.exchanging);
        let mut household = {
            let inner = lock(&self.inner);
            if inner.saved.mac.as_deref() != Some(mac.mac_id()) {
                return Ok(());
            }
            inner.saved.household.clone()
        };
        mac.leave(&mut household, me)
    }

    /// Forgets the copy, as the person unpairs this device.
    pub fn forget(&self) {
        let mut inner = lock(&self.inner);
        inner.saved = Saved::default();
        inner.offered = None;
    }
}

#[cfg(test)]
mod tests;

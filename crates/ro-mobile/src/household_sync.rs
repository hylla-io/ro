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
use ro_sync::household::hushall::{Clock, SystemClock};
use ro_sync::household::phone::{self, PhoneExchanged, PhoneHousehold, PhoneMe};
use ro_sync::household::relink::{AskSender, LOOK_EVERY};
use serde::{Deserialize, Serialize};

use crate::backend::HOUSEHOLD_FILE;
use crate::contract::{GroupMoved, HouseholdDevice};
use crate::files;

/// How long a Mac's answer that it has no household holds before its hello
/// is read again: it may have been updated since.
pub const RECHECK_AFTER: Duration = Duration::from_secs(60 * 60);
/// The largest household file read: a copy at every one of its limits at
/// once ([`phone::MAX_PHONE_BYTES`]), the Mac's id beside it, and a MiB to
/// spare. A household within its limits never reads as empty. About 67 MiB.
pub(crate) const MAX_FILE_BYTES: u64 = (phone::MAX_PHONE_BYTES + 1024 + 1024 * 1024) as u64;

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
        let saved = files::read_json(&dir.join(HOUSEHOLD_FILE), MAX_FILE_BYTES).unwrap_or_default();
        Self::with(saved, Some(dir.to_owned()))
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
            Err(_) => false,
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

    /// Looks for the group's first computer when it is time: at once when
    /// this device knows that another one than Mac `mac_id` is first, else
    /// every [`LOOK_EVERY`]. `answered`: that Mac answered in this run. The
    /// pairing with the first computer, when it kept this device: the caller
    /// keeps it, then says so ([`Self::relinked`]). Nobody links again.
    pub fn look(
        &self,
        mac_id: &str,
        answered: bool,
        now: Instant,
        clock: &dyn Clock,
        send: &mut AskSender<'_>,
    ) -> Option<PairingLink> {
        let _one = lock(&self.exchanging);
        let (mut household, answered) = {
            let mut inner = lock(&self.inner);
            let cut = cut_off(&inner.saved, mac_id);
            if !cut && inner.saved.mac.as_deref() != Some(mac_id) {
                return None;
            }
            let interrupted = inner.saved.mac.as_deref() != Some(mac_id);
            let due = inner
                .looked
                .is_none_or(|at| now.saturating_duration_since(at) >= LOOK_EVERY);
            if !(due || interrupted || phone::must_look(&inner.saved.household)) {
                return None;
            }
            inner.looked = Some(now);
            (inner.saved.household.clone(), answered && !cut)
        };
        let before = household.clone();
        let link = phone::look(&mut household, answered, clock, send);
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

    /// The pairing [`Self::look`] gave is kept.
    pub fn relinked(&self) {
        let mut inner = lock(&self.inner);
        if inner.saved.was.take().is_some() {
            self.save(&inner.saved);
        }
    }

    /// Another computer than the one this device is paired with is first
    /// now, or it is and did not keep this device.
    pub fn moved(&self) -> Option<GroupMoved> {
        let inner = lock(&self.inner);
        let household = &inner.saved.household;
        let out = household.out();
        let kept_out = out.is_some();
        out.or_else(|| household.first_elsewhere())
            .map(|name| GroupMoved {
                name,
                out: kept_out,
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

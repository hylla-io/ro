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
use ro_sync::household::hushall::SystemClock;
use ro_sync::household::phone::{self, PhoneExchanged, PhoneHousehold, PhoneMe};
use ro_sync::wire::{FEATURE_HOUSEHOLD, FEATURE_HOUSEHOLD_FIRST, FEATURE_HOUSEHOLD_SIGNED};
use serde::{Deserialize, Serialize};

use crate::backend::HOUSEHOLD_FILE;
use crate::contract::HouseholdDevice;
use crate::files;

/// How long a Mac's answer that it has no household holds before its hello
/// is read again: it may have been updated since.
pub const RECHECK_AFTER: Duration = Duration::from_secs(60 * 60);
/// The largest household file read: a household at every bound
/// ([`ro_sync::household::hushall::MAX_HOUSEHOLD_BYTES`]: every heavy writer
/// and every other device that may stand at its bound, and every admission,
/// removal and leave), with an eighth more for the file's own framing,
/// fits, so a household within them never reads as empty. About 71.5 MiB.
pub(crate) const MAX_FILE_BYTES: u64 = (ro_sync::household::hushall::MAX_HOUSEHOLD_BYTES
    + ro_sync::household::hushall::MAX_HOUSEHOLD_BYTES / 8)
    as u64;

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
        let features = client::hello(self.link)?.features;
        let offers = |word: &str| features.iter().any(|feature| feature == word);
        Ok(offers(FEATURE_HOUSEHOLD)
            && offers(FEATURE_HOUSEHOLD_SIGNED)
            && offers(FEATURE_HOUSEHOLD_FIRST))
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
            // Turned away: what it introduced is gone.
            Err(SyncError::Unauthorized | SyncError::MacFailed(410)) => true,
            Err(_) => false,
        };
        if changed {
            let mut inner = lock(&self.inner);
            inner.saved = Saved {
                mac: Some(mac_id),
                household,
            };
            self.save(&inner.saved);
        }
        result.map(Some)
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

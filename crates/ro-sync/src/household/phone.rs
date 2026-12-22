//! A phone's part in the household: it exchanges the record with the
//! computer it is paired with, names itself in it, and keeps the
//! introductions that computer makes for it ([`super`]).
//!
//! A phone calls [`exchange`] only when that computer's hello names
//! [`FEATURE_HOUSEHOLD`](crate::wire::FEATURE_HOUSEHOLD): a computer from
//! before never sees the call. The phone keeps its copy in one file of its
//! own ([`PhoneHousehold`]); its pairing file is not touched. Which computer
//! keeps the rooms does not change here: the phone still syncs rooms and
//! tabs with the computer it is paired with.

use hushall::introduce::MAX_INTRODUCTIONS;
use hushall::{Clock, Corrected, DeviceField, DeviceId, ExchangeError, Household, Key, Member};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{clock_secs, library, opened};
use crate::client::{Connection, PairingLink, SyncError};
use crate::wire::{self, HouseholdResponse, HOUSEHOLD_PATH};

/// A phone's copy of the household and what it was introduced to, as its
/// file keeps it. Every field may be missing: a file from before reads as
/// empty, and the next exchange brings the record again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneHousehold {
    /// The records, each on its own, so one this build cannot read does
    /// not lose the rest.
    #[serde(default)]
    pub records: Vec<Value>,
    /// The member id of the computer it exchanges with, once that one said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<String>,
    /// Seconds to add to this clock when signing for that computer, from
    /// its signed clock answer.
    #[serde(default)]
    pub offset_secs: i64,
    /// The devices it was introduced to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<Known>,
}

/// One device a phone was introduced to.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// The member id of that device.
    pub device: String,
    /// The introduction it came in.
    pub id: String,
    /// The member id of the computer that introduced the two.
    pub by: String,
    /// The secret the two share, base64. It stays in this file.
    pub secret: String,
    /// When it came, in Unix seconds.
    pub at: i64,
}

impl std::fmt::Debug for Known {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Known")
            .field("device", &self.device)
            .field("id", &self.id)
            .field("by", &self.by)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// What a phone says of itself in the household.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhoneMe<'a> {
    /// What it is, as UIKit names it ("iPhone", "iPad").
    pub kind: Option<&'a str>,
    /// The name its person chose; None while they chose none, and the
    /// computer's label for it shows.
    pub name: Option<&'a str>,
}

/// What one exchange did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhoneExchanged {
    /// Records new here.
    pub kept: usize,
    /// Introductions new here.
    pub introduced: usize,
}

/// One device as the phone lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownDevice {
    /// Its member id: for a phone, the id it was linked under.
    pub id: String,
    /// The name it says, or the one it was linked under.
    pub name: Option<String>,
    /// What it says it is ("mac", "iPhone").
    pub kind: Option<String>,
    /// It is this phone.
    pub this_device: bool,
    /// It keeps the rooms: the household names it the runner of the library.
    pub keeps_rooms: bool,
    /// The name of the computer that introduced this phone to it.
    pub known_through: Option<String>,
}

impl PhoneHousehold {
    /// The household as kept.
    pub fn household(&self) -> Household {
        let mut household = Household::new();
        household.merge(
            self.records
                .iter()
                .filter_map(|value| serde_json::from_value(value.clone()).ok()),
        );
        household
    }

    /// Every device of the household, the one that keeps the rooms first,
    /// then this phone, then the rest by name. `me` is the id this phone
    /// was linked under.
    pub fn devices(&self, me: &str) -> Vec<KnownDevice> {
        let household = self.household();
        let keeper = library()
            .and_then(|library| household.assignment(&library))
            .map(|assignment| assignment.runner);
        let name_of = |id: &str| {
            DeviceId::new(id)
                .ok()
                .and_then(|id| household.device(&id))
                .and_then(|device| device.shown_name().map(str::to_owned))
        };
        let mut devices: Vec<KnownDevice> = household
            .devices()
            .into_iter()
            .map(|device| {
                let known_through = self
                    .known
                    .iter()
                    .find(|known| known.device == device.id.as_str())
                    .and_then(|known| name_of(&known.by));
                KnownDevice {
                    this_device: device.id.as_str() == me,
                    keeps_rooms: keeper.as_ref() == Some(&device.id),
                    name: device.shown_name().map(str::to_owned),
                    kind: device.shown_kind().map(str::to_owned),
                    id: device.id.to_string(),
                    known_through,
                }
            })
            .collect();
        devices.sort_by(|x, y| {
            (!x.keeps_rooms, !x.this_device, &x.name, &x.id).cmp(&(
                !y.keeps_rooms,
                !y.this_device,
                &y.name,
                &y.id,
            ))
        });
        devices
    }

    /// Forgets every introduction, as when the computer it is paired with
    /// no longer takes this phone.
    pub fn forget_known(&mut self) {
        self.known.clear();
    }
}

/// One household exchange with the computer `link` names. Call it only when
/// that computer's hello names the household feature.
pub fn exchange(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
) -> Result<PhoneExchanged, SyncError> {
    exchange_by(link, kept, me, clock, &mut |body, offset_secs| {
        Connection::by_their_clock(link, offset_secs).exchange("POST", HOUSEHOLD_PATH, body)
    })
}

/// [`exchange`] with the request sent by `send`: given the body and the
/// seconds to add to this clock when stamping it, the verified answer.
pub(crate) fn exchange_by(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
    send: &mut super::Sender<'_>,
) -> Result<PhoneExchanged, SyncError> {
    let own = DeviceId::new(link.device_id.as_str()).map_err(|_| SyncError::Protocol)?;
    let peer = kept
        .keeper
        .as_deref()
        .and_then(|keeper| DeviceId::new(keeper).ok())
        .or_else(|| DeviceId::new(link.mac_id.as_str()).ok())
        .ok_or(SyncError::Protocol)?;
    let mut offset = kept.offset_secs;
    let mut asked_clock = false;
    let (mut member, offer, corrected, reply) = loop {
        let corrected = Corrected::new(clock, offset.saturating_mul(1000));
        let mut member = Member::new(own.clone(), kept.household());
        tend(&mut member, &corrected, me);
        let offer = match member.offer(&peer) {
            Ok(offer) => offer,
            // The computer it is paired with was removed: nothing to say.
            Err(ExchangeError::Removed) => return Err(SyncError::Unauthorized),
            Err(_) => return Err(SyncError::Protocol),
        };
        let body = request(&offer.body, link, &own, kept, &peer)?;
        match send(&body, offset) {
            Ok(reply) => break (member, offer, corrected, reply),
            // Its time came signed by it: stamp by it and offer again.
            Err(SyncError::Clock { now }) if !asked_clock => {
                asked_clock = true;
                offset = now.saturating_sub(clock_secs(clock));
            }
            // It removed this phone: what it introduced is void.
            Err(error @ (SyncError::Unauthorized | SyncError::MacFailed(410))) => {
                kept.forget_known();
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    };
    let response: HouseholdResponse = wire::decode(&reply)?;
    response.validate()?;
    let keeper = DeviceId::new(response.member.as_str()).map_err(|_| SyncError::Protocol)?;
    let exchanged = member
        .take_answer(&corrected, &keeper, &offer, &reply)
        .map_err(|_| SyncError::Protocol)?;
    let household = member.household();
    kept.records = household
        .records()
        .filter_map(|record| serde_json::to_value(record).ok())
        .collect();
    kept.keeper = Some(keeper.to_string());
    kept.offset_secs = offset;
    // What a removal ended goes: either side, or the computer that made it.
    kept.known.retain(|known| {
        let gone = |id: &str| {
            DeviceId::new(id)
                .ok()
                .is_none_or(|id| household.is_removed(&id))
        };
        !gone(&known.device) && !gone(&known.by)
    });
    let mut introduced = 0;
    let now = clock_secs(clock);
    for introduction in &response.introductions {
        let Some(secret) = opened(household, &own, &keeper, link.secret(), introduction) else {
            continue;
        };
        let fresh = Known {
            device: introduction.with.to_string(),
            id: introduction.id.clone(),
            by: keeper.to_string(),
            secret: crate::auth::b64(&secret),
            at: now,
        };
        match kept
            .known
            .iter_mut()
            .find(|known| known.device == fresh.device)
        {
            Some(held) if held.id == fresh.id => continue,
            Some(held) => *held = fresh,
            None => kept.known.push(fresh),
        }
        introduced += 1;
    }
    Ok(PhoneExchanged {
        kept: exchanged.kept.len(),
        introduced,
    })
}

/// The request body: hushåll's offer, with who sends it and what it holds.
fn request(
    offer: &[u8],
    link: &PairingLink,
    own: &DeviceId,
    kept: &PhoneHousehold,
    peer: &DeviceId,
) -> Result<Vec<u8>, SyncError> {
    let mut body: Value = serde_json::from_slice(offer).map_err(|_| SyncError::Protocol)?;
    let fields = body.as_object_mut().ok_or(SyncError::Protocol)?;
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("device_id".into(), json!(link.device_id));
    fields.insert("member".into(), json!(own.as_str()));
    let introduced: Vec<&str> = kept
        .known
        .iter()
        .filter(|known| known.by == peer.as_str())
        .map(|known| known.id.as_str())
        .take(MAX_INTRODUCTIONS)
        .collect();
    if !introduced.is_empty() {
        fields.insert("introduced".into(), json!(introduced));
    }
    serde_json::to_vec(&body).map_err(|_| SyncError::Protocol)
}

/// Writes what the phone says of itself where its copy lacks it or has it
/// otherwise. Its name goes only when its person chose one: until then the
/// computer's label for it shows.
fn tend(member: &mut Member, clock: &dyn Clock, me: PhoneMe<'_>) {
    let own = member.me().clone();
    if !member.household().is_member(&own) {
        member
            .edit(
                clock,
                Key::Device(own.clone(), DeviceField::Joined),
                json!(true),
            )
            .ok();
    }
    let device = member.household().device(&own);
    if let Some(kind) = me.kind {
        if device.as_ref().and_then(|d| d.kind.as_deref()) != Some(kind) {
            member
                .edit(
                    clock,
                    Key::Device(own.clone(), DeviceField::Kind),
                    json!(kind),
                )
                .ok();
        }
    }
    let name = me
        .name
        .and_then(|name| crate::identity::chosen_name(name).ok());
    if let Some(name) = name {
        if device.as_ref().and_then(|d| d.name.as_deref()) != Some(name.as_str()) {
            member
                .edit(clock, Key::Device(own, DeviceField::Name), json!(name))
                .ok();
        }
    }
}

#[cfg(test)]
mod tests;

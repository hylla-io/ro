//! A phone's part in the household: it exchanges the record with the
//! computer it is paired with, names itself in it, and keeps the
//! introductions that computer makes for it ([`super`]).
//!
//! A phone calls [`exchange`] only when that computer's hello names
//! [`FEATURE_HOUSEHOLD_FIRST`](crate::wire::FEATURE_HOUSEHOLD_FIRST): a
//! computer from before never sees the call. The phone's id in the
//! household is its record key; the first computer admits it at its first
//! call. A phone paired with another computer syncs with it as before, and
//! is no member. Leaving ([`leave`]) is for good: to come back, the phone
//! pairs again, with a new key. The phone keeps its copy in one file of its
//! own ([`PhoneHousehold`]); its pairing file is not touched. Which computer
//! keeps the rooms does not change here: the phone still syncs rooms and
//! tabs with the computer it is paired with.

use hushall::introduce::MAX_INTRODUCTIONS;
use hushall::{
    Clock, Corrected, DeviceField, DeviceId, ExchangeError, Household, Key, Member, Proven,
    RecordKey, Root, Signer, Trust,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroize;

use super::branch::{self, Chosen, Rivals, Split, MAX_RIVALS_BYTES};
use super::first::CodeRefusal;
use super::relink::{self, AskSender, Heard, Place, Places, Search, Seeker, Tenure, Turns};
use super::{clock_secs, library, opened, retrust, HouseholdError};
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
    /// The seed of the key this phone signs its household records with,
    /// made at its first exchange. It stays in this file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Seed>,
    /// Who is the household's first computer: learned once from the computer
    /// this phone was paired with, then as its owner's key moved it. One a
    /// build from before wrote reads as none.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "root_or_none"
    )]
    pub root: Option<Root>,
    /// Where the group's computers were last known to listen
    /// ([`super::relink`]).
    #[serde(default, skip_serializing_if = "no_places")]
    pub places: Places,
    /// Which first computer's first whole answer settled which of those stay
    /// ([`Places::noted`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places_settled: Option<String>,
    /// Since when this phone knows the first computer of now as the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places_first: Option<relink::FirstSince>,
    /// Since when this phone looks for the first computer of now; None while it
    /// does not ([`Self::looks_long`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looking: Option<relink::FirstSince>,
    /// This phone was a member of the group once. A phone linked only to a
    /// computer that is not the first never was: who is first does not
    /// change where it syncs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
    /// What the computer it is paired with was last known to keep, so the
    /// next offer starts from there. Absent before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<hushall::Peer>,
    /// Other branches of the group this phone heard of ([`super::branch`]).
    #[serde(default, skip_serializing_if = "Rivals::is_empty")]
    pub rivals: Rivals,
}

fn root_or_none<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Root>, D::Error> {
    let value = Option::<Value>::deserialize(from)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

fn no_places(places: &Places) -> bool {
    places.0.is_empty()
}

/// A record key's seed as a file keeps it: base64, wiped from memory when
/// dropped, never shown.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Seed(String);

impl Seed {
    fn key(&self) -> Option<RecordKey> {
        let bytes = zeroize::Zeroizing::new(crate::auth::unb64(&self.0)?);
        RecordKey::from_seed(&bytes)
    }
}

impl Drop for Seed {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seed(..)")
    }
}

/// Bytes one [`Known`] takes in the phone's file at most: three ids and a
/// secret, none with a character JSON escapes, a time and the field names.
pub const MAX_KNOWN_BYTES: usize = 3 * hushall::MAX_ID_CHARS + wire::MAX_SEALED_CHARS + 96;
/// Bytes one computer's place takes in the phone's file at most: its id,
/// the texts it says (each a tailnet address or a name of at most 253
/// characters), its name (a character takes 12 at most, as JSON escapes one),
/// a time, a turn and its stamp of at most 20 digits each, its own signed word
/// (the value and a signature of 86 characters), and the field names.
pub const MAX_PLACE_BYTES: usize = hushall::MAX_ID_CHARS
    + relink::MAX_LISTEN * 256
    + hushall::MAX_NAME_CHARS * 12
    + relink::MAX_WORD_BYTES
    + 320;
/// Bytes a [`PhoneHousehold`] takes as JSON at most: every record a copy
/// keeps and the comma after each, what it knows of its computer, one
/// introduction for each device that may stand, and for all the rest (two
/// ids, a key, a seed, an offset and the field names) one KiB; who is first,
/// and the other branches it heard of; and for each of [`relink::MAX_PLACES`]
/// computers where it listens and its name.
pub const MAX_PHONE_BYTES: usize = hushall::MAX_HOUSEHOLD_BYTES
    + hushall::MAX_ROOT_BYTES
    + MAX_RIVALS_BYTES
    + relink::MAX_PLACES * MAX_PLACE_BYTES
    + hushall::MAX_RECORDS
    + hushall::MAX_PEER_BYTES
    + hushall::MAX_MEMBERS * (MAX_KNOWN_BYTES + 1)
    + 1024;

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
    /// Its id in the household: its key.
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
    /// It is the group's first computer, where devices are added and
    /// removed.
    pub first: bool,
    /// The name is one it gave itself: no one this phone trusts to name
    /// it did. The phone says it as its claim ("calls itself").
    pub calls_itself: bool,
}

impl PhoneHousehold {
    /// The household as kept, trusting the first computer its computer
    /// named, and signing with this phone's key.
    pub fn household_signing(&self) -> Household {
        self.household_with(self.key.as_ref().and_then(Seed::key).map(Signer::of))
    }

    fn household_with(&self, signer: Option<Signer>) -> Household {
        let mut household = Household::trusting(Trust {
            label: crate::auth::SCHEME.record_label,
            root: self.root.clone(),
            signer,
            families: super::key_sets::FAMILIES,
            guarded: super::GUARDED,
            heavy: super::HEAVY,
        });
        household.merge(
            self.records
                .iter()
                .filter_map(|value| serde_json::from_value(value.clone()).ok()),
        );
        household
    }

    /// The household as kept, read only.
    pub fn household(&self) -> Household {
        self.household_with(None)
    }

    /// This phone's id in the household, its key made now when none was.
    pub fn made_id(&mut self) -> Result<DeviceId, SyncError> {
        Ok(Signer::of(self.key()?).id().clone())
    }

    /// This phone's id in the household: its key; None before its first
    /// exchange made one.
    pub fn own_id(&self) -> Option<DeviceId> {
        self.key
            .as_ref()
            .and_then(Seed::key)
            .map(|key| Signer::of(key).id().clone())
    }

    /// Whether this phone is a member: the first computer admitted it, and
    /// it did not leave and was not removed.
    pub fn is_member(&self) -> bool {
        self.own_id()
            .is_some_and(|own| self.household().is_member(&own))
    }

    /// Whether this phone wrote its leave and the computer it is paired with
    /// has not taken it yet.
    pub fn leaving(&self) -> bool {
        self.own_id().is_some_and(|own| self.household().left(&own))
    }

    /// The group has another first computer now, and that one's person did
    /// not keep this phone: the name that computer shows, when known.
    pub fn out(&self) -> Option<Option<String>> {
        let own = self.own_id().filter(|_| self.joined)?;
        let household = self.household();
        let root = self.root.as_ref()?;
        (root.moved() && household.is_removed(&own) && !household.left(&own)).then(|| {
            household
                .device(root.first())
                .and_then(|device| device.shown_name().map(str::to_owned))
                .or_else(|| self.places.name_of(root.first()))
        })
    }

    /// The first computer is not the one this phone is paired with: its
    /// name, when known, while this phone looks for it.
    pub fn first_elsewhere(&self) -> Option<Option<String>> {
        let root = self
            .root
            .as_ref()
            .filter(|root| self.joined && root.moved())?;
        (self.keeper.as_deref() != Some(root.first().as_str())).then(|| {
            self.household()
                .device(root.first())
                .and_then(|device| device.shown_name().map(str::to_owned))
                .or_else(|| self.places.name_of(root.first()))
        })
    }

    /// Whether this phone looks for the first computer ([`must_look`]) for more
    /// than a day at `now`.
    pub fn looks_long(&self, now: i64) -> bool {
        let looking = self.looking.clone().filter(|_| must_look(self));
        self.root
            .as_ref()
            .zip(looking)
            .is_some_and(|(root, since)| {
                relink::FirstSince::looking(Some(since), root, now).is_long(now)
            })
    }

    /// Keeps since when it looks; whether that changed.
    fn note_looking(&mut self, now: i64) -> bool {
        let before = self.looking.take();
        self.looking = self
            .root
            .as_ref()
            .filter(|_| must_look(self))
            .map(|root| relink::FirstSince::looking(before.clone(), root, now));
        self.looking != before
    }

    /// Whether this phone heard of two computers that say they are first.
    pub fn split(&self) -> Option<Split> {
        let held = self.root.as_ref()?;
        let other = self.rivals.against(held).next()?;
        let household = self.household();
        let name = |root: &Root| {
            household
                .device(root.first())
                .and_then(|device| device.shown_name().map(str::to_owned))
                .or_else(|| self.places.name_of(root.first()))
        };
        Some(Split {
            followed: name(held),
            other: name(other),
            followed_vouched: false,
            other_vouched: false,
        })
    }

    /// Checks the table as the file held it, once, before anything asks one of
    /// its places or adds to it ([`Places::checked`]).
    fn check_places(&mut self) {
        if self.places.all_checked() {
            return;
        }
        let places = std::mem::take(&mut self.places);
        // In no group there is nobody to look for.
        if let Some(root) = &self.root {
            let household = self.household();
            self.places = places.checked(root, &mut |id| {
                let key = Key::Device(id.clone(), DeviceField::Listen);
                household.proven(&key).pop()
            });
        }
    }

    /// Keeps where `household`'s computers listen ([`Places::noted`]).
    fn note_places(&mut self, household: &Household, own: &DeviceId, now: i64, from_first: bool) {
        let mut tenure = self.tenure();
        self.places = self
            .places
            .noted(household, own, now, &mut tenure, from_first);
        self.keep_tenure(tenure);
    }

    fn tenure(&self) -> Tenure {
        Tenure {
            settled: self.places_settled.clone(),
            first: self.places_first.clone(),
        }
    }

    fn keep_tenure(&mut self, tenure: Tenure) {
        self.places_settled = tenure.settled;
        self.places_first = tenure.first;
    }

    /// Notes that another device follows `other`.
    fn note_rival(&mut self, other: &Root) {
        if let Some(held) = &self.root {
            self.rivals.note(held, other);
        }
    }

    /// The key it signs with, for a test that speaks as this phone.
    #[cfg(test)]
    pub(crate) fn record_key(&self) -> Option<RecordKey> {
        self.key.as_ref().and_then(Seed::key)
    }

    /// This phone's record key, made once and kept here.
    fn key(&mut self) -> Result<RecordKey, SyncError> {
        if let Some(key) = self.key.as_ref().and_then(Seed::key) {
            return Ok(key);
        }
        let key = RecordKey::generate()?;
        self.key = Some(Seed(crate::auth::b64(key.seed())));
        Ok(key)
    }

    /// Every device of the household, the one that keeps the rooms first,
    /// then this phone, then the rest by name.
    pub fn devices(&self) -> Vec<KnownDevice> {
        let household = self.household();
        let me = self.own_id();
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
                let this_device = me.as_ref() == Some(&device.id);
                KnownDevice {
                    first: household.is_first(&device.id),
                    // The first computer's label is its word; a name the
                    // device gave itself is its claim.
                    calls_itself: !this_device && device.name.is_some(),
                    this_device,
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
/// that computer's hello names [`FEATURE_HOUSEHOLD_FIRST`](crate::wire::FEATURE_HOUSEHOLD_FIRST).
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
/// seconds to add to this clock when stamping it, the verified answer. A
/// phone that learns the household's first device in this answer
/// exchanges once more at once: it could sign nothing before.
pub(crate) fn exchange_by(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
    send: &mut super::Sender<'_>,
) -> Result<PhoneExchanged, SyncError> {
    let rooted = kept.root.is_some();
    let first = exchange_once(link, kept, me, clock, send)?;
    if rooted || kept.root.is_none() {
        return Ok(first);
    }
    let again = exchange_once(link, kept, me, clock, send)?;
    Ok(PhoneExchanged {
        kept: first.kept + again.kept,
        introduced: first.introduced + again.introduced,
    })
}

fn exchange_once(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
    send: &mut super::Sender<'_>,
) -> Result<PhoneExchanged, SyncError> {
    // A file from before a group had a recovery code: what it kept was
    // written for a group this build does not read. Dropped, so the group is
    // learned again from the computer this phone is paired with. Its key
    // stays, so it is the same device. Nothing is converted.
    if kept.root.is_none() {
        kept.records.clear();
        kept.known.clear();
        kept.peer = None;
    }
    kept.check_places();
    let signer = Signer::of(kept.key()?);
    let (own, public) = (signer.id().clone(), signer.public());
    let peer = kept
        .keeper
        .as_deref()
        .and_then(|keeper| DeviceId::new(keeper).ok())
        .or_else(|| DeviceId::new(link.mac_id.as_str()).ok())
        .ok_or(SyncError::Protocol)?;
    let mut offset = kept.offset_secs;
    let mut asked_clock = false;
    let nonce = crate::auth::new_id()?;
    let (mut member, offer, corrected, reply) = loop {
        let corrected = Corrected::new(clock, offset.saturating_mul(1000));
        let mut member = Member::new(own.clone(), kept.household_signing());
        if let Some(known) = kept.peer.clone() {
            member = member.knowing(peer.clone(), known);
        }
        tend(&mut member, &corrected, me);
        let offer = match member.offer(&peer) {
            Ok(offer) => offer,
            // The computer it is paired with was removed: nothing to say.
            Err(ExchangeError::Removed) => return Err(SyncError::Unauthorized),
            Err(_) => return Err(SyncError::Protocol),
        };
        let body = request(&offer.body, link, &own, kept, &peer, &public, &nonce)?;
        match send(&body, offset) {
            Ok(reply) => break (member, offer, corrected, reply),
            // Its time came signed by it: stamp by it and offer again.
            Err(SyncError::Clock { now }) if !asked_clock => {
                asked_clock = true;
                offset = now.saturating_sub(clock_secs(clock));
            }
            // Turned away. Only the first computer's own signed word says
            // this phone no longer belongs: then what it was introduced to is
            // void. Any other refusal changes nothing here.
            Err(SyncError::MacFailed(409)) => return Err(SyncError::GroupChanged),
            Err(
                error @ (SyncError::Unauthorized
                | SyncError::MacFailed(410)
                | SyncError::Gone { .. }),
            ) => {
                let household = member.household();
                if super::says_gone(household, &error, &nonce, &own)
                    || super::hears_it_is_gone(household, &own, &link.device_id, offset, send)
                        .map_err(|_| SyncError::Protocol)?
                {
                    kept.forget_known();
                    return Err(SyncError::MacFailed(410));
                }
                return Err(SyncError::Unauthorized);
            }
            Err(error) => return Err(error),
        }
    };
    let response: HouseholdResponse = wire::decode(&reply)?;
    response.validate()?;
    let keeper = DeviceId::new(response.member.as_str()).map_err(|_| SyncError::Protocol)?;
    // The answer proves the member it names; a build from before gives no
    // proof, and nothing it says is taken until it is updated.
    if !super::proven(&keeper, &response, &nonce, &own, link.secret()) {
        return Err(SyncError::MacFailed(426));
    }
    // The household as the computer it is paired with names it, over the
    // link its person allowed: learned once. After that only a move the
    // owner's key signed changes who is first. A computer in another group is
    // not taken: the phone must pair again.
    if kept.root.is_none() {
        if let Some(root) = &response.charter {
            kept.root = Some(root.clone());
            member = retrust(member, kept.household_signing().trust().clone());
        }
    }
    let exchanged = member
        .take_answer(&corrected, &keeper, &offer, &reply)
        .map_err(|error| match error {
            ExchangeError::Another => SyncError::GroupChanged,
            ExchangeError::Fork(theirs) => {
                kept.note_rival(&theirs);
                SyncError::GroupChanged
            }
            _ => SyncError::Protocol,
        })?;
    kept.root = member.household().trust().root.clone();
    kept.peer = member.peer(&keeper).cloned();
    let household = member.household();
    kept.records = relink::values(household);
    kept.note_places(
        household,
        &own,
        clock_secs(clock),
        household.is_first(&keeper),
    );
    kept.joined = kept.joined || household.is_member(&own);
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

/// This phone, as it searches.
struct ThisPhone<'a> {
    kept: &'a mut PhoneHousehold,
    own: &'a DeviceId,
    now: i64,
    keep: &'a mut dyn FnMut(&PhoneHousehold),
}

impl Seeker for ThisPhone<'_> {
    fn household(&mut self) -> Result<Option<Household>, HouseholdError> {
        let household = self.kept.household_signing();
        Ok((!household.left(self.own)).then_some(household))
    }

    fn place(&mut self, computer: &DeviceId) -> Place {
        let place = self.kept.places.0.get(computer.as_str());
        place.cloned().unwrap_or_default()
    }

    fn take(
        &mut self,
        as_of: &Household,
        heard: &mut Heard,
    ) -> Result<Option<Household>, HouseholdError> {
        let kept = &mut *self.kept;
        let before = (
            kept.rivals.clone(),
            kept.places.clone(),
            kept.tenure(),
            kept.root.clone(),
        );
        if let Some(rival) = &heard.rival {
            kept.note_rival(rival);
            kept.rivals.hear(&heard.records);
        }
        let mut household = as_of.clone();
        let words = std::mem::take(&mut heard.records);
        if let Some(root) = heard.root.as_ref().or(as_of.trust().root.as_ref()) {
            kept.places = kept.places.told(root, &words, self.own, self.now);
        }
        let records = words.into_iter().map(Proven::into_record);
        let merged = match &heard.root {
            Some(root) => household.learn(root, records).1,
            None => household.merge(records),
        };
        kept.note_places(&household, self.own, self.now, false);
        kept.records = relink::values(&household);
        kept.root.clone_from(&household.trust().root);
        if heard.root.is_some() {
            // What the old first computer introduced goes with it.
            kept.known.retain(|known| {
                DeviceId::new(known.by.as_str()).is_ok_and(|by| household.is_first(&by))
            });
        }
        // At once, not at the end of the look: iOS may end the app before.
        let after = (&kept.rivals, &kept.places, &kept.tenure(), &kept.root);
        let news = !merged.kept.is_empty() || !merged.dropped.is_empty();
        if news || after != (&before.0, &before.1, &before.2, &before.3) {
            (self.keep)(kept);
        }
        Ok(Some(household))
    }
}

/// Looks for the group's first computer from this phone: asks the computers
/// it knows a place of ([`relink::Search`]). What it hears is kept in `kept`:
/// who is first, whether this phone stays, and another branch. The new link,
/// when the first computer's person kept this phone: the caller pairs with
/// it, with nothing for the person to do. `skips_own`: the computer it is
/// paired with is not asked, since the household exchange asks it. `turns`
/// stands where the look before stopped; the caller keeps them. `keep` is given
/// the copy each time an answer changed it, before the next question is put, so
/// what this phone heard outlasts an app that is ended in the middle of a look.
pub fn look(
    kept: &mut PhoneHousehold,
    turns: &mut Turns<'_>,
    skips_own: bool,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
    keep: &mut dyn FnMut(&PhoneHousehold),
) -> Option<PairingLink> {
    let signer = Signer::of(kept.key.as_ref().and_then(Seed::key)?);
    let own = signer.id().clone();
    kept.root.as_ref().filter(|_| kept.joined)?;
    kept.check_places();
    // Before the first question: iOS may end the app in the middle of it.
    if kept.note_looking(clock_secs(clock)) {
        keep(kept);
    }
    let called = kept.keeper.clone().filter(|_| skips_own);
    let asked = Search::new(
        &kept.places,
        called.as_deref(),
        turns,
        relink::For::Look,
        clock,
    );
    let mut this = ThisPhone {
        own: &own,
        now: clock_secs(clock),
        kept: &mut *kept,
        keep,
    };
    let found = relink::search(&mut this, &signer, asked, clock, send)
        .ok()
        .flatten();
    if found.is_none() {
        // It may have heard of a move just now.
        kept.note_looking(clock_secs(clock));
    }
    let (computer, link, offset_secs) = found?;
    kept.looking = None;
    kept.keeper = Some(computer.to_string());
    kept.offset_secs = offset_secs;
    kept.peer = None;
    Some(link)
}

/// This phone's person types the code of now to say which of two first
/// computers is theirs ([`super::branch`]). The code signs nothing and is not
/// kept: a phone never becomes first. After [`Chosen::Switched`] and
/// [`Chosen::Looking`] the caller looks for that branch's first computer
/// ([`look`]).
pub fn choose(
    kept: &mut PhoneHousehold,
    typed: &str,
    turns: &mut Turns<'_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Chosen {
    let key = match hushall::key_of_code(typed) {
        Ok(key) => key,
        Err(error) => return Chosen::Refused(CodeRefusal::Typed(error)),
    };
    let signer = kept.key.as_ref().and_then(Seed::key).map(Signer::of);
    let (Some(held), Some(signer)) = (kept.root.clone(), signer) else {
        return Chosen::Refused(CodeRefusal::NoGroup);
    };
    if branch::replaced(&key, &held) {
        return Chosen::Refused(CodeRefusal::Replaced);
    }
    kept.check_places();
    let mut household = kept.household_signing();
    let found = branch::known(&key, &held, &kept.rivals, &kept.places, || {
        relink::find(&household, &signer, &kept.places, &key, turns, clock, send)
    });
    let Some((root, words)) = found else {
        return Chosen::Refused(branch::refused(&key, &held));
    };
    let chosen = branch::compared(&held, &root);
    if matches!(chosen, Chosen::Refused(_)) {
        return chosen;
    }
    // Its person said whose branch this is: no wait for its first computer.
    let mut tenure = kept.tenure();
    tenure.typed(&root);
    kept.keep_tenure(tenure);
    let now = clock_secs(clock);
    kept.places =
        kept.places
            .followed(&held, &root, signer.id(), now)
            .told(&root, &words, signer.id(), now);
    if chosen == Chosen::Kept {
        kept.rivals.settle(&held);
        return if must_look(kept) {
            Chosen::Looking
        } else {
            chosen
        };
    }
    household.follow(&root);
    kept.records = relink::values(&household);
    kept.known
        .retain(|known| DeviceId::new(known.by.as_str()).is_ok_and(|by| household.is_first(&by)));
    kept.peer = None;
    kept.rivals.settle(&root);
    kept.root = Some(root);
    Chosen::Switched
}

/// Whether this phone should look for the first computer now, whatever the
/// time ([`relink::LOOK_EVERY`]): it knows that another computer than the
/// one it is paired with is first, and is not out.
pub fn must_look(kept: &PhoneHousehold) -> bool {
    kept.first_elsewhere().is_some() && kept.out().is_none()
}

/// Leaves the household from this phone, as its person asked: it writes
/// its own leave and sends it to the computer it is paired with in one
/// exchange. The caller unpairs after, whatever this returns: the leave is
/// for good, and a phone that comes back pairs again, with a new key. A
/// phone that is no member (paired with a computer that is not the first)
/// writes nothing.
pub fn leave(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
) -> Result<(), SyncError> {
    leave_by(link, kept, me, clock, &mut |body, offset_secs| {
        Connection::by_their_clock(link, offset_secs).exchange("POST", HOUSEHOLD_PATH, body)
    })
}

/// [`leave`] with the request sent by `send`.
pub(crate) fn leave_by(
    link: &PairingLink,
    kept: &mut PhoneHousehold,
    me: PhoneMe<'_>,
    clock: &dyn Clock,
    send: &mut super::Sender<'_>,
) -> Result<(), SyncError> {
    if !kept.is_member() {
        return Ok(());
    }
    let signer = Signer::of(kept.key()?);
    let own = signer.id().clone();
    let corrected = Corrected::new(clock, kept.offset_secs.saturating_mul(1000));
    let mut member = Member::new(own.clone(), kept.household_signing());
    let record = member
        .edit(
            &corrected,
            Key::Device(own, DeviceField::Removed),
            json!(true),
        )
        .map_err(|_| SyncError::Protocol)?;
    kept.records
        .push(serde_json::to_value(&record).map_err(|_| SyncError::Protocol)?);
    exchange_once(link, kept, me, clock, send).map(|_| ())
}

/// The request body: hushåll's offer, with who sends it and what it holds.
fn request(
    offer: &[u8],
    link: &PairingLink,
    own: &DeviceId,
    kept: &PhoneHousehold,
    peer: &DeviceId,
    public: &hushall::PublicKey,
    nonce: &str,
) -> Result<Vec<u8>, SyncError> {
    let mut body: Value = serde_json::from_slice(offer).map_err(|_| SyncError::Protocol)?;
    let fields = body.as_object_mut().ok_or(SyncError::Protocol)?;
    fields.insert("wire".into(), json!(wire::WIRE_VERSION));
    fields.insert("device_id".into(), json!(link.device_id));
    fields.insert("member".into(), json!(own.as_str()));
    fields.insert("key".into(), json!(public));
    fields.insert("nonce".into(), json!(nonce));
    fields.insert("format".into(), json!(wire::HOUSEHOLD_FORMAT));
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
///
/// The first computer admits it, under the key it sends; what it is stays
/// what it asked to link as, whatever kind it says here. A phone that is no
/// member, or left, writes nothing.
fn tend(member: &mut Member, clock: &dyn Clock, me: PhoneMe<'_>) {
    let own = member.me().clone();
    if !member.household().is_member(&own) {
        return;
    }
    let device = member.household().device(&own);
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

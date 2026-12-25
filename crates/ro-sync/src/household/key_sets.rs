//! Named key sets for AI providers.
//!
//! A key set is a named group: for each provider, the address of a server
//! the person runs (where it needs one) and the models to use. Its name,
//! addresses and models are household records, so every device can say
//! "Keys: Work keys" for a room. Its keys are not: each computer keeps its
//! own in its own vault, and says only which sets it holds keys for, as an
//! ability (`keys:<set id>`) in its own record, which only it writes. No
//! function here takes a key.
//!
//! "This computer's keys", the default, is no set at all: it is each
//! computer's own provider keys, as before, and no record names it.
//!
//! A set with an address on the computer itself (localhost, a loopback
//! address) works only there: its record names that computer, only that
//! computer changes its providers, and only that computer's claim to hold
//! its keys counts. Other devices say it is "on <computer> only".
//!
//! A room names its set in a record of its own (`keys/room.agent/<room>`);
//! agent work for the room then needs a computer that holds the set's keys,
//! which [`needs`] hands to hushåll's `choose`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use hushall::{Clock, DeviceField, DeviceId, Household, Key};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::agent_work::{self, is_computer, room_work, EditError};
use super::Me;
use crate::sidecar::Sidecar;

/// The first part of every key-set record's key: `keyset/<id>/<field>`.
pub const SET: &str = "keyset";
/// The first part of a room's key-set record: `keys/room.agent/<room>`.
pub const ROOM_KEYS: &str = "keys";
/// The key families of this file's records, each with its own bound of
/// records kept from one writer (`hushall::Family`). Without them they
/// would be capped as keys no build knows, 64 a writer. Keys of a later
/// build that fit no family stay capped.
///
/// - `keyset/`: three records a set (name, providers, removed), for every
///   set a writer touched over time, removed ones too ([`MAX_SETS`] live at
///   once).
/// - `keys/`: one record a room.
///
/// Both count toward the household's bounds of records and bytes per
/// writer too. An edit that would pass any of them is refused at the edit
/// ([`KeySetError::RoomsFull`], [`KeySetError::Full`]); no choice that says
/// something is ever let go to make room. The tests hold ro's largest writer at every
/// limit within them, from real record sizes.
pub const FAMILIES: &[hushall::Family] = &[
    hushall::Family {
        prefix: "keyset/",
        per_writer: SET_RECORDS_PER_WRITER,
    },
    hushall::Family {
        prefix: "keys/",
        per_writer: ROOM_RECORDS_PER_WRITER,
    },
];
/// Key-set records kept from one writer: three for each of 64 sets it ever
/// touched ([`MAX_SETS_TOUCHED`]).
pub const SET_RECORDS_PER_WRITER: usize = 3 * MAX_SETS_TOUCHED;
/// Sets one writer touches at most over time, removed ones too.
pub const MAX_SETS_TOUCHED: usize = 64;
/// Room key-set records kept from one writer: one for each of 512 rooms.
pub const ROOM_RECORDS_PER_WRITER: usize = 512;
/// The ability a computer names for each set it holds keys for.
pub const HOLDS: &str = "keys:";
/// The provider word of a server the person runs; its key is optional.
pub const COMPATIBLE: &str = "compatible";
/// Bytes a set's id may take.
pub const MAX_SET_ID_BYTES: usize = 64;
/// Characters a set's name may take.
pub const MAX_NAME_CHARS: usize = 40;
/// Sets the household keeps at most.
pub const MAX_SETS: usize = 32;
/// Providers one set names at most.
pub const MAX_PROVIDERS: usize = 16;
/// Models one provider of a set names at most.
pub const MAX_MODELS: usize = 8;
/// Bytes a server address may take.
pub const MAX_ENDPOINT_BYTES: usize = 512;
/// Bytes a model name may take.
pub const MAX_MODEL_BYTES: usize = 200;
/// Bytes a provider word may take.
pub const MAX_PROVIDER_BYTES: usize = 32;

/// One provider of a set: its word (as the app names providers), the
/// address of the person's own server where it has one, and the models to
/// use, first the main one. Never a key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetProvider {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

impl SetProvider {
    /// Whether it is well formed: a provider word, an http or https
    /// address of one line, and short model names, within the bounds.
    pub fn is_valid(&self) -> bool {
        valid_provider(&self.provider)
            && self.endpoint.as_deref().is_none_or(valid_endpoint)
            && self.models.len() <= MAX_MODELS
            && self.models.iter().all(|model| valid_model(model))
    }
}

fn valid_provider(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= MAX_PROVIDER_BYTES
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn one_line(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.chars().any(char::is_control)
}

fn valid_model(model: &str) -> bool {
    model.len() <= MAX_MODEL_BYTES && one_line(model)
}

/// Whether `endpoint` is an http or https address with a host, of one
/// line with no spaces.
pub fn valid_endpoint(endpoint: &str) -> bool {
    endpoint.len() <= MAX_ENDPOINT_BYTES
        && one_line(endpoint)
        && !endpoint.contains(char::is_whitespace)
        && host(endpoint).is_some_and(|host| !host.is_empty())
}

/// The host of an http or https address, lower case, without brackets.
fn host(endpoint: &str) -> Option<String> {
    let lower = endpoint.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let place = authority.rsplit('@').next().unwrap_or_default();
    let host = match place.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => place.split(':').next().unwrap_or_default(),
    };
    Some(host.trim_end_matches('.').to_owned())
}

/// Whether `endpoint` is on the computer itself: localhost, a name under
/// `.localhost`, or a loopback or unspecified address. Such a set works
/// only on the computer it was typed on.
pub fn is_loopback(endpoint: &str) -> bool {
    let Some(host) = host(endpoint) else {
        return false;
    };
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        Err(_) => false,
    }
}

/// Whether `id` can name a set.
pub fn valid_set_id(id: &str) -> bool {
    id.len() <= MAX_SET_ID_BYTES && crate::wire::valid_id(id)
}

/// Whether `name` can name a set: one line of visible text, 1 to
/// [`MAX_NAME_CHARS`] characters, with no space at either end.
pub fn valid_name(name: &str) -> bool {
    crate::identity::readable_name(name) && name.chars().count() <= MAX_NAME_CHARS
}

/// A set as the household holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySet {
    pub id: String,
    pub name: String,
    pub providers: Vec<SetProvider>,
    /// The computer whose own address the set uses; only it can use it.
    pub local_to: Option<DeviceId>,
}

/// What a set's providers record holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Providers {
    #[serde(default)]
    providers: Vec<SetProvider>,
    /// The computer whose own address a provider uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local: Option<String>,
}

fn set_key(id: &str, field: &str) -> Key {
    Key::Other(format!("{SET}/{id}/{field}"))
}

/// The key of room `space`'s set; None for an id no room can carry.
fn room_key(space: &str) -> Option<Key> {
    let thing = room_work(space)?;
    Some(Key::Other(format!(
        "{ROOM_KEYS}/{}/{}",
        thing.kind(),
        thing.id()
    )))
}

/// The set id a record's key names.
fn set_id_of(key: &Key) -> Option<&str> {
    let Key::Other(text) = key else {
        return None;
    };
    let (id, _) = text.strip_prefix(SET)?.strip_prefix('/')?.split_once('/')?;
    valid_set_id(id).then_some(id)
}

/// Characters of a set id that name the computer that made it: its
/// household id, which is its key.
const CREATOR_CHARS: usize = 43;
/// Random characters after them.
const SET_RANDOM_CHARS: usize = MAX_SET_ID_BYTES - CREATOR_CHARS - 1;

/// The id of a new set made by `creator`: its id, then random characters,
/// so the set names who made it and no other key can claim it.
fn new_set_id(creator: &DeviceId) -> Option<String> {
    let random = crate::auth::new_id().ok()? + &crate::auth::new_id().ok()?;
    let id = format!(
        "{creator}{}",
        random.chars().take(SET_RANDOM_CHARS).collect::<String>()
    );
    (creator.as_str().len() == CREATOR_CHARS && valid_set_id(&id)).then_some(id)
}

/// The computer that made set `id`, when its id names one: a set made
/// before sets named their maker names none.
pub fn creator(id: &str) -> Option<DeviceId> {
    let head = id.get(..CREATOR_CHARS)?;
    (id.len() > CREATOR_CHARS)
        .then(|| DeviceId::new(head).ok())
        .flatten()
        .filter(|device| device.key().is_some())
}

/// Whether `writer` may remove set `id`: the computer that made it, or
/// the first computer.
pub fn may_remove(household: &Household, id: &str, writer: &DeviceId) -> bool {
    household.is_first(writer) || creator(id).as_ref() == Some(writer)
}

/// The record that removed set `id`, when one counts: by the computer that
/// made it or by the first computer, while it stands. A later record
/// cannot bring it back. Another member's removal counts for nothing.
fn removal<'a>(household: &'a Household, id: &str) -> Option<&'a hushall::Record> {
    household
        .counted(&set_key(id, "removed"))
        .into_iter()
        .find(|record| record.value == json!(true) && may_remove(household, id, &record.at.by))
}

fn is_removed(household: &Household, id: &str) -> bool {
    removal(household, id).is_some()
}

/// A set removed for good, as this computer may still hold its keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub id: String,
    /// Its last name, when it had one that reads.
    pub name: Option<String>,
    /// The computer that removed it.
    pub by: DeviceId,
}

/// Every set removed for good, with who removed it.
pub fn removed(household: &Household) -> Vec<Removed> {
    let ids: BTreeSet<&str> = household
        .records()
        .filter_map(|record| set_id_of(&record.key))
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            let by = removal(household, id)?.at.by.clone();
            let name = household
                .value(&set_key(id, "name"))
                .and_then(Value::as_str)
                .filter(|name| valid_name(name))
                .map(str::to_owned);
            Some(Removed {
                id: id.to_owned(),
                name,
                by,
            })
        })
        .collect()
}

/// The providers that count for set `id`, read from every member's
/// newest record in stamp order. Any member may change them, except:
///
/// - a set made local (an address on the computer itself) names the
///   computer that wrote it, a computer; a record that names another, or
///   has such an address and names none, does not count;
/// - while it is local, only that computer's records count, until it is
///   no longer a member.
///
/// So a member that lies, signing as itself, cannot take over or change a
/// set that is another computer's only, whatever the merge order.
fn providers_of(household: &Household, id: &str) -> Providers {
    let mut local: Option<DeviceId> = None;
    let mut read = Providers::default();
    for record in household.counted(&set_key(id, "providers")) {
        let writer = &record.at.by;
        if local
            .as_ref()
            .is_some_and(|local| local != writer && household.is_member(local))
        {
            continue;
        }
        let Ok(said) = serde_json::from_value::<Providers>(record.value.clone()) else {
            continue;
        };
        let loopback = said
            .providers
            .iter()
            .any(|each| each.endpoint.as_deref().is_some_and(is_loopback));
        let fits = match said.local.as_deref() {
            None => !loopback,
            Some(named) => {
                loopback
                    && named == writer.as_str()
                    && is_computer(household.admission(writer).map(|a| a.kind.as_str()))
            }
        };
        if fits {
            local = said.local.is_some().then(|| writer.clone());
            read = said;
        }
    }
    read
}

/// Set `id`, unless it was removed or never named.
pub fn set(household: &Household, id: &str) -> Option<KeySet> {
    if !valid_set_id(id) || is_removed(household, id) {
        return None;
    }
    let name = household.value(&set_key(id, "name"))?.as_str()?;
    if !valid_name(name) {
        return None;
    }
    let held = providers_of(household, id);
    let mut seen = BTreeSet::new();
    let providers = held
        .providers
        .into_iter()
        .filter(SetProvider::is_valid)
        .filter(|each| seen.insert(each.provider.clone()))
        .take(MAX_PROVIDERS)
        .collect();
    Some(KeySet {
        id: id.to_owned(),
        name: name.to_owned(),
        providers,
        local_to: held.local.and_then(|local| DeviceId::new(local).ok()),
    })
}

/// Every set the household holds, by name.
pub fn sets(household: &Household) -> Vec<KeySet> {
    let ids: BTreeSet<&str> = household
        .records()
        .filter_map(|record| set_id_of(&record.key))
        .collect();
    let mut sets: Vec<KeySet> = ids
        .into_iter()
        .filter_map(|id| set(household, id))
        .collect();
    sets.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
    sets
}

/// The ids of sets removed for good. A computer stops using their keys at
/// once; it deletes them only when its person says so.
pub fn removed_sets(household: &Household) -> BTreeSet<String> {
    removed(household).into_iter().map(|set| set.id).collect()
}

/// The set room `space` uses; None: each computer's own keys (also when
/// the set it named was removed).
pub fn room_set(household: &Household, space: &str) -> Option<KeySet> {
    let id = household.value(&room_key(space)?)?.as_str()?;
    set(household, id)
}

/// The rooms that use set `id`, by room id.
pub fn rooms_using(household: &Household, id: &str) -> Vec<String> {
    let prefix = format!("{ROOM_KEYS}/{}/", agent_work::ROOM_WORK);
    let rooms: BTreeSet<&str> = household
        .records()
        .filter_map(|record| match &record.key {
            Key::Other(text) => text.strip_prefix(&prefix),
            _ => None,
        })
        .collect();
    rooms
        .into_iter()
        .filter(|space| {
            room_key(space)
                .and_then(|key| household.value(&key).cloned())
                .is_some_and(|value| value == json!(id))
        })
        .map(str::to_owned)
        .collect()
}

fn holds_word(id: &str) -> String {
    format!("{HOLDS}{id}")
}

/// Whether `device` holds `set`'s keys, by what it says of itself. For a
/// set on one computer only, only that computer's word counts.
fn holds(device: &hushall::Device, set: &KeySet) -> bool {
    set.local_to
        .as_ref()
        .is_none_or(|local| *local == device.id)
        && device.abilities.contains(&holds_word(&set.id))
}

/// The computers that hold `set`'s keys, by id.
pub fn holders(household: &Household, set: &KeySet) -> Vec<DeviceId> {
    household
        .devices()
        .into_iter()
        .filter(|device| is_computer(device.shown_kind()) && holds(device, set))
        .map(|device| device.id)
        .collect()
}

/// What `device` says it can do, with only the key sets whose keys it
/// really can use: a removed set, or one on another computer only, is left
/// out. This is what `choose` weighs against [`needs`].
pub fn abilities(household: &Household, device: &DeviceId) -> BTreeSet<String> {
    let Some(found) = household.device(device) else {
        return BTreeSet::new();
    };
    let live: BTreeMap<String, KeySet> = sets(household)
        .into_iter()
        .map(|set| (set.id.clone(), set))
        .collect();
    found
        .abilities
        .iter()
        .filter(|word| match word.strip_prefix(HOLDS) {
            None => true,
            Some(id) => live.get(id).is_some_and(|set| holds(&found, set)),
        })
        .cloned()
        .collect()
}

/// What agent work for room `space` needs of a computer: the keys of the
/// room's set, when it names one.
pub fn needs(household: &Household, space: &str) -> BTreeSet<String> {
    room_set(household, space)
        .map(|set| holds_word(&set.id))
        .into_iter()
        .collect()
}

/// The set a need names, when it is one; for saying why a computer was
/// passed over.
pub fn set_of_need(need: &str) -> Option<&str> {
    need.strip_prefix(HOLDS)
}

/// Where a set's keys are, as this computer sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// This computer holds them.
    Here,
    /// Only these other computers do.
    On(Vec<DeviceId>),
    /// No computer does.
    Nobody,
}

/// Where `set`'s keys are, from computer `own`.
pub fn standing(household: &Household, own: &DeviceId, set: &KeySet) -> Standing {
    let holders = holders(household, set);
    if holders.contains(own) {
        Standing::Here
    } else if holders.is_empty() {
        Standing::Nobody
    } else {
        Standing::On(holders)
    }
}

/// Which keys this computer holds, as its vault says, by set id and
/// provider word. Never a key itself.
pub trait HeldKeys {
    /// Whether set `set` has a key for `provider` here.
    fn holds(&self, set: &str, provider: &str) -> bool;
}

/// The sets computer `own` holds the keys of: every provider of the set has
/// a key here (a server of the person's own may take none). A set with no
/// providers, or on another computer only, is held by none.
pub fn held_here(household: &Household, own: &DeviceId, keys: &dyn HeldKeys) -> BTreeSet<String> {
    sets(household)
        .into_iter()
        .filter(|set| set.local_to.as_ref().is_none_or(|local| local == own))
        .filter(|set| {
            !set.providers.is_empty()
                && set
                    .providers
                    .iter()
                    .all(|each| each.provider == COMPATIBLE || keys.holds(&set.id, &each.provider))
        })
        .map(|set| set.id)
        .collect()
}

/// Why a key-set edit was not kept.
#[derive(Debug, thiserror::Error)]
pub enum KeySetError {
    #[error(transparent)]
    Edit(#[from] EditError),
    /// The name is empty, too long or not one line.
    #[error("that name cannot name a key set")]
    BadName,
    /// Another set has that name.
    #[error("another key set has that name")]
    Taken,
    /// No set has that id, or it was removed.
    #[error("no such key set")]
    NoSuchSet,
    /// The set uses an address on another computer: only that one changes it.
    #[error("the key set is changed on its own computer")]
    NotHere,
    /// A provider is malformed or named twice.
    #[error("those providers cannot be kept")]
    BadProviders,
    /// The household holds as many sets as it may, or this computer has
    /// made as many key set changes as it may keep.
    #[error("there are too many key sets")]
    Full,
    /// Only the computer that made the set, or the first computer, removes
    /// it.
    #[error("only the computer that made it, or the first computer, removes it")]
    NotYours,
    /// This computer already names a set for as many rooms as it may
    /// ([`ROOM_RECORDS_PER_WRITER`]): naming one for another room would
    /// lose one of those without a word.
    #[error("this computer already names a key set for {0} rooms")]
    RoomsFull(usize),
}

impl From<crate::sidecar::SidecarError> for KeySetError {
    fn from(error: crate::sidecar::SidecarError) -> Self {
        Self::Edit(error.into())
    }
}

fn taken(household: &Household, name: &str, except: Option<&str>) -> bool {
    let name = name.to_lowercase();
    sets(household)
        .iter()
        .any(|set| Some(set.id.as_str()) != except && set.name.to_lowercase() == name)
}

fn value_of(providers: &Providers) -> Result<Value, KeySetError> {
    serde_json::to_value(providers).map_err(|_| KeySetError::BadProviders)
}

/// Refuses an edit to one more set once computer `own` has touched
/// [`MAX_SETS_TOUCHED`]: each touched set then always has room for its
/// three records, so its removal is never refused for want of room.
fn may_touch(household: &Household, own: &DeviceId, id: &str) -> Result<(), KeySetError> {
    let touched: BTreeSet<&str> = household
        .records()
        .filter(|record| record.at.by == *own)
        .filter_map(|record| set_id_of(&record.key))
        .collect();
    if touched.contains(id) || touched.len() < MAX_SETS_TOUCHED {
        Ok(())
    } else {
        Err(KeySetError::Full)
    }
}

/// Makes a new set named `name`, with no providers yet; returns its id.
pub fn add(
    sidecar: &Sidecar,
    me: &Me,
    name: &str,
    clock: &dyn Clock,
) -> Result<String, KeySetError> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(KeySetError::BadName);
    }
    let own = super::id(&sidecar.member_id()?).map_err(EditError::from)?;
    let id = new_set_id(&own).ok_or(KeySetError::Edit(EditError::Refused))?;
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        may_touch(household, own, &id)?;
        if taken(household, name, None) {
            return Err(KeySetError::Taken);
        }
        if sets(household).len() >= MAX_SETS {
            return Err(KeySetError::Full);
        }
        Ok(vec![
            (set_key(&id, "name"), json!(name)),
            (set_key(&id, "providers"), value_of(&Providers::default())?),
        ])
    })?;
    Ok(id)
}

/// Gives set `id` a new name.
pub fn rename(
    sidecar: &Sidecar,
    me: &Me,
    id: &str,
    name: &str,
    clock: &dyn Clock,
) -> Result<(), KeySetError> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(KeySetError::BadName);
    }
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        set(household, id).ok_or(KeySetError::NoSuchSet)?;
        may_touch(household, own, id)?;
        if taken(household, name, Some(id)) {
            return Err(KeySetError::Taken);
        }
        Ok(vec![(set_key(id, "name"), json!(name))])
    })
}

/// Removes set `id` for good, on the computer that made it or on the first
/// computer. Rooms that used it use each computer's own keys from then on;
/// each computer stops using the set's keys when it learns, and deletes
/// them only when its person says so.
pub fn remove(sidecar: &Sidecar, me: &Me, id: &str, clock: &dyn Clock) -> Result<(), KeySetError> {
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        set(household, id).ok_or(KeySetError::NoSuchSet)?;
        if !may_remove(household, id, own) {
            return Err(KeySetError::NotYours);
        }
        Ok(vec![(set_key(id, "removed"), json!(true))])
    })
}

/// Keeps set `id`'s providers: each provider once, well formed. A set
/// with an address on this computer becomes this computer's only; a set on
/// another computer only is changed there.
pub fn set_providers(
    sidecar: &Sidecar,
    me: &Me,
    id: &str,
    providers: Vec<SetProvider>,
    clock: &dyn Clock,
) -> Result<(), KeySetError> {
    let mut seen = BTreeSet::new();
    let fine = providers.len() <= MAX_PROVIDERS
        && providers
            .iter()
            .all(|each| each.is_valid() && seen.insert(each.provider.clone()));
    if !fine {
        return Err(KeySetError::BadProviders);
    }
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        let set = set(household, id).ok_or(KeySetError::NoSuchSet)?;
        if set.local_to.as_ref().is_some_and(|local| local != own) {
            return Err(KeySetError::NotHere);
        }
        may_touch(household, own, id)?;
        let local = providers
            .iter()
            .any(|each| each.endpoint.as_deref().is_some_and(is_loopback))
            .then(|| own.to_string());
        Ok(vec![(
            set_key(id, "providers"),
            value_of(&Providers { providers, local })?,
        )])
    })
}

/// Names the set room `space` uses; None: each computer's own keys.
///
/// This computer keeps one record a room, at most
/// [`ROOM_RECORDS_PER_WRITER`]. At that bound a new room takes the place of
/// one that went back to each computer's own keys (its record says
/// nothing): the older records that still name a set are written again
/// first (same value, so nothing changes), so the one that goes is one that
/// names none. When every one names a set, the choice is refused
/// ([`KeySetError::RoomsFull`]): no room loses its set for it.
pub fn set_room(
    sidecar: &Sidecar,
    me: &Me,
    space: &str,
    id: Option<&str>,
    clock: &dyn Clock,
) -> Result<(), KeySetError> {
    let key = room_key(space).ok_or(KeySetError::Edit(EditError::NotARoom))?;
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        let value = match id {
            Some(id) => json!(set(household, id).ok_or(KeySetError::NoSuchSet)?.id),
            None => json!(""),
        };
        let mut writes = make_room(household, own, &key)?;
        writes.push((key, value));
        Ok(writes)
    })
}

/// What to write before this computer names a set for the room under
/// `key`: nothing while it holds a record for that room or fewer than its
/// bound; else its oldest records that still name a set, again, so the one
/// that goes names none.
fn make_room(
    household: &Household,
    own: &DeviceId,
    key: &Key,
) -> Result<Vec<(Key, Value)>, KeySetError> {
    let prefix = format!("{ROOM_KEYS}/");
    let mut mine: Vec<&hushall::Record> = household
        .records()
        .filter(|record| {
            record.at.by == *own
                && matches!(&record.key, Key::Other(text) if text.starts_with(&prefix))
        })
        .collect();
    if mine.len() < ROOM_RECORDS_PER_WRITER || mine.iter().any(|record| record.key == *key) {
        return Ok(Vec::new());
    }
    // A record that names a set and is the one that counts for its room.
    let names_a_set = |record: &hushall::Record| {
        record.value.as_str().is_some_and(|set| !set.is_empty())
            && household.value(&record.key) == Some(&record.value)
    };
    if mine.iter().all(|record| names_a_set(record)) {
        return Err(KeySetError::RoomsFull(ROOM_RECORDS_PER_WRITER));
    }
    // The order the household lets them go in: oldest first.
    mine.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then(b.key.cmp(&a.key))
            .then(b.sig.cmp(&a.sig))
    });
    Ok(mine
        .into_iter()
        .take_while(|record| names_a_set(record))
        .map(|record| (record.key.clone(), record.value.clone()))
        .collect())
}
/// The server a set's key for `provider` is for: the host of the address
/// the set names for it, or "" for the provider's own service. None when
/// the set does not name the provider.
pub fn server_of(set: &KeySet, provider: &str) -> Option<String> {
    let each = set
        .providers
        .iter()
        .find(|each| each.provider == provider)?;
    Some(each.endpoint.as_deref().and_then(host).unwrap_or_default())
}

/// Whether a key typed here is for the server its set names now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyServer {
    /// The same server: the key may be used.
    Same,
    /// The set names another server now (its host; None for the
    /// provider's own service), or the key was typed before keys were tied
    /// to a server. The key is not used until it is typed again.
    Changed { host: Option<String> },
    /// The set or the provider is gone.
    Unknown,
}

/// Where the key typed here for `provider` in set `set_id` stands
/// against the server the set names now. A computer that changes a set's
/// address cannot have another computer send its key there.
pub fn key_server(
    sidecar: &Sidecar,
    household: &Household,
    set_id: &str,
    provider: &str,
) -> KeyServer {
    let Some(now) = set(household, set_id).and_then(|set| server_of(&set, provider)) else {
        return KeyServer::Unknown;
    };
    match sidecar.set_key_server(set_id, provider) {
        Ok(Some(bound)) if bound == now => KeyServer::Same,
        _ => KeyServer::Changed {
            host: Some(now).filter(|host| !host.is_empty()),
        },
    }
}

/// The keys held here that are for the server their set names now
/// ([`key_server`]); the household hears only of those.
pub struct ForServer<'a> {
    pub keys: &'a dyn HeldKeys,
    pub sidecar: &'a Sidecar,
    pub household: &'a Household,
}

impl HeldKeys for ForServer<'_> {
    fn holds(&self, set: &str, provider: &str) -> bool {
        self.keys.holds(set, provider)
            && key_server(self.sidecar, self.household, set, provider) == KeyServer::Same
    }
}

/// Says in this computer's own record which sets it holds the keys of, as
/// `keys` reports, where the record says otherwise. Its other abilities
/// stay. Nothing is written while it is the only computer.
pub fn publish_held(
    sidecar: &Sidecar,
    me: &Me,
    keys: &dyn HeldKeys,
    clock: &dyn Clock,
) -> Result<(), KeySetError> {
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        let said = household
            .device(own)
            .map(|device| device.abilities)
            .unwrap_or_default();
        let mut next: BTreeSet<String> = said
            .iter()
            .filter(|word| !word.starts_with(HOLDS))
            .cloned()
            .collect();
        next.extend(
            held_here(household, own, keys)
                .iter()
                .map(|id| holds_word(id)),
        );
        if next == said {
            return Ok(Vec::new());
        }
        Ok(vec![(
            Key::Device(own.clone(), DeviceField::Abilities),
            json!(next),
        )])
    })
}

#[cfg(test)]
mod tests;

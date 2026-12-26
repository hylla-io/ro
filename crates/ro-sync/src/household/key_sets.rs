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
//! A set belongs to the computer that made it, whose key starts its id. Only
//! that computer, or the first computer, writes the set's name, addresses,
//! models and removal; the household takes them from no other. Every other
//! computer reads the set, and may use it for its own rooms with keys of its
//! own. A set counts only while its maker is a member, and ends with it. Each
//! computer has at most [`MAX_SETS`] sets at once; no other's sets take that
//! room. An id from before sets named their maker is no set any more
//! ([`removed`]).
//!
//! A set with an address on the computer itself (localhost, a loopback
//! address) means its maker's own: it works, is changed and holds keys only
//! there. Other devices say it is "on <computer> only".
//!
//! A room names its set in a record of its own (`keys/room.agent/<room>`
//! on the first computer, `keys/<computer>/room.agent/<room>` on any
//! other); agent work for the room then needs a computer that holds the
//! set's keys, which [`needs`] hands to hushåll's `choose`. As with the
//! room's runner, only this computer's own choice, or the first computer's,
//! counts for this computer's work; another member's is a suggestion
//! ([`room_suggestion`]). A room whose set ended does not go back to any
//! computer's own keys by itself: its work waits for another choice
//! ([`RoomKeys::Ended`]).
//!
//! A key typed here is for one address, as its person saw it: scheme, host,
//! port and path ([`KeyServer`]). A set may name another later; the key is
//! not used there. When another computer changes the set's models, the key
//! waits until this computer's person says yes to them once. A server that takes no key is used here only once this
//! computer's person typed its address or allowed it, with the models they
//! saw ([`HeldKeys::agreed`]).

use std::collections::{BTreeMap, BTreeSet};

use hushall::{Clock, DeviceField, DeviceId, Household, Key, Record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::{Host, Url};

use super::agent_work::{self, is_computer, room_work, EditError};
use super::Me;
use crate::sidecar::Sidecar;

/// The first part of every key-set record's key: `keyset/<id>/<field>`.
pub const SET: &str = "keyset";
/// The first part of a room's key-set record: `keys/room.agent/<room>`,
/// with the writer's id between the two on any computer but the first.
pub const ROOM_KEYS: &str = "keys";
/// The key families of this file's records, each with its own bound of
/// records kept from one writer (`hushall::Family`). Without them they
/// would be capped as keys no build knows, 64 a writer. Keys of a later
/// build that fit no family stay capped.
///
/// - `keyset/`: three records a set (name, providers, removed), for every
///   set a writer named or gave providers over time, removed ones too; and
///   one for each other computer's set it removed ([`MAX_OTHERS_REMOVED`]).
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
/// touched ([`MAX_SETS_TOUCHED`]), and one for each set of another computer
/// it only removed ([`MAX_OTHERS_REMOVED`]).
pub const SET_RECORDS_PER_WRITER: usize = 3 * MAX_SETS_TOUCHED + MAX_OTHERS_REMOVED;
/// Sets one writer names or gives providers at most over time, removed ones
/// too.
pub const MAX_SETS_TOUCHED: usize = 64;
/// Sets of other computers the first computer removes at most, that it
/// never changed: they take none of its own sets' room.
pub const MAX_OTHERS_REMOVED: usize = 128;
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
/// Sets one computer has at most at once, its own. Past it (a build that
/// lies) only its oldest count.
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
    /// Whether it is well formed: a provider word, an address a set may
    /// name ([`valid_endpoint`]) on a server of the person's own and on no
    /// other provider, and short model names, within the bounds.
    pub fn is_valid(&self) -> bool {
        valid_provider(&self.provider)
            && self
                .endpoint
                .as_deref()
                .is_none_or(|at| self.provider == COMPATIBLE && valid_endpoint(at))
            && self.models.len() <= MAX_MODELS
            && self.models.iter().all(|model| valid_model(model))
    }

    /// The same, its address in the one form it is shown, compared and kept
    /// in ([`address`]).
    pub fn settled(mut self) -> Self {
        self.endpoint = self.endpoint.map(|at| address(&at).unwrap_or(at));
        self
    }

    /// What a key typed for it is kept for: its address, or "" for the
    /// provider's own service.
    pub fn key_for(&self) -> String {
        self.endpoint.clone().unwrap_or_default()
    }

    /// What a yes to it without a key is kept for: its address and models.
    pub fn yes_for(&self) -> String {
        let mut words = vec!["yes".to_owned(), self.key_for()];
        words.extend(self.models.iter().cloned());
        words.join("\n")
    }

    /// The models a key typed for it is kept for.
    pub fn models_for(&self) -> String {
        self.models.join("\n")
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

/// The server `endpoint` names, read as the provider client reads it (the
/// `url` crate), when a key may go there: https, or http on the computer
/// itself; a host; no user name, no backslash, no query and no fragment.
/// What two readers could read as two servers is no address here.
fn parsed(endpoint: &str) -> Option<Url> {
    let plain = endpoint.len() <= MAX_ENDPOINT_BYTES
        && one_line(endpoint)
        && !endpoint.contains(char::is_whitespace)
        && !endpoint.contains(['\\', '?', '#']);
    if !plain {
        return None;
    }
    // `url` also takes "https:host" and "https:///host".
    let lower = endpoint.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = Url::parse(endpoint).ok()?;
    let whole = url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| !host.is_empty());
    (whole && (url.scheme() == "https" || on_itself(&url))).then_some(url)
}

/// Whether `url` is on the computer itself.
fn on_itself(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        None => false,
    }
}

/// Whether `endpoint` is a server address a set may name: https, or http
/// for a server on the computer itself, of one line, with no user name.
pub fn valid_endpoint(endpoint: &str) -> bool {
    parsed(endpoint).is_some()
}

/// The address `endpoint` names, in one form: scheme, host, port and path,
/// as the provider client reads it, the port left out when it is the
/// scheme's own ("https://llm.example.com/v1"). A name in other letters
/// reads in its ASCII form, so a look-alike shows.
pub fn address(endpoint: &str) -> Option<String> {
    let url = parsed(endpoint)?;
    let text = url.to_string();
    Some(match url.path() {
        "/" => text.trim_end_matches('/').to_owned(),
        _ => text,
    })
}

/// Whether `endpoint` is on the computer itself: localhost, a name under
/// `.localhost`, or a loopback or unspecified address. Such a set works
/// only on the computer it was typed on.
pub fn is_loopback(endpoint: &str) -> bool {
    parsed(endpoint).is_some_and(|url| on_itself(&url))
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
    /// Empty when no name it was given reads.
    pub name: String,
    /// The computer that made it, which alone changes it, or the first one.
    pub maker: DeviceId,
    pub providers: Vec<SetProvider>,
    /// Its maker, when the set uses an address on that computer itself:
    /// only it can use the set.
    pub local_to: Option<DeviceId>,
}

/// What a set's providers record holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Providers {
    #[serde(default)]
    providers: Vec<SetProvider>,
}

fn set_key(id: &str, field: &str) -> Key {
    Key::Other(format!("{SET}/{id}/{field}"))
}

/// The key of room `space`'s set as the first computer writes it (any
/// other's is `Key::own` of it); None for an id no room can carry.
fn room_key(space: &str) -> Option<Key> {
    let thing = room_work(space)?;
    Some(Key::Other(format!(
        "{ROOM_KEYS}/{}/{}",
        thing.kind(),
        thing.id()
    )))
}

/// The rooms computer `by` chose a set for, and the first computer's.
fn rooms_chosen<'a>(household: &'a Household, by: &DeviceId) -> BTreeSet<&'a str> {
    let kind = agent_work::ROOM_WORK;
    [
        format!("{ROOM_KEYS}/{kind}/"),
        format!("{ROOM_KEYS}/{by}/{kind}/"),
    ]
    .into_iter()
    .flat_map(|prefix| {
        let cut = prefix.len();
        household
            .records_under(prefix)
            .filter_map(move |record| match &record.key {
                Key::Other(text) => text.get(cut..),
                _ => None,
            })
    })
    .collect()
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

/// The computer that made set `id`, when its id names one: an id from
/// before sets named their maker names none, and is no set.
pub fn creator(id: &str) -> Option<DeviceId> {
    let head = id.get(..CREATOR_CHARS)?;
    (id.len() > CREATOR_CHARS)
        .then(|| DeviceId::new(head).ok())
        .flatten()
        .filter(|device| device.key().is_some())
}

/// Whether `writer` may change or remove set `id`: the computer that made
/// it, or the first computer. The household refuses any other's records.
pub fn may_write(household: &Household, id: &str, writer: &DeviceId) -> bool {
    household.is_first(writer) || creator(id).as_ref() == Some(writer)
}

/// The ids of `maker`'s sets that count: it is a computer that belongs, it
/// named them, none ended, and it has no more than [`MAX_SETS`] at once (its
/// oldest count). Sorts what the maker wrote: a list of sets asks once for
/// each maker.
fn made_by<'a>(household: &'a Household, maker: &DeviceId) -> BTreeSet<&'a str> {
    #[cfg(test)]
    tests::SORTED.with(|sorted| sorted.set(sorted.get() + 1));
    if !is_computer(household.admission(maker).map(|a| a.kind.as_str())) {
        return BTreeSet::new();
    }
    let mut own: Vec<(&hushall::Stamp, &str)> = household
        .records_under(format!("{SET}/{maker}"))
        .filter(|record| record.at.by == *maker)
        .filter_map(|record| Some((&record.at, set_id_of(&record.key)?, &record.key)))
        .filter(|(_, id, key)| **key == set_key(id, "name") && ended(household, id).is_none())
        .map(|(at, id, _)| (at, id))
        .collect();
    own.sort();
    own.into_iter().take(MAX_SETS).map(|(_, id)| id).collect()
}

/// How a set ended for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// This computer removed it: the one that made it, or the first one.
    By(DeviceId),
    /// The computer that made it is not in this household: it left, was
    /// removed, or belongs to a group this computer was in before. Its sets
    /// end with it.
    WithMaker(DeviceId),
    /// It is from an older build, which named it another way or kept its
    /// records in a group that build knew: its person makes it again.
    Old,
}

/// How set `id` ended, when it did. No later record brings a set back.
fn ended(household: &Household, id: &str) -> Option<Ended> {
    let Some(maker) = creator(id) else {
        return Some(Ended::Old);
    };
    household
        .counted(&set_key(id, "removed"))
        .into_iter()
        .find(|record| record.value == json!(true))
        .map(|record| Ended::By(record.at.by.clone()))
        .or_else(|| {
            // While this computer waits for its first computer's first word
            // it knows no member, so no set ended for that.
            (household.first().is_some() && !household.is_member(&maker))
                .then_some(Ended::WithMaker(maker))
        })
}

/// A set that ended for good, as this computer may still hold its keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub id: String,
    /// Its last name, when it had one that reads.
    pub name: Option<String>,
    pub how: Ended,
}

/// Every set that ended for good, with how: those the household has records
/// of, and of `here`, the sets this computer kept keys for
/// ([`Sidecar::bound_sets`]), those whose every record is gone.
pub fn removed(household: &Household, here: &BTreeSet<String>) -> Vec<Removed> {
    let known = set_ids(household);
    // Its maker is heard and says nothing of it: its records went with those
    // of a build from before, and no one brings them back.
    let forgotten = |id: &str| {
        !known.contains(id)
            && creator(id)
                .and_then(|maker| household.device(&maker))
                .is_some_and(|maker| maker.name.is_some())
    };
    let ids: BTreeSet<&str> = known
        .iter()
        .copied()
        .chain(here.iter().map(String::as_str))
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            Some(Removed {
                id: id.to_owned(),
                name: name_of(household, id),
                how: ended(household, id).or_else(|| forgotten(id).then_some(Ended::Old))?,
            })
        })
        .collect()
}

/// The sets this computer kept keys for (`here`), on a computer that is in
/// no group and joined none: each belongs to a group it was in before.
pub fn left_behind(here: &BTreeSet<String>) -> Vec<Removed> {
    here.iter()
        .map(|id| Removed {
            id: id.clone(),
            name: None,
            how: creator(id).map_or(Ended::Old, Ended::WithMaker),
        })
        .collect()
}

/// The id of every set the household has a record of.
fn set_ids(household: &Household) -> BTreeSet<&str> {
    household
        .records_under(format!("{SET}/"))
        .filter_map(|record| set_id_of(&record.key))
        .collect()
}

/// The newest value of set `id`'s `field` that `read` can read: one that
/// does not read never hides an older one.
fn newest<T>(
    household: &Household,
    id: &str,
    field: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Option<T> {
    household
        .counted(&set_key(id, field))
        .into_iter()
        .rev()
        .find_map(|record| read(&record.value))
}

/// Set `id`'s name, when one it was given reads.
fn name_of(household: &Household, id: &str) -> Option<String> {
    newest(household, id, "name", |value| {
        value
            .as_str()
            .filter(|name| valid_name(name))
            .map(str::to_owned)
    })
}

/// Set `id`, unless it ended or its maker never named it.
pub fn set(household: &Household, id: &str) -> Option<KeySet> {
    let maker = creator(id).filter(|_| valid_set_id(id))?;
    made_by(household, &maker)
        .contains(id)
        .then(|| read_set(household, maker, id))
}

/// Set `id` of `maker`, one that counts, as its records say it.
fn read_set(household: &Household, maker: DeviceId, id: &str) -> KeySet {
    let said = newest(household, id, "providers", |value| {
        serde_json::from_value::<Providers>(value.clone()).ok()
    })
    .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let providers: Vec<SetProvider> = said
        .providers
        .into_iter()
        .filter(SetProvider::is_valid)
        .filter(|each| seen.insert(each.provider.clone()))
        .take(MAX_PROVIDERS)
        .map(SetProvider::settled)
        .collect();
    KeySet {
        id: id.to_owned(),
        name: name_of(household, id).unwrap_or_default(),
        local_to: on_its_maker(&providers).then(|| maker.clone()),
        maker,
        providers,
    }
}

/// The computer whose word set `id`'s providers are now: its maker or the
/// first computer.
pub fn providers_by(household: &Household, id: &str) -> Option<DeviceId> {
    household
        .counted(&set_key(id, "providers"))
        .into_iter()
        .rev()
        .find(|record| serde_json::from_value::<Providers>(record.value.clone()).is_ok())
        .map(|record| record.at.by.clone())
}

/// Whether a provider's address is on the computer itself.
fn on_its_maker(providers: &[SetProvider]) -> bool {
    providers
        .iter()
        .any(|each| each.endpoint.as_deref().is_some_and(is_loopback))
}

/// Every set the household holds, by name.
pub fn sets(household: &Household) -> Vec<KeySet> {
    let makers: BTreeSet<DeviceId> = set_ids(household).into_iter().filter_map(creator).collect();
    let mut sets: Vec<KeySet> = makers
        .into_iter()
        .flat_map(|maker| {
            made_by(household, &maker)
                .into_iter()
                .map(|id| read_set(household, maker.clone(), id))
                .collect::<Vec<_>>()
        })
        .collect();
    sets.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
    sets
}

/// The choice for the room under `key` that counts for computer `asker`'s
/// own work: the newest that `asker` or the first computer wrote.
fn own_say<'a>(household: &'a Household, key: &Key, asker: &DeviceId) -> Option<&'a Record> {
    household
        .counted(key)
        .into_iter()
        .chain(household.counted(&key.clone().own(asker)))
        .max_by(|a, b| a.at.cmp(&b.at))
}

/// Which keys a room's agent work uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomKeys {
    /// No set is chosen: each computer's own keys.
    Own,
    /// This set's.
    Set(KeySet),
    /// The set that was chosen, by id, does not count any more: it ended
    /// (`how`), or its records are gone (None). The room's work waits until
    /// its person chooses again; no other keys are used in its place.
    Ended { id: String, how: Option<Ended> },
}

/// Which keys room `space` uses for computer `asker`'s own work. What
/// another member chose is only a suggestion ([`room_suggestion`]).
pub fn room_keys(household: &Household, space: &str, asker: &DeviceId) -> RoomKeys {
    let chosen = room_key(space)
        .and_then(|key| own_say(household, &key, asker))
        .and_then(|record| record.value.as_str())
        .filter(|id| !id.is_empty());
    let Some(id) = chosen else {
        return RoomKeys::Own;
    };
    match set(household, id) {
        Some(set) => RoomKeys::Set(set),
        None => RoomKeys::Ended {
            id: id.to_owned(),
            how: ended(household, id),
        },
    }
}

/// The set room `space` uses for computer `asker`'s own work, when it
/// chose one that still counts ([`room_keys`]).
pub fn room_set(household: &Household, space: &str, asker: &DeviceId) -> Option<KeySet> {
    match room_keys(household, space, asker) {
        RoomKeys::Set(set) => Some(set),
        RoomKeys::Own | RoomKeys::Ended { .. } => None,
    }
}

/// The set another member chose for room `space`, and which one, when it is
/// not the one that counts for `asker`: the newest such. Never used until
/// `asker`'s person takes it.
pub fn room_suggestion(
    household: &Household,
    space: &str,
    asker: &DeviceId,
) -> Option<(DeviceId, KeySet)> {
    let counts = room_set(household, space, asker).map(|set| set.id);
    let key = room_key(space)?;
    let mut chosen: Vec<&Record> = household
        .devices()
        .iter()
        .filter(|device| device.id != *asker)
        .flat_map(|device| {
            let theirs = household.counted(&key.clone().own(&device.id));
            theirs
                .into_iter()
                .filter(|record| record.at.by == device.id)
                .collect::<Vec<_>>()
        })
        .collect();
    chosen.sort_by(|a, b| b.at.cmp(&a.at));
    chosen.into_iter().find_map(|record| {
        let set = set(household, record.value.as_str()?)?;
        (counts.as_ref() != Some(&set.id)).then(|| (record.at.by.clone(), set))
    })
}

/// The rooms that use set `id` for computer `asker`'s own work, by room id.
pub fn rooms_using(household: &Household, id: &str, asker: &DeviceId) -> Vec<String> {
    rooms_chosen(household, asker)
        .into_iter()
        .filter(|space| {
            room_key(space)
                .and_then(|key| own_say(household, &key, asker))
                .is_some_and(|record| record.value == json!(id))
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

/// What computer `asker`'s agent work for room `space` needs of a computer:
/// the keys of the room's set, when it names one. A set that ended is still
/// needed, and no computer holds it ([`abilities`]): the work goes nowhere.
pub fn needs(household: &Household, space: &str, asker: &DeviceId) -> BTreeSet<String> {
    match room_keys(household, space, asker) {
        RoomKeys::Own => BTreeSet::new(),
        RoomKeys::Set(set) => BTreeSet::from([holds_word(&set.id)]),
        RoomKeys::Ended { id, .. } => BTreeSet::from([holds_word(&id)]),
    }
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
    fn holds(&self, set: &str, provider: &SetProvider) -> bool;
    /// Whether this computer's person said yes to the server set `set` names
    /// now for `provider`: typed its address or a key for it here, or allowed
    /// it. Asked for a server that may take no key.
    fn agreed(&self, set: &str, provider: &SetProvider) -> bool;
}

/// The sets computer `own` holds the keys of: every provider of the set has
/// a key here. A server of the person's own may take none: it counts once
/// this computer's person said yes to it. A set with no providers, or on
/// another computer only, is held by none.
pub fn held_here(household: &Household, own: &DeviceId, keys: &dyn HeldKeys) -> BTreeSet<String> {
    sets(household)
        .into_iter()
        .filter(|set| set.local_to.as_ref().is_none_or(|local| local == own))
        .filter(|set| {
            !set.providers.is_empty()
                && set
                    .providers
                    .iter()
                    .all(|each| match each.provider.as_str() {
                        COMPATIBLE => keys.agreed(&set.id, each),
                        _ => keys.holds(&set.id, each),
                    })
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
    /// The set uses an address on the computer that made it: only that one
    /// changes it.
    #[error("the key set is changed on its own computer")]
    NotHere,
    /// The set is not as its person saw it any more: nothing was kept.
    #[error("the key set changed since it was shown")]
    Moved,
    /// A provider is malformed or named twice.
    #[error("those providers cannot be kept")]
    BadProviders,
    /// This computer has as many sets as it may, or has made as many key set
    /// changes as it may keep.
    #[error("there are too many key sets")]
    Full,
    /// Only the computer that made the set, or the first computer, changes or
    /// removes it.
    #[error("only the computer that made it, or the first computer, changes it")]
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

/// Whether another set of computer `maker` has that name. Another
/// computer's sets take no name from it.
fn taken(household: &Household, name: &str, maker: &DeviceId, except: Option<&str>) -> bool {
    let name = name.to_lowercase();
    sets(household).iter().any(|set| {
        set.maker == *maker && Some(set.id.as_str()) != except && set.name.to_lowercase() == name
    })
}

fn value_of(providers: &Providers) -> Result<Value, KeySetError> {
    serde_json::to_value(providers).map_err(|_| KeySetError::BadProviders)
}

/// The sets computer `own` named or gave providers, and those it only
/// removed.
fn touched<'a>(household: &'a Household, own: &DeviceId) -> (BTreeSet<&'a str>, BTreeSet<&'a str>) {
    let mut changed = BTreeSet::new();
    let mut ended = BTreeSet::new();
    for record in household
        .records_under(format!("{SET}/"))
        .filter(|record| record.at.by == *own)
    {
        let Some(id) = set_id_of(&record.key) else {
            continue;
        };
        if record.key == set_key(id, "removed") {
            ended.insert(id);
        } else {
            changed.insert(id);
        }
    }
    ended.retain(|id| !changed.contains(id));
    (changed, ended)
}

/// Set `id`, when computer `own` may change it.
fn to_change(household: &Household, own: &DeviceId, id: &str) -> Result<KeySet, KeySetError> {
    let set = set(household, id).ok_or(KeySetError::NoSuchSet)?;
    if !may_write(household, id, own) {
        return Err(KeySetError::NotYours);
    }
    may_touch(household, own, id)?;
    Ok(set)
}

/// Refuses an edit to one more set once computer `own` has touched
/// [`MAX_SETS_TOUCHED`]: each touched set then always has room for its
/// three records, so its removal is never refused for want of room. Sets it
/// only removed do not count.
fn may_touch(household: &Household, own: &DeviceId, id: &str) -> Result<(), KeySetError> {
    let (changed, _) = touched(household, own);
    if changed.contains(id) || changed.len() < MAX_SETS_TOUCHED {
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
        if taken(household, name, own, None) {
            return Err(KeySetError::Taken);
        }
        let own_sets = sets(household)
            .iter()
            .filter(|set| set.maker == *own)
            .count();
        if own_sets >= MAX_SETS {
            return Err(KeySetError::Full);
        }
        Ok(vec![
            (set_key(&id, "name"), json!(name)),
            (set_key(&id, "providers"), value_of(&Providers::default())?),
        ])
    })?;
    Ok(id)
}

/// Gives set `id` a new name, on the computer that made it or the first.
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
        let set = to_change(household, own, id)?;
        if taken(household, name, &set.maker, Some(id)) {
            return Err(KeySetError::Taken);
        }
        Ok(vec![(set_key(id, "name"), json!(name))])
    })
}

/// Removes set `id` for good, on the computer that made it or on the first
/// computer. Agent work of the rooms that used it waits until their person
/// chooses again; each computer stops using the set's keys when it learns, and deletes
/// them only when its person says so. It works on a set whose name or
/// providers do not read, too.
pub fn remove(sidecar: &Sidecar, me: &Me, id: &str, clock: &dyn Clock) -> Result<(), KeySetError> {
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        if !set_ids(household).contains(id) || ended(household, id).is_some() {
            return Err(KeySetError::NoSuchSet);
        }
        if !may_write(household, id, own) {
            return Err(KeySetError::NotYours);
        }
        let (changed, ended) = touched(household, own);
        if !changed.contains(id) && ended.len() >= MAX_OTHERS_REMOVED {
            return Err(KeySetError::Full);
        }
        Ok(vec![(set_key(id, "removed"), json!(true))])
    })
}

/// Keeps set `id`'s providers: each provider once, well formed. `saw` is
/// what its person was shown: when the set is otherwise now, nothing is
/// kept. An address on the computer itself is the set's maker's own, so only
/// that computer writes one, or changes a set that has one.
pub fn set_providers(
    sidecar: &Sidecar,
    me: &Me,
    id: &str,
    saw: &[SetProvider],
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
    let providers: Vec<SetProvider> = providers.into_iter().map(SetProvider::settled).collect();
    agent_work::edit_with(sidecar, me, clock, |household, own, _| {
        let set = to_change(household, own, id)?;
        if set.maker != *own && (set.local_to.is_some() || on_its_maker(&providers)) {
            return Err(KeySetError::NotHere);
        }
        if set.providers != saw {
            return Err(KeySetError::Moved);
        }
        Ok(vec![(
            set_key(id, "providers"),
            value_of(&Providers { providers })?,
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
///
/// A room whose set ended can go back to its own computer's keys also on a
/// computer that is alone by now.
pub fn set_room(
    sidecar: &Sidecar,
    me: &Me,
    space: &str,
    id: Option<&str>,
    clock: &dyn Clock,
) -> Result<(), KeySetError> {
    let key = room_key(space).ok_or(KeySetError::Edit(EditError::NotARoom))?;
    agent_work::edit_alone_too(sidecar, me, clock, |household, own, computers| {
        let waits = matches!(room_keys(household, space, own), RoomKeys::Ended { .. });
        if computers.len() < 2 && (id.is_some() || !waits) {
            return Err(EditError::Alone.into());
        }
        let value = match id {
            Some(id) => json!(set(household, id).ok_or(KeySetError::NoSuchSet)?.id),
            None => json!(""),
        };
        let key = household.mine(key, own);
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
    // A record that names a set for a room whose choice it is.
    let counting: BTreeSet<&Key> = rooms_chosen(household, own)
        .into_iter()
        .filter_map(|space| own_say(household, &room_key(space)?, own))
        .map(|record| &record.key)
        .collect();
    let names_a_set = |record: &hushall::Record| {
        record.value.as_str().is_some_and(|set| !set.is_empty()) && counting.contains(&record.key)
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

/// Whether a key typed here, or a yes given here, is for the server its set
/// names now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyServer {
    /// The same address: the key may be used. For a yes without a key, the
    /// same models too.
    Same,
    /// The set names another now (its address; None for the provider's own
    /// service) than the one a key was typed for or this computer's person
    /// allowed, or none was. The key is not used until it is typed again.
    Changed { server: Option<String> },
    /// The same address, with other models than this computer's person saw:
    /// the key is not used until they say yes to these.
    ModelsChanged,
    /// The provider names no server where it must.
    Unknown,
}

/// What is noted for a key while it is being stored: no address, no
/// provider's own service and no yes. A crash before the real note leaves a
/// key that is for no server, and that can still be found and deleted.
pub const NO_SERVER: &str = "none";

/// Where the key typed here for provider `now` of set `set_id` (`keyed`), or
/// the yes given here to a server without one, stands against `now`, what
/// the set names now. A computer that changes a set's address or models
/// cannot have another computer send its key, or its work, there.
pub fn key_server(sidecar: &Sidecar, set_id: &str, now: &SetProvider, keyed: bool) -> KeyServer {
    if now.provider == COMPATIBLE && now.endpoint.is_none() {
        return KeyServer::Unknown;
    }
    let wanted = if keyed { now.key_for() } else { now.yes_for() };
    let bound = sidecar.set_key_server(set_id, &now.provider);
    if !matches!(bound, Ok(Some(bound)) if bound == wanted) {
        return KeyServer::Changed {
            server: now.endpoint.clone(),
        };
    }
    // A yes without a key names the models itself.
    let models = || sidecar.set_key_models(set_id, &now.provider);
    if keyed && !matches!(models(), Ok(Some(models)) if models == now.models_for()) {
        return KeyServer::ModelsChanged;
    }
    KeyServer::Same
}

/// Notes that the key typed here for set `set_id` is for `now`, its address
/// and its models, as its person saw them. The models go first: until the
/// address is noted the key is for nothing.
pub fn bind_key(
    sidecar: &Sidecar,
    set_id: &str,
    now: &SetProvider,
) -> Result<(), crate::sidecar::SidecarError> {
    sidecar.bind_set_models(set_id, &now.provider, &now.models_for())?;
    sidecar.bind_set_key(set_id, &now.provider, &now.key_for())
}

/// The keys held here that are for the server their set names now
/// ([`key_server`]); the household hears only of those.
pub struct ForServer<'a> {
    pub keys: &'a dyn HeldKeys,
    pub sidecar: &'a Sidecar,
}

impl HeldKeys for ForServer<'_> {
    fn holds(&self, set: &str, provider: &SetProvider) -> bool {
        self.keys.holds(set, provider)
            && key_server(self.sidecar, set, provider, true) == KeyServer::Same
    }

    fn agreed(&self, set: &str, provider: &SetProvider) -> bool {
        let keyed = self.keys.holds(set, provider);
        key_server(self.sidecar, set, provider, keyed) == KeyServer::Same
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

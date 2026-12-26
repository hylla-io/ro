//! Key sets: named groups of AI provider keys (Settings › AI) and the set a
//! room uses (the room editor's "Agent work" group). The rules live in
//! `ro_sync::household::key_sets`: a set's name, server addresses and
//! models are household records the other computers take at their next
//! exchange. Its keys are not. A key typed here goes into this computer's
//! own vault under a name made from the set's id, and the household learns
//! only that this computer holds the set's keys.
//!
//! Every target runs it, as the household does. Keys are kept only where
//! the app keeps provider keys today: the Keychain on a Mac, Credential
//! Manager on Windows, with the Work feature built in. Elsewhere the frame
//! says keys cannot be kept on this computer yet. Nothing here logs a key.

use super::*;
use ro_core::work::model::WorkModelProvider;
use ro_sync::household::hushall::{DeviceId, Household};
use ro_sync::household::key_sets::{
    self, ForServer, HeldKeys, KeyServer, KeySet, KeySetError, RoomKeys, SetProvider, Standing,
};
use ro_sync::household::{self, agent_work, Me};
use ro_sync::sidecar::Sidecar;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use sync_household::ShownName;

/// Every provider a set may name, the order Settings lists them in.
const PROVIDERS: [WorkModelProvider; 10] = [
    WorkModelProvider::Anthropic,
    WorkModelProvider::OpenAi,
    WorkModelProvider::Google,
    WorkModelProvider::XAi,
    WorkModelProvider::Mistral,
    WorkModelProvider::DeepSeek,
    WorkModelProvider::Groq,
    WorkModelProvider::Cerebras,
    WorkModelProvider::OpenRouter,
    WorkModelProvider::Compatible,
];

/// The word a provider goes by in a set's record, as the frame names it.
fn provider_word(provider: WorkModelProvider) -> Option<String> {
    serde_json::to_value(provider)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

fn provider_of(word: &str) -> Option<WorkModelProvider> {
    serde_json::from_value(serde_json::Value::String(word.to_owned())).ok()
}

/// The vault refused, or the key is not one it can keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VaultRefused;

/// Where this computer keeps the keys of key sets. Tests use a fake in
/// memory, never the system vault.
pub(crate) trait SetVault: Send + Sync {
    /// Whether this computer can keep keys at all.
    fn can_keep(&self) -> bool;
    /// Keeps `secret` as `provider`'s key in set `set`.
    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: String,
    ) -> Result<(), VaultRefused>;
    /// Drops it; dropping a key that is not there succeeds.
    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), VaultRefused>;
    /// Whether it is there, never reading it.
    fn present(&self, set: &str, provider: WorkModelProvider) -> bool;
}

/// The system vault, as provider keys use it, with what it said of each
/// key kept for this run of the app: it is asked once per key.
#[cfg(feature = "work-product")]
struct SystemVault {
    seen: Mutex<HashMap<(String, WorkModelProvider), bool>>,
}

#[cfg(feature = "work-product")]
impl SystemVault {
    fn note(&self, set: &str, provider: WorkModelProvider, present: bool) {
        lock(&self.seen).insert((set.to_owned(), provider), present);
    }
}

#[cfg(feature = "work-product")]
impl SetVault for SystemVault {
    fn can_keep(&self) -> bool {
        cfg!(any(target_os = "macos", target_os = "windows"))
    }

    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: String,
    ) -> Result<(), VaultRefused> {
        use ro_agentic::lead::keys::{SetKeyVault, SystemSetVault};
        let secret = ro_agentic::lead::LeadSecret::new(secret).map_err(|_| VaultRefused)?;
        SystemSetVault
            .store(set, provider, &secret)
            .map_err(|_| VaultRefused)?;
        self.note(set, provider, true);
        Ok(())
    }

    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), VaultRefused> {
        use ro_agentic::lead::keys::{SetKeyVault, SystemSetVault};
        SystemSetVault
            .clear(set, provider)
            .map_err(|_| VaultRefused)?;
        self.note(set, provider, false);
        Ok(())
    }

    fn present(&self, set: &str, provider: WorkModelProvider) -> bool {
        use ro_agentic::lead::keys::{SetKeyVault, SystemSetVault};
        if let Some(known) = lock(&self.seen).get(&(set.to_owned(), provider)) {
            return *known;
        }
        let Ok(present) = SystemSetVault.present(set, provider) else {
            return false;
        };
        self.note(set, provider, present);
        present
    }
}

/// A build without the Work feature keeps no AI keys.
#[cfg(not(feature = "work-product"))]
struct SystemVault;

#[cfg(not(feature = "work-product"))]
impl SetVault for SystemVault {
    fn can_keep(&self) -> bool {
        false
    }
    fn store(&self, _: &str, _: WorkModelProvider, _: String) -> Result<(), VaultRefused> {
        Err(VaultRefused)
    }
    fn clear(&self, _: &str, _: WorkModelProvider) -> Result<(), VaultRefused> {
        Ok(())
    }
    fn present(&self, _: &str, _: WorkModelProvider) -> bool {
        false
    }
}

fn vault() -> &'static dyn SetVault {
    #[cfg(feature = "work-product")]
    {
        static VAULT: std::sync::OnceLock<SystemVault> = std::sync::OnceLock::new();
        VAULT.get_or_init(|| SystemVault {
            seen: Mutex::new(HashMap::new()),
        })
    }
    #[cfg(not(feature = "work-product"))]
    {
        &SystemVault
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The vault, as the household asks it: which keys are here.
struct Here<'a>(&'a dyn SetVault);

impl HeldKeys for Here<'_> {
    fn holds(&self, set: &str, provider: &SetProvider) -> bool {
        provider_of(&provider.provider).is_some_and(|provider| self.0.present(set, provider))
    }

    /// The vault knows of no server: [`ForServer`] does.
    fn agreed(&self, _: &str, _: &SetProvider) -> bool {
        false
    }
}

/// Where a set's keys are, in the words its row says.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum KeySetStanding {
    /// "Keys are on this computer."
    Here,
    /// "Keys are on my-studio only." The other computers, by name.
    On { names: Vec<ShownName> },
    /// "No computer has keys for this set."
    Nobody,
}

/// One provider of a set.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct KeySetProviderView {
    pub(crate) provider: WorkModelProvider,
    /// The address of the person's own server, for a compatible server.
    pub(crate) endpoint: Option<String>,
    /// The models to use, the main one first.
    pub(crate) models: Vec<String>,
    /// This computer holds this provider's key for the set, for the address
    /// the set names now.
    pub(crate) key_here: bool,
    /// A key is here, but the set names another address than the one it was
    /// typed for: it is not used until it is typed again.
    pub(crate) server_changed: bool,
    /// The set names a server of someone's own, no key for it is here, and
    /// this computer's person did not say yes to that address with these
    /// models: nothing goes there until they do, or type a key for it.
    pub(crate) needs_yes: bool,
    /// A key is here for this very address, but another computer changed the
    /// models since: it is not used until this computer's person says yes to
    /// them.
    pub(crate) models_changed: bool,
}

/// One set, as Settings lists it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct KeySetView {
    pub(crate) id: String,
    /// None when no name it was given reads.
    pub(crate) name: Option<ShownName>,
    /// The computer that made it; None for this one.
    pub(crate) made_on: Option<ShownName>,
    /// This computer may change and remove it: it made it, or it is the
    /// first computer. Any other only uses it.
    pub(crate) editable: bool,
    /// The other computer whose word the providers are now; None when this
    /// one wrote them.
    pub(crate) changed_by: Option<ShownName>,
    pub(crate) providers: Vec<KeySetProviderView>,
    pub(crate) standing: KeySetStanding,
    /// The computer whose own address the set uses, by name; only it can
    /// use the set. None for a set any computer can use.
    pub(crate) only_on: Option<ShownName>,
    /// That computer is this one.
    pub(crate) only_here: bool,
    /// The rooms that use the set, by room id.
    pub(crate) rooms: Vec<String>,
}

/// How a set ended.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeySetEnded {
    /// A computer removed it.
    Removed,
    /// The computer that made it left or was removed.
    WithMaker,
    /// It was made before sets belonged to the computer that made them: its
    /// person makes it again.
    Old,
}

/// A set that ended whose keys are still stored here.
/// Nothing uses them; they stay until this computer's person deletes them.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct RemovedKeySet {
    pub(crate) id: String,
    /// Its last name, when it had one.
    pub(crate) name: Option<ShownName>,
    /// The computer that removed it, by name.
    pub(crate) by: Option<ShownName>,
    pub(crate) how: KeySetEnded,
}

/// Why the last change was not kept.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeySetFault {
    /// Another set has that name.
    Taken,
    /// The name is empty or too long.
    BadName,
    /// A server address or model name is not one that can be kept.
    BadProviders,
    /// The set uses an address on another computer: change it there.
    NotHere,
    /// Only the computer that made the set, or the first computer, changes
    /// it.
    NotYours,
    /// The set changed since its person saw it: nothing was kept.
    Moved,
    /// This computer keeps as many key sets, or changes to them, as it may.
    Full,
    /// This computer's vault did not keep or drop the key.
    Vault,
    /// Anything else.
    Failed,
}

/// What Settings › AI shows of key sets.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct KeySetsStatus {
    /// Key sets show where there is more than one computer, or where keys of
    /// sets that ended are still stored.
    pub(crate) shows: bool,
    /// This is the only computer: there is no set to make or use, only keys
    /// to delete.
    pub(crate) alone: bool,
    /// This computer can keep keys.
    pub(crate) can_keep: bool,
    pub(crate) sets: Vec<KeySetView>,
    /// Removed sets whose keys are still stored here.
    pub(crate) removed_here: Vec<RemovedKeySet>,
    pub(crate) fault: Option<KeySetFault>,
}

/// A provider of a set, as the frame sends it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct KeySetProviderInput {
    pub(crate) provider: WorkModelProvider,
    pub(crate) endpoint: Option<String>,
    pub(crate) models: Vec<String>,
}

fn fault_of(error: &KeySetError) -> KeySetFault {
    match error {
        KeySetError::Taken => KeySetFault::Taken,
        KeySetError::BadName => KeySetFault::BadName,
        KeySetError::BadProviders => KeySetFault::BadProviders,
        KeySetError::NotHere => KeySetFault::NotHere,
        KeySetError::NotYours => KeySetFault::NotYours,
        KeySetError::Moved => KeySetFault::Moved,
        KeySetError::Full | KeySetError::Edit(agent_work::EditError::Full) => KeySetFault::Full,
        KeySetError::Edit(_) | KeySetError::NoSuchSet | KeySetError::RoomsFull(_) => {
            KeySetFault::Failed
        }
    }
}

/// The names the household's computers show.
type Names = HashMap<DeviceId, ShownName>;

fn names_of(household: &Household, own: &DeviceId, computers: &[agent_work::Computer]) -> Names {
    computers
        .iter()
        .filter_map(|computer| {
            let vouched = computer.this || household::vouched(household, own, &computer.id);
            let name = ShownName::new(computer.name.clone()?, vouched);
            Some((computer.id.clone(), name))
        })
        .collect()
}

/// A set's name, marked when another computer made the set; None when none
/// it was given reads.
pub(crate) fn set_name(set: &KeySet, own: &DeviceId) -> Option<ShownName> {
    (!set.name.is_empty()).then(|| ShownName::new(&set.name, set.maker == *own))
}

fn standing_of(standing: Standing, names: &Names) -> KeySetStanding {
    match standing {
        Standing::Here => KeySetStanding::Here,
        Standing::Nobody => KeySetStanding::Nobody,
        // A computer with no name that reads is left out, but for the only
        // one: the keys are somewhere, and the row says so.
        Standing::On(on) => {
            let named: Vec<ShownName> = on.iter().filter_map(|id| names.get(id).cloned()).collect();
            KeySetStanding::On {
                names: if named.is_empty() {
                    vec![ShownName::claimed("")]
                } else {
                    named
                },
            }
        }
    }
}

/// Set `set` as Settings lists it, from computer `own`.
fn view_of(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    names: &Names,
    vault: &dyn SetVault,
    set: KeySet,
) -> KeySetView {
    let standing = standing_of(key_sets::standing(household, own, &set), names);
    let providers = set
        .providers
        .iter()
        .filter_map(|each| {
            let provider = provider_of(&each.provider)?;
            let present = vault.present(&set.id, provider);
            let server = key_sets::key_server(sidecar, &set.id, each, present);
            // A set on another computer's own address is never used here.
            let usable = set.local_to.as_ref().is_none_or(|local| local == own);
            let keyless = usable && provider == WorkModelProvider::Compatible;
            let changed = matches!(server, KeyServer::Changed { .. });
            Some(KeySetProviderView {
                provider,
                endpoint: each.endpoint.clone(),
                models: each.models.clone(),
                key_here: present && server == KeyServer::Same,
                server_changed: present && changed,
                needs_yes: !present && keyless && changed,
                models_changed: present && usable && server == KeyServer::ModelsChanged,
            })
        })
        .collect();
    KeySetView {
        rooms: key_sets::rooms_using(household, &set.id, own),
        // A computer that said no name yet is said as "another computer".
        only_on: set
            .local_to
            .as_ref()
            .map(|id| names.get(id).cloned().unwrap_or(ShownName::claimed(""))),
        only_here: set.local_to.as_ref() == Some(own),
        made_on: (set.maker != *own).then(|| {
            names
                .get(&set.maker)
                .cloned()
                .unwrap_or(ShownName::claimed(""))
        }),
        editable: key_sets::may_write(household, &set.id, own),
        changed_by: key_sets::providers_by(household, &set.id)
            .filter(|by| by != own)
            .map(|by| names.get(&by).cloned().unwrap_or(ShownName::claimed(""))),
        name: set_name(&set, own),
        id: set.id,
        providers,
        standing,
    }
}

/// What Settings shows, from what `sidecar` holds.
fn status_of(sidecar: &Sidecar, me: &Me, vault: &dyn SetVault) -> KeySetsStatus {
    let (Ok(household), Ok(own)) = (Household::load(sidecar), sidecar.member_id()) else {
        return KeySetsStatus::default();
    };
    let Ok(own) = DeviceId::new(own) else {
        return KeySetsStatus::default();
    };
    let computers = agent_work::computers(&household, &own, me);
    let names = names_of(&household, &own, &computers);
    if computers.len() < 2 {
        // It started over, left its group or removed the others: the keys it
        // kept for their sets are still here, and only it can delete them.
        let removed_here = removed_here(sidecar, &household, &own, &names, vault);
        return KeySetsStatus {
            shows: !removed_here.is_empty(),
            alone: true,
            can_keep: vault.can_keep(),
            removed_here,
            ..KeySetsStatus::default()
        };
    }
    KeySetsStatus {
        shows: true,
        alone: false,
        can_keep: vault.can_keep(),
        sets: key_sets::sets(&household)
            .into_iter()
            .map(|set| view_of(sidecar, &household, &own, &names, vault, set))
            .collect(),
        removed_here: removed_here(sidecar, &household, &own, &names, vault),
        fault: None,
    }
}

/// Every set that ended for good, of the household's and of `here`, the ones
/// this computer noted keys for.
fn ended_sets(
    sidecar: &Sidecar,
    household: &Household,
    here: &BTreeSet<String>,
) -> Vec<key_sets::Removed> {
    let in_no_group =
        household.first().is_none() && sidecar.kept_links().is_ok_and(|links| links.is_empty());
    if in_no_group {
        key_sets::left_behind(here)
    } else {
        key_sets::removed(household, here)
    }
}

/// The removed sets whose keys are still stored here: those another
/// computer removed, those whose maker is not in this household (it is gone,
/// or this computer started over or left), and one removed here whose
/// keys the vault did not drop.
fn removed_here(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    names: &Names,
    vault: &dyn SetVault,
) -> Vec<RemovedKeySet> {
    let here = sidecar.bound_sets().unwrap_or_default();
    ended_sets(sidecar, household, &here)
        .into_iter()
        // Every key stored here is noted, but for one of an old set: the vault
        // is not asked about each set another computer made and removed.
        .filter(|set| here.contains(&set.id) || set.how == key_sets::Ended::Old)
        .filter(|set| holds_any(vault, &set.id))
        .map(|set| {
            let (how, by) = match &set.how {
                key_sets::Ended::By(by) => (KeySetEnded::Removed, names.get(by).cloned()),
                key_sets::Ended::WithMaker(_) => (KeySetEnded::WithMaker, None),
                key_sets::Ended::Old => (KeySetEnded::Old, None),
            };
            let mine = key_sets::creator(&set.id).as_ref() == Some(own);
            RemovedKeySet {
                name: set.name.map(|name| ShownName::new(name, mine)),
                id: set.id,
                by,
                how,
            }
        })
        .collect()
}

fn holds_any(vault: &dyn SetVault, set: &str) -> bool {
    PROVIDERS
        .into_iter()
        .any(|provider| vault.present(set, provider))
}

/// Says in the household which sets this computer holds the keys of. Each
/// household round runs it. A set another computer removed keeps its keys
/// here until this computer's person deletes them (`key_set_delete_keys`).
pub(crate) fn tend(sidecar: &Sidecar, me: &Me) {
    tend_with(sidecar, me, vault(), &hushall_clock());
}

fn tend_with(
    sidecar: &Sidecar,
    me: &Me,
    vault: &dyn SetVault,
    clock: &dyn ro_sync::household::hushall::Clock,
) {
    // Only keys for the server their set names now count as held.
    let keys = ForServer {
        keys: &Here(vault),
        sidecar,
    };
    let _ = key_sets::publish_held(sidecar, me, &keys, clock);
}

/// Drops every key set `set` may hold here; true when all went.
fn drop_keys(vault: &dyn SetVault, set: &str) -> bool {
    PROVIDERS
        .into_iter()
        .filter(|provider| vault.present(set, *provider))
        .all(|provider| vault.clear(set, provider).is_ok())
}

/// One change, then this computer's word on which keys it holds, then an
/// exchange at once. The status after it, with why it failed, if it did.
fn change(
    vault: &dyn SetVault,
    edit: impl FnOnce(&Sidecar, &Me) -> Result<(), KeySetFault>,
) -> KeySetsStatus {
    let Some(sidecar) = sync_settings::sidecar() else {
        return KeySetsStatus {
            fault: Some(KeySetFault::Failed),
            ..KeySetsStatus::default()
        };
    };
    let me = sync_household::me(&sidecar);
    let outcome = edit(&sidecar, &me);
    tend_with(&sidecar, &me, vault, &hushall_clock());
    sync_household::nudge();
    KeySetsStatus {
        fault: outcome.err(),
        ..status_of(&sidecar, &me, vault)
    }
}

fn hushall_clock() -> ro_sync::household::hushall::SystemClock {
    ro_sync::household::hushall::SystemClock::new()
}

fn edit_err(error: KeySetError) -> KeySetFault {
    fault_of(&error)
}

fn add_set(sidecar: &Sidecar, me: &Me, name: &str) -> Result<(), KeySetFault> {
    key_sets::add(sidecar, me, name, &hushall_clock())
        .map(drop)
        .map_err(edit_err)
}

fn rename_set(sidecar: &Sidecar, me: &Me, id: &str, name: &str) -> Result<(), KeySetFault> {
    key_sets::rename(sidecar, me, id, name, &hushall_clock()).map_err(edit_err)
}

fn remove_set(
    sidecar: &Sidecar,
    me: &Me,
    vault: &dyn SetVault,
    id: &str,
) -> Result<(), KeySetFault> {
    key_sets::remove(sidecar, me, id, &hushall_clock()).map_err(edit_err)?;
    // This computer drops the set's keys at once, as its person asked. The
    // others keep theirs until their own person deletes them.
    drop_keys(vault, id).then_some(()).ok_or(KeySetFault::Vault)
}

/// Deletes the keys of a set removed for good from this computer.
fn delete_removed_keys(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
) -> Result<(), KeySetFault> {
    let household = Household::load(sidecar).map_err(|_| KeySetFault::Failed)?;
    let here = BTreeSet::from([id.to_owned()]);
    if !ended_sets(sidecar, &household, &here)
        .iter()
        .any(|set| set.id == id)
    {
        return Err(KeySetFault::Failed);
    }
    if !drop_keys(vault, id) {
        return Err(KeySetFault::Vault);
    }
    sidecar.forget_set_keys(id).map_err(|_| KeySetFault::Failed)
}

/// A set's providers as the frame sent them, in the form they are kept in.
fn providers_from(sent: Vec<KeySetProviderInput>) -> Result<Vec<SetProvider>, KeySetFault> {
    sent.into_iter()
        .map(|each| {
            let provider = provider_word(each.provider).ok_or(KeySetFault::BadProviders)?;
            Ok(SetProvider {
                provider,
                endpoint: each
                    .endpoint
                    .map(|endpoint| endpoint.trim().to_owned())
                    .filter(|endpoint| !endpoint.is_empty()),
                models: each
                    .models
                    .into_iter()
                    .map(|model| model.trim().to_owned())
                    .filter(|model| !model.is_empty())
                    .collect(),
            }
            .settled())
        })
        .collect()
}

/// The server of someone's own among `providers`, when they name one.
fn own_server(providers: &[SetProvider]) -> Option<&SetProvider> {
    providers
        .iter()
        .find(|each| each.provider == key_sets::COMPATIBLE && each.endpoint.is_some())
}

/// Keeps the providers of set `id`, changed from `saw`, what the page
/// showed: refused when the set is otherwise now.
fn set_providers(
    sidecar: &Sidecar,
    me: &Me,
    vault: &dyn SetVault,
    id: &str,
    saw: Vec<KeySetProviderInput>,
    providers: Vec<KeySetProviderInput>,
) -> Result<(), KeySetFault> {
    let saw = providers_from(saw)?;
    let kept = providers_from(providers)?;
    let bound = sidecar
        .set_key_server(id, key_sets::COMPATIBLE)
        .map_err(|_| KeySetFault::Failed)?;
    // The keys here in use for what the page showed.
    let in_use: Vec<&SetProvider> = saw
        .iter()
        .filter(|was| provider_of(&was.provider).is_some_and(|p| vault.present(id, p)))
        .filter(|was| key_sets::key_server(sidecar, id, was, true) == KeyServer::Same)
        .collect();
    key_sets::set_providers(sidecar, me, id, &saw, kept.clone(), &hushall_clock())
        .map_err(edit_err)?;
    // An address its person typed here is their yes to that server without a
    // key; and who said yes to the one the page showed says it to the models
    // they gave it now.
    if let Some(now) = own_server(&kept) {
        let was = own_server(&saw);
        let typed = was.is_none_or(|was| was.endpoint != now.endpoint);
        let agreed = was.is_some_and(|was| bound.as_deref() == Some(was.yes_for().as_str()));
        if (typed || agreed) && !vault.present(id, WorkModelProvider::Compatible) {
            sidecar
                .bind_set_key(id, key_sets::COMPATIBLE, &now.yes_for())
                .map_err(|_| KeySetFault::Failed)?;
        }
    }
    // Who changes the models of a key in use here says yes to them.
    for now in &kept {
        let same =
            |was: &&&SetProvider| was.provider == now.provider && was.endpoint == now.endpoint;
        if in_use.iter().any(|was| same(&was)) {
            key_sets::bind_key(sidecar, id, now).map_err(|_| KeySetFault::Failed)?;
        }
    }
    // A provider the set no longer names keeps no key here.
    let named: BTreeSet<&str> = kept.iter().map(|each| each.provider.as_str()).collect();
    for provider in PROVIDERS {
        let gone = provider_word(provider).is_some_and(|word| !named.contains(word.as_str()));
        if gone && vault.present(id, provider) && vault.clear(id, provider).is_err() {
            return Err(KeySetFault::Vault);
        }
    }
    Ok(())
}

/// The provider of set `id` that goes by `word`, as the set names it now.
fn provider_now(sidecar: &Sidecar, id: &str, word: &str) -> Result<SetProvider, KeySetFault> {
    let household = Household::load(sidecar).map_err(|_| KeySetFault::Failed)?;
    let own = sidecar
        .member_id()
        .ok()
        .and_then(|own| DeviceId::new(own).ok())
        .ok_or(KeySetFault::Failed)?;
    let set = key_sets::set(&household, id).ok_or(KeySetFault::Failed)?;
    if set.local_to.is_some_and(|local| local != own) {
        return Err(KeySetFault::NotHere);
    }
    set.providers
        .into_iter()
        .find(|each| each.provider == word)
        .ok_or(KeySetFault::Moved)
}

/// This computer's person says yes to `server` with `models`, as their page
/// showed them, for set `id` without a key: refused when the set names
/// anything else now.
fn use_server(
    sidecar: &Sidecar,
    id: &str,
    server: &str,
    models: &[String],
) -> Result<(), KeySetFault> {
    let now = provider_now(sidecar, id, key_sets::COMPATIBLE)?;
    if now.endpoint.as_deref() != Some(server) || now.models != models {
        return Err(KeySetFault::Moved);
    }
    sidecar
        .bind_set_key(id, key_sets::COMPATIBLE, &now.yes_for())
        .map_err(|_| KeySetFault::Failed)
}

/// This computer's person says yes to `models`, as their page showed them,
/// for the key they typed for `provider` of set `id` and `server`: refused
/// when the set names anything else now, or no key for that address is here.
fn use_models(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
    provider: WorkModelProvider,
    server: Option<&str>,
    models: &[String],
) -> Result<(), KeySetFault> {
    let word = provider_word(provider).ok_or(KeySetFault::Failed)?;
    let now = provider_now(sidecar, id, &word)?;
    let keyed = vault.present(id, provider)
        && matches!(
            key_sets::key_server(sidecar, id, &now, true),
            KeyServer::Same | KeyServer::ModelsChanged
        );
    if now.endpoint.as_deref() != server || now.models != models || !keyed {
        return Err(KeySetFault::Moved);
    }
    key_sets::bind_key(sidecar, id, &now).map_err(|_| KeySetFault::Failed)
}

/// Keeps a key for `provider` of set `id`, for `server`, the address the
/// page showed (None: the provider's own service), with `models`, and for no
/// other: refused when the set names anything else now.
fn enter_key(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
    provider: WorkModelProvider,
    server: Option<&str>,
    models: &[String],
    secret: String,
) -> Result<(), KeySetFault> {
    let word = provider_word(provider).ok_or(KeySetFault::Failed)?;
    let now = provider_now(sidecar, id, &word)?;
    if now.endpoint.as_deref() != server || now.models != models {
        return Err(KeySetFault::Moved);
    }
    // A server of someone's own with no address yet takes no key.
    if !vault.can_keep() || (word == key_sets::COMPATIBLE && server.is_none()) {
        return Err(KeySetFault::Failed);
    }
    // The old address goes first: stopped at any step after it, the key that
    // is stored is for no server, never the new key for the old one.
    sidecar
        .bind_set_key(id, &word, key_sets::NO_SERVER)
        .map_err(|_| KeySetFault::Failed)?;
    vault
        .store(id, provider, secret)
        .map_err(|_| KeySetFault::Vault)?;
    key_sets::bind_key(sidecar, id, &now).map_err(|_| KeySetFault::Failed)
}

fn clear_key(
    vault: &dyn SetVault,
    id: &str,
    provider: WorkModelProvider,
) -> Result<(), KeySetFault> {
    if !key_sets::valid_set_id(id) {
        return Err(KeySetFault::Failed);
    }
    vault.clear(id, provider).map_err(|_| KeySetFault::Vault)
}

async fn run(
    caller: WebviewWindow,
    label: &'static str,
    work: impl FnOnce(&'static dyn SetVault) -> KeySetsStatus + Send + 'static,
) -> KeySetsStatus {
    if !authorize(&caller, CallerPolicy::Main, label) {
        return KeySetsStatus::default();
    }
    tauri::async_runtime::spawn_blocking(move || work(vault()))
        .await
        .unwrap_or_default()
}

/// Settings › AI: the key sets and where their keys are.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_sets_status(caller: WebviewWindow) -> KeySetsStatus {
    run(caller, "key_sets_status", |vault| {
        sync_settings::sidecar()
            .map(|sidecar| status_of(&sidecar, &sync_household::me(&sidecar), vault))
            .unwrap_or_default()
    })
    .await
}

/// Makes a new set with no providers yet.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_add(caller: WebviewWindow, name: String) -> KeySetsStatus {
    run(caller, "key_set_add", move |vault| {
        change(vault, |sidecar, me| add_set(sidecar, me, &name))
    })
    .await
}

/// Gives a set a new name.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_rename(
    caller: WebviewWindow,
    set: String,
    name: String,
) -> KeySetsStatus {
    run(caller, "key_set_rename", move |vault| {
        change(vault, |sidecar, me| rename_set(sidecar, me, &set, &name))
    })
    .await
}

/// Removes a set for good, and its keys on this computer. The frame asks
/// first when rooms use it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_remove(caller: WebviewWindow, set: String) -> KeySetsStatus {
    run(caller, "key_set_remove", move |vault| {
        change(vault, |sidecar, me| remove_set(sidecar, me, vault, &set))
    })
    .await
}

/// Deletes from this computer the keys of a set that ended.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_delete_keys(caller: WebviewWindow, set: String) -> KeySetsStatus {
    run(caller, "key_set_delete_keys", move |vault| {
        change(vault, |sidecar, _| {
            delete_removed_keys(sidecar, vault, &set)
        })
    })
    .await
}

/// Keeps a set's providers, their server addresses and models. `saw` is what
/// the page showed: a set that is otherwise now keeps them.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_providers(
    caller: WebviewWindow,
    set: String,
    saw: Vec<KeySetProviderInput>,
    providers: Vec<KeySetProviderInput>,
) -> KeySetsStatus {
    run(caller, "key_set_providers", move |vault| {
        change(vault, |sidecar, me| {
            set_providers(sidecar, me, vault, &set, saw, providers)
        })
    })
    .await
}

/// Keeps a key for one provider of a set, on this computer only, for
/// `server` with `models`: what the page showed when its person began.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_enter_key(
    caller: WebviewWindow,
    set: String,
    provider: WorkModelProvider,
    server: Option<String>,
    models: Vec<String>,
    secret: String,
) -> KeySetsStatus {
    run(caller, "key_set_enter_key", move |vault| {
        change(vault, |sidecar, _| {
            enter_key(
                sidecar,
                vault,
                &set,
                provider,
                server.as_deref(),
                &models,
                secret,
            )
        })
    })
    .await
}

/// Allows the key typed here for one provider of a set to be used with
/// `models`, which another computer changed since: `server` and `models` are
/// what its person read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_use_models(
    caller: WebviewWindow,
    set: String,
    provider: WorkModelProvider,
    server: Option<String>,
    models: Vec<String>,
) -> KeySetsStatus {
    run(caller, "key_set_use_models", move |vault| {
        change(vault, |sidecar, _| {
            use_models(sidecar, vault, &set, provider, server.as_deref(), &models)
        })
    })
    .await
}

/// Allows this computer to use the server a set names, without a key:
/// `server` and `models` are what its person read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_use_server(
    caller: WebviewWindow,
    set: String,
    server: String,
    models: Vec<String>,
) -> KeySetsStatus {
    run(caller, "key_set_use_server", move |vault| {
        change(vault, |sidecar, _| {
            use_server(sidecar, &set, &server, &models)
        })
    })
    .await
}

/// Drops one provider's key of a set from this computer.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_clear_key(
    caller: WebviewWindow,
    set: String,
    provider: WorkModelProvider,
) -> KeySetsStatus {
    run(caller, "key_set_clear_key", move |vault| {
        change(vault, |_, _| clear_key(vault, &set, provider))
    })
    .await
}

/// A set as the room editor offers it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct RoomKeySet {
    pub(crate) id: String,
    /// None when no name it was given reads.
    pub(crate) name: Option<ShownName>,
    pub(crate) standing: KeySetStanding,
}

/// Why the key set a room uses does not count any more.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RoomKeysEnded {
    /// A computer removed it.
    Removed,
    /// The computer that made it is not in the group.
    WithMaker,
    /// It is from before sets belonged to the computer that made them, or
    /// what it said is gone.
    Lost,
}

/// Why room `space`'s chosen key set ended; None while it uses one that
/// counts, or this computer's keys.
pub(crate) fn room_keys_ended(
    household: &Household,
    own: &DeviceId,
    space: &str,
) -> Option<RoomKeysEnded> {
    let RoomKeys::Ended { how, .. } = key_sets::room_keys(household, space, own) else {
        return None;
    };
    Some(match how {
        Some(key_sets::Ended::By(_)) => RoomKeysEnded::Removed,
        Some(key_sets::Ended::WithMaker(_)) => RoomKeysEnded::WithMaker,
        Some(key_sets::Ended::Old) | None => RoomKeysEnded::Lost,
    })
}

/// The sets the room editor offers, and the one room `space` uses (None:
/// this computer's keys, or one that ended: [`room_keys_ended`]).
pub(crate) fn room_keys(
    household: &Household,
    own: &DeviceId,
    computers: &[agent_work::Computer],
    space: &str,
) -> (Option<String>, Vec<RoomKeySet>) {
    let names = names_of(household, own, computers);
    let offered = key_sets::sets(household)
        .into_iter()
        .map(|set| RoomKeySet {
            standing: standing_of(key_sets::standing(household, own, &set), &names),
            name: set_name(&set, own),
            id: set.id,
        })
        .collect();
    let chosen = key_sets::room_set(household, space, own).map(|set| set.id);
    (chosen, offered)
}

/// Names the set room `space` uses; None: each computer's own keys. Refused with the bound when this
/// computer already names a set for as many rooms as it may; refused with
/// None for any other reason.
pub(crate) fn set_room_keys(
    sidecar: &Sidecar,
    me: &Me,
    space: &str,
    set: Option<&str>,
) -> Result<(), Option<usize>> {
    key_sets::set_room(sidecar, me, space, set, &hushall_clock()).map_err(|error| match error {
        KeySetError::RoomsFull(bound) => Some(bound),
        _ => None,
    })
}

#[cfg(test)]
mod tests;

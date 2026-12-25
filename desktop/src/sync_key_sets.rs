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
    self, ForServer, HeldKeys, KeyServer, KeySet, KeySetError, SetProvider, Standing,
};
use ro_sync::household::{agent_work, Me};
use ro_sync::sidecar::Sidecar;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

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
    fn holds(&self, set: &str, provider: &str) -> bool {
        provider_of(provider).is_some_and(|provider| self.0.present(set, provider))
    }

    /// The vault knows of no server: [`ForServer`] does.
    fn agreed(&self, _: &str, _: &str) -> bool {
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
    On { names: Vec<String> },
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
    /// This computer holds this provider's key for the set, for the server
    /// the set names now.
    pub(crate) key_here: bool,
    /// A key is here, but the set names another server than the one it was
    /// typed for: it is not used until it is typed again.
    pub(crate) server_changed: bool,
    /// The set names a server of someone's own that this computer's person
    /// did not type or allow here, and no key for it is here: nothing goes
    /// there until its person allows it, or types a key for it.
    pub(crate) needs_yes: bool,
    /// The server the set names now, when either is so: its scheme, name and
    /// port; None for the provider's own service.
    pub(crate) server_now: Option<String>,
}

/// One set, as Settings lists it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct KeySetView {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) providers: Vec<KeySetProviderView>,
    pub(crate) standing: KeySetStanding,
    /// The computer whose own address the set uses, by name; only it can
    /// use the set. None for a set any computer can use.
    pub(crate) only_on: Option<String>,
    /// That computer is this one.
    pub(crate) only_here: bool,
    /// The rooms that use the set, by room id.
    pub(crate) rooms: Vec<String>,
    /// This computer may remove the set: it made it, or it is the first
    /// computer.
    pub(crate) removable: bool,
}

/// A removed set whose keys are still stored here.
/// Nothing uses them; they stay until this computer's person deletes them.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct RemovedKeySet {
    pub(crate) id: String,
    /// Its last name, when it had one.
    pub(crate) name: Option<String>,
    /// The computer that removed it, by name.
    pub(crate) by: Option<String>,
    /// The set ended because the computer that made it left or was removed.
    pub(crate) with_maker: bool,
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
    /// Only the computer that made the set, or the first computer, removes
    /// it.
    NotYours,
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
    /// Key sets show where there is more than one computer.
    pub(crate) shows: bool,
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
        KeySetError::Full | KeySetError::Edit(agent_work::EditError::Full) => KeySetFault::Full,
        KeySetError::Edit(_) | KeySetError::NoSuchSet | KeySetError::RoomsFull(_) => {
            KeySetFault::Failed
        }
    }
}

/// The name each of the household's computers shows.
fn names(household: &Household, own: &DeviceId, me: &Me) -> HashMap<DeviceId, String> {
    names_of(&agent_work::computers(household, own, me))
}

fn names_of(computers: &[agent_work::Computer]) -> HashMap<DeviceId, String> {
    computers
        .iter()
        .map(|computer| {
            let name = computer.name.clone().unwrap_or_default();
            (computer.id.clone(), name)
        })
        .collect()
}

fn standing_of(standing: Standing, names: &HashMap<DeviceId, String>) -> KeySetStanding {
    match standing {
        Standing::Here => KeySetStanding::Here,
        Standing::Nobody => KeySetStanding::Nobody,
        Standing::On(on) => KeySetStanding::On {
            names: on.iter().filter_map(|id| names.get(id).cloned()).collect(),
        },
    }
}

/// Set `set` as Settings lists it, from computer `own`.
fn view_of(
    sidecar: &Sidecar,
    household: &Household,
    own: &DeviceId,
    names: &HashMap<DeviceId, String>,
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
            let server = key_sets::key_server(sidecar, household, &set.id, &each.provider);
            // A set on another computer's own address is never used here.
            let usable = set.local_to.as_ref().is_none_or(|local| local == own);
            let keyless = usable && provider == WorkModelProvider::Compatible;
            let (key_here, server_changed, needs_yes, server_now) = match server {
                KeyServer::Same => (present, false, false, None),
                KeyServer::Changed { server } if present => (false, true, false, server),
                KeyServer::Changed { server } if keyless => {
                    (false, false, server.is_some(), server)
                }
                KeyServer::Changed { .. } | KeyServer::Unknown => (false, false, false, None),
            };
            Some(KeySetProviderView {
                provider,
                endpoint: each.endpoint.clone(),
                models: each.models.clone(),
                key_here,
                server_changed,
                needs_yes,
                server_now,
            })
        })
        .collect();
    KeySetView {
        rooms: key_sets::rooms_using(household, &set.id, own),
        only_on: set
            .local_to
            .as_ref()
            .map(|id| names.get(id).cloned().unwrap_or_default()),
        only_here: set.local_to.as_ref() == Some(own),
        removable: key_sets::may_remove(household, &set.id, own),
        id: set.id,
        name: set.name,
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
    if computers.len() < 2 {
        return KeySetsStatus::default();
    }
    let names = names(&household, &own, me);
    KeySetsStatus {
        shows: true,
        can_keep: vault.can_keep(),
        sets: key_sets::sets(&household)
            .into_iter()
            .map(|set| view_of(sidecar, &household, &own, &names, vault, set))
            .collect(),
        removed_here: removed_here(sidecar, &household, &names, vault),
        fault: None,
    }
}

/// The removed sets whose keys are still stored here: those another
/// computer removed, those whose maker is gone, and one removed here whose
/// keys the vault did not drop.
fn removed_here(
    sidecar: &Sidecar,
    household: &Household,
    names: &HashMap<DeviceId, String>,
    vault: &dyn SetVault,
) -> Vec<RemovedKeySet> {
    let here = sidecar.bound_sets().unwrap_or_default();
    key_sets::removed(household, &here)
        .into_iter()
        .filter(|set| holds_any(vault, &set.id))
        .map(|set| RemovedKeySet {
            by: names.get(&set.by).cloned().filter(|name| !name.is_empty()),
            id: set.id,
            name: set.name,
            with_maker: set.with_maker,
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
    if let Ok(household) = Household::load(sidecar) {
        let keys = ForServer {
            keys: &Here(vault),
            sidecar,
            household: &household,
        };
        let _ = key_sets::publish_held(sidecar, me, &keys, clock);
    }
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
    if !key_sets::is_removed(&household, id) {
        return Err(KeySetFault::Failed);
    }
    drop_keys(vault, id).then_some(()).ok_or(KeySetFault::Vault)
}

fn set_providers(
    sidecar: &Sidecar,
    me: &Me,
    vault: &dyn SetVault,
    id: &str,
    providers: Vec<KeySetProviderInput>,
) -> Result<(), KeySetFault> {
    let mut kept = Vec::new();
    for each in providers {
        let word = provider_word(each.provider).ok_or(KeySetFault::BadProviders)?;
        kept.push(SetProvider {
            provider: word,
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
        });
    }
    let named: BTreeSet<String> = kept.iter().map(|each| each.provider.clone()).collect();
    let before = own_server(sidecar, id);
    key_sets::set_providers(sidecar, me, id, kept, &hushall_clock()).map_err(edit_err)?;
    // Its person typed a new address here: that is the yes for a server that
    // takes no key. A key stored for the server before never goes with it.
    let after = own_server(sidecar, id);
    if after != before && !vault.present(id, WorkModelProvider::Compatible) {
        if let Some(server) = after {
            sidecar
                .bind_set_key(id, key_sets::COMPATIBLE, &server)
                .map_err(|_| KeySetFault::Failed)?;
        }
    }
    // A provider the set no longer names keeps no key here.
    for provider in PROVIDERS {
        let gone = provider_word(provider).is_some_and(|word| !named.contains(&word));
        if gone && vault.present(id, provider) && vault.clear(id, provider).is_err() {
            return Err(KeySetFault::Vault);
        }
    }
    Ok(())
}

/// The server of someone's own that set `id` names now.
fn own_server(sidecar: &Sidecar, id: &str) -> Option<String> {
    let household = Household::load(sidecar).ok()?;
    key_sets::server_of(&key_sets::set(&household, id)?, key_sets::COMPATIBLE)
}

/// This computer's person allows `server`, which takes no key, for set
/// `id`: only when it is the one the set names now, as its person read it.
fn use_server(sidecar: &Sidecar, id: &str, server: &str) -> Result<(), KeySetFault> {
    if own_server(sidecar, id).as_deref() != Some(server) || server.is_empty() {
        return Err(KeySetFault::Failed);
    }
    sidecar
        .bind_set_key(id, key_sets::COMPATIBLE, server)
        .map_err(|_| KeySetFault::Failed)
}

fn enter_key(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
    provider: WorkModelProvider,
    secret: String,
) -> Result<(), KeySetFault> {
    let household = Household::load(sidecar).map_err(|_| KeySetFault::Failed)?;
    let own = sidecar
        .member_id()
        .ok()
        .and_then(|own| DeviceId::new(own).ok())
        .ok_or(KeySetFault::Failed)?;
    let set = key_sets::set(&household, id).ok_or(KeySetFault::Failed)?;
    if set.local_to.as_ref().is_some_and(|local| *local != own) {
        return Err(KeySetFault::NotHere);
    }
    let word = provider_word(provider).ok_or(KeySetFault::Failed)?;
    if !set.providers.iter().any(|each| each.provider == word) || !vault.can_keep() {
        return Err(KeySetFault::Failed);
    }
    vault
        .store(&set.id, provider, secret)
        .map_err(|_| KeySetFault::Vault)?;
    // The key is for the server the set names now, and only for it.
    let server = key_sets::server_of(&set, &word).unwrap_or_default();
    sidecar
        .bind_set_key(&set.id, &word, &server)
        .map_err(|_| KeySetFault::Failed)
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

/// Deletes from this computer the keys of a set another computer removed.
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

/// Keeps a set's providers, their server addresses and models.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_providers(
    caller: WebviewWindow,
    set: String,
    providers: Vec<KeySetProviderInput>,
) -> KeySetsStatus {
    run(caller, "key_set_providers", move |vault| {
        change(vault, |sidecar, me| {
            set_providers(sidecar, me, vault, &set, providers)
        })
    })
    .await
}

/// Keeps a key for one provider of a set, on this computer only.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_enter_key(
    caller: WebviewWindow,
    set: String,
    provider: WorkModelProvider,
    secret: String,
) -> KeySetsStatus {
    run(caller, "key_set_enter_key", move |vault| {
        change(vault, |sidecar, _| {
            enter_key(sidecar, vault, &set, provider, secret)
        })
    })
    .await
}

/// Allows this computer to use the server a set names, without a key:
/// `server` is the one its person read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn key_set_use_server(
    caller: WebviewWindow,
    set: String,
    server: String,
) -> KeySetsStatus {
    run(caller, "key_set_use_server", move |vault| {
        change(vault, |sidecar, _| use_server(sidecar, &set, &server))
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
    pub(crate) name: String,
    pub(crate) standing: KeySetStanding,
}

/// The sets the room editor offers, and the one room `space` uses (None:
/// this computer's keys).
pub(crate) fn room_keys(
    household: &Household,
    own: &DeviceId,
    computers: &[agent_work::Computer],
    space: &str,
) -> (Option<String>, Vec<RoomKeySet>) {
    let names = names_of(computers);
    let offered = key_sets::sets(household)
        .into_iter()
        .map(|set| RoomKeySet {
            standing: standing_of(key_sets::standing(household, own, &set), &names),
            id: set.id,
            name: set.name,
        })
        .collect();
    let chosen = key_sets::room_set(household, space, own).map(|set| set.id);
    (chosen, offered)
}

/// Names the set room `space` uses; None: each computer's own keys.
/// Names the set room `space` uses. Refused with the bound when this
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

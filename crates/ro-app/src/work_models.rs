//! Models for the lead agent: the built-in catalog, the person's keys,
//! per-profile choices per role, and
//! [`resolve`], which hands the runtime a ready client.
//!
//! Choices are trusted host state stored through an installed settings port;
//! keys live only in the Keychain. Nothing here logs page, model or person text.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use ro_agentic::lead::{
    self, keys, models, LeadClient, LeadCredential, LeadKeyCheck, LeadSecret, LeadSecretFuture,
    LeadStaticCredential, LeadTarget,
};
use ro_core::ids::ProfileId;
use ro_core::work::model::*;

use WorkModelProvider as P;

/// The order a role falls back to a provider when nothing is chosen.
const FALLBACK_ORDER: [WorkModelProvider; 10] = [
    P::Anthropic,
    P::OpenAi,
    P::Google,
    P::XAi,
    P::Mistral,
    P::DeepSeek,
    P::Groq,
    P::Cerebras,
    P::OpenRouter,
    P::Compatible,
];
/// Providers that take a key in Settings, in display order.
pub const KEYED_PROVIDERS: [WorkModelProvider; 10] = [
    P::Anthropic,
    P::OpenAi,
    P::Google,
    P::XAi,
    P::Mistral,
    P::DeepSeek,
    P::Groq,
    P::Cerebras,
    P::OpenRouter,
    P::Compatible,
];
const ROLES: [WorkModelRole; 3] = [
    WorkModelRole::Lead,
    WorkModelRole::Page,
    WorkModelRole::Light,
];
const COMPATIBLE_BASE_KEY: &str = "work.models.compatible.base";
const LEGACY_PRICE_ORIGIN_KEY: &str = "work.models.compatible.legacy_price_origin";

/// App settings, installed by the composition root.
pub trait WorkModelSettings: Send + Sync {
    /// The stored value, if any.
    fn get(&self, key: &str) -> Option<String>;
    /// Stores a value; an empty value clears it.
    fn set(&self, key: String, value: String) -> bool;
}

static SETTINGS: RwLock<Option<Arc<dyn WorkModelSettings>>> = RwLock::new(None);
type Observer = Box<dyn Fn() + Send + Sync>;
static OBSERVER: OnceLock<Observer> = OnceLock::new();

/// Installs the settings store. Choices made before it exist only in memory.
pub fn install_settings(settings: Arc<dyn WorkModelSettings>) {
    if let Ok(mut slot) = SETTINGS.write() {
        *slot = Some(settings);
    }
}

/// Called after any change a picker or Settings shows (keys, choices, catalog).
pub fn set_observer(observer: Observer) {
    let _ = OBSERVER.set(observer);
}

fn notify() {
    if let Some(observer) = OBSERVER.get() {
        observer();
    }
}

pub(crate) fn setting(key: &str) -> Option<String> {
    let settings = SETTINGS.read().ok()?.clone()?;
    settings.get(key).filter(|value| !value.is_empty())
}

pub(crate) fn store_setting(key: String, value: String) -> bool {
    let settings = SETTINGS.read().ok().and_then(|slot| slot.clone());
    settings.is_some_and(|settings| settings.set(key, value))
}

/// What the person sees about a provider's key. Never the key itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkKeyStatus {
    /// No key stored.
    Missing,
    /// A key is stored and has not been checked yet.
    Set,
    /// The provider accepted the key.
    Valid,
    /// The provider refused the key.
    Invalid,
}

impl WorkKeyStatus {
    fn verdict(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Invalid => "invalid",
            Self::Missing | Self::Set => "",
        }
    }
}

/// Credential acceptance and service availability are independent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkKeyFault {
    WrongKey,
    Billing,
    RateLimited,
    ProviderDown,
    Offline,
    Keychain,
    /// The Keychain is showing the person a prompt for an earlier call.
    KeychainWaiting,
    Request,
    /// Nothing was sent: ro's own requests are paused while a SOCKS proxy
    /// is set in Settings.
    ProxyPaused,
}

fn failure(error: WorkModelError) -> Option<WorkKeyFault> {
    Some(match error {
        WorkModelError::Unauthorized => WorkKeyFault::WrongKey,
        WorkModelError::OverBudget => WorkKeyFault::Billing,
        WorkModelError::RateLimited { .. } => WorkKeyFault::RateLimited,
        WorkModelError::Overloaded => WorkKeyFault::ProviderDown,
        WorkModelError::Network | WorkModelError::Unsent => WorkKeyFault::Offline,
        WorkModelError::ProxyPaused => WorkKeyFault::ProxyPaused,
        WorkModelError::BadRequest | WorkModelError::Protocol => WorkKeyFault::Request,
        _ => return None,
    })
}

fn record_observation(
    provider: P,
    generation: u64,
    status: Option<WorkKeyStatus>,
    fault: Option<WorkKeyFault>,
) {
    let changed = {
        let mut state = state();
        if state.generations.get(&provider).copied().unwrap_or(0) != generation {
            return;
        }
        let mut changed = match fault {
            Some(fault) => state.faults.insert(provider, fault) != Some(fault),
            None => state.faults.remove(&provider).is_some(),
        };
        if let Some(status) = status {
            changed |= state.verdicts.insert(provider, status) != Some(status);
            store_setting(key_setting(provider), status.verdict().to_owned());
        }
        changed
    };
    if changed {
        notify();
    }
}

fn record_failure(provider: P, generation: u64, fault: Option<WorkKeyFault>) {
    record_observation(
        provider,
        generation,
        (fault == Some(WorkKeyFault::WrongKey)).then_some(WorkKeyStatus::Invalid),
        fault,
    );
}

pub fn provider_failure(provider: P) -> Option<WorkKeyFault> {
    state().faults.get(&provider).copied()
}

fn generation(provider: P) -> u64 {
    state().generations.get(&provider).copied().unwrap_or(0)
}

fn vault() -> Arc<dyn keys::KeyVault> {
    #[cfg(not(test))]
    {
        Arc::new(keys::SystemVault)
    }
    #[cfg(test)]
    {
        static MEMORY: OnceLock<Arc<tests::MemoryVault>> = OnceLock::new();
        MEMORY.get_or_init(Default::default).clone()
    }
}

fn mutations() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(Default::default)
}

#[derive(Default)]
struct State {
    faults: HashMap<P, WorkKeyFault>,
    generations: HashMap<P, u64>,
    presence: HashMap<WorkModelProvider, bool>,
    verdicts: HashMap<WorkModelProvider, WorkKeyStatus>,
    listed: HashMap<WorkModelProvider, Vec<WorkModelEntry>>,
    /// Choices kept in memory when no settings store is installed.
    choices: HashMap<String, StoredChoice>,
    efforts: HashMap<String, String>,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn key_setting(provider: WorkModelProvider) -> String {
    format!("work.models.key.{}", models::provider_slug(provider))
}

fn choice_key(profile: ProfileId, role: WorkModelRole) -> String {
    let role = match role {
        WorkModelRole::Lead => "lead",
        WorkModelRole::Page => "page",
        WorkModelRole::Light => "light",
        WorkModelRole::Decision => "decision",
    };
    format!("work.models.{profile}.{role}")
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

/// Reads which keys exist, from Keychain attributes only, once per process.
pub(crate) async fn ensure_presence() {
    let missing: Vec<_> = {
        let state = state();
        KEYED_PROVIDERS
            .into_iter()
            .filter(|provider| !state.presence.contains_key(provider))
            .collect()
    };
    if missing.is_empty() {
        return;
    }
    let found = blocking(move || {
        missing
            .into_iter()
            .map(|provider| (provider, vault().present(provider).unwrap_or(false)))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut state = state();
    for (provider, present) in found {
        state.presence.entry(provider).or_insert(present);
        let verdict = match setting(&key_setting(provider)).as_deref() {
            Some("valid") => WorkKeyStatus::Valid,
            Some("invalid") => WorkKeyStatus::Invalid,
            _ => WorkKeyStatus::Set,
        };
        state.verdicts.entry(provider).or_insert(verdict);
    }
}

fn key_status(state: &State, provider: WorkModelProvider) -> WorkKeyStatus {
    if !state.presence.get(&provider).copied().unwrap_or(false) {
        return WorkKeyStatus::Missing;
    }
    state
        .verdicts
        .get(&provider)
        .copied()
        .unwrap_or(WorkKeyStatus::Set)
}

fn compatible_base() -> Option<String> {
    setting(COMPATIBLE_BASE_KEY)
}

/// Whether calls to `provider` can be made now.
fn usable(state: &State, provider: WorkModelProvider) -> bool {
    match provider {
        P::Compatible => {
            compatible_base().is_some() && key_status(state, provider) != WorkKeyStatus::Invalid
        }
        provider => {
            state.presence.get(&provider).copied().unwrap_or(false)
                && key_status(state, provider) != WorkKeyStatus::Invalid
        }
    }
}

/// Curated BYOK entries and custom endpoint models.
fn entries(state: &State) -> Vec<WorkModelEntry> {
    let mut all = Vec::new();
    all.extend(models::builtin().into_iter().filter(|entry| {
        state
            .listed
            .get(&entry.model.provider)
            .is_none_or(|listed| listed.iter().any(|item| item.id == entry.id))
    }));
    let local = compatible_base().is_some_and(|base| is_local(&base));
    for provider in [P::Compatible] {
        for entry in state.listed.get(&provider).into_iter().flatten() {
            if !all.iter().any(|known| known.id == entry.id) {
                all.push(priced_locally(entry.clone(), local));
            }
        }
    }
    all
}

// Persist pricing provenance privately alongside the existing choice fields.
// Absent metadata denotes legacy choices whose zero price may have been local-derived.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct StoredChoice {
    #[serde(flatten)]
    entry: WorkModelEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_price: Option<bool>,
    /// The endpoint whose listing supplied this price; absent for legacy choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pricing_endpoint: Option<String>,
}

fn stored_choice(state: &State, profile: ProfileId, role: WorkModelRole) -> Option<WorkModelEntry> {
    let key = choice_key(profile, role);
    let mut stored: StoredChoice = match setting(&key) {
        Some(text) => serde_json::from_str(&text).ok()?,
        None => state.choices.get(&key).cloned()?,
    };
    let endpoint = compatible_base().map(|base| base.trim().trim_end_matches('/').to_owned());
    let local = endpoint.as_ref().is_some_and(|base| is_local(base));
    if stored.entry.model.provider == P::Compatible && stored.pricing_endpoint.is_none() {
        // Old local_price described the endpoint class, not whether a price
        // was synthesized. The immutable anchor binds even unopened profiles;
        // resolving a saved choice never needs to write its setting.
        let origin = setting(LEGACY_PRICE_ORIGIN_KEY)
            .map(|text| serde_json::from_str::<Option<String>>(&text).unwrap_or_default())
            .unwrap_or_else(|| endpoint.clone());
        if let (Some(was_local), Some(origin)) = (stored.local_price, origin.as_ref()) {
            if was_local != is_local(origin) {
                stored.entry.price = None;
            }
        }
        stored.pricing_endpoint = Some(origin.unwrap_or_default());
    }
    // A current listing is authoritative, including an explicit remote zero price.
    let entry = entries(state)
        .into_iter()
        .chain(state.listed.values().flatten().cloned())
        .find(|entry| entry.id == stored.entry.id)
        .unwrap_or_else(|| {
            // Keep an unavailable choice, but do not carry local-derived or
            // unclassified legacy zero pricing to a remote endpoint.
            let mut entry = stored.entry;
            if entry.model.provider == P::Compatible {
                let changed_endpoint = stored.pricing_endpoint.as_ref().is_some_and(|origin| {
                    origin.as_str() != endpoint.as_deref().unwrap_or_default()
                });
                let unproven_zero =
                    !local && entry.is_free_compatible() && stored.local_price != Some(false);
                if changed_endpoint || unproven_zero {
                    entry.price = None;
                }
            }
            entry
        });
    Some(priced_locally(entry, local))
}

fn is_local(base: &str) -> bool {
    ro_core::work::model::local_model_endpoint(base)
}

/// Unpriced local models are free; explicit rates remain authoritative.
fn priced_locally(mut entry: WorkModelEntry, local: bool) -> WorkModelEntry {
    if local && entry.model.provider == P::Compatible && entry.price.is_none() {
        entry.price = Some(WorkModelPrice {
            input: 0,
            cached_input: 0,
            output: 0,
        });
    }
    entry
}

fn family_entry(
    state: &State,
    provider: WorkModelProvider,
    role: WorkModelRole,
) -> Option<WorkModelEntry> {
    let offered = |entry: &&WorkModelEntry| {
        entry.model.provider == provider
            && state
                .listed
                .get(&provider)
                .is_none_or(|listed| listed.iter().any(|item| item.id == entry.id))
    };
    let catalog = models::builtin();
    let preferred = models::family_default(provider, role);
    catalog
        .iter()
        .filter(offered)
        .find(|entry| Some(entry.model.model.as_str()) == preferred)
        .or_else(|| {
            catalog
                .iter()
                .filter(offered)
                .find(|entry| entry.roles.contains(&role))
        })
        .or_else(|| {
            catalog
                .iter()
                .filter(offered)
                .find(|entry| entry.roles.contains(&WorkModelRole::Lead))
        })
        .cloned()
        .or_else(|| {
            state
                .listed
                .get(&provider)?
                .iter()
                .find(|entry| {
                    entry.roles.contains(&role) || entry.roles.contains(&WorkModelRole::Lead)
                })
                .cloned()
                .map(|entry| {
                    priced_locally(
                        entry,
                        provider == P::Compatible
                            && compatible_base().is_some_and(|base| is_local(&base)),
                    )
                })
        })
}

/// The model a role runs with: the person's choice when its provider is
/// usable, else the lead's provider family, else the first keyed provider.
fn effective(state: &State, profile: ProfileId, role: WorkModelRole) -> Option<WorkModelEntry> {
    if let Some(choice) = stored_choice(state, profile, role) {
        let exists = state
            .listed
            .get(&choice.model.provider)
            .is_none_or(|entries| entries.iter().any(|entry| entry.id == choice.id));
        return (usable(state, choice.model.provider) && exists).then_some(choice);
    }
    if role != WorkModelRole::Lead {
        if let Some(lead) = effective(state, profile, WorkModelRole::Lead) {
            return family_entry(state, lead.model.provider, role).or(Some(lead));
        }
    }
    FALLBACK_ORDER
        .into_iter()
        .filter(|provider| usable(state, *provider))
        .find_map(|provider| family_entry(state, provider, role))
}

fn effort_key(profile: ProfileId) -> String {
    format!("work.models.{profile}.lead.effort")
}

fn effort_name(effort: WorkModelReasoning) -> &'static str {
    match effort {
        WorkModelReasoning::Low => "low",
        WorkModelReasoning::Medium => "medium",
        WorkModelReasoning::High => "high",
        WorkModelReasoning::XHigh => "xhigh",
        WorkModelReasoning::Max => "max",
    }
}

fn stored_effort(state: &State, profile: ProfileId) -> Option<WorkModelReasoning> {
    let key = effort_key(profile);
    let name = setting(&key).or_else(|| state.efforts.get(&key).cloned())?;
    [
        WorkModelReasoning::Low,
        WorkModelReasoning::Medium,
        WorkModelReasoning::High,
        WorkModelReasoning::XHigh,
        WorkModelReasoning::Max,
    ]
    .into_iter()
    .find(|effort| effort_name(*effort) == name)
}

/// The efforts `entry` takes as a lead, weakest first; empty when it has no
/// reasoning its wire can set.
fn efforts(entry: &WorkModelEntry) -> Vec<WorkModelReasoning> {
    if entry.supports.reasoning {
        models::efforts(entry.model.provider, &entry.model.model)
    } else {
        Vec::new()
    }
}

/// The effort the lead runs `entry` at for `profile`: the person's choice,
/// nearest to what the model takes, else the model's default.
fn effort_for(
    state: &State,
    profile: ProfileId,
    entry: &WorkModelEntry,
) -> Option<WorkModelReasoning> {
    let levels = efforts(entry);
    match stored_effort(state, profile) {
        Some(chosen) => models::nearest_effort(&levels, chosen),
        None => models::default_effort(entry.model.provider, &entry.model.model, &levels),
    }
}

/// The lead's effort for one run in `profile` on `entry`; read once when a
/// run starts, so a change applies to the next run.
pub fn lead_effort(profile: ProfileId, entry: &WorkModelEntry) -> Option<WorkModelReasoning> {
    effort_for(&state(), profile, entry)
}

/// Stores the lead's effort for `profile`; `None` returns it to each model's default.
pub fn set_effort(
    profile: ProfileId,
    effort: Option<WorkModelReasoning>,
) -> Result<(), WorkModelError> {
    let key = effort_key(profile);
    let value = effort.map(effort_name).unwrap_or_default().to_owned();
    if SETTINGS.read().ok().is_some_and(|slot| slot.is_some())
        && !store_setting(key.clone(), value.clone())
    {
        return Err(WorkModelError::Unauthorized);
    }
    {
        let mut state = state();
        if value.is_empty() {
            state.efforts.remove(&key);
        } else {
            state.efforts.insert(key, value);
        }
    }
    notify();
    Ok(())
}

/// Tracks the key's standing from real calls: a refusal marks it invalid,
/// success marks it valid, so Settings and the picker stay truthful.
struct Observed {
    inner: LeadClient,
    provider: WorkModelProvider,
    generation: u64,
}

impl WorkModelClient for Observed {
    fn call<'a>(
        &'a self,
        request: WorkModelRequest,
        events: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(async move {
            let result = self.inner.call(request, events).await;
            if KEYED_PROVIDERS.contains(&self.provider)
                && generation(self.provider) == self.generation
            {
                match &result {
                    Ok(_) => {
                        record_observation(
                            self.provider,
                            self.generation,
                            Some(WorkKeyStatus::Valid),
                            None,
                        );
                    }
                    Err(error) => {
                        if let Some(fault) = failure(*error) {
                            record_failure(self.provider, self.generation, Some(fault));
                        }
                    }
                }
            }
            result
        })
    }
}

struct VaultCredential {
    provider: P,
    generation: u64,
}
impl LeadCredential for VaultCredential {
    fn secret(&self) -> LeadSecretFuture<'_> {
        Box::pin(async move {
            let _guard = mutations().lock().await;
            let provider = self.provider;
            if generation(provider) != self.generation {
                return Err(WorkModelError::Unauthorized);
            }
            match blocking(move || vault().load(provider)).await {
                Some(Ok(secret)) => Ok(secret),
                Some(Err(keys::LeadKeyError::Missing)) => Err(WorkModelError::MissingKey),
                Some(Err(keys::LeadKeyError::AwaitingApproval)) => {
                    record_failure(
                        provider,
                        self.generation,
                        Some(WorkKeyFault::KeychainWaiting),
                    );
                    Err(WorkModelError::MissingKey)
                }
                _ => {
                    record_failure(provider, self.generation, Some(WorkKeyFault::Keychain));
                    // A vault refusal is not a provider authentication failure.
                    Err(WorkModelError::MissingKey)
                }
            }
        })
    }
    fn rejected(&self) {}
}

/// A local endpoint may need no key; it then gets a placeholder bearer.
struct CompatibleCredential {
    generation: u64,
}

impl CompatibleCredential {
    async fn load(
        &self,
        _guard: &tokio::sync::MutexGuard<'_, ()>,
    ) -> Result<Arc<LeadSecret>, WorkModelError> {
        if generation(P::Compatible) != self.generation {
            return Err(WorkModelError::Unauthorized);
        }
        let stored = blocking(|| vault().load(P::Compatible)).await;
        match stored {
            Some(Ok(secret)) => Ok(secret),
            Some(Err(keys::LeadKeyError::Missing)) => LeadSecret::new("ro".into()).map(Arc::new),
            Some(Err(keys::LeadKeyError::AwaitingApproval)) => {
                record_failure(
                    P::Compatible,
                    self.generation,
                    Some(WorkKeyFault::KeychainWaiting),
                );
                Err(WorkModelError::MissingKey)
            }
            _ => {
                record_failure(P::Compatible, self.generation, Some(WorkKeyFault::Keychain));
                Err(WorkModelError::MissingKey)
            }
        }
    }
}

impl LeadCredential for CompatibleCredential {
    fn secret(&self) -> LeadSecretFuture<'_> {
        Box::pin(async move {
            let _guard = mutations().lock().await;
            self.load(&_guard).await
        })
    }
    fn rejected(&self) {}
}

/// Whether the person's own key for `provider` can be used now.
pub(crate) async fn key_usable(provider: WorkModelProvider) -> bool {
    ensure_presence().await;
    let state = state();
    usable(&state, provider)
}

/// The key for `provider`, read from the vault for one call.
pub(crate) fn key_credential(provider: WorkModelProvider) -> Arc<dyn LeadCredential> {
    Arc::new(VaultCredential {
        provider,
        generation: generation(provider),
    })
}

/// A provider refused its key during a call outside the model clients.
pub(crate) fn key_refused(provider: WorkModelProvider) {
    record_failure(provider, generation(provider), Some(WorkKeyFault::WrongKey));
}

fn client(
    state: &State,
    entry: &WorkModelEntry,
) -> Result<Arc<dyn WorkModelClient>, WorkModelError> {
    let provider = entry.model.provider;
    let (target, credential): (LeadTarget, Arc<dyn LeadCredential>) = match provider {
        P::Compatible => (
            LeadTarget::compatible(&compatible_base().ok_or(WorkModelError::MissingKey)?)?,
            Arc::new(CompatibleCredential {
                generation: state.generations.get(&provider).copied().unwrap_or(0),
            }),
        ),
        provider => (
            LeadTarget::direct(provider)?,
            Arc::new(VaultCredential {
                provider,
                generation: state.generations.get(&provider).copied().unwrap_or(0),
            }),
        ),
    };
    if target.wire() != entry.model.wire {
        return Err(WorkModelError::BadRequest);
    }
    Ok(Arc::new(Observed {
        inner: LeadClient::new(target, credential, entry.price.clone()),
        provider,
        generation: state.generations.get(&provider).copied().unwrap_or(0),
    }))
}

/// The model and a ready client for `role` in `profile`.
pub async fn resolve(
    profile: ProfileId,
    role: WorkModelRole,
) -> Result<(WorkModelRef, Arc<dyn WorkModelClient>), WorkModelError> {
    let (entry, client) = resolve_entry(profile, role).await?;
    Ok((entry.model, client))
}

/// Like [`resolve`], with the catalog entry (limits, supports, price).
pub async fn resolve_entry(
    profile: ProfileId,
    role: WorkModelRole,
) -> Result<(WorkModelEntry, Arc<dyn WorkModelClient>), WorkModelError> {
    ensure_presence().await;
    let state = state();
    let entry = effective(&state, profile, role).ok_or(WorkModelError::MissingKey)?;
    let client = client(&state, &entry)?;
    Ok((entry, client))
}

/// One provider as Settings and the picker show it.
#[derive(Clone, Debug)]
pub struct WorkProviderView {
    pub provider: WorkModelProvider,
    pub key: WorkKeyStatus,
    pub fault: Option<WorkKeyFault>,
    /// The configured base URL, for the OpenAI-compatible endpoint only.
    pub base: Option<String>,
}

/// Everything the picker and Settings → AI render.
#[derive(Clone, Debug)]
pub struct WorkModelsView {
    pub entries: Vec<WorkModelEntry>,
    /// What the person chose per role (lead, page, light), if anything.
    pub chosen: [Option<String>; 3],
    /// What each role runs with now.
    pub effective: [Option<String>; 3],
    pub providers: Vec<WorkProviderView>,
    /// The efforts each entry takes as a lead, for entries that take any.
    pub efforts: Vec<(String, Vec<WorkModelReasoning>)>,
    /// The effort the lead runs at now; `None` when its model takes none.
    pub effort: Option<WorkModelReasoning>,
}

/// The current view for `profile`.
pub async fn view(profile: ProfileId) -> WorkModelsView {
    ensure_presence().await;
    let state = state();
    let chosen = ROLES.map(|role| stored_choice(&state, profile, role).map(|entry| entry.id));
    let effort = effective(&state, profile, WorkModelRole::Lead)
        .and_then(|lead| effort_for(&state, profile, &lead));
    let effective = ROLES.map(|role| effective(&state, profile, role).map(|entry| entry.id));
    let mut entries = entries(&state);
    for role in ROLES {
        if let Some(choice) = stored_choice(&state, profile, role) {
            if !entries.iter().any(|entry| entry.id == choice.id) {
                entries.push(choice);
            }
        }
    }
    let efforts = entries
        .iter()
        .map(|entry| (entry.id.clone(), efforts(entry)))
        .filter(|(_, levels)| !levels.is_empty())
        .collect();
    let providers = KEYED_PROVIDERS
        .into_iter()
        .map(|provider| WorkProviderView {
            provider,
            key: key_status(&state, provider),
            fault: state.faults.get(&provider).copied(),
            base: (provider == P::Compatible).then(compatible_base).flatten(),
        })
        .collect();
    WorkModelsView {
        entries,
        chosen,
        effective,
        providers,
        efforts,
        effort,
    }
}

/// Stores the person's choice for `role`; `None` returns it to the default.
pub fn choose(
    profile: ProfileId,
    role: WorkModelRole,
    id: Option<&str>,
) -> Result<(), WorkModelError> {
    if role == WorkModelRole::Decision {
        return Err(WorkModelError::BadRequest);
    }
    let key = choice_key(profile, role);
    let value = match id {
        None => String::new(),
        Some(id) => {
            let state = state();
            let entry = entries(&state)
                .into_iter()
                .chain(state.listed.values().flatten().cloned())
                .find(|entry| entry.id == id)
                .ok_or(WorkModelError::BadRequest)?;
            if !entry.roles.contains(&role) && !entry.roles.contains(&WorkModelRole::Lead) {
                return Err(WorkModelError::BadRequest);
            }
            let pricing_endpoint = (entry.model.provider == P::Compatible)
                .then(compatible_base)
                .flatten()
                .map(|base| base.trim().trim_end_matches('/').to_owned());
            let local_price = (entry.model.provider == P::Compatible).then(|| {
                pricing_endpoint.as_ref().is_some_and(|base| is_local(base))
                    && state
                        .listed
                        .get(&P::Compatible)
                        .into_iter()
                        .flatten()
                        .find(|listed| listed.id == entry.id)
                        .is_some_and(|listed| listed.price.is_none())
            });
            serde_json::to_string(&StoredChoice {
                entry,
                local_price,
                pricing_endpoint,
            })
            .map_err(|_| WorkModelError::BadRequest)?
        }
    };
    if SETTINGS.read().ok().is_some_and(|slot| slot.is_some())
        && !store_setting(key.clone(), value.clone())
    {
        return Err(WorkModelError::Unauthorized);
    }
    {
        let mut state = state();
        if value.is_empty() {
            state.choices.remove(&key);
        } else if let Ok(entry) = serde_json::from_str(&value) {
            state.choices.insert(key.clone(), entry);
        }
    }
    notify();
    Ok(())
}

fn check_target(provider: WorkModelProvider) -> Result<LeadTarget, WorkModelError> {
    match provider {
        P::Compatible => {
            LeadTarget::compatible(&compatible_base().ok_or(WorkModelError::BadRequest)?)
        }
        provider => LeadTarget::direct(provider),
    }
}

fn apply_check(provider: P, check: LeadKeyCheck) -> WorkKeyStatus {
    let (status, fault) = match check {
        LeadKeyCheck::Valid(entries) => {
            if provider != P::OpenRouter {
                state().listed.insert(provider, entries);
            }
            (WorkKeyStatus::Valid, None)
        }
        LeadKeyCheck::Invalid => (WorkKeyStatus::Invalid, Some(WorkKeyFault::WrongKey)),
        LeadKeyCheck::Billing => (key_status(&state(), provider), Some(WorkKeyFault::Billing)),
        LeadKeyCheck::RateLimited => (
            key_status(&state(), provider),
            Some(WorkKeyFault::RateLimited),
        ),
        LeadKeyCheck::ProviderDown => (
            key_status(&state(), provider),
            Some(WorkKeyFault::ProviderDown),
        ),
        LeadKeyCheck::Unreachable => (key_status(&state(), provider), Some(WorkKeyFault::Offline)),
        LeadKeyCheck::Failed => (key_status(&state(), provider), Some(WorkKeyFault::Request)),
    };
    record_observation(provider, generation(provider), Some(status), fault);
    status
}

/// Check without paid inference. Store even a refused key so its row stays truthful.
pub async fn set_key(provider: P, secret: String) -> Result<WorkKeyStatus, WorkModelError> {
    let _guard = mutations().lock().await;
    if !KEYED_PROVIDERS.contains(&provider) {
        return Err(WorkModelError::BadRequest);
    }
    let target = check_target(provider)?;
    let secret = LeadSecret::new(secret)?;
    let verdict = lead::check_key(&target, &secret).await;
    blocking(move || vault().store(provider, secret))
        .await
        .ok_or(WorkModelError::Unauthorized)?
        .map_err(|_| WorkModelError::Unauthorized)?;
    {
        let mut state = state();
        *state.generations.entry(provider).or_default() += 1;
        state.presence.insert(provider, true);
        state.verdicts.insert(provider, WorkKeyStatus::Set);
        state.listed.remove(&provider);
    }
    let status = apply_check(provider, verdict);
    notify();
    Ok(status)
}

pub async fn test_key(provider: P) -> Result<WorkKeyStatus, WorkModelError> {
    let _guard = mutations().lock().await;
    let secret = match blocking(move || vault().load(provider)).await {
        Some(Ok(secret)) => secret,
        Some(Err(keys::LeadKeyError::Missing)) => return Ok(WorkKeyStatus::Missing),
        Some(Err(keys::LeadKeyError::AwaitingApproval)) => {
            record_failure(
                provider,
                generation(provider),
                Some(WorkKeyFault::KeychainWaiting),
            );
            return Err(WorkModelError::MissingKey);
        }
        _ => {
            record_failure(provider, generation(provider), Some(WorkKeyFault::Keychain));
            return Err(WorkModelError::Unauthorized);
        }
    };
    Ok(apply_check(
        provider,
        lead::check_key(&check_target(provider)?, &secret).await,
    ))
}

/// Persist defaults only into empty roles after the first accepted key in this profile.
pub fn fill_defaults(profile: ProfileId, provider: P) {
    if key_status(&state(), provider) != WorkKeyStatus::Valid {
        return;
    }
    for role in ROLES {
        let entry = {
            let state = state();
            if stored_choice(&state, profile, role).is_some() {
                continue;
            }
            family_entry(&state, provider, role)
        };
        if let Some(entry) = entry {
            let _ = choose(profile, role, Some(&entry.id));
        }
    }
}

/// Lead availability alone gates Work; page and light can fall back to the lead.
pub async fn ready(profile: ProfileId) -> bool {
    ensure_presence().await;
    effective(&state(), profile, WorkModelRole::Lead).is_some()
}

/// [`ready`] by what this program already knows, without a look at the
/// Keychain. None while it does not know yet which keys there are.
pub fn lead_ready(profile: ProfileId) -> Option<bool> {
    let state = state();
    KEYED_PROVIDERS
        .iter()
        .all(|provider| state.presence.contains_key(provider))
        .then(|| effective(&state, profile, WorkModelRole::Lead).is_some())
}

/// The provider search a run in `profile` would fall back to when its
/// browser search cannot use a results page, in the order a run picks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkSearchReadiness {
    /// A chosen model's own provider search, light first.
    Native(WorkModelEntry),
    /// The fixed public search with the person's OpenAI key.
    OpenAi,
    /// No chosen model can search and no OpenAI key is set.
    Unavailable,
}

/// Mirrors the run's own choice of fallback search.
pub async fn search_readiness(profile: ProfileId) -> WorkSearchReadiness {
    ensure_presence().await;
    let state = state();
    let Some(lead) = effective(&state, profile, WorkModelRole::Lead) else {
        return WorkSearchReadiness::Unavailable;
    };
    let page = effective(&state, profile, WorkModelRole::Page).unwrap_or_else(|| lead.clone());
    let light = effective(&state, profile, WorkModelRole::Light).unwrap_or_else(|| page.clone());
    if let Some(entry) = [light, lead, page]
        .into_iter()
        .find(|entry| entry.supports.native_search)
    {
        return WorkSearchReadiness::Native(entry);
    }
    if usable(&state, P::OpenAi) {
        return WorkSearchReadiness::OpenAi;
    }
    WorkSearchReadiness::Unavailable
}

/// Removes the key, preserving explicit role choices for the person to replace.
pub async fn clear_key(provider: WorkModelProvider) -> Result<(), WorkModelError> {
    let _guard = mutations().lock().await;
    if !KEYED_PROVIDERS.contains(&provider) {
        return Err(WorkModelError::BadRequest);
    }
    blocking(move || vault().clear(provider))
        .await
        .ok_or(WorkModelError::Unauthorized)?
        .map_err(|_| WorkModelError::Unauthorized)?;
    {
        let mut state = state();
        *state.generations.entry(provider).or_default() += 1;
        state.faults.remove(&provider);
        state.presence.insert(provider, false);
        state.verdicts.remove(&provider);
        state.listed.remove(&provider);
    }
    store_setting(key_setting(provider), String::new());
    notify();
    Ok(())
}

/// Sets or clears the OpenAI-compatible endpoint's base URL.
pub async fn set_compatible_base(base: Option<&str>) -> Result<(), WorkModelError> {
    let _guard = mutations().lock().await;
    let value = match base.map(str::trim).filter(|base| !base.is_empty()) {
        Some(base) => {
            LeadTarget::compatible(base)?;
            base.trim_end_matches('/').to_owned()
        }
        None => String::new(),
    };
    let changed = {
        let _state = state();
        let changed = compatible_base().as_deref().unwrap_or_default() != value;
        // A failed anchor must leave the old endpoint and credential usable.
        if changed && setting(LEGACY_PRICE_ORIGIN_KEY).is_none() {
            let origin = compatible_base().map(|base| base.trim().trim_end_matches('/').to_owned());
            let origin = serde_json::to_string(&origin).map_err(|_| WorkModelError::BadRequest)?;
            if !store_setting(LEGACY_PRICE_ORIGIN_KEY.to_owned(), origin) {
                return Err(WorkModelError::Unauthorized);
            }
        }
        changed
    };
    if changed {
        blocking(|| vault().clear(P::Compatible))
            .await
            .ok_or(WorkModelError::Unauthorized)?
            .map_err(|_| WorkModelError::Unauthorized)?;
    }
    let mut state = state();
    // Preserve a committed anchor even if the base write fails.
    if !store_setting(COMPATIBLE_BASE_KEY.to_owned(), value) {
        return Err(WorkModelError::Unauthorized);
    }
    if changed {
        *state.generations.entry(P::Compatible).or_default() += 1;
        state.presence.insert(P::Compatible, false);
        state.verdicts.remove(&P::Compatible);
        state.faults.remove(&P::Compatible);
        state.listed.remove(&P::Compatible);
    }
    drop(state);
    notify();
    Ok(())
}

/// The provider's own model list for "More models", kept for this session.
pub async fn more_models(
    provider: WorkModelProvider,
) -> Result<Vec<WorkModelEntry>, WorkModelError> {
    let _guard = mutations().lock().await;
    let current_generation = generation(provider);
    if let Some(listed) = state().listed.get(&provider) {
        return Ok(listed.clone());
    }
    let target = check_target(provider)?;
    let secret: Arc<LeadSecret> = if provider == P::Compatible {
        CompatibleCredential {
            generation: current_generation,
        }
        .load(&_guard)
        .await?
    } else {
        match blocking(move || vault().load(provider)).await {
            Some(Ok(secret)) => secret,
            Some(Err(keys::LeadKeyError::Missing | keys::LeadKeyError::AwaitingApproval)) => {
                return Err(WorkModelError::MissingKey)
            }
            _ => return Err(WorkModelError::Unauthorized),
        }
    };
    let listed = lead::list_models(&target, &secret).await;
    if let Err(error) = &listed {
        if let Some(fault) = failure(*error) {
            record_failure(provider, current_generation, Some(fault));
        }
    }
    let listed = listed?;
    state().listed.insert(provider, listed.clone());
    notify();
    Ok(listed)
}

#[doc(hidden)]
pub fn static_credential(secret: LeadSecret) -> Arc<dyn LeadCredential> {
    Arc::new(LeadStaticCredential::new(secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_proxy_is_not_called_offline() {
        // The key row must say a SOCKS proxy paused the check, not "check
        // your connection".
        assert_ne!(
            failure(WorkModelError::ProxyPaused),
            failure(WorkModelError::Network)
        );
        assert_eq!(
            failure(WorkModelError::ProxyPaused),
            Some(WorkKeyFault::ProxyPaused)
        );
    }

    #[test]
    fn local_pricing_preserves_explicit_rates_and_defaults_only_unknown_prices() {
        for base in [
            "http://localhost:11434/v1",
            "https://localhost/v1",
            "https://127.0.0.2/v1",
            "https://192.168.1.5/v1",
            "https://10.2.3.4/v1",
            "https://172.16.1.2/v1",
            "https://[fd12::1]/v1",
            "https://lmstudio.local/v1",
        ] {
            assert!(is_local(base), "{base}");
        }
        for base in [
            "https://172.32.1.2/v1",
            "https://localhost.example/v1",
            "https://192.168.1.5.example/v1",
            "ftp://localhost/v1",
        ] {
            assert!(!is_local(base), "{base}");
        }
        assert!(is_local("http://127.0.0.1:1234/v1"));
        assert!(is_local("http://[::1]:11434"));
        assert!(!is_local("http://localhost.example.com/v1"));
        assert!(!is_local("https://llm.example.com/v1"));
        let entry = models::builtin()
            .into_iter()
            .next()
            .map(|entry| WorkModelEntry {
                model: WorkModelRef {
                    provider: P::Compatible,
                    ..entry.model.clone()
                },
                price: None,
                ..entry
            })
            .unwrap();
        let resolved = priced_locally(entry.clone(), true);
        assert!(
            priced_locally(resolved.clone(), false).is_free_compatible(),
            "an explicit zero price from a remote model list must survive"
        );
        let free = resolved.price.unwrap();
        assert_eq!((free.input, free.cached_input, free.output), (0, 0, 0));
        assert!(priced_locally(entry.clone(), false).price.is_none());
        let priced = WorkModelEntry {
            price: Some(WorkModelPrice {
                input: 10,
                cached_input: 5,
                output: 20,
            }),
            ..entry
        };
        for base in [
            "http://localhost:11434/v1",
            "https://192.168.1.5/v1",
            "http://100.64.1.2/v1",
            "http://host.docker.internal/v1",
            "https://lmstudio.local/v1",
            "https://models.example.com/v1",
        ] {
            let price = priced_locally(priced.clone(), is_local(base))
                .price
                .unwrap();
            assert_eq!(
                (price.input, price.cached_input, price.output),
                (10, 5, 20),
                "{base}"
            );
        }
        for price in [
            WorkModelPrice {
                input: 1,
                cached_input: 0,
                output: 0,
            },
            WorkModelPrice {
                input: 0,
                cached_input: 1,
                output: 0,
            },
            WorkModelPrice {
                input: 0,
                cached_input: 0,
                output: 1,
            },
        ] {
            let entry = WorkModelEntry {
                price: Some(price.clone()),
                ..priced.clone()
            };
            let resolved = priced_locally(entry, true);
            assert!(!resolved.is_free_compatible());
            assert_eq!(resolved.price, Some(price));
        }
    }

    #[derive(Default)]
    pub(super) struct MemoryVault(Mutex<HashMap<P, Arc<LeadSecret>>>);
    impl keys::KeyVault for MemoryVault {
        fn load(&self, provider: P) -> Result<Arc<LeadSecret>, keys::LeadKeyError> {
            self.0
                .lock()
                .unwrap()
                .get(&provider)
                .cloned()
                .ok_or(keys::LeadKeyError::Missing)
        }
        fn store(&self, provider: P, secret: LeadSecret) -> Result<(), keys::LeadKeyError> {
            self.0.lock().unwrap().insert(provider, Arc::new(secret));
            Ok(())
        }
        fn clear(&self, provider: P) -> Result<(), keys::LeadKeyError> {
            self.0.lock().unwrap().remove(&provider);
            Ok(())
        }
        fn present(&self, provider: P) -> Result<bool, keys::LeadKeyError> {
            Ok(self.0.lock().unwrap().contains_key(&provider))
        }
    }

    struct Memory(Mutex<HashMap<String, String>>);

    impl WorkModelSettings for Memory {
        fn get(&self, key: &str) -> Option<String> {
            self.0.lock().unwrap().get(key).cloned()
        }
        fn set(&self, key: String, value: String) -> bool {
            self.0.lock().unwrap().insert(key, value);
            true
        }
    }

    struct RejectWrite {
        inner: Arc<dyn WorkModelSettings>,
        key: String,
    }
    impl WorkModelSettings for RejectWrite {
        fn get(&self, key: &str) -> Option<String> {
            self.inner.get(key)
        }
        fn set(&self, key: String, value: String) -> bool {
            key != self.key && self.inner.set(key, value)
        }
    }

    fn with_keys(present: &[WorkModelProvider]) {
        let mut state = state();
        *state = State::default();
        for provider in KEYED_PROVIDERS {
            state.presence.insert(provider, present.contains(&provider));
        }
    }

    #[tokio::test]
    async fn defaults_choices_failures_and_stale_results_stay_truthful() {
        install_settings(Arc::new(Memory(Mutex::new(HashMap::new()))));
        set_compatible_base(Some("https://old-provider.example/v1"))
            .await
            .unwrap();
        let retained = CompatibleCredential {
            generation: generation(P::Compatible),
        };
        set_compatible_base(Some("https://new-provider.example/v1"))
            .await
            .unwrap();
        vault()
            .store(
                P::Compatible,
                LeadSecret::new("replacement-key".into()).unwrap(),
            )
            .unwrap();
        assert_eq!(
            retained.secret().await.err(),
            Some(WorkModelError::Unauthorized),
            "a retained endpoint must not receive its replacement's key"
        );
        let current = CompatibleCredential {
            generation: generation(P::Compatible),
        };
        assert!(current.secret().await.is_ok());
        clear_key(P::Compatible).await.unwrap();
        assert_eq!(
            current.secret().await.err(),
            Some(WorkModelError::Unauthorized)
        );
        let guard = mutations().lock().await;
        let queued = CompatibleCredential {
            generation: generation(P::Compatible),
        };
        let waiting = tokio::spawn(async move { queued.secret().await.err() });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        vault()
            .store(
                P::Compatible,
                LeadSecret::new("rotated-key".into()).unwrap(),
            )
            .unwrap();
        *state().generations.entry(P::Compatible).or_default() += 1;
        drop(guard);
        assert_eq!(waiting.await.unwrap(), Some(WorkModelError::Unauthorized));
        let retained = VaultCredential {
            provider: P::OpenAi,
            generation: generation(P::OpenAi),
        };
        clear_key(P::OpenAi).await.unwrap();
        assert_eq!(
            retained.secret().await.err(),
            Some(WorkModelError::Unauthorized)
        );
        set_compatible_base(None).await.unwrap();
        let profile = ProfileId::from(41_u128);
        with_keys(&[P::OpenAi]);
        apply_check(
            P::OpenAi,
            LeadKeyCheck::Valid(
                models::builtin()
                    .into_iter()
                    .filter(|e| e.model.provider == P::OpenAi)
                    .collect(),
            ),
        );
        fill_defaults(profile, P::OpenAi);
        let ids = |role| effective(&state(), profile, role).map(|entry| entry.id);
        assert_eq!(
            ids(WorkModelRole::Lead).as_deref(),
            Some("openai/gpt-6-luna")
        );
        assert_eq!(
            ids(WorkModelRole::Page).as_deref(),
            Some("openai/gpt-6-luna")
        );
        state().presence.insert(P::Anthropic, true);
        apply_check(
            P::Anthropic,
            LeadKeyCheck::Valid(
                models::builtin()
                    .into_iter()
                    .filter(|e| e.model.provider == P::Anthropic)
                    .collect(),
            ),
        );
        fill_defaults(profile, P::Anthropic);
        assert_eq!(
            ids(WorkModelRole::Lead).as_deref(),
            Some("openai/gpt-6-luna")
        );
        choose(
            profile,
            WorkModelRole::Lead,
            Some("anthropic/claude-sonnet-5-5"),
        )
        .unwrap();
        fill_defaults(profile, P::OpenAi);
        assert_eq!(
            ids(WorkModelRole::Lead).as_deref(),
            Some("anthropic/claude-sonnet-5-5")
        );
        assert!(ready(profile).await);
        assert_eq!(lead_ready(profile), Some(true));
        // While one provider's key was not looked for yet, nobody knows.
        let known = state().presence.remove(&P::OpenAi).unwrap();
        assert_eq!(lead_ready(profile), None);
        state().presence.insert(P::OpenAi, known);
        for (check, fault) in [
            (LeadKeyCheck::Billing, WorkKeyFault::Billing),
            (LeadKeyCheck::RateLimited, WorkKeyFault::RateLimited),
            (LeadKeyCheck::ProviderDown, WorkKeyFault::ProviderDown),
            (LeadKeyCheck::Unreachable, WorkKeyFault::Offline),
        ] {
            assert_eq!(apply_check(P::Anthropic, check), WorkKeyStatus::Valid);
            assert_eq!(provider_failure(P::Anthropic), Some(fault));
        }
        apply_check(P::Anthropic, LeadKeyCheck::Invalid);
        assert!(!ready(profile).await);
        assert_eq!(lead_ready(profile), Some(false));
        assert_eq!(
            stored_choice(&state(), profile, WorkModelRole::Lead)
                .unwrap()
                .id,
            "anthropic/claude-sonnet-5-5"
        );
        // An in-flight response using the previous credential cannot invalidate its replacement.
        state().generations.insert(P::Anthropic, 1);
        record_observation(P::Anthropic, 1, Some(WorkKeyStatus::Valid), None);
        record_failure(P::Anthropic, 0, Some(WorkKeyFault::WrongKey));
        assert!(ready(profile).await);
        assert_eq!(provider_failure(P::Anthropic), None);
        assert!(choose(profile, WorkModelRole::Decision, Some("openai/gpt-6-luna")).is_err());
        let other = ProfileId::from(42_u128);
        with_keys(&[P::DeepSeek]);
        assert_eq!(
            effective(&state(), other, WorkModelRole::Page)
                .unwrap()
                .model
                .model,
            "deepseek-flash"
        );
        assert!(ready(other).await);
        with_keys(&[P::OpenRouter]);
        assert!(ready(other).await);
        with_keys(&[]);
        assert!(!ready(other).await);
        // Automatic must use the same local pricing as an explicit choice.
        let local = models::builtin().into_iter().next().unwrap();
        let local = WorkModelEntry {
            id: "compatible/local-model".into(),
            model: WorkModelRef {
                provider: P::Compatible,
                ..local.model
            },
            roles: ROLES.to_vec(),
            price: None,
            ..local
        };
        state().listed.insert(P::Compatible, vec![local]);
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "http://localhost:1234/v1".into()
        ));
        for role in ROLES {
            assert!(stored_choice(&state(), other, role).is_none());
            let entry = effective(&state(), other, role).unwrap();
            let price = entry.price.expect("Automatic local models are priced");
            assert_eq!((price.input, price.cached_input, price.output), (0, 0, 0));
        }
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "https://models.example.com/v1".into()
        ));
        for role in ROLES {
            assert!(effective(&state(), other, role).unwrap().price.is_none());
        }
        // Fresh remote listings are authoritative, including explicit zero.
        state().listed.get_mut(&P::Compatible).unwrap()[0].price = Some(WorkModelPrice {
            input: 0,
            cached_input: 0,
            output: 0,
        });
        for role in ROLES {
            assert!(effective(&state(), other, role)
                .unwrap()
                .is_free_compatible());
        }
        let id = "compatible/local-model";
        choose(other, WorkModelRole::Lead, Some(id)).unwrap();
        // A restart drops session listings and memory choices, not persisted pricing provenance.
        with_keys(&[]);
        assert!(
            stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .is_free_compatible(),
            "explicit remote zero prices survive restart"
        );
        // Choices made under a local endpoint must not retain derived zero when it becomes remote.
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "http://localhost:1234/v1".into()
        ));
        let mut local = stored_choice(&state(), other, WorkModelRole::Lead).unwrap();
        local.price = None;
        state().listed.insert(P::Compatible, vec![local]);
        choose(other, WorkModelRole::Page, Some(id)).unwrap();
        with_keys(&[]);
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "https://models.example.com/v1".into()
        ));
        assert!(stored_choice(&state(), other, WorkModelRole::Page)
            .unwrap()
            .price
            .is_none());
        // An old choice has no provenance: retain conservative pricing unless freshly listed.
        let mut legacy = stored_choice(&state(), other, WorkModelRole::Lead).unwrap();
        legacy.price = Some(WorkModelPrice {
            input: 0,
            cached_input: 0,
            output: 0,
        });
        assert!(store_setting(
            choice_key(other, WorkModelRole::Light),
            serde_json::to_string(&legacy).unwrap()
        ));
        assert!(stored_choice(&state(), other, WorkModelRole::Light)
            .unwrap()
            .price
            .is_none());
        state().listed.insert(P::Compatible, vec![legacy]);
        for role in ROLES {
            assert!(
                stored_choice(&state(), other, role)
                    .unwrap()
                    .is_free_compatible(),
                "fresh explicit prices supersede stale or unclassified stored prices"
            );
            choose(other, role, None).unwrap();
        }
        let rate = WorkModelPrice {
            input: 10,
            cached_input: 5,
            output: 20,
        };
        let mut billed = state().listed.get(&P::Compatible).unwrap()[0].clone();
        billed.price = Some(rate.clone());
        state().listed.insert(P::Compatible, vec![billed]);
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "http://100.64.1.2/v1".into()
        ));
        choose(other, WorkModelRole::Lead, Some(id)).unwrap();
        with_keys(&[]);
        assert_eq!(
            stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .price,
            Some(rate.clone())
        );
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "https://models.example.com/v1".into()
        ));
        assert!(
            stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .price
                .is_none(),
            "a different endpoint must re-list its own explicit rates"
        );
        choose(other, WorkModelRole::Lead, None).unwrap();
        assert!(store_setting(COMPATIBLE_BASE_KEY.into(), String::new()));
        // Legacy explicit rates bind to the unchanged endpoint, including zero;
        // an unopened profile binds to the immutable pre-change origin instead.
        assert!(store_setting(LEGACY_PRICE_ORIGIN_KEY.into(), String::new()));
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "https://legacy-price.example/v1".into()
        ));
        for rate in [
            WorkModelPrice {
                input: 0,
                cached_input: 0,
                output: 0,
            },
            WorkModelPrice {
                input: 11,
                cached_input: 4,
                output: 21,
            },
        ] {
            let row = WorkModelEntry {
                id: "compatible/legacy-price".into(),
                model: WorkModelRef {
                    provider: P::Compatible,
                    ..models::builtin().into_iter().next().unwrap().model
                },
                roles: ROLES.to_vec(),
                price: Some(rate.clone()),
                ..models::builtin().into_iter().next().unwrap()
            };
            let legacy = serde_json::to_string(&StoredChoice {
                entry: row,
                local_price: Some(false),
                pricing_endpoint: None,
            })
            .unwrap();
            assert!(store_setting(
                choice_key(other, WorkModelRole::Lead),
                legacy.clone()
            ));
            assert!(store_setting(
                choice_key(other, WorkModelRole::Page),
                legacy
            ));
            let writable = SETTINGS.read().unwrap().clone().unwrap();
            install_settings(Arc::new(RejectWrite {
                inner: writable.clone(),
                key: choice_key(other, WorkModelRole::Lead),
            }));
            let retained = stored_choice(&state(), other, WorkModelRole::Lead)
                .expect("a choice must remain readable when its setting cannot be written");
            assert_eq!(retained.id, "compatible/legacy-price");
            assert_eq!(retained.price, Some(rate));
            set_compatible_base(Some("https://legacy-price-new.example/v1"))
                .await
                .unwrap();
            assert!(stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .price
                .is_none());
            assert!(stored_choice(&state(), other, WorkModelRole::Page)
                .unwrap()
                .price
                .is_none());
            assert_eq!(
                stored_choice(&state(), other, WorkModelRole::Lead)
                    .unwrap()
                    .id,
                "compatible/legacy-price"
            );
            install_settings(writable);
            choose(other, WorkModelRole::Lead, None).unwrap();
            choose(other, WorkModelRole::Page, None).unwrap();
            assert!(store_setting(LEGACY_PRICE_ORIGIN_KEY.into(), String::new()));
            assert!(store_setting(
                COMPATIBLE_BASE_KEY.into(),
                "https://legacy-price.example/v1".into()
            ));
        }
        assert!(store_setting(LEGACY_PRICE_ORIGIN_KEY.into(), String::new()));
        assert!(store_setting(
            COMPATIBLE_BASE_KEY.into(),
            "https://anchor-old.example/v1".into()
        ));
        vault()
            .store(
                P::Compatible,
                LeadSecret::new("anchor-existing-key".into()).unwrap(),
            )
            .unwrap();
        let previous = SETTINGS.read().unwrap().clone().unwrap();
        install_settings(Arc::new(RejectWrite {
            inner: previous.clone(),
            key: LEGACY_PRICE_ORIGIN_KEY.into(),
        }));
        assert_eq!(
            set_compatible_base(Some("https://anchor-new.example/v1"))
                .await
                .err(),
            Some(WorkModelError::Unauthorized)
        );
        assert_eq!(
            compatible_base().as_deref(),
            Some("https://anchor-old.example/v1")
        );
        assert!(
            vault().load(P::Compatible).is_ok(),
            "a failed anchor write cleared the existing credential"
        );
        install_settings(Arc::new(RejectWrite {
            inner: previous.clone(),
            key: COMPATIBLE_BASE_KEY.into(),
        }));
        assert_eq!(
            set_compatible_base(Some("https://anchor-new.example/v1"))
                .await
                .err(),
            Some(WorkModelError::Unauthorized)
        );
        assert_eq!(
            compatible_base().as_deref(),
            Some("https://anchor-old.example/v1")
        );
        assert_eq!(
            serde_json::from_str::<Option<String>>(&setting(LEGACY_PRICE_ORIGIN_KEY).unwrap())
                .unwrap()
                .as_deref(),
            Some("https://anchor-old.example/v1")
        );
        install_settings(previous);
        // Endpoint changes invalidate the previous listing's pricing, including
        // local-to-local changes and a later return to the original endpoint.
        for explicit in [
            None,
            Some(WorkModelPrice {
                input: 0,
                cached_input: 0,
                output: 0,
            }),
            Some(WorkModelPrice {
                input: 10,
                cached_input: 5,
                output: 20,
            }),
        ] {
            set_compatible_base(Some("https://pricing-first.example/v1"))
                .await
                .unwrap();
            let mut row = models::builtin().into_iter().next().unwrap();
            row.id = "compatible/pricing-origin".into();
            row.model.provider = P::Compatible;
            row.roles = ROLES.to_vec();
            row.price = explicit.clone();
            state().listed.insert(P::Compatible, vec![row.clone()]);
            choose(other, WorkModelRole::Lead, Some(&row.id)).unwrap();
            assert_eq!(
                stored_choice(&state(), other, WorkModelRole::Lead)
                    .unwrap()
                    .price,
                explicit
            );
            set_compatible_base(Some("http://localhost:1234/v1"))
                .await
                .unwrap();
            assert!(stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .is_free_compatible());
            row.price = explicit.clone();
            state().listed.insert(P::Compatible, vec![row.clone()]);
            choose(other, WorkModelRole::Lead, Some(&row.id)).unwrap();
            with_keys(&[]);
            let same_endpoint = stored_choice(&state(), other, WorkModelRole::Lead).unwrap();
            assert_eq!(
                same_endpoint.price,
                explicit.clone().or(Some(WorkModelPrice {
                    input: 0,
                    cached_input: 0,
                    output: 0
                }))
            );
            set_compatible_base(Some("http://localhost:5678/v1"))
                .await
                .unwrap();
            assert!(
                stored_choice(&state(), other, WorkModelRole::Lead)
                    .unwrap()
                    .is_free_compatible(),
                "a different local endpoint must not inherit an old explicit charge"
            );
            set_compatible_base(Some("https://pricing-second.example/v1"))
                .await
                .unwrap();
            assert!(
                stored_choice(&state(), other, WorkModelRole::Lead)
                    .unwrap()
                    .price
                    .is_none(),
                "local-derived or old-endpoint prices must not reach the remote endpoint"
            );
            set_compatible_base(Some("http://localhost:1234/v1"))
                .await
                .unwrap();
            set_compatible_base(Some("https://pricing-first.example/v1"))
                .await
                .unwrap();
            assert!(stored_choice(&state(), other, WorkModelRole::Lead)
                .unwrap()
                .price
                .is_none());
            row.price = explicit.clone();
            state().listed.insert(P::Compatible, vec![row]);
            assert_eq!(
                stored_choice(&state(), other, WorkModelRole::Lead)
                    .unwrap()
                    .price,
                explicit
            );
            choose(other, WorkModelRole::Lead, None).unwrap();
        }
        // All test secret operations use the injected memory vault.
        vault()
            .store(P::OpenAi, LeadSecret::new("test-key".into()).unwrap())
            .unwrap();
        assert!(vault().present(P::OpenAi).unwrap());
        vault().clear(P::OpenAi).unwrap();
        assert!(!vault().present(P::OpenAi).unwrap());

        // Search follows the chosen models, then an OpenAI key, else none.
        with_keys(&[P::DeepSeek]);
        assert_eq!(
            search_readiness(other).await,
            WorkSearchReadiness::Unavailable
        );
        with_keys(&[P::DeepSeek, P::OpenAi]);
        choose(other, WorkModelRole::Lead, Some("deepseek/deepseek-v4-pro")).unwrap();
        assert_eq!(search_readiness(other).await, WorkSearchReadiness::OpenAi);
        choose(other, WorkModelRole::Lead, None).unwrap();
        with_keys(&[P::Anthropic]);
        assert!(matches!(
            search_readiness(other).await,
            WorkSearchReadiness::Native(entry) if entry.model.provider == P::Anthropic
        ));

        // The lead's effort is the profile's, held to what each model takes.
        let tuned = profile_id(44);
        with_keys(&[P::OpenAi, P::DeepSeek, P::Mistral]);
        choose(tuned, WorkModelRole::Lead, Some("openai/gpt-6-luna")).unwrap();
        let view = super::view(tuned).await;
        assert_eq!(view.effort, Some(WorkModelReasoning::Medium));
        assert!(view
            .efforts
            .iter()
            .any(|(id, levels)| id == "openai/gpt-6-luna"
                && levels.last() == Some(&WorkModelReasoning::Max)));
        assert!(!view
            .efforts
            .iter()
            .any(|(id, _)| id == "mistral/mistral-medium-3-5"));
        set_effort(tuned, Some(WorkModelReasoning::Max)).unwrap();
        assert_eq!(
            super::view(tuned).await.effort,
            Some(WorkModelReasoning::Max)
        );
        let luna = effective(&state(), tuned, WorkModelRole::Lead).unwrap();
        assert_eq!(lead_effort(tuned, &luna), Some(WorkModelReasoning::Max));
        choose(tuned, WorkModelRole::Lead, Some("deepseek/deepseek-v4-pro")).unwrap();
        assert_eq!(
            super::view(tuned).await.effort,
            Some(WorkModelReasoning::High)
        );
        choose(
            tuned,
            WorkModelRole::Lead,
            Some("mistral/mistral-medium-3-5"),
        )
        .unwrap();
        assert_eq!(super::view(tuned).await.effort, None);
        set_effort(tuned, None).unwrap();
        choose(tuned, WorkModelRole::Lead, Some("openai/gpt-6-luna")).unwrap();
        assert_eq!(
            super::view(tuned).await.effort,
            Some(WorkModelReasoning::Medium)
        );
    }

    fn profile_id(id: u128) -> ProfileId {
        ProfileId::from(id)
    }
}

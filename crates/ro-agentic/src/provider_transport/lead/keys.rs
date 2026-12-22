//! One login-Keychain generic password per provider. Secrets are read only to
//! authenticate a call; presence is answered from attributes alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ro_core::work::model::{WorkModelError, WorkModelProvider};

use super::{LeadCredential, LeadSecret, LeadSecretFuture};

/// Shared with the development OpenAI credential and every older loader.
#[cfg(target_os = "macos")]
const ACCOUNT: &str = "development";

/// The Keychain service holding `provider`'s key, if it takes one.
pub fn service(provider: WorkModelProvider) -> Option<&'static str> {
    Some(match provider {
        WorkModelProvider::OpenAi => "io.hylla.ro.agent-provider.openai",
        WorkModelProvider::Anthropic => "io.hylla.ro.agent-provider.anthropic",
        WorkModelProvider::Google => "io.hylla.ro.agent-provider.google",
        WorkModelProvider::DeepSeek => "io.hylla.ro.agent-provider.deepseek",
        WorkModelProvider::OpenRouter => "io.hylla.ro.agent-provider.openrouter",
        WorkModelProvider::XAi => "io.hylla.ro.agent-provider.xai",
        WorkModelProvider::Mistral => "io.hylla.ro.agent-provider.mistral",
        WorkModelProvider::Groq => "io.hylla.ro.agent-provider.groq",
        WorkModelProvider::Cerebras => "io.hylla.ro.agent-provider.cerebras",
        WorkModelProvider::Compatible => "io.hylla.ro.agent-provider.compatible",
    })
}

/// Bytes a key set's id may take in a Keychain service name.
pub const MAX_SET_ID_BYTES: usize = 64;

/// The Keychain service holding `provider`'s key in the named key set `set`:
/// the provider's own service, then `.set.<set id>`. Today's items keep their
/// names; a set only adds items. None for an id that is empty, too long or
/// holds anything but letters, digits, `-` and `_`.
pub fn set_service(set: &str, provider: WorkModelProvider) -> Option<String> {
    let valid = !set.is_empty()
        && set.len() <= MAX_SET_ID_BYTES
        && set
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if !valid {
        return None;
    }
    Some(format!("{}.set.{set}", service(provider)?))
}

/// Content-free Keychain failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeadKeyError {
    /// No item for this provider.
    Missing,
    /// The Keychain refused or is unavailable.
    Inaccessible,
    /// The value is not a usable key.
    Invalid,
    /// An earlier Keychain call is waiting on a prompt the person has not
    /// answered; this one never reached the Keychain.
    AwaitingApproval,
}

fn cache() -> &'static Mutex<HashMap<WorkModelProvider, Arc<LeadSecret>>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<WorkModelProvider, Arc<LeadSecret>>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn forget(provider: WorkModelProvider) {
    if let Ok(mut cache) = cache().lock() {
        cache.remove(&provider);
    }
}

fn cached(provider: WorkModelProvider) -> Option<Arc<LeadSecret>> {
    cache().lock().ok()?.get(&provider).cloned()
}

/// Secret storage boundary. Tests supply memory implementations, never the OS vault.
pub trait KeyVault: Send + Sync {
    /// Read a key off the async executor.
    fn load(&self, provider: WorkModelProvider) -> Result<Arc<LeadSecret>, LeadKeyError>;
    /// Replace a key off the async executor.
    fn store(&self, provider: WorkModelProvider, secret: LeadSecret) -> Result<(), LeadKeyError>;
    /// Remove a key off the async executor.
    fn clear(&self, provider: WorkModelProvider) -> Result<(), LeadKeyError>;
    /// Read presence without reading the secret.
    fn present(&self, provider: WorkModelProvider) -> Result<bool, LeadKeyError>;
}

/// The operating system key vault used by the production app.
pub struct SystemVault;
impl KeyVault for SystemVault {
    fn load(&self, provider: WorkModelProvider) -> Result<Arc<LeadSecret>, LeadKeyError> {
        load(provider)
    }
    fn store(&self, provider: WorkModelProvider, secret: LeadSecret) -> Result<(), LeadKeyError> {
        store(provider, secret)
    }
    fn clear(&self, provider: WorkModelProvider) -> Result<(), LeadKeyError> {
        clear(provider)
    }
    fn present(&self, provider: WorkModelProvider) -> Result<bool, LeadKeyError> {
        present(provider)
    }
}

/// Loads `provider`'s key. Blocking; call off the async executor.
pub fn load(provider: WorkModelProvider) -> Result<Arc<LeadSecret>, LeadKeyError> {
    if let Some(secret) = cached(provider) {
        return Ok(secret);
    }
    let service = service(provider).ok_or(LeadKeyError::Missing)?;
    let secret = Arc::new(platform::read(service)?);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(provider, secret.clone());
    }
    Ok(secret)
}

/// Stores `secret` as `provider`'s key, replacing any earlier one. Blocking.
pub fn store(provider: WorkModelProvider, secret: LeadSecret) -> Result<(), LeadKeyError> {
    let service = service(provider).ok_or(LeadKeyError::Invalid)?;
    forget(provider);
    platform::write(service, &secret)?;
    if let Ok(mut cache) = cache().lock() {
        cache.insert(provider, Arc::new(secret));
    }
    Ok(())
}

/// Removes `provider`'s key. Removing a missing key succeeds. Blocking.
pub fn clear(provider: WorkModelProvider) -> Result<(), LeadKeyError> {
    let service = service(provider).ok_or(LeadKeyError::Invalid)?;
    forget(provider);
    platform::delete(service)
}

/// Whether an item exists, from its attributes only (never its secret). Blocking.
pub fn present(provider: WorkModelProvider) -> Result<bool, LeadKeyError> {
    if cached(provider).is_some() {
        return Ok(true);
    }
    let service = service(provider).ok_or(LeadKeyError::Missing)?;
    platform::present(service)
}

/// Stores the separate TypeSafe/Jev decision credential at its existing fixed
/// native target. This never adds TypeSafe to the general model-provider list.
/// Blocking; the validated secret is zeroized when ownership ends.
pub fn store_typesafe(secret: LeadSecret) -> Result<(), LeadKeyError> {
    if secret.expose().len() > crate::MAX_AGENT_PROVIDER_CREDENTIAL_BYTES {
        return Err(LeadKeyError::Invalid);
    }
    platform::write("io.hylla.ro.agent-provider.typesafe", &secret)
}

/// Removes only the fixed TypeSafe/Jev decision credential. Missing succeeds.
/// Blocking; no secret is read back to perform removal.
pub fn clear_typesafe() -> Result<(), LeadKeyError> {
    platform::delete("io.hylla.ro.agent-provider.typesafe")
}

/// Stores `secret` as `provider`'s key in key set `set`, replacing any
/// earlier one. Blocking. The secret is never read back here.
pub fn store_in_set(
    set: &str,
    provider: WorkModelProvider,
    secret: &LeadSecret,
) -> Result<(), LeadKeyError> {
    let service = set_service(set, provider).ok_or(LeadKeyError::Invalid)?;
    platform::write(&service, secret)
}

/// Removes `provider`'s key from key set `set`. Missing succeeds. Blocking.
pub fn clear_in_set(set: &str, provider: WorkModelProvider) -> Result<(), LeadKeyError> {
    let service = set_service(set, provider).ok_or(LeadKeyError::Invalid)?;
    platform::delete(&service)
}

/// Whether key set `set` holds a key for `provider` here, from the item's
/// attributes only (never its secret). Blocking.
pub fn present_in_set(set: &str, provider: WorkModelProvider) -> Result<bool, LeadKeyError> {
    let service = set_service(set, provider).ok_or(LeadKeyError::Invalid)?;
    platform::present(&service)
}

/// Secret storage for named key sets. Tests supply memory implementations,
/// never the OS vault.
pub trait SetKeyVault: Send + Sync {
    /// Stores a key; blocking.
    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: &LeadSecret,
    ) -> Result<(), LeadKeyError>;
    /// Removes a key; blocking. Missing succeeds.
    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), LeadKeyError>;
    /// Whether a key is held, without reading it; blocking.
    fn present(&self, set: &str, provider: WorkModelProvider) -> Result<bool, LeadKeyError>;
}

/// The operating system key vault for named key sets.
pub struct SystemSetVault;
impl SetKeyVault for SystemSetVault {
    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: &LeadSecret,
    ) -> Result<(), LeadKeyError> {
        store_in_set(set, provider, secret)
    }
    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), LeadKeyError> {
        clear_in_set(set, provider)
    }
    fn present(&self, set: &str, provider: WorkModelProvider) -> Result<bool, LeadKeyError> {
        present_in_set(set, provider)
    }
}

/// Reads the provider's Keychain key once per process, again after a refusal.
pub struct KeychainCredential(WorkModelProvider);

impl KeychainCredential {
    /// The key source for `provider`.
    pub fn new(provider: WorkModelProvider) -> Self {
        Self(provider)
    }
}

impl LeadCredential for KeychainCredential {
    fn secret(&self) -> LeadSecretFuture<'_> {
        let provider = self.0;
        Box::pin(async move {
            if let Some(secret) = cached(provider) {
                return Ok(secret);
            }
            match tokio::task::spawn_blocking(move || load(provider)).await {
                Ok(Ok(secret)) => Ok(secret),
                Ok(Err(LeadKeyError::Missing | LeadKeyError::Invalid)) => {
                    Err(WorkModelError::MissingKey)
                }
                // Not the provider refusing the key: the Keychain is busy.
                Ok(Err(LeadKeyError::AwaitingApproval)) => Err(WorkModelError::MissingKey),
                Ok(Err(LeadKeyError::Inaccessible)) | Err(_) => Err(WorkModelError::Unauthorized),
            }
        })
    }

    fn rejected(&self) {
        forget(self.0);
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use security_framework::item::{ItemClass, ItemSearchOptions};
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework::os::macos::passwords::find_generic_password;
    use security_framework_sys::base::errSecItemNotFound;
    use zeroize::Zeroizing;

    use super::{LeadKeyError, LeadSecret, ACCOUNT};

    fn login() -> Result<SecKeychain, LeadKeyError> {
        let path = dirs::home_dir()
            .ok_or(LeadKeyError::Inaccessible)?
            .join("Library/Keychains/login.keychain-db");
        SecKeychain::open(path).map_err(|_| LeadKeyError::Inaccessible)
    }

    fn search(service: &str, keychain: &SecKeychain) -> ItemSearchOptions {
        let mut options = ItemSearchOptions::new();
        options
            .class(ItemClass::generic_password())
            .keychains(std::slice::from_ref(keychain))
            .service(service)
            .account(ACCOUNT);
        options
    }

    fn turn() -> Result<ro_credentials::Turn, LeadKeyError> {
        crate::provider_transport::keychain_turn().map_err(|_| LeadKeyError::AwaitingApproval)
    }

    pub(super) fn read(service: &str) -> Result<LeadSecret, LeadKeyError> {
        let _turn = turn()?;
        match read_once(service) {
            Err(LeadKeyError::Inaccessible) => {
                std::thread::sleep(std::time::Duration::from_millis(40));
                read_once(service)
            }
            read => read,
        }
    }

    fn read_once(service: &str) -> Result<LeadSecret, LeadKeyError> {
        let keychain = login()?;
        let (password, _item) = find_generic_password(Some(&[keychain]), service, ACCOUNT)
            .map_err(|error| {
                if error.code() == errSecItemNotFound {
                    LeadKeyError::Missing
                } else {
                    LeadKeyError::Inaccessible
                }
            })?;
        let bytes = Zeroizing::new(password.as_ref().to_vec());
        let text = std::str::from_utf8(&bytes).map_err(|_| LeadKeyError::Invalid)?;
        LeadSecret::new(text.to_owned()).map_err(|_| LeadKeyError::Invalid)
    }

    pub(super) fn write(service: &str, secret: &LeadSecret) -> Result<(), LeadKeyError> {
        let _turn = turn()?;
        let keychain = login()?;
        // Replace by delete + add: updating in place would first read the
        // old secret, which prompts when another binary created the item.
        let _ = search(service, &keychain).delete();
        keychain
            .add_generic_password(service, ACCOUNT, secret.expose().as_bytes())
            .or_else(|_| {
                keychain.set_generic_password(service, ACCOUNT, secret.expose().as_bytes())
            })
            .map_err(|_| LeadKeyError::Inaccessible)
    }

    pub(super) fn delete(service: &str) -> Result<(), LeadKeyError> {
        let _turn = turn()?;
        let keychain = login()?;
        match search(service, &keychain).delete() {
            Ok(()) => Ok(()),
            Err(error) if error.code() == errSecItemNotFound => Ok(()),
            Err(_) => Err(LeadKeyError::Inaccessible),
        }
    }

    pub(super) fn present(service: &str) -> Result<bool, LeadKeyError> {
        let _turn = turn()?;
        let keychain = login()?;
        let mut options = search(service, &keychain);
        options.load_attributes(true);
        match options.search() {
            Ok(items) => Ok(!items.is_empty()),
            Err(error) if error.code() == errSecItemNotFound => Ok(false),
            Err(_) => Err(LeadKeyError::Inaccessible),
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{LeadKeyError, LeadSecret};
    use ro_credentials::VaultError;

    fn map(error: VaultError) -> LeadKeyError {
        match error {
            VaultError::Missing => LeadKeyError::Missing,
            VaultError::Invalid => LeadKeyError::Invalid,
            VaultError::Inaccessible | VaultError::Capacity => LeadKeyError::Inaccessible,
            VaultError::AwaitingApproval => LeadKeyError::AwaitingApproval,
        }
    }

    pub(super) fn read(service: &str) -> Result<LeadSecret, LeadKeyError> {
        let _turn = crate::provider_transport::keychain_turn().map_err(map)?;
        let loaded = match ro_credentials::read(service) {
            Err(VaultError::Inaccessible) => {
                std::thread::sleep(std::time::Duration::from_millis(40));
                ro_credentials::read(service)
            }
            loaded => loaded,
        };
        let bytes = loaded.map_err(map)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| LeadKeyError::Invalid)?;
        LeadSecret::new(text.to_owned()).map_err(|_| LeadKeyError::Invalid)
    }

    pub(super) fn write(service: &str, secret: &LeadSecret) -> Result<(), LeadKeyError> {
        let _turn = crate::provider_transport::keychain_turn().map_err(map)?;
        ro_credentials::write(service, secret.expose().as_bytes()).map_err(map)
    }

    pub(super) fn delete(service: &str) -> Result<(), LeadKeyError> {
        let _turn = crate::provider_transport::keychain_turn().map_err(map)?;
        ro_credentials::delete(service).map_err(map)
    }

    pub(super) fn present(service: &str) -> Result<bool, LeadKeyError> {
        let _turn = crate::provider_transport::keychain_turn().map_err(map)?;
        ro_credentials::present(service).map_err(map)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::{LeadKeyError, LeadSecret};

    pub(super) fn read(_: &str) -> Result<LeadSecret, LeadKeyError> {
        Err(LeadKeyError::Missing)
    }
    pub(super) fn write(_: &str, _: &LeadSecret) -> Result<(), LeadKeyError> {
        Err(LeadKeyError::Inaccessible)
    }
    pub(super) fn delete(_: &str) -> Result<(), LeadKeyError> {
        Ok(())
    }
    pub(super) fn present(_: &str) -> Result<bool, LeadKeyError> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesafe_setup_refuses_beyond_its_loader_bound_before_any_native_write() {
        let secret = LeadSecret::new("x".repeat(crate::MAX_AGENT_PROVIDER_CREDENTIAL_BYTES + 1))
            .expect("fits the general provider secret owner");
        assert_eq!(store_typesafe(secret), Err(LeadKeyError::Invalid));
        // This separate target does not alter the closed LLM provider mapping.
        assert_eq!(
            service(WorkModelProvider::OpenAi),
            Some("io.hylla.ro.agent-provider.openai")
        );
    }

    #[test]
    fn a_key_sets_items_add_to_the_providers_own_and_never_rename_them() {
        let cases = [
            (
                "AbC-12_x",
                WorkModelProvider::OpenAi,
                Some("io.hylla.ro.agent-provider.openai.set.AbC-12_x"),
            ),
            (
                "s1",
                WorkModelProvider::Compatible,
                Some("io.hylla.ro.agent-provider.compatible.set.s1"),
            ),
            ("", WorkModelProvider::OpenAi, None),
            ("a.b", WorkModelProvider::OpenAi, None),
            ("a/b", WorkModelProvider::OpenAi, None),
            ("a b", WorkModelProvider::OpenAi, None),
            ("é", WorkModelProvider::OpenAi, None),
        ];
        for (set, provider, want) in cases {
            assert_eq!(set_service(set, provider).as_deref(), want, "{set:?}");
        }
        let longest = "a".repeat(MAX_SET_ID_BYTES);
        assert!(set_service(&longest, WorkModelProvider::Groq).is_some());
        assert!(set_service(&format!("{longest}a"), WorkModelProvider::Groq).is_none());
        // Today's items keep their exact names.
        for provider in [
            WorkModelProvider::OpenAi,
            WorkModelProvider::Anthropic,
            WorkModelProvider::Compatible,
        ] {
            let own = service(provider).unwrap();
            assert!(set_service("s1", provider)
                .unwrap()
                .starts_with(&format!("{own}.set.")));
            assert!(!own.contains(".set."));
        }
    }

    #[test]
    fn a_set_key_with_an_unusable_id_never_reaches_the_vault() {
        let secret = LeadSecret::new("x".into()).unwrap();
        assert_eq!(
            store_in_set("bad id", WorkModelProvider::OpenAi, &secret),
            Err(LeadKeyError::Invalid)
        );
        assert_eq!(
            clear_in_set("", WorkModelProvider::OpenAi),
            Err(LeadKeyError::Invalid)
        );
        assert_eq!(
            present_in_set("a/b", WorkModelProvider::OpenAi),
            Err(LeadKeyError::Invalid)
        );
    }
}

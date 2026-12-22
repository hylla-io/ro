//! ro's own requests follow the person's proxy setting, as pages do. The
//! stored setting is read before anything is sent, and the shell reports
//! every change; see `ro_public_fetch::outbound` for the rule.

use ro_public_fetch::outbound::{Outbound, Paused};

/// What a surface says when one of ro's own requests was not sent.
pub(crate) const PAUSED_MESSAGE: &str =
    "ro's own requests are paused while a SOCKS proxy is set in Settings.";

/// Reads the stored setting into the app's outbound route. Runs before the
/// first of ro's own requests can start.
pub(crate) fn apply_stored(setting: impl Fn(&str) -> Option<String>) {
    let mode = setting("network.proxy").unwrap_or_default();
    let address = setting("network.proxy-address").unwrap_or_default();
    Outbound::app().set_app_proxy(ro_core::proxy::from_settings(&mode, &address));
}

/// The shell's report of each change, for every reader of the setting.
pub(crate) fn report(proxy: Option<ro_core::proxy::ProxyServer>) {
    Outbound::app().set_app_proxy(proxy);
}

/// A builder for one of ro's own requests, or the words for why not.
pub(crate) fn builder() -> Result<reqwest::ClientBuilder, &'static str> {
    Outbound::app().builder().map_err(message)
}

pub(crate) fn message(paused: Paused) -> &'static str {
    match paused {
        Paused::SocksProxy => PAUSED_MESSAGE,
    }
}

/// The filter list updater's start: the same builder, handed down as data.
pub(crate) fn client_base() -> ro_blocker_service::ClientBase {
    ro_blocker_service::ClientBase::new(|| Outbound::app().builder().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_setting_is_read_from_both_keys() {
        let stored = |mode: &'static str, address: &'static str| {
            move |key: &str| match key {
                "network.proxy" => Some(mode.to_owned()),
                "network.proxy-address" => Some(address.to_owned()),
                _ => None,
            }
        };
        // One test owns the app-wide setting, so the cases run in order.
        apply_stored(stored("socks5", "127.0.0.1:9050"));
        assert_eq!(builder().err(), Some(PAUSED_MESSAGE));
        assert!(client_base().builder().is_none());
        apply_stored(stored("http", "127.0.0.1:3128"));
        assert!(builder().is_ok());
        assert!(client_base().builder().is_some());
        apply_stored(stored("system", "127.0.0.1:3128"));
        assert!(!Outbound::app().manual());
        apply_stored(|_| None);
        assert!(!Outbound::app().manual());
    }
}

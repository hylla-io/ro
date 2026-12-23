//! ro's own requests follow the person's proxy setting, as pages do. The
//! stored setting is read before anything is sent, and the shell reports
//! every change; see `ro_public_fetch::outbound` for the rule. Until the
//! setting can be read, ro's own requests are paused, never sent direct.

use ro_app::AppProxyReading;
use ro_core::ports::store::AppSettingReadback;
use ro_public_fetch::outbound::{Outbound, Paused};

/// What a surface says when one of ro's own requests was not sent.
pub(crate) const PAUSED_MESSAGE: &str =
    "ro's own requests are paused while a SOCKS proxy is set in Settings.";

/// What it says while the stored setting cannot be read.
pub(crate) const UNREAD_MESSAGE: &str =
    "ro's own requests are paused until ro can read its proxy setting.";

const KEYS: [&str; 2] = ["network.proxy", "network.proxy-address"];

/// The stored setting as the store answers it: a value, nothing, or no
/// answer at all.
pub(crate) trait StoredSetting {
    fn readback(&self, key: &str) -> AppSettingReadback;
}

impl StoredSetting for ro_store::SqliteStore {
    fn readback(&self, key: &str) -> AppSettingReadback {
        ro_core::ports::store::Store::app_setting_readback(self, key)
    }
}

/// Reads the stored setting into the app's outbound route. Runs before the
/// first of ro's own requests can start. A key the store cannot answer
/// leaves ro's own requests paused until the shell reads it.
pub(crate) fn apply_stored(store: &impl StoredSetting) {
    let mut values = [String::new(), String::new()];
    for (value, key) in values.iter_mut().zip(KEYS) {
        match store.readback(key) {
            AppSettingReadback::Value(stored) => *value = stored,
            AppSettingReadback::Missing => {}
            AppSettingReadback::Unavailable => return report(AppProxyReading::Unread),
        }
    }
    let [mode, address] = values;
    report(AppProxyReading::Read(ro_core::proxy::from_settings(
        &mode, &address,
    )));
}

/// The shell's report of each change, for every reader of the setting.
pub(crate) fn report(reading: AppProxyReading) {
    #[cfg(target_os = "macos")]
    ro_webext_macos::set_socket_route(socket_route(&reading));
    match reading {
        AppProxyReading::Read(proxy) => Outbound::app().set_app_proxy(proxy),
        AppProxyReading::Unread => Outbound::app().set_app_proxy_unread(),
    }
}

/// Extensions' WebSockets follow the same rule as ro's own requests.
#[cfg(target_os = "macos")]
fn socket_route(reading: &AppProxyReading) -> ro_webext_macos::SocketRoute {
    use ro_core::proxy::{ProxyKind, ProxyServer};
    use ro_webext_macos::SocketRoute;
    match reading {
        AppProxyReading::Read(None) => SocketRoute::System,
        AppProxyReading::Read(Some(ProxyServer {
            kind: ProxyKind::Http,
            host,
            port,
        })) => SocketRoute::Http {
            host: host.clone(),
            port: *port,
        },
        AppProxyReading::Read(Some(_)) => SocketRoute::Refused(PAUSED_MESSAGE),
        AppProxyReading::Unread => SocketRoute::Refused(UNREAD_MESSAGE),
    }
}

/// A builder for one of ro's own requests, or the words for why not.
pub(crate) fn builder() -> Result<reqwest::ClientBuilder, &'static str> {
    Outbound::app().builder().map_err(message)
}

pub(crate) fn message(paused: Paused) -> &'static str {
    match paused {
        Paused::SocksProxy => PAUSED_MESSAGE,
        Paused::SettingUnread => UNREAD_MESSAGE,
    }
}

/// Whether an error is one of the words above: nothing was sent because of
/// the proxy setting.
pub(crate) fn is_paused(error: &str) -> bool {
    error == PAUSED_MESSAGE || error == UNREAD_MESSAGE
}

/// The filter list updater's start: the same builder, handed down as data.
pub(crate) fn client_base() -> ro_blocker_service::ClientBase {
    ro_blocker_service::ClientBase::new(|| Outbound::app().builder().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A store that answers from a table; a key mapped to `None` cannot
    /// be read.
    struct FakeStore(HashMap<&'static str, Option<&'static str>>);

    impl StoredSetting for FakeStore {
        fn readback(&self, key: &str) -> AppSettingReadback {
            match self.0.get(key) {
                None => AppSettingReadback::Missing,
                Some(None) => AppSettingReadback::Unavailable,
                Some(Some(value)) => AppSettingReadback::Value((*value).to_owned()),
            }
        }
    }

    fn store(entries: &[(&'static str, Option<&'static str>)]) -> FakeStore {
        FakeStore(entries.iter().copied().collect())
    }

    #[test]
    fn the_stored_setting_is_read_from_both_keys_and_an_unread_one_pauses() {
        // One test owns the app-wide setting, so the cases run in order.
        let mode = "network.proxy";
        let address = "network.proxy-address";
        apply_stored(&store(&[
            (mode, Some("socks5")),
            (address, Some("127.0.0.1:9050")),
        ]));
        assert_eq!(builder().err(), Some(PAUSED_MESSAGE));
        assert!(client_base().builder().is_none());
        apply_stored(&store(&[
            (mode, Some("http")),
            (address, Some("127.0.0.1:3128")),
        ]));
        assert!(builder().is_ok());
        assert!(client_base().builder().is_some());
        apply_stored(&store(&[
            (mode, Some("system")),
            (address, Some("127.0.0.1:3128")),
        ]));
        assert!(!Outbound::app().manual());
        apply_stored(&store(&[]));
        assert!(!Outbound::app().manual());
        assert!(builder().is_ok());

        // The store cannot answer: paused, never direct.
        for unread in [
            store(&[(mode, None)]),
            store(&[(mode, Some("http")), (address, None)]),
        ] {
            apply_stored(&store(&[]));
            apply_stored(&unread);
            assert_eq!(builder().err(), Some(UNREAD_MESSAGE));
            assert!(client_base().builder().is_none());
            assert!(Outbound::app().manual());
        }
        // The shell reads it later and reports it.
        report(AppProxyReading::Read(None));
        assert!(builder().is_ok());
    }

    #[test]
    fn paused_words_are_known_as_paused() {
        assert!(is_paused(PAUSED_MESSAGE));
        assert!(is_paused(UNREAD_MESSAGE));
        assert!(!is_paused("error sending request"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn extension_sockets_take_the_same_route() {
        use ro_webext_macos::SocketRoute;
        let cases = [
            (AppProxyReading::Read(None), SocketRoute::System),
            (
                AppProxyReading::Read(ro_core::proxy::from_settings("http", "127.0.0.1:3128")),
                SocketRoute::Http {
                    host: "127.0.0.1".into(),
                    port: 3128,
                },
            ),
            (
                AppProxyReading::Read(ro_core::proxy::from_settings("socks5", "127.0.0.1:9050")),
                SocketRoute::Refused(PAUSED_MESSAGE),
            ),
            (
                AppProxyReading::Unread,
                SocketRoute::Refused(UNREAD_MESSAGE),
            ),
        ];
        for (reading, route) in cases {
            assert_eq!(socket_route(&reading), route, "{reading:?}");
        }
    }
}

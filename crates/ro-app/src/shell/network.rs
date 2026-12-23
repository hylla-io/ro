//! Which proxy the person's pages go through.

use ro_core::ports::store::AppSettingReadback;
use ro_core::proxy::{self, ProxyServer};

use crate::{AppProxyReading, AppProxyReport};

const KEYS: [&str; 2] = ["network.proxy", "network.proxy-address"];

#[derive(Clone, Default)]
pub(super) struct ProxyPreference {
    mode: String,
    address: String,
    /// The stored setting could not be read: ro's own requests wait, and
    /// nothing fetched directly starts, until a later read succeeds.
    unread: bool,
    port: Option<AppProxyReport>,
}

impl ProxyPreference {
    pub(super) fn load(store: &dyn ro_core::ports::store::Store) -> Self {
        let mut preference = Self::default();
        preference.read(|key| store.app_setting_readback(key));
        preference
    }

    /// Reads both keys; one the store cannot answer leaves the setting
    /// unread rather than taken as "no proxy".
    fn read(&mut self, mut readback: impl FnMut(&str) -> AppSettingReadback) {
        let mut values = [String::new(), String::new()];
        for (value, key) in values.iter_mut().zip(KEYS) {
            match readback(key) {
                AppSettingReadback::Value(stored) => *value = stored,
                AppSettingReadback::Missing => {}
                AppSettingReadback::Unavailable => {
                    self.unread = true;
                    return;
                }
            }
        }
        let [mode, address] = values;
        self.mode = mode;
        self.address = address;
        self.unread = false;
    }

    /// Reads the setting again while it is unread. Returns whether it has
    /// just been read, so the caller applies and reports it.
    pub(super) fn retry(&mut self, store: &dyn ro_core::ports::store::Store) -> bool {
        if !self.unread {
            return false;
        }
        self.read(|key| store.app_setting_readback(key));
        !self.unread
    }

    /// Takes a validated value; anything else leaves the choice as it was.
    /// Returns whether the proxy in force may have changed.
    pub(super) fn apply(&mut self, key: &str, value: &str) -> bool {
        match key {
            "network.proxy" => self.mode = value.to_owned(),
            "network.proxy-address" => self.address = value.to_owned(),
            _ => return false,
        }
        true
    }

    /// The manual proxy, or none for the system's.
    pub(super) fn server(&self) -> Option<ProxyServer> {
        proxy::from_settings(&self.mode, &self.address)
    }

    /// Whether ro may fetch directly: no proxy is set in ro, and the
    /// setting has been read.
    pub(super) fn direct(&self) -> bool {
        !self.unread && self.server().is_none()
    }

    /// Keeps the first port and tells it the setting in force.
    pub(super) fn attach(&mut self, port: AppProxyReport) {
        self.port.get_or_insert(port);
        self.report();
    }

    pub(super) fn report(&self) {
        if let Some(port) = &self.port {
            port(self.reading());
        }
    }

    fn reading(&self) -> AppProxyReading {
        if self.unread {
            AppProxyReading::Unread
        } else {
            AppProxyReading::Read(self.server())
        }
    }
}

impl super::Shell {
    /// Applies the proxy setting in force to pages and reports it to ro's
    /// own clients.
    pub(super) fn proxy_in_force_changed(&mut self) {
        self.engine.set_proxy(self.proxy.server());
        self.proxy.report();
        if !self.proxy.direct() {
            self.stop_network_favicon_probes();
        }
    }

    /// While the stored setting is unread, reads it again on each tick;
    /// ro's own requests stay paused until it reads.
    pub(super) fn retry_proxy_read(&mut self) {
        if self.proxy.retry(&*self.store) {
            self.proxy_in_force_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a fake store holds: a key it lacks is missing, a key mapped to
    /// `None` cannot be read.
    type Table<'a> = &'a [(&'a str, Option<&'a str>)];

    /// A store that answers each key from a table.
    fn reader<'a>(table: Table<'a>) -> impl FnMut(&str) -> AppSettingReadback + 'a {
        move |key| match table.iter().find(|(name, _)| *name == key) {
            None => AppSettingReadback::Missing,
            Some((_, None)) => AppSettingReadback::Unavailable,
            Some((_, Some(value))) => AppSettingReadback::Value((*value).to_owned()),
        }
    }

    #[test]
    fn a_setting_the_store_cannot_answer_is_unread_never_no_proxy() {
        let socks = proxy::from_settings("socks5", "127.0.0.1:9050");
        let http = proxy::from_settings("http", "proxy.example:3128");
        let cases: [(Table<'_>, AppProxyReading, bool); 6] = [
            (&[], AppProxyReading::Read(None), true),
            (
                &[
                    ("network.proxy", Some("socks5")),
                    ("network.proxy-address", Some("127.0.0.1:9050")),
                ],
                AppProxyReading::Read(socks),
                false,
            ),
            (
                &[
                    ("network.proxy", Some("http")),
                    ("network.proxy-address", Some("proxy.example:3128")),
                ],
                AppProxyReading::Read(http),
                false,
            ),
            (&[("network.proxy", None)], AppProxyReading::Unread, false),
            (
                &[("network.proxy-address", None)],
                AppProxyReading::Unread,
                false,
            ),
            (
                &[
                    ("network.proxy", Some("http")),
                    ("network.proxy-address", None),
                ],
                AppProxyReading::Unread,
                false,
            ),
        ];
        for (table, reading, direct) in cases {
            let mut preference = ProxyPreference::default();
            preference.read(reader(table));
            assert_eq!(preference.reading(), reading, "{table:?}");
            assert_eq!(preference.direct(), direct, "{table:?}");
        }
    }

    #[test]
    fn a_later_read_ends_the_pause() {
        let mut preference = ProxyPreference::default();
        preference.read(reader(&[("network.proxy", None)]));
        assert_eq!(preference.reading(), AppProxyReading::Unread);
        preference.read(reader(&[]));
        assert_eq!(preference.reading(), AppProxyReading::Read(None));
        assert!(preference.direct());
    }
}

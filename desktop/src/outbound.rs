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

/// What an applet hears when its outside request was not sent because the
/// Mac's own HTTPS proxy setting is on and ro cannot use it, or did not
/// read. ro's other requests do not say this: reqwest reads that setting.
pub(crate) const SYSTEM_PROXY_MESSAGE: &str =
    "ro cannot use the HTTPS proxy in this Mac's network settings, so nothing was sent. Check the proxy in System Settings.";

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

/// Reads the stored setting into the app's outbound route and the engine's.
/// Runs before the first of ro's own requests can start and before any window
/// exists. A key the store cannot answer
/// leaves ro's own requests paused until the shell reads it.
pub(crate) fn apply_stored(store: &impl StoredSetting) {
    let mut values = [String::new(), String::new()];
    for (value, key) in values.iter_mut().zip(KEYS) {
        match store.readback(key) {
            AppSettingReadback::Value(stored) => *value = stored,
            AppSettingReadback::Missing => {}
            AppSettingReadback::Unavailable => {
                report(AppProxyReading::Unread);
                return;
            }
        }
    }
    let [mode, address] = values;
    report(AppProxyReading::Read(ro_core::proxy::from_settings(
        &mode, &address,
    )));
}

/// The setting for every reader of it: read at start, then the shell's report
/// of each change. The engine gets it here too, so a view made before the
/// shell's bootstrap is on the stored route.
/// Returns whether the setting is another one now: the shell also reports a
/// setting that was written again unchanged.
pub(crate) fn report(reading: AppProxyReading) -> bool {
    #[cfg(target_os = "macos")]
    ro_webext_macos::set_socket_route(socket_route(&reading));
    match reading {
        AppProxyReading::Read(proxy) => {
            ro_engine::set_view_proxy(proxy.clone());
            Outbound::app().set_app_proxy(proxy)
        }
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
        Paused::SystemProxy => SYSTEM_PROXY_MESSAGE,
    }
}

/// Whether an error is one of the words above: nothing was sent because of
/// the proxy setting.
pub(crate) fn is_paused(error: &str) -> bool {
    [PAUSED_MESSAGE, UNREAD_MESSAGE, SYSTEM_PROXY_MESSAGE].contains(&error)
}

/// The filter list updater's start: the same builder, handed down as data.
pub(crate) fn client_base() -> ro_blocker_service::ClientBase {
    ro_blocker_service::ClientBase::new(|| Outbound::app().builder().ok())
}

/// The network to an applet's outside connection, by the same rule, or the
/// words for why nothing is sent. Asked for each request, off the main
/// thread: with no proxy set in ro it reads the system's setting.
#[cfg(target_os = "macos")]
pub(crate) fn applet_transport(
    outbound: &Outbound,
    connection: &ro_applet::connections::Connection,
) -> Result<ro_applet::net::OutsideHttps, String> {
    let url = reqwest::Url::parse(&connection.base.text())
        .map_err(|_| "the connection's address does not read".to_owned())?;
    applet_route(outbound.tunnel_for(&url)).map(ro_applet::net::OutsideHttps::new)
}

/// The rule's answer as an applet's route: direct only when it says so, and
/// no route at all while it pauses.
#[cfg(target_os = "macos")]
fn applet_route(
    answer: Result<ro_public_fetch::outbound::Tunnel, Paused>,
) -> Result<ro_applet::net::OutsideRoute, String> {
    use ro_applet::net::OutsideRoute;
    use ro_public_fetch::outbound::Tunnel;
    match answer {
        Ok(Tunnel::Direct) => Ok(OutsideRoute::Direct),
        Ok(Tunnel::Http { host, port }) => Ok(OutsideRoute::HttpProxy { host, port }),
        Err(paused) => Err(message(paused).to_owned()),
    }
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
        // No shell has started: a website's view and an applet's are on the
        // stored route already.
        let stored = ro_core::proxy::from_settings("socks5", "127.0.0.1:9050");
        assert!(stored.is_some());
        assert_eq!(ro_engine::view_proxy(), stored);
        #[cfg(target_os = "macos")]
        assert_eq!(crate::applet::route_of_a_new_view(), stored);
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
        assert_eq!(ro_engine::view_proxy(), None);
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
        assert!(report(AppProxyReading::Read(None)));
        assert!(builder().is_ok());
        // Written again unchanged: nothing to follow.
        assert!(!report(AppProxyReading::Read(None)));
    }

    #[test]
    fn paused_words_are_known_as_paused() {
        for paused in [
            Paused::SocksProxy,
            Paused::SettingUnread,
            Paused::SystemProxy,
        ] {
            assert!(is_paused(message(paused)), "{paused:?}");
        }
        assert!(!is_paused("error sending request"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_pause_is_an_error_and_only_direct_is_direct() {
        use ro_applet::net::OutsideRoute;
        use ro_public_fetch::outbound::Tunnel;
        let proxy = || ("proxy.example.com".to_owned(), 3128);
        let (host, port) = proxy();
        let tunnel = Tunnel::Http { host, port };
        let (host, port) = proxy();
        for (answer, route) in [
            (Ok(Tunnel::Direct), Ok(OutsideRoute::Direct)),
            (Ok(tunnel), Ok(OutsideRoute::HttpProxy { host, port })),
            (Err(Paused::SocksProxy), Err(PAUSED_MESSAGE.to_owned())),
            (Err(Paused::SettingUnread), Err(UNREAD_MESSAGE.to_owned())),
            (
                Err(Paused::SystemProxy),
                Err(SYSTEM_PROXY_MESSAGE.to_owned()),
            ),
        ] {
            assert_eq!(applet_route(answer.clone()), route, "{answer:?}");
        }
    }

    /// The setting to the socket: the proxy on this device hears a CONNECT
    /// for the provider, and under SOCKS or an unread setting nobody hears
    /// anything. The provider's name can never resolve (RFC 6761).
    #[cfg(target_os = "macos")]
    #[test]
    fn an_applets_outside_request_takes_the_same_route() {
        use ro_applet::connections::{
            open, parse_request, send, Caps, Connection, Key, OutsideBase,
        };
        use std::io::{ErrorKind, Read, Write};

        let connection = Connection {
            name: "provider".into(),
            base: OutsideBase::parse("https://provider.invalid/v1").unwrap(),
            caps: Caps::default(),
        };
        let key = Key::parse("made-up-key").unwrap();
        let request = parse_request(serde_json::json!({
            "connection": "provider", "method": "GET", "path": "models",
        }))
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        // Whole and streamed requests take one route.
        let ask = |outbound: &Outbound, streamed: bool| {
            let transport = applet_transport(outbound, &connection)?;
            if streamed {
                open(&transport, &connection, &key, &request, &mut |_| {}).map(|_| ())
            } else {
                send(&transport, &connection, &key, &request).map(|_| ())
            }
        };
        let outbound = Outbound::new();

        outbound.set_app_proxy(ro_core::proxy::from_settings("http", &address));
        for streamed in [false, true] {
            let error = std::thread::scope(|scope| {
                let proxy = scope.spawn(|| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n")
                        && stream.read(&mut byte).is_ok_and(|n| n == 1)
                    {
                        head.push(byte[0]);
                    }
                    let _ = stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
                    String::from_utf8(head).unwrap()
                });
                let error = ask(&outbound, streamed).unwrap_err();
                let head = proxy.join().unwrap();
                assert!(
                    head.starts_with("CONNECT provider.invalid:443 HTTP/1.1\r\n"),
                    "{head}"
                );
                assert!(
                    !head.contains("made-up-key"),
                    "the proxy never sees the key"
                );
                error
            });
            assert!(error.contains("proxy"), "{error}");
        }

        listener.set_nonblocking(true).unwrap();
        outbound.set_app_proxy(ro_core::proxy::from_settings("socks5", &address));
        for streamed in [false, true] {
            assert_eq!(ask(&outbound, streamed).unwrap_err(), PAUSED_MESSAGE);
        }
        outbound.set_app_proxy_unread();
        for streamed in [false, true] {
            assert_eq!(ask(&outbound, streamed).unwrap_err(), UNREAD_MESSAGE);
        }
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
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

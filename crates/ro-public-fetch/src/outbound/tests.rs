//! A recording proxy and a direct witness on this device show where each
//! request goes: through the proxy, straight to the site, or nowhere.

use super::*;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Records the request line of every connection and answers 502.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<String>>>);

impl Recorder {
    async fn start() -> (Self, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let recorder = Self::default();
        let seen = recorder.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                        match socket.read(&mut byte).await {
                            Ok(1) => head.push(byte[0]),
                            _ => break,
                        }
                    }
                    let line = String::from_utf8_lossy(&head)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    seen.0.lock().unwrap().push(line);
                    let _ = socket
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .await;
                });
            }
        });
        (recorder, address)
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

fn http(address: SocketAddr) -> Option<ProxyServer> {
    ro_core::proxy::from_settings("http", &address.to_string())
}

fn socks(address: SocketAddr) -> Option<ProxyServer> {
    ro_core::proxy::from_settings("socks5", &address.to_string())
}

/// A name only the test's resolver knows, pointing at the direct witness.
const SITE: &str = "site.ro-test.example";

async fn send(builder: reqwest::ClientBuilder, witness: SocketAddr, scheme: &str) {
    let client = builder
        .resolve(SITE, witness)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let _ = client
        .get(format!("{scheme}://{SITE}:{}/list.txt", witness.port()))
        .send()
        .await;
}

fn environment_proxy() -> bool {
    [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_an_http_proxy_set_every_request_goes_to_the_proxy_and_none_goes_direct() {
    let (proxy, proxy_address) = Recorder::start().await;
    let (site, site_address) = Recorder::start().await;
    let outbound = Outbound::new();
    outbound.set_app_proxy(http(proxy_address));
    for scheme in ["http", "https"] {
        send(outbound.builder().unwrap(), site_address, scheme).await;
    }
    let port = site_address.port();
    assert_eq!(
        proxy.lines(),
        [
            format!("GET http://{SITE}:{port}/list.txt HTTP/1.1"),
            format!("CONNECT {SITE}:{port} HTTP/1.1"),
        ]
    );
    assert!(site.lines().is_empty(), "{:?}", site.lines());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_socks_proxy_set_no_client_is_made_and_nothing_is_sent() {
    let (proxy, proxy_address) = Recorder::start().await;
    let (site, _) = Recorder::start().await;
    let outbound = Outbound::new();
    outbound.set_app_proxy(socks(proxy_address));
    assert!(outbound.manual());
    assert_eq!(outbound.builder().err(), Some(Paused::SocksProxy));
    let site_url = url::Url::parse(&format!("https://{SITE}/")).unwrap();
    assert_eq!(
        outbound.builder_for(&site_url).err(),
        Some(Paused::SocksProxy)
    );
    let own = OwnClient::new(outbound, |builder| builder);
    assert_eq!(
        own.get().err(),
        Some(OwnClientError::Paused(Paused::SocksProxy))
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(proxy.lines().is_empty());
    assert!(site.lines().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_proxy_set_in_ro_the_client_is_reqwests_own() {
    let (site, site_address) = Recorder::start().await;
    let outbound = Outbound::new();
    assert!(!outbound.manual());
    if environment_proxy() {
        // reqwest's own client follows the environment's proxy here, as it
        // always has; there is no direct request to witness.
        assert!(outbound.builder().is_ok());
        return;
    }
    send(outbound.builder().unwrap(), site_address, "http").await;
    assert_eq!(site.lines(), [String::from("GET /list.txt HTTP/1.1")]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loopback_stays_on_this_device_under_a_proxy() {
    let (proxy, proxy_address) = Recorder::start().await;
    let (local, local_address) = Recorder::start().await;
    let outbound = Outbound::new();
    outbound.set_app_proxy(http(proxy_address));
    let client = outbound.builder().unwrap().build().unwrap();
    let _ = client
        .get(format!(
            "http://127.0.0.1:{}/v1/models",
            local_address.port()
        ))
        .send()
        .await;
    assert_eq!(local.lines(), [String::from("GET /v1/models HTTP/1.1")]);
    assert!(proxy.lines().is_empty());

    outbound.set_app_proxy(socks(proxy_address));
    let local_url =
        url::Url::parse(&format!("http://localhost:{}/", local_address.port())).unwrap();
    assert!(outbound.builder_for(&local_url).is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cached_client_follows_every_change_of_the_setting() {
    let (proxy, proxy_address) = Recorder::start().await;
    let (site, site_address) = Recorder::start().await;
    let outbound = Outbound::new();
    let own = OwnClient::new(outbound.clone(), move |builder| {
        builder.resolve(SITE, site_address)
    });
    let url = format!("http://{SITE}:{}/", site_address.port());
    let before = own.get().unwrap();
    outbound.set_app_proxy(http(proxy_address));
    let _ = own.get().unwrap().get(&url).send().await;
    assert_eq!(proxy.lines().len(), 1);
    outbound.set_app_proxy(socks(proxy_address));
    assert_eq!(
        own.get().err(),
        Some(OwnClientError::Paused(Paused::SocksProxy))
    );
    outbound.set_app_proxy(None);
    assert!(own.get().is_ok());
    drop(before);
    assert!(site.lines().len() <= 1, "{:?}", site.lines());
}

#[test]
fn a_library_that_takes_a_proxy_url_gets_one_only_for_http() {
    let outbound = Outbound::new();
    assert_eq!(outbound.manual_http_url(), Ok(None));
    outbound.set_app_proxy(ro_core::proxy::from_settings("http", "[::1]:3128"));
    assert_eq!(
        outbound.manual_http_url(),
        Ok(Some(String::from("http://[::1]:3128")))
    );
    outbound.set_app_proxy(ro_core::proxy::from_settings("socks5", "127.0.0.1:9050"));
    assert_eq!(outbound.manual_http_url(), Err(Paused::SocksProxy));
}

#[test]
fn a_tunnel_follows_the_same_rule_as_every_client() {
    let site = url::Url::parse("https://api.example.com/v1").unwrap();
    let local = url::Url::parse("https://localhost:8443/").unwrap();
    let http = |host: &str, port| Tunnel::Http {
        host: host.into(),
        port,
    };
    let system = || SystemProxy::Http {
        host: "system.example.com".into(),
        port: 8080,
    };
    let unasked = || -> SystemProxy { panic!("ro's own proxy wins") };
    let outbound = Outbound::new();
    assert_eq!(
        outbound.tunnel_with(&site, || SystemProxy::Off),
        Ok(Tunnel::Direct)
    );
    // On but unusable is not off: nothing is sent.
    assert_eq!(
        outbound.tunnel_with(&site, || SystemProxy::Unusable),
        Err(Paused::SystemProxy)
    );
    assert_eq!(
        outbound.tunnel_with(&local, || SystemProxy::Unusable),
        Ok(Tunnel::Direct)
    );
    assert_eq!(
        outbound.tunnel_with(&site, system),
        Ok(http("system.example.com", 8080))
    );
    assert_eq!(outbound.tunnel_with(&local, system), Ok(Tunnel::Direct));
    outbound.set_app_proxy(ro_core::proxy::from_settings("http", "[::1]:3128"));
    assert_eq!(outbound.tunnel_with(&site, unasked), Ok(http("::1", 3128)));
    assert_eq!(outbound.tunnel_with(&local, unasked), Ok(Tunnel::Direct));
    outbound.set_app_proxy(ro_core::proxy::from_settings("socks5", "127.0.0.1:9050"));
    assert_eq!(
        outbound.tunnel_with(&site, unasked),
        Err(Paused::SocksProxy)
    );
    outbound.set_app_proxy_unread();
    assert_eq!(
        outbound.tunnel_with(&site, unasked),
        Err(Paused::SettingUnread)
    );
}

#[test]
fn proxy_addresses_are_written_as_urls() {
    let v4 = ro_core::proxy::from_settings("http", "proxy.example.com:3128").unwrap();
    assert_eq!(proxy_url(&v4), "http://proxy.example.com:3128");
    let v6 = ro_core::proxy::from_settings("http", "[::1]:8080").unwrap();
    assert_eq!(proxy_url(&v6), "http://[::1]:8080");
}

#[test]
fn loopback_is_only_this_device() {
    for (url, loopback) in [
        ("http://localhost:11434/", true),
        ("http://LOCALHOST/", true),
        ("http://127.0.0.1:8080/", true),
        ("http://127.1.2.3/", true),
        ("http://[::1]:8080/", true),
        ("https://api.openai.com/", false),
        ("http://10.0.0.1/", false),
        ("http://localhost.example.com/", false),
        ("http://[::2]/", false),
    ] {
        assert_eq!(
            is_loopback(&url::Url::parse(url).unwrap()),
            loopback,
            "{url}"
        );
    }
}

#[test]
fn a_change_bumps_the_generation_and_the_same_value_does_not() {
    let outbound = Outbound::new();
    let first = outbound.read().generation;
    assert!(!outbound.set_app_proxy(None));
    assert_eq!(outbound.read().generation, first);
    let proxy = ro_core::proxy::from_settings("http", "proxy.example.com:3128");
    assert!(outbound.set_app_proxy(proxy.clone()));
    assert_eq!(outbound.read().generation, first + 1);
    assert!(!outbound.set_app_proxy(proxy));
    assert_eq!(outbound.read().generation, first + 1);
    assert!(outbound.set_app_proxy_unread());
    assert!(!outbound.set_app_proxy_unread());
    assert!(outbound.set_app_proxy(None));
}

#[test]
fn an_unread_setting_pauses_every_client_until_it_is_read() {
    let outbound = Outbound::new();
    let own = OwnClient::new(outbound.clone(), |builder| builder);
    assert!(own.get().is_ok());
    outbound.set_app_proxy_unread();
    assert!(outbound.manual());
    assert_eq!(outbound.builder().err(), Some(Paused::SettingUnread));
    assert_eq!(outbound.manual_http_url(), Err(Paused::SettingUnread));
    let site = url::Url::parse("https://example.com/").unwrap();
    assert_eq!(
        outbound.builder_for(&site).err(),
        Some(Paused::SettingUnread)
    );
    // The client cached before is never handed out again.
    assert_eq!(
        own.get().err(),
        Some(OwnClientError::Paused(Paused::SettingUnread))
    );
    // This device is never paused: nothing leaves it.
    let local = url::Url::parse("http://127.0.0.1:11434/").unwrap();
    assert!(outbound.builder_for(&local).is_ok());
    // Read at last: no proxy set in ro.
    outbound.set_app_proxy(None);
    assert!(!outbound.manual());
    assert!(outbound.builder().is_ok());
    assert!(own.get().is_ok());
}

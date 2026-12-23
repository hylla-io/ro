//! The one way ro builds an HTTP client for its own requests: filter
//! lists, AI calls, search suggestions, updates and the like. Web pages
//! follow the person's proxy setting in the engine; this follows the same
//! setting for everything ro sends itself.
//!
//! - No proxy set in ro: the client is reqwest's own, which follows the
//!   system proxy and the proxy environment variables, as before.
//! - An HTTP proxy set in ro: every request goes through it, and the system
//!   and environment proxies are ignored. Loopback addresses stay on this
//!   device; they never leave it, so they never reach a proxy either.
//! - A SOCKS proxy set in ro: this client cannot carry SOCKS, so no client is
//!   made and nothing is sent. The caller gets [`Paused`] and says so.
//! - The stored setting could not be read: any proxy may be set, so nothing
//!   is sent until it is read ([`Outbound::set_app_proxy_unread`]).
//!
//! Clients that must connect directly because they check every address they
//! reach (the public reader, site icons, public pictures) do not use this;
//! they refuse to run while any proxy is in use.

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use ro_core::proxy::{ProxyKind, ProxyServer};

/// Why ro's own request was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paused {
    /// The person set a SOCKS proxy, which ro's own requests cannot use yet.
    SocksProxy,
    /// The stored proxy setting could not be read yet, so ro cannot tell
    /// which route the person chose.
    SettingUnread,
}

impl fmt::Display for Paused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Paused::SocksProxy => formatter.write_str("paused while a SOCKS proxy is set"),
            Paused::SettingUnread => {
                formatter.write_str("paused until the proxy setting can be read")
            }
        }
    }
}

impl std::error::Error for Paused {}

#[derive(Default)]
struct State {
    manual: Option<ProxyServer>,
    /// The stored setting could not be read; nothing is sent until it is.
    unread: bool,
    generation: u64,
}

/// The person's proxy setting as it applies to ro's own requests. Cheap to
/// clone; clones share one setting.
#[derive(Clone, Default)]
pub struct Outbound {
    state: Arc<RwLock<State>>,
}

impl fmt::Debug for Outbound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Outbound")
            .field("manual", &self.manual())
            .finish()
    }
}

static APP: OnceLock<Outbound> = OnceLock::new();

/// Hosts that stay on this device and so never go through a proxy.
const LOOPBACK: &str = "localhost,127.0.0.1,::1";

impl Outbound {
    /// A setting of its own with no proxy set, for tests and tools.
    pub fn new() -> Self {
        Self::default()
    }

    /// The app's one setting. The shell reports the stored setting before
    /// anything is sent, and every change after.
    pub fn app() -> Self {
        APP.get_or_init(Self::default).clone()
    }

    /// The proxy the person chose in ro, or `None` for the system's.
    pub fn set_app_proxy(&self, proxy: Option<ProxyServer>) {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        if state.manual != proxy || state.unread {
            state.manual = proxy;
            state.unread = false;
            state.generation = state.generation.wrapping_add(1);
        }
    }

    /// The stored setting could not be read: ro's own requests stay paused
    /// until [`Outbound::set_app_proxy`] reports what it says.
    pub fn set_app_proxy_unread(&self) {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        if !state.unread {
            state.manual = None;
            state.unread = true;
            state.generation = state.generation.wrapping_add(1);
        }
    }

    /// Whether a proxy may be in use through ro: one is set, of any kind, or
    /// the setting is not read yet.
    pub fn manual(&self) -> bool {
        let state = self.read();
        state.unread || state.manual.is_some()
    }

    fn read(&self) -> Route {
        let state = self
            .state
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        Route {
            manual: state.manual.clone(),
            unread: state.unread,
            generation: state.generation,
        }
    }

    /// A client builder for one of ro's own requests, with the person's
    /// proxy applied, or [`Paused`] when it cannot be honoured.
    pub fn builder(&self) -> Result<reqwest::ClientBuilder, Paused> {
        self.read().builder()
    }

    /// The person's HTTP proxy as a URL, for a client made by a library
    /// that takes a proxy URL: `None` when no proxy is set in ro (the
    /// library's own system proxy rules apply), [`Paused`] for SOCKS.
    pub fn manual_http_url(&self) -> Result<Option<String>, Paused> {
        let route = self.read();
        if route.unread {
            return Err(Paused::SettingUnread);
        }
        match route.manual {
            None => Ok(None),
            Some(server) if server.kind == ProxyKind::Http => Ok(Some(proxy_url(&server))),
            Some(_) => Err(Paused::SocksProxy),
        }
    }

    /// A client builder for requests to this device only (a local model, a
    /// loopback server). It never uses a proxy and is never paused; the
    /// caller must only send it to a loopback address.
    pub fn loopback() -> reqwest::ClientBuilder {
        reqwest::Client::builder().no_proxy()
    }

    /// The builder for one URL: [`Outbound::loopback`] when its host is a
    /// loopback name or address, else [`Outbound::builder`].
    pub fn builder_for(&self, url: &url::Url) -> Result<reqwest::ClientBuilder, Paused> {
        if is_loopback(url) {
            Ok(Self::loopback())
        } else {
            self.builder()
        }
    }
}

/// The setting as one reader saw it.
struct Route {
    manual: Option<ProxyServer>,
    unread: bool,
    generation: u64,
}

impl Route {
    fn builder(&self) -> Result<reqwest::ClientBuilder, Paused> {
        if self.unread {
            return Err(Paused::SettingUnread);
        }
        builder_for(self.manual.as_ref())
    }
}

/// Whether `url` names this device: `localhost` or a loopback address.
pub fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

fn proxy_url(server: &ProxyServer) -> String {
    if server.host.contains(':') {
        format!("http://[{}]:{}", server.host, server.port)
    } else {
        format!("http://{}:{}", server.host, server.port)
    }
}

fn builder_for(manual: Option<&ProxyServer>) -> Result<reqwest::ClientBuilder, Paused> {
    let builder = reqwest::Client::builder();
    match manual {
        None => Ok(builder),
        Some(
            server @ ProxyServer {
                kind: ProxyKind::Http,
                ..
            },
        ) => {
            // The address was checked when it was saved; a proxy reqwest
            // still refuses is never replaced by a direct connection.
            let proxy = reqwest::Proxy::all(proxy_url(server))
                .map_err(|_| Paused::SocksProxy)?
                .no_proxy(reqwest::NoProxy::from_string(LOOPBACK));
            Ok(builder.proxy(proxy))
        }
        Some(ProxyServer {
            kind: ProxyKind::Socks5,
            ..
        }) => Err(Paused::SocksProxy),
    }
}

/// Why [`OwnClient::get`] gave no client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnClientError {
    Paused(Paused),
    /// reqwest could not build the client (its TLS setup failed).
    Build,
}

impl From<Paused> for OwnClientError {
    fn from(paused: Paused) -> Self {
        OwnClientError::Paused(paused)
    }
}

type Configure = dyn Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync;

/// One long-lived client of ro's own, built through [`Outbound`] and built
/// again whenever the setting changes, so a cached client never outlives the
/// setting it was made for.
pub struct OwnClient {
    outbound: Outbound,
    configure: Box<Configure>,
    cached: Mutex<Option<(u64, reqwest::Client)>>,
}

impl fmt::Debug for OwnClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwnClient")
            .field("outbound", &self.outbound)
            .finish_non_exhaustive()
    }
}

impl OwnClient {
    /// `configure` adds the caller's timeouts, redirects and headers; it
    /// must not change the proxy.
    pub fn new(
        outbound: Outbound,
        configure: impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync + 'static,
    ) -> Self {
        Self {
            outbound,
            configure: Box::new(configure),
            cached: Mutex::new(None),
        }
    }

    /// The client for the setting in force now.
    pub fn get(&self) -> Result<reqwest::Client, OwnClientError> {
        let route = self.outbound.read();
        let generation = route.generation;
        let mut cached = self
            .cached
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some((built, client)) = cached.as_ref() {
            if *built == generation {
                return Ok(client.clone());
            }
        }
        // Drop the old client first: it must not be used again.
        *cached = None;
        let client = (self.configure)(route.builder()?)
            .build()
            .map_err(|_| OwnClientError::Build)?;
        *cached = Some((generation, client.clone()));
        Ok(client)
    }
}

#[cfg(test)]
mod tests;

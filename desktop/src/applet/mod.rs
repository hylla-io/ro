//! Applets on the Mac: a web app the person pairs (such as the study app
//! Lära) runs from a copy kept here, keeps its notes in a local change log
//! and syncs them with its own server over Tailscale HTTPS. The logic is the
//! shared `ro-applet` crate, the same one iPhone and iPad use; this
//! module is the Mac glue.
//!
//! - [`rules`]: plain data, tested on any host: input bounds, the view rect,
//!   and which applet view shows.
//! - `hub` (macOS): the paired applets, their stores and copies, the ordered
//!   door-call thread, the sync thread, pairing and removal.
//! - `view` (macOS): one raw WKWebView per opened applet, a child of the main
//!   window, serving `applet://<name>/` and nothing else.
//! - `routed` (macOS): a view that is on the person's proxy route; only such
//!   a view is kept or loaded.
//! - `door` (macOS): the page's `window.appletHost` message handler.
//! - `keychain` (macOS): the keys of outside AI connections.
//! - [`stage`]: plain data, tested on any host: the applet left open and
//!   its stage, kept across launches in the applet folder.
//! - `menu` (macOS): "Back to Browser" in View while an applet shows, and
//!   "Switch Between Applets and Page" while applets stand beside the pages.
//! - `upload` (macOS): the native open panel for a file input in an
//!   applet's page; the page gets only the files the person picked.
//! - `opened` (macOS): a pairing link opened from another app, or one that
//!   launched ro, goes to the same pairing question as a pasted one.
//!
//! An open applet takes the whole window under the chrome's band: the shell
//! takes every page off the stage (`ro_app`'s applet stage) and the
//! applet's view has the keyboard until the person goes back. Or up to three
//! stand in panes around the pages: the shell splits the content region,
//! tells the desktop where each applet goes, and the chrome draws each
//! applet's bar and divider around it.
//!
//! Every command answers only the main window's chrome. Off macOS each one
//! says applets are not available here.

// Only the Mac hosts applets so far: off macOS the rules have tests but no caller.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod rules;
#[cfg(any(target_os = "macos", test))]
mod stage;

#[cfg(target_os = "macos")]
mod door;
#[cfg(target_os = "macos")]
mod hub;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod opened;
#[cfg(all(target_os = "macos", feature = "applet-qa"))]
mod qa;
#[cfg(target_os = "macos")]
mod routed;
#[cfg(target_os = "macos")]
mod upload;
#[cfg(target_os = "macos")]
mod view;

use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
use tauri::Manager;
use tauri::WebviewWindow;

use super::{authorize, CallerPolicy};
pub(crate) use rules::{AppletEdge, AppletLook, AppletRect};

/// What a command says off macOS.
#[cfg(not(target_os = "macos"))]
const NOT_HERE: &str = "applets are not available on this computer yet";

/// Starts the applet host: its stores live in `<data_dir>/applets`.
#[cfg(target_os = "macos")]
pub(crate) fn start(app: &tauri::AppHandle, data_dir: &std::path::Path) {
    hub::start(app, data_dir);
    menu::listen(app);
    #[cfg(feature = "applet-qa")]
    qa::start(app);
}

/// The person's proxy setting is another one now: streamed outside answers
/// on the old route end, and every open view takes the new one and loads its
/// page again.
#[cfg(target_os = "macos")]
pub(crate) fn proxy_changed(app: &tauri::AppHandle) {
    hub::end_streams(app);
    view::follow_proxy(app);
}

/// The route an applet's view made now gets, from the app's own setting.
#[cfg(all(target_os = "macos", test))]
pub(crate) fn route_of_a_new_view() -> Option<ro_core::proxy::ProxyServer> {
    use routed::tests::{FakeView, Seen};
    let outbound = ro_public_fetch::outbound::Outbound::app();
    let view = routed::Routed::new(FakeView::default(), &outbound).unwrap();
    let seen = view.seen.borrow().clone();
    match seen.as_slice() {
        [Seen::Route(proxy)] => proxy.clone(),
        other => panic!("not routed once: {other:?}"),
    }
}

/// Takes applet pairing links out of `urls` opened from outside the
/// chrome: each goes to the pairing question. The rest open as before.
#[cfg(target_os = "macos")]
pub(crate) fn take_pair_links(
    app: &tauri::AppHandle,
    urls: impl IntoIterator<Item = String>,
) -> Vec<String> {
    opened::take(app, urls)
}

/// Takes a pairing link the person clicked in a page to the pairing
/// question, through the same gate and queue as a link opened from another
/// app. It never opens as a page.
#[cfg(target_os = "macos")]
pub(crate) fn take_page_pair_link(app: &tauri::AppHandle, link: &ro_core::navigation::PairingLink) {
    let rest = opened::take(app, [link.as_str().to_owned()]);
    if !rest.is_empty() {
        // The link holds a secret: it is never printed.
        eprintln!("applet: a pairing link clicked in a page was not one the pairing question reads; it was dropped");
        debug_assert!(false, "the engine and the host disagree on a pairing link");
    }
}

/// One paired applet as Settings shows it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AppletSummary {
    pub(crate) name: String,
    /// The applet server's name and port, as a person reads it.
    pub(crate) server: String,
    /// When the last sync round finished, in Unix milliseconds.
    #[specta(type = Option<f64>)]
    pub(crate) last_sync_at: Option<u64>,
    pub(crate) last_error: Option<String>,
    /// Notes and files made here that the server has not taken yet.
    pub(crate) pending_entries: u32,
    pub(crate) pending_blobs: u32,
    pub(crate) syncing: bool,
    /// A copy of the applet is on this Mac, so it opens offline.
    pub(crate) ready: bool,
    /// It showed when ro last closed, or shows now: the chrome opens
    /// it again as it starts.
    #[serde(default)]
    #[specta(optional)]
    pub(crate) resume: bool,
    /// Where it stood among the applets to open again, the outermost pane
    /// first: the chrome opens them in this order.
    #[serde(default)]
    #[specta(optional)]
    pub(crate) resume_at: Option<u32>,
    /// When it opens again as it starts: the edge of the pages it stands
    /// at. Left out: the whole window.
    #[serde(default)]
    #[specta(optional)]
    pub(crate) beside: Option<AppletEdge>,
    /// The mark the person chose for it on this Mac, kept beside its
    /// pairing; left out: none was chosen.
    #[serde(default)]
    #[specta(optional)]
    pub(crate) look: Option<AppletLook>,
    /// Names the applet's own icon in the copy in place, and changes when a
    /// sync puts a copy with another icon in place: the chrome asks for
    /// the icon again (`applet_icon`) only then. Left out: the copy has
    /// no icon, or there is no copy yet.
    #[serde(default)]
    #[specta(optional)]
    pub(crate) icon_key: Option<String>,
}

/// Where one applet beside the pages stands, as the chrome draws around
/// it: CSS px from the main window's top left.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq)]
pub(crate) struct AppletPaneView {
    pub(crate) name: String,
    pub(crate) edge: AppletEdge,
    /// The bar over the applet: its name and stage controls.
    pub(crate) bar: AppletRect,
    /// The applet's page, under the bar.
    pub(crate) view: AppletRect,
    /// The gap between the applet and the rest, drawn as a divider. Null
    /// while the window is too small for every pane: this applet then
    /// takes the whole content region and the pages wait off the stage.
    pub(crate) divider: Option<AppletRect>,
    /// The applet's share of the region its pane splits, as kept, from 0.2
    /// to 0.8.
    pub(crate) ratio: f64,
    /// The share its pane shows now, after each part's least size: what
    /// the divider reads out. 1 with no divider.
    pub(crate) share: f64,
    /// The other edges this applet can move to with every pane still
    /// fitting, in the order Move steps through them; empty when none, and
    /// with no divider.
    pub(crate) moves: Vec<AppletEdge>,
}

/// Where every applet beside the pages stands, as the chrome draws around
/// them.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq)]
pub(crate) struct AppletStageView {
    /// Each applet that shows, in focus order (the layout's own order).
    pub(crate) panes: Vec<AppletPaneView>,
    /// The page area, or null while one applet takes the whole region.
    pub(crate) pages: Option<AppletRect>,
    /// Focus order through the layout, as F6 moves: applet names, null for
    /// the pages.
    pub(crate) order: Vec<Option<String>>,
    /// The edges one more applet fits at beside the pages now; empty when
    /// three stand or the window has no room for another.
    pub(crate) offers: Vec<AppletEdge>,
}

/// Where the applets that show stand now.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AppletPlace {
    /// No applet shows.
    None,
    /// One holds the whole window under the band.
    Whole,
    /// They stand beside the pages; `view` is where, once the shell has
    /// laid them out.
    Beside { view: Option<AppletStageView> },
}

/// Today's use of one outside connection on this Mac, against its caps.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AppletUsage {
    #[specta(type = f64)]
    pub(crate) tokens_today: u64,
    #[specta(type = f64)]
    pub(crate) requests_today: u64,
    /// 0: no cap.
    #[specta(type = f64)]
    pub(crate) token_cap: u64,
    /// 0: no cap.
    #[specta(type = f64)]
    pub(crate) request_cap: u64,
    /// When both counts go back to 0: the next local midnight, in Unix
    /// milliseconds.
    #[specta(type = f64)]
    pub(crate) resets_at: u64,
}

/// One outside AI connection as Settings shows it: never its key.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct AppletConnection {
    pub(crate) name: String,
    /// The https address and path prefix, such as https://api.openai.com/v1.
    pub(crate) base: String,
    /// Tokens a day; 0: no cap.
    #[specta(type = f64)]
    pub(crate) token_cap: u64,
    /// Requests a day; 0: no cap.
    #[specta(type = f64)]
    pub(crate) request_cap: u64,
    /// Today's use on this Mac, when it was read.
    pub(crate) usage: Option<AppletUsage>,
}

/// How a pasted pairing link ended.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AppletPairing {
    /// The person confirmed and the applet is kept; `message` says so.
    Paired { message: String },
    /// The person said no in the native dialog.
    Cancelled,
    /// The link or the pairing was refused; `message` says why.
    Refused { message: String },
}

/// The answer of a command that changes one applet.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AppletDone {
    Done,
    Refused { message: String },
}

/// One applet after a sync the person asked for.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AppletSynced {
    Synced { applet: AppletSummary },
    Refused { message: String },
}

/// An applet's outside AI connections after a read or a change.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AppletConnections {
    List { connections: Vec<AppletConnection> },
    Refused { message: String },
}

fn refused_done(message: impl Into<String>) -> AppletDone {
    AppletDone::Refused {
        message: message.into(),
    }
}

fn refused_connections(message: impl Into<String>) -> AppletConnections {
    AppletConnections::Refused {
        message: message.into(),
    }
}

/// The paired applets.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applets_list(caller: WebviewWindow) -> Vec<AppletSummary> {
    if !authorize(&caller, CallerPolicy::Main, "applets_list") {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || hub::list(&app))
            .await
            .unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

/// A link pasted in Settings: checked, then a native dialog asks the person
/// to confirm before anything is kept.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_pair(caller: WebviewWindow, link: String) -> AppletPairing {
    if !authorize(&caller, CallerPolicy::Main, "applet_pair") {
        return AppletPairing::Refused {
            message: rules::REFUSED.into(),
        };
    }
    if let Err(message) = rules::check_link(&link) {
        return AppletPairing::Refused { message };
    }
    #[cfg(target_os = "macos")]
    {
        hub::pair_pasted(&caller, link.trim(), hub::LinkFrom::Pasted).await
    }
    #[cfg(not(target_os = "macos"))]
    AppletPairing::Refused {
        message: NOT_HERE.into(),
    }
}

/// One sync round now; entries the server refused go again.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_sync_now(caller: WebviewWindow, name: String) -> AppletSynced {
    if !authorize(&caller, CallerPolicy::Main, "applet_sync_now") {
        return AppletSynced::Refused {
            message: rules::REFUSED.into(),
        };
    }
    if let Err(message) = rules::check_name(&name) {
        return AppletSynced::Refused { message };
    }
    #[cfg(target_os = "macos")]
    {
        hub::sync_now(caller.app_handle(), name).await
    }
    #[cfg(not(target_os = "macos"))]
    AppletSynced::Refused {
        message: NOT_HERE.into(),
    }
}

/// Shows applet `name` and gives it keyboard focus. With `beside` left
/// out it holds the whole window over `rect` (CSS px from the window's top
/// left), every other applet leaves and every page leaves the stage; with
/// `beside` it stands in a pane at that edge of the pages, where the shell
/// lays it out, beside up to two other applets. An applet that stands
/// already only changes its stage. Its view is made once
/// and kept while hidden, so the page keeps its state. `from_page`: the
/// keyboard was in a page, so it goes back there when the person leaves;
/// otherwise it goes back to the chrome. `restoring`: the chrome reopens
/// the stage kept at the last launch, so the kept stage is not rewritten:
/// an applet that no longer fits is still there for the next launch.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_open(
    caller: WebviewWindow,
    name: String,
    rect: AppletRect,
    from_page: bool,
    beside: Option<AppletEdge>,
    restoring: Option<bool>,
) -> AppletDone {
    if !authorize(&caller, CallerPolicy::Main, "applet_open") {
        return refused_done(rules::REFUSED);
    }
    if let Err(message) = rules::check_name(&name) {
        return refused_done(message);
    }
    #[cfg(target_os = "macos")]
    {
        view::open(
            &caller,
            name,
            rect,
            from_page,
            beside,
            restoring == Some(true),
        )
        .await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (rect, from_page, beside, restoring);
        refused_done(NOT_HERE)
    }
}

/// Moves the applet that holds the whole window to `rect`. Beside the
/// pages, `name` names the applet whose divider the person moves and
/// `rect`'s top left is where they ask the divider's middle to be: the
/// shell keeps the share within bounds and lays every part out. Answers
/// where the applets stand as far as is known now.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_set_rect(
    caller: WebviewWindow,
    rect: AppletRect,
    name: Option<String>,
) -> AppletPlace {
    if !authorize(&caller, CallerPolicy::Main, "applet_set_rect") {
        return AppletPlace::None;
    }
    if let Some(Err(_)) = name.as_deref().map(rules::check_name) {
        return AppletPlace::None;
    }
    #[cfg(target_os = "macos")]
    {
        view::set_rect(&caller, rect, name).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (rect, name);
        AppletPlace::None
    }
}

/// Hides every applet that shows, or only `name` beside the pages, puts
/// the pages back where they were and gives the keyboard back. The views
/// stay, so an applet opens again as it was. When the last one goes the
/// chrome hears `applet.left` as a UI command, as it does when the person
/// leaves by the menu.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_leave(caller: WebviewWindow, name: Option<String>) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "applet_leave") {
        return false;
    }
    if let Some(Err(_)) = name.as_deref().map(rules::check_name) {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        match name {
            Some(name) => view::close(caller.app_handle(), name).await,
            None => view::leave(caller.app_handle()).await,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = name;
        false
    }
}

/// Removes applet `name`, every file it kept here and the keys of its
/// outside connections. The chrome asks first.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_remove(caller: WebviewWindow, name: String) -> AppletDone {
    if !authorize(&caller, CallerPolicy::Main, "applet_remove") {
        return refused_done(rules::REFUSED);
    }
    if let Err(message) = rules::check_name(&name) {
        return refused_done(message);
    }
    #[cfg(target_os = "macos")]
    {
        hub::remove(caller.app_handle(), name).await
    }
    #[cfg(not(target_os = "macos"))]
    refused_done(NOT_HERE)
}

/// Applet `name`'s own icon, from the copy kept on this Mac, as a
/// `data:` URL of a PNG or an SVG for an image; null when it has none.
/// The chrome never loads `applet://` itself.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_icon(caller: WebviewWindow, name: String) -> Option<String> {
    if !authorize(&caller, CallerPolicy::Main, "applet_icon") || rules::check_name(&name).is_err() {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || hub::icon(&app, &name))
            .await
            .ok()
            .flatten()
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// Keeps the mark the person chose for applet `name` on this Mac, beside
/// its pairing; null, or no mark in the first hue, goes back to the
/// applet's own icon.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_set_look(
    caller: WebviewWindow,
    name: String,
    look: Option<AppletLook>,
) -> AppletDone {
    if !authorize(&caller, CallerPolicy::Main, "applet_set_look") {
        return refused_done(rules::REFUSED);
    }
    if let Err(message) = rules::check_name(&name) {
        return refused_done(message);
    }
    if let Some(Err(message)) = look.as_ref().map(rules::check_look) {
        return refused_done(message);
    }
    let look = look.filter(AppletLook::chooses);
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || hub::set_look(&app, &name, look))
            .await
            .unwrap_or_else(|_| refused_done(rules::FAILED))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = look;
        refused_done(NOT_HERE)
    }
}

/// Applet `name`'s outside AI connections: names and bases, never a key.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_connections_list(
    caller: WebviewWindow,
    name: String,
) -> AppletConnections {
    if !authorize(&caller, CallerPolicy::Main, "applet_connections_list") {
        return refused_connections(rules::REFUSED);
    }
    if let Err(message) = rules::check_name(&name) {
        return refused_connections(message);
    }
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        blocking_connections(move || hub::connections_list(&app, &name)).await
    }
    #[cfg(not(target_os = "macos"))]
    refused_connections(NOT_HERE)
}

/// Adds or changes connection `name` of `applet`. `key` may be left out to
/// keep the present one, unless the server changes. `token_cap` and
/// `request_cap` (a day; 0: no cap) left out keep the present ones, or the
/// defaults for a new connection.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_connection_save(
    caller: WebviewWindow,
    applet: String,
    name: String,
    base: String,
    key: Option<String>,
    token_cap: Option<f64>,
    request_cap: Option<f64>,
) -> AppletConnections {
    if !authorize(&caller, CallerPolicy::Main, "applet_connection_save") {
        return refused_connections(rules::REFUSED);
    }
    if let Err(message) = rules::check_connection(&applet, &name, &base, key.as_deref()) {
        return refused_connections(message);
    }
    let caps = rules::check_cap(token_cap, rules::MAX_TOKEN_CAP).and_then(|tokens| {
        Ok((
            tokens,
            rules::check_cap(request_cap, rules::MAX_REQUEST_CAP)?,
        ))
    });
    let (token_cap, request_cap) = match caps {
        Ok(caps) => caps,
        Err(message) => return refused_connections(message),
    };
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        blocking_connections(move || {
            hub::connection_save(
                &app,
                &applet,
                &name,
                &base,
                key.as_deref(),
                (token_cap, request_cap),
            )
        })
        .await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (base, key, token_cap, request_cap);
        refused_connections(NOT_HERE)
    }
}

/// Removes connection `name` of `applet` and its key.
#[tauri::command]
#[specta::specta]
pub(crate) async fn applet_connection_remove(
    caller: WebviewWindow,
    applet: String,
    name: String,
) -> AppletConnections {
    if !authorize(&caller, CallerPolicy::Main, "applet_connection_remove") {
        return refused_connections(rules::REFUSED);
    }
    if let Err(message) = rules::check_name(&applet).and_then(|()| rules::check_short(&name)) {
        return refused_connections(message);
    }
    #[cfg(target_os = "macos")]
    {
        let app = caller.app_handle().clone();
        blocking_connections(move || hub::connection_remove(&app, &applet, &name)).await
    }
    #[cfg(not(target_os = "macos"))]
    refused_connections(NOT_HERE)
}

/// Runs a connections change off the async runtime: the Keychain can wait.
#[cfg(target_os = "macos")]
async fn blocking_connections(
    work: impl FnOnce() -> Result<Vec<AppletConnection>, String> + Send + 'static,
) -> AppletConnections {
    match tauri::async_runtime::spawn_blocking(work).await {
        Ok(Ok(connections)) => AppletConnections::List { connections },
        Ok(Err(message)) => refused_connections(message),
        Err(_) => refused_connections(rules::FAILED),
    }
}

#[cfg(feature = "agentic-browser")]
mod agent_context;
#[cfg(feature = "agentic-browser")]
mod agent_history;
#[cfg(feature = "agentic-browser-qa")]
pub(crate) mod agentic_liveness_probe;
#[cfg(feature = "agentic-browser-qa")]
pub(crate) mod profile_seed_probe;
#[cfg(any(feature = "blocker-bench", feature = "qa-window-capture"))]
pub mod qa_capture;
#[cfg(feature = "agentic-browser")]
pub(crate) use agent_history::AgentHistoryBackTicket;
#[cfg(all(
    feature = "native-agentic-semantic-probe",
    feature = "agentic-browser-qa"
))]
pub(crate) mod agentic_decision_probe;
#[cfg(feature = "native-agentic-foreground-probe")]
pub(crate) mod agentic_foreground_driver;
#[cfg(feature = "native-agentic-foreground-probe")]
mod agentic_foreground_probe;
#[cfg(feature = "native-agentic-input-probe")]
mod agentic_input_probe;
#[cfg(feature = "native-agentic-work-resource-probe")]
pub(crate) mod agentic_resource_composition_probe;
#[cfg(feature = "native-agentic-work-resource-probe")]
pub(crate) mod agentic_resource_driver;
#[cfg(feature = "native-agentic-semantic-probe")]
mod agentic_semantic_probe;
#[cfg(feature = "native-agentic-foreground-probe")]
pub(crate) use agentic_foreground_probe::ForegroundRenderingLease;
mod apps;
mod automatic_pip;
#[cfg(feature = "agentic-browser")]
pub(crate) mod browse_reader;
pub(crate) mod browsing_data;
#[cfg(feature = "agentic-browser")]
pub(crate) mod page_glow;
#[cfg(feature = "page-reader-probe")]
mod page_reader_probe;
#[cfg(feature = "page-reader-probe")]
pub(crate) use page_reader_probe::run as run_page_reader_probe;
pub(crate) mod audio;
pub(crate) mod capture;
pub(crate) mod fullscreen;
pub(crate) use automatic_pip::{after_document_fullscreen, automatic_pip};
pub(crate) use fullscreen::{exit as exit_fullscreen, state as fullscreen_state};
pub(crate) mod address_fill;
pub(crate) mod autofill;
pub(crate) mod autofill_chip;
pub(crate) mod autofill_next;
pub(crate) mod contacts;
mod content_filter;
mod credentials;
mod find;
mod location;
mod native;
mod navigation;
pub(crate) mod page_save;
pub mod private_api;
pub(crate) mod proxy;
pub(crate) use apps::{external_app_name, open_external_app};
mod paint;
pub(crate) use paint::{PageSnapshot, PaintCover};
mod session_state;
pub(crate) use session_state::{SessionCaptureRefusal, SessionState};
#[cfg(feature = "agentic-browser")]
mod semantic_action;
#[cfg(feature = "agentic-browser")]
mod semantic_runtime;
#[cfg(feature = "agentic-browser")]
mod semantic_screenshot;
#[cfg(feature = "agentic-browser")]
pub(crate) use semantic_screenshot::capture_work_frame;
#[cfg(any(feature = "agentic-browser", feature = "native-agentic-input-probe"))]
mod passive_page;
#[cfg(feature = "agentic-browser")]
mod work_human_presentation;
#[cfg(feature = "agentic-browser")]
mod work_observation_presentation;
#[cfg(feature = "agentic-browser")]
pub(crate) use work_human_presentation::WorkHumanPresentation;
#[cfg(feature = "native-agentic-work-resource-probe")]
pub(crate) use work_observation_presentation::retained_page_hidden;
#[cfg(feature = "agentic-browser")]
pub(crate) use work_observation_presentation::{PresentationState, WorkObservationPresentation};
mod pointer_cover;
mod stage;
pub(crate) mod store_button;
mod webext_action_icon;

pub(crate) use find::{find, FindReport, FindSession};
pub(crate) use webext_action_icon::rasterize_action_icon;

#[cfg(feature = "agentic-browser")]
pub(crate) use content_filter::install_on_view as install_content_policy_on_view;
pub(crate) use content_filter::{
    compile as compile_content_policy, content_policy_digest, enumerate_content_policy_cache,
    install_scoped_on_view as install_scoped_content_policy_on_view,
    remove_content_policy_cache_identifier, same_policy as same_content_policy,
    ContentPolicyCacheMaintenanceCancellation, ContentPolicyCachePage,
    ContentPolicyCompilationCancellation, ContentPolicyRegistration, NativeContentPolicy,
};
pub use credentials::{
    passkey_authorization_state, request_passkey_authorization,
    MacosPasskeyAuthorizationRequestFailure, MacosPasskeyAuthorizationState,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use std::{cell::Cell, rc::Rc};

#[cfg(feature = "agentic-browser")]
pub(crate) use agent_context::{
    build_owned_agent_view, build_owned_work_view, clear_work_data_store, work_data_store,
    AgentNavigationCommit, AgentNavigationTerminal, AgentOwnedView, AgentOwnedViewCallbacks,
    AgentOwnedViewConstructionError,
};
#[cfg(feature = "native-agentic-input-probe")]
pub(crate) use agentic_input_probe::run as run_agentic_input_matrix;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run as run_agentic_semantic_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_history_runtime as run_agentic_history_runtime_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_model_click as run_agentic_semantic_model_click_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_model_public_fill as run_agentic_semantic_model_public_fill_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_model_two_action as run_agentic_semantic_model_two_action_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_model_workflow as run_agentic_semantic_model_workflow_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_rendering as run_agentic_rendering_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_rendering_opportunity as run_agentic_rendering_opportunity_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_rendering_presented as run_agentic_rendering_presented_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_work_actor as run_agentic_work_actor_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_work_application as run_agentic_work_application_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) use agentic_semantic_probe::run_work_application_with_events as run_work_application_with_events_probe;
#[cfg(feature = "native-agentic-semantic-probe")]
pub use agentic_semantic_probe::MacosAgenticHistoryRuntimeProbeReport;
#[cfg(feature = "native-agentic-semantic-probe")]
pub use agentic_semantic_probe::MacosAgenticRenderingProbeReport;
#[cfg(feature = "native-agentic-semantic-probe")]
pub use agentic_semantic_probe::{
    MacosAgenticPresentedRenderingFailure, MacosAgenticPresentedRenderingReport,
};
#[cfg(feature = "native-agentic-semantic-probe")]
pub use agentic_semantic_probe::{MacosAgenticRenderingOpportunityReport, RenderingOpportunity};
#[cfg(feature = "native-agentic-semantic-probe")]
pub use agentic_semantic_probe::{
    MacosAgenticSemanticModelActionTerminal, MacosAgenticSemanticModelClickTerminal,
    MacosAgenticSemanticProbeAuthority, MacosAgenticSemanticTwoActionScenario,
};

use dispatch2::DispatchObject as _;

pub(crate) use location::blocked_by_system as location_blocked_by_system;
pub(crate) use native::permission_owner_is_focused;
#[cfg(feature = "native-page-permission-probes")]
pub(crate) use native::run_page_permission_probe;
#[cfg(feature = "native-isolation-probes")]
pub(crate) use native::run_principal_isolation_probe;
pub(crate) use native::set_warm_spare_layout;
pub(crate) use native::webkit as native_webview;
pub use native::{
    add_user_script, configure, go_to_history_entry, history_session, query_document_playback,
    reload_ignoring_cache, set_media_suspended, stop_loading, user_script_refusal,
    user_style_refusal,
};
pub(crate) use native::{ask_web_process, end_web_process};
pub(crate) use native::{
    background_preferences_key, native_discard_idle, page_footprint, set_background_suspension,
};
pub use navigation::NavigationObserver;
use objc2::rc::Retained;
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
pub use stage::{home_window, ContentStage};
pub type InstalledNavigationObserver = objc2::rc::Retained<NavigationObserver>;

pub(crate) struct ContentPolicyTimeout {
    source: dispatch2::DispatchRetained<dispatch2::DispatchSource>,
}

impl ContentPolicyTimeout {
    pub(crate) fn cancel(self) {
        drop(self);
    }
}

impl Drop for ContentPolicyTimeout {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

pub(crate) fn schedule_content_policy_timeout(
    duration: Duration,
    callback: impl FnOnce() + Send + 'static,
) -> Option<ContentPolicyTimeout> {
    schedule_timeout(duration, 100_000_000, callback)
}

pub(crate) fn schedule_presentation_timeout(
    duration: Duration,
    callback: impl FnOnce() + Send + 'static,
) -> Option<ContentPolicyTimeout> {
    schedule_timeout(duration, 5_000_000, callback)
}

fn schedule_timeout(
    duration: Duration,
    leeway_ns: u64,
    callback: impl FnOnce() + Send + 'static,
) -> Option<ContentPolicyTimeout> {
    let Ok(deadline) = dispatch2::DispatchTime::try_from(duration) else {
        return None;
    };
    let timer_type = std::ptr::addr_of!(dispatch2::_dispatch_source_type_timer).cast_mut();
    // SAFETY: the process-global timer source type is the exact libdispatch
    // constant required for a handle-less one-shot timer.
    let source = unsafe {
        dispatch2::DispatchSource::new(timer_type, 0, 0, Some(dispatch2::DispatchQueue::main()))
    };
    let callback = Arc::new(std::sync::Mutex::new(Some(callback)));
    let callback_for_handler = callback.clone();
    let handler: block2::RcBlock<dyn Fn()> = block2::RcBlock::new(move || {
        if let Some(callback) = callback_for_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
        }
    });
    // SAFETY: libdispatch copies the heap block and retains it until this
    // activated source fires or is canceled.
    unsafe {
        source.set_event_handler_with_block(block2::RcBlock::as_ptr(&handler));
    }
    source.set_timer(deadline, u64::MAX, leeway_ns);
    source.activate();
    Some(ContentPolicyTimeout { source })
}

const PAGE_URL_UTF16_LIMIT: usize = 8 * 1_024;
const PAGE_URL_UTF8_LIMIT: usize = 8 * 1_024;

pub fn install_navigation_observer(
    view: &wry::WebView,
    on_change: impl Fn(navigation::NavigationObservation) + 'static,
) -> Result<InstalledNavigationObserver, &'static str> {
    use objc2_foundation::MainThreadMarker;

    let mtm = MainThreadMarker::new().ok_or("WKWebView observer requires the main thread")?;
    Ok(NavigationObserver::install(
        mtm,
        &native::webkit(view),
        on_change,
    ))
}

pub fn current_url(view: &wry::WebView) -> Option<String> {
    bounded_current_url(view).ok()
}

/// Back and forward as the person would count them. A warm spare is adopted
/// from an about:blank load that stays in WebKit's list, so its own answer
/// offers a "back" to nothing. That entry is dropped once a real page stands
/// in front of it; the swipe stays on throughout, so WebKit keeps recording
/// the snapshots it draws from.
pub fn history_state(view: &wry::WebView) -> Option<(bool, bool)> {
    let page = native::webkit(view);
    let (mut back, forward) = unsafe { (page.canGoBack(), page.canGoForward()) };
    if back {
        let list = unsafe { page.backForwardList() };
        let previous = unsafe { list.backItem() }
            .and_then(|item| unsafe { item.URL() }.absoluteString())
            .map(|url| url.to_string());
        if blank_behind(previous.as_deref()) {
            // SAFETY: main-thread WebKit access; the SPI is used only when present. It
            // keeps the current entry and drops every other.
            let clears: bool =
                unsafe { objc2::msg_send![&*list, respondsToSelector: objc2::sel!(_clear)] };
            if clears && unsafe { list.backList().count() } == 1 && !forward {
                let _: () = unsafe { objc2::msg_send![&*list, _clear] };
                back = unsafe { page.canGoBack() };
            } else {
                back = false;
            }
        }
    }
    Some((back, forward))
}

fn blank_behind(previous: Option<&str>) -> bool {
    previous == Some("about:blank")
}

#[derive(Clone, Copy)]
enum CurrentUrlUnavailable {
    MissingNativeUrl,
    MissingAbsoluteString,
    Utf16Limit,
    Utf8Limit,
}

fn bounded_current_url(view: &wry::WebView) -> Result<String, CurrentUrlUnavailable> {
    bounded_native_current_url_result(&native::webkit(view))
}

/// One allocation-bounded native URL sample for KVO evidence. Absence and
/// oversize intentionally collapse to `None`: Ready Work documents treat
/// either as refusal, while pre-Ready Work treats it as evidence only and
/// ordinary Browse uses the notification as a refresh request.
fn bounded_native_current_url(view: &WKWebView) -> Option<String> {
    bounded_native_current_url_result(view).ok()
}

fn bounded_native_current_url_result(view: &WKWebView) -> Result<String, CurrentUrlUnavailable> {
    let url = unsafe { view.URL() }.ok_or(CurrentUrlUnavailable::MissingNativeUrl)?;
    let value = url
        .absoluteString()
        .ok_or(CurrentUrlUnavailable::MissingAbsoluteString)?;
    bounded_absolute_url(&value)
}

fn bounded_absolute_url(
    value: &objc2_foundation::NSString,
) -> Result<String, CurrentUrlUnavailable> {
    if value.length() > PAGE_URL_UTF16_LIMIT {
        return Err(CurrentUrlUnavailable::Utf16Limit);
    }
    let value = value.to_string();
    (value.len() <= PAGE_URL_UTF8_LIMIT)
        .then_some(value)
        .ok_or(CurrentUrlUnavailable::Utf8Limit)
}

#[cfg(feature = "native-agentic-work-resource-probe")]
pub(crate) fn current_document_evidence(
    view: &wry::WebView,
    gate: &super::work_document_navigation::WorkDocumentNavigation,
    expected: &ro_agentic::ContextNavigationTarget,
) -> (
    bool,
    super::work_document_navigation::CurrentDocumentEvidence,
) {
    use super::work_document_navigation::CurrentDocumentEvidence as E;
    match bounded_current_url(view) {
        Ok(current) => (gate.ready(Some(&current)), E::compare(expected, &current)),
        Err(CurrentUrlUnavailable::MissingNativeUrl) => (false, E::MissingNativeUrl),
        Err(CurrentUrlUnavailable::MissingAbsoluteString) => (false, E::MissingAbsoluteString),
        Err(CurrentUrlUnavailable::Utf16Limit) => (false, E::Utf16Limit),
        Err(CurrentUrlUnavailable::Utf8Limit) => (false, E::Utf8Limit),
    }
}

pub fn enforce_navigation_pending(view: &wry::WebView) -> bool {
    // The stage already lost this view's readiness and hides it the moment
    // WebKit hands it back; hiding it inside the fullscreen window would
    // blank the page WebKit is animating home.
    if fullscreen::in_transition(&native_webview(view)) {
        return true;
    }
    view.set_visible(false).is_ok()
}

pub(crate) type WebsiteDataStore = Retained<WKWebsiteDataStore>;

/// The user agent Safari sends on this machine. WebKit's bare default names
/// no browser, which bot checks treat as an unknown client; Safari's version
/// keeps the string true to the engine actually rendering the page.
pub(crate) fn safari_user_agent() -> &'static str {
    static USER_AGENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    USER_AGENT.get_or_init(|| {
        let version = installed_safari_version().unwrap_or_else(|| "26.0".into());
        format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{version} Safari/605.1.15"
        )
    })
}

/// The one step every configuration that shows websites passes before its
/// view exists: tabs of the default and named profiles
/// (`WebextHost::configuration`), private tabs, sign-in sets, Work's views
/// (`agent_context`), and a popup's copy of its opener's configuration. It
/// routes the view's store through the person's proxy and sets the Global
/// Privacy Control choice as it stands now, so a change applies to tabs
/// opened after it. It also sets the fraudulent-website warning the same way.
/// Extensions' own views (their pages, popups, background
/// and offscreen documents) use the configuration WebKit gives their context
/// and never come here: they show the extension, not a website.
pub(crate) fn prepare_web_page_configuration(
    configuration: &WKWebViewConfiguration,
) -> Result<(), &'static str> {
    proxy::apply(configuration, crate::network::current().as_ref())?;
    apply_global_privacy_control(
        configuration,
        crate::page_privacy::current().global_privacy_control,
    );
    apply_fraud_warnings(configuration, crate::page_privacy::current().fraud_warnings);
    Ok(())
}

/// Routes the store of a view the desktop makes itself (an applet's)
/// through `proxy`, or the system's with `None`, as
/// [`prepare_web_page_configuration`] does for a website's view. The desktop
/// owns the setting and hands it in, so this never reads one that is not set
/// yet. It calls this before the view's first load and again when the setting
/// changes. On an error the view must not load. On the main thread.
pub fn route_own_view(
    view: &wry::WebView,
    proxy: Option<&ro_core::proxy::ProxyServer>,
) -> Result<(), &'static str> {
    // SAFETY: a live web view's configuration, on the main thread. It is a
    // copy, and the copy names the view's own store.
    let configuration = unsafe { native_webview(view).configuration() };
    proxy::apply(&configuration, proxy)
}

/// Turns Apple's fraudulent-website warning on or off for the views made
/// from the configuration. Public WebKit API from macOS 10.15
/// (`WKPreferences.fraudulentWebsiteWarningEnabled`); on is Apple's default.
/// What the check sends, and where, is up to Apple's system, not ro.
fn apply_fraud_warnings(configuration: &WKWebViewConfiguration, enabled: bool) {
    // SAFETY: main thread (every caller builds a view there); a plain
    // property of the configuration's preferences.
    unsafe {
        configuration
            .preferences()
            .setFraudulentWebsiteWarningEnabled(enabled)
    };
}

/// Sets the Global Privacy Control signal for every page the configuration's
/// views load. Public WebKit API from macOS 27
/// (`WKWebpagePreferences.globalPrivacyControlEnabled`, not yet in
/// objc2-web-kit); an older WebKit lacks the selector and is skipped. Each
/// navigation loads with these default preferences, except where a page's
/// room turns the signal on for it (strict; wry's
/// `with_apple_navigation_preferences_handler`).
fn apply_global_privacy_control(configuration: &WKWebViewConfiguration, enabled: bool) {
    // SAFETY: main thread (every caller builds a view there); the
    // preferences object is retained for the calls, the selector is sent
    // only after WebKit says it responds to it, and the preferences are
    // handed back to the configuration, whose property copies them.
    unsafe {
        let preferences: Option<Retained<objc2_foundation::NSObject>> =
            objc2::msg_send![configuration, defaultWebpagePreferences];
        let Some(preferences) = preferences else {
            return;
        };
        let responds: bool = objc2::msg_send![
            &*preferences,
            respondsToSelector: objc2::sel!(setGlobalPrivacyControlEnabled:)
        ];
        if responds {
            let () = objc2::msg_send![&*preferences, setGlobalPrivacyControlEnabled: enabled];
            let () = objc2::msg_send![configuration, setDefaultWebpagePreferences: &*preferences];
        }
    }
}

fn installed_safari_version() -> Option<String> {
    use objc2_foundation::{ns_string, NSBundle, NSString};
    let bundle = NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))?;
    let value = bundle.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))?;
    let version = value.downcast_ref::<NSString>()?.to_string();
    (!version.is_empty()
        && version.len() <= 16
        && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
    .then_some(version)
}

/// Allocate one non-persistent store for a private profile. The host retains
/// this object independently of every view so all tabs in that profile share
/// cookies and origin storage, while a construction failure cannot make the
/// native erasure obligation disappear.
pub(crate) fn new_ephemeral_data_store() -> Result<WebsiteDataStore, &'static str> {
    use objc2_foundation::MainThreadMarker;

    let mtm = MainThreadMarker::new().ok_or("WKWebsiteDataStore requires the main thread")?;
    let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
    validate_ephemeral_data_store(&store)?;
    Ok(store)
}

/// Build a fresh mutable configuration for one WKWebView while binding it to
/// the profile-owned store. Configurations themselves must never be shared:
/// Wry installs per-view scripts, delegates and scheme handlers into them.
pub(crate) fn new_configuration_with_data_store(
    store: &WebsiteDataStore,
) -> Result<Retained<WKWebViewConfiguration>, &'static str> {
    use objc2_foundation::MainThreadMarker;

    let mtm = MainThreadMarker::new().ok_or("WKWebViewConfiguration requires the main thread")?;
    validate_ephemeral_data_store(store)?;
    // SAFETY: `mtm` proves AppKit/WebKit main-thread affinity. `new` returns
    // an owned Objective-C object and has no additional preconditions.
    let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        configuration.setApplicationNameForUserAgent(Some(&objc2_foundation::NSString::from_str(
            ro_webext_macos::application_name(),
        )));
    }
    unsafe { configuration.setWebsiteDataStore(store) };
    let configured_store = unsafe { configuration.websiteDataStore() };
    if Retained::as_ptr(&configured_store) != Retained::as_ptr(store) {
        return Err("WKWebViewConfiguration did not retain the requested website data store");
    }
    prepare_web_page_configuration(&configuration)?;
    Ok(configuration)
}

/// A configuration on a sign-in set's own persistent store, named by the
/// set's id, with no extension controller. The store must come back
/// persistent and with exactly that identifier.
pub(crate) fn new_login_set_configuration(
    identifier: [u8; 16],
) -> Result<Retained<WKWebViewConfiguration>, &'static str> {
    use objc2_foundation::{MainThreadMarker, NSUUID};
    use objc2_web_kit::WKWebsiteDataStore;

    let mtm = MainThreadMarker::new().ok_or("WKWebViewConfiguration requires the main thread")?;
    // SAFETY: main thread (`mtm`); public WebKit API since macOS 14, the
    // floor. The retained store outlives the configuration's use of it.
    let store =
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), mtm) };
    // SAFETY: as above.
    let exact = unsafe {
        store.isPersistent() && store.identifier().map(|value| value.as_bytes()) == Some(identifier)
    };
    if !exact {
        return Err("a sign-in set's store is not its own persistent store");
    }
    // SAFETY: `mtm` proves main-thread affinity; `new` has no other
    // preconditions.
    let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        configuration.setApplicationNameForUserAgent(Some(&objc2_foundation::NSString::from_str(
            ro_webext_macos::application_name(),
        )));
        configuration.setWebsiteDataStore(&store);
    }
    let configured_store = unsafe { configuration.websiteDataStore() };
    if Retained::as_ptr(&configured_store) != Retained::as_ptr(&store) {
        return Err("WKWebViewConfiguration did not retain the sign-in set's store");
    }
    prepare_web_page_configuration(&configuration)?;
    Ok(configuration)
}

fn validate_ephemeral_data_store(store: &WebsiteDataStore) -> Result<(), &'static str> {
    if unsafe { store.isPersistent() } {
        return Err("private profile received a persistent WKWebsiteDataStore");
    }
    if unsafe { store.identifier() }.is_some() {
        return Err("private profile received an identifiable WKWebsiteDataStore");
    }
    Ok(())
}

#[derive(Clone)]
struct ProfileErasure {
    profile: ro_core::ids::ProfileId,
    /// The identifiers of the profile's sign-in set stores.
    set_stores: Vec<[u8; 16]>,
    completion: Arc<crate::erasure::Completion>,
    attempt: Arc<AtomicBool>,
}

impl ProfileErasure {
    fn new(
        profile: ro_core::ids::ProfileId,
        set_stores: Vec<[u8; 16]>,
        completion: Arc<crate::erasure::Completion>,
    ) -> Self {
        Self {
            profile,
            set_stores,
            attempt: completion.attempt_flag(),
            completion,
        }
    }

    fn finish(&self, outcome: ro_core::ports::engine::ProfileDataErasureOutcome) {
        self.completion.finish(outcome);
        if outcome == ro_core::ports::engine::ProfileDataErasureOutcome::Verified {
            // `finish` first marks this exact attempt inactive. The host then
            // generation-checks the Arc before releasing its last strong
            // store handle, so a late callback cannot erase a retry's proof.
            crate::host::release_macos_erasure_obligation(self.profile, self.attempt.clone());
        }
    }

    fn report_unsettled(&self, outcome: ro_core::ports::engine::ProfileDataErasureOutcome) {
        self.completion.report_unsettled(outcome);
    }
}

#[derive(Default)]
struct EphemeralStoreCallbackGate {
    removal_seen: Cell<bool>,
    terminal_seen: Cell<bool>,
}

impl EphemeralStoreCallbackGate {
    fn admit_removal(&self) -> bool {
        !self.removal_seen.replace(true)
    }

    fn admit_terminal(&self) -> bool {
        !self.terminal_seen.replace(true)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EphemeralCohortProgress {
    Duplicate,
    Pending,
    LastVerified,
    LastFailed,
    CounterInvalid,
}

fn settle_ephemeral_obligation(
    gate: &EphemeralStoreCallbackGate,
    remaining: &AtomicUsize,
    failed: &AtomicBool,
    verified_empty: bool,
) -> EphemeralCohortProgress {
    if !gate.admit_terminal() {
        return EphemeralCohortProgress::Duplicate;
    }
    if !verified_empty {
        failed.store(true, Ordering::Release);
    }
    match remaining.fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
        current.checked_sub(1)
    }) {
        Ok(previous) if previous > 1 => EphemeralCohortProgress::Pending,
        Ok(1) if failed.load(Ordering::Acquire) => EphemeralCohortProgress::LastFailed,
        Ok(1) => EphemeralCohortProgress::LastVerified,
        // `checked_sub` refuses zero, so `Ok(0)` is not expected even under
        // an implementation change. Treat every impossible counter result as
        // a permanent proof failure without wrapping the counter.
        Ok(_) | Err(_) => {
            failed.store(true, Ordering::Release);
            EphemeralCohortProgress::CounterInvalid
        }
    }
}

fn apply_ephemeral_cohort_progress(progress: EphemeralCohortProgress, erasure: ProfileErasure) {
    match progress {
        EphemeralCohortProgress::Duplicate | EphemeralCohortProgress::Pending => {}
        EphemeralCohortProgress::LastVerified => erase_named_profile_data(erasure),
        EphemeralCohortProgress::LastFailed | EphemeralCohortProgress::CounterInvalid => {
            // An ephemeral store has no durable identifier that a later
            // attempt can rediscover. Keep process-lifetime debt occupied;
            // restart is the only safe recovery without positive readback.
            erasure.report_unsettled(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
        }
    }
}

/// Remove a profile's named WKWebsiteDataStore only after the host has
/// released every WKWebView using it. Apple reports completion errors, but a
/// successful callback alone is not our proof boundary: enumerate the app's
/// identifiers again and acknowledge only when this identifier is absent.
pub(crate) fn erase_profile_data(
    profile: ro_core::ids::ProfileId,
    set_stores: Vec<[u8; 16]>,
    mut ephemeral_stores: Vec<WebsiteDataStore>,
    completion: Arc<crate::erasure::Completion>,
) {
    let erasure = ProfileErasure::new(profile, set_stores, completion);
    let mut seen = std::collections::HashSet::new();
    ephemeral_stores.retain(|store| seen.insert(Retained::as_ptr(store) as usize));
    if ephemeral_stores.is_empty() {
        erase_named_profile_data(erasure);
        return;
    }

    let remaining = Arc::new(AtomicUsize::new(ephemeral_stores.len()));
    let failed = Arc::new(AtomicBool::new(false));
    for store in ephemeral_stores {
        clear_and_verify_ephemeral_store(store, remaining.clone(), failed.clone(), erasure.clone());
    }
}

fn clear_and_verify_ephemeral_store(
    store: WebsiteDataStore,
    remaining: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
    erasure: ProfileErasure,
) {
    use objc2_foundation::{MainThreadMarker, NSDate};

    let gate = Rc::new(EphemeralStoreCallbackGate::default());
    let Some(mtm) = MainThreadMarker::new() else {
        let progress = settle_ephemeral_obligation(&gate, &remaining, &failed, false);
        apply_ephemeral_cohort_progress(progress, erasure);
        return;
    };
    let data_types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let epoch = NSDate::dateWithTimeIntervalSince1970(0.0);
    let verify_store = store.clone();
    let verify_types = data_types.clone();
    let removal_gate = gate.clone();
    let removed = block2::RcBlock::new(move || {
        use objc2_foundation::NSArray;
        use objc2_web_kit::WKWebsiteDataRecord;

        if !removal_gate.admit_removal() {
            return;
        }
        let retained_store = verify_store.clone();
        let remaining = remaining.clone();
        let failed = failed.clone();
        let erasure = erasure.clone();
        let terminal_gate = removal_gate.clone();
        let fetched = block2::RcBlock::new(
            move |records: std::ptr::NonNull<NSArray<WKWebsiteDataRecord>>| {
                let empty = unsafe { records.as_ref().count() == 0 };
                // A borrow is enough to keep the captured strong reference
                // alive while preserving the Fn (not FnOnce) block ABI.
                let _ = &retained_store;
                let progress =
                    settle_ephemeral_obligation(&terminal_gate, &remaining, &failed, empty);
                apply_ephemeral_cohort_progress(progress, erasure.clone());
            },
        );
        unsafe {
            verify_store.fetchDataRecordsOfTypes_completionHandler(&verify_types, &fetched);
        }
    });
    unsafe {
        store.removeDataOfTypes_modifiedSince_completionHandler(&data_types, &epoch, &removed);
    }
}

fn erase_named_profile_data(erasure: ProfileErasure) {
    if initialize_data_store_enumeration().is_err() {
        erasure.finish(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
        return;
    }
    let identifiers = profile_store_plan(erasure.profile, &erasure.set_stores);
    let finish = move |outcome| erasure.finish(outcome);
    remove_named_stores(identifiers, Vec::new(), finish);
}

/// Every named store a profile's erasure removes: the profile's own store,
/// Work's own store for the profile, then each of its sign-in set stores.
fn profile_store_plan(profile: ro_core::ids::ProfileId, set_stores: &[[u8; 16]]) -> Vec<[u8; 16]> {
    let mut identifiers = vec![
        profile.bytes(),
        crate::work_website_data::identifier(profile),
    ];
    for store in set_stores {
        if !identifiers.contains(store) {
            identifiers.push(*store);
        }
    }
    identifiers
}

/// Removes one sign-in set's store, once no view holds it, and verifies it
/// is gone from the app's identifiers.
pub(crate) fn erase_login_set_store(
    store: [u8; 16],
    finish: impl Fn(ro_core::ports::engine::ProfileDataErasureOutcome) + Clone + Send + 'static,
) {
    if initialize_data_store_enumeration().is_err() {
        finish(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
        return;
    }
    remove_named_stores(vec![store], Vec::new(), finish);
}

/// Removes each present named store in turn. Every step re-enumerates the
/// app's identifiers, so a removed store still listed fails the erasure.
fn remove_named_stores<F>(pending: Vec<[u8; 16]>, removed: Vec<[u8; 16]>, finish: F)
where
    F: Fn(ro_core::ports::engine::ProfileDataErasureOutcome) + Clone + Send + 'static,
{
    use wry::WebViewExtDarwin;

    let listed = finish.clone();
    let result =
        <wry::WebView as WebViewExtDarwin>::fetch_data_store_identifiers(move |identifiers| {
            if removed.iter().any(|id| identifiers.contains(id)) {
                listed(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
                return;
            }
            let mut present = pending.into_iter().filter(|id| identifiers.contains(id));
            let Some(identifier) = present.next() else {
                listed(ro_core::ports::engine::ProfileDataErasureOutcome::Verified);
                return;
            };
            let rest: Vec<_> = present.collect();
            let mut removed = removed;
            <wry::WebView as WebViewExtDarwin>::remove_data_store(&identifier, move |result| {
                if result.is_err() {
                    listed(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
                    return;
                }
                removed.push(identifier);
                remove_named_stores(rest, removed, listed);
            });
        });
    if result.is_err() {
        finish(ro_core::ports::engine::ProfileDataErasureOutcome::Failed);
    }
}

/// Cold recovery may enumerate before any view or data store has initialized
/// WebKit's main run loop. A configuration's API::Object constructor performs
/// that initialization; enumeration itself does not. Do not access its lazy
/// data-store/process-pool properties or create a view or named profile here.
fn initialize_data_store_enumeration() -> Result<(), &'static str> {
    let mtm = objc2_foundation::MainThreadMarker::new()
        .ok_or("profile erasure requires the main thread")?;
    // SAFETY: the marker proves main-thread construction, the local retained
    // configuration is immediately released, and no browser/data-store getter
    // is invoked. The initialized WebKit run loop is process-owned.
    drop(unsafe { objc2_web_kit::WKWebViewConfiguration::new(mtm) });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_blank_bootstrap_is_not_a_page_to_go_back_to() {
        assert!(blank_behind(Some("about:blank")));
        assert!(!blank_behind(Some("https://example.com/")));
        assert!(!blank_behind(None));
    }

    #[test]
    fn current_url_reader_preserves_exact_utf16_and_utf8_bounds() {
        use super::*;
        use objc2_foundation::NSString;
        assert_eq!(
            bounded_absolute_url(&NSString::from_str(&"a".repeat(PAGE_URL_UTF8_LIMIT)))
                .ok()
                .unwrap()
                .len(),
            PAGE_URL_UTF8_LIMIT
        );
        assert!(matches!(
            bounded_absolute_url(&NSString::from_str(&"a".repeat(PAGE_URL_UTF16_LIMIT + 1))),
            Err(CurrentUrlUnavailable::Utf16Limit)
        ));
        assert!(matches!(
            bounded_absolute_url(&NSString::from_str(&"\u{0800}".repeat(2731))),
            Err(CurrentUrlUnavailable::Utf8Limit)
        ));
    }
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn profile_erasure_plans_its_own_store_work_store_and_every_set_store() {
        let profile = ro_core::ids::ProfileId::from(7);
        let first = ro_core::ids::LoginSetId::from(0x05e7_0001).bytes();
        let second = ro_core::ids::LoginSetId::from(0x05e7_0002).bytes();
        let work = crate::work_website_data::identifier(profile);
        assert_eq!(
            profile_store_plan(profile, &[]),
            vec![profile.bytes(), work]
        );
        assert_eq!(
            profile_store_plan(profile, &[first, second, first, profile.bytes()]),
            vec![profile.bytes(), work, first, second]
        );
    }

    /// The one call every configuration for web pages passes before its view
    /// exists.
    const CHOKE_POINT: &str = "prepare_web_page_configuration(";

    /// Configurations this crate makes that never show a website.
    const NOT_FOR_WEB_PAGES: [(&str, &str); 1] = [
        // Starts WebKit's run loop for cold erasure; no view is made.
        ("platform/macos/mod.rs", "initialize_data_store_enumeration"),
    ];

    /// Where the crate gets a configuration for a view: a new one, or
    /// WebKit's copy of an opener's for its popup.
    const BIRTHS: [&str; 2] = [
        concat!("WKWebViewConfiguration", "::new("),
        concat!(".target", "_configuration"),
    ];

    /// The crate's own non-test source, by path under `src/`.
    fn crate_sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name != "tests") {
                        walk(&path, root, out);
                    }
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path.file_name().is_some_and(|name| name != "tests.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let text = match text.find("\n#[cfg(test)]\nmod tests") {
                        Some(end) => text[..end].to_owned(),
                        None => text,
                    };
                    let relative = path.strip_prefix(root).unwrap();
                    out.push((relative.to_string_lossy().replace('\\', "/"), text));
                }
            }
        }
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out
    }

    /// Each function in `source`: its name and its text, up to the next one.
    fn functions(source: &str) -> Vec<(&str, std::ops::Range<usize>)> {
        let starts: Vec<(usize, &str)> = source
            .match_indices("fn ")
            .filter(|(at, _)| {
                *at == 0 || source[..*at].ends_with(|c: char| c.is_whitespace() || c == '(')
            })
            .filter_map(|(at, _)| {
                let rest = &source[at + 3..];
                let length = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
                (length > 0 && rest[length..].starts_with(['(', '<']))
                    .then(|| (at, &rest[..length]))
            })
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(index, (at, name))| {
                let end = starts.get(index + 1).map_or(source.len(), |next| next.0);
                (*name, *at..end)
            })
            .collect()
    }

    /// Every place a configuration for a view is born that does not pass the
    /// choke point after it in its own function, as `file::function`; and the
    /// births it saw.
    fn configurations_missing_the_choke_point(
        sources: &[(String, String)],
    ) -> (Vec<String>, Vec<String>) {
        let mut missing = Vec::new();
        let mut seen = Vec::new();
        for (path, source) in sources {
            for (name, range) in functions(source) {
                let body = &source[range];
                for birth in BIRTHS {
                    for (at, _) in body.match_indices(birth) {
                        let place = format!("{path}::{name}");
                        seen.push(place.clone());
                        if NOT_FOR_WEB_PAGES.contains(&(path.as_str(), name)) {
                            continue;
                        }
                        if !body[at..].contains(CHOKE_POINT) {
                            missing.push(place);
                        }
                    }
                }
            }
        }
        (missing, seen)
    }

    #[test]
    fn every_configuration_for_web_pages_passes_the_choke_point() {
        let sources = crate_sources();
        let (missing, seen) = configurations_missing_the_choke_point(&sources);
        assert!(
            missing.is_empty(),
            "configurations for web pages that miss {CHOKE_POINT}): {missing:?}"
        );
        // The scan finds the paths known today: ordinary tabs of the default
        // and named profiles, private tabs, sign-in sets, popups and Work.
        for known in [
            "host/webext.rs::configuration",
            "host/construction.rs::build_view_inner",
            "platform/macos/mod.rs::new_configuration_with_data_store",
            "platform/macos/mod.rs::new_login_set_configuration",
            "platform/macos/agent_context.rs::new_owned_agent_configuration",
        ] {
            assert!(seen.iter().any(|place| place == known), "{known} not seen");
        }
        for (path, name) in NOT_FOR_WEB_PAGES {
            let place = format!("{path}::{name}");
            assert!(seen.contains(&place), "stale exception {place}");
        }
        // The check fails when a birth forgets the choke point.
        let forgot: Vec<(String, String)> = sources
            .iter()
            .map(|(path, source)| {
                let source = if path == "host/webext.rs" {
                    source.replace(CHOKE_POINT, "forgotten(")
                } else {
                    source.clone()
                };
                (path.clone(), source)
            })
            .collect();
        assert!(configurations_missing_the_choke_point(&forgot)
            .0
            .contains(&"host/webext.rs::configuration".to_owned()));
    }

    /// The choke point routes the view through the proxy and sets the Global
    /// Privacy Control choice and the fraudulent-website warning as they
    /// stand at the view's making.
    #[test]
    fn the_choke_point_applies_the_proxy_and_the_current_privacy_signal() {
        let source = include_str!("mod.rs");
        let (_, range) = functions(source)
            .into_iter()
            .find(|(name, _)| *name == "prepare_web_page_configuration")
            .unwrap();
        let body: String = source[range].split_whitespace().collect();
        assert!(body.contains("proxy::apply(configuration,crate::network::current().as_ref())?;"));
        assert!(body.contains(
            "apply_global_privacy_control(configuration,crate::page_privacy::current().global_privacy_control,);"
        ));
        assert!(body.contains(
            "apply_fraud_warnings(configuration,crate::page_privacy::current().fraud_warnings);"
        ));
    }

    /// An extension's own pages (its tabs, popups, background and offscreen
    /// documents) use the configuration WebKit gives its context, and never
    /// pass the choke point: they show the extension, not a website.
    #[test]
    fn extension_owned_views_do_not_pass_the_choke_point() {
        let mut extension_views = 0;
        for (path, source) in crate_sources() {
            for (name, range) in functions(&source) {
                let body = &source[range];
                if body.contains("webViewConfiguration()") {
                    extension_views += 1;
                    assert!(!body.contains(CHOKE_POINT), "{path}::{name}");
                }
            }
        }
        assert!(extension_views > 0);
    }

    #[test]
    fn cold_erasure_initializes_only_a_configuration_before_identifier_enumeration() {
        let source = include_str!("mod.rs");
        let erasure = source
            .split("fn erase_named_profile_data(")
            .nth(1)
            .unwrap()
            .split("/// Cold recovery")
            .next()
            .unwrap();
        assert!(
            erasure.find("initialize_data_store_enumeration()").unwrap()
                < erasure.find("fetch_data_store_identifiers").unwrap()
        );
        let initialization = source
            .split("fn initialize_data_store_enumeration()")
            .nth(1)
            .unwrap()
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        assert!(initialization.contains("MainThreadMarker::new()"));
        assert!(initialization.contains("WKWebViewConfiguration::new(mtm)"));
        for forbidden in [
            "websiteDataStore()",
            "dataStoreForIdentifier",
            "defaultDataStore",
            "processPool()",
            "WKWebView::",
        ] {
            assert!(!initialization.contains(forbidden));
        }
    }

    #[test]
    fn failed_ephemeral_verification_cannot_be_forgotten_by_a_retry() {
        let (tx, rx) = mpsc::channel();
        let attempt = Arc::new(AtomicBool::new(true));
        let completion = crate::erasure::Completion::start(
            Box::new(move |outcome| tx.send(outcome).unwrap()),
            attempt.clone(),
        );

        let remaining = AtomicUsize::new(1);
        let failed = AtomicBool::new(false);
        let progress = settle_ephemeral_obligation(
            &EphemeralStoreCallbackGate::default(),
            &remaining,
            &failed,
            false,
        );
        apply_ephemeral_cohort_progress(
            progress,
            ProfileErasure::new(ro_core::ids::ProfileId::from(7), Vec::new(), completion),
        );

        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)).unwrap(),
            ro_core::ports::engine::ProfileDataErasureOutcome::Failed
        );
        assert!(attempt.load(Ordering::Acquire));
    }

    #[test]
    fn duplicate_callbacks_cannot_settle_a_two_store_cohort_twice() {
        let remaining = AtomicUsize::new(2);
        let failed = AtomicBool::new(false);
        let first = EphemeralStoreCallbackGate::default();
        let second = EphemeralStoreCallbackGate::default();
        let mut terminal_actions = 0;

        assert!(first.admit_removal());
        assert!(!first.admit_removal());
        assert_eq!(
            settle_ephemeral_obligation(&first, &remaining, &failed, true),
            EphemeralCohortProgress::Pending
        );
        assert_eq!(remaining.load(Ordering::Acquire), 1);
        assert_eq!(
            settle_ephemeral_obligation(&first, &remaining, &failed, false),
            EphemeralCohortProgress::Duplicate
        );
        assert_eq!(remaining.load(Ordering::Acquire), 1);
        assert!(!failed.load(Ordering::Acquire));

        assert!(second.admit_removal());
        let last = settle_ephemeral_obligation(&second, &remaining, &failed, true);
        if last == EphemeralCohortProgress::LastVerified {
            terminal_actions += 1;
        }
        assert_eq!(last, EphemeralCohortProgress::LastVerified);
        assert_eq!(terminal_actions, 1);
        assert_eq!(remaining.load(Ordering::Acquire), 0);

        // A late failing callback from either native store is a duplicate. It
        // cannot underflow the cohort, alter the aggregate proof, or trigger a
        // second terminal action after verification.
        for gate in [&first, &second] {
            let duplicate = settle_ephemeral_obligation(gate, &remaining, &failed, false);
            if duplicate == EphemeralCohortProgress::LastVerified {
                terminal_actions += 1;
            }
            assert_eq!(duplicate, EphemeralCohortProgress::Duplicate);
        }
        assert_eq!(terminal_actions, 1);
        assert_eq!(remaining.load(Ordering::Acquire), 0);
        assert!(!failed.load(Ordering::Acquire));
    }

    #[test]
    fn unused_gate_cannot_wrap_an_exhausted_cohort_counter() {
        let remaining = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        assert_eq!(
            settle_ephemeral_obligation(
                &EphemeralStoreCallbackGate::default(),
                &remaining,
                &failed,
                true,
            ),
            EphemeralCohortProgress::CounterInvalid
        );
        assert_eq!(remaining.load(Ordering::Acquire), 0);
        assert!(failed.load(Ordering::Acquire));
    }
}

#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) fn media_diagnostics_enabled() -> bool {
    semantic_runtime::media_diagnostics_enabled()
}
#[cfg(feature = "native-agentic-semantic-probe")]
pub(crate) fn configure_media_diagnostic(public: bool, account: bool) {
    semantic_runtime::configure_media_diagnostic(public, account);
}

pub(crate) mod tab_preview;

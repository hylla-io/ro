//! Page views: one raw wry child WKWebView per tab, added to the window's
//! UIKit view above the chrome. They carry no IPC handler, so a remote page
//! never reaches the Tauri bridge.
//!
//! A tab gets its view the first time it is shown. UIKit views live on the
//! main thread, so every function here posts its work there and keeps the
//! views in a main-thread-local map.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_ui_kit::{UIApplication, UIViewAutoresizing};
use objc2_web_kit::WKContentRuleList;
use ro_core::link_privacy::{NavigationFacts, NavigationKind, TrackingCodeState};
use ro_core::protection::{self, EffectiveProtection, RoomProtection};
use tauri::{AppHandle, Manager};
use wry::{
    AppleNavigationAction, AppleNavigationType, NavigationFailure, PageLoadEvent, WebViewBuilder,
    WebViewBuilderExtDarwin, WebViewBuilderExtIos, WebViewExtDarwin, WebViewExtIOS, WryWebView,
};

use crate::blocker_gate::{self, Gate, Notice, Plan, RULES_WAIT};
use crate::contract::BlockerStatus;

use super::observer::PageObserver;
use super::page_host;
use super::ui::{self, PageUiDelegate};
use super::{emit_state, ops, Shared, MAIN_WINDOW};
use super::{pencil, pencil_page};
use crate::contract::{PaneRect, Settings};
use crate::data_store::Store;
use crate::layout::{Fit, Layout, PageRect, Placement};
use crate::model::NEW_TAB_URL;
use crate::optional_lists::OptionalLists;
use crate::page_link::{self, PageLink};
use crate::pencil_event::support_script;
use crate::shortcuts::{self, Shortcut};
use crate::split::{self, PaneSplit};
use crate::test_pages::{self, KEYBOARD_TEST_URL};

struct Page {
    // Dropped first: it stops observing while the view is still alive.
    observer: Retained<PageObserver>,
    /// The view holds its UI delegate weakly; this keeps it alive.
    _ui: Retained<PageUiDelegate>,
    /// Shared only for a moment, so a load can run with no borrow of
    /// [`PAGES`] held ([`remove_tracking_codes`]).
    view: Rc<wry::WebView>,
    /// The parts of the view its mask shows now; `None`: no mask.
    mask: Option<Vec<PageRect>>,
    /// Page zoom set by the zoom shortcuts; 1 is actual size.
    zoom: f64,
    /// The data store the view was built with. WebKit fixes a view's store
    /// when it is made, so a tab whose space now uses other sign-ins gets
    /// a new view ([`place`]).
    store: Store,
    /// What its room's protection gives the page, kept up to date
    /// ([`set_protection`]). Its `round_page_size` sizes the view
    /// ([`sized`]); a change never reloads the page.
    protection: EffectiveProtection,
    /// Whether the cookie-banner list is attached to the view now
    /// ([`crate::optional_lists`]).
    cookie_list: bool,
    /// The same, as the view's navigation handlers read it: a strict room's
    /// referrer cut and signal, and tracking codes. The next navigation
    /// follows a change; nothing reloads.
    navigations: Rc<Cell<EffectiveProtection>>,
}

#[derive(Default)]
struct Pages {
    views: HashMap<String, Page>,
    /// `None` until the chrome reports its first layout; pages stay hidden.
    layout: Option<Layout>,
    rules: Option<Retained<WKContentRuleList>>,
    /// The cookie-banner list once made, and where it stands: attached to
    /// each view whose room turns it on, never waited for.
    cookie_rules: Option<Retained<WKContentRuleList>>,
    optional: OptionalLists,
    /// The blocking switch and the rule list, and the loads waiting for them:
    /// with blocking on, no page load starts before the list is attached to
    /// its view. A view whose load waits stays hidden.
    gate: Gate,
}

/// The person's page privacy choices (`Settings`) until the saved settings
/// are read: the signal on, tracking-code removal off.
static GLOBAL_PRIVACY_CONTROL: AtomicBool = AtomicBool::new(true);
static REMOVE_TRACKING_CODES: AtomicBool = AtomicBool::new(false);
/// Apple's fraudulent-website warning: on, as Apple ships it, until the
/// saved settings turn it off.
static FRAUD_WARNINGS: AtomicBool = AtomicBool::new(true);

/// Global Privacy Control and the fraudulent-website warning apply to page
/// views made from now on; tracking codes are checked at each navigation.
pub(crate) fn set_page_privacy(
    global_privacy_control: bool,
    remove_tracking_codes: bool,
    fraud_warnings: bool,
) {
    GLOBAL_PRIVACY_CONTROL.store(global_privacy_control, Ordering::Relaxed);
    REMOVE_TRACKING_CODES.store(remove_tracking_codes, Ordering::Relaxed);
    FRAUD_WARNINGS.store(fraud_warnings, Ordering::Relaxed);
}

thread_local! {
    static PAGES: RefCell<Pages> = RefCell::new(Pages::default());
    /// Per tab: the replacements its view made lately for tracking codes, so
    /// a site that puts them back cannot make a loop.
    static TRACKING_CODES: RefCell<HashMap<String, TrackingCodeState>> =
        RefCell::new(HashMap::new());
    /// Tabs that already asked a pairing question: until the person types
    /// an address or closes the tab, so a reload cannot ask again.
    static ASKED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// The warning before a page without https, for this run only.
    static WITHOUT_HTTPS: RefCell<WithoutHttps> = RefCell::new(WithoutHttps::default());
}

/// What the warning before a page without https keeps while the app runs,
/// in memory only: never stored, never synced.
#[derive(Default)]
struct WithoutHttps {
    /// Each tab's https try in place of a page without https, and the
    /// address it was asked for.
    tries: HashMap<String, url::Url>,
    /// Hosts whose https try failed: they are not tried again.
    failed: HashSet<String>,
    /// Hosts the person opened anyway, by room ([`room_key`]).
    opened: HashSet<(String, String)>,
}

/// One step a page takes in its own history or loading.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PageAction {
    Back,
    Forward,
    Reload,
    Stop,
}

pub(crate) fn on_main(app: &AppHandle, work: impl FnOnce(&AppHandle) + Send + 'static) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || work(&handle)) {
        eprintln!("ro-mobile: main-thread work not queued: {error}");
    }
}

fn blank(url: &str) -> bool {
    url.is_empty() || url == NEW_TAB_URL
}

/// Whether a tab at `url` shows the chrome's start page, not a page view.
pub(crate) fn is_blank(url: &str) -> bool {
    blank(url)
}

/// Schemes a page view loads itself; any other goes to the system.
fn web_scheme(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "about" | "data" | "blob")
}

/// Hands an address of another scheme (mail, phone, maps, an app) to iOS.
pub(crate) fn open_external(url: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    let options = NSDictionary::new();
    // SAFETY: an empty options dictionary and no completion block are what
    // the method documents as defaults; on the main thread.
    unsafe {
        UIApplication::sharedApplication(mtm)
            .openURL_options_completionHandler(&url, &options, None);
    }
}

/// A pairing link a person tapped in tab `id`: the same question as a link
/// iOS opens. Main thread.
fn ask_from_page(app: &AppHandle, id: &str, url: &str) {
    let Ok(url) = url::Url::parse(url) else {
        return;
    };
    ASKED.with_borrow_mut(|asked| asked.insert(id.to_owned()));
    let urls = [url];
    super::pair_link::opened(app, &urls);
    super::applet_host::opened(app, &urls);
}

/// What a page may navigate to: web addresses in place; a link that asks for
/// a new window opens a tab; a tapped link of another scheme goes to iOS. A
/// pairing link asks the pairing question only when a person just tapped it
/// in the main frame, once a tab (`page_link::decide`); the app never hands
/// it to iOS.
fn navigation_policy(
    app: &AppHandle,
    id: &str,
    private: bool,
    url: String,
    action: AppleNavigationAction,
    protection: &EffectiveProtection,
) -> bool {
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .unwrap_or_default();
    let navigation = page_link::Navigation {
        link_activated: matches!(action.navigation_type, AppleNavigationType::LinkActivated),
        target_main_frame: action.target_is_main_frame,
        source_main_frame: action.source.as_ref().map(|source| source.is_main_frame),
        asked_in_tab: ASKED.with_borrow(|asked| asked.contains(id)),
        touch_ended_secs_ago: super::page_touch::ended_secs_ago(id),
        assistive: super::page_touch::assistive(),
    };
    match page_link::decide(&url, navigation) {
        PageLink::Ask => {
            ask_from_page(app, id, &url);
            return false;
        }
        PageLink::Refuse => return false,
        PageLink::NotOurs => {}
    }
    if scheme == crate::applet::APPLET_SCHEME {
        return super::applet_host::admits(app, id, &url, &action);
    }
    if web_scheme(&scheme) {
        let web = matches!(scheme.as_str(), "http" | "https");
        if web
            && action.target_is_main_frame == Some(true)
            && stop_without_https(app, id, private, &url, protection)
        {
            return false;
        }
        if web && remove_tracking_codes(app, id, &url, &action, protection) {
            return false;
        }
        if action.target_is_main_frame.is_none() && web {
            on_main(app, move |app| {
                if let Err(error) = ops::open_tab(app, Some(&url), private) {
                    eprintln!("ro-mobile: new-window tab not opened: {error}");
                }
            });
            return false;
        }
        return true;
    }
    let tapped = matches!(
        action.navigation_type,
        AppleNavigationType::LinkActivated | AppleNavigationType::FormSubmitted
    );
    if tapped && action.target_is_main_frame != Some(false) {
        open_external(&url);
    }
    false
}

/// A link, redirect or typed address to another site that carries tracking
/// codes: the navigation stops before anything is requested and the tab
/// loads the clean address instead, so its history holds only the clean
/// page. Which navigations: `crate::tracking_codes::replacement`. Returns
/// whether the navigation was replaced.
///
/// The clean address loads on a later turn of the main queue, after WebKit
/// has the cancel, and with no borrow of [`PAGES`] held while WebKit runs.
fn remove_tracking_codes(
    app: &AppHandle,
    id: &str,
    url: &str,
    action: &AppleNavigationAction,
    protection: &EffectiveProtection,
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let facts = NavigationFacts {
        target: url,
        source: action
            .source
            .as_ref()
            .map(|source| (source.scheme.as_str(), source.host.as_str())),
        main_frame: action.target_is_main_frame,
        is_get: action.is_get,
        kind: navigation_kind(action.navigation_type),
    };
    // The page's room decides (strict forces it); the app setting is what
    // its room inherits.
    let enabled = protection::removes_tracking_codes(
        Some(protection),
        REMOVE_TRACKING_CODES.load(Ordering::Relaxed),
    );
    let clean = TRACKING_CODES.with_borrow_mut(|states| {
        crate::tracking_codes::replacement(
            states.entry(id.to_owned()).or_default(),
            &facts,
            enabled,
            std::time::Instant::now(),
        )
    });
    let Some(clean) = clean else {
        return false;
    };
    let id = id.to_owned();
    let app = app.clone();
    on_next_main_turn(mtm, move || {
        // The app loads the clean address: it waits for the rule list as a
        // typed address does.
        let asked = PAGES.with_borrow_mut(|pages| {
            let view = Rc::clone(&pages.views.get(&id)?.view);
            Some((view, pages.gate.request(&id, &clean)))
        });
        match asked {
            Some((view, true)) => load(&view, &id, &clean),
            // Held: its view hides until the rules are attached.
            Some((_, false)) => refresh(&app),
            None => {}
        }
    });
    true
}

/// The room whose opened-anyway hosts tab `id` follows: its room, apart
/// for a private tab.
fn room_key(app: &AppHandle, id: &str, private: bool) -> String {
    let room = app
        .state::<Shared>()
        .library()
        .and_then(|library| library.room_of(id))
        .unwrap_or_default();
    format!("{}:{room}", if private { "private" } else { "room" })
}

/// A top-level page without https where the tab's room warns first
/// (`ro_core::https_warning::stops`): the navigation stops before anything
/// is requested, and on a later turn the tab tries https once in its place
/// or shows the notice. Returns whether it stopped.
fn stop_without_https(
    app: &AppHandle,
    id: &str,
    private: bool,
    url: &str,
    protection: &EffectiveProtection,
) -> bool {
    if !protection.https_warning {
        return false;
    }
    let room = room_key(app, id, private);
    let stops = ro_core::https_warning::stops(url, true, true, |host| {
        WITHOUT_HTTPS.with_borrow(|kept| kept.opened.contains(&(room.clone(), host.to_owned())))
    });
    if !stops {
        return false;
    }
    let (Some(mtm), Ok(asked)) = (MainThreadMarker::new(), url::Url::parse(url)) else {
        return true;
    };
    let id = id.to_owned();
    let app = app.clone();
    on_next_main_turn(mtm, move || after_stop(&app, &id, asked));
    true
}

/// What follows a stop at `asked` in tab `id`: its https try, or the
/// notice (`ro_core::https_warning::next_step`).
fn after_stop(app: &AppHandle, id: &str, asked: url::Url) {
    use ro_core::https_warning::{next_step, NextStep};
    let host = asked.host_str().unwrap_or_default().to_ascii_lowercase();
    let (tried, failed_before) = WITHOUT_HTTPS
        .with_borrow_mut(|kept| (kept.tries.remove(id).is_some(), kept.failed.contains(&host)));
    if let NextStep::TryHttps(https) = next_step(&asked, tried, failed_before) {
        // The try waits for the rule list as a typed address does.
        let sent = PAGES.with_borrow_mut(|pages| {
            let view = Rc::clone(&pages.views.get(id)?.view);
            Some((view, pages.gate.request(id, https.as_str())))
        });
        if let Some((view, now)) = sent {
            WITHOUT_HTTPS.with_borrow_mut(|kept| kept.tries.insert(id.to_owned(), asked));
            if now {
                load(&view, id, https.as_str());
            } else {
                refresh(app);
            }
            return;
        }
    }
    show_not_private(app, id, asked.as_str());
}

/// Tab `id` shows the notice for `url` in place of its page.
fn show_not_private(app: &AppHandle, id: &str, url: &str) {
    if app.state::<Shared>().model().warn_not_private(id, url) {
        emit_state(app);
        refresh(app);
    }
}

/// "Go back" on the notice: the page the view still holds shows again, or
/// the start page when it holds none.
pub(crate) fn leave_not_private(app: &AppHandle, id: String) {
    on_main(app, move |app| {
        let shown = PAGES.with_borrow(|pages| {
            let web = pages.views.get(&id)?.view.webview();
            // SAFETY: WKWebView `URL` on the main thread.
            let url = unsafe { web.URL() }?;
            url.absoluteString().map(|url| url.to_string())
        });
        let left = app
            .state::<Shared>()
            .model()
            .leave_not_private(&id, shown.as_deref());
        if left.is_some() {
            emit_state(app);
            refresh(app);
        }
    });
}

/// "Open anyway" on the notice for `url`: its host opens in the tab's room
/// until the app quits, and the page loads.
pub(crate) fn open_not_private(app: &AppHandle, id: String, url: String) {
    on_main(app, move |app| {
        let Some(host) = url::Url::parse(&url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        else {
            return;
        };
        let private = {
            let shared = app.state::<Shared>();
            let model = shared.model();
            model.tab(&id).is_some_and(|tab| tab.private)
        };
        let room = room_key(app, &id, private);
        WITHOUT_HTTPS.with_borrow_mut(|kept| {
            kept.tries.remove(&id);
            kept.opened.insert((room, host));
        });
        // The notice goes once the page starts to load.
        let _ = super::ops::navigate(app, id, &url);
    });
}

/// Runs `work` on a later turn of the main queue, never inside the caller,
/// so a WebKit callback hands its answer back first. Public Foundation API:
/// `NSOperationQueue.mainQueue` `addOperationWithBlock:`.
fn on_next_main_turn(_mtm: MainThreadMarker, work: impl FnOnce() + 'static) {
    let Some(class) = objc2::runtime::AnyClass::get(c"NSOperationQueue") else {
        return;
    };
    let work: Cell<Option<Box<dyn FnOnce()>>> = Cell::new(Some(Box::new(work)));
    let block = block2::RcBlock::new(move || {
        if let Some(work) = work.take() {
            work();
        }
    });
    // SAFETY: NSOperationQueue `mainQueue` (never nil) and
    // `addOperationWithBlock:` with a block taking and returning nothing;
    // the queue copies the block. The main queue runs it on the main thread,
    // where `_mtm` shows this call is too.
    unsafe {
        let queue: Retained<AnyObject> = msg_send![class, mainQueue];
        let () = msg_send![&*queue, addOperationWithBlock: &*block];
    }
}

/// A main-frame navigation to a built-in test page's address. The app's own
/// load passes. WebKit would fetch the address for a reload or a step
/// through history, and it never resolves, so the app loads the page again
/// instead. A page's link or form does not reach it.
fn test_page_policy(
    app: &AppHandle,
    id: &str,
    url: String,
    action: &AppleNavigationAction,
) -> bool {
    match action.navigation_type {
        AppleNavigationType::Other => true,
        AppleNavigationType::Reload | AppleNavigationType::BackForward => {
            let id = id.to_owned();
            on_main(app, move |_| {
                PAGES.with_borrow(|pages| {
                    if let Some(page) = pages.views.get(&id) {
                        load(&page.view, &id, &url);
                    }
                });
            });
            false
        }
        _ => false,
    }
}

/// What a person is told when a page did not load.
fn failure_text(failure: NavigationFailure) -> &'static str {
    match failure {
        NavigationFailure::Offline => "You are offline. Check Wi-Fi or mobile data.",
        NavigationFailure::HostNotFound => "This site's address was not found.",
        NavigationFailure::Unreachable => "This site did not accept the connection.",
        NavigationFailure::TimedOut => "This site took too long to answer.",
        NavigationFailure::Insecure | NavigationFailure::Certificate(_) => {
            "A secure connection to this site could not be made."
        }
        NavigationFailure::Blocked => "Content blocking stopped this page.",
        _ => "This page could not be opened.",
    }
}

/// The page's load failed: the chrome shows why, with a retry, in place of
/// the page view.
fn load_failed(app: &AppHandle, id: &str, failure: NavigationFailure) {
    // An https try in place of a page without https: the notice shows for
    // the address asked for, and its host is not tried again.
    let tried = WITHOUT_HTTPS.with_borrow_mut(|kept| {
        let asked = kept.tries.remove(id)?;
        if let Some(host) = asked.host_str() {
            kept.failed.insert(host.to_ascii_lowercase());
        }
        Some(asked)
    });
    if let Some(asked) = tried {
        show_not_private(app, id, asked.as_str());
        return;
    }
    let changed = app
        .state::<Shared>()
        .model()
        .fail_load(id, failure_text(failure));
    if changed {
        emit_state(app);
        refresh(app);
    }
}

/// Where the active page goes in `root`, once the chrome reported a layout.
fn placement(root: &objc2_ui_kit::UIView, layout: Option<Layout>) -> Option<Placement> {
    let bounds = root.bounds();
    layout?.placement(bounds.size.width, bounds.size.height)
}

fn cg_rect(rect: PageRect) -> CGRect {
    CGRect {
        origin: CGPoint::new(rect.x, rect.y),
        size: CGSize::new(rect.width, rect.height),
    }
}

/// What rounding a page's size reads of the window in `root`: its safe
/// area (never the keyboard, which leaves it as it is), its device pixels
/// per point, and whether this is an iPhone.
fn fit_of(root: &objc2_ui_kit::UIView) -> Fit {
    let size = root.bounds().size;
    let inset = root.safeAreaInsets();
    // SAFETY: UIView `traitCollection` and UITraitCollection
    // `displayScale` (iOS 8), on the main thread.
    let scale: f64 = unsafe {
        let traits: Retained<AnyObject> = msg_send![root, traitCollection];
        msg_send![&*traits, displayScale]
    };
    Fit {
        safe: PageRect {
            x: inset.left,
            y: inset.top,
            width: (size.width - inset.left - inset.right).max(0.0),
            height: (size.height - inset.top - inset.bottom).max(0.0),
        },
        // Unknown (0): whole points, which a 2x or 3x screen also lands on.
        scale: if scale > 0.0 { scale } else { 1.0 },
        phone: !super::split_host::is_pad(),
    }
}

/// Where `page` goes in `placed`: at a common size when its room rounds
/// the page size (`Placement::rounded`). An applet never is: it is a
/// whole-screen app the person chose, in no room.
fn sized(page: &Page, placed: &Placement, applet: bool, fit: Option<Fit>) -> Placement {
    match fit {
        Some(fit) if page.protection.round_page_size && !applet => placed.rounded(fit, page.zoom),
        _ => placed.clone(),
    }
}

/// Puts page `page` where `placed` says and cuts it to its visible parts.
fn show(page: &mut Page, placed: &Placement) {
    let web = page.view.webview();
    web.setFrame(cg_rect(placed.frame));
    let parts = placed.visible_in_frame();
    if parts != page.mask {
        page_host::mask(&web, parts.as_deref());
        page.mask = parts;
    }
    web.setHidden(false);
}

/// Hides tab `id`'s page view. A page leaving the screen is captured
/// first, as it last looked, for its card in the tab grid. The capture asks
/// for no screen update, so WebKit takes it inside the call from what is on
/// screen now; the hide below is committed only when this turn ends.
fn hide(app: &AppHandle, id: &str, page: &Page) {
    let web = page.view.webview();
    if !web.isHidden() {
        super::previews::capture(app, id, &web);
    }
    web.setHidden(true);
}

/// Loads `url` in tab `id`'s `view`. A built-in test page comes from the app
/// itself, under its own address, so it reloads and restores like any page.
/// An applet address loaded here is the app's own load, so its navigation
/// is admitted (`applet_door::expect_load`).
fn load(view: &wry::WebView, id: &str, url: &str) {
    super::applet_door::expect_load(id, url);
    let Some(html) = test_pages::builtin_html(url) else {
        if let Err(error) = view.load_url(url) {
            eprintln!("ro-mobile: page not loaded: {error}");
        }
        return;
    };
    let Some(base) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    let html = NSString::from_str(html);
    let web = view.webview();
    // SAFETY: WKWebView `loadHTMLString:baseURL:` with a string and a URL,
    // on the main thread; the navigation it returns is not needed.
    unsafe {
        let _: Option<Retained<AnyObject>> =
            msg_send![&*web, loadHTMLString: &*html, baseURL: &*base];
    }
}

/// A tab not loading when its view is made was restored at launch. The view
/// is built in `store`: a private tab's in memory, a sign-in set's own
/// (`WKWebsiteDataStore(forIdentifier:)`, iOS 17), or the default one. It
/// keeps its room's `protection`.
fn create(app: &AppHandle, pages: &mut Pages, shown: &Showing) {
    let (id, url, private, restored, store, protection) = (
        shown.id.as_str(),
        shown.url.as_str(),
        shown.private,
        shown.restored,
        shown.store,
        shown.protection,
    );
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        eprintln!("ro-mobile: no main window for a page");
        return;
    };
    let load_id = id.to_owned();
    let navigations = Rc::new(Cell::new(protection));
    let policy_protection = Rc::clone(&navigations);
    let preferences_protection = Rc::clone(&navigations);
    let policy_app = app.clone();
    let policy_id = id.to_owned();
    let failed_app = app.clone();
    let failed_id = id.to_owned();
    let door_app = app.clone();
    let icon_app = app.clone();
    // What the app has learned of the pencil so far seeds the page's
    // `appletHost.pencil`.
    let support = support_script(pencil::capabilities());
    // No address yet: the view first takes its place and gets its delegates,
    // so the first load already shows in the right rect and can open dialogs.
    let mut builder = WebViewBuilder::new()
        .with_incognito(private || store == Store::Private)
        .with_global_privacy_control(GLOBAL_PRIVACY_CONTROL.load(Ordering::Relaxed));
    // Pages see the user agent Safari sends on this device.
    if let Some(name) = super::application_name() {
        builder = builder.with_application_name_for_user_agent(&name);
    }
    if let Store::Set(identifier) = store {
        builder = builder.with_data_store_identifier(identifier);
    }
    let built = builder
        .with_initialization_script_for_main_only(crate::applet::calls::door_script(), true)
        .with_initialization_script_for_main_only(&support, true)
        .with_asynchronous_custom_protocol(
            crate::applet::APPLET_SCHEME.into(),
            super::applet_host::scheme_handler(app.clone(), id.to_owned()),
        )
        .with_back_forward_navigation_gestures(true)
        .with_apple_navigation_action_handler(move |url, action| {
            if test_pages::builtin_html(&url).is_some() && action.target_is_main_frame == Some(true)
            {
                return test_page_policy(&policy_app, &policy_id, url, &action);
            }
            navigation_policy(
                &policy_app,
                &policy_id,
                private,
                url,
                action,
                &policy_protection.get(),
            )
        })
        // A strict room: no Referer to another site, and the signal on.
        .with_apple_navigation_preferences_handler(move |target, action| {
            navigation_preferences(&preferences_protection.get(), target, action)
        })
        .with_navigation_failure_handler(move |_, failure, _| {
            load_failed(&failed_app, &failed_id, failure);
        })
        .with_on_page_load_handler(move |event, url| {
            // wry reports `Started` at WebKit's commit of a new main-frame
            // document: what the old page asked of the pencil ends.
            if matches!(event, PageLoadEvent::Started) {
                // A page committed: an https try in its place is over.
                WITHOUT_HTTPS.with_borrow_mut(|kept| kept.tries.remove(&load_id));
                pencil_page::document_changed(&load_id);
                super::applet_door::document_changed(&door_app, &load_id, &url);
            }
            if matches!(event, PageLoadEvent::Finished) {
                let observer = PAGES
                    .try_with(|pages| {
                        pages
                            .try_borrow()
                            .ok()
                            .and_then(|pages| pages.views.get(&load_id).map(|p| p.observer.clone()))
                    })
                    .ok()
                    .flatten();
                if let Some(observer) = observer {
                    observer.loaded(&url);
                }
                let web = PAGES
                    .try_with(|pages| {
                        pages
                            .try_borrow()
                            .ok()
                            .and_then(|pages| pages.views.get(&load_id).map(|p| p.view.webview()))
                    })
                    .ok()
                    .flatten();
                if let Some(web) = web {
                    super::site_icons::page_loaded(&icon_app, &url, private, web);
                }
            }
        })
        .build_as_child(&window);
    let view = match built {
        Ok(view) => view,
        Err(error) => {
            eprintln!("ro-mobile: page view not made: {error}");
            return;
        }
    };
    let web = view.webview();
    // Apple's fraudulent-website warning, as the person chose it, before the
    // view's first load. The view's preferences object is the one its
    // configuration holds, so the setting reaches the page.
    // SAFETY: public WKWebView and WKPreferences properties, on the main
    // thread.
    unsafe {
        web.configuration()
            .preferences()
            .setFraudulentWebsiteWarningEnabled(FRAUD_WARNINGS.load(Ordering::Relaxed))
    };
    // The page keeps its margins to the window's edges when the window
    // turns; the chrome then reports the new insets.
    web.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    web.setHidden(true);
    // wry put the view in the window's root view; it moves into the page
    // host, over the chrome and under the navigation button.
    let Some(root) = web.superview() else {
        eprintln!("ro-mobile: a page view has no window");
        return;
    };
    page_host::adopt(app, &root, &web);
    if pages.gate.active() {
        if let Some(rules) = &pages.rules {
            // SAFETY: a compiled rule list added to this view's controller,
            // on the main thread.
            unsafe { view.manager().addContentRuleList(rules) };
        }
    }
    // A room that turns the cookie-banner list on gets it before the load,
    // when it is ready; the load never waits for it.
    let cookie_list = match &pages.cookie_rules {
        Some(rules)
            if pages
                .optional
                .carries(pages.gate.active(), protection.cookie_banners) =>
        {
            // SAFETY: a compiled rule list added to this view's controller,
            // on the main thread.
            unsafe { view.manager().addContentRuleList(rules) };
            true
        }
        _ => false,
    };
    let ui = PageUiDelegate::install(mtm, app.clone(), id.to_owned(), private, &web);
    ui::enable_find(&web);
    if let Some(placed) = placement(&root, pages.layout) {
        web.setFrame(cg_rect(placed.frame));
    }
    ui::enable_swipes(&web);
    pencil::attach(mtm, app, &web, &root);
    pencil_page::attach(mtm, id, &view);
    super::page_touch::attach(mtm, id, &web);
    super::applet_door::attach(mtm, app, id, &view);
    let observer = PageObserver::new(
        mtm,
        app.clone(),
        id.to_owned(),
        private,
        restored,
        store,
        web,
    );
    // With blocking on and the rule list not attached yet, the load waits
    // (`blocker_gate`); the rules attached above are in place before it.
    if pages.gate.request(id, url) {
        load(&view, id, url);
    }
    publish_blocker(app, pages.gate.status());
    pages.views.insert(
        id.to_owned(),
        Page {
            observer,
            _ui: ui,
            view: Rc::new(view),
            mask: None,
            zoom: 1.0,
            store,
            protection,
            cookie_list,
            navigations,
        },
    );
    want_cookie_list(app, pages);
}

/// The preferences one admitted navigation of a page loads with: what its
/// room asks of it (`protection::navigation_choices`). Public WebKit API
/// from iOS 27 (`WKWebpagePreferences` `alternateRequest`,
/// `overrideReferrer` and `globalPrivacyControlEnabled`); wry sends each
/// only where WebKit has it.
fn navigation_preferences(
    protection: &EffectiveProtection,
    target: &str,
    action: &AppleNavigationAction,
) -> wry::AppleNavigationPreferences {
    use protection::ReferrerCut;
    let source = action
        .source
        .as_ref()
        .and_then(|source| protection::origin_address(&source.scheme, &source.host, source.port));
    let choices = protection::navigation_choices(
        source.as_deref(),
        target,
        navigation_kind(action.navigation_type),
        action.is_get,
        protection,
    );
    wry::AppleNavigationPreferences {
        override_referrer: (choices.referrer == ReferrerCut::Header).then(String::new),
        load_without_referrer: choices.referrer == ReferrerCut::Request,
        global_privacy_control: choices.force_gpc.then_some(true),
    }
}

/// WebKit's cause of a navigation, as the core names it.
fn navigation_kind(kind: AppleNavigationType) -> NavigationKind {
    match kind {
        AppleNavigationType::LinkActivated => NavigationKind::Link,
        AppleNavigationType::FormSubmitted => NavigationKind::FormSubmitted,
        AppleNavigationType::BackForward => NavigationKind::BackForward,
        AppleNavigationType::Reload => NavigationKind::Reload,
        AppleNavigationType::FormResubmitted => NavigationKind::FormResubmitted,
        AppleNavigationType::Other => NavigationKind::Other,
    }
}

/// Where a tab's page may be built, as far as is known.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageStore {
    /// Build it in this store.
    In(Store),
    /// The spaces are still opening: the view waits, and nothing is dropped.
    Unknown,
    /// Its space's sign-ins are not available here (the Mac stopped sending
    /// them): no view at all, so the page never opens with other sign-ins.
    /// The chrome shows a plain message instead.
    Waiting,
}

/// The data store tab `tab`'s page belongs in. An applet is in no space.
fn store_of(app: &AppHandle, tab: &crate::contract::Tab) -> PageStore {
    if tab.private {
        return PageStore::In(Store::Private);
    }
    if crate::applet::is_applet_url(&tab.url) {
        return PageStore::In(Store::Default);
    }
    let shared = app.state::<Shared>();
    match shared.library() {
        None => PageStore::Unknown,
        Some(library) => library
            .store_of(&tab.id, false)
            .map_or(PageStore::Waiting, PageStore::In),
    }
}

/// Drops tab `id`'s page view and what is attached to it.
fn drop_view(app: &AppHandle, pages: &mut Pages, id: &str) {
    pencil_page::detach(id);
    super::applet_door::detach(app, id);
    super::page_touch::detach(id);
    pages.gate.forget(id);
    pages.views.remove(id);
}

/// A tab that shows a page view: not the start page, not a failed load.
struct Showing {
    id: String,
    url: String,
    private: bool,
    /// Not loading when its view is made: it was restored at launch.
    restored: bool,
    store: Store,
    protection: EffectiveProtection,
}

fn showing(app: &AppHandle, tab: &crate::contract::Tab, settings: &Settings) -> Option<Showing> {
    if tab.error.is_some() || tab.not_private.is_some() || blank(&tab.url) {
        return None;
    }
    let PageStore::In(store) = store_of(app, tab) else {
        return None;
    };
    Some(Showing {
        id: tab.id.clone(),
        url: tab.url.clone(),
        private: tab.private,
        restored: !tab.loading,
        store,
        protection: protection_of(app, tab, settings),
    })
}

/// What tab `tab`'s page gets from its room's protection and the app
/// `settings`. An applet is in no room, and a tab whose room is not known
/// yet has none: both get the app settings.
fn protection_of(
    app: &AppHandle,
    tab: &crate::contract::Tab,
    settings: &Settings,
) -> EffectiveProtection {
    let shared = app.state::<Shared>();
    match shared.library() {
        Some(library) if !crate::applet::is_applet_url(&tab.url) => {
            library.effective_of(&tab.id, settings)
        }
        _ => protection::resolve(
            &RoomProtection::default(),
            &settings.protection_defaults(),
            None,
        ),
    }
}

/// Gives tab `id`'s page view, when it has one, what its room's protection
/// now gives it: its next navigation follows it, and it never reloads the
/// page. A change of "Round page size" resizes it at once.
pub(crate) fn set_protection(app: &AppHandle, id: String, protection: EffectiveProtection) {
    on_main(app, move |app| {
        let _ = PAGES.try_with(|pages| {
            let Ok(mut pages) = pages.try_borrow_mut() else {
                return;
            };
            let Some(page) = pages.views.get_mut(&id) else {
                return;
            };
            if page.protection == protection {
                return;
            }
            let resize = page.protection.round_page_size != protection.round_page_size;
            page.protection = protection;
            // Its navigations follow from the next one on.
            page.navigations.set(protection);
            // The page takes its new size now; nothing else changes until
            // it loads again.
            if resize {
                place(app, &mut pages);
            }
        });
        sync_cookie_list(app);
    });
}

/// Works out every tab's protection again and gives it to its page view:
/// after an exchange with the Mac, a room's edit, a tab's move to another
/// room, or a change of the app settings.
pub(crate) fn update_protection(app: &AppHandle) {
    let fresh: Vec<(String, EffectiveProtection)> = {
        let shared = app.state::<Shared>();
        let model = shared.model();
        let settings = model.settings;
        model
            .snapshot()
            .tabs
            .iter()
            .map(|tab| (tab.id.clone(), protection_of(app, tab, &settings)))
            .collect()
    };
    for (id, protection) in fresh {
        set_protection(app, id, protection);
    }
    // A room's forget on quit may have changed with it.
    super::forget::chosen(app);
}

/// The panes that show, with what each shows, in reading order: its tab,
/// its view when it has one, and its name for VoiceOver.
struct SplitNow {
    split: PaneSplit,
    focused: String,
    /// The window's size, which the panes fit.
    window: (f64, f64),
    panes: Vec<(String, Option<Showing>, String)>,
}

fn place(app: &AppHandle, pages: &mut Pages) {
    let root = page_host::prepare(app);
    // Only an iPad shows panes, and only a window big enough for them.
    let window = root
        .as_ref()
        .filter(|_| super::split_host::is_pad())
        .map(|root| {
            let size = root.bounds().size;
            (size.width, size.height)
        });
    let (active, split, fits_changed, stale) = {
        let shared = app.state::<Shared>();
        let mut model = shared.model();
        let changed = model.set_window(window);
        let settings = model.settings;
        // A view whose tab now belongs in another store (moved to a space
        // with other sign-ins, or its space changed them) is built anew; one
        // whose sign-ins are not available here goes until they are.
        let stale: Vec<String> = pages
            .views
            .iter()
            .filter(|(id, page)| {
                model.tab(id).is_some_and(|tab| match store_of(app, tab) {
                    PageStore::In(store) => store != page.store,
                    PageStore::Waiting => true,
                    PageStore::Unknown => false,
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        let active = model
            .active_id()
            .and_then(|id| model.tab(id))
            .and_then(|tab| showing(app, tab, &settings));
        let split = model
            .split_shown()
            .then(|| model.split().cloned())
            .flatten();
        let split = split
            .zip(model.active_id().map(str::to_owned))
            .zip(window)
            .map(|((split, focused), window)| {
                let panes = split
                    .tabs()
                    .into_iter()
                    .map(|id| {
                        let tab = model.tab(id);
                        let name = tab
                            .map_or_else(String::new, |tab| split::pane_name(&tab.url, &tab.title));
                        (
                            id.to_owned(),
                            tab.and_then(|tab| showing(app, tab, &settings)),
                            name,
                        )
                    })
                    .collect();
                SplitNow {
                    split,
                    focused,
                    window,
                    panes,
                }
            });
        (active, split, changed, stale)
    };
    for id in &stale {
        drop_view(app, pages, id);
    }
    if fits_changed {
        // The chrome hears whether the panes show and where one more could
        // go. `emit_state` never touches the page map, so it may run here.
        on_main(app, emit_state);
    }
    if let (Some(split), Some(root)) = (split, root.as_ref()) {
        if place_split(app, pages, root, split) {
            return;
        }
    }
    super::split_host::update(app, None);
    set_pane_rects(app, Vec::new());
    if let Some(shown) = &active {
        // A store being wiped for forget on quit makes its page wait.
        if !pages.views.contains_key(&shown.id) && super::forget::may_build(app, shown.store) {
            create(app, pages, shown);
        }
    }
    // An applet in front takes the bare whole screen, whatever the page
    // layout says (`Layout::for_applet`).
    let applet = active
        .as_ref()
        .is_some_and(|shown| crate::applet::is_applet_url(&shown.url));
    let layout = if applet {
        pages.layout.map(Layout::for_applet)
    } else {
        pages.layout
    };
    let shown_id = active.map(|shown| shown.id);
    let fit = root.as_deref().map(fit_of);
    let placed = root.and_then(|root| {
        if applet {
            let bounds = root.bounds();
            pages
                .layout?
                .applet_placement(bounds.size.width, bounds.size.height)
        } else {
            placement(&root, pages.layout)
        }
    });
    let mut showing = None;
    let gate = &pages.gate;
    for (id, page) in &mut pages.views {
        let at = placed
            .as_ref()
            .filter(|_| shown_id.as_deref() == Some(id.as_str()));
        // A view whose load waits for the rule list stays hidden: the chrome
        // says why in its place.
        match gate.shown_at(id, at) {
            Some(placed) => {
                let placed = sized(page, placed, applet, fit);
                show(page, &placed);
                showing = Some(placed);
            }
            // Hidden, never dropped: a page, an applet above all, keeps its
            // state while another is in front. Only closing its tab drops it.
            _ => hide(app, id, page),
        }
    }
    page_host::update(layout, showing, applet);
}

/// Tells the chrome where each pane shows, so it draws a start page or a
/// failed load inside its own pane. `emit_state` never touches the page
/// map, so this may run inside a borrow of it.
fn set_pane_rects(app: &AppHandle, rects: Vec<PaneRect>) {
    if app.state::<Shared>().model().set_pane_rects(rects) {
        on_main(app, emit_state);
    }
}

/// Shows the panes of `now` in the page area, an applet in its pane like
/// any page. False when they cannot show (a sheet hides the page area, or
/// the window is too small): the focused pane then shows alone.
fn place_split(
    app: &AppHandle,
    pages: &mut Pages,
    root: &objc2_ui_kit::UIView,
    now: SplitNow,
) -> bool {
    let Some(base) = placement(root, pages.layout) else {
        return false;
    };
    let Some(layout) = now.split.layout(now.window, base.frame) else {
        return false;
    };
    let mut placed: HashMap<String, Placement> = HashMap::new();
    let mut applets = HashSet::new();
    let mut names = Vec::with_capacity(now.panes.len());
    for (id, shown, name) in now.panes {
        names.push((id.clone(), name));
        let Some(shown) = shown else {
            continue;
        };
        if crate::applet::is_applet_url(&shown.url) {
            applets.insert(id.clone());
        }
        if !pages.views.contains_key(&id) && super::forget::may_build(app, shown.store) {
            create(app, pages, &shown);
        }
        if let Some(pane) = layout.rect_of(&id).and_then(|rect| base.pane(rect)) {
            placed.insert(id, pane);
        }
    }
    let mut views = Vec::with_capacity(placed.len());
    let fit = Some(fit_of(root));
    let gate = &pages.gate;
    for (id, page) in &mut pages.views {
        // A pane whose load waits for the rule list stays hidden, as in
        // `place`. A rounded page sits centred in its pane.
        match gate.shown_at(id, placed.get(id)) {
            Some(pane) => {
                show(page, &sized(page, pane, applets.contains(id), fit));
                views.push((id.clone(), page.view.webview().into_super().into_super()));
            }
            _ => hide(app, id, page),
        }
    }
    let rects = layout
        .panes
        .iter()
        .map(|(id, at)| PaneRect {
            id: id.clone(),
            x: at.x,
            y: at.y,
            width: at.width,
            height: at.height,
        })
        .collect();
    set_pane_rects(app, rects);
    page_host::update(pages.layout, Some(base.clone()), false);
    super::split_host::update(
        app,
        Some(super::split_host::Shown {
            layout,
            focused: now.focused,
            names,
            views,
            bounds: base.visible_bounds(),
            touches: base.touches,
        }),
    );
    true
}

/// The tab whose shown page view holds `view` (the view itself or one
/// inside it), in a split that shows. On the main thread.
pub(crate) fn pane_holding(view: &objc2_ui_kit::UIView) -> Option<String> {
    PAGES
        .try_with(|pages| {
            let pages = pages.try_borrow().ok()?;
            pages.views.iter().find_map(|(id, page)| {
                let web = page.view.webview();
                // SAFETY: UIView `isDescendantOfView:`, on the main thread.
                let inside: bool = unsafe { msg_send![view, isDescendantOfView: &*web] };
                (inside && !web.isHidden()).then(|| id.clone())
            })
        })
        .ok()
        .flatten()
}

/// Removes the page view of tab `id` and shows the active tab.
pub(crate) fn close(app: &AppHandle, id: String) {
    on_main(app, move |app| {
        PAGES.with_borrow_mut(|pages| {
            ASKED.with_borrow_mut(|asked| asked.remove(&id));
            TRACKING_CODES.with_borrow_mut(|states| states.remove(&id));
            WITHOUT_HTTPS.with_borrow_mut(|kept| kept.tries.remove(&id));
            drop_view(app, pages, &id);
            place(app, pages);
        });
    });
}

/// Removes the stores of deleted sign-in sets from this device, and every
/// sign-in they held. A view still in one goes first: WebKit removes only a
/// store no view uses. A store not removed now (still in use) goes at the
/// next launch's sweep ([`sweep_stores`]).
pub(crate) fn remove_stores(app: &AppHandle, stores: Vec<[u8; 16]>) {
    if stores.is_empty() {
        return;
    }
    on_main(app, move |app| {
        PAGES.with_borrow_mut(|pages| {
            let held: Vec<String> = pages
                .views
                .iter()
                .filter(|(_, page)| matches!(page.store, Store::Set(id) if stores.contains(&id)))
                .map(|(id, _)| id.clone())
                .collect();
            for id in &held {
                drop_view(app, pages, id);
            }
            place(app, pages);
        });
        for store in stores {
            remove_store(store);
        }
    });
}

fn remove_store(store: [u8; 16]) {
    <wry::WebView as WebViewExtDarwin>::remove_data_store(&store, |result| {
        if let Err(error) = result {
            eprintln!("ro-mobile: a sign-in store was not removed: {error}");
        }
    });
}

/// Removes every sign-in store on this device that no set names: what a
/// removal missed (the app stopped first, a view still held it) or a set of
/// a Mac this device no longer syncs with. `known` is the full list of
/// sets, so call it only when the Mac takes sign-ins; a store a view still
/// uses stays.
pub(crate) fn sweep_stores(app: &AppHandle, known: HashSet<[u8; 16]>) {
    let handle = app.clone();
    on_main(app, move |_| {
        let fetched =
            <wry::WebView as WebViewExtDarwin>::fetch_data_store_identifiers(move |ids| {
                on_main(&handle, move |_| {
                    let used: HashSet<[u8; 16]> = PAGES.with_borrow(|pages| {
                        pages
                            .views
                            .values()
                            .filter_map(|page| match page.store {
                                Store::Set(id) => Some(id),
                                Store::Private | Store::Default => None,
                            })
                            .collect()
                    });
                    for id in ids {
                        if !known.contains(&id) && !used.contains(&id) {
                            remove_store(id);
                        }
                    }
                });
            });
        if let Err(error) = fetched {
            eprintln!("ro-mobile: sign-in stores not listed: {error}");
        }
    });
}

/// Shows the active tab's page, making it when needed, and hides the rest.
pub(crate) fn refresh(app: &AppHandle) {
    on_main(app, |app| PAGES.with_borrow_mut(|pages| place(app, pages)));
}

pub(crate) fn set_layout(app: &AppHandle, layout: Layout) {
    on_main(app, move |app| {
        PAGES.with_borrow_mut(|pages| {
            pages.layout = Some(layout.sanitized());
            place(app, pages);
        });
    });
}

/// Loads `url` in tab `id`'s view, or makes the view when it has none.
/// The person chose this address: the tab may ask a pairing question again.
pub(crate) fn navigate(app: &AppHandle, id: String, url: String) {
    on_main(app, move |app| {
        ASKED.with_borrow_mut(|asked| asked.remove(&id));
        WITHOUT_HTTPS.with_borrow_mut(|kept| kept.tries.remove(&id));
        PAGES.with_borrow_mut(|pages| {
            if let Some(page) = pages.views.get(&id) {
                if pages.gate.request(&id, &url) {
                    load(&page.view, &id, &url);
                }
                publish_blocker(app, pages.gate.status());
            }
            place(app, pages);
        });
    });
}

pub(crate) fn act(app: &AppHandle, id: String, action: PageAction) {
    on_main(app, move |app| {
        // Stop on a page whose load waits for the rule list drops that load,
        // so it does not start later; the view shows again. Back, forward
        // and reload leave it waiting (`blocker_gate`).
        if matches!(action, PageAction::Stop)
            && PAGES.with_borrow_mut(|pages| pages.gate.forget(&id))
        {
            refresh(app);
        }
        // Clone the view out first: these calls report through key-value
        // observing at once, and that handler must find the map free.
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        let Some(web) = web else {
            return;
        };
        // SAFETY: WKWebView navigation methods, on the main thread; the
        // navigations they return are not needed.
        unsafe {
            match action {
                PageAction::Back => drop(web.goBack()),
                PageAction::Forward => drop(web.goForward()),
                PageAction::Reload => drop(web.reload()),
                PageAction::Stop => web.stopLoading(),
            }
        }
    });
}

/// Gives the keyboard focus to the active tab's page, once it shows, so
/// arrows and Space scroll it, as after a tab switch in Safari.
pub(crate) fn focus_active(app: &AppHandle) {
    on_main(app, |app| {
        if !focus_shown(app) {
            super::keys::ensure_focus(app);
        }
    });
}

/// Gives the keyboard focus to the page shown now; false when no page view
/// shows. On the main thread.
pub(crate) fn focus_shown(app: &AppHandle) -> bool {
    let web = shown_view(app);
    web.is_some_and(|web| {
        // SAFETY: UIResponder `becomeFirstResponder`, on the main thread.
        unsafe { msg_send![&*web, becomeFirstResponder] }
    })
}

/// The active tab's page view while it shows. On the main thread.
fn shown_view(app: &AppHandle) -> Option<Retained<WryWebView>> {
    let id = app
        .state::<Shared>()
        .model()
        .active_id()
        .map(str::to_owned)?;
    PAGES
        .try_with(|pages| {
            let pages = pages.try_borrow().ok()?;
            let web = pages.views.get(&id)?.view.webview();
            (!web.isHidden()).then_some(web)
        })
        .ok()
        .flatten()
}

/// Zooms tab `id`'s page in, out or back to actual size.
pub(crate) fn zoom(app: &AppHandle, id: String, shortcut: Shortcut) {
    on_main(app, move |app| {
        let changed = PAGES.with_borrow_mut(|pages| {
            let page = pages.views.get_mut(&id)?;
            page.zoom = shortcuts::zoom_after(shortcut, page.zoom);
            Some((
                page.view.webview(),
                page.zoom,
                page.protection.round_page_size,
            ))
        });
        if let Some((web, zoom, rounded)) = changed {
            // SAFETY: WKWebView `setPageZoom:` (iOS 14), on the main thread.
            unsafe {
                let () = msg_send![&*web, setPageZoom: zoom];
            }
            // A rounded page keeps its common size in CSS px at the new zoom.
            if rounded {
                refresh(app);
            }
            ui::announce(&format!("Zoom {:.0} percent", zoom * 100.0));
        }
    });
}

/// Tells the keyboard test page, when it is the shown page, that the app
/// took `shortcut` on `keys`. No other page hears of it. On the main thread.
pub(crate) fn tell_test_page(app: &AppHandle, shortcut: Shortcut, keys: Option<&(String, isize)>) {
    let testing = {
        let shared = app.state::<Shared>();
        let model = shared.model();
        model
            .active_id()
            .and_then(|id| model.tab(id))
            .is_some_and(|tab| tab.url == KEYBOARD_TEST_URL)
    };
    if !testing {
        return;
    }
    let (input, modifiers) =
        keys.map_or((None, 0), |(input, flags)| (Some(input.as_str()), *flags));
    let script = test_pages::shortcut_script(&shortcut.id(), shortcut.title(), input, modifiers);
    run_in_active(app, |_| script);
}

/// Goes to the next or previous match of the find bar over tab `id`'s page.
pub(crate) fn find_step(app: &AppHandle, id: String, forward: bool) {
    on_main(app, move |_| {
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        if let Some(web) = web {
            ui::find_step(&web, forward);
        }
    });
}

/// Opens the share sheet for tab `id`'s page.
pub(crate) fn share(app: &AppHandle, id: String, url: String) {
    on_main(app, move |_| {
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        if let Some(web) = web {
            ui::share(&web, &url);
        }
    });
}

/// Shows the find bar over tab `id`'s page.
pub(crate) fn find(app: &AppHandle, id: String) {
    on_main(app, move |_| {
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        if let Some(web) = web {
            ui::find(&web);
        }
    });
}

/// Turns tab `id`'s back and forward swipes on or off; a development check.
#[cfg(debug_assertions)]
pub(crate) fn set_swipes(app: &AppHandle, id: String, on: bool) {
    on_main(app, move |_| {
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        if let Some(web) = web {
            // SAFETY: a WKWebView property setter, on the main thread.
            unsafe {
                let () = objc2::msg_send![&*web, setAllowsBackForwardNavigationGestures: on];
            }
        }
    });
}

/// Gesture recognizers of tab `id`'s page view; a development check.
#[cfg(debug_assertions)]
pub(crate) fn gestures(
    app: &AppHandle,
    id: String,
    done: impl FnOnce(Vec<String>) + Send + 'static,
) {
    on_main(app, move |_| {
        let web = PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()));
        done(web.map(|web| ui::gestures(&web)).unwrap_or_default());
    });
}

/// Tab `id`'s page zoom and its find bar; a development check.
#[cfg(debug_assertions)]
pub(crate) fn page_state(
    app: &AppHandle,
    id: String,
    done: impl FnOnce(serde_json::Value) + Send + 'static,
) {
    on_main(app, move |_| {
        let found = PAGES.with_borrow(|pages| {
            pages.views.get(&id).map(|page| {
                let web = page.view.webview();
                // SAFETY: WKWebView `pageZoom` (iOS 14), on the main thread.
                let zoom: f64 = unsafe { msg_send![&*web, pageZoom] };
                let (find_visible, find_index, find_count) = ui::find_visible(&web);
                let frame = web.frame();
                serde_json::json!({
                    "protection": page.protection,
                    "frame": [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height],
                    "cookie_list": page.cookie_list,
                    "zoom": page.zoom,
                    "pageZoom": zoom,
                    "findVisible": find_visible,
                    "findIndex": find_index,
                    "findCount": find_count,
                    "chainReachesHost": super::keys::chain_reaches_host(&web),
                })
            })
        });
        done(found.unwrap_or(serde_json::Value::Null));
    });
}

/// The active tab's page view, when it has one; a development check. On
/// the main thread.
#[cfg(debug_assertions)]
pub(crate) fn active_view(app: &AppHandle) -> Option<Retained<WryWebView>> {
    let id = app
        .state::<Shared>()
        .model()
        .active_id()
        .map(str::to_owned)?;
    PAGES.with_borrow(|pages| pages.views.get(&id).map(|p| p.view.webview()))
}

/// Runs the script `make` builds in the shown page a pencil event goes to:
/// the one under `point` of view `from` when it is over a shown page (in a
/// split, either pane), else the active tab's. `make` hears whether the
/// point goes with the event (`split::pencil_target`). On the main thread.
pub(crate) fn run_in_pencil_target(
    app: &AppHandle,
    at: Option<(&objc2_ui_kit::UIView, CGPoint)>,
    make: impl FnOnce(&WryWebView, bool) -> String,
) {
    let active = {
        let shared = app.state::<Shared>();
        let model = shared.model();
        model.active_id().map(str::to_owned)
    };
    let Some(active) = active else {
        return;
    };
    let _ = PAGES.try_with(|pages| {
        let Ok(pages) = pages.try_borrow() else {
            return;
        };
        let under = at.and_then(|(from, point)| {
            pages.views.iter().find_map(|(id, page)| {
                let web = page.view.webview();
                if web.isHidden() {
                    return None;
                }
                let inside = from.convertPoint_toView(point, Some(&web));
                let size = web.bounds().size;
                let holds = inside.x >= 0.0
                    && inside.y >= 0.0
                    && inside.x < size.width
                    && inside.y < size.height;
                holds.then_some(id.as_str())
            })
        });
        let (target, with_point) = split::pencil_target(&active, under);
        let Some(page) = pages.views.get(target) else {
            return;
        };
        let web = page.view.webview();
        if web.isHidden() {
            return;
        }
        if let Err(error) = page.view.evaluate_script(&make(&web, with_point)) {
            eprintln!("ro-mobile: page event not sent: {error}");
        }
    });
}

/// Runs the script `make` builds in the active tab's page, when that page is
/// shown; otherwise drops it. On the main thread.
pub(crate) fn run_in_active(app: &AppHandle, make: impl FnOnce(&WryWebView) -> String) {
    let id = {
        let shared = app.state::<Shared>();
        let model = shared.model();
        model.active_id().map(str::to_owned)
    };
    let Some(id) = id else {
        return;
    };
    let _ = PAGES.try_with(|pages| {
        let Ok(pages) = pages.try_borrow() else {
            return;
        };
        let Some(page) = pages.views.get(&id) else {
            return;
        };
        let web = page.view.webview();
        if web.isHidden() {
            return;
        }
        if let Err(error) = page.view.evaluate_script(&make(&web)) {
            eprintln!("ro-mobile: page event not sent: {error}");
        }
    });
}

/// Turns content blocking on or off for every page. The first call gives
/// the saved setting; until it comes, page loads wait.
pub(crate) fn set_blocking(app: &AppHandle, enabled: bool) {
    on_main(app, move |app| run_gate(app, |gate| gate.setting(enabled)));
}

/// Starts making the rule list ready, with its time limit; at launch, on
/// the main thread, with the page map free.
pub(crate) fn start_blocker(app: &AppHandle) {
    run_gate(app, Gate::begin);
    super::blocking::start(app);
}

/// The chrome started: it hears again that blocking is not on, if it is not.
/// A notice sent before it listened (a list that fails at launch) is lost.
pub(crate) fn repeat_blocker_notice(app: &AppHandle) {
    on_main(app, |app| {
        if let Some(notice) = PAGES.with_borrow(|pages| pages.gate.standing_notice()) {
            super::emit_notice(app, notice.text());
        }
    });
}

/// The person asks to try the rule list again after a failure, or while it
/// is late.
pub(crate) fn retry_blocker(app: &AppHandle) {
    on_main(app, |app| run_gate(app, Gate::retry));
}

/// The compiled blocker rules are ready; called on the main thread with the
/// page map free, perhaps inside [`blocking::start`](super::blocking::start).
/// They are attached to every view before any waiting load starts.
pub(crate) fn rules_ready(app: &AppHandle, rules: Retained<WKContentRuleList>) {
    PAGES.with_borrow_mut(|pages| pages.rules = Some(rules));
    run_gate(app, Gate::ready);
}

/// The rule list cannot be made; called on the main thread with the page
/// map free, perhaps inside [`blocking::start`](super::blocking::start).
/// Waiting pages load without it, and the person is told.
pub(crate) fn rules_failed(app: &AppHandle) {
    run_gate(app, Gate::failed);
}

/// The app's views, for [`blocker_gate::run`]. Every entry above calls it
/// on the main thread with the page map free: `on_main` runs its work at
/// once when called there, so none may be called inside a borrow of
/// [`PAGES`].
struct GateViews<'a>(&'a AppHandle);

impl blocker_gate::Views for GateViews<'_> {
    fn change(&self, change: impl FnOnce(&mut Gate) -> Plan) -> Plan {
        let (plan, status) = PAGES.with_borrow_mut(|pages| {
            let plan = change(&mut pages.gate);
            if plan.apply_rules {
                apply_rules(pages);
            }
            (plan, pages.gate.status())
        });
        publish_blocker(self.0, status);
        plan
    }

    fn load(&self, id: &str, url: &str) {
        let view = PAGES.with_borrow(|pages| pages.views.get(id).map(|page| Rc::clone(&page.view)));
        // A load reports at once through key-value observing: the map is
        // free here.
        if let Some(view) = view {
            load(&view, id, url);
        }
    }

    fn start_rules(&self) {
        super::blocking::start(self.0);
    }

    fn arm_deadline(&self, attempt: u32) {
        arm_deadline(self.0, attempt);
    }

    fn tell(&self, notice: Notice) {
        super::emit_notice(self.0, notice.text());
    }

    fn released(&self) {
        // The views that waited are hidden; they show now.
        refresh(self.0);
    }
}

/// Changes the blocker gate with `change` and runs what it asks: the list
/// inside the borrow of the page map, every other step after it ends
/// ([`blocker_gate::Plan`]). On the main thread, with the map free.
fn run_gate(app: &AppHandle, change: impl FnOnce(&mut Gate) -> Plan) {
    blocker_gate::run(&GateViews(app), change);
    // Blocking came on, or went off: the cookie-banner list follows.
    sync_cookie_list(app);
}

/// Starts making the cookie-banner list when a page's room wants it and
/// the launch wait is over ([`OptionalLists::start`]). Inside a borrow of
/// [`PAGES`]: the making starts on a later turn of the main thread.
fn want_cookie_list(app: &AppHandle, pages: &mut Pages) {
    let wanted = pages
        .views
        .values()
        .any(|page| page.protection.cookie_banners);
    if !pages.optional.start(pages.gate.active(), wanted) {
        return;
    }
    let later = app.clone();
    let spawned = std::thread::Builder::new()
        .name("ro-cookie-start".into())
        .spawn(move || on_main(&later, super::blocking::start_cookie_list));
    if let Err(error) = spawned {
        eprintln!("ro-mobile: cookie-banner list not started: {error}");
        pages.optional.failed();
    }
}

/// Attaches the cookie-banner list to each view whose room turns it on and
/// removes it from the rest, and starts making it when it is wanted. On the
/// main thread with the page map free.
fn sync_cookie_list(app: &AppHandle) {
    PAGES.with_borrow_mut(|pages| {
        apply_cookie_rules(pages);
        want_cookie_list(app, pages);
    });
}

/// Attaches or removes the cookie-banner list where a view's room, or the
/// blocking switch, asks for a change ([`OptionalLists::changes`]).
fn apply_cookie_rules(pages: &mut Pages) {
    let Some(rules) = pages.cookie_rules.clone() else {
        return;
    };
    let changes = pages.optional.changes(
        pages.gate.active(),
        pages.views.iter().map(|(id, page)| {
            (
                id.as_str(),
                page.protection.cookie_banners,
                page.cookie_list,
            )
        }),
    );
    for (id, attach) in changes {
        let Some(page) = pages.views.get_mut(&id) else {
            continue;
        };
        let controller = page.view.manager();
        // SAFETY: adding or removing a compiled rule list on a view's own
        // controller, on the main thread.
        unsafe {
            if attach {
                controller.addContentRuleList(&rules);
            } else {
                controller.removeContentRuleList(&rules);
            }
        }
        page.cookie_list = attach;
    }
}

/// The cookie-banner list is made; on the main thread with the page map
/// free. It is attached to each view whose room turns it on.
pub(crate) fn cookie_rules_ready(app: &AppHandle, rules: Retained<WKContentRuleList>) {
    PAGES.with_borrow_mut(|pages| {
        pages.cookie_rules = Some(rules);
        pages.optional.ready();
    });
    sync_cookie_list(app);
}

/// The cookie-banner list cannot be made in this run; pages go on with the
/// ad and tracker list alone.
pub(crate) fn cookie_rules_failed(_app: &AppHandle) {
    PAGES.with_borrow_mut(|pages| pages.optional.failed());
}

/// After [`RULES_WAIT`], pages stop waiting for a rule list still being made.
/// Called with the page map free: when no thread can keep the limit, it
/// counts as passed at once.
fn arm_deadline(app: &AppHandle, attempt: u32) {
    let timer = app.clone();
    let spawned = std::thread::Builder::new()
        .name("ro-rules-limit".into())
        .spawn(move || {
            std::thread::sleep(RULES_WAIT);
            on_main(&timer, move |app| {
                run_gate(app, |gate| gate.deadline(attempt))
            });
        });
    if let Err(error) = spawned {
        // Pages must not wait for ever.
        eprintln!("ro-mobile: content rules limit not started: {error}");
        run_gate(app, |gate| gate.deadline(attempt));
    }
}

/// Tells the chrome where blocking stands, when that changed. `emit_state`
/// touches only the shared model, never the page map, so this may run
/// inside a borrow of [`PAGES`] (`on_main` runs it at once on the main
/// thread).
fn publish_blocker(app: &AppHandle, status: BlockerStatus) {
    let changed = {
        let shared = app.state::<Shared>();
        let mut model = shared.model();
        let changed = model.blocker != status;
        model.blocker = status;
        changed
    };
    if changed {
        on_main(app, emit_state);
    }
}

fn apply_rules(pages: &Pages) {
    let Some(rules) = &pages.rules else {
        return;
    };
    let active = pages.gate.active();
    for page in pages.views.values() {
        let controller = page.view.manager();
        // SAFETY: adding or removing a compiled rule list on a view's own
        // controller, on the main thread. Removing one never added is a no-op.
        unsafe {
            controller.removeContentRuleList(rules);
            if active {
                controller.addContentRuleList(rules);
            }
        }
    }
}

/// Runs `script` in tab `id`'s page and passes on its JSON result; a
/// development check.
#[cfg(debug_assertions)]
pub(crate) fn evaluate(
    app: &AppHandle,
    id: String,
    script: String,
    done: impl Fn(String) + Send + 'static,
) {
    on_main(app, move |_| {
        PAGES.with_borrow(|pages| match pages.views.get(&id) {
            Some(page) => {
                if let Err(error) = page.view.evaluate_script_with_callback(&script, done) {
                    eprintln!("ro-mobile: script not run: {error}");
                }
            }
            None => done("null".into()),
        });
    });
}

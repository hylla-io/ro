//! The applet views on the Mac: one raw WKWebView per opened applet, made by
//! wry as a child of the main window's content view. It is neither a Tauri
//! webview (so `navigation_lock` is not involved) nor an engine page view
//! (so the engine's construction is untouched): it serves only
//! `applet://<name>/` from the kept copy, admits navigation only by the
//! shared rule and only to its own applet, takes the door script in its main
//! frame alone, denies new windows, and loads its page again when WebKit's
//! page process goes away. A hidden applet keeps its view, so the page keeps
//! its state. Views live on the main thread.
//!
//! One applet may hold the whole window: the shell takes every page off the
//! stage while it shows, "Back to Browser" is in the View menu, and the
//! stage is kept in the applet folder so the applet opens again at launch.
//! Leaving gives the keyboard back to the page or the chrome, wherever it
//! was when the applet opened.
//!
//! Or up to three stand in panes around the pages: the shell splits the
//! content region and its watch tells this module where each applet's pane
//! is after each layout that moves one. Each view goes under the chrome's
//! bar at the top of its pane, and the chrome hears where the bars, the
//! dividers and the pages are. In a window too small for every pane the
//! focused applet takes the whole region and the others wait hidden.
//! "Switch Between Applets and Page" (F6, Shift-F6 back) moves the keyboard
//! through the panes and the page in the layout's order.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2_app_kit::NSView;
use objc2_web_kit::WKWebView;
use ro_applet::{calls, APPLET_SCHEME};
use ro_public_fetch::outbound::Outbound;
use tauri::{AppHandle, Manager, WebviewWindow};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionKind, PermissionRequest,
    PermissionRequestDisposition, PermissionRequestId, PermissionRequestKind, PermissionResponse,
    Rect, WebViewBuilder, WebViewBuilderExtDarwin, WebViewBuilderExtMacos, WebViewExtDarwin,
    WebViewExtMacOS,
};

use super::routed::{self, Routed};
use super::rules::{
    media_answer, take_question, AppletEdge, AppletRect, Claim, Crash, Layout, MediaAnswer,
    MediaAsk, Show, ViewBook, SIDE_RATIO,
};
use super::stage::Saved;
use super::{door, hub, menu, upload, AppletDone, AppletPaneView, AppletPlace, AppletStageView};

/// Where a view made before its first place waits, hidden.
const HIDDEN_BOUNDS: Rect = Rect {
    position: wry::dpi::Position::Logical(LogicalPosition { x: 0.0, y: 0.0 }),
    size: wry::dpi::Size::Logical(LogicalSize {
        width: 1.0,
        height: 1.0,
    }),
};

/// How long a command waits for the main thread.
const MAIN_WAIT: Duration = Duration::from_secs(10);

/// The UI command the chrome hears when the last applet leaves the window.
const LEFT: &str = "applet.left";
/// The event the chrome hears when applets beside the pages move, with
/// their `AppletStageView`, or null when none stands there.
const SIDE_EVENT: &str = "ro:applet-side";
/// How long a divider must rest before its place is kept.
const KEEP_AFTER_MOVE: Duration = Duration::from_millis(400);
/// What a new pane hears when the window has no room for it.
const NO_ROOM: &str = "there is no room beside the page for another applet";

thread_local! {
    static VIEWS: RefCell<HashMap<String, Routed<wry::WebView>>> = RefCell::new(HashMap::new());
    static BOOK: RefCell<ViewBook> = RefCell::new(ViewBook::default());
    /// The keyboard was in a page when the first applet opened.
    static FROM_PAGE: Cell<bool> = const { Cell::new(false) };
    /// The applet beside the pages that waits for its first place before it
    /// shows, and takes the keyboard then.
    static AWAITING: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The applets beside the pages are hidden while the shell gives them
    /// no place: a chrome overlay (a menu, a sheet, the focus cover) is up.
    /// They show again, without the keyboard, with their next place.
    static STEPPED_AWAY: Cell<bool> = const { Cell::new(false) };
    /// The applet that takes the whole region while the window is too
    /// small for every pane.
    static FALLBACK: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The applet the person last went into.
    static FRONT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Each applet's answer about the microphone, this run.
    static MICROPHONE: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    /// The applets whose microphone question is out, with its request.
    static MICROPHONE_ASKED: RefCell<Vec<(String, PermissionRequestId)>> =
        const { RefCell::new(Vec::new()) };
}

/// What the person asked the applets to take; the shell holds the same.
static LAYOUT: Mutex<Layout> = Mutex::new(Layout::None);

/// The stage to keep next; one writer at a time writes the newest.
static KEPT: Mutex<Option<Saved>> = Mutex::new(None);
/// Bumped by each stage to keep; a late write of an older one is skipped.
static KEPT_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Where the shell last laid one applet beside the pages out, and its rule
/// from a divider's place to the applet's share.
struct PlacedPane {
    view: AppletPaneView,
    ratio_at: Box<dyn Fn(f64, f64) -> f64 + Send>,
}

/// Where the shell last laid the applets beside the pages out.
struct Placed {
    panes: Vec<PlacedPane>,
    /// The region is too small for every pane: one applet takes this, its
    /// bar on top.
    whole: Option<BarAndView>,
    pages: Option<AppletRect>,
    order: Vec<Option<String>>,
    offers: Vec<AppletEdge>,
}

static PLACED: Mutex<Option<Placed>> = Mutex::new(None);

/// A bar over a pane and the view under it.
type BarAndView = (AppletRect, AppletRect);
/// One applet's view rect and kept share, as the shell placed it.
type PanePlace = (String, AppletRect, f64);
/// The shell holds this module's watch.
static WATCHING: AtomicBool = AtomicBool::new(false);
/// The share each applet last stood beside the pages at, this run.
static RATIOS: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Keeps `saved` in the applet folder, off the async runtime.
fn keep(app: &AppHandle, saved: Saved) {
    keep_after(app, saved, Duration::ZERO);
}

/// Keeps `saved` once `rest` has passed with no newer stage to keep: a
/// divider being dragged writes its place once it rests.
fn keep_after(app: &AppHandle, saved: Saved, rest: Duration) {
    let Some(dir) = hub::folder(app) else {
        return;
    };
    *lock(&KEPT) = Some(saved);
    let serial = KEPT_SERIAL.fetch_add(1, Ordering::AcqRel) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        if !rest.is_zero() {
            std::thread::sleep(rest);
            if KEPT_SERIAL.load(Ordering::Acquire) != serial {
                return;
            }
        }
        let newest = lock(&KEPT);
        if let Some(saved) = newest.as_ref() {
            if let Err(error) = saved.write(&dir) {
                eprintln!("applets: the applet stage was not kept: {error}");
            }
        }
    });
}

/// Hands the shell a stage command: pages leave or come back to the stage.
fn stage(app: &AppHandle, command: ro_app::Command) -> bool {
    let sent = app
        .try_state::<ro_app::Handle>()
        .is_some_and(|shell| shell.dispatch(command));
    if !sent {
        eprintln!("applets: the shell did not take the applet stage");
    }
    sent
}

/// The shell's stage command for `layout`. `focus_page` gives the page in
/// front the keyboard once it shows.
fn stage_of(layout: &Layout, focus_page: bool) -> ro_app::Command {
    match layout {
        Layout::None => ro_app::Command::applet_stage_none(focus_page),
        Layout::Whole(_) => ro_app::Command::applet_stage_whole(),
        Layout::Panes(panes) => ro_app::Command::applet_stage_panes(
            panes
                .iter()
                .map(|pane| (pane.name.clone(), pane.edge.name(), pane.ratio)),
            focus_page,
        ),
    }
}

fn rect_of(rect: ro_core::geometry::Rect) -> AppletRect {
    AppletRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Gives the shell this module's watch for applets beside the pages, once.
/// It runs on the shell's thread: it keeps the places and queues the rest
/// for the main thread.
fn watch_side(app: &AppHandle) {
    if WATCHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let ear = app.clone();
    let watch = ro_app::Command::applet_place_watch(move |layout| {
        let placed = layout.map(|layout| {
            let offers = layout
                .offer_names()
                .into_iter()
                .filter_map(AppletEdge::from_name)
                .collect();
            let panes = layout
                .panes
                .into_iter()
                .filter_map(|p| {
                    let edge = AppletEdge::from_name(p.edge_name())?;
                    // A pane too short for its bar and a page waits hidden.
                    let (bar, view) = rect_of(p.applet).under_bar()?;
                    let moves = p
                        .move_names()
                        .into_iter()
                        .filter_map(AppletEdge::from_name)
                        .collect();
                    let view = AppletPaneView {
                        name: p.name.clone(),
                        edge,
                        bar,
                        view,
                        divider: Some(rect_of(p.divider)),
                        ratio: p.ratio,
                        share: p.share,
                        moves,
                    };
                    Some(PlacedPane {
                        view,
                        ratio_at: Box::new(move |x, y| p.ratio_at(x, y)),
                    })
                })
                .collect();
            Placed {
                panes,
                whole: layout.whole.and_then(|whole| rect_of(whole).under_bar()),
                pages: layout.pages.map(rect_of),
                order: layout.order,
                offers,
            }
        });
        *lock(&PLACED) = placed;
        hub::on_main(&ear, follow);
    });
    if !stage(app, watch) {
        WATCHING.store(false, Ordering::Release);
    }
}

/// The share applet `name` stands beside the pages at: the one this run
/// last used, else the kept one, else the default.
fn ratio_of(app: &AppHandle, name: &str) -> f64 {
    let this_run = lock(&RATIOS)
        .iter()
        .find(|(applet, _)| applet == name)
        .map(|(_, ratio)| *ratio);
    this_run
        .or_else(|| hub::folder(app).and_then(|dir| Saved::read(&dir).ratio_of(name)))
        .unwrap_or(SIDE_RATIO)
}

fn note_ratio(name: &str, ratio: f64) {
    let mut ratios = lock(&RATIOS);
    ratios.retain(|(applet, _)| applet != name);
    ratios.push((name.to_owned(), ratio));
}

/// Where the applets beside the pages stand, as the chrome draws around
/// them: none while a chrome overlay takes them off the stage. On the main
/// thread.
fn stage_view() -> Option<AppletStageView> {
    let layout = lock(&LAYOUT).clone();
    let Layout::Panes(panes) = &layout else {
        return None;
    };
    let placed = lock(&PLACED);
    let placed = placed.as_ref()?;
    if let Some((bar, view)) = placed.whole {
        // The fallback applet, or the first pane while none is picked yet
        // (it just closed, or a layout came before `follow`): the bar never
        // drops out between them.
        let pane = FALLBACK
            .with_borrow(Clone::clone)
            .and_then(|name| panes.iter().find(|pane| pane.name == name))
            .or_else(|| panes.first())?;
        let name = pane.name.clone();
        return Some(AppletStageView {
            panes: vec![AppletPaneView {
                name: name.clone(),
                edge: pane.edge,
                bar,
                view,
                divider: None,
                ratio: pane.ratio,
                share: 1.0,
                moves: Vec::new(),
            }],
            pages: None,
            order: vec![Some(name)],
            offers: Vec::new(),
        });
    }
    let in_order = placed
        .order
        .iter()
        .flatten()
        .filter_map(|name| placed.panes.iter().find(|p| &p.view.name == name))
        .map(|p| p.view.clone())
        .collect();
    Some(AppletStageView {
        panes: in_order,
        pages: placed.pages,
        order: placed.order.clone(),
        offers: placed.offers.clone(),
    })
}

/// Where the applets that show stand now. On the main thread.
fn place_now() -> AppletPlace {
    if BOOK.with_borrow(|book| book.shown().is_empty()) {
        return AppletPlace::None;
    }
    // The layout's lock goes before `stage_view` takes it again.
    let layout = lock(&LAYOUT).clone();
    match layout {
        Layout::None => AppletPlace::None,
        Layout::Whole(_) => AppletPlace::Whole,
        Layout::Panes(_) => AppletPlace::Beside { view: stage_view() },
    }
}

/// Tells the chrome where the applets beside the pages stand, or that none
/// does. On the main thread.
fn tell_chrome(app: &AppHandle) {
    let view = match place_now() {
        AppletPlace::Beside { view } => view,
        AppletPlace::None | AppletPlace::Whole => None,
    };
    crate::emit_to_privileged(app, crate::MAIN_LABEL, SIDE_EVENT, &view);
}

/// The applet beside the pages that has the keyboard, if one does. On the
/// main thread.
fn keyboard_applet() -> Option<String> {
    let shown = BOOK.with_borrow(|book| book.shown().to_vec());
    VIEWS.with_borrow(|views| {
        shown
            .into_iter()
            .find(|name| views.get(name).is_some_and(|view| has_keyboard(view)))
    })
}

/// Puts `name`'s view at `rect` and shows it; it takes the keyboard when
/// it waited for this first place. On the main thread.
fn put(window: Option<&WebviewWindow>, name: &str, rect: AppletRect) {
    let bounds = window.and_then(|main| placed(main, rect));
    VIEWS.with_borrow(|views| {
        let (Some(view), Some(bounds)) = (views.get(name), bounds) else {
            return;
        };
        if let Err(error) = view.set_bounds(bounds) {
            eprintln!("applets: the applet view was not placed: {error}");
        }
        let _ = view.set_visible(true);
        let first = AWAITING.with_borrow(|waiting| waiting.as_deref() == Some(name));
        if first {
            AWAITING.set(None);
            let _ = view.focus();
            FRONT.set(Some(name.to_owned()));
        }
    });
}

fn hide_view(name: &str) {
    VIEWS.with_borrow(|views| {
        if let Some(view) = views.get(name) {
            let _ = view.set_visible(false);
        }
    });
}

/// The shell laid the applets beside the pages out again: each view goes
/// under its bar, and shows if it waited for its first place. In a window
/// too small for every pane, the focused applet takes the whole region and
/// the others wait hidden. On the main thread.
fn follow(app: &AppHandle) {
    let layout = lock(&LAYOUT).clone();
    let shown = BOOK.with_borrow(|book| book.shown().to_vec());
    if !layout.is_panes() || shown.is_empty() {
        tell_chrome(app);
        return;
    }
    let main = app.get_webview_window(crate::MAIN_LABEL);
    let places: Option<(Option<BarAndView>, Vec<PanePlace>)> =
        lock(&PLACED).as_ref().map(|placed| {
            (
                placed.whole,
                placed
                    .panes
                    .iter()
                    .map(|p| (p.view.name.clone(), p.view.view, p.view.ratio))
                    .collect(),
            )
        });
    match places {
        // No place: a chrome overlay is up, so the views step away and
        // nothing native covers the overlay.
        None => {
            for name in &shown {
                hide_view(name);
            }
            STEPPED_AWAY.set(true);
        }
        Some((Some((_, view)), _)) => {
            let names = layout.names();
            let kept = FALLBACK
                .with_borrow(Clone::clone)
                .filter(|name| names.contains(&name.as_str()));
            let pick = kept
                .or_else(keyboard_applet)
                .or_else(|| FRONT.with_borrow(Clone::clone))
                .filter(|name| names.contains(&name.as_str()))
                .or_else(|| names.first().map(|name| (*name).to_owned()));
            FALLBACK.set(pick.clone());
            for name in &shown {
                if Some(name) != pick.as_ref() {
                    hide_view(name);
                }
            }
            if let Some(pick) = pick {
                put(main.as_ref(), &pick, view);
            }
            STEPPED_AWAY.set(false);
        }
        Some((None, panes)) => {
            FALLBACK.set(None);
            let mut layout = layout;
            for name in &shown {
                match panes.iter().find(|(pane, _, _)| pane == name) {
                    Some((_, view, ratio)) => {
                        layout.set_ratio(name, *ratio);
                        note_ratio(name, *ratio);
                        put(main.as_ref(), name, *view);
                    }
                    None => hide_view(name),
                }
            }
            let mut kept = lock(&LAYOUT);
            if kept.names() == layout.names() {
                *kept = layout;
            }
            STEPPED_AWAY.set(false);
        }
    }
    tell_chrome(app);
}

/// Whether the keyboard is in `view`'s page. On the main thread.
fn has_keyboard(view: &wry::WebView) -> bool {
    let page = view.webview();
    let Some(window) = page.window() else {
        return false;
    };
    let Some(responder) = window.firstResponder() else {
        return false;
    };
    let page_view: &NSView = &page;
    responder
        .downcast_ref::<NSView>()
        .is_some_and(|inner| inner.isDescendantOf(page_view))
}

/// The stop after `at` in focus order `order`, or before it when not
/// `forward`; a stop not in the order counts as the pages.
pub(super) fn next_stop(
    order: &[Option<String>],
    at: Option<&str>,
    forward: bool,
) -> Option<Option<String>> {
    if order.is_empty() {
        return None;
    }
    let here = order
        .iter()
        .position(|stop| stop.as_deref() == at)
        .or_else(|| order.iter().position(Option::is_none))
        .unwrap_or(0);
    let len = order.len();
    let next = if forward {
        (here + 1) % len
    } else {
        (here + len - 1) % len
    };
    Some(order[next].clone())
}

/// Moves the keyboard to the next stop of the layout, or the one before
/// when not `forward`: an applet beside the pages, or the page in front.
/// On the main thread.
pub(super) fn switch_keyboard(app: &AppHandle, forward: bool) {
    let layout = lock(&LAYOUT).clone();
    if !layout.is_panes() {
        return;
    }
    let order = match stage_view() {
        Some(view) if !view.order.is_empty() => {
            let mut order = view.order;
            if !order.iter().any(Option::is_none) {
                // One applet over the whole region: the chrome is the
                // other stop.
                order.push(None);
            }
            order
        }
        _ => return,
    };
    let at = keyboard_applet();
    match next_stop(&order, at.as_deref(), forward) {
        Some(Some(name)) => {
            VIEWS.with_borrow(|views| {
                if let Some(view) = views.get(&name) {
                    let _ = view.focus();
                }
            });
            FRONT.set(Some(name));
        }
        Some(None) => {
            // The chrome takes the keyboard first, so it never stays in an
            // applet when no page shows (a bare New Tab); a page that shows
            // takes it from the chrome once the shell focuses it.
            focus_chrome(app);
            stage(app, stage_of(&layout, true));
        }
        None => {}
    }
}

/// Gives the chrome's page the keyboard. On the main thread.
fn focus_chrome(app: &AppHandle) {
    let Some(main) = app.get_webview_window(crate::MAIN_LABEL) else {
        return;
    };
    let _ = main.with_webview(|webview| {
        if MainThreadMarker::new().is_none() {
            return;
        }
        // SAFETY: Tauri supplies a live WKWebView pointer for the duration of
        // this main-thread callback.
        let page: &WKWebView = unsafe { &*webview.inner().cast() };
        if let Some(window) = page.window() {
            window.makeFirstResponder(Some(page));
        }
    });
}

fn address(name: &str) -> String {
    format!("{APPLET_SCHEME}://{name}/")
}

/// Runs `work` on the main thread and hands back its answer, or `None` when
/// the main thread did not take it in time.
async fn on_main<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    hub::on_main(app, move |app| {
        let _ = tx.send(work(app));
    });
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(MAIN_WAIT).ok())
        .await
        .ok()
        .flatten()
}

/// [`on_main`], but work the command gave up on never runs late: once the
/// wait is over, it either ran (and its answer is waited for) or never
/// will. For work whose late run would leave the window wrong: an open
/// shown after the chrome heard it failed, a leave after it heard none.
async fn on_main_or_never<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Option<T> {
    let claim = Arc::new(Claim::default());
    let (tx, rx) = mpsc::channel();
    let main_claim = claim.clone();
    hub::on_main(app, move |app| {
        if main_claim.take() {
            let _ = tx.send(work(app));
        }
    });
    tauri::async_runtime::spawn_blocking(move || match rx.recv_timeout(MAIN_WAIT) {
        Ok(answer) => Some(answer),
        Err(_) if claim.drop_unless_taken() => None,
        // It is running now: its answer comes.
        Err(_) => rx.recv().ok(),
    })
    .await
    .ok()
    .flatten()
}

/// `rect` inside `window`, as wry places a child view.
fn placed(window: &WebviewWindow, rect: AppletRect) -> Option<Rect> {
    let scale = window.scale_factor().ok()?;
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    let inside = rect.inside(size.width, size.height)?;
    Some(Rect {
        position: LogicalPosition::new(inside.x, inside.y).into(),
        size: LogicalSize::new(inside.width, inside.height).into(),
    })
}

/// Loads applet `name`'s start page in `view`: the app's own load, so its
/// navigation is admitted.
fn load(view: &Routed<wry::WebView>, name: &str) {
    let url = address(name);
    door::expect_load(name, &url);
    if let Err(error) = view.load_url(&url) {
        eprintln!("applets: the applet page was not loaded: {error}");
    }
}

/// The page process of `name`'s view went away. On the main thread.
fn crashed(app: &AppHandle, name: &str) {
    door::document_gone(app, name);
    let Ok(Some(plan)) =
        BOOK.try_with(|book| book.try_borrow_mut().ok().and_then(|mut b| b.crashed(name)))
    else {
        return;
    };
    match plan {
        Crash::ReloadNow => {
            let _ = VIEWS.try_with(|views| {
                if let Some(view) = views.try_borrow().ok().as_ref().and_then(|v| v.get(name)) {
                    load(view, name);
                }
            });
        }
        Crash::ReloadLater => {}
        Crash::GiveUp => {
            eprintln!("applets: the applet {name} stopped three times in a row; it loads when opened again");
        }
    }
}

/// A capture request from applet `name`'s page: the microphone is asked
/// for, naming the applet; anything else is denied. On the main thread.
fn media(app: &AppHandle, name: &str, request: &PermissionRequest) -> PermissionRequestDisposition {
    let kind = match request.kind() {
        PermissionRequestKind::Single(PermissionKind::Microphone) => MediaAsk::Microphone,
        PermissionRequestKind::Single(PermissionKind::Camera) => MediaAsk::Camera,
        PermissionRequestKind::CameraAndMicrophone => MediaAsk::CameraAndMicrophone,
        _ => MediaAsk::Other,
    };
    let origin = request.origin();
    let kept = MICROPHONE.with_borrow(|kept| kept.get(name).copied());
    let asking = MICROPHONE_ASKED.with_borrow(|asked| asked.iter().any(|(asked, _)| asked == name));
    match media_answer(kind, (origin.scheme(), origin.host()), name, kept, asking) {
        MediaAnswer::Allow => PermissionRequestDisposition::Allow,
        MediaAnswer::Deny => PermissionRequestDisposition::Deny,
        MediaAnswer::Ask => {
            if ask_microphone(app, name, request.id()) {
                MICROPHONE_ASKED
                    .with_borrow_mut(|asked| asked.push((name.to_owned(), request.id())));
                PermissionRequestDisposition::Defer
            } else {
                PermissionRequestDisposition::Deny
            }
        }
    }
}

/// Asks the person, in a native dialog on the main window that names the
/// applet, whether it may use the microphone. The answer stands until
/// ro quits; macOS then asks once for ro itself.
fn ask_microphone(app: &AppHandle, name: &str, id: PermissionRequestId) -> bool {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let Some(main) = app.get_webview_window(crate::MAIN_LABEL) else {
        return false;
    };
    let (answer_app, answer_name) = (app.clone(), name.to_owned());
    app.dialog()
        .message(format!(
            "{name} can then hear you while its page is open, until you quit ro."
        ))
        .title(format!("Allow “{name}” to use the microphone?"))
        .kind(MessageDialogKind::Info)
        .parent(&main)
        .buttons(MessageDialogButtons::OkCancelCustom(
            MICROPHONE_ALLOW.into(),
            MICROPHONE_DENY.into(),
        ))
        .show(move |allowed| {
            hub::on_main(&answer_app, move |_| {
                settle_microphone(&answer_name, id, allowed);
            });
        });
    true
}

/// The buttons of the microphone question.
const MICROPHONE_ALLOW: &str = "Allow";
const MICROPHONE_DENY: &str = "Don’t Allow";

/// Keeps the person's answer and gives it to the page that asked. An answer
/// that comes after the applet was removed or moved (`forget`) is dropped:
/// its view is gone, and a new server is asked afresh. On the main thread.
fn settle_microphone(name: &str, id: PermissionRequestId, allowed: bool) {
    if !MICROPHONE_ASKED.with_borrow_mut(|asked| take_question(asked, name, &id)) {
        return;
    }
    MICROPHONE.with_borrow_mut(|kept| kept.insert(name.to_owned(), allowed));
    let response = if allowed {
        PermissionResponse::Allow
    } else {
        PermissionResponse::Deny
    };
    VIEWS.with_borrow(|views| {
        if let Some(view) = views.get(name) {
            view.resolve_permission_request(id, response);
        }
    });
}

/// Makes the view of `name`, hidden, at `bounds`, with its door.
fn make(
    app: &AppHandle,
    window: &WebviewWindow,
    name: &str,
    bounds: Rect,
) -> Result<Routed<wry::WebView>, String> {
    let mtm = objc2::MainThreadMarker::new().ok_or("not on the main thread")?;
    // A store of its own for this applet and server: none of a browsing
    // profile's cookies or storage, none of the chrome's, and none another
    // server's page of the same name kept.
    let origin = hub::origin(app, name).ok_or("this applet is not added")?;
    let store = ro_applet::store_id(name, &origin);
    let (policy_app, policy_name) = (app.clone(), name.to_owned());
    let (load_app, load_name) = (app.clone(), name.to_owned());
    let (crash_app, crash_name) = (app.clone(), name.to_owned());
    let upload_name = name.to_owned();
    let (media_app, media_name) = (app.clone(), name.to_owned());
    let view = WebViewBuilder::new()
        .with_data_store_identifier(store)
        .with_initialization_script_for_main_only(calls::door_script(), true)
        .with_asynchronous_custom_protocol(
            APPLET_SCHEME.into(),
            hub::scheme_handler(app.clone(), name.to_owned()),
        )
        .with_apple_navigation_action_handler(move |url, action| {
            hub::admits(&policy_app, &policy_name, &url, &action)
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_permission_request_handler(move |request| media(&media_app, &media_name, &request))
        .with_file_upload_handler(move |view, request, responder| {
            let shows = BOOK.with_borrow(|book| book.shows(&upload_name));
            upload::present(&upload_name, shows, view, request, responder);
        })
        .with_on_page_load_handler(move |event, url| match event {
            // wry reports `Started` at WebKit's commit of a new main-frame
            // document.
            PageLoadEvent::Started => {
                // A picker the old document opened never answers the new one.
                upload::cancel(&load_name);
                door::document_changed(&load_app, &load_name, &url);
            }
            PageLoadEvent::Finished => {
                let _ = BOOK.try_with(|book| {
                    if let Ok(mut book) = book.try_borrow_mut() {
                        book.loaded(&load_name);
                    }
                });
            }
        })
        .with_on_web_content_process_terminate_handler(move || crashed(&crash_app, &crash_name))
        .with_accept_first_mouse(true)
        .with_visible(false)
        .with_bounds(bounds)
        .build_as_child(window)
        .map_err(|error| format!("the applet view was not made: {error}"))?;
    // Before its first load: what the page itself fetches goes through the
    // person's proxy, as a website's does, or there is no view.
    let view = Routed::new(view, &Outbound::app())
        .map_err(|error| format!("the applet view was not made: {error}"))?;
    door::attach(mtm, app, name, &view);
    offer_media_devices(&view);
    Ok(view)
}

/// The proxy setting changed: every applet's view, shown or hidden, takes
/// the new one and loads its page again, so a WebSocket the page holds does
/// not stay on the old route. It is the load a crashed page gets: the door
/// drops the old document's calls and streams. A view that cannot take the
/// route is closed.
pub(super) fn follow_proxy(app: &AppHandle) {
    hub::on_main(app, |app| {
        let lost = VIEWS.with_borrow(|views| {
            BOOK.with_borrow(|book| routed::follow(views, book, &Outbound::app(), load))
        });
        for name in lost {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { forget(&app, &name).await });
        }
    });
}

/// WebKit leaves `navigator.mediaDevices` out of a page served by an app's
/// own scheme unless its view says otherwise, so an applet's page could not
/// even ask for the microphone. Its view says so here, before its first
/// page loads; every request still goes to [`media`]. On the main thread.
fn offer_media_devices(view: &wry::WebView) {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, sel};
    let page = view.webview();
    // SAFETY: a live web view's configuration, on the main thread.
    let prefs = unsafe { page.configuration().preferences() };
    let prefs: &AnyObject = &prefs;
    // SAFETY: a plain NSObject query on a live object.
    let responds: bool =
        unsafe { msg_send![prefs, respondsToSelector: sel!(_setMediaDevicesEnabled:)] };
    if responds {
        // SAFETY: WebKit's setter takes one BOOL; it answers to it.
        let _: () = unsafe { msg_send![prefs, _setMediaDevicesEnabled: Bool::YES] };
    } else {
        eprintln!("applets: this WebKit offers applet pages no microphone");
    }
}

/// Shows applet `name` in `next`, the layout it opens into: over `rect`
/// when it holds the whole window, else beside the pages where the shell
/// lays it out (or, before its first place, once that comes). It takes the
/// keyboard; applets `next` leaves out are hidden. On the main thread.
fn show(
    app: &AppHandle,
    window: &WebviewWindow,
    name: &str,
    rect: AppletRect,
    next: &Layout,
) -> AppletDone {
    let refused = |message: &str| AppletDone::Refused {
        message: message.into(),
    };
    let whole = match next {
        Layout::Whole(_) => {
            let Some(bounds) = placed(window, rect) else {
                return refused("there is no room in the window for the applet");
            };
            Some(bounds)
        }
        _ => None,
    };
    let was_shown = BOOK.with_borrow(|book| book.shows(name));
    let plan = BOOK.with_borrow_mut(|book| book.open(name));
    let made = VIEWS.with_borrow_mut(|views| {
        if plan == Show::Make {
            match make(app, window, name, whole.unwrap_or(HIDDEN_BOUNDS)) {
                Ok(view) => {
                    views.insert(name.to_owned(), view);
                }
                Err(message) => return Err(message),
            }
        }
        let Some(view) = views.get(name) else {
            return Err("the applet view is gone".to_owned());
        };
        if plan != Show::Keep {
            load(view, name);
        }
        Ok(())
    });
    if let Err(message) = made {
        if plan == Show::Make {
            BOOK.with_borrow_mut(|book| book.not_made(name));
        } else if !was_shown {
            BOOK.with_borrow_mut(|book| book.hide(name));
        }
        return AppletDone::Refused { message };
    }
    // Only now, with its view sure, do the others go.
    let keep = next.names();
    let gone: Vec<String> = BOOK.with_borrow(|book| {
        book.shown()
            .iter()
            .filter(|shown| !keep.contains(&shown.as_str()))
            .cloned()
            .collect()
    });
    for other in &gone {
        hide_view(other);
        upload::cancel(other);
        BOOK.with_borrow_mut(|book| book.hide(other));
    }
    let same = *lock(&LAYOUT) == *next;
    *lock(&LAYOUT) = next.clone();
    FALLBACK.set(None);
    FRONT.set(Some(name.to_owned()));
    match whole {
        Some(bounds) => {
            AWAITING.set(None);
            STEPPED_AWAY.set(false);
            VIEWS.with_borrow(|views| {
                if let Some(view) = views.get(name) {
                    if let Err(error) = view.set_bounds(bounds) {
                        eprintln!("applets: the applet view was not placed: {error}");
                    }
                    let _ = view.set_visible(true);
                    let _ = view.focus();
                }
            });
        }
        None if same && was_shown => {
            // Nothing moves, so no new place comes: it only takes the keyboard.
            VIEWS.with_borrow(|views| {
                if let Some(view) = views.get(name) {
                    let _ = view.focus();
                }
            });
        }
        None => {
            AWAITING.set(Some(name.to_owned()));
            follow(app);
        }
    }
    AppletDone::Done
}

/// Whether applet `name` fits at `edge` beside the pages now, as far as the
/// shell last said: always when no pane stands or none was placed yet. A
/// new pane needs an offered edge; a pane that stands may stay where it is,
/// or move to an edge where every pane still fits.
fn has_room(layout: &Layout, name: &str, edge: AppletEdge) -> bool {
    if !layout.is_panes() {
        return true;
    }
    let standing = layout.pane(name).map(|pane| pane.edge);
    if standing == Some(edge) {
        return true;
    }
    let placed = lock(&PLACED);
    let Some(placed) = placed.as_ref() else {
        return true;
    };
    room_in(
        placed.whole.is_some(),
        &placed.offers,
        standing.map(|_| moves_of(placed, name)),
        edge,
    )
}

/// The edges pane `name` may move to, as the shell last placed it.
fn moves_of(placed: &Placed, name: &str) -> Vec<AppletEdge> {
    placed
        .panes
        .iter()
        .find(|pane| pane.view.name == name)
        .map(|pane| pane.view.moves.clone())
        .unwrap_or_default()
}

/// The room rule: with one applet over the whole region nothing more fits;
/// a pane that stands (`moves` given) goes only where it may move, a new one
/// only where one is offered.
fn room_in(
    whole: bool,
    offers: &[AppletEdge],
    moves: Option<Vec<AppletEdge>>,
    edge: AppletEdge,
) -> bool {
    !whole
        && match moves {
            Some(moves) => moves.contains(&edge),
            None => offers.contains(&edge),
        }
}

pub(super) async fn open(
    caller: &WebviewWindow,
    name: String,
    rect: AppletRect,
    from_page: bool,
    beside: Option<AppletEdge>,
    restoring: bool,
) -> AppletDone {
    let app = caller.app_handle().clone();
    if !hub::is_paired(&app, &name) {
        return AppletDone::Refused {
            message: "this applet is not added".into(),
        };
    }
    let before = lock(&LAYOUT).clone();
    if let Some(edge) = beside {
        if !has_room(&before, &name, edge) {
            return AppletDone::Refused {
                message: NO_ROOM.into(),
            };
        }
    }
    let next = match before.open(&name, beside, ratio_of(&app, &name)) {
        Ok(next) => next,
        Err(message) => return AppletDone::Refused { message },
    };
    if next.is_panes() {
        watch_side(&app);
    }
    // Pages leave the stage first, so none shows beside a whole applet.
    stage(&app, stage_of(&next, false));
    let window = caller.clone();
    let opened = next.clone();
    let shown = on_main_or_never(&app, move |app| {
        let first = BOOK.with_borrow(|book| book.shown().is_empty());
        let done = show(app, &window, &name, rect, &opened);
        let any = BOOK.with_borrow(|book| !book.shown().is_empty());
        if done == AppletDone::Done && first {
            FROM_PAGE.set(from_page);
        }
        menu::offer_back(app, any);
        menu::offer_switch(app, any && lock(&LAYOUT).is_panes());
        tell_chrome(app);
        (done, any, FROM_PAGE.get())
    })
    .await;
    match shown {
        Some((AppletDone::Done, _, _)) => {
            // A restore leaves the kept stage as it was, so a pane that
            // does not fit this window still comes back in a larger one.
            if !restoring {
                keep(&app, Saved::of(&next));
            }
            AppletDone::Done
        }
        Some((refused, any, back)) => {
            if !any {
                *lock(&LAYOUT) = Layout::None;
                stage(&app, ro_app::Command::applet_stage_none(back));
            } else {
                // The applets that still show keep the stage they had.
                let still = lock(&LAYOUT).clone();
                stage(&app, stage_of(&still, false));
            }
            refused
        }
        None => {
            *lock(&LAYOUT) = before.clone();
            stage(&app, stage_of(&before, from_page));
            AppletDone::Refused {
                message: super::rules::FAILED.into(),
            }
        }
    }
}

pub(super) async fn set_rect(
    caller: &WebviewWindow,
    rect: AppletRect,
    name: Option<String>,
) -> AppletPlace {
    let window = caller.clone();
    on_main_or_never(caller.app_handle(), move |app| {
        let layout = lock(&LAYOUT).clone();
        match (&layout, name) {
            (Layout::Panes(_), Some(name)) => {
                move_divider(app, &name, rect);
                place_now()
            }
            (Layout::Panes(_), None) => place_now(),
            (Layout::Whole(shown), None) => {
                if let Some(bounds) = placed(&window, rect) {
                    VIEWS.with_borrow(|views| {
                        if let Some(view) = views.get(shown) {
                            let _ = view.set_bounds(bounds);
                        }
                    });
                }
                AppletPlace::Whole
            }
            _ => place_now(),
        }
    })
    .await
    .unwrap_or(AppletPlace::None)
}

/// The person asks for the divider of applet `name`'s pane to stand with
/// its middle at `rect`'s top left: the shell holds the share within
/// bounds. On the main thread.
fn move_divider(app: &AppHandle, name: &str, rect: AppletRect) {
    if !rect.x.is_finite() || !rect.y.is_finite() {
        return;
    }
    let ratio = {
        let placed_now = lock(&PLACED);
        // A window too small for every pane shows no divider: there is
        // nothing to move.
        let Some(pane) = placed_now
            .as_ref()
            .filter(|placed| placed.whole.is_none())
            .and_then(|placed| placed.panes.iter().find(|p| p.view.name == name))
        else {
            return;
        };
        (pane.ratio_at)(rect.x, rect.y)
    };
    let next = {
        let mut layout = lock(&LAYOUT);
        if !layout.set_ratio(name, ratio) {
            return;
        }
        layout.clone()
    };
    note_ratio(name, ratio);
    stage(app, stage_of(&next, false));
    keep_after(app, Saved::of(&next), KEEP_AFTER_MOVE);
}

/// After every applet's view is hidden, on the main thread: the menu items
/// go and, unless a page takes the keyboard back, the chrome takes it.
/// Returns whether a page takes it.
fn hidden(app: &AppHandle) -> bool {
    menu::offer_back(app, false);
    menu::offer_switch(app, false);
    *lock(&LAYOUT) = Layout::None;
    AWAITING.set(None);
    STEPPED_AWAY.set(false);
    FALLBACK.set(None);
    FRONT.set(None);
    upload::cancel_all();
    tell_chrome(app);
    let to_page = FROM_PAGE.replace(false);
    if !to_page {
        focus_chrome(app);
    }
    to_page
}

/// The pages are back: the shell lays them out (and gives the page the
/// keyboard), the stage is kept closed and the chrome hears it.
fn left(app: &AppHandle, to_page: bool) {
    stage(app, ro_app::Command::applet_stage_none(to_page));
    keep(app, Saved::closed());
    crate::emit_ui_command(app, LEFT);
}

pub(super) async fn leave(app: &AppHandle) -> bool {
    let to_page = on_main_or_never(app, |app| {
        let names = BOOK.with_borrow_mut(ViewBook::leave);
        if names.is_empty() {
            return None;
        }
        for name in &names {
            hide_view(name);
        }
        Some(hidden(app))
    })
    .await
    .flatten();
    match to_page {
        Some(to_page) => {
            left(app, to_page);
            true
        }
        None => false,
    }
}

/// How closing one applet ended.
enum Closed {
    /// It did not show.
    Not,
    /// It was the last: the pages are back; true when a page takes the
    /// keyboard.
    Last(bool),
    /// The others stand on in this layout.
    Others(Layout),
}

/// Hides applet `name` alone, on the main thread; its view stays.
fn close_on_main(app: &AppHandle, name: &str) -> Closed {
    if !BOOK.with_borrow(|book| book.shows(name)) {
        return Closed::Not;
    }
    let next = lock(&LAYOUT).close(name);
    let had_keyboard =
        VIEWS.with_borrow(|views| views.get(name).is_some_and(|view| has_keyboard(view)));
    hide_view(name);
    upload::cancel(name);
    BOOK.with_borrow_mut(|book| book.hide(name));
    if next == Layout::None || BOOK.with_borrow(|book| book.shown().is_empty()) {
        for other in BOOK.with_borrow_mut(ViewBook::leave) {
            hide_view(&other);
        }
        return Closed::Last(hidden(app));
    }
    *lock(&LAYOUT) = next.clone();
    for gone in [&AWAITING, &FALLBACK, &FRONT] {
        gone.with_borrow_mut(|slot| {
            if slot.as_deref() == Some(name) {
                *slot = None;
            }
        });
    }
    menu::offer_switch(app, next.is_panes());
    tell_chrome(app);
    if had_keyboard {
        // Its hidden view must not keep the keyboard.
        focus_chrome(app);
    }
    Closed::Others(next)
}

/// Closes applet `name` beside the pages; the others stand on, and the
/// last one leaving puts the pages back.
pub(super) async fn close(app: &AppHandle, name: String) -> bool {
    let closed = on_main_or_never(app, move |app| close_on_main(app, &name)).await;
    after_close(app, closed.unwrap_or(Closed::Not))
}

fn after_close(app: &AppHandle, closed: Closed) -> bool {
    match closed {
        Closed::Not => false,
        Closed::Last(to_page) => {
            left(app, to_page);
            true
        }
        Closed::Others(next) => {
            stage(app, stage_of(&next, false));
            keep(app, Saved::of(&next));
            true
        }
    }
}

/// The view of `name` goes, if it has one: before its applet is removed.
pub(super) async fn forget(app: &AppHandle, name: &str) {
    let name = name.to_owned();
    let closed = on_main(app, move |app| {
        let closed = close_on_main(app, &name);
        BOOK.with_borrow_mut(|book| book.remove(&name));
        upload::cancel(&name);
        door::detach(app, &name);
        let view = VIEWS.with_borrow_mut(|views| views.remove(&name));
        if let Some(view) = view {
            let _ = view.set_visible(false);
            drop(view);
        }
        // A removed applet, or one moved to another server, is asked again.
        MICROPHONE.with_borrow_mut(|kept| kept.remove(&name));
        MICROPHONE_ASKED.with_borrow_mut(|asked| asked.retain(|(asked, _)| *asked != name));
        closed
    })
    .await;
    after_close(app, closed.unwrap_or(Closed::Not));
}

/// Removes the page storage applet `name` kept while paired with
/// `origin`: after its view is gone. A store WebKit still holds is left,
/// and said in the log; a new server's page never reads it anyway.
pub(super) fn drop_store(app: &AppHandle, name: &str, origin: &str) {
    let store = ro_applet::store_id(name, origin);
    let name = name.to_owned();
    hub::on_main(app, move |_| {
        wry::WebView::remove_data_store(&store, move |removed| {
            if let Err(error) = removed {
                eprintln!("applets: the page storage of {name} was not removed: {error}");
            }
        });
    });
}

/// What a QA build sees of applet `name`'s view. On the main thread.
#[cfg(feature = "applet-qa")]
pub(super) struct QaLook {
    /// Its view was made.
    pub(super) made: bool,
    /// It shows now.
    pub(super) shown: bool,
    /// It holds the whole window.
    pub(super) whole: bool,
    /// Its view is on screen and not hidden.
    pub(super) visible: bool,
    pub(super) place: String,
}

/// Applet `name`'s view as a QA build checks it. On the main thread.
#[cfg(feature = "applet-qa")]
pub(super) fn qa_look(name: &str) -> QaLook {
    let (made, visible) = VIEWS.with_borrow(|views| {
        views.get(name).map_or((false, false), |view| {
            let page = view.webview();
            let page: &NSView = &page;
            (
                true,
                page.window().is_some() && !page.isHiddenOrHasHiddenAncestor(),
            )
        })
    });
    let shown = BOOK.with_borrow(|book| book.shown().iter().any(|shown| shown == name));
    let place = place_now();
    QaLook {
        made,
        shown,
        whole: matches!(place, AppletPlace::Whole),
        visible,
        place: format!("{place:?}"),
    }
}

/// A QA build's test copy runs behind the person's own apps, without
/// focus: its applet page may ask for a capture device anyway. Loads the
/// page again. On the main thread.
#[cfg(feature = "applet-qa")]
pub(super) fn qa_media_without_focus(name: &str) -> bool {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, sel};
    VIEWS.with_borrow(|views| {
        let Some(view) = views.get(name) else {
            return false;
        };
        let page = view.webview();
        // SAFETY: a live web view's configuration, on the main thread.
        let prefs = unsafe { page.configuration().preferences() };
        let prefs: &AnyObject = &prefs;
        // SAFETY: a plain NSObject query, then a private setter that takes
        // one BOOL, asked only when the preferences answer to it.
        let responds: bool =
            unsafe { msg_send![prefs, respondsToSelector: sel!(_setGetUserMediaRequiresFocus:)] };
        if responds {
            let _: () = unsafe { msg_send![prefs, _setGetUserMediaRequiresFocus: Bool::NO] };
        }
        let _ = view.reload();
        responds
    })
}

/// A QA build runs `script` in applet `name`'s page. On the main thread.
#[cfg(feature = "applet-qa")]
pub(super) fn qa_eval(name: &str, script: &str) {
    VIEWS.with_borrow(|views| {
        if let Some(view) = views.get(name) {
            let _ = view.evaluate_script(script);
        }
    });
}

/// The title of applet `name`'s page, for a QA build. On the main thread.
#[cfg(feature = "applet-qa")]
pub(super) fn qa_title(name: &str) -> Option<String> {
    VIEWS.with_borrow(|views| {
        let page = views.get(name)?.webview();
        // SAFETY: a live web view, on the main thread.
        unsafe { page.title() }.map(|title| title.to_string())
    })
}

/// A QA build's picture of applet `name`'s page, kept at `path`. On the
/// main thread.
#[cfg(feature = "applet-qa")]
pub(super) fn qa_picture(name: &str, path: std::path::PathBuf) {
    VIEWS.with_borrow(|views| {
        if let Some(view) = views.get(name) {
            let page = view.webview();
            let page: &WKWebView = &page;
            super::qa::picture_page(page, path);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_applet_view_loads_only_its_own_address() {
        assert_eq!(address("lara"), "applet://lara/");
        assert_eq!(
            ro_applet::applet_name_of(&address("lara")).as_deref(),
            Some("lara")
        );
    }

    /// `Routed` keeps every later load behind the route; `make` alone holds
    /// a view that is not routed yet, and it must give it no page.
    #[test]
    fn a_view_is_made_with_no_page() {
        let source = include_str!("view.rs");
        let from = source.find("\nfn make(").unwrap();
        let body = &source[from..from + source[from..].find("\n}\n").unwrap()];
        assert!(!body.contains(".with_url") && !body.contains(".with_html"));
        assert!(!body.contains("load_url(") && !body.contains("load_html("));
    }

    #[test]
    fn f6_moves_through_the_layout_in_order_and_wraps() {
        let order = vec![
            Some("notes".to_owned()),
            None,
            Some("clock".to_owned()),
            Some("lara".to_owned()),
        ];
        let next = |at: Option<&str>, forward| next_stop(&order, at, forward).unwrap();
        assert_eq!(
            next(Some("notes"), true),
            None,
            "the page follows the left pane"
        );
        assert_eq!(next(None, true), Some("clock".to_owned()));
        assert_eq!(
            next(Some("lara"), true),
            Some("notes".to_owned()),
            "it wraps"
        );
        assert_eq!(next(Some("notes"), false), Some("lara".to_owned()));
        assert_eq!(next(None, false), Some("notes".to_owned()));
        // The keyboard in the chrome, or an applet that left, counts as the page.
        assert_eq!(next(Some("gone"), true), Some("clock".to_owned()));
        assert_eq!(next_stop(&[], None, true), None);
    }

    #[test]
    fn a_pane_moves_only_where_every_pane_still_fits() {
        use AppletEdge::{Bottom, Left, Right};
        let offers = [Right];
        // A pane that stands goes only where the shell says it may move,
        // whatever is offered to a new one.
        assert!(room_in(false, &offers, Some(vec![Left]), Left));
        assert!(!room_in(false, &offers, Some(vec![]), Left));
        assert!(!room_in(false, &offers, Some(vec![Left]), Right));
        // A new pane goes only where one is offered.
        assert!(room_in(false, &offers, None, Right));
        assert!(!room_in(false, &offers, None, Bottom));
        // One applet over the whole region: nothing more fits.
        assert!(!room_in(true, &offers, None, Right));
        assert!(!room_in(true, &offers, Some(vec![Left]), Left));
    }
}

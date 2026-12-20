//! Asks each page that loads for its site's icon (`crate::page_icons`).
//!
//! Both scripts are the Mac's own (`zephium_core::icon`) and run in a
//! content world of the app's: the page's scripts cannot see or change
//! them. The page lists its icon links, the app ranks them, and the page
//! decodes the best few into the fixed raster. A private tab is never asked.

use std::cell::RefCell;
use std::ptr::null;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, ClassType};
use objc2_foundation::{NSError, NSString};
use tauri::{AppHandle, Emitter, Manager};
use wry::WryWebView;

use super::Shared;
use zephium_sync::wire::SiteIcon;

use crate::contract::{PageIcon, ICONS_EVENT};
use crate::page_icons::{addresses_to_try, icon_origin, SiteIcons};

/// The content world the icon scripts run in.
const ICON_WORLD: &str = "ro-icons";
/// Longest answer read back from a page: a link report, or one raster.
const MAX_RESULT_BYTES: usize = zephium_core::icon::MAX_REPORT_BYTES;
/// New icons kept in memory before the icons file is written; the rest is
/// written when the app leaves the front.
const SAVE_AFTER: usize = 8;

/// Tab `id`'s page at `url` finished loading in `web`. On the main thread.
pub(crate) fn page_loaded(app: &AppHandle, url: &str, private: bool, web: Retained<WryWebView>) {
    if private {
        return;
    }
    let Some(origin) = icon_origin(url) else {
        return;
    };
    if !app
        .state::<Shared>()
        .icons()
        .begin_check(&origin, Instant::now())
    {
        return;
    }
    let app = app.clone();
    let page_url = url.to_owned();
    let held = web.clone();
    call(
        &web,
        &zephium_core::icon::watch_expression(None),
        move |report| {
            let addresses = addresses_to_try(&page_url, report.as_deref());
            decode_next(app, held, origin, addresses, 0);
        },
    );
}

/// Has the page decode address `at` of `addresses`, then the next, until
/// one gives the raster; with none left, the look failed and the site is
/// asked again later.
fn decode_next(
    app: AppHandle,
    web: Retained<WryWebView>,
    origin: String,
    addresses: Vec<String>,
    at: usize,
) {
    let Some(address) = addresses.get(at) else {
        app.state::<Shared>()
            .icons()
            .check_failed(&origin, Instant::now());
        return;
    };
    let Some(script) = zephium_core::icon::raster_expression(address) else {
        decode_next(app, web, origin, addresses, at + 1);
        return;
    };
    let again = web.clone();
    call(&web, &script, move |answer| {
        match answer
            .as_deref()
            .and_then(zephium_core::icon::decode_rgba32)
        {
            Some(rgba) => took(&app, &origin, &rgba),
            None => decode_next(app, again, origin, addresses, at + 1),
        }
    });
}

/// Keeps a decoded icon and tells the chrome when it is new.
fn took(app: &AppHandle, origin: &str, rgba: &[u8]) {
    keep(app, |icons| icons.offer(origin, rgba).into_iter().collect());
}

/// Keeps the icons the Mac sent for sites listed here but never opened
/// here, and tells the chrome of the new ones.
pub(crate) fn take_synced(app: &AppHandle, sent: Vec<SiteIcon>) {
    if !sent.is_empty() {
        keep(app, |icons| icons.take_synced(sent));
    }
}

/// Takes icons by `take`, writes the icons file once enough are new, and
/// sends the chrome what changed.
fn keep(app: &AppHandle, take: impl FnOnce(&mut SiteIcons) -> Vec<PageIcon>) {
    let shared = app.state::<Shared>();
    let (fresh, saved) = {
        let mut icons = shared.icons();
        let fresh = take(&mut icons);
        let saved = (icons.unsaved() >= SAVE_AFTER).then(|| icons.take_saved());
        (fresh, saved)
    };
    if let (Some(saved), Some(files)) = (saved, shared.files().cloned()) {
        let spawned = std::thread::Builder::new()
            .name("zephium-icons-save".into())
            .spawn(move || {
                if let Err(error) = files.save_icons(&saved) {
                    eprintln!("zephium-mobile: icons not saved: {error}");
                }
            });
        if let Err(error) = spawned {
            eprintln!("zephium-mobile: icons not saved: {error}");
        }
    }
    if !fresh.is_empty() {
        if let Err(error) = app.emit(ICONS_EVENT, fresh) {
            eprintln!("zephium-mobile: icons event not sent: {error}");
        }
    }
}

/// Writes the icons taken since the last save; the app is leaving the
/// front. Blocking: off the main thread.
pub(crate) fn save(shared: &Shared) {
    let saved = {
        let mut icons = shared.icons();
        (icons.unsaved() > 0).then(|| icons.take_saved())
    };
    if let (Some(saved), Some(files)) = (saved, shared.files()) {
        if let Err(error) = files.save_icons(&saved) {
            eprintln!("zephium-mobile: icons not saved: {error}");
        }
    }
}

/// Runs `expression`, which may be a promise, in the main frame of `web`
/// from the icon world, and hands `done` its string answer. `done` runs
/// at most once, on the main thread; never when the page leaves first.
fn call(web: &WryWebView, expression: &str, done: impl FnOnce(Option<String>) + 'static) {
    let Some(worlds) = AnyClass::get(c"WKContentWorld") else {
        return;
    };
    let pending = RefCell::new(Some(done));
    let callback = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        let Some(done) = pending.borrow_mut().take() else {
            return;
        };
        let text = if value.is_null() || !error.is_null() {
            None
        } else {
            // SAFETY: WebKit owns this callback-scoped object. A class check
            // precedes the cast; the length is bounded before copying.
            unsafe {
                let string: bool = msg_send![value, isKindOfClass: NSString::class()];
                if string {
                    let value = &*value.cast::<NSString>();
                    (value.length() <= MAX_RESULT_BYTES)
                        .then(|| value.to_string())
                        .filter(|text| text.len() <= MAX_RESULT_BYTES)
                } else {
                    None
                }
            }
        };
        done(text);
    });
    let body = NSString::from_str(&format!("return await ({expression});"));
    let name = NSString::from_str(ICON_WORLD);
    // SAFETY: WKContentWorld `worldWithName:` and WKWebView
    // `callAsyncJavaScript:arguments:inFrame:inContentWorld:completionHandler:`
    // (iOS 14; nil arguments, nil frame is the main frame), on the main
    // thread. WebKit keeps the handler until the promise settles or the
    // page goes.
    unsafe {
        let world: Option<Retained<AnyObject>> = msg_send![worlds, worldWithName: &*name];
        let Some(world) = world else {
            return;
        };
        let () = msg_send![
            web,
            callAsyncJavaScript: &*body,
            arguments: null::<AnyObject>(),
            inFrame: null::<AnyObject>(),
            inContentWorld: &*world,
            completionHandler: &*callback
        ];
    }
}

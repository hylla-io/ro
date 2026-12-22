//! Content blocking: the bundled blocker seed (`cargo xtask
//! materialize-blocker-seed-webkit`, copied into the app by
//! `scripts/content-rules.sh`) as one WebKit content rule list. WebKit
//! compiles it once and keeps it under an identifier named for the seed's
//! digest, so later launches only look it up.
//!
//! The cookie-banner list (`optional-cookie-webkit.json`) is another rule
//! list of its own, made only when a page asks for it
//! ([`crate::optional_lists`]), never in the launch wait.

use std::path::PathBuf;
use std::sync::Mutex;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
use tauri::AppHandle;

use super::pages::{self, on_main};

/// Where the build puts the rules inside the app bundle.
const RULES_DIR: &str = "assets/content-rules";
const RULES_FILE: &str = "seed-webkit.json";
const DIGEST_FILE: &str = "seed-webkit.sha256";
const IDENTIFIER_PREFIX: &str = crate::optional_lists::SEED_PREFIX;
const COOKIE_RULES_FILE: &str = "optional-cookie-webkit.json";
const COOKIE_DIGEST_FILE: &str = "optional-cookie-webkit.sha256";
/// Largest rule file read, in bytes.
const MAX_RULES_BYTES: u64 = 64 * 1024 * 1024;

/// Where the rules stand, for development checks.
static STATUS: Mutex<&str> = Mutex::new("not started");

fn set_status(status: &'static str) {
    *STATUS.lock().unwrap_or_else(|poison| poison.into_inner()) = status;
}

#[cfg(debug_assertions)]
pub(crate) fn status() -> &'static str {
    *STATUS.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn rules_dir() -> Option<PathBuf> {
    let resources = NSBundle::mainBundle().resourcePath()?;
    Some(PathBuf::from(resources.to_string()).join(RULES_DIR))
}

/// Looks the compiled rules up, or compiles them, then hands them to the
/// pages, on the main thread. Pages wait for them (`pages::start_blocker`),
/// so every way this ends tells the pages: the rules, or that there are
/// none, with the reason logged. Call it with the page map free: a build
/// with no rules tells the pages inside this call.
pub(crate) fn start(app: &AppHandle) {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("zephium-mobile: content rules not started off the main thread");
        set_status("not started");
        pages::on_main(app, pages::rules_failed);
        return;
    };
    let Some(dir) = rules_dir() else {
        eprintln!("zephium-mobile: no resource folder; blocking is off");
        set_status("no rules in this build");
        pages::rules_failed(app);
        return;
    };
    let digest = crate::files::read_bounded(&dir.join(DIGEST_FILE), 128)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| text.trim().chars().take(16).collect::<String>())
        .filter(|digest| digest.len() == 16 && digest.chars().all(|c| c.is_ascii_hexdigit()));
    let Some(digest) = digest else {
        eprintln!("zephium-mobile: no content rules in this build; blocking is off");
        set_status("no rules in this build");
        pages::rules_failed(app);
        return;
    };
    let identifier = format!("{IDENTIFIER_PREFIX}{digest}");
    // SAFETY: WebKit's shared rule list store, on the main thread.
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
        eprintln!("zephium-mobile: no content rule store; blocking is off");
        set_status("no store");
        pages::rules_failed(app);
        return;
    };
    remove_stale(&store, &identifier, cookie_identifier(&dir));
    set_status("looking up");
    let app = app.clone();
    let wanted = identifier.clone();
    let found = RcBlock::new(move |list: *mut WKContentRuleList, _error: *mut NSError| {
        // SAFETY: WebKit passes a valid rule list or null.
        match unsafe { Retained::retain(list) } {
            Some(list) => {
                set_status("ready (cached)");
                pages::rules_ready(&app, list);
            }
            None => compile(&app, wanted.clone(), dir.join(RULES_FILE)),
        }
    });
    // SAFETY: an identifier and a block that lives as long as WebKit holds it.
    unsafe {
        store.lookUpContentRuleListForIdentifier_completionHandler(
            Some(&NSString::from_str(&identifier)),
            Some(&found),
        );
    }
}

/// Reads the rule file off the main thread, then has WebKit compile it.
fn compile(app: &AppHandle, identifier: String, path: PathBuf) {
    set_status("reading");
    let handle = app;
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("zephium-content-rules".into())
        .spawn(move || {
            let Some(json) = crate::files::read_bounded(&path, MAX_RULES_BYTES)
                .and_then(|bytes| String::from_utf8(bytes).ok())
            else {
                eprintln!("zephium-mobile: content rules unreadable; blocking is off");
                set_status("unreadable");
                on_main(&app, pages::rules_failed);
                return;
            };
            set_status("compiling");
            on_main(&app, move |app| {
                let Some(mtm) = MainThreadMarker::new() else {
                    pages::rules_failed(app);
                    return;
                };
                // SAFETY: WebKit's shared rule list store, on the main thread.
                let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
                    pages::rules_failed(app);
                    return;
                };
                let done_app = app.clone();
                let done = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
                    // SAFETY: WebKit passes a valid rule list or null, and a
                    // valid error or null.
                    match unsafe { (Retained::retain(list), Retained::retain(error)) } {
                        (Some(list), _) => {
                            set_status("ready (compiled)");
                            pages::rules_ready(&done_app, list);
                        }
                        (None, Some(error)) => {
                            set_status("compile failed");
                            eprintln!(
                                "zephium-mobile: content rules not compiled: {}",
                                error.localizedDescription()
                            );
                            pages::rules_failed(&done_app);
                        }
                        (None, None) => {
                            set_status("compile failed");
                            eprintln!("zephium-mobile: content rules not compiled");
                            pages::rules_failed(&done_app);
                        }
                    }
                });
                // SAFETY: identifier, rule text and a block WebKit retains.
                unsafe {
                    store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                        Some(&NSString::from_str(&identifier)),
                        Some(&NSString::from_str(&json)),
                        Some(&done),
                    );
                }
            });
        });
    if let Err(error) = spawned {
        eprintln!("zephium-mobile: content rules thread not started: {error}");
        set_status("not started");
        pages::rules_failed(handle);
    }
}

/// The identifier this build's cookie-banner list is compiled under, when
/// the build has one.
fn cookie_identifier(dir: &std::path::Path) -> Option<String> {
    crate::files::read_bounded(&dir.join(COOKIE_DIGEST_FILE), 128)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| crate::optional_lists::cookie_identifier(&text))
}

/// Removes rule lists an older build compiled, which only take space: the
/// bundled list's and the optional lists' under another digest. This
/// build's own optional lists stay, made or not.
fn remove_stale(store: &WKContentRuleListStore, current: &str, cookie: Option<String>) {
    let current = current.to_owned();
    let listed = RcBlock::new(move |identifiers: *mut NSArray<NSString>| {
        // SAFETY: WebKit passes a valid array of strings or null.
        let Some(identifiers) = (unsafe { Retained::retain(identifiers) }) else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: WebKit's shared rule list store, on the main thread.
        let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
            return;
        };
        for identifier in identifiers.iter() {
            let name = identifier.to_string();
            if crate::optional_lists::is_stale(&name, &current, cookie.as_deref()) {
                let removed = RcBlock::new(|_error: *mut NSError| {});
                // SAFETY: an identifier WebKit listed and a block it retains.
                unsafe {
                    store.removeContentRuleListForIdentifier_completionHandler(
                        Some(&identifier),
                        Some(&removed),
                    );
                }
            }
        }
    });
    // SAFETY: a block WebKit retains until it calls it.
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&listed)) };
}

/// Looks the cookie-banner list up, or compiles it, then hands it to the
/// pages on the main thread: `pages::cookie_rules_ready` or
/// `pages::cookie_rules_failed`. No page waits for it. Call it with the
/// page map free.
pub(crate) fn start_cookie_list(app: &AppHandle) {
    let Some(mtm) = MainThreadMarker::new() else {
        pages::on_main(app, pages::cookie_rules_failed);
        return;
    };
    let Some((dir, identifier)) = rules_dir().and_then(|dir| {
        let identifier = cookie_identifier(&dir)?;
        Some((dir, identifier))
    }) else {
        eprintln!("zephium-mobile: no cookie-banner list in this build");
        pages::cookie_rules_failed(app);
        return;
    };
    // SAFETY: WebKit's shared rule list store, on the main thread.
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
        pages::cookie_rules_failed(app);
        return;
    };
    let app = app.clone();
    let wanted = identifier.clone();
    let found = RcBlock::new(move |list: *mut WKContentRuleList, _error: *mut NSError| {
        // SAFETY: WebKit passes a valid rule list or null.
        match unsafe { Retained::retain(list) } {
            Some(list) => pages::cookie_rules_ready(&app, list),
            None => compile_cookie_list(&app, wanted.clone(), dir.join(COOKIE_RULES_FILE)),
        }
    });
    // SAFETY: an identifier and a block that lives as long as WebKit holds it.
    unsafe {
        store.lookUpContentRuleListForIdentifier_completionHandler(
            Some(&NSString::from_str(&identifier)),
            Some(&found),
        );
    }
}

/// Reads the cookie-banner list off the main thread, then has WebKit compile
/// it under `identifier`.
fn compile_cookie_list(app: &AppHandle, identifier: String, path: PathBuf) {
    let handle = app;
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("zephium-cookie-rules".into())
        .spawn(move || {
            let Some(json) = crate::files::read_bounded(&path, MAX_RULES_BYTES)
                .and_then(|bytes| String::from_utf8(bytes).ok())
            else {
                eprintln!("zephium-mobile: cookie-banner list unreadable");
                on_main(&app, pages::cookie_rules_failed);
                return;
            };
            on_main(&app, move |app| {
                let Some(mtm) = MainThreadMarker::new() else {
                    pages::cookie_rules_failed(app);
                    return;
                };
                // SAFETY: WebKit's shared rule list store, on the main thread.
                let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
                    pages::cookie_rules_failed(app);
                    return;
                };
                let done_app = app.clone();
                let done = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
                    // SAFETY: WebKit passes a valid rule list or null, and a
                    // valid error or null.
                    match unsafe { (Retained::retain(list), Retained::retain(error)) } {
                        (Some(list), _) => pages::cookie_rules_ready(&done_app, list),
                        (None, error) => {
                            eprintln!(
                                "zephium-mobile: cookie-banner list not compiled: {}",
                                error
                                    .map(|error| error.localizedDescription().to_string())
                                    .unwrap_or_default()
                            );
                            pages::cookie_rules_failed(&done_app);
                        }
                    }
                });
                // SAFETY: identifier, rule text and a block WebKit retains.
                unsafe {
                    store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                        Some(&NSString::from_str(&identifier)),
                        Some(&NSString::from_str(&json)),
                        Some(&done),
                    );
                }
            });
        });
    if let Err(error) = spawned {
        eprintln!("zephium-mobile: cookie-banner list thread not started: {error}");
        pages::cookie_rules_failed(handle);
    }
}

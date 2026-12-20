//! Applet pairing links opened from outside the chrome: a link clicked in
//! another app or in a page, or one that launched Zephium. Each goes to the
//! same pairing question as a link pasted in Settings, on the main window,
//! one at a time; nothing is kept unless the person says yes there. A link
//! that comes before the window is ready waits for it. Such a link may add
//! an applet but never move one to another server: that takes a paste in
//! Settings. The same link again, or any link soon after a Cancel, is
//! dropped, so an app cannot keep pulling Zephium forward. A link holds a
//! secret: it is never logged or shown.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use super::{hub, rules, AppletPairing};

/// Links that wait for the window or for a question already out.
static WAITING: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Which opened links may ask: not the same one again and again, and none
/// for a while after one ended with no applet added.
static GATE: Mutex<rules::OpenedGate> = Mutex::new(rules::OpenedGate::new());
/// A thread takes the waiting links in turn.
static TAKING: AtomicBool = AtomicBool::new(false);
/// How long a link waits for the window, at most.
const READY_WAIT: Duration = Duration::from_secs(120);
const STEP: Duration = Duration::from_millis(200);

/// Takes the applet pairing links out of `urls` and asks about each in
/// turn; answers the rest, which open as before.
pub(crate) fn take(app: &AppHandle, urls: impl IntoIterator<Item = String>) -> Vec<String> {
    let (links, rest): (Vec<String>, Vec<String>) =
        urls.into_iter().partition(|url| rules::is_pair_link(url));
    let now = Instant::now();
    let links: Vec<String> = links
        .into_iter()
        .filter(|link| lock(&GATE).admits(link, now))
        .collect();
    if !links.is_empty() {
        {
            let mut waiting = lock(&WAITING);
            for link in links {
                if waiting.len() < rules::MAX_WAITING_LINKS && !waiting.contains(&link) {
                    waiting.push(link);
                }
            }
        }
        start_taking(app);
    }
    rest
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn next_link() -> Option<String> {
    let mut waiting = lock(&WAITING);
    (!waiting.is_empty()).then(|| waiting.remove(0))
}

/// The main window, once it shows and the applet host runs.
fn ready_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    let main = app.get_webview_window(crate::MAIN_LABEL)?;
    (hub::folder(app).is_some() && main.is_visible().unwrap_or(false) && !hub::asking(app))
        .then_some(main)
}

fn start_taking(app: &AppHandle) {
    if TAKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("zephium-applet-links".into())
        .spawn(move || {
            loop {
                take_waiting(&app);
                TAKING.store(false, Ordering::Release);
                // A link that came while the last one was asked about.
                let more = !lock(&WAITING).is_empty();
                if !more || TAKING.swap(true, Ordering::AcqRel) {
                    return;
                }
            }
        });
    if spawned.is_err() {
        TAKING.store(false, Ordering::Release);
        eprintln!("applets: the thread for opened links did not start");
    }
}

/// Asks about each waiting link in turn, once the window is ready.
fn take_waiting(app: &AppHandle) {
    while let Some(link) = next_link() {
        let since = Instant::now();
        // A minimised window is not visible: it comes back first.
        crate::external_links::bring_forward(app);
        let main = loop {
            if let Some(main) = ready_window(app) {
                break Some(main);
            }
            if since.elapsed() > READY_WAIT || crate::shutdown_started(app) {
                break None;
            }
            std::thread::sleep(STEP);
        };
        let Some(main) = main else {
            eprintln!("applets: an opened pairing link was dropped: the window never came");
            continue;
        };
        crate::external_links::bring_forward(app);
        lock(&GATE).asked(&link, Instant::now());
        let answer = tauri::async_runtime::block_on(hub::pair_pasted(
            &main,
            link.trim(),
            hub::LinkFrom::Opened,
        ));
        match answer {
            AppletPairing::Paired { .. } => {}
            // A paste in Settings asked first: this link waits its turn.
            AppletPairing::Refused { message } if message == hub::BUSY => {
                lock(&WAITING).insert(0, link);
            }
            AppletPairing::Refused { message } => {
                lock(&GATE).not_added(Instant::now());
                tell_refused(app, &main, &message);
            }
            AppletPairing::Cancelled => lock(&GATE).not_added(Instant::now()),
        }
    }
}

/// A link that cannot pair says why in a native message: there is no field
/// in Settings to show it under.
fn tell_refused(app: &AppHandle, main: &tauri::WebviewWindow, message: &str) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    let mut text = message.to_owned();
    if let Some(first) = text.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    app.dialog()
        .message(text)
        .title("The applet was not added")
        .kind(MessageDialogKind::Warning)
        .parent(main)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mac_bundle_opens_applet_pairing_links() {
        let bundle = plist::Value::from_reader_xml(include_bytes!("../../Info.plist").as_slice())
            .expect("valid bundle plist");
        let schemes: Vec<String> = bundle
            .as_dictionary()
            .and_then(|bundle| bundle.get("CFBundleURLTypes"))
            .and_then(plist::Value::as_array)
            .expect("URL types")
            .iter()
            .filter_map(plist::Value::as_dictionary)
            .filter_map(|entry| entry.get("CFBundleURLSchemes"))
            .filter_map(plist::Value::as_array)
            .flatten()
            .filter_map(plist::Value::as_string)
            .map(str::to_owned)
            .collect();
        for scheme in ["ro-applet", "zephium-applet"] {
            assert!(schemes.iter().any(|listed| listed == scheme), "{scheme}");
            assert!(super::rules::is_pair_link(&format!("{scheme}://pair?v=1")));
        }
    }
}

//! A QA build's native check of applet pairing on the Mac (cargo feature
//! `applet-qa`, debug builds only, never shipped). Two parts, each off
//! unless its variable is set:
//!
//! - `ZEPHIUM_APPLET_QA_SERVER=<name>.ts.net=127.0.0.1:<port>`: requests to
//!   that applet server go over plain HTTP to that loopback port, so a
//!   local test server (such as lara-server on loopback) stands in for a
//!   Tailscale name. Any other server is reached by HTTPS as always.
//! - `ZEPHIUM_APPLET_QA_DRIVE=<file holding a pairing link>` (with
//!   `ZEPHIUM_APPLET_QA_OUT=<folder>`): once the window is up, walks Settings ›
//!   Applets as a person does (paste, Add), waits for the native question
//!   and answers it, then opens the applet over the whole window and goes
//!   back, logging each step to stderr and keeping pictures in the folder.

#[cfg(not(debug_assertions))]
compile_error!("applet-qa is a QA build of a debug build only");

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSButton, NSImage, NSTextField, NSView,
    NSWindow,
};
use objc2_foundation::{NSDictionary, NSError};
use objc2_web_kit::WKWebView;
use tauri::{AppHandle, Manager};
use zephium_applet::link::{Base, CONFIRM_BUTTON};
use zephium_applet::net::{
    read_response, write_request, Https, Limits, NetError, Request, Response, Transport,
};

use super::{hub, view};

const SERVER_ENV: &str = "ZEPHIUM_APPLET_QA_SERVER";
const DRIVE_ENV: &str = "ZEPHIUM_APPLET_QA_DRIVE";
const OUT_ENV: &str = "ZEPHIUM_APPLET_QA_OUT";
/// `launched`: the link is opened from outside before the window is up.
const ROUTE_ENV: &str = "ZEPHIUM_APPLET_QA_ROUTE";

/// One applet server reached on loopback.
struct Loopback {
    host: String,
    addr: SocketAddr,
}

impl Loopback {
    /// `<name>.ts.net=127.0.0.1:<port>`; only a loopback address is taken.
    fn parse(text: &str) -> Option<Self> {
        let (host, addr) = text.split_once('=')?;
        let addr: SocketAddr = addr.parse().ok()?;
        (host.ends_with(".ts.net") && addr.ip().is_loopback()).then(|| Self {
            host: host.to_ascii_lowercase(),
            addr,
        })
    }
}

impl Transport for Loopback {
    fn send(&self, base: &Base, request: &Request, limits: Limits) -> Result<Response, NetError> {
        if base.host() != self.host {
            return Https.send(base, request, limits);
        }
        let deadline = Instant::now() + limits.deadline;
        let mut stream = TcpStream::connect_timeout(&self.addr, limits.deadline)
            .map_err(|_| NetError::Unreachable)?;
        stream.set_read_timeout(Some(limits.deadline))?;
        stream.set_write_timeout(Some(limits.deadline))?;
        write_request(&mut stream, &base.authority(), request)?;
        read_response(stream, &request.method, limits.max_response_bytes, deadline)
    }
}

/// The loopback stand-in for an applet server, when this run names one.
pub(super) fn transport() -> Option<&'static dyn Transport> {
    static LOOPBACK: OnceLock<Option<Loopback>> = OnceLock::new();
    LOOPBACK
        .get_or_init(|| {
            let text = std::env::var(SERVER_ENV).ok()?;
            let loopback = Loopback::parse(&text);
            if loopback.is_none() {
                eprintln!("applet-qa: {SERVER_ENV} is not <name>.ts.net=<loopback address>");
            }
            loopback
        })
        .as_ref()
        .map(|loopback| loopback as &dyn Transport)
}

fn step(text: impl AsRef<str>) {
    eprintln!("applet-qa: {}", text.as_ref());
}

/// Starts the driver when this run asks for it.
pub(super) fn start(app: &AppHandle) {
    let Some(link_file) = std::env::var_os(DRIVE_ENV).map(PathBuf::from) else {
        return;
    };
    let out = std::env::var_os(OUT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    // A fresh QA profile has no one to finish onboarding: the browser opens.
    if let Some(store) = crate::APP_STORE.get() {
        zephium_app::finish_onboarding(store.as_ref());
    }
    if route() == Route::Launched {
        // As a link that launched Zephium: it comes before the window.
        match read_link(&link_file) {
            Ok(link) => {
                let rest = super::opened::take(app, [link]);
                step(format!(
                    "an opened link taken before the window; left to open as pages: {}",
                    rest.len()
                ));
            }
            Err(error) => step(error),
        }
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("zephium-applet-qa".into())
        .spawn(move || {
            let outcome = drive(&app, &link_file, &out);
            match outcome {
                Ok(()) => step("PASS: paired, listed, opened over the whole window, and left"),
                Err(why) => step(format!("FAIL: {why}")),
            }
            // Quits as a person does, so the next run starts clean.
            std::thread::sleep(Duration::from_secs(1));
            let _ = crate::execute_command(&app, "browser.quit");
        });
    if spawned.is_err() {
        step("the driver thread did not start");
    }
}

/// Runs `work` on the main thread and waits for its answer.
fn on_main<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle, MainThreadMarker) -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let _ = tx.send(work(&handle, mtm));
    })
    .map_err(|error| error.to_string())?;
    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| "the main thread did not answer within 10 s".to_owned())
}

/// Runs a script in the chrome, as the chrome's own code would.
fn chrome(app: &AppHandle, script: &str) -> Result<(), String> {
    app.get_webview_window(crate::MAIN_LABEL)
        .ok_or("no main window")?
        .eval(script)
        .map_err(|error| error.to_string())
}

/// A picture of the chrome's page, kept as `<out>/<name>.png`.
fn picture_chrome(app: &AppHandle, out: &Path, name: &str) {
    let path = out.join(format!("{name}.png"));
    let Some(main) = app.get_webview_window(crate::MAIN_LABEL) else {
        return;
    };
    let _ = main.with_webview(move |platform| {
        // SAFETY: Tauri's own WKWebView, on the main thread for this call.
        let page = unsafe { &*platform.inner().cast::<WKWebView>() };
        picture_page(page, path);
    });
}

/// A picture of a page, kept at `path` when WebKit has drawn it. On the
/// main thread.
pub(super) fn picture_page(page: &WKWebView, path: PathBuf) {
    let done = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
        // SAFETY: WebKit passes a live image, or nil with an error.
        match unsafe { image.as_ref() }.and_then(png_of) {
            Some(png) => match std::fs::write(&path, png) {
                Ok(()) => step(format!("picture {}", path.display())),
                Err(error) => step(format!("picture {} not kept: {error}", path.display())),
            },
            None => step(format!("no picture for {}", path.display())),
        }
    });
    // SAFETY: a live web view on the main thread; WebKit copies the block.
    unsafe { page.takeSnapshotWithConfiguration_completionHandler(None, &done) };
}

fn png_of(image: &NSImage) -> Option<Vec<u8>> {
    let tiff = image.TIFFRepresentation()?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
    png_of_rep(&rep)
}

fn png_of_rep(rep: &NSBitmapImageRep) -> Option<Vec<u8>> {
    // SAFETY: PNG takes no properties; the dictionary is empty.
    let png = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

/// A picture of the main window as the window server shows it, sheet and
/// all. On the main thread.
fn picture_window(app: &AppHandle, path: &Path) {
    let png = app
        .get_webview_window(crate::MAIN_LABEL)
        .ok_or_else(|| "no main window".to_owned())
        .and_then(|main| main.ns_window().map_err(|error| error.to_string()))
        // SAFETY: Tao's live NSWindow, on the main thread for this call.
        .and_then(|pointer| unsafe { zephium_engine::capture_window_png(pointer) });
    match png.map(|png| std::fs::write(path, png)) {
        Ok(Ok(())) => step(format!("picture {}", path.display())),
        Ok(Err(error)) => step(format!("picture {} not kept: {error}", path.display())),
        Err(error) => step(format!("no window picture: {error}")),
    }
}

/// The words and buttons in `view` and every view under it.
fn read_view(view: &NSView, words: &mut Vec<String>, buttons: &mut Vec<Retained<NSButton>>) {
    if let Some(button) = view.downcast_ref::<NSButton>() {
        words.push(format!("[button] {}", button.title()));
        buttons.push(button.retain());
    } else if let Some(field) = view.downcast_ref::<NSTextField>() {
        words.push(field.stringValue().to_string());
    }
    for sub in view.subviews().iter() {
        read_view(&sub, words, buttons);
    }
}

/// What the native question looks like now: the main window's sheet, or a
/// window of its own that is modal.
enum Asked {
    Nothing { windows: Vec<String> },
    Sheet { words: Vec<String>, clicked: bool },
}

/// Looks for a native question on the main window; presses its button
/// titled `answer`, keeping a picture of the window at `out` first. On
/// the main thread.
fn look_for_question(
    app: &AppHandle,
    mtm: MainThreadMarker,
    answer: Option<&str>,
    out: &Path,
) -> Asked {
    let ns_app = NSApplication::sharedApplication(mtm);
    let main = app
        .get_webview_window(crate::MAIN_LABEL)
        .and_then(|main| main.ns_window().ok());
    // SAFETY: Tao's live NSWindow, on the main thread.
    let sheet = main.and_then(|pointer| unsafe { &*pointer.cast::<NSWindow>() }.attachedSheet());
    let question = sheet.or_else(|| ns_app.modalWindow());
    let Some(question) = question else {
        let windows = ns_app
            .windows()
            .iter()
            .map(|window| {
                format!(
                    "{} \"{}\" visible={}",
                    window.class().name().to_string_lossy(),
                    window.title(),
                    window.isVisible()
                )
            })
            .collect();
        return Asked::Nothing { windows };
    };
    let mut words = Vec::new();
    let mut buttons = Vec::new();
    if let Some(content) = question.contentView() {
        read_view(&content, &mut words, &mut buttons);
    }
    if answer.is_some() {
        picture_window(app, out);
        let frame = question.frame();
        let main_frame = main
            // SAFETY: Tao's live NSWindow, on the main thread.
            .map(|pointer| unsafe { &*pointer.cast::<NSWindow>() }.frame());
        words.push(format!(
            "[question window] visible={} alpha={} level={} frame={:?} main frame={:?}",
            question.isVisible(),
            question.alphaValue(),
            question.level(),
            (
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height
            ),
            main_frame.map(|f| (f.origin.x, f.origin.y, f.size.width, f.size.height)),
        ));
    }
    let pick = answer.and_then(|answer| {
        buttons
            .iter()
            .find(|button| button.title().to_string() == answer)
    });
    let clicked = match pick {
        Some(button) => {
            // SAFETY: a live button of the sheet, on the main thread.
            unsafe { button.performClick(None) };
            true
        }
        _ => false,
    };
    Asked::Sheet { words, clicked }
}

/// Waits for a native question on the main window and presses `button`;
/// answers its words, or what was seen instead.
fn answer_question(
    app: &AppHandle,
    button: &'static str,
    picture: &Path,
) -> Result<Vec<String>, String> {
    let started = Instant::now();
    let mut last = String::new();
    wait_until(Duration::from_secs(20), || {
        // A moment for the sheet to settle before it is pictured and answered.
        let answer = (started.elapsed() > Duration::from_secs(1)).then_some(button);
        let picture = picture.to_owned();
        match on_main(app, move |app, mtm| {
            look_for_question(app, mtm, answer, &picture)
        }) {
            Ok(Asked::Sheet { words, clicked }) if clicked => Some(words),
            Ok(Asked::Sheet { words, .. }) => {
                last = format!("a question without {button}: {words:?}");
                None
            }
            Ok(Asked::Nothing { windows }) => {
                last = format!("no question; windows: {windows:?}");
                None
            }
            Err(error) => {
                last = error;
                None
            }
        }
    })
    .ok_or(last)
}

/// Whether no native question is on the main window now.
fn no_question(app: &AppHandle) -> bool {
    let out = std::env::temp_dir();
    matches!(
        on_main(app, move |app, mtm| look_for_question(app, mtm, None, &out)),
        Ok(Asked::Nothing { .. })
    )
}

fn wait_until<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + limit;
    loop {
        if let Some(found) = probe() {
            return Some(found);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The script that pastes `link` into Settings › Applets and presses Add,
/// as a person's typing and click do.
fn paste_and_add(link: &str) -> String {
    let link = serde_json::to_string(link).unwrap_or_default();
    format!(
        r#"(() => {{
  const field = document.querySelector('input[placeholder^="zephium-applet://"]');
  if (!field) {{ document.title = "applet-qa: no link field"; return; }}
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
  set.call(field, {link});
  field.dispatchEvent(new Event("input", {{ bubbles: true }}));
  setTimeout(() => {{
    const add = field.form && field.form.querySelector('button[type="submit"]');
    if (!add) {{ document.title = "applet-qa: no Add button"; return; }}
    document.title = "applet-qa: Add disabled=" + add.disabled;
    add.click();
  }}, 300);
}})();"#
    )
}

/// The script that clicks the applet's entry under the spaces.
fn click_applet(name: &str) -> String {
    let name = serde_json::to_string(name).unwrap_or_default();
    format!(
        r#"(() => {{
  const entry = [...document.querySelectorAll("nav.applets button.applet")]
    .find((button) => button.querySelector(".applet-label")?.textContent === {name});
  document.title = "applet-qa: entry " + (entry ? "found" : "missing");
  entry?.click();
}})();"#
    )
}

/// The script that picks Applets in Settings' list of sections.
const CLICK_APPLETS_SECTION: &str = r#"(() => {
  const item = [...document.querySelectorAll("button")]
    .find((button) => button.textContent.trim() === "Applets");
  document.title = "applet-qa: Applets section " + (item ? "found" : "missing");
  item?.click();
})();"#;

const CLICK_BACK: &str = r#"(() => {
  const back = [...document.querySelectorAll(".applet-band button.applet-back")]
    .find((button) => button.textContent.trim() === "Back to browser");
  document.title = "applet-qa: back " + (back ? "found" : "missing");
  back?.click();
})();"#;

/// The chrome page's title, where the scripts above leave what they found.
fn chrome_title(app: &AppHandle) -> String {
    let Some(main) = app.get_webview_window(crate::MAIN_LABEL) else {
        return String::new();
    };
    let (tx, rx) = mpsc::channel();
    let _ = main.with_webview(move |platform| {
        // SAFETY: Tauri's own WKWebView, on the main thread for this call.
        let page = unsafe { &*platform.inner().cast::<WKWebView>() };
        // SAFETY: a live web view, on the main thread.
        let title = unsafe { page.title() };
        let _ = tx.send(title.map(|title| title.to_string()).unwrap_or_default());
    });
    rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
}

/// How this run reaches the pairing question.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Pasted in Settings › Applets.
    Pasted,
    /// Opened from outside before the window is up, as a link that launched
    /// Zephium.
    Launched,
}

fn route() -> Route {
    match std::env::var(ROUTE_ENV).as_deref() {
        Ok("launched") => Route::Launched,
        _ => Route::Pasted,
    }
}

fn read_link(link_file: &Path) -> Result<String, String> {
    std::fs::read_to_string(link_file)
        .map(|link| link.trim().to_owned())
        .map_err(|error| format!("the link file does not read: {error}"))
}

/// A script for the applet's page: asks for a capture device and leaves
/// how it went in the page's title.
fn ask_media(tag: &str, constraints: &str) -> String {
    format!(
        r#"(() => {{
  if (!navigator.mediaDevices) {{ document.title = "{tag}:no mediaDevices"; return; }}
  navigator.mediaDevices.getUserMedia({constraints}).then(
    (stream) => {{ stream.getTracks().forEach((track) => track.stop()); document.title = "{tag}:granted"; }},
    (error) => {{ document.title = "{tag}:" + error.name; }},
  );
}})();"#
    )
}

/// The applet's page title once it starts with `tag`.
fn applet_title(app: &AppHandle, name: &str, tag: &str) -> Option<String> {
    let name = name.to_owned();
    let tag = format!("{tag}:");
    wait_until(Duration::from_secs(10), || {
        let name = name.clone();
        on_main(app, move |_, _| view::qa_title(&name))
            .ok()
            .flatten()
            .filter(|title| title.starts_with(&tag))
    })
}

/// The applet's page asks for the microphone: the person is asked, naming
/// the applet, and says no here (so macOS itself is not asked of this test
/// copy); the camera is refused without a question; a second microphone
/// request keeps the answer.
fn check_media(app: &AppHandle, name: &str, out: &Path) -> Result<(), String> {
    let focus_name = name.to_owned();
    let unfocused = on_main(app, move |_, _| view::qa_media_without_focus(&focus_name))?;
    step(format!("this test copy asks without focus: {unfocused}"));
    std::thread::sleep(Duration::from_secs(4));
    let probe = r#"document.title = "probe:" + JSON.stringify({ secure: globalThis.isSecureContext, MediaDevices: typeof MediaDevices, mediaDevices: typeof navigator.mediaDevices, origin: location.origin });"#;
    let eval_name = name.to_owned();
    on_main(app, move |_, _| view::qa_eval(&eval_name, probe))?;
    step(format!(
        "the applet's page: {:?}",
        applet_title(app, name, "probe")
    ));
    step("the applet's page asks for the microphone");
    let script = ask_media("mic", "{ audio: true }");
    let eval_name = name.to_owned();
    on_main(app, move |_, _| view::qa_eval(&eval_name, &script))?;
    let words = answer_question(app, "Don’t Allow", &out.join("7-microphone-question.png"))
        .map_err(|last| {
            let title_name = name.to_owned();
            let title = on_main(app, move |_, _| view::qa_title(&title_name));
            format!("no microphone question: {last}; the page says {title:?}")
        })?;
    step(format!(
        "the microphone question: {words:?}; pressed Don’t Allow"
    ));
    let mic = applet_title(app, name, "mic").ok_or("the page never heard the answer")?;
    step(format!("the page heard: {mic}"));
    step("the applet's page asks for the camera");
    let script = ask_media("cam", "{ video: true }");
    let eval_name = name.to_owned();
    on_main(app, move |_, _| view::qa_eval(&eval_name, &script))?;
    let cam = applet_title(app, name, "cam").ok_or("the page never heard about the camera")?;
    step(format!(
        "the page heard, with no question: {cam}; no question now: {}",
        no_question(app)
    ));
    step("the applet's page asks for the microphone again");
    let script = ask_media("again", "{ audio: true }");
    let eval_name = name.to_owned();
    on_main(app, move |_, _| view::qa_eval(&eval_name, &script))?;
    let again = applet_title(app, name, "again").ok_or("the page never heard again")?;
    step(format!(
        "the page heard, with no question: {again}; no question now: {}",
        no_question(app)
    ));
    Ok(())
}

/// While Zephium runs, a link opened from outside asks again (this run says
/// Cancel and nothing changes), and a broken one says why.
fn check_opened_while_running(
    app: &AppHandle,
    link: &str,
    name: &str,
    out: &Path,
) -> Result<(), String> {
    step("a pairing link opened while Zephium runs");
    let before = hub::list(app);
    let rest = super::opened::take(app, [link.to_owned(), "https://example.com/".to_owned()]);
    step(format!("links left to open as pages: {rest:?}"));
    let words = answer_question(
        app,
        zephium_applet::link::CANCEL_BUTTON,
        &out.join("8-opened-question.png"),
    )
    .map_err(|last| format!("no question for the opened link: {last}"))?;
    step(format!(
        "the question: {words:?}; pressed {}",
        zephium_applet::link::CANCEL_BUTTON
    ));
    std::thread::sleep(Duration::from_secs(1));
    let after = hub::list(app);
    step(format!(
        "after Cancel the applets are unchanged: {}",
        before.len() == after.len() && after.iter().any(|applet| applet.name == name)
    ));
    step("a broken pairing link opened while Zephium runs");
    let _ = super::opened::take(app, ["zephium-applet://pair?v=1&name=lara".to_owned()]);
    let words = answer_question(app, "OK", &out.join("9-refused.png"))
        .map_err(|last| format!("no word for the broken link: {last}"))?;
    step(format!("the broken link said: {words:?}; pressed OK"));
    Ok(())
}

fn drive(app: &AppHandle, link_file: &Path, out: &Path) -> Result<(), String> {
    let link = read_link(link_file)?;
    let link = link.as_str();
    let name = zephium_applet::link::AppletLink::parse(link)
        .map_err(|error| error.to_string())?
        .name;
    std::fs::create_dir_all(out).map_err(|error| error.to_string())?;
    wait_until(Duration::from_secs(60), || {
        app.get_webview_window(crate::MAIN_LABEL)
    })
    .ok_or("the main window never came")?;
    let started = Instant::now();
    if route() == Route::Pasted {
        // The chrome loads and lays out first.
        std::thread::sleep(Duration::from_secs(8));
        step("Settings › Applets");
        let _ = crate::execute_command(app, "browser.settings");
        std::thread::sleep(Duration::from_secs(2));
        chrome(app, CLICK_APPLETS_SECTION)?;
        std::thread::sleep(Duration::from_secs(1));
        picture_chrome(app, out, "1-settings");
        std::thread::sleep(Duration::from_millis(500));
        step("paste the link and press Add");
        chrome(app, &paste_and_add(link))?;
        std::thread::sleep(Duration::from_secs(1));
        step(format!("the chrome says: {}", chrome_title(app)));
        picture_chrome(app, out, "2-after-add");
    } else {
        step("the link that launched Zephium waits for the window");
    }
    let words = answer_question(app, CONFIRM_BUTTON, &out.join("3-question-window.png"))
        .map_err(|last| format!("the pairing question never showed: {last}"))?;
    step(format!(
        "the question showed as a sheet on the main window after {:.1} s: {words:?}; pressed {CONFIRM_BUTTON}",
        started.elapsed().as_secs_f64()
    ));
    let paired = wait_until(Duration::from_secs(90), || {
        hub::list(app)
            .into_iter()
            .find(|applet| applet.name == name && applet.ready && !applet.syncing)
    })
    .ok_or_else(|| format!("{name} was not listed ready: {:?}", hub::list(app)))?;
    step(format!("listed: {paired:?}"));
    if let Some(folder) = hub::folder(app) {
        step(format!(
            "the applet folder {} exists: {}",
            folder.display(),
            folder.is_dir()
        ));
    }
    std::thread::sleep(Duration::from_secs(1));
    picture_chrome(app, out, "4-settings-paired");
    if route() == Route::Pasted {
        step("back to the pages");
        let _ = crate::execute_command(app, "browser.return");
        std::thread::sleep(Duration::from_secs(2));
    }
    step("open the applet from its entry under the spaces, with no other refresh");
    chrome(app, &click_applet(&name))?;
    std::thread::sleep(Duration::from_secs(1));
    step(format!("the chrome says: {}", chrome_title(app)));
    let open_name = name.clone();
    let shown = wait_until(Duration::from_secs(30), || {
        let name = open_name.clone();
        on_main(app, move |_, _| view::qa_look(&name))
            .ok()
            .filter(|look| look.made && look.shown && look.whole && look.visible)
    })
    .ok_or("the applet never showed over the whole window")?;
    step(format!(
        "shown over the whole window, its view visible: {}",
        shown.place
    ));
    std::thread::sleep(Duration::from_secs(4));
    let picture_name = name.clone();
    let picture_out = out.join("5-applet.png");
    on_main(app, move |_, _| {
        view::qa_picture(&picture_name, picture_out)
    })?;
    picture_chrome(app, out, "5-chrome-band");
    let window_out = out.join("5-window.png");
    on_main(app, move |app, _| picture_window(app, &window_out))?;
    check_media(app, &name, out)?;
    std::thread::sleep(Duration::from_secs(1));
    step("Back to browser");
    chrome(app, CLICK_BACK)?;
    std::thread::sleep(Duration::from_secs(1));
    step(format!("the chrome says: {}", chrome_title(app)));
    let left_name = name.clone();
    let left = wait_until(Duration::from_secs(10), || {
        let name = left_name.clone();
        on_main(app, move |_, _| view::qa_look(&name))
            .ok()
            .filter(|look| !look.shown && !look.visible)
    })
    .ok_or("the applet did not leave")?;
    step(format!(
        "left, its view hidden and kept: made={} {}",
        left.made, left.place
    ));
    picture_chrome(app, out, "6-left");
    let window_out = out.join("6-window.png");
    on_main(app, move |app, _| picture_window(app, &window_out))?;
    std::thread::sleep(Duration::from_secs(1));
    check_opened_while_running(app, link, &name, out)?;
    Ok(())
}

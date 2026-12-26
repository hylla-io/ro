//! The Tauri app. iOS only.

mod applet_door;
mod applet_host;
mod applet_keys;
mod approval;
mod blocking;
mod commands;
#[cfg(debug_assertions)]
mod debug;
mod forget;
mod keys;
mod library;
mod observer;
mod ops;
mod page_host;
mod page_touch;
mod pages;
mod pair_link;
mod pencil;
mod pencil_page;
mod previews;
mod scanner;
mod scene;
mod site_icons;
mod split_host;
mod sync;
mod ui;
mod web_link;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use ro_sync::client::PairingLink;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

use crate::backend::{self, AppFiles, Backend, Prefs};
use crate::contract::{HouseholdDevice, NOTICE_EVENT, STATE_EVENT};
use crate::household_sync::HouseholdService;
use crate::library_model::TabRef;
use crate::library_sync::LibraryService;
use crate::model::{Model, SavedTabs, NEW_TAB_URL};
use crate::page_icons::SiteIcons;
use crate::previews::Previews;
use crate::schedule::Trigger;

/// Label of the one window; its webview is the chrome.
pub(crate) const MAIN_WINDOW: &str = "main";

/// How long the store may take to write buffered visits when the app leaves
/// the front.
const FLUSH_LIMIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Shared {
    model: Mutex<Model>,
    files: OnceLock<AppFiles>,
    backend: OnceLock<Arc<Backend>>,
    /// The tabs last written to disk, so an unchanged list is not written.
    saved: Mutex<Option<SavedTabs>>,
    pub(crate) sync: sync::SyncControl,
    /// The shared spaces, once `library.json` is read.
    library: OnceLock<LibraryService>,
    library_view: library::LibraryView,
    /// Site icons the pages decoded, by origin.
    icons: Mutex<SiteIcons>,
    /// Each open tab's page as it last looked; never a private tab's.
    previews: Mutex<Previews>,
    /// This device's copy of the household, once `household.json` is read.
    household: OnceLock<HouseholdService>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while holding a lock leaves plain data; keep serving it.
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Shared {
    pub(crate) fn model(&self) -> MutexGuard<'_, Model> {
        lock(&self.model)
    }

    pub(crate) fn icons(&self) -> MutexGuard<'_, SiteIcons> {
        lock(&self.icons)
    }

    pub(crate) fn previews(&self) -> MutexGuard<'_, Previews> {
        lock(&self.previews)
    }

    pub(crate) fn files(&self) -> Option<&AppFiles> {
        self.files.get()
    }

    /// History, once it has opened.
    pub(crate) fn backend(&self) -> Option<Arc<Backend>> {
        self.backend.get().cloned()
    }

    /// The shared spaces, once they are read at launch.
    pub(crate) fn library(&self) -> Option<&LibraryService> {
        self.library.get()
    }

    /// The household as this device knows it, once read at launch.
    pub(crate) fn household(&self) -> Option<&HouseholdService> {
        self.household.get()
    }

    pub(crate) fn prefs(&self) -> Prefs {
        let model = self.model();
        Prefs {
            settings: model.settings,
            sync_enabled: model.sync.enabled,
            button: model.button,
            device_name: model.device_name.clone(),
        }
    }

    fn save_tabs(&self, tabs: SavedTabs) {
        let mut saved = lock(&self.saved);
        if saved.as_ref() == Some(&tabs) {
            return;
        }
        let Some(files) = self.files() else {
            return;
        };
        match files.save_tabs(&tabs) {
            Ok(()) => *saved = Some(tabs),
            Err(error) => eprintln!("ro-mobile: tabs not saved: {error}"),
        }
    }
}

/// Every device of the household while paired by `link`, with when the
/// Mac last heard from each, for Settings › Your devices.
pub(crate) fn household_devices(shared: &Shared, link: &PairingLink) -> Vec<HouseholdDevice> {
    let Some(service) = shared.household() else {
        return Vec::new();
    };
    let heard = shared
        .library()
        .map(|library| library.state().devices)
        .unwrap_or_default();
    service.devices(&link.mac_id, |id| {
        heard
            .iter()
            .find(|device| device.id == id)
            .and_then(|device| device.last_seen)
    })
}

/// Sends the whole state to the chrome and keeps the tab list on disk.
pub(crate) fn emit_state(app: &AppHandle) {
    let shared = app.state::<Shared>();
    let (state, tabs) = {
        let model = shared.model();
        (model.snapshot(), model.saved_tabs())
    };
    shared.save_tabs(tabs);
    // A closed tab's preview goes with it, and a private tab never has one.
    let gone = shared.previews().retain_live(
        state
            .tabs
            .iter()
            .filter(|tab| !tab.private)
            .map(|tab| tab.id.as_str()),
    );
    for id in gone {
        previews::emit(app, crate::contract::TabPreview { id, image: None });
    }
    library::after_tabs(app, &state);
    if let Err(error) = app.emit(STATE_EVENT, state) {
        eprintln!("ro-mobile: state event not sent: {error}");
    }
}

/// Shows `message` in the chrome as a short notice.
pub(crate) fn emit_notice(app: &AppHandle, message: &str) {
    if let Err(error) = app.emit(NOTICE_EVENT, message) {
        eprintln!("ro-mobile: notice not sent: {error}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let built = tauri::Builder::default()
        .manage(Shared::default())
        .manage(applet_host::AppletState::default())
        .invoke_handler(tauri::generate_handler![
            commands::mobile_bootstrap,
            commands::tab_open,
            commands::tab_close,
            commands::tab_activate,
            commands::tab_open_beside,
            commands::tab_open_below,
            commands::split_close,
            commands::split_close_pane,
            commands::tab_navigate,
            commands::tab_back,
            commands::tab_forward,
            commands::tab_reload,
            commands::tab_stop,
            commands::tab_share,
            commands::tab_find,
            commands::chrome_set_layout,
            commands::chrome_navigation,
            commands::history_search,
            commands::history_page,
            commands::history_forget,
            commands::history_clear,
            commands::sync_pair,
            commands::sync_pairing_cancel,
            commands::sync_scan,
            commands::sync_unpair,
            commands::sync_choose_first,
            commands::device_rename,
            commands::sync_now,
            commands::blocker_retry,
            commands::sync_devices_watch,
            commands::sync_set_enabled,
            commands::settings_set,
            commands::link_clean,
            commands::pencil_test_open,
            commands::keyboard_test_open,
            commands::report_device,
            commands::page_icons,
            commands::tab_previews,
            library::library,
            applet_host::applets_list,
            applet_host::applet_pair,
            applet_host::applet_sync_now,
            applet_host::applet_open,
            applet_host::applet_open_beside,
            applet_host::applet_open_below,
            applet_host::applet_remove,
            applet_host::applet_icon,
            applet_host::applet_set_icon,
            applet_host::applet_connections_list,
            applet_host::applet_connection_save,
            applet_host::applet_connection_remove,
            commands::tab_leave_not_private,
            commands::tab_open_not_private,
        ])
        .setup(|app| setup(app.handle()).map_err(|error| error.into()))
        .build(tauri::generate_context!());
    match built {
        Ok(app) => app.run(on_event),
        Err(error) => eprintln!("ro-mobile: the app did not start: {error}"),
    }
}

/// What this device is ("iPhone", "iPad"), read once on the main thread.
static DEVICE_MODEL: OnceLock<Option<String>> = OnceLock::new();

pub(crate) fn device_model() -> Option<String> {
    DEVICE_MODEL.get().cloned().flatten()
}

fn read_device_model() -> Option<String> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    let class = AnyClass::get(c"UIDevice")?;
    // SAFETY: UIDevice `currentDevice` and `model` (a non-null NSString),
    // on the main thread during setup.
    let model: Retained<NSString> = unsafe {
        let device: Retained<AnyObject> = msg_send![class, currentDevice];
        msg_send![&*device, model]
    };
    let model = model.to_string();
    let fits = !model.is_empty()
        && model.chars().count() <= ro_sync::wire::MAX_MODEL_CHARS
        && !model.chars().any(char::is_control);
    fits.then_some(model)
}

/// The system's name and version ("iOS 26.1"), read once on the main thread,
/// for a report's device info.
static SYSTEM: OnceLock<Option<String>> = OnceLock::new();

pub(crate) fn system() -> Option<String> {
    SYSTEM.get().cloned().flatten()
}

fn read_system() -> Option<String> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    let class = AnyClass::get(c"UIDevice")?;
    // SAFETY: UIDevice `currentDevice`, `systemName` and `systemVersion`
    // (non-null NSStrings), public API, on the main thread during setup.
    let (name, version): (Retained<NSString>, Retained<NSString>) = unsafe {
        let device: Retained<AnyObject> = msg_send![class, currentDevice];
        (
            msg_send![&*device, systemName],
            msg_send![&*device, systemVersion],
        )
    };
    crate::report::system_line(&name.to_string(), &version.to_string())
}

/// Safari's application name for this device's user agent
/// (`crate::user_agent`), read once on the main thread during setup.
static APPLICATION_NAME: OnceLock<Option<String>> = OnceLock::new();

pub(crate) fn application_name() -> Option<String> {
    APPLICATION_NAME.get().cloned().flatten()
}

fn read_application_name() -> Option<String> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    /// `UIUserInterfaceIdiomPad` (UIDevice.h).
    const IDIOM_PAD: isize = 1;
    let class = AnyClass::get(c"UIDevice")?;
    // SAFETY: UIDevice `currentDevice`, `systemVersion` (a non-null
    // NSString) and `userInterfaceIdiom` (an NSInteger), public API, on the
    // main thread during setup.
    let (version, idiom): (Retained<NSString>, isize) = unsafe {
        let device: Retained<AnyObject> = msg_send![class, currentDevice];
        (
            msg_send![&*device, systemVersion],
            msg_send![&*device, userInterfaceIdiom],
        )
    };
    crate::user_agent::safari_application_name(&version.to_string(), idiom == IDIOM_PAD)
}

/// The model identifier ("iPhone17,1"): the kernel's `hw.machine`, or in the
/// simulator the device it stands for.
pub(crate) fn hardware_model() -> Option<String> {
    if let Some(simulated) = std::env::var_os("SIMULATOR_MODEL_IDENTIFIER") {
        return crate::report::model_identifier(simulated.to_str()?.as_bytes());
    }
    extern "C" {
        // libSystem's public sysctl by name (sys/sysctl.h).
        fn sysctlbyname(
            name: *const std::ffi::c_char,
            old: *mut std::ffi::c_void,
            old_len: *mut usize,
            new: *mut std::ffi::c_void,
            new_len: usize,
        ) -> std::ffi::c_int;
    }
    let name = c"hw.machine";
    let mut bytes = [0_u8; 64];
    let mut size = bytes.len();
    // SAFETY: a NUL-terminated name and a buffer of `size` bytes, which the
    // call writes at most; nothing is set.
    let read = unsafe {
        sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return None;
    }
    crate::report::model_identifier(bytes.get(..size)?)
}

fn setup(app: &AppHandle) -> Result<(), String> {
    let _ = DEVICE_MODEL.set(read_device_model());
    let _ = SYSTEM.set(read_system());
    let _ = APPLICATION_NAME.set(read_application_name());
    let dir: PathBuf = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("no data folder: {error}"))?;
    crate::files::create_private_dir(&dir).map_err(|error| format!("data folder: {error}"))?;
    let files = AppFiles::new(&dir);
    let prefs = files.load_prefs();
    let saved = files.load_tabs();
    let link = files.link();
    let shared = app.state::<Shared>();
    {
        let mut model = shared.model();
        model.settings = prefs.settings;
        model.button = prefs.button;
        model.device = device_model();
        model.device_name = prefs.chosen_name();
        model.sync = backend::sync_status(link.as_ref(), prefs.sync_enabled, None, None);
        model.restore(saved.clone());
        if model.active_id().is_none() {
            model.open(NEW_TAB_URL, false).map_err(|e| e.to_string())?;
        }
    }
    *lock(&shared.saved) = Some(saved);
    // The spaces, and the space each restored tab was in; tabs from before
    // spaces go to the first space.
    let library = LibraryService::open(&dir);
    library.set_settings(&prefs.settings);
    {
        let model = shared.model();
        let tabs = model.snapshot().tabs;
        let refs: Vec<TabRef<'_>> = tabs
            .iter()
            .map(|tab| TabRef {
                id: &tab.id,
                url: &tab.url,
                title: &tab.title,
                private: tab.private,
            })
            .collect();
        library.restore_tabs(&refs, model.active_id());
    }
    library.follow_active();
    // The Mac as it last named itself, until the next exchange says again.
    if let Some(name) = link
        .as_ref()
        .and_then(|link| library.mac_name(&link.mac_id))
    {
        shared.model().sync.mac_name = Some(name);
    }
    let _ = shared.library.set(library);
    let _ = shared.household.set(HouseholdService::open(&dir));
    if let Some(link) = link.as_ref() {
        let household = household_devices(&shared, link);
        let moved = shared
            .household()
            .and_then(|service| service.moved(ro_sync::auth::now_unix()));
        let mut model = shared.model();
        model.sync.household = household;
        model.sync.moved = moved;
    }
    // Forget on quit: a room's store is wiped before its first page here.
    forget::at_launch(app, &files);
    // A page waits for its space to be known, so it opens with the right
    // sign-ins: now it is.
    pages::refresh(app);
    *shared.icons() = SiteIcons::restore(files.load_icons());
    let pending = files.pending();
    let _ = shared.files.set(files);
    shared.sync.foreground(true);
    sync::start(app);
    // A pairing that waited for the Mac when the app last stopped goes on.
    if let Some(pending) = pending {
        approval::start(app, &pending);
    }
    applet_host::start(app, &dir);

    let opening = app.clone();
    std::thread::Builder::new()
        .name("ro-history-open".into())
        .spawn(move || open_history(&opening, &dir))
        .map_err(|error| format!("history thread: {error}"))?;

    pages::set_blocking(app, prefs.settings.content_blocking);
    pages::set_page_privacy(
        prefs.settings.global_privacy_control,
        prefs.settings.remove_tracking_codes,
        prefs.settings.fraud_warnings,
    );
    // The shortcuts go in the menu bar, and the window host takes the
    // chrome, before any page exists; the keyboard focus starts inside it.
    pages::on_main(app, |app| {
        keys::install_main_menu(true);
        let _ = page_host::prepare(app);
        keys::ensure_focus(app);
    });
    // Page loads wait for the rule list while blocking is on, up to a limit.
    pages::start_blocker(app);
    #[cfg(debug_assertions)]
    debug::start(app);
    Ok(())
}

fn open_history(app: &AppHandle, dir: &std::path::Path) {
    match Backend::open(dir) {
        Ok(opened) => {
            let shared = app.state::<Shared>();
            let opened = Arc::new(opened);
            if let Some(link) = shared.files().and_then(AppFiles::link) {
                shared.model().sync.last_sync_at = opened.last_sync_at(&link);
            }
            let _ = shared.backend.set(opened);
            emit_state(app);
            shared.sync.trigger(Trigger::Launch);
        }
        Err(error) => eprintln!("ro-mobile: history is not available: {error}"),
    }
}

fn on_event(app: &AppHandle, event: RunEvent) {
    let event = match event {
        RunEvent::WindowEvent { event, .. } => event,
        RunEvent::SceneRequested { scene, .. } => {
            scene::adopt(app, &*scene);
            return;
        }
        RunEvent::Opened { urls } => {
            pair_link::opened(app, &urls);
            applet_host::opened(app, &urls);
            web_link::opened(app, &urls);
            return;
        }
        // iOS is ending the app (it rarely says so): start the wipes.
        RunEvent::Exit => {
            forget::at_exit();
            return;
        }
        _ => return,
    };
    let shared = app.state::<Shared>();
    match event {
        WindowEvent::Focused(true) => {
            shared.sync.foreground(true);
            shared.sync.trigger(Trigger::Foreground);
            pages::on_main(app, pair_link::ask_waiting);
            pages::on_main(app, applet_host::on_front);
            pages::on_main(app, web_link::open_waiting);
            pages::on_main(app, keys::ensure_focus);
        }
        WindowEvent::Focused(false) => {
            shared.sync.foreground(false);
            applet_host::leaving(app);
            // The app may be suspended next: write buffered visits and sync
            // them inside a background task, which iOS lets finish.
            let Some(backend) = shared.backend() else {
                return;
            };
            let task = scene::begin_background_task();
            let leaving = app.clone();
            let spawned = std::thread::Builder::new()
                .name("ro-leaving".into())
                .spawn(move || {
                    site_icons::save(&leaving.state::<Shared>());
                    backend.flush(Instant::now() + FLUSH_LIMIT);
                    sync::run_leaving(&leaving, &backend);
                    pages::on_main(&leaving, move |_| scene::end_background_task(task));
                });
            if spawned.is_err() {
                scene::end_background_task(task);
            }
        }
        _ => {}
    }
}

//! Settings › Sync: how Tailscale stands on this Mac, the sync switch, the
//! linked iPhones and iPads, and linking a new one by a QR code that the
//! owner then approves here, after checking both screens show one code. The
//! rules (names, the ten-minute code and request, the code) live in
//! `ro-sync`; these commands read them for the frame.
//!
//! A link carries a device secret. It goes to the dialog that shows it and
//! nowhere else: nothing here logs it.

use super::*;
use ro_sync::identity::{self, DeviceKind, NameError};
use ro_sync::link::CreateError;
use ro_sync::sidecar::{ApproveOutcome, Asking, Device, LinkState, Pairing, Sidecar};
use ro_sync::tailnet::{self, Presence};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The data folder whose `sync.sqlite` the hub serves; unset where this
/// build runs no hub, so every command answers that sync is unavailable.
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Starts the sync hub for `data_dir` and serves its Settings. Linked
/// devices share the browser's spaces through `app`'s shell.
#[cfg(target_os = "macos")]
pub(crate) fn start(app: tauri::AppHandle, store: ro_sync::SharedStore, data_dir: &Path) {
    let _ = DATA_DIR.set(data_dir.to_path_buf());
    let library = sync_library::ShellLibrary::install(app);
    let dir = data_dir.to_path_buf();
    // Not on the caller's thread, since the file may be busy for a while.
    let spawned = std::thread::Builder::new()
        .name("ro-runs-open".into())
        .spawn(move || {
            // Before the listener, so an ask never finds them half open.
            let runs = sync_runs::open(&dir);
            ro_sync::server::start_with_runs(store, &dir, Some(library), runs);
        });
    if spawned.is_err() {
        eprintln!("sync: the listener could not start");
    }
    sync_household::start();
}

/// Where no hub runs, keeps the sync state for `data_dir` all the same, so
/// this computer can join a Mac and list the household. It never listens.
#[cfg(not(target_os = "macos"))]
pub(crate) fn start_joiner(data_dir: &Path) {
    let _ = DATA_DIR.set(data_dir.to_path_buf());
    let dir = data_dir.to_path_buf();
    // Not on the caller's thread, since the file may be busy for a while.
    let spawned = std::thread::Builder::new()
        .name("ro-runs-open".into())
        .spawn(move || sync_runs::follow::start(&dir));
    if spawned.is_err() {
        eprintln!("sync: the work asked of other computers could not be opened");
    }
    sync_household::start();
}

pub(crate) fn sidecar() -> Option<Sidecar> {
    DATA_DIR
        .get()
        .map(PathBuf::as_path)
        .and_then(|dir: &Path| Sidecar::open(dir).ok())
}

/// This computer's name as its system has it, read once: the Computer Name
/// in System Settings on a Mac. Used while its person chose no name of its
/// own, so a new name on the system shows at the next launch.
pub(crate) fn system_name() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        #[cfg(target_os = "macos")]
        let read = std::process::Command::new("/usr/sbin/scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok());
        #[cfg(not(target_os = "macos"))]
        let read: Option<String> = None;
        read.map(|name| {
            name.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(ro_sync::sidecar::MAX_DEVICE_NAME_CHARS)
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "Mac".to_owned()
            } else {
                "Computer".to_owned()
            }
        })
    })
    .clone()
}

/// The name this computer shows its devices: the one its person chose, or
/// its system name.
pub(crate) fn this_computer_name(sidecar: &Sidecar) -> String {
    identity::shown_name(sidecar.own_name().ok().flatten().as_deref(), &system_name())
}

/// Has the hub listen, or stop, now rather than at its next scan.
pub(crate) fn rescan() {
    #[cfg(target_os = "macos")]
    ro_sync::server::rescan_now();
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncTailscale {
    /// This Mac holds a tailnet address; a device can reach it.
    Connected,
    SignedOut,
    Off,
    Missing,
}

/// This computer as its devices know it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncComputer {
    /// The name its person chose, or else its system name.
    pub(crate) name: String,
    /// The person chose the name; false while the system's shows.
    pub(crate) chosen: bool,
    /// What it is: "mac", "windows" or "linux".
    pub(crate) kind: String,
}

fn computer_of(own: Option<String>, system: &str) -> SyncComputer {
    SyncComputer {
        name: identity::shown_name(own.as_deref(), system),
        chosen: own.is_some(),
        kind: DeviceKind::this_computer()
            .unwrap_or(DeviceKind::Mac)
            .as_str()
            .to_owned(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncDevice {
    pub(crate) id: String,
    /// The name the device's person chose on it, or else the one it was
    /// linked under. This computer gave only the second, and not when it is
    /// also this computer's own: then the device calls itself so.
    pub(crate) name: sync_household::ShownName,
    /// What it is ("iphone", "ipad"); absent until it says so.
    pub(crate) kind: Option<String>,
    /// When it last synced, in Unix seconds.
    #[specta(type = Option<f64>)]
    pub(crate) last_seen: Option<i64>,
    /// It is linked to this computer only, which is not the first: it syncs
    /// here and is no member of the group.
    pub(crate) local_only: bool,
}

/// A device that asks to link and waits for the owner.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncLinkRequest {
    pub(crate) id: String,
    pub(crate) name: String,
    /// The six digits the device shows too, spaced: "472 915".
    pub(crate) code: String,
    /// What the device says it is, such as "iPad".
    pub(crate) model: Option<String>,
    /// Two devices used its code: it cannot be approved, only rejected.
    pub(crate) contested: bool,
    /// When the request stops waiting, in Unix seconds.
    #[specta(type = f64)]
    pub(crate) expires_at: i64,
}

fn request(id: &str, name: &str, asking: &Asking) -> SyncLinkRequest {
    SyncLinkRequest {
        id: id.to_owned(),
        name: name.to_owned(),
        code: ro_sync::auth::spaced_code(&asking.code),
        model: asking.model.clone(),
        contested: asking.contested,
        expires_at: asking.expires_at,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncStatus {
    /// False where this build serves no sync, such as off macOS.
    pub(crate) available: bool,
    /// This computer, as its devices know it; None where sync is not
    /// available.
    pub(crate) computer: Option<SyncComputer>,
    pub(crate) enabled: bool,
    pub(crate) tailscale: SyncTailscale,
    /// This Mac as devices reach it: its MagicDNS name, or an address.
    pub(crate) mac_name: Option<String>,
    /// Linked (approved) devices; a code still waiting for its device, or a
    /// device that asks to link, is not one.
    pub(crate) devices: Vec<SyncDevice>,
    /// Devices that ask to link and wait for the owner's approval.
    pub(crate) requests: Vec<SyncLinkRequest>,
    /// A name no device has, to offer for the next one.
    pub(crate) suggested_name: String,
    /// Every device slot is taken.
    pub(crate) full: bool,
    /// The careful mode for deletes, shared by every device: a removal on
    /// another device becomes an unloaded open tab here, and a space goes
    /// only when it is empty. Off by default: deletes sync.
    pub(crate) careful_deletes: bool,
    /// Devices can link to this computer: it listens (a Mac). Elsewhere it
    /// can only join a Mac.
    pub(crate) hosts: bool,
    /// The computer that keeps your rooms, by name; None while no computer
    /// does for another device.
    pub(crate) keeper: Option<sync_household::ShownName>,
    /// This computer and the ones it joined have no first computer: each
    /// joined the other. One of them must start over.
    pub(crate) no_first: bool,
    /// An older ro moved this computer's group, in a form this one cannot
    /// check. The computer that should be first must start over.
    pub(crate) moved_by_older: bool,
    /// Another computer than the one this one is linked to is first now, and
    /// this one looks for it. It sends the one it is linked to nothing more.
    pub(crate) looks_for_first: bool,
    /// It looks for it for more than a day.
    pub(crate) looks_long: bool,
    /// Whether this computer heard from its first computer since it joined.
    pub(crate) first_answer: sync_household::SyncFirstAnswer,
    /// This computer joined another and keeps its own rooms: rooms are not
    /// shared between computers yet.
    pub(crate) own_rooms: bool,
    /// Devices the household lists that are not linked here.
    pub(crate) others: Vec<sync_household::SyncOther>,
    /// This computer is the group's first computer: it alone adds and
    /// removes devices. True for a computer that joined none.
    pub(crate) first: bool,
    /// The first computer's name, on every other computer.
    pub(crate) first_name: Option<sync_household::ShownName>,
    /// This computer wrote its leave; the first computer has not taken it
    /// yet.
    pub(crate) leaving: bool,
    /// The group has admitted as many devices as it ever may: none can be
    /// added until it starts over.
    pub(crate) group_full: bool,
    /// Devices that left or were removed, oldest first.
    pub(crate) gone: Vec<sync_household::SyncGone>,
    /// Whole minutes this computer's clock is off by, when more than two.
    pub(crate) clock_off_minutes: Option<u32>,
    /// This computer is first, other devices are in its group, and it still
    /// holds the recovery code: its person has not said they saved it.
    pub(crate) code_unsaved: bool,
    /// This computer can become its group's first one, with the code: it is
    /// a Mac, in a group whose first computer is another.
    pub(crate) may_be_first: bool,
    /// Another computer is first now and did not keep this one; None while
    /// this computer belongs.
    pub(crate) out: Option<sync_first::SyncOut>,
    /// Two computers say that they are first: its person types the recovery
    /// code to choose.
    pub(crate) split: Option<sync_first::SyncSplit>,
}

impl SyncStatus {
    fn unavailable() -> Self {
        Self {
            available: false,
            computer: None,
            enabled: false,
            tailscale: SyncTailscale::Missing,
            mac_name: None,
            devices: Vec::new(),
            requests: Vec::new(),
            suggested_name: String::new(),
            full: false,
            careful_deletes: false,
            hosts: false,
            keeper: None,
            no_first: false,
            moved_by_older: false,
            looks_for_first: false,
            looks_long: false,
            first_answer: sync_household::SyncFirstAnswer::Settled,
            own_rooms: false,
            others: Vec::new(),
            first: false,
            first_name: None,
            leaving: false,
            group_full: false,
            gone: Vec::new(),
            clock_off_minutes: None,
            code_unsaved: false,
            may_be_first: false,
            out: None,
            split: None,
        }
    }
}

fn presence(presence: Presence) -> SyncTailscale {
    match presence {
        Presence::Connected => SyncTailscale::Connected,
        Presence::SignedOut => SyncTailscale::SignedOut,
        Presence::Off => SyncTailscale::Off,
        Presence::Missing => SyncTailscale::Missing,
    }
}

/// What the sidecar holds of who each device is, by device id.
#[derive(Debug, Default)]
struct Known {
    /// The names devices' people chose on them.
    names: HashMap<String, String>,
    /// What each device said it is, as it said it ("iPhone").
    kinds: HashMap<String, String>,
    /// The name this computer shows its devices.
    own: String,
}

impl Known {
    fn read(sidecar: &Sidecar) -> Self {
        Self {
            names: sidecar.chosen_names().unwrap_or_default(),
            kinds: sidecar.device_kinds().unwrap_or_default(),
            own: this_computer_name(sidecar),
        }
    }
}

impl Known {
    /// Whether this computer gave `device` the name it shows. No two devices
    /// are linked under one name, so a name read so points at one device.
    fn gave(&self, device: &Device) -> bool {
        let shown = self.names.get(&device.id).unwrap_or(&device.name);
        *shown == device.name && !same_name(shown, &self.own)
    }
}

/// Whether two names read alike: the same but for case and outer spaces.
pub(crate) fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// The Settings view of the sidecar and of Tailscale.
fn view(
    enabled: bool,
    devices: &[Device],
    known: &Known,
    tailscale: &tailnet::Status,
) -> SyncStatus {
    let names = devices.iter().map(|device| device.name.as_str());
    let connected = tailscale.presence == Presence::Connected;
    SyncStatus {
        available: true,
        computer: None,
        enabled,
        tailscale: presence(tailscale.presence),
        mac_name: connected
            .then(|| {
                tailscale.host.clone().or_else(|| {
                    let first_v4 = tailscale.ips.iter().find(|ip| ip.is_ipv4());
                    first_v4.or(tailscale.ips.first()).map(ToString::to_string)
                })
            })
            .flatten(),
        devices: devices
            .iter()
            .filter(|device| device.linked())
            .map(|device| SyncDevice {
                id: device.id.clone(),
                name: sync_household::ShownName::new(
                    known.names.get(&device.id).unwrap_or(&device.name),
                    known.gave(device),
                ),
                kind: known
                    .kinds
                    .get(&device.id)
                    .and_then(|kind| DeviceKind::parse(kind))
                    .map(|kind| kind.as_str().to_owned()),
                last_seen: device.last_seen,
                local_only: false,
            })
            .collect(),
        requests: devices
            .iter()
            .filter_map(|device| match &device.pairing {
                Pairing::Asking(asking) => Some(request(&device.id, &device.name, asking)),
                Pairing::Waiting { .. } | Pairing::Linked => None,
            })
            .collect(),
        suggested_name: ro_sync::link::suggest_name(names),
        full: devices.len() >= ro_sync::sidecar::MAX_DEVICES,
        careful_deletes: false,
        hosts: cfg!(target_os = "macos"),
        keeper: None,
        no_first: false,
        moved_by_older: false,
        looks_for_first: false,
        looks_long: false,
        first_answer: sync_household::SyncFirstAnswer::Settled,
        own_rooms: false,
        others: Vec::new(),
        first: true,
        first_name: None,
        leaving: false,
        group_full: false,
        gone: Vec::new(),
        clock_off_minutes: None,
        code_unsaved: false,
        may_be_first: false,
        out: None,
        split: None,
    }
}

fn status_now() -> SyncStatus {
    let Some(sidecar) = sidecar() else {
        return SyncStatus::unavailable();
    };
    let _ = sidecar.purge_expired_links(ro_sync::auth::now_unix());
    let (Ok(enabled), Ok(devices)) = (sidecar.enabled(), sidecar.devices()) else {
        return SyncStatus::unavailable();
    };
    let linked: std::collections::HashSet<String> = devices
        .iter()
        .filter(|device| device.linked())
        .map(|device| device.id.clone())
        .collect();
    let household = sync_household::view(&sidecar, &linked);
    let out = sync_first::out(&sidecar);
    let leaving = sync_household::leaving(&sidecar);
    let alone = linked.is_empty() && household.others.is_empty();
    let root = sidecar.household_root().ok().flatten();
    let grouped = root.is_some();
    // Alone, a code matters once there is one its person chose to have: made
    // anew, or by a computer that took the group over and kept nobody.
    let moved = root.is_some_and(|root| root.moved());
    let mut known = Known::read(&sidecar);
    // A computer that joined says its own name and kind.
    for (id, (name, kind)) in &household.computers {
        if let Some(name) = name {
            known.names.insert(id.clone(), name.clone());
        }
        if let Some(kind) = kind {
            known.kinds.insert(id.clone(), kind.clone());
        }
    }
    let mut status = SyncStatus {
        keeper: household.keeper,
        no_first: household.no_first,
        moved_by_older: household.moved_by_older,
        looks_for_first: ro_sync::household::relink::looks_for_first(&sidecar).unwrap_or(false),
        looks_long: sync_household::looks_long(&sidecar),
        first_answer: household.first_answer,
        own_rooms: household.own_rooms,
        others: household.others,
        first: household.first,
        first_name: household.first_name,
        code_unsaved: household.first
            && (!alone || moved)
            && ro_sync::household::first::unsaved(&sidecar).unwrap_or(false),
        may_be_first: cfg!(target_os = "macos") && !household.first && grouped && !leaving,
        out,
        split: sync_first::split(&sidecar),
        leaving,
        group_full: household.group_full,
        gone: sync_household::gone(&sidecar),
        clock_off_minutes: household.clock_off_minutes,
        careful_deletes: sidecar.careful_deletes().unwrap_or(false),
        computer: Some(computer_of(
            sidecar.own_name().ok().flatten(),
            &system_name(),
        )),
        ..view(enabled, &devices, &known, &tailnet::status())
    };
    for device in &mut status.devices {
        device.local_only = household.local_only.contains(&device.id);
    }
    status
}

/// Why a new name for this computer was not kept.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncNameRefusal {
    /// Nothing but spaces.
    Empty,
    /// More than 40 characters.
    TooLong,
    /// A line break or another character that does not show.
    Hidden,
    /// This build serves no sync.
    Unavailable,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncRename {
    /// Kept: linked devices see the name at their next sync.
    Renamed {
        computer: SyncComputer,
    },
    Refused {
        reason: SyncNameRefusal,
    },
}

fn rename(sidecar: Option<&Sidecar>, name: &str) -> SyncRename {
    let refused = |reason| SyncRename::Refused { reason };
    let name = match identity::chosen_name(name) {
        Ok(name) => name,
        Err(NameError::Empty) => return refused(SyncNameRefusal::Empty),
        Err(NameError::TooLong) => return refused(SyncNameRefusal::TooLong),
        Err(NameError::Hidden) => return refused(SyncNameRefusal::Hidden),
    };
    let Some(sidecar) = sidecar else {
        return refused(SyncNameRefusal::Unavailable);
    };
    match sidecar.set_own_name(&name) {
        Ok(kept) => SyncRename::Renamed {
            computer: computer_of(Some(kept), &system_name()),
        },
        Err(_) => refused(SyncNameRefusal::Failed),
    }
}

/// Names this computer as its person chose; linked devices see the name at
/// their next sync. Two devices may share a name.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_set_name(caller: WebviewWindow, name: String) -> SyncRename {
    if !authorize(&caller, CallerPolicy::Main, "sync_set_name") {
        return SyncRename::Refused {
            reason: SyncNameRefusal::Unavailable,
        };
    }
    tauri::async_runtime::spawn_blocking(move || rename(sidecar().as_ref(), &name))
        .await
        .unwrap_or(SyncRename::Refused {
            reason: SyncNameRefusal::Failed,
        })
}

/// Reads sync's state and Tailscale's. Asking Tailscale can take a moment.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_status(caller: WebviewWindow) -> SyncStatus {
    if !authorize(&caller, CallerPolicy::Main, "sync_status") {
        return SyncStatus::unavailable();
    }
    tauri::async_runtime::spawn_blocking(status_now)
        .await
        .unwrap_or_else(|_| SyncStatus::unavailable())
}

/// Turns sync on or off, then reports what the sidecar holds.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_set_enabled(caller: WebviewWindow, enabled: bool) -> SyncStatus {
    if !authorize(&caller, CallerPolicy::Main, "sync_set_enabled") {
        return SyncStatus::unavailable();
    }
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(sidecar) = sidecar() {
            sync_runs::set_sync(enabled, || {
                let _ = sidecar.set_enabled(enabled);
            });
            rescan();
        }
        status_now()
    })
    .await
    .unwrap_or_else(|_| SyncStatus::unavailable())
}

/// Turns the careful mode for deletes on or off for every linked device,
/// then reports what the sidecar holds. Devices take it at their next sync.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_set_careful_deletes(caller: WebviewWindow, careful: bool) -> SyncStatus {
    if !authorize(&caller, CallerPolicy::Main, "sync_set_careful_deletes") {
        return SyncStatus::unavailable();
    }
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(sidecar) = sidecar() {
            let _ = sidecar.set_careful_deletes(careful);
        }
        status_now()
    })
    .await
    .unwrap_or_else(|_| SyncStatus::unavailable())
}

/// A code made for one device, shown until it links or the dialog closes.
#[derive(Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncLinkCode {
    pub(crate) device_id: String,
    pub(crate) name: String,
    /// The pairing link. It carries the device secret: hold it in the dialog
    /// only, never log or keep it.
    pub(crate) link: String,
    /// Modules on each side of the QR code, without its quiet zone.
    pub(crate) qr_size: u32,
    /// SVG path data of the dark modules.
    pub(crate) qr_path: String,
    /// When the code stops working unused, in Unix seconds.
    #[specta(type = f64)]
    pub(crate) expires_at: i64,
}

impl std::fmt::Debug for SyncLinkCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncLinkCode")
            .field("device_id", &self.device_id)
            .field("name", &self.name)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncLinkRefusal {
    /// The name is empty, too long or has control characters.
    Name,
    /// Another device has the name.
    Taken,
    /// Every device slot is taken.
    Full,
    /// This Mac has no tailnet address.
    Offline,
    /// Sync is off.
    SyncOff,
    /// This computer is not the group's first computer: devices are added
    /// there.
    NotFirst,
    /// The group has admitted as many devices as it ever may.
    GroupFull,
    /// This build serves no sync.
    Unavailable,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncLinkStart {
    Code { code: SyncLinkCode },
    Refused { reason: SyncLinkRefusal },
}

fn refusal(error: &CreateError) -> SyncLinkRefusal {
    match error {
        CreateError::Name => SyncLinkRefusal::Name,
        CreateError::Taken => SyncLinkRefusal::Taken,
        CreateError::Full => SyncLinkRefusal::Full,
        CreateError::NoAddress | CreateError::Link(_) => SyncLinkRefusal::Offline,
        CreateError::Sidecar(_) => SyncLinkRefusal::Failed,
    }
}

fn start_link(name: &str) -> SyncLinkStart {
    let refused = |reason| SyncLinkStart::Refused { reason };
    let Some(sidecar) = sidecar() else {
        return refused(SyncLinkRefusal::Unavailable);
    };
    match sidecar.enabled() {
        Ok(true) => {}
        Ok(false) => return refused(SyncLinkRefusal::SyncOff),
        Err(_) => return refused(SyncLinkRefusal::Failed),
    }
    // Devices are added on the first computer only: it admits each. The
    // first one a computer adds founds its group, with its recovery code.
    if !sync_first::found(&sidecar) {
        return refused(SyncLinkRefusal::Failed);
    }
    if let Ok(household) = ro_sync::household::read(&sidecar) {
        let own = sidecar
            .member_id()
            .ok()
            .and_then(|own| ro_sync::household::hushall::DeviceId::new(own).ok());
        if own.is_some_and(|own| !household.is_first(&own)) {
            return refused(SyncLinkRefusal::NotFirst);
        }
        if household.admitted_count() >= ro_sync::household::hushall::MAX_ADMITTED {
            return refused(SyncLinkRefusal::GroupFull);
        }
    }
    let tailscale = tailnet::status();
    if tailscale.presence != Presence::Connected {
        return refused(SyncLinkRefusal::Offline);
    }
    let now = ro_sync::auth::now_unix();
    let made = ro_sync::link::create(
        &sidecar,
        name,
        tailscale.host,
        tailscale.ips,
        ro_sync::DEFAULT_PORT,
        now,
    );
    let code = match made {
        Ok(code) => code,
        Err(error) => return refused(refusal(&error)),
    };
    let Ok(qr) = ro_sync::qr::encode(&code.link) else {
        let _ = sidecar.cancel_link(&code.device_id);
        return refused(SyncLinkRefusal::Failed);
    };
    // The first device makes the hub listen; it should not wait a scan.
    rescan();
    SyncLinkStart::Code {
        code: SyncLinkCode {
            device_id: code.device_id,
            name: code.name,
            link: code.link.as_str().to_owned(),
            qr_size: qr.size,
            qr_path: qr.path,
            expires_at: code.expires_at,
        },
    }
}

/// Makes a code for a new device called `name`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_link_start(caller: WebviewWindow, name: String) -> SyncLinkStart {
    if !authorize(&caller, CallerPolicy::Main, "sync_link_start") {
        return SyncLinkStart::Refused {
            reason: SyncLinkRefusal::Unavailable,
        };
    }
    tauri::async_runtime::spawn_blocking(move || start_link(&name))
        .await
        .unwrap_or(SyncLinkStart::Refused {
            reason: SyncLinkRefusal::Failed,
        })
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum SyncLinkState {
    /// No device has asked with the code yet.
    Waiting,
    /// A device asked to link; the owner approves or rejects it.
    Asking { request: SyncLinkRequest },
    /// The owner approved the device.
    Linked,
    /// Unused or unapproved for ten minutes; the code is gone.
    Expired,
    /// Cancelled, rejected, removed or unknown.
    Gone,
}

fn link_state_of(sidecar: &Sidecar, device_id: &str) -> SyncLinkState {
    match sidecar.link_state(device_id, ro_sync::auth::now_unix()) {
        Ok(LinkState::Waiting { .. }) => SyncLinkState::Waiting,
        Ok(LinkState::Asking(asking)) => {
            let name = sidecar
                .devices()
                .ok()
                .and_then(|devices| devices.into_iter().find(|device| device.id == device_id))
                .map(|device| device.name)
                .unwrap_or_default();
            SyncLinkState::Asking {
                request: request(device_id, &name, &asking),
            }
        }
        Ok(LinkState::Linked) => SyncLinkState::Linked,
        Ok(LinkState::Expired) => SyncLinkState::Expired,
        Ok(LinkState::Gone) | Err(_) => SyncLinkState::Gone,
    }
}

fn link_state(device_id: &str) -> SyncLinkState {
    sidecar().map_or(SyncLinkState::Gone, |sidecar| {
        link_state_of(&sidecar, device_id)
    })
}

/// Where the code for `device_id` stands; the dialog asks while it shows.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_link_state(caller: WebviewWindow, device_id: String) -> SyncLinkState {
    if !authorize(&caller, CallerPolicy::Main, "sync_link_state") {
        return SyncLinkState::Gone;
    }
    tauri::async_runtime::spawn_blocking(move || link_state(&device_id))
        .await
        .unwrap_or(SyncLinkState::Gone)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncApproval {
    /// Linked: the device syncs from now on.
    Approved,
    /// Two devices used the code; it is not approved.
    Contested,
    /// Nothing waits for approval: not asked, expired, rejected or removed.
    Gone,
}

fn approval(outcome: ApproveOutcome) -> SyncApproval {
    match outcome {
        ApproveOutcome::Approved => SyncApproval::Approved,
        ApproveOutcome::Contested => SyncApproval::Contested,
        ApproveOutcome::NotAsking => SyncApproval::Gone,
    }
}

fn approve(device_id: &str) -> SyncApproval {
    let Some(sidecar) = sidecar() else {
        return SyncApproval::Gone;
    };
    let outcome = sidecar
        .approve(device_id, ro_sync::auth::now_unix())
        .map_or(SyncApproval::Gone, approval);
    rescan();
    outcome
}

/// Approves a device that asks to link, once the owner saw it shows the
/// same code.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_link_approve(caller: WebviewWindow, device_id: String) -> SyncApproval {
    if !authorize(&caller, CallerPolicy::Main, "sync_link_approve") {
        return SyncApproval::Gone;
    }
    tauri::async_runtime::spawn_blocking(move || approve(&device_id))
        .await
        .unwrap_or(SyncApproval::Gone)
}

/// Withdraws a code its device has not used, or rejects a device that asks
/// to link; a device that is linked stays.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_link_cancel(caller: WebviewWindow, device_id: String) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "sync_link_cancel") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let cancelled =
            sidecar().is_some_and(|sidecar| sidecar.cancel_link(&device_id).unwrap_or(false));
        rescan();
        cancelled
    })
    .await
    .unwrap_or(false)
}

/// Removes a device, on the first computer: one linked here can no
/// longer sync, and every device of the group stops syncing with it. For
/// good: to add it again, its person links it again.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_device_remove(
    caller: WebviewWindow,
    device_id: String,
) -> sync_household::SyncRemoveOutcome {
    use sync_household::SyncRemoveOutcome;
    if !authorize(&caller, CallerPolicy::Main, "sync_device_remove") {
        return SyncRemoveOutcome::Failed;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(sidecar) = sidecar() else {
            return SyncRemoveOutcome::Failed;
        };
        let removed = sync_household::remove(&sidecar, &device_id);
        rescan();
        removed
    })
    .await
    .unwrap_or(SyncRemoveOutcome::Failed)
}

/// Stops syncing with a device linked here, at once, on a computer that is
/// not the first. Its place in the group does not change. True when its
/// link went.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_device_stop_here(caller: WebviewWindow, device_id: String) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "sync_device_stop_here") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let done = sidecar().is_some_and(|sidecar| sync_household::stop_here(&sidecar, &device_id));
        rescan();
        done
    })
    .await
    .unwrap_or(false)
}

/// Leaves the group, on a computer that is not the first. For good: to
/// come back, it is linked again on the first computer. True when the
/// leave was written.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_leave(caller: WebviewWindow) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "sync_leave") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let done = sidecar().is_some_and(|sidecar| sync_household::leave(&sidecar));
        rescan();
        done
    })
    .await
    .unwrap_or(false)
}

/// Starts over: a new group with only this computer in it. Every other
/// device stops syncing with this computer until it is added again; rooms
/// and history stay.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_start_over(caller: WebviewWindow) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "sync_start_over") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let done = sidecar().is_some_and(|sidecar| sync_household::start_over(&sidecar));
        rescan();
        done
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, linked: bool, last_seen: Option<i64>) -> Device {
        let pairing = if linked {
            Pairing::Linked
        } else {
            Pairing::Waiting { expires_at: 600 }
        };
        with_pairing(name, pairing, last_seen)
    }

    fn with_pairing(name: &str, pairing: Pairing, last_seen: Option<i64>) -> Device {
        Device {
            id: format!("id-{name}"),
            name: name.to_owned(),
            created_at: 1,
            last_seen,
            history_cursor: 0,
            pairing,
        }
    }

    #[test]
    fn a_device_that_asks_is_a_request_never_a_linked_device() {
        let asking = Asking {
            code: "472915".into(),
            expires_at: 900,
            contested: false,
            model: Some("iPad".into()),
        };
        let devices = [
            device("iPhone", true, None),
            device("Scanning", false, None),
            with_pairing("iPad", Pairing::Asking(asking.clone()), None),
            with_pairing(
                "Seen twice",
                Pairing::Asking(Asking {
                    contested: true,
                    ..asking
                }),
                None,
            ),
        ];
        let status = view(
            true,
            &devices,
            &Known::default(),
            &tailscale(Presence::Connected, None, &["100.64.0.1"]),
        );
        assert_eq!(
            status
                .devices
                .iter()
                .map(|d| d.name.raw.as_str())
                .collect::<Vec<_>>(),
            ["iPhone"],
            "only an approved device reads as linked"
        );
        assert_eq!(
            status.requests,
            [
                SyncLinkRequest {
                    id: "id-iPad".into(),
                    name: "iPad".into(),
                    code: "472 915".into(),
                    model: Some("iPad".into()),
                    contested: false,
                    expires_at: 900,
                },
                SyncLinkRequest {
                    id: "id-Seen twice".into(),
                    name: "Seen twice".into(),
                    code: "472 915".into(),
                    model: Some("iPad".into()),
                    contested: true,
                    expires_at: 900,
                }
            ]
        );
        assert_eq!(status.suggested_name, "iPhone 2");
    }

    #[test]
    fn linked_devices_show_the_names_their_people_chose_and_their_kinds() {
        let devices = [
            device("iPhone", true, Some(50)),
            device("iPad", true, None),
            device("Old phone", true, None),
        ];
        let known = Known {
            names: HashMap::from([("id-iPad".to_owned(), "Sofa".to_owned())]),
            kinds: HashMap::from([
                ("id-iPhone".to_owned(), "iPhone".to_owned()),
                ("id-iPad".to_owned(), "iPad".to_owned()),
                ("id-Old phone".to_owned(), "Phone".to_owned()),
            ]),
            own: "old PHONE ".to_owned(),
        };
        let status = view(true, &devices, &known, &tailscale(Presence::Off, None, &[]));
        assert_eq!(
            status
                .devices
                .iter()
                .map(|d| (d.name.raw.as_str(), d.kind.as_deref(), d.name.vouched))
                .collect::<Vec<_>>(),
            [
                ("iPhone", Some("iphone"), true),
                // It chose this name itself.
                ("Sofa", Some("ipad"), false),
                // This computer has that name too.
                ("Old phone", None, false),
            ],
            "a kind this build does not know shows none"
        );
        // A free name is offered by the names devices were linked under.
        assert_eq!(status.suggested_name, "iPhone 2");
    }

    #[test]
    fn this_computer_is_renamed_by_the_shared_rules() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let system = system_name();
        assert_eq!(
            this_computer_name(&sidecar),
            system,
            "the system's until chosen"
        );
        assert_eq!(
            computer_of(None, "MacBook Air"),
            SyncComputer {
                name: "MacBook Air".into(),
                chosen: false,
                kind: DeviceKind::this_computer()
                    .unwrap_or(DeviceKind::Mac)
                    .as_str()
                    .into(),
            }
        );
        let refusals = [
            ("", SyncNameRefusal::Empty),
            ("   ", SyncNameRefusal::Empty),
            (
                "Studio Studio Studio Studio Studio Studio",
                SyncNameRefusal::TooLong,
            ),
            ("Stu\ndio", SyncNameRefusal::Hidden),
        ];
        for (name, reason) in refusals {
            assert_eq!(
                rename(Some(&sidecar), name),
                SyncRename::Refused { reason },
                "{name:?}"
            );
        }
        assert_eq!(sidecar.own_name().unwrap(), None, "nothing kept");
        let SyncRename::Renamed { computer } = rename(Some(&sidecar), "  Studio  ") else {
            panic!("not renamed");
        };
        assert_eq!((computer.name.as_str(), computer.chosen), ("Studio", true));
        assert_eq!(this_computer_name(&sidecar), "Studio");
        assert_eq!(
            rename(None, "Studio"),
            SyncRename::Refused {
                reason: SyncNameRefusal::Unavailable
            }
        );
    }

    #[test]
    fn approvals_say_what_happened() {
        assert_eq!(approval(ApproveOutcome::Approved), SyncApproval::Approved);
        assert_eq!(approval(ApproveOutcome::Contested), SyncApproval::Contested);
        assert_eq!(approval(ApproveOutcome::NotAsking), SyncApproval::Gone);
        assert_eq!(approve("id"), SyncApproval::Gone, "no hub in tests");
    }

    #[test]
    fn the_dialog_reads_every_state_of_a_code() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let now = ro_sync::auth::now_unix();
        let made = sidecar.add_pending_device("iPhone", now).unwrap();
        assert_eq!(link_state_of(&sidecar, &made.id), SyncLinkState::Waiting);
        let share = ro_sync::auth::b64(&[1u8; ro_sync::auth::SHARE_BYTES]);
        let ro_sync::sidecar::AskOutcome::Asked { value, expires_at } = sidecar
            .ask_to_link(&made.id, &share, Some("iPhone"), now)
            .unwrap()
        else {
            panic!("not asked");
        };
        let code = ro_sync::auth::pairing_code(&made.secret, &made.id, &share, &value);
        assert_eq!(
            link_state_of(&sidecar, &made.id),
            SyncLinkState::Asking {
                request: SyncLinkRequest {
                    id: made.id.clone(),
                    name: "iPhone".into(),
                    code: ro_sync::auth::spaced_code(&code),
                    model: Some("iPhone".into()),
                    contested: false,
                    expires_at,
                }
            }
        );
        sidecar.approve(&made.id, now).unwrap();
        assert_eq!(link_state_of(&sidecar, &made.id), SyncLinkState::Linked);
        sidecar.revoke(&made.id).unwrap();
        assert_eq!(link_state_of(&sidecar, &made.id), SyncLinkState::Gone);
        let late = sidecar
            .add_pending_device("iPad", now - ro_sync::sidecar::LINK_TTL_SECS)
            .unwrap();
        assert_eq!(link_state_of(&sidecar, &late.id), SyncLinkState::Expired);
    }

    fn tailscale(presence: Presence, host: Option<&str>, ips: &[&str]) -> tailnet::Status {
        tailnet::Status {
            presence,
            host: host.map(str::to_owned),
            ips: ips.iter().map(|ip| ip.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn settings_list_linked_devices_and_suggest_a_free_name() {
        let devices = [
            device("iPhone", true, Some(50)),
            device("iPad", false, None),
        ];
        let status = view(
            true,
            &devices,
            &Known::default(),
            &tailscale(
                Presence::Connected,
                Some("mac.tail.ts.net"),
                &["100.64.0.1"],
            ),
        );
        assert!(status.available && status.enabled && !status.full);
        assert_eq!(status.tailscale, SyncTailscale::Connected);
        assert_eq!(status.mac_name.as_deref(), Some("mac.tail.ts.net"));
        assert_eq!(
            status.devices,
            [SyncDevice {
                id: "id-iPhone".into(),
                name: sync_household::ShownName::new("iPhone", true),
                kind: None,
                last_seen: Some(50),
                local_only: false,
            }],
            "a code still waiting is not a linked device"
        );
        assert_eq!(
            status.suggested_name, "iPhone 2",
            "a waiting name is taken too"
        );
    }

    #[test]
    fn the_mac_is_named_by_an_address_only_while_connected() {
        let by_address = view(
            true,
            &[],
            &Known::default(),
            &tailscale(
                Presence::Connected,
                None,
                &["fd7a:115c:a1e0::1", "100.64.0.9"],
            ),
        );
        assert_eq!(by_address.mac_name.as_deref(), Some("100.64.0.9"));
        for (presence, expected) in [
            (Presence::SignedOut, SyncTailscale::SignedOut),
            (Presence::Off, SyncTailscale::Off),
            (Presence::Missing, SyncTailscale::Missing),
        ] {
            let status = view(
                true,
                &[],
                &Known::default(),
                &tailscale(presence, Some("mac.tail.ts.net"), &[]),
            );
            assert_eq!(status.tailscale, expected);
            assert_eq!(status.mac_name, None);
        }
        let full: Vec<Device> = (0..ro_sync::sidecar::MAX_DEVICES)
            .map(|n| device(&format!("phone {n}"), true, None))
            .collect();
        assert!(
            view(
                true,
                &full,
                &Known::default(),
                &tailscale(Presence::Off, None, &[])
            )
            .full
        );
    }

    #[test]
    fn refusals_say_what_the_person_can_fix() {
        assert_eq!(refusal(&CreateError::Name), SyncLinkRefusal::Name);
        assert_eq!(refusal(&CreateError::Taken), SyncLinkRefusal::Taken);
        assert_eq!(refusal(&CreateError::Full), SyncLinkRefusal::Full);
        assert_eq!(refusal(&CreateError::NoAddress), SyncLinkRefusal::Offline);
    }

    #[test]
    fn a_code_never_prints_its_link() {
        let code = SyncLinkCode {
            device_id: "d".into(),
            name: "iPhone".into(),
            link: "ro-sync://pair?secret=s3cr3t".into(),
            qr_size: 21,
            qr_path: "M0 0h1v1h-1z".into(),
            expires_at: 1,
        };
        let printed = format!("{code:?}");
        assert!(!printed.contains("s3cr3t") && !printed.contains("M0 0"));
    }

    #[test]
    fn without_a_hub_every_command_says_unavailable() {
        // Tests never start the hub, so no data folder is set.
        assert_eq!(status_now(), SyncStatus::unavailable());
        assert_eq!(
            start_link("iPhone"),
            SyncLinkStart::Refused {
                reason: SyncLinkRefusal::Unavailable
            }
        );
        assert_eq!(link_state("id"), SyncLinkState::Gone);
    }
}

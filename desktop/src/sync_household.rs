//! Settings › Your devices: this computer's part in the household. It joins
//! the first computer by that computer's link and code, exchanges the
//! household with it about once a minute, and reads the record for the
//! list: every device, which computer keeps the rooms, who adds and removes
//! devices (the first computer), and whether this computer's clock is off. The rules live in
//! `ro_sync::household`; this is the glue.
//!
//! Every target runs it: a computer that joins another needs no listener of
//! its own, so a Windows or Linux computer joins as a Mac does. Only a Mac
//! listens, so only a Mac can be joined.
//!
//! A pending join holds the link's key in memory until it ends; nothing
//! here logs it.

use super::*;
use ro_sync::client::{self, PairingLink, SyncError};
use ro_sync::household::hushall;
use ro_sync::household::{self, JoinCheck, Me, Reach};
use ro_sync::identity::DeviceKind;
use ro_sync::sidecar::{KeptLink, Sidecar};
use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex};

/// Wakes the joiner before its next round.
static NUDGE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// Joins that wait for the other computer, by join id.
static JOINS: Mutex<Option<HashMap<String, PendingJoin>>> = Mutex::new(None);
/// A computer heard from this recently reads as awake.
const AWAKE_SECS: i64 = household::agent_work::AWAKE_SECS;

struct PendingJoin {
    /// The link signed with the key the request made: it carries that key.
    linked: PairingLink,
    /// Its person agreed that joining ends this computer's own group.
    ends_group: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// This computer's kind as the household records it.
fn own_kind() -> &'static str {
    DeviceKind::this_computer()
        .unwrap_or(DeviceKind::Mac)
        .as_str()
}

/// This computer as it names itself to the household.
pub(crate) fn me(sidecar: &Sidecar) -> Me {
    Me {
        name: sync_settings::this_computer_name(sidecar),
        kind: own_kind().to_owned(),
    }
}

/// Starts the round of household exchanges with the computers this one
/// joined. Returns at once; the thread runs until exit.
pub(crate) fn start() {
    let spawned = std::thread::Builder::new()
        .name("ro-household".into())
        .spawn(|| loop {
            exchange_now();
            wait(household::EXCHANGE_EVERY);
        });
    if spawned.is_err() {
        eprintln!("sync: the household thread could not start");
    }
}

/// Has the joiner exchange now rather than at its next round.
pub(crate) fn nudge() {
    *lock(&NUDGE.0) = true;
    NUDGE.1.notify_all();
}

fn wait(timeout: std::time::Duration) {
    let mut woken = lock(&NUDGE.0);
    let deadline = std::time::Instant::now() + timeout;
    while !*woken {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        woken = NUDGE
            .1
            .wait_timeout(woken, left)
            .map_or_else(|poisoned| poisoned.into_inner().0, |(guard, _)| guard);
    }
    *woken = false;
}

fn exchange_now() {
    let Some(sidecar) = sync_settings::sidecar() else {
        return;
    };
    if !sidecar.enabled().unwrap_or(false) {
        return;
    }
    sync_key_sets::tend(&sidecar, &me(&sidecar));
    let _ = household::exchange_all(&sidecar, &me(&sidecar), &hushall::SystemClock::new());
}

/// Another device as the household lists it, not linked here.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncOther {
    /// Its id in the household; removing it takes this id.
    pub(crate) id: String,
    /// The name it shows; None for a computer not heard from yet.
    pub(crate) name: Option<String>,
    /// What it is ("mac", "iphone"), when it said.
    pub(crate) kind: Option<String>,
    pub(crate) state: SyncOtherState,
    /// When this computer last heard from it, in Unix seconds.
    #[specta(type = Option<f64>)]
    pub(crate) last_seen: Option<i64>,
    /// The computer it is linked to, for a device this one knows through
    /// another.
    pub(crate) via: Option<String>,
    /// It is the first computer, which adds and removes devices.
    pub(crate) first: bool,
    /// This computer gave the name it shows; else the device calls itself
    /// so, and the list says it that way.
    pub(crate) vouched: bool,
}

/// How another device stands, in words the list says.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncOtherState {
    /// A computer this one joined answered in the last few minutes.
    Awake,
    /// A computer this one joined has not answered lately.
    Away,
    /// A computer this one joined no longer accepts it.
    Refused,
    /// A computer this one joined has sync turned off.
    SyncOff,
    /// A computer this one joined runs an older ro.
    Outdated,
    /// Known through another computer.
    Through,
}

/// What Settings shows of the household.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HouseholdView {
    /// The computer that keeps your rooms, by name.
    pub(crate) keeper: Option<String>,
    /// This computer gave the keeper's name; else it calls itself so.
    pub(crate) keeper_vouched: bool,
    /// This computer joined another and keeps its own rooms.
    pub(crate) own_rooms: bool,
    pub(crate) others: Vec<SyncOther>,
    /// Linked devices that are household computers: their name and kind.
    pub(crate) computers: HashMap<String, (Option<String>, Option<String>)>,
    /// This computer is the first computer: it adds and removes devices.
    pub(crate) first: bool,
    /// The first computer's name, on every other computer.
    pub(crate) first_name: Option<String>,
    /// Devices linked here that are no member: linked to this computer
    /// only, by the id of their link. Only a computer that is not the first
    /// has them.
    pub(crate) local_only: Vec<String>,
    /// The group has admitted as many devices as it ever may.
    pub(crate) group_full: bool,
    pub(crate) clock_off_minutes: Option<u32>,
    /// This computer and the ones it joined have no first computer: each
    /// joined the other.
    pub(crate) no_first: bool,
    /// Whether this computer heard from its first computer since it joined.
    pub(crate) first_answer: SyncFirstAnswer,
}

/// What a computer that joined another heard of its first computer.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncFirstAnswer {
    /// Nothing to wait for.
    #[default]
    Settled,
    /// It joined less than ten minutes ago and has not heard yet.
    Waiting,
    /// It did not hear in ten minutes: starting over is the way out.
    Never,
}

fn first_answer(sidecar: &Sidecar, now: i64) -> SyncFirstAnswer {
    match household::first_answer(sidecar, now) {
        Ok(household::FirstAnswer::Waiting) => SyncFirstAnswer::Waiting,
        Ok(household::FirstAnswer::Never) => SyncFirstAnswer::Never,
        Ok(household::FirstAnswer::Settled) | Err(_) => SyncFirstAnswer::Settled,
    }
}

fn kind_word(kind: Option<&str>) -> Option<String> {
    kind.and_then(DeviceKind::parse)
        .map(|kind| kind.as_str().to_owned())
}

/// Whether this computer, `own`, gave the name device `id` shows: its own,
/// or on the first computer its label for a device that names itself
/// nothing. Any other name is one the device gave itself.
pub(crate) fn vouched(household: &hushall::Household, own: &str, id: &str) -> bool {
    let first = household.first().is_some_and(|first| first.as_str() == own);
    id == own
        || (first
            && hushall::DeviceId::new(id)
                .ok()
                .and_then(|id| household.device(&id))
                .is_some_and(|device| device.name.is_none() && device.label.is_some()))
}

/// The list from this computer's copy of the household. `linked` are the
/// ids of the devices linked here, which Settings lists on their own.
pub(crate) fn view_of(
    household: &hushall::Household,
    own: &str,
    own_name: &str,
    linked: &HashSet<String>,
    members: &HashMap<String, String>,
    links: &[KeptLink],
    now: i64,
) -> HouseholdView {
    let device_name = |id: &str| {
        hushall::DeviceId::new(id)
            .ok()
            .and_then(|id| household.device(&id))
            .and_then(|device| device.shown_name().map(str::to_owned))
    };
    let first_id = household.first().map(ToString::to_string);
    let first = first_id.as_deref() == Some(own);
    let vouched = |id: &str| vouched(household, own, id);
    // Only the first computer names who keeps the rooms.
    let keeper_id = household::library()
        .and_then(|library| household.assignment(&library))
        .map(|assignment| assignment.runner.to_string())
        .filter(|id| id == own || device_name(id).is_some());
    let keeper = match keeper_id.as_deref() {
        Some(id) if id == own => Some(own_name.to_owned()),
        Some(id) => device_name(id),
        None if !linked.is_empty() => Some(own_name.to_owned()),
        None => None,
    };
    let keeper_vouched = keeper_id.as_deref().map_or(keeper.is_some(), vouched);
    let own_rooms = !links.is_empty() && keeper_id.as_deref() != Some(own);
    let is_first = |id: &str| first_id.as_deref() == Some(id);
    let bound: HashSet<&String> = members.values().collect();
    let via = links
        .iter()
        .find_map(|kept| kept.member.as_deref().and_then(device_name));
    let mut others = Vec::new();
    for kept in links {
        let state = match Reach::parse(&kept.state) {
            Reach::Refused => SyncOtherState::Refused,
            Reach::SyncOff => SyncOtherState::SyncOff,
            Reach::Outdated => SyncOtherState::Outdated,
            Reach::Ok if kept.last_ok.is_some_and(|at| now - at < AWAKE_SECS) => {
                SyncOtherState::Awake
            }
            Reach::Ok | Reach::Unreachable | Reach::Clock => SyncOtherState::Away,
        };
        let device = kept
            .member
            .as_deref()
            .and_then(|id| hushall::DeviceId::new(id).ok())
            .and_then(|id| household.device(&id));
        others.push(SyncOther {
            id: kept
                .member
                .clone()
                .unwrap_or_else(|| kept.link.mac_id.clone()),
            name: device
                .as_ref()
                .and_then(|device| device.shown_name().map(str::to_owned)),
            kind: kind_word(device.as_ref().and_then(|device| device.shown_kind())),
            state,
            last_seen: kept.last_ok,
            via: None,
            first: kept.member.as_deref().is_some_and(is_first),
            vouched: kept.member.as_deref().is_some_and(vouched),
        });
    }
    for device in household.devices() {
        let id = device.id.to_string();
        let listed = id == own
            || linked.contains(&id)
            || bound.contains(&id)
            || others.iter().any(|other| other.id == id);
        if listed {
            continue;
        }
        others.push(SyncOther {
            name: device.shown_name().map(str::to_owned),
            kind: kind_word(device.shown_kind()),
            first: is_first(&id),
            vouched: vouched(&id),
            id,
            state: SyncOtherState::Through,
            last_seen: None,
            via: via.clone(),
        });
    }
    let computers = members
        .iter()
        .filter_map(|(device_id, member)| {
            let device = household.device(&hushall::DeviceId::new(member.as_str()).ok()?)?;
            // A phone that takes part is bound too; it is no computer.
            household::is_computer(&device).then(|| (device_id.clone(), (device.name, device.kind)))
        })
        .collect();
    let mut local_only: Vec<String> = if first {
        Vec::new()
    } else {
        linked
            .iter()
            .filter(|device_id| {
                !members
                    .get(*device_id)
                    .and_then(|member| hushall::DeviceId::new(member.as_str()).ok())
                    .is_some_and(|member| household.is_member(&member))
            })
            .cloned()
            .collect()
    };
    local_only.sort();
    HouseholdView {
        keeper,
        keeper_vouched,
        own_rooms,
        others,
        computers,
        first_name: if first {
            None
        } else {
            first_id.as_deref().and_then(device_name)
        },
        first,
        local_only,
        group_full: first && household.admitted_count() >= hushall::MAX_ADMITTED,
        clock_off_minutes: None,
        no_first: false,
        first_answer: SyncFirstAnswer::Settled,
    }
}

/// The household view of the sidecar now.
pub(crate) fn view(sidecar: &Sidecar, linked: &HashSet<String>) -> HouseholdView {
    let (Ok(household), Ok(own), Ok(members), Ok(links)) = (
        household::read(sidecar),
        sidecar.member_id(),
        sidecar.household_members(),
        sidecar.kept_links(),
    ) else {
        return HouseholdView::default();
    };
    HouseholdView {
        clock_off_minutes: household::clock_off_minutes(sidecar)
            .ok()
            .flatten()
            .map(|minutes| u32::try_from(minutes).unwrap_or(u32::MAX)),
        no_first: household::no_first(sidecar).unwrap_or(false),
        first_answer: first_answer(sidecar, ro_sync::auth::now_unix()),
        ..view_of(
            &household,
            &own,
            &sync_settings::this_computer_name(sidecar),
            linked,
            &members,
            &links,
            ro_sync::auth::now_unix(),
        )
    }
}

/// Why this computer did not ask to join.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncJoinRefusal {
    /// The text is not a link from ro.
    NotALink,
    /// The link is from another version of ro.
    Version,
    /// The link was made on this computer.
    ThisComputer,
    /// The other computer did not answer.
    Unreachable,
    /// Another device already used the link.
    Used,
    /// The link is gone: past its ten minutes, or withdrawn.
    Expired,
    /// The other computer has sync turned off.
    SyncOff,
    /// Sync is off here.
    SyncOffHere,
    /// This build keeps no sync state.
    Unavailable,
    Failed,
}

/// A device of this computer's own group, as the join warning names it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncEndsDevice {
    pub(crate) name: Option<String>,
    /// What it is ("mac", "iphone"), when it said.
    pub(crate) kind: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncJoinStart {
    /// Asked: both screens show `code` until the other computer allows it.
    Asked {
        join_id: String,
        /// The six digits, spaced: "472 915".
        code: String,
        /// When the request stops waiting, in Unix seconds.
        #[specta(type = Option<f64>)]
        expires_at: Option<i64>,
    },
    Refused {
        reason: SyncJoinRefusal,
    },
    /// Not asked: this is the first computer of a group, and joining ends
    /// it. These devices stop syncing with it and must be added again on
    /// the computer it joins. Asked only once its person agrees.
    EndsGroup {
        devices: Vec<SyncEndsDevice>,
    },
    /// Not asked: this computer is in another computer's group and leaves
    /// that one first, whatever its person agrees to.
    LeaveFirst {
        /// Its first computer, by name, when this computer heard it.
        first_name: Option<String>,
        /// It wrote its leave, and the first computer has not taken it yet.
        leaving: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum SyncJoinState {
    /// The other computer has not allowed it yet.
    Waiting,
    /// Allowed: the computers exchange from now on.
    Joined { name: Option<String> },
    /// Allowed, but the other computer runs an older ro; nothing was kept.
    OldVersion { name: Option<String> },
    /// Not allowed, or past its time.
    Refused,
    /// No such join: cancelled or ended.
    Gone,
}

fn refusal_of(error: &SyncError) -> SyncJoinRefusal {
    match error {
        SyncError::Unreachable => SyncJoinRefusal::Unreachable,
        SyncError::CodeUsed => SyncJoinRefusal::Used,
        SyncError::Unauthorized => SyncJoinRefusal::Expired,
        SyncError::MacSyncOff => SyncJoinRefusal::SyncOff,
        _ => SyncJoinRefusal::Failed,
    }
}

/// The devices joining ends the group of, by name and kind; None when the
/// list cannot be read.
fn ends_group(sidecar: &Sidecar) -> Option<Vec<SyncEndsDevice>> {
    let household = household::read(sidecar).ok()?;
    let own = hushall::DeviceId::new(sidecar.member_id().ok()?).ok()?;
    let ids = household::group_a_join_ends(sidecar).ok()?;
    Some(
        ids.iter()
            .map(|id| {
                let (name, _) = household::named(sidecar, &household, &own, id);
                SyncEndsDevice {
                    name,
                    kind: kind_word(household.device(id).as_ref().and_then(|d| d.shown_kind())),
                }
            })
            .collect(),
    )
}

/// What a request to join answers instead of asking: on a computer in
/// another's group, that it leaves that one first; on the first computer
/// of a group, until its person agreed that joining ends it, the devices it
/// ends. None: it may ask.
fn must_agree(sidecar: &Sidecar, agreed: bool) -> Option<SyncJoinStart> {
    match household::must_leave_first(sidecar) {
        Ok(false) => {}
        Ok(true) => {
            return Some(SyncJoinStart::LeaveFirst {
                first_name: first_name(sidecar),
                leaving: leaving(sidecar),
            })
        }
        Err(_) => {
            return Some(SyncJoinStart::Refused {
                reason: SyncJoinRefusal::Failed,
            })
        }
    }
    if agreed {
        return None;
    }
    match ends_group(sidecar) {
        Some(devices) if devices.is_empty() => None,
        Some(devices) => Some(SyncJoinStart::EndsGroup { devices }),
        None => Some(SyncJoinStart::Refused {
            reason: SyncJoinRefusal::Failed,
        }),
    }
}

/// The name the first computer shows here.
fn first_name(sidecar: &Sidecar) -> Option<String> {
    let household = household::read(sidecar).ok()?;
    let own = hushall::DeviceId::new(sidecar.member_id().ok()?).ok()?;
    let first = household.first()?.clone();
    household::named(sidecar, &household, &own, &first).0
}

fn start_join(text: &str, agreed_ends_group: bool) -> SyncJoinStart {
    let refused = |reason| SyncJoinStart::Refused { reason };
    let Some(sidecar) = sync_settings::sidecar() else {
        return refused(SyncJoinRefusal::Unavailable);
    };
    match sidecar.enabled() {
        Ok(true) => {}
        Ok(false) => return refused(SyncJoinRefusal::SyncOffHere),
        Err(_) => return refused(SyncJoinRefusal::Failed),
    }
    let link = match PairingLink::parse(text) {
        Ok(link) => link,
        Err(client::LinkError::Version) => return refused(SyncJoinRefusal::Version),
        Err(_) => return refused(SyncJoinRefusal::NotALink),
    };
    if sidecar.mac_id().is_ok_and(|own| own == link.mac_id) {
        return refused(SyncJoinRefusal::ThisComputer);
    }
    // A leave still on its way goes now, so the join need not wait a round.
    if leaving(&sidecar) {
        let _ = household::exchange_all(&sidecar, &me(&sidecar), &hushall::SystemClock::new());
    }
    if let Some(answer) = must_agree(&sidecar, agreed_ends_group) {
        return answer;
    }
    let (Ok(share), Ok(join_id)) = (client::new_share(), ro_sync::auth::new_id()) else {
        return refused(SyncJoinRefusal::Failed);
    };
    let asked = match client::ask_to_link(&link, &share, Some(household::model_word(own_kind()))) {
        Ok(asked) => asked,
        Err(error) => return refused(refusal_of(&error)),
    };
    let code = ro_sync::auth::spaced_code(&link.pairing_code(&share, &asked.value));
    let linked = link.linked(&share, &asked.value);
    lock(&JOINS).get_or_insert_with(HashMap::new).insert(
        join_id.clone(),
        PendingJoin {
            linked,
            ends_group: agreed_ends_group,
        },
    );
    SyncJoinStart::Asked {
        join_id,
        code,
        expires_at: asked.expires_at,
    }
}

fn pending(join_id: &str) -> Option<(PairingLink, bool)> {
    lock(&JOINS)
        .as_ref()
        .and_then(|joins| joins.get(join_id))
        .map(|join| (join.linked.clone(), join.ends_group))
}

fn end(join_id: &str) -> Option<PairingLink> {
    lock(&JOINS)
        .as_mut()
        .and_then(|joins| joins.remove(join_id))
        .map(|join| join.linked)
}

fn join_state(join_id: &str) -> SyncJoinState {
    let (Some((linked, ends_group)), Some(sidecar)) = (pending(join_id), sync_settings::sidecar())
    else {
        return SyncJoinState::Gone;
    };
    match household::check_join(&sidecar, &linked, ro_sync::auth::now_unix(), ends_group) {
        Ok(JoinCheck::Waiting | JoinCheck::Unreachable) => SyncJoinState::Waiting,
        Ok(JoinCheck::Joined { name }) => {
            end(join_id);
            nudge();
            SyncJoinState::Joined { name }
        }
        Ok(JoinCheck::OldVersion { name }) => {
            end(join_id);
            SyncJoinState::OldVersion { name }
        }
        Ok(JoinCheck::Refused | JoinCheck::EndsGroup | JoinCheck::LeaveFirst) | Err(_) => {
            end(join_id);
            SyncJoinState::Refused
        }
    }
}

/// Asks the computer a link names to let this computer join it. On the
/// first computer of a group, only once its person agreed that joining
/// ends that group (`ends_group`); else it answers which devices it ends.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_join_start(
    caller: WebviewWindow,
    link: String,
    ends_group: bool,
) -> SyncJoinStart {
    if !authorize(&caller, CallerPolicy::Main, "sync_join_start") {
        return SyncJoinStart::Refused {
            reason: SyncJoinRefusal::Unavailable,
        };
    }
    tauri::async_runtime::spawn_blocking(move || start_join(&link, ends_group))
        .await
        .unwrap_or(SyncJoinStart::Refused {
            reason: SyncJoinRefusal::Failed,
        })
}

/// Where a join stands; the dialog asks while it shows.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_join_state(caller: WebviewWindow, join_id: String) -> SyncJoinState {
    if !authorize(&caller, CallerPolicy::Main, "sync_join_state") {
        return SyncJoinState::Gone;
    }
    tauri::async_runtime::spawn_blocking(move || join_state(&join_id))
        .await
        .unwrap_or(SyncJoinState::Gone)
}

/// Stops asking to join, so the other computer cannot allow it any more.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_join_cancel(caller: WebviewWindow, join_id: String) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "sync_join_cancel") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        end(&join_id).is_some_and(|linked| {
            let _ = client::withdraw_link(&linked);
            true
        })
    })
    .await
    .unwrap_or(false)
}

/// A device that left or was removed, as Your devices lists it, with no
/// buttons: to add it again, its person links it again.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncGone {
    pub(crate) id: String,
    /// The name it was last known by.
    pub(crate) name: Option<String>,
    /// This computer gave the name; else the device calls itself so.
    pub(crate) vouched: bool,
    /// What it is ("mac", "iphone"), when it is a kind this build knows.
    pub(crate) kind: Option<String>,
    /// It left by itself; else the first computer removed it.
    pub(crate) left: bool,
    /// When, in Unix seconds.
    #[specta(type = f64)]
    pub(crate) at: i64,
}

/// Every device that left or was removed, oldest first.
pub(crate) fn gone(sidecar: &Sidecar) -> Vec<SyncGone> {
    household::gone(sidecar)
        .unwrap_or_default()
        .into_iter()
        .map(|gone| SyncGone {
            id: gone.id,
            name: gone.name,
            vouched: gone.vouched,
            kind: gone.kind,
            left: gone.left,
            at: i64::try_from(gone.at_ms / 1000).unwrap_or(i64::MAX),
        })
        .collect()
}

/// What a removal did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncRemoveOutcome {
    /// Removed here; the others learn at their next exchange.
    Done,
    /// Only the first computer removes devices; this is another one.
    NotFirst,
    /// Nothing by that id is known here any more.
    Unknown,
    /// It could not be read or written here.
    Failed,
}

/// Removes a device from the household, on the first computer: a device
/// linked here, or one the household lists. For good: to add it again,
/// its person links it again. The others learn at their next exchange.
pub(crate) fn remove(sidecar: &Sidecar, id: &str) -> SyncRemoveOutcome {
    let outcome = match household::remove(sidecar, &me(sidecar), id, &hushall::SystemClock::new()) {
        Ok(household::RemoveOutcome::Done) => SyncRemoveOutcome::Done,
        Ok(household::RemoveOutcome::NotFirst) => SyncRemoveOutcome::NotFirst,
        Ok(household::RemoveOutcome::Unknown) => SyncRemoveOutcome::Unknown,
        Err(_) => SyncRemoveOutcome::Failed,
    };
    nudge();
    outcome
}

/// Leaves the group, on a computer that is not the first
/// ([`household::leave`]). True when the leave was written; it goes to the
/// first computer at once.
pub(crate) fn leave(sidecar: &Sidecar) -> bool {
    let done =
        household::leave(sidecar, &me(sidecar), &hushall::SystemClock::new()).unwrap_or(false);
    nudge();
    done
}

/// Whether this computer wrote its leave and the first computer has not
/// taken it yet.
pub(crate) fn leaving(sidecar: &Sidecar) -> bool {
    household::leaving(sidecar).unwrap_or(false)
}

/// Stops syncing with device `id` here, at once, on a computer that is not
/// the first ([`household::stop_here`]). True when a link went.
pub(crate) fn stop_here(sidecar: &Sidecar, id: &str) -> bool {
    household::stop_here(sidecar, id).unwrap_or(false)
}

/// Starts over on this computer ([`household::start_over`]): a new group
/// with only this computer in it, as its first computer. Every device
/// linked here must link again. A computer that followed another's rooms
/// keeps what it last read as its own.
pub(crate) fn start_over(sidecar: &Sidecar) -> bool {
    let done = household::start_over(sidecar, &me(sidecar), &hushall::SystemClock::new()).is_ok();
    if done {
        crate::sync_rooms::stop_following();
    }
    nudge();
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use hushall::{DeviceField, DeviceId, Hlc, Household, Key, RecordKey, Root, Signer, Trust};
    use serde_json::json;

    /// The signer of `name`, its key made from its name (tests only).
    fn signer(name: &str) -> Signer {
        let mut seed = [7u8; 32];
        for (n, byte) in name.bytes().enumerate() {
            seed[n % 32] ^= byte;
        }
        Signer::of(RecordKey::from_seed(&seed).unwrap())
    }

    /// The household id of `name`: its key.
    fn id(name: &str) -> String {
        signer(name).id().to_string()
    }

    fn device(name: &str) -> DeviceId {
        signer(name).id().clone()
    }

    /// An empty household whose first computer is my-mac.
    fn trusted() -> Household {
        Household::trusting(Trust {
            label: ro_sync::auth::SCHEME.record_label,
            root: Some(Root::of(signer("my-mac").public())),
            signer: None,
            families: ro_sync::household::key_sets::FAMILIES,
            guarded: household::GUARDED,
            heavy: household::HEAVY,
        })
    }

    fn put(household: &mut Household, hlc: &mut Hlc, by: &str, key: Key, value: serde_json::Value) {
        household.write_as(&signer(by), hlc, 5, key, value).unwrap();
    }

    /// A device my-mac admitted (or my-mac itself), that named itself.
    fn named(household: &mut Household, hlc: &mut Hlc, who: &str, name: &str, kind: &str) {
        put(
            household,
            hlc,
            "my-mac",
            Key::Device(device(who), DeviceField::Joined),
            json!({ "kind": kind }),
        );
        put(
            household,
            hlc,
            who,
            Key::Device(device(who), DeviceField::Name),
            json!(name),
        );
    }

    fn kept(member: Option<&str>, state: &str, last_ok: Option<i64>) -> KeptLink {
        KeptLink {
            member: member.map(str::to_owned),
            link: PairingLink::new(
                "mac_link".into(),
                "air_device".into(),
                None,
                vec!["100.64.0.1".parse().unwrap()],
                ro_sync::DEFAULT_PORT,
                &[7u8; 32],
            )
            .unwrap(),
            joined_at: 1,
            last_ok,
            offset_secs: 0,
            state: state.into(),
        }
    }

    /// my-mac is the first computer and keeps the rooms; my-air joined it;
    /// my-mac linked a phone.
    fn household() -> Household {
        let mut household = trusted();
        let mut hlc = Hlc::default();
        named(&mut household, &mut hlc, "my-mac", "my-mac", "mac");
        named(&mut household, &mut hlc, "my-air", "my-air", "mac");
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Device(device("phone"), DeviceField::Joined),
            json!({ "kind": "iPhone" }),
        );
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Device(device("phone"), DeviceField::Label),
            json!({"name": "my-phone", "kind": "iPhone"}),
        );
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Runner(household::library().unwrap()),
            json!(id("my-mac")),
        );
        household
    }

    #[test]
    fn a_computer_that_is_not_first_names_the_first_and_its_devices_in_words() {
        let now = 10_000;
        let cases = [
            ("ok", Some(now - 60), SyncOtherState::Awake),
            ("ok", Some(now - AWAKE_SECS), SyncOtherState::Away),
            ("unreachable", Some(now - 60), SyncOtherState::Away),
            ("refused", None, SyncOtherState::Refused),
            ("sync_off", None, SyncOtherState::SyncOff),
            ("outdated", None, SyncOtherState::Outdated),
        ];
        for (state, last_ok, expected) in cases {
            let view = view_of(
                &household(),
                &id("my-air"),
                "my-air",
                &HashSet::new(),
                &HashMap::new(),
                &[kept(Some(&id("my-mac")), state, last_ok)],
                now,
            );
            assert_eq!(view.keeper.as_deref(), Some("my-mac"));
            assert!(view.own_rooms, "my-air keeps its own rooms");
            assert!(!view.first);
            assert_eq!(view.first_name.as_deref(), Some("my-mac"));
            assert_eq!(
                view.others,
                [
                    SyncOther {
                        id: id("my-mac"),
                        name: Some("my-mac".into()),
                        kind: Some("mac".into()),
                        state: expected,
                        last_seen: last_ok,
                        via: None,
                        first: true,
                        // my-air did not name it: it calls itself so.
                        vouched: false,
                    },
                    SyncOther {
                        id: id("phone"),
                        name: Some("my-phone".into()),
                        kind: Some("iphone".into()),
                        state: SyncOtherState::Through,
                        last_seen: None,
                        via: Some("my-mac".into()),
                        first: false,
                        vouched: false,
                    },
                ],
                "{state}"
            );
        }
    }

    #[test]
    fn the_first_computer_lists_only_what_is_not_linked_here_and_names_itself() {
        let linked: HashSet<String> = ["air_device".to_owned(), "phone_device".to_owned()].into();
        let members = HashMap::from([
            ("air_device".to_owned(), id("my-air")),
            ("phone_device".to_owned(), id("phone")),
        ]);
        let view = view_of(
            &household(),
            &id("my-mac"),
            "my-mac",
            &linked,
            &members,
            &[],
            1,
        );
        assert_eq!(view.keeper.as_deref(), Some("my-mac"));
        assert!(view.first && view.first_name.is_none());
        assert_eq!(
            view.computers.get("phone_device"),
            None,
            "a phone is no computer"
        );
        assert!(!view.own_rooms);
        assert!(view.others.is_empty(), "every device is linked here");
        assert!(
            view.local_only.is_empty(),
            "the first computer links members"
        );
        assert!(!view.group_full);
        assert_eq!(
            view.computers.get("air_device"),
            Some(&(Some("my-air".to_owned()), Some("mac".to_owned())))
        );
        // A lone computer with phones keeps their rooms; one with none
        // names nobody.
        let lone = Household::new();
        let phones: HashSet<String> = ["phone_device".to_owned()].into();
        let view = view_of(&lone, "my-mac", "my-mac", &phones, &HashMap::new(), &[], 1);
        assert_eq!(view.keeper.as_deref(), Some("my-mac"));
        let view = view_of(
            &lone,
            "my-mac",
            "my-mac",
            &HashSet::new(),
            &HashMap::new(),
            &[],
            1,
        );
        assert_eq!(view, HouseholdView::default());
        // A computer joined but not heard from yet is listed by its link.
        let view = view_of(
            &lone,
            "my-air",
            "my-air",
            &HashSet::new(),
            &HashMap::new(),
            &[kept(None, "unreachable", None)],
            1,
        );
        assert_eq!(view.others[0].id, "mac_link");
        assert_eq!(view.others[0].name, None);
        assert!(view.own_rooms);
    }

    /// A phone linked to a computer that is not the first is no member:
    /// that computer marks it as linked to it only.
    #[test]
    fn a_phone_linked_to_another_computer_is_marked_as_linked_there_only() {
        let linked: HashSet<String> = ["pad_device".to_owned()].into();
        let members = HashMap::from([("pad_device".to_owned(), id("my-pad"))]);
        let view = view_of(
            &household(),
            &id("my-air"),
            "my-air",
            &linked,
            &members,
            &[kept(Some(&id("my-mac")), "ok", Some(1))],
            1,
        );
        assert_eq!(view.local_only, ["pad_device"]);
        // A device linked here that the first computer admitted is no such.
        let members = HashMap::from([("pad_device".to_owned(), id("phone"))]);
        let view = view_of(
            &household(),
            &id("my-air"),
            "my-air",
            &linked,
            &members,
            &[],
            1,
        );
        assert!(view.local_only.is_empty());
    }

    #[test]
    fn join_refusals_say_what_the_person_can_fix() {
        let cases = [
            (SyncError::Unreachable, SyncJoinRefusal::Unreachable),
            (SyncError::CodeUsed, SyncJoinRefusal::Used),
            (SyncError::Unauthorized, SyncJoinRefusal::Expired),
            (SyncError::MacSyncOff, SyncJoinRefusal::SyncOff),
            (SyncError::Protocol, SyncJoinRefusal::Failed),
        ];
        for (error, refusal) in cases {
            assert_eq!(refusal_of(&error), refusal);
        }
    }

    /// A name this computer did not give reads as the device's own claim,
    /// the keeper's too; only the first computer names the keeper.
    #[test]
    fn a_name_this_computer_did_not_give_is_marked_and_only_the_first_names_the_keeper() {
        let mut household = trusted();
        let mut hlc = Hlc::default();
        named(&mut household, &mut hlc, "my-mac", "my-mac", "mac");
        named(&mut household, &mut hlc, "my-air", "Desk", "mac");
        // A phone that names itself nothing, labelled by the first computer.
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Device(device("phone"), DeviceField::Joined),
            json!({ "kind": "iphone" }),
        );
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Device(device("phone"), DeviceField::Label),
            json!({ "name": "my-phone", "kind": "iphone" }),
        );
        // my-air cannot name itself to keep the rooms.
        let library = household::library().unwrap();
        assert!(household
            .write_as(
                &signer("my-air"),
                &mut hlc,
                5,
                Key::Runner(library.clone()),
                json!(id("my-air"))
            )
            .is_err());
        let rows = |household: &Household, own: &str| {
            let view = view_of(
                household,
                &id(own),
                own,
                &HashSet::new(),
                &HashMap::new(),
                &[],
                1,
            );
            let rows: Vec<(Option<String>, bool, bool)> = view
                .others
                .iter()
                .map(|other| (other.name.clone(), other.vouched, other.first))
                .collect();
            (rows, view.keeper, view.keeper_vouched)
        };
        let (from_first, keeper, keeper_vouched) = rows(&household, "my-mac");
        assert_eq!(
            [
                (Some("Desk".into()), false, false),
                (Some("my-phone".into()), true, false),
            ]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
            from_first.iter().cloned().collect()
        );
        assert_eq!((keeper, keeper_vouched), (None, false));
        // The first computer names my-air: that counts, and my-air's own
        // name for itself is still its claim.
        put(
            &mut household,
            &mut hlc,
            "my-mac",
            Key::Runner(library),
            json!(id("my-air")),
        );
        let (from_air, keeper, keeper_vouched) = rows(&household, "my-air");
        assert_eq!((keeper.as_deref(), keeper_vouched), (Some("my-air"), true));
        let (_, keeper, keeper_vouched) = rows(&household, "my-mac");
        assert_eq!((keeper.as_deref(), keeper_vouched), (Some("Desk"), false));
        // On my-air, the first computer's row calls itself, marked first.
        assert!(from_air.contains(&(Some("my-mac".into()), false, true)));
    }

    /// On the first computer of a group a request to join answers which
    /// devices it ends, and asks nothing, until its person agreed.
    #[test]
    fn a_first_computer_with_devices_asks_no_other_until_its_person_agreed() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let own = Me {
            name: "my-mac".into(),
            kind: "mac".into(),
        };
        let clock = hushall::SystemClock::new();
        household::start_over(&sidecar, &own, &clock).unwrap();
        assert_eq!(must_agree(&sidecar, false), None, "alone, it may ask");
        let mut copy = household::read(&sidecar).unwrap();
        let first = hushall::DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let mut hlc = Hlc::default();
        let now = u64::try_from(ro_sync::auth::now_unix()).unwrap() * 1000;
        let admitted = copy
            .write(
                &first,
                &mut hlc,
                now,
                Key::Device(device("my-pad"), DeviceField::Joined),
                json!({ "kind": "ipad" }),
            )
            .unwrap();
        hushall::Store::keep(&sidecar, &[admitted]).unwrap();
        assert_eq!(
            must_agree(&sidecar, false),
            Some(SyncJoinStart::EndsGroup {
                devices: vec![SyncEndsDevice {
                    name: None,
                    kind: Some("ipad".into()),
                }],
            })
        );
        assert_eq!(must_agree(&sidecar, true), None);
        let after = household::read(&sidecar).unwrap();
        assert!(after.is_first(&first) && after.is_member(&device("my-pad")));
    }

    /// A computer in another's group is told to leave it first, also when
    /// its person agreed to end a group; nothing is asked and nothing
    /// changes.
    #[test]
    fn a_computer_in_a_group_is_told_to_leave_it_first() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        sidecar.keep_link(&kept(None, "", None).link, 1).unwrap();
        for agreed in [false, true] {
            assert_eq!(
                must_agree(&sidecar, agreed),
                Some(SyncJoinStart::LeaveFirst {
                    first_name: None,
                    leaving: false,
                })
            );
        }
        assert_eq!(sidecar.kept_links().unwrap().len(), 1);
        assert_eq!(first_answer(&sidecar, 2), SyncFirstAnswer::Waiting);
        assert_eq!(first_answer(&sidecar, 10_000), SyncFirstAnswer::Never);
    }

    #[test]
    fn without_sync_state_a_join_is_unavailable_and_unknown_joins_are_gone() {
        // Tests never start sync, so no data folder is set.
        assert_eq!(
            start_join("ro-sync://pair?v=1", false),
            SyncJoinStart::Refused {
                reason: SyncJoinRefusal::Unavailable
            }
        );
        assert_eq!(join_state("nobody"), SyncJoinState::Gone);
        assert!(end("nobody").is_none());
    }
}

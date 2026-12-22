//! Settings › Your devices: this computer's part in the household. It joins
//! another computer by that computer's link and code, exchanges the
//! household with every computer it joined about once a minute, and reads
//! the record for the list: every device, which computer keeps the rooms,
//! and whether this computer's clock is off. The rules live in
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
    /// It was in the group before this computer, so this computer may not
    /// remove it ([`household::REMOVAL`]). Settings offers no Remove and
    /// says why.
    pub(crate) here_first: bool,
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
    /// Known through another computer.
    Through,
}

/// What Settings shows of the household.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HouseholdView {
    /// The computer that keeps your rooms, by name.
    pub(crate) keeper: Option<String>,
    /// This computer joined another and keeps its own rooms.
    pub(crate) own_rooms: bool,
    pub(crate) others: Vec<SyncOther>,
    /// Linked devices that are household computers: their name and kind.
    pub(crate) computers: HashMap<String, (Option<String>, Option<String>)>,
    /// Computers that can no longer add devices and that this computer may
    /// allow again, by the id of their row.
    pub(crate) allow_again: Vec<String>,
    pub(crate) clock_off_minutes: Option<u32>,
}

fn kind_word(kind: Option<&str>) -> Option<String> {
    kind.and_then(DeviceKind::parse)
        .map(|kind| kind.as_str().to_owned())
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
    let own_rooms = !links.is_empty() && keeper_id.as_deref() != Some(own);
    let own_id = hushall::DeviceId::new(own).ok();
    let here_first = |member: Option<&str>| {
        let target = member.and_then(|id| hushall::DeviceId::new(id).ok());
        match (&own_id, target) {
            (Some(own), Some(target)) => {
                household.is_member(&target) && !household.may_remove(own, &target)
            }
            _ => false,
        }
    };
    let bound: HashSet<&String> = members.values().collect();
    let via = links
        .iter()
        .find_map(|kept| kept.member.as_deref().and_then(device_name));
    let mut others = Vec::new();
    for kept in links {
        let state = match Reach::parse(&kept.state) {
            Reach::Refused => SyncOtherState::Refused,
            Reach::SyncOff => SyncOtherState::SyncOff,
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
            here_first: here_first(kept.member.as_deref()),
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
            id,
            state: SyncOtherState::Through,
            last_seen: None,
            via: via.clone(),
            here_first: here_first(Some(&device.id.to_string())),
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
    // A linked device's row has the id of its link here.
    let row_of = |member: &str| {
        members
            .iter()
            .find(|(device_id, bound)| bound.as_str() == member && linked.contains(*device_id))
            .map_or_else(|| member.to_owned(), |(device_id, _)| device_id.clone())
    };
    let allow_again = own_id
        .as_ref()
        .map(|own| {
            household
                .devices()
                .into_iter()
                .filter(|device| household::may_allow_again(household, own, &device.id))
                .map(|device| row_of(device.id.as_str()))
                .collect()
        })
        .unwrap_or_default();
    HouseholdView {
        keeper,
        own_rooms,
        others,
        computers,
        allow_again,
        clock_off_minutes: None,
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

fn start_join(text: &str) -> SyncJoinStart {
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
    let (Ok(share), Ok(join_id)) = (client::new_share(), ro_sync::auth::new_id()) else {
        return refused(SyncJoinRefusal::Failed);
    };
    let asked = match client::ask_to_link(&link, &share, Some(household::model_word(own_kind()))) {
        Ok(asked) => asked,
        Err(error) => return refused(refusal_of(&error)),
    };
    let code = ro_sync::auth::spaced_code(&link.pairing_code(&share, &asked.value));
    let linked = link.linked(&share, &asked.value);
    lock(&JOINS)
        .get_or_insert_with(HashMap::new)
        .insert(join_id.clone(), PendingJoin { linked });
    SyncJoinStart::Asked {
        join_id,
        code,
        expires_at: asked.expires_at,
    }
}

fn pending(join_id: &str) -> Option<PairingLink> {
    lock(&JOINS)
        .as_ref()
        .and_then(|joins| joins.get(join_id))
        .map(|join| join.linked.clone())
}

fn end(join_id: &str) -> Option<PairingLink> {
    lock(&JOINS)
        .as_mut()
        .and_then(|joins| joins.remove(join_id))
        .map(|join| join.linked)
}

fn join_state(join_id: &str) -> SyncJoinState {
    let (Some(linked), Some(sidecar)) = (pending(join_id), sync_settings::sidecar()) else {
        return SyncJoinState::Gone;
    };
    match household::check_join(&sidecar, &linked, ro_sync::auth::now_unix()) {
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
        Ok(JoinCheck::Refused) | Err(_) => {
            end(join_id);
            SyncJoinState::Refused
        }
    }
}

/// Asks the computer a link names to let this computer join it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_join_start(caller: WebviewWindow, link: String) -> SyncJoinStart {
    if !authorize(&caller, CallerPolicy::Main, "sync_join_start") {
        return SyncJoinStart::Refused {
            reason: SyncJoinRefusal::Unavailable,
        };
    }
    tauri::async_runtime::spawn_blocking(move || start_join(&link))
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

/// A device added from the one a removal would take, as the dialog lists
/// it with a box to keep it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncAddedFrom {
    pub(crate) id: String,
    /// The name to show: this computer's own name for it when it has one
    /// (`vouched`), else the name it gives itself.
    pub(crate) name: Option<String>,
    /// The name comes from this computer, not from the device itself.
    pub(crate) vouched: bool,
    /// What it is ("mac", "iphone"), as it was added.
    pub(crate) kind: Option<String>,
    /// The name of the device that added it.
    pub(crate) by: Option<String>,
    /// That name comes from this computer.
    pub(crate) by_vouched: bool,
    /// When it was added, in Unix seconds.
    #[specta(type = Option<f64>)]
    pub(crate) added_at: Option<i64>,
}

/// A device the one being removed (or one added from it) had removed: it
/// comes back once that one goes, unless this computer keeps it removed.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncHadRemoved {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    /// The name comes from this computer, not from the device itself.
    pub(crate) vouched: bool,
    /// What it is ("mac", "iphone"), as it was added.
    pub(crate) kind: Option<String>,
    /// The name of the device that removed it.
    pub(crate) by: Option<String>,
    /// That name comes from this computer.
    pub(crate) by_vouched: bool,
    /// This computer can keep it removed, with a removal of its own.
    pub(crate) can_keep_removed: bool,
}

/// A device named in the list, and whether this computer gave the name.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncNamed {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    /// The name comes from this computer, not from the device itself.
    pub(crate) vouched: bool,
}

/// Why a device that had a place does not stand.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncAwayWhy {
    /// It removed itself.
    Left,
    /// A device that stands removed it.
    Removed,
    /// The device that added it no longer stands.
    AdderGone,
    /// Another device uses the key it was added with.
    KeyHeld,
}

/// A device that left or was removed, or that went with the device that
/// added it, as Your devices lists it.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncAway {
    pub(crate) device: SyncNamed,
    /// What it is ("mac", "iphone"), as it was added.
    pub(crate) kind: Option<String>,
    pub(crate) why: SyncAwayWhy,
    /// The device that removed it, added it, or uses its key.
    pub(crate) by: Option<SyncNamed>,
    /// Why that device does not stand, when it does not.
    pub(crate) by_away: Option<SyncAwayWhy>,
    /// When it left or was removed, in Unix seconds, as the remover said.
    #[specta(type = Option<f64>)]
    pub(crate) at: Option<i64>,
    /// This computer can bring it back ([`bring_back`]).
    pub(crate) can_bring_back: bool,
    /// The devices it had removed; that removal counts no more.
    pub(crate) had_removed: Vec<SyncNamed>,
}

fn away_why(why: household::AwayWhy) -> SyncAwayWhy {
    match why {
        household::AwayWhy::Left => SyncAwayWhy::Left,
        household::AwayWhy::Removed => SyncAwayWhy::Removed,
        household::AwayWhy::AdderGone => SyncAwayWhy::AdderGone,
        household::AwayWhy::KeyHeld => SyncAwayWhy::KeyHeld,
    }
}

fn named(named: household::Named) -> SyncNamed {
    SyncNamed {
        id: named.id,
        name: named.name,
        vouched: named.vouched,
    }
}

/// Every device that had a place and does not stand now, with why.
pub(crate) fn away(sidecar: &Sidecar) -> Vec<SyncAway> {
    household::away(sidecar)
        .unwrap_or_default()
        .into_iter()
        .map(|away| SyncAway {
            device: named(away.device),
            kind: kind_word(away.kind.as_deref()),
            why: away_why(away.why),
            by: away.by.map(named),
            by_away: away.by_away.map(away_why),
            at: away.at_ms.and_then(|ms| i64::try_from(ms / 1000).ok()),
            can_bring_back: away.can_bring_back,
            had_removed: away.had_removed.into_iter().map(named).collect(),
        })
        .collect()
}

/// Brings back device `id`, added from a device that no longer stands
/// ([`household::bring_back`]). True when it stands again.
pub(crate) fn bring_back(sidecar: &Sidecar, id: &str) -> bool {
    let done = household::bring_back(sidecar, &me(sidecar), id, &hushall::SystemClock::new())
        .unwrap_or(false);
    nudge();
    done
}

/// What removing a device here would do, read before the dialog shows.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncRemovePlan {
    /// This computer may remove it; false when it was here first.
    pub(crate) allowed: bool,
    /// The devices added from it that go with it unless kept, oldest first.
    pub(crate) added: Vec<SyncAddedFrom>,
    /// The devices it (or a device added from it) had removed: they come
    /// back once it is removed, unless kept removed.
    pub(crate) had_removed: Vec<SyncHadRemoved>,
}

/// What a removal did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncRemoveOutcome {
    /// Removed here; the others learn at their next exchange.
    Done,
    /// Refused: it was in the group before this computer. Nothing changed.
    HereFirst { name: Option<String> },
    /// Nothing by that id is known here any more.
    Unknown,
    /// It could not be read or written here.
    Failed,
}

/// What removing `id` here would do.
pub(crate) fn remove_plan(sidecar: &Sidecar, id: &str) -> SyncRemovePlan {
    household::remove_plan(sidecar, id, &hushall::SystemClock::new()).map_or_else(
        |_| SyncRemovePlan::default(),
        |plan| SyncRemovePlan {
            allowed: plan.allowed,
            added: plan
                .added
                .into_iter()
                .map(|added| SyncAddedFrom {
                    id: added.id,
                    name: added.name,
                    vouched: added.vouched,
                    kind: kind_word(added.kind.as_deref()),
                    by: added.by,
                    by_vouched: added.by_vouched,
                    added_at: added
                        .added_at_ms
                        .and_then(|ms| i64::try_from(ms / 1000).ok()),
                })
                .collect(),
            had_removed: plan
                .had_removed
                .into_iter()
                .map(|gone| SyncHadRemoved {
                    id: gone.id,
                    name: gone.name,
                    vouched: gone.vouched,
                    kind: kind_word(gone.kind.as_deref()),
                    by: gone.by,
                    by_vouched: gone.by_vouched,
                    can_keep_removed: gone.can_keep_removed,
                })
                .collect(),
        },
    )
}

/// Removes a device from the household on this computer: a device linked
/// here, or one the household lists, keeping the devices in `keep` that
/// were added from it and keeping removed those in `keep_removed` it had
/// removed. The others learn at their next exchange.
pub(crate) fn remove(
    sidecar: &Sidecar,
    id: &str,
    keep: &[String],
    keep_removed: &[String],
) -> SyncRemoveOutcome {
    let outcome = match household::remove(
        sidecar,
        &me(sidecar),
        id,
        keep,
        keep_removed,
        &hushall::SystemClock::new(),
    ) {
        Ok(household::RemoveOutcome::Done) => SyncRemoveOutcome::Done,
        Ok(household::RemoveOutcome::HereFirst { name }) => SyncRemoveOutcome::HereFirst { name },
        Ok(household::RemoveOutcome::Unknown) => SyncRemoveOutcome::Unknown,
        Err(_) => SyncRemoveOutcome::Failed,
    };
    nudge();
    outcome
}

/// Lets computer `id` add devices again ([`household::allow`]). True when
/// it was kept.
pub(crate) fn allow(sidecar: &Sidecar, id: &str) -> bool {
    let done =
        household::allow(sidecar, &me(sidecar), id, &hushall::SystemClock::new()).unwrap_or(false);
    nudge();
    done
}

/// Starts over on this computer ([`household::start_over`]): a new group
/// with only this computer in it. Every device linked here must link again.
/// A computer that followed another's rooms keeps what it last read as its
/// own.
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
        Signer::new(
            DeviceId::new(name).unwrap(),
            RecordKey::from_seed(&seed).unwrap(),
        )
    }

    /// An empty household whose first device is Studio.
    fn trusted() -> Household {
        Household::trusting(Trust {
            label: ro_sync::auth::SCHEME.record_label,
            root: Some(Root {
                id: DeviceId::new("studio").unwrap(),
                key: signer("studio").public(),
            }),
            signer: None,
            families: ro_sync::household::key_sets::FAMILIES,
            removal: household::REMOVAL,
            guarded: household::GUARDED,
        })
    }

    fn put(household: &mut Household, hlc: &mut Hlc, by: &str, key: Key, value: serde_json::Value) {
        household.write_as(&signer(by), hlc, 5, key, value).unwrap();
    }

    /// A computer Studio admitted (or Studio itself), that named itself.
    fn named(household: &mut Household, hlc: &mut Hlc, id: &str, name: &str, kind: &str) {
        let device = DeviceId::new(id).unwrap();
        put(
            household,
            hlc,
            "studio",
            Key::Device(device.clone(), DeviceField::Joined),
            json!({"key": signer(id).public(), "kind": kind, "admits": true}),
        );
        put(
            household,
            hlc,
            id,
            Key::Device(device, DeviceField::Name),
            json!(name),
        );
    }

    fn kept(member: Option<&str>, state: &str, last_ok: Option<i64>) -> KeptLink {
        KeptLink {
            member: member.map(str::to_owned),
            link: PairingLink::new(
                "studio_mac".into(),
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

    /// Studio keeps the rooms; Air joined it; Studio linked a phone.
    fn household() -> Household {
        let mut household = trusted();
        let mut hlc = Hlc::default();
        named(&mut household, &mut hlc, "studio", "Studio", "mac");
        named(&mut household, &mut hlc, "air", "Air", "mac");
        let phone = DeviceId::new("phone").unwrap();
        put(
            &mut household,
            &mut hlc,
            "studio",
            Key::Device(phone.clone(), DeviceField::Joined),
            json!({"key": signer("phone").public(), "kind": "iPhone", "admits": false}),
        );
        put(
            &mut household,
            &mut hlc,
            "studio",
            Key::Device(phone, DeviceField::Label),
            json!({"name": "iPhone", "kind": "iPhone"}),
        );
        put(
            &mut household,
            &mut hlc,
            "studio",
            Key::Runner(household::library().unwrap()),
            json!("studio"),
        );
        household
    }

    #[test]
    fn the_computer_that_joined_lists_the_keeper_and_its_devices_in_words() {
        let now = 10_000;
        let cases = [
            ("ok", Some(now - 60), SyncOtherState::Awake),
            ("ok", Some(now - AWAKE_SECS), SyncOtherState::Away),
            ("unreachable", Some(now - 60), SyncOtherState::Away),
            ("refused", None, SyncOtherState::Refused),
            ("sync_off", None, SyncOtherState::SyncOff),
        ];
        for (state, last_ok, expected) in cases {
            let view = view_of(
                &household(),
                "air",
                "Air",
                &HashSet::new(),
                &HashMap::new(),
                &[kept(Some("studio"), state, last_ok)],
                now,
            );
            assert_eq!(view.keeper.as_deref(), Some("Studio"));
            assert!(view.own_rooms, "Air keeps its own rooms");
            assert_eq!(
                view.others,
                [
                    SyncOther {
                        id: "studio".into(),
                        name: Some("Studio".into()),
                        kind: Some("mac".into()),
                        state: expected,
                        last_seen: last_ok,
                        via: None,
                        here_first: true,
                    },
                    SyncOther {
                        id: "phone".into(),
                        name: Some("iPhone".into()),
                        kind: Some("iphone".into()),
                        state: SyncOtherState::Through,
                        last_seen: None,
                        via: Some("Studio".into()),
                        here_first: false,
                    },
                ],
                "{state}"
            );
        }
    }

    #[test]
    fn the_keeper_lists_only_what_is_not_linked_here_and_names_itself() {
        let linked: HashSet<String> = ["air_device".to_owned(), "phone".to_owned()].into();
        // The phone takes part itself, as the member it was linked as.
        let members = HashMap::from([
            ("air_device".to_owned(), "air".to_owned()),
            ("phone".to_owned(), "phone".to_owned()),
        ]);
        let view = view_of(&household(), "studio", "Studio", &linked, &members, &[], 1);
        assert_eq!(view.keeper.as_deref(), Some("Studio"));
        assert_eq!(view.computers.get("phone"), None, "a phone is no computer");
        assert!(!view.own_rooms);
        assert!(view.others.is_empty(), "every device is linked here");
        assert_eq!(
            view.computers.get("air_device"),
            Some(&(Some("Air".to_owned()), Some("mac".to_owned())))
        );
        // A lone computer with phones keeps their rooms; one with none
        // names nobody.
        let lone = Household::new();
        let phones: HashSet<String> = ["phone".to_owned()].into();
        let view = view_of(&lone, "studio", "Studio", &phones, &HashMap::new(), &[], 1);
        assert_eq!(view.keeper.as_deref(), Some("Studio"));
        let view = view_of(
            &lone,
            "studio",
            "Studio",
            &HashSet::new(),
            &HashMap::new(),
            &[],
            1,
        );
        assert_eq!(view, HouseholdView::default());
        // A computer joined but not heard from yet is listed by its link.
        let view = view_of(
            &lone,
            "air",
            "Air",
            &HashSet::new(),
            &HashMap::new(),
            &[kept(None, "unreachable", None)],
            1,
        );
        assert_eq!(view.others[0].id, "studio_mac");
        assert_eq!(view.others[0].name, None);
        assert!(view.own_rooms);
    }

    /// A computer kept with no right to add devices is offered to Allow
    /// again on a computer that may, under the id of its row here.
    #[test]
    fn a_computer_that_can_no_longer_add_devices_is_offered_to_allow_again() {
        let mut household = household();
        // Later than every record of `household()`.
        let mut hlc = Hlc::default();
        let mini = DeviceId::new("mini").unwrap();
        household
            .write_as(
                &signer("studio"),
                &mut hlc,
                1_000,
                Key::Device(mini.clone(), DeviceField::Joined),
                json!({"key": signer("mini").public(), "kind": "mac", "admits": false}),
            )
            .unwrap();
        household
            .write_as(
                &signer("mini"),
                &mut hlc,
                1_000,
                Key::Device(mini, DeviceField::Name),
                json!("my-mini"),
            )
            .unwrap();
        let linked: HashSet<String> = ["mini_device".to_owned()].into();
        let members = HashMap::from([("mini_device".to_owned(), "mini".to_owned())]);
        let view = view_of(&household, "studio", "Studio", &linked, &members, &[], 1);
        assert_eq!(view.allow_again, ["mini_device"]);
        let view = view_of(
            &household,
            "studio",
            "Studio",
            &HashSet::new(),
            &HashMap::new(),
            &[],
            1,
        );
        assert_eq!(view.allow_again, ["mini"]);
        // Air was added after Studio added my-mini: it may not.
        let view = view_of(
            &household,
            "air",
            "Air",
            &HashSet::new(),
            &HashMap::new(),
            &[],
            1,
        );
        assert!(view.allow_again.is_empty());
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

    #[test]
    fn without_sync_state_a_join_is_unavailable_and_unknown_joins_are_gone() {
        // Tests never start sync, so no data folder is set.
        assert_eq!(
            start_join("ro-sync://pair?v=1"),
            SyncJoinStart::Refused {
                reason: SyncJoinRefusal::Unavailable
            }
        );
        assert_eq!(join_state("nobody"), SyncJoinState::Gone);
        assert!(end("nobody").is_none());
    }
}

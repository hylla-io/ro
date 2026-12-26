//! Settings › Your devices: a computer that joined another uses the rooms
//! that computer keeps, by its person's choice. From then on its browser
//! shows the keeper's rooms next to its own, sends what its person changes
//! in them as ordinary edits, and keeps them queued while the keeper sleeps.
//! Its own rooms stay as they are until its person shares one. The rules
//! live in `ro_sync::library::follow`; this is the glue to the shell and to
//! Settings.
//!
//! Every target runs it: it needs no listener, only the link this computer
//! keeps to the computer it joined.

use super::*;
use ro_app::sync_library::{
    SyncLibraryApplied, SyncLibraryDecider, SyncLibraryEdit, SyncLibraryRequest,
    SyncLibrarySnapshot,
};
use ro_sync::client::PairingLink;
use ro_sync::household;
use ro_sync::identity::DeviceKind;
use ro_sync::library::follow::{
    self, FollowHost, Following, Reach, Settle, ShareError, ShareState,
};
use ro_sync::library::{HostError, Library, OpenTab};
use ro_sync::sidecar::Sidecar;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sync_household::ShownName;
use sync_library::shape;

/// The app, for the shell.
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
/// What this computer keeps of the keeper's rooms, read once.
static STATE: OnceLock<Arc<Mutex<Following>>> = OnceLock::new();
/// Wakes the round before its time.
static NUDGE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// How long a call waits on the shell before it gives up for this round.
const SHELL_WAIT: Duration = Duration::from_secs(5);
/// How often what the person changed here is looked for.
const SETTLE_EVERY: Duration = Duration::from_secs(5);
/// How often the keeper is asked when nothing waits for it.
const EXCHANGE_EVERY: Duration = Duration::from_secs(30);
/// How often a keeper that did not answer is asked again.
const RETRY_EVERY: Duration = Duration::from_secs(60);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn state() -> &'static Arc<Mutex<Following>> {
    STATE.get_or_init(|| {
        let saved = sync_settings::sidecar().and_then(|sidecar| sidecar.followed().ok().flatten());
        Arc::new(Mutex::new(Following::from_json(saved.as_deref())))
    })
}

fn save() {
    let Some(sidecar) = sync_settings::sidecar() else {
        return;
    };
    let json = lock(state()).to_json();
    if let Ok(json) = json {
        if sidecar.set_followed(&json).is_err() {
            eprintln!("sync: the rooms of the computer this one follows could not be saved");
        }
    }
}

/// Starts the round that follows the keeper's rooms, when its person chose
/// to. Returns at once; the thread runs until exit.
pub(crate) fn start(app: tauri::AppHandle) {
    let _ = APP.set(app);
    let spawned = std::thread::Builder::new()
        .name("ro-rooms".into())
        .spawn(|| {
            let mut asked: Option<Instant> = None;
            loop {
                tick(&mut asked);
                wait(SETTLE_EVERY);
            }
        });
    if spawned.is_err() {
        eprintln!("sync: the rooms thread could not start");
    }
}

fn nudge() {
    *lock(&NUDGE.0) = true;
    NUDGE.1.notify_all();
}

fn wait(timeout: Duration) {
    let mut woken = lock(&NUDGE.0);
    let deadline = Instant::now() + timeout;
    while !*woken {
        let left = deadline.saturating_duration_since(Instant::now());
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

/// This computer's kind, as it says it to the keeper.
fn own_model() -> &'static str {
    household::model_word(
        DeviceKind::this_computer()
            .unwrap_or(DeviceKind::Mac)
            .as_str(),
    )
}

/// One turn: what the person changed goes in the queue, and the keeper is
/// asked when it is due, or at once when an edit waits.
fn tick(asked: &mut Option<Instant>) {
    let state = state();
    let (on, keeper, pending, reach) = {
        let following = lock(state);
        (
            following.on,
            following.keeper.clone(),
            following.pending(),
            following.reach,
        )
    };
    let Some(sidecar) = sync_settings::sidecar() else {
        return;
    };
    if !on || !sidecar.enabled().unwrap_or(false) {
        return;
    }
    // The rooms of a computer that is out stay here, as this computer's own:
    // taking them out would lose them. Its person may use the new first
    // computer's rooms from Settings.
    let gone = keeper_is_out(&sidecar, &lock(state));
    if gone {
        *lock(state) = Following::default();
        save();
        return;
    }
    let host = ShellRooms;
    let _ = follow::settle(state, &host);
    let since = asked.map(|at| at.elapsed());
    let every = if reach == Reach::Unreachable {
        RETRY_EVERY
    } else {
        EXCHANGE_EVERY
    };
    let edits_wait = lock(state).pending() > 0 || pending > 0;
    let due =
        since.is_none_or(|since| since >= every) || (edits_wait && reach != Reach::Unreachable);
    if due {
        match keeper.and_then(|keeper| link_to(&sidecar, &keeper)) {
            Some(Ok((link, offset_secs))) => {
                *asked = Some(Instant::now());
                let _ = follow::exchange(
                    state,
                    &link,
                    offset_secs,
                    Some(own_model()),
                    ro_sync::auth::now_unix(),
                );
                let _ = follow::settle(state, &host);
            }
            // Nothing goes to it; what its person changed waits.
            Some(Err(reach)) => lock(state).reach = reach,
            None => {}
        }
    }
    save();
}

/// The link this computer keeps to computer `keeper` (its link's id), and
/// the seconds its clock is ahead of this one, as the household learned. A
/// member of a group gets it only for a computer that is still first as far
/// as it knows and whose last household answer was good: otherwise how that
/// one stands, and nothing goes to it.
fn link_to(sidecar: &Sidecar, keeper: &str) -> Option<Result<(PairingLink, i64), Reach>> {
    let kept = sidecar
        .kept_links()
        .ok()?
        .into_iter()
        .find(|kept| kept.link.mac_id == keeper)?;
    if household::may_send_rooms(sidecar, &kept).unwrap_or(false) {
        return Some(Ok((kept.link, kept.offset_secs)));
    }
    Some(Err(match household::Reach::parse(&kept.state) {
        household::Reach::Unreachable => Reach::Unreachable,
        household::Reach::SyncOff => Reach::SyncOff,
        _ => Reach::Refused,
    }))
}

/// The computer that keeps the rooms, when this one joined it: its link and
/// its name. None when this computer keeps them, or joined none.
fn keeper(sidecar: &Sidecar) -> Option<(PairingLink, Option<ShownName>)> {
    let household = household::read(sidecar).ok()?;
    let own = sidecar.member_id().ok()?;
    let runner = household::library()
        .and_then(|library| household.assignment(&library))
        .map(|assignment| assignment.runner.to_string());
    if runner.as_deref() == Some(own.as_str()) {
        return None;
    }
    let mut links = sidecar.kept_links().ok()?;
    let kept = match runner {
        Some(runner) => links
            .into_iter()
            .find(|kept| kept.member.as_deref() == Some(runner.as_str()))?,
        None if links.len() == 1 => links.remove(0),
        None => return None,
    };
    let name = kept
        .member
        .as_deref()
        .and_then(|member| sync_household::shown_name(&household, &own, member));
    Some((kept.link, name))
}

/// The shell, as a computer that follows another's rooms reads and changes
/// it: the profile linked devices share, as the hub's host does.
struct ShellRooms;

impl ShellRooms {
    fn ask<T>(
        request: impl FnOnce(SyncSender<Option<T>>) -> SyncLibraryRequest,
    ) -> Result<T, HostError> {
        let shell = APP
            .get()
            .and_then(|app| app.try_state::<Handle>())
            .ok_or(HostError)?;
        let (reply, answer) = sync_channel(1);
        if !shell.dispatch(Command::SyncLibrary(Box::new(request(reply)))) {
            return Err(HostError);
        }
        // A shell that answers later still settles: settling again changes
        // nothing.
        answer
            .recv_timeout(SHELL_WAIT)
            .ok()
            .flatten()
            .ok_or(HostError)
    }
}

/// The rooms and open tabs the shell shows, as the library holds them.
fn rooms_of(snapshot: &SyncLibrarySnapshot) -> (Library, Vec<OpenTab>) {
    let (spaces, open) = shape::library_of(snapshot);
    (
        Library {
            spaces,
            logins: shape::logins_of(snapshot),
            protection_options: shape::protection_options_of(snapshot),
            ..Library::default()
        },
        open,
    )
}

/// The shell edits that make the snapshot show what `settle` gives for it.
fn edits_for(snapshot: &SyncLibrarySnapshot, settle: &Settle) -> Vec<SyncLibraryEdit> {
    let (rooms, open) = rooms_of(snapshot);
    let (next, next_open) = settle(&rooms, &open);
    // A new set comes before the rooms that use it; one that goes, after.
    let (made, gone) = shape::login_edits(rooms.login_sets(), next.login_sets());
    let mut edits = made;
    edits.extend(shape::edits_between(
        (&rooms.spaces, &open),
        (&next.spaces, &next_open),
    ));
    edits.extend(gone);
    edits
}

impl FollowHost for ShellRooms {
    fn read(&self) -> Result<(Library, Vec<OpenTab>), HostError> {
        let snapshot: SyncLibrarySnapshot = Self::ask(|reply| SyncLibraryRequest::Read { reply })?;
        Ok(rooms_of(&snapshot))
    }

    fn show(&self, settle: Settle) -> Result<bool, HostError> {
        let decide: Arc<SyncLibraryDecider> =
            Arc::new(move |snapshot: &SyncLibrarySnapshot| edits_for(snapshot, &settle));
        let done: SyncLibraryApplied =
            Self::ask(|reply| SyncLibraryRequest::Apply { decide, reply })?;
        Ok(done.failed == 0)
    }
}

/// How the computer that keeps the rooms answered last, in words Settings
/// says.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncRoomsReach {
    /// Not asked yet.
    Unknown,
    Ok,
    /// Asleep, off, or off the tailnet: changes wait.
    Unreachable,
    /// It turned this computer away; no signed word says why.
    Refused,
    /// Sync is off there.
    SyncOff,
    /// It runs an ro from before shared rooms.
    TooOld,
    Failed,
}

impl From<Reach> for SyncRoomsReach {
    fn from(reach: Reach) -> Self {
        match reach {
            Reach::Unknown => Self::Unknown,
            Reach::Ok => Self::Ok,
            Reach::Unreachable => Self::Unreachable,
            Reach::Refused => Self::Refused,
            Reach::SyncOff => Self::SyncOff,
            Reach::TooOld => Self::TooOld,
            Reach::Failed => Self::Failed,
        }
    }
}

/// Where sharing one of this computer's rooms stands.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncShareState {
    /// Sent; the room stays here until the keeper has the copy.
    Waiting,
    /// The keeper has the copy; some pages stayed only here.
    Shared,
    /// The keeper did not take it; the room stays here.
    Declined,
}

/// One room of this computer's own.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncOwnRoom {
    pub(crate) id: String,
    pub(crate) name: String,
    /// Its Essentials and kept tabs.
    pub(crate) pages: u32,
    /// Its last share, when there is one.
    pub(crate) share: Option<SyncShareState>,
    /// The name of the sign-in set it uses, when it uses one. A share
    /// makes a new set of that name, signed out: sign-ins never sync.
    pub(crate) sign_ins: Option<String>,
}

/// What Settings shows of the keeper's rooms on a computer that joined
/// another.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncRooms {
    /// This computer joined a computer that keeps the rooms. False: nothing
    /// shows.
    pub(crate) offered: bool,
    /// That computer's name, when it said.
    pub(crate) keeper: Option<ShownName>,
    /// This computer shows the keeper's rooms.
    pub(crate) on: bool,
    /// Changes made here that wait for the keeper.
    pub(crate) pending: u32,
    pub(crate) reach: Option<SyncRoomsReach>,
    /// When the keeper last answered, in Unix seconds.
    #[specta(type = Option<f64>)]
    pub(crate) last_ok: Option<i64>,
    /// This computer's own rooms: every room it shows while off.
    pub(crate) own: Vec<SyncOwnRoom>,
    /// Another computer now says it keeps the rooms, while this one still
    /// follows `keeper`. This computer never moves to it by itself.
    pub(crate) claimed: bool,
    /// That computer's name, when it gave one.
    pub(crate) claimed_by: Option<ShownName>,
    /// Pages in the keeper's rooms here that its rooms cannot hold, such
    /// as a file: they stay only on this computer.
    pub(crate) pages_only_here: u32,
    /// Phones and tablets linked to this computer: they show the rooms this
    /// computer shows, the keeper's too while it uses them.
    pub(crate) phones: u32,
}

fn pages(space: &ro_sync::library::LibSpace) -> u32 {
    u32::try_from(space.essentials.len() + space.pinned.len()).unwrap_or(u32::MAX)
}

/// The view of `following` over the rooms the browser shows.
fn view_of(following: &Following, keeper: Option<ShownName>, rooms: Option<&Library>) -> SyncRooms {
    let own: Vec<SyncOwnRoom> = rooms
        .map(|rooms| {
            rooms
                .spaces
                .iter()
                .filter(|space| !following.on || following.own_rooms.contains(&space.id))
                .map(|space| SyncOwnRoom {
                    id: space.id.clone(),
                    name: space.name.clone(),
                    pages: pages(space),
                    sign_ins: space.login.as_ref().and_then(|set| {
                        rooms
                            .login_sets()
                            .iter()
                            .find(|held| held.id == *set)
                            .map(|held| held.name.clone())
                    }),
                    share: following
                        .shares
                        .iter()
                        .rev()
                        .find(|share| share.room == space.id)
                        .filter(|_| following.on)
                        .map(|share| match share.state {
                            ShareState::Waiting => SyncShareState::Waiting,
                            ShareState::Shared => SyncShareState::Shared,
                            ShareState::Declined => SyncShareState::Declined,
                        }),
                })
                .collect()
        })
        .unwrap_or_default();
    SyncRooms {
        offered: true,
        keeper,
        on: following.on,
        pending: u32::try_from(following.pending()).unwrap_or(u32::MAX),
        reach: following
            .on
            .then_some(following.reach)
            .map(SyncRoomsReach::from),
        last_ok: following.last_ok,
        own,
        claimed: false,
        claimed_by: None,
        pages_only_here: rooms
            .map(|rooms| following.pages_only_here(rooms))
            .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX)),
        phones: 0,
    }
}

/// How many of the `linked` devices are phones or tablets: every one that
/// is no computer.
fn phones_of(linked: &[String], is_computer: impl Fn(&str) -> bool) -> u32 {
    let phones = linked.iter().filter(|id| !is_computer(id)).count();
    u32::try_from(phones).unwrap_or(u32::MAX)
}

/// The phones and tablets linked to this computer.
fn phones_here(sidecar: &Sidecar) -> u32 {
    let Ok(devices) = sidecar.devices() else {
        return 0;
    };
    let linked: Vec<String> = devices
        .into_iter()
        .filter(|device| device.linked())
        .map(|device| device.id)
        .collect();
    let set: std::collections::HashSet<String> = linked.iter().cloned().collect();
    let computers = sync_household::view(sidecar, &set).computers;
    phones_of(&linked, |id| computers.contains_key(id))
}

fn rooms_now() -> SyncRooms {
    let Some(sidecar) = sync_settings::sidecar() else {
        return SyncRooms::default();
    };
    let rooms = ShellRooms.read().ok().map(|(rooms, _)| rooms);
    let following = lock(state()).clone();
    let Some((link, name)) = keeper(&sidecar) else {
        // The computer that kept the rooms is gone (it removed this one, or
        // the rooms moved): a computer still showing them can stop.
        if following.on {
            return SyncRooms {
                reach: Some(SyncRoomsReach::Refused),
                ..view_of(&following, None, rooms.as_ref())
            };
        }
        // Joined none, or keeps the rooms itself.
        return SyncRooms::default();
    };
    SyncRooms {
        phones: phones_here(&sidecar),
        ..shown(
            &following,
            (&link.mac_id, name),
            |followed| link_name(&sidecar, followed),
            rooms.as_ref(),
        )
    }
}

/// What Settings shows when the household names `claimant` (its link's id
/// and its name) as the keeper. Another computer that says it keeps the
/// rooms now, while this one follows the one its person chose: both are
/// said, and this one keeps following the chosen one. Only its person
/// moves it (turn off, then on).
fn shown(
    following: &Following,
    claimant: (&str, Option<ShownName>),
    name_of: impl FnOnce(&str) -> Option<ShownName>,
    rooms: Option<&Library>,
) -> SyncRooms {
    let (claimant, name) = claimant;
    match following.keeper.as_deref() {
        Some(followed) if following.on && followed != claimant => SyncRooms {
            claimed: true,
            claimed_by: name,
            ..view_of(following, name_of(followed), rooms)
        },
        Some(followed) if followed == claimant => view_of(following, name, rooms),
        _ => view_of(&Following::default(), name, rooms),
    }
}

/// The name of the computer this one keeps link `mac_id` to, as the
/// household lists it.
fn link_name(sidecar: &Sidecar, mac_id: &str) -> Option<ShownName> {
    let household = household::read(sidecar).ok()?;
    let own = sidecar.member_id().ok()?;
    sidecar
        .kept_links()
        .ok()?
        .into_iter()
        .find(|kept| kept.link.mac_id == mac_id)?
        .member
        .and_then(|member| sync_household::shown_name(&household, &own, &member))
}

/// Whether this computer shows another computer's rooms now.
pub(crate) fn follows() -> bool {
    lock(state()).on
}

/// Whether this computer and the one whose rooms it shows are no longer in
/// one group: another computer is first now, and either the link to the
/// followed one is gone, or this computer is out.
fn keeper_is_out(sidecar: &Sidecar, following: &Following) -> bool {
    let moved = sidecar
        .household_root()
        .ok()
        .flatten()
        .is_some_and(|root| root.moved());
    if !following.on || !moved {
        return false;
    }
    let links = sidecar.kept_links().unwrap_or_default();
    let linked = links
        .iter()
        .any(|kept| Some(&kept.link.mac_id) == following.keeper.as_ref());
    sync_first::out(sidecar).is_some() || (!links.is_empty() && !linked)
}

/// Stops following at once, after Start over cut the link: the rooms the
/// browser shows stay as they are, now this computer's own. What waited
/// for the keeper is dropped: it can no longer be sent.
pub(crate) fn stop_following() {
    *lock(state()) = Following::default();
    save();
    nudge();
}

fn set_on(on: bool) -> SyncRooms {
    if let Some(sidecar) = sync_settings::sidecar() {
        let host = ShellRooms;
        if on {
            if let Some((link, _)) = keeper(&sidecar) {
                let _ = follow::start(state(), &host, &link.mac_id);
            }
        } else {
            let _ = follow::stop(state(), &host);
        }
        save();
        nudge();
    }
    rooms_now()
}

/// Why a room was not shared.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncShareRefusal {
    /// This computer does not use the keeper's rooms.
    NotOn,
    /// The room is not one of this computer's own, or is gone.
    NotOwn,
    /// It is already on its way.
    Waiting,
    /// The keeper's rooms cannot take it: too many rooms, or too many
    /// changes wait.
    Full,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncShare {
    /// Sent: the room stays here until the keeper has the copy.
    Sent {
        rooms: SyncRooms,
    },
    Refused {
        reason: SyncShareRefusal,
    },
}

fn share_room(room: &str) -> SyncShare {
    let shared = follow::share(state(), &ShellRooms, room);
    match shared {
        Ok(_) => {
            save();
            nudge();
            SyncShare::Sent { rooms: rooms_now() }
        }
        Err(error) => SyncShare::Refused {
            reason: match error {
                ShareError::NotFollowing => SyncShareRefusal::NotOn,
                ShareError::NotOwn => SyncShareRefusal::NotOwn,
                ShareError::Waiting => SyncShareRefusal::Waiting,
                ShareError::Refused | ShareError::QueueFull => SyncShareRefusal::Full,
                ShareError::Unavailable => SyncShareRefusal::Failed,
            },
        },
    }
}

/// The keeper's rooms on this computer, and this computer's own.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_rooms(caller: WebviewWindow) -> SyncRooms {
    if !authorize(&caller, CallerPolicy::Main, "sync_rooms") {
        return SyncRooms::default();
    }
    tauri::async_runtime::spawn_blocking(rooms_now)
        .await
        .unwrap_or_default()
}

/// Shows the rooms the computer this one joined keeps, or stops showing
/// them; this computer's own rooms stay either way.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_rooms_use(caller: WebviewWindow, on: bool) -> SyncRooms {
    if !authorize(&caller, CallerPolicy::Main, "sync_rooms_use") {
        return SyncRooms::default();
    }
    tauri::async_runtime::spawn_blocking(move || set_on(on))
        .await
        .unwrap_or_default()
}

/// Shares room `room` of this computer into the keeper's rooms.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_rooms_share(caller: WebviewWindow, room: String) -> SyncShare {
    if !authorize(&caller, CallerPolicy::Main, "sync_rooms_share") || room.len() > 64 {
        return SyncShare::Refused {
            reason: SyncShareRefusal::Failed,
        };
    }
    tauri::async_runtime::spawn_blocking(move || share_room(&room))
        .await
        .unwrap_or(SyncShare::Refused {
            reason: SyncShareRefusal::Failed,
        })
}

#[cfg(test)]
mod tests;

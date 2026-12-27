//! Settings › Your devices: the recovery code, and making this computer the
//! first one of its group. The rules live in `ro_sync::household::first`;
//! this is the glue to the system's secret store and to Settings.
//!
//! Only a Mac listens for devices, so only a Mac can be the first computer;
//! elsewhere there is no code to keep and every command here says so.
//!
//! The code goes to the dialog that shows it and nowhere else. A code its
//! person types is used in memory and kept nowhere. So is a code to come: its
//! person sees it before anything is signed ([`Upcoming`]). Nothing here logs
//! one.

use super::*;
use ro_sync::household::branch::{self, Chosen};
use ro_sync::household::first::{
    self, CodeKeeper, CodeRefusal, MayMove, MovePlan, Moved, NextCode, Standing,
};
use ro_sync::household::hushall::{CodeError, SystemClock};
use ro_sync::household::relink;
use ro_sync::sidecar::Sidecar;
use sync_household::ShownName;

/// The login Keychain, for the seed of a code its person has not saved.
#[cfg(target_os = "macos")]
struct Keychain;

#[cfg(target_os = "macos")]
impl Keychain {
    fn service(owner: &str) -> String {
        format!("io.hylla.ro.recovery-code.{owner}")
    }
}

#[cfg(target_os = "macos")]
impl CodeKeeper for Keychain {
    fn keep(&self, owner: &str, seed: &str) -> Result<(), first::NotKept> {
        let _turn = ro_credentials::turn().map_err(|_| first::NotKept)?;
        ro_credentials::write(&Self::service(owner), seed.as_bytes()).map_err(|_| first::NotKept)
    }

    fn read(&self, owner: &str) -> Result<Option<ro_sync::Zeroizing<String>>, first::NotKept> {
        let _turn = ro_credentials::turn().map_err(|_| first::NotKept)?;
        match ro_credentials::read(&Self::service(owner)) {
            Ok(bytes) => std::str::from_utf8(&bytes)
                .map(|text| Some(ro_sync::Zeroizing::new(text.to_owned())))
                .map_err(|_| first::NotKept),
            Err(ro_credentials::VaultError::Missing) => Ok(None),
            Err(_) => Err(first::NotKept),
        }
    }

    fn forget(&self, owner: &str) -> Result<(), first::NotKept> {
        let _turn = ro_credentials::turn().map_err(|_| first::NotKept)?;
        ro_credentials::delete(&Self::service(owner)).map_err(|_| first::NotKept)
    }
}

/// Where this computer keeps a code until it is saved; None on a computer
/// that adds no devices.
pub(crate) fn keeper() -> Option<&'static dyn CodeKeeper> {
    #[cfg(target_os = "macos")]
    return Some(&Keychain);
    #[cfg(not(target_os = "macos"))]
    None
}

/// Founds this computer's group before it makes a link for a device; false
/// when the secret store refused.
pub(crate) fn found(sidecar: &Sidecar) -> bool {
    keeper().is_none_or(|keeper| first::found(sidecar, keeper).is_ok())
}

/// One round's part: see [`first::keep_up`].
pub(crate) fn keep_up(sidecar: &Sidecar) {
    if let Some(keeper) = keeper() {
        let _ = first::keep_up(sidecar, keeper);
    }
}

/// Another computer is first now, and did not keep this one.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncOut {
    /// The name the first computer shows, when this one knows it.
    pub(crate) first_name: Option<ShownName>,
}

/// Whether this computer is out of its group ([`first::out`]).
pub(crate) fn out(sidecar: &Sidecar) -> Option<SyncOut> {
    first::out(sidecar).ok().flatten().map(|name| SyncOut {
        first_name: name.map(ShownName::claimed),
    })
}

/// The recovery code, for the dialog that shows it.
#[derive(Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncCode {
    /// The code, in the groups a person reads.
    Code { groups: Vec<String> },
    /// This computer holds no code: its person said they saved it, or it is
    /// not the first computer.
    None,
    /// The Keychain did not give it.
    Failed,
}

fn show_code(sidecar: &Sidecar, keeper: Option<&dyn CodeKeeper>) -> SyncCode {
    let Some(keeper) = keeper else {
        return SyncCode::None;
    };
    match first::code(sidecar, keeper) {
        Ok(Some(code)) => SyncCode::Code {
            groups: groups_of(&code),
        },
        Ok(None) if first::unsaved(sidecar).unwrap_or(false) => SyncCode::Failed,
        Ok(None) => SyncCode::None,
        Err(_) => SyncCode::Failed,
    }
}

fn groups_of(code: &str) -> Vec<String> {
    code.split(' ').map(str::to_owned).collect()
}

/// The code to come of a move or of a new code, while its person looks at it:
/// in this process's memory alone. Nothing is signed with it before they say
/// they saved it, and it is let go of then, or when they close the dialog.
#[derive(Default)]
struct Upcoming(std::sync::Mutex<Option<(String, NextCode)>>);

static UPCOMING: Upcoming = Upcoming(std::sync::Mutex::new(None));

impl Upcoming {
    fn held(&self) -> std::sync::MutexGuard<'_, Option<(String, NextCode)>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The code to come, its id and its groups: the one its person saw
    /// already, else a new one. None when there is no randomness.
    fn show(&self) -> Option<(String, Vec<String>)> {
        let mut held = self.held();
        if held.is_none() {
            *held = Some((ro_sync::auth::new_id().ok()?, NextCode::new().ok()?));
        }
        let (id, next) = held.as_ref()?;
        Some((id.clone(), groups_of(&next.code())))
    }

    /// Uses the code shown as `id`; None when that one is gone.
    fn with<T>(&self, id: &str, work: impl FnOnce(&NextCode) -> T) -> Option<T> {
        let held = self.held();
        let (_, next) = held.as_ref().filter(|(shown, _)| shown == id)?;
        Some(work(next))
    }

    fn forget(&self) {
        *self.held() = None;
    }
}

/// Why a typed code does nothing here.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyncCodeRefusal {
    /// It has a letter or sign no code has.
    Character,
    /// It is too short or too long.
    Length,
    /// It has a slip: one letter or more is not right.
    Slip,
    /// It is not this group's code, as far as this computer knows.
    Wrong,
    /// A newer code was made since.
    Replaced,
    /// This computer is the first one already.
    AlreadyFirst,
    /// Only the first computer makes a new code.
    NotFirst,
    /// The group changed its first computer or its code 64 times, the most
    /// it may: only Start over is left.
    Full,
    /// This computer is in no group.
    NoGroup,
    /// Sync is off here.
    SyncOff,
    /// Devices cannot reach this computer: only a Mac can be first.
    NotHere,
}

impl From<CodeRefusal> for SyncCodeRefusal {
    fn from(refusal: CodeRefusal) -> Self {
        match refusal {
            CodeRefusal::Typed(CodeError::Character) => Self::Character,
            CodeRefusal::Typed(CodeError::Length) => Self::Length,
            CodeRefusal::Typed(CodeError::Check) => Self::Slip,
            CodeRefusal::Wrong => Self::Wrong,
            CodeRefusal::Replaced => Self::Replaced,
            CodeRefusal::AlreadyFirst => Self::AlreadyFirst,
            CodeRefusal::NotFirst => Self::NotFirst,
            CodeRefusal::Full => Self::Full,
            CodeRefusal::NoGroup => Self::NoGroup,
        }
    }
}

/// The code to come, before it is made the group's.
#[derive(Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncCodeNext {
    /// Its person saves it, then says so ([`sync_code_new`]). Nothing is
    /// signed yet, and the code of now still counts.
    Code {
        /// Names it when it is saved or copied.
        id: String,
        groups: Vec<String>,
    },
    Refused {
        reason: SyncCodeRefusal,
    },
    Failed,
}

fn next_code(
    sidecar: &Sidecar,
    keeper: Option<&dyn CodeKeeper>,
    typed: Option<&str>,
    upcoming: &Upcoming,
) -> SyncCodeNext {
    let Some(keeper) = keeper else {
        return SyncCodeNext::Refused {
            reason: SyncCodeRefusal::NotHere,
        };
    };
    match first::may_renew(sidecar, keeper, typed) {
        Ok(Ok(())) => upcoming
            .show()
            .map_or(SyncCodeNext::Failed, |(id, groups)| SyncCodeNext::Code {
                id,
                groups,
            }),
        Ok(Err(refusal)) => SyncCodeNext::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncCodeNext::Failed,
    }
}

/// What making a new code did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncCodeNew {
    /// The code its person saved is the group's now.
    Done,
    Refused {
        reason: SyncCodeRefusal,
    },
    /// The Keychain or this computer's state refused; the code of before
    /// still counts.
    Failed,
}

fn new_code(
    sidecar: &Sidecar,
    keeper: Option<&dyn CodeKeeper>,
    typed: Option<&str>,
    next: &NextCode,
) -> SyncCodeNew {
    let Some(keeper) = keeper else {
        return SyncCodeNew::Refused {
            reason: SyncCodeRefusal::NotHere,
        };
    };
    match first::new_code(sidecar, keeper, typed, next) {
        Ok(Ok(())) => SyncCodeNew::Done,
        Ok(Err(refusal)) => SyncCodeNew::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncCodeNew::Failed,
    }
}

/// One device as the person says whether it stays.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncStanding {
    /// Its id, which the person's yes names.
    pub(crate) id: String,
    pub(crate) name: Option<ShownName>,
    /// What it is ("mac", "iphone"), when it is a kind this build knows.
    pub(crate) kind: Option<String>,
    /// When this computer itself last synced with it, in Unix seconds; None
    /// when it knows it only from the group's list.
    #[specta(type = Option<f64>)]
    pub(crate) last_synced: Option<i64>,
    /// When this computer first heard of it, by its own clock, in Unix
    /// seconds; None when it kept no time.
    #[specta(type = Option<f64>)]
    pub(crate) known_since: Option<i64>,
    /// This computer first heard of it less than a week ago, or cannot say
    /// when: a stolen first computer could have added it.
    pub(crate) new: bool,
    /// Another device here has the same name.
    pub(crate) same_name: bool,
    /// It is linked to this computer only, and is no member of the group.
    pub(crate) local_only: bool,
}

impl From<Standing> for SyncStanding {
    fn from(standing: Standing) -> Self {
        Self {
            id: standing.id,
            name: standing
                .name
                .map(|name| ShownName::new(name, standing.vouched)),
            kind: standing
                .kind
                .and_then(|kind| ro_sync::identity::DeviceKind::parse(&kind))
                .map(|kind| kind.as_str().to_owned()),
            last_synced: standing.last_synced,
            known_since: standing.known_since,
            new: standing.new,
            same_name: standing.same_name,
            local_only: standing.local_only,
        }
    }
}

/// What a person decides before this computer becomes the first one.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncMovePlan {
    /// Each stays only if its person says so.
    pub(crate) devices: Vec<SyncStanding>,
    /// The first computer of now: it is out.
    pub(crate) old_first: SyncStanding,
    /// This computer shows the old first computer's rooms: they stay here as
    /// its own. False: only this computer's rooms go on, and phones show
    /// those.
    pub(crate) has_its_rooms: bool,
}

fn plan_of(plan: MovePlan, has_its_rooms: bool) -> SyncMovePlan {
    SyncMovePlan {
        devices: plan.devices.into_iter().map(SyncStanding::from).collect(),
        old_first: plan.old_first.into(),
        has_its_rooms,
    }
}

/// What a typed code says on a computer that is not first.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncFirstCheck {
    /// It is the group's code: the person decides who stays. Nothing is
    /// signed yet.
    Ready {
        plan: SyncMovePlan,
    },
    Refused {
        reason: SyncCodeRefusal,
    },
    Failed,
}

/// The code to come of a move, before anything is signed.
#[derive(Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncFirstNext {
    /// Its person saves it, then says so ([`sync_first_confirm`]).
    Code {
        /// Names it when it is saved or copied.
        id: String,
        groups: Vec<String>,
    },
    /// The devices changed since they were shown: the person decides again.
    Changed {
        plan: SyncMovePlan,
    },
    Refused {
        reason: SyncCodeRefusal,
    },
    Failed,
}

/// Shows the code to come once its person said which devices stay.
fn first_next(
    sidecar: &Sidecar,
    hosts: bool,
    typed: &str,
    (keep, shown): (&[String], &[String]),
    has_its_rooms: bool,
    upcoming: &Upcoming,
) -> SyncFirstNext {
    if let Some(reason) = not_here(sidecar, hosts) {
        return SyncFirstNext::Refused { reason };
    }
    match first::may_move(sidecar, typed, (keep, shown), ro_sync::auth::now_unix()) {
        Ok(MayMove::Yes) => upcoming
            .show()
            .map_or(SyncFirstNext::Failed, |(id, groups)| SyncFirstNext::Code {
                id,
                groups,
            }),
        Ok(MayMove::Changed(plan)) => SyncFirstNext::Changed {
            plan: plan_of(plan, has_its_rooms),
        },
        Ok(MayMove::Refused(refusal)) => SyncFirstNext::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncFirstNext::Failed,
    }
}

/// What confirming did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncFirstDone {
    /// This computer is the first one, and the code its person saved is the
    /// group's: the one typed is used up.
    Done,
    /// The devices changed since they were shown: the person decides again.
    /// Nothing was signed.
    Changed {
        plan: SyncMovePlan,
    },
    Refused {
        reason: SyncCodeRefusal,
    },
    Failed,
}

/// Why this computer cannot become first, whatever the code. `hosts`: it
/// listens for devices.
fn not_here(sidecar: &Sidecar, hosts: bool) -> Option<SyncCodeRefusal> {
    if !hosts {
        return Some(SyncCodeRefusal::NotHere);
    }
    (!sidecar.enabled().unwrap_or(false)).then_some(SyncCodeRefusal::SyncOff)
}

fn check(sidecar: &Sidecar, hosts: bool, typed: &str, has_its_rooms: bool) -> SyncFirstCheck {
    if let Some(reason) = not_here(sidecar, hosts) {
        return SyncFirstCheck::Refused { reason };
    }
    match first::check_code(sidecar, typed, ro_sync::auth::now_unix()) {
        Ok(Ok(plan)) => SyncFirstCheck::Ready {
            plan: plan_of(plan, has_its_rooms),
        },
        Ok(Err(refusal)) => SyncFirstCheck::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncFirstCheck::Failed,
    }
}

/// Makes this computer first, with `next` as the code from then on; `tell`
/// tells the computer that was, once, over the link this one had to it.
fn confirm(
    sidecar: &Sidecar,
    hosts: bool,
    typed: &str,
    next: &NextCode,
    (keep, shown): (&[String], &[String]),
    has_its_rooms: bool,
    tell: &mut dyn FnMut(&ro_sync::sidecar::KeptLink),
) -> SyncFirstDone {
    if let Some(reason) = not_here(sidecar, hosts) {
        return SyncFirstDone::Refused { reason };
    }
    let me = sync_household::me(sidecar);
    match first::become_first(
        sidecar,
        &me,
        typed,
        next,
        (keep, shown),
        &SystemClock::new(),
    ) {
        Ok(Moved::Done { old_first }) => {
            if let Some(old_first) = old_first {
                tell(&old_first);
            }
            SyncFirstDone::Done
        }
        Ok(Moved::Changed(plan)) => SyncFirstDone::Changed {
            plan: plan_of(plan, has_its_rooms),
        },
        Ok(Moved::Refused(refusal)) => SyncFirstDone::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncFirstDone::Failed,
    }
}

/// Codes are 56 characters in 14 groups; a longer text is not read.
const MAX_TYPED_CHARS: usize = 512;

/// Runs `work` on the sync state, off the main thread; `otherwise` where
/// this build keeps none, or the caller may not ask.
async fn with_state<T: Send + 'static>(
    caller: &WebviewWindow,
    command: &'static str,
    otherwise: impl Fn() -> T + Send + 'static,
    work: impl FnOnce(&Sidecar) -> T + Send + 'static,
) -> T {
    if !authorize(caller, CallerPolicy::Main, command) {
        return otherwise();
    }
    let done =
        tauri::async_runtime::spawn_blocking(move || sync_settings::sidecar().map(|s| work(&s)))
            .await;
    done.ok().flatten().unwrap_or_else(otherwise)
}

/// The recovery code, while this computer still holds it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_show(caller: WebviewWindow) -> SyncCode {
    with_state(
        &caller,
        "sync_code_show",
        || SyncCode::Failed,
        |sidecar| show_code(sidecar, keeper()),
    )
    .await
}

/// The person saved the code: this computer's copy goes. False when the
/// Keychain refused: the copy is still there.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_saved(caller: WebviewWindow) -> bool {
    with_state(
        &caller,
        "sync_code_saved",
        || false,
        |sidecar| keeper().is_some_and(|keeper| first::saved(sidecar, keeper).is_ok()),
    )
    .await
}

/// Shows the code to come on the first computer, before it is made: with the
/// code of now as `typed`, or with the one this computer still holds when none
/// is given. Signs and keeps nothing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_next(caller: WebviewWindow, typed: Option<String>) -> SyncCodeNext {
    let typed = typed.map(ro_sync::Zeroizing::new);
    with_state(
        &caller,
        "sync_code_next",
        || SyncCodeNext::Failed,
        move |sidecar| {
            if typed.as_ref().is_some_and(|t| t.len() > MAX_TYPED_CHARS) {
                return SyncCodeNext::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            // One its person saw before and put away is not shown again.
            UPCOMING.forget();
            let typed = typed.as_ref().map(|typed| typed.as_str());
            next_code(sidecar, keeper(), typed, &UPCOMING)
        },
    )
    .await
}

/// The person put the code to come away without saving it: this computer
/// forgets it, and nothing was signed.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_next_forget(caller: WebviewWindow) {
    if authorize(&caller, CallerPolicy::Main, "sync_next_forget") {
        UPCOMING.forget();
    }
}

/// Makes the code to come, which its person says they saved, the group's on
/// the first computer. `next`: the id it was shown under; `typed` as for
/// [`sync_code_next`].
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_new(
    caller: WebviewWindow,
    typed: Option<String>,
    next: String,
) -> SyncCodeNew {
    let typed = typed.map(ro_sync::Zeroizing::new);
    with_state(
        &caller,
        "sync_code_new",
        || SyncCodeNew::Failed,
        move |sidecar| {
            if typed.as_ref().is_some_and(|t| t.len() > MAX_TYPED_CHARS) {
                return SyncCodeNew::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            let typed = typed.as_ref().map(|typed| typed.as_str());
            let made = UPCOMING
                .with(&next, |next| new_code(sidecar, keeper(), typed, next))
                .unwrap_or(SyncCodeNew::Failed);
            if made == SyncCodeNew::Done {
                UPCOMING.forget();
            }
            sync_household::nudge();
            made
        },
    )
    .await
}

/// Checks the code a person typed to make this computer the first one, and
/// gives the devices they decide on. Nothing is signed or kept.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_first_check(caller: WebviewWindow, typed: String) -> SyncFirstCheck {
    let typed = ro_sync::Zeroizing::new(typed);
    with_state(
        &caller,
        "sync_first_check",
        || SyncFirstCheck::Failed,
        move |sidecar| {
            if typed.len() > MAX_TYPED_CHARS {
                return SyncFirstCheck::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            UPCOMING.forget();
            check(sidecar, HOSTS, &typed, sync_rooms::follows())
        },
    )
    .await
}

/// Shows the code to come of a move, once its person said that `keep` stay of
/// the devices `shown`. Signs and keeps nothing: the code typed still counts.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_first_next(
    caller: WebviewWindow,
    typed: String,
    keep: Vec<String>,
    shown: Vec<String>,
) -> SyncFirstNext {
    let typed = ro_sync::Zeroizing::new(typed);
    with_state(
        &caller,
        "sync_first_next",
        || SyncFirstNext::Failed,
        move |sidecar| {
            if typed.len() > MAX_TYPED_CHARS {
                return SyncFirstNext::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            let follows = sync_rooms::follows();
            first_next(sidecar, HOSTS, &typed, (&keep, &shown), follows, &UPCOMING)
        },
    )
    .await
}

/// Devices can link to this computer: it is a Mac.
const HOSTS: bool = cfg!(target_os = "macos");

/// Makes this computer the first one: `keep` are the devices that stay, of
/// `shown`, the ones the person was shown, by id. `next`: the id of the code
/// to come, which they say they saved.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_first_confirm(
    caller: WebviewWindow,
    typed: String,
    keep: Vec<String>,
    shown: Vec<String>,
    next: String,
) -> SyncFirstDone {
    let typed = ro_sync::Zeroizing::new(typed);
    with_state(
        &caller,
        "sync_first_confirm",
        || SyncFirstDone::Failed,
        move |sidecar| {
            if typed.len() > MAX_TYPED_CHARS {
                return SyncFirstDone::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            let has_its_rooms = sync_rooms::follows();
            let mut told = None;
            let done = UPCOMING
                .with(&next, |next| {
                    confirm(
                        sidecar,
                        HOSTS,
                        &typed,
                        next,
                        (&keep, &shown),
                        has_its_rooms,
                        &mut |old_first| told = Some(old_first.clone()),
                    )
                })
                .unwrap_or(SyncFirstDone::Failed);
            if done == SyncFirstDone::Done {
                UPCOMING.forget();
                // The rooms the browser shows are this computer's own now.
                if has_its_rooms {
                    sync_rooms::stop_following();
                }
                sync_settings::rescan();
                sync_household::nudge();
                // Best effort, and it may take seconds: not waited for.
                if let Some(old_first) = told {
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Some(sidecar) = sync_settings::sidecar() {
                            let _ = relink::tell_over_the_net(&sidecar, &old_first);
                        }
                    });
                }
            }
            done
        },
    )
    .await
}

/// Two computers say that they are the group's first one.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub(crate) struct SyncSplit {
    /// The name of the one this computer goes by now, when it knows it.
    pub(crate) followed: Option<ShownName>,
    /// The name of the other.
    pub(crate) other: Option<ShownName>,
}

/// Whether this computer heard of two first computers ([`branch::split`]).
pub(crate) fn split(sidecar: &Sidecar) -> Option<SyncSplit> {
    branch::split(sidecar)
        .ok()
        .flatten()
        .map(|split| SyncSplit {
            followed: split
                .followed
                .map(|name| ShownName::new(name, split.followed_vouched)),
            other: split
                .other
                .map(|name| ShownName::new(name, split.other_vouched)),
        })
}

/// What typing a code to choose between two first computers did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncSplitDone {
    /// This computer goes by the other one now, and links to it by itself.
    Switched,
    /// The code is of the one it goes by already.
    Kept,
    /// The same, and it has no link to that one yet: it looks again now.
    Looking,
    Refused {
        reason: SyncCodeRefusal,
    },
    Failed,
}

fn choose(sidecar: &Sidecar, typed: &str, send: &mut relink::AskSender<'_>) -> SyncSplitDone {
    if !sidecar.enabled().unwrap_or(false) {
        return SyncSplitDone::Refused {
            reason: SyncCodeRefusal::SyncOff,
        };
    }
    let mut turns = relink::Turns::of(sidecar, &sync_household::RINGS);
    match branch::choose(sidecar, typed, &mut turns, &SystemClock::new(), send) {
        Ok(Chosen::Switched) => SyncSplitDone::Switched,
        Ok(Chosen::Kept) => SyncSplitDone::Kept,
        Ok(Chosen::Looking) => SyncSplitDone::Looking,
        Ok(Chosen::Refused(refusal)) => SyncSplitDone::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncSplitDone::Failed,
    }
}

/// The person typed the code of now to say which of two first computers is
/// theirs. It signs nothing, and is kept nowhere.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_split_choose(caller: WebviewWindow, typed: String) -> SyncSplitDone {
    let typed = ro_sync::Zeroizing::new(typed);
    with_state(
        &caller,
        "sync_split_choose",
        || SyncSplitDone::Failed,
        move |sidecar| {
            if typed.len() > MAX_TYPED_CHARS {
                return SyncSplitDone::Refused {
                    reason: SyncCodeRefusal::Length,
                };
            }
            let done = choose(sidecar, &typed, &mut relink::send);
            // Looks for that computer now.
            sync_household::nudge();
            done
        },
    )
    .await
}

/// What copying the code did.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncCodeCopy {
    /// It is on this computer's clipboard alone, marked as a secret, and goes
    /// from there after `clears_in_secs` unless something else was copied.
    Copied {
        clears_in_secs: u32,
    },
    Failed,
}

/// Copies the code this computer still holds, or the code to come shown as
/// `next`, without giving it to the page.
fn copy_code(
    sidecar: &Sidecar,
    keeper: Option<&dyn CodeKeeper>,
    (upcoming, next): (&Upcoming, Option<&str>),
    put: impl FnOnce(&str) -> bool,
) -> SyncCodeCopy {
    let code = match next {
        Some(next) => upcoming.with(next, NextCode::code),
        None => keeper.and_then(|keeper| first::code(sidecar, keeper).ok().flatten()),
    };
    if code.is_some_and(|code| put(&code)) {
        SyncCodeCopy::Copied {
            clears_in_secs: CLEARS_IN_SECS,
        }
    } else {
        SyncCodeCopy::Failed
    }
}

/// How long a copied code stays on the clipboard: enough to open another app
/// and paste it.
const CLEARS_IN_SECS: u32 = 120;

#[cfg(target_os = "macos")]
fn put_secret(code: &str) -> bool {
    crate::secret_clipboard::put(
        code,
        std::time::Duration::from_secs(u64::from(CLEARS_IN_SECS)),
    )
}

/// No computer but a Mac holds a code.
#[cfg(not(target_os = "macos"))]
fn put_secret(_: &str) -> bool {
    false
}

/// Copies the recovery code, while this computer still holds it, or the code
/// to come shown as `next`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_copy(caller: WebviewWindow, next: Option<String>) -> SyncCodeCopy {
    with_state(
        &caller,
        "sync_code_copy",
        || SyncCodeCopy::Failed,
        move |sidecar| {
            let from = (&UPCOMING, next.as_deref());
            copy_code(sidecar, keeper(), from, put_secret)
        },
    )
    .await
}

#[cfg(test)]
pub(crate) mod tests;

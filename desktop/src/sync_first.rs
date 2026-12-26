//! Settings › Your devices: the recovery code, and making this computer the
//! first one of its group. The rules live in `ro_sync::household::first`;
//! this is the glue to the system's secret store and to Settings.
//!
//! Only a Mac listens for devices, so only a Mac can be the first computer;
//! elsewhere there is no code to keep and every command here says so.
//!
//! The code goes to the dialog that shows it and nowhere else. A code its
//! person types is used in memory and kept nowhere. Nothing here logs one.

use super::*;
use ro_sync::household::first::{self, CodeKeeper, CodeRefusal, MovePlan, Moved, Standing};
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
            groups: code.split(' ').map(str::to_owned).collect(),
        },
        Ok(None) if first::unsaved(sidecar).unwrap_or(false) => SyncCode::Failed,
        Ok(None) => SyncCode::None,
        Err(_) => SyncCode::Failed,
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
    /// The group cannot change its first computer or its code any more.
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

/// What making a new code did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncCodeNew {
    /// Made: it waits to be saved ([`sync_code_show`]).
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
) -> SyncCodeNew {
    let Some(keeper) = keeper else {
        return SyncCodeNew::Refused {
            reason: SyncCodeRefusal::NotHere,
        };
    };
    match first::new_code(sidecar, keeper, typed) {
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

/// What confirming did.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyncFirstDone {
    /// This computer is the first one.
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

/// Why this computer cannot become first, whatever the code.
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
    match first::check_code(sidecar, typed) {
        Ok(Ok(plan)) => SyncFirstCheck::Ready {
            plan: plan_of(plan, has_its_rooms),
        },
        Ok(Err(refusal)) => SyncFirstCheck::Refused {
            reason: refusal.into(),
        },
        Err(_) => SyncFirstCheck::Failed,
    }
}

/// Makes this computer first; `tell` tells the computer that was, once,
/// over the link this one had to it.
fn confirm(
    sidecar: &Sidecar,
    hosts: bool,
    typed: &str,
    (keep, shown): (&[String], &[String]),
    has_its_rooms: bool,
    tell: &mut dyn FnMut(&ro_sync::sidecar::KeptLink),
) -> SyncFirstDone {
    if let Some(reason) = not_here(sidecar, hosts) {
        return SyncFirstDone::Refused { reason };
    }
    let me = sync_household::me(sidecar);
    match first::become_first(sidecar, &me, typed, keep, shown, &SystemClock::new()) {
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

/// Makes a new code on the first computer: with the code of now as `typed`,
/// or with the one this computer still holds when none is given.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_code_new(caller: WebviewWindow, typed: Option<String>) -> SyncCodeNew {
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
            let made = new_code(
                sidecar,
                keeper(),
                typed.as_ref().map(|typed| typed.as_str()),
            );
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
            check(sidecar, HOSTS, &typed, sync_rooms::follows())
        },
    )
    .await
}

/// Devices can link to this computer: it is a Mac.
const HOSTS: bool = cfg!(target_os = "macos");

/// Makes this computer the first one: `keep` are the devices that stay, of
/// `shown`, the ones the person was shown, by id.
#[tauri::command]
#[specta::specta]
pub(crate) async fn sync_first_confirm(
    caller: WebviewWindow,
    typed: String,
    keep: Vec<String>,
    shown: Vec<String>,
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
            let done = confirm(
                sidecar,
                HOSTS,
                &typed,
                (&keep, &shown),
                has_its_rooms,
                &mut |old_first| told = Some(old_first.clone()),
            );
            if done == SyncFirstDone::Done {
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

#[cfg(test)]
pub(crate) mod tests;

//! Values for the library (spaces, Essentials, kept tabs, other devices'
//! open tabs) that cross the chrome IPC boundary. Every field is camelCase
//! on the wire. Kept apart from [`crate::contract`] so the tab chrome and the
//! library can change on their own.
//!
//! The chrome sends one [`LibraryCommand`] through the `library` command
//! and reads a [`LibraryReply`]; it renders the whole [`LibraryState`] that
//! [`LIBRARY_EVENT`] carries after every change.

use std::collections::BTreeMap;

use ro_core::protection::{Choice, EffectiveProtection, ProtectionOption, RoomProtection};
use ro_core::spaces::SpaceLook;
use ro_sync::library::Section;
use ro_sync::wire::RoomRunsOn;
use serde::{Deserialize, Serialize};

/// Event that carries the whole [`LibraryState`] after every change.
pub const LIBRARY_EVENT: &str = "mobile://library";

/// The one command the chrome calls with a [`LibraryCommand`].
pub const LIBRARY_COMMAND: &str = "library";

/// Days a synced delete stays restorable, as the Mac keeps its record.
pub const RESTORE_DAYS: u32 = 30;

/// Where an Essential or kept tab sits, as the chrome names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shelf {
    Essentials,
    Pinned,
}

impl Shelf {
    pub fn section(self) -> Section {
        match self {
            Self::Essentials => Section::Essentials,
            Self::Pinned => Section::Pinned,
        }
    }

    pub fn of(section: Section) -> Option<Self> {
        match section {
            Section::Essentials => Some(Self::Essentials),
            Section::Pinned => Some(Self::Pinned),
            Section::Open => None,
        }
    }
}

/// Everything the chrome draws for spaces and devices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryState {
    /// The shared spaces in order, with this device's edits not yet
    /// confirmed by the Mac already applied.
    pub spaces: Vec<SpaceView>,
    /// The space this device shows; None while there is no space at all
    /// (before the first exchange with a Mac).
    pub current_space_id: Option<String>,
    /// This device's tabs by id, each with the space it shows in. A tab
    /// missing here shows in the current space.
    pub tab_spaces: BTreeMap<String, String>,
    /// Tabs opened from an Essential or kept tab: tab id to item id. The
    /// chrome draws such a tab as its item, not in the open-tab list.
    pub tab_items: BTreeMap<String, String>,
    /// Every other linked device, the Mac first, with its open tabs.
    pub devices: Vec<DeviceTabs>,
    /// The careful mode, a setting every device shares.
    pub careful_deletes: bool,
    /// What synced deletes removed, newest first; restorable for
    /// [`RESTORE_DAYS`].
    pub trash: Vec<TrashView>,
    pub sync: LibrarySyncView,
    /// The Mac takes edits of sign-in sets: only then does the chrome offer
    /// the Sign-ins picker and list. False before linking and with an older
    /// Mac, whose spaces all use Main.
    pub takes_logins: bool,
    /// The sign-in sets, in order.
    pub logins: Vec<LoginSetView>,
    /// Tabs whose space's sign-ins are not available here: the Mac stopped
    /// sending sign-ins. Each shows a plain message, never its page with
    /// other sign-ins, until the Mac sends them again.
    pub waiting_tabs: Vec<String>,
    /// Some space here waits for sign-ins this device lacks; unpairing
    /// removes those sign-ins, so its confirm says so.
    #[serde(default)]
    pub holds_sign_ins: bool,
    /// The protection options the Mac takes edits of, in its order: only
    /// these rows show in a room. Empty before linking, and with a Mac that
    /// does not offer privacy per room; the app settings then apply.
    #[serde(default)]
    pub protection_options: Vec<ProtectionOption>,
}

/// One named set of sign-ins: a cookie store of its own on each device.
/// Sign-ins themselves never sync; each device signs in once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginSetView {
    pub id: String,
    pub name: String,
    /// The spaces that use it, in order; it can be deleted only when none
    /// does.
    pub space_ids: Vec<String>,
}

/// An edit held until the person agrees: it would build open pages again in
/// another store, losing what they held, and they may be signed out there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReloadAsk {
    /// The space the pages would be in.
    pub space_id: String,
    pub space_name: String,
    /// Open tabs here that would reload.
    pub tabs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceView {
    pub id: String,
    pub name: String,
    /// Icon, colour and theme, in the Mac's own shape.
    pub look: SpaceLook,
    pub essentials: Vec<ItemView>,
    pub pinned: Vec<ItemView>,
    /// This device's open tabs in the space.
    pub tab_count: usize,
    /// The sign-in set ([`LoginSetView::id`]) its pages use; None: Main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// The room's own choices, keyed by the option's name as
    /// [`LibraryState::protection_options`] lists it (`{"strict": "on"}`); a
    /// missing option uses the app setting. What the Mac sent, or for an
    /// option in [`Self::held`], what it sent last.
    #[serde(default, skip_serializing_if = "RoomProtection::is_default")]
    pub protection: RoomProtection,
    /// What a page in the room gets with the app settings: each option's
    /// name, and `referrer_cut` and `gpc_forced`, to whether it is on.
    #[serde(default)]
    pub effective: EffectiveProtection,
    /// Options the Mac no longer sends, whose last choice this device keeps
    /// rather than make the room less private without a word. The person
    /// can let them go ([`LibraryCommand::UseAppProtection`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<ProtectionOption>,
    /// Which computer runs the room's agent work, as the Mac said last;
    /// None while no computer is named for it, or there is one computer.
    /// Shown only: it is changed on a computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_on: Option<RoomRunsOn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub id: String,
    pub url: String,
    pub title: String,
    /// The Mac folder it is kept in; shown only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Made here and not yet confirmed by the Mac.
    pub pending: bool,
}

/// Another device and what is open on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTabs {
    pub id: String,
    pub name: String,
    /// The device gave itself this name: the list says it as its claim. True
    /// also when the Mac does not say.
    pub calls_itself: bool,
    /// "Mac", "iPhone" or "iPad".
    pub kind: String,
    /// When the Mac last heard from it, Unix seconds; the Mac's own list is
    /// as old as [`LibrarySyncView::last_exchange_at`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
    pub tabs: Vec<RemoteTab>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTab {
    pub url: String,
    pub title: String,
    /// The shared space the tab is in on that device, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    /// The tab in front on that device.
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrashKind {
    Space,
    Item,
}

/// One record of a synced delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashView {
    pub id: i64,
    /// Unix seconds.
    pub removed_at: i64,
    /// The device the delete came from.
    pub by: String,
    pub kind: TrashKind,
    /// The space's name, or the item's title (its address when untitled).
    pub name: String,
    /// The item's address; None for a space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The space an item was in; the space itself for a space.
    pub space_name: String,
    /// Pages the record puts back.
    pub count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySyncView {
    /// Edits made here that the Mac has not answered yet.
    pub pending_edits: usize,
    /// False when the paired Mac is from before shared spaces; None before
    /// the first exchange.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_supported: Option<bool>,
    /// Unix seconds of the last exchange with the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_exchange_at: Option<i64>,
    /// Why the library could not be saved on this device, when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_error: Option<String>,
    /// Why the last exchange with the Mac did not go through, in plain
    /// words; None after one that did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// What the chrome asks of the library. Ids are the ones [`LibraryState`]
/// lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LibraryCommand {
    /// Answers [`LibraryReply::State`].
    State,
    SelectSpace {
        id: String,
    },
    /// Answers [`LibraryReply::Created`] with the new space's id.
    CreateSpace {
        name: String,
        #[serde(default)]
        look: SpaceLook,
        /// The sign-in set it uses; none: Main.
        #[serde(default)]
        login: Option<String>,
    },
    RenameSpace {
        id: String,
        name: String,
    },
    SetSpaceLook {
        id: String,
        look: SpaceLook,
    },
    /// Moves a space before `before`, or last.
    ReorderSpace {
        id: String,
        #[serde(default)]
        before: Option<String>,
    },
    /// Answers [`LibraryReply::Warning`]: what deleting would do. Ask it
    /// first and confirm when [`DeleteWarning::spreads`].
    CheckDeleteSpace {
        id: String,
    },
    DeleteSpace {
        id: String,
    },
    /// Keeps a page as an Essential or kept tab, in `spaceId` or the
    /// current space. With `tabId`, that open tab becomes the item's tab.
    /// Answers [`LibraryReply::Created`] with the item's id.
    AddItem {
        url: String,
        title: String,
        shelf: Shelf,
        #[serde(default)]
        space_id: Option<String>,
        #[serde(default)]
        before: Option<String>,
        #[serde(default)]
        tab_id: Option<String>,
    },
    MoveItem {
        id: String,
        space_id: String,
        shelf: Shelf,
        #[serde(default)]
        before: Option<String>,
    },
    /// Takes an item off its shelf and keeps it open as a tab, here and on
    /// the Mac. Spreads no delete, so it needs no warning.
    UnkeepItem {
        id: String,
    },
    /// Answers [`LibraryReply::Warning`] for removing an item.
    CheckRemoveItem {
        id: String,
    },
    RemoveItem {
        id: String,
    },
    /// Opens an Essential or kept tab: its tab when one is open, else a new
    /// one.
    OpenItem {
        id: String,
    },
    /// Moves one of this device's tabs to another space. When that space
    /// uses other sign-ins it answers [`LibraryReply::AsksReload`] and
    /// moves nothing; send it again with `confirmed` once the person
    /// agreed.
    MoveTab {
        tab_id: String,
        space_id: String,
        #[serde(default)]
        confirmed: bool,
    },
    /// Lets the tabs of tab `tabId`'s space, which wait for sign-ins this
    /// device lacks, open with Main sign-ins. Answers
    /// [`LibraryReply::AsksReload`] first; send it again with `confirmed`.
    UseMainSignIns {
        tab_id: String,
        #[serde(default)]
        confirmed: bool,
    },
    /// Gives a space the sign-ins of set `login` (none: Main). Asks first
    /// as [`Self::MoveTab`] does when its open tabs here would reload.
    SetSpaceLogin {
        id: String,
        #[serde(default)]
        login: Option<String>,
        #[serde(default)]
        confirmed: bool,
    },
    /// Sets one protection option of a space. Refused unless the Mac takes
    /// edits of that option ([`LibraryState::protection_options`]). Nothing
    /// reloads: it applies as pages load.
    SetSpaceProtection {
        id: String,
        option: ProtectionOption,
        choice: Choice,
    },
    /// Lets go of the protection this device kept for a space after the Mac
    /// stopped sending it ([`SpaceView::held`]): the space uses the app
    /// settings here. It makes the room less private, so confirm first.
    UseAppProtection {
        id: String,
    },
    /// Makes a set of sign-ins; native makes its id. Answers
    /// [`LibraryReply::Created`] with it.
    CreateLoginSet {
        name: String,
    },
    RenameLoginSet {
        id: String,
        name: String,
    },
    /// Deletes a set no space uses, on every device, and its sign-ins.
    DeleteLoginSet {
        id: String,
    },
    /// Opens another device's tab here, in the current space.
    OpenRemoteTab {
        url: String,
        title: String,
    },
    SetCarefulDeletes {
        careful: bool,
    },
    RestoreTrash {
        entry: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LibraryReply {
    Done,
    /// The edit changed nothing (already so).
    Unchanged,
    Created {
        id: String,
    },
    Warning {
        warning: DeleteWarning,
    },
    State {
        state: LibraryState,
    },
    /// Nothing was changed: ask the person, then send the command again
    /// with `confirmed`.
    AsksReload {
        ask: ReloadAsk,
    },
}

/// What a delete would do, for the confirm the chrome shows first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteWarning {
    pub target: DeleteTarget,
    /// The delete would be refused; say why instead of asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<DeleteRefusal>,
    /// The delete removes it on every linked device: confirm first and say
    /// so ("Removed on all your linked devices").
    pub spreads: bool,
    pub careful_deletes: bool,
    /// The linked devices it reaches, by name, the Mac first. Empty before
    /// the first exchange; it still reaches the Mac then.
    pub devices: Vec<String>,
    /// Essentials and kept tabs a space holds.
    pub items: usize,
    /// This device's open tabs in a space; they close with it.
    pub tabs_here: usize,
    /// Days the Mac keeps what a synced delete removed.
    pub restore_days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DeleteTarget {
    Space {
        id: String,
        name: String,
    },
    Item {
        id: String,
        title: String,
        url: String,
        shelf: Shelf,
        space_id: String,
        space_name: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteRefusal {
    /// Every device keeps at least one space.
    LastSpace,
    /// The careful mode deletes only an empty space.
    NotEmpty,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_read_the_chrome_shape() {
        let cases: [(&str, LibraryCommand); 10] = [
            (r#"{"kind":"state"}"#, LibraryCommand::State),
            (
                r#"{"kind":"addItem","url":"https://a.test/","title":"A","shelf":"essentials","tabId":"t3"}"#,
                LibraryCommand::AddItem {
                    url: "https://a.test/".into(),
                    title: "A".into(),
                    shelf: Shelf::Essentials,
                    space_id: None,
                    before: None,
                    tab_id: Some("t3".into()),
                },
            ),
            (
                r#"{"kind":"moveTab","tabId":"t1","spaceId":"s1"}"#,
                LibraryCommand::MoveTab {
                    tab_id: "t1".into(),
                    space_id: "s1".into(),
                    confirmed: false,
                },
            ),
            (
                r#"{"kind":"createSpace","name":"Work"}"#,
                LibraryCommand::CreateSpace {
                    name: "Work".into(),
                    look: SpaceLook::default(),
                    login: None,
                },
            ),
            (
                r#"{"kind":"moveTab","tabId":"t1","spaceId":"s1","confirmed":true}"#,
                LibraryCommand::MoveTab {
                    tab_id: "t1".into(),
                    space_id: "s1".into(),
                    confirmed: true,
                },
            ),
            (
                r#"{"kind":"setSpaceLogin","id":"s1","login":null}"#,
                LibraryCommand::SetSpaceLogin {
                    id: "s1".into(),
                    login: None,
                    confirmed: false,
                },
            ),
            (
                r#"{"kind":"setSpaceLogin","id":"s1","login":"L1","confirmed":true}"#,
                LibraryCommand::SetSpaceLogin {
                    id: "s1".into(),
                    login: Some("L1".into()),
                    confirmed: true,
                },
            ),
            (
                r#"{"kind":"createLoginSet","name":"Work"}"#,
                LibraryCommand::CreateLoginSet {
                    name: "Work".into(),
                },
            ),
            (
                r#"{"kind":"renameLoginSet","id":"L1","name":"Bank"}"#,
                LibraryCommand::RenameLoginSet {
                    id: "L1".into(),
                    name: "Bank".into(),
                },
            ),
            (
                r#"{"kind":"deleteLoginSet","id":"L1"}"#,
                LibraryCommand::DeleteLoginSet { id: "L1".into() },
            ),
        ];
        for (json, expected) in cases {
            let parsed: LibraryCommand = serde_json::from_str(json).unwrap();
            assert_eq!(parsed, expected, "{json}");
        }
        assert!(serde_json::from_str::<LibraryCommand>(r#"{"kind":"dropTables"}"#).is_err());
    }

    #[test]
    fn protection_commands_read_the_chrome_shape() {
        // (json, the command it reads as; None: refused)
        let cases: [(&str, Option<LibraryCommand>); 6] = [
            (
                r#"{"kind":"setSpaceProtection","id":"s1","option":"strict","choice":"on"}"#,
                Some(LibraryCommand::SetSpaceProtection {
                    id: "s1".into(),
                    option: ProtectionOption::Strict,
                    choice: Choice::On,
                }),
            ),
            (
                r#"{"kind":"setSpaceProtection","id":"s1","option":"round_page_size","choice":"inherit"}"#,
                Some(LibraryCommand::SetSpaceProtection {
                    id: "s1".into(),
                    option: ProtectionOption::RoundPageSize,
                    choice: Choice::Inherit,
                }),
            ),
            (
                r#"{"kind":"setSpaceProtection","id":"s1","option":"cookie_banners","choice":"off"}"#,
                Some(LibraryCommand::SetSpaceProtection {
                    id: "s1".into(),
                    option: ProtectionOption::CookieBanners,
                    choice: Choice::Off,
                }),
            ),
            (
                r#"{"kind":"useAppProtection","id":"s1"}"#,
                Some(LibraryCommand::UseAppProtection { id: "s1".into() }),
            ),
            // An option this build does not know is refused, not guessed.
            (
                r#"{"kind":"setSpaceProtection","id":"s1","option":"fingerprinting","choice":"on"}"#,
                None,
            ),
            (
                r#"{"kind":"setSpaceProtection","id":"s1","option":"strict"}"#,
                None,
            ),
        ];
        for (json, expected) in cases {
            let parsed = serde_json::from_str::<LibraryCommand>(json).ok();
            assert_eq!(parsed, expected, "{json}");
        }
    }

    #[test]
    fn where_a_rooms_agent_work_runs_reaches_the_chrome_only_when_named() {
        let space = SpaceView {
            id: "s1".into(),
            name: "Work".into(),
            look: SpaceLook::default(),
            essentials: Vec::new(),
            pinned: Vec::new(),
            tab_count: 0,
            login: None,
            protection: RoomProtection::default(),
            effective: Default::default(),
            held: Vec::new(),
            runs_on: None,
        };
        let value = serde_json::to_value(&space).unwrap();
        assert!(value.get("runsOn").is_none());
        let named = SpaceView {
            runs_on: Some(RoomRunsOn {
                space: "s1".into(),
                on: "my-mac".into(),
                kind: Some("mac".into()),
                fallback: "order".into(),
                order: vec!["my-air".into()],
                keys: Some("Work keys".into()),
                keys_on: vec!["my-mac".into()],
                keys_state: None,
                claimed: vec!["my-air".into()],
            }),
            ..space
        };
        assert_eq!(
            serde_json::to_value(&named).unwrap()["runsOn"],
            serde_json::json!({
                "space": "s1",
                "on": "my-mac",
                "kind": "mac",
                "fallback": "order",
                "order": ["my-air"],
                "keys": "Work keys",
                "keys_on": ["my-mac"],
                "claimed": ["my-air"],
            })
        );
    }

    #[test]
    fn a_rooms_protection_reaches_the_chrome_by_option_name() {
        let mut protection = RoomProtection::default();
        protection.set(ProtectionOption::Strict, Choice::On);
        let space = SpaceView {
            id: "s1".into(),
            name: "Bank".into(),
            look: SpaceLook::default(),
            essentials: Vec::new(),
            pinned: Vec::new(),
            tab_count: 0,
            login: None,
            protection,
            effective: ro_core::protection::resolve(&protection, &Default::default(), None),
            held: vec![ProtectionOption::Strict],
            runs_on: None,
        };
        let value = serde_json::to_value(&space).unwrap();
        assert_eq!(value["protection"], serde_json::json!({"strict": "on"}));
        assert_eq!(
            value["effective"],
            serde_json::json!({
                "round_page_size": false,
                "strict": true,
                "tracking_codes": true,
                "cookie_banners": true,
                "referrer_cut": true,
                "gpc_forced": true,
                "https_warning": true,
            })
        );
        assert_eq!(value["held"], serde_json::json!(["strict"]));
        // A room on the app settings sends no choices and holds nothing.
        let plain = SpaceView {
            protection: RoomProtection::default(),
            held: Vec::new(),
            ..space
        };
        let value = serde_json::to_value(&plain).unwrap();
        assert!(value.get("protection").is_none());
        assert!(value.get("held").is_none());
        // A state from a build before protection reads with none offered.
        let state = serde_json::to_value(LibraryState {
            protection_options: vec![ProtectionOption::RoundPageSize, ProtectionOption::Strict],
            ..LibraryState::default()
        })
        .unwrap();
        assert_eq!(
            state["protectionOptions"],
            serde_json::json!(["round_page_size", "strict"])
        );
        let mut older = state;
        older.as_object_mut().unwrap().remove("protectionOptions");
        let read: LibraryState = serde_json::from_value(older).unwrap();
        assert!(read.protection_options.is_empty());
    }

    #[test]
    fn replies_and_state_use_camel_case() {
        let warning = DeleteWarning {
            target: DeleteTarget::Item {
                id: "i1".into(),
                title: "A".into(),
                url: "https://a.test/".into(),
                shelf: Shelf::Pinned,
                space_id: "s1".into(),
                space_name: "Work".into(),
            },
            refusal: None,
            spreads: true,
            careful_deletes: false,
            devices: vec!["Mac".into()],
            items: 0,
            tabs_here: 0,
            restore_days: RESTORE_DAYS,
        };
        let value = serde_json::to_value(LibraryReply::Warning { warning }).unwrap();
        assert_eq!(value["kind"], "warning");
        assert_eq!(value["warning"]["target"]["kind"], "item");
        assert_eq!(value["warning"]["target"]["spaceName"], "Work");
        assert_eq!(value["warning"]["restoreDays"], 30);
        let state = serde_json::to_value(LibraryState::default()).unwrap();
        assert!(state.get("currentSpaceId").is_some());
        assert_eq!(state["sync"]["pendingEdits"], 0);
        assert_eq!(state["carefulDeletes"], false);
        assert_eq!(state["takesLogins"], false);
        assert_eq!(state["logins"], serde_json::json!([]));
        let ask = serde_json::to_value(LibraryReply::AsksReload {
            ask: ReloadAsk {
                space_id: "s1".into(),
                space_name: "Work".into(),
                tabs: 2,
            },
        })
        .unwrap();
        assert_eq!(
            ask,
            serde_json::json!({
                "kind": "asksReload",
                "ask": {"spaceId": "s1", "spaceName": "Work", "tabs": 2}
            })
        );
    }
}

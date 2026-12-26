//! Values that cross the chrome IPC boundary. `frame/src/app/mobile/ipc.ts`
//! mirrors these by hand; every field is camelCase on the wire.

use ro_core::protection::ProtectionDefaults;
use serde::{Deserialize, Serialize};

/// Event that carries the whole [`State`] after every change.
pub const STATE_EVENT: &str = "mobile://state";

/// Event that carries a short message the chrome shows as a notice.
pub const NOTICE_EVENT: &str = "mobile://notice";

/// Event that asks the chrome to act, as a hardware keyboard shortcut
/// pressed while a page has focus does; carries a [`ChromeCommand`].
pub const COMMAND_EVENT: &str = "mobile://command";

/// Event that carries site icons new to the chrome: a list of [`PageIcon`].
pub const ICONS_EVENT: &str = "mobile://icons";

/// Event that carries one tab's new page preview, or its removal: a
/// [`TabPreview`].
pub const PREVIEW_EVENT: &str = "mobile://preview";

/// What [`COMMAND_EVENT`] asks of the chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChromeCommand {
    /// Show the navigation and put the focus in the address field.
    Address,
    /// Start a new tab: the address field, for a tab made once submitted.
    NewTab,
    NewPrivateTab,
    /// Show or hide the iPad sidebar; a phone shows its tabs.
    ToggleSidebar,
    /// Show every tab.
    Tabs,
    History,
    Settings,
    /// Close the open sheet (Escape).
    CloseSheet,
    /// The person took a screenshot while ro was in front: the chrome may
    /// offer a fault report. Native is not given the picture.
    Screenshot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub tabs: Vec<Tab>,
    pub active_id: Option<String>,
    pub sync: SyncStatus,
    pub settings: Settings,
    /// In the whole-screen page layout: the person asked for the navigation
    /// (the floating button, a shortcut). The chrome also shows it, whatever
    /// this says, while no page is shown or a sheet is open.
    #[serde(default)]
    pub navigation: bool,
    /// What this device is ("iPhone", "iPad"), as the system says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The name this device shows: the one its person chose, or else what
    /// it is. Other devices see a chosen name after the next sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// Up to four tabs sharing the page area on an iPad, while there are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<SplitView>,
    /// Where one more pane could go beside the tab in front (iPad).
    #[serde(default)]
    pub split_room: SplitRoom,
    /// Where ad and tracker blocking stands (`crate::blocker_gate`).
    #[serde(default)]
    pub blocker: BlockerStatus,
}

/// Where ad and tracker blocking stands, for the chrome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockerStatus {
    /// On, and its rule list is attached to every page.
    #[default]
    Ready,
    /// Turned off in Settings.
    Off,
    /// The rule list is being made; pages wait for it.
    Preparing,
    /// The list took longer than the limit: pages open without it until it
    /// is ready.
    Late,
    /// The list could not be made: pages open without blocking.
    Failed,
}

/// The panes as the chrome sees them: their tabs in reading order, and
/// whether they show now. They show while one of their tabs is in front
/// (the focused pane) and the window holds every pane; otherwise the tab in
/// front fills the page area alone, an applet the whole screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitView {
    pub panes: Vec<String>,
    pub shown: bool,
    /// Where each pane shows in the window, while they show, so the chrome
    /// draws a start page or a failed load inside its own pane.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rects: Vec<PaneRect>,
}

/// One pane's place in the window, in points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneRect {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Whether one more pane fits beside (side by side) or below (stacked)
/// the tab in front, each pane at its least size. Both false on an iPhone,
/// in a narrow window, and with four panes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitRoom {
    pub beside: bool,
    pub below: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Load progress from 0.0 to 1.0.
    pub progress: f64,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub private: bool,
    /// Why the last load failed, in words a person can act on. The page view
    /// is hidden while it is set, and the chrome shows it with a retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A page without https its room warns about, which the tab did not
    /// open: its address. The page view is hidden while it is set, and the
    /// chrome shows the notice. Never kept across a relaunch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_private: Option<String>,
}

/// One site's icon, as the desktop's favicon entry: the fixed 32x32 RGBA
/// raster, base64, which the page decoded and the chrome paints as pixels.
/// The revision names the exact pixels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageIcon {
    /// The site's origin, as a URL parser serializes it.
    pub origin: String,
    pub revision: String,
    pub rgba: String,
}

/// A tab's page as it last looked, small: a JPEG `data:` URL the app made
/// from its own snapshot of the page view. `None`: the tab has none now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabPreview {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub paired: bool,
    pub enabled: bool,
    /// Unix seconds of the last successful sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_name: Option<String>,
    /// A pairing the person confirmed that the Mac has not approved yet, or
    /// one that just ended unapproved. `paired` stays false for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<PairingStatus>,
    /// Every device of the household, as its record lists them, once the
    /// Mac shares it ([`crate::household_sync`]); empty before, and with a
    /// Mac from before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub household: Vec<HouseholdDevice>,
    /// The Mac this device is paired with is now in another group than the
    /// one this device first learned: pair again. The list keeps what it
    /// last read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group_changed: bool,
    /// The group has another first computer now. Absent while this device
    /// is paired with the first one, and belongs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<GroupMoved>,
    /// Two computers say that they are the group's first one: the person
    /// types their recovery code to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<GroupSplit>,
    /// The Mac this device is paired with answers, but did not prove that it
    /// is still the first computer: this device sends it no history, tabs or
    /// rooms until it does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unproven: bool,
    /// An older ro moved the group this device was in, in a form this one
    /// cannot check: the person starts over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved_by_older: bool,
}

/// Two computers that say they are the group's first one, by the names they
/// show here, where this device knows one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSplit {
    /// The one this device goes by now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub followed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// What typing a recovery code did on a device that heard of two first
/// computers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FirstChoice {
    /// This device goes by the other computer now, and pairs with it by
    /// itself.
    Switched,
    /// The code is of the computer this device goes by already.
    Kept,
    /// The same, and this device is not paired with it yet: it looks again
    /// now.
    Looking,
    /// It has a letter or sign no code has.
    Character,
    /// It is too short or too long.
    Length,
    /// One letter or more is not right.
    Slip,
    /// It was replaced by a newer code.
    Replaced,
    /// It is neither computer's code, as far as this device can find.
    Wrong,
}

/// The group's first computer is another one than the one this device is
/// paired with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMoved {
    /// The first computer's name, when this device knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its person did not keep this device. False: this device looks for it
    /// and pairs with it by itself.
    pub out: bool,
    /// This device looks for it for more than a day.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub long: bool,
}

/// One device as Settings › Your devices lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseholdDevice {
    pub id: String,
    /// The name it says, or the one it was linked under; None when it gave
    /// neither yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What it says it is: "mac", "windows", "linux", "iPhone", "iPad".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// It is this device.
    #[serde(default)]
    pub this_device: bool,
    /// It keeps the rooms: this device gets rooms and tabs from it.
    #[serde(default)]
    pub keeps_rooms: bool,
    /// When the Mac last heard from it, Unix seconds, where the Mac said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
    /// The name of the computer that introduced this device to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_through: Option<String>,
    /// It is the group's first computer: devices are added and removed
    /// there.
    #[serde(default)]
    pub first: bool,
    /// The name is one it gave itself, which no one this phone trusts
    /// gave: the list says it as its claim.
    #[serde(default)]
    pub calls_itself: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PairingStage {
    /// Asking the Mac; no code yet.
    Asking,
    /// The code shows; the owner approves or rejects it on the Mac.
    Waiting,
    /// Rejected, expired or refused: the pairing is forgotten.
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingStatus {
    pub stage: PairingStage,
    pub mac_name: String,
    /// The six digits, spaced: "472 915".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// What the person reads now.
    pub message: String,
    /// Why the last ask did not reach the Mac, while it goes on asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchEngine {
    #[default]
    Duckduckgo,
    Google,
}

/// How a page shares the screen with the navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageLayout {
    /// The page takes the whole screen; a small floating button brings the
    /// navigation back over it.
    #[default]
    Whole,
    /// The bars stay, and the page gets the room they leave.
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub search_engine: SearchEngine,
    pub content_blocking: bool,
    /// Absent from settings kept before it existed: the default applies.
    #[serde(default)]
    pub page_layout: PageLayout,
    /// Pages are sent the Global Privacy Control signal. On unless turned
    /// off; absent from settings kept before it existed.
    #[serde(default = "on")]
    pub global_privacy_control: bool,
    /// Tracking codes are removed from addresses opened from another site.
    /// Off unless turned on: only a saved `true` turns it on, and settings
    /// kept before it existed lack it.
    #[serde(default)]
    pub remove_tracking_codes: bool,
    /// The app's default for rounding the page size in a room that uses the
    /// app setting. Off unless turned on.
    #[serde(default)]
    pub round_page_size: bool,
    /// The app's default for strict rooms: a room that uses the app setting
    /// is strict. Off unless turned on.
    #[serde(default)]
    pub strict_rooms: bool,
    /// The app's default for the cookie-banner list in a room that uses the
    /// app setting. Off unless turned on.
    #[serde(default)]
    pub block_cookie_banners: bool,
    /// Copy Link and Share hand on addresses without tracking codes. On
    /// unless turned off; absent from settings kept before it existed.
    #[serde(default = "on")]
    pub copy_clean_links: bool,
    /// After a screenshot, a bar offers a fault report. On unless turned
    /// off; absent from settings kept before it existed.
    #[serde(default = "on")]
    pub report_after_screenshot: bool,
    /// The app's default for the warning before a page without https in a
    /// room that uses the app setting. Off unless turned on.
    #[serde(default)]
    pub https_warning: bool,
    /// Apple's web engine warns before a site known for scams or malware
    /// (`WKPreferences.fraudulentWebsiteWarningEnabled`). On unless turned
    /// off; absent from settings kept before it existed.
    #[serde(default = "on")]
    pub fraud_warnings: bool,
}

impl Settings {
    /// What a room that uses the app setting gets for each protection
    /// option. Tracking codes follow [`Self::remove_tracking_codes`].
    pub fn protection_defaults(&self) -> ProtectionDefaults {
        ProtectionDefaults {
            round_page_size: self.round_page_size,
            strict: self.strict_rooms,
            tracking_codes: self.remove_tracking_codes,
            cookie_banners: self.block_cookie_banners,
            https_warning: self.https_warning,
        }
    }
}

fn on() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::default(),
            content_blocking: true,
            page_layout: PageLayout::default(),
            global_privacy_control: true,
            remove_tracking_codes: false,
            round_page_size: false,
            strict_rooms: false,
            block_cookie_banners: false,
            copy_clean_links: true,
            report_after_screenshot: true,
            https_warning: false,
            fraud_warnings: true,
        }
    }
}

/// The address to copy or share, and whether tracking codes were taken out
/// of it (`crate::copy_link::link_clean`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkClean {
    pub clean: String,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    /// Unix seconds.
    pub visited_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_clean_links_is_on_unless_saved_off() {
        let cases = [
            (
                "kept before it existed",
                r#"{"searchEngine":"google","contentBlocking":true}"#,
                Some(true),
            ),
            (
                "turned off",
                r#"{"searchEngine":"google","contentBlocking":true,"copyCleanLinks":false}"#,
                Some(false),
            ),
            (
                "on",
                r#"{"searchEngine":"google","contentBlocking":true,"copyCleanLinks":true}"#,
                Some(true),
            ),
            (
                "not a yes or no",
                r#"{"searchEngine":"google","contentBlocking":true,"copyCleanLinks":"off"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(parsed.map(|s| s.copy_clean_links), expected, "{name}");
        }
        assert_eq!(
            serde_json::to_value(LinkClean {
                clean: "https://shop.example/b?id=7".into(),
                changed: true,
            })
            .unwrap(),
            serde_json::json!({"clean": "https://shop.example/b?id=7", "changed": true})
        );
    }

    #[test]
    fn the_screenshot_offer_is_on_unless_saved_off() {
        let cases = [
            (
                "kept before it existed",
                r#"{"searchEngine":"google","contentBlocking":true}"#,
                Some(true),
            ),
            (
                "turned off",
                r#"{"searchEngine":"google","contentBlocking":true,"reportAfterScreenshot":false}"#,
                Some(false),
            ),
            (
                "on",
                r#"{"searchEngine":"google","contentBlocking":true,"reportAfterScreenshot":true}"#,
                Some(true),
            ),
            (
                "not a yes or no",
                r#"{"searchEngine":"google","contentBlocking":true,"reportAfterScreenshot":"off"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(
                parsed.map(|s| s.report_after_screenshot),
                expected,
                "{name}"
            );
        }
        assert!(Settings::default().report_after_screenshot);
        assert_eq!(
            serde_json::to_value(Settings::default()).unwrap()["reportAfterScreenshot"],
            true
        );
    }

    #[test]
    fn state_uses_the_camel_case_wire_names() {
        let state = State {
            tabs: vec![Tab {
                id: "t1".into(),
                url: "https://example.com/".into(),
                title: "Example".into(),
                loading: false,
                progress: 1.0,
                can_go_back: true,
                can_go_forward: false,
                private: false,
                error: None,
                not_private: None,
            }],
            active_id: Some("t1".into()),
            sync: SyncStatus::default(),
            settings: Settings::default(),
            navigation: false,
            device: Some("iPad".into()),
            device_name: Some("Sofa".into()),
            split: None,
            split_room: SplitRoom::default(),
            blocker: BlockerStatus::Preparing,
        };
        let value = serde_json::to_value(&state).unwrap();
        assert!(value.get("split").is_none());
        assert_eq!(value["deviceName"], "Sofa");
        let split = serde_json::to_value(State {
            split: Some(SplitView {
                panes: vec!["t1".into(), "t2".into()],
                shown: true,
                rects: Vec::new(),
            }),
            split_room: SplitRoom {
                beside: true,
                below: false,
            },
            ..state.clone()
        })
        .unwrap();
        assert_eq!(
            split["split"],
            serde_json::json!({"panes": ["t1", "t2"], "shown": true})
        );
        assert_eq!(
            split["splitRoom"],
            serde_json::json!({"beside": true, "below": false})
        );
        assert_eq!(value["activeId"], "t1");
        assert_eq!(value["tabs"][0]["canGoBack"], true);
        // A tab names no remote icon: site icons come as pixels, by origin.
        assert!(value["tabs"][0].get("faviconUrl").is_none());
        assert!(value["tabs"][0].get("error").is_none());
        assert_eq!(value["settings"]["searchEngine"], "duckduckgo");
        assert_eq!(value["settings"]["contentBlocking"], true);
        assert_eq!(value["settings"]["pageLayout"], "whole");
        assert_eq!(value["settings"]["globalPrivacyControl"], true);
        assert_eq!(value["settings"]["removeTrackingCodes"], false);
        assert_eq!(value["settings"]["copyCleanLinks"], true);
        assert_eq!(value["navigation"], false);
        assert_eq!(value["blocker"], "preparing");
        assert_eq!(value["sync"]["paired"], false);
    }

    #[test]
    fn icons_and_previews_use_the_camel_case_wire_names() {
        let icon = serde_json::to_value(PageIcon {
            origin: "https://example.com".into(),
            revision: "r1".into(),
            rgba: "AAAA".into(),
        })
        .unwrap();
        assert_eq!(
            icon,
            serde_json::json!({"origin": "https://example.com", "revision": "r1", "rgba": "AAAA"})
        );
        let shown = serde_json::to_value(TabPreview {
            id: "t1".into(),
            image: Some("data:image/jpeg;base64,AA==".into()),
        })
        .unwrap();
        assert_eq!(shown["image"], "data:image/jpeg;base64,AA==");
        let gone = serde_json::to_value(TabPreview {
            id: "t1".into(),
            image: None,
        })
        .unwrap();
        assert_eq!(gone, serde_json::json!({"id": "t1"}));
    }

    #[test]
    fn page_layout_cases() {
        let cases = [
            (
                "kept before the setting existed",
                r#"{"searchEngine":"google","contentBlocking":false}"#,
                Some(PageLayout::Whole),
            ),
            (
                "standard",
                r#"{"searchEngine":"google","contentBlocking":false,"pageLayout":"standard"}"#,
                Some(PageLayout::Standard),
            ),
            (
                "whole",
                r#"{"searchEngine":"google","contentBlocking":true,"pageLayout":"whole"}"#,
                Some(PageLayout::Whole),
            ),
            (
                "unknown layout",
                r#"{"searchEngine":"google","contentBlocking":true,"pageLayout":"zen"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(parsed.map(|s| s.page_layout), expected, "{name}");
        }
    }

    #[test]
    fn the_signal_defaults_on_and_code_removal_off_and_each_keeps_an_explicit_choice() {
        // (name, stored settings, expected GPC, expected tracking-code removal)
        let cases = [
            (
                "kept before the choices existed",
                r#"{"searchEngine":"google","contentBlocking":false}"#,
                Some((true, false)),
            ),
            (
                "code removal turned on",
                r#"{"searchEngine":"google","contentBlocking":true,"removeTrackingCodes":true}"#,
                Some((true, true)),
            ),
            (
                "both off",
                r#"{"searchEngine":"google","contentBlocking":true,"globalPrivacyControl":false,"removeTrackingCodes":false}"#,
                Some((false, false)),
            ),
            (
                "one off",
                r#"{"searchEngine":"google","contentBlocking":true,"removeTrackingCodes":false}"#,
                Some((true, false)),
            ),
            (
                "not a yes or no",
                r#"{"searchEngine":"google","contentBlocking":true,"globalPrivacyControl":"off"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(
                parsed.map(|s| (s.global_privacy_control, s.remove_tracking_codes)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn fraud_warnings_default_on_and_keep_an_explicit_choice() {
        // (name, stored settings, expected warnings)
        let cases = [
            (
                "kept before the choice existed",
                r#"{"searchEngine":"google","contentBlocking":true}"#,
                Some(true),
            ),
            (
                "turned off",
                r#"{"searchEngine":"google","contentBlocking":true,"fraudWarnings":false}"#,
                Some(false),
            ),
            (
                "turned on",
                r#"{"searchEngine":"google","contentBlocking":true,"fraudWarnings":true}"#,
                Some(true),
            ),
            (
                "not a yes or no",
                r#"{"searchEngine":"google","contentBlocking":true,"fraudWarnings":"off"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(parsed.map(|s| s.fraud_warnings), expected, "{name}");
        }
        assert!(Settings::default().fraud_warnings);
    }

    #[test]
    fn room_protection_defaults_are_off_unless_turned_on() {
        // (name, stored settings, expected round, strict, cookie banners)
        let cases = [
            (
                "kept before the defaults existed",
                r#"{"searchEngine":"google","contentBlocking":true,"removeTrackingCodes":true}"#,
                Some((false, false, false)),
            ),
            (
                "all three on",
                r#"{"searchEngine":"google","contentBlocking":true,"roundPageSize":true,"strictRooms":true,"blockCookieBanners":true}"#,
                Some((true, true, true)),
            ),
            (
                "strict alone",
                r#"{"searchEngine":"google","contentBlocking":true,"strictRooms":true}"#,
                Some((false, true, false)),
            ),
            (
                "not a yes or no",
                r#"{"searchEngine":"google","contentBlocking":true,"roundPageSize":"on"}"#,
                None,
            ),
        ];
        for (name, json, expected) in cases {
            let parsed: Option<Settings> = serde_json::from_str(json).ok();
            assert_eq!(
                parsed.map(|s| (s.round_page_size, s.strict_rooms, s.block_cookie_banners)),
                expected,
                "{name}"
            );
        }
        let settings: Settings = serde_json::from_str(
            r#"{"searchEngine":"google","contentBlocking":true,"removeTrackingCodes":true,"strictRooms":true}"#,
        )
        .unwrap();
        assert_eq!(
            settings.protection_defaults(),
            ProtectionDefaults {
                round_page_size: false,
                strict: true,
                tracking_codes: true,
                cookie_banners: false,
                https_warning: false,
            }
        );
        let value = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(value["roundPageSize"], false);
        assert_eq!(value["strictRooms"], false);
        assert_eq!(value["blockCookieBanners"], false);
        assert_eq!(value["httpsWarning"], false);
        let warned: Settings = serde_json::from_str(
            r#"{"searchEngine":"duckduckgo","contentBlocking":true,"httpsWarning":true}"#,
        )
        .unwrap();
        assert!(warned.protection_defaults().https_warning);
    }

    #[test]
    fn chrome_command_wire_names() {
        let cases = [
            (ChromeCommand::Address, "address"),
            (ChromeCommand::NewTab, "newTab"),
            (ChromeCommand::NewPrivateTab, "newPrivateTab"),
            (ChromeCommand::ToggleSidebar, "toggleSidebar"),
            (ChromeCommand::Tabs, "tabs"),
            (ChromeCommand::History, "history"),
            (ChromeCommand::Settings, "settings"),
            (ChromeCommand::CloseSheet, "closeSheet"),
            (ChromeCommand::Screenshot, "screenshot"),
        ];
        for (command, wire) in cases {
            assert_eq!(serde_json::to_value(command).unwrap(), wire);
        }
    }

    #[test]
    fn settings_refuse_an_unknown_search_engine() {
        let parsed: Result<Settings, _> =
            serde_json::from_str(r#"{"searchEngine":"bing","contentBlocking":true}"#);
        assert!(parsed.is_err());
    }
}

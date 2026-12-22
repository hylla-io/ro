//! ro for iPhone and iPad.
//!
//! The chrome is the Tauri webview (Svelte, built from `frame/`). Each tab is
//! a raw wry child WKWebView placed over the chrome in the rect the chrome
//! reports; remote pages never get the Tauri IPC bridge.
//!
//! Desktop hosts compile only the pure modules below, so the workspace's
//! clippy and tests stay green on macOS and Windows.

pub mod approval;
pub mod backend;
pub mod blocker_gate;
pub mod camera;
pub mod contract;
pub mod copy_link;
pub mod data_store;
pub mod household_sync;
pub mod input;
pub mod layout;
pub mod library_contract;
pub mod library_fake;
pub mod library_model;
pub mod library_store;
pub mod library_sync;
pub mod model;
pub mod nav_button;
pub mod optional_lists;
pub mod page_icons;
pub mod page_link;
pub mod pairing;
pub mod pencil_event;
pub mod pencil_host;
pub mod previews;
pub mod report;
pub mod ro_mark;
pub mod schedule;
pub mod shortcuts;
pub mod split;
pub mod test_pages;
pub mod tracking_codes;
pub mod user_agent;
pub mod web_link;

/// The applet bridge lives in the fork crate `ro-applet`; these keep the
/// `crate::applet` and `crate::files` paths, with one copy of each.
pub use ro_applet as applet;
pub use ro_applet::files;

#[cfg(target_os = "ios")]
mod app;

#[cfg(target_os = "ios")]
pub use app::run;

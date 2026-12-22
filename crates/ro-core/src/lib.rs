#![forbid(unsafe_code)]

pub mod accelerator;
/// Names, addresses, email addresses and phone numbers a person fills forms with.
pub mod addresses;
/// Whether a tab is making sound, and whether the person muted it.
pub mod audio;
pub mod blocker;
pub mod bookmarks;
pub mod browsing_data;
pub mod certificates;
pub mod commands;
pub mod downloads;
pub mod export;
pub mod extension_data;
pub mod extensions;
/// Forget on quit: which website data stores a room's choice wipes, and when.
pub mod forget;
/// What each field of a web form is for, and which field comes next.
pub mod form;
pub mod geometry;
pub mod http_auth;
pub mod icon;
pub mod ids;
pub mod injection;
pub mod item;
pub mod items;
pub mod layout;
/// Rounding a page area down to a common size, so its size tells sites less.
pub mod letterbox;
pub mod link_privacy;
/// Named sign-in sets: the cookie jars a profile's spaces may use.
pub mod logins;
pub mod macos;
/// What a tab's media is doing, and which tab the sidebar's player follows.
pub mod media;
pub mod navigation;
/// Markdown notes the person owns, described by an index built from the files.
pub mod notes;
pub mod permissions;
pub mod ports;
pub mod profiles;
/// Per-room protection choices and what a page in a room gets.
pub mod protection;
pub mod proxy;
pub mod runtime_security;
pub mod search;
pub mod session;
pub mod spaces;
pub mod split;
/// Time on the web and focus sessions.
pub mod time;
pub mod userscripts;
pub mod webkitgtk;
pub mod webview2;
pub mod windows;
pub mod work;
/// Page zoom levels and their bounds.
pub mod zoom;

/// Allowlisted application appearance preferences.
pub mod preferences;
/// Colour themes and the window ground native derives from them.
pub mod theme;

/// Durable user-authored resources shared by Browse and Work.
pub mod resources;

/// The warning before a page without https: which pages, and what follows.
pub mod https_warning;

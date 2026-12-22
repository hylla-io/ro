//! Which WebKit data store a tab's page uses, as plain data. A private tab
//! keeps nothing (a store in memory, gone with its view). A tab in a space
//! that names a sign-in set uses that set's own store, named by the set's 16
//! ULID bytes, so the same set names the same store on every device. Every
//! other tab uses the device's default store: the Main sign-ins.
//!
//! The app builds each page view in the store [`store_for`] names, and
//! builds it again when that changes.

use ro_core::ids::LoginSetId;
use ro_sync::library::Library;

/// A WebKit data store, as a page view is built with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Store {
    /// A private tab's store, in memory only.
    Private,
    /// The device's default store: the Main sign-ins.
    Default,
    /// A sign-in set's own store, by the set's ULID bytes
    /// (`WKWebsiteDataStore(forIdentifier:)`).
    Set([u8; 16]),
}

/// The store of sign-in set `id`; None for an id that is not a ULID.
pub fn set_store(id: &str) -> Option<[u8; 16]> {
    LoginSetId::parse(id).map(|id| id.bytes())
}

/// How the forget-on-quit file names `store`: "main", or the set's id.
/// None for a private store, which keeps nothing to forget.
pub fn store_name(store: Store) -> Option<String> {
    match store {
        Store::Default => Some("main".to_owned()),
        Store::Set(bytes) => Some(LoginSetId::from_bytes(bytes).to_string()),
        Store::Private => None,
    }
}

/// The store a name from that file names; None for one this build cannot
/// read.
pub fn store_named(name: &str) -> Option<Store> {
    match name {
        "main" => Some(Store::Default),
        id => set_store(id).map(Store::Set),
    }
}

/// The sign-ins a page in `store` uses, as history keeps them with its
/// visits: a set's store names the set, so the Mac learns which set a visit
/// was made in and keeps it from its extensions. Private pages are never
/// kept, and read as Main here only for completeness.
pub fn jar(store: Store) -> ro_core::logins::Jar {
    match store {
        Store::Set(bytes) => ro_core::logins::Jar::Set(LoginSetId::from_bytes(bytes)),
        Store::Default | Store::Private => ro_core::logins::Jar::Main,
    }
}

/// The store a tab in space `space` uses. Private always wins. A space
/// whose set this library does not hold (none should: a set in use cannot be
/// deleted) uses Main, as the Mac restores such a space on Main.
pub fn store_for(library: &Library, space: Option<&str>, private: bool) -> Store {
    if private {
        return Store::Private;
    }
    let login = space
        .and_then(|id| library.spaces.iter().find(|each| each.id == id))
        .and_then(|space| space.login.as_deref());
    match login {
        Some(id) if library.login_sets().iter().any(|set| set.id == id) => {
            set_store(id).map_or(Store::Default, Store::Set)
        }
        _ => Store::Default,
    }
}

#[cfg(test)]
mod tests {
    use ro_sync::library::{LibLoginSet, LibSpace};

    use super::*;

    const SET: &str = "01JG0000000000000000000041";

    fn space(id: &str, login: Option<&str>) -> LibSpace {
        LibSpace {
            id: id.into(),
            name: id.into(),
            look: Default::default(),
            login: login.map(str::to_owned),
            protection: Default::default(),
            essentials: Vec::new(),
            pinned: Vec::new(),
        }
    }

    fn library(logins: Option<Vec<LibLoginSet>>) -> Library {
        Library {
            spaces: vec![
                space("main", None),
                space("work", Some(SET)),
                space("dangling", Some("01JG0000000000000000000099")),
            ],
            logins,
            ..Library::default()
        }
    }

    #[test]
    fn a_tab_uses_its_spaces_store_and_private_always_wins() {
        let set = LibLoginSet {
            id: SET.into(),
            name: "Work".into(),
        };
        let with_set = library(Some(vec![set]));
        let bytes = set_store(SET).unwrap();
        let cases: [(&Library, Option<&str>, bool, Store); 8] = [
            (&with_set, Some("main"), false, Store::Default),
            (&with_set, Some("work"), false, Store::Set(bytes)),
            (&with_set, Some("work"), true, Store::Private),
            (&with_set, Some("main"), true, Store::Private),
            (&with_set, None, false, Store::Default),
            (&with_set, Some("gone"), false, Store::Default),
            // A space naming a set the library lacks stays on Main.
            (&with_set, Some("dangling"), false, Store::Default),
            // A Mac that takes no sign-ins: every space is Main.
            (&library(None), Some("work"), false, Store::Default),
        ];
        for (library, space, private, expected) in cases {
            assert_eq!(
                store_for(library, space, private),
                expected,
                "{space:?} private={private}"
            );
        }
    }

    #[test]
    fn a_store_is_named_in_the_forget_file_and_read_back() {
        let set = Store::Set(set_store(SET).unwrap());
        for store in [Store::Default, set] {
            let name = store_name(store).unwrap();
            assert_eq!(store_named(&name), Some(store), "{name}");
        }
        assert_eq!(store_name(Store::Private), None);
        assert_eq!(store_named(SET), Some(set));
        for broken in ["", "Main", "private", "not-a-ulid"] {
            assert_eq!(store_named(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_sets_store_is_named_by_its_ulid_bytes() {
        let id = LoginSetId::parse(SET).unwrap();
        assert_eq!(set_store(SET), Some(id.bytes()));
        assert_ne!(set_store(SET), set_store("01JG0000000000000000000042"));
        assert_eq!(set_store("not-a-ulid"), None);
        assert_eq!(set_store(""), None);
    }

    /// A page's observer keeps its store in an Objective-C instance
    /// variable, which objc2 takes only up to 8-byte alignment; a jar holds
    /// a set id of 16-byte alignment, so the observer keeps the store and
    /// derives the jar from it.
    #[test]
    fn a_store_fits_an_objective_c_ivar_and_a_jar_does_not() {
        assert!(std::mem::align_of::<Store>() <= 8);
        assert!(std::mem::align_of::<ro_core::logins::Jar>() > 8);
    }

    #[test]
    fn a_page_in_a_sets_store_is_kept_in_history_with_that_set() {
        use ro_core::logins::Jar;
        let id = LoginSetId::parse(SET).unwrap();
        assert_eq!(jar(Store::Set(id.bytes())), Jar::Set(id));
        assert_eq!(jar(Store::Default), Jar::Main);
        assert_eq!(jar(Store::Private), Jar::Main);
    }
}

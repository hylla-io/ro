//! Clears and lists the website data of one durable `WKWebsiteDataStore`:
//! a profile's own, or one of its sign-in sets', named by the identifier the
//! host admitted. Work's store, another profile's and a private window's are
//! other objects this module never addresses.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSArray, NSDate, NSSet, NSString, NSUUID};
use objc2_web_kit::{
    WKWebsiteDataRecord, WKWebsiteDataStore, WKWebsiteDataTypeCookies, WKWebsiteDataTypeDiskCache,
    WKWebsiteDataTypeFetchCache, WKWebsiteDataTypeFileSystem, WKWebsiteDataTypeIndexedDBDatabases,
    WKWebsiteDataTypeLocalStorage, WKWebsiteDataTypeMemoryCache,
    WKWebsiteDataTypeServiceWorkerRegistrations, WKWebsiteDataTypeSessionStorage,
    WKWebsiteDataTypeWebSQLDatabases,
};
use ro_core::browsing_data::{
    host_is_on_site, EngineDataCompletion, EngineDataFailure, EngineDataKinds, EngineDataReply,
};

use crate::data_kinds::{
    merge_sites, webkit_plan, WebKitDataType, WebKitStep, WEBKIT_CACHE, WEBKIT_SITE_DATA,
};

/// The durable store named by `identifier`, only when WebKit hands back
/// exactly that persistent store.
fn durable_store(identifier: [u8; 16]) -> Option<Retained<WKWebsiteDataStore>> {
    let mtm = MainThreadMarker::new()?;
    // SAFETY: main thread (`mtm`); the retained store outlives these calls.
    let store =
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), mtm) };
    // SAFETY: as above.
    let exact = unsafe {
        store.isPersistent() && store.identifier().map(|value| value.as_bytes()) == Some(identifier)
    };
    exact.then_some(store)
}

fn data_type(kind: WebKitDataType) -> &'static NSString {
    // SAFETY: WebKit defines these constants for the process lifetime.
    unsafe {
        match kind {
            WebKitDataType::Cookies => WKWebsiteDataTypeCookies,
            WebKitDataType::LocalStorage => WKWebsiteDataTypeLocalStorage,
            WebKitDataType::SessionStorage => WKWebsiteDataTypeSessionStorage,
            WebKitDataType::IndexedDb => WKWebsiteDataTypeIndexedDBDatabases,
            WebKitDataType::WebSql => WKWebsiteDataTypeWebSQLDatabases,
            WebKitDataType::ServiceWorkers => WKWebsiteDataTypeServiceWorkerRegistrations,
            WebKitDataType::FetchCache => WKWebsiteDataTypeFetchCache,
            WebKitDataType::FileSystem => WKWebsiteDataTypeFileSystem,
            WebKitDataType::DiskCache => WKWebsiteDataTypeDiskCache,
            WebKitDataType::MemoryCache => WKWebsiteDataTypeMemoryCache,
        }
    }
}

fn data_types(kinds: &[WebKitDataType]) -> Retained<NSSet<NSString>> {
    let names: Vec<&NSString> = kinds.iter().copied().map(data_type).collect();
    NSSet::from_slice(&names)
}

fn finish_once(
    done: &Rc<RefCell<Option<EngineDataCompletion>>>,
    reply: impl FnOnce() -> EngineDataReply,
) {
    if let Some(done) = done.borrow_mut().take() {
        done.finish(reply());
    }
}

/// Removes `kinds` modified at or after `since`, or all of them. Open pages
/// keep running: nothing here reloads or closes a view.
pub(crate) fn clear(
    store: [u8; 16],
    kinds: EngineDataKinds,
    since: Option<i64>,
    done: EngineDataCompletion,
) {
    let plan = webkit_plan(kinds, since);
    if plan.is_empty() {
        done.finish(EngineDataReply::Cleared);
        return;
    }
    let Some(store) = durable_store(store) else {
        done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
        return;
    };
    run(store, plan.into(), Rc::new(RefCell::new(Some(done))));
}

fn run(
    store: Retained<WKWebsiteDataStore>,
    mut steps: VecDeque<WebKitStep>,
    done: Rc<RefCell<Option<EngineDataCompletion>>>,
) {
    let Some(step) = steps.pop_front() else {
        finish_once(&done, || EngineDataReply::Cleared);
        return;
    };
    let next_store = store.clone();
    let steps = Rc::new(RefCell::new(Some(steps)));
    let next_done = done.clone();
    let proceed: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(steps) = steps.borrow_mut().take() {
            run(next_store.clone(), steps, next_done.clone());
        }
    });
    match step {
        WebKitStep::ModifiedSince { types, since } => {
            let date = NSDate::dateWithTimeIntervalSince1970(since as f64);
            let proceed = RcBlock::new(move || proceed());
            // SAFETY: main thread; WebKit copies the block, which owns what it
            // needs, and the set and date are alive for the call.
            unsafe {
                store.removeDataOfTypes_modifiedSince_completionHandler(
                    &data_types(&types),
                    &date,
                    &proceed,
                );
            }
        }
        WebKitStep::WebRecords { types } => {
            remove_records(&store, &types, |name| !name.is_empty(), proceed);
        }
    }
}

fn matching_records<T>(records: impl Iterator<Item = T>, keep: impl Fn(&T) -> bool) -> Vec<T> {
    records.filter(keep).collect()
}

/// Removes `types` from the records of `store` whose name `keep` admits.
fn remove_records(
    store: &Retained<WKWebsiteDataStore>,
    types: &[WebKitDataType],
    keep: impl Fn(&str) -> bool + 'static,
    proceed: Rc<dyn Fn()>,
) {
    remove_records_of(store, data_types(types), keep, proceed);
}

/// Removes the types in `set` from the records of `store` whose name
/// `keep` admits.
fn remove_records_of(
    store: &Retained<WKWebsiteDataStore>,
    set: Retained<NSSet<NSString>>,
    keep: impl Fn(&str) -> bool + 'static,
    proceed: Rc<dyn Fn()>,
) {
    let removal_store = store.clone();
    let removal_set = set.clone();
    let fetched = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
        // SAFETY: WebKit owns the array for the callback's duration.
        let records = unsafe { records.as_ref() };
        let chosen = matching_records(records.iter(), |record| {
            keep(&unsafe { record.displayName() }.to_string())
        });
        if chosen.is_empty() {
            proceed();
            return;
        }
        let chosen = NSArray::from_retained_slice(&chosen);
        let proceed = proceed.clone();
        let removed = RcBlock::new(move || proceed());
        // SAFETY: main thread (WebKit calls back on it); the block, set and
        // array are alive for the call and WebKit copies the block.
        unsafe {
            removal_store.removeDataOfTypes_forDataRecords_completionHandler(
                &removal_set,
                &chosen,
                &removed,
            );
        }
    });
    // SAFETY: main thread; the set and block are alive for the call.
    unsafe { store.fetchDataRecordsOfTypes_completionHandler(&set, &fetched) };
}

/// The hosts the store holds cookies and site data for.
pub(crate) fn sites(store: [u8; 16], done: EngineDataCompletion) {
    let Some(store) = durable_store(store) else {
        done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
        return;
    };
    let done = Rc::new(RefCell::new(Some(done)));
    let fetched = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
        // SAFETY: WebKit owns the array for the callback's duration.
        let records = unsafe { records.as_ref() };
        let cookies = data_type(WebKitDataType::Cookies);
        let raw: Vec<(String, bool, bool)> = records
            .iter()
            .map(|record| {
                // SAFETY: the record is alive for the callback.
                let (name, types) = unsafe { (record.displayName(), record.dataTypes()) };
                let has_cookies = types.containsObject(cookies);
                let has_storage = types.iter().any(|kind| !kind.isEqualToString(cookies));
                (name.to_string(), has_cookies, has_storage)
            })
            .collect();
        let (sites, partial) = merge_sites(raw);
        finish_once(&done, || EngineDataReply::Sites { sites, partial });
    });
    // SAFETY: main thread; the set and block are alive for the call.
    unsafe {
        store.fetchDataRecordsOfTypes_completionHandler(&data_types(&WEBKIT_SITE_DATA), &fetched)
    };
}

/// Whether a record names a web site. WebKit names a record by its site
/// only for http and https origins; an extension's or an applet's own
/// origin has no name, and keeps what it holds.
fn is_web_record(name: &str) -> bool {
    !name.is_empty()
}

/// Forget on quit: removes every data type WebKit names
/// (`allWebsiteDataTypes`, so a type a newer WebKit adds is covered too)
/// from every web site's record, then reads the store back. `Cleared` only
/// when no web site's record of any type is left; `PartlyCleared` when one
/// is (a page still open in the store wrote again). WebKit's own HSTS list
/// and tracking-prevention records have no public type and are not reached.
pub(crate) fn forget(store: [u8; 16], done: EngineDataCompletion) {
    let Some(mtm) = MainThreadMarker::new() else {
        done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
        return;
    };
    let Some(store) = durable_store(store) else {
        done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
        return;
    };
    // SAFETY: main thread (`mtm`); a class method with no other conditions.
    let all = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let done = Rc::new(RefCell::new(Some(done)));
    let check_store = store.clone();
    let check_types = all.clone();
    let verify: Rc<dyn Fn()> = Rc::new(move || {
        let done = done.clone();
        let fetched = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            // SAFETY: WebKit owns the array for the callback's duration.
            let records = unsafe { records.as_ref() };
            let left = records
                .iter()
                // SAFETY: the record is alive for the callback.
                .any(|record| is_web_record(&unsafe { record.displayName() }.to_string()));
            finish_once(&done, || {
                if left {
                    EngineDataReply::PartlyCleared
                } else {
                    EngineDataReply::Cleared
                }
            });
        });
        // SAFETY: main thread (WebKit calls back on it); the set and block
        // are alive for the call.
        unsafe { check_store.fetchDataRecordsOfTypes_completionHandler(&check_types, &fetched) };
    });
    remove_records_of(&store, all, is_web_record, verify);
}

/// Removes cookies, storage and cache for every record on `site`.
pub(crate) fn forget_site(store: [u8; 16], site: String, done: EngineDataCompletion) {
    let Some(store) = durable_store(store) else {
        done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
        return;
    };
    let done = Rc::new(RefCell::new(Some(done)));
    let proceed: Rc<dyn Fn()> = Rc::new(move || finish_once(&done, || EngineDataReply::Cleared));
    let types: Vec<WebKitDataType> = WEBKIT_SITE_DATA.into_iter().chain(WEBKIT_CACHE).collect();
    remove_records(
        &store,
        &types,
        move |name| !name.is_empty() && host_is_on_site(name, &site),
        proceed,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_removal_filters_the_whole_listing_without_truncating_matches() {
        let records = std::iter::repeat_n("", 16_384)
            .chain(std::iter::repeat_n("other.example", 16_384))
            .chain(std::iter::repeat_n("wanted.example", 16_385));
        let chosen = matching_records(records, |name| host_is_on_site(name, "wanted.example"));
        assert_eq!(chosen.len(), 16_385);
        assert!(chosen.iter().all(|name| *name == "wanted.example"));
    }

    #[test]
    fn forget_reaches_every_web_sites_record_and_no_other_origin() {
        let records = ["news.example", "", "bank.example", ""];
        let chosen = matching_records(records.into_iter(), |name| is_web_record(name));
        assert_eq!(chosen, ["news.example", "bank.example"]);
    }

    #[test]
    fn the_profile_store_is_never_the_work_store_or_another_profiles_or_a_sets() {
        use ro_core::ids::{LoginSetId, ProfileId};
        use ro_core::ports::engine::Partition;
        let store = |partition: Partition| partition.store_identifier().unwrap();
        let first = ProfileId::generate();
        let second = ProfileId::generate();
        let set = LoginSetId::generate();
        assert_eq!(store(Partition::Persistent(first)), first.bytes());
        assert_eq!(store(Partition::Jar(first, set)), set.bytes());
        for other in [
            crate::work_website_data::identifier(first),
            crate::work_website_data::identifier(second),
            store(Partition::Persistent(second)),
            store(Partition::Jar(first, set)),
        ] {
            assert_ne!(store(Partition::Persistent(first)), other);
        }
    }

    #[test]
    fn every_data_type_maps_to_its_webkit_constant() {
        let expected = [
            (WebKitDataType::Cookies, "WKWebsiteDataTypeCookies"),
            (
                WebKitDataType::LocalStorage,
                "WKWebsiteDataTypeLocalStorage",
            ),
            (
                WebKitDataType::SessionStorage,
                "WKWebsiteDataTypeSessionStorage",
            ),
            (
                WebKitDataType::IndexedDb,
                "WKWebsiteDataTypeIndexedDBDatabases",
            ),
            (WebKitDataType::WebSql, "WKWebsiteDataTypeWebSQLDatabases"),
            (
                WebKitDataType::ServiceWorkers,
                "WKWebsiteDataTypeServiceWorkerRegistrations",
            ),
            (WebKitDataType::FetchCache, "WKWebsiteDataTypeFetchCache"),
            (WebKitDataType::FileSystem, "WKWebsiteDataTypeFileSystem"),
            (WebKitDataType::DiskCache, "WKWebsiteDataTypeDiskCache"),
            (WebKitDataType::MemoryCache, "WKWebsiteDataTypeMemoryCache"),
        ];
        for (kind, name) in expected {
            assert_eq!(data_type(kind).to_string(), name, "{kind:?}");
        }
    }
}

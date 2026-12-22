//! Forget on quit on iPhone and iPad ([`ro_core::forget`]): the marks
//! file, the wipe at launch before any page of a forgetting room is built,
//! and the wipe started as iOS ends the app.
//!
//! iOS may end ro without notice, and gives an app that ends only a moment,
//! so the launch wipe is what keeps the promise. The wipe started at the end
//! may be cut short; the marks stay, so the next launch wipes again.
//!
//! A wipe takes every data type WebKit names from every web site's record
//! in the store, then reads the store back. A record with no site name (the
//! chrome's own origin, an applet's) keeps what it holds: an applet keeps
//! its data in its own store, which this never reaches.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSArray, NSUUID};
use objc2_web_kit::{WKWebsiteDataRecord, WKWebsiteDataStore};
use ro_core::forget::{Forget, LAUNCH_WAIT};
use tauri::{AppHandle, Manager};

use super::{pages, Shared};
use crate::backend::AppFiles;
use crate::data_store::Store;

thread_local! {
    /// Main thread only, like the page views it gates.
    static FORGET: RefCell<Forget<Store>> = RefCell::new(Forget::default());
}

/// The stores the rooms forget now, as this device knows them.
fn rooms(app: &AppHandle) -> Vec<Store> {
    app.state::<Shared>()
        .library()
        .map(|library| library.forgetting_stores())
        .unwrap_or_default()
}

fn save(files: Option<&AppFiles>, marked: &[Store]) {
    match files.map(|files| files.save_forget(marked)) {
        Some(Ok(())) => {}
        Some(Err(error)) => eprintln!("ro-mobile: forget-on-quit marks not saved: {error}"),
        None => eprintln!("ro-mobile: forget-on-quit marks not saved: no data folder"),
    }
}

fn save_marks(app: &AppHandle, marked: Option<Vec<Store>>) {
    if let Some(marked) = marked {
        save(app.state::<Shared>().files(), &marked);
    }
}

/// At launch, on the main thread, after the rooms are known and before any
/// page is built: wipes every marked store and every store a room forgets.
/// Their pages wait for the answers, at most [`LAUNCH_WAIT`].
pub(crate) fn at_launch(app: &AppHandle, files: &AppFiles) {
    let rooms = rooms(app);
    let marked = files.load_forget();
    let (wipe, marked) = FORGET.with_borrow_mut(|forget| {
        *forget = Forget::new(marked);
        let wipe = forget.launch(&rooms, Instant::now());
        forget.chosen(&rooms);
        (wipe, forget.marked().to_vec())
    });
    save(Some(files), &marked);
    if wipe.is_empty() {
        return;
    }
    for store in wipe {
        let answered = app.clone();
        wipe_store(store, move |wiped| launch_answered(&answered, store, wiped));
    }
    let waiting = app.clone();
    let spawned = std::thread::Builder::new()
        .name("ro-forget-wait".into())
        .spawn(move || {
            std::thread::sleep(LAUNCH_WAIT);
            pages::on_main(&waiting, |app| {
                let expired = FORGET.with_borrow_mut(|forget| {
                    let expired = forget.expired(Instant::now());
                    if expired {
                        forget.stop_waiting();
                    }
                    expired
                });
                if expired {
                    eprintln!("ro-mobile: a launch wipe did not answer in time; its pages open");
                    pages::refresh(app);
                }
            });
        });
    if spawned.is_err() {
        // No timer: the pages wait for the wipes' own answers alone.
        eprintln!("ro-mobile: no timer for the launch wipe");
    }
}

/// A launch wipe answered: its pages may open, and a store no room forgets
/// any more loses its mark once wiped.
fn launch_answered(app: &AppHandle, store: Store, wiped: bool) {
    if !wiped {
        eprintln!("ro-mobile: a launch wipe was not confirmed; its mark stays");
    }
    let rooms = rooms(app);
    let marked = FORGET.with_borrow_mut(|forget| {
        forget
            .launch_wiped(store, wiped, &rooms)
            .then(|| forget.marked().to_vec())
    });
    save_marks(app, marked);
    pages::refresh(app);
}

/// On the main thread, before a page view is built in `store`: false while
/// its launch wipe runs. Otherwise the store is marked on disk first when a
/// room forgets it.
pub(crate) fn may_build(app: &AppHandle, store: Store) -> bool {
    if FORGET.with_borrow(|forget| forget.waits(store, Instant::now())) {
        return false;
    }
    if store == Store::Private {
        return true;
    }
    let rooms = rooms(app);
    let marked = FORGET.with_borrow_mut(|forget| {
        forget
            .before_use(store, &rooms)
            .then(|| forget.marked().to_vec())
    });
    save_marks(app, marked);
    true
}

/// The rooms changed (an edit here, or the Mac's): a store a room now
/// forgets is marked at once.
pub(crate) fn chosen(app: &AppHandle) {
    pages::on_main(app, |app| {
        let rooms = rooms(app);
        let marked = FORGET
            .with_borrow_mut(|forget| forget.chosen(&rooms).then(|| forget.marked().to_vec()));
        save_marks(app, marked);
    });
}

/// The person turned the choice off in a room that uses `store`: it keeps
/// what it holds now, unless another room still forgets it.
pub(crate) fn turned_off(app: &AppHandle, store: Store) {
    pages::on_main(app, move |app| {
        let rooms = rooms(app);
        let marked = FORGET.with_borrow_mut(|forget| {
            forget
                .turned_off(store, &rooms)
                .then(|| forget.marked().to_vec())
        });
        save_marks(app, marked);
    });
}

/// iOS is ending the app: starts a wipe of every marked store. iOS may stop
/// the app before it finishes; the marks stay for the next launch.
pub(crate) fn at_exit() {
    let marked = FORGET.with_borrow(|forget| forget.quit());
    for store in marked {
        wipe_store(store, |_| {});
    }
}

/// The store a page in `store` uses, exactly; None for a private store or a
/// set store WebKit did not hand back as that very one.
fn data_store(store: Store, mtm: MainThreadMarker) -> Option<Retained<WKWebsiteDataStore>> {
    match store {
        // SAFETY: main thread (`mtm`); public WebKit API.
        Store::Default => Some(unsafe { WKWebsiteDataStore::defaultDataStore(mtm) }),
        Store::Set(identifier) => {
            // SAFETY: main thread (`mtm`); public WebKit API since iOS 17,
            // the app's floor.
            let found = unsafe {
                WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(identifier), mtm)
            };
            // SAFETY: as above.
            let exact = unsafe {
                found.isPersistent()
                    && found.identifier().map(|value| value.as_bytes()) == Some(identifier)
            };
            exact.then_some(found)
        }
        Store::Private => None,
    }
}

/// Whether a record names a web site: WebKit names records by site only for
/// http and https origins.
fn is_web_record(record: &WKWebsiteDataRecord) -> bool {
    // SAFETY: the record is alive for the call.
    !unsafe { record.displayName() }.to_string().is_empty()
}

type Done = Rc<RefCell<Option<Box<dyn FnOnce(bool)>>>>;

fn finish(done: &Done, wiped: bool) {
    let taken = done.borrow_mut().take();
    if let Some(done) = taken {
        done(wiped);
    }
}

/// Removes every data type WebKit names from every web site's record of
/// `store`, then reads it back: `done(true)` only when no web site's
/// record is left. Answers on the main thread, once.
fn wipe_store(store: Store, done: impl FnOnce(bool) + 'static) {
    let done: Done = Rc::new(RefCell::new(Some(Box::new(done))));
    let Some(mtm) = MainThreadMarker::new() else {
        finish(&done, false);
        return;
    };
    if store == Store::Private {
        finish(&done, true);
        return;
    }
    let Some(target) = data_store(store, mtm) else {
        finish(&done, false);
        return;
    };
    // SAFETY: main thread (`mtm`); a class method with no other conditions.
    let types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let removal_store = target.clone();
    let removal_types = types.clone();
    let fetched = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
        // SAFETY: WebKit owns the array for the callback's duration.
        let records = unsafe { records.as_ref() };
        let chosen: Vec<Retained<WKWebsiteDataRecord>> = records
            .iter()
            .filter(|record| is_web_record(record))
            .collect();
        let check_store = removal_store.clone();
        let check_types = removal_types.clone();
        let done = done.clone();
        let verify = move || {
            let done = done.clone();
            let checked = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                // SAFETY: as above.
                let records = unsafe { records.as_ref() };
                let left = records.iter().any(|record| is_web_record(&record));
                finish(&done, !left);
            });
            // SAFETY: main thread (WebKit calls back on it); the set and the
            // block are alive for the call, and WebKit copies the block.
            unsafe {
                check_store.fetchDataRecordsOfTypes_completionHandler(&check_types, &checked)
            };
        };
        if chosen.is_empty() {
            verify();
            return;
        }
        let chosen = NSArray::from_retained_slice(&chosen);
        let removed = RcBlock::new(verify);
        // SAFETY: main thread; the set, the array and the block are alive
        // for the call, and WebKit copies the block.
        unsafe {
            removal_store.removeDataOfTypes_forDataRecords_completionHandler(
                &removal_types,
                &chosen,
                &removed,
            );
        }
    });
    // SAFETY: main thread; the set and the block are alive for the call.
    unsafe { target.fetchDataRecordsOfTypes_completionHandler(&types, &fetched) };
}

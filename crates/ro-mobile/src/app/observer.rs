//! Watches one page view: its address, title, load progress and history
//! (key-value observing), and serves its pull-to-refresh control.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::null_mut;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    NSDictionary, NSKeyValueChangeKey, NSKeyValueObservingOptions,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSString,
};
use objc2_ui_kit::{UIControlEvents, UIRefreshControl, UIScrollView};
use tauri::{AppHandle, Manager};
use wry::WryWebView;

use super::{emit_state, Shared};
use crate::model::PageState;
use crate::pencil_event::PENCIL_TEST_URL;

/// The WKWebView properties the chrome shows.
const KEYS: [&str; 6] = [
    "title",
    "URL",
    "loading",
    "estimatedProgress",
    "canGoBack",
    "canGoForward",
];

/// Longest title or address taken from a page, in UTF-16 units.
const MAX_PAGE_TEXT: usize = 8 * 1024;

pub(crate) struct ObserverIvars {
    app: AppHandle,
    id: String,
    private: bool,
    /// The store the page's view was built with, whose sign-ins its visits
    /// are kept with; a view whose store changes is built again, with a new
    /// observer. Kept as the store, not as its `Jar`: a jar holds a 16-byte
    /// aligned id, and objc2 refuses ivars aligned past 8 (see below).
    store: crate::data_store::Store,
    web: Retained<WryWebView>,
    refresh: RefCell<Option<Retained<UIRefreshControl>>>,
    /// The address last recorded in history, whose title may still change.
    recorded: RefCell<Option<String>>,
    /// A tab restored at launch reloads its page; that is not a new visit.
    skip_next_record: Cell<bool>,
}

// objc2 registers a class's ivars only when they are aligned to at most 8
// bytes; past that it panics as the class is first used, as the first page
// view is made, and the release build aborts. Checked here, when it builds.
const _: () = assert!(
    std::mem::align_of::<ObserverIvars>() <= 8,
    "objc2 refuses ivars aligned past 8 bytes"
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZephiumPageObserver"]
    #[ivars = ObserverIvars]
    pub(crate) struct PageObserver;

    impl PageObserver {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _key_path: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            self.changed();
        }

        #[unsafe(method(refresh:))]
        fn refresh(&self, _sender: Option<&AnyObject>) {
            // SAFETY: a WKWebView method on the main thread (this class is
            // main-thread only); the navigation it returns is not needed.
            let _ = unsafe { self.ivars().web.reload() };
        }
    }

    unsafe impl NSObjectProtocol for PageObserver {}
);

fn bounded(text: Option<Retained<NSString>>) -> Option<String> {
    let text = text?;
    (text.length() <= MAX_PAGE_TEXT).then(|| text.to_string())
}

impl PageObserver {
    pub(crate) fn new(
        mtm: MainThreadMarker,
        app: AppHandle,
        id: String,
        private: bool,
        restored: bool,
        store: crate::data_store::Store,
        web: Retained<WryWebView>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ObserverIvars {
            app,
            id,
            private,
            store,
            web,
            refresh: RefCell::new(None),
            recorded: RefCell::new(None),
            skip_next_record: Cell::new(restored),
        });
        // SAFETY: NSObject's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        for key in KEYS {
            // SAFETY: the observer outlives its registration: `Drop`
            // removes it before the observer (which holds the view) goes.
            unsafe {
                this.ivars().web.addObserver_forKeyPath_options_context(
                    &this,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::New,
                    null_mut(),
                );
            }
        }
        this.add_refresh_control(mtm);
        this
    }

    fn add_refresh_control(&self, mtm: MainThreadMarker) {
        let control = UIRefreshControl::new(mtm);
        // SAFETY: `refresh:` is a method of this class taking the sender;
        // UIKit keeps the target weak, and the control lives no longer than
        // this observer (both go with the page).
        unsafe {
            control.addTarget_action_forControlEvents(
                Some(self),
                sel!(refresh:),
                UIControlEvents::ValueChanged,
            );
        }
        // SAFETY: `scrollView` of a live WKWebView, on the main thread.
        let scroll: Retained<UIScrollView> = unsafe { msg_send![&*self.ivars().web, scrollView] };
        scroll.setRefreshControl(Some(&control));
        *self.ivars().refresh.borrow_mut() = Some(control);
    }

    /// What the page view shows now.
    fn page_state(&self) -> PageState {
        let web = &self.ivars().web;
        // SAFETY: property getters of a live WKWebView, on the main thread.
        unsafe {
            PageState {
                url: web.URL().and_then(|url| bounded(url.absoluteString())),
                title: bounded(web.title()).unwrap_or_default(),
                loading: web.isLoading(),
                progress: web.estimatedProgress(),
                can_go_back: web.canGoBack(),
                can_go_forward: web.canGoForward(),
            }
        }
    }

    fn changed(&self) {
        let ivars = self.ivars();
        let page = self.page_state();
        if !page.loading {
            if let Some(control) = ivars.refresh.borrow().as_ref() {
                if control.isRefreshing() {
                    control.endRefreshing();
                }
            }
        }
        let title_settled = !page.title.is_empty() && !ivars.private;
        let amend = title_settled
            .then(|| ivars.recorded.borrow().clone())
            .flatten()
            .filter(|url| page.url.as_deref() == Some(url.as_str()))
            .map(|url| (url, page.title.clone()));
        let changed = ivars
            .app
            .state::<Shared>()
            .model()
            .apply_page(&ivars.id, page);
        if changed {
            emit_state(&ivars.app);
            if let Some((url, title)) = amend {
                if let Some(backend) = ivars.app.state::<Shared>().backend() {
                    let jar = crate::data_store::jar(ivars.store);
                    tauri::async_runtime::spawn_blocking(move || {
                        backend.amend_title(&url, &title, jar)
                    });
                }
            }
        }
    }

    /// The page finished loading `url`: keep it in history, unless private
    /// or the app's own test page.
    pub(crate) fn loaded(&self, url: &str) {
        let ivars = self.ivars();
        if ivars.private || ivars.skip_next_record.replace(false) || url == PENCIL_TEST_URL {
            return;
        }
        let Some(backend) = ivars.app.state::<Shared>().backend() else {
            return;
        };
        let title = self.page_state().title;
        backend.record_visit(url, &title, crate::data_store::jar(ivars.store));
        *ivars.recorded.borrow_mut() = Some(url.to_owned());
    }
}

impl Drop for PageObserver {
    fn drop(&mut self) {
        let web = &self.ivars().web;
        for key in KEYS {
            // SAFETY: each key was registered by `new`, with this observer.
            unsafe { web.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
    }
}

//! When the person's finger last left each page view. A pairing link in a
//! page asks only right after a real touch (`crate::page_link`): WebKit
//! names a script's `a.click()` a link activation too, and only UIKit sees
//! real touches. The recognizer here only watches: it recognizes nothing,
//! cancels and delays no touch, and never stops another recognizer.
//! Everything here runs on the main thread.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::NSObjectProtocol;
use objc2_ui_kit::{UIGestureRecognizer, UIView};

use super::pencil::uptime;

/// `UIGestureRecognizerStateFailed` (UIGestureRecognizer.h).
const STATE_FAILED: isize = 5;

thread_local! {
    /// Each tab's last touch end, in seconds since boot.
    static ENDED: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
}

pub(crate) struct WatchIvars {
    id: String,
}

define_class!(
    #[unsafe(super(UIGestureRecognizer, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZephiumPageTouchWatch"]
    #[ivars = WatchIvars]
    /// Notes when a touch on one page view ends; recognizes nothing.
    pub(crate) struct TouchWatch;

    impl TouchWatch {
        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &AnyObject, event: &AnyObject) {
            // SAFETY: UIGestureRecognizerSubclass.h: subclasses call super.
            unsafe {
                let () = msg_send![super(self), touchesEnded: touches, withEvent: event];
            }
            let id = self.ivars().id.clone();
            let now = uptime();
            ENDED.with_borrow_mut(|ended| ended.insert(id, now));
            self.fail();
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &AnyObject, event: &AnyObject) {
            // SAFETY: as above.
            unsafe {
                let () = msg_send![super(self), touchesCancelled: touches, withEvent: event];
            }
            self.fail();
        }

        #[unsafe(method(canPreventGestureRecognizer:))]
        fn can_prevent(&self, _other: &AnyObject) -> Bool {
            Bool::NO
        }

        #[unsafe(method(canBePreventedByGestureRecognizer:))]
        fn can_be_prevented(&self, _other: &AnyObject) -> Bool {
            Bool::NO
        }
    }

    unsafe impl NSObjectProtocol for TouchWatch {}
);

impl TouchWatch {
    fn new(mtm: MainThreadMarker, id: &str) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WatchIvars { id: id.to_owned() });
        // SAFETY: UIGestureRecognizer `init` (UIGestureRecognizer.h), no
        // target or action.
        unsafe { msg_send![super(this), init] }
    }

    /// Never recognized: fail, so UIKit resets it for the next touch
    /// without ever cancelling a page touch.
    fn fail(&self) {
        // SAFETY: `setState:` is the subclass setter of
        // UIGestureRecognizerSubclass.h, on the main thread.
        unsafe {
            let () = msg_send![self, setState: STATE_FAILED];
        }
    }
}

/// Starts watching touches on tab `id`'s page view. Once, when it is made.
pub(crate) fn attach(mtm: MainThreadMarker, id: &str, page: &UIView) {
    let watch = TouchWatch::new(mtm, id);
    let recognizer: &UIGestureRecognizer = &watch;
    recognizer.setCancelsTouchesInView(false);
    recognizer.setDelaysTouchesBegan(false);
    recognizer.setDelaysTouchesEnded(false);
    // The view keeps its recognizers.
    page.addGestureRecognizer(recognizer);
}

/// How many seconds ago a touch on tab `id`'s page view ended, if one did.
pub(crate) fn ended_secs_ago(id: &str) -> Option<f64> {
    let ended = ENDED.with_borrow(|ended| ended.get(id).copied())?;
    Some(uptime() - ended)
}

/// Tab `id` closed.
pub(crate) fn detach(id: &str) {
    ENDED.with_borrow_mut(|ended| ended.remove(id));
}

/// VoiceOver or Switch Control is on: links are activated with no touch.
pub(crate) fn assistive() -> bool {
    objc2_ui_kit::UIAccessibilityIsVoiceOverRunning()
        || objc2_ui_kit::UIAccessibilityIsSwitchControlRunning()
}

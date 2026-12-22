//! The next-field helper. After the person picks a login in the Passwords
//! panel for a user name field, ro moves focus to the password field of the
//! same form and opens the panel there, so the person only picks again.
//!
//! The panel fills only the field in focus, and no public macOS API gives a
//! browser other than Safari a saved login, so one pick cannot fill both
//! fields: the helper shortens the walk and nothing more. It never submits a
//! form and never reads a field's value. Which field is which comes from
//! [`ro_core::form`], fed by a description of the form the page side
//! (`autofill_next.js`) builds in the AutoFill world of the top document.
//!
//! How ro learns that the panel filled the field: the page side watches the
//! field ro opened the panel on. Text that arrives there with no key press,
//! press, paste, drop or input method before it came from the panel, which
//! inserts the text it was given; the page side then says "filled" once the
//! page has the keyboard back. It learns that from the `input` event alone,
//! never from the text.
//!
//! The helper moves focus only when the person has done nothing since: no
//! key (Escape included), no click, no focus elsewhere; only to a field of
//! the same form in the top document that a person can see and change; only
//! while the view still shows the same origin and has the keyboard; and only
//! on a page that is encrypted, since only the encrypted path arms it. It
//! reopens the panel through the same call as the chip and Edit > AutoFill
//! Password (`autofill::show_passwords`, private AppKit, Mac only); Escape
//! closes that panel and leaves focus where it is. A setting turns it off
//! (`ro_core::preferences::AUTOFILL_NEXT_FIELD_KEY`).
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass as _, MainThreadOnly};
use objc2_foundation::{MainThreadMarker, NSError, NSObjectProtocol, NSString};
use objc2_web_kit::{
    WKContentWorld, WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
};
use ro_core::form::{classify, next_field, FieldKind, Form};

use super::autofill_chip::Origin;

/// The name the page side posts to, in the AutoFill world only.
pub(crate) const HANDLER: &str = "roAutofillNext";
/// The page side, alone in its own function scope.
const SCRIPT: &str = concat!("(() => {\n", include_str!("autofill_next.js"), "})();\n");
/// Asks the page side to describe the form around the focused field.
const DESCRIBE: &str = "globalThis.__roAutofillNext?.describe() ?? \"\"";
/// A message body longer than this is not read.
const MAX_BODY_UTF16: usize = 32;

/// The field to move to after the person filled the focused field of a
/// description: `(token, index)`. The Passwords panel fills sign-ins only,
/// so only a user name leads on, and only to its current password.
pub(crate) fn plan(report: &str) -> Option<(u32, usize)> {
    let (token, json) = report.split_once(' ')?;
    let token: u32 = token.parse().ok()?;
    let form = Form::from_json(json)?;
    let filled = form.focused?;
    let kinds = classify(&form);
    let next = next_field(&form, &kinds, filled)?;
    (kinds[filled] == FieldKind::Username && kinds[next] == FieldKind::CurrentPassword)
        .then_some((token, next))
}

/// The jump the helper waits to make.
#[derive(Debug, PartialEq, Eq)]
struct Pending {
    token: u32,
    next: usize,
    origin: Origin,
}

/// What the helper knows between opening the panel and the fill.
#[derive(Debug, Default)]
pub(crate) struct Helper {
    pending: Option<Pending>,
}

impl Helper {
    /// The panel opened; ro has not heard from the page yet.
    pub(crate) fn opened(&mut self) {
        self.pending = None;
    }

    /// The page side's description, for a page of `origin`.
    pub(crate) fn described(&mut self, report: &str, origin: Option<Origin>) {
        self.pending = plan(report)
            .zip(origin)
            .map(|((token, next), origin)| Pending {
                token,
                next,
                origin,
            });
    }

    /// The page side says the field was filled. Some `(token, index)` when
    /// focus may move: the helper is on, the view still shows the origin the
    /// form was described in and has the keyboard. A body that is not for
    /// the field waited on, or an origin that changed, ends the wait; a view
    /// without the keyboard yet keeps it, as the page side says it again
    /// when the keyboard comes back.
    pub(crate) fn filled(
        &mut self,
        body: &str,
        current: Option<&Origin>,
        enabled: bool,
        ready: bool,
    ) -> Option<(u32, usize)> {
        let pending = self.pending.take()?;
        let token: Option<u32> = body
            .strip_prefix("filled ")
            .and_then(|token| token.parse().ok());
        if !enabled || token != Some(pending.token) || current != Some(&pending.origin) {
            return None;
        }
        if !ready {
            self.pending = Some(pending);
            return None;
        }
        Some((pending.token, pending.next))
    }
}

struct HandlerIvars {
    page: Weak<WKWebView>,
    world: Retained<WKContentWorld>,
    helper: RefCell<Helper>,
}

define_class!(
    // SAFETY: `define_class!` fixes `NSObject` as the superclass; the class
    // adds no `Drop` and keeps its state in ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RoAutofillNextHandler"]
    #[ivars = HandlerIvars]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKScriptMessageHandler for Handler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // Never unwind through WebKit's Objective-C frame.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| self.received(message)));
        }
    }
);

impl Handler {
    fn received(&self, message: &WKScriptMessage) {
        let ivars = self.ivars();
        let Some(page) = ivars.page.load() else {
            return;
        };
        let Some(body) = admit(&page, &ivars.world, message) else {
            return;
        };
        let current = super::autofill_chip::current_origin(&page);
        let ready = super::autofill::typing_here(&page);
        let jump = ivars.helper.borrow_mut().filled(
            &body,
            current.as_ref(),
            crate::autofill_next_field(),
            ready,
        );
        if let Some((token, next)) = jump {
            self.jump(&page, token, next);
        }
    }

    /// Asks the page side to move focus, then opens the panel on the field
    /// that has it, if the page still has the keyboard.
    fn jump(&self, page: &WKWebView, token: u32, next: usize) {
        let handler = Weak::from(self);
        let callback = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let moved = error.is_null()
                // SAFETY: WebKit keeps the result alive for the callback.
                && unsafe { value.as_ref() }
                    .and_then(AnyObject::downcast_ref::<NSString>)
                    .is_some_and(|answer| answer.to_string() == "yes");
            let Some(page) = handler
                .load()
                .and_then(|handler| handler.ivars().page.load())
            else {
                return;
            };
            if moved && !super::autofill::show_passwords(&page) {
                eprintln!("engine: AutoFill could not reopen on the next field");
            }
        });
        let script = format!("globalThis.__roAutofillNext?.jump({token}, {next}) ?? \"no\"");
        // SAFETY: a main-thread call on a live view, with the AutoFill world;
        // no frame means the top document; WebKit copies the block.
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(&script),
                None,
                &self.ivars().world,
                Some(&callback),
            );
        }
    }

    fn described(&self, report: &str) {
        let Some(page) = self.ivars().page.load() else {
            return;
        };
        let origin = super::autofill_chip::current_origin(&page);
        self.ivars().helper.borrow_mut().described(report, origin);
    }
}

/// The body of `message` when it came from the page side in `page`'s top
/// document, in the AutoFill world.
fn admit(page: &WKWebView, world: &WKContentWorld, message: &WKScriptMessage) -> Option<String> {
    // SAFETY: WebKit delivers the message on the main thread and keeps it
    // alive for this call; every accessor returns retained objects.
    let (sent_in, frame, view, body) = unsafe {
        (
            message.world(),
            message.frameInfo(),
            message.webView(),
            message.body(),
        )
    };
    if !std::ptr::eq(&*sent_in, world) || view.is_none_or(|view| !std::ptr::eq(&*view, page)) {
        return None;
    }
    // SAFETY: as above.
    if !unsafe { frame.isMainFrame() } {
        return None;
    }
    body.downcast::<NSString>()
        .ok()
        .filter(|body| body.length() <= MAX_BODY_UTF16)
        .map(|body| body.to_string())
}

/// One view's helper: its page side and handler in the AutoFill world.
/// Dropping it removes the handler; WebKit cannot remove one script, so the
/// page side stays with the view and finds no handler.
pub(crate) struct AutofillNext {
    controller: Retained<WKUserContentController>,
    world: Retained<WKContentWorld>,
    handler: Retained<Handler>,
}

impl AutofillNext {
    /// Adds the page side to the top document of every later page of
    /// `page`. None before macOS 27, where no world may drive AutoFill.
    pub(crate) fn install(page: &WKWebView) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let world = super::autofill::autofill_world()?;
        // SAFETY: a main-thread WebKit call on a live view.
        let controller = unsafe { page.configuration().userContentController() };
        let handler = Handler::alloc(mtm).set_ivars(HandlerIvars {
            page: Weak::from(page),
            world: world.clone(),
            helper: RefCell::new(Helper::default()),
        });
        // SAFETY: a freshly allocated instance with its ivars set.
        let handler: Retained<Handler> = unsafe { msg_send![super(handler), init] };
        objc2::exception::catch(AssertUnwindSafe(|| {
            // SAFETY: main-thread WebKit calls on a live controller; the
            // handler is added before the script that posts to it.
            unsafe {
                controller.addScriptMessageHandler_contentWorld_name(
                    ProtocolObject::from_ref(&*handler),
                    &world,
                    &NSString::from_str(HANDLER),
                );
            }
        }))
        .ok()?;
        super::autofill::add_script(page, &world, SCRIPT, true);
        Some(Self {
            controller,
            world,
            handler,
        })
    }

    /// The panel just opened on the focused field of `page`: the helper
    /// learns which field comes next, if the setting is on.
    pub(crate) fn opened(&self, page: &WKWebView) {
        self.handler.ivars().helper.borrow_mut().opened();
        if !crate::autofill_next_field() {
            return;
        }
        let handler = Weak::from(&*self.handler);
        let callback = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            if !error.is_null() {
                return;
            }
            // SAFETY: WebKit keeps the result alive for the callback.
            let report = unsafe { value.as_ref() }
                .and_then(AnyObject::downcast_ref::<NSString>)
                .map(|report| report.to_string());
            if let (Some(handler), Some(report)) = (handler.load(), report) {
                handler.described(&report);
            }
        });
        // SAFETY: a main-thread call on a live view, with the AutoFill world;
        // no frame means the top document; WebKit copies the block.
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(DESCRIBE),
                None,
                &self.world,
                Some(&callback),
            );
        }
    }
}

impl Drop for AutofillNext {
    fn drop(&mut self) {
        let _ = objc2::exception::catch(AssertUnwindSafe(|| {
            // SAFETY: a main-thread WebKit call on a live controller.
            unsafe {
                self.controller
                    .removeScriptMessageHandlerForName_contentWorld(
                        &NSString::from_str(HANDLER),
                        &self.world,
                    );
            }
        }));
    }
}

#[cfg(test)]
mod tests;

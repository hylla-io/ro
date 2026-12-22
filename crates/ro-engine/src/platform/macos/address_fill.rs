//! Filling a form with an address the person keeps: a chip beside a focused
//! name, address, email or phone field of the top document, and Edit > Fill
//! Address…, each opening a menu of the addresses the page's room offers.
//! The person picks one and ro fills every matching field of that form at
//! once.
//!
//! Nothing reaches the page before the pick. The page side
//! (`address_fill.js`) runs in the AutoFill world, where page script can
//! neither see it nor post to its handler; it tells ro only where a field
//! sits, and describes the form only when ro asks, never with a value. The
//! chip and the menu are native, outside the page: a page cannot tell
//! whether the person keeps any address, which one, or whether a chip shows.
//! Only after a pick does ro read the address (a typed one from the address
//! book, a contact's from Contacts at that moment) and hand the page side
//! the text for each field [`ro_core::addresses::plan`] names: fields of the
//! focused field's own form in the top document, that a person can see and
//! change, read as a name, address, email or phone field. Never a hidden
//! field, another frame's, a password or a card field.
//!
//! Which addresses a page is offered follows its room
//! ([`ro_core::addresses::offers`]); a strict room offers none until the
//! person chooses one for it. Only encrypted pages (https) are offered an
//! address, and never a private window, where nothing of this is installed.
//! The chip follows the passwords chip's rules: it shows only after the
//! person's own press or Tab, a click in its first moments opens nothing,
//! and it never takes the keyboard. Edit > Fill Address… is the keyboard's
//! way to the same menu.
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::cell::{Cell, RefCell};
use std::panic::AssertUnwindSafe;
use std::time::Instant;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass as _, MainThreadOnly};
use objc2_app_kit::{NSButton, NSControlSize, NSMenu, NSMenuItem, NSWindowOrderingMode};
use objc2_foundation::{MainThreadMarker, NSError, NSObjectProtocol, NSPoint, NSString};
use objc2_web_kit::{
    WKContentWorld, WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
};
use ro_core::addresses::{self, AddressBook, Card, Source};
use ro_core::form::{classify, FieldKind, Form};

use super::autofill_chip::{parse, place, Chip, Click, FieldBox, Origin, Report, Size};

/// The name the page side posts to, in the AutoFill world only.
pub(crate) const HANDLER: &str = "roAddressFill";
/// The page side, alone in its own function scope.
const SCRIPT: &str = concat!("(() => {\n", include_str!("address_fill.js"), "})();\n");
/// Asks the page side to describe the form around the focused field.
const DESCRIBE: &str = "globalThis.__roAddressFill?.describe() ?? \"\"";
/// A message body longer than this is not read.
const MAX_BODY_UTF16: usize = 128;
/// A description longer than this is not read.
const MAX_REPORT: usize = 512 * 1024;

/// A form the page side described, around a field an address can fill.
#[derive(Debug)]
pub(crate) struct Described {
    pub(crate) token: u32,
    pub(crate) form: Form,
    pub(crate) kinds: Vec<FieldKind>,
    /// The focused field's box in the viewport, in CSS pixels.
    pub(crate) field: FieldBox,
}

/// Reads the page side's description. None when it is not one, or its
/// focused field is not one an address fills.
pub(crate) fn read(report: &str) -> Option<Described> {
    if report.len() > MAX_REPORT {
        return None;
    }
    let (token, json) = report.split_once(' ')?;
    let token: u32 = token.parse().ok()?;
    let form = Form::from_json(json)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let numbers: Vec<f64> = value
        .get("box")?
        .as_array()?
        .iter()
        .map(|number| number.as_f64().filter(|n| n.is_finite() && n.abs() <= 1e6))
        .collect::<Option<_>>()?;
    let [x, y, width, height] = numbers[..] else {
        return None;
    };
    if width < 0.0 || height < 0.0 {
        return None;
    }
    let kinds = classify(&form);
    addresses::can_fill(&form, &kinds).then_some(Described {
        token,
        form,
        kinds,
        field: FieldBox {
            x,
            y,
            width,
            height,
        },
    })
}

/// One row of the menu: the identity it fills with, and its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) id: String,
    pub(crate) title: String,
}

/// The menu's rows for a page in `room`: the room's first, marked
/// `mark`, then the others. None when filling is off.
pub(crate) fn entries(
    book: &AddressBook,
    room: Option<&str>,
    strict: bool,
    offered: bool,
    mark: &str,
) -> Vec<Entry> {
    if !offered {
        return Vec::new();
    }
    addresses::offers(book, room, strict)
        .into_iter()
        .map(|offer| Entry {
            id: offer.identity.id.clone(),
            title: if offer.first {
                format!("{} ({mark})", offer.identity.label)
            } else {
                offer.identity.label.clone()
            },
        })
        .collect()
}

/// The text of the identity `id`, read now: a typed one from the book,
/// a contact's from Contacts. None when it is gone, Contacts may not be
/// read, or it holds nothing to fill.
fn card_of(book: &AddressBook, id: &str) -> Option<Card> {
    let card = match &book.get(id)?.source {
        Source::Typed { card } => card.as_ref().clone(),
        Source::Me => super::contacts::me()?,
        Source::Contact { contact } => super::contacts::contact(contact)?,
    };
    (!card.is_empty()).then_some(card)
}

/// The page's origin, when it is an encrypted web page.
fn secure_origin(page: &WKWebView) -> Option<Origin> {
    // SAFETY: a main-thread read of a live view.
    let address = unsafe { page.URL().and_then(|url| url.absoluteString()) }?.to_string();
    address
        .starts_with("https://")
        .then(|| Origin::of_address(&address))
        .flatten()
}

/// The script that fills the described form with `plan`.
fn fill_script(token: u32, plan: &[addresses::Fill]) -> Option<String> {
    let plan = serde_json::to_string(plan).ok()?;
    Some(format!(
        "globalThis.__roAddressFill?.fill({token}, {plan}) ?? 0"
    ))
}

struct HandlerIvars {
    page: Weak<WKWebView>,
    world: Retained<WKContentWorld>,
    chip: RefCell<Chip>,
    button: RefCell<Option<Retained<NSButton>>>,
    /// Counts each question about a focused field, so a late answer for an
    /// earlier one is dropped.
    asked: Cell<u32>,
    /// Whether the field in focus can be filled: None until known.
    eligible: Cell<Option<bool>>,
    last_box: Cell<Option<FieldBox>>,
    room: RefCell<Option<String>>,
    strict: Cell<bool>,
    on_open: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: `define_class!` fixes `NSObject` as the superclass; the class
    // adds no `Drop` and keeps its state in ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RoAddressFillHandler"]
    #[ivars = HandlerIvars]
    struct Handler;

    impl Handler {
        #[unsafe(method(fillAddress:))]
        fn fill_address(&self, _sender: Option<&AnyObject>) {
            // Never unwind through AppKit's Objective-C frame.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| self.clicked()));
        }
    }

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKScriptMessageHandler for Handler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // Never unwind through WebKit's Objective-C frame.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| self.received(message)));
        }
    }
);

define_class!(
    // SAFETY: as above.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RoAddressMenuTarget"]
    #[ivars = Cell<Option<usize>>]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(chooseAddress:))]
        fn choose(&self, item: &NSMenuItem) {
            if item.isEnabled() {
                self.ivars().set(usize::try_from(item.tag()).ok());
            }
        }
    }
);

impl Handler {
    fn received(&self, message: &WKScriptMessage) {
        let ivars = self.ivars();
        let Some(page) = ivars.page.load() else {
            return;
        };
        let Some(report) = admit(&page, &ivars.world, message) else {
            return;
        };
        match report {
            Report::Show(field) if crate::address_offer() => {
                ivars.last_box.set(Some(field));
                match ivars.eligible.get() {
                    Some(true) => self.show_at(&page, field),
                    Some(false) => {}
                    None => {
                        // Asked once per focus: no again until it is known.
                        ivars.eligible.set(Some(false));
                        self.ask(&page);
                    }
                }
            }
            _ => {
                ivars.eligible.set(None);
                ivars.last_box.set(None);
                ivars.asked.set(ivars.asked.get().wrapping_add(1));
                ivars
                    .chip
                    .borrow_mut()
                    .report(Report::Hide, None, false, Instant::now());
                self.hide();
            }
        }
    }

    /// The menu's rows for this page now.
    fn entries(&self) -> Vec<Entry> {
        let ivars = self.ivars();
        let book = crate::address_book();
        let room = ivars.room.borrow();
        entries(
            &book,
            room.as_deref(),
            ivars.strict.get(),
            crate::address_offer(),
            &crate::address_text().first,
        )
    }

    /// Asks the page side whether the focused field is one to fill; the chip
    /// shows only if it is, on an encrypted page whose room offers an
    /// address.
    fn ask(&self, page: &WKWebView) {
        let serial = self.ivars().asked.get().wrapping_add(1);
        self.ivars().asked.set(serial);
        let handler = Weak::from(self);
        self.describe(page, move |report| {
            let Some(handler) = handler.load() else {
                return;
            };
            let ivars = handler.ivars();
            let Some(page) = ivars.page.load() else {
                return;
            };
            if ivars.asked.get() != serial {
                return;
            }
            let fits = report.as_deref().and_then(read).is_some_and(|described| {
                let current = secure_origin(&page);
                current.is_some() && Origin::of_address(&described.form.origin) == current
            });
            let ok = fits && !handler.entries().is_empty();
            ivars.eligible.set(Some(ok));
            if let (true, Some(field)) = (ok, ivars.last_box.get()) {
                handler.show_at(&page, field);
            }
        });
    }

    fn describe(&self, page: &WKWebView, then: impl Fn(Option<String>) + 'static) {
        let callback = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let report = if error.is_null() {
                // SAFETY: WebKit keeps the result alive for the callback.
                unsafe { value.as_ref() }
                    .and_then(AnyObject::downcast_ref::<NSString>)
                    .map(|report| report.to_string())
            } else {
                None
            };
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| then(report)));
        });
        // SAFETY: a main-thread call on a live view, with the AutoFill world;
        // no frame means the top document; WebKit copies the block.
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(DESCRIBE),
                None,
                &self.ivars().world,
                Some(&callback),
            );
        }
    }

    /// True when the chip may show or act: the page has the keyboard at the
    /// size it is laid out for.
    fn ready(&self, page: &WKWebView) -> bool {
        // SAFETY: a main-thread read of a live view.
        let magnified = unsafe { page.magnification() } != 1.0;
        !magnified && super::autofill::typing_here(page)
    }

    fn show_at(&self, page: &WKWebView, field: FieldBox) {
        let ready = self.ready(page);
        let shown = self.ivars().chip.borrow_mut().report(
            Report::Show(field),
            secure_origin(page),
            ready,
            Instant::now(),
        );
        let Some(field) = shown else {
            return self.hide();
        };
        let Some(button) = self.button(page) else {
            return self.hide();
        };
        let chip = button.frame().size;
        let view = page.bounds().size;
        // SAFETY: a main-thread read of a live view.
        let zoom = unsafe { page.pageZoom() };
        let spot = place(
            field,
            zoom,
            Size {
                width: view.width,
                height: view.height,
            },
            Size {
                width: chip.width,
                height: chip.height,
            },
            page.isFlipped(),
        );
        let Some((x, y)) = spot else {
            return self.hide();
        };
        button.setFrameOrigin(NSPoint::new(x, y));
        page.addSubview_positioned_relativeTo(&button, NSWindowOrderingMode::Above, None);
        button.setHidden(false);
    }

    fn button(&self, page: &WKWebView) -> Option<Retained<NSButton>> {
        let mut slot = self.ivars().button.borrow_mut();
        if let Some(button) = slot.as_ref() {
            return Some(button.clone());
        }
        let mtm = MainThreadMarker::new()?;
        let text = crate::address_text();
        let target: &AnyObject = self;
        // SAFETY: `self` answers `fillAddress:`; a button does not retain its
        // target, and the button is removed before `self` goes.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(&text.chip),
                Some(target),
                Some(sel!(fillAddress:)),
                mtm,
            )
        };
        // Typing stays with the field: a click never moves the keyboard here.
        button.setRefusesFirstResponder(true);
        button.setControlSize(NSControlSize::Small);
        button.sizeToFit();
        button.setToolTip(Some(&NSString::from_str(&text.help)));
        button.setHidden(true);
        page.addSubview(&button);
        *slot = Some(button.clone());
        Some(button)
    }

    fn hide(&self) {
        self.ivars().chip.borrow_mut().hide();
        if let Some(button) = self.ivars().button.borrow().as_ref() {
            button.setHidden(true);
        }
    }

    fn clicked(&self) {
        let ivars = self.ivars();
        let Some(page) = ivars.page.load() else {
            return;
        };
        let current = secure_origin(&page);
        let ready = self.ready(&page);
        let click = ivars
            .chip
            .borrow_mut()
            .click(current.as_ref(), ready, Instant::now());
        self.hide();
        if let Click::Fill(_) = click {
            (ivars.on_open)();
        }
    }

    /// Describes the form again and pops the menu up at the focused field.
    fn open(&self, page: &WKWebView) {
        if !super::autofill::typing_here(page) || secure_origin(page).is_none() {
            return;
        }
        if self.entries().is_empty() {
            beep();
            return;
        }
        let handler = Weak::from(self);
        self.describe(page, move |report| {
            let Some(handler) = handler.load() else {
                return;
            };
            let Some(page) = handler.ivars().page.load() else {
                return;
            };
            let Some(described) = report.as_deref().and_then(read) else {
                beep();
                return;
            };
            let Some(origin) = secure_origin(&page).filter(|current| {
                Origin::of_address(&described.form.origin).as_ref() == Some(current)
            }) else {
                return;
            };
            handler.menu(page, described, origin);
        });
    }

    /// Pops up the menu after the callback returns: the menu tracks in a run
    /// loop of its own.
    fn menu(&self, page: Retained<WKWebView>, described: Described, origin: Origin) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let rows = self.entries();
        if rows.is_empty() {
            return;
        }
        let bound =
            dispatch2::MainThreadBound::new((page, Weak::from(self), described, origin, rows), mtm);
        dispatch2::DispatchQueue::main().exec_async(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let (page, handler, described, origin, rows) = bound.into_inner(mtm);
            let Some(handler) = handler.load() else {
                return;
            };
            if page.window().is_none() {
                return;
            }
            let target = MenuTarget::alloc(mtm).set_ivars(Cell::new(None));
            // SAFETY: allocated on the main thread with its ivars set.
            let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };
            let menu = NSMenu::new(mtm);
            menu.setAutoenablesItems(false);
            let title = NSMenuItem::new(mtm);
            title.setTitle(&NSString::from_str(&crate::address_text().menu_title));
            title.setEnabled(false);
            menu.addItem(&title);
            for (index, row) in rows.iter().enumerate() {
                // SAFETY: the selector takes the NSMenuItem sender; the target
                // stays retained until AppKit finishes tracking.
                let item = unsafe {
                    let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(&row.title),
                        Some(sel!(chooseAddress:)),
                        objc2_foundation::ns_string!(""),
                    );
                    item.setTarget(Some(&target));
                    item
                };
                item.setTag(index as isize);
                menu.addItem(&item);
            }
            // SAFETY: a main-thread read of a live view.
            let zoom = unsafe { page.pageZoom() };
            let field = described.field;
            let x = (field.x * zoom).max(0.0);
            let bottom = (field.y + field.height) * zoom;
            let y = if page.isFlipped() {
                bottom
            } else {
                page.bounds().size.height - bottom
            };
            menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x, y), Some(&page));
            if let Some(row) = target.ivars().get().and_then(|index| rows.get(index)) {
                handler.fill(&page, &described, &origin, &row.id);
            }
        });
    }

    /// The person picked `id`: read it now and fill the described form, if
    /// the page still shows the same origin and has the keyboard.
    fn fill(&self, page: &WKWebView, described: &Described, origin: &Origin, id: &str) {
        if secure_origin(page).as_ref() != Some(origin) || !super::autofill::typing_here(page) {
            return;
        }
        let book = crate::address_book();
        let Some(card) = card_of(&book, id) else {
            beep();
            return;
        };
        let plan = addresses::plan(&described.form, &described.kinds, &card);
        let Some(script) = fill_script(described.token, &plan).filter(|_| !plan.is_empty()) else {
            beep();
            return;
        };
        let element = Weak::from(page);
        let callback = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let count = if error.is_null() {
                // SAFETY: WebKit keeps the result alive for the callback.
                unsafe { value.as_ref() }
                    .and_then(AnyObject::downcast_ref::<objc2_foundation::NSNumber>)
                    .map_or(0, |count| count.integerValue())
            } else {
                0
            };
            if count > 0 {
                if let Some(page) = element.load() {
                    announce(&page, &crate::address_text().filled);
                }
            } else {
                beep();
            }
        });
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
}

fn beep() {
    objc2_app_kit::NSBeep();
}

/// Tells VoiceOver, politely, that the form was filled.
fn announce(page: &WKWebView, text: &str) {
    use objc2_app_kit::{
        NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
        NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey,
        NSAccessibilityPriorityLevel,
    };
    let text = NSString::from_str(text);
    let priority = objc2_foundation::NSNumber::new_isize(NSAccessibilityPriorityLevel::Medium.0);
    // SAFETY: AppKit's constants live for the process; the values are
    // retained for the call; posting is a main-thread AppKit call.
    unsafe {
        let info = objc2_foundation::NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey],
            &[&**text as &AnyObject, &**priority as &AnyObject],
        );
        NSAccessibilityPostNotificationWithUserInfo(
            page,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

/// The report in `message`, when it came from the page side in `page`'s top
/// document, in the AutoFill world. A body the page side never sends reads
/// as hide.
fn admit(page: &WKWebView, world: &WKContentWorld, message: &WKScriptMessage) -> Option<Report> {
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
    Some(
        body.downcast::<NSString>()
            .ok()
            .filter(|body| body.length() <= MAX_BODY_UTF16)
            .and_then(|body| parse(&body.to_string()))
            .unwrap_or(Report::Hide),
    )
}

/// One view's address fill: its page side and handler in the AutoFill world,
/// and its chip. Dropping it removes the handler and the chip; WebKit cannot
/// remove one script, so the page side stays with the view and finds no
/// handler.
pub(crate) struct AddressFill {
    controller: Retained<WKUserContentController>,
    world: Retained<WKContentWorld>,
    handler: Retained<Handler>,
}

impl AddressFill {
    /// Adds the page side to the top document of every later page of
    /// `page`; `on_open` runs when the person clicks the chip. None before
    /// macOS 27, where no world may drive AutoFill.
    pub(crate) fn install(page: &WKWebView, on_open: impl Fn() + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let world = super::autofill::autofill_world()?;
        // SAFETY: a main-thread WebKit call on a live view.
        let controller = unsafe { page.configuration().userContentController() };
        let handler = Handler::alloc(mtm).set_ivars(HandlerIvars {
            page: Weak::from(page),
            world: world.clone(),
            chip: RefCell::new(Chip::default()),
            button: RefCell::new(None),
            asked: Cell::new(0),
            eligible: Cell::new(None),
            last_box: Cell::new(None),
            room: RefCell::new(None),
            strict: Cell::new(false),
            on_open: Box::new(on_open),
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

    /// The room the page is in, and whether that room is strict.
    pub(crate) fn set_room(&self, room: Option<String>, strict: bool) {
        let ivars = self.handler.ivars();
        *ivars.room.borrow_mut() = room;
        ivars.strict.set(strict);
    }

    /// Opens the menu at the field focused in `page`, when it is one an
    /// address fills and the room offers one.
    pub(crate) fn open(&self, page: &WKWebView) {
        self.handler.open(page);
    }
}

impl Drop for AddressFill {
    fn drop(&mut self) {
        if let Some(button) = self.handler.ivars().button.take() {
            button.removeFromSuperview();
        }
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

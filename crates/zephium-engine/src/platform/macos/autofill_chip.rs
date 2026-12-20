//! ro's own "Fill from Passwords…" chip beside a focused sign-in field of the
//! top document.
//!
//! The system's AutoFill panel takes the keyboard, so it never opens by itself
//! on focus. The chip does not: it is a button inside the page's view that
//! refuses to become first responder, so typing still goes to the field. A
//! click on it asks for the panel through the same path as the field's key
//! and Edit > AutoFill Password, and the system fills only the login the
//! person picks there. Neither ro nor the page sees a password before that,
//! and nothing here learns whether any login is saved.
//!
//! The focus reporter runs only in the top document, in the AutoFill world,
//! and its handler exists only in that world. Every message is checked for
//! world, view and top frame. The reporter speaks only after the person's own
//! press on a field or a Tab, and only for a field they can see and reach; a
//! page can still focus a field itself, so this narrows what a page can do
//! but does not stop it. The chip sits beside the field, where a sign-in form
//! rarely has a control, and falls back to below or above it.
//!
//! A click is refused unless the page still has the keyboard, still shows the
//! origin the field was reported from, and its top document still has that
//! same field in focus. A click in the first moments after the chip appears
//! or moves opens nothing and puts the chip away, so a page cannot slide it
//! under a click meant for something else, and a second click reaches the
//! page. After any click the chip stays away until the field loses focus.
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass as _, MainThreadOnly};
use objc2_app_kit::{NSButton, NSControlSize, NSWindowOrderingMode};
use objc2_foundation::{MainThreadMarker, NSError, NSObjectProtocol, NSPoint, NSString};
use objc2_web_kit::{
    WKContentWorld, WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
};
use zephium_core::ids::ProfileId;

/// The name the focus reporter posts to, in the AutoFill world only.
pub(crate) const HANDLER: &str = "roAutofillChip";
/// A click this soon after the chip appeared is ignored.
pub(crate) const CLICK_DELAY: Duration = Duration::from_millis(500);
const MAX_BODY_UTF16: usize = 128;
const MAX_COORDINATE: f64 = 1_000_000.0;
/// Space between the field and the chip, in view points.
const GAP: f64 = 4.0;
const TITLE: &str = "Fill from Passwords…";
const HELP: &str = "Opens the Passwords panel for this field. Neither ro nor the page sees a \
                    password until you pick a login there. Also in Edit > AutoFill Password.";
/// Asks the top document whether the field the chip was shown for still has
/// focus, looking through open shadow roots. A closed one answers no.
const STILL_FOCUSED: &str = "(() => { \
    const field = globalThis.__roChipField?.deref(); \
    let active = document.activeElement; \
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement; \
    return field !== undefined && field.isConnected && field === active ? \"yes\" : \"no\"; \
})()";

/// A field's box in the top document's viewport, in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FieldBox {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// What the focus reporter said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Report {
    Show(FieldBox),
    Hide,
}

/// Reads one message body. None for anything the reporter never sends.
pub(crate) fn parse(body: &str) -> Option<Report> {
    if body == "hide" {
        return Some(Report::Hide);
    }
    let mut words = body.split(' ');
    if words.next()? != "show" {
        return None;
    }
    let mut number = || -> Option<f64> {
        let value: f64 = words.next()?.parse().ok()?;
        (value.is_finite() && value.abs() <= MAX_COORDINATE).then_some(value)
    };
    let field = FieldBox {
        x: number()?,
        y: number()?,
        width: number()?,
        height: number()?,
    };
    if words.next().is_some() || field.width < 0.0 || field.height < 0.0 {
        return None;
    }
    Some(Report::Show(field))
}

/// A web origin a person can sign in to: http or https, a host, and a port
/// only when it is not the scheme's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    /// From WebKit's security origin, where port 0 means the default.
    pub(crate) fn new(scheme: &str, host: &str, port: i64) -> Option<Self> {
        let scheme = scheme.to_ascii_lowercase();
        let default = match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        };
        let host = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        // One spelling for each host, so WebKit's and the address's agree:
        // a Unicode name becomes its ASCII (punycode) form, an IP its
        // shortest form.
        let host = match url::Host::parse(&if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_owned()
        })
        .ok()?
        {
            url::Host::Domain(name) if !name.is_empty() => name,
            url::Host::Domain(_) => return None,
            url::Host::Ipv4(address) => address.to_string(),
            url::Host::Ipv6(address) => address.to_string(),
        };
        let port = match u16::try_from(port).ok()? {
            0 => None,
            port if port == default => None,
            port => Some(port),
        };
        Some(Self { scheme, host, port })
    }

    /// From the address a view shows.
    pub(crate) fn of_address(address: &str) -> Option<Self> {
        let url = url::Url::parse(address).ok()?;
        let port = match url.port() {
            Some(0) => return None,
            Some(port) => i64::from(port),
            None => 0,
        };
        Self::new(url.scheme(), url.host_str()?, port)
    }
}

/// What a click on the chip leads to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Click {
    /// Too soon after the chip appeared or moved; it goes and nothing opens.
    TooSoon,
    /// The chip goes and nothing opens.
    Refuse,
    /// The chip goes; the panel may open once the page confirms the field
    /// still has focus in this origin.
    Fill(Origin),
}

/// Whether the chip shows, for which origin and field box, since when, and
/// whether a click has put it away until the field loses focus.
#[derive(Debug, Default)]
pub(crate) struct Chip {
    shown: Option<(Origin, FieldBox, Instant)>,
    dismissed: bool,
}

impl Chip {
    /// A report from the top document of `origin`. `ready` holds when the
    /// page has the keyboard and filling is on. Some box when the chip shows.
    pub(crate) fn report(
        &mut self,
        report: Report,
        origin: Option<Origin>,
        ready: bool,
        now: Instant,
    ) -> Option<FieldBox> {
        let before = self.shown.take();
        let Report::Show(field) = report else {
            // Focus has left the field, so a later focus may show it again.
            self.dismissed = false;
            return None;
        };
        if self.dismissed {
            return None;
        }
        let origin = origin.filter(|_| ready)?;
        // Moving the chip restarts the wait, so a page cannot slide it under
        // a click either.
        let since = match before {
            Some((was, at, since)) if was == origin && at == field => since,
            _ => now,
        };
        self.shown = Some((origin, field, since));
        Some(field)
    }

    /// The chip is out of sight for now, say its field scrolled away.
    pub(crate) fn hide(&mut self) {
        self.shown = None;
    }

    /// A click while the view shows `current`.
    pub(crate) fn click(&mut self, current: Option<&Origin>, ready: bool, now: Instant) -> Click {
        let Some((origin, _, since)) = self.shown.take() else {
            return Click::Refuse;
        };
        self.dismissed = true;
        if now.saturating_duration_since(since) < CLICK_DELAY {
            return Click::TooSoon;
        }
        if ready && current == Some(&origin) {
            Click::Fill(origin)
        } else {
            Click::Refuse
        }
    }
}

/// A width and height in view points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Size {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// Where the chip's corner goes in the view: beside the field on its right,
/// where a sign-in form seldom has a control; else under the field, or above
/// it when there is no room below; never outside the view. None when the
/// field is out of sight or the chip cannot fit. `zoom` is CSS pixels to
/// points.
pub(crate) fn place(
    field: FieldBox,
    zoom: f64,
    view: Size,
    chip: Size,
    flipped: bool,
) -> Option<(f64, f64)> {
    if !(zoom.is_finite() && zoom > 0.0) || chip.width > view.width || chip.height > view.height {
        return None;
    }
    let left = field.x * zoom;
    let right = (field.x + field.width) * zoom;
    let top = field.y * zoom;
    let bottom = (field.y + field.height) * zoom;
    if bottom <= 0.0 || top >= view.height || right <= 0.0 || left >= view.width {
        return None;
    }
    let beside = right + GAP;
    let below = bottom + GAP;
    let above = top - GAP - chip.height;
    let (x, chip_top) = if beside + chip.width <= view.width {
        let middle = (top + bottom - chip.height) / 2.0;
        (beside, middle.clamp(0.0, view.height - chip.height))
    } else if below + chip.height <= view.height {
        (left.clamp(0.0, view.width - chip.width), below)
    } else if above >= 0.0 {
        (left.clamp(0.0, view.width - chip.width), above)
    } else {
        return None;
    };
    let y = if flipped {
        chip_top
    } else {
        view.height - chip_top - chip.height
    };
    Some((x, y))
}

thread_local! {
    /// Every live chip, so filling turned off hides the ones showing.
    static CHIPS: RefCell<Vec<Weak<Handler>>> = const { RefCell::new(Vec::new()) };
}

/// Hides every chip in `profile` at once.
pub(crate) fn hide_in_profile(profile: ProfileId) {
    let chips: Vec<Retained<Handler>> = CHIPS.with(|chips| {
        let mut chips = chips.borrow_mut();
        chips.retain(|chip| chip.load().is_some());
        chips.iter().filter_map(Weak::load).collect()
    });
    for chip in chips.iter().filter(|chip| *chip.ivars().profile == profile) {
        chip.hide();
    }
}

struct HandlerIvars {
    page: Weak<WKWebView>,
    world: Retained<WKContentWorld>,
    // Boxed: a ULID is 16-aligned, more than `define_class!` ivars allow.
    profile: Box<ProfileId>,
    chip: RefCell<Chip>,
    button: RefCell<Option<Retained<NSButton>>>,
    on_fill: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: `define_class!` fixes `NSObject` as the superclass; the class
    // adds no `Drop` and keeps its state in ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RoAutofillChipHandler"]
    #[ivars = HandlerIvars]
    struct Handler;

    impl Handler {
        #[unsafe(method(fillFromPasswords:))]
        fn fill_from_passwords(&self, _sender: Option<&AnyObject>) {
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

impl Handler {
    fn received(&self, message: &WKScriptMessage) {
        let ivars = self.ivars();
        let Some(page) = ivars.page.load() else {
            return;
        };
        let Some((report, origin)) = admit(&page, &ivars.world, message) else {
            return;
        };
        let ready = self.ready(&page);
        let shown = ivars
            .chip
            .borrow_mut()
            .report(report, origin, ready, Instant::now());
        match shown {
            Some(field) => self.show_at(&page, field),
            None => self.hide(),
        }
    }

    /// True when a chip may show or act: filling is on and the page has the
    /// keyboard at the size it is laid out for.
    fn ready(&self, page: &WKWebView) -> bool {
        // SAFETY: a main-thread read of a live view.
        let magnified = unsafe { page.magnification() } != 1.0;
        super::autofill::filling_on(*self.ivars().profile)
            && !magnified
            && super::autofill::typing_here(page)
    }

    fn show_at(&self, page: &WKWebView, field: FieldBox) {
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
        // On top of anything WebKit added to the view since.
        page.addSubview_positioned_relativeTo(&button, NSWindowOrderingMode::Above, None);
        button.setHidden(false);
    }

    /// The chip's button, made on first use inside `page`.
    fn button(&self, page: &WKWebView) -> Option<Retained<NSButton>> {
        let mut slot = self.ivars().button.borrow_mut();
        if let Some(button) = slot.as_ref() {
            return Some(button.clone());
        }
        let mtm = MainThreadMarker::new()?;
        let target: &AnyObject = self;
        // SAFETY: `self` answers `fillFromPasswords:`; a button does not
        // retain its target, and the button is removed before `self` goes.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(TITLE),
                Some(target),
                Some(sel!(fillFromPasswords:)),
                mtm,
            )
        };
        // Typing stays with the field: a click never moves the keyboard here.
        button.setRefusesFirstResponder(true);
        button.setControlSize(NSControlSize::Small);
        button.sizeToFit();
        button.setToolTip(Some(&NSString::from_str(HELP)));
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
        let current = current_origin(&page);
        let ready = self.ready(&page);
        let click = ivars
            .chip
            .borrow_mut()
            .click(current.as_ref(), ready, Instant::now());
        match click {
            Click::TooSoon | Click::Refuse => self.hide(),
            Click::Fill(origin) => {
                self.hide();
                self.fill_if_still_focused(&page, origin);
            }
        }
    }

    /// Opens the panel only if the top document of `origin` still has the
    /// field the chip was shown for in focus. Any doubt opens nothing.
    fn fill_if_still_focused(&self, page: &WKWebView, origin: Origin) {
        let handler = Weak::from(self);
        let callback = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let still = error.is_null()
                // SAFETY: WebKit keeps the result alive for the callback.
                && unsafe { value.as_ref() }
                    .and_then(AnyObject::downcast_ref::<NSString>)
                    .is_some_and(|answer| answer.to_string() == "yes");
            let Some(handler) = handler.load() else {
                return;
            };
            let Some(page) = handler.ivars().page.load() else {
                return;
            };
            if still && current_origin(&page).as_ref() == Some(&origin) && handler.ready(&page) {
                let on_fill = &handler.ivars().on_fill;
                // Never unwind through WebKit's Objective-C frame.
                let _ = std::panic::catch_unwind(AssertUnwindSafe(on_fill));
            }
        });
        // SAFETY: a main-thread call on a live view, with the AutoFill world;
        // no frame means the top document; WebKit copies the block.
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(STILL_FOCUSED),
                None,
                &self.ivars().world,
                Some(&callback),
            );
        }
    }
}

/// The report in `message` and the origin it came from, when the message
/// came from the reporter in `page`'s top document. A body the reporter
/// never sends reads as hide.
fn admit(
    page: &WKWebView,
    world: &WKContentWorld,
    message: &WKScriptMessage,
) -> Option<(Report, Option<Origin>)> {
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
    // SAFETY: as above.
    let origin = unsafe {
        let origin = frame.securityOrigin();
        i64::try_from(origin.port()).ok().and_then(|port| {
            Origin::new(
                &origin.protocol().to_string(),
                &origin.host().to_string(),
                port,
            )
        })
    };
    let report = body
        .downcast::<NSString>()
        .ok()
        .filter(|body| body.length() <= MAX_BODY_UTF16)
        .and_then(|body| parse(&body.to_string()))
        .unwrap_or(Report::Hide);
    Some((report, origin))
}

fn current_origin(page: &WKWebView) -> Option<Origin> {
    // SAFETY: a main-thread read of a live view.
    let address = unsafe { page.URL().and_then(|url| url.absoluteString()) }?;
    Origin::of_address(&address.to_string())
}

/// One view's chip: its handler in the AutoFill world and its button.
/// Dropping it removes both; WebKit cannot remove one script, so the
/// reporter stays with the view and finds no handler.
pub(crate) struct AutofillChip {
    controller: Retained<WKUserContentController>,
    world: Retained<WKContentWorld>,
    handler: Retained<Handler>,
}

impl AutofillChip {
    /// Watches the top document of `page` for a focused sign-in field and
    /// calls `on_fill` when the person asks to fill it. None before macOS 27,
    /// where no world may drive AutoFill.
    pub(crate) fn install(
        page: &WKWebView,
        profile: ProfileId,
        on_fill: impl Fn() + 'static,
    ) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let world = super::autofill::autofill_world()?;
        // SAFETY: a main-thread WebKit call on a live view.
        let controller = unsafe { page.configuration().userContentController() };
        let handler = Handler::alloc(mtm).set_ivars(HandlerIvars {
            page: Weak::from(page),
            world: world.clone(),
            profile: Box::new(profile),
            chip: RefCell::new(Chip::default()),
            button: RefCell::new(None),
            on_fill: Box::new(on_fill),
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
        super::autofill::add_script(page, &world, super::autofill::FOCUS_SCRIPT, true);
        CHIPS.with(|chips| {
            let mut chips = chips.borrow_mut();
            chips.retain(|chip| chip.load().is_some());
            chips.push(Weak::from(&*handler));
        });
        Some(Self {
            controller,
            world,
            handler,
        })
    }
}

impl Drop for AutofillChip {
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
mod tests {
    use super::*;

    fn field(x: f64, y: f64, width: f64, height: f64) -> FieldBox {
        FieldBox {
            x,
            y,
            width,
            height,
        }
    }

    fn origin(address: &str) -> Origin {
        Origin::of_address(address).unwrap()
    }

    #[test]
    fn the_reporter_s_two_messages_are_read() {
        assert_eq!(parse("hide"), Some(Report::Hide));
        assert_eq!(
            parse("show 10 20.5 300 24"),
            Some(Report::Show(field(10.0, 20.5, 300.0, 24.0)))
        );
        assert_eq!(
            parse("show -5 -1e2 0 0"),
            Some(Report::Show(field(-5.0, -100.0, 0.0, 0.0)))
        );
    }

    #[test]
    fn anything_else_is_not_a_report() {
        for body in [
            "",
            "hide ",
            "HIDE",
            "show",
            "show 1 2 3",
            "show 1 2 3 4 5",
            "show 1 2 3 4 ",
            "show  1 2 3 4",
            "show a 2 3 4",
            "show NaN 2 3 4",
            "show inf 2 3 4",
            "show 1 2 -3 4",
            "show 1 2 3 -4",
            "show 1 2 3 1e7",
            "show 1e300 2 3 4",
            "show password 1 2 3 4",
            "fill 1 2 3 4",
        ] {
            assert_eq!(parse(body), None, "{body:?}");
        }
    }

    #[test]
    fn origins_compare_by_scheme_host_and_port() {
        let cases = [
            (
                ("https", "example.com", 0),
                Some(origin("https://example.com/login")),
            ),
            (
                ("https", "EXAMPLE.com", 443),
                Some(origin("https://example.com:443/")),
            ),
            (
                ("http", "example.com", 8080),
                Some(origin("http://example.com:8080/a?b")),
            ),
            (("http", "::1", 0), Some(origin("http://[::1]/"))),
            (("HTTP", "[::1]", 80), Some(origin("http://[::1]:80/"))),
            (
                ("http", "0:0::1", 0),
                Some(origin("http://[0000:0000::0001]/")),
            ),
            (("https", "[::1", 0), None),
            (("https", "exa mple.com", 0), None),
            (("file", "", 0), None),
            (("about", "", 0), None),
            (("https", "", 0), None),
            (("https", "example.com", -1), None),
            (("https", "example.com", 70_000), None),
        ];
        for ((scheme, host, port), expected) in cases {
            assert_eq!(
                Origin::new(scheme, host, port),
                expected,
                "{scheme} {host} {port}"
            );
        }
        assert_ne!(
            origin("https://example.com/"),
            origin("http://example.com/")
        );
        assert_ne!(
            origin("https://example.com/"),
            origin("https://example.com:8443/")
        );
        assert_ne!(
            origin("https://example.com/"),
            origin("https://login.example.com/")
        );
        // WebKit may name a host in Unicode where the address has punycode.
        assert_eq!(
            Origin::new("https", "bücher.de", 0),
            Some(origin("https://xn--bcher-kva.de/"))
        );
        assert_eq!(
            Origin::new("https", "BÜCHER.de", 0),
            Some(origin("https://bücher.de/"))
        );
        assert_ne!(
            Origin::new("https", "bucher.de", 0),
            Some(origin("https://bücher.de/"))
        );
        for address in [
            "about:blank",
            "data:text/html,x",
            "file:///tmp/a",
            "https://a:0/",
            "nope",
        ] {
            assert_eq!(Origin::of_address(address), None, "{address}");
        }
    }

    #[test]
    fn the_chip_shows_only_for_a_ready_page_with_an_origin() {
        let now = Instant::now();
        let show = Report::Show(field(1.0, 2.0, 3.0, 4.0));
        let site = Some(origin("https://example.com/"));
        let cases = [
            (show, site.clone(), true, Some(field(1.0, 2.0, 3.0, 4.0))),
            (show, site.clone(), false, None),
            (show, None, true, None),
            (Report::Hide, site.clone(), true, None),
        ];
        for (report, from, ready, expected) in cases {
            let mut chip = Chip::default();
            assert_eq!(chip.report(report, from.clone(), ready, now), expected);
            let fills = chip.click(site.as_ref(), true, now + CLICK_DELAY);
            assert_eq!(
                fills == Click::Fill(origin("https://example.com/")),
                expected.is_some()
            );
        }
    }

    #[test]
    fn a_click_fills_once_and_only_for_the_origin_asked_about() {
        let now = Instant::now();
        let site = origin("https://example.com/");
        let other = origin("https://examp1e.com/");
        let later = now + CLICK_DELAY;
        let cases = [
            (Some(&site), true, now, Click::TooSoon),
            (Some(&site), true, now + CLICK_DELAY / 2, Click::TooSoon),
            (Some(&site), true, later, Click::Fill(site.clone())),
            (Some(&other), true, later, Click::Refuse),
            (None, true, later, Click::Refuse),
            (Some(&site), false, later, Click::Refuse),
        ];
        for (current, ready, at, expected) in cases {
            let mut chip = Chip::default();
            let shown = Report::Show(field(0.0, 0.0, 10.0, 10.0));
            chip.report(shown, Some(site.clone()), true, now);
            assert_eq!(chip.click(current, ready, at), expected);
            // After any click the chip is gone: a second click does nothing,
            // and the same field shown again, moved or not, stays away.
            assert_eq!(chip.click(Some(&site), true, later), Click::Refuse);
            assert_eq!(chip.report(shown, Some(site.clone()), true, later), None);
            let moved = Report::Show(field(0.0, 40.0, 10.0, 10.0));
            assert_eq!(chip.report(moved, Some(site.clone()), true, later), None);
        }
    }

    #[test]
    fn a_dismissed_chip_comes_back_only_after_the_field_loses_focus() {
        let now = Instant::now();
        let site = origin("https://example.com/");
        let box_ = field(0.0, 0.0, 10.0, 10.0);
        let mut chip = Chip::default();
        chip.report(Report::Show(box_), Some(site.clone()), true, now);
        assert_eq!(chip.click(Some(&site), true, now), Click::TooSoon);
        // Out of sight and back does not undo it; only focus leaving does.
        chip.hide();
        assert_eq!(
            chip.report(Report::Show(box_), Some(site.clone()), true, now),
            None
        );
        chip.report(Report::Hide, Some(site.clone()), true, now);
        assert_eq!(
            chip.report(Report::Show(box_), Some(site.clone()), true, now),
            Some(box_)
        );
    }

    #[test]
    fn the_wait_runs_from_when_the_chip_last_moved() {
        let now = Instant::now();
        let site = origin("https://example.com/");
        let here = Report::Show(field(0.0, 0.0, 10.0, 10.0));
        let there = Report::Show(field(0.0, 300.0, 10.0, 10.0));
        let half = CLICK_DELAY / 2;
        // The same box again keeps the clock.
        let mut chip = Chip::default();
        chip.report(here, Some(site.clone()), true, now);
        chip.report(here, Some(site.clone()), true, now + half);
        assert_eq!(
            chip.click(Some(&site), true, now + CLICK_DELAY),
            Click::Fill(site.clone())
        );
        // A move starts it again.
        let mut chip = Chip::default();
        chip.report(here, Some(site.clone()), true, now);
        chip.report(there, Some(site.clone()), true, now + half);
        assert_eq!(
            chip.click(Some(&site), true, now + CLICK_DELAY),
            Click::TooSoon
        );
        // So does a new origin.
        let other = origin("https://example.org/");
        let mut chip = Chip::default();
        chip.report(here, Some(site.clone()), true, now);
        chip.report(here, Some(other.clone()), true, now + half);
        assert_eq!(
            chip.click(Some(&other), true, now + CLICK_DELAY),
            Click::TooSoon
        );
    }

    #[test]
    fn a_hidden_chip_or_a_new_report_starts_over() {
        let now = Instant::now();
        let site = origin("https://example.com/");
        let shown = Report::Show(field(0.0, 0.0, 10.0, 10.0));
        let mut chip = Chip::default();
        chip.report(shown, Some(site.clone()), true, now);
        chip.hide();
        assert_eq!(
            chip.click(Some(&site), true, now + CLICK_DELAY),
            Click::Refuse
        );
        chip.report(shown, Some(site.clone()), true, now);
        chip.report(Report::Hide, Some(site.clone()), true, now);
        assert_eq!(
            chip.click(Some(&site), true, now + CLICK_DELAY),
            Click::Refuse
        );
        // Shown again after a hide, the wait starts over.
        chip.report(shown, Some(site.clone()), true, now);
        chip.hide();
        chip.report(shown, Some(site.clone()), true, now + CLICK_DELAY);
        assert_eq!(
            chip.click(Some(&site), true, now + CLICK_DELAY),
            Click::TooSoon
        );
    }

    #[test]
    fn the_chip_sits_by_its_field_inside_the_view() {
        let view = Size {
            width: 800.0,
            height: 600.0,
        };
        let chip = Size {
            width: 150.0,
            height: 20.0,
        };
        let cases = [
            // Beside the field, level with its middle.
            (
                field(100.0, 50.0, 200.0, 30.0),
                1.0,
                true,
                Some((304.0, 55.0)),
            ),
            // Flipped back for an unflipped view.
            (
                field(100.0, 50.0, 200.0, 30.0),
                1.0,
                false,
                Some((304.0, 525.0)),
            ),
            // Page zoom scales the box.
            (
                field(100.0, 50.0, 200.0, 30.0),
                2.0,
                true,
                Some((604.0, 120.0)),
            ),
            // Beside, kept inside the view at the top.
            (
                field(100.0, 0.0, 200.0, 10.0),
                1.0,
                true,
                Some((304.0, 0.0)),
            ),
            (
                field(-50.0, 50.0, 100.0, 30.0),
                1.0,
                true,
                Some((54.0, 55.0)),
            ),
            // Under a field too wide to sit beside.
            (
                field(100.0, 50.0, 600.0, 30.0),
                1.0,
                true,
                Some((100.0, 84.0)),
            ),
            (
                field(100.0, 50.0, 600.0, 30.0),
                1.0,
                false,
                Some((100.0, 496.0)),
            ),
            // Above when there is no room beside or below.
            (
                field(100.0, 560.0, 600.0, 30.0),
                1.0,
                true,
                Some((100.0, 536.0)),
            ),
            // Pulled in from the right edge and the left.
            (
                field(780.0, 50.0, 100.0, 30.0),
                1.0,
                true,
                Some((650.0, 84.0)),
            ),
            (
                field(-50.0, 50.0, 790.0, 30.0),
                1.0,
                true,
                Some((0.0, 84.0)),
            ),
            // Out of sight.
            (field(100.0, -40.0, 200.0, 30.0), 1.0, true, None),
            (field(100.0, 600.0, 200.0, 30.0), 1.0, true, None),
            (field(-300.0, 50.0, 200.0, 30.0), 1.0, true, None),
            (field(800.0, 50.0, 200.0, 30.0), 1.0, true, None),
            // No room beside, above or below.
            (field(0.0, 10.0, 700.0, 580.0), 1.0, true, None),
            // A zoom that makes no sense.
            (field(100.0, 50.0, 200.0, 30.0), 0.0, true, None),
            (field(100.0, 50.0, 200.0, 30.0), f64::NAN, true, None),
        ];
        for (field, zoom, flipped, expected) in cases {
            assert_eq!(
                place(field, zoom, view, chip, flipped),
                expected,
                "{field:?} {zoom} {flipped}"
            );
        }
        let tiny = Size {
            width: 100.0,
            height: 10.0,
        };
        assert_eq!(
            place(field(0.0, 0.0, 10.0, 5.0), 1.0, tiny, chip, true),
            None
        );
    }

    const SOURCE: &str = include_str!("autofill_chip.rs");

    fn body() -> &'static str {
        SOURCE.split("#[cfg(test)]").next().unwrap()
    }

    #[test]
    fn the_reporter_and_its_handler_live_only_in_the_autofill_world() {
        let body = body();
        let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(body.contains("let world = super::autofill::autofill_world()?;"));
        assert!(at("addScriptMessageHandler_contentWorld_name(")
            < at("super::autofill::add_script(page, &world, super::autofill::FOCUS_SCRIPT, true)"));
        assert!(!body.contains("worldWithName"));
        assert!(!body.contains("pageWorld"));
        assert!(!body.contains("defaultClientWorld"));
    }

    #[test]
    fn a_message_counts_only_from_the_top_document_of_its_own_view_and_world() {
        let admit = body()
            .split("fn admit(")
            .nth(1)
            .and_then(|rest| rest.split("fn current_origin(").next())
            .unwrap();
        for guard in [
            "std::ptr::eq(&*sent_in, world)",
            "std::ptr::eq(&*view, page)",
            "frame.isMainFrame()",
            "body.length() <= MAX_BODY_UTF16",
            ".unwrap_or(Report::Hide)",
        ] {
            assert!(admit.contains(guard), "{guard}");
        }
    }

    #[test]
    fn the_chip_never_takes_the_keyboard_and_fills_only_after_every_check() {
        let body = body();
        assert!(body.contains("button.setRefusesFirstResponder(true);"));
        assert!(!body.contains("makeFirstResponder"));
        assert!(!body.contains("makeKeyWindow"));
        let fill = body
            .split("fn fill_if_still_focused(")
            .nth(1)
            .and_then(|rest| rest.split("fn admit(").next())
            .unwrap();
        let at = |text: &str| fill.find(text).unwrap_or_else(|| panic!("{text}"));
        let call = at("AssertUnwindSafe(on_fill)");
        for check in [
            "error.is_null()",
            r#"answer.to_string() == "yes""#,
            "current_origin(&page).as_ref() == Some(&origin)",
            "handler.ready(&page)",
        ] {
            assert!(at(check) < call, "{check}");
        }
        assert!(body.contains("super::autofill::filling_on("));
        assert!(body.contains("super::autofill::typing_here(page)"));
    }

    #[test]
    fn the_focus_check_compares_the_very_field_the_chip_was_shown_for() {
        assert!(STILL_FOCUSED.contains("globalThis.__roChipField?.deref()"));
        assert!(STILL_FOCUSED.contains("field === active"));
        assert!(STILL_FOCUSED.contains("field.isConnected"));
    }

    #[test]
    fn only_tabs_a_person_owns_and_keeps_get_a_chip() {
        let construction = include_str!("../../host/construction.rs");
        let install = construction
            .split("let autofill_chip = ")
            .nth(1)
            .and_then(|rest| rest.split("AutofillChip::install(").next())
            .expect("chip install in human view construction");
        assert!(install.contains("matches!(partition, Partition::Ephemeral(_))"));
        assert!(construction.contains("host.autofill_password(id)"));
    }
}

//! The system's AutoFill passwords panel, the one a page's right-click
//! AutoFill ▸ Passwords… opens, shown on request at the field in focus.
//!
//! It is never shown by itself on focus: the panel is drawn by another
//! process that takes the keyboard while it is open, so typing that follows a
//! click into a field would go to the panel instead of the field. On focus ro
//! shows only its own chip, which never takes the keyboard
//! (`autofill_chip.rs`); a click on the chip asks for the panel.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel, ClassType, MainThreadOnly};
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_web_kit::{WKContentWorld, WKUserScript, WKUserScriptInjectionTime, WKWebView};
use zephium_core::ids::ProfileId;

thread_local! {
    /// Profiles where a password manager turned the browser's own filling off.
    static OFF: RefCell<HashSet<ProfileId>> = RefCell::new(HashSet::new());
    static VIEWS: RefCell<Vec<(ProfileId, Weak<WKWebView>)>> = const { RefCell::new(Vec::new()) };
}

/// Which inputs are sign-in fields, given to each script below as `signIn`.
macro_rules! with_sign_in {
    ($body:literal) => {
        concat!(
            "(() => {\nconst signIn = ",
            include_str!("autofill_sign_in.js"),
            ";\n",
            include_str!($body),
            "})();\n"
        )
    };
}

/// Draws WebKit's key in a focused sign-in field, in every frame.
const KEY_SCRIPT: &str = with_sign_in!("autofill_key.js");

/// Reports a focused sign-in field of the top document to ro's chip.
pub(super) const FOCUS_SCRIPT: &str = with_sign_in!("autofill_focus.js");

/// Puts WebKit's AutoFill key in sign-in fields of `page`; a click on it
/// opens the panel through the view's AutoFill button handler. It needs a
/// content world allowed to drive AutoFill, new in macOS 27; before that the
/// fields stay plain and Edit > AutoFill Password remains.
pub(crate) fn show_key_in_sign_in_fields(page: &WKWebView, profile: ProfileId) {
    let Some(world) = autofill_world() else {
        return;
    };
    // Before the key's script and the chip's, which both read it.
    if !filling_on(profile) {
        add_script(page, &world, &state_script(false), false);
    }
    add_script(page, &world, KEY_SCRIPT, false);
    VIEWS.with(|views| {
        let mut views = views.borrow_mut();
        views.retain(|(_, view)| view.load().is_some());
        views.push((profile, Weak::from(page)));
    });
}

/// A password manager extension turned the browser's own password filling
/// on or off in `profile` (`chrome.privacy.services.passwordSavingEnabled`).
/// Open pages follow at once and their later documents through a script that
/// runs before the key's; WebKit can't remove one script, so a change adds
/// another, which is rare.
pub(crate) fn set_filling(profile: ProfileId, enabled: bool) {
    let changed = OFF.with(|off| {
        let mut off = off.borrow_mut();
        if enabled {
            off.remove(&profile)
        } else {
            off.insert(profile)
        }
    });
    if changed && !enabled {
        super::autofill_chip::hide_in_profile(profile);
    }
    let Some(world) = autofill_world().filter(|_| changed) else {
        return;
    };
    let script = state_script(enabled);
    let views: Vec<Retained<WKWebView>> = VIEWS.with(|views| {
        let mut views = views.borrow_mut();
        views.retain(|(_, view)| view.load().is_some());
        views
            .iter()
            .filter(|(owner, _)| *owner == profile)
            .filter_map(|(_, view)| view.load())
            .collect()
    });
    for view in views {
        add_script(&view, &world, &script, false);
        // SAFETY: main-thread WebKit call on a live view and world.
        unsafe {
            view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(&script),
                None,
                &world,
                None,
            )
        };
    }
}

/// False while a password manager has turned ro's own filling off in
/// `profile`.
pub(super) fn filling_on(profile: ProfileId) -> bool {
    OFF.with(|off| !off.borrow().contains(&profile))
}

fn state_script(enabled: bool) -> String {
    format!("globalThis.__zephiumFillingOff = {};", !enabled)
}

/// Adds `source` to every later document of `page`, in `world`; with
/// `main_frame_only` only to the top document, never to a frame in it.
pub(super) fn add_script(
    page: &WKWebView,
    world: &WKContentWorld,
    source: &str,
    main_frame_only: bool,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: main-thread WebKit calls on a live view and world.
    unsafe {
        let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &NSString::from_str(source),
            WKUserScriptInjectionTime::AtDocumentStart,
            main_frame_only,
            world,
        );
        page.configuration()
            .userContentController()
            .addUserScript(&script);
    }
}

/// The one content world allowed to drive AutoFill, shared by all views. None
/// before macOS 27.
pub(super) fn autofill_world() -> Option<Retained<WKContentWorld>> {
    thread_local! {
        // WebKit cannot hand back a world made from a configuration, so the
        // one world all views share is kept here.
        static WORLD: OnceCell<Option<Retained<WKContentWorld>>> = const { OnceCell::new() };
    }
    WORLD.with(|world| {
        world
            .get_or_init(|| {
                let configuration = AnyClass::get(c"WKContentWorldConfiguration")?;
                let make = sel!(worldWithConfiguration:);
                // SAFETY: public macOS 27 API, checked for before each call.
                unsafe {
                    let made: bool = msg_send![WKContentWorld::class(), respondsToSelector: make];
                    let configuration: Retained<AnyObject> = msg_send![configuration, new];
                    let enable = sel!(setAutofillScriptingEnabled:);
                    let enables: bool = msg_send![&*configuration, respondsToSelector: enable];
                    if !made || !enables {
                        return None;
                    }
                    let _: () = msg_send![&*configuration, setAutofillScriptingEnabled: true];
                    msg_send![WKContentWorld::class(), worldWithConfiguration: &*configuration]
                }
            })
            .clone()
    })
}

/// Shows the panel for the field focused in `page`. False when this macOS
/// lacks the panel, or when `page` does not have the keyboard or no text
/// field in it has focus: WebKit has an input context only for an editable
/// element.
pub(crate) fn show_passwords(page: &WKWebView) -> bool {
    if !typing_here(page) {
        return false;
    }
    let Some(context) = page.inputContext() else {
        return false;
    };
    let Some(class) = AnyClass::get(c"NSAutoFillHeuristicController") else {
        return false;
    };
    // SAFETY: main-thread AppKit calls, each guarded by respondsToSelector:
    // on the object it is sent to; the input context is retained above.
    unsafe {
        let shared: bool = msg_send![class, respondsToSelector: sel!(sharedInstance)];
        if !shared {
            return false;
        }
        let controller: Option<Retained<AnyObject>> = msg_send![class, sharedInstance];
        let Some(controller) = controller else {
            return false;
        };
        let show = sel!(showAutoFillPasswordsPopoverForTextInputContext:);
        let shows: bool = msg_send![&*controller, respondsToSelector: show];
        if !shows {
            return false;
        }
        let _: () = msg_send![
            &*controller,
            showAutoFillPasswordsPopoverForTextInputContext: &*context
        ];
    }
    true
}

/// True when `page` has the keyboard: its window is key, shows no sheet, and
/// the page is the window's first responder.
pub(super) fn typing_here(page: &WKWebView) -> bool {
    page.window().is_some_and(|window| {
        window.isKeyWindow()
            && window.attachedSheet().is_none()
            && window
                .firstResponder()
                .is_some_and(|responder| std::ptr::addr_eq(&*responder, page))
    })
}

#[cfg(test)]
mod tests {
    const SOURCE: &str = include_str!("autofill.rs");

    fn body() -> &'static str {
        SOURCE.split("#[cfg(test)]").next().unwrap()
    }

    #[test]
    fn the_panel_opens_only_for_a_page_typing_in_the_key_window() {
        let body = body();
        for guard in [
            "window.isKeyWindow()",
            "attachedSheet().is_none()",
            "std::ptr::addr_eq(&*responder, page)",
            "page.inputContext()",
        ] {
            assert!(body.contains(guard), "{guard}");
        }
    }

    #[test]
    fn every_private_call_is_guarded() {
        let body = body();
        let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(
            at("respondsToSelector: sel!(sharedInstance)") < at("msg_send![class, sharedInstance]")
        );
        assert!(
            at("respondsToSelector: show")
                < at("showAutoFillPasswordsPopoverForTextInputContext: &*context")
        );
    }

    #[test]
    fn the_key_waits_for_focus_and_skips_new_passwords() {
        let script = super::KEY_SCRIPT;
        for idle in [
            "MutationObserver",
            "setTimeout",
            "setInterval",
            "querySelectorAll",
        ] {
            assert!(!script.contains(idle), "{idle}");
        }
        assert!(script.contains(r#""focusin""#) && script.contains(r#""focusout""#));
        assert!(script.contains("new-password|one-time-code"));
    }

    #[test]
    fn both_scripts_share_one_sign_in_rule_and_run_alone() {
        let rule = include_str!("autofill_sign_in.js");
        for script in [super::KEY_SCRIPT, super::FOCUS_SCRIPT] {
            assert!(script.starts_with("(() => {\nconst signIn = "));
            assert!(script.ends_with("})();\n"));
            assert_eq!(script.matches(rule).count(), 1);
        }
    }

    // How the chip's reporter behaves on a page is tested in node:
    // scripts/test-autofill-focus.mjs.
    #[test]
    fn the_chip_reporter_posts_to_the_chip_s_handler_in_the_top_document() {
        let script = include_str!("autofill_focus.js");
        for idle in ["MutationObserver", "setTimeout", "setInterval"] {
            assert!(!script.contains(idle), "{idle}");
        }
        assert!(script.contains("window === top && handler"));
        assert!(script.contains(&format!(
            "messageHandlers?.{}",
            super::super::autofill_chip::HANDLER
        )));
    }

    #[test]
    fn the_chip_reporter_sends_only_a_box_never_what_a_field_holds() {
        let script = include_str!("autofill_focus.js");
        let code: String = script
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        assert_eq!(code.matches("postMessage(").count(), 1);
        assert!(code.contains("handler.postMessage(body)"));
        assert_eq!(code.matches("post(").count(), 3);
        assert!(code.contains(r#"post("hide")"#));
        assert!(code.contains(r#"post(["show", ...at].join(" "))"#));
        for leak in [
            ".value",
            ".name",
            ".id",
            "location",
            "document.URL",
            "origin",
            "cookie",
            "autofilled",
        ] {
            assert!(!code.contains(leak), "{leak}");
        }
    }

    #[test]
    fn filling_off_reaches_a_page_before_its_scripts_read_it() {
        let body = body();
        let at = |text: &str| body.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(
            at("add_script(page, &world, &state_script(false), false)")
                < at("add_script(page, &world, KEY_SCRIPT, false)")
        );
    }

    #[test]
    fn this_macos_draws_the_key_only_from_its_own_world() {
        let made = objc2::runtime::AnyClass::get(c"WKContentWorldConfiguration").is_some();
        let major = objc2_foundation::NSProcessInfo::processInfo()
            .operatingSystemVersion()
            .majorVersion;
        assert_eq!(made, major >= 27);
    }
}

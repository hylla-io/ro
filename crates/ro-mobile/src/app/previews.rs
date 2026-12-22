//! Takes each tab's page preview (`crate::previews`) with WKWebView's
//! public snapshot call, as its page view leaves the screen: another tab
//! comes to the front, or a sheet such as the tab grid covers it. Only a
//! web page of a tab that is not private is ever captured.

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSError, NSNumber};
use tauri::{AppHandle, Emitter, Manager};
use wry::WryWebView;

use super::Shared;
use crate::contract::{TabPreview, PREVIEW_EVENT};
use crate::page_icons::icon_origin;
use crate::previews::{CAPTURE_ASPECT, CAPTURE_POINTS, ENTRY_BYTES, JPEG_QUALITY};

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    /// UIKit's public JPEG encoder (UIImage.h): an autoreleased NSData, or
    /// nil.
    fn UIImageJPEGRepresentation(image: *mut AnyObject, quality: CGFloat) -> *mut AnyObject;
}

/// Captures tab `id`'s page shown in `web`, which is about to be hidden.
/// On the main thread.
pub(crate) fn capture(app: &AppHandle, id: &str, web: &WryWebView) {
    let wanted = {
        let shared = app.state::<Shared>();
        let model = shared.model();
        model
            .tab(id)
            .filter(|tab| !tab.private && tab.error.is_none() && icon_origin(&tab.url).is_some())
            .map(|tab| tab.url.clone())
    };
    let Some(url) = wanted else {
        return;
    };
    let size = web.bounds().size;
    if size.width < 1.0 || size.height < 1.0 {
        return;
    }
    let Some(class) = AnyClass::get(c"WKSnapshotConfiguration") else {
        return;
    };
    let rect = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(size.width, size.height.min(size.width * CAPTURE_ASPECT)),
    );
    let width = NSNumber::new_f64(CAPTURE_POINTS);
    let app = app.clone();
    let id = id.to_owned();
    let done = RcBlock::new(move |image: *mut AnyObject, error: *mut NSError| {
        if image.is_null() || !error.is_null() {
            return;
        }
        // SAFETY: WebKit hands a UIImage for the call's duration; UIKit's
        // encoder returns an autoreleased NSData or nil, whose bytes are
        // copied at once, the length bounded first.
        let jpeg = unsafe {
            let data = UIImageJPEGRepresentation(image, JPEG_QUALITY);
            if data.is_null() {
                return;
            }
            let length: usize = msg_send![data, length];
            if length == 0 || length > ENTRY_BYTES {
                return;
            }
            let bytes: *const u8 = msg_send![data, bytes];
            if bytes.is_null() {
                return;
            }
            std::slice::from_raw_parts(bytes, length).to_vec()
        };
        keep(&app, &id, &url, jpeg);
    });
    // SAFETY: WKSnapshotConfiguration `new`, `setRect:` (CGRect),
    // `setSnapshotWidth:` (NSNumber, points) and `setAfterScreenUpdates:`
    // (iOS 13), and WKWebView `takeSnapshotWithConfiguration:completionHandler:`
    // (iOS 11), all public, on the main thread.
    unsafe {
        let config: Retained<AnyObject> = msg_send![class, new];
        let () = msg_send![&*config, setRect: rect];
        let () = msg_send![&*config, setSnapshotWidth: &*width];
        let () = msg_send![&*config, setAfterScreenUpdates: false];
        let () = msg_send![
            web,
            takeSnapshotWithConfiguration: &*config,
            completionHandler: &*done
        ];
    }
}

/// Keeps a capture while its tab is still open, at the page it was taken
/// of, and not private; tells the chrome.
fn keep(app: &AppHandle, id: &str, url: &str, jpeg: Vec<u8>) {
    let shared = app.state::<Shared>();
    let private = {
        let model = shared.model();
        match model.tab(id) {
            Some(tab) if tab.url == url => tab.private,
            _ => return,
        }
    };
    let preview = {
        let mut previews = shared.previews();
        if !previews.insert(id, private, jpeg) {
            return;
        }
        previews.preview(id)
    };
    emit(app, preview);
}

/// Tells the chrome of one tab's preview, or that it has none now.
pub(crate) fn emit(app: &AppHandle, preview: TabPreview) {
    if let Err(error) = app.emit(PREVIEW_EVENT, preview) {
        eprintln!("zephium-mobile: preview event not sent: {error}");
    }
}

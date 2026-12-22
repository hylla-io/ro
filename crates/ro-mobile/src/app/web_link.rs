//! Opens the web links iOS hands the app (see [`crate::web_link`]): each
//! in a new tab in front, as a typed address opens. A launch by a link
//! delivers it before the window is in front; the links wait until it is,
//! and the window coming to the front opens them. Main thread.

use std::cell::RefCell;

use tauri::AppHandle;
use url::Url;

use super::pages::{self, on_main};
use super::{emit_notice, ops, scene};
use crate::web_link::{self, WebLinks};

thread_local! {
    /// Web links opened while the window was not in front.
    static WAITING: RefCell<WebLinks> = RefCell::new(WebLinks::default());
}

/// iOS opened the app with `urls`; addresses of other schemes are ignored.
pub(crate) fn opened(app: &AppHandle, urls: &[Url]) {
    let links = web_link::read_opened(urls.iter().map(Url::as_str));
    if links.is_empty() {
        return;
    }
    on_main(app, move |app| {
        WAITING.with_borrow_mut(|waiting| waiting.extend(links));
        open_waiting(app);
    });
}

/// Opens the waiting links once the window is in front.
pub(crate) fn open_waiting(app: &AppHandle) {
    if scene::front_window(app).is_none() {
        return;
    }
    let links = WAITING.take();
    if links.is_empty() {
        return;
    }
    let mut opened = false;
    for url in &links.open {
        // Private: false, as Safari opens another app's link: a link from
        // outside is not a private tab the person asked for.
        match ops::open_tab(app, Some(url), false) {
            Ok(_) => opened = true,
            Err(error) => {
                emit_notice(app, &error);
                break;
            }
        }
    }
    if let Some(notice) = web_link::refused_notice(links.refused) {
        emit_notice(app, &notice);
    }
    if opened {
        pages::focus_active(app);
    }
}

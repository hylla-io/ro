//! A secret on this Mac's clipboard: for this Mac alone, marked so clipboard
//! managers that follow nspasteboard.org keep no copy, and gone after a time
//! or when ro quits, unless something else was copied since. Any app on this
//! Mac can read it until then: that is what a clipboard is.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// The type that says "a secret", which apps look for beside the text
/// (nspasteboard.org).
const CONCEALED: &str = "org.nspasteboard.ConcealedType";

/// The change count of the clipboard as this app last put a secret there.
static HELD: Mutex<Option<isize>> = Mutex::new(None);

/// Puts `text` on `board` for this Mac alone. Its change count then, or None
/// when it was not taken; nothing half-done stays.
fn put_on(board: &NSPasteboard, text: &str) -> Option<isize> {
    // Without this option Universal Clipboard carries it to other devices.
    let count =
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    let marked = board.setString_forType(&NSString::new(), &NSString::from_str(CONCEALED));
    // SAFETY: a constant string AppKit exports, set before any code runs.
    let plain = unsafe { NSPasteboardTypeString };
    if marked && board.setString_forType(&NSString::from_str(text), plain) {
        Some(count)
    } else {
        board.clearContents();
        None
    }
}

/// Empties `board` when nothing else was copied since `count`.
fn clear_if(board: &NSPasteboard, count: isize) {
    if board.changeCount() == count {
        board.clearContents();
    }
}

/// Copies `text`, and clears it `after` that time.
pub(crate) fn put(text: &str, after: Duration) -> bool {
    let Some(count) = put_on(&NSPasteboard::generalPasteboard(), text) else {
        return false;
    };
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = Some(count);
    let waits = std::thread::Builder::new()
        .name("ro-clipboard".into())
        .spawn(move || {
            std::thread::sleep(after);
            clear_if(&NSPasteboard::generalPasteboard(), count);
        });
    if waits.is_err() {
        // It could not promise to clear it, so it does not leave it there.
        clear_now();
        return false;
    }
    true
}

/// Clears a secret still there, as ro quits.
pub(crate) fn clear_now() {
    let held = HELD.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(count) = held {
        clear_if(&NSPasteboard::generalPasteboard(), count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a clipboard of the test's own, never the person's.
    #[test]
    fn a_secret_is_marked_and_goes_only_while_it_is_still_the_last_copy() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        // SAFETY: a constant string AppKit exports, set before any code runs.
        let plain = unsafe { NSPasteboardTypeString };
        let read = || board.stringForType(plain).map(|text| text.to_string());
        let count = put_on(&board, "made up").unwrap();
        assert_eq!(read().as_deref(), Some("made up"));
        let types = board.types().unwrap();
        assert!(types.iter().any(|kind| kind.to_string() == CONCEALED));
        clear_if(&board, count);
        assert_eq!(read(), None);

        let count = put_on(&board, "made up").unwrap();
        board.clearContents();
        assert!(board.setString_forType(&NSString::from_str("the person's"), plain));
        clear_if(&board, count);
        assert_eq!(read().as_deref(), Some("the person's"));
        board.clearContents();
    }
}

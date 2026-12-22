//! The person's page privacy choices as content views read them, and what a
//! page view says about itself, so a request made for the page the person is
//! viewing (its icon) can say the same.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use ro_core::link_privacy::PagePrivacy;

static GLOBAL_PRIVACY_CONTROL: AtomicBool = AtomicBool::new(true);
/// Off until the person's stored choice turns it on.
static REMOVE_TRACKING_CODES: AtomicBool = AtomicBool::new(false);
/// Apple's fraudulent-website warning: on, as Apple ships it, until the
/// person's stored choice turns it off.
static FRAUD_WARNINGS: AtomicBool = AtomicBool::new(true);
/// The user agent a page view reported, where the engine reads it from a
/// built view rather than building it.
static REPORTED_USER_AGENT: RwLock<Option<String>> = RwLock::new(None);
/// Longest user agent kept.
const MAX_USER_AGENT_BYTES: usize = 512;

pub(crate) fn set(privacy: PagePrivacy) {
    GLOBAL_PRIVACY_CONTROL.store(privacy.global_privacy_control, Ordering::Relaxed);
    REMOVE_TRACKING_CODES.store(privacy.remove_tracking_codes, Ordering::Relaxed);
    FRAUD_WARNINGS.store(privacy.fraud_warnings, Ordering::Relaxed);
}

/// Read where a page view is built or a navigation is judged, which today is
/// the Mac engine only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn current() -> PagePrivacy {
    PagePrivacy {
        global_privacy_control: GLOBAL_PRIVACY_CONTROL.load(Ordering::Relaxed),
        remove_tracking_codes: REMOVE_TRACKING_CODES.load(Ordering::Relaxed),
        fraud_warnings: FRAUD_WARNINGS.load(Ordering::Relaxed),
    }
}

/// Keeps the user agent a built page view reports. Printable ASCII only.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn record_user_agent(agent: &str) {
    if agent.is_empty()
        || agent.len() > MAX_USER_AGENT_BYTES
        || !agent.bytes().all(|byte| (0x20..0x7f).contains(&byte))
    {
        return;
    }
    *REPORTED_USER_AGENT
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(agent.to_owned());
}

/// The user agent the person's page views send: on a Mac the Safari string
/// they are built with, elsewhere what a built view reported. `None` until
/// it is known.
pub fn page_user_agent() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        Some(crate::platform::imp::safari_user_agent().to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        REPORTED_USER_AGENT
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_choices_round_trip_and_a_reported_agent_must_be_plain_text() {
        let off = PagePrivacy {
            global_privacy_control: false,
            remove_tracking_codes: false,
            fraud_warnings: false,
        };
        set(off);
        assert_eq!(current(), off);
        set(PagePrivacy::default());
        assert_eq!(current(), PagePrivacy::default());
        assert!(!current().remove_tracking_codes);
        record_user_agent("bad\nagent");
        record_user_agent(&"a".repeat(MAX_USER_AGENT_BYTES + 1));
        let recorded = REPORTED_USER_AGENT.read().unwrap().clone();
        assert!(recorded
            .is_none_or(|agent| !agent.contains('\n') && agent.len() <= MAX_USER_AGENT_BYTES));
    }
}

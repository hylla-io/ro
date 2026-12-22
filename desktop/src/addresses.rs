//! The address fill's Settings: the person's Contacts, asked for and read
//! only for the page that manages addresses. The addresses themselves are a
//! setting (`ro_core::addresses::BOOK_KEY`) the engine follows.
//!
//! The one request for Contacts access runs when the person chooses "Use a
//! contact", never before. Finding a contact returns names and identifiers
//! only; nothing here returns an address, and nothing is kept: the frame
//! stores the identifier the person chose, with a label.

use serde::{Deserialize, Serialize};
use tauri::{Manager as _, WebviewWindow};

use crate::{authorize, CallerPolicy};

/// Whether ro may read the person's Contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ContactsAccessView {
    Allowed,
    Refused,
    NotAsked,
    /// This platform has no Contacts ro can read.
    Unavailable,
}

/// A contact the person may choose: its identifier and name, never more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub(crate) struct ContactChoiceView {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// The identifiers a check reads at most.
const MAX_CHECKED: usize = ro_core::addresses::MAX_IDENTITIES;
/// The word for the person's own card in a check.
#[cfg(target_os = "macos")]
const ME: &str = "me";

#[cfg(target_os = "macos")]
fn access_view(access: ro_engine::contacts::Access) -> ContactsAccessView {
    match access {
        ro_engine::contacts::Access::Allowed => ContactsAccessView::Allowed,
        ro_engine::contacts::Access::Refused => ContactsAccessView::Refused,
        ro_engine::contacts::Access::NotAsked => ContactsAccessView::NotAsked,
    }
}

fn current_access() -> ContactsAccessView {
    #[cfg(target_os = "macos")]
    {
        access_view(ro_engine::contacts::access())
    }
    #[cfg(not(target_os = "macos"))]
    {
        ContactsAccessView::Unavailable
    }
}

/// Reads whether ro may read Contacts. Asks nothing.
#[tauri::command]
#[specta::specta]
pub(crate) fn addresses_contacts_access(caller: WebviewWindow) -> ContactsAccessView {
    if !authorize(&caller, CallerPolicy::Main, "addresses_contacts_access") {
        return ContactsAccessView::Unavailable;
    }
    current_access()
}

/// Shows the system's request for Contacts, when the person was not asked
/// yet, and answers what they chose. Only the person's own press in
/// Settings calls this.
#[tauri::command]
#[specta::specta]
pub(crate) async fn addresses_contacts_request(caller: WebviewWindow) -> ContactsAccessView {
    if !authorize(&caller, CallerPolicy::Main, "addresses_contacts_request")
        || crate::shutdown_started(caller.app_handle())
    {
        return ContactsAccessView::Unavailable;
    }
    let now = current_access();
    if now != ContactsAccessView::NotAsked {
        return now;
    }
    #[cfg(target_os = "macos")]
    {
        let (send, receive) = tokio::sync::oneshot::channel();
        let scheduled = caller.app_handle().run_on_main_thread(move || {
            let send = std::sync::Mutex::new(Some(send));
            let asked = ro_engine::contacts::request(move |_| {
                if let Some(send) = send.lock().ok().and_then(|mut send| send.take()) {
                    let _ = send.send(());
                }
            });
            if !asked {
                eprintln!("addresses: the Contacts request could not be made");
            }
        });
        if scheduled.is_ok() {
            let _ = receive.await;
        }
        current_access()
    }
    #[cfg(not(target_os = "macos"))]
    {
        now
    }
}

/// Contacts whose name matches `query`: identifier and name only.
#[tauri::command]
#[specta::specta]
pub(crate) fn addresses_contacts_find(
    caller: WebviewWindow,
    query: String,
) -> Vec<ContactChoiceView> {
    if !authorize(&caller, CallerPolicy::Main, "addresses_contacts_find") {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    {
        ro_engine::contacts::find(&query)
            .into_iter()
            .map(|found| ContactChoiceView {
                id: found.identifier,
                name: found.name,
            })
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = query;
        Vec::new()
    }
}

/// Which of `ids` name no contact ro can read now: deleted, or Contacts no
/// longer allowed. "me" stands for the person's own card.
#[tauri::command]
#[specta::specta]
pub(crate) fn addresses_contacts_missing(caller: WebviewWindow, ids: Vec<String>) -> Vec<String> {
    if !authorize(&caller, CallerPolicy::Main, "addresses_contacts_missing") {
        return Vec::new();
    }
    let ids: Vec<String> = ids.into_iter().take(MAX_CHECKED).collect();
    #[cfg(target_os = "macos")]
    {
        ids.into_iter()
            .filter(|id| {
                if id == ME {
                    !ro_engine::contacts::has_me()
                } else {
                    !ro_engine::contacts::exists(id)
                }
            })
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        ids
    }
}

/// Hands the engine the stored addresses and whether filling is on, at
/// startup and after either setting changes.
pub(crate) fn apply_setting(key: &str, value: Option<&str>) {
    use ro_core::addresses::{offer_on, AddressBook, BOOK_KEY, OFFER_KEY};
    match key {
        BOOK_KEY => ro_engine::set_address_book(AddressBook::read(value)),
        OFFER_KEY => ro_engine::set_address_offer(offer_on(value)),
        _ => {}
    }
}

/// The address fill's words in the interface language now.
pub(crate) fn apply_language() {
    let english = ro_engine::AddressText::default();
    let text = |key: &str, english: &str| crate::menu_text::message(key, english);
    ro_engine::set_address_text(ro_engine::AddressText {
        chip: crate::menu_text::label(&english.chip),
        help: text("native_address_chip_help", &english.help),
        menu_title: text("native_address_menu_title", &english.menu_title),
        first: text("native_address_menu_first", &english.first),
        filled: text("native_address_filled", &english.filled),
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn contacts_are_asked_for_only_on_request_and_found_by_name_only() {
        let source = include_str!("addresses.rs");
        let body = source.split("#[cfg(test)]").next().unwrap();
        for command in [
            "fn addresses_contacts_access(",
            "fn addresses_contacts_request(",
            "fn addresses_contacts_find(",
            "fn addresses_contacts_missing(",
        ] {
            let rest = body.split(command).nth(1).expect(command);
            assert!(rest.contains("CallerPolicy::Main"), "{command}");
        }
        assert_eq!(body.matches("contacts::request(").count(), 1);
        let request = body
            .split("fn addresses_contacts_request(")
            .nth(1)
            .unwrap()
            .split("#[tauri::command]")
            .next()
            .unwrap();
        assert!(request.contains("ContactsAccessView::NotAsked"));
        // No command hands the frame a card.
        for leak in ["contacts::me(", "contacts::contact(", "postal", "street"] {
            assert!(!body.contains(leak), "{leak}");
        }
    }
}

//! The Help menu. ro has no documentation, release notes or issue tracker on
//! the web yet, so it holds only what the app itself answers: the keyboard
//! shortcuts and the diagnostics; About is the About page of Settings.

use tauri::menu::{
    IsMenuItem, Menu, MenuItem, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder,
    HELP_SUBMENU_ID,
};

use crate::menu_text;

pub(crate) const ABOUT: &str = "settings.about";
pub(crate) const MENU: &str = "help.menu";
/// Opens About, where the diagnostics for a bug report are copied.
pub(crate) const DIAGNOSTICS: &str = "help.diagnostics";

/// Where a Help entry leads on the web. None does yet: ro has no pages of
/// its own, and the pages of the app it is based on are not offered.
pub(crate) fn url(_id: &str) -> Option<&'static str> {
    None
}

type Entries = Vec<Box<dyn IsMenuItem<tauri::Wry>>>;

fn entries(handle: &tauri::AppHandle, shortcuts: &MenuItem<tauri::Wry>) -> tauri::Result<Entries> {
    let diagnostics =
        MenuItemBuilder::with_id(DIAGNOSTICS, menu_text::label("Diagnostics…")).build(handle)?;
    #[cfg_attr(target_os = "macos", allow(unused_mut))]
    let mut entries: Entries = vec![
        Box::new(shortcuts.clone()),
        Box::new(PredefinedMenuItem::separator(handle)?),
        Box::new(diagnostics),
    ];
    // Windows and Linux have no application menu to hold it.
    #[cfg(not(target_os = "macos"))]
    {
        let about = MenuItemBuilder::with_id(ABOUT, menu_text::label("About ro")).build(handle)?;
        entries.push(Box::new(PredefinedMenuItem::separator(handle)?));
        entries.push(Box::new(about));
    }
    Ok(entries)
}

/// With the macOS help-menu id, the system adds its menu search to it.
pub(crate) fn build_menu(
    handle: &tauri::AppHandle,
    shortcuts: &MenuItem<tauri::Wry>,
) -> tauri::Result<Submenu<tauri::Wry>> {
    let entries = entries(handle, shortcuts)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = entries.iter().map(|item| item.as_ref()).collect();
    SubmenuBuilder::with_id(handle, HELP_SUBMENU_ID, menu_text::label("Help"))
        .items(&refs)
        .build()
}

/// The same entries where there is no menu bar to hold them.
pub(crate) fn build_popup(
    handle: &tauri::AppHandle,
    shortcuts: &MenuItem<tauri::Wry>,
) -> tauri::Result<Menu<tauri::Wry>> {
    let entries = entries(handle, shortcuts)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = entries.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(handle, &refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_entry_leads_to_a_page_on_the_web() {
        for id in [
            "help.docs",
            "help.releases",
            "help.issues",
            ABOUT,
            DIAGNOSTICS,
            MENU,
            "browser.settings",
        ] {
            assert_eq!(url(id), None, "{id}");
        }
    }
}

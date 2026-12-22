//! The Help menu. ro has no documentation or release notes on the web yet,
//! so it holds what the app itself answers: the keyboard shortcuts, a fault
//! report or a feature suggestion written in the app's own sheet, and the
//! diagnostics; About is the About page of Settings.

use tauri::menu::{
    IsMenuItem, Menu, MenuItem, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder,
    HELP_SUBMENU_ID,
};

use crate::menu_text;

pub(crate) const ABOUT: &str = "settings.about";
pub(crate) const MENU: &str = "help.menu";
/// Opens About, where the diagnostics for a bug report are copied.
pub(crate) const DIAGNOSTICS: &str = "help.diagnostics";
/// The registry command that opens the frame's sheet for a fault report,
/// from Help, its keys or the launcher. Nothing is sent from it: the person
/// reads every character, then opens GitHub themselves.
pub(crate) const REPORT_FAULT: &str = "report.fault";
/// The same sheet for a feature request.
pub(crate) const ASK_FEATURE: &str = "report.feature";

/// The frame's command for a command that opens the report sheet: the
/// command's own id, which the frame reads.
pub(crate) fn report_sheet(id: &str) -> Option<&'static str> {
    match id {
        REPORT_FAULT => Some(REPORT_FAULT),
        ASK_FEATURE => Some(ASK_FEATURE),
        _ => None,
    }
}

/// Where a Help entry leads on the web. None does yet: ro has no pages of
/// its own, and the pages of the app it is based on are not offered.
pub(crate) fn url(_id: &str) -> Option<&'static str> {
    None
}

type Entries = Vec<Box<dyn IsMenuItem<tauri::Wry>>>;

/// The registry's entries Help holds, built with their current keys.
pub(crate) struct Commands<'a> {
    pub(crate) shortcuts: &'a MenuItem<tauri::Wry>,
    pub(crate) fault: &'a MenuItem<tauri::Wry>,
    pub(crate) feature: &'a MenuItem<tauri::Wry>,
}

fn entries(handle: &tauri::AppHandle, commands: &Commands<'_>) -> tauri::Result<Entries> {
    let diagnostics =
        MenuItemBuilder::with_id(DIAGNOSTICS, menu_text::label("Diagnostics…")).build(handle)?;
    #[cfg_attr(target_os = "macos", allow(unused_mut))]
    let mut entries: Entries = vec![
        Box::new(commands.shortcuts.clone()),
        Box::new(PredefinedMenuItem::separator(handle)?),
        Box::new(commands.fault.clone()),
        Box::new(commands.feature.clone()),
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
    commands: &Commands<'_>,
) -> tauri::Result<Submenu<tauri::Wry>> {
    let entries = entries(handle, commands)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = entries.iter().map(|item| item.as_ref()).collect();
    SubmenuBuilder::with_id(handle, HELP_SUBMENU_ID, menu_text::label("Help"))
        .items(&refs)
        .build()
}

/// The same entries where there is no menu bar to hold them.
pub(crate) fn build_popup(
    handle: &tauri::AppHandle,
    commands: &Commands<'_>,
) -> tauri::Result<Menu<tauri::Wry>> {
    let entries = entries(handle, commands)?;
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
            REPORT_FAULT,
            ASK_FEATURE,
            MENU,
            "browser.settings",
        ] {
            assert_eq!(url(id), None, "{id}");
        }
    }

    #[test]
    fn the_report_commands_open_the_frame_sheet_and_nothing_else() {
        assert_eq!(report_sheet(REPORT_FAULT), Some("report.fault"));
        assert_eq!(report_sheet(ASK_FEATURE), Some("report.feature"));
        for id in [
            DIAGNOSTICS,
            MENU,
            ABOUT,
            "help.reportFault",
            "help.suggestFeature",
            "help.issues",
        ] {
            assert_eq!(report_sheet(id), None, "{id}");
        }
    }

    #[test]
    fn the_report_commands_are_registry_commands_help_holds() {
        for id in [REPORT_FAULT, ASK_FEATURE] {
            let command = ro_core::commands::get(id).expect("registered");
            assert_eq!(command.group, ro_core::commands::Group::Help, "{id}");
        }
    }
}

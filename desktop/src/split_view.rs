//! Exit Split View in the menus: offered only while the focused window shows
//! a split. The shell checks again when it runs, so a menu a beat behind the
//! window only ever offers an exit that does nothing.
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::AppHandle;
use zephium_ipc::ItemsState;

/// The registry command that ends the split in the focused window.
pub(crate) const EXIT: &str = "split.exit";

static SHOWN: AtomicBool = AtomicBool::new(false);

/// Whether the focused window shows a split, as the last items projection said.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

fn splits(state: &ItemsState) -> bool {
    state
        .split_group
        .as_ref()
        .is_some_and(|group| group.members.len() >= 2)
}

/// Follows each items projection. The installed menu bar's item is enabled
/// or greyed in place; menus built on each use read [`shown`].
pub(crate) fn follow(app: &AppHandle, state: &ItemsState) {
    let next = splits(state);
    if SHOWN.swap(next, Ordering::Relaxed) == next {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            if sync(&handle, next).is_err() {
                crate::write_diagnostic(format_args!("menu: exit split view was not applied"));
            }
        });
        if queued.is_err() {
            crate::write_diagnostic(format_args!("menu: exit split view was not applied"));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// One section of the menu bar, as far as the exit is concerned: the seam
/// between the rule below and tauri's menus, so the rule is tested with a
/// hand-written fake.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
trait Section {
    /// Enables or greys this section's Exit Split View item; false when the
    /// section holds none.
    fn set_exit_enabled(&self, enabled: bool) -> tauri::Result<bool>;
}

#[cfg(target_os = "macos")]
impl Section for tauri::menu::Submenu<tauri::Wry> {
    fn set_exit_enabled(&self, enabled: bool) -> tauri::Result<bool> {
        match self.get(EXIT) {
            Some(tauri::menu::MenuItemKind::MenuItem(item)) => {
                item.set_enabled(enabled)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// Sets the exit in every section that holds one; the count it set.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn apply<S: Section>(sections: &[S], enabled: bool) -> tauri::Result<usize> {
    let mut set = 0;
    for section in sections {
        if section.set_exit_enabled(enabled)? {
            set += 1;
        }
    }
    Ok(set)
}

/// Enables or greys the installed menu bar's item. Main thread only.
#[cfg(target_os = "macos")]
fn sync(app: &AppHandle, enabled: bool) -> tauri::Result<()> {
    use tauri::menu::MenuItemKind;

    let Some(menu) = app.menu() else {
        return Ok(());
    };
    let sections: Vec<_> = menu
        .items()?
        .into_iter()
        .filter_map(|entry| match entry {
            MenuItemKind::Submenu(section) => Some(section),
            _ => None,
        })
        .collect();
    apply(&sections, enabled)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(members: &[&str]) -> ItemsState {
        ItemsState {
            projection_revision: "1".into(),
            profile: None,
            spaces: Vec::new(),
            active_space_id: None,
            nodes: Vec::new(),
            tabs: Vec::new(),
            active: None,
            split_group: (!members.is_empty()).then(|| zephium_ipc::SplitGroupView {
                members: members.iter().map(|id| (*id).to_owned()).collect(),
            }),
            login_sets: Vec::new(),
            login_sets_available: true,
            protection_available: true,
            store_ask: None,
        }
    }

    #[test]
    fn only_a_group_of_two_or_more_is_a_split_to_exit() {
        assert!(!splits(&items(&[])));
        assert!(!splits(&items(&["a"])));
        assert!(splits(&items(&["a", "b"])));
        assert!(splits(&items(&["a", "b", "c"])));
    }

    /// A section with or without the exit; records what it was told.
    struct Fake {
        holds: bool,
        enabled: std::cell::Cell<Option<bool>>,
    }

    impl Section for Fake {
        fn set_exit_enabled(&self, enabled: bool) -> tauri::Result<bool> {
            if self.holds {
                self.enabled.set(Some(enabled));
            }
            Ok(self.holds)
        }
    }

    fn section(holds: bool) -> Fake {
        Fake {
            holds,
            enabled: std::cell::Cell::new(None),
        }
    }

    #[test]
    fn the_menu_bar_enables_and_greys_every_exit_it_holds() {
        let sections = [section(false), section(true), section(false), section(true)];
        assert_eq!(apply(&sections, true).unwrap(), 2);
        let seen = || sections.iter().map(|s| s.enabled.get()).collect::<Vec<_>>();
        assert_eq!(seen(), [None, Some(true), None, Some(true)]);
        assert_eq!(apply(&sections, false).unwrap(), 2);
        assert_eq!(seen(), [None, Some(false), None, Some(false)]);
        assert_eq!(apply::<Fake>(&[], true).unwrap(), 0);
    }

    #[test]
    fn the_exit_is_a_registered_command() {
        let command = zephium_core::commands::get(EXIT).expect("exit split view command");
        assert_eq!(command.title, "Exit Split View");
    }
}

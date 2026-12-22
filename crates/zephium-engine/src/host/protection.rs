//! What each page's room gives it ([`EffectiveProtection`]), kept with the
//! view so its navigation and layout can read it. The shell sends it when it
//! builds the view and again whenever the room, an app setting or the tab's
//! room changes; nothing reloads.

use super::EngineHost;
use zephium_core::ids::ItemId;
use zephium_core::protection::EffectiveProtection;

/// Whether this platform keeps room protection for its views. Where it does
/// not, the frame offers no protection choices.
pub(crate) const PLATFORM_HAS_ROOM_PROTECTION: bool = cfg!(target_os = "macos");

impl EngineHost {
    /// Keeps `protection` for a view this host just made or adopted.
    pub(super) fn keep_view_protection(&mut self, id: ItemId, protection: EffectiveProtection) {
        self.view_protections.insert(id, protection);
    }

    /// What the view's room now gives it. A view that is gone keeps
    /// nothing.
    pub(crate) fn set_view_protection(&mut self, id: ItemId, protection: EffectiveProtection) {
        if self.views.contains_key(&id) {
            self.view_protections.insert(id, protection);
            self.give_view_protection(id);
        }
    }

    /// Hands a live view's navigations what is kept for it, so its next
    /// navigation follows it with no reload.
    pub(super) fn give_view_protection(&self, id: ItemId) {
        #[cfg(target_os = "macos")]
        if let (Some(view), Some(protection)) =
            (self.views.get(&id), self.view_protections.get(&id))
        {
            view.protection.set(Some(*protection));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = id;
    }
}

//! What each page's room gives it ([`EffectiveProtection`]), kept with the
//! view so its navigation and layout can read it. The shell sends it when it
//! builds the view and again whenever the room, an app setting or the tab's
//! room changes; nothing reloads.

use super::EngineHost;
use ro_core::ids::ItemId;
use ro_core::protection::EffectiveProtection;

/// Whether this platform keeps room protection for its views. Where it does
/// not, the frame offers no protection choices.
pub(crate) const PLATFORM_HAS_ROOM_PROTECTION: bool = cfg!(target_os = "macos");

impl EngineHost {
    /// The room the page of view `id` is in now. It is kept even before
    /// the view is built, which then starts with it.
    pub(crate) fn set_view_room(&mut self, id: ItemId, room: Option<ro_core::ids::SpaceId>) {
        self.view_rooms.insert(id, room);
        self.give_view_room(id);
    }

    /// Hands the view's address fill its room, and whether the room is
    /// strict: which address the page is offered first follows them.
    fn give_view_room(&self, id: ItemId) {
        #[cfg(target_os = "macos")]
        if let Some(fill) = self
            .views
            .get(&id)
            .and_then(|view| view.address_fill.as_ref())
        {
            let room = self.view_rooms.get(&id).copied().flatten();
            let strict = self
                .view_protections
                .get(&id)
                .is_some_and(|protection| protection.strict);
            fill.set_room(room.map(|room| room.to_string()), strict);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = id;
    }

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
            #[cfg(target_os = "macos")]
            self.relayout_rounding(id);
            #[cfg(target_os = "macos")]
            self.optional_lists_changed(id);
        }
    }

    /// The hosts view `id` opens without https although its room warns
    /// first, replacing what it had. Only memory holds them.
    pub(crate) fn set_insecure_hosts(&mut self, id: ItemId, hosts: Vec<String>) {
        #[cfg(target_os = "macos")]
        if let Some(view) = self.views.get(&id) {
            if let Ok(mut kept) = view.insecure_hosts.try_borrow_mut() {
                *kept = hosts;
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (id, hosts);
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
        self.give_view_room(id);
        #[cfg(not(target_os = "macos"))]
        let _ = id;
    }
}

/// Rounded page size: a page in a room that rounds it shows at a common size,
/// centred in its pane (`ro_core::letterbox`). The stage lays it out;
/// the host tells it which pages round and lays them out again when what
/// the size depends on changes.
#[cfg(target_os = "macos")]
impl EngineHost {
    /// The pages among `ids` whose room rounds the page size.
    pub(super) fn rounded_pages(&self, ids: &[ItemId]) -> std::collections::HashSet<ItemId> {
        ids.iter()
            .copied()
            .filter(|id| {
                self.view_protections
                    .get(id)
                    .is_some_and(|protection| protection.round_page_size)
            })
            .collect()
    }

    /// Whether `window` keeps every page at its whole pane: while it shows
    /// Work.
    pub(crate) fn hold_page_rounding(&mut self, window: ro_core::ids::WindowId, held: bool) {
        let changed = if held {
            self.page_rounding_held.insert(window)
        } else {
            self.page_rounding_held.remove(&window)
        };
        // A layout already queued may run before or after this; whichever
        // comes last places the pages by it.
        if let Some(stage) = changed.then(|| self.stages.get(&window).cloned()).flatten() {
            let ids = stage.attached_items().unwrap_or_default();
            if stage.set_rounding(self.rounded_pages(&ids), held) {
                stage.relayout();
            }
        }
    }

    /// Whether the pages of `window` keep their whole pane.
    pub(super) fn page_rounding_held(&self, window: ro_core::ids::WindowId) -> bool {
        self.page_rounding_held.contains(&window)
    }

    /// Lays `id` out again wherever it shows, after its zoom or its room's
    /// choice changed. No motion: the page takes its new frame at once.
    pub(super) fn relayout_rounding(&self, id: ItemId) {
        let stages: Vec<_> = self
            .stages
            .iter()
            .filter(|(_, stage)| stage.has_view(id))
            .map(|(window, stage)| (*window, stage.clone()))
            .collect();
        for (window, stage) in stages {
            let ids = stage.attached_items().unwrap_or_default();
            let changed =
                stage.set_rounding(self.rounded_pages(&ids), self.page_rounding_held(window));
            if changed || stage.rounds(id) {
                stage.relayout();
            }
        }
    }

    /// Tells the shell the size `id` now shows at, through the view's own
    /// permit so a page since replaced tells nothing.
    pub(super) fn report_page_size(&self, id: ItemId, size: Option<(u32, u32)>) {
        if let Some(view) = self.views.get(&id) {
            view.event_permit.emit(
                &self.sink,
                ro_core::ports::engine::EngineEvent::PageSizeRounded { id, size },
            );
        }
    }
}

//! Room protection: what each page's room gives it. The shell resolves it
//! per tab from the tab's room and the app's settings with the one core rule
//! ([`ro_core::protection::resolve`]), passes it when it builds a view,
//! and sends each live view what changed when a room's choice, an app
//! setting or a tab's room changes. Nothing ever reloads for it.

use super::*;
use ro_core::protection::{
    resolve, Choice, EffectiveProtection, ProtectionDefaults, ProtectionOption, RoomProtection,
};
use ro_ipc::RoomProtectionRowView;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct ProtectionState {
    /// The app's setting for each option, what a room on Inherit uses.
    pub(super) defaults: ProtectionDefaults,
    /// What each live view last got, so only a change is sent.
    sent: std::cell::RefCell<HashMap<ItemId, EffectiveProtection>>,
    /// Whether each window keeps its pages at their whole pane, as last sent.
    held: std::cell::RefCell<HashMap<WindowId, bool>>,
    /// The room each live view was last told it is in.
    rooms: std::cell::RefCell<HashMap<ItemId, Option<SpaceId>>>,
    /// The common size each page shows at, in CSS pixels, while its room
    /// rounds the page size; as the engine reports it.
    rounded_sizes: std::cell::RefCell<HashMap<ItemId, (u32, u32)>>,
}

/// The app's settings after `key` was stored as `value`, or None when
/// `key` is not one of them. Tracking codes use the existing app-wide
/// choice.
pub(super) fn defaults_after(
    defaults: ProtectionDefaults,
    key: &str,
    value: &str,
) -> Option<ProtectionDefaults> {
    use ro_core::preferences as prefs;
    let read =
        ProtectionDefaults::from_settings(|stored| (stored == key).then(|| value.to_owned()));
    let mut next = defaults;
    match key {
        prefs::ROUND_PAGE_SIZE_KEY => next.round_page_size = read.round_page_size,
        prefs::STRICT_KEY => next.strict = read.strict,
        prefs::BLOCK_COOKIE_BANNERS_KEY => next.cookie_banners = read.cookie_banners,
        prefs::HTTPS_WARNING_KEY => next.https_warning = read.https_warning,
        ro_core::link_privacy::REMOVE_TRACKING_CODES_KEY => {
            next.tracking_codes = read.tracking_codes
        }
        _ => return None,
    }
    Some(next)
}

/// The editor's rows for a room: one per option, in the core's order.
pub(super) fn protection_rows(
    room: &RoomProtection,
    defaults: &ProtectionDefaults,
) -> Vec<RoomProtectionRowView> {
    let effective = resolve(room, defaults, None);
    ProtectionOption::ALL
        .into_iter()
        .map(|option| {
            let app_default = match option {
                ProtectionOption::RoundPageSize => defaults.round_page_size,
                ProtectionOption::Strict => defaults.strict,
                ProtectionOption::TrackingCodes => defaults.tracking_codes,
                ProtectionOption::CookieBanners => defaults.cookie_banners,
                ProtectionOption::HttpsWarning => defaults.https_warning,
                // No app setting: a room that has not chosen it is off.
                ProtectionOption::ForgetOnQuit => false,
            };
            RoomProtectionRowView {
                option: option.into(),
                choice: room.get(option).into(),
                app_default,
                on: effective.get(option),
                forced_by_strict: effective.strict
                    && matches!(
                        option,
                        ProtectionOption::TrackingCodes
                            | ProtectionOption::CookieBanners
                            | ProtectionOption::HttpsWarning
                    ),
            }
        })
        .collect()
}

impl Shell {
    /// Whether this platform keeps room protection for its views.
    pub(super) fn protection_available(&self) -> bool {
        self.engine.has_room_protection()
    }

    /// The choices a page follows: its room's. A mini window's page follows
    /// the app's settings until it joins a room.
    fn room_protection_of(&self, id: ItemId) -> RoomProtection {
        match self.items.get(id).map(|item| item.placement) {
            Some(Placement::Favorites { space } | Placement::Space { space, .. }) => self
                .spaces
                .get(space)
                .map(|space| space.protection)
                .unwrap_or_default(),
            _ => RoomProtection::default(),
        }
    }

    /// The room whose choices the page of item `id` follows, for the
    /// frame; None for a page in no room.
    pub(super) fn room_view(&self, id: ItemId) -> Option<String> {
        match self.items.get(id).map(|item| item.placement) {
            Some(Placement::Favorites { space } | Placement::Space { space, .. }) => {
                Some(space.to_string())
            }
            _ => None,
        }
    }

    /// The room the page of item `id` is in; None for a page in no room.
    fn room_of(&self, id: ItemId) -> Option<SpaceId> {
        match self.items.get(id).map(|item| item.placement) {
            Some(Placement::Favorites { space } | Placement::Space { space, .. }) => Some(space),
            _ => None,
        }
    }

    /// What a page of item `id` gets now.
    pub(super) fn protection_of(&self, id: ItemId) -> EffectiveProtection {
        resolve(
            &self.room_protection_of(id),
            &self.protection.defaults,
            None,
        )
    }

    /// The rows the editor shows for `space`; none where this platform
    /// keeps no protection.
    pub(super) fn protection_rows_of(&self, space: &Space) -> Vec<RoomProtectionRowView> {
        if !self.protection_available() {
            return Vec::new();
        }
        let mut rows = protection_rows(&space.protection, &self.protection.defaults);
        // Forget on quit is the store's: on when any room on the same
        // sign-ins chose it, and never offered where nothing is kept.
        if self.room_can_forget(space) {
            let forgets = self.room_forgets(space);
            for row in &mut rows {
                if row.option == ro_ipc::ProtectionOptionView::ForgetOnQuit {
                    row.on = forgets;
                }
            }
        } else {
            rows.retain(|row| row.option != ro_ipc::ProtectionOptionView::ForgetOnQuit);
        }
        rows
    }

    /// A view was asked for with `protection`.
    pub(super) fn protection_given(&self, id: ItemId, protection: EffectiveProtection) {
        if let Ok(mut sent) = self.protection.sent.try_borrow_mut() {
            sent.insert(id, protection);
        }
    }

    /// Sends each live view whose room now gives it something else what it
    /// gets; forgets views that are gone. Cheap when nothing changed: it
    /// resolves each live view and sends nothing.
    pub(super) fn reconcile_view_protection(&self) {
        let Ok(mut sent) = self.protection.sent.try_borrow_mut() else {
            return;
        };
        let live: HashSet<ItemId> = self.items.view_ids().into_iter().collect();
        sent.retain(|id, _| live.contains(id));
        if let Ok(mut sizes) = self.protection.rounded_sizes.try_borrow_mut() {
            sizes.retain(|id, _| live.contains(id));
        }
        for id in live {
            let now = self.protection_of(id);
            if sent.get(&id) == Some(&now) {
                continue;
            }
            // A view the engine no longer admits is built again with what
            // its room gives it then.
            let _ = self.engine.set_view_protection(id, now);
            sent.insert(id, now);
        }
        drop(sent);
        self.reconcile_insecure_hosts();
        self.reconcile_view_rooms();
    }

    /// Tells each live view whose room changed which room it is in now;
    /// forgets views that are gone. A view the engine did not admit yet is
    /// told again on the next pass.
    fn reconcile_view_rooms(&self) {
        let Ok(mut rooms) = self.protection.rooms.try_borrow_mut() else {
            return;
        };
        let live: HashSet<ItemId> = self.items.view_ids().into_iter().collect();
        rooms.retain(|id, _| live.contains(id));
        for id in live {
            let now = self.room_of(id);
            if rooms.get(&id) == Some(&now) {
                continue;
            }
            if self.engine.set_view_room(id, now) != NativeDispatch::Rejected {
                rooms.insert(id, now);
            }
        }
    }

    /// An app setting was stored. A protection default that changed reaches
    /// the pages of every room that uses it, and the editor's rows.
    pub(super) fn apply_protection_setting(&mut self, key: &str, value: &str) {
        let Some(next) = defaults_after(self.protection.defaults, key, value) else {
            return;
        };
        if next == self.protection.defaults {
            return;
        }
        self.protection.defaults = next;
        self.project_items();
    }

    /// One protection option of a room of the focused profile. Persisted and
    /// projected; the room's pages get it without a reload.
    pub(super) fn set_space_protection(
        &mut self,
        profile: ProfileId,
        id: SpaceId,
        option: ProtectionOption,
        choice: Choice,
    ) -> OperationDisposition {
        if !self.protection_available() {
            return operation_result(
                OperationOutcome::Rejected,
                OperationReason::UnsupportedCommand,
            );
        }
        if !self.owned_space(profile, id) {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope);
        }
        // A private window's room keeps nothing, so it has nothing to forget.
        let keeps_nothing = self
            .spaces
            .get(id)
            .is_some_and(|space| !self.room_can_forget(space));
        if option == ProtectionOption::ForgetOnQuit && keeps_nothing {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope);
        }
        match self.spaces.set_protection(id, option, choice) {
            Ok(true) => {
                if option == ProtectionOption::ForgetOnQuit && choice != Choice::On {
                    self.forget_turned_off(id);
                }
                self.schedule_persist();
                self.project_items();
                operation_result(OperationOutcome::Applied, OperationReason::MutationApplied)
            }
            Ok(false) => operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged),
            Err(_) => operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope),
        }
    }

    /// Whether the pages of `window` keep their whole pane even where their
    /// room rounds the page size. Sent only when it changes.
    pub(super) fn hold_page_rounding(&self, window: WindowId, held: bool) {
        let Ok(mut sent) = self.protection.held.try_borrow_mut() else {
            return;
        };
        if sent.get(&window) != Some(&held) {
            sent.insert(window, held);
            let _ = self.engine.hold_page_rounding(window, held);
        }
    }

    /// The engine says page `id` now shows at `size`, or at its whole pane.
    pub(super) fn on_page_size_rounded(&self, id: ItemId, size: Option<(u32, u32)>) {
        let Ok(mut sizes) = self.protection.rounded_sizes.try_borrow_mut() else {
            return;
        };
        let before = match size {
            Some(size) if self.items.tab(id).is_some() => sizes.insert(id, size),
            _ => sizes.remove(&id),
        };
        drop(sizes);
        if before != size {
            self.project_tab(id);
        }
    }

    /// The site info line for page `id`: the size it is rounded to.
    pub(super) fn rounded_size_view(&self, id: ItemId) -> Option<ro_ipc::PageSizeView> {
        self.protection
            .rounded_sizes
            .try_borrow()
            .ok()?
            .get(&id)
            .map(|&(width, height)| ro_ipc::PageSizeView { width, height })
    }

    /// Reloads every open page of a room of the focused profile, and nothing
    /// else: the button after a protection change.
    pub(super) fn reload_space_pages(
        &mut self,
        profile: ProfileId,
        id: SpaceId,
    ) -> OperationDisposition {
        if !self.owned_space(profile, id) {
            return operation_result(OperationOutcome::Rejected, OperationReason::InvalidScope);
        }
        let views = self.space_views(id);
        if views.is_empty() {
            return operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged);
        }
        let mut native = NativeWork::default();
        for view in views {
            native.record(self.engine.reload(view));
        }
        mutation_result(native)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ro_core::link_privacy::REMOVE_TRACKING_CODES_KEY;
    use ro_core::preferences::{
        BLOCK_COOKIE_BANNERS_KEY, HTTPS_WARNING_KEY, ROUND_PAGE_SIZE_KEY, STRICT_KEY,
    };
    use ro_ipc::{ProtectionChoiceView, ProtectionOptionView};

    #[test]
    fn each_app_setting_changes_only_its_own_default() {
        let none = ProtectionDefaults::default();
        let on = |edit: fn(&mut ProtectionDefaults)| {
            let mut defaults = none;
            edit(&mut defaults);
            defaults
        };
        for (key, value, want) in [
            (
                ROUND_PAGE_SIZE_KEY,
                "true",
                Some(on(|d| d.round_page_size = true)),
            ),
            (STRICT_KEY, "true", Some(on(|d| d.strict = true))),
            (
                BLOCK_COOKIE_BANNERS_KEY,
                "true",
                Some(on(|d| d.cookie_banners = true)),
            ),
            (
                REMOVE_TRACKING_CODES_KEY,
                "true",
                Some(on(|d| d.tracking_codes = true)),
            ),
            (
                HTTPS_WARNING_KEY,
                "true",
                Some(on(|d| d.https_warning = true)),
            ),
            (HTTPS_WARNING_KEY, "on", Some(none)),
            (STRICT_KEY, "false", Some(none)),
            // Anything but "true" is off.
            (STRICT_KEY, "yes", Some(none)),
            ("privacy.global-privacy-control", "true", None),
            ("ui.theme", "nord", None),
        ] {
            assert_eq!(defaults_after(none, key, value), want, "{key}={value}");
        }
        let all = ProtectionDefaults {
            round_page_size: true,
            strict: true,
            tracking_codes: true,
            cookie_banners: true,
            https_warning: true,
        };
        assert_eq!(
            defaults_after(all, STRICT_KEY, "false"),
            Some(ProtectionDefaults {
                strict: false,
                ..all
            })
        );
    }

    #[test]
    fn the_editor_rows_name_the_choice_the_default_and_what_strict_forces() {
        let row = |option, choice, app_default, on, forced_by_strict| RoomProtectionRowView {
            option,
            choice,
            app_default,
            on,
            forced_by_strict,
        };
        use ProtectionChoiceView as C;
        use ProtectionOptionView as O;
        let defaults = ProtectionDefaults {
            cookie_banners: true,
            ..ProtectionDefaults::default()
        };
        assert_eq!(
            protection_rows(&RoomProtection::default(), &defaults),
            [
                row(O::RoundPageSize, C::Inherit, false, false, false),
                row(O::Strict, C::Inherit, false, false, false),
                row(O::TrackingCodes, C::Inherit, false, false, false),
                row(O::CookieBanners, C::Inherit, true, true, false),
                row(O::HttpsWarning, C::Inherit, false, false, false),
                // No app setting, and strict never forces it.
                row(O::ForgetOnQuit, C::Inherit, false, false, false),
            ]
        );
        let bank = RoomProtection {
            round_page_size: Choice::On,
            strict: Choice::On,
            cookie_banners: Choice::Off,
            ..RoomProtection::default()
        };
        assert_eq!(
            protection_rows(&bank, &defaults),
            [
                row(O::RoundPageSize, C::On, false, true, false),
                row(O::Strict, C::On, false, true, false),
                row(O::TrackingCodes, C::Inherit, false, true, true),
                row(O::CookieBanners, C::Off, true, true, true),
                row(O::HttpsWarning, C::Inherit, false, true, true),
                row(O::ForgetOnQuit, C::Inherit, false, false, false),
            ]
        );
        let warned = RoomProtection {
            https_warning: Choice::On,
            ..RoomProtection::default()
        };
        assert_eq!(
            protection_rows(&warned, &defaults)[4],
            row(O::HttpsWarning, C::On, false, true, false)
        );
    }
}

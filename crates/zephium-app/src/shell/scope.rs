//! Profile, space, and item authorization scope helpers.

use super::*;
use zephium_core::logins::Jar;

/// What moving a page from one store to another asks of its view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreMove {
    /// Both stores are the same: the live page simply moves.
    Same,
    /// The page must be rebuilt in the other store, which may sign it out,
    /// so the person is asked first.
    Other,
    /// A page never crosses profiles, and a private page never leaves its
    /// private store.
    Refused,
}

/// Plain data: whether a page now in `from` may live in `to`, and at
/// what cost.
pub(crate) fn store_move(from: Partition, to: Partition) -> StoreMove {
    let private = |partition| matches!(partition, Partition::Ephemeral(_));
    if from.profile() != to.profile() || private(from) != private(to) {
        StoreMove::Refused
    } else if from.store_identifier() == to.store_identifier() {
        StoreMove::Same
    } else {
        StoreMove::Other
    }
}

impl Shell {
    /// Extensions may address Browse tabs throughout their profile, but never
    /// the tab currently borrowed or owned by the Work pane, nor a tab of a
    /// sign-in set: extensions run only with the profile's own sign-ins.
    /// Agent contexts have separate identities and are never members of
    /// `items`.
    pub(super) fn extension_tab_in_scope(&self, id: ItemId, profile: ProfileId) -> bool {
        !self.profile_deletion_quarantines(profile)
            && self.profile_of_item(id) == Some(profile)
            && self.items.tab(id).is_some()
            && self.jar_of_item(id).is_main()
            && self.work_pane.as_ref().is_none_or(|pane| pane.tab != id)
    }

    pub(super) fn profile_of_item(&self, id: ItemId) -> Option<ProfileId> {
        match self.items.get(id)?.placement {
            Placement::Favorites { space } | Placement::Space { space, .. } => {
                self.spaces.get(space).map(|s| s.profile)
            }
            Placement::Mini { profile, .. } => Some(profile),
        }
    }

    /// The cookie jar an item's page uses: its space's, or for a mini
    /// window's page the jar it opened in.
    pub(super) fn jar_of_item(&self, id: ItemId) -> Jar {
        match self.items.get(id).map(|item| item.placement) {
            Some(Placement::Favorites { space } | Placement::Space { space, .. }) => {
                self.spaces.get(space).map_or(Jar::Main, |space| space.jar)
            }
            Some(Placement::Mini { jar, .. }) => jar,
            None => Jar::Main,
        }
    }

    /// The store a page of `space` uses, if the space exists.
    pub(super) fn space_partition(&self, space: SpaceId) -> Option<Partition> {
        let space = self.spaces.get(space)?;
        Some(self.partition_for(space.profile, space.jar))
    }

    /// A space is an authorization boundary for UI-directed item IDs: its
    /// Essentials and its tabs both require an exact match.
    pub(super) fn item_in_scope(&self, id: ItemId, profile: ProfileId, space: SpaceId) -> bool {
        if self.profile_deletion_quarantines(profile) {
            return false;
        }
        if self
            .spaces
            .get(space)
            .is_none_or(|candidate| candidate.profile != profile)
        {
            return false;
        }
        let Some(item) = self.items.get(id).filter(|item| item.tab().is_some()) else {
            return false;
        };
        match item.placement {
            Placement::Favorites { space: item_space }
            | Placement::Space {
                space: item_space, ..
            } => item_space == space,
            // A mini window's page answers only to that window.
            Placement::Mini { .. } => false,
        }
    }

    pub(super) fn item_in_focused_scope(&self, id: ItemId) -> bool {
        self.windows
            .focused()
            .is_some_and(|win| self.item_in_scope(id, win.profile, win.space))
    }

    pub(super) fn pane_in_scope(&self, tree: &Pane, profile: ProfileId, space: SpaceId) -> bool {
        let tabs = tree.tabs();
        tabs.len() <= MAX_VISIBLE_PANES
            && tabs.into_iter().all(|id| {
                self.item_in_scope(id, profile, space)
                    && self
                        .items
                        .tab(id)
                        .is_some_and(|tab| tab.content == zephium_core::item::TabContent::Web)
            })
    }

    pub(super) fn partition_of(&self, id: ItemId) -> Partition {
        let profile = self
            .profile_of_item(id)
            .or_else(|| self.windows.focused().map(|w| w.profile))
            .unwrap_or_else(|| {
                self.profiles
                    .default_profile()
                    .unwrap_or(ProfileId::from(0))
            });
        self.partition_for(profile, self.jar_of_item(id))
    }

    /// The store for pages of `profile` in `jar`. A private profile always
    /// keeps its own ephemeral store, and a set the profile does not own, or
    /// that is gone, falls back to the profile's own store.
    pub(super) fn partition_for(&self, profile: ProfileId, jar: Jar) -> Partition {
        let main = self.partition_of_profile(profile);
        match (main, jar) {
            (Partition::Default(_) | Partition::Persistent(_), Jar::Set(set))
                if self.logins.admits(profile, jar) =>
            {
                Partition::Jar(profile, set)
            }
            _ => main,
        }
    }

    pub(super) fn partition_of_profile(&self, profile: ProfileId) -> Partition {
        match self.profiles.get(profile).map(|p| p.kind) {
            Some(ProfileKind::Named) => Partition::Persistent(profile),
            Some(ProfileKind::Incognito) => Partition::Ephemeral(profile),
            Some(ProfileKind::Default) | None => Partition::Default(profile),
        }
    }

    pub(super) fn tab_metadata(
        &self,
        profile: ProfileId,
        ids: &[ItemId],
    ) -> Vec<crate::TabMetadata> {
        ids.iter()
            .filter(|id| self.profile_of_item(**id) == Some(profile))
            .filter_map(|id| {
                let tab = self.items.tab(*id)?;
                Some(crate::TabMetadata {
                    id: *id,
                    title: tab.title.clone(),
                    url: tab.url.as_ref().map(|url| url.to_string()),
                })
            })
            .collect()
    }

    /// The open tabs of the focused window, when it shows `profile`.
    pub(super) fn window_tabs(&self, profile: ProfileId) -> Vec<crate::TabMetadata> {
        let Some(window) = self
            .windows
            .focused()
            .filter(|window| window.profile == profile)
        else {
            return Vec::new();
        };
        let ids = self.today_tabs(window.space);
        self.tab_metadata(profile, &ids)
    }

    /// Tabs in the order the sidebar reads top to bottom: Essentials, pinned
    /// (folders opened in place), then today. Keyboard selection and cycling
    /// walk this one list so a pinned tab is never a dead end.
    pub(super) fn keyboard_tabs(&self, space: SpaceId) -> Vec<ItemId> {
        let mut ordered = self.placement_tabs(Placement::Favorites { space });
        ordered.extend(self.placement_tabs(Placement::Space {
            space,
            section: SpaceSection::Pinned,
        }));
        ordered.extend(self.regular_tabs(space));
        ordered
    }

    /// The tabs of a space's Today section in sidebar order, folders opened
    /// in place: the ones a closing tab may hand the window to.
    pub(super) fn regular_tabs(&self, space: SpaceId) -> Vec<ItemId> {
        self.placement_tabs(Placement::Space {
            space,
            section: SpaceSection::Today,
        })
    }

    fn placement_tabs(&self, placement: Placement) -> Vec<ItemId> {
        let mut ordered = Vec::new();
        let mut pending: Vec<ItemId> = self.items.roots(placement).iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            if self.items.tab(id).is_some() {
                ordered.push(id);
            } else {
                pending.extend(self.items.children(id).iter().rev().copied());
            }
        }
        ordered
    }

    pub(super) fn today_tabs(&self, space: SpaceId) -> Vec<ItemId> {
        self.items
            .roots(Placement::Space {
                space,
                section: SpaceSection::Today,
            })
            .iter()
            .copied()
            .filter(|id| self.items.tab(*id).is_some())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zephium_core::ids::LoginSetId;

    #[test]
    fn a_move_keeps_its_view_only_within_one_store() {
        let me = ProfileId::from(1);
        let you = ProfileId::from(2);
        let work = LoginSetId::from(3 << 100);
        let play = LoginSetId::from(4 << 100);
        let cases = [
            (
                Partition::Default(me),
                Partition::Default(me),
                StoreMove::Same,
            ),
            (
                Partition::Persistent(me),
                Partition::Persistent(me),
                StoreMove::Same,
            ),
            (
                Partition::Jar(me, work),
                Partition::Jar(me, work),
                StoreMove::Same,
            ),
            (
                Partition::Ephemeral(me),
                Partition::Ephemeral(me),
                StoreMove::Same,
            ),
            (
                Partition::Persistent(me),
                Partition::Jar(me, work),
                StoreMove::Other,
            ),
            (
                Partition::Jar(me, work),
                Partition::Default(me),
                StoreMove::Other,
            ),
            (
                Partition::Jar(me, work),
                Partition::Jar(me, play),
                StoreMove::Other,
            ),
            // A private page never leaves its store, nor does one enter it.
            (
                Partition::Ephemeral(me),
                Partition::Persistent(me),
                StoreMove::Refused,
            ),
            (
                Partition::Jar(me, work),
                Partition::Ephemeral(me),
                StoreMove::Refused,
            ),
            // Nor does a page cross profiles.
            (
                Partition::Persistent(me),
                Partition::Persistent(you),
                StoreMove::Refused,
            ),
            (
                Partition::Jar(me, work),
                Partition::Jar(you, work),
                StoreMove::Refused,
            ),
        ];
        for (from, to, expected) in cases {
            assert_eq!(store_move(from, to), expected, "{from:?} to {to:?}");
        }
    }
}

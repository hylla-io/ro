//! The focused profile's spaces: making, editing, ordering, deleting and
//! switching them, and moving a tab from one to another. A space owns its
//! Essentials, pinned tabs and open tabs alike.

use super::scope::{store_move, StoreMove};
use super::*;
use crate::{JarChoice, SpaceCommand};
use std::collections::HashMap;
use zephium_core::ids::LoginSetId;
use zephium_core::logins::{Jar, LoginSetError};
use zephium_core::spaces::{SpaceIcon, SpaceLook, SpaceTheme};
use zephium_ipc::{SpaceIconView, SpaceThemeView};

/// A question the shell waits on before a page reloads in other sign-ins.
/// One at a time: a newer one replaces it.
#[derive(Clone, Debug)]
pub(super) struct StoreAsk {
    pub(super) serial: u64,
    pub(super) profile: ProfileId,
    pub(super) action: StoreAskAction,
}

/// What a yes to a [`StoreAsk`] does.
#[derive(Clone, Debug)]
pub(super) enum StoreAskAction {
    /// Tabs moving to `space`, one question for them all.
    MoveTabs { tabs: Vec<ItemId>, space: SpaceId },
    /// Only the sign-ins: a name or look given with them applied at once,
    /// so a late yes never undoes a later rename.
    ChangeJar { space: SpaceId, jar: JarChoice },
    /// A mini window's page joining a space of other sign-ins. `store` is
    /// the store the question names: a yes agrees to that one only.
    MiniToMain {
        window: WindowId,
        target: Option<SpaceId>,
        store: Option<Partition>,
    },
}

/// How many times a rebuilt page's new view is asked for while its old
/// view still closes, before the page shows its failure instead.
const STORE_REBUILD_ATTEMPTS: u8 = 20;
const STORE_REBUILD_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

/// The most tabs one move to another space takes: a selection never holds
/// more than a window's tabs.
const MAX_MOVED_TABS: usize = zephium_core::session::MAX_SESSION_ITEMS;

/// The notice that a move left some pages behind, with their count.
pub(super) const UNMOVED_PAGES_COMMAND: &str = "tabs.unmoved=";

/// How many tabs of a space the switcher stacks icons for.
pub(super) const SPACE_PREVIEWS: usize = 3;

#[derive(Default)]
pub(super) struct SpaceMemory {
    /// The tab each space had in front when the window last left it.
    left_at: HashMap<SpaceId, ItemId>,
    /// The space each profile last showed.
    last: HashMap<ProfileId, SpaceId>,
}

fn icon_view(icon: &SpaceIcon) -> SpaceIconView {
    match icon {
        SpaceIcon::Symbol(index) => SpaceIconView::Symbol { index: *index },
        SpaceIcon::Emoji(text) => SpaceIconView::Emoji { text: text.clone() },
    }
}

fn theme_view(theme: &SpaceTheme) -> SpaceThemeView {
    match theme {
        SpaceTheme::Preset(id) => SpaceThemeView::Preset { id: id.clone() },
        SpaceTheme::Custom(seeds) => SpaceThemeView::Custom {
            seeds: seeds.clone(),
        },
    }
}

fn rejected(reason: OperationReason) -> OperationDisposition {
    operation_result(OperationOutcome::Rejected, reason)
}

fn unchanged() -> OperationDisposition {
    operation_result(OperationOutcome::NoOp, OperationReason::StateUnchanged)
}

impl Shell {
    pub(super) fn space_view(&self, space: &Space) -> SpaceView {
        SpaceView {
            id: space.id.to_string(),
            name: space.name.clone(),
            icon: space.look.icon.as_ref().map(icon_view),
            color: space.look.color,
            theme: space.look.theme.as_ref().map(theme_view),
            tabs: self.space_tab_count(space.id),
            previews: self.space_previews(space),
            login: space.jar.set().map(|set| set.to_string()),
            protection: self.protection_rows_of(space),
        }
    }

    /// The focused profile's sign-in sets with the spaces that use each.
    pub(super) fn login_set_views(&self, profile: ProfileId) -> Vec<zephium_ipc::LoginSetView> {
        if self.incognito_profile(profile) {
            return Vec::new();
        }
        self.logins
            .of(profile)
            .into_iter()
            .filter_map(|id| self.logins.get(id))
            .map(|set| zephium_ipc::LoginSetView {
                id: set.id.to_string(),
                name: set.name.clone(),
                spaces: self
                    .spaces
                    .using(profile, Jar::Set(set.id))
                    .into_iter()
                    .filter_map(|space| self.spaces.get(space))
                    .map(|space| space.name.clone())
                    .collect(),
            })
            .collect()
    }

    /// The question waiting on the person, when it is the focused
    /// profile's.
    pub(super) fn store_ask_view(&self, profile: ProfileId) -> Option<zephium_ipc::StoreAskView> {
        // A mini window's page asks whichever profile the main window shows:
        // agreeing switches it.
        let ask = self.store_ask.as_ref().filter(|ask| {
            ask.profile == profile || matches!(ask.action, StoreAskAction::MiniToMain { .. })
        })?;
        let (kind, tab, space, pages) = match &ask.action {
            // Only the pages whose sign-ins change reload.
            StoreAskAction::MoveTabs { tabs, space } => (
                zephium_ipc::StoreAskKind::Move,
                tabs.first().copied(),
                *space,
                self.space_partition(*space).map_or(0, |to| {
                    tabs.iter()
                        .filter(|tab| {
                            self.items.get(**tab).is_some()
                                && store_move(self.partition_of(**tab), to) == StoreMove::Other
                        })
                        .count()
                }),
            ),
            StoreAskAction::ChangeJar { space, .. } => (
                zephium_ipc::StoreAskKind::Change,
                None,
                *space,
                self.space_views(*space).len(),
            ),
            StoreAskAction::MiniToMain { window, target, .. } => {
                let space = target.or_else(|| self.mini_target(*window))?;
                let page = self.mini.windows.get(window).map(|mini| mini.page);
                (zephium_ipc::StoreAskKind::Move, page, space, 1)
            }
        };
        let space = self.spaces.get(space)?;
        Some(zephium_ipc::StoreAskView {
            ask: ask.serial.to_string(),
            kind,
            tab: tab.map(|tab| tab.to_string()),
            pages: u32::try_from(pages).unwrap_or(u32::MAX),
            space: space.id.to_string(),
            space_name: space.name.clone(),
        })
    }

    /// Waits on the person before `action`, which may sign pages out.
    pub(super) fn ask_store(
        &mut self,
        profile: ProfileId,
        action: StoreAskAction,
    ) -> OperationDisposition {
        self.store_ask_serial = self.store_ask_serial.wrapping_add(1).max(1);
        self.store_ask = Some(StoreAsk {
            serial: self.store_ask_serial,
            profile,
            action,
        });
        self.project_items();
        unchanged()
    }

    /// Rebuilds the live views of `ids` in the store their place now
    /// names. A shown page is built again at once; a hidden one only closes
    /// and opens in its new store when it is next shown. Back and forward
    /// history and typed text go with the old view.
    pub(super) fn rebuild_in_store(&mut self, ids: &[ItemId]) -> Vec<Effect> {
        let shown = self.discard_protected_leaves();
        let mut effects = Vec::new();
        for &id in ids {
            if !self.items.tab(id).is_some_and(TabState::has_view) {
                continue;
            }
            let lifecycle = self.items.tab(id).map(|tab| tab.lifecycle);
            self.cancel_discard_probe(id);
            self.cancel_pending_presentation(id);
            effects.extend(self.items.hibernate(id));
            if shown.contains(&id) {
                if let Some(lifecycle) = lifecycle {
                    self.items.set_lifecycle(id, lifecycle);
                }
                self.store_rebuilds.insert(id, 0);
                effects.extend(self.items.ensure_view(id));
            }
        }
        effects
    }

    /// A rebuilt page's new view was refused, most likely because its old
    /// view has not finished closing. True when it is asked for again soon.
    pub(super) fn retry_store_rebuild(&mut self, id: ItemId) -> bool {
        let Some(attempts) = self.store_rebuilds.get_mut(&id) else {
            return false;
        };
        let Some(queue) = self.self_queue.as_ref() else {
            self.store_rebuilds.remove(&id);
            return false;
        };
        if *attempts >= STORE_REBUILD_ATTEMPTS {
            self.store_rebuilds.remove(&id);
            return false;
        }
        *attempts += 1;
        queue.schedule_view_capacity(id, std::time::Instant::now() + STORE_REBUILD_RETRY);
        true
    }

    /// The timer of a refused rebuild: asks for the page's view again while
    /// it is still shown.
    pub(super) fn resume_store_rebuild(&mut self, id: ItemId) {
        if !self.store_rebuilds.contains_key(&id) {
            return;
        }
        let waiting = self.items.tab(id).is_some_and(|tab| {
            !tab.has_view() && tab.content == zephium_core::item::TabContent::Web
        });
        if !waiting || !self.discard_protected_leaves().contains(&id) {
            self.store_rebuilds.remove(&id);
            return;
        }
        if let Some(window) = self.windows.focused() {
            if window.active == Some(id) {
                self.items.set_lifecycle(id, Lifecycle::Active);
            }
        }
        let effects = self.items.ensure_view(id);
        self.apply(effects);
        let _ = self.relayout();
        self.project_tab(id);
    }

    /// The tabs with a live view in `space`: Essentials, pinned and open.
    pub(super) fn space_views(&self, space: SpaceId) -> Vec<ItemId> {
        self.items
            .view_ids()
            .into_iter()
            .filter(|id| {
                self.items.get(*id).is_some_and(|item| {
                    matches!(
                        item.placement,
                        Placement::Favorites { space: s } | Placement::Space { space: s, .. }
                            if s == space
                    )
                })
            })
            .collect()
    }

    /// Whether this platform gives sign-in sets stores of their own. Where
    /// it does not, no set is offered and none may be chosen.
    pub(super) fn login_sets_available(&self) -> bool {
        self.engine.has_login_set_stores()
    }

    /// The jar a choice names, without making anything. A new set is
    /// `None`: it does not exist yet, and differs from every jar.
    fn chosen_jar(&self, profile: ProfileId, jar: &JarChoice) -> Result<Option<Jar>, ()> {
        if *jar != JarChoice::Main && !self.login_sets_available() {
            return Err(());
        }
        match jar {
            JarChoice::Main => Ok(Some(Jar::Main)),
            JarChoice::Set(id) => {
                let jar = Jar::Set(*id);
                if self.logins.admits(profile, jar) {
                    Ok(Some(jar))
                } else {
                    Err(())
                }
            }
            JarChoice::New(name) => {
                if zephium_core::logins::login_set_name(name).is_none()
                    || self.logins.of(profile).len() >= zephium_core::logins::MAX_PROFILE_LOGIN_SETS
                {
                    Err(())
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Makes the jar a choice names: a new set is created here, its id
    /// minted natively.
    fn make_jar(&mut self, profile: ProfileId, jar: &JarChoice) -> Option<Jar> {
        match jar {
            JarChoice::New(name) => self.create_login_set(profile, name).map(Jar::Set),
            other => self.chosen_jar(profile, other).ok().flatten(),
        }
    }

    /// A new, signed-out set for `profile`.
    pub(super) fn create_login_set(
        &mut self,
        profile: ProfileId,
        name: &str,
    ) -> Option<LoginSetId> {
        if !self.login_sets_available() {
            return None;
        }
        for _ in 0..8 {
            let id = LoginSetId::generate();
            match self.logins.create(id, profile, name, &self.profiles) {
                Ok(()) => {
                    self.prepare_login_set_store(profile, id);
                    return Some(id);
                }
                Err(LoginSetError::IdTaken) => continue,
                Err(_) => return None,
            }
        }
        None
    }

    /// Lets the engine make what a set's pages need, its scriptlet program
    /// among it, before the set's first page. The set's pages wait until
    /// the engine reports that program in place, for a bounded time.
    pub(super) fn prepare_login_set_store(&mut self, profile: ProfileId, set: LoginSetId) {
        if !self.login_sets_available() {
            return;
        }
        let partition = self.partition_for(profile, Jar::Set(set));
        if matches!(partition, Partition::Jar(..)) && self.engine.prepare_login_set(profile, set) {
            self.hold_login_set_pages(profile, set);
        }
    }

    /// Deletes a set no space uses and erases its store. Any mini window
    /// still in it closes first.
    pub(super) fn delete_login_set(&mut self, id: LoginSetId) -> bool {
        let Ok(set) = self.logins.delete(id, &self.spaces) else {
            return false;
        };
        let minis: Vec<WindowId> = self
            .mini
            .windows
            .iter()
            .filter(|(_, mini)| {
                self.items.get(mini.page).is_some_and(|item| {
                    item.placement
                        == Placement::Mini {
                            profile: set.profile,
                            jar: Jar::Set(id),
                        }
                })
            })
            .map(|(window, _)| *window)
            .collect();
        for window in minis {
            let _ = self.close_mini(window);
        }
        if self.store_ask.as_ref().is_some_and(|ask| {
            matches!(&ask.action, StoreAskAction::ChangeJar { jar: JarChoice::Set(chosen), .. } if *chosen == id)
        }) {
            self.store_ask = None;
        }
        self.erasing_logins
            .push(zephium_core::session::ErasingLoginSet {
                id,
                profile: set.profile,
            });
        // No page of the set is left to wait for its program.
        self.end_login_set_hold(id);
        self.erase_login_set(set.profile, id);
        self.schedule_persist();
        true
    }

    /// Asks the engine to remove one deleted set's store. The answer comes
    /// back as a command; until it proves the store gone, the set stays in
    /// the saved list of stores to erase.
    pub(super) fn erase_login_set(&mut self, profile: ProfileId, set: LoginSetId) {
        let wake = self.self_queue.as_ref().map(|queue| CallbackHandle {
            queue: Arc::downgrade(&queue.inner),
        });
        self.engine.erase_login_set_data(
            profile,
            set,
            Box::new(move |outcome| {
                let verified =
                    outcome == zephium_core::ports::engine::ProfileDataErasureOutcome::Verified;
                if let Some(wake) = wake {
                    let _ = wake.dispatch(Command::LoginSetErased { set, verified });
                }
            }),
        );
    }

    pub(super) fn on_login_set_erased(&mut self, set: LoginSetId, verified: bool) {
        if !verified {
            // Kept in the saved list: the next start asks again.
            crate::diagnostic!("sign-ins: a deleted set's store was not proven gone");
            return;
        }
        let before = self.erasing_logins.len();
        self.erasing_logins.retain(|entry| entry.id != set);
        if self.erasing_logins.len() != before {
            self.schedule_persist();
        }
    }

    /// The first tabs of a space in sidebar order, pinned then open, with the
    /// icon cached for each.
    pub(super) fn space_previews(&self, space: &Space) -> Vec<Option<zephium_ipc::IconRef>> {
        self.space_first_tabs(space.id)
            .into_iter()
            .map(|id| {
                self.items.tab(id).and_then(|tab| {
                    self.icon_ref(zephium_ipc::IconSurface::Chrome, tab, Some(space.profile))
                })
            })
            .collect()
    }

    pub(super) fn space_first_tabs(&self, space: SpaceId) -> Vec<ItemId> {
        let mut roots = self.space_roots(space);
        roots.reverse();
        let mut found = Vec::new();
        while let Some(id) = roots.pop() {
            if self.items.tab(id).is_some() {
                found.push(id);
                if found.len() == SPACE_PREVIEWS {
                    break;
                }
            } else {
                roots.extend(self.items.children(id).iter().rev().copied());
            }
        }
        found
    }

    fn space_roots(&self, space: SpaceId) -> Vec<ItemId> {
        [SpaceSection::Pinned, SpaceSection::Today]
            .into_iter()
            .flat_map(|section| {
                self.items
                    .roots(Placement::Space { space, section })
                    .iter()
                    .copied()
            })
            .collect()
    }

    fn space_tab_count(&self, space: SpaceId) -> u32 {
        let mut pending = self.space_roots(space);
        let mut count = 0_u32;
        while let Some(id) = pending.pop() {
            if self.items.tab(id).is_some() {
                count += 1;
            } else {
                pending.extend_from_slice(self.items.children(id));
            }
        }
        count
    }

    /// The space a profile returns to: the one it last showed, else its first.
    pub(super) fn remembered_space(&self, profile: ProfileId) -> Option<SpaceId> {
        self.space_memory
            .last
            .get(&profile)
            .copied()
            .filter(|space| {
                self.spaces
                    .get(*space)
                    .is_some_and(|candidate| candidate.profile == profile)
            })
            .or_else(|| self.spaces.first_for(profile))
    }

    /// Records where the focused window stands before it shows another scope.
    pub(super) fn remember_space_left(&mut self) {
        let Some(window) = self.windows.focused() else {
            return;
        };
        let (profile, space, active) = (window.profile, window.space, window.active);
        self.space_memory.last.insert(profile, space);
        match active {
            Some(id) => self.space_memory.left_at.insert(space, id),
            None => self.space_memory.left_at.remove(&space),
        };
    }

    pub(super) fn forget_space_memory(&mut self, profile: ProfileId) {
        self.space_memory.last.remove(&profile);
        let spaces = &self.spaces;
        self.space_memory
            .left_at
            .retain(|space, _| spaces.get(*space).is_some());
    }

    /// The focused window's persistent profile and space. Private browsing
    /// keeps a single space, and a profile being deleted has none to change.
    fn space_scope(&self) -> Option<(ProfileId, SpaceId)> {
        let window = self.windows.focused()?;
        let persistent = self
            .profiles
            .get(window.profile)
            .is_some_and(|profile| profile.kind != ProfileKind::Incognito);
        (persistent && !self.profile_deletion_quarantines(window.profile))
            .then_some((window.profile, window.space))
    }

    pub(super) fn owned_space(&self, profile: ProfileId, space: SpaceId) -> bool {
        self.spaces
            .get(space)
            .is_some_and(|candidate| candidate.profile == profile)
    }

    pub(super) fn operation_space(&mut self, command: SpaceCommand) -> OperationDisposition {
        if !self.bootstrapped {
            return rejected(OperationReason::NoFocusedWindow);
        }
        let Some((profile, current)) = self.space_scope() else {
            return rejected(OperationReason::InvalidScope);
        };
        match command {
            SpaceCommand::Create { name, look, jar } => {
                self.create_space(profile, &name, look, &jar)
            }
            SpaceCommand::Update {
                id,
                name,
                look,
                jar,
            } => self.update_space(profile, id, name, look, jar, false),
            SpaceCommand::Reorder { id, before } => {
                if !self.owned_space(profile, id) {
                    return rejected(OperationReason::InvalidScope);
                }
                if !self.spaces.reorder(id, before) {
                    return unchanged();
                }
                self.spaces_changed()
            }
            SpaceCommand::Delete(id) => self.delete_space(profile, current, id),
            SpaceCommand::Switch(id) => {
                if !self.owned_space(profile, id) {
                    return rejected(OperationReason::InvalidScope);
                }
                self.switch_space(id)
            }
            SpaceCommand::Step(step) => {
                let order = self.spaces.of(profile);
                let at = order.iter().position(|space| *space == current);
                let next = at
                    .and_then(|at| at.checked_add_signed(isize::from(step.signum())))
                    .and_then(|at| order.get(at).copied());
                match next {
                    Some(next) if step != 0 => self.switch_space(next),
                    _ => unchanged(),
                }
            }
            SpaceCommand::MoveTab { tab, space } => {
                self.move_tabs_to_space(profile, vec![tab], space, false)
            }
            SpaceCommand::MoveTabs { tabs, space } => {
                self.move_tabs_to_space(profile, tabs, space, false)
            }
            SpaceCommand::MoveActive(space) => {
                match self.windows.focused().and_then(|window| window.active) {
                    Some(tab) => self.move_tabs_to_space(profile, vec![tab], space, false),
                    None => unchanged(),
                }
            }
            SpaceCommand::Answer { ask, accept } => self.answer_store_ask(profile, ask, accept),
            SpaceCommand::CreateLoginSet { name } => {
                if self.create_login_set(profile, &name).is_none() {
                    return rejected(OperationReason::InvalidInput);
                }
                self.spaces_changed()
            }
            SpaceCommand::RenameLoginSet { id, name } => {
                if self.logins.get(id).is_none_or(|set| set.profile != profile) {
                    return rejected(OperationReason::InvalidScope);
                }
                match self.logins.rename(id, &name) {
                    Ok(true) => self.spaces_changed(),
                    Ok(false) => unchanged(),
                    Err(_) => rejected(OperationReason::InvalidInput),
                }
            }
            SpaceCommand::DeleteLoginSet(id) => {
                if self.logins.get(id).is_none_or(|set| set.profile != profile) {
                    return rejected(OperationReason::InvalidScope);
                }
                // A set still in use is refused: Settings names its spaces.
                if !self.delete_login_set(id) {
                    return rejected(OperationReason::InvalidInput);
                }
                self.spaces_changed()
            }
            SpaceCommand::SetProtection { id, option, choice } => {
                self.set_space_protection(profile, id, option, choice)
            }
            SpaceCommand::ReloadPages(id) => self.reload_space_pages(profile, id),
        }
    }

    /// The person answered the question `ask`. A stale answer, or a no,
    /// changes nothing but the question.
    fn answer_store_ask(
        &mut self,
        profile: ProfileId,
        ask: u64,
        accept: bool,
    ) -> OperationDisposition {
        let Some(pending) = self.store_ask.take_if(|pending| pending.serial == ask) else {
            return unchanged();
        };
        let mini = matches!(pending.action, StoreAskAction::MiniToMain { .. });
        let result = if !accept || (pending.profile != profile && !mini) {
            unchanged()
        } else {
            match pending.action {
                StoreAskAction::MoveTabs { tabs, space } => {
                    self.move_tabs_to_space(profile, tabs, space, true)
                }
                // The space's name and look as they are now: only the
                // sign-ins waited on this yes.
                StoreAskAction::ChangeJar { space, jar } => match self.spaces.get(space) {
                    Some(now) => {
                        let (name, look) = (now.name.clone(), now.look.clone());
                        self.update_space(profile, space, name, look, jar, true)
                    }
                    None => unchanged(),
                },
                StoreAskAction::MiniToMain {
                    window,
                    target,
                    store,
                } => self.open_mini_in_main_answered(window, target, store),
            }
        };
        self.project_items();
        result
    }

    /// Names, looks and sign-ins of a space change together or not at all.
    /// Other sign-ins for a space with open pages wait on the person.
    fn update_space(
        &mut self,
        profile: ProfileId,
        id: SpaceId,
        name: String,
        look: SpaceLook,
        jar: JarChoice,
        confirmed: bool,
    ) -> OperationDisposition {
        if !self.owned_space(profile, id) {
            return rejected(OperationReason::InvalidScope);
        }
        if !look.valid() || zephium_core::spaces::space_name(&name).is_none() {
            return rejected(OperationReason::InvalidInput);
        }
        let Ok(chosen) = self.chosen_jar(profile, &jar) else {
            return rejected(OperationReason::InvalidInput);
        };
        let current = self.spaces.get(id).map_or(Jar::Main, |space| space.jar);
        let changes_jar = chosen != Some(current);
        let views = self.space_views(id);
        if changes_jar && !confirmed {
            let from = self.partition_for(profile, current);
            let to = chosen.map(|jar| self.partition_for(profile, jar));
            let other_store = to.is_none_or(|to| store_move(from, to) != StoreMove::Same);
            if other_store && !views.is_empty() {
                // A new name or look applies now; only the sign-ins wait.
                if self.spaces.update(id, &name, look) {
                    self.schedule_persist();
                }
                return self.ask_store(profile, StoreAskAction::ChangeJar { space: id, jar });
            }
        }
        let jar = if changes_jar {
            match self.make_jar(profile, &jar) {
                Some(jar) => jar,
                None => return rejected(OperationReason::InvalidInput),
            }
        } else {
            current
        };
        let named = self.spaces.update(id, &name, look);
        let rejarred = match self.spaces.set_jar(id, jar, &self.logins) {
            Ok(changed) => changed,
            Err(_) => return rejected(OperationReason::InvalidInput),
        };
        if !named && !rejarred {
            return unchanged();
        }
        let effects = if rejarred {
            self.rebuild_in_store(&views)
        } else {
            Vec::new()
        };
        if effects.is_empty() {
            return self.spaces_changed();
        }
        mutation_result(self.commit(effects))
    }

    /// The ⌃1…⌃9 keys: by position among the profile's spaces.
    pub(super) fn operation_select_space(&mut self, position: usize) -> OperationDisposition {
        let Some((profile, _)) = self.space_scope() else {
            return unchanged();
        };
        match position
            .checked_sub(1)
            .and_then(|index| self.spaces.of(profile).get(index).copied())
        {
            Some(space) => self.operation_space(SpaceCommand::Switch(space)),
            None => unchanged(),
        }
    }

    fn spaces_changed(&mut self) -> OperationDisposition {
        self.schedule_persist();
        self.project_items();
        operation_result(OperationOutcome::Applied, OperationReason::MutationApplied)
    }

    fn create_space(
        &mut self,
        profile: ProfileId,
        name: &str,
        look: SpaceLook,
        choice: &JarChoice,
    ) -> OperationDisposition {
        if !look.valid() || self.chosen_jar(profile, choice).is_err() {
            return rejected(OperationReason::InvalidInput);
        }
        let count = self.spaces.of(profile).len();
        if count >= zephium_core::spaces::MAX_PROFILE_SPACES {
            return rejected(OperationReason::ItemLimitReached);
        }
        let name =
            zephium_core::spaces::space_name(name).unwrap_or_else(|| format!("Room {}", count + 1));
        let Some(jar) = self.make_jar(profile, choice) else {
            return rejected(OperationReason::InvalidInput);
        };
        let made = (0..8).map(|_| SpaceId::generate()).find(|id| {
            self.spaces
                .create_with_jar(*id, profile, &name, look.clone(), jar, &self.logins)
        });
        let Some(space) = made else {
            // A set made for this space alone goes with it.
            if let (JarChoice::New(_), Jar::Set(set)) = (choice, jar) {
                let _ = self.logins.delete(set, &self.spaces);
            }
            return rejected(OperationReason::ItemLimitReached);
        };
        self.switch_space(space)
    }

    /// Shows `space` in the focused window. Work stays on its canvas, which
    /// follows the space, and any other browser page steps back to browsing first.
    fn switch_space(&mut self, space: SpaceId) -> OperationDisposition {
        match self.active_browser_page() {
            Some(crate::BrowserPage::Work) => {}
            Some(_) if !self.browser_return_ready => {
                self.browser_after_return = Some(Box::new(Command::Space(Box::new(
                    SpaceCommand::Switch(space),
                ))));
                return self.operation_show_browser_page(None);
            }
            _ => {}
        }
        if self.windows.focused().is_some_and(|w| w.space == space) {
            self.schedule_persist();
            self.project_items();
            return unchanged();
        }
        let (effects, blank) = self.show_space(space);
        let native = self.commit(effects);
        if let Some(blank) = blank {
            self.close_in_any_space(blank);
        }
        mutation_result(native)
    }

    /// `show_space` arriving on `tab`, not on what the space last had in front.
    pub(super) fn show_space_at(
        &mut self,
        space: SpaceId,
        tab: ItemId,
    ) -> (Vec<Effect>, Option<ItemId>) {
        self.space_memory.left_at.insert(space, tab);
        self.show_space(space)
    }

    /// Also returns the untouched new tab left behind, for the caller to
    /// close once the window shows the new space.
    fn show_space(&mut self, space: SpaceId) -> (Vec<Effect>, Option<ItemId>) {
        let Some((profile, leaving, active)) = self
            .windows
            .focused()
            .map(|window| (window.profile, window.space, window.active))
        else {
            return (Vec::new(), None);
        };
        if self.work_pane.is_some() {
            let _ = self.operation_work_pane_hide();
        }
        self.remember_space_left();
        // A new tab left untouched is not worth keeping in the space left.
        let blank = active.filter(|id| {
            self.items.get(*id).is_some_and(
                |item| matches!(item.placement, Placement::Space { space, .. } if space == leaving),
            ) && self.is_untouched_new_tab(*id)
        });
        if let Some(window) = self.windows.focused_mut() {
            window.space = space;
            window.splits = None;
        }
        self.space_memory.last.insert(profile, space);
        let returning = self
            .space_memory
            .left_at
            .get(&space)
            .copied()
            .filter(|id| Some(*id) != blank && self.item_in_scope(*id, profile, space))
            .or_else(|| {
                self.space_roots(space)
                    .into_iter()
                    .flat_map(|root| {
                        let mut pending = vec![root];
                        let mut found = None;
                        while let Some(id) = pending.pop() {
                            if self.items.tab(id).is_some() {
                                found = Some(id);
                                break;
                            }
                            pending.extend(self.items.children(id).iter().rev().copied());
                        }
                        found
                    })
                    .next()
            });
        let effects = match returning {
            Some(id) => self.focus_tab(id),
            None => self.open_tab(),
        };
        let shown = returning.is_some()
            || self.windows.focused().and_then(|window| window.active) != active;
        if !shown {
            if let Some(window) = self.windows.focused_mut() {
                window.active = None;
            }
            if let Some(id) = active {
                self.items.set_lifecycle(id, Lifecycle::Inactive);
            }
        }
        if blank.is_some() {
            self.space_memory.left_at.remove(&leaving);
        }
        self.hydrate_favicon_cache(profile, space);
        (effects, blank)
    }

    pub(super) fn delete_space(
        &mut self,
        profile: ProfileId,
        current: SpaceId,
        id: SpaceId,
    ) -> OperationDisposition {
        if !self.owned_space(profile, id) {
            return rejected(OperationReason::InvalidScope);
        }
        let order = self.spaces.of(profile);
        if order.len() < 2 {
            return rejected(OperationReason::InvalidInput);
        }
        let mut native = NativeWork::default();
        if id == current {
            if matches!(self.active_browser_page(), Some(crate::BrowserPage::Work)) {
                return rejected(OperationReason::InvalidScope);
            }
            let at = order.iter().position(|space| *space == id).unwrap_or(0);
            let neighbour = order
                .get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|before| order.get(before)))
                .copied()
                .expect("a second space exists");
            let (effects, blank) = self.show_space(neighbour);
            native.merge(self.commit(effects));
            if let Some(blank) = blank {
                self.close_in_any_space(blank);
            }
        }
        self.watch_space_delete(id);
        let essentials = self
            .items
            .roots(Placement::Favorites { space: id })
            .to_vec();
        for root in self.space_roots(id).into_iter().chain(essentials) {
            self.close_in_any_space(root);
        }
        self.recently_closed.retain(|entry| entry.space != id);
        self.project_recently_closed_if_changed();
        self.spaces.remove(id);
        self.space_memory.left_at.remove(&id);
        self.space_memory.last.retain(|_, space| *space != id);
        self.schedule_persist();
        self.project_items();
        mutation_result(native)
    }

    /// Moves tabs to another space of the profile, in the order given. When
    /// any of them would change sign-ins, one question covers them all, and
    /// once the person agrees each such page reloads in that space's store.
    /// A tab already there is left; a yes skips a tab that went away.
    fn move_tabs_to_space(
        &mut self,
        profile: ProfileId,
        tabs: Vec<ItemId>,
        target: SpaceId,
        confirmed: bool,
    ) -> OperationDisposition {
        if tabs.is_empty() || tabs.len() > MAX_MOVED_TABS || !self.owned_space(profile, target) {
            return rejected(OperationReason::InvalidScope);
        }
        let Some(to) = self.space_partition(target) else {
            return rejected(OperationReason::InvalidScope);
        };
        let mut moving: Vec<(ItemId, bool)> = Vec::new();
        // Pages a yes could no longer move: they left the person's reach
        // while the question waited. The person is told how many.
        let mut unmoved = 0_usize;
        for tab in tabs {
            if moving.iter().any(|(known, _)| *known == tab) {
                continue;
            }
            let placement = self
                .items
                .get(tab)
                .filter(|_| self.item_in_focused_scope(tab))
                .map(|item| item.placement);
            let from = match placement {
                Some(Placement::Space { space, .. } | Placement::Favorites { space }) => space,
                // A mini window's page moves only through its own window.
                Some(Placement::Mini { .. }) | None if confirmed => {
                    unmoved += 1;
                    continue;
                }
                Some(Placement::Mini { .. }) | None => {
                    return rejected(OperationReason::InvalidScope)
                }
            };
            let other_store = match store_move(self.partition_of(tab), to) {
                StoreMove::Refused if confirmed => {
                    unmoved += 1;
                    continue;
                }
                StoreMove::Refused => return rejected(OperationReason::InvalidScope),
                StoreMove::Same => false,
                StoreMove::Other => true,
            };
            if from != target {
                moving.push((tab, other_store));
            }
        }
        if moving.is_empty() {
            self.tell_unmoved(unmoved);
            return unchanged();
        }
        if !confirmed && moving.iter().any(|(_, other_store)| *other_store) {
            let tabs = moving.into_iter().map(|(tab, _)| tab).collect();
            return self.ask_store(
                profile,
                StoreAskAction::MoveTabs {
                    tabs,
                    space: target,
                },
            );
        }
        // The page in front goes last, so the window hands over to a tab
        // that stays.
        let active = self.windows.focused().and_then(|w| w.active);
        moving.sort_by_key(|(tab, _)| Some(*tab) == active);
        let mut effects = Vec::new();
        let mut moved = false;
        for (tab, other_store) in moving {
            if let Some(more) = self.move_tab_now(profile, tab, target, other_store) {
                effects.extend(more);
                moved = true;
            } else {
                unmoved += 1;
            }
        }
        self.tell_unmoved(unmoved);
        if !moved {
            return rejected(OperationReason::InvalidInput);
        }
        mutation_result(self.commit(effects))
    }

    /// "1 page could not be moved.": a notice for pages a move left where
    /// they were.
    fn tell_unmoved(&mut self, unmoved: usize) {
        if unmoved > 0 {
            (self.emit)(Projection::UiCommand(format!(
                "{UNMOVED_PAGES_COMMAND}{unmoved}"
            )));
        }
    }

    /// Moves one checked tab to `target`, rebuilding its view when its
    /// store changes. None when the tree refused the move.
    fn move_tab_now(
        &mut self,
        profile: ProfileId,
        tab: ItemId,
        target: SpaceId,
        other_store: bool,
    ) -> Option<Vec<Effect>> {
        // An Essential stays an Essential, now of the other space.
        let (space, destination) = match self.items.get(tab)?.placement {
            Placement::Space { space, section } => (
                space,
                Placement::Space {
                    space: target,
                    section,
                },
            ),
            Placement::Favorites { space } => (space, Placement::Favorites { space: target }),
            Placement::Mini { .. } => return None,
        };
        let at = self
            .successor_pool(profile, space)
            .iter()
            .position(|id| *id == tab);
        if !self.items.move_tab_to_root(tab, destination, None) {
            return None;
        }
        let was_active = self.windows.focused().and_then(|w| w.active) == Some(tab);
        if let Some(window) = self.windows.focused_mut() {
            if let Some(tree) = window.splits.take() {
                window.splits = tree.remove(tab);
            }
            if was_active {
                window.active = None;
            }
        }
        if self.work_pane.as_ref().is_some_and(|pane| pane.tab == tab) {
            self.clear_work_pane();
        }
        let mut effects = Vec::new();
        if was_active {
            self.items.set_lifecycle(tab, Lifecycle::Inactive);
            self.space_memory.left_at.insert(target, tab);
            effects.extend(self.take_over(profile, space, at));
        }
        if other_store {
            effects.extend(self.rebuild_in_store(&[tab]));
        }
        Some(effects)
    }
}

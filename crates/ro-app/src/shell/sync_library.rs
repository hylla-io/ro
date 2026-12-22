//! What linked devices share of the browser's spaces, read and changed
//! through the shell. The sync hub (`ro-sync`) decides what a device's
//! edit does; the shell applies the result to its live state like any other
//! change, so it shows at once and the next save keeps it.
//!
//! Only one profile is shared: the oldest persistent one, the profile
//! history sync uses too. Private windows and other profiles are never read
//! or changed.

use super::*;
use ro_core::ids::LoginSetId;
use ro_core::logins::Jar;
use ro_core::spaces::SpaceLook;
use std::sync::mpsc::SyncSender;

/// Tab places a linked device never fills: the browser holds at most
/// `MAX_SESSION_ITEMS` in all profiles, and the last of them stay the
/// owner's, so no device can leave him unable to open a tab.
pub const SYNC_TAB_HEADROOM: usize = 64;

/// Where a tab sits in a space, as linked devices share it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncSection {
    Essentials,
    Pinned,
    /// The space's open tabs (Today).
    Open,
}

/// One web tab of the shared profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncTab {
    pub id: ItemId,
    pub url: String,
    pub title: String,
    /// The name of the pinned folder it sits in.
    pub folder: Option<String>,
    /// In front in the focused window.
    pub active: bool,
    /// Shown in a window: in front or in a split.
    pub shown: bool,
}

/// One space of the shared profile with its tabs in sidebar order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSpace {
    pub id: SpaceId,
    pub name: String,
    pub look: SpaceLook,
    /// The sign-ins its pages use.
    pub jar: Jar,
    /// The room's protection choices.
    pub protection: ro_core::protection::RoomProtection,
    pub essentials: Vec<SyncTab>,
    pub pinned: Vec<SyncTab>,
    pub open: Vec<SyncTab>,
    /// A window shows this space now.
    pub shown: bool,
    /// A window other than the focused one shows it.
    pub shown_elsewhere: bool,
}

/// The command that tells the frame a linked device gave a space other
/// sign-ins; the space's name follows it.
pub(super) const SIGN_INS_CHANGED_COMMAND: &str = "signins.changed=";

/// What this Mac does when a linked device gives a space with open pages
/// other sign-ins. Its pages reload in the new store, which may sign them
/// out. The owner rules which: to ask first, as a change made here does,
/// make `Ask` the default below. Nothing else changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SyncStoreChange {
    /// Apply it, and tell the person with one notice per space.
    #[default]
    Tell,
    /// Apply the name and look; the sign-ins wait on the person's yes, the
    /// same question a change made on this Mac asks.
    Ask,
}

/// One sign-in set of the shared profile: a name, never its cookies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncLoginSet {
    pub id: LoginSetId,
    pub name: String,
}

/// The shared profile's spaces, read in one turn of the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncLibrarySnapshot {
    pub profile: ProfileId,
    pub spaces: Vec<SyncSpace>,
    /// The shared profile's sign-in sets, in the order they were made; None
    /// where this platform gives sets no stores, so no device offers them.
    pub logins: Option<Vec<SyncLoginSet>>,
    /// The protection options this Mac takes from linked devices; None
    /// where it keeps no room protection, so no device offers them.
    pub protection_options: Option<Vec<ro_core::protection::ProtectionOption>>,
}

/// One change to the shared profile. The shell checks each against its
/// state and applies what still fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncLibraryEdit {
    /// A new space; its sign-ins must be the shared profile's.
    CreateSpace {
        id: SpaceId,
        name: String,
        look: SpaceLook,
        jar: Jar,
    },
    /// A space's name, look and sign-ins, all or none. Its protection is
    /// never touched: that changes only by [`Self::SetProtection`].
    UpdateSpace {
        id: SpaceId,
        name: String,
        look: SpaceLook,
        jar: Jar,
    },
    /// One protection option of a space. Its pages take it up without a
    /// reload.
    SetProtection {
        id: SpaceId,
        option: ro_core::protection::ProtectionOption,
        choice: ro_core::protection::Choice,
    },
    /// A new, signed-out sign-in set of the shared profile.
    CreateLoginSet {
        id: LoginSetId,
        name: String,
    },
    RenameLoginSet {
        id: LoginSetId,
        name: String,
    },
    /// Deletes a set no space uses.
    DeleteLoginSet(LoginSetId),
    /// The shared profile's spaces in this order.
    OrderSpaces(Vec<SpaceId>),
    /// Deletes the space with every tab in it, as the person deleting it
    /// here would.
    DeleteSpace(SpaceId),
    /// A new unloaded tab, before `before` or last; with a `folder`, last
    /// in the folder of that name, made when the section has none.
    AddTab {
        id: ItemId,
        space: SpaceId,
        section: SyncSection,
        url: String,
        title: String,
        before: Option<ItemId>,
        folder: Option<String>,
    },
    MoveTab {
        id: ItemId,
        space: SpaceId,
        section: SyncSection,
        before: Option<ItemId>,
    },
    /// Closes a tab for good, an Essential or a pinned tab too.
    RemoveTab(ItemId),
}

/// Decides the edits for the snapshot it is given, inside the shell's turn,
/// so nothing changes between the read and the change.
pub type SyncLibraryDecider = dyn Fn(&SyncLibrarySnapshot) -> Vec<SyncLibraryEdit> + Send + Sync;

/// What the shell did with the decided edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncLibraryApplied {
    pub applied: usize,
    pub failed: usize,
}

/// What the person removed here from the shared spaces, as the shell saw it
/// go. A device's own edits are not told: the hub keeps their record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncLibraryLoss {
    /// A space deleted, with its Essentials, kept tabs and open tabs as they
    /// were just before.
    Space(SyncSpace),
    /// An Essential or kept tab gone for good.
    Tab {
        space: SpaceId,
        space_name: String,
        section: SyncSection,
        tab: SyncTab,
    },
    /// An Essential or kept tab that became an open tab: still open here,
    /// no longer kept on any device. `before` is the tab it stood before.
    Unkept {
        space: SpaceId,
        space_name: String,
        section: SyncSection,
        before: Option<ItemId>,
        tab: SyncTab,
    },
}

/// Told, in the shell's turn, what each change removed from the shared
/// spaces; it must not block.
pub type SyncLibraryWatcher = dyn Fn(Vec<SyncLibraryLoss>) + Send + Sync;

/// A request from the sync hub. `Read` and `Apply` answer `None` while the
/// shell has no shared profile to offer (starting, or none).
#[derive(Clone)]
pub enum SyncLibraryRequest {
    Read {
        reply: SyncSender<Option<SyncLibrarySnapshot>>,
    },
    Apply {
        decide: Arc<SyncLibraryDecider>,
        reply: SyncSender<Option<SyncLibraryApplied>>,
    },
    /// From now on, tell `watcher` what the person removes from the shared
    /// spaces here.
    Watch { watcher: Arc<SyncLibraryWatcher> },
    /// The site icons the shared profile holds for `origins`, which a
    /// linked device lacks: each origin with its 32x32 RGBA raster in
    /// base64. The rest are looked for by the browser's own favicon rules
    /// (its store, then the site itself), for a later exchange.
    Icons {
        origins: Vec<String>,
        reply: SyncSender<Option<Vec<SyncIcon>>>,
    },
}

/// One site's icon as the shared profile holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncIcon {
    pub origin: String,
    /// The fixed 32x32 RGBA raster, base64 (`ro_core::icon`).
    pub rgba: String,
}

impl std::fmt::Debug for SyncLibraryRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Read { .. } => "SyncLibraryRequest::Read",
            Self::Apply { .. } => "SyncLibraryRequest::Apply",
            Self::Watch { .. } => "SyncLibraryRequest::Watch",
            Self::Icons { .. } => "SyncLibraryRequest::Icons",
        })
    }
}

/// The shell's watch on the shared spaces: what they held at the last
/// commit, so the next one can tell what went.
#[derive(Default)]
pub(super) struct SyncWatch {
    watcher: Option<Arc<SyncLibraryWatcher>>,
    seen: Option<SyncLibrarySnapshot>,
    /// Set while a device's edits apply.
    quiet: bool,
    /// A space being deleted here, told whole before its tabs close.
    going: Option<SpaceId>,
}

fn loss_space(loss: &SyncLibraryLoss) -> SpaceId {
    match loss {
        SyncLibraryLoss::Space(space) => space.id,
        SyncLibraryLoss::Tab { space, .. } | SyncLibraryLoss::Unkept { space, .. } => *space,
    }
}

/// What went from `before` to `after` by the person's doing: deleted spaces,
/// Essentials and kept tabs closed for good, and ones that became open tabs.
/// Closing an Essential only unloads it, under a new id at the same place:
/// that is not a loss.
pub fn sync_library_losses(
    before: &SyncLibrarySnapshot,
    after: &SyncLibrarySnapshot,
) -> Vec<SyncLibraryLoss> {
    if before.profile != after.profile {
        return Vec::new();
    }
    let mut now: std::collections::HashMap<ItemId, SyncSection> = std::collections::HashMap::new();
    for space in &after.spaces {
        for (section, list) in sections(space) {
            now.extend(list.iter().map(|tab| (tab.id, section)));
        }
    }
    let had: std::collections::HashSet<ItemId> = before
        .spaces
        .iter()
        .flat_map(|space| sections(space).into_iter().flat_map(|(_, list)| list))
        .map(|tab| tab.id)
        .collect();
    let mut lost = Vec::new();
    for space in &before.spaces {
        let Some(kept) = after.spaces.iter().find(|held| held.id == space.id) else {
            lost.push(SyncLibraryLoss::Space(space.clone()));
            continue;
        };
        for (section, list) in [
            (SyncSection::Essentials, &space.essentials),
            (SyncSection::Pinned, &space.pinned),
        ] {
            for (at, tab) in list.iter().enumerate() {
                match now.get(&tab.id) {
                    Some(SyncSection::Open) => lost.push(SyncLibraryLoss::Unkept {
                        space: space.id,
                        space_name: space.name.clone(),
                        section,
                        before: list.get(at + 1).map(|next| next.id),
                        tab: tab.clone(),
                    }),
                    Some(_) => {}
                    None => {
                        let reloaded = sections(kept).into_iter().any(|(held, list)| {
                            held == section
                                && list
                                    .iter()
                                    .any(|new| new.url == tab.url && !had.contains(&new.id))
                        });
                        if !reloaded {
                            lost.push(SyncLibraryLoss::Tab {
                                space: space.id,
                                space_name: space.name.clone(),
                                section,
                                tab: tab.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    lost
}

fn sections(space: &SyncSpace) -> [(SyncSection, &Vec<SyncTab>); 3] {
    [
        (SyncSection::Essentials, &space.essentials),
        (SyncSection::Pinned, &space.pinned),
        (SyncSection::Open, &space.open),
    ]
}

fn placement(space: SpaceId, section: SyncSection) -> Placement {
    match section {
        SyncSection::Essentials => Placement::Favorites { space },
        SyncSection::Pinned => Placement::Space {
            space,
            section: SpaceSection::Pinned,
        },
        SyncSection::Open => Placement::Space {
            space,
            section: SpaceSection::Today,
        },
    }
}

impl Shell {
    pub(super) fn sync_library(&mut self, request: SyncLibraryRequest) {
        match request {
            SyncLibraryRequest::Read { reply } => {
                let _ = reply.send(self.sync_library_snapshot());
            }
            SyncLibraryRequest::Apply { decide, reply } => {
                // The hub keeps the record of what a device removes.
                self.sync_watch.quiet = true;
                let applied = self.sync_library_snapshot().map(|snapshot| {
                    let edits = decide(&snapshot);
                    self.apply_sync_edits(snapshot.profile, edits)
                });
                self.sync_watch.quiet = false;
                let _ = reply.send(applied);
            }
            SyncLibraryRequest::Watch { watcher } => {
                self.sync_watch.watcher = Some(watcher);
                self.sync_watch.seen = self.sync_library_snapshot();
            }
            SyncLibraryRequest::Icons { origins, reply } => {
                let _ = reply.send(self.sync_library_icons(&origins));
            }
        }
    }

    /// The icons the shared profile holds for `origins`, in their order;
    /// asks for the rest as a listing without tabs does.
    fn sync_library_icons(&mut self, origins: &[String]) -> Option<Vec<SyncIcon>> {
        if !self.bootstrapped {
            return None;
        }
        let profile = self.synced_profile()?;
        let held = |shell: &Self, origin: &str| {
            shell
                .favicons
                .icon_values
                .get(&(profile, origin.to_owned()))
                .map(|record| record.encoded.clone())
        };
        let missing: Vec<&str> = origins
            .iter()
            .map(String::as_str)
            .filter(|origin| held(self, origin).is_none())
            .collect();
        if !missing.is_empty() {
            self.want_icons(ro_ipc::IconSurface::Chrome, profile, missing);
        }
        Some(
            origins
                .iter()
                .filter_map(|origin| {
                    held(self, origin).map(|rgba| SyncIcon {
                        origin: origin.clone(),
                        rgba,
                    })
                })
                .collect(),
        )
    }

    /// At each commit, once something watches: tells it what the person
    /// removed from the shared spaces since the last commit.
    pub(super) fn watch_sync_library(&mut self) {
        let Some(watcher) = self.sync_watch.watcher.clone() else {
            return;
        };
        let now = self.sync_library_snapshot();
        let seen = std::mem::replace(&mut self.sync_watch.seen, now);
        if self.sync_watch.quiet {
            return;
        }
        let (Some(before), Some(after)) = (seen, self.sync_watch.seen.as_ref()) else {
            return;
        };
        let mut lost = sync_library_losses(&before, after);
        if let Some(going) = self.sync_watch.going {
            lost.retain(|loss| loss_space(loss) != going);
            if after.spaces.iter().all(|space| space.id != going) {
                self.sync_watch.going = None;
            }
        }
        if !lost.is_empty() {
            watcher(lost);
        }
    }

    /// Just before space `id` is deleted here: tells the watcher of the
    /// space with all it holds, then nothing more of it as its tabs close.
    pub(super) fn watch_space_delete(&mut self, id: SpaceId) {
        if self.sync_watch.watcher.is_none() || self.sync_watch.quiet {
            return;
        }
        self.watch_sync_library();
        let space = self
            .sync_watch
            .seen
            .as_ref()
            .and_then(|seen| seen.spaces.iter().find(|space| space.id == id))
            .cloned();
        if let (Some(space), Some(watcher)) = (space, self.sync_watch.watcher.clone()) {
            self.sync_watch.going = Some(id);
            watcher(vec![SyncLibraryLoss::Space(space)]);
        }
    }

    /// Whether a tab at `placement` is kept as an Essential is: a kept tab of
    /// a shared space, once the hub watches them. Closing it here only
    /// unloads it, so a close never takes it from every linked device.
    pub(super) fn sync_keeps(&self, placement: Placement) -> bool {
        let Placement::Space {
            space,
            section: SpaceSection::Pinned,
        } = placement
        else {
            return false;
        };
        self.sync_watch.watcher.is_some()
            && self
                .spaces
                .get(space)
                .is_some_and(|held| Some(held.profile) == self.synced_profile())
    }

    /// The oldest persistent profile, as history sync picks it.
    fn synced_profile(&self) -> Option<ProfileId> {
        self.profiles
            .iter()
            .filter(|profile| {
                profile.kind != ProfileKind::Incognito
                    && !self.profile_deletion_quarantines(profile.id)
            })
            .map(|profile| profile.id)
            .min()
    }

    pub(super) fn sync_library_snapshot(&self) -> Option<SyncLibrarySnapshot> {
        if !self.bootstrapped {
            return None;
        }
        let profile = self.synced_profile()?;
        let focused = self.windows.focused().map(|window| window.id);
        let front = self.windows.focused().and_then(|window| window.active);
        let shown_tab = |id: ItemId| {
            self.windows.iter().any(|window| {
                window.active == Some(id)
                    || window.splits.as_ref().is_some_and(|tree| tree.contains(id))
            })
        };
        let tabs = |placement: Placement| {
            let mut found = Vec::new();
            let mut pending: Vec<(ItemId, Option<String>)> = self
                .items
                .roots(placement)
                .iter()
                .rev()
                .map(|id| (*id, None))
                .collect();
            while let Some((id, folder)) = pending.pop() {
                let Some(item) = self.items.get(id) else {
                    continue;
                };
                match &item.kind {
                    ItemKind::Folder { name } => pending.extend(
                        self.items
                            .children(id)
                            .iter()
                            .rev()
                            .map(|child| (*child, Some(name.clone()))),
                    ),
                    ItemKind::Tab(tab) => {
                        let Some(url) = tab
                            .url
                            .as_ref()
                            .filter(|_| tab.content == ro_core::item::TabContent::Web)
                        else {
                            continue;
                        };
                        found.push(SyncTab {
                            id,
                            url: url.to_string(),
                            title: tab.title.clone(),
                            folder,
                            active: front == Some(id),
                            shown: shown_tab(id),
                        });
                    }
                }
            }
            found
        };
        let spaces = self
            .spaces
            .of(profile)
            .into_iter()
            .filter_map(|id| self.spaces.get(id))
            .map(|space| {
                let showing = |window: &ro_core::windows::Window| window.space == space.id;
                SyncSpace {
                    id: space.id,
                    name: space.name.clone(),
                    look: space.look.clone(),
                    jar: space.jar,
                    protection: space.protection,
                    essentials: tabs(placement(space.id, SyncSection::Essentials)),
                    pinned: tabs(placement(space.id, SyncSection::Pinned)),
                    open: tabs(placement(space.id, SyncSection::Open)),
                    shown: self.windows.iter().any(showing),
                    shown_elsewhere: self
                        .windows
                        .iter()
                        .any(|window| showing(window) && Some(window.id) != focused),
                }
            })
            .collect();
        let logins = self.login_sets_available().then(|| {
            self.logins
                .of(profile)
                .into_iter()
                .filter_map(|id| self.logins.get(id))
                .map(|set| SyncLoginSet {
                    id: set.id,
                    name: set.name.clone(),
                })
                .collect()
        });
        let protection_options = self
            .protection_available()
            .then(|| ro_core::protection::ProtectionOption::ALL.to_vec());
        Some(SyncLibrarySnapshot {
            profile,
            spaces,
            logins,
            protection_options,
        })
    }

    fn apply_sync_edits(
        &mut self,
        profile: ProfileId,
        edits: Vec<SyncLibraryEdit>,
    ) -> SyncLibraryApplied {
        let mut done = SyncLibraryApplied::default();
        // A tab another device added has never been opened here, so nothing
        // would bring its icon: Essentials first, as they are always on show.
        let mut arrived: Vec<(bool, String)> = Vec::new();
        // Pages whose store changed under them close here, to open again in
        // their new sign-ins; the person asked for it on another device, so
        // this one is told rather than asked.
        let mut effects = Vec::new();
        let stores_before = self.profile_tab_stores(profile);
        for edit in edits {
            let added = match &edit {
                SyncLibraryEdit::AddTab { section, url, .. } => {
                    Some((*section != SyncSection::Essentials, url.clone()))
                }
                _ => None,
            };
            if self.apply_sync_edit(profile, edit, &mut effects) {
                done.applied += 1;
                arrived.extend(added);
            } else {
                done.failed += 1;
            }
        }
        if done.applied > 0 || !effects.is_empty() {
            let _ = self.commit(effects);
        }
        self.tell_store_changes(profile, &stores_before);
        if !arrived.is_empty() {
            arrived.sort_by_key(|(later, _)| *later);
            self.want_icons(
                ro_ipc::IconSurface::Chrome,
                profile,
                arrived.iter().map(|(_, url)| url.as_str()),
            );
        }
        done
    }

    /// The store of every tab in `profile`'s spaces.
    fn profile_tab_stores(&self, profile: ProfileId) -> Vec<(ItemId, Partition)> {
        self.spaces
            .of(profile)
            .into_iter()
            .flat_map(|space| self.keyboard_tabs(space))
            .map(|tab| (tab, self.partition_of(tab)))
            .collect()
    }

    /// One notice for each space whose tabs now use other sign-ins, as a
    /// linked device changed them: "“Work” now uses other sign-ins."
    fn tell_store_changes(&mut self, profile: ProfileId, before: &[(ItemId, Partition)]) {
        let mut spaces: Vec<SpaceId> = Vec::new();
        for (tab, store) in before {
            if self.items.tab(*tab).is_none() || self.partition_of(*tab) == *store {
                continue;
            }
            let space = match self.items.get(*tab).map(|item| item.placement) {
                Some(Placement::Space { space, .. } | Placement::Favorites { space }) => space,
                _ => continue,
            };
            if self.owned_space(profile, space) && !spaces.contains(&space) {
                spaces.push(space);
            }
        }
        for space in self.spaces.of(profile) {
            if !spaces.contains(&space) {
                continue;
            }
            if let Some(name) = self.spaces.get(space).map(|space| space.name.clone()) {
                (self.emit)(Projection::UiCommand(format!(
                    "{SIGN_INS_CHANGED_COMMAND}{name}"
                )));
            }
        }
    }

    /// Items the browser holds now, in every profile, folders and mini
    /// windows too.
    pub(super) fn held_items(&self) -> usize {
        let mut pending: Vec<ItemId> = Vec::new();
        for space in self.spaces.iter().map(|space| space.id) {
            for section in [
                SyncSection::Essentials,
                SyncSection::Pinned,
                SyncSection::Open,
            ] {
                pending.extend_from_slice(self.items.roots(placement(space, section)));
            }
        }
        pending.extend(self.mini_pages());
        let mut count = 0;
        while let Some(id) = pending.pop() {
            count += 1;
            pending.extend_from_slice(self.items.children(id));
        }
        count
    }

    /// Moves new root tab `id` last into the folder named `name` among
    /// `placement`'s roots, made there when there is none. False, and the
    /// tab gone again, when the folder cannot hold it.
    fn move_into_folder(&mut self, id: ItemId, placement: Placement, name: &str) -> bool {
        let found = self.items.roots(placement).iter().copied().find(|root| {
            self.items.get(*root).is_some_and(
                |item| matches!(&item.kind, ItemKind::Folder { name: held } if held == name),
            )
        });
        let folder = match found {
            Some(folder) => folder,
            None => {
                let folder = ItemId::generate();
                let made = self.items.insert(ro_core::item::Item {
                    id: folder,
                    parent: None,
                    placement,
                    kind: ItemKind::Folder {
                        name: name.to_owned(),
                    },
                });
                if !made {
                    let _ = self.items.remove(id);
                    return false;
                }
                folder
            }
        };
        // Items has no way to move a tab into a folder: the new, unloaded tab
        // is taken out and put back as the folder's last child.
        let Some(mut tab) = self.items.get(id).cloned() else {
            return false;
        };
        let _ = self.items.remove(id);
        tab.parent = Some(folder);
        if self.items.insert(tab) {
            return true;
        }
        if found.is_none() {
            let _ = self.items.remove(folder);
        }
        false
    }

    fn synced_login_set(&self, profile: ProfileId, id: LoginSetId) -> bool {
        self.logins
            .get(id)
            .is_some_and(|set| set.profile == profile)
    }

    fn synced_space(&self, profile: ProfileId, space: SpaceId) -> bool {
        self.spaces
            .get(space)
            .is_some_and(|candidate| candidate.profile == profile)
    }

    /// The space of a tab of the shared profile, outside any folder's
    /// ownership checks: Essentials, pinned or open.
    fn synced_tab_space(&self, profile: ProfileId, id: ItemId) -> Option<SpaceId> {
        let item = self.items.get(id).filter(|item| item.tab().is_some())?;
        let space = match item.placement {
            Placement::Favorites { space } | Placement::Space { space, .. } => space,
            Placement::Mini { .. } => return None,
        };
        self.synced_space(profile, space).then_some(space)
    }

    fn apply_sync_edit(
        &mut self,
        profile: ProfileId,
        edit: SyncLibraryEdit,
        effects: &mut Vec<Effect>,
    ) -> bool {
        match edit {
            SyncLibraryEdit::CreateSpace {
                id,
                name,
                look,
                jar,
            } => self
                .spaces
                .create_with_jar(id, profile, &name, look, jar, &self.logins),
            SyncLibraryEdit::UpdateSpace {
                id,
                name,
                look,
                jar,
            } => {
                // The sign-ins are checked first, so a refused set changes
                // nothing at all.
                if !self.synced_space(profile, id) || !self.logins.admits(profile, jar) {
                    return false;
                }
                let named = self.spaces.update(id, &name, look.clone())
                    || self.spaces.get(id).is_some_and(|space| {
                        Some(space.name.as_str()) == ro_core::spaces::space_name(&name).as_deref()
                            && space.look == look
                    });
                if !named {
                    return false;
                }
                let views = self.space_views(id);
                let current = self.spaces.get(id).map_or(Jar::Main, |space| space.jar);
                if self.sync_store_change == SyncStoreChange::Ask
                    && jar != current
                    && !views.is_empty()
                    && super::scope::store_move(
                        self.partition_for(profile, current),
                        self.partition_for(profile, jar),
                    ) != super::scope::StoreMove::Same
                {
                    let choice = jar
                        .set()
                        .map_or(crate::JarChoice::Main, crate::JarChoice::Set);
                    let _ = self.ask_store(
                        profile,
                        super::spaces::StoreAskAction::ChangeJar {
                            space: id,
                            jar: choice,
                        },
                    );
                    return true;
                }
                match self.spaces.set_jar(id, jar, &self.logins) {
                    Ok(true) => {
                        effects.extend(self.rebuild_in_store(&views));
                        true
                    }
                    Ok(false) => true,
                    Err(_) => false,
                }
            }
            SyncLibraryEdit::SetProtection { id, option, choice } => {
                let set = self.protection_available()
                    && self.synced_space(profile, id)
                    && self.spaces.set_protection(id, option, choice).is_ok();
                if set
                    && option == ro_core::protection::ProtectionOption::ForgetOnQuit
                    && choice != ro_core::protection::Choice::On
                {
                    self.forget_turned_off(id);
                }
                set
            }
            SyncLibraryEdit::CreateLoginSet { id, name } => {
                let made = self.login_sets_available()
                    && self
                        .logins
                        .create(id, profile, &name, &self.profiles)
                        .is_ok();
                if made {
                    self.prepare_login_set_store(profile, id);
                }
                made
            }
            SyncLibraryEdit::RenameLoginSet { id, name } => {
                self.synced_login_set(profile, id) && self.logins.rename(id, &name).is_ok()
            }
            // Deleting a set signs its sites out: its store is erased too.
            SyncLibraryEdit::DeleteLoginSet(id) => {
                self.synced_login_set(profile, id) && self.delete_login_set(id)
            }
            SyncLibraryEdit::OrderSpaces(order) => {
                if !order.iter().all(|id| self.synced_space(profile, *id)) {
                    return false;
                }
                for id in order {
                    self.spaces.reorder(id, None);
                }
                true
            }
            SyncLibraryEdit::DeleteSpace(id) => {
                if !self.synced_space(profile, id) {
                    return false;
                }
                let focused = self.windows.focused().map(|window| window.id);
                if self
                    .windows
                    .iter()
                    .any(|window| window.space == id && Some(window.id) != focused)
                {
                    return false;
                }
                let current = self
                    .windows
                    .focused()
                    .map(|window| window.space)
                    .or_else(|| {
                        self.spaces
                            .of(profile)
                            .into_iter()
                            .find(|space| *space != id)
                    });
                let Some(current) = current else {
                    return false;
                };
                self.delete_space(profile, current, id).outcome != OperationOutcome::Rejected
            }
            SyncLibraryEdit::AddTab {
                id,
                space,
                section,
                url,
                title,
                before,
                folder,
            } => {
                let Ok(url) = url::Url::parse(&url) else {
                    return false;
                };
                if !self.synced_space(profile, space)
                    || self.held_items() + SYNC_TAB_HEADROOM >= ro_core::session::MAX_SESSION_ITEMS
                {
                    return false;
                }
                let placement = placement(space, section);
                if !self.items.insert_unloaded_tab(id, placement, url, &title) {
                    return false;
                }
                if let Some(name) = folder {
                    return self.move_into_folder(id, placement, &name);
                }
                if before.is_some() {
                    self.items.move_tab_to_root(id, placement, before);
                }
                true
            }
            SyncLibraryEdit::MoveTab {
                id,
                space,
                section,
                before,
            } => {
                if self.synced_tab_space(profile, id).is_none()
                    || !self.synced_space(profile, space)
                {
                    return false;
                }
                // A tab a window shows stays in that window's space.
                if self.windows.iter().any(|window| {
                    window.space != space
                        && (window.active == Some(id)
                            || window.splits.as_ref().is_some_and(|tree| tree.contains(id)))
                }) {
                    return false;
                }
                let from = self.partition_of(id);
                let placement = placement(space, section);
                let moved = self.items.move_tab_to_root(id, placement, before)
                    || self.items.move_tab_to_root(id, placement, None);
                if moved && self.partition_of(id) != from {
                    effects.extend(self.rebuild_in_store(&[id]));
                }
                moved
            }
            SyncLibraryEdit::RemoveTab(id) => {
                let Some(space) = self.synced_tab_space(profile, id) else {
                    return false;
                };
                // A kept tab is only unloaded by a close; as an open tab it
                // closes for good, into recently closed when it was in front.
                let open = placement(space, SyncSection::Open);
                if self
                    .items
                    .get(id)
                    .is_some_and(|item| item.placement != open)
                {
                    self.items.move_tab_to_root(id, open, None);
                }
                self.close_in_any_space(id);
                self.items.get(id).is_none()
            }
        }
    }
}

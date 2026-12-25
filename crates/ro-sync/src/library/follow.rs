//! A computer that uses the rooms another computer keeps: the keeper's
//! library, followed as a phone follows it, shown in this computer's
//! browser next to the rooms it had of its own.
//!
//! The person turns it on by choice. From then on the browser shows the
//! keeper's rooms, and what the person changes in them goes to the keeper as
//! ordinary edits, queued while the keeper sleeps ([`PhoneLibrary`], the
//! phone's queue). The rooms this computer had before stay as they are, in
//! the browser, and are never sent: each can be shared by one action, which
//! sends a copy with ids of its own; the room here goes only once the keeper
//! took the copy. Turning it off takes the keeper's rooms out of the browser
//! and keeps the rest, the queue too, for the next time.
//!
//! What is per device by design stays here: the open tabs, which room a
//! window shows, and sign-ins (a set's name syncs, never its sign-ins).
//!
//! Nothing here touches a browser or the network by itself: [`FollowHost`]
//! is the browser, and [`exchange`] the keeper's `/v1/state`, the phone's
//! path, unchanged.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use ro_core::protection::ProtectionOption;
use serde::{Deserialize, Serialize};

use super::{
    apply, new_id, Change, HostError, LibItem, LibSpace, Library, LibraryError, MergeReport, Op,
    OpenTab, Outcome, PhoneLibrary, Removed, Section,
};
use crate::client::{self, Introduction, PairingLink, StateSync, SyncError};

/// Shares the list keeps, the newest last.
pub const MAX_SHARES: usize = 32;

/// Where sharing one room of this computer stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareState {
    /// The copy waits for the keeper; the room stays here.
    Waiting,
    /// The keeper took the copy.
    Shared,
    /// The keeper did not take the copy; the room stays here.
    Declined,
}

/// One room of this computer, shared into the keeper's rooms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    /// The room here.
    pub room: String,
    /// The copy's id in the keeper's rooms.
    pub copy: String,
    /// The room's name when it was shared.
    pub name: String,
    pub state: ShareState,
    /// The edits that carry the copy, by id.
    #[serde(default)]
    pub ops: Vec<String>,
    /// The copy's pages, sent once the keeper holds the room: a page sent
    /// for a room the keeper refused would land in its first room.
    #[serde(default)]
    pub pages: Vec<Op>,
    /// Not every page went (an address the library does not take, or one
    /// the keeper did not take): the room here stays after the copy is in.
    #[serde(default)]
    pub keep: bool,
}

/// How the keeper answered the last exchange.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Not asked yet.
    #[default]
    Unknown,
    Ok,
    /// Asleep, off, or off the tailnet: edits wait.
    Unreachable,
    /// It turned this computer away. No signed word says why, so people
    /// read "Could not sync", and nothing changes but that edits wait.
    Refused,
    /// Sync is off there.
    SyncOff,
    /// It runs an ro from before shared rooms.
    TooOld,
    /// Anything else; the next exchange tries again.
    Failed,
}

impl Reach {
    fn of(error: &SyncError) -> Self {
        match error {
            SyncError::Unreachable => Self::Unreachable,
            SyncError::Unauthorized | SyncError::NotApproved { .. } | SyncError::WrongMac => {
                Self::Refused
            }
            SyncError::MacSyncOff => Self::SyncOff,
            // Two clocks far apart (`SyncError::Clock`) read as this too:
            // the keeper still lets this computer in, and Settings says
            // which clock is off.
            _ => Self::Failed,
        }
    }
}

/// Why a room was not shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ShareError {
    #[error("this computer does not use another computer's rooms")]
    NotFollowing,
    #[error("the room is not one of this computer's own")]
    NotOwn,
    #[error("the room is already on its way")]
    Waiting,
    #[error("the keeper's rooms cannot take the room")]
    Refused,
    #[error("too many edits wait to reach the keeper")]
    QueueFull,
    #[error("the browser could not read its rooms now")]
    Unavailable,
}

/// What this computer keeps of the keeper's rooms. Saved whole after each
/// change (`crate::sidecar::Sidecar::set_followed`); every field may be
/// missing from a file an older build wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Following {
    /// The browser shows the keeper's rooms. Off keeps the rest for the
    /// next time.
    #[serde(default)]
    pub on: bool,
    /// The keeper, by the id its link names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<String>,
    /// This computer's own rooms: never sent, never changed by the keeper.
    #[serde(default)]
    pub own_rooms: Vec<String>,
    /// This computer's own sign-in sets, as `own_rooms`.
    #[serde(default)]
    pub own_sets: Vec<String>,
    /// The keeper's document and the edits made here it has not answered.
    #[serde(default)]
    pub library: PhoneLibrary,
    /// The keeper's rooms as the browser was last told to show them; None
    /// before the first time, when nothing shown is the person's edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<Library>,
    #[serde(default)]
    pub shares: Vec<Share>,
    #[serde(default)]
    pub reach: Reach,
    /// When the keeper last answered, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ok: Option<i64>,
}

/// Whether the keeper's rooms can hold `page`: a web page. Another, such
/// as a file on this computer, stays only here.
fn holds(page: &LibItem) -> bool {
    super::valid_web_url(&page.url)
}

/// `space` without the pages the keeper's rooms cannot hold.
fn held(space: &LibSpace) -> LibSpace {
    LibSpace {
        essentials: space
            .essentials
            .iter()
            .filter(|p| holds(p))
            .cloned()
            .collect(),
        pinned: space.pinned.iter().filter(|p| holds(p)).cloned().collect(),
        ..space.clone()
    }
}

/// `list` from the keeper with the pages of `here` (the same list as the
/// browser shows it) that only this computer keeps, each after the page it
/// followed here.
fn with_pages_here(mut list: Vec<LibItem>, here: &[LibItem]) -> Vec<LibItem> {
    let mut after: Option<&str> = None;
    for page in here {
        if holds(page) {
            after = Some(page.id.as_str());
            continue;
        }
        let at = match after {
            None => 0,
            Some(id) => list
                .iter()
                .position(|held| held.id == id)
                .map_or(list.len(), |at| at + 1),
        };
        list.insert(at, page.clone());
        after = Some(page.id.as_str());
    }
    list
}

fn ids<'a>(spaces: impl IntoIterator<Item = &'a LibSpace>) -> HashSet<String> {
    spaces.into_iter().map(|space| space.id.clone()).collect()
}

/// The same items under new ids.
fn fresh(items: &[LibItem]) -> Vec<LibItem> {
    items
        .iter()
        .map(|item| LibItem {
            id: new_id(),
            ..item.clone()
        })
        .collect()
}

impl Following {
    /// Reads what was saved; a file that does not read starts over, as the
    /// phone's `library.json` does: the keeper holds the rooms.
    pub fn from_json(json: Option<&str>) -> Self {
        json.and_then(|json| serde_json::from_str::<Self>(json).ok())
            .map(|mut following| {
                following.library.queue.retain(super::QueuedOp::is_valid);
                following
            })
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// The edits that wait for the keeper.
    pub fn pending(&self) -> usize {
        self.library.queue.len()
    }

    /// Pages in the keeper's rooms here that its rooms cannot hold, such as
    /// a file on this computer: they stay only on this computer.
    pub fn pages_only_here(&self, rooms: &Library) -> usize {
        if !self.on {
            return 0;
        }
        self.keepers_spaces(rooms)
            .flat_map(|space| space.essentials.iter().chain(&space.pinned))
            .filter(|page| !holds(page))
            .count()
    }

    /// The rooms in `rooms` that are the keeper's: every one but this
    /// computer's own.
    fn keepers_spaces<'a>(&'a self, rooms: &'a Library) -> impl Iterator<Item = &'a LibSpace> {
        rooms
            .spaces
            .iter()
            .filter(|space| !self.own_rooms.contains(&space.id))
    }

    /// Starts showing the rooms of `keeper`. `rooms` is what the browser
    /// shows now: each stays this computer's own, but for a room that is
    /// already the keeper's from an earlier time.
    pub fn start(&mut self, keeper: &str, rooms: &Library) {
        if self.keeper.as_deref() != Some(keeper) {
            *self = Self {
                keeper: Some(keeper.to_owned()),
                ..Self::default()
            };
        }
        let theirs = self.library.view();
        let shared = ids(&theirs.spaces);
        let shared_sets: HashSet<&str> = theirs
            .login_sets()
            .iter()
            .map(|set| set.id.as_str())
            .collect();
        self.own_rooms = rooms
            .spaces
            .iter()
            .filter(|space| !shared.contains(&space.id))
            .map(|space| space.id.clone())
            .collect();
        self.own_sets = rooms
            .login_sets()
            .iter()
            .filter(|set| !shared_sets.contains(set.id.as_str()))
            .map(|set| set.id.clone())
            .collect();
        self.shown = None;
        self.on = true;
    }

    /// Stops showing the keeper's rooms: what the browser shows next. The
    /// person's last edits are queued first, and the queue stays for the
    /// next time. The keeper's rooms leave; their open tabs go to this
    /// computer's first room, and sign-in sets stay, so nothing signs out.
    /// A page only this computer keeps in them opens in that room too.
    /// With no room of its own left, the browser keeps what it shows, now
    /// this computer's own, as after Start over: the keeper is forgotten
    /// here, with what waited for it, which can no longer be sent.
    pub fn stop(&mut self, rooms: &Library, open: &[OpenTab]) -> (Library, Vec<OpenTab>) {
        if self.on {
            self.note(rooms, open);
        }
        self.on = false;
        self.shown = None;
        let own: HashSet<&str> = self.own_rooms.iter().map(String::as_str).collect();
        let spaces: Vec<LibSpace> = rooms
            .spaces
            .iter()
            .filter(|space| own.contains(space.id.as_str()))
            .cloned()
            .collect();
        let Some(home) = spaces.first().map(|space| space.id.clone()) else {
            *self = Self::default();
            return (rooms.clone(), open.to_vec());
        };
        let pages_here = rooms
            .spaces
            .iter()
            .filter(|space| !own.contains(space.id.as_str()))
            .flat_map(|space| space.essentials.iter().chain(&space.pinned))
            .filter(|page| !holds(page))
            .map(|page| OpenTab {
                space: home.clone(),
                item: LibItem {
                    folder: None,
                    ..page.clone()
                },
            });
        let open = open
            .iter()
            .map(|tab| OpenTab {
                space: if own.contains(tab.space.as_str()) {
                    tab.space.clone()
                } else {
                    home.clone()
                },
                item: tab.item.clone(),
            })
            .chain(pages_here)
            .collect();
        (
            Library {
                spaces,
                ..rooms.clone()
            },
            open,
        )
    }

    /// The keeper's part of what the browser shows: every room but this
    /// computer's own, and every sign-in set but its own.
    fn theirs(&self, rooms: &Library) -> Library {
        let own: HashSet<&str> = self.own_rooms.iter().map(String::as_str).collect();
        let own_sets: HashSet<&str> = self.own_sets.iter().map(String::as_str).collect();
        let view = self.library.view();
        Library {
            spaces: rooms
                .spaces
                .iter()
                .filter(|space| !own.contains(space.id.as_str()))
                .map(held)
                .collect(),
            logins: rooms.logins.as_ref().map(|sets| {
                sets.iter()
                    .filter(|set| !own_sets.contains(set.id.as_str()))
                    .cloned()
                    .collect()
            }),
            protection_options: view.protection_options,
            settings: view.settings,
            trash: Vec::new(),
        }
    }

    /// Queues what the person changed in the keeper's rooms since they were
    /// last shown; how many edits went in the queue.
    fn note(&mut self, rooms: &Library, open: &[OpenTab]) -> usize {
        let Some(shown) = self.shown.clone() else {
            return 0;
        };
        let now = self.theirs(rooms);
        let open: HashSet<&str> = open.iter().map(|tab| tab.item.id.as_str()).collect();
        let mut queued = 0;
        for op in ops_between(&shown, &now, &open) {
            match self.library.edit(op) {
                Ok(Outcome::Applied) => queued += 1,
                Err(LibraryError::QueueFull) => break,
                Ok(_) | Err(LibraryError::Invalid) => {}
            }
        }
        queued
    }

    /// Takes the browser as it shows the rooms now as what it was told to
    /// show, after it could not make every change: what it kept is not the
    /// person's edit.
    pub fn resync(&mut self, rooms: &Library) {
        if self.on {
            self.shown = Some(self.theirs(rooms));
        }
    }

    /// Queues what the person changed in the keeper's rooms, and gives what
    /// the browser shows next: the keeper's rooms as this computer holds
    /// them, its queued edits on top, where the keeper's rooms stood among
    /// this computer's own (first, the first time); its own rooms as they
    /// are, but for one whose copy the keeper took; and every open tab where
    /// it is, but for those of such a room, which go to its copy.
    pub fn settle(&mut self, rooms: &Library, open: &[OpenTab]) -> (Library, Vec<OpenTab>) {
        if !self.on {
            return (rooms.clone(), open.to_vec());
        }
        self.note(rooms, open);
        let here = ids(&rooms.spaces);
        self.own_rooms.retain(|id| here.contains(id));
        let view = self.library.view();
        let in_view = ids(&view.spaces);
        // A room the keeper holds is its own, never this computer's too: a
        // computer that kept the keeper's rooms as its own (Start over, or
        // off with no room of its own) shows each once when it follows again.
        self.own_rooms.retain(|id| !in_view.contains(id));
        let view_sets: HashSet<&str> = view
            .login_sets()
            .iter()
            .map(|set| set.id.as_str())
            .collect();
        self.own_sets.retain(|id| !view_sets.contains(id.as_str()));
        let own_before: HashSet<String> = self.own_rooms.iter().cloned().collect();
        let waiting: HashSet<&str> = self
            .shares
            .iter()
            .filter(|share| share.state == ShareState::Waiting)
            .map(|share| share.copy.as_str())
            .collect();
        let replaced: HashMap<String, String> = self
            .shares
            .iter()
            .filter(|share| {
                share.state == ShareState::Shared && !share.keep && in_view.contains(&share.copy)
            })
            .map(|share| (share.room.clone(), share.copy.clone()))
            .collect();
        // A page the keeper's rooms cannot hold stays here, where its person
        // put it: the browser holds it, and nothing else does.
        let here: HashMap<&str, &LibSpace> = rooms
            .spaces
            .iter()
            .map(|space| (space.id.as_str(), space))
            .collect();
        let keeper: Vec<LibSpace> = view
            .spaces
            .iter()
            .filter(|space| !waiting.contains(space.id.as_str()))
            .map(|space| match here.get(space.id.as_str()) {
                Some(shown) if !own_before.contains(space.id.as_str()) => LibSpace {
                    essentials: with_pages_here(space.essentials.clone(), &shown.essentials),
                    pinned: with_pages_here(space.pinned.clone(), &shown.pinned),
                    ..space.clone()
                },
                _ => space.clone(),
            })
            .collect();
        let own: HashSet<&str> = self.own_rooms.iter().map(String::as_str).collect();
        let mut spaces = Vec::new();
        let mut placed = false;
        for space in &rooms.spaces {
            if own.contains(space.id.as_str()) {
                if !replaced.contains_key(space.id.as_str()) {
                    spaces.push(space.clone());
                }
            } else if !placed {
                spaces.extend(keeper.iter().cloned());
                placed = true;
            }
        }
        if !placed {
            spaces.splice(0..0, keeper.iter().cloned());
        }
        let own_sets: HashSet<&str> = self.own_sets.iter().map(String::as_str).collect();
        let logins = rooms.logins.as_ref().map(|held| {
            held.iter()
                .filter(|set| own_sets.contains(set.id.as_str()))
                .chain(view.login_sets())
                .cloned()
                .collect()
        });
        let open = open
            .iter()
            .map(|tab| OpenTab {
                space: replaced
                    .get(tab.space.as_str())
                    .map_or_else(|| tab.space.clone(), Clone::clone),
                item: tab.item.clone(),
            })
            .collect();
        let shows = Library {
            spaces,
            logins,
            ..rooms.clone()
        };
        // A room the keeper's copy replaced is no longer this computer's.
        self.own_rooms.retain(|id| !replaced.contains_key(id));
        self.shown = Some(self.theirs(&shows));
        (shows, open)
    }

    /// Shares room `room` of this computer: a copy, with ids of its own, goes
    /// to the keeper as ordinary edits, as a restore of a deleted room does.
    /// The copy shows here, and the room goes, only once the keeper took it.
    /// A sign-in set goes as a new set of the same name: sign-ins never
    /// sync. Gives the copy's id.
    pub fn share(&mut self, rooms: &Library, room: &str) -> Result<String, ShareError> {
        if !self.on {
            return Err(ShareError::NotFollowing);
        }
        if !self.own_rooms.iter().any(|id| id == room) {
            return Err(ShareError::NotOwn);
        }
        if self
            .shares
            .iter()
            .any(|share| share.room == room && share.state == ShareState::Waiting)
        {
            return Err(ShareError::Waiting);
        }
        let space = rooms
            .spaces
            .iter()
            .find(|space| space.id == room)
            .ok_or(ShareError::NotOwn)?;
        let takes_logins = self.library.confirmed.takes_logins();
        let mut ops = Vec::new();
        let login = match (&space.login, takes_logins) {
            (Some(set), true) => {
                let id = new_id();
                let name = rooms
                    .login_sets()
                    .iter()
                    .find(|held| held.id == *set)
                    .map_or_else(|| space.name.clone(), |held| held.name.clone());
                ops.push(Op::LoginSetCreate {
                    id: id.clone(),
                    name,
                });
                Some(id)
            }
            _ => None,
        };
        let copy = LibSpace {
            id: new_id(),
            login,
            essentials: fresh(&space.essentials),
            pinned: fresh(&space.pinned),
            ..space.clone()
        };
        let (pages, room_ops): (Vec<Op>, Vec<Op>) = Removed::Space {
            space: copy.clone(),
            open: Vec::new(),
        }
        .restore_ops()
        .into_iter()
        .partition(|op| matches!(op, Op::ItemAdd { .. }));
        ops.extend(room_ops);
        let before = self.library.clone();
        let mut sent = Vec::new();
        let mut room_went = false;
        let mut keep = false;
        for op in ops {
            let is_room = matches!(op, Op::SpaceCreate { .. });
            let id = new_id();
            match self.library.edit_with_id(id.clone(), op) {
                Ok(Outcome::Applied) => {
                    room_went |= is_room;
                    sent.push(id);
                }
                Err(LibraryError::QueueFull) => {
                    self.library = before;
                    return Err(ShareError::QueueFull);
                }
                // A protection option the keeper does not take, or a page it
                // could not hold: the rest goes, and the room here stays.
                Ok(_) | Err(LibraryError::Invalid) => keep = true,
            }
            if is_room && !room_went {
                self.library = before;
                return Err(ShareError::Refused);
            }
        }
        self.shares.push(Share {
            room: room.to_owned(),
            copy: copy.id.clone(),
            name: space.name.clone(),
            state: ShareState::Waiting,
            ops: sent,
            pages,
            keep,
        });
        if self.shares.len() > MAX_SHARES {
            if let Some(at) = self
                .shares
                .iter()
                .position(|share| share.state != ShareState::Waiting)
            {
                self.shares.remove(at);
            }
        }
        Ok(copy.id)
    }

    /// Takes what the keeper answered about shares: a copy whose edits were
    /// all answered is shared when the keeper holds it, declined when not.
    fn answered(&mut self, report: &MergeReport) {
        let declined: HashSet<&str> = report
            .declined
            .iter()
            .map(|(queued, _)| queued.id.as_str())
            .collect();
        let queued = self.library.queued_ids();
        let held = ids(&self.library.confirmed.spaces);
        for share in &mut self.shares {
            if share.state != ShareState::Waiting {
                continue;
            }
            if share.ops.iter().any(|id| declined.contains(id.as_str())) {
                share.keep = true;
            }
            if share.ops.iter().any(|id| queued.contains(id)) {
                continue;
            }
            if !held.contains(&share.copy) {
                share.state = ShareState::Declined;
                continue;
            }
            if share.pages.is_empty() {
                share.state = ShareState::Shared;
                continue;
            }
            for page in std::mem::take(&mut share.pages) {
                let id = new_id();
                match self.library.edit_with_id(id.clone(), page) {
                    Ok(Outcome::Applied) => share.ops.push(id),
                    // A page the room already holds, or one the keeper
                    // cannot take: the room here stays.
                    Ok(_) | Err(_) => share.keep = true,
                }
            }
            if !share
                .ops
                .iter()
                .any(|id| self.library.queue.iter().any(|q| q.id == *id))
            {
                share.state = ShareState::Shared;
            }
        }
    }

    /// Takes the answer of an exchange that ran on a copy of the library.
    fn take(&mut self, answered: PhoneLibrary, sent: &HashSet<String>, report: &MergeReport) {
        self.library.take_answer(answered, sent, &report.rebound);
        self.answered(report);
    }
}

/// The edits that turn `was` into `now`, in an order [`apply`] takes:
/// sign-in sets made or renamed, rooms made and changed, their order, pages
/// that left (to the open tabs `open` names, or closed), pages added and
/// moved, then rooms and sets deleted. Each edit is checked on a copy of
/// `was`; one that would change nothing is left out.
pub fn ops_between(was: &Library, now: &Library, open: &HashSet<&str>) -> Vec<Op> {
    let mut work = was.clone();
    let careful = was.settings.careful_deletes;
    let mut ops = Vec::new();
    let mut push = |work: &mut Library, op: Op| {
        if op.is_valid() && apply(work, &op, careful, None).outcome == Outcome::Applied {
            ops.push(op);
        }
    };
    if was.takes_logins() {
        for set in now.login_sets() {
            let held = work
                .login_sets()
                .iter()
                .find(|held| held.id == set.id)
                .map(|held| held.name.clone());
            match held {
                None => push(
                    &mut work,
                    Op::LoginSetCreate {
                        id: set.id.clone(),
                        name: set.name.clone(),
                    },
                ),
                Some(name) if name != set.name => push(
                    &mut work,
                    Op::LoginSetRename {
                        id: set.id.clone(),
                        name: Change {
                            from: name,
                            to: set.name.clone(),
                        },
                    },
                ),
                Some(_) => {}
            }
        }
    }
    for space in &now.spaces {
        if work.space(&space.id).is_none() {
            push(
                &mut work,
                Op::SpaceCreate {
                    id: space.id.clone(),
                    name: space.name.clone(),
                    look: space.look.clone(),
                    before: None,
                    login: space.login.clone(),
                },
            );
        }
        let Some(held) = work.space(&space.id).cloned() else {
            continue;
        };
        let change = |from: &String, to: &String| {
            (from != to).then(|| Change {
                from: from.clone(),
                to: to.clone(),
            })
        };
        let name = change(&held.name, &space.name);
        let look = (held.look != space.look).then(|| Change {
            from: held.look.clone(),
            to: space.look.clone(),
        });
        let login = (held.login != space.login).then(|| Change {
            from: held.login.clone(),
            to: space.login.clone(),
        });
        if name.is_some() || look.is_some() || login.is_some() {
            push(
                &mut work,
                Op::SpaceUpdate {
                    id: space.id.clone(),
                    name,
                    look,
                    login,
                },
            );
        }
        for option in ProtectionOption::ALL {
            let (from, to) = (held.protection.get(option), space.protection.get(option));
            if from != to {
                push(
                    &mut work,
                    Op::SpaceProtect {
                        id: space.id.clone(),
                        option: option.as_str().to_owned(),
                        change: Change { from, to },
                    },
                );
            }
        }
    }
    // The order, from the end, so the room each goes before is in place.
    let wanted: Vec<&str> = now
        .spaces
        .iter()
        .map(|space| space.id.as_str())
        .filter(|id| work.space(id).is_some())
        .collect();
    for (at, id) in wanted.iter().enumerate().rev() {
        let next = wanted.get(at + 1).copied();
        let Some(here) = work.spaces.iter().position(|space| space.id == *id) else {
            continue;
        };
        let after = work.spaces[here + 1..]
            .iter()
            .map(|space| space.id.as_str())
            .find(|later| wanted.contains(later));
        if after != next {
            push(
                &mut work,
                Op::SpaceReorder {
                    id: (*id).to_owned(),
                    before: next.map(str::to_owned),
                },
            );
        }
    }
    let kept = now.placements();
    let rooms = ids(&now.spaces);
    // A page of a room that goes goes with the room.
    let gone: Vec<(String, String, String)> = work
        .placements()
        .into_iter()
        .filter(|(id, (space, ..))| !kept.contains_key(id) && rooms.contains(&space.id))
        .map(|(id, (space, _, item))| (id.to_owned(), space.id.clone(), item.url.clone()))
        .collect();
    for (id, space, url) in gone {
        let op = if open.contains(id.as_str()) {
            Op::ItemMove {
                id,
                space: space.clone(),
                section: Section::Open,
                before: None,
                expect_space: space,
            }
        } else {
            Op::ItemRemove {
                id,
                expect_url: url,
            }
        };
        push(&mut work, op);
    }
    for space in &now.spaces {
        for (section, list) in [
            (Section::Essentials, &space.essentials),
            (Section::Pinned, &space.pinned),
        ] {
            for (at, item) in list.iter().enumerate().rev() {
                let next = list.get(at + 1).map(|next| next.id.clone());
                let held = work
                    .find_item(&item.id)
                    .map(|(space_at, held_section, index)| {
                        let held_space = &work.spaces[space_at];
                        let after = held_space
                            .list(held_section)
                            .and_then(|list| list.get(index + 1))
                            .map(|next| next.id.clone());
                        (held_space.id.clone(), held_section, after)
                    });
                match held {
                    None => push(
                        &mut work,
                        Op::ItemAdd {
                            id: item.id.clone(),
                            space: space.id.clone(),
                            section,
                            url: item.url.clone(),
                            title: item.title.clone(),
                            before: next,
                            folder: None,
                        },
                    ),
                    Some((held_space, held_section, after))
                        if held_space != space.id || held_section != section || after != next =>
                    {
                        push(
                            &mut work,
                            Op::ItemMove {
                                id: item.id.clone(),
                                space: space.id.clone(),
                                section,
                                before: next,
                                expect_space: held_space,
                            },
                        );
                    }
                    Some(_) => {}
                }
            }
        }
    }
    for space in &was.spaces {
        if !rooms.contains(&space.id) {
            push(
                &mut work,
                Op::SpaceDelete {
                    id: space.id.clone(),
                },
            );
        }
    }
    if was.takes_logins() {
        let sets: HashSet<&str> = now.login_sets().iter().map(|set| set.id.as_str()).collect();
        for set in was.login_sets() {
            if !sets.contains(set.id.as_str()) {
                push(&mut work, Op::LoginSetDelete { id: set.id.clone() });
            }
        }
    }
    ops
}

/// The browser, as a computer that follows another's rooms sees it.
pub trait FollowHost: Send + Sync {
    /// The rooms the browser shows now (the profile linked devices share,
    /// this computer's own rooms too), with its open tabs.
    fn read(&self) -> Result<(Library, Vec<OpenTab>), HostError>;
    /// Calls `settle` once, in the browser's own turn, with the rooms it
    /// shows then; the browser then shows the rooms `settle` gives. True
    /// when it could make every change.
    fn show(&self, settle: Settle) -> Result<bool, HostError>;
}

/// What the browser runs in its turn: the rooms and open tabs it shows,
/// to the ones it shows next.
pub type Settle = Arc<dyn Fn(&Library, &[OpenTab]) -> (Library, Vec<OpenTab>) + Send + Sync>;

fn lock(state: &Mutex<Following>) -> MutexGuard<'_, Following> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Has the browser show the keeper's rooms as this computer holds them,
/// queuing what the person changed first ([`Following::settle`]).
pub fn settle(state: &Arc<Mutex<Following>>, host: &dyn FollowHost) -> Result<(), HostError> {
    let held = Arc::clone(state);
    let took = host.show(Arc::new(move |rooms, open| lock(&held).settle(rooms, open)))?;
    if !took {
        let (rooms, _) = host.read()?;
        lock(state).resync(&rooms);
    }
    Ok(())
}

/// Starts following `keeper` and shows its rooms as this computer holds
/// them so far: none, the first time.
pub fn start(
    state: &Arc<Mutex<Following>>,
    host: &dyn FollowHost,
    keeper: &str,
) -> Result<(), HostError> {
    let (rooms, _) = host.read()?;
    lock(state).start(keeper, &rooms);
    settle(state, host)
}

/// Stops following: the keeper's rooms leave the browser ([`Following::stop`]).
pub fn stop(state: &Arc<Mutex<Following>>, host: &dyn FollowHost) -> Result<(), HostError> {
    let held = Arc::clone(state);
    let shown = host.show(Arc::new(move |rooms, open| lock(&held).stop(rooms, open)));
    // Off all the same. A browser that could not take every room out
    // keeps them; turning this on again finds them the keeper's, by their
    // ids.
    let mut following = lock(state);
    following.on = false;
    following.shown = None;
    drop(following);
    shown.map(|_| ())
}

/// Shares room `room` of this computer ([`Following::share`]).
pub fn share(
    state: &Arc<Mutex<Following>>,
    host: &dyn FollowHost,
    room: &str,
) -> Result<String, ShareError> {
    if !lock(state).on {
        return Err(ShareError::NotFollowing);
    }
    let (rooms, _) = host.read().map_err(|_| ShareError::Unavailable)?;
    lock(state).share(&rooms, room)
}

/// One exchange with the keeper over its link, on a copy of the library,
/// so edits made meanwhile wait for the next one. `kind` is what this
/// computer is ("Mac"). The request is stamped by the keeper's clock:
/// `offset_secs` from this one, as the household last learned it
/// ([`crate::sidecar::KeptLink::offset_secs`]).
pub fn exchange(
    state: &Arc<Mutex<Following>>,
    link: &PairingLink,
    offset_secs: i64,
    kind: Option<&str>,
    now: i64,
) -> Result<(), SyncError> {
    exchange_by(state, now, offset_secs, |library, offset_secs| {
        client::sync_state_by_their_clock(
            link,
            offset_secs,
            library,
            Introduction { kind, name: None },
        )
    })
}

/// [`exchange`] by any way of reaching the keeper: `call` asks it with
/// the library and the seconds to add to this clock.
pub(crate) fn exchange_by(
    state: &Arc<Mutex<Following>>,
    now: i64,
    offset_secs: i64,
    mut call: impl FnMut(&mut PhoneLibrary, i64) -> Result<StateSync, SyncError>,
) -> Result<(), SyncError> {
    let (mut copy, sent) = {
        let following = lock(state);
        if !following.on {
            return Ok(());
        }
        (following.library.clone(), following.library.queued_ids())
    };
    let mut answer = call(&mut copy, offset_secs);
    // Its time came signed by it: stamp by it and ask once more, as the
    // household exchange does. The refused request changed nothing there.
    if let Err(SyncError::Clock { now: theirs }) = answer {
        answer = call(&mut copy, theirs.saturating_sub(now));
    }
    let mut following = lock(state);
    match answer {
        Ok(StateSync::Synced { report, .. }) => {
            following.take(copy, &sent, &report);
            following.reach = Reach::Ok;
            following.last_ok = Some(now);
            Ok(())
        }
        Ok(StateSync::Unsupported) => {
            following.reach = Reach::TooOld;
            Ok(())
        }
        Err(error) => {
            following.reach = Reach::of(&error);
            Err(error)
        }
    }
}

/// One round: what the person changed goes in the queue, the keeper is
/// asked, and the browser shows its answer.
pub fn round(
    state: &Arc<Mutex<Following>>,
    host: &dyn FollowHost,
    link: &PairingLink,
    offset_secs: i64,
    kind: Option<&str>,
    now: i64,
) -> Result<(), SyncError> {
    if !lock(state).on {
        return Ok(());
    }
    // A browser not up yet shows nothing to settle; the exchange still goes.
    let _ = settle(state, host);
    let exchanged = exchange(state, link, offset_secs, kind, now);
    let _ = settle(state, host);
    exchanged
}

#[cfg(test)]
mod tests;

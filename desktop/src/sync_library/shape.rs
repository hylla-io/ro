//! The shared spaces as the library holds them, and the shell edits that
//! turn what the shell shows into another library: plain data, on every
//! target. The hub's host (macOS) reads and changes the shell with them, and
//! so does a computer that follows another's rooms (`crate::sync_rooms`).

use ro_app::sync_library::{
    SyncLibraryEdit, SyncLibrarySnapshot, SyncLoginSet, SyncSection, SyncSpace, SyncTab,
};
use ro_core::ids::LoginSetId;
use ro_core::logins::Jar;
use ro_sync::library::{LibItem, LibLoginSet, LibSpace, OpenTab, Section};
use std::collections::{HashMap, HashSet};

pub(crate) fn item_of(tab: &SyncTab) -> LibItem {
    LibItem {
        id: tab.id.to_string(),
        url: tab.url.clone(),
        title: tab.title.clone(),
        folder: tab.folder.clone(),
    }
}

pub(crate) fn space_of(space: &SyncSpace) -> LibSpace {
    LibSpace {
        id: space.id.to_string(),
        name: space.name.clone(),
        look: space.look.clone(),
        essentials: space.essentials.iter().map(item_of).collect(),
        pinned: space.pinned.iter().map(item_of).collect(),
        login: space.jar.set().map(|id| id.to_string()),
        protection: space.protection,
    }
}

/// The protection options this Mac takes from linked devices, by their
/// names in the library; None where it keeps no room protection.
pub(crate) fn protection_options_of(snapshot: &SyncLibrarySnapshot) -> Option<Vec<String>> {
    snapshot.protection_options.as_ref().map(|options| {
        options
            .iter()
            .map(|option| option.as_str().to_owned())
            .collect()
    })
}

/// The shared profile's sign-in sets as the library holds them; None where
/// the browser offers none.
pub(crate) fn logins_of(snapshot: &SyncLibrarySnapshot) -> Option<Vec<LibLoginSet>> {
    snapshot.logins.as_ref().map(|logins| {
        logins
            .iter()
            .map(|set: &SyncLoginSet| LibLoginSet {
                id: set.id.to_string(),
                name: set.name.clone(),
            })
            .collect()
    })
}

/// A space's sign-ins from the library's `login`; none when it names no set
/// id at all.
fn jar_of(login: Option<&str>) -> Option<Jar> {
    match login {
        None => Some(Jar::Main),
        Some(id) => LoginSetId::parse(id).map(Jar::Set),
    }
}

/// The shared spaces as the library holds them, and this Mac's open tabs.
pub(crate) fn library_of(snapshot: &SyncLibrarySnapshot) -> (Vec<LibSpace>, Vec<OpenTab>) {
    let spaces = snapshot.spaces.iter().map(space_of).collect();
    let open = snapshot
        .spaces
        .iter()
        .flat_map(|space| {
            space.open.iter().map(|tab| OpenTab {
                space: space.id.to_string(),
                item: item_of(tab),
            })
        })
        .collect();
    (spaces, open)
}

/// The shell edits that turn sign-in sets `before` into `after`: new and
/// renamed sets, then, apart, deleted ones.
pub(crate) fn login_edits(
    before: &[LibLoginSet],
    after: &[LibLoginSet],
) -> (Vec<SyncLibraryEdit>, Vec<SyncLibraryEdit>) {
    let mut made = Vec::new();
    for set in after {
        let Some(id) = LoginSetId::parse(&set.id) else {
            continue;
        };
        match before.iter().find(|held| held.id == set.id) {
            None => made.push(SyncLibraryEdit::CreateLoginSet {
                id,
                name: set.name.clone(),
            }),
            Some(held) if held.name != set.name => made.push(SyncLibraryEdit::RenameLoginSet {
                id,
                name: set.name.clone(),
            }),
            Some(_) => {}
        }
    }
    let gone = before
        .iter()
        .filter(|held| after.iter().all(|set| set.id != held.id))
        .filter_map(|held| LoginSetId::parse(&held.id))
        .map(SyncLibraryEdit::DeleteLoginSet)
        .collect();
    (made, gone)
}

pub(crate) type Held<'a> = (&'a [LibSpace], &'a [OpenTab]);

/// Every tab by id: its space, section and the tab after it in its list.
fn placements<'a>(
    (spaces, open): Held<'a>,
) -> HashMap<&'a str, (&'a str, Section, Option<&'a str>, &'a LibItem)> {
    let mut all = HashMap::new();
    for space in spaces {
        for (section, list) in [
            (Section::Essentials, &space.essentials),
            (Section::Pinned, &space.pinned),
        ] {
            for (at, item) in list.iter().enumerate() {
                let next = list.get(at + 1).map(|next| next.id.as_str());
                all.insert(item.id.as_str(), (space.id.as_str(), section, next, item));
            }
        }
    }
    for tab in open {
        all.insert(
            tab.item.id.as_str(),
            (tab.space.as_str(), Section::Open, None, &tab.item),
        );
    }
    all
}

fn section_of(section: Section) -> SyncSection {
    match section {
        Section::Essentials => SyncSection::Essentials,
        Section::Pinned => SyncSection::Pinned,
        Section::Open => SyncSection::Open,
    }
}

/// The shell edits that turn `before` into `after`: new spaces, changed
/// ones and their order, then closed tabs, then each list from its end so the
/// tab a new or moved one goes before is already in place, then deleted
/// spaces, whose tabs go with them.
pub(crate) fn edits_between(before: Held<'_>, after: Held<'_>) -> Vec<SyncLibraryEdit> {
    let space_id = |id: &str| ro_core::ids::SpaceId::parse(id);
    let item_id = |id: &str| ro_core::ids::ItemId::parse(id);
    let had: HashMap<&str, &LibSpace> = before
        .0
        .iter()
        .map(|space| (space.id.as_str(), space))
        .collect();
    let has: HashSet<&str> = after.0.iter().map(|space| space.id.as_str()).collect();
    let mut edits = Vec::new();
    for space in after.0 {
        let Some(id) = space_id(&space.id) else {
            continue;
        };
        let Some(jar) = jar_of(space.login.as_deref()) else {
            continue;
        };
        let held = had.get(space.id.as_str());
        match held {
            None => edits.push(SyncLibraryEdit::CreateSpace {
                id,
                name: space.name.clone(),
                look: space.look.clone(),
                jar,
            }),
            Some(held)
                if held.name != space.name
                    || held.look != space.look
                    || held.login != space.login =>
            {
                edits.push(SyncLibraryEdit::UpdateSpace {
                    id,
                    name: space.name.clone(),
                    look: space.look.clone(),
                    jar,
                });
            }
            Some(_) => {}
        }
        // Protection changes only by its own edit, one option at a time;
        // a new space starts on the app's settings.
        let before = held.map(|held| held.protection).unwrap_or_default();
        for option in ro_core::protection::ProtectionOption::ALL {
            let choice = space.protection.get(option);
            if before.get(option) != choice {
                edits.push(SyncLibraryEdit::SetProtection { id, option, choice });
            }
        }
    }
    // A new space goes last; any other order is sent whole.
    let expected: Vec<&str> = before
        .0
        .iter()
        .map(|space| space.id.as_str())
        .filter(|id| has.contains(id))
        .chain(
            after
                .0
                .iter()
                .map(|space| space.id.as_str())
                .filter(|id| !had.contains_key(id)),
        )
        .collect();
    if after.0.iter().map(|space| space.id.as_str()).ne(expected) {
        edits.push(SyncLibraryEdit::OrderSpaces(
            after
                .0
                .iter()
                .filter_map(|space| space_id(&space.id))
                .collect(),
        ));
    }
    let was = placements(before);
    let now = placements(after);
    for (id, (space, ..)) in &was {
        if !now.contains_key(id) && has.contains(space) {
            edits.extend(item_id(id).map(SyncLibraryEdit::RemoveTab));
        }
    }
    let mut lists: Vec<(&str, Section, Vec<&LibItem>)> = Vec::new();
    for space in after.0 {
        lists.push((
            &space.id,
            Section::Essentials,
            space.essentials.iter().collect(),
        ));
        lists.push((&space.id, Section::Pinned, space.pinned.iter().collect()));
        lists.push((
            &space.id,
            Section::Open,
            after
                .1
                .iter()
                .filter(|tab| tab.space == space.id)
                .map(|tab| &tab.item)
                .collect(),
        ));
    }
    for (space, section, list) in lists {
        let Some(space_id) = space_id(space) else {
            continue;
        };
        // A tab going back into a folder goes last in it, so those are
        // added in order, after the list's other tabs.
        let mut into_folders = Vec::new();
        for (at, item) in list.iter().enumerate().rev() {
            let Some(id) = item_id(&item.id) else {
                continue;
            };
            let next = (section != Section::Open)
                .then(|| list.get(at + 1).map(|next| next.id.as_str()))
                .flatten();
            let before_tab = next.and_then(item_id);
            match was.get(item.id.as_str()) {
                None if item.folder.is_some() => into_folders.push(SyncLibraryEdit::AddTab {
                    id,
                    space: space_id,
                    section: section_of(section),
                    url: item.url.clone(),
                    title: item.title.clone(),
                    before: None,
                    folder: item.folder.clone(),
                }),
                None => edits.push(SyncLibraryEdit::AddTab {
                    id,
                    space: space_id,
                    section: section_of(section),
                    url: item.url.clone(),
                    title: item.title.clone(),
                    // The next tab outside a folder: one inside cannot be
                    // named as a place among the section's own tabs.
                    before: (section != Section::Open)
                        .then(|| {
                            list[at + 1..]
                                .iter()
                                .find(|next| next.folder.is_none())
                                .and_then(|next| item_id(&next.id))
                        })
                        .flatten(),
                    folder: None,
                }),
                Some((was_space, was_section, was_next, _))
                    if *was_space != space
                        || *was_section != section
                        || (section != Section::Open && *was_next != next) =>
                {
                    edits.push(SyncLibraryEdit::MoveTab {
                        id,
                        space: space_id,
                        section: section_of(section),
                        before: before_tab,
                    });
                }
                Some(_) => {}
            }
        }
        edits.extend(into_folders.into_iter().rev());
    }
    for space in before.0 {
        if !has.contains(space.id.as_str()) {
            edits.extend(space_id(&space.id).map(SyncLibraryEdit::DeleteSpace));
        }
    }
    edits
}

use super::*;
use ro_app::sync_library::{SyncSection, SyncSpace, SyncTab};
use ro_core::ids::{ItemId, ProfileId, SpaceId};
use ro_core::logins::Jar;
use ro_core::spaces::SpaceLook;
use ro_sync::library::follow::{Share, ShareState};
use ro_sync::library::{LibItem, LibSpace};

fn tab(url: &str) -> SyncTab {
    SyncTab {
        id: ItemId::generate(),
        url: url.into(),
        title: url.into(),
        folder: None,
        active: false,
        shown: false,
    }
}

fn space(name: &str) -> SyncSpace {
    SyncSpace {
        id: SpaceId::generate(),
        name: name.into(),
        look: SpaceLook::default(),
        jar: Jar::Main,
        protection: Default::default(),
        essentials: Vec::new(),
        pinned: Vec::new(),
        open: Vec::new(),
        shown: false,
        shown_elsewhere: false,
    }
}

/// This computer's own rooms: Desk, with an Essential and an open tab, and
/// Garden.
fn snapshot() -> SyncLibrarySnapshot {
    let mut desk = space("Desk");
    desk.essentials = vec![tab("https://desk.example/")];
    desk.open = vec![tab("https://reading.example/")];
    SyncLibrarySnapshot {
        profile: ProfileId::generate(),
        spaces: vec![desk, space("Garden")],
        logins: Some(Vec::new()),
        protection_options: None,
    }
}

#[test]
fn the_keepers_room_comes_in_first_and_this_computers_own_are_not_touched() {
    let snapshot = snapshot();
    let work = SpaceId::generate();
    let mail = ItemId::generate();
    let settle: Settle = Arc::new(move |rooms: &Library, open: &[OpenTab]| {
        let mut next = rooms.clone();
        next.spaces.insert(
            0,
            LibSpace {
                id: work.to_string(),
                name: "Work".into(),
                look: SpaceLook::default(),
                login: None,
                protection: Default::default(),
                essentials: vec![LibItem {
                    id: mail.to_string(),
                    url: "https://mail.example/".into(),
                    title: "Mail".into(),
                    folder: None,
                }],
                pinned: Vec::new(),
            },
        );
        (next, open.to_vec())
    });
    let edits = edits_for(&snapshot, &settle);
    let desk = snapshot.spaces[0].id;
    let garden = snapshot.spaces[1].id;
    assert!(matches!(
        &edits[0],
        SyncLibraryEdit::CreateSpace { id, name, .. } if *id == work && name == "Work"
    ));
    assert!(edits.contains(&SyncLibraryEdit::OrderSpaces(vec![work, desk, garden])));
    assert!(edits.iter().any(|edit| matches!(
        edit,
        SyncLibraryEdit::AddTab { id, space, section: SyncSection::Essentials, .. }
            if *id == mail && *space == work
    )));
    let touches_own = edits.iter().any(|edit| match edit {
        SyncLibraryEdit::UpdateSpace { id, .. }
        | SyncLibraryEdit::DeleteSpace(id)
        | SyncLibraryEdit::SetProtection { id, .. } => *id == desk || *id == garden,
        SyncLibraryEdit::RemoveTab(_) | SyncLibraryEdit::MoveTab { .. } => true,
        _ => false,
    });
    assert!(!touches_own, "{edits:?}");

    // Nothing to change: no edit at all.
    let same: Settle = Arc::new(|rooms: &Library, open: &[OpenTab]| (rooms.clone(), open.to_vec()));
    assert!(edits_for(&snapshot, &same).is_empty());
}

#[test]
fn a_room_whose_copy_is_in_goes_and_its_open_tab_goes_to_the_copy() {
    let snapshot = snapshot();
    let desk = snapshot.spaces[0].id;
    let copy = SpaceId::generate();
    let settle: Settle = Arc::new(move |rooms: &Library, open: &[OpenTab]| {
        let mut next = rooms.clone();
        next.spaces[0] = LibSpace {
            id: copy.to_string(),
            essentials: Vec::new(),
            ..rooms.spaces[0].clone()
        };
        let open = open
            .iter()
            .map(|tab| OpenTab {
                space: copy.to_string(),
                item: tab.item.clone(),
            })
            .collect();
        (next, open)
    });
    let edits = edits_for(&snapshot, &settle);
    let reading = snapshot.spaces[0].open[0].id;
    let made = edits
        .iter()
        .position(|edit| matches!(edit, SyncLibraryEdit::CreateSpace { id, .. } if *id == copy));
    let moved = edits.iter().position(|edit| {
        matches!(edit, SyncLibraryEdit::MoveTab { id, space, section: SyncSection::Open, .. }
            if *id == reading && *space == copy)
    });
    let gone = edits
        .iter()
        .position(|edit| *edit == SyncLibraryEdit::DeleteSpace(desk));
    assert!(made < moved && moved < gone, "{edits:?}");
    assert!(made.is_some() && gone.is_some());
}

fn rooms() -> Library {
    rooms_of(&snapshot()).0
}

#[test]
fn settings_lists_every_room_while_off_and_only_this_computers_own_while_on() {
    let rooms = rooms();
    let off = view_of(
        &Following::default(),
        Some(ShownName::claimed("my-mac")),
        Some(&rooms),
    );
    assert!(off.offered && !off.on);
    assert_eq!(off.reach, None);
    assert_eq!(
        off.own
            .iter()
            .map(|room| (room.name.as_str(), room.pages, room.share))
            .collect::<Vec<_>>(),
        [("Desk", 1, None), ("Garden", 0, None)]
    );

    let following = Following {
        on: true,
        keeper: Some("studio".into()),
        own_rooms: vec![rooms.spaces[1].id.clone()],
        shares: vec![Share {
            room: rooms.spaces[1].id.clone(),
            copy: "copy".into(),
            name: "Garden".into(),
            state: ShareState::Waiting,
            ops: Vec::new(),
            pages: Vec::new(),
            keep: false,
        }],
        reach: Reach::Unreachable,
        ..Following::default()
    };
    let on = view_of(&following, Some(ShownName::claimed("my-mac")), Some(&rooms));
    assert!(on.on);
    assert_eq!(on.reach, Some(SyncRoomsReach::Unreachable));
    assert_eq!(on.own.len(), 1, "Desk is the keeper's now");
    assert_eq!(on.own[0].share, Some(SyncShareState::Waiting));
}

#[test]
fn a_room_that_uses_a_named_set_names_it_before_it_is_shared() {
    let mut rooms = rooms();
    rooms.logins = Some(vec![ro_sync::library::LibLoginSet {
        id: "set_work".into(),
        name: "Work".into(),
    }]);
    rooms.spaces[0].login = Some("set_work".into());
    let view = view_of(
        &Following::default(),
        Some(ShownName::claimed("my-mac")),
        Some(&rooms),
    );
    assert_eq!(
        view.own
            .iter()
            .map(|room| (room.name.as_str(), room.sign_ins.as_deref()))
            .collect::<Vec<_>>(),
        [("Desk", Some("Work")), ("Garden", None)]
    );
}

#[test]
fn pages_only_this_computer_keeps_in_the_keepers_rooms_are_counted() {
    let mut rooms = rooms();
    rooms.spaces[0].essentials.push(LibItem {
        id: ItemId::generate().to_string(),
        url: "file:///Users/me/notes.html".into(),
        title: "Notes".into(),
        folder: None,
    });
    let following = Following {
        on: true,
        keeper: Some("studio".into()),
        own_rooms: vec![rooms.spaces[1].id.clone()],
        ..Following::default()
    };
    // Desk is the keeper's: its file stays only here.
    let view = view_of(&following, Some(ShownName::claimed("my-mac")), Some(&rooms));
    assert_eq!(view.pages_only_here, 1);
    // Off, every room is this computer's own: nothing to say.
    let off = view_of(
        &Following::default(),
        Some(ShownName::claimed("my-mac")),
        Some(&rooms),
    );
    assert_eq!(off.pages_only_here, 0);
}

#[test]
fn phones_are_the_linked_devices_that_are_no_computer() {
    let linked: Vec<String> = ["iphone", "ipad", "air"].map(String::from).to_vec();
    let computers = |id: &str| id == "air";
    assert_eq!(phones_of(&linked, computers), 2);
    assert_eq!(phones_of(&[], computers), 0);
    assert_eq!(phones_of(&["air".to_owned()], computers), 0);
}

#[test]
fn every_answer_of_the_keeper_has_its_words() {
    let cases = [
        (Reach::Unknown, SyncRoomsReach::Unknown),
        (Reach::Ok, SyncRoomsReach::Ok),
        (Reach::Unreachable, SyncRoomsReach::Unreachable),
        (Reach::Refused, SyncRoomsReach::Refused),
        (Reach::SyncOff, SyncRoomsReach::SyncOff),
        (Reach::TooOld, SyncRoomsReach::TooOld),
        (Reach::Failed, SyncRoomsReach::Failed),
    ];
    for (reach, words) in cases {
        assert_eq!(SyncRoomsReach::from(reach), words);
    }
}

#[test]
fn without_sync_state_nothing_is_offered_and_nothing_is_shared() {
    // Tests never start sync, so no data folder is set.
    assert_eq!(rooms_now(), SyncRooms::default());
    assert!(!rooms_now().offered);
    assert_eq!(
        share_room("01J00000000000000000000050"),
        SyncShare::Refused {
            reason: SyncShareRefusal::NotOn
        }
    );
}

/// Item 2 of the second round: another computer that now says it keeps the
/// rooms does not move this one. Settings says both, and this computer
/// keeps following the one its person chose.
#[test]
fn a_new_claim_on_the_rooms_is_said_and_never_followed_by_itself() {
    let mut following = Following::default();
    following.start("studio_mac", &Library::default());
    assert!(following.on);
    let named = |id: &str| (id == "studio_mac").then(|| ShownName::claimed("my-mac"));
    let cases = [
        // (claimant, its name, keeper shown, claimed, claimed by, on)
        (
            "studio_mac",
            Some("my-mac"),
            Some("my-mac"),
            false,
            None,
            true,
        ),
        (
            "air_mac",
            Some("my-air"),
            Some("my-mac"),
            true,
            Some("my-air"),
            true,
        ),
        ("air_mac", None, Some("my-mac"), true, None, true),
    ];
    for (claimant, name, keeper, claimed, by, on) in cases {
        let view = shown(
            &following,
            (claimant, name.map(ShownName::claimed)),
            named,
            None,
        );
        assert_eq!(
            (
                view.keeper.as_ref().map(|name| name.raw.as_str()),
                view.claimed,
                view.claimed_by.as_ref().map(|name| name.raw.as_str()),
                view.on
            ),
            (keeper, claimed, by, on),
            "{claimant}"
        );
    }
    // Not following: the household's keeper is offered, off.
    let view = shown(
        &Following::default(),
        ("air_mac", Some(ShownName::claimed("my-air"))),
        named,
        None,
    );
    assert_eq!(
        (
            view.keeper.as_ref().map(|name| name.raw.as_str()),
            view.claimed,
            view.on
        ),
        (Some("my-air"), false, false)
    );
}

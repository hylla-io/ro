use ro_core::protection::ProtectionDefaults;
use ro_sync::library::Op;

use super::*;
use crate::library_fake::{fixed_id, FakeMac};
use crate::library_sync::StateExchange;

const NOW: i64 = 1_800_000_000;

fn refs<'a>(list: &'a [(&'a str, &'a str, bool)]) -> Vec<TabRef<'a>> {
    list.iter()
        .map(|(id, url, private)| TabRef {
            id,
            url,
            title: "T",
            private: *private,
        })
        .collect()
}

fn exchange(model: &mut LibraryModel, mac: &mut FakeMac) -> ExchangeOutcome {
    let mut ticket = model.begin_exchange(&mac.mac_id);
    let presence = ticket.presence();
    let result = mac
        .exchange(ticket.library_mut(), presence, Some("iPhone"), None, &[])
        .unwrap();
    model.finish_exchange(ticket, result, NOW)
}

fn synced(mac: &mut FakeMac) -> LibraryModel {
    let mut model = LibraryModel::default();
    exchange(&mut model, mac);
    model
}

fn work() -> String {
    fixed_id(1)
}

fn home() -> String {
    fixed_id(2)
}

#[test]
fn tabs_from_before_spaces_go_to_the_first_space_once_spaces_arrive() {
    // A phone from before spaces: tabs.json and no library.json.
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    let tabs = [
        ("t1", "https://a.test/", false),
        ("t2", "https://b.test/", false),
    ];
    model.restore_tabs(&refs(&tabs), Some("t2"));
    let state = model.state();
    // Not linked yet: one local space holds every tab.
    let names: Vec<&str> = state.spaces.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Personal"]);
    assert_eq!(state.current_space_id.as_deref(), Some(LOCAL_SPACE_ID));
    assert_eq!(
        state.tab_spaces.get("t1").map(String::as_str),
        Some(LOCAL_SPACE_ID)
    );
    assert_eq!(state.spaces[0].tab_count, 2);

    let mut mac = FakeMac::sample();
    let outcome = exchange(&mut model, &mut mac);
    let state = model.state();
    assert_eq!(state.current_space_id, Some(work()));
    assert_eq!(state.tab_spaces.get("t1"), Some(&work()));
    assert_eq!(state.tab_spaces.get("t2"), Some(&work()));
    assert_eq!(state.spaces[0].tab_count, 2);
    // The tabs went out before they had a space: they go again at once.
    assert!(outcome.resend);
    let outcome = exchange(&mut model, &mut mac);
    assert!(!outcome.resend);
    let sent = mac.presence.clone().unwrap();
    assert_eq!(sent.tabs[0].url, "https://b.test/", "the front tab first");
    assert!(sent.tabs.iter().all(|tab| tab.space == Some(work())));
    // Reordering spaces later does not move them: they are in Work for good.
    mac.edit_on_mac(&Op::SpaceReorder {
        id: home(),
        before: Some(work()),
    });
    exchange(&mut model, &mut mac);
    assert_eq!(model.state().tab_spaces.get("t1"), Some(&work()));
    assert_eq!(model.to_saved().tabs[0].space, Some(work()));
}

#[test]
fn restored_tabs_take_their_saved_places_by_address() {
    let mut mac = FakeMac::sample();
    let mut saved = synced(&mut mac).to_saved();
    saved.tabs = vec![
        SavedTabPlace {
            url: "https://gone.test/".into(),
            space: Some(home()),
            item: None,
        },
        SavedTabPlace {
            url: "https://a.test/".into(),
            space: Some(home()),
            item: Some(fixed_id(21)),
        },
        SavedTabPlace {
            url: "https://b.test/".into(),
            space: Some(work()),
            item: None,
        },
    ];
    let mut model = LibraryModel::from_saved(saved);
    // The first saved tab could not be restored; the rest shifted.
    let tabs = [
        ("t1", "https://a.test/", false),
        ("t2", "https://b.test/", false),
        ("t3", "https://new.test/", false),
    ];
    model.restore_tabs(&refs(&tabs), None);
    let state = model.state();
    assert_eq!(state.tab_spaces.get("t1"), Some(&home()));
    assert_eq!(state.tab_items.get("t1"), Some(&fixed_id(21)));
    assert_eq!(state.tab_spaces.get("t2"), Some(&work()));
    assert_eq!(state.tab_spaces.get("t3"), Some(&work()), "no place: first");
}

#[test]
fn new_tabs_open_in_the_current_space_and_private_tabs_stay_here() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.select_space(&home()).unwrap();
    let change = model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://secret.test/", true),
        ]),
        Some("t1"),
    );
    assert!(change.placement && change.presence);
    let state = model.state();
    assert_eq!(state.tab_spaces.get("t1"), Some(&home()));
    assert_eq!(state.tab_spaces.get("t2"), Some(&home()));
    assert_eq!(
        model.to_saved().tabs.len(),
        1,
        "a private tab is never kept"
    );
    assert!(model
        .presence()
        .tabs
        .iter()
        .all(|tab| tab.url != "https://secret.test/"));
    // A title change needs no save, and goes with the next sync rather
    // than hurrying one.
    let change = model.sync_tabs(
        &[
            TabRef {
                id: "t1",
                url: "https://a.test/",
                title: "Now titled",
                private: false,
            },
            TabRef {
                id: "t2",
                url: "https://secret.test/",
                title: "T",
                private: true,
            },
        ],
        Some("t1"),
    );
    assert_eq!(change, TabsChange::default());
    assert_eq!(model.presence().tabs[0].title, "Now titled");
    // A private tab closing reaches nobody and changes no saved place.
    let change = model.sync_tabs(
        &[TabRef {
            id: "t1",
            url: "https://a.test/",
            title: "Now titled",
            private: false,
        }],
        Some("t1"),
    );
    assert_eq!(change, TabsChange::default());
    model.move_tab("t1", &work()).unwrap();
    assert_eq!(model.space_of("t1"), Some(work()));
    assert_eq!(
        model.move_tab("t1", "gone"),
        Err(LibraryModelError::UnknownSpace)
    );
    assert_eq!(
        model.move_tab("t9", &work()),
        Err(LibraryModelError::UnknownTab)
    );
}

#[test]
fn edits_show_at_once_as_pending_and_are_confirmed_by_the_mac() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://shop.test/", false)]), Some("t1"));
    let id = model
        .add_item(
            "https://shop.test/",
            "Shop\u{7}",
            Shelf::Essentials,
            None,
            None,
            Some("t1"),
        )
        .unwrap();
    let space = model.create_space("  Trips ", Default::default()).unwrap();
    model.rename_space(&work(), "Job").unwrap();
    let state = model.state();
    let item = state.spaces[0].essentials.last().unwrap();
    assert_eq!((item.id.as_str(), item.pending), (id.as_str(), true));
    assert_eq!(item.title, "Shop", "control characters go");
    assert_eq!(state.tab_items.get("t1"), Some(&id));
    assert_eq!(
        state.current_space_id,
        Some(space.clone()),
        "a new space shows"
    );
    assert_eq!(state.spaces[2].name, "Trips");
    assert_eq!(state.sync.pending_edits, 3);

    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.notices.is_empty());
    let state = model.state();
    assert_eq!(state.sync.pending_edits, 0);
    assert!(!state.spaces[0].essentials.last().unwrap().pending);
    assert_eq!(mac.library.spaces[0].name, "Job");
    assert_eq!(mac.library.spaces[2].id, space);

    // The same address twice is the item already kept.
    let again = model
        .add_item(
            "https://shop.test/",
            "Shop",
            Shelf::Essentials,
            Some(&work()),
            None,
            None,
        )
        .unwrap();
    assert_eq!(again, id);
    assert_eq!(model.state().sync.pending_edits, 0, "nothing to send");
}

#[test]
fn an_unlinked_device_works_in_its_own_space_and_brings_it_to_the_mac_at_linking() {
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    model.restore_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    let essential = model
        .add_item(
            "https://kept.test/",
            "Kept",
            Shelf::Essentials,
            None,
            None,
            Some("t1"),
        )
        .unwrap();
    let space = model.create_space("Mine", Default::default()).unwrap();
    model
        .add_item("https://pin.test/", "Pin", Shelf::Pinned, None, None, None)
        .unwrap();
    model.select_space(LOCAL_SPACE_ID).unwrap();
    let state = model.state();
    assert_eq!(
        state.sync.pending_edits, 0,
        "nothing waits: there is no Mac"
    );
    assert!(state
        .spaces
        .iter()
        .flat_map(|s| &s.essentials)
        .all(|item| !item.pending));
    assert_eq!(state.tab_items.get("t1"), Some(&essential));

    let mut mac = FakeMac::sample();
    let mut ticket = model.begin_exchange(&mac.mac_id);
    let presence = ticket.presence();
    let result = mac
        .exchange(ticket.library_mut(), presence, Some("iPhone"), None, &[])
        .unwrap();
    // A page kept while the first exchange ran goes with the next one.
    let late = model
        .add_item(
            "https://late.test/",
            "Late",
            Shelf::Pinned,
            Some(&space),
            None,
            None,
        )
        .unwrap();
    let outcome = model.finish_exchange(ticket, result, NOW);
    assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
    let names: Vec<&str> = mac.library.spaces.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Work", "Home", "Mine"], "no local space on the Mac");
    assert!(mac.library.spaces[0]
        .essentials
        .iter()
        .any(|item| item.id == essential && item.url == "https://kept.test/"));
    assert_eq!(mac.library.spaces[2].pinned.len(), 1);
    let state = model.state();
    assert_eq!(
        state.current_space_id,
        Some(work()),
        "the local space became Work"
    );
    assert_eq!(state.tab_spaces.get("t1"), Some(&work()));
    assert_eq!(
        state.tab_items.get("t1"),
        Some(&essential),
        "the tab kept its page"
    );
    assert_eq!(state.sync.pending_edits, 1, "the late page waits");
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces[2]
        .pinned
        .iter()
        .any(|item| item.id == late));
    assert_eq!(model.state().sync.pending_edits, 0);
    assert!(model.state().spaces.iter().all(|s| s.id != LOCAL_SPACE_ID));
}

#[test]
fn edits_made_while_the_first_exchange_runs_reach_the_mac() {
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    let space = model.create_space("Mine", Default::default()).unwrap();
    let kept = model
        .add_item(
            "https://pin.test/",
            "Pin",
            Shelf::Pinned,
            Some(&space),
            None,
            None,
        )
        .unwrap();
    let mut mac = FakeMac::sample();
    let mut ticket = model.begin_exchange(&mac.mac_id);
    let presence = ticket.presence();
    let result = mac
        .exchange(ticket.library_mut(), presence, Some("iPhone"), None, &[])
        .unwrap();
    // While the Mac answers: the page it is taking is removed here, and the
    // space it is making renamed.
    model.remove_item(&kept).unwrap();
    model.rename_space(&space, "Ours").unwrap();
    model.finish_exchange(ticket, result, NOW);
    let shown = model.state();
    assert_eq!(
        shown.sync.pending_edits, 2,
        "both wait for the next exchange"
    );
    let mine = shown.spaces.iter().find(|s| s.id == space).unwrap();
    assert_eq!((mine.name.as_str(), mine.pinned.len()), ("Ours", 0));
    exchange(&mut model, &mut mac);
    let mine = mac.library.spaces.iter().find(|s| s.id == space).unwrap();
    assert_eq!(mine.name, "Ours");
    assert!(mine.pinned.is_empty(), "the removal was not lost");
    assert_eq!(model.state().sync.pending_edits, 0);
}

#[test]
fn edits_made_while_a_first_exchange_fails_stay_this_devices_own() {
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    let space = model.create_space("Mine", Default::default()).unwrap();
    let mut mac = FakeMac::sample();
    mac.offline = true;
    let mut ticket = model.begin_exchange(&mac.mac_id);
    assert!(mac
        .exchange(ticket.library_mut(), None, Some("iPhone"), None, &[])
        .is_err());
    model.rename_space(&space, "Ours").unwrap();
    model.abandon_exchange();
    let state = model.state();
    assert_eq!(state.sync.pending_edits, 0, "still unlinked: nothing waits");
    assert!(state.spaces.iter().any(|s| s.name == "Ours"));
    // Unlinked, a delete goes nowhere else, and says so.
    let warning = model.check_delete_space(&space, true).unwrap();
    assert!(!warning.spreads);
    mac.offline = false;
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces.iter().any(|s| s.name == "Ours"));
}

#[test]
fn a_device_not_linked_yet_warns_of_nothing_that_spreads() {
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    let kept = model
        .add_item("https://pin.test/", "Pin", Shelf::Pinned, None, None, None)
        .unwrap();
    let space = model.create_space("Mine", Default::default()).unwrap();
    // Paired, but no exchange yet, or a Mac from before spaces.
    assert!(!model.check_remove_item(&kept, true).unwrap().spreads);
    assert!(!model.check_delete_space(&space, true).unwrap().spreads);
    let mut old = FakeMac::sample();
    old.supported = false;
    exchange(&mut model, &mut old);
    assert!(!model.check_remove_item(&kept, true).unwrap().spreads);
}

#[test]
fn a_tab_follows_its_essential_when_the_mac_closes_and_keeps_it() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://mail.example/", false)]), Some("t1"));
    model.place_tab("t1", Some(work()), Some(fixed_id(11)));
    // Closing it on the Mac unloads it under a new id at the same place.
    mac.edit_on_mac(&Op::ItemRemove {
        id: fixed_id(11),
        expect_url: "https://mail.example/".into(),
    });
    mac.edit_on_mac(&Op::ItemAdd {
        id: fixed_id(19),
        space: work(),
        section: ro_sync::library::Section::Essentials,
        url: "https://mail.example/".into(),
        title: "Mail".into(),
        before: Some(fixed_id(12)),
        folder: None,
    });
    // Meanwhile it was moved here.
    model
        .move_item(&fixed_id(11), &home(), Shelf::Essentials, None)
        .unwrap();
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
    assert_eq!(
        model.state().tab_items.get("t1"),
        Some(&fixed_id(19)),
        "still the Essential's tab, not a tab beside it"
    );
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces[1]
        .essentials
        .iter()
        .any(|item| item.id == fixed_id(19)));
    assert_eq!(model.state().sync.pending_edits, 0);
}

#[test]
fn a_new_title_alone_does_not_hurry_a_sync() {
    let mut model = LibraryModel::default();
    let first = model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    assert!(first.presence);
    let retitled = [TabRef {
        id: "t1",
        url: "https://a.test/",
        title: "(3) Chat",
        private: false,
    }];
    assert!(!model.sync_tabs(&retitled, Some("t1")).presence);
    assert_eq!(model.presence().tabs[0].title, "(3) Chat", "it still goes");
    let moved = model.sync_tabs(&refs(&[("t1", "https://b.test/", false)]), Some("t1"));
    assert!(moved.presence);
}

#[test]
fn the_space_shown_follows_the_tab_in_front() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    model.select_space(&home()).unwrap();
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://b.test/", false),
        ]),
        Some("t2"),
    );
    assert!(!model.follow_active(), "t2 opened in Home, which shows");
    assert_eq!(model.tabs_in_space(&home()), ["t2"]);
    assert_eq!(model.tabs_in_space(&work()), ["t1"]);
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://b.test/", false),
        ]),
        Some("t1"),
    );
    assert!(model.follow_active());
    assert_eq!(model.current_space(), Some(work()));
    assert!(!model.follow_active());
}

#[test]
fn applet_tabs_are_in_no_space() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    let tabs = [
        ("t1", "https://a.test/", false),
        ("t2", "applet://lara/", false),
    ];
    model.restore_tabs(&refs(&tabs), Some("t2"));
    model.sync_tabs(&refs(&tabs), Some("t2"));
    assert_eq!(model.tabs_in_space(&work()), ["t1"]);
    assert_eq!(model.space_of("t2"), None);
    // The applet in front moves no space.
    model.select_space(&home()).unwrap();
    assert!(!model.follow_active());
    assert_eq!(model.current_space(), Some(home()));
    let state = model.state();
    assert!(!state.tab_spaces.contains_key("t2"));
    let counts: usize = state.spaces.iter().map(|space| space.tab_count).sum();
    assert_eq!(counts, 1, "the tab grid's count leaves the applet out");
}

#[test]
fn delete_warnings_say_what_spreads_and_what_is_refused() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    let warning = model.check_delete_space(&work(), true).unwrap();
    assert_eq!(
        warning,
        DeleteWarning {
            target: DeleteTarget::Space {
                id: work(),
                name: "Work".into()
            },
            refusal: None,
            spreads: true,
            careful_deletes: false,
            devices: vec!["Studio Mac".into(), "iPad".into()],
            items: 3,
            tabs_here: 1,
            restore_days: 30,
        }
    );
    let unpaired = model.check_delete_space(&work(), false).unwrap();
    assert!(!unpaired.spreads && unpaired.devices.is_empty());
    let item = model.check_remove_item(&fixed_id(13), true).unwrap();
    assert!(item.spreads);
    assert!(matches!(
        item.target,
        DeleteTarget::Item { shelf: Shelf::Pinned, ref space_name, .. } if space_name == "Work"
    ));

    // Careful: an item removed here stays open elsewhere, so nothing spreads,
    // and only an empty space can go.
    model.set_careful_deletes(true).unwrap();
    assert!(
        !model
            .check_remove_item(&fixed_id(13), true)
            .unwrap()
            .spreads
    );
    let careful = model.check_delete_space(&work(), true).unwrap();
    assert_eq!(careful.refusal, Some(DeleteRefusal::NotEmpty));
    assert!(!careful.spreads);
    assert_eq!(
        model.delete_space(&work()),
        Err(LibraryModelError::NotEmpty)
    );
    let empty = model.create_space("Empty", Default::default()).unwrap();
    let warning = model.check_delete_space(&empty, true).unwrap();
    assert_eq!((warning.refusal, warning.spreads), (None, true));

    // The last space never goes.
    let mut alone = FakeMac::new(ro_sync::library::Library {
        spaces: vec![mac.library.spaces[1].clone()],
        ..Default::default()
    });
    let alone = synced(&mut alone);
    assert_eq!(
        alone.check_delete_space(&home(), true).unwrap().refusal,
        Some(DeleteRefusal::LastSpace)
    );
    assert_eq!(
        model.check_delete_space("gone", true),
        Err(LibraryModelError::UnknownSpace)
    );
}

#[test]
fn deleting_a_space_here_closes_its_tabs_here_and_spreads() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://b.test/", false),
        ]),
        Some("t1"),
    );
    model.move_tab("t2", &home()).unwrap();
    let edited = model.delete_space(&work()).unwrap();
    assert_eq!(
        edited.effects,
        [TabEffect::Close {
            tab_id: "t1".into()
        }]
    );
    exchange(&mut model, &mut mac);
    assert_eq!(mac.library.spaces.len(), 1);
    assert!(mac.open.is_empty(), "the Mac's tab in Work closed too");
    assert_eq!(mac.library.trash.len(), 1, "and the Mac keeps a record");
    assert_eq!(model.state().trash[0].kind, TrashKind::Space);
    assert_eq!(model.state().trash[0].count, 4);
}

#[test]
fn a_removal_elsewhere_follows_the_careful_mode() {
    for careful in [false, true] {
        let mut mac = FakeMac::sample();
        let mut model = synced(&mut mac);
        if careful {
            model.set_careful_deletes(true).unwrap();
            exchange(&mut model, &mut mac);
        }
        // t1 is the Mail Essential's tab; the wiki is not open here.
        model.sync_tabs(&refs(&[("t1", "https://mail.example/", false)]), None);
        model.place_tab("t1", Some(work()), Some(fixed_id(11)));
        for (id, url) in [
            (fixed_id(11), "https://mail.example/"),
            (fixed_id(13), "https://wiki.example/"),
        ] {
            mac.edit_on_mac(&Op::ItemRemove {
                id,
                expect_url: url.into(),
            });
        }
        let outcome = exchange(&mut model, &mut mac);
        let state = model.state();
        assert!(
            state.tab_items.is_empty(),
            "careful {careful}: the tab is plain now"
        );
        assert!(state.spaces[0].pinned.is_empty());
        if careful {
            assert_eq!(
                outcome.effects,
                [TabEffect::Open {
                    url: "https://wiki.example/".into(),
                    title: "Team wiki".into(),
                    space: Some(work()),
                    item: None,
                    activate: false,
                }],
                "what was removed elsewhere stays open here"
            );
            assert!(outcome.notices[0].contains("open here as tabs"));
        } else {
            assert!(outcome.effects.is_empty(), "no tab here closes");
            assert!(outcome.notices[0].contains("Restore within 30 days"));
            assert_eq!(state.trash.len(), 2);
        }
    }
}

#[test]
fn a_space_deleted_elsewhere_leaves_its_tabs_here_in_the_first_space() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    model.move_tab("t1", &home()).unwrap();
    model.select_space(&home()).unwrap();
    mac.edit_on_mac(&Op::SpaceDelete { id: home() });
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.effects.is_empty());
    assert!(outcome.notices[0].contains("“Home” was deleted"));
    let state = model.state();
    assert_eq!(state.current_space_id, Some(work()));
    assert_eq!(state.tab_spaces.get("t1"), Some(&work()));
    // Restored from the record, the space has its tabs back.
    let entry = state.trash[0].id;
    model.restore_trash(entry).unwrap();
    assert_eq!(model.state().tab_spaces.get("t1"), Some(&home()));
    exchange(&mut model, &mut mac);
    assert_eq!(mac.library.spaces.len(), 2);
}

#[test]
fn a_conflicting_edit_is_declined_with_a_notice() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.rename_space(&work(), "Job").unwrap();
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: work(),
        name: Some(ro_sync::library::Change {
            from: "Work".into(),
            to: "Office".into(),
        }),
        look: None,
        login: None,
    });
    let outcome = exchange(&mut model, &mut mac);
    assert_eq!(model.state().spaces[0].name, "Office", "the Mac's wins");
    assert!(outcome.notices[0].contains("changed on another device first"));
    assert!(outcome.changed);
}

#[test]
fn an_edit_made_during_an_exchange_stays_queued_for_the_next() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.rename_space(&work(), "Job").unwrap();
    let mut ticket = model.begin_exchange(&mac.mac_id);
    // The person edits while the Mac answers.
    model.rename_space(&home(), "House").unwrap();
    let result = mac
        .exchange(ticket.library_mut(), None, None, None, &[])
        .unwrap();
    model.finish_exchange(ticket, result, NOW);
    let state = model.state();
    assert_eq!(state.sync.pending_edits, 1);
    assert_eq!(state.spaces[1].name, "House", "still shown");
    exchange(&mut model, &mut mac);
    assert_eq!(mac.library.spaces[1].name, "House");
}

#[test]
fn open_tabs_go_to_the_mac_only_when_they_changed() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    assert!(model.begin_exchange(&mac.mac_id).presence().is_some());
    exchange(&mut model, &mut mac);
    assert!(model.begin_exchange(&mac.mac_id).presence().is_none());
    assert!(
        model.begin_exchange("another_mac").presence().is_some(),
        "a new Mac gets them"
    );
    model.sync_tabs(&refs(&[("t1", "https://b.test/", false)]), Some("t1"));
    // A failed exchange is dropped: the tabs are sent again next time.
    let ticket = model.begin_exchange(&mac.mac_id);
    assert!(ticket.presence().is_some());
    drop(ticket);
    assert!(model.begin_exchange(&mac.mac_id).presence().is_some());
}

#[test]
fn unkeeping_and_opening_items() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    // Opening an Essential with no tab opens one bound to it.
    let edited = model.open_item(&fixed_id(21)).unwrap();
    assert_eq!(model.current_space(), Some(home()));
    let [TabEffect::Open {
        item,
        space,
        activate: true,
        ..
    }] = edited.effects.as_slice()
    else {
        panic!("one tab opens: {:?}", edited.effects);
    };
    assert_eq!(
        (item.clone(), space.clone()),
        (Some(fixed_id(21)), Some(home()))
    );
    model.place_tab("t5", space.clone(), item.clone());
    model.sync_tabs(&refs(&[("t5", "https://news.example/", false)]), Some("t5"));
    assert_eq!(
        model.open_item(&fixed_id(21)).unwrap().effects,
        [TabEffect::Activate {
            tab_id: "t5".into()
        }]
    );
    // Unkeeping a bound item keeps its tab as a plain tab.
    assert!(model.unkeep_item(&fixed_id(21)).unwrap().effects.is_empty());
    assert!(model.state().tab_items.is_empty());
    // Unkeeping one with no tab opens it in the background.
    let edited = model.unkeep_item(&fixed_id(13)).unwrap();
    assert!(matches!(
        edited.effects.as_slice(),
        [TabEffect::Open {
            activate: false,
            item: None,
            ..
        }]
    ));
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces[0].pinned.is_empty());
    assert!(
        mac.open
            .iter()
            .any(|tab| tab.item.url == "https://wiki.example/"),
        "the Mac keeps it open"
    );
    // The other devices drop both, so each is kept for 30 days.
    let names: Vec<&str> = mac
        .library
        .trash
        .iter()
        .map(|entry| match &entry.removed {
            ro_sync::library::Removed::Item { item, .. } => item.url.as_str(),
            other @ ro_sync::library::Removed::Space { .. } => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["https://wiki.example/", "https://news.example/"]);
}

#[test]
fn removing_an_item_here_spreads_and_keeps_its_tab() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://wiki.example/", false)]), Some("t1"));
    model.place_tab("t1", Some(work()), Some(fixed_id(13)));
    let edited = model.remove_item(&fixed_id(13)).unwrap();
    assert!(edited.changed && edited.effects.is_empty());
    assert!(model.state().tab_items.is_empty());
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces[0].pinned.is_empty());
    assert_eq!(mac.library.trash.len(), 1);
    assert_eq!(model.state().trash[0].name, "Team wiki");
}

#[test]
fn a_page_the_mac_did_not_keep_is_declined_not_removed_elsewhere() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://kept.example/", false)]), Some("t1"));
    model
        .add_item(
            "https://kept.example/",
            "Kept",
            Shelf::Essentials,
            Some(&home()),
            None,
            Some("t1"),
        )
        .unwrap();
    assert_eq!(model.state().tab_items.len(), 1);
    // Meanwhile the Mac's library filled up.
    let held = 4;
    mac.library.spaces[0]
        .pinned
        .extend((0..ro_sync::library::MAX_LIBRARY_ITEMS - held).map(|n| {
            ro_sync::library::LibItem {
                id: fixed_id(1000 + u32::try_from(n).unwrap()),
                url: format!("https://f{n}.example/"),
                title: "F".into(),
                folder: None,
            }
        }));
    let outcome = exchange(&mut model, &mut mac);
    assert_eq!(outcome.notices, ["Your Mac did not take 1 change."]);
    assert!(outcome.effects.is_empty());
    assert!(model.state().tab_items.is_empty(), "the tab stays, plain");
}

#[test]
fn moving_an_item_checks_the_space_it_was_seen_in() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    model
        .move_item(&fixed_id(12), &home(), Shelf::Pinned, None)
        .unwrap();
    exchange(&mut model, &mut mac);
    assert_eq!(mac.library.spaces[1].pinned[0].id, fixed_id(12));
    assert_eq!(
        model.move_item("gone", &home(), Shelf::Pinned, None),
        Err(LibraryModelError::UnknownItem)
    );
    assert_eq!(
        model.move_item(&fixed_id(12), "gone", Shelf::Pinned, None),
        Err(LibraryModelError::UnknownSpace)
    );
}

#[test]
fn an_old_mac_is_noted_and_an_unlinked_device_keeps_its_spaces() {
    let mut mac = FakeMac::sample();
    mac.supported = false;
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    model.create_space("Mine", Default::default()).unwrap();
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.unsupported && outcome.changed);
    let state = model.state();
    assert_eq!(state.sync.mac_supported, Some(false));
    let names: Vec<&str> = state.spaces.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Personal", "Mine"]);
    // Once the Mac learns spaces, they go to it.
    mac.supported = true;
    exchange(&mut model, &mut mac);
    assert!(mac.library.spaces.iter().any(|space| space.name == "Mine"));
}

#[test]
fn the_state_lists_devices_and_restorable_deletes_newest_first() {
    let mut mac = FakeMac::sample();
    mac.edit_on_mac(&Op::ItemRemove {
        id: fixed_id(13),
        expect_url: "https://wiki.example/".into(),
    });
    mac.now += 10;
    mac.edit_on_mac(&Op::ItemRemove {
        id: fixed_id(21),
        expect_url: "https://news.example/".into(),
    });
    let model = synced(&mut mac);
    let state = model.state();
    let names: Vec<&str> = state.trash.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["News", "Team wiki"]);
    assert_eq!(state.trash[0].by, "Studio Mac");
    assert_eq!(state.devices[0].name, "Studio Mac");
    // Only a name the Mac's person gave is not the device's own claim.
    let claims: Vec<bool> = state.devices.iter().map(|d| d.calls_itself).collect();
    assert_eq!(claims, [true, false]);
    assert_eq!(state.devices[0].tabs[0].space_id, Some(work()));
    assert_eq!(state.devices[1].tabs.len(), 2);
}

#[test]
fn a_room_shows_which_computer_runs_its_agent_work_as_the_mac_says() {
    let mut mac = FakeMac::sample();
    let mut model = synced(&mut mac);
    assert!(
        space_view(&model, &work()).runs_on.is_none(),
        "one computer: nothing"
    );
    let runs = ro_sync::wire::RoomRunsOn {
        space: work(),
        on: "my-air".into(),
        kind: Some("mac".into()),
        fallback: "usual".into(),
        order: Vec::new(),
        keys: Some("Work keys".into()),
        keys_on: vec!["my-air".into()],
        keys_state: None,
        claimed: vec!["my-air".into()],
    };
    mac.runs_on = vec![runs.clone()];
    assert!(exchange(&mut model, &mut mac).changed, "the room changed");
    assert_eq!(space_view(&model, &work()).runs_on, Some(runs));
    assert!(space_view(&model, &home()).runs_on.is_none());
    // Kept in memory only: a restart shows it again after the next exchange.
    let restarted = LibraryModel::from_saved(model.to_saved());
    assert!(space_view(&restarted, &work()).runs_on.is_none());
    // The Mac names no computer any more: it goes.
    mac.runs_on.clear();
    exchange(&mut model, &mut mac);
    assert!(space_view(&model, &work()).runs_on.is_none());
}

/// A Mac that takes sign-in sets, with the sample's spaces.
fn mac_with_logins() -> FakeMac {
    let mut mac = FakeMac::sample();
    mac.library.logins = Some(Vec::new());
    mac
}

fn set_bytes(id: &str) -> [u8; 16] {
    crate::data_store::set_store(id).expect("a set id is a ULID")
}

#[test]
fn sign_ins_are_offered_only_by_a_mac_that_takes_them() {
    // Not linked: no Mac to share a set with.
    let mut model = LibraryModel::default();
    assert!(!model.takes_logins());
    assert!(!model.state().takes_logins);
    assert_eq!(
        model.create_login_set("Bank"),
        Err(LibraryModelError::LoginsUnsupported)
    );
    // An older Mac: its document has no sets at all.
    let mut old = FakeMac::sample();
    let mut model = synced(&mut old);
    assert!(!model.state().takes_logins);
    assert_eq!(
        model.create_login_set("Bank"),
        Err(LibraryModelError::LoginsUnsupported)
    );
    assert_eq!(
        model.set_space_login(&work(), None, false),
        Err(LibraryModelError::LoginsUnsupported)
    );
    assert_eq!(model.phone_library().queue.len(), 0, "nothing was queued");
    // A Mac that takes them, even with none yet.
    let mut mac = mac_with_logins();
    let model = synced(&mut mac);
    let state = model.state();
    assert!(state.takes_logins);
    assert!(state.logins.is_empty());
    assert!(state.spaces.iter().all(|space| space.login.is_none()));
}

#[test]
fn a_set_made_here_reaches_the_mac_and_its_space_uses_the_sets_store() {
    let mut mac = mac_with_logins();
    let mut model = synced(&mut mac);
    let set = model.create_login_set("  Bank  ").unwrap();
    assert!(
        ro_core::ids::LoginSetId::parse(&set).is_some(),
        "a ULID made here"
    );
    assert_eq!(
        model.create_login_set(" "),
        Err(LibraryModelError::EmptyName)
    );
    let money = model
        .create_space_with("Money", SpaceLook::default(), Some(&set))
        .unwrap();
    assert_eq!(
        model.create_space_with("Other", SpaceLook::default(), Some(&fixed_id(77))),
        Err(LibraryModelError::UnknownLoginSet)
    );
    let state = model.state();
    assert_eq!(state.logins.len(), 1);
    assert_eq!(state.logins[0].name, "Bank");
    assert_eq!(state.logins[0].space_ids, std::slice::from_ref(&money));
    let shown = state.spaces.iter().find(|space| space.id == money).unwrap();
    assert_eq!(shown.login.as_deref(), Some(set.as_str()));
    // A tab opened now goes to the space shown, Money, in the set's store.
    assert_eq!(
        model.store_of("t9", false),
        Some(Store::Set(set_bytes(&set)))
    );
    assert_eq!(model.store_of("t9", true), Some(Store::Private));
    model.sync_tabs(&refs(&[("t9", "https://bank.test/", false)]), Some("t9"));
    assert_eq!(
        model.tab_stores().get("t9"),
        Some(&Some(Store::Set(set_bytes(&set))))
    );

    exchange(&mut model, &mut mac);
    assert_eq!(model.phone_library().queue.len(), 0);
    assert_eq!(mac.library.login_sets()[0].id, set);
    let on_mac = mac.library.spaces.iter().find(|s| s.id == money).unwrap();
    assert_eq!(on_mac.login.as_deref(), Some(set.as_str()));
}

#[test]
fn a_tab_placed_before_the_list_shows_it_uses_its_places_store() {
    let mut mac = mac_with_logins();
    let mut model = synced(&mut mac);
    let set = model.create_login_set("Bank").unwrap();
    model.set_space_login(&home(), Some(&set), false).unwrap();
    // Opened for an Essential of Home while Work is shown.
    model.place_tab("t5", Some(home()), None);
    assert_eq!(model.current_space(), Some(work()));
    assert_eq!(
        model.store_of("t5", false),
        Some(Store::Set(set_bytes(&set)))
    );
    // Any other new tab goes to the space shown.
    assert_eq!(model.store_of("t6", false), Some(Store::Default));
}

#[test]
fn moving_a_tab_to_other_sign_ins_asks_first_and_the_same_store_does_not() {
    let mut mac = mac_with_logins();
    let mut model = synced(&mut mac);
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://b.test/", true),
        ]),
        Some("t1"),
    );
    let set = model.create_login_set("Home sign-ins").unwrap();
    // Home has no tab here: nothing reloads, so nothing asks.
    assert_eq!(
        model.set_space_login(&home(), Some(&set), false),
        Ok(Checked::Done(Edited {
            changed: true,
            effects: Vec::new()
        }))
    );
    // Work (Main) to Home (the set): asks, and moves nothing yet.
    let asked = model.move_tab_asking("t1", &home(), false).unwrap();
    assert_eq!(
        asked,
        Checked::Asks(ReloadAsk {
            space_id: home(),
            space_name: "Home".into(),
            tabs: 1,
        })
    );
    assert_eq!(model.space_of("t1"), Some(work()));
    assert_eq!(model.tab_stores().get("t1"), Some(&Some(Store::Default)));
    // Agreed: moved, and in the set's store.
    let Checked::Done(edited) = model.move_tab_asking("t1", &home(), true).unwrap() else {
        panic!("a confirmed move is made");
    };
    assert!(edited.changed);
    assert_eq!(model.space_of("t1"), Some(home()));
    assert_eq!(
        model.tab_stores().get("t1"),
        Some(&Some(Store::Set(set_bytes(&set))))
    );
    // A private tab keeps its own store wherever it goes: no question.
    assert!(matches!(
        model.move_tab_asking("t2", &home(), false),
        Ok(Checked::Done(_))
    ));
    assert_eq!(model.tab_stores().get("t2"), Some(&Some(Store::Private)));
    // Two spaces on the same set: no question.
    let other = model
        .create_space_with("Garden", SpaceLook::default(), Some(&set))
        .unwrap();
    assert!(matches!(
        model.move_tab_asking("t1", &other, false),
        Ok(Checked::Done(_))
    ));
    assert_eq!(
        model.move_tab_asking("t404", &home(), false),
        Err(LibraryModelError::UnknownTab)
    );
    assert_eq!(
        model.move_tab_asking("t1", "gone", false),
        Err(LibraryModelError::UnknownSpace)
    );
}

#[test]
fn changing_a_spaces_sign_ins_asks_when_its_tabs_here_would_reload() {
    let mut mac = mac_with_logins();
    let mut model = synced(&mut mac);
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t2", "https://b.test/", false),
            ("t3", "https://c.test/", true),
        ]),
        Some("t1"),
    );
    let set = model.create_login_set("Work").unwrap();
    // Two tabs reload; the private one keeps its own store.
    assert_eq!(
        model.set_space_login(&work(), Some(&set), false),
        Ok(Checked::Asks(ReloadAsk {
            space_id: work(),
            space_name: "Work".into(),
            tabs: 2,
        }))
    );
    assert_eq!(model.phone_library().queue.len(), 1, "only the set waits");
    assert!(matches!(
        model.set_space_login(&work(), Some(&set), true),
        Ok(Checked::Done(Edited { changed: true, .. }))
    ));
    let stores = model.tab_stores();
    assert_eq!(stores.get("t1"), Some(&Some(Store::Set(set_bytes(&set)))));
    assert_eq!(stores.get("t3"), Some(&Some(Store::Private)));
    // Already so: nothing to do, nothing asked.
    assert_eq!(
        model.set_space_login(&work(), Some(&set), false),
        Ok(Checked::Done(Edited::default()))
    );
    // Back to Main asks the same way.
    assert!(matches!(
        model.set_space_login(&work(), None, false),
        Ok(Checked::Asks(ReloadAsk { tabs: 2, .. }))
    ));
    assert_eq!(
        model.set_space_login(&work(), Some(&fixed_id(77)), true),
        Err(LibraryModelError::UnknownLoginSet)
    );
    assert_eq!(
        model.set_space_login("gone", None, true),
        Err(LibraryModelError::UnknownSpace)
    );
    exchange(&mut model, &mut mac);
    let on_mac = mac.library.spaces.iter().find(|s| s.id == work()).unwrap();
    assert_eq!(on_mac.login.as_deref(), Some(set.as_str()));
}

#[test]
fn a_set_in_use_cannot_be_deleted_and_renames_compare_first() {
    let mut mac = mac_with_logins();
    let mut model = synced(&mut mac);
    let set = model.create_login_set("Work").unwrap();
    model.set_space_login(&work(), Some(&set), true).unwrap();
    assert_eq!(
        model.delete_login_set(&set),
        Err(LibraryModelError::LoginSetInUse)
    );
    assert_eq!(
        model.rename_login_set(&set, "Office").map(|e| e.changed),
        Ok(true)
    );
    assert_eq!(
        model.rename_login_set(&set, "Office"),
        Ok(Edited::default())
    );
    assert_eq!(
        model.rename_login_set(&fixed_id(77), "X"),
        Err(LibraryModelError::UnknownLoginSet)
    );
    assert_eq!(model.state().logins[0].name, "Office");
    model.set_space_login(&work(), None, true).unwrap();
    assert!(model.delete_login_set(&set).unwrap().changed);
    assert!(model.state().logins.is_empty());
    assert_eq!(
        model.delete_login_set(&set),
        Err(LibraryModelError::UnknownLoginSet)
    );
}

#[test]
fn a_set_deleted_on_the_mac_names_its_store_for_removal_here() {
    let mut mac = mac_with_logins();
    let set = fixed_id(40);
    mac.edit_on_mac(&Op::LoginSetCreate {
        id: set.clone(),
        name: "Old bank".into(),
    });
    let mut model = synced(&mut mac);
    assert_eq!(
        model.set_stores(),
        Some(std::collections::HashSet::from([set_bytes(&set)]))
    );
    mac.edit_on_mac(&Op::LoginSetDelete { id: set.clone() });
    let outcome = exchange(&mut model, &mut mac);
    assert_eq!(outcome.removed_stores, [set_bytes(&set)]);
    assert!(!outcome.stores_changed, "no tab used it");
    // Already gone: the next exchange removes nothing.
    assert!(exchange(&mut model, &mut mac).removed_stores.is_empty());
}

#[test]
fn a_mac_that_stops_offering_sign_ins_removes_no_store() {
    let mut mac = mac_with_logins();
    let set = fixed_id(40);
    mac.edit_on_mac(&Op::LoginSetCreate {
        id: set.clone(),
        name: "Bank".into(),
    });
    let mut model = synced(&mut mac);
    // The Mac went back to an older build: its document has no sets.
    mac.library.logins = None;
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: true });
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.removed_stores.is_empty());
    assert_eq!(model.set_stores(), None);
    let a = std::collections::HashSet::from([[1; 16], [2; 16]]);
    let b = std::collections::HashSet::from([[2; 16]]);
    assert_eq!(removed_stores(Some(a.clone()), Some(b.clone())), [[1; 16]]);
    assert!(removed_stores(Some(a.clone()), None).is_empty());
    assert!(removed_stores(None, Some(b)).is_empty());
    assert!(removed_stores(Some(a.clone()), Some(a)).is_empty());
}

#[test]
fn a_space_given_other_sign_ins_elsewhere_rebuilds_its_tabs_here_with_a_notice() {
    let mut mac = mac_with_logins();
    let set = fixed_id(40);
    mac.edit_on_mac(&Op::LoginSetCreate {
        id: set.clone(),
        name: "Office".into(),
    });
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    exchange(&mut model, &mut mac);
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: work(),
        name: None,
        look: None,
        login: Some(Change {
            from: None,
            to: Some(set.clone()),
        }),
    });
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.stores_changed);
    assert!(outcome
        .notices
        .contains(&"“Work” now uses other sign-ins. Its tabs here reload.".to_owned()));
    assert_eq!(
        model.tab_stores().get("t1"),
        Some(&Some(Store::Set(set_bytes(&set))))
    );
    // A change to Home, where no tab is open here, says nothing.
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: home(),
        name: None,
        look: None,
        login: Some(Change {
            from: None,
            to: Some(set),
        }),
    });
    let outcome = exchange(&mut model, &mut mac);
    assert!(!outcome.stores_changed);
    assert!(outcome.notices.is_empty());
}

#[test]
fn a_mac_that_stops_sending_sign_ins_leaves_their_tabs_waiting_never_on_main() {
    let mut mac = mac_with_logins();
    let set = fixed_id(40);
    mac.edit_on_mac(&Op::LoginSetCreate {
        id: set.clone(),
        name: "Office".into(),
    });
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: work(),
        name: None,
        look: None,
        login: Some(Change {
            from: None,
            to: Some(set.clone()),
        }),
    });
    let mut model = synced(&mut mac);
    let open = [
        ("t1", "https://a.test/", false),
        ("t2", "https://b.test/", true),
    ];
    model.sync_tabs(&refs(&open), Some("t1"));
    assert_eq!(
        model.store_of("t1", false),
        Some(Store::Set(set_bytes(&set)))
    );

    // The Mac went back to an older build: no sets, no space names one.
    let sets = mac.library.logins.take();
    for space in &mut mac.library.spaces {
        space.login = None;
    }
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: true });
    let outcome = exchange(&mut model, &mut mac);

    // The tab waits for Work's sign-ins rather than open with Main's; its
    // store stays on this device, and the private tab is untouched.
    assert_eq!(model.store_of("t1", false), None);
    assert_eq!(model.store_of("t2", true), Some(Store::Private));
    assert_eq!(model.waiting_tabs(), ["t1"]);
    assert_eq!(model.state().waiting_tabs, ["t1"]);
    assert!(outcome.stores_changed, "the page leaves its view");
    assert!(outcome.removed_stores.is_empty());
    assert!(!outcome
        .notices
        .iter()
        .any(|notice| notice.contains("now uses other sign-ins")));

    // It still waits after the app starts again.
    let mut restarted = LibraryModel::from_saved(model.to_saved());
    restarted.sync_tabs(&refs(&open), Some("t1"));
    assert_eq!(restarted.store_of("t1", false), None);

    // A Mac that sends sign-ins again ends the wait, in the same store.
    mac.library.logins = sets;
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: work(),
        name: None,
        look: None,
        login: Some(Change {
            from: None,
            to: Some(set.clone()),
        }),
    });
    let outcome = exchange(&mut restarted, &mut mac);
    assert_eq!(
        restarted.store_of("t1", false),
        Some(Store::Set(set_bytes(&set)))
    );
    assert!(restarted.waiting_tabs().is_empty());
    assert!(outcome.removed_stores.is_empty());
    assert!(restarted.to_saved().held_logins.is_empty());
}

/// A model whose Work space waits for set Office's sign-ins: the Mac went
/// back to a build without sets. Tab t1 is in Work.
fn waiting_for_office() -> (LibraryModel, String) {
    let mut mac = mac_with_logins();
    let set = fixed_id(40);
    mac.edit_on_mac(&Op::LoginSetCreate {
        id: set.clone(),
        name: "Office".into(),
    });
    mac.edit_on_mac(&Op::SpaceUpdate {
        id: work(),
        name: None,
        look: None,
        login: Some(Change {
            from: None,
            to: Some(set.clone()),
        }),
    });
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    mac.library.logins = None;
    for space in &mut mac.library.spaces {
        space.login = None;
    }
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: true });
    exchange(&mut model, &mut mac);
    assert_eq!(model.waiting_tabs(), ["t1"]);
    (model, set)
}

#[test]
fn a_waiting_space_can_use_main_sign_ins_after_a_yes() {
    let (mut model, _set) = waiting_for_office();
    assert!(model.state().holds_sign_ins);

    // It asks first, naming the space and its tabs, and changes nothing.
    let Checked::Asks(ask) = model.use_main_sign_ins("t1", false).unwrap() else {
        panic!("asks first");
    };
    assert_eq!(ask.space_id, work());
    assert_eq!(ask.tabs, 1);
    assert_eq!(model.store_of("t1", false), None);

    // After the yes its tabs open with Main sign-ins, after a restart too.
    assert!(matches!(
        model.use_main_sign_ins("t1", true).unwrap(),
        Checked::Done(_)
    ));
    assert!(model.waiting_tabs().is_empty());
    assert_eq!(model.store_of("t1", false), Some(Store::Default));
    let mut restarted = LibraryModel::from_saved(model.to_saved());
    restarted.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    assert_eq!(restarted.store_of("t1", false), Some(Store::Default));
    // A tab that does not wait has nothing to change.
    assert!(model.use_main_sign_ins("t1", false).is_err());
}

#[test]
fn unpairing_removes_the_sign_ins_kept_for_a_waiting_space() {
    let (mut model, set) = waiting_for_office();
    assert_eq!(model.release_held_logins(), [set_bytes(&set)]);
    assert!(!model.state().holds_sign_ins);
    assert!(model.waiting_tabs().is_empty());
    assert!(model.to_saved().held_logins.is_empty());
    assert!(model.release_held_logins().is_empty());
}

/// A Mac that takes edits of every protection option, with the sample's
/// spaces.
fn mac_with_protection() -> FakeMac {
    let mut mac = FakeMac::sample();
    mac.library.protection_options = Some(
        ProtectionOption::ALL
            .iter()
            .map(|option| option.as_str().to_owned())
            .collect(),
    );
    mac
}

fn protect(space: String, option: ProtectionOption, from: Choice, to: Choice) -> Op {
    Op::SpaceProtect {
        id: space,
        option: option.as_str().to_owned(),
        change: Change { from, to },
    }
}

fn space_view(model: &LibraryModel, id: &str) -> SpaceView {
    model
        .state()
        .spaces
        .into_iter()
        .find(|space| space.id == id)
        .expect("the space is shown")
}

#[test]
fn the_stores_rooms_forget_are_their_sign_ins_stores_and_only_those() {
    let mut mac = mac_with_protection();
    mac.library.logins = Some(Vec::new());
    let mut model = synced(&mut mac);
    assert!(model.forgetting_stores().is_empty(), "off at first");
    let set = model.create_login_set("Bank").unwrap();
    let bank = model
        .create_space_with("Bank", SpaceLook::default(), Some(&set))
        .unwrap();
    exchange(&mut model, &mut mac);
    assert_eq!(model.space_store(&bank), Some(Store::Set(set_bytes(&set))));
    assert_eq!(model.space_store(&home()), Some(Store::Default));
    // (room that turns it on, the stores forgotten then)
    let cases = [
        (bank.clone(), vec![Store::Set(set_bytes(&set))]),
        // Home on Main: Main forgets too, and the work room on Main with it.
        (home(), vec![Store::Set(set_bytes(&set)), Store::Default]),
    ];
    for (room, expected) in cases {
        model
            .set_space_protection(&room, ProtectionOption::ForgetOnQuit, Choice::On)
            .unwrap();
        // A choice made here counts before the Mac answers it.
        let mut got = model.forgetting_stores();
        got.sort_by_key(|store| matches!(store, Store::Default));
        assert_eq!(got, expected, "{room}");
    }
    assert!(!model.forgetting_stores().contains(&Store::Private));
    model
        .set_space_protection(&bank, ProtectionOption::ForgetOnQuit, Choice::Inherit)
        .unwrap();
    assert_eq!(model.forgetting_stores(), [Store::Default]);
}

#[test]
fn protection_is_edited_only_where_the_mac_takes_the_option() {
    use Choice::{Inherit, Off, On};
    use ProtectionOption::{CookieBanners, RoundPageSize, Strict};
    // (options the Mac advertises, option, choice, result: changed or why not)
    type Case<'a> = (
        Option<&'a [&'a str]>,
        ProtectionOption,
        Choice,
        Result<bool, LibraryModelError>,
    );
    let cases: [Case<'_>; 7] = [
        // An older Mac: no list at all.
        (
            None,
            Strict,
            On,
            Err(LibraryModelError::ProtectionUnsupported),
        ),
        (
            Some(&[]),
            Strict,
            On,
            Err(LibraryModelError::ProtectionUnsupported),
        ),
        (
            Some(&["round_page_size"]),
            Strict,
            On,
            Err(LibraryModelError::ProtectionUnsupported),
        ),
        (Some(&["round_page_size"]), RoundPageSize, On, Ok(true)),
        // Already so: nothing to send.
        (Some(&["strict"]), Strict, Inherit, Ok(false)),
        // A newer Mac's option this build does not know is no hindrance.
        (Some(&["fingerprinting", "strict"]), Strict, Off, Ok(true)),
        (Some(&["cookie_banners"]), CookieBanners, On, Ok(true)),
    ];
    for (at, (advertised, option, choice, want)) in cases.into_iter().enumerate() {
        let mut mac = FakeMac::sample();
        mac.library.protection_options =
            advertised.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
        let mut model = synced(&mut mac);
        let got = model
            .set_space_protection(&work(), option, choice)
            .map(|edited| edited.changed);
        assert_eq!(got, want, "case {at}");
        let queue = &model.phone_library().queue;
        if want == Ok(true) {
            assert_eq!(queue.len(), 1, "case {at}");
            assert_eq!(
                queue[0].op,
                protect(work(), option, Inherit, choice),
                "case {at}"
            );
            assert_eq!(space_view(&model, &work()).protection.get(option), choice);
        } else {
            assert!(queue.is_empty(), "case {at}: nothing queued");
        }
    }
    let mut mac = mac_with_protection();
    let mut model = synced(&mut mac);
    assert_eq!(
        model.set_space_protection(&fixed_id(77), Strict, On),
        Err(LibraryModelError::UnknownSpace)
    );
}

#[test]
fn a_device_that_never_linked_has_no_room_rows_and_uses_the_app_settings() {
    let mut model = LibraryModel::from_saved(SavedLibrary::default());
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    let state = model.state();
    assert!(state.protection_options.is_empty());
    assert!(state.spaces[0].protection.is_default());
    assert_eq!(
        model.set_space_protection(LOCAL_SPACE_ID, ProtectionOption::Strict, Choice::On),
        Err(LibraryModelError::ProtectionUnsupported)
    );
    let settings = Settings {
        strict_rooms: true,
        ..Settings::default()
    };
    assert!(model.effective_of("t1", &settings).strict);
    assert_eq!(
        model.effective_of("t1", &Settings::default()),
        EffectiveProtection::default()
    );
}

#[test]
fn a_protection_edit_reaches_the_mac_and_stays() {
    let mut mac = mac_with_protection();
    let mut model = synced(&mut mac);
    model
        .set_space_protection(&work(), ProtectionOption::Strict, Choice::On)
        .unwrap();
    let outcome = exchange(&mut model, &mut mac);
    assert!(outcome.notices.is_empty());
    assert!(model.phone_library().queue.is_empty());
    assert_eq!(mac.library.spaces[0].protection.strict, Choice::On);
    let shown = space_view(&model, &work());
    assert_eq!(shown.protection.strict, Choice::On);
    assert!(shown.held.is_empty());
    assert_eq!(
        model.state().protection_options,
        ProtectionOption::ALL.to_vec()
    );
}

#[test]
fn a_protection_edit_the_mac_changed_first_is_declined_with_a_notice() {
    let mut mac = mac_with_protection();
    let mut model = synced(&mut mac);
    model
        .set_space_protection(&work(), ProtectionOption::Strict, Choice::On)
        .unwrap();
    // Meanwhile on the Mac the room turned strict off.
    mac.edit_on_mac(&protect(
        work(),
        ProtectionOption::Strict,
        Choice::Inherit,
        Choice::Off,
    ));
    let outcome = exchange(&mut model, &mut mac);
    assert_eq!(
        outcome.notices,
        ["1 change was not saved: changed on another device first."]
    );
    assert_eq!(mac.library.spaces[0].protection.strict, Choice::Off);
    assert_eq!(space_view(&model, &work()).protection.strict, Choice::Off);
}

#[test]
fn a_mac_that_stops_sending_protection_never_makes_a_room_less_private() {
    let mut mac = mac_with_protection();
    mac.edit_on_mac(&protect(
        work(),
        ProtectionOption::Strict,
        Choice::Inherit,
        Choice::On,
    ));
    mac.edit_on_mac(&protect(
        home(),
        ProtectionOption::RoundPageSize,
        Choice::Inherit,
        Choice::Off,
    ));
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    // A choice made here that the Mac has not taken yet counts too.
    model
        .set_space_protection(&home(), ProtectionOption::CookieBanners, Choice::On)
        .unwrap();

    // The Mac went back to an older build: no list, no choices.
    mac.library.protection_options = None;
    for space in &mut mac.library.spaces {
        space.protection = RoomProtection::default();
    }
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: true });
    let outcome = exchange(&mut model, &mut mac);
    assert_eq!(outcome.notices, ["Your Mac did not take 1 change."]);

    let state = model.state();
    assert!(state.protection_options.is_empty(), "no rows to edit");
    let work_view = space_view(&model, &work());
    assert_eq!(work_view.protection.strict, Choice::On);
    assert_eq!(work_view.held, [ProtectionOption::Strict]);
    assert!(work_view.effective.strict);
    let home_view = space_view(&model, &home());
    assert_eq!(home_view.protection.round_page_size, Choice::Off);
    assert_eq!(home_view.protection.cookie_banners, Choice::On);
    assert_eq!(
        home_view.held,
        [
            ProtectionOption::RoundPageSize,
            ProtectionOption::CookieBanners
        ]
    );
    assert!(model.effective_of("t1", &Settings::default()).strict);
    assert_eq!(
        model.set_space_protection(&work(), ProtectionOption::Strict, Choice::Off),
        Err(LibraryModelError::ProtectionUnsupported),
        "nothing can be sent"
    );

    // It holds after the app starts again, and through more exchanges.
    let mut restarted = LibraryModel::from_saved(model.to_saved());
    restarted.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    exchange(&mut restarted, &mut mac);
    assert!(restarted.effective_of("t1", &Settings::default()).strict);
    assert_eq!(
        space_view(&restarted, &work()).held,
        [ProtectionOption::Strict]
    );

    // A Mac that takes one option again ends the hold of that one only:
    // its own value counts again.
    mac.library.protection_options = Some(vec!["strict".to_owned()]);
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: false });
    exchange(&mut restarted, &mut mac);
    let work_view = space_view(&restarted, &work());
    assert_eq!(work_view.protection.strict, Choice::Inherit);
    assert!(work_view.held.is_empty());
    assert_eq!(
        space_view(&restarted, &home()).held,
        [
            ProtectionOption::RoundPageSize,
            ProtectionOption::CookieBanners
        ]
    );
    assert_eq!(
        restarted.state().protection_options,
        [ProtectionOption::Strict]
    );
}

#[test]
fn held_protection_goes_only_when_the_person_lets_it_go() {
    let mut mac = mac_with_protection();
    mac.edit_on_mac(&protect(
        work(),
        ProtectionOption::Strict,
        Choice::Inherit,
        Choice::On,
    ));
    let mut model = synced(&mut mac);
    model.sync_tabs(&refs(&[("t1", "https://a.test/", false)]), Some("t1"));
    mac.library.protection_options = None;
    mac.library.spaces[0].protection = RoomProtection::default();
    mac.edit_on_mac(&Op::SetCarefulDeletes { careful: true });
    exchange(&mut model, &mut mac);
    assert!(model.effective_of("t1", &Settings::default()).strict);

    // A room that holds nothing has nothing to let go.
    assert_eq!(model.use_app_protection(&home()), Ok(Edited::default()));
    assert_eq!(
        model.use_app_protection(&fixed_id(77)),
        Err(LibraryModelError::UnknownSpace)
    );
    assert!(model.use_app_protection(&work()).unwrap().changed);
    assert!(space_view(&model, &work()).held.is_empty());
    assert_eq!(
        model.effective_of("t1", &Settings::default()),
        EffectiveProtection::default()
    );
    assert!(model.to_saved().held_protection.is_empty());
}

#[test]
fn a_tabs_protection_is_its_rooms_choice_over_the_app_settings() {
    let mut mac = mac_with_protection();
    mac.edit_on_mac(&protect(
        work(),
        ProtectionOption::Strict,
        Choice::Inherit,
        Choice::On,
    ));
    mac.edit_on_mac(&protect(
        home(),
        ProtectionOption::RoundPageSize,
        Choice::Inherit,
        Choice::Off,
    ));
    let mut model = synced(&mut mac);
    model.select_space(&work()).unwrap();
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t3", "https://c.test/", true),
        ]),
        Some("t1"),
    );
    model.select_space(&home()).unwrap();
    model.sync_tabs(
        &refs(&[
            ("t1", "https://a.test/", false),
            ("t3", "https://c.test/", true),
            ("t2", "https://b.test/", false),
        ]),
        Some("t2"),
    );
    let off = Settings::default();
    let round = Settings {
        round_page_size: true,
        ..Settings::default()
    };
    let strict = Settings {
        strict_rooms: true,
        ..Settings::default()
    };
    let strict_room = protection::resolve(
        &RoomProtection {
            strict: Choice::On,
            ..RoomProtection::default()
        },
        &ProtectionDefaults::default(),
        None,
    );
    // (tab, app settings, what its page gets)
    let cases = [
        ("t1", off, strict_room),
        ("t3", off, strict_room),
        ("t2", off, EffectiveProtection::default()),
        // Work inherits the page size; Home turned it off.
        (
            "t1",
            round,
            EffectiveProtection {
                round_page_size: true,
                ..strict_room
            },
        ),
        ("t2", round, EffectiveProtection::default()),
        // Every room that uses the app setting is strict.
        ("t2", strict, strict_room),
        // A tab not in the list yet goes to the room shown: Home.
        ("t9", off, EffectiveProtection::default()),
    ];
    for (tab, settings, want) in cases {
        assert_eq!(model.effective_of(tab, &settings), want, "{tab}");
    }
    let all = model.tab_protections(&round);
    assert_eq!(all.len(), 3);
    assert_eq!(all["t2"], EffectiveProtection::default());
    assert!(all["t1"].round_page_size && all["t1"].strict);

    // The chrome's rows follow the app settings it was last given.
    assert!(!space_view(&model, &home()).effective.strict);
    assert!(model.set_protection_defaults(strict.protection_defaults()));
    assert!(!model.set_protection_defaults(strict.protection_defaults()));
    assert!(space_view(&model, &home()).effective.strict);
}

#[test]
fn the_phone_knows_its_mac_by_the_name_the_mac_gives_itself() {
    let mut mac = FakeMac::sample();
    let mut model = LibraryModel::default();
    assert_eq!(model.mac_name(&mac.mac_id), None, "not heard from yet");
    exchange(&mut model, &mut mac);
    assert_eq!(model.mac_name(&mac.mac_id).as_deref(), Some("Studio Mac"));
    // Its person renames the Mac: the next exchange brings the name.
    mac.name = "Studio".into();
    exchange(&mut model, &mut mac);
    assert_eq!(model.mac_name(&mac.mac_id).as_deref(), Some("Studio"));
    // The copy is of this Mac only: another Mac's name is not known here.
    assert_eq!(model.mac_name("another_mac"), None);
}

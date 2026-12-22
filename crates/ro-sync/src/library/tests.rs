use super::*;

/// A fixed valid id: ULID text from a small number.
pub(crate) fn id(n: u32) -> String {
    format!("01J{n:023}")
}

fn item(n: u32, url: &str) -> LibItem {
    LibItem {
        id: id(n),
        url: url.into(),
        title: format!("Title {n}"),
        folder: None,
    }
}

fn space(n: u32, name: &str, essentials: Vec<LibItem>, pinned: Vec<LibItem>) -> LibSpace {
    LibSpace {
        id: id(n),
        name: name.into(),
        look: SpaceLook::default(),
        essentials,
        pinned,
        login: None,
        protection: RoomProtection::default(),
    }
}

/// Work (Essentials 11, 12; kept 13) and Home (Essential 21).
pub(crate) fn library() -> Library {
    Library {
        spaces: vec![
            space(
                1,
                "Work",
                vec![
                    item(11, "https://mail.example/"),
                    item(12, "https://docs.example/"),
                ],
                vec![item(13, "https://wiki.example/")],
            ),
            space(2, "Home", vec![item(21, "https://news.example/")], vec![]),
        ],
        ..Library::default()
    }
}

fn names(library: &Library) -> Vec<&str> {
    library
        .spaces
        .iter()
        .map(|space| space.name.as_str())
        .collect()
}

fn urls(list: &[LibItem]) -> Vec<&str> {
    list.iter().map(|item| item.url.as_str()).collect()
}

fn add(n: u32, space: u32, section: Section, url: &str) -> Op {
    Op::ItemAdd {
        id: id(n),
        space: id(space),
        section,
        url: url.into(),
        title: "T".into(),
        before: None,
        folder: None,
    }
}

fn run(library: &mut Library, op: &Op) -> Outcome {
    let careful = library.settings.careful_deletes;
    apply(library, op, careful, None).outcome
}

#[test]
fn spaces_are_created_renamed_reordered_and_bounded() {
    let mut lib = library();
    let create = Op::SpaceCreate {
        id: id(3),
        name: "Play".into(),
        look: SpaceLook::default(),
        before: Some(id(2)),
        login: None,
    };
    assert_eq!(run(&mut lib, &create), Outcome::Applied);
    assert_eq!(names(&lib), ["Work", "Play", "Home"]);
    assert_eq!(
        run(&mut lib, &create),
        Outcome::Unchanged,
        "a retry adds nothing"
    );

    let rename = |from: &str, to: &str| Op::SpaceUpdate {
        id: id(3),
        name: Some(Change {
            from: from.into(),
            to: to.into(),
        }),
        look: None,
        login: None,
    };
    assert_eq!(run(&mut lib, &rename("Other", "Games")), Outcome::Conflict);
    assert_eq!(
        names(&lib),
        ["Work", "Play", "Home"],
        "a conflict changes nothing"
    );
    assert_eq!(run(&mut lib, &rename("Play", "Games")), Outcome::Applied);
    assert_eq!(run(&mut lib, &rename("Play", "Games")), Outcome::Unchanged);

    let reorder = Op::SpaceReorder {
        id: id(1),
        before: None,
    };
    assert_eq!(run(&mut lib, &reorder), Outcome::Applied);
    assert_eq!(names(&lib), ["Games", "Home", "Work"]);
    assert_eq!(run(&mut lib, &reorder), Outcome::Unchanged);

    while lib.spaces.len() < MAX_LIBRARY_SPACES {
        let n = 100 + u32::try_from(lib.spaces.len()).unwrap();
        lib.spaces.push(space(n, "S", vec![], vec![]));
    }
    let one_more = Op::SpaceCreate {
        id: id(99),
        name: "More".into(),
        look: SpaceLook::default(),
        before: None,
        login: None,
    };
    assert_eq!(run(&mut lib, &one_more), Outcome::Refused);
}

#[test]
fn a_synced_space_delete_removes_everything_in_it_and_records_it() {
    let mut lib = library();
    let mut open = vec![
        OpenTab {
            space: id(1),
            item: item(31, "https://open.example/"),
        },
        OpenTab {
            space: id(2),
            item: item(32, "https://home-open.example/"),
        },
    ];
    let before = lib.clone();
    let applied = apply(
        &mut lib,
        &Op::SpaceDelete { id: id(1) },
        false,
        Some(&mut open),
    );
    assert_eq!(applied.outcome, Outcome::Applied);
    assert_eq!(names(&lib), ["Home"]);
    assert_eq!(open.len(), 1, "the open tab in the space closed too");
    let Some(removed) = applied.removed else {
        panic!("a synced delete is recorded");
    };
    assert_eq!(
        removed,
        Removed::Space {
            space: before.spaces[0].clone(),
            open: vec![item(31, "https://open.example/")],
        }
    );
    // Putting it back restores the space, its items and its open tab.
    for op in removed.restore_ops() {
        assert_eq!(
            apply(&mut lib, &op, false, Some(&mut open)).outcome,
            Outcome::Applied
        );
    }
    assert_eq!(names(&lib), ["Home", "Work"]);
    assert_eq!(lib.spaces[1], before.spaces[0]);
    assert_eq!(open.len(), 2);

    assert_eq!(
        run(&mut lib, &Op::SpaceDelete { id: id(77) }),
        Outcome::Unchanged,
        "already gone"
    );
    lib.spaces.truncate(1);
    assert_eq!(
        run(&mut lib, &Op::SpaceDelete { id: id(2) }),
        Outcome::Refused,
        "the last space stays"
    );
}

#[test]
fn the_careful_mode_deletes_only_an_empty_space() {
    let mut lib = library();
    let mut open = vec![OpenTab {
        space: id(2),
        item: item(32, "https://home-open.example/"),
    }];
    let delete = |n| Op::SpaceDelete { id: id(n) };
    assert_eq!(
        apply(&mut lib, &delete(1), true, Some(&mut open)).outcome,
        Outcome::Refused,
        "it holds Essentials"
    );
    lib.spaces[1].essentials.clear();
    assert_eq!(
        apply(&mut lib, &delete(2), true, Some(&mut open)).outcome,
        Outcome::Refused,
        "a tab is open in it"
    );
    open.clear();
    let applied = apply(&mut lib, &delete(2), true, Some(&mut open));
    assert_eq!(applied.outcome, Outcome::Applied);
    assert!(matches!(applied.removed, Some(Removed::Space { .. })));
    assert_eq!(names(&lib), ["Work"]);
}

#[test]
fn removing_an_item_syncs_or_keeps_it_open_in_the_careful_mode() {
    let remove = |n, url: &str| Op::ItemRemove {
        id: id(n),
        expect_url: url.into(),
    };
    // Synced: gone, and recorded.
    let mut lib = library();
    let mut open = Vec::new();
    let applied = apply(
        &mut lib,
        &remove(11, "https://mail.example/"),
        false,
        Some(&mut open),
    );
    assert_eq!(applied.outcome, Outcome::Applied);
    assert_eq!(urls(&lib.spaces[0].essentials), ["https://docs.example/"]);
    assert!(open.is_empty());
    assert_eq!(
        applied.removed,
        Some(Removed::Item {
            space: id(1),
            space_name: "Work".into(),
            section: Section::Essentials,
            item: item(11, "https://mail.example/"),
        })
    );
    // Careful: an unloaded open tab where it was, and nothing to record.
    let mut lib = library();
    let applied = apply(
        &mut lib,
        &remove(13, "https://wiki.example/"),
        true,
        Some(&mut open),
    );
    assert_eq!(applied, Applied::outcome(Outcome::Applied));
    assert!(lib.spaces[0].pinned.is_empty());
    assert_eq!(
        open,
        [OpenTab {
            space: id(1),
            item: item(13, "https://wiki.example/"),
        }]
    );
    // What the sender saw must still be so.
    let mut lib = library();
    assert_eq!(
        run(&mut lib, &remove(12, "https://other.example/")),
        Outcome::Conflict
    );
    assert_eq!(lib, library());
    assert_eq!(
        run(&mut lib, &remove(77, "https://x.example/")),
        Outcome::Unchanged
    );
}

#[test]
fn additions_land_once_and_in_the_first_space_when_theirs_is_gone() {
    let mut lib = library();
    let essential = add(40, 2, Section::Essentials, "https://new.example/");
    assert_eq!(run(&mut lib, &essential), Outcome::Applied);
    assert_eq!(run(&mut lib, &essential), Outcome::Unchanged, "same id");
    let same_url = add(41, 2, Section::Essentials, "https://new.example/");
    assert_eq!(run(&mut lib, &same_url), Outcome::Unchanged, "same address");
    assert_eq!(
        urls(&lib.spaces[1].essentials),
        ["https://news.example/", "https://new.example/"]
    );
    let orphan = add(42, 77, Section::Pinned, "https://orphan.example/");
    assert_eq!(run(&mut lib, &orphan), Outcome::Applied);
    assert_eq!(
        urls(&lib.spaces[0].pinned),
        ["https://wiki.example/", "https://orphan.example/"]
    );
    let first = Op::ItemAdd {
        id: id(43),
        space: id(1),
        section: Section::Essentials,
        url: "https://first.example/".into(),
        title: "T".into(),
        before: Some(id(11)),
        folder: None,
    };
    assert_eq!(run(&mut lib, &first), Outcome::Applied);
    assert_eq!(lib.spaces[0].essentials[0].url, "https://first.example/");

    let mut full = Library {
        spaces: vec![space(1, "Work", vec![], vec![])],
        ..Library::default()
    };
    full.spaces[0].pinned = (0..u32::try_from(MAX_LIBRARY_ITEMS).unwrap())
        .map(|n| item(1000 + n, &format!("https://e.example/{n}")))
        .collect();
    assert_eq!(
        run(
            &mut full,
            &add(9, 1, Section::Essentials, "https://x.example/")
        ),
        Outcome::Refused
    );
}

#[test]
fn a_move_applies_only_from_the_space_the_sender_saw() {
    let mut lib = library();
    let mut open = Vec::new();
    let moved = |expect: u32, section: Section| Op::ItemMove {
        id: id(12),
        space: id(2),
        section,
        before: None,
        expect_space: id(expect),
    };
    assert_eq!(
        apply(&mut lib, &moved(2, Section::Pinned), false, Some(&mut open)).outcome,
        Outcome::Conflict
    );
    assert_eq!(lib, library());
    assert_eq!(
        apply(&mut lib, &moved(1, Section::Pinned), false, Some(&mut open)).outcome,
        Outcome::Applied
    );
    assert_eq!(urls(&lib.spaces[1].pinned), ["https://docs.example/"]);
    assert_eq!(
        apply(&mut lib, &moved(2, Section::Pinned), false, Some(&mut open)).outcome,
        Outcome::Unchanged
    );
    // Out to the open tabs: it leaves the library, nothing closes. The
    // devices drop it, so it is recorded, under a new id.
    let unkept = apply(&mut lib, &moved(2, Section::Open), false, Some(&mut open));
    assert_eq!(unkept.outcome, Outcome::Applied);
    let Some(Removed::Item {
        space,
        space_name,
        section,
        item,
    }) = unkept.removed
    else {
        panic!("an unkept page is recorded: {unkept:?}");
    };
    assert_eq!(
        (space, space_name.as_str(), section),
        (id(2), "Home", Section::Pinned)
    );
    assert_eq!(item.url, "https://docs.example/");
    assert_ne!(item.id, id(12));
    assert!(lib.spaces[1].pinned.is_empty());
    assert_eq!(open.len(), 1);
    // In the careful mode the devices keep it open: no record.
    let mut careful = library();
    let kept_open = apply(
        &mut careful,
        &moved(1, Section::Open),
        true,
        Some(&mut Vec::new()),
    );
    assert_eq!(
        (kept_open.outcome, kept_open.removed),
        (Outcome::Applied, None)
    );
    // And back in from the open tabs.
    assert_eq!(
        apply(
            &mut lib,
            &moved(2, Section::Essentials),
            false,
            Some(&mut open)
        )
        .outcome,
        Outcome::Applied
    );
    assert!(open.is_empty());
    assert_eq!(
        run(
            &mut lib,
            &Op::ItemMove {
                id: id(77),
                space: id(1),
                section: Section::Pinned,
                before: None,
                expect_space: id(1),
            }
        ),
        Outcome::Refused,
        "gone"
    );
}

#[test]
fn edits_out_of_bounds_are_refused() {
    let good = add(40, 1, Section::Essentials, "https://a.example/");
    assert!(good.is_valid());
    let cases = [
        (
            "javascript address",
            add(40, 1, Section::Pinned, "javascript:alert(1)"),
        ),
        (
            "file address",
            add(40, 1, Section::Pinned, "file:///etc/passwd"),
        ),
        ("not a made id", {
            let mut op = good.clone();
            if let Op::ItemAdd { id, .. } = &mut op {
                *id = "abc".into();
            }
            op
        }),
        ("control in title", {
            let mut op = good.clone();
            if let Op::ItemAdd { title, .. } = &mut op {
                *title = "a\nb".into();
            }
            op
        }),
        (
            "untrimmed name",
            Op::SpaceCreate {
                id: id(5),
                name: " Work ".into(),
                look: SpaceLook::default(),
                before: None,
                login: None,
            },
        ),
        (
            "empty name",
            Op::SpaceCreate {
                id: id(5),
                name: String::new(),
                look: SpaceLook::default(),
                before: None,
                login: None,
            },
        ),
        (
            "bad colour",
            Op::SpaceCreate {
                id: id(5),
                name: "Work".into(),
                look: SpaceLook {
                    color: 200,
                    ..SpaceLook::default()
                },
                before: None,
                login: None,
            },
        ),
        (
            "update that changes nothing",
            Op::SpaceUpdate {
                id: id(1),
                name: None,
                look: None,
                login: None,
            },
        ),
        ("id with a space", Op::SpaceDelete { id: "a b".into() }),
        ("no record", Op::TrashRestore { entry: 0 }),
    ];
    for (name, op) in cases {
        assert!(!op.is_valid(), "{name}");
    }
}

#[test]
fn a_document_out_of_bounds_is_refused() {
    assert!(library().is_valid());
    let mut twice = library();
    twice.spaces[1]
        .essentials
        .push(item(11, "https://again.example/"));
    assert!(!twice.is_valid(), "an id twice");
    let mut crowded = library();
    crowded.spaces = (0..u32::try_from(MAX_LIBRARY_SPACES).unwrap() + 1)
        .map(|n| space(n, "S", vec![], vec![]))
        .collect();
    assert!(!crowded.is_valid(), "too many spaces");
    let mut long = library();
    long.spaces[0].essentials[0].url = "x".repeat(MAX_URL_BYTES + 1);
    assert!(!long.is_valid(), "address too long");
}

#[test]
fn edits_use_tagged_json() {
    let json = serde_json::to_value(Op::SpaceDelete { id: id(1) }).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"kind": "space_delete", "id": id(1)})
    );
    let op: Op = serde_json::from_value(serde_json::json!({
        "kind": "item_add", "id": id(4), "space": id(1), "section": "essentials",
        "url": "https://a.example/", "title": "A"
    }))
    .unwrap();
    assert_eq!(
        op,
        Op::ItemAdd {
            id: id(4),
            space: id(1),
            section: Section::Essentials,
            url: "https://a.example/".into(),
            title: "A".into(),
            before: None,
            folder: None,
        }
    );
}

// The phone's copy.

fn phone() -> PhoneLibrary {
    PhoneLibrary {
        mac_id: Some("mac_1".into()),
        version: Some("v1".into()),
        confirmed: library(),
        queue: Vec::new(),
    }
}

fn answered(phone: &PhoneLibrary, outcome: Outcome) -> Vec<OpResult> {
    phone
        .queue
        .iter()
        .map(|queued| OpResult {
            id: queued.id.clone(),
            outcome,
        })
        .collect()
}

#[test]
fn an_edit_shows_at_once_and_leaves_the_queue_when_confirmed() {
    let mut phone = phone();
    let essential = add(40, 2, Section::Essentials, "https://new.example/");
    assert_eq!(phone.edit(essential.clone()), Ok(Outcome::Applied));
    assert_eq!(phone.queue.len(), 1);
    assert_eq!(phone.view().spaces[1].essentials.len(), 2, "shown at once");
    assert_eq!(phone.confirmed, library(), "the Mac's copy is untouched");
    assert_eq!(phone.edit(essential), Ok(Outcome::Unchanged), "nothing new");
    assert_eq!(phone.queue.len(), 1, "a no-op is not queued");

    // The Mac took it and sends its document with it.
    let mut mac = library();
    run(
        &mut mac,
        &add(40, 2, Section::Essentials, "https://new.example/"),
    );
    let results = answered(&phone, Outcome::Applied);
    let report = phone.merge("v2".into(), Some(mac.clone()), &results);
    assert!(phone.queue.is_empty());
    assert_eq!(phone.view(), mac);
    assert_eq!(phone.version.as_deref(), Some("v2"));
    assert!(!report.changed, "what the phone shows was already so");
    assert!(report.removed.is_empty() && report.declined.is_empty());
}

#[test]
fn a_conflict_shows_the_macs_value_and_is_reported() {
    let mut phone = phone();
    let rename = Op::SpaceUpdate {
        id: id(1),
        name: Some(Change {
            from: "Work".into(),
            to: "Job".into(),
        }),
        look: None,
        login: None,
    };
    assert_eq!(phone.edit(rename), Ok(Outcome::Applied));
    assert_eq!(names(&phone.view()), ["Job", "Home"]);
    // Another device renamed it first.
    let mut mac = library();
    mac.spaces[0].name = "Office".into();
    let results = answered(&phone, Outcome::Conflict);
    let report = phone.merge("v2".into(), Some(mac), &results);
    assert_eq!(names(&phone.view()), ["Office", "Home"]);
    assert!(report.changed);
    assert_eq!(report.declined.len(), 1);
    assert_eq!(report.declined[0].1, Outcome::Conflict);
    assert!(phone.queue.is_empty());
}

#[test]
fn edits_not_yet_answered_apply_again_on_the_new_document() {
    let mut phone = phone();
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();
    phone
        .edit(add(41, 1, Section::Pinned, "https://later.example/"))
        .unwrap();
    // The Mac answered only the first (a full queue goes in pieces), and
    // deleted Home meanwhile: the queued Essential for Home is not lost.
    let first = vec![OpResult {
        id: phone.queue[0].id.clone(),
        outcome: Outcome::Applied,
    }];
    let mut mac = library();
    run(
        &mut mac,
        &add(40, 2, Section::Essentials, "https://new.example/"),
    );
    mac.spaces.remove(1);
    let report = phone.merge("v2".into(), Some(mac), &first);
    assert_eq!(phone.queue.len(), 1);
    let view = phone.view();
    assert_eq!(
        urls(&view.spaces[0].pinned),
        ["https://wiki.example/", "https://later.example/"]
    );
    assert_eq!(report.removed_spaces.len(), 1);
    assert_eq!(
        report
            .removed
            .iter()
            .map(|removed| removed.item.url.as_str())
            .collect::<Vec<_>>(),
        ["https://news.example/", "https://new.example/"]
    );
    assert!(!report.careful);

    // An Essential queued for a space gone on the Mac shows in the first.
    phone
        .edit(add(42, 2, Section::Essentials, "https://home.example/"))
        .unwrap();
    assert_eq!(
        urls(&phone.view().spaces[0].essentials),
        [
            "https://mail.example/",
            "https://docs.example/",
            "https://home.example/"
        ]
    );
}

#[test]
fn removals_elsewhere_are_reported_and_own_removals_are_not() {
    let mut phone = phone();
    phone
        .edit(Op::ItemRemove {
            id: id(11),
            expect_url: "https://mail.example/".into(),
        })
        .unwrap();
    let mut mac = library();
    mac.settings.careful_deletes = true;
    mac.spaces[0].pinned.clear(); // removed on the Mac
    let report = phone.merge("v2".into(), Some(mac), &[]);
    assert!(report.careful);
    assert_eq!(
        report
            .removed
            .iter()
            .map(|removed| removed.item.id.clone())
            .collect::<Vec<_>>(),
        [id(13)],
        "the phone's own queued removal is not reported"
    );
    assert_eq!(report.removed[0].section, Section::Pinned);
    assert_eq!(report.removed[0].space_name, "Work");

    // A removal the Mac refused comes back.
    let results = answered(&phone, Outcome::Refused);
    let report = phone.merge("v2".into(), None, &results);
    assert!(report.changed);
    assert_eq!(phone.view().spaces[0].essentials.len(), 2);
    assert_eq!(report.declined[0].1, Outcome::Refused);
}

#[test]
fn an_essential_the_mac_closed_under_a_new_id_is_not_removed_elsewhere() {
    let mut phone = phone();
    // Closing an Essential on the Mac only unloads it, under a new id; the
    // pinned tab the Mac closed for good is gone.
    let mut mac = library();
    mac.spaces[0].essentials[0].id = id(19);
    mac.spaces[0].pinned.clear();
    let report = phone.merge("v2".into(), Some(mac), &[]);
    assert_eq!(
        report
            .removed
            .iter()
            .map(|removed| removed.item.id.clone())
            .collect::<Vec<_>>(),
        [id(13)]
    );
}

#[test]
fn edits_naming_an_item_the_mac_reloaded_follow_its_new_id() {
    let mut phone = phone();
    // Sent: a move of the Essential; made meanwhile: a removal of the kept
    // tab. On the Mac both were closed, and so only unloaded, under new ids.
    phone
        .edit(Op::ItemMove {
            id: id(11),
            space: id(2),
            section: Section::Essentials,
            before: None,
            expect_space: id(1),
        })
        .unwrap();
    let sent = answered(&phone, Outcome::Refused);
    phone
        .edit(Op::ItemRemove {
            id: id(13),
            expect_url: "https://wiki.example/".into(),
        })
        .unwrap();
    let mut mac = library();
    mac.spaces[0].essentials[0].id = id(19);
    mac.spaces[0].pinned[0].id = id(18);
    let report = phone.merge("v2".into(), Some(mac.clone()), &sent);
    assert_eq!(
        sorted(report.rebound.clone()),
        [(id(11), id(19)), (id(13), id(18))]
    );
    assert!(report.declined.is_empty(), "{:?}", report.declined);
    assert!(report.removed.is_empty(), "{:?}", report.removed);
    // Both go to the Mac again under the new ids, the older first.
    assert_eq!(phone.queue.len(), 2);
    assert_ne!(phone.queue[0].id, sent[0].id, "a new edit, not a resend");
    assert!(matches!(&phone.queue[0].op, Op::ItemMove { id: moved, .. } if *moved == id(19)));
    assert!(matches!(&phone.queue[1].op, Op::ItemRemove { id: gone, .. } if *gone == id(18)));
    let view = phone.view();
    assert!(view.spaces[1]
        .essentials
        .iter()
        .any(|item| item.id == id(19)));
    assert!(view.spaces[0].pinned.is_empty());

    // An edit the Mac applied is not sent again.
    let applied = answered(&phone, Outcome::Applied);
    let mut later = mac;
    later.spaces[1].essentials[0].id = id(17);
    phone.merge("v3".into(), Some(later), &applied);
    assert!(phone.queue.is_empty());
}

fn sorted(mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs.sort();
    pairs
}

#[test]
fn a_restore_puts_kept_tabs_back_in_their_folder() {
    let mut lib = library();
    lib.spaces[0].pinned[0].folder = Some("Reading".into());
    let before = lib.spaces[0].clone();
    let removed = apply(&mut lib, &Op::SpaceDelete { id: id(1) }, false, None)
        .removed
        .unwrap();
    let ops = removed.restore_ops();
    assert!(ops.iter().all(Op::is_valid));
    assert!(ops.iter().any(|op| matches!(
        op,
        Op::ItemAdd { folder: Some(name), .. } if name == "Reading"
    )));
    for op in &ops {
        assert_eq!(run(&mut lib, op), Outcome::Applied);
    }
    assert_eq!(lib.spaces[1], before, "the folder came back with its tab");

    // A folder name out of bounds makes the edit invalid.
    let mut bad = add(40, 1, Section::Pinned, "https://a.example/");
    if let Op::ItemAdd { folder, .. } = &mut bad {
        *folder = Some("x".repeat(MAX_FOLDER_NAME_CHARS + 1));
    }
    assert!(!bad.is_valid());
    if let Op::ItemAdd { folder, .. } = &mut bad {
        *folder = Some(" ".into());
    }
    assert!(!bad.is_valid());
}

#[test]
fn what_the_mac_did_not_take_is_declined_not_removed_elsewhere() {
    let mut phone = phone();
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();
    phone
        .edit(Op::SpaceCreate {
            id: id(3),
            name: "Play".into(),
            look: SpaceLook::default(),
            before: None,
            login: None,
        })
        .unwrap();
    // The Mac's library was full, and so were its spaces.
    let results = answered(&phone, Outcome::Refused);
    let report = phone.merge("v2".into(), Some(library()), &results);
    assert_eq!(report.declined.len(), 2);
    assert!(report.removed.is_empty(), "{:?}", report.removed);
    assert!(report.removed_spaces.is_empty());
    assert_eq!(phone.view(), library());
}

#[test]
fn the_queue_is_bounded_and_another_mac_starts_over() {
    let mut phone = phone();
    assert_eq!(
        phone.edit(add(40, 1, Section::Pinned, "javascript:x")),
        Err(LibraryError::Invalid)
    );
    phone.queue = (0..u32::try_from(MAX_QUEUED_OPS).unwrap())
        .map(|n| QueuedOp {
            id: id(5000 + n),
            op: Op::SetCarefulDeletes {
                careful: n % 2 == 0,
            },
        })
        .collect();
    assert_eq!(
        phone.edit(add(40, 1, Section::Pinned, "https://a.example/")),
        Err(LibraryError::QueueFull)
    );
    assert_eq!(phone.outgoing().len(), MAX_OPS_PER_MESSAGE);

    phone.bind("mac_2");
    assert_eq!(phone.mac_id.as_deref(), Some("mac_2"));
    assert_eq!(phone.version, None);
    assert_eq!(phone.confirmed, Library::default());
    assert_eq!(
        phone.queue.len(),
        MAX_QUEUED_OPS,
        "edits stay for the new Mac"
    );
}

#[test]
fn a_restore_on_the_phone_puts_the_record_back() {
    let mut phone = phone();
    let mut mac = library();
    let removed = apply(
        &mut mac,
        &Op::ItemRemove {
            id: id(21),
            expect_url: "https://news.example/".into(),
        },
        false,
        None,
    )
    .removed
    .unwrap();
    mac.trash.push(TrashEntry {
        id: 7,
        removed_at: 100,
        by: "iPad".into(),
        removed,
    });
    phone.merge("v2".into(), Some(mac), &[]);
    assert!(phone.view().spaces[1].essentials.is_empty());
    assert_eq!(
        phone.edit(Op::TrashRestore { entry: 7 }),
        Ok(Outcome::Applied)
    );
    let view = phone.view();
    assert_eq!(urls(&view.spaces[1].essentials), ["https://news.example/"]);
    assert!(view.trash.is_empty());
    assert_eq!(
        phone.edit(Op::TrashRestore { entry: 8 }),
        Ok(Outcome::Refused)
    );
}

#[test]
fn a_phone_library_round_trips_as_json() {
    let mut phone = phone();
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();
    let text = serde_json::to_string(&phone).unwrap();
    let back: PhoneLibrary = serde_json::from_str(&text).unwrap();
    assert_eq!(back, phone);
    let empty: PhoneLibrary = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, PhoneLibrary::default());
}

// Sign-in sets.

fn set(n: u32, name: &str) -> LibLoginSet {
    LibLoginSet {
        id: id(n),
        name: name.into(),
    }
}

/// The test library on a Mac that takes sign-ins: set 70 "Work", which
/// Work (space 1) uses.
fn with_sets() -> Library {
    let mut lib = library();
    lib.logins = Some(vec![set(70, "Work")]);
    lib.spaces[0].login = Some(id(70));
    lib
}

fn use_set(space: u32, from: Option<u32>, to: Option<u32>) -> Op {
    Op::SpaceUpdate {
        id: id(space),
        name: None,
        look: None,
        login: Some(Change {
            from: from.map(id),
            to: to.map(id),
        }),
    }
}

#[test]
fn an_older_document_reads_as_main_with_no_sets() {
    let old = serde_json::json!({
        "spaces": [{"id": id(1), "name": "Work", "essentials": [], "pinned": []}],
        "settings": {"careful_deletes": false},
        "trash": [{
            "id": 3, "removed_at": 1, "by": "iPad",
            "removed": {"kind": "space", "space": {"id": id(2), "name": "Home"}}
        }]
    });
    let lib: Library = serde_json::from_value(old).unwrap();
    assert!(lib.is_valid());
    assert_eq!(lib.spaces[0].login, None, "an older space is on Main");
    assert_eq!(lib.logins, None);
    assert!(!lib.takes_logins());
    assert!(lib.login_sets().is_empty());
    let Removed::Space { space, .. } = &lib.trash[0].removed else {
        panic!("a space record");
    };
    assert_eq!(space.login, None);
    let op: Op = serde_json::from_value(serde_json::json!({
        "kind": "space_create", "id": id(3), "name": "Play"
    }))
    .unwrap();
    assert!(matches!(op, Op::SpaceCreate { login: None, .. }));
    let op: Op = serde_json::from_value(serde_json::json!({
        "kind": "space_update", "id": id(1), "name": {"from": "Work", "to": "Job"}
    }))
    .unwrap();
    assert!(matches!(op, Op::SpaceUpdate { login: None, .. }));
}

#[test]
fn a_document_without_sets_is_byte_for_byte_what_an_older_mac_sends() {
    // Main and no sets add no key, so an older device sees, and a version
    // digest covers, the same document as before.
    let text = serde_json::to_value(library()).unwrap();
    assert!(text.get("logins").is_none());
    assert!(text["spaces"][0].get("login").is_none());
    let create = serde_json::to_value(Op::SpaceCreate {
        id: id(3),
        name: "Play".into(),
        look: SpaceLook::default(),
        before: None,
        login: None,
    })
    .unwrap();
    assert_eq!(
        create,
        serde_json::json!({"kind": "space_create", "id": id(3), "name": "Play"})
    );
    // A Mac that takes sets says so even with none.
    let none_yet = Library {
        logins: Some(Vec::new()),
        ..library()
    };
    let text = serde_json::to_string(&none_yet).unwrap();
    let back: Library = serde_json::from_str(&text).unwrap();
    assert!(back.takes_logins());
}

#[test]
fn a_newer_document_reads_on_an_older_device() {
    /// What an older phone decodes a document into.
    #[derive(Deserialize)]
    struct OldSpace {
        id: String,
        name: String,
    }
    #[derive(Deserialize)]
    struct OldLibrary {
        spaces: Vec<OldSpace>,
    }
    let text = serde_json::to_string(&with_sets()).unwrap();
    let old: OldLibrary = serde_json::from_str(&text).unwrap();
    assert_eq!(
        old.spaces
            .iter()
            .map(|space| (space.id.as_str(), space.name.as_str()))
            .collect::<Vec<_>>(),
        [(id(1).as_str(), "Work"), (id(2).as_str(), "Home")]
    );
}

#[test]
fn sets_and_their_edits_round_trip_as_tagged_json() {
    let lib = with_sets();
    let text = serde_json::to_value(&lib).unwrap();
    assert_eq!(
        text["logins"],
        serde_json::json!([{"id": id(70), "name": "Work"}])
    );
    assert_eq!(text["spaces"][0]["login"], serde_json::json!(id(70)));
    let back: Library = serde_json::from_value(text).unwrap();
    assert_eq!(back, lib);

    let ops = [
        (
            Op::LoginSetCreate {
                id: id(71),
                name: "Bank".into(),
            },
            serde_json::json!({"kind": "login_set_create", "id": id(71), "name": "Bank"}),
        ),
        (
            Op::LoginSetRename {
                id: id(71),
                name: Change {
                    from: "Bank".into(),
                    to: "Money".into(),
                },
            },
            serde_json::json!({
                "kind": "login_set_rename", "id": id(71),
                "name": {"from": "Bank", "to": "Money"}
            }),
        ),
        (
            Op::LoginSetDelete { id: id(71) },
            serde_json::json!({"kind": "login_set_delete", "id": id(71)}),
        ),
        (
            Op::SpaceCreate {
                id: id(3),
                name: "Play".into(),
                look: SpaceLook::default(),
                before: None,
                login: Some(id(71)),
            },
            serde_json::json!({"kind": "space_create", "id": id(3), "name": "Play", "login": id(71)}),
        ),
        (
            use_set(1, Some(70), None),
            serde_json::json!({
                "kind": "space_update", "id": id(1),
                "login": {"from": id(70), "to": null}
            }),
        ),
    ];
    for (op, json) in ops {
        assert!(op.is_valid(), "{op:?}");
        assert!(op.needs_logins(), "{op:?}");
        assert_eq!(serde_json::to_value(&op).unwrap(), json);
        assert_eq!(serde_json::from_value::<Op>(json).unwrap(), op);
    }
}

#[test]
fn an_older_mac_cannot_read_an_edit_of_sets() {
    // An older Mac's Op has no such kind: the whole request fails to
    // decode. So a phone never sends one to a Mac whose document has no
    // `logins` (see the phone tests below).
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum OldOp {
        SpaceDelete {
            #[allow(dead_code)]
            id: String,
        },
    }
    let new = serde_json::to_string(&Op::LoginSetDelete { id: id(70) }).unwrap();
    assert!(serde_json::from_str::<OldOp>(&new).is_err());
    let known = serde_json::to_string(&Op::SpaceDelete { id: id(1) }).unwrap();
    assert!(serde_json::from_str::<OldOp>(&known).is_ok());
}

#[test]
fn sets_are_created_renamed_and_bounded() {
    let mut lib = with_sets();
    let create = |n: u32, name: &str| Op::LoginSetCreate {
        id: id(n),
        name: name.into(),
    };
    assert_eq!(run(&mut lib, &create(71, "Bank")), Outcome::Applied);
    assert_eq!(
        run(&mut lib, &create(71, "Bank")),
        Outcome::Unchanged,
        "a retry adds nothing"
    );
    assert_eq!(lib.login_sets(), [set(70, "Work"), set(71, "Bank")]);

    let rename = |from: &str, to: &str| Op::LoginSetRename {
        id: id(71),
        name: Change {
            from: from.into(),
            to: to.into(),
        },
    };
    assert_eq!(run(&mut lib, &rename("Other", "Money")), Outcome::Conflict);
    assert_eq!(
        lib.login_sets()[1].name,
        "Bank",
        "a conflict changes nothing"
    );
    assert_eq!(run(&mut lib, &rename("Bank", "Money")), Outcome::Applied);
    assert_eq!(run(&mut lib, &rename("Bank", "Money")), Outcome::Unchanged);
    let gone = Op::LoginSetRename {
        id: id(79),
        name: Change {
            from: "A".into(),
            to: "B".into(),
        },
    };
    assert_eq!(run(&mut lib, &gone), Outcome::Refused);

    for n in 72..78 {
        assert_eq!(run(&mut lib, &create(n, "S")), Outcome::Applied);
    }
    assert_eq!(lib.login_sets().len(), MAX_LIBRARY_LOGIN_SETS);
    assert!(lib.is_valid());
    assert_eq!(run(&mut lib, &create(78, "One more")), Outcome::Refused);
    lib.logins.as_mut().unwrap().push(set(78, "Over"));
    assert!(!lib.is_valid(), "a document over the cap is refused");
}

#[test]
fn a_set_in_use_is_not_deleted() {
    let mut lib = with_sets();
    let delete = Op::LoginSetDelete { id: id(70) };
    assert_eq!(run(&mut lib, &delete), Outcome::Refused);
    assert_eq!(lib.login_sets(), [set(70, "Work")]);
    // Deleting the space leaves its set.
    assert_eq!(
        run(&mut lib, &Op::SpaceDelete { id: id(1) }),
        Outcome::Applied
    );
    assert_eq!(lib.login_sets(), [set(70, "Work")]);
    assert_eq!(run(&mut lib, &delete), Outcome::Applied);
    assert!(lib.login_sets().is_empty());
    assert!(lib.takes_logins(), "no sets left is not an older Mac");
    assert_eq!(run(&mut lib, &delete), Outcome::Unchanged);
}

#[test]
fn a_space_changes_sets_only_from_what_the_sender_saw() {
    let mut lib = with_sets();
    run(
        &mut lib,
        &Op::LoginSetCreate {
            id: id(71),
            name: "Bank".into(),
        },
    );
    assert_eq!(
        run(&mut lib, &use_set(2, Some(70), Some(71))),
        Outcome::Conflict
    );
    assert_eq!(lib.spaces[1].login, None, "a conflict changes nothing");
    assert_eq!(run(&mut lib, &use_set(2, None, Some(71))), Outcome::Applied);
    assert_eq!(lib.spaces[1].login, Some(id(71)));
    assert_eq!(
        run(&mut lib, &use_set(2, None, Some(71))),
        Outcome::Unchanged
    );
    assert_eq!(
        run(&mut lib, &use_set(2, Some(71), Some(79))),
        Outcome::Refused,
        "a set the library lacks is never used"
    );
    assert_eq!(run(&mut lib, &use_set(1, Some(70), None)), Outcome::Applied);
    assert_eq!(lib.spaces[0].login, None, "back on Main");

    let create = |login: u32| Op::SpaceCreate {
        id: id(3),
        name: "Play".into(),
        look: SpaceLook::default(),
        before: None,
        login: Some(id(login)),
    };
    assert_eq!(run(&mut lib, &create(79)), Outcome::Refused);
    assert_eq!(lib.spaces.len(), 2, "never made on Main instead");
    assert_eq!(run(&mut lib, &create(71)), Outcome::Applied);
    assert_eq!(lib.spaces[2].login, Some(id(71)));
}

#[test]
fn a_library_without_sets_takes_no_edit_of_them() {
    let mut lib = library();
    for op in [
        Op::LoginSetCreate {
            id: id(70),
            name: "Work".into(),
        },
        Op::LoginSetDelete { id: id(70) },
        use_set(1, None, None),
        Op::SpaceCreate {
            id: id(3),
            name: "Play".into(),
            look: SpaceLook::default(),
            before: None,
            login: Some(id(70)),
        },
    ] {
        assert_eq!(run(&mut lib, &op), Outcome::Refused, "{op:?}");
    }
    assert_eq!(lib, library());
}

#[test]
fn edits_and_documents_of_sets_out_of_bounds_are_refused() {
    let bad = [
        Op::LoginSetCreate {
            id: "not a ulid".into(),
            name: "Work".into(),
        },
        Op::LoginSetCreate {
            id: id(70),
            name: " Work ".into(),
        },
        Op::LoginSetCreate {
            id: id(70),
            name: String::new(),
        },
        Op::LoginSetRename {
            id: id(70),
            name: Change {
                from: "Work".into(),
                to: String::new(),
            },
        },
        Op::LoginSetDelete { id: "a b".into() },
        Op::SpaceUpdate {
            id: id(1),
            name: None,
            look: None,
            login: Some(Change {
                from: None,
                to: Some("not a ulid".into()),
            }),
        },
    ];
    for op in bad {
        assert!(!op.is_valid(), "{op:?}");
    }
    assert!(
        use_set(1, None, Some(70)).is_valid(),
        "a change of sets alone is an edit"
    );

    let mut twice = with_sets();
    twice.logins.as_mut().unwrap().push(set(70, "Again"));
    assert!(!twice.is_valid());
    let mut odd = with_sets();
    odd.spaces[1].login = Some("not a ulid".into());
    assert!(!odd.is_valid());
    let mut dangling = with_sets();
    dangling.logins = Some(Vec::new());
    assert!(
        dangling.is_valid(),
        "a space naming a set the document lacks does not stop the sync"
    );
}

#[test]
fn a_restored_space_whose_set_is_gone_comes_back_on_main() {
    let mut lib = with_sets();
    let removed = apply(&mut lib, &Op::SpaceDelete { id: id(1) }, false, None)
        .removed
        .unwrap();
    lib.trash.push(TrashEntry {
        id: 7,
        removed_at: 100,
        by: "iPad".into(),
        removed: removed.clone(),
    });
    lib.trash.push(TrashEntry {
        id: 8,
        removed_at: 100,
        by: "iPad".into(),
        removed,
    });
    let mut kept = lib.clone();
    assert_eq!(
        run(&mut kept, &Op::TrashRestore { entry: 7 }),
        Outcome::Applied
    );
    assert_eq!(
        kept.space(&id(1)).unwrap().login,
        Some(id(70)),
        "its set is still here"
    );

    assert_eq!(
        run(&mut lib, &Op::LoginSetDelete { id: id(70) }),
        Outcome::Applied
    );
    assert_eq!(
        run(&mut lib, &Op::TrashRestore { entry: 8 }),
        Outcome::Applied
    );
    let space = lib.space(&id(1)).unwrap();
    assert_eq!(space.login, None);
    assert_eq!(urls(&space.essentials).len(), 2, "nothing is lost");
}

#[test]
fn a_phone_sends_edits_of_sets_only_to_a_mac_that_takes_them() {
    // An older Mac: the edit is refused here and never queued.
    let mut phone = phone();
    let create = Op::LoginSetCreate {
        id: id(71),
        name: "Bank".into(),
    };
    assert_eq!(phone.edit(create.clone()), Ok(Outcome::Refused));
    assert!(phone.queue.is_empty());

    // A Mac that takes them.
    phone.merge("v2".into(), Some(with_sets()), &[]);
    assert_eq!(phone.edit(create), Ok(Outcome::Applied));
    assert_eq!(phone.edit(use_set(2, None, Some(71))), Ok(Outcome::Applied));
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();
    assert_eq!(phone.outgoing().len(), 3);

    // Another Mac, not yet heard from: nothing past the first edit of sets
    // goes, so an older Mac never sees one.
    phone.bind("mac_2");
    let first = phone.queue[0].clone();
    phone.queue.insert(
        0,
        QueuedOp {
            id: id(500),
            op: add(41, 1, Section::Pinned, "https://first.example/"),
        },
    );
    assert_eq!(
        phone
            .outgoing()
            .iter()
            .map(|queued| queued.id.as_str())
            .collect::<Vec<_>>(),
        [id(500).as_str()]
    );

    // It answers with a document without sets: they are declined, and the
    // rest goes next time.
    let results = vec![OpResult {
        id: id(500),
        outcome: Outcome::Applied,
    }];
    let report = phone.merge("v3".into(), Some(library()), &results);
    assert_eq!(
        report
            .declined
            .iter()
            .map(|(queued, outcome)| (queued.op.clone(), *outcome))
            .collect::<Vec<_>>(),
        [
            (first.op, Outcome::Refused),
            (use_set(2, None, Some(71)), Outcome::Refused)
        ]
    );
    assert!(report.removed.is_empty());
    assert_eq!(phone.outgoing().len(), 1);
    assert!(!phone.outgoing()[0].op.needs_logins());
}

// Per-room protection.

/// A Mac that takes every protection option, with Work strict.
fn with_protection() -> Library {
    let mut lib = library();
    lib.protection_options = Some(
        ProtectionOption::ALL
            .iter()
            .map(|option| option.as_str().to_owned())
            .collect(),
    );
    lib.spaces[0].protection.strict = Choice::On;
    lib
}

fn protect(space: u32, option: &str, from: Choice, to: Choice) -> Op {
    Op::SpaceProtect {
        id: id(space),
        option: option.into(),
        change: Change { from, to },
    }
}

#[test]
fn a_room_changes_protection_only_from_what_the_sender_saw() {
    let mut lib = with_protection();
    let on = protect(2, "round_page_size", Choice::Inherit, Choice::On);
    assert_eq!(run(&mut lib, &on), Outcome::Applied);
    assert_eq!(lib.spaces[1].protection.round_page_size, Choice::On);
    assert_eq!(
        run(&mut lib, &on),
        Outcome::Unchanged,
        "a retry is no change"
    );
    let stale = protect(2, "round_page_size", Choice::Off, Choice::Inherit);
    assert_eq!(run(&mut lib, &stale), Outcome::Conflict);
    assert_eq!(
        lib.spaces[1].protection.round_page_size,
        Choice::On,
        "a conflict changes nothing"
    );
    let back = protect(1, "strict", Choice::On, Choice::Inherit);
    assert_eq!(run(&mut lib, &back), Outcome::Applied);
    assert!(lib.spaces[0].protection.is_default());
    assert_eq!(
        run(&mut lib, &protect(9, "strict", Choice::Inherit, Choice::On)),
        Outcome::Refused,
        "a room that is gone"
    );
}

#[test]
fn a_mac_takes_only_the_protection_options_it_advertises() {
    let only_size = || Library {
        protection_options: Some(vec!["round_page_size".into(), "fingerprinting".into()]),
        ..library()
    };
    let mut lib = only_size();
    assert_eq!(
        run(&mut lib, &protect(1, "strict", Choice::Inherit, Choice::On)),
        Outcome::Refused,
        "not advertised"
    );
    assert_eq!(
        run(
            &mut lib,
            &protect(1, "fingerprinting", Choice::Inherit, Choice::On)
        ),
        Outcome::Refused,
        "advertised, but this build does not know it"
    );
    assert_eq!(lib, only_size());
    assert_eq!(
        run(
            &mut lib,
            &protect(1, "round_page_size", Choice::Inherit, Choice::On)
        ),
        Outcome::Applied
    );

    let mut older = library();
    for option in ProtectionOption::ALL {
        let op = protect(1, option.as_str(), Choice::Inherit, Choice::On);
        assert_eq!(run(&mut older, &op), Outcome::Refused, "{op:?}");
        assert!(!older.takes(&op));
    }
    assert_eq!(older, library());
}

#[test]
fn protection_and_its_edit_round_trip_as_tagged_json() {
    let lib = with_protection();
    let text = serde_json::to_value(&lib).unwrap();
    assert_eq!(
        text["protection_options"],
        serde_json::json!([
            "round_page_size",
            "strict",
            "tracking_codes",
            "cookie_banners",
            "https_warning",
            "forget_on_quit"
        ])
    );
    assert_eq!(
        text["spaces"][0]["protection"],
        serde_json::json!({"strict": "on"})
    );
    assert!(
        text["spaces"][1].get("protection").is_none(),
        "a room on the app's settings writes nothing"
    );
    assert_eq!(serde_json::from_value::<Library>(text).unwrap(), lib);

    let op = protect(1, "strict", Choice::On, Choice::Off);
    let json = serde_json::json!({
        "kind": "space_protect", "id": id(1), "option": "strict",
        "change": {"from": "on", "to": "off"}
    });
    assert!(op.is_valid());
    assert!(!op.needs_logins());
    assert_eq!(serde_json::to_value(&op).unwrap(), json);
    assert_eq!(serde_json::from_value::<Op>(json).unwrap(), op);

    // A value from a newer device reads as Inherit; an unknown option is
    // dropped, never a failure of the whole document.
    let newer = serde_json::json!({
        "spaces": [{
            "id": id(1), "name": "Work",
            "protection": {"strict": "maximum", "fingerprinting": "on", "tracking_codes": "on"}
        }],
        "protection_options": ["strict", "fingerprinting"]
    });
    let lib: Library = serde_json::from_value(newer).unwrap();
    assert!(lib.is_valid());
    assert_eq!(lib.spaces[0].protection.strict, Choice::Inherit);
    assert_eq!(lib.spaces[0].protection.tracking_codes, Choice::On);
}

#[test]
fn a_document_without_protection_is_what_an_older_mac_sends() {
    let text = serde_json::to_value(library()).unwrap();
    assert!(text.get("protection_options").is_none());
    assert!(text["spaces"][0].get("protection").is_none());
    let lib: Library = serde_json::from_value(serde_json::json!({
        "spaces": [{"id": id(1), "name": "Work"}]
    }))
    .unwrap();
    assert_eq!(lib.protection_options, None);
    assert!(lib.spaces[0].protection.is_default());
}

#[test]
fn edits_and_documents_of_protection_out_of_bounds_are_refused() {
    for op in [
        protect(1, "", Choice::Inherit, Choice::On),
        protect(1, "Strict", Choice::Inherit, Choice::On),
        protect(1, "strict mode", Choice::Inherit, Choice::On),
        protect(1, &"a".repeat(33), Choice::Inherit, Choice::On),
        Op::SpaceProtect {
            id: "a b".into(),
            option: "strict".into(),
            change: Change {
                from: Choice::Inherit,
                to: Choice::On,
            },
        },
    ] {
        assert!(!op.is_valid(), "{op:?}");
    }
    assert!(protect(1, "fingerprinting", Choice::Inherit, Choice::On).is_valid());

    let mut many = library();
    many.protection_options = Some(
        (0..=MAX_PROTECTION_OPTIONS)
            .map(|n| format!("o{n}"))
            .collect(),
    );
    assert!(!many.is_valid());
    let mut odd = library();
    odd.protection_options = Some(vec!["Strict!".into()]);
    assert!(!odd.is_valid());
    let mut none_yet = library();
    none_yet.protection_options = Some(Vec::new());
    assert!(none_yet.is_valid());
}

#[test]
fn a_phone_sends_protection_only_to_a_mac_that_takes_it() {
    let mut phone = phone();
    let strict = protect(2, "strict", Choice::Inherit, Choice::On);
    assert_eq!(
        phone.edit(strict.clone()),
        Ok(Outcome::Refused),
        "an older Mac: never queued"
    );
    assert!(phone.queue.is_empty());

    phone.merge("v2".into(), Some(with_protection()), &[]);
    assert_eq!(phone.edit(strict.clone()), Ok(Outcome::Applied));
    assert_eq!(phone.view().spaces[1].protection.strict, Choice::On);
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();
    assert_eq!(phone.outgoing().len(), 2);

    // Another Mac, not yet heard from: nothing goes past the first edit of
    // protection.
    phone.bind("mac_2");
    phone.queue.insert(
        0,
        QueuedOp {
            id: id(500),
            op: add(41, 1, Section::Pinned, "https://first.example/"),
        },
    );
    assert_eq!(
        phone
            .outgoing()
            .iter()
            .map(|queued| queued.id.as_str())
            .collect::<Vec<_>>(),
        [id(500).as_str()]
    );

    // A Mac that takes other options only: still held back.
    let mut size_only = library();
    size_only.protection_options = Some(vec!["round_page_size".into()]);
    phone.merge("v3".into(), Some(size_only), &[]);
    assert!(phone
        .outgoing()
        .iter()
        .all(|queued| !matches!(queued.op, Op::SpaceProtect { .. })));
}

#[test]
fn queued_protection_is_declined_when_the_mac_stops_advertising_it() {
    let mut phone = phone();
    phone.merge("v2".into(), Some(with_protection()), &[]);
    let strict = protect(2, "strict", Choice::Inherit, Choice::On);
    phone.edit(strict.clone()).unwrap();
    phone
        .edit(add(40, 2, Section::Essentials, "https://new.example/"))
        .unwrap();

    // The Mac went back to a build without protection.
    let report = phone.merge("v3".into(), Some(library()), &[]);
    assert_eq!(
        report
            .declined
            .iter()
            .map(|(queued, outcome)| (queued.op.clone(), *outcome))
            .collect::<Vec<_>>(),
        [(strict, Outcome::Refused)]
    );
    assert_eq!(phone.outgoing().len(), 1, "the rest still goes");
    assert!(phone.view().spaces[1].protection.is_default());
}

#[test]
fn an_older_phone_renames_a_room_and_the_mac_keeps_its_protection() {
    /// Today's `LibSpace`, as a phone without protection decodes it.
    #[derive(Debug, Serialize, Deserialize)]
    struct OldLibSpace {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "SpaceLook::is_default")]
        look: SpaceLook,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        login: Option<String>,
        #[serde(default)]
        essentials: Vec<LibItem>,
        #[serde(default)]
        pinned: Vec<LibItem>,
    }
    #[derive(Debug, Serialize, Deserialize)]
    struct OldLibrary {
        spaces: Vec<OldLibSpace>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        logins: Option<Vec<LibLoginSet>>,
        #[serde(default)]
        settings: LibrarySettings,
    }
    let mut mac = with_protection();
    let sent = serde_json::to_string(&mac).unwrap();
    let old: OldLibrary = serde_json::from_str(&sent).unwrap();
    assert_eq!(old.spaces[0].name, "Work");
    // Its own copy drops the field; it never sends the document back.
    let saved = serde_json::to_value(&old).unwrap();
    assert!(saved["spaces"][0].get("protection").is_none());

    let rename = Op::SpaceUpdate {
        id: old.spaces[0].id.clone(),
        name: Some(Change {
            from: old.spaces[0].name.clone(),
            to: "Bank".into(),
        }),
        look: None,
        login: None,
    };
    let wire = serde_json::to_string(&rename).unwrap();
    let received: Op = serde_json::from_str(&wire).unwrap();
    assert_eq!(run(&mut mac, &received), Outcome::Applied);
    assert_eq!(mac.spaces[0].name, "Bank");
    assert_eq!(mac.spaces[0].protection.strict, Choice::On, "kept");
}

#[test]
fn a_restored_room_comes_back_with_its_protection_where_the_mac_takes_it() {
    let mut lib = with_protection();
    lib.spaces[0].protection.cookie_banners = Choice::Off;
    let removed = apply(&mut lib, &Op::SpaceDelete { id: id(1) }, false, None)
        .removed
        .unwrap();
    let ops = removed.restore_ops();
    assert!(matches!(ops[0], Op::SpaceCreate { .. }));
    assert_eq!(
        ops[1..3],
        [
            protect(1, "strict", Choice::Inherit, Choice::On),
            protect(1, "cookie_banners", Choice::Inherit, Choice::Off),
        ]
    );
    for entry in [7, 8] {
        lib.trash.push(TrashEntry {
            id: entry,
            removed_at: 100,
            by: "iPad".into(),
            removed: removed.clone(),
        });
    }
    let mut takes = lib.clone();
    assert_eq!(
        run(&mut takes, &Op::TrashRestore { entry: 7 }),
        Outcome::Applied
    );
    let space = takes.space(&id(1)).unwrap();
    assert_eq!(space.protection.strict, Choice::On);
    assert_eq!(space.protection.cookie_banners, Choice::Off);

    // A Mac that no longer takes it gets the room back on the app's settings.
    lib.protection_options = None;
    assert_eq!(
        run(&mut lib, &Op::TrashRestore { entry: 8 }),
        Outcome::Applied
    );
    let space = lib.space(&id(1)).unwrap();
    assert!(space.protection.is_default());
    assert_eq!(urls(&space.essentials).len(), 2, "nothing else is lost");
}

//! Sign-in sets: which store a space's pages use, asking before a page
//! moves to other sign-ins, and erasing a set's store.

use super::*;
use crate::{JarChoice, SpaceCommand};
use zephium_core::ids::LoginSetId;
use zephium_core::logins::Jar;
use zephium_core::spaces::SpaceLook;
use zephium_ipc::{BrowsingDataCall, BrowsingDataError, BrowsingDataResponse, StoreAskKind};

fn browsed() -> (Shell, Arc<FakeEngine>, Screen, Arc<FakeStore>) {
    let store = Arc::new(FakeStore::default());
    let (mut shell, engine, screen) = setup_with(store.clone());
    shell.handle(Command::Bootstrap);
    (shell, engine, screen, store)
}

fn space_op(shell: &mut Shell, command: SpaceCommand) -> OperationDisposition {
    shell.handle_operation(Command::Space(Box::new(command)))
}

fn current(shell: &Shell) -> SpaceId {
    shell.windows.focused().unwrap().space
}

fn profile(shell: &Shell) -> ProfileId {
    shell.windows.focused().unwrap().profile
}

/// A new space, switched to, on `jar`.
fn create(shell: &mut Shell, name: &str, jar: JarChoice) -> SpaceId {
    let made = space_op(
        shell,
        SpaceCommand::Create {
            name: name.into(),
            look: SpaceLook::default(),
            jar,
        },
    );
    assert_ne!(made.outcome, OperationOutcome::Rejected);
    current(shell)
}

fn jar_of(shell: &Shell, space: SpaceId) -> Jar {
    shell.spaces.get(space).unwrap().jar
}

fn set_of(shell: &Shell, space: SpaceId) -> LoginSetId {
    jar_of(shell, space).set().expect("the space uses a set")
}

fn answer(shell: &mut Shell, screen: &Screen, accept: bool) -> OperationDisposition {
    let ask = last(screen).store_ask.expect("a question waits").ask;
    space_op(
        shell,
        SpaceCommand::Answer {
            ask: ask.parse().unwrap(),
            accept,
        },
    )
}

fn update(shell: &mut Shell, space: SpaceId, jar: JarChoice) -> OperationDisposition {
    let name = shell.spaces.get(space).unwrap().name.clone();
    space_op(
        shell,
        SpaceCommand::Update {
            id: space,
            name,
            look: SpaceLook::default(),
            jar,
        },
    )
}

#[test]
fn a_space_with_its_own_sign_ins_opens_its_pages_in_that_store() {
    let (mut shell, engine, screen, _store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let work = create(&mut shell, "Work", JarChoice::New("  Work  ".into()));
    let set = set_of(&shell, work);
    assert_eq!(shell.logins.get(set).unwrap().name, "Work");
    assert_eq!(jar_of(&shell, home), Jar::Main);

    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "mail.example");
    assert_eq!(shell.partition_of(page), Partition::Jar(me, set));
    assert!(engine
        .calls()
        .iter()
        .any(|call| call.starts_with(&format!("create {page} ")) && call.ends_with("[jar]")));

    let state = last(&screen);
    assert_eq!(state.spaces[1].login, Some(set.to_string()));
    assert_eq!(state.spaces[0].login, None);
    assert_eq!(state.login_sets.len(), 1);
    assert_eq!(state.login_sets[0].name, "Work");
    assert_eq!(state.login_sets[0].spaces, ["Work"]);

    // A set that is not this profile's falls back to the profile's own
    // store, and a space cannot be made on it.
    let stranger = LoginSetId::from(0xfeed << 64);
    assert_eq!(
        shell.partition_for(me, Jar::Set(stranger)),
        shell.partition_of_profile(me)
    );
    let refused = space_op(
        &mut shell,
        SpaceCommand::Create {
            name: "Nope".into(),
            look: SpaceLook::default(),
            jar: JarChoice::Set(stranger),
        },
    );
    assert_eq!(refused.outcome, OperationOutcome::Rejected);
}

#[test]
fn a_private_window_always_keeps_its_own_store() {
    let (shell, _engine, _screen, _store) = browsed();
    let me = profile(&shell);
    let private = ProfileId::from(0xdead);
    let mut shell = shell;
    assert!(shell.profiles.insert(zephium_core::profiles::Profile {
        id: private,
        name: "Private".into(),
        kind: ProfileKind::Incognito,
    }));
    let set = shell.create_login_set(me, "Work").unwrap();
    // A private profile can own no set; even one named for it is ignored.
    assert!(shell.create_login_set(private, "Work").is_none());
    assert_eq!(
        shell.partition_for(private, Jar::Set(set)),
        Partition::Ephemeral(private)
    );
}

#[test]
fn moving_a_tab_to_other_sign_ins_asks_first_and_reloads_only_after_yes() {
    let (mut shell, engine, screen, _store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "one.example");
    shell.handle(Command::Open);
    let second = active_id(&screen);
    navigate_and_commit(&mut shell, second, "two.example");
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);
    space_op(&mut shell, SpaceCommand::Switch(home));
    assert_eq!(active_id(&screen), second);

    // Asked, not moved.
    let asked = space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: second,
            space: work,
        },
    );
    assert_eq!(asked.outcome, OperationOutcome::NoOp);
    let question = last(&screen).store_ask.expect("the move asks first");
    assert_eq!(question.kind, StoreAskKind::Move);
    assert_eq!(question.tab, Some(second.to_string()));
    assert_eq!(question.space_name, "Work");
    assert!(matches!(
        shell.items.get(second).unwrap().placement,
        Placement::Space { space, .. } if space == home
    ));

    // No: nothing moves and the question goes.
    let no = answer(&mut shell, &screen, false);
    assert_eq!(no.outcome, OperationOutcome::NoOp);
    assert!(last(&screen).store_ask.is_none());
    assert_eq!(active_id(&screen), second);

    // Yes: the page moves and its view closes, to open in the set's store.
    space_op(&mut shell, SpaceCommand::MoveActive(work));
    let before = engine.calls().len();
    let yes = answer(&mut shell, &screen, true);
    assert_ne!(yes.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_none());
    assert!(matches!(
        shell.items.get(second).unwrap().placement,
        Placement::Space { space, .. } if space == work
    ));
    let closed = engine.calls()[before..]
        .iter()
        .any(|call| call == &format!("close {second}"));
    assert!(closed, "the view in the profile's own store closes");
    assert_eq!(shell.partition_of(second), Partition::Jar(me, set));

    let before = engine.calls().len();
    space_op(&mut shell, SpaceCommand::Switch(work));
    space_op(&mut shell, SpaceCommand::Switch(home));
    space_op(&mut shell, SpaceCommand::Switch(work));
    shell.handle(Command::Activate(second));
    let reopened = engine.calls()[before..]
        .iter()
        .any(|call| call == &format!("create {second} https://two.example/ [jar]"));
    assert!(reopened, "it opens again, at the same address, in the set");
}

#[test]
fn a_stale_answer_changes_nothing() {
    let (mut shell, _engine, screen, _store) = browsed();
    let home = current(&shell);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "one.example");
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    space_op(&mut shell, SpaceCommand::Switch(home));
    space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: page,
            space: work,
        },
    );
    let ask: u64 = last(&screen).store_ask.unwrap().ask.parse().unwrap();
    let stale = space_op(
        &mut shell,
        SpaceCommand::Answer {
            ask: ask + 1,
            accept: true,
        },
    );
    assert_eq!(stale.outcome, OperationOutcome::NoOp);
    assert!(last(&screen).store_ask.is_some(), "the real question stays");
    assert!(matches!(
        shell.items.get(page).unwrap().placement,
        Placement::Space { space, .. } if space == home
    ));
}

#[test]
fn a_tab_moves_at_once_between_spaces_of_the_same_sign_ins() {
    let (mut shell, engine, screen, _store) = browsed();
    let home = current(&shell);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "one.example");
    shell.handle(Command::Open);
    let other = active_id(&screen);
    navigate_and_commit(&mut shell, other, "two.example");
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);
    let team = create(&mut shell, "Team", JarChoice::Set(set));
    space_op(&mut shell, SpaceCommand::Switch(home));
    let plain = create(&mut shell, "Plain", JarChoice::Main);
    space_op(&mut shell, SpaceCommand::Switch(home));

    // Main to Main: no question, no reload.
    let before = engine.calls().len();
    let moved = space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: other,
            space: plain,
        },
    );
    assert_ne!(moved.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_none());
    assert!(!engine.calls()[before..].contains(&format!("close {other}")));

    // Set to the same set: none either.
    space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: page,
            space: work,
        },
    );
    answer(&mut shell, &screen, true);
    space_op(&mut shell, SpaceCommand::Switch(work));
    shell.handle(Command::Activate(page));
    let before = engine.calls().len();
    let moved = space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: page,
            space: team,
        },
    );
    assert_ne!(moved.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_none());
    assert!(!engine.calls()[before..].contains(&format!("close {page}")));
}

#[test]
fn changing_a_spaces_sign_ins_with_open_pages_asks_then_rebuilds_the_page_in_front() {
    let (mut shell, engine, screen, store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "one.example");

    let asked = update(&mut shell, home, JarChoice::New("Work".into()));
    assert_eq!(asked.outcome, OperationOutcome::NoOp);
    let question = last(&screen).store_ask.unwrap();
    assert_eq!(question.kind, StoreAskKind::Change);
    assert_eq!(jar_of(&shell, home), Jar::Main);
    assert!(shell.logins.is_empty(), "no set is made before a yes");

    let before = engine.calls().len();
    let yes = answer(&mut shell, &screen, true);
    assert_ne!(yes.outcome, OperationOutcome::Rejected);
    let set = set_of(&shell, home);
    let calls = engine.calls()[before..].to_vec();
    let close = calls
        .iter()
        .position(|call| call == &format!("close {page}"));
    let create = calls
        .iter()
        .position(|call| call == &format!("create {page} https://one.example/ [jar]"));
    assert!(
        matches!((close, create), (Some(close), Some(create)) if close < create),
        "{calls:?}"
    );
    assert_eq!(shell.partition_of(page), Partition::Jar(me, set));
    assert_eq!(active_id(&screen), page);
    let saved = store.saved.lock().unwrap().clone().unwrap();
    assert_eq!(saved.logins.len(), 1);
    assert!(saved.spaces.iter().any(|space| space.jar == Jar::Set(set)));
}

#[test]
fn a_set_in_use_is_not_deleted_and_a_deleted_set_has_its_store_erased() {
    let (mut shell, engine, screen, store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "one.example");
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);

    let refused = space_op(&mut shell, SpaceCommand::DeleteLoginSet(set));
    assert_eq!(refused.outcome, OperationOutcome::Rejected);
    assert!(shell.logins.get(set).is_some());

    // The new space's only page is a blank new tab: no view, no question.
    space_op(&mut shell, SpaceCommand::Switch(home));
    let back = update(&mut shell, work, JarChoice::Main);
    assert_ne!(back.outcome, OperationOutcome::Rejected);
    assert_eq!(jar_of(&shell, work), Jar::Main);
    assert_eq!(last(&screen).login_sets[0].spaces, Vec::<String>::new());

    let deleted = space_op(&mut shell, SpaceCommand::DeleteLoginSet(set));
    assert_ne!(deleted.outcome, OperationOutcome::Rejected);
    assert!(shell.logins.get(set).is_none());
    assert!(engine
        .calls()
        .contains(&format!("erase-login-set {me} {set}")));
    // Saved as a store still to erase until the engine proves it gone.
    shell.handle(Command::Persist);
    let saved = store.saved.lock().unwrap().clone().unwrap();
    assert_eq!(saved.erasing_logins.len(), 1);
    shell.handle(Command::LoginSetErased {
        set,
        verified: false,
    });
    assert_eq!(shell.erasing_logins.len(), 1);
    shell.handle(Command::LoginSetErased {
        set,
        verified: true,
    });
    assert!(shell.erasing_logins.is_empty());
}

#[test]
fn clearing_a_sets_sign_ins_reaches_only_that_store() {
    let (mut shell, engine, _screen, _store) = browsed();
    let me = profile(&shell);
    let set = shell.create_login_set(me, "Work").unwrap();
    let answer: Arc<Mutex<Option<BrowsingDataResponse>>> = Arc::new(Mutex::new(None));
    let call = |shell: &mut Shell, set: String| {
        let sink = answer.clone();
        shell.handle(Command::BrowsingDataCall {
            expected_profile: me,
            call: Box::new(BrowsingDataCall::ClearSignIns { set }),
            done: crate::api::BrowsingDataCompletion::new(move |response| {
                *sink.lock().unwrap() = Some(response);
            }),
        });
    };
    call(&mut shell, set.to_string());
    assert_eq!(
        answer.lock().unwrap().take(),
        Some(BrowsingDataResponse::Cleared)
    );
    let calls = engine.data_calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, Partition::Jar(me, set));
    assert!(matches!(
        calls[0].1,
        zephium_core::browsing_data::EngineDataCall::Clear {
            kinds: zephium_core::browsing_data::EngineDataKinds {
                history: false,
                site_data: true,
                cache: true,
            },
            since: None,
        }
    ));

    // An unknown set, or one that is not this profile's, is refused.
    call(&mut shell, LoginSetId::from(0xfeed << 64).to_string());
    assert_eq!(
        answer.lock().unwrap().take(),
        Some(BrowsingDataResponse::Error {
            error: BrowsingDataError::Invalid
        })
    );
    assert_eq!(engine.data_calls.lock().unwrap().len(), 1);
}

#[test]
fn deleting_a_profile_erases_its_sets_even_after_a_restart() {
    let store = Arc::new(FakeStore::default());
    store
        .authorize_outcomes
        .lock()
        .unwrap()
        .push_back(ProfileDeletionAuthorizeOutcome::Authorized);
    let (mut first, first_engine, _screen, _operations) = setup_with_operation_log(store.clone());
    first.handle(Command::Bootstrap);
    let profile = add_inactive_named_profile(&mut first, 26_000);
    let set = first.create_login_set(profile, "Work").unwrap();
    first_engine.push_erasure_outcomes([ProfileDataErasureOutcome::Failed]);
    first.handle(delete_operation("delete-with-sets", profile));
    assert!(first_engine
        .calls()
        .contains(&format!("erase-profile-login-set {profile} {set}")));
    let authorized = store.authorized_sessions.lock().unwrap()[0].1.clone();
    assert!(authorized.logins.is_empty());
    assert_eq!(
        authorized.erasing_logins,
        [session::ErasingLoginSet { id: set, profile }]
    );
    drop(first);

    store
        .finalize_outcomes
        .lock()
        .unwrap()
        .push_back(ProfileDeletionFinalizeOutcome::Completed);
    let (mut restarted, engine, _screen) = setup_with(store.clone());
    engine.push_erasure_outcomes([ProfileDataErasureOutcome::Verified]);
    restarted.handle(Command::Bootstrap);
    assert!(engine
        .calls()
        .contains(&format!("erase-profile-login-set {profile} {set}")));
    assert!(restarted.profile_deletion.states.is_empty());
    assert!(restarted.erasing_logins.is_empty());
}

/// Sends one browsing data call for `profile` and returns its answer.
fn data_call(
    shell: &mut Shell,
    profile: ProfileId,
    call: BrowsingDataCall,
) -> BrowsingDataResponse {
    let answer: Arc<Mutex<Option<BrowsingDataResponse>>> = Arc::new(Mutex::new(None));
    let sink = answer.clone();
    shell.handle(Command::BrowsingDataCall {
        expected_profile: profile,
        call: Box::new(call),
        done: crate::api::BrowsingDataCompletion::new(move |response| {
            *sink.lock().unwrap() = Some(response);
        }),
    });
    let answered = answer.lock().unwrap().take();
    answered.expect("every browsing data call is answered")
}

/// The stores the engine was asked about since the last call, in order.
fn data_stores(engine: &FakeEngine) -> Vec<Partition> {
    std::mem::take(&mut *engine.data_calls.lock().unwrap())
        .into_iter()
        .map(|(partition, _)| partition)
        .collect()
}

#[test]
fn clearing_data_reaches_every_store_and_a_pages_command_only_its_own() {
    let (mut shell, engine, screen, _store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);
    let mail = active_id(&screen);
    navigate_and_commit(&mut shell, mail, "mail.example");
    let main = shell.partition_of_profile(me);
    let jar = Partition::Jar(me, set);
    data_stores(&engine);

    // Clearing cookies and the cache leaves nothing in any store of the
    // profile: deleting means gone.
    let cleared = data_call(
        &mut shell,
        me,
        BrowsingDataCall::Clear {
            range: zephium_ipc::BrowsingDataRange::Everything,
            history: false,
            cookies: true,
            cache: true,
            downloads: false,
        },
    );
    assert_eq!(cleared, BrowsingDataResponse::Cleared);
    assert_eq!(data_stores(&engine), [main, jar]);

    // Forgetting a listed site forgets it in each store.
    let forgot = data_call(
        &mut shell,
        me,
        BrowsingDataCall::ForgetSite {
            site: "mail.example".into(),
        },
    );
    assert_eq!(forgot, BrowsingDataResponse::Cleared);
    assert_eq!(data_stores(&engine), [main, jar]);

    // A command on a page reaches only the store that page uses: clearing
    // mail.example on a Work page never signs the profile's own sign-ins
    // out of it.
    let page = |tab: ItemId| BrowsingDataCall::ForgetPage {
        origin: "https://mail.example".into(),
        tab: tab.to_string(),
    };
    assert_eq!(
        data_call(&mut shell, me, page(mail)),
        BrowsingDataResponse::Cleared
    );
    assert_eq!(data_stores(&engine), [jar]);
    space_op(&mut shell, SpaceCommand::Switch(home));
    let own = active_id(&screen);
    navigate_and_commit(&mut shell, own, "mail.example");
    assert_eq!(
        data_call(&mut shell, me, page(own)),
        BrowsingDataResponse::Cleared
    );
    assert_eq!(data_stores(&engine), [main]);

    // A page the person cannot see, or no page at all, is refused.
    for tab in [mail.to_string(), ItemId::from(0xdead).to_string()] {
        assert_eq!(
            data_call(
                &mut shell,
                me,
                BrowsingDataCall::ForgetPage {
                    origin: "https://mail.example".into(),
                    tab,
                },
            ),
            BrowsingDataResponse::Error {
                error: BrowsingDataError::Invalid
            }
        );
    }
    assert!(data_stores(&engine).is_empty());
}

#[test]
fn the_site_list_shows_every_stores_sites_once() {
    use zephium_core::browsing_data::{EngineDataFailure, EngineDataReply, EngineSite};
    let (mut shell, engine, _screen, _store) = browsed();
    let me = profile(&shell);
    let set = shell.create_login_set(me, "Work").unwrap();
    let main = shell.partition_of_profile(me);
    let jar = Partition::Jar(me, set);
    let host = |name: &str, cookies: bool, storage: bool| EngineSite {
        name: name.into(),
        cookies,
        storage,
    };
    let view = |site: &str, cookies: bool, storage: bool| zephium_ipc::SiteDataView {
        site: site.into(),
        cookies,
        storage,
    };
    *engine.data_replies.lock().unwrap() = vec![
        (
            main,
            EngineDataReply::Sites {
                sites: vec![host("www.example.com", true, false)],
                partial: false,
            },
        ),
        (
            jar,
            EngineDataReply::Sites {
                sites: vec![
                    host("example.com", false, true),
                    host("other.org", true, false),
                ],
                partial: false,
            },
        ),
    ];
    assert_eq!(
        data_call(&mut shell, me, BrowsingDataCall::Sites),
        BrowsingDataResponse::Sites {
            sites: vec![
                view("example.com", true, true),
                view("other.org", true, false)
            ],
            partial: false,
        }
    );
    assert_eq!(data_stores(&engine), [main, jar]);

    // A store that cannot answer leaves the list partial, not empty.
    engine.data_replies.lock().unwrap()[1].1 = EngineDataReply::Failed(EngineDataFailure::Failed);
    assert_eq!(
        data_call(&mut shell, me, BrowsingDataCall::Sites),
        BrowsingDataResponse::Sites {
            sites: vec![view("example.com", true, false)],
            partial: true,
        }
    );
}

#[test]
fn a_selection_moving_to_other_sign_ins_is_asked_once_and_moves_together() {
    let (mut shell, engine, screen, _store) = browsed();
    let me = profile(&shell);
    let home = current(&shell);
    let mut tabs = Vec::new();
    for (at, site) in ["one.example", "two.example", "three.example"]
        .into_iter()
        .enumerate()
    {
        if at > 0 {
            shell.handle(Command::Open);
        }
        let tab = active_id(&screen);
        navigate_and_commit(&mut shell, tab, site);
        tabs.push(tab);
    }
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);
    space_op(&mut shell, SpaceCommand::Switch(home));

    let asked = space_op(
        &mut shell,
        SpaceCommand::MoveTabs {
            tabs: tabs.clone(),
            space: work,
        },
    );
    assert_eq!(asked.outcome, OperationOutcome::NoOp);
    let question = last(&screen)
        .store_ask
        .expect("one question for the selection");
    assert_eq!(question.kind, StoreAskKind::Move);
    assert_eq!(question.pages, 3);
    assert_eq!(question.tab, Some(tabs[0].to_string()));
    for tab in &tabs {
        assert!(matches!(
            shell.items.get(*tab).unwrap().placement,
            Placement::Space { space, .. } if space == home
        ));
    }

    let before = engine.calls().len();
    let yes = answer(&mut shell, &screen, true);
    assert_ne!(yes.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_none());
    for tab in &tabs {
        assert!(
            matches!(
                shell.items.get(*tab).unwrap().placement,
                Placement::Space { space, .. } if space == work
            ),
            "every selected tab moves"
        );
        assert_eq!(shell.partition_of(*tab), Partition::Jar(me, set));
    }
    let calls = engine.calls()[before..].to_vec();
    let shown = tabs[2];
    assert!(calls.contains(&format!("close {shown}")), "{calls:?}");

    // Tabs of the same sign-ins move together at once, with no question.
    let team = create(&mut shell, "Team", JarChoice::Set(set));
    space_op(&mut shell, SpaceCommand::Switch(work));
    let moved = space_op(
        &mut shell,
        SpaceCommand::MoveTabs {
            tabs: tabs.clone(),
            space: team,
        },
    );
    assert_ne!(moved.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_none());
    assert!(tabs.iter().all(|tab| matches!(
        shell.items.get(*tab).unwrap().placement,
        Placement::Space { space, .. } if space == team
    )));
}

#[test]
fn a_move_question_counts_only_pages_that_reload_and_a_yes_tells_what_it_left() {
    let (mut shell, _engine, screen, _store) = browsed();
    let home = current(&shell);
    let mut tabs = Vec::new();
    for (at, site) in ["one.example", "two.example", "three.example"]
        .into_iter()
        .enumerate()
    {
        if at > 0 {
            shell.handle(Command::Open);
        }
        let tab = active_id(&screen);
        navigate_and_commit(&mut shell, tab, site);
        tabs.push(tab);
    }
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    space_op(&mut shell, SpaceCommand::Switch(home));
    space_op(
        &mut shell,
        SpaceCommand::MoveTabs {
            tabs: tabs.clone(),
            space: work,
        },
    );
    assert_eq!(last(&screen).store_ask.expect("asked").pages, 3);

    // One page closes while the question waits: two would reload.
    shell.handle(Command::Close(tabs[1]));
    let question = last(&screen).store_ask.expect("still asked");
    assert_eq!(question.pages, 2);

    let told: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = told.clone();
    shell.emit = Box::new(move |projection| {
        if let Projection::UiCommand(command) = projection {
            sink.lock().unwrap().push(command);
        }
    });
    let yes = space_op(
        &mut shell,
        SpaceCommand::Answer {
            ask: question.ask.parse().unwrap(),
            accept: true,
        },
    );
    assert_ne!(yes.outcome, OperationOutcome::Rejected);
    assert_eq!(told.lock().unwrap().as_slice(), ["tabs.unmoved=1"]);
}

#[test]
fn a_sets_scriptlets_are_prepared_before_its_first_page_as_mains_are() {
    let (mut shell, engine, _screen, store) = browsed();
    let me = profile(&shell);
    let prepared = |engine: &FakeEngine| {
        engine
            .calls()
            .iter()
            .filter(|call| **call == format!("prepare-profile jar {me}"))
            .count()
    };
    // A new set is made ready at once, before any page opens in it.
    let before = prepared(&engine);
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    assert_eq!(prepared(&engine), before + 1);
    let set = set_of(&shell, work);

    // After a restart its context is made with the profile's own, before
    // the startup hold lets any page open.
    shell.persist();
    drop(shell);
    let (mut restarted, engine, _screen) = setup_with(store);
    restarted.handle(Command::Bootstrap);
    assert!(restarted.logins.get(set).is_some());
    let calls = engine.calls();
    let own = calls
        .iter()
        .position(|call| call.starts_with("prepare-profile ") && !call.contains(" jar "));
    let jar = calls
        .iter()
        .position(|call| *call == format!("prepare-profile jar {me}"));
    assert!(own.is_some() && jar.is_some(), "{calls:?}");
    let first_view = calls.iter().position(|call| call.starts_with("create "));
    assert!(first_view.is_none_or(|view| jar < Some(view)), "{calls:?}");
}

#[test]
fn a_new_sets_first_page_waits_for_its_scriptlets_but_never_for_good() {
    let (mut shell, engine, screen, _store) = browsed();
    let queue = crate::actor::CommandQueue::new();
    shell.self_queue = Some(queue.clone());
    engine
        .announces_login_sets
        .store(true, std::sync::atomic::Ordering::Release);
    let me = profile(&shell);
    let opened = |engine: &FakeEngine, page: ItemId| {
        engine
            .calls()
            .iter()
            .any(|call| call.starts_with(&format!("create {page} ")) && call.ends_with("[jar]"))
    };
    let deadline = |queue: &crate::actor::CommandQueue, set: LoginSetId| {
        queue
            .inner
            .timer_state
            .lock()
            .unwrap()
            .login_set_deadlines
            .get(&set)
            .map(|(_, token)| *token)
    };

    // A set made now: its first page waits until the engine says the set's
    // scriptlet program is in place, as a profile's first pages wait for
    // its policy.
    let work = create(&mut shell, "Work", JarChoice::New("Work".into()));
    let set = set_of(&shell, work);
    assert!(deadline(&queue, set).is_some(), "the wait is bounded");
    let page = active_id(&screen);
    shell.handle(Command::Navigate {
        id: page,
        input: "mail.example".into(),
    });
    assert!(!opened(&engine, page), "{:?}", engine.calls());
    // Another profile's word, or another set's, opens nothing.
    shell.handle(Command::Engine(EngineEvent::LoginSetPrepared {
        profile: ProfileId::from(0xbad),
        set,
    }));
    assert!(!opened(&engine, page));
    shell.handle(Command::Engine(EngineEvent::LoginSetPrepared {
        profile: me,
        set,
    }));
    assert!(opened(&engine, page), "{:?}", engine.calls());
    assert_eq!(
        deadline(&queue, set),
        None,
        "the deadline went with the wait"
    );

    // A set whose program never comes: past the deadline its page opens
    // all the same, without it. An older deadline ends nothing.
    let home = create(&mut shell, "Home", JarChoice::New("Home".into()));
    let other = set_of(&shell, home);
    let token = deadline(&queue, other).expect("the wait is bounded");
    let late = active_id(&screen);
    shell.handle(Command::Navigate {
        id: late,
        input: "bank.example".into(),
    });
    assert!(!opened(&engine, late));
    shell.handle(Command::LoginSetPreparedDeadline {
        set: other,
        token: token.wrapping_sub(1),
    });
    assert!(!opened(&engine, late));
    shell.handle(Command::LoginSetPreparedDeadline { set: other, token });
    assert!(opened(&engine, late), "{:?}", engine.calls());
}

#[test]
fn a_late_yes_changes_only_the_sign_ins_never_a_later_name() {
    let (mut shell, _engine, screen, _store) = browsed();
    let home = current(&shell);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "one.example");
    let rename = |shell: &mut Shell, name: &str, jar: JarChoice| {
        space_op(
            shell,
            SpaceCommand::Update {
                id: home,
                name: name.into(),
                look: SpaceLook::default(),
                jar,
            },
        )
    };

    // A new name with new sign-ins: the name applies now, the sign-ins wait.
    let asked = rename(&mut shell, "Renamed", JarChoice::New("Work".into()));
    assert_ne!(asked.outcome, OperationOutcome::Rejected);
    assert!(last(&screen).store_ask.is_some());
    assert_eq!(shell.spaces.get(home).unwrap().name, "Renamed");
    assert_eq!(jar_of(&shell, home), Jar::Main);

    // Renamed again while the question waits; the yes keeps that name.
    rename(&mut shell, "Later", JarChoice::Main);
    assert_eq!(shell.spaces.get(home).unwrap().name, "Later");
    let yes = answer(&mut shell, &screen, true);
    assert_ne!(yes.outcome, OperationOutcome::Rejected);
    assert_eq!(shell.spaces.get(home).unwrap().name, "Later");
    assert!(jar_of(&shell, home).set().is_some());
}

#[test]
fn without_set_stores_no_set_is_offered_or_taken() {
    let (mut shell, engine, screen, _store) = browsed();
    engine
        .no_login_set_stores
        .store(true, std::sync::atomic::Ordering::Release);
    let me = profile(&shell);
    let home = current(&shell);
    for refused in [
        space_op(
            &mut shell,
            SpaceCommand::Create {
                name: "Work".into(),
                look: SpaceLook::default(),
                jar: JarChoice::New("Work".into()),
            },
        ),
        space_op(
            &mut shell,
            SpaceCommand::CreateLoginSet {
                name: "Work".into(),
            },
        ),
        update(&mut shell, home, JarChoice::New("Work".into())),
    ] {
        assert_eq!(refused.outcome, OperationOutcome::Rejected);
    }
    assert!(shell.logins.is_empty());
    assert!(shell.create_login_set(me, "Work").is_none());
    assert_eq!(jar_of(&shell, home), Jar::Main);
    shell.project_items();
    assert!(!last(&screen).login_sets_available);
    // A clear reaches the one store there is.
    let cleared = data_call(
        &mut shell,
        me,
        BrowsingDataCall::Clear {
            range: zephium_ipc::BrowsingDataRange::Everything,
            history: false,
            cookies: true,
            cache: false,
            downloads: false,
        },
    );
    assert_eq!(cleared, BrowsingDataResponse::Cleared);
    assert_eq!(data_stores(&engine), [shell.partition_of_profile(me)]);
}

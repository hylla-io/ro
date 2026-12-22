use super::*;
use crate::SpaceCommand;
use ro_core::preferences::{ROUND_PAGE_SIZE_KEY, STRICT_KEY};
use ro_core::protection::{Choice, EffectiveProtection, ProtectionOption};
use ro_core::spaces::SpaceLook;
use ro_ipc::{ProtectionChoiceView, ProtectionOptionView, RoomProtectionRowView};

const STRICT: EffectiveProtection = EffectiveProtection {
    round_page_size: false,
    strict: true,
    tracking_codes: true,
    cookie_banners: true,
    referrer_cut: true,
    gpc_forced: true,
    https_warning: true,
};

const ROUNDED: EffectiveProtection = EffectiveProtection {
    round_page_size: true,
    strict: false,
    tracking_codes: false,
    cookie_banners: false,
    referrer_cut: false,
    gpc_forced: false,
    https_warning: false,
};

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

/// A new room, shown, with one page open in it.
fn room(shell: &mut Shell, screen: &Screen, name: &str, site: &str) -> (SpaceId, ItemId) {
    let made = space_op(
        shell,
        SpaceCommand::Create {
            name: name.into(),
            look: SpaceLook::default(),
            jar: crate::JarChoice::Main,
        },
    );
    assert_ne!(made.outcome, OperationOutcome::Rejected);
    let tab = active_id(screen);
    navigate_and_commit(shell, tab, site);
    (current(shell), tab)
}

fn protect(
    shell: &mut Shell,
    id: SpaceId,
    option: ProtectionOption,
    choice: Choice,
) -> OperationDisposition {
    space_op(shell, SpaceCommand::SetProtection { id, option, choice })
}

fn sent(engine: &FakeEngine) -> Vec<(ItemId, EffectiveProtection)> {
    engine.set_protection.lock().unwrap().clone()
}

fn rows(screen: &Screen, space: SpaceId) -> Vec<RoomProtectionRowView> {
    last(screen)
        .spaces
        .into_iter()
        .find(|view| view.id == space.to_string())
        .expect("the room is projected")
        .protection
}

fn row(screen: &Screen, space: SpaceId, option: ProtectionOptionView) -> RoomProtectionRowView {
    rows(screen, space)
        .into_iter()
        .find(|row| row.option == option)
        .expect("every option has a row")
}

#[test]
fn a_rooms_choice_is_projected_kept_and_reaches_only_its_pages_without_a_reload() {
    let (mut shell, engine, screen, store) = browsed();
    let home = current(&shell);
    let home_tab = active_id(&screen);
    navigate_and_commit(&mut shell, home_tab, "bank.example");
    let (_other, other_tab) = room(&mut shell, &screen, "Other", "news.example");
    let live = shell.items.view_ids();
    assert!(live.contains(&home_tab) && live.contains(&other_tab));
    assert!(
        row(&screen, home, ProtectionOptionView::Strict).choice == ProtectionChoiceView::Inherit
    );

    let calls = engine.calls().len();
    let before = sent(&engine).len();
    let done = protect(&mut shell, home, ProtectionOption::Strict, Choice::On);
    assert_eq!(done.outcome, OperationOutcome::Applied);
    assert_eq!(sent(&engine)[before..], [(home_tab, STRICT)]);
    let after: Vec<String> = engine.calls()[calls..].to_vec();
    assert!(
        after.iter().all(|call| !call.starts_with("reload")
            && !call.starts_with("create")
            && !call.starts_with("close")),
        "nothing reloads or is rebuilt: {after:?}"
    );

    let strict = row(&screen, home, ProtectionOptionView::Strict);
    assert_eq!(
        (strict.choice, strict.on, strict.forced_by_strict),
        (ProtectionChoiceView::On, true, false)
    );
    let codes = row(&screen, home, ProtectionOptionView::TrackingCodes);
    assert_eq!(
        (
            codes.choice,
            codes.app_default,
            codes.on,
            codes.forced_by_strict
        ),
        (ProtectionChoiceView::Inherit, false, true, true)
    );
    let size = row(&screen, home, ProtectionOptionView::RoundPageSize);
    assert!(!size.on && !size.forced_by_strict);
    assert!(last(&screen).protection_available);

    // The same choice again changes and sends nothing.
    let again = protect(&mut shell, home, ProtectionOption::Strict, Choice::On);
    assert_eq!(again.outcome, OperationOutcome::NoOp);
    assert_eq!(sent(&engine).len(), before + 1);

    shell.persist();
    let saved = store.saved.lock().unwrap().clone().unwrap();
    let kept = saved.spaces.iter().find(|space| space.id == home).unwrap();
    assert_eq!(kept.protection.strict, Choice::On);
    let other = saved.spaces.iter().find(|space| space.id != home).unwrap();
    assert!(other.protection.is_default());

    // A page opened in the room later is built with it.
    space_op(&mut shell, SpaceCommand::Switch(home));
    shell.handle(Command::Open);
    let fresh = active_id(&screen);
    navigate_and_commit(&mut shell, fresh, "pay.example");
    let built = engine.created_protection.lock().unwrap().clone();
    assert_eq!(
        built.iter().rev().find(|(id, _)| *id == fresh),
        Some(&(fresh, STRICT))
    );
}

#[test]
fn an_app_setting_reaches_only_the_rooms_that_use_it() {
    let (mut shell, engine, screen, _store) = browsed();
    let home = current(&shell);
    let home_tab = active_id(&screen);
    navigate_and_commit(&mut shell, home_tab, "home.example");
    let (bank, bank_tab) = room(&mut shell, &screen, "Bank", "bank.example");
    assert_eq!(
        protect(&mut shell, bank, ProtectionOption::Strict, Choice::Off).outcome,
        OperationOutcome::Applied
    );

    let before = sent(&engine).len();
    shell.operation_set_app_setting(STRICT_KEY.into(), "true".into());
    assert_eq!(sent(&engine)[before..], [(home_tab, STRICT)]);
    for space in [home, bank] {
        assert!(row(&screen, space, ProtectionOptionView::Strict).app_default);
    }
    assert!(row(&screen, home, ProtectionOptionView::Strict).on);
    assert!(!row(&screen, bank, ProtectionOptionView::Strict).on);

    // A default both rooms use reaches both.
    let before = sent(&engine).len();
    shell.operation_set_app_setting(ROUND_PAGE_SIZE_KEY.into(), "true".into());
    let mut got = sent(&engine)[before..].to_vec();
    got.sort_by_key(|(id, _)| *id);
    let mut want = vec![
        (
            home_tab,
            EffectiveProtection {
                round_page_size: true,
                ..STRICT
            },
        ),
        (bank_tab, ROUNDED),
    ];
    want.sort_by_key(|(id, _)| *id);
    assert_eq!(got, want);

    // Storing the same value again sends nothing.
    let before = sent(&engine).len();
    shell.operation_set_app_setting(ROUND_PAGE_SIZE_KEY.into(), "true".into());
    assert_eq!(sent(&engine).len(), before);
}

#[test]
fn a_page_moved_to_another_room_takes_that_rooms_protection() {
    let (mut shell, engine, screen, _store) = browsed();
    let home = current(&shell);
    let (bank, _bank_tab) = room(&mut shell, &screen, "Bank", "bank.example");
    protect(
        &mut shell,
        bank,
        ProtectionOption::RoundPageSize,
        Choice::On,
    );
    space_op(&mut shell, SpaceCommand::Switch(home));
    shell.handle(Command::Open);
    let page = active_id(&screen);
    navigate_and_commit(&mut shell, page, "shop.example");
    shell.handle(Command::Open);
    navigate_and_commit(&mut shell, active_id(&screen), "other.example");

    let calls = engine.calls().len();
    let before = sent(&engine).len();
    let moved = space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: page,
            space: bank,
        },
    );
    assert_ne!(moved.outcome, OperationOutcome::Rejected);
    assert_eq!(sent(&engine)[before..], [(page, ROUNDED)]);
    // Both rooms keep Main sign-ins: the page itself is not rebuilt.
    assert!(!engine.calls()[calls..]
        .iter()
        .any(|call| call.starts_with(&format!("create {page}"))));
}

#[test]
fn the_reload_button_reloads_only_that_rooms_pages() {
    let (mut shell, engine, screen, _store) = browsed();
    let home = current(&shell);
    let home_tab = active_id(&screen);
    navigate_and_commit(&mut shell, home_tab, "home.example");
    let (bank, bank_tab) = room(&mut shell, &screen, "Bank", "bank.example");
    let calls = engine.calls().len();
    let reloaded = space_op(&mut shell, SpaceCommand::ReloadPages(bank));
    assert_ne!(reloaded.outcome, OperationOutcome::Rejected);
    let reloads: Vec<String> = engine.calls()[calls..]
        .iter()
        .filter(|call| call.starts_with("reload"))
        .cloned()
        .collect();
    assert_eq!(reloads, [format!("reload {bank_tab}")]);
    assert!(!reloads.contains(&format!("reload {home_tab}")));
    let _ = home;

    let foreign = space_op(&mut shell, SpaceCommand::ReloadPages(SpaceId::from(999)));
    assert_eq!(foreign.reason, OperationReason::InvalidScope);
    let unknown = protect(
        &mut shell,
        SpaceId::from(999),
        ProtectionOption::Strict,
        Choice::On,
    );
    assert_eq!(unknown.outcome, OperationOutcome::Rejected);
    assert_eq!(unknown.reason, OperationReason::InvalidScope);
}

#[test]
fn a_platform_without_room_protection_offers_and_takes_none() {
    let (mut shell, engine, screen, _store) = browsed();
    engine
        .no_room_protection
        .store(true, std::sync::atomic::Ordering::Release);
    let (bank, _tab) = room(&mut shell, &screen, "Bank", "bank.example");
    let state = last(&screen);
    assert!(!state.protection_available);
    assert!(state.spaces.iter().all(|space| space.protection.is_empty()));
    let refused = protect(&mut shell, bank, ProtectionOption::Strict, Choice::On);
    assert_eq!(refused.outcome, OperationOutcome::Rejected);
    assert!(shell.spaces.get(bank).unwrap().protection.is_default());
}

fn rounded_size(screen: &Screen, id: ItemId) -> Option<ro_ipc::PageSizeView> {
    last(screen)
        .tabs
        .into_iter()
        .find(|tab| tab.id == id.to_string())
        .and_then(|tab| tab.rounded_size)
}

#[test]
fn the_size_a_page_is_rounded_to_reaches_its_site_info_until_it_shows_whole_again() {
    let (mut shell, _engine, screen, _store) = browsed();
    let tab = active_id(&screen);
    navigate_and_commit(&mut shell, tab, "shop.example");
    assert_eq!(rounded_size(&screen, tab), None);

    let rounded = |size| Command::Engine(EngineEvent::PageSizeRounded { id: tab, size });
    shell.handle(rounded(Some((1400, 1000))));
    assert_eq!(
        rounded_size(&screen, tab),
        Some(ro_ipc::PageSizeView {
            width: 1400,
            height: 1000
        })
    );
    shell.handle(rounded(Some((1200, 900))));
    assert_eq!(
        rounded_size(&screen, tab).map(|size| (size.width, size.height)),
        Some((1200, 900))
    );
    shell.handle(rounded(None));
    assert_eq!(rounded_size(&screen, tab), None);

    // A page the shell does not know keeps nothing.
    let stranger = ItemId::from(987_654_321);
    shell.handle(Command::Engine(EngineEvent::PageSizeRounded {
        id: stranger,
        size: Some((800, 600)),
    }));
    assert!(shell.rounded_size_view(stranger).is_none());

    // A closed page's size is forgotten with it.
    shell.handle(rounded(Some((1400, 1000))));
    shell.handle(Command::Close(tab));
    shell.project_items();
    assert!(shell.rounded_size_view(tab).is_none());
}

#[test]
fn work_keeps_its_page_whole_and_browse_rounds_again() {
    let (mut shell, engine, screen, _store) = browsed();
    let tab = active_id(&screen);
    navigate_and_commit(&mut shell, tab, "work-rounded.example");
    let window = shell.windows.focused().unwrap().id;
    let held = |engine: &FakeEngine| engine.held_rounding.lock().unwrap().clone();
    assert_eq!(
        held(&engine),
        [(window, false)],
        "sent once, then only a change"
    );

    shell.handle_operation(Command::ShowBrowserPage(Some(crate::BrowserPage::Work)));
    assert_eq!(shell.active_browser_page(), Some(crate::BrowserPage::Work));
    assert_eq!(held(&engine).last(), Some(&(window, true)));
    let sent = held(&engine).len();
    let _ = shell.relayout();
    assert_eq!(
        held(&engine).len(),
        sent,
        "an unchanged hold is not sent again"
    );

    shell.handle_operation(Command::ShowBrowserPage(None));
    assert_eq!(held(&engine).last(), Some(&(window, false)));
}

#[test]
fn a_strict_room_opens_the_address_without_tracking_codes_with_the_app_setting_off() {
    let (mut shell, engine, screen, _store) = browsed();
    let home_tab = active_id(&screen);
    navigate_and_commit(&mut shell, home_tab, "home.example");
    let (bank, bank_tab) = room(&mut shell, &screen, "Bank", "news.example");
    assert_eq!(
        protect(&mut shell, bank, ProtectionOption::Strict, Choice::On).outcome,
        OperationOutcome::Applied
    );
    // The app's own setting is off (its default): only the strict room's
    // page gets the clean address; the other opens it as it was.
    let (clean, original) = (
        "https://shop.example/p?k=v",
        "https://shop.example/p?k=v&utm_source=news",
    );
    for (tab, want) in [
        (bank_tab, format!("navigate {bank_tab} {clean}")),
        (
            home_tab,
            format!("allow-tracking-codes {home_tab} {original}"),
        ),
    ] {
        let from = engine.calls().len();
        shell.handle(Command::Engine(EngineEvent::TrackingCodesRemoved {
            id: tab,
            url: clean.into(),
            original: original.into(),
        }));
        let opened: Vec<String> = engine.calls()[from..]
            .iter()
            .filter(|call| {
                call.starts_with(&format!("navigate {tab} "))
                    || call.starts_with(&format!("allow-tracking-codes {tab} "))
            })
            .cloned()
            .collect();
        assert_eq!(opened.first(), Some(&want), "{opened:?}");
    }
}

#[test]
fn each_page_names_the_room_whose_choices_it_follows() {
    let (mut shell, _engine, screen, _store) = browsed();
    let room_of = |screen: &Screen, id: ItemId| {
        last(screen)
            .tabs
            .into_iter()
            .find(|tab| tab.id == id.to_string())
            .and_then(|tab| tab.room)
    };
    let first = current(&shell);
    let home = active_id(&screen);
    navigate_and_commit(&mut shell, home, "news.example");
    assert_eq!(room_of(&screen, home), Some(first.to_string()));
    let (bank, tab) = room(&mut shell, &screen, "Bank", "bank.example");
    assert_ne!(bank, first);
    assert_eq!(room_of(&screen, tab), Some(bank.to_string()));
    assert_eq!(shell.room_view(home), Some(first.to_string()));
    // A page the shell does not know is in no room.
    assert_eq!(shell.room_view(ItemId::from(987_654_321)), None);
}

fn rooms_told(engine: &FakeEngine) -> Vec<(ItemId, Option<SpaceId>)> {
    engine.set_room.lock().unwrap().clone()
}

#[test]
fn each_page_is_told_its_room_once_and_again_when_it_moves() {
    let (mut shell, engine, screen, _store) = browsed();
    let home = current(&shell);
    let home_tab = active_id(&screen);
    navigate_and_commit(&mut shell, home_tab, "shop.example");
    let (other, other_tab) = room(&mut shell, &screen, "Other", "news.example");
    let told = rooms_told(&engine);
    assert!(told.contains(&(home_tab, Some(home))), "{told:?}");
    assert!(told.contains(&(other_tab, Some(other))), "{told:?}");
    for tab in [home_tab, other_tab] {
        assert_eq!(told.iter().filter(|(id, _)| *id == tab).count(), 1);
    }

    // Nothing changed: nothing is sent again.
    shell.reconcile_view_protection();
    assert_eq!(rooms_told(&engine).len(), told.len());

    // The page moves to the other room and is told so, once.
    space_op(&mut shell, SpaceCommand::Switch(home));
    let moved = space_op(
        &mut shell,
        SpaceCommand::MoveTab {
            tab: home_tab,
            space: other,
        },
    );
    assert_ne!(moved.outcome, OperationOutcome::Rejected);
    let after = rooms_told(&engine);
    assert_eq!(after[told.len()..], [(home_tab, Some(other))]);
}

#[test]
fn fill_address_asks_the_engine_only_for_the_loaded_page_in_front() {
    let (mut shell, engine, screen, _store) = browsed();
    let page = active_id(&screen);
    let asked = |engine: &FakeEngine| -> Vec<String> {
        engine
            .calls()
            .into_iter()
            .filter(|call| call.starts_with("fill-address "))
            .collect()
    };
    let run = |shell: &mut Shell| shell.handle_operation(Command::Run("page.fillAddress".into()));
    assert_eq!(run(&mut shell).outcome, OperationOutcome::NoOp);
    navigate_and_commit(&mut shell, page, "shop.example");
    assert_eq!(run(&mut shell).outcome, OperationOutcome::Deferred);
    assert_eq!(asked(&engine), [format!("fill-address {page}")]);
    shell.handle_operation(Command::ShowBrowserPage(Some(crate::BrowserPage::Settings)));
    assert_eq!(run(&mut shell).outcome, OperationOutcome::NoOp);
    assert_eq!(asked(&engine).len(), 1);
}

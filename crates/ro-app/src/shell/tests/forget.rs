//! Forget on quit on the Mac: the record, the marks, the wipes at launch
//! and at quit, and the stores they never reach.

use super::*;
use crate::{JarChoice, SpaceCommand};
use ro_core::browsing_data::{EngineDataCall, EngineDataReply};
use ro_core::forget::{ForgetRecord, StoreKey};
use ro_core::logins::Jar;
use ro_core::protection::{Choice, ProtectionOption};
use ro_core::spaces::SpaceLook;
use ro_ipc::{ProtectionChoiceView, ProtectionOptionView, RoomProtectionRowView};

fn browsed(store: Arc<FakeStore>) -> (Shell, Arc<FakeEngine>, Screen) {
    let (mut shell, engine, screen) = setup_with(store);
    shell.handle(Command::Bootstrap);
    (shell, engine, screen)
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

/// A new room on `jar`, shown, with one page open in it.
fn room(shell: &mut Shell, screen: &Screen, name: &str, jar: JarChoice) -> (SpaceId, ItemId) {
    let made = space_op(
        shell,
        SpaceCommand::Create {
            name: name.into(),
            look: SpaceLook::default(),
            jar,
        },
    );
    assert_ne!(made.outcome, OperationOutcome::Rejected);
    let tab = active_id(screen);
    navigate_and_commit(shell, tab, "news.example");
    (current(shell), tab)
}

fn forget(shell: &mut Shell, id: SpaceId, choice: Choice) -> OperationDisposition {
    space_op(
        shell,
        SpaceCommand::SetProtection {
            id,
            option: ProtectionOption::ForgetOnQuit,
            choice,
        },
    )
}

fn row(screen: &Screen, space: SpaceId) -> Option<RoomProtectionRowView> {
    last(screen)
        .spaces
        .into_iter()
        .find(|view| view.id == space.to_string())
        .expect("the room is projected")
        .protection
        .into_iter()
        .find(|row| row.option == ProtectionOptionView::ForgetOnQuit)
}

fn record(store: &FakeStore) -> ForgetRecord {
    ForgetRecord::read(
        store
            .settings
            .lock()
            .unwrap()
            .get("privacy.forget-on-quit")
            .map(String::as_str),
    )
}

/// The stores the engine was asked to forget since the last look.
fn forgotten(engine: &FakeEngine) -> Vec<Partition> {
    std::mem::take(&mut *engine.data_calls.lock().unwrap())
        .into_iter()
        .filter(|(_, call)| *call == EngineDataCall::Forget)
        .map(|(partition, _)| partition)
        .collect()
}

fn quit(shell: &mut Shell) {
    let (ack, done) = sync_channel(1);
    shell.handle(Command::Shutdown {
        deadline: test_shutdown_deadline(),
        ack,
    });
    let _ = done.recv().unwrap();
}

fn main_of(profile: ProfileId) -> StoreKey {
    StoreKey {
        profile,
        jar: Jar::Main,
    }
}

#[test]
fn turning_it_on_writes_the_record_before_anything_else_and_the_rows_say_so() {
    let store = Arc::new(FakeStore::default());
    let (mut shell, _engine, screen) = browsed(store.clone());
    let me = profile(&shell);
    let home = current(&shell);
    let (other, _) = room(&mut shell, &screen, "Other", JarChoice::Main);
    let (own, _) = room(&mut shell, &screen, "Own", JarChoice::New("Own".into()));
    // Off at first, in every room.
    for space in [home, other, own] {
        let row = row(&screen, space).expect("offered in every durable room");
        assert_eq!(
            (row.choice, row.on, row.app_default),
            (ProtectionChoiceView::Inherit, false, false)
        );
    }
    assert_eq!(record(&store), ForgetRecord::default());

    let flushes = store
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| **e == "flush")
        .count();
    assert_eq!(
        forget(&mut shell, home, Choice::On).outcome,
        OperationOutcome::Applied
    );
    assert_eq!(
        record(&store),
        ForgetRecord {
            rooms: vec![home],
            stores: vec![main_of(me)],
        }
    );
    assert!(
        store
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| **e == "flush")
            .count()
            > flushes,
        "the record is on disk before the change is answered"
    );
    let home_row = row(&screen, home).unwrap();
    assert_eq!(
        (home_row.choice, home_row.on),
        (ProtectionChoiceView::On, true)
    );
    // Another room on the same sign-ins forgets with it, and says so.
    let other_row = row(&screen, other).unwrap();
    assert_eq!(
        (other_row.choice, other_row.on),
        (ProtectionChoiceView::Inherit, true)
    );
    // A room with sign-ins of its own does not.
    let own_row = row(&screen, own).unwrap();
    assert_eq!(
        (own_row.choice, own_row.on),
        (ProtectionChoiceView::Inherit, false)
    );
    // The session snapshot never carries the choice.
    shell.persist();
    let saved = store.saved.lock().unwrap().clone().unwrap();
    assert!(saved.spaces.iter().all(|space| !space.protection.forgets()));
}

#[test]
fn quit_wipes_the_marked_store_and_no_other() {
    let store = Arc::new(FakeStore::default());
    let (mut shell, engine, screen) = browsed(store.clone());
    let me = profile(&shell);
    let (own, _) = room(&mut shell, &screen, "Own", JarChoice::New("Own".into()));
    let set = shell.spaces.get(own).unwrap().jar.set().unwrap();
    assert_eq!(
        forget(&mut shell, own, Choice::On).outcome,
        OperationOutcome::Applied
    );
    forgotten(&engine);
    quit(&mut shell);
    // Only the room's own set: not Main, not Work, not another profile's.
    assert_eq!(forgotten(&engine), [Partition::Jar(me, set)]);
    assert_eq!(
        record(&store).stores,
        [StoreKey {
            profile: me,
            jar: Jar::Set(set),
        }],
        "the mark stays for the next launch"
    );
}

#[test]
fn after_a_kill_the_next_launch_wipes_before_any_page_of_the_room_loads() {
    let store = Arc::new(FakeStore::default());
    let (mut first, _engine, screen) = browsed(store.clone());
    let me = profile(&first);
    let home = current(&first);
    let tab = active_id(&screen);
    navigate_and_commit(&mut first, tab, "bank.example");
    assert_eq!(
        forget(&mut first, home, Choice::On).outcome,
        OperationOutcome::Applied
    );
    first.persist();
    // Killed: no quit, no wipe.
    drop(first);

    let (mut second, engine, _screen) = setup_with(store.clone());
    engine
        .hold_data
        .store(true, std::sync::atomic::Ordering::Release);
    second.handle(Command::Bootstrap);
    // The room has its choice back from the record alone.
    assert!(second.spaces.get(home).unwrap().protection.forgets());
    assert_eq!(forgotten(&engine), [Partition::Default(me)]);
    // The person goes back to the room's page at once.
    second.handle(Command::Activate(tab));
    let created = |engine: &FakeEngine| {
        engine
            .calls()
            .iter()
            .filter(|call| call.starts_with(&format!("create {tab} ")))
            .count()
    };
    assert_eq!(created(&engine), 0, "no page loads before the wipe answers");

    let held = std::mem::take(&mut *engine.held_data.lock().unwrap());
    for done in held {
        done.finish(EngineDataReply::Cleared);
    }
    second.handle(Command::ForgetSettled);
    assert!(
        created(&engine) > 0,
        "the page loads once its store is wiped"
    );
    assert_eq!(record(&store).stores, [main_of(me)]);
}

#[test]
fn a_launch_wipe_that_does_not_answer_holds_pages_only_for_a_while() {
    let store = Arc::new(FakeStore::default());
    let (mut first, _engine, screen) = browsed(store.clone());
    let home = current(&first);
    let tab = active_id(&screen);
    navigate_and_commit(&mut first, tab, "bank.example");
    assert_eq!(
        forget(&mut first, home, Choice::On).outcome,
        OperationOutcome::Applied
    );
    first.persist();
    drop(first);

    let (mut second, engine, _screen) = setup_with(store.clone());
    engine
        .hold_data
        .store(true, std::sync::atomic::Ordering::Release);
    let queue = crate::actor::CommandQueue::new();
    second.self_queue = Some(queue.clone());
    let launched = std::time::Instant::now();
    second.handle(Command::Bootstrap);
    // A maintenance pass is due just after the limit, not a minute later.
    let due = queue
        .dormancy_deadline()
        .expect("a wake for the end of the wait");
    assert!(due >= launched + ro_core::forget::LAUNCH_WAIT);
    assert!(due < launched + ro_core::forget::LAUNCH_WAIT + std::time::Duration::from_secs(1));
    second.handle(Command::Activate(tab));
    let creates = |engine: &FakeEngine| {
        engine
            .calls()
            .iter()
            .any(|call| call.starts_with(&format!("create {tab} ")))
    };
    assert!(!creates(&engine));
    // The wait runs out; the next tick lets the page open. The mark stays.
    second.forget.advance_for_test(ro_core::forget::LAUNCH_WAIT);
    second.handle(Command::Tick);
    assert!(creates(&engine));
    assert!(!record(&store).stores.is_empty());
}

#[test]
fn turning_it_off_keeps_what_is_there_and_off_wipes_nothing() {
    let store = Arc::new(FakeStore::default());
    let (mut shell, engine, screen) = browsed(store.clone());
    let home = current(&shell);
    let (other, _) = room(&mut shell, &screen, "Other", JarChoice::Main);
    assert_eq!(
        forget(&mut shell, home, Choice::On).outcome,
        OperationOutcome::Applied
    );
    assert_eq!(
        forget(&mut shell, other, Choice::On).outcome,
        OperationOutcome::Applied
    );
    // One of two rooms on Main turns it off: Main still forgets.
    assert_eq!(
        forget(&mut shell, other, Choice::Inherit).outcome,
        OperationOutcome::Applied
    );
    assert_eq!(record(&store).stores.len(), 1);
    // The last one turns it off: nothing is wiped, now or later.
    assert_eq!(
        forget(&mut shell, home, Choice::Inherit).outcome,
        OperationOutcome::Applied
    );
    assert_eq!(record(&store), ForgetRecord::default());
    forgotten(&engine);
    quit(&mut shell);
    assert!(forgotten(&engine).is_empty());

    let (_again, engine, _screen) = browsed(store.clone());
    assert!(forgotten(&engine).is_empty());
}

#[test]
fn a_private_windows_room_offers_no_forget_on_quit_and_is_never_wiped() {
    let store = Arc::new(FakeStore::default());
    let (mut shell, engine, screen) = browsed(store);
    let home = current(&shell);
    assert!(row(&screen, home).is_some());
    shell.handle(Command::Run("window.newPrivate".into()));
    let private = current(&shell);
    assert!(shell.incognito_profile(profile(&shell)));
    // Nothing is kept there, so there is nothing to forget: no row.
    assert!(row(&screen, private).is_none());
    // A choice sent for it is refused, and reaches no store.
    assert_eq!(
        forget(&mut shell, private, Choice::On).outcome,
        OperationOutcome::Rejected
    );
    forgotten(&engine);
    quit(&mut shell);
    assert!(forgotten(&engine)
        .iter()
        .all(|partition| !matches!(partition, Partition::Ephemeral(_))));
}

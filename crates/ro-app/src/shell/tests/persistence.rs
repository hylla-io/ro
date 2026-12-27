use super::*;

fn holds_address(session: &SessionState, id: ItemId, address: &str) -> bool {
    session.items.iter().any(|item| {
        item.id == id && matches!(&item.kind, PersistedKind::Tab { url, .. } if url == address)
    })
}

#[test]
fn url_churn_costs_one_snapshot_with_the_last_address() {
    let store = Arc::new(FakeStore::default());
    let (mut shell, _engine, screen) = setup_with(store.clone());
    shell.handle(Command::Bootstrap);
    let id = active_id(&screen);
    let queue = CommandQueue::new();
    shell.self_queue = Some(queue.clone());
    // First-run bootstrap durably registers the chrome-visible profile. This
    // test counts only what the address changes cost.
    store.events.lock().unwrap().clear();

    for value in 0..100 {
        shell.handle(Command::Engine(EngineEvent::UrlChanged {
            id,
            url: format!("https://example.test/{value}"),
        }));
    }
    assert!(
        !store.events.lock().unwrap().contains(&"save"),
        "a committed address waits out its delay before the snapshot"
    );
    assert!(queue
        .inner
        .timer_state
        .lock()
        .unwrap()
        .persist_deadline
        .is_some());

    // The timer's one wake.
    shell.handle(Command::Persist);
    assert_eq!(
        store
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| **event == "save")
            .count(),
        1,
        "one hundred address changes must construct one snapshot"
    );
    let saved = store.saved.lock().unwrap().clone().unwrap();
    assert!(holds_address(&saved, id, "https://example.test/99"));
}

/// The timer thread and the actor together. Nothing here bounds how late the
/// snapshot may come, for that is the machine's to say; the deadline itself is
/// the next test's.
#[test]
fn a_committed_address_reaches_the_store_from_the_timer_and_not_before_its_delay() {
    let store = Arc::new(FakeStore::default());
    let (watch, saves) = std::sync::mpsc::channel();
    *store.save_watch.lock().unwrap() = Some(watch);
    let (handle, _, _, id) = started(store);

    let committed = std::time::Instant::now();
    assert!(handle.dispatch(Command::Engine(EngineEvent::UrlChanged {
        id,
        url: "https://example.test/".into(),
    })));
    saves
        .iter()
        .find(|session| holds_address(session, id, "https://example.test/"))
        .expect("the timer wakes the shell to save");
    assert!(committed.elapsed() >= URL_CHECKPOINT_DELAY);
}

#[test]
fn a_committed_address_arms_one_deadline_and_structure_preempts_it() {
    let (mut shell, _engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let queue = CommandQueue::new();
    shell.self_queue = Some(queue.clone());
    let id = active_id(&screen);
    let deadline = || {
        queue
            .inner
            .timer_state
            .lock()
            .unwrap()
            .persist_deadline
            .unwrap()
    };

    let started = std::time::Instant::now();
    shell.handle(Command::Engine(EngineEvent::UrlChanged {
        id,
        url: "https://churn.example/0".into(),
    }));
    let armed = deadline();
    assert!(armed >= started + URL_CHECKPOINT_DELAY);
    assert!(armed <= std::time::Instant::now() + URL_CHECKPOINT_DELAY);
    for value in 1..100 {
        shell.handle(Command::Engine(EngineEvent::UrlChanged {
            id,
            url: format!("https://churn.example/{value}"),
        }));
    }
    assert_eq!(deadline(), armed, "later changes ride the armed snapshot");

    let structural_started = std::time::Instant::now();
    shell.schedule_persist();
    let structural = deadline();
    // Structure waits less than an address, counted from its own change, and
    // never past the oldest unsaved one's limit.
    const { assert!(PERSIST_DEBOUNCE.as_millis() < URL_CHECKPOINT_DELAY.as_millis()) };
    let oldest = armed - URL_CHECKPOINT_DELAY;
    let due =
        |changed: std::time::Instant| (changed + PERSIST_DEBOUNCE).min(oldest + PERSIST_MAX_AGE);
    assert!(structural >= due(structural_started));
    assert!(structural <= due(std::time::Instant::now()));
}

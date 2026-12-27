//! Agent work over a real listener on loopback: Studio takes it, Air asks.

use hushall::remote::MAX_BODY_BYTES as MAX_TEXT_BYTES;
use hushall::run::{Ask, Limits, RunState, Stop};
use hushall::Clock;
use zeroize::Zeroizing;

use super::*;
use crate::client::{run_call, Connection};
use crate::household::runs::test_group::{
    comes_back, me, prepare, while_an_act_hangs, FakeHost, Group, TestClock, ROOM,
};
use crate::household::runs::{Asks, NewWork, NoStep};
use crate::household::{exchange_all, Reach};

struct Office {
    group: Group,
    host: Arc<FakeHost>,
    server: FixedServer,
    link: PairingLink,
}

fn office() -> Office {
    // The listener reads the real time, so both computers begin there.
    let now = hushall::SystemClock::new().wall_ms();
    let group = Group::by(TestClock::at(now, true));
    let dir = group.studio_dir.path();
    let host = FakeHost::new(dir);
    let runs = Runs::open(dir, host.clone(), group.clock()).unwrap();
    let (store, _) = store_with_profile();
    let server = serve_fixed_runs(store, dir, "127.0.0.1:0".parse().unwrap(), runs).unwrap();
    let link = link_to(&group, &server, &group.air_device);
    let studio = group.studio_id();
    group.air.replace_links(&link, studio.as_str(), 1).unwrap();
    Office {
        group,
        host,
        server,
        link,
    }
}

fn link_to(group: &Group, server: &FixedServer, device: &str) -> PairingLink {
    PairingLink::new(
        group.studio.mac_id().unwrap(),
        device.to_owned(),
        None,
        vec![server.local_addr().ip()],
        server.local_addr().port(),
        &group.studio.device_secret(device).unwrap().unwrap(),
    )
    .unwrap()
}

impl Office {
    fn asks(&self) -> Asks {
        Asks::open(self.group.air_dir.path(), self.group.clock()).unwrap()
    }

    fn work(&self, text: &str) -> NewWork {
        NewWork {
            space: ROOM.into(),
            on: self.group.studio_id(),
            kind: "chat".into(),
            text: Zeroizing::new(text.into()),
            limits: Limits {
                micro_usd: 100_000,
                end_ms: 60_000 * 20,
            },
        }
    }

    /// Air asks for a token, over `link`.
    fn prepares(&self, link: &PairingLink) -> Result<Vec<u8>, SyncError> {
        let request = self.group.request("r1", &prepare(1, "hi"), None);
        run_call(link, 0, &wire::encode(&request).unwrap())
    }
}

#[test]
fn a_computer_asks_prepares_starts_reads_and_stops_over_loopback() {
    let office = office();
    let asks = office.asks();
    // The longest text there is, whose every byte JSON would write as six.
    let text = "\u{1}".repeat(MAX_TEXT_BYTES);
    let run = asks.ask(&me("Air"), office.work(&text)).unwrap();
    let work = office.host.take();
    assert_eq!((&work.run.run, work.text.as_str()), (&run, text.as_str()));
    let view = asks.poll(&run).unwrap();
    assert_eq!(view.said.unwrap().state, RunState::Running);
    asks.stop(&run).unwrap();
    assert!(!asks.poll(&run).unwrap().over);
    assert_eq!(office.host.stopped(), vec![work.run.clone()]);
    let stopped = RunState::Stopped(Stop::Cancelled);
    work.guard.finish(stopped.clone(), Some(3), None).unwrap();
    let view = asks.poll(&run).unwrap();
    let said = view.said.unwrap();
    assert_eq!((view.over, said.state), (true, stopped));
    assert_eq!(said.spent_micro_usd, 3);
}

#[test]
fn a_near_word_on_a_household_exchange_keeps_a_run_going() {
    for exchanges in [true, false] {
        let office = office();
        office
            .asks()
            .ask(&me("Air"), office.work("a plan"))
            .unwrap();
        let work = office.host.take();
        office.group.clock.pass(170);
        if exchanges {
            let done = exchange_all(&office.group.air, &me("Air"), &*office.group.clock);
            assert_eq!(done.unwrap()[0].1, Reach::Ok);
        }
        office.group.clock.pass(100);
        let expected = if exchanges {
            Ok(())
        } else {
            Err(NoStep::Stopped(Stop::Alone))
        };
        assert_eq!(work.guard.check(), expected, "exchanges: {exchanges}");
    }
}

/// A device has two connections at once. Words that wait for the run that hangs
/// would use up both, and then its stop could not come in.
#[test]
fn words_that_meet_an_act_that_hangs_use_up_no_connection() {
    let office = office();
    let run = office.asks().ask(&me("Air"), office.work("a plan"));
    let run = run.unwrap();
    let work = office.host.take();
    // A near word of the moment of the start would be no new one.
    office.group.clock.pass(1);
    let (link, clock) = (&office.link, &office.group.clock);
    let dir = office.group.air_dir.path();
    std::thread::scope(|scope| {
        while_an_act_hangs(&work, || {
            let exchanged = comes_back(scope, move || {
                let air = Sidecar::open(dir).unwrap();
                let done = exchange_all(&air, &me("Air"), &**clock);
                assert_eq!(done.unwrap()[0].1, Reach::Ok);
            });
            let answered = |ask: &Ask| {
                let request = office.group.request(run.as_str(), ask, None);
                let body = wire::encode(&request).unwrap();
                comes_back(scope, move || drop(run_call(link, 0, &body).unwrap()))
            };
            let read = answered(&Ask::Read {
                attempt: 1,
                result: false,
            });
            let stopped = answered(&Ask::Stop { attempt: 1 });
            assert_eq!((exchanged, read, stopped), (true, true, true));
            assert_eq!(office.host.stopped(), vec![work.run.clone()]);
        });
    });
}

#[test]
fn the_hello_names_runs_only_while_the_host_offers_them() {
    let office = office();
    let run = wire::FEATURE_HOUSEHOLD_RUN;
    for offers in [true, false, true] {
        *office.host.offers.lock().unwrap() = offers;
        let hello = client::hello(&office.link).unwrap();
        assert_eq!(hello.features.iter().any(|f| f == run), offers);
        for needed in wire::HOUSEHOLD_FEATURES {
            assert!(hello.features.iter().any(|f| f == needed), "{needed}");
        }
    }
}

#[test]
fn a_mac_without_runs_answers_not_found() {
    let office = office();
    let refused = |link: &PairingLink, method| {
        let refused = Connection::new(link).exchange(method, wire::RUN_PATH, b"{}");
        match refused {
            Err(SyncError::MacFailed(status)) => status,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(refused(&office.link, "GET"), 405);
    assert_eq!(refused(&office.link, "POST"), 400, "it does not read");
    let (store, _) = store_with_profile();
    let dir = office.group.studio_dir.path();
    let plain = serve_fixed_household(store, dir, "127.0.0.1:0".parse().unwrap(), None).unwrap();
    let link = link_to(&office.group, &plain, &office.group.air_device);
    assert!(matches!(
        office.prepares(&link),
        Err(SyncError::MacFailed(404))
    ));
    assert_eq!(refused(&link, "GET"), 404);
    let hello = client::hello(&link).unwrap();
    assert!(!hello
        .features
        .iter()
        .any(|f| f == wire::FEATURE_HOUSEHOLD_RUN));
}

/// The head alone is sent, with no body: the answer shows that none was waited
/// for.
#[test]
fn a_run_body_past_its_bound_is_refused_unread() {
    let office = office();
    let secret = office
        .group
        .studio
        .device_secret(&office.group.air_device)
        .unwrap()
        .unwrap();
    let head = |length| {
        signed_request(
            &office.link,
            &secret,
            wire::RUN_PATH,
            auth::now_unix(),
            &auth::new_id().unwrap(),
            b"",
            Some(length),
        )
    };
    let past = raw(
        office.server.local_addr(),
        &head(wire::MAX_RUN_BODY_BYTES + 1),
    );
    assert_eq!(past, 413);
}

/// As `a_large_body_needs_a_proven_head_or_the_devices_own_address`, on this
/// route.
#[test]
fn a_run_body_past_what_others_may_send_needs_a_proven_head() {
    let now = auth::now_unix();
    let group = Group::by(TestClock::at(hushall::SystemClock::new().wall_ms(), true));
    let dir = group.studio_dir.path();
    let runs = Runs::open(dir, FakeHost::new(dir), group.clock()).unwrap();
    let (store, _) = store_with_profile();
    let shared = Arc::new(Shared {
        runs: Some(runs),
        ..Shared::new(store, dir.to_path_buf(), None)
    });
    let secret = group.studio.device_secret(&group.air_device).unwrap();
    let secret = secret.unwrap();
    let link = PairingLink::new(
        group.studio.mac_id().unwrap(),
        group.air_device.clone(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &secret,
    )
    .unwrap();
    // A good ask, with spaces after it.
    let ask = wire::encode(&group.request("r1", &prepare(1, "hi"), None)).unwrap();
    let long = |length: usize| {
        let mut body = ask.clone();
        body.resize(length, b' ');
        body
    };
    let proven = |nonce: &str, length, head_secret: &[u8]| {
        let body = long(length);
        head_signed_to(
            wire::RUN_PATH,
            &link,
            &secret,
            head_secret,
            now,
            nonce,
            &body,
        )
    };
    let unproven = |nonce: &str| {
        let body = long(SMALL_BODY_BYTES + 1);
        signed_request(&link, &secret, wire::RUN_PATH, now, nonce, &body, None)
    };
    let most = wire::MAX_RUN_BODY_BYTES;
    let cases = [
        (
            "a proven head",
            "100.64.0.7",
            proven("p1", SMALL_BODY_BYTES + 1, &secret),
            "200",
        ),
        (
            "the longest",
            "100.64.0.8",
            proven("p2", most, &secret),
            "200",
        ),
        (
            "longer than that",
            "100.64.0.8",
            proven("p3", most + 1, &secret),
            "413",
        ),
        (
            "a false head",
            "100.64.0.8",
            proven("p4", most, &[0; 32]),
            "401",
        ),
        (
            "no head, from elsewhere",
            "100.64.0.7",
            unproven("p5"),
            "413",
        ),
        (
            "no head, from its address",
            "100.64.0.8",
            unproven("p6"),
            "200",
        ),
    ];
    for (case, peer, request, expected) in cases {
        let (stream, served) = served_from(&shared, peer);
        // A refusal comes before the body is read: the write may break.
        let _ = (&stream).write_all(&request);
        assert_eq!(status_of(&stream), expected, "{case}");
        served.join().unwrap();
    }
}

/// Mini may ask Studio, and its ask is its own word. But it came over the link
/// that is bound to Air.
#[test]
fn an_ask_over_another_members_link_gets_no_answer() {
    let office = office();
    let mini = office.group.mini();
    let key = |asker: &hushall::DeviceId| hushall::Key::Ask {
        asker: asker.clone(),
        runner: office.group.studio_id(),
        run: hushall::run::RunId::new("r1").unwrap(),
    };
    let asks = |by: Option<&hushall::Signer>, asker: &hushall::DeviceId| {
        let ask = office.group.says(by, key(asker), &prepare(1, "hi"));
        let request = wire::RunRequest::new(&ask, None).unwrap();
        run_call(&office.link, 0, &wire::encode(&request).unwrap())
    };
    let minis = asks(Some(&mini), mini.id());
    assert!(matches!(minis, Err(SyncError::MacFailed(409))), "{minis:?}");
    assert!(asks(None, &office.group.air_id()).is_ok(), "Air's own");
}

#[test]
fn a_stranger_or_a_device_not_allowed_yet_cannot_ask() {
    let office = office();
    let studio = &office.group.studio;
    assert!(office.prepares(&office.link).is_ok(), "Air may ask");
    // Studio takes nobody else's word over a link: not one waiting for its
    // owner, nor one that never said which member it is.
    let waiting = studio
        .add_pending_device("Pad", auth::now_unix())
        .unwrap()
        .id;
    let waiting = link_to(&office.group, &office.server, &waiting);
    assert!(matches!(
        office.prepares(&waiting),
        Err(SyncError::NotApproved { .. })
    ));
    let unbound = studio.add_device("Mini", 1).unwrap().id;
    let unbound = link_to(&office.group, &office.server, &unbound);
    assert!(matches!(
        office.prepares(&unbound),
        Err(SyncError::MacFailed(409))
    ));
    let stranger = PairingLink::new(
        studio.mac_id().unwrap(),
        office.group.air_device.clone(),
        None,
        vec![office.server.local_addr().ip()],
        office.server.local_addr().port(),
        &[7; auth::SECRET_BYTES],
    )
    .unwrap();
    assert!(matches!(
        office.prepares(&stranger),
        Err(SyncError::Unauthorized)
    ));
    // Studio stops answering Air once it is removed.
    studio.revoke(&office.group.air_device).unwrap();
    assert!(matches!(
        office.prepares(&office.link),
        Err(SyncError::Unauthorized)
    ));
    let read = Ask::Read {
        attempt: 1,
        result: false,
    };
    let read = office.group.request("r1", &read, None);
    assert!(run_call(&office.link, 0, &wire::encode(&read).unwrap()).is_err());
    assert!(office.host.works.lock().unwrap().is_empty());
}

/// Asks for work, which is done at once and found `text`.
fn done(office: &Office, asks: &Asks, text: &str) -> hushall::run::RunId {
    let run = asks.ask(&me("Air"), office.work("a plan")).unwrap();
    let work = office.host.take();
    let found = Zeroizing::new(text.to_owned());
    work.guard
        .finish(RunState::Done, Some(3), Some(found))
        .unwrap();
    office.group.clock.pass(1);
    run
}

#[test]
fn the_largest_result_fits_over_loopback() {
    let office = office();
    let asks = office.asks();
    // Whose every byte JSON would write as six.
    let text = "\u{1}".repeat(hushall::remote::MAX_RESULT_BYTES - 1) + "a";
    let run = done(&office, &asks, &text);
    for _ in 0..3 {
        asks.poll(&run).unwrap();
        office.group.clock.pass(1);
    }
    let found = asks.result(&run).unwrap().unwrap();
    assert_eq!(
        found.plain().as_str(),
        "a",
        "shown without its control marks"
    );
    assert_eq!(office.group.studio.rows("runs_results"), 0);
    assert_eq!(asks.due(), []);
}

/// It caught Air's read for the result, and signs a new request of the link
/// around it. The link takes that request, and still no text comes: Air's word
/// was good once. Nor can it say itself that Air has the result.
#[test]
fn someone_with_the_link_secret_gets_no_result() {
    let office = office();
    let asks = office.asks();
    let run = done(&office, &asks, "a secret plan");
    let fetch = Ask::Read {
        attempt: 1,
        result: true,
    };
    let caught = office.group.request(run.as_str(), &fetch, None);
    let send =
        |request: &wire::RunRequest| run_call(&office.link, 0, &wire::encode(request).unwrap());
    let answer: wire::RunResponse = wire::decode(&send(&caught).unwrap()).unwrap();
    let text = answer.read_result().unwrap().unwrap();
    assert_eq!(text.as_slice(), b"a secret plan", "Air's own is answered");
    let again = send(&caught);
    assert!(matches!(again, Err(SyncError::MacFailed(409))), "{again:?}");
    let stranger = hushall::testkit::signer("a stranger");
    for ask in [&fetch, &Ask::Got { attempt: 1 }] {
        let key = office.group.ask_key(run.as_str());
        let forged = office.group.says(Some(&stranger), key, ask);
        let forged = send(&wire::RunRequest::new(&forged, None).unwrap());
        assert!(matches!(forged, Err(SyncError::MacFailed(409))));
    }
    assert_eq!(office.group.studio.rows("runs_results"), 1);
    // Air's next one is answered.
    let next = office.group.request(run.as_str(), &fetch, None);
    assert!(send(&next).is_ok());
}

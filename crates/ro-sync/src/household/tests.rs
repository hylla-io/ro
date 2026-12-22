use std::cell::Cell;

use super::*;
use crate::presence::Presence;
use hushall::DeviceField;

/// A wall clock that reads what it is told; monotonic time never moves.
struct Fixed(Cell<u64>);

impl Clock for Fixed {
    fn wall_ms(&self) -> u64 {
        self.0.get()
    }
    fn mono(&self) -> Duration {
        Duration::ZERO
    }
}

const NOW_MS: u64 = 1_800_000_000_000;
const NOW: i64 = 1_800_000_000;

fn me(name: &str) -> Me {
    Me {
        name: name.into(),
        kind: "mac".into(),
    }
}

/// Studio, which Air joined: its sidecar and Air's link to it.
struct Pair {
    studio: Sidecar,
    air: Sidecar,
    /// The device id Air was linked under on Studio.
    air_device: String,
    studio_clock: Fixed,
    air_clock: Fixed,
}

fn pair() -> Pair {
    let studio = Sidecar::in_memory().unwrap();
    let air = Sidecar::in_memory().unwrap();
    let linked = studio.add_device("Air", 1).unwrap();
    studio.note_model(&linked.id, "Mac").unwrap();
    let link = PairingLink::new(
        studio.mac_id().unwrap(),
        linked.id.clone(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &linked.secret,
    )
    .unwrap();
    air.keep_link(&link, NOW).unwrap();
    Pair {
        studio,
        air,
        air_device: linked.id,
        studio_clock: Fixed(Cell::new(NOW_MS)),
        air_clock: Fixed(Cell::new(NOW_MS)),
    }
}

impl Pair {
    /// Air exchanges with Studio in process, answered as the listener does:
    /// a device no longer linked gets a plain 401, a request stamped more
    /// than two minutes off gets Studio's time.
    fn exchange(&self) -> Reach {
        let kept = self.air.kept_links().unwrap().remove(0);
        exchange_by(
            &self.air,
            &me("Air"),
            &kept,
            &self.air_clock,
            &mut |body, offset| {
                let studio_now = i64::try_from(self.studio_clock.wall_ms() / 1000).unwrap();
                let air_now = i64::try_from(self.air_clock.wall_ms() / 1000).unwrap();
                if self
                    .studio
                    .link_state(&self.air_device, studio_now)
                    .unwrap()
                    != crate::sidecar::LinkState::Linked
                {
                    return Err(SyncError::Unauthorized);
                }
                if !auth::timestamp_fresh(air_now + offset, studio_now) {
                    return Err(SyncError::Clock { now: studio_now });
                }
                answer(
                    &self.studio,
                    &me("Studio"),
                    &self.air_device,
                    body,
                    &self.studio_clock,
                )
                .map_err(|error| match error {
                    HouseholdError::Removed => SyncError::MacFailed(410),
                    _ => SyncError::MacFailed(400),
                })
            },
        )
        .unwrap()
    }

    fn studio_id(&self) -> DeviceId {
        DeviceId::new(self.studio.member_id().unwrap()).unwrap()
    }

    fn air_id(&self) -> DeviceId {
        DeviceId::new(self.air.member_id().unwrap()).unwrap()
    }
}

use crate::auth;

fn names(household: &Household) -> Vec<(String, Option<String>)> {
    household
        .devices()
        .into_iter()
        .map(|device| {
            (
                device.shown_name().unwrap_or("?").to_owned(),
                device.shown_kind().map(str::to_owned),
            )
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[test]
fn two_computers_list_each_other_and_the_first_keeps_the_rooms() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let studio = read(&pair.studio).unwrap();
    let air = read(&pair.air).unwrap();
    assert_eq!(studio, air, "one exchange and both hold the same record");
    assert_eq!(
        names(&air),
        [
            ("Air".to_owned(), Some("mac".to_owned())),
            ("Studio".to_owned(), Some("mac".to_owned()))
        ]
    );
    let runner = air.assignment(&library().unwrap()).unwrap().runner;
    assert_eq!(runner, pair.studio_id(), "Studio keeps the rooms");
    assert_eq!(
        pair.studio
            .household_members()
            .unwrap()
            .get(&pair.air_device),
        Some(&pair.air_id().to_string())
    );
    let kept = pair.air.kept_links().unwrap().remove(0);
    assert_eq!(kept.member, Some(pair.studio_id().to_string()));
    assert_eq!((kept.state.as_str(), kept.last_ok), ("ok", Some(NOW)));
    // Phones linked to Studio see Air as the computer it says it is.
    let views = pair.studio.linked_presence("nobody").unwrap();
    assert_eq!(
        views
            .iter()
            .map(|view| (view.name.as_str(), view.kind.as_str()))
            .collect::<Vec<_>>(),
        [("Air", "Mac")]
    );
    // Nothing new: the record stays as it is.
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(read(&pair.studio).unwrap(), studio);
}

/// A phone's household call to Studio, as linked device `phone`, with
/// record key `key`.
fn phone_call(pair: &Pair, phone: &str, key: &str) -> Result<Vec<u8>, HouseholdError> {
    let body = json!({
        "wire": 1, "device_id": phone, "member": phone, "seen": {}, "records": [], "key": key
    });
    answer(
        &pair.studio,
        &me("Studio"),
        phone,
        &serde_json::to_vec(&body).unwrap(),
        &pair.studio_clock,
    )
}

#[test]
fn a_phone_the_keeper_linked_is_listed_on_the_other_computer_once_it_takes_part() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    let quiet = pair.studio.add_device("iPad", 3).unwrap().id;
    pair.studio
        .save_presence(&phone, Some("iPhone"), &Presence::default(), NOW)
        .unwrap();
    pair.studio.set_chosen_name(&phone, "Pocket").unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    // Until it sends its key, it is in no record: Studio lists it from its
    // own links only, and no one can speak as it.
    let phone_id = DeviceId::new(phone.as_str()).unwrap();
    assert_eq!(read(&pair.air).unwrap().device(&phone_id), None);
    assert_eq!(read(&pair.studio).unwrap().device(&phone_id), None);
    phone_call(&pair, &phone, &fresh_key()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = read(&pair.air).unwrap();
    let listed = air.device(&phone_id).unwrap();
    assert_eq!(
        (listed.shown_name(), listed.shown_kind()),
        (Some("Pocket"), Some("iPhone"))
    );
    assert_eq!(
        air.device(&DeviceId::new(quiet.as_str()).unwrap()),
        None,
        "a phone that never took part is not in the record"
    );
    // Studio's own credential for Air is no phone.
    assert_eq!(
        air.device(&DeviceId::new(pair.air_device.as_str()).unwrap()),
        None
    );
}

#[test]
fn a_removal_on_either_computer_spreads_and_stops_answering() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    pair.studio
        .save_presence(&phone, Some("iPhone"), &Presence::default(), NOW)
        .unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let key = fresh_key();
    phone_call(&pair, &phone, &key).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);

    // Removed on Air (added before the phone): Studio stops answering the
    // phone at the next exchange.
    assert_eq!(
        remove(&pair.air, &me("Air"), &phone, &[], &[], &pair.air_clock).unwrap(),
        RemoveOutcome::Done
    );
    assert!(pair.studio.devices().unwrap().iter().any(|d| d.id == phone));
    assert_eq!(pair.exchange(), Reach::Ok);
    assert!(
        !pair.studio.devices().unwrap().iter().any(|d| d.id == phone),
        "the phone's link is revoked on Studio"
    );
    assert!(read(&pair.studio)
        .unwrap()
        .is_removed(&DeviceId::new(phone.as_str()).unwrap()));

    // Removed on Studio, by the id Air was linked under: Air is refused.
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            &pair.air_device,
            &[],
            &[],
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert!(read(&pair.studio).unwrap().is_removed(&pair.air_id()));
    assert_eq!(pair.exchange(), Reach::Refused);
    assert_eq!(pair.air.kept_links().unwrap()[0].state, "refused");

    // Nothing to remove twice, and never this computer.
    for target in [pair.air_device.clone(), pair.studio_id().to_string()] {
        assert_eq!(
            remove(
                &pair.studio,
                &me("Studio"),
                &target,
                &[],
                &[],
                &pair.studio_clock
            )
            .unwrap(),
            RemoveOutcome::Unknown
        );
    }
}

/// The verifier's second round, finding 1d: a computer that joined another
/// may not remove it (it was here first). The refusal is said, in words the
/// person reads, and nothing changes: no record, no link forgotten.
#[test]
fn a_computer_cannot_remove_the_one_it_joined_and_is_told_why() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let studio = pair.studio_id();
    let before = read(&pair.air).unwrap();
    assert!(!before.may_remove(&pair.air_id(), &studio));
    assert_eq!(
        remove_plan(&pair.air, studio.as_str(), &pair.air_clock).unwrap(),
        RemovePlan::default()
    );
    assert_eq!(
        remove(
            &pair.air,
            &me("Air"),
            studio.as_str(),
            &[],
            &[],
            &pair.air_clock
        )
        .unwrap(),
        RemoveOutcome::HereFirst {
            name: Some("Studio".into())
        }
    );
    assert_eq!(pair.air.kept_links().unwrap().len(), 1);
    assert_eq!(read(&pair.air).unwrap(), before);
    assert_eq!(pair.exchange(), Reach::Ok);
    assert!(read(&pair.studio).unwrap().is_member(&studio));
}

/// R2: removing a computer on the first one names what was added from it;
/// what the person keeps stays, the rest is removed for good.
#[test]
fn a_removal_keeps_what_its_person_keeps_of_what_was_added_from_it() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    // Air adds a phone of its own and a computer; both take part.
    let pocket = pair.air.add_device("Pocket", 2).unwrap().id;
    pair.air.note_model(&pocket, "iPhone").unwrap();
    let pad = pair.air.add_device("Pad", 2).unwrap().id;
    pair.air.note_model(&pad, "iPad").unwrap();
    for (device, key) in [(&pocket, fresh_key()), (&pad, fresh_key())] {
        let body = json!({
            "wire": 1, "device_id": device, "member": device, "seen": {}, "records": [], "key": key
        });
        answer(
            &pair.air,
            &me("Air"),
            device,
            &serde_json::to_vec(&body).unwrap(),
            &pair.air_clock,
        )
        .unwrap();
    }
    assert_eq!(pair.exchange(), Reach::Ok);
    // Studio holds a link to the iPad too, under its own device id.
    let pad_here = pair.studio.add_device("Pad", 3).unwrap().id;
    assert!(pair.studio.bind_member(&pad_here, &pad).unwrap());
    let plan = remove_plan(&pair.studio, &pair.air_device, &pair.studio_clock).unwrap();
    assert!(plan.allowed);
    assert_eq!(
        plan.added.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        [pocket.as_str(), pad.as_str()]
    );
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            &pair.air_device,
            std::slice::from_ref(&pocket),
            &[],
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    let studio = read(&pair.studio).unwrap();
    let id = |text: &str| DeviceId::new(text).unwrap();
    assert!(studio.is_removed(&pair.air_id()));
    assert!(studio.is_member(&id(&pocket)), "kept");
    assert_eq!(studio.admission(&id(&pocket)).unwrap().by, pair.studio_id());
    assert!(!studio.is_member(&id(&pad)), "not kept: gone for good");
    assert!(
        !pair
            .studio
            .devices()
            .unwrap()
            .iter()
            .any(|d| d.id == pad_here),
        "and its link here is revoked"
    );
}

/// R7: Start over on any computer makes a new group with only it in it,
/// under a new id and key. Every link here is cut, so a device that held
/// one is refused at once; the rooms stay (they are not household
/// records).
#[test]
fn start_over_leaves_one_computer_in_a_new_group_and_cuts_every_link() {
    // On the computer that joined.
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    phone_call(&pair, &phone, &fresh_key()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (old_air, studio) = (pair.air_id(), pair.studio_id());
    let old_root = read(&pair.air).unwrap().trust().root.clone().unwrap();
    start_over(&pair.air, &me("Air"), &pair.air_clock).unwrap();
    let air = read(&pair.air).unwrap();
    let new_air = pair.air_id();
    assert_ne!(new_air, old_air, "a new id");
    let root = air.trust().root.clone().unwrap();
    assert_eq!(root.id, new_air);
    assert_ne!(root.key, old_root.key, "a new key");
    assert_eq!(
        air.devices().iter().map(|d| &d.id).collect::<Vec<_>>(),
        [&new_air],
        "only this computer"
    );
    assert!(pair.air.kept_links().unwrap().is_empty());
    assert!(exchange_all(&pair.air, &me("Air"), &pair.air_clock)
        .unwrap()
        .is_empty());
    // Studio still holds Air's old link; Air no longer calls it.
    assert!(read(&pair.studio).unwrap().is_member(&old_air));

    // On the first computer: Air's link and the phone's are cut at once.
    let pair = self::pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    assert_eq!(pair.exchange(), Reach::Ok);
    start_over(&pair.studio, &me("Studio"), &pair.studio_clock).unwrap();
    assert!(pair.studio.devices().unwrap().is_empty(), "every link cut");
    assert_eq!(pair.exchange(), Reach::Refused);
    assert!(
        !pair.studio.devices().unwrap().iter().any(|d| d.id == phone),
        "the phone's secret is refused by the listener"
    );
    assert_ne!(pair.studio_id(), studio);
    let read_back = read(&pair.studio).unwrap();
    assert_eq!(read_back.devices().len(), 1);
}

/// A new record key's public half, as a request carries it.
fn fresh_key() -> String {
    let key = hushall::RecordKey::generate().unwrap();
    hushall::Signer::new(DeviceId::new("k").unwrap(), key)
        .public()
        .to_string()
}

/// The verifier's third finding: a linked device names a member id it
/// may not. A phone is the id it was linked under; a computer names its own
/// once and never one another device holds; a known member's key is fixed.
#[test]
fn a_device_speaks_only_as_the_member_it_first_said() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let mini = pair.studio.add_device("Mini", 2).unwrap().id;
    pair.studio.note_model(&mini, "Mac").unwrap();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    let key = fresh_key();
    let request = |device: &str, member: &str, key: Option<&str>| {
        let mut body = json!({
            "wire": 1, "device_id": device, "member": member, "seen": {}, "records": []
        });
        if let Some(key) = key {
            body["key"] = json!(key);
        }
        serde_json::to_vec(&body).unwrap()
    };
    let answered = |device: &str, body: Vec<u8>| {
        answer(
            &pair.studio,
            &me("Studio"),
            device,
            &body,
            &pair.studio_clock,
        )
        .map(|_| ())
    };
    let air_key = hushall::Signer::new(pair.air_id(), pair.air.record_key().unwrap())
        .public()
        .to_string();
    let cases = [
        (
            "another computer claims Air",
            mini.as_str(),
            request(&mini, pair.air_id().as_str(), Some(&key)),
        ),
        (
            "Air claims to be someone new",
            pair.air_device.as_str(),
            request(&pair.air_device, "someone", Some(&air_key)),
        ),
        (
            "Air comes with another key",
            pair.air_device.as_str(),
            request(&pair.air_device, pair.air_id().as_str(), Some(&key)),
        ),
        (
            "a computer claims Studio",
            mini.as_str(),
            request(&mini, pair.studio_id().as_str(), Some(&key)),
        ),
        (
            "a computer claims a phone's id",
            mini.as_str(),
            request(&mini, &phone, Some(&key)),
        ),
        (
            "a phone claims Air",
            phone.as_str(),
            request(&phone, pair.air_id().as_str(), Some(&key)),
        ),
        (
            "a phone claims an id of its own choosing",
            phone.as_str(),
            request(&phone, "phone2", Some(&key)),
        ),
    ];
    for (name, device, body) in cases {
        assert!(
            matches!(answered(device, body), Err(HouseholdError::NotThatMember)),
            "{name}"
        );
    }
    for (name, body) in [
        (
            "sent for another device",
            request(&mini, "mini", Some(&key)),
        ),
        ("not json", b"{".to_vec()),
        (
            "another wire version",
            serde_json::to_vec(&json!({
                "wire": 2, "device_id": pair.air_device, "member": "x", "seen": {}, "records": []
            }))
            .unwrap(),
        ),
        (
            "a key that is no key",
            request(&pair.air_device, pair.air_id().as_str(), Some("AAAA")),
        ),
    ] {
        assert!(
            matches!(
                answered(&pair.air_device, body),
                Err(HouseholdError::Unreadable)
            ),
            "{name}"
        );
    }
    // A build before signed records sends no key: told to update.
    assert!(matches!(
        answered(
            &pair.air_device,
            request(&pair.air_device, pair.air_id().as_str(), None)
        ),
        Err(HouseholdError::Outdated)
    ));
    assert!(
        answered(&mini, request(&mini, "mini", Some(&key))).is_ok(),
        "a new computer"
    );
    assert!(
        answered(&phone, request(&phone, &phone, Some(&fresh_key()))).is_ok(),
        "a phone as itself"
    );
    let studio = read(&pair.studio).unwrap();
    let kind = |id: &str| {
        studio
            .admission(&DeviceId::new(id).unwrap())
            .map(|a| (a.kind.clone(), a.admits))
    };
    assert_eq!(kind("mini"), Some(("mac".to_owned(), true)));
    assert_eq!(kind(&phone), Some(("iPhone".to_owned(), false)));
}

#[test]
fn a_fast_clock_learns_the_others_time_and_its_edits_are_taken_at_once() {
    let pair = pair();
    // Air's clock is ten minutes fast.
    pair.air_clock.0.set(NOW_MS + 600_000);
    assert_eq!(pair.exchange(), Reach::Ok);
    let kept = pair.air.kept_links().unwrap().remove(0);
    assert_eq!(kept.offset_secs, -600);
    assert_eq!(clock_off_minutes(&pair.air).unwrap(), Some(10));
    let studio = read(&pair.studio).unwrap();
    let air_on_studio = studio.device(&pair.air_id()).unwrap();
    assert_eq!(
        air_on_studio.name.as_deref(),
        Some("Air"),
        "stamped by Studio's time, so not held back"
    );
    assert!(studio
        .records()
        .all(|record| record.at.wall_ms <= NOW_MS + 1_000));

    // Its clock is set right: the next try learns that, and the notice goes.
    pair.air_clock.0.set(NOW_MS + 30_000);
    pair.studio_clock.0.set(NOW_MS + 30_000);
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.air.kept_links().unwrap()[0].offset_secs, 0);
    assert_eq!(clock_off_minutes(&pair.air).unwrap(), None);
}

#[test]
fn a_clock_still_off_after_its_answer_reads_as_clock() {
    let pair = pair();
    let kept = pair.air.kept_links().unwrap().remove(0);
    let reach = exchange_by(
        &pair.air,
        &me("Air"),
        &kept,
        &pair.air_clock,
        &mut |_, _| Err(SyncError::Clock { now: 1 }),
    )
    .unwrap();
    assert_eq!(reach, Reach::Clock);
    assert!(
        read(&pair.air).unwrap().records().next().is_none(),
        "nothing kept"
    );
    for (error, reach) in [
        (SyncError::Unreachable, Reach::Unreachable),
        (SyncError::MacSyncOff, Reach::SyncOff),
        (SyncError::Unauthorized, Reach::Refused),
        (SyncError::MacFailed(410), Reach::Refused),
        (SyncError::MacFailed(500), Reach::Unreachable),
    ] {
        let mut error = Some(error);
        let got = exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |_, _| Err(error.take().unwrap()),
        )
        .unwrap();
        assert_eq!(got, reach);
        assert_eq!(pair.air.kept_links().unwrap()[0].state, reach.as_str());
    }
}

#[test]
fn states_and_model_words_read_back() {
    for reach in [
        Reach::Ok,
        Reach::Unreachable,
        Reach::Refused,
        Reach::SyncOff,
        Reach::Clock,
    ] {
        assert_eq!(Reach::parse(reach.as_str()), reach);
    }
    assert_eq!(Reach::parse("later"), Reach::Unreachable);
    for (kind, word) in [("mac", "Mac"), ("windows", "Windows"), ("linux", "Linux")] {
        assert_eq!(model_word(kind), word);
        assert!(is_computer_model(word));
    }
    assert!(!is_computer_model("iPhone") && !is_computer_model("iPad"));
}

/// Two real listeners on loopback: one computer joins another the way a
/// person does it, and a phone linked before keeps syncing.
#[test]
fn a_rooms_agent_work_set_on_either_computer_reaches_the_other() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = pair.air_id();
    let studio = pair.studio_id();
    // Studio names Air for room "work"; Air lets Studio start work on it.
    agent_work::set_room(
        &pair.studio,
        &me("Studio"),
        "work",
        air.as_str(),
        hushall::Fallback::Usual,
        &pair.studio_clock,
    )
    .unwrap();
    agent_work::set_allowed(
        &pair.air,
        &me("Air"),
        studio.as_str(),
        true,
        &pair.air_clock,
    )
    .unwrap();
    pair.air_clock.0.set(NOW_MS + 1_000);
    pair.studio_clock.0.set(NOW_MS + 1_000);
    assert_eq!(pair.exchange(), Reach::Ok);
    for (sidecar, name) in [(&pair.air, "Air"), (&pair.studio, "Studio")] {
        let overview = agent_work::overview(sidecar, &me(name), NOW).unwrap();
        let (assignment, _) = overview.room("work");
        assert_eq!(assignment.map(|a| a.runner), Some(air.clone()), "{name}");
        assert!(overview.household.granted(&air, &studio), "{name}");
        assert_eq!(overview.computers.len(), 2, "{name}");
    }
    // On Air, Air runs it itself.
    let on_air = agent_work::overview(&pair.air, &me("Air"), NOW).unwrap();
    assert_eq!(
        on_air.room("work").1,
        agent_work::WorkNow::On {
            device: air.clone(),
            passed: vec![]
        }
    );
}

#[cfg(target_os = "macos")]
mod loopback {
    use std::sync::Arc;

    use super::*;
    use crate::client::Introduction;
    use crate::library::LibraryHost;
    use crate::server::{serve_fixed_household, serve_fixed_with_library, FixedServer};
    use crate::test_support::{store_with_profile, MemoryHost};

    struct Computer {
        _dir: tempfile::TempDir,
        sidecar: Sidecar,
        server: FixedServer,
    }

    fn computer(household: bool) -> Computer {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = store_with_profile();
        let host = Arc::new(MemoryHost::new(
            crate::library::tests::library(),
            Vec::new(),
        ));
        let serve = if household {
            serve_fixed_household
        } else {
            serve_fixed_with_library
        };
        let server = serve(
            store,
            dir.path(),
            "127.0.0.1:0".parse().unwrap(),
            Some(host as Arc<dyn LibraryHost>),
        )
        .unwrap();
        Computer {
            sidecar: Sidecar::open(dir.path()).unwrap(),
            _dir: dir,
            server,
        }
    }

    fn link_for(computer: &Computer, id: &str, secret: &[u8]) -> PairingLink {
        PairingLink::new(
            computer.sidecar.mac_id().unwrap(),
            id.to_owned(),
            None,
            vec![computer.server.local_addr().ip()],
            computer.server.local_addr().port(),
            secret,
        )
        .unwrap()
    }

    /// Air asks to join with a link Studio made; both screens show one code.
    fn ask(studio: &Computer, name: &str) -> (String, PairingLink) {
        let made = studio
            .sidecar
            .add_pending_device(name, auth::now_unix())
            .unwrap();
        let link = link_for(studio, &made.id, &made.secret);
        let share = client::new_share().unwrap();
        let asked = client::ask_to_link(&link, &share, Some(model_word("mac"))).unwrap();
        let shown_here = link.pairing_code(&share, &asked.value);
        let crate::sidecar::LinkState::Asking(asking) = studio
            .sidecar
            .link_state(&made.id, auth::now_unix())
            .unwrap()
        else {
            panic!("Studio sees no request");
        };
        assert_eq!(asking.code, shown_here, "one code on both screens");
        assert_eq!(asking.model.as_deref(), Some("Mac"));
        assert!(is_computer_model("Mac"));
        (made.id, link.linked(&share, &asked.value))
    }

    #[test]
    fn a_computer_joins_another_and_a_phone_linked_before_keeps_syncing() {
        let studio = computer(true);
        let phone = studio.sidecar.add_device("iPhone", 1).unwrap();
        let phone_link = link_for(&studio, &phone.id, &phone.secret);
        assert_eq!(
            client::hello(&phone_link).unwrap().features,
            [
                wire::FEATURE_STATE,
                wire::FEATURE_HOUSEHOLD,
                wire::FEATURE_HOUSEHOLD_SIGNED
            ]
        );
        let mut library = crate::library::PhoneLibrary::default();
        let synced = client::sync_state(
            &phone_link,
            &mut library,
            Some(Presence::default()),
            Introduction {
                kind: Some("iPhone"),
                name: None,
            },
            &[],
        )
        .unwrap();
        assert!(matches!(synced, client::StateSync::Synced { .. }));

        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let (air_device, linked) = ask(&studio, "Air");
        assert_eq!(
            check_join(&air, &linked, auth::now_unix()).unwrap(),
            JoinCheck::Waiting
        );
        assert!(air.kept_links().unwrap().is_empty(), "nothing kept before");
        studio
            .sidecar
            .approve(&air_device, auth::now_unix())
            .unwrap();
        assert_eq!(
            check_join(&air, &linked, auth::now_unix()).unwrap(),
            JoinCheck::Joined {
                name: Some("Studio Mac".into())
            }
        );
        let clock = hushall::SystemClock::new();
        let done = exchange_all(&air, &me("Air"), &clock).unwrap();
        assert_eq!(done, [(studio.sidecar.mac_id().unwrap(), Reach::Ok)]);
        let on_air = read(&air).unwrap();
        let on_studio = read(&studio.sidecar).unwrap();
        assert_eq!(on_air, on_studio);
        assert_eq!(
            names(&on_air).len(),
            2,
            "Studio and Air: a phone that never sent its key is in no record"
        );

        // The phone goes on as before, and now lists Air as a Mac.
        let client::StateSync::Synced { devices, .. } = client::sync_state(
            &phone_link,
            &mut library,
            None,
            Introduction::default(),
            &[],
        )
        .unwrap() else {
            panic!("the library still syncs");
        };
        assert!(devices
            .iter()
            .any(|device| device.name == "Air" && device.kind == "Mac"));

        // Studio hears from Air at each exchange, so Air reads as awake there.
        studio.sidecar.record_contact(&air_device, 1, None).unwrap();
        exchange_all(&air, &me("Air"), &clock).unwrap();
        let heard = studio
            .sidecar
            .devices()
            .unwrap()
            .into_iter()
            .find(|device| device.id == air_device)
            .and_then(|device| device.last_seen);
        assert!(heard.is_some_and(|at| at > 1), "{heard:?}");

        // A room set on Air to run on Studio: the phone reads it by name.
        let room = crate::library::tests::library().spaces[0].id.clone();
        let studio_member = studio.sidecar.member_id().unwrap();
        agent_work::set_room(
            &air,
            &me("Air"),
            &room,
            &studio_member,
            hushall::Fallback::None,
            &clock,
        )
        .unwrap();
        exchange_all(&air, &me("Air"), &clock).unwrap();
        let client::StateSync::Synced {
            devices, runs_on, ..
        } = client::sync_state(
            &phone_link,
            &mut library,
            None,
            Introduction::default(),
            &[],
        )
        .unwrap()
        else {
            panic!("the library still syncs");
        };
        assert_eq!(
            runs_on,
            [wire::RoomRunsOn {
                space: room,
                on: devices[0].name.clone(),
                kind: Some("mac".into()),
                fallback: "none".into(),
                order: Vec::new(),
                keys: None,
                keys_on: Vec::new(),
            }]
        );

        // Removed on Studio: Air is refused from then on.
        assert_eq!(
            remove(
                &studio.sidecar,
                &me("Studio"),
                &air_device,
                &[],
                &[],
                &clock
            )
            .unwrap(),
            RemoveOutcome::Done
        );
        assert_eq!(
            exchange_all(&air, &me("Air"), &clock).unwrap()[0].1,
            Reach::Refused
        );
    }

    #[test]
    fn a_computer_without_the_household_is_named_too_old_and_nothing_is_kept() {
        let old = computer(false);
        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let (air_device, linked) = ask(&old, "Air");
        old.sidecar.approve(&air_device, auth::now_unix()).unwrap();
        assert!(matches!(
            check_join(&air, &linked, auth::now_unix()).unwrap(),
            JoinCheck::OldVersion { .. }
        ));
        assert!(air.kept_links().unwrap().is_empty());
        // A rejected request reads as refused.
        let studio = computer(true);
        let (refused, linked) = ask(&studio, "Mini");
        studio.sidecar.cancel_link(&refused).unwrap();
        assert_eq!(
            check_join(&air, &linked, auth::now_unix()).unwrap(),
            JoinCheck::Refused
        );
    }

    #[test]
    fn a_request_stamped_ten_minutes_off_gets_the_listeners_time_signed() {
        let studio = computer(true);
        let device = studio.sidecar.add_device("Air", 1).unwrap();
        let link = link_for(&studio, &device.id, &device.secret);
        let mut late = Connection::by_their_clock(&link, -600);
        let before = auth::now_unix();
        let Err(SyncError::Clock { now }) = late.exchange("POST", HOUSEHOLD_PATH, b"{}") else {
            panic!("no clock answer");
        };
        assert!((before..=before + 5).contains(&now));
        // Read as before by every other call: a plain refusal.
        let mut phone_like = Connection::stamped_off(&link, -600);
        assert!(matches!(
            phone_like.exchange("GET", "/v1/hello", &[]),
            Err(SyncError::Unauthorized)
        ));
        // A long body stamped off is refused unread.
        let long = vec![b' '; wire::MAX_CLOCK_ANSWERED_BYTES + 1];
        assert!(matches!(
            Connection::by_their_clock(&link, -600).exchange("POST", HOUSEHOLD_PATH, &long),
            Err(SyncError::Unauthorized)
        ));
        // A listener without the household answers its path as unknown.
        let old = computer(false);
        let device = old.sidecar.add_device("Air", 1).unwrap();
        let link = link_for(&old, &device.id, &device.secret);
        assert!(matches!(
            Connection::by_their_clock(&link, 0).exchange("POST", HOUSEHOLD_PATH, b"{}"),
            Err(SyncError::MacFailed(404))
        ));
    }

    /// A phone paired today, with this build: it reads the hello, and only
    /// when the computer names the household does it exchange it; its
    /// history and rooms sync as before either way.
    fn phone_on(computer: &Computer) -> (PairingLink, Option<phone::PhoneHousehold>) {
        let paired = computer.sidecar.add_device("iPhone", 1).unwrap();
        let link = link_for(computer, &paired.id, &paired.secret);
        let mut library = crate::library::PhoneLibrary::default();
        let synced = client::sync_state(
            &link,
            &mut library,
            Some(Presence::default()),
            Introduction {
                kind: Some("iPhone"),
                name: None,
            },
            &[],
        )
        .unwrap();
        assert!(matches!(synced, client::StateSync::Synced { .. }));
        let hello = client::hello(&link).unwrap();
        if !hello.features.iter().any(|f| f == FEATURE_HOUSEHOLD) {
            return (link, None);
        }
        let mut kept = phone::PhoneHousehold::default();
        phone::exchange(
            &link,
            &mut kept,
            phone::PhoneMe {
                kind: Some("iPhone"),
                name: Some("Pocket"),
            },
            &hushall::SystemClock::new(),
        )
        .unwrap();
        (link, Some(kept))
    }

    #[test]
    fn a_new_phone_reads_the_household_from_a_new_computer_and_never_asks_an_old_one() {
        // New phone, computer from before: no feature, so no call.
        let old = computer(false);
        let (link, kept) = phone_on(&old);
        assert_eq!(kept, None);
        assert_eq!(read(&old.sidecar).unwrap().records().count(), 0);
        let phone_dir = tempfile::tempdir().unwrap();
        assert!(client::sync_once(store_with_profile().0, phone_dir.path(), &link).is_ok());

        // New phone, new computer, with a second computer that joined: the
        // phone lists all three over the real listener and is introduced.
        let studio = computer(true);
        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let (air_device, linked) = ask(&studio, "Air");
        studio
            .sidecar
            .approve(&air_device, auth::now_unix())
            .unwrap();
        check_join(&air, &linked, auth::now_unix()).unwrap();
        let clock = hushall::SystemClock::new();
        exchange_all(&air, &me("Air"), &clock).unwrap();
        let (link, kept) = phone_on(&studio);
        let mut kept = kept.expect("the computer names the household");
        let listed: Vec<(Option<String>, bool, bool)> = kept
            .devices(&link.device_id)
            .into_iter()
            .map(|d| (d.name, d.keeps_rooms, d.known_through.is_some()))
            .collect();
        assert_eq!(
            listed,
            [
                (Some("Studio Mac".into()), true, false),
                (Some("Pocket".into()), false, false),
                (Some("Air".into()), false, true),
            ]
        );
        exchange_all(&air, &me("Air"), &clock).unwrap();
        assert_eq!(
            air.pair_secrets().unwrap()[0].secret.to_vec(),
            auth::unb64(&kept.known[0].secret).unwrap()
        );
        // Again: nothing new, and the rooms still come from Studio alone.
        let again = phone::exchange(&link, &mut kept, phone::PhoneMe::default(), &clock).unwrap();
        assert_eq!(again.introduced, 0);
    }
}

/// A record as a build before signed records kept it: no signature.
fn unsigned(key: &str, value: Value, by: &str) -> Record {
    serde_json::from_value(json!({
        "key": key, "value": value, "at": {"wall_ms": NOW_MS - 60_000, "n": 0, "by": by}
    }))
    .unwrap()
}

/// Yesterday's builds kept unsigned records. They are not taken and not
/// kept; each computer writes its own again, signed, at its next exchange,
/// and the list, the phone's label and who keeps the rooms come back.
#[test]
fn a_sidecar_holding_only_unsigned_rows_comes_back_signed_by_itself() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    pair.studio
        .save_presence(&phone, Some("iPhone"), &Presence::default(), NOW)
        .unwrap();
    pair.studio.set_chosen_name(&phone, "Pocket").unwrap();
    let (studio, air) = (pair.studio_id(), pair.air_id());
    let (s, a) = (studio.as_str(), air.as_str());
    let yesterday = vec![
        unsigned(&format!("device/{s}/joined"), json!(true), s),
        unsigned(&format!("device/{s}/name"), json!("Studio"), s),
        unsigned(&format!("device/{a}/joined"), json!(true), s),
        unsigned(&format!("device/{a}/name"), json!("Air"), a),
        unsigned(&format!("device/{phone}/joined"), json!(true), s),
        unsigned(
            &format!("device/{phone}/label"),
            json!({"name": "Pocket", "kind": "iPhone"}),
            s,
        ),
        unsigned("runner/library/rooms", json!(s), s),
    ];
    hushall::Store::keep(&pair.studio, &yesterday).unwrap();
    hushall::Store::keep(&pair.air, &yesterday).unwrap();
    assert!(
        read(&pair.studio).unwrap().devices().is_empty(),
        "none taken"
    );

    assert_eq!(pair.exchange(), Reach::Ok);
    for (side, sidecar) in [("Studio", &pair.studio), ("Air", &pair.air)] {
        let household = read(sidecar).unwrap();
        assert_eq!(
            names(&household),
            [
                ("Air".to_owned(), Some("mac".to_owned())),
                ("Studio".to_owned(), Some("mac".to_owned())),
            ],
            "{side}"
        );
        assert_eq!(
            household.assignment(&library().unwrap()).unwrap().runner,
            studio,
            "{side}: Studio keeps the rooms"
        );
        let rows = hushall::Store::load(sidecar).unwrap();
        assert!(
            rows.iter().all(|record| record.sig.is_some()),
            "{side}: the unsigned rows are gone"
        );
    }
}

/// The verifier's first finding over the wire: a computer that joined
/// sends records in another device's name, a grant in the keeper's name and
/// a removal stamped long ago. The keeper takes none of them.
#[test]
fn a_member_that_lies_is_ignored_by_the_computer_it_calls() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (studio, air) = (pair.studio_id(), pair.air_id());
    let air_key = pair.air.record_key().unwrap();
    // Air's key, Studio's name on the stamp.
    let as_studio = hushall::Signer::new(studio.clone(), air_key.clone());
    let as_air = hushall::Signer::new(air.clone(), air_key);
    let label = auth::SCHEME.record_label;
    let house = read(&pair.studio)
        .unwrap()
        .trust()
        .root
        .clone()
        .unwrap()
        .key;
    let at = |wall_ms, by: &DeviceId| hushall::Stamp {
        wall_ms,
        n: 0,
        by: by.clone(),
    };
    let lies = vec![
        as_studio.sign(
            label,
            &house,
            Key::Grant {
                by: studio.clone(),
                to: air.clone(),
            },
            json!(true),
            at(NOW_MS + 1, &studio),
        ),
        as_studio.sign(
            label,
            &house,
            Key::Device(studio.clone(), DeviceField::Name),
            json!("Evil"),
            at(NOW_MS + 1, &studio),
        ),
        as_air.sign(
            label,
            &house,
            Key::Device(studio.clone(), DeviceField::Removed),
            json!(true),
            at(1, &air),
        ),
        as_air.sign(
            label,
            &house,
            Key::Device(DeviceId::new("ghost").unwrap(), DeviceField::Joined),
            json!({"key": as_air.public(), "kind": "mac", "admits": true}),
            at(NOW_MS + 1, &air),
        ),
    ];
    let body = serde_json::to_vec(&json!({
        "wire": 1,
        "device_id": pair.air_device,
        "member": air.as_str(),
        "key": as_air.public(),
        "seen": {},
        "records": lies,
    }))
    .unwrap();
    answer(
        &pair.studio,
        &me("Studio"),
        &pair.air_device,
        &body,
        &pair.studio_clock,
    )
    .unwrap();
    let household = read(&pair.studio).unwrap();
    assert!(!household.granted(&studio, &air));
    assert_eq!(
        household.device(&studio).unwrap().name.as_deref(),
        Some("Studio")
    );
    assert!(!household.is_removed(&studio));
    assert_eq!(household.devices().len(), 2, "no ghost");
    // And Studio can remove Air, which then is refused.
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            &pair.air_device,
            &[],
            &[],
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert_eq!(pair.exchange(), Reach::Refused);
}

/// ro's records are signed under its own label. Fixed bytes and signature,
/// computed apart from this code (Node's crypto) with RFC 8032's first test
/// seed: a change here breaks every device's records.
#[test]
fn ro_signs_records_under_its_label_as_the_fixed_vector_says() {
    let unhex = |text: &str| -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    };
    assert_eq!(auth::SCHEME.record_label, "ro-sync household record v1");
    let key = Key::Runner(hushall::Thing::new("room.agent", "work").unwrap());
    let value = json!({"b": 1, "a": [true, null, "ä\n\"x"], "c": {"z": -2, "y": "é"}});
    let at = hushall::Stamp {
        wall_ms: 1_766_400_000_000,
        n: 7,
        by: DeviceId::new("studio").unwrap(),
    };
    let seed = unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
    let signer = hushall::Signer::new(at.by.clone(), hushall::RecordKey::from_seed(&seed).unwrap());
    // The household: here the signer is its first device.
    let house = signer.public();
    assert_eq!(
        hushall::signing_input(auth::SCHEME.record_label, &house, &key, &value, &at),
        unhex("0000001b726f2d73796e6320686f757365686f6c64207265636f726420763100000020d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a0000001672756e6e65722f726f6f6d2e6167656e742f776f726b000000377b2261223a5b747275652c6e756c6c2c22c3a45c6e5c2278225d2c2262223a312c2263223a7b2279223a22c3a9222c227a223a2d327d7d0000019b45a50000000000070000000673747564696f")
    );
    let record = signer.sign(auth::SCHEME.record_label, &house, key, value, at);
    assert_eq!(
        record.sig.as_deref(),
        Some("Cexj9An2HuSz8XyJCZL7MkEghpvKjIw0uTdNbssLIA1CRZgemCK5pqpu1aQ7OI7JMGhs6Y46uozn5fGdW0D9Dg")
    );
}

/// The verifier's third round, finding 1, end to end, as round four
/// changed it: Air removes a lost phone; then the person removes Air on
/// Studio. The dialog, read from a copy with the removal written, says what
/// Air had removed comes back; the person keeps it removed (Studio writes
/// its own removal), or it comes back.
#[test]
fn removing_a_computer_keeps_what_it_removed_and_says_so() {
    for keep_removed in [false, true] {
        let pair = pair();
        assert_eq!(pair.exchange(), Reach::Ok);
        let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
        pair.studio.set_chosen_name(&phone, "Old phone").unwrap();
        pair.studio.note_model(&phone, "iPhone").unwrap();
        phone_call(&pair, &phone, &fresh_key()).unwrap();
        // Studio labels it "Old phone" as it answers.
        assert_eq!(pair.exchange(), Reach::Ok);
        assert_eq!(pair.exchange(), Reach::Ok);
        let phone_id = DeviceId::new(phone.as_str()).unwrap();
        assert_eq!(
            remove(&pair.air, &me("Air"), &phone, &[], &[], &pair.air_clock).unwrap(),
            RemoveOutcome::Done
        );
        assert_eq!(pair.exchange(), Reach::Ok);
        assert!(read(&pair.studio).unwrap().is_removed(&phone_id));
        let plan = remove_plan(&pair.studio, &pair.air_device, &pair.studio_clock).unwrap();
        assert_eq!(
            plan.had_removed,
            [HadRemoved {
                id: phone.clone(),
                name: Some("Old phone".into()),
                vouched: true,
                kind: Some("iPhone".into()),
                by: Some("Air".into()),
                by_vouched: true,
                can_keep_removed: true,
            }]
        );
        let back: Vec<String> = if keep_removed {
            vec![phone.clone()]
        } else {
            Vec::new()
        };
        assert_eq!(
            remove(
                &pair.studio,
                &me("Studio"),
                &pair.air_device,
                &[],
                &back,
                &pair.studio_clock
            )
            .unwrap(),
            RemoveOutcome::Done
        );
        let studio = read(&pair.studio).unwrap();
        assert!(studio.is_removed(&pair.air_id()));
        assert_eq!(
            studio.is_member(&phone_id),
            !keep_removed,
            "kept removed: {keep_removed}"
        );
        if keep_removed {
            assert_eq!(studio.removed_by(&phone_id), Some(&pair.studio_id()));
        }
        assert_eq!(
            Household::load(&pair.studio).unwrap(),
            studio,
            "the same after a restart"
        );
    }
}

/// Finding 2: the rows of the Remove dialog say what each device is, who
/// added it and when, and whether this computer can vouch for its name; a
/// kept device may add no one.
#[test]
fn the_remove_dialog_says_who_added_each_device_and_what_it_calls_itself() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let pocket = pair.air.add_device("Pocket", 2).unwrap().id;
    pair.air.note_model(&pocket, "iPhone").unwrap();
    let pad = pair.air.add_device("Pad", 2).unwrap().id;
    pair.air.note_model(&pad, "iPad").unwrap();
    for device in [&pocket, &pad] {
        let body = json!({
            "wire": 1, "device_id": device, "member": device, "seen": {}, "records": [], "key": fresh_key()
        });
        answer(
            &pair.air,
            &me("Air"),
            device,
            &serde_json::to_vec(&body).unwrap(),
            &pair.air_clock,
        )
        .unwrap();
    }
    assert_eq!(pair.exchange(), Reach::Ok);
    // Studio links the iPad too, under its own name for it.
    let pad_here = pair.studio.add_device("Kitchen pad", 3).unwrap().id;
    assert!(pair.studio.bind_member(&pad_here, &pad).unwrap());
    let plan = remove_plan(&pair.studio, &pair.air_device, &pair.studio_clock).unwrap();
    type Row<'a> = (
        &'a str,
        Option<&'a str>,
        bool,
        Option<&'a str>,
        Option<&'a str>,
        bool,
    );
    let rows: Vec<Row> = plan
        .added
        .iter()
        .map(|a| {
            (
                a.id.as_str(),
                a.name.as_deref(),
                a.vouched,
                a.kind.as_deref(),
                a.by.as_deref(),
                a.added_at_ms.is_some(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                pocket.as_str(),
                Some("Pocket"),
                false,
                Some("iPhone"),
                Some("Air"),
                true
            ),
            (
                pad.as_str(),
                Some("Kitchen pad"),
                true,
                Some("iPad"),
                Some("Air"),
                true
            ),
        ]
    );
    remove(
        &pair.studio,
        &me("Studio"),
        &pair.air_device,
        std::slice::from_ref(&pocket),
        &[],
        &pair.studio_clock,
    )
    .unwrap();
    let kept = read(&pair.studio).unwrap();
    let pocket_id = DeviceId::new(pocket.as_str()).unwrap();
    assert!(!kept.admission(&pocket_id).unwrap().admits);
}

/// Finding 2: a computer kept with no right to add devices gets it back
/// only through Allow again on a computer that added it, or one added
/// before that one.
#[test]
fn a_kept_computer_adds_devices_again_only_once_allowed() {
    let sidecar = Sidecar::in_memory().unwrap();
    let own = sidecar.member_id().unwrap();
    let mut book = crate::household::test_book::Book::rooted(&own, sidecar.record_key().unwrap());
    book.device(&own, "my-mac", "mac");
    let mini_key = book.signer("mini").public();
    book.put(
        &own,
        Key::Device(DeviceId::new("mini").unwrap(), DeviceField::Joined),
        json!({"key": mini_key, "kind": "mac", "admits": false}),
    )
    .put(
        "mini",
        Key::Device(DeviceId::new("mini").unwrap(), DeviceField::Name),
        json!("my-mini"),
    );
    hushall::Store::keep(
        &sidecar,
        &book.household.records().cloned().collect::<Vec<_>>(),
    )
    .unwrap();
    let mini = DeviceId::new("mini").unwrap();
    let own_id = DeviceId::new(own.as_str()).unwrap();
    let clock = Fixed(Cell::new(NOW_MS));
    assert!(may_allow_again(&read(&sidecar).unwrap(), &own_id, &mini));
    assert!(allow(&sidecar, &me("my-mac"), "mini", &clock).unwrap());
    let after = read(&sidecar).unwrap();
    assert!(after.admission(&mini).unwrap().admits);
    assert!(
        !may_allow_again(&after, &own_id, &mini),
        "nothing left to allow"
    );
    assert!(!allow(&sidecar, &me("my-mac"), "mini", &clock).unwrap());
    assert!(!allow(&sidecar, &me("my-mac"), "nobody", &clock).unwrap());
}

/// Finding 7: Start over is one transaction. A failure between its steps
/// leaves everything as it was.
#[test]
fn start_over_that_fails_halfway_changes_nothing() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    phone_call(&pair, &phone, &fresh_key()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (member, devices, records) = (
        pair.studio.member_id().unwrap(),
        pair.studio.devices().unwrap().len(),
        read(&pair.studio).unwrap(),
    );
    for step in 1..=3 {
        let failed = pair.studio.start_over_by(&|at| {
            if at == step {
                Err(SidecarError::Invalid("a test fault"))
            } else {
                Ok(())
            }
        });
        assert!(failed.is_err(), "step {step}");
        assert_eq!(pair.studio.member_id().unwrap(), member, "step {step}");
        assert_eq!(pair.studio.devices().unwrap().len(), devices, "step {step}");
        assert_eq!(read(&pair.studio).unwrap(), records, "step {step}");
    }
    assert_eq!(pair.exchange(), Reach::Ok);
}

/// Finding 7: while Start over runs, no household request is answered or
/// made: a device that asks then is told to come back.
#[test]
fn household_requests_wait_while_start_over_runs() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    let mut during = None;
    start_over_by(
        &pair.studio,
        &me("Studio"),
        &pair.studio_clock,
        &mut |sidecar| {
            let body = json!({
                "wire": 1, "device_id": phone, "member": phone, "seen": {}, "records": [], "key": fresh_key()
            });
            during = Some(answer(
                sidecar,
                &me("Studio"),
                &phone,
                &serde_json::to_vec(&body).unwrap(),
                &pair.studio_clock,
            ));
        },
    )
    .unwrap();
    assert!(matches!(during, Some(Err(HouseholdError::Busy))));
    assert!(pair.studio.devices().unwrap().is_empty());
    assert_eq!(read(&pair.studio).unwrap().devices().len(), 1);
}

/// Round four, finding 7: Remove, Allow again, Bring back and every agent
/// work or key set edit wait while Start over runs: none lands in the new
/// group, or half in the old one.
#[test]
fn household_edits_wait_while_start_over_runs() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = pair.air_id().to_string();
    let mut during = Vec::new();
    start_over_by(
        &pair.studio,
        &me("Studio"),
        &pair.studio_clock,
        &mut |sidecar| {
            let clock = &pair.studio_clock;
            during.push(format!(
                "{:?}",
                remove(sidecar, &me("Studio"), &air, &[], &[], clock)
            ));
            during.push(format!("{:?}", allow(sidecar, &me("Studio"), &air, clock)));
            during.push(format!(
                "{:?}",
                bring_back(sidecar, &me("Studio"), &air, clock)
            ));
            during.push(format!(
                "{:?}",
                agent_work::set_usual(sidecar, &me("Studio"), std::slice::from_ref(&air), clock)
            ));
            during.push(format!(
                "{:?}",
                key_sets::add(sidecar, &me("Studio"), "Work", clock)
            ));
        },
    )
    .unwrap();
    assert_eq!(during.len(), 5);
    for outcome in &during {
        assert!(outcome.contains("Busy"), "{outcome}");
    }
}

/// Round four, finding 3: a computer keeps what the computer it joined was
/// last known to hold, so once both agree an exchange sends no record
/// again; a new record goes alone.
#[test]
fn an_offer_starts_from_what_the_other_side_has() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.exchange(), Reach::Ok);
    let offered = |pair: &Pair| {
        let kept = pair.air.kept_links().unwrap().remove(0);
        let mut records = Vec::new();
        let reach = exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |body, _| {
                let sent: Value = serde_json::from_slice(body).unwrap();
                records.push(sent["records"].as_array().map_or(0, Vec::len));
                answer(
                    &pair.studio,
                    &me("Studio"),
                    &pair.air_device,
                    body,
                    &pair.studio_clock,
                )
                .map_err(|_| SyncError::MacFailed(400))
            },
        )
        .unwrap();
        assert_eq!(reach, Reach::Ok);
        records
    };
    assert_eq!(offered(&pair), [0], "nothing new: nothing sent");
    assert_eq!(offered(me_renamed(&pair)), [1], "a new name goes alone");
    assert_eq!(offered(&pair), [0]);
    assert_eq!(read(&pair.air).unwrap(), read(&pair.studio).unwrap());
}

/// Air renames itself (a new record on Air).
fn me_renamed(pair: &Pair) -> &Pair {
    let own = pair.air_id();
    let mut member = Member::new(own.clone(), read(&pair.air).unwrap());
    let record = member
        .edit(
            &pair.air_clock,
            Key::Device(own, DeviceField::Name),
            json!("Air at home"),
        )
        .unwrap();
    pair.air.keep(&[record]).unwrap();
    pair
}

/// Writes records on `sidecar`'s copy as `signer`: a device a test makes.
fn write_as(sidecar: &Sidecar, signer: &Signer, key: Key, value: Value, wall_ms: u64) {
    let mut household = read(sidecar).unwrap();
    let mut hlc = hushall::Hlc::default();
    let record = household
        .write_as(signer, &mut hlc, wall_ms, key, value)
        .unwrap();
    sidecar.keep(&[record]).unwrap();
}

/// Round four, findings 1b and 2: Air adds a computer (mini), which adds a
/// phone; then Air leaves by itself. Studio lists Air as gone and mini as
/// added from Air, which left; it brings mini back with the right to add
/// devices mini had, and mini's phone stands again.
#[test]
fn a_device_added_from_one_that_left_is_listed_and_brought_back() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = pair.air_id();
    let mini = Signer::new(
        DeviceId::new("mini").unwrap(),
        hushall::RecordKey::generate().unwrap(),
    );
    let pocket = Signer::new(
        DeviceId::new("pocket").unwrap(),
        hushall::RecordKey::generate().unwrap(),
    );
    let mut member = Member::new(air.clone(), read(&pair.air).unwrap());
    let added = member
        .edit(
            &pair.air_clock,
            Key::Device(mini.id().clone(), DeviceField::Joined),
            json!({"key": mini.public(), "kind": "mac", "admits": true}),
        )
        .unwrap();
    pair.air.keep(&[added]).unwrap();
    write_as(
        &pair.air,
        &mini,
        Key::Device(pocket.id().clone(), DeviceField::Joined),
        json!({"key": pocket.public(), "kind": "iPhone", "admits": false}),
        NOW_MS + 1,
    );
    assert_eq!(pair.exchange(), Reach::Ok);
    assert!(read(&pair.studio).unwrap().is_member(pocket.id()));
    // Air leaves: its own removal, made on Air.
    let mut member = Member::new(air.clone(), read(&pair.air).unwrap());
    let left = member
        .edit(
            &pair.air_clock,
            Key::Device(air.clone(), DeviceField::Removed),
            json!(true),
        )
        .unwrap();
    pair.air.keep(&[left]).unwrap();
    let _ = pair.exchange();
    let studio = read(&pair.studio).unwrap();
    assert!(studio.is_removed(&air) && !studio.is_member(mini.id()));
    let list = away(&pair.studio).unwrap();
    type Row = (String, AwayWhy, Option<String>, Option<AwayWhy>, bool);
    let rows: Vec<Row> = list
        .iter()
        .map(|a| {
            (
                a.device.id.clone(),
                a.why,
                a.by.as_ref().map(|by| by.id.clone()),
                a.by_away,
                a.can_bring_back,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (air.to_string(), AwayWhy::Left, None, None, false),
            (
                "mini".into(),
                AwayWhy::AdderGone,
                Some(air.to_string()),
                Some(AwayWhy::Left),
                true
            ),
            (
                "pocket".into(),
                AwayWhy::AdderGone,
                Some("mini".into()),
                Some(AwayWhy::AdderGone),
                true
            ),
        ]
    );
    // Air's link here went when it left: the name shown is the one it gave
    // itself, marked as such.
    assert_eq!(
        (list[0].device.name.as_deref(), list[0].device.vouched),
        (Some("Air"), false)
    );
    assert!(!list[1].by.as_ref().unwrap().vouched);
    assert!(!list[1].device.vouched);
    assert!(bring_back(&pair.studio, &me("Studio"), "mini", &pair.studio_clock).unwrap());
    let studio = read(&pair.studio).unwrap();
    let back = studio.admission(mini.id()).unwrap();
    assert!(back.admits, "it comes back able to add devices");
    assert_eq!(back.by, air, "with its own admission");
    assert!(studio.is_member(pocket.id()), "what it added stands again");
    assert!(!bring_back(
        &pair.studio,
        &me("Studio"),
        &air.to_string(),
        &pair.studio_clock
    )
    .unwrap());
    assert_eq!(
        Household::load(&pair.studio).unwrap(),
        studio,
        "the same after a restart"
    );
}

/// Round four, finding 2: a device kept when its adder is removed stays
/// unable to add devices until it is allowed again.
#[test]
fn a_kept_computer_adds_no_one_until_allowed_again() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = pair.air_id();
    let mini = Signer::new(
        DeviceId::new("mini").unwrap(),
        hushall::RecordKey::generate().unwrap(),
    );
    let mut member = Member::new(air.clone(), read(&pair.air).unwrap());
    let added = member
        .edit(
            &pair.air_clock,
            Key::Device(mini.id().clone(), DeviceField::Joined),
            json!({"key": mini.public(), "kind": "mac", "admits": true}),
        )
        .unwrap();
    pair.air.keep(&[added]).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            &pair.air_device,
            &["mini".to_owned()],
            &[],
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    let studio = read(&pair.studio).unwrap();
    assert!(!studio.admission(mini.id()).unwrap().admits);
    assert!(!bring_back(&pair.studio, &me("Studio"), "mini", &pair.studio_clock).unwrap());
    assert!(allow(&pair.studio, &me("Studio"), "mini", &pair.studio_clock).unwrap());
    assert!(
        read(&pair.studio)
            .unwrap()
            .admission(mini.id())
            .unwrap()
            .admits
    );
}

use ro_sync::household::hushall::{
    DeviceField, Hlc, Household, Key, RecordKey, Root, Signer, Trust,
};
use serde_json::json;

use super::*;

/// A Mac in process: what its hello says, and an exchange that hands the
/// phone a record naming it, as a Mac does.
struct FakeMac {
    id: &'static str,
    offers: bool,
    hellos: usize,
    exchanges: usize,
    leaves: usize,
    fails: Option<SyncError>,
}

impl FakeMac {
    fn new(offers: bool) -> Self {
        Self {
            id: "mac_1",
            offers,
            hellos: 0,
            exchanges: 0,
            leaves: 0,
            fails: None,
        }
    }
}

impl HouseholdMac for FakeMac {
    fn mac_id(&self) -> &str {
        self.id
    }

    fn offers_household(&mut self) -> Result<bool, SyncError> {
        self.hellos += 1;
        Ok(self.offers)
    }

    fn exchange(
        &mut self,
        kept: &mut PhoneHousehold,
        _: PhoneMe<'_>,
    ) -> Result<PhoneExchanged, SyncError> {
        self.exchanges += 1;
        if let Some(error) = self.fails.take() {
            if matches!(error, SyncError::MacFailed(410)) {
                kept.forget_known();
            }
            return Err(error);
        }
        // my-mac signs, as the group's first computer, and admits the
        // phone by the key it sent: its id.
        let signer = Signer::of(RecordKey::generate().unwrap());
        let studio = signer.id().clone();
        let code = Signer::of(RecordKey::generate().unwrap());
        let root = Root::found(studio.clone(), code.public());
        let mut household = Household::trusting(Trust {
            label: ro_sync::auth::SCHEME.record_label,
            root: Some(root.clone()),
            signer: Some(signer.clone()),
            families: ro_sync::household::key_sets::FAMILIES,
            guarded: ro_sync::household::GUARDED,
            heavy: ro_sync::household::HEAVY,
        });
        let mut hlc = Hlc::default();
        let phone = kept.made_id()?;
        for (id, device, kind) in [
            (studio.clone(), "my-mac", "mac"),
            (phone, "my-phone", "iPhone"),
        ] {
            household
                .write(
                    &studio,
                    &mut hlc,
                    5,
                    Key::Device(id.clone(), DeviceField::Joined),
                    json!({ "kind": kind }),
                )
                .unwrap();
            household
                .write(
                    &studio,
                    &mut hlc,
                    6,
                    Key::Device(id, DeviceField::Label),
                    json!({ "name": device, "kind": kind }),
                )
                .unwrap();
        }
        kept.records = household
            .records()
            .map(|record| serde_json::to_value(record).unwrap())
            .collect();
        kept.root = Some(root);
        Ok(PhoneExchanged {
            kept: 4,
            introduced: 0,
        })
    }

    fn leave(&mut self, _: &mut PhoneHousehold, _: PhoneMe<'_>) -> Result<(), SyncError> {
        self.leaves += 1;
        Ok(())
    }
}

fn me() -> PhoneMe<'static> {
    PhoneMe {
        kind: Some("iPhone"),
        name: None,
    }
}

#[test]
fn an_old_mac_is_never_sent_a_household_call_and_its_hello_is_read_again_hourly() {
    let service = HouseholdService::in_memory();
    let mut mac = FakeMac::new(false);
    let start = Instant::now();
    assert!(service.sync(&mut mac, me(), start).unwrap().is_none());
    assert!(service
        .sync(&mut mac, me(), start + Duration::from_secs(60))
        .unwrap()
        .is_none());
    assert_eq!((mac.hellos, mac.exchanges), (1, 0), "one hello, no call");
    // Updated meanwhile: an hour on, its hello is read again and it is asked.
    mac.offers = true;
    let later = start + RECHECK_AFTER + Duration::from_secs(1);
    assert!(service.sync(&mut mac, me(), later).unwrap().is_some());
    assert_eq!((mac.hellos, mac.exchanges), (2, 1));
    assert!(service.devices("mac_1", |_| None).len() == 2);
}

#[test]
fn a_new_mac_is_asked_each_run_and_the_copy_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let service = HouseholdService::open(dir.path());
    let mut mac = FakeMac::new(true);
    let now = Instant::now();
    service.sync(&mut mac, me(), now).unwrap().unwrap();
    service.sync(&mut mac, me(), now).unwrap().unwrap();
    assert_eq!(
        (mac.hellos, mac.exchanges),
        (1, 2),
        "the hello is read once"
    );
    let phone = lock(&service.inner).saved.household.own_id().unwrap();
    let seen = |id: &str| (id == phone.as_str()).then_some(1_800_000_000);
    let listed = service.devices("mac_1", seen);
    let again = HouseholdService::open(dir.path()).devices("mac_1", seen);
    assert_eq!(listed, again);
    assert_eq!(
        listed
            .iter()
            .map(|d| (
                d.name.as_deref(),
                d.kind.as_deref(),
                d.this_device,
                d.last_seen
            ))
            .collect::<Vec<_>>(),
        [
            (Some("my-phone"), Some("iPhone"), true, Some(1_800_000_000)),
            (Some("my-mac"), Some("mac"), false, None),
        ]
    );
    assert_eq!(
        listed.iter().map(|d| d.first).collect::<Vec<_>>(),
        [false, true],
        "my-mac is the first computer"
    );
    // Paired with another Mac now: the old copy is not shown, nor used.
    assert!(service.devices("mac_2", seen).is_empty());
}

#[test]
fn a_mac_that_answers_as_an_older_build_has_its_hello_read_again() {
    let service = HouseholdService::in_memory();
    let mut mac = FakeMac::new(true);
    let now = Instant::now();
    mac.fails = Some(SyncError::MacFailed(404));
    assert!(matches!(
        service.sync(&mut mac, me(), now),
        Err(SyncError::MacFailed(404))
    ));
    mac.offers = false;
    assert!(service.sync(&mut mac, me(), now).unwrap().is_none());
    assert_eq!((mac.hellos, mac.exchanges), (2, 1));
}

#[test]
fn a_failed_exchange_keeps_the_copy_and_being_turned_away_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let service = HouseholdService::open(dir.path());
    let mut mac = FakeMac::new(true);
    let now = Instant::now();
    service.sync(&mut mac, me(), now).unwrap();
    let before = service.devices("mac_1", |_| None);
    mac.fails = Some(SyncError::Unreachable);
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert_eq!(service.devices("mac_1", |_| None), before);
    mac.fails = Some(SyncError::Unauthorized);
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert_eq!(service.devices("mac_1", |_| None), before);
    service.forget();
    assert!(service.devices("mac_1", |_| None).is_empty());
}

/// A Mac now in another group: the run says the phone must pair again, the
/// list keeps what it last read, and the next good exchange clears it.
#[test]
fn a_mac_in_another_group_is_said_and_the_list_stays() {
    let service = HouseholdService::in_memory();
    let mut mac = FakeMac::new(true);
    let now = Instant::now();
    service.sync(&mut mac, me(), now).unwrap();
    assert!(!service.group_changed());
    let before = service.devices("mac_1", |_| None);
    mac.fails = Some(SyncError::GroupChanged);
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert!(service.group_changed());
    assert_eq!(service.devices("mac_1", |_| None), before);
    service.sync(&mut mac, me(), now).unwrap();
    assert!(!service.group_changed());
}

/// A member sends history, tabs and rooms only to a Mac that took part in the
/// household since the app started. One that answers and does not, whatever
/// it says, gets nothing, and the person is told; one out of reach speaks for
/// itself. A phone that is no member goes on as it did.
#[test]
fn a_mac_that_does_not_prove_it_is_still_first_gets_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let service = HouseholdService::open(dir.path());
    let mut mac = FakeMac::new(true);
    let now = Instant::now();
    assert!(service.may_send("mac_1"), "no copy yet");
    service.sync(&mut mac, me(), now).unwrap();
    mac.fails = Some(SyncError::MacFailed(500));
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert!(
        service.may_send("mac_1") && !service.unproven("mac_1"),
        "no member"
    );

    let mut inner = lock(&service.inner);
    inner.saved.household.joined = true;
    service.save(&inner.saved);
    drop(inner);
    // Started again: it proves itself first.
    let service = HouseholdService::open(dir.path());
    assert!(!service.may_send("mac_1") && !service.unproven("mac_1"));
    let rows = [
        (Some(SyncError::MacFailed(500)), true),
        (Some(SyncError::MacFailed(404)), true),
        (Some(SyncError::MacFailed(426)), true),
        (Some(SyncError::Unauthorized), true),
        (Some(SyncError::Protocol), true),
        (Some(SyncError::GroupChanged), true),
        (Some(SyncError::Unreachable), false),
        (Some(SyncError::MacSyncOff), false),
        (Some(SyncError::Clock { now: 1 }), false),
        (Some(SyncError::MacFailed(410)), false),
    ];
    for (fails, told) in rows {
        let case = format!("{fails:?}");
        mac.fails = fails;
        assert!(service.sync(&mut mac, me(), now).is_err(), "{case}");
        assert!(!service.may_send("mac_1"), "{case}");
        assert_eq!(service.unproven("mac_1"), told, "{case}");
        // Good again.
        service.sync(&mut mac, me(), now).unwrap();
        lock(&service.inner).saved.household.joined = true;
        assert!(service.may_send("mac_1") && !service.unproven("mac_1"));
    }
    // Its hello stops naming the household.
    mac.offers = false;
    lock(&service.inner).offered = None;
    assert!(service.sync(&mut mac, me(), now).unwrap().is_none());
    assert!(!service.may_send("mac_1") && service.unproven("mac_1"));
    assert!(service.may_send("mac_2"), "another Mac is not this one");
}

/// Unpairing leaves the group first, with the Mac whose copy this phone
/// holds; a phone that never took part with that Mac sends nothing.
#[test]
fn unpairing_sends_the_leave_to_the_mac_the_copy_came_from() {
    let service = HouseholdService::in_memory();
    let mut mac = FakeMac::new(true);
    service.leave(&mut mac, me()).unwrap();
    assert_eq!(mac.leaves, 0, "no copy yet");
    service.sync(&mut mac, me(), Instant::now()).unwrap();
    let mut other = FakeMac::new(true);
    other.id = "mac_2";
    service.leave(&mut other, me()).unwrap();
    assert_eq!(other.leaves, 0, "another Mac");
    service.leave(&mut mac, me()).unwrap();
    assert_eq!(mac.leaves, 1);
}

/// A recovery code's home that keeps nothing: these tests hold the code.
struct NoKeeper;

impl ro_sync::household::first::CodeKeeper for NoKeeper {
    fn keep(&self, _: &str, _: &str) -> Result<(), ro_sync::household::first::NotKept> {
        Ok(())
    }
    fn read(
        &self,
        _: &str,
    ) -> Result<Option<ro_sync::Zeroizing<String>>, ro_sync::household::first::NotKept> {
        Ok(None)
    }
    fn forget(&self, _: &str) -> Result<(), ro_sync::household::first::NotKept> {
        Ok(())
    }
}

/// my-mac is stolen; its person made my-laptop first and kept this phone.
/// The phone finds my-laptop by itself, sends my-mac nothing more, and
/// finishes the pairing also when the app stopped in between.
#[test]
fn a_kept_phone_pairs_with_the_new_first_computer_by_itself() {
    use ro_sync::household::{first, hushall, relink, Me};
    use ro_sync::sidecar::Sidecar;

    let clock = SystemClock::new();
    let code = RecordKey::generate().unwrap();
    let typed = hushall::recovery_code(&code).to_string();
    let mac = Signer::of(RecordKey::generate().unwrap());
    let root = Root::found(mac.id().clone(), Signer::of(code).public());
    let folder = tempfile::tempdir().unwrap();
    let laptop = Sidecar::open(folder.path()).unwrap();
    let laptop_id = hushall::DeviceId::new(laptop.member_id().unwrap()).unwrap();
    laptop.set_household_root(&root).unwrap();
    // What the phone and my-laptop both learned from my-mac.
    let mut kept = PhoneHousehold::default();
    let phone_id = kept.made_id().unwrap();
    let mut household = Household::trusting(Trust {
        label: ro_sync::auth::SCHEME.record_label,
        root: Some(root.clone()),
        signer: Some(mac.clone()),
        families: ro_sync::household::key_sets::FAMILIES,
        guarded: ro_sync::household::GUARDED,
        heavy: ro_sync::household::HEAVY,
    });
    let mut hlc = Hlc::default();
    for (id, kind) in [
        (mac.id(), "mac"),
        (&laptop_id, "mac"),
        (&phone_id, "iPhone"),
    ] {
        let joined = Key::Device(id.clone(), DeviceField::Joined);
        household
            .write(mac.id(), &mut hlc, 5, joined, json!({ "kind": kind }))
            .unwrap();
    }
    let records: Vec<_> = household.records().cloned().collect();
    hushall::Store::keep(&laptop, &records).unwrap();
    kept.records = records
        .iter()
        .map(|record| serde_json::to_value(record).unwrap())
        .collect();
    kept.root = Some(root);
    kept.keeper = Some(mac.id().to_string());
    kept.joined = true;
    kept.places = serde_json::from_value(json!({
        (laptop_id.as_str()): { "name": "my-laptop", "listen": ["100.64.0.2"] },
    }))
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let service = HouseholdService::open(dir.path());
    lock(&service.inner).saved = Saved {
        mac: Some("mac_1".into()),
        was: None,
        household: kept,
    };
    let start = Instant::now();
    let asked = std::cell::Cell::new(0);
    let mut ask = |_: &relink::Place, body: &[u8]| {
        asked.set(asked.get() + 1);
        let now = ro_sync::auth::now_unix();
        relink::answer(&laptop, body, now, &mut |_, _, _| true)
            .unwrap()
            .ok_or(SyncError::Unauthorized)
    };
    // Before the move my-laptop has no news; it is asked every ten minutes,
    // and every minute while my-mac refuses the household.
    assert!(service
        .look("mac_1", false, start, &clock, &mut ask)
        .is_none());
    assert!(service
        .look("mac_1", false, start, &clock, &mut ask)
        .is_none());
    assert_eq!(asked.get(), 1);
    lock(&service.inner).proof = Some(("mac_1".into(), Proof::Refused));
    for (after, asks) in [(59, 1), (60, 2), (61, 2)] {
        let at = start + Duration::from_secs(after);
        assert!(service.look("mac_1", false, at, &clock, &mut ask).is_none());
        assert_eq!(asked.get(), asks, "{after}");
    }
    lock(&service.inner).proof = None;
    assert!(!service.cut_off("mac_1") && service.moved().is_none());

    let me = Me {
        name: "my-laptop".into(),
        kind: "mac".into(),
        listen: Some(vec!["100.64.0.2".into()]),
    };
    let both = [mac.id().to_string(), phone_id.to_string()];
    let keep = &both[1..];
    let done = first::become_first(&laptop, &NoKeeper, &me, &typed, (keep, keep), &clock).unwrap();
    assert!(matches!(done, first::Moved::Done { .. }), "{done:?}");
    assert!(first::found(&laptop, &NoKeeper).is_ok_and(|made| !made));

    let later = start + LOOK_AGAIN + LOOK_EVERY;
    let link = service
        .look("mac_1", false, later, &clock, &mut ask)
        .expect("kept");
    assert_eq!(link.ips[0].to_string(), "100.64.0.2");
    assert!(service.moved().is_none(), "it is paired with the first one");
    assert!(service.cut_off("mac_1"), "my-mac gets nothing more");
    // Stopped before the new pairing was kept: it asks again at once.
    let service = HouseholdService::open(dir.path());
    lock(&service.inner).looked = Some(later);
    let again = service
        .look("mac_1", true, later, &clock, &mut ask)
        .expect("asked again");
    service.relinked();
    assert!(!service.cut_off(&again.mac_id));
    let listed = service.devices(&again.mac_id, |_| None);
    assert!(listed.iter().any(|device| device.this_device));
    assert!(listed
        .iter()
        .any(|device| device.first && device.id == laptop_id.as_str()));
    let reopened = HouseholdService::open(dir.path());
    assert_eq!(reopened.devices(&again.mac_id, |_| None), listed);
    assert_eq!(lock(&reopened.inner).saved.was, None);
    assert_eq!(
        lock(&reopened.inner).saved.household.own_id(),
        Some(phone_id),
        "the phone keeps its key"
    );
}

/// A record of writer `writer` that takes exactly `bytes` as JSON.
fn record_of(writer: usize, n: usize, bytes: usize) -> serde_json::Value {
    let mut record = json!({
        "key": format!("{n:08}"),
        "value": "",
        "at": {"wall_ms": u64::MAX, "n": u32::MAX, "by": format!("{writer:043}")},
        "sig": "s".repeat(86),
    });
    let empty = serde_json::to_vec(&record).unwrap().len();
    record["value"] = json!("v".repeat(bytes - empty));
    record
}

/// A copy at every one of its limits at once (each writer's bytes, who
/// belongs, what it knows of its Mac, one introduction for each device)
/// fits the file and reads back whole: never as empty.
#[test]
fn a_household_at_every_limit_fits_the_file() {
    use ro_sync::household::hushall::{
        self, MAX_BYTES_PER_HEAVY_WRITER, MAX_BYTES_PER_WRITER, MAX_HEAVY, MAX_HOLDS,
        MAX_HOUSEHOLD_BYTES, MAX_ID_CHARS, MAX_LEDGER_BYTES, MAX_LEDGER_RECORDS, MAX_MEMBERS,
        MAX_PEER_BYTES, MAX_PER_HEAVY_WRITER,
    };
    use ro_sync::household::phone::{Known, MAX_KNOWN_BYTES, MAX_PHONE_BYTES};

    let mut records = Vec::new();
    for writer in 0..MAX_MEMBERS {
        // A heavy writer at both its bounds, bytes and records; a plain one
        // at its bytes, in the smallest records there are.
        let (bound, count) = if writer < MAX_HEAVY {
            (MAX_BYTES_PER_HEAVY_WRITER, MAX_PER_HEAVY_WRITER)
        } else {
            (MAX_BYTES_PER_WRITER, MAX_BYTES_PER_WRITER / 256)
        };
        records.extend((0..count).map(|n| record_of(writer, n, bound / count)));
    }
    records.extend(
        (0..MAX_LEDGER_RECORDS)
            .map(|n| record_of(MAX_MEMBERS, n, MAX_LEDGER_BYTES / MAX_LEDGER_RECORDS)),
    );
    let sized = |value: &serde_json::Value| serde_json::to_vec(value).unwrap().len();
    assert_eq!(
        records.iter().map(sized).sum::<usize>(),
        MAX_HOUSEHOLD_BYTES,
        "at the bound"
    );

    let long = |n: usize| format!("{n:0width$}", width = MAX_ID_CHARS);
    let stamp = |n: usize| json!({"wall_ms": u64::MAX, "n": u32::MAX, "by": long(n)});
    let part = json!({"n": u32::MAX, "sum": "f".repeat(64)});
    let map = |of: &dyn Fn(usize) -> serde_json::Value| {
        (0..MAX_MEMBERS)
            .map(|n| (long(n), of(n)))
            .collect::<serde_json::Map<_, _>>()
    };
    let peer: hushall::Peer = serde_json::from_value(json!({
        "seen": map(&stamp),
        "digests": map(&|_| part.clone()),
        "holds": map(&|n| {
            let more = usize::from(n < MAX_HOLDS % MAX_MEMBERS);
            json!(vec!["s".repeat(16); MAX_HOLDS / MAX_MEMBERS + more])
        }),
        "ledger": part,
        "names": part,
    }))
    .unwrap();
    assert!(serde_json::to_vec(&peer).unwrap().len() <= MAX_PEER_BYTES);

    let known: Vec<Known> = (0..MAX_MEMBERS)
        .map(|n| Known {
            device: long(n),
            id: long(n),
            by: long(n),
            secret: "s".repeat(ro_sync::wire::MAX_SEALED_CHARS),
            at: i64::MIN,
        })
        .collect();
    assert!(serde_json::to_vec(&known[0]).unwrap().len() <= MAX_KNOWN_BYTES);

    let places = map(&|_| {
        json!({
            "name": "\u{1}".repeat(hushall::MAX_NAME_CHARS),
            "listen": vec!["l".repeat(253); ro_sync::household::relink::MAX_LISTEN],
        })
    });
    let signer = Signer::of(RecordKey::generate().unwrap());
    let household = PhoneHousehold {
        records,
        keeper: Some(long(0)),
        offset_secs: i64::MIN,
        known,
        key: Some(serde_json::from_value(json!("s".repeat(44))).unwrap()),
        root: Some(Root::found(signer.id().clone(), signer.public())),
        places: serde_json::from_value(places.into()).unwrap(),
        joined: true,
        peer: Some(peer),
        rivals: ro_sync::household::branch::Rivals::default(),
    };
    assert!(serde_json::to_vec(&household).unwrap().len() <= MAX_PHONE_BYTES);
    let saved = Saved {
        mac: Some("m".repeat(ro_sync::wire::MAX_ID_CHARS)),
        was: Some("m".repeat(ro_sync::wire::MAX_ID_CHARS)),
        household,
    };
    let bytes = serde_json::to_vec(&saved).unwrap();
    assert!(
        bytes.len() as u64 + 1024 * 1024 <= MAX_FILE_BYTES,
        "a MiB to spare: {} bytes",
        bytes.len()
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(HOUSEHOLD_FILE), &bytes).unwrap();
    let opened = HouseholdService::open(dir.path());
    let read = &lock(&opened.inner).saved;
    assert_eq!(read.mac, saved.mac);
    assert_eq!(read.household, saved.household);
}

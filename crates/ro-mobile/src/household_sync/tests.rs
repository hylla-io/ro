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
        let root = Root::of(signer.public());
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

    let signer = Signer::of(RecordKey::generate().unwrap());
    let household = PhoneHousehold {
        records,
        keeper: Some(long(0)),
        offset_secs: i64::MIN,
        known,
        key: Some(serde_json::from_value(json!("s".repeat(44))).unwrap()),
        root: Some(Root::of(signer.public())),
        peer: Some(peer),
    };
    assert!(serde_json::to_vec(&household).unwrap().len() <= MAX_PHONE_BYTES);
    let saved = Saved {
        mac: Some("m".repeat(ro_sync::wire::MAX_ID_CHARS)),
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

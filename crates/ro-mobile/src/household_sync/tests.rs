use ro_sync::household::hushall::{DeviceField, DeviceId, Hlc, Household, Key};
use serde_json::json;

use super::*;

/// A Mac in process: what its hello says, and an exchange that hands the
/// phone a record naming it, as a Mac does.
struct FakeMac {
    id: &'static str,
    offers: bool,
    hellos: usize,
    exchanges: usize,
    fails: Option<SyncError>,
}

impl FakeMac {
    fn new(offers: bool) -> Self {
        Self {
            id: "mac_1",
            offers,
            hellos: 0,
            exchanges: 0,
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
            if matches!(error, SyncError::Unauthorized) {
                kept.forget_known();
            }
            return Err(error);
        }
        let mut household = Household::new();
        let studio = DeviceId::new("studio").unwrap();
        let mut hlc = Hlc::default();
        for (device, kind) in [("studio", "mac"), ("phone", "iPhone")] {
            let id = DeviceId::new(device).unwrap();
            household
                .write(
                    &studio,
                    &mut hlc,
                    5,
                    Key::Device(id.clone(), DeviceField::Joined),
                    json!(true),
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
        Ok(PhoneExchanged {
            kept: 4,
            introduced: 0,
        })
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
    assert!(service.devices("mac_1", "phone", |_| None).len() == 2);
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
    let seen = |id: &str| (id == "phone").then_some(1_800_000_000);
    let listed = service.devices("mac_1", "phone", seen);
    let again = HouseholdService::open(dir.path()).devices("mac_1", "phone", seen);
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
            (Some("phone"), Some("iPhone"), true, Some(1_800_000_000)),
            (Some("studio"), Some("mac"), false, None),
        ]
    );
    // Paired with another Mac now: the old copy is not shown, nor used.
    assert!(service.devices("mac_2", "phone", seen).is_empty());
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
    let before = service.devices("mac_1", "phone", |_| None);
    mac.fails = Some(SyncError::Unreachable);
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert_eq!(service.devices("mac_1", "phone", |_| None), before);
    mac.fails = Some(SyncError::Unauthorized);
    assert!(service.sync(&mut mac, me(), now).is_err());
    assert_eq!(service.devices("mac_1", "phone", |_| None), before);
    service.forget();
    assert!(service.devices("mac_1", "phone", |_| None).is_empty());
}

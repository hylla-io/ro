use std::cell::Cell;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::auth;
use crate::household::{
    self, answer, exchange_by as join_exchange, read, remove, HouseholdError, Me, Reach,
    RemoveOutcome,
};
use crate::presence::Presence;
use crate::sidecar::{LinkState, Sidecar};

/// A wall clock that reads what it is told.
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

fn link_to(sidecar: &Sidecar, device: &str, secret: &[u8]) -> PairingLink {
    PairingLink::new(
        sidecar.mac_id().unwrap(),
        device.to_owned(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        secret,
    )
    .unwrap()
}

/// A device as the phone lists it: name, kind, this phone, keeps the rooms,
/// known through.
type Row = (Option<String>, Option<String>, bool, bool, Option<String>);

/// Studio keeps the rooms; Air joined it; the iPhone is paired with it.
struct Home {
    studio: Sidecar,
    air: Sidecar,
    air_device: String,
    phone: PairingLink,
    kept: PhoneHousehold,
    clock: Fixed,
    phone_clock: Fixed,
}

fn home() -> Home {
    let studio = Sidecar::in_memory().unwrap();
    let air = Sidecar::in_memory().unwrap();
    let joined = studio.add_device("Air", 1).unwrap();
    studio.note_model(&joined.id, "Mac").unwrap();
    air.keep_link(&link_to(&studio, &joined.id, &joined.secret), NOW)
        .unwrap();
    let paired = studio.add_device("iPhone", 2).unwrap();
    // The phone told Studio what it is in its state exchange, as phones
    // paired today do.
    studio
        .save_presence(&paired.id, Some("iPhone"), &Presence::default(), NOW)
        .unwrap();
    Home {
        phone: link_to(&studio, &paired.id, &paired.secret),
        studio,
        air,
        air_device: joined.id,
        kept: PhoneHousehold::default(),
        clock: Fixed(Cell::new(NOW_MS)),
        phone_clock: Fixed(Cell::new(NOW_MS)),
    }
}

/// Studio answers a household request from `device` as its listener does.
fn answered_by(
    studio: &Sidecar,
    clock: &Fixed,
    device: &str,
    sender_now: i64,
    body: &[u8],
) -> Result<Vec<u8>, SyncError> {
    let studio_now = i64::try_from(clock.wall_ms() / 1000).unwrap();
    if studio.link_state(device, studio_now).unwrap() != LinkState::Linked {
        return Err(SyncError::Unauthorized);
    }
    if !auth::timestamp_fresh(sender_now, studio_now) {
        return Err(SyncError::Clock { now: studio_now });
    }
    answer(studio, &me("Studio"), device, body, clock).map_err(|error| match error {
        HouseholdError::Removed => SyncError::MacFailed(410),
        _ => SyncError::MacFailed(400),
    })
}

impl Home {
    fn phone_exchange(&mut self, name: Option<&str>) -> Result<PhoneExchanged, SyncError> {
        let (studio, clock, phone_clock) = (&self.studio, &self.clock, &self.phone_clock);
        let device = self.phone.device_id.clone();
        exchange_by(
            &self.phone,
            &mut self.kept,
            PhoneMe {
                kind: Some("iPhone"),
                name,
            },
            phone_clock,
            &mut |body, offset| {
                let now = i64::try_from(phone_clock.wall_ms() / 1000).unwrap() + offset;
                answered_by(studio, clock, &device, now, body)
            },
        )
    }

    fn air_exchange(&self) -> Reach {
        let kept = self.air.kept_links().unwrap().remove(0);
        join_exchange(
            &self.air,
            &me("Air"),
            &kept,
            &self.clock,
            &mut |body, offset| {
                let now = i64::try_from(self.clock.wall_ms() / 1000).unwrap() + offset;
                answered_by(&self.studio, &self.clock, &self.air_device, now, body)
            },
        )
        .unwrap()
    }

    fn air_id(&self) -> String {
        self.air.member_id().unwrap()
    }

    fn listed(&self) -> Vec<Row> {
        self.kept
            .devices(&self.phone.device_id)
            .into_iter()
            .map(|d| {
                (
                    d.name,
                    d.kind,
                    d.this_device,
                    d.keeps_rooms,
                    d.known_through,
                )
            })
            .collect()
    }
}

fn text(value: &str) -> Option<String> {
    Some(value.to_owned())
}

#[test]
fn a_phone_names_itself_and_lists_every_device_with_the_keeper_first() {
    let mut home = home();
    assert_eq!(home.air_exchange(), Reach::Ok);
    home.phone_exchange(Some("Pocket")).unwrap();
    assert_eq!(
        home.listed(),
        [
            (text("Studio"), text("mac"), false, true, None),
            (text("Pocket"), text("iPhone"), true, false, None),
            // Studio introduced the two in this same exchange.
            (text("Air"), text("mac"), false, false, text("Studio")),
        ]
    );
    // Studio now hears the phone's own words, and keeps them.
    let phone = DeviceId::new(home.phone.device_id.as_str()).unwrap();
    let on_studio = read(&home.studio).unwrap().device(&phone).unwrap();
    assert_eq!(
        (on_studio.name.as_deref(), on_studio.kind.as_deref()),
        (Some("Pocket"), Some("iPhone"))
    );
    assert_eq!(
        home.studio
            .household_members()
            .unwrap()
            .get(&home.phone.device_id),
        Some(&home.phone.device_id),
        "a phone is the member it was linked as"
    );
    // A name it never chose stays the computer's label.
    let mut plain = self::home();
    plain.phone_exchange(None).unwrap();
    let listed = plain.listed();
    assert_eq!(listed[1].0, text("iPhone"));
}

#[test]
fn the_keeper_introduces_the_phone_to_the_other_computer_with_one_sealed_secret() {
    let mut home = home();
    // Air takes part first; the phone has not yet, so no pair is made.
    assert_eq!(home.air_exchange(), Reach::Ok);
    assert!(home.studio.introductions().unwrap().is_empty());
    // The phone takes part: Studio makes the pair and hands the phone its
    // half at once.
    let first = home.phone_exchange(None).unwrap();
    assert_eq!(first.introduced, 1);
    assert_eq!(home.studio.introductions().unwrap().len(), 1);
    // Air, asleep until now, gets its half at its next exchange.
    assert!(home.air.pair_secrets().unwrap().is_empty());
    assert_eq!(home.air_exchange(), Reach::Ok);
    let on_air = home.air.pair_secrets().unwrap();
    assert_eq!(on_air.len(), 1);
    assert_eq!(on_air[0].device, home.phone.device_id);
    assert_eq!(on_air[0].introduced_by, home.studio.member_id().unwrap());
    let on_phone = home.kept.known[0].clone();
    assert_eq!(on_phone.device, home.air_id());
    assert_eq!(
        auth::unb64(&on_phone.secret).unwrap(),
        on_air[0].secret.to_vec(),
        "both sides hold the same secret"
    );
    assert_eq!(on_phone.id, on_air[0].id);
    // The phone shows it once, under Air: known through Studio.
    let air_row = home
        .listed()
        .into_iter()
        .find(|d| d.0 == text("Air"))
        .unwrap();
    assert_eq!(air_row.4, text("Studio"));
    // Nothing goes twice: each side says what it holds.
    assert_eq!(home.phone_exchange(None).unwrap().introduced, 0);
    assert_eq!(home.air_exchange(), Reach::Ok);
    assert_eq!(home.air.pair_secrets().unwrap()[0].id, on_phone.id);
    assert_eq!(home.studio.introductions().unwrap().len(), 1);
    // No phone is ever introduced to another phone, nor to Studio itself.
    let ipad = home.studio.add_device("iPad", 3).unwrap();
    let mut ipad_kept = PhoneHousehold::default();
    let ipad_link = link_to(&home.studio, &ipad.id, &ipad.secret);
    exchange_by(
        &ipad_link,
        &mut ipad_kept,
        PhoneMe {
            kind: Some("iPad"),
            name: None,
        },
        &home.clock,
        &mut |body, _| answered_by(&home.studio, &home.clock, &ipad.id, NOW, body),
    )
    .unwrap();
    assert_eq!(
        ipad_kept
            .known
            .iter()
            .map(|k| k.device.as_str())
            .collect::<Vec<_>>(),
        [home.air_id().as_str()]
    );
    assert_eq!(home.studio.introductions().unwrap().len(), 2);
}

/// The verifier's second round, finding 6: the household's first device is
/// taken once, from the computer this phone is paired with. A computer that
/// names another one later is not followed: the phone is told to pair
/// again, and keeps what it had.
#[test]
fn a_phone_takes_the_first_device_once_and_a_change_is_refused() {
    let mut home = home();
    home.phone_exchange(None).unwrap();
    let held = home
        .kept
        .root
        .clone()
        .expect("learned at the first exchange");
    assert_eq!(
        Some(&held),
        read(&home.studio).unwrap().trust().root.as_ref()
    );
    // Learned in the first answer, so its own records went at once.
    assert!(read(&home.studio)
        .unwrap()
        .is_member(&hushall::DeviceId::new(&home.phone.device_id).unwrap()));

    // As if Studio now named another first device.
    let other = hushall::Signer::new(held.id.clone(), hushall::RecordKey::generate().unwrap());
    home.kept.root = Some(hushall::Root {
        id: held.id.clone(),
        key: other.public(),
    });
    let before = home.kept.records.clone();
    assert!(matches!(
        home.phone_exchange(None),
        Err(SyncError::GroupChanged)
    ));
    assert_eq!(home.kept.records, before, "nothing taken");
    assert_eq!(
        SyncError::GroupChanged.to_string(),
        "this phone's computer changed its group; pair again"
    );
}

#[test]
fn a_removal_on_any_device_ends_the_introduction_on_every_side() {
    // Air is removed on Studio: the phone forgets it at its next exchange.
    let mut home = home();
    home.air_exchange();
    home.phone_exchange(None).unwrap();
    home.air_exchange();
    assert_eq!(
        remove(
            &home.studio,
            &me("Studio"),
            &home.air_device,
            &[],
            &[],
            &home.clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert!(home.studio.introductions().unwrap().is_empty());
    home.phone_exchange(None).unwrap();
    assert!(home.kept.known.is_empty());
    assert!(!home.listed().iter().any(|d| d.0 == text("Air")));

    // The phone is removed on Air: Air forgets it at once, Studio at Air's
    // next exchange, and the phone when Studio turns it away.
    let mut home = self::home();
    home.air_exchange();
    home.phone_exchange(None).unwrap();
    home.air_exchange();
    assert_eq!(
        remove(
            &home.air,
            &me("Air"),
            &home.phone.device_id,
            &[],
            &[],
            &home.clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert!(home.air.pair_secrets().unwrap().is_empty());
    assert_eq!(home.air_exchange(), Reach::Ok);
    assert!(home.studio.introductions().unwrap().is_empty());
    assert!(matches!(
        home.phone_exchange(None),
        Err(SyncError::Unauthorized)
    ));
    assert!(home.kept.known.is_empty());
}

#[test]
fn an_introduction_opens_only_for_its_side_from_its_introducer() {
    let mut home = home();
    home.air_exchange();
    home.phone_exchange(None).unwrap();
    let household = home.kept.household();
    let own = DeviceId::new(home.phone.device_id.as_str()).unwrap();
    let studio = DeviceId::new(home.studio.member_id().unwrap()).unwrap();
    let air = DeviceId::new(home.air_id()).unwrap();
    let made = home.studio.introductions().unwrap().remove(0);
    let key = home
        .studio
        .device_secret(&home.phone.device_id)
        .unwrap()
        .unwrap();
    let sealed_for = |to: &DeviceId, with: &DeviceId, key: &[u8]| {
        let label = hushall::introduce::seal_label(&made.id, to, with);
        auth::b64(&hushall_auth::seal(key, &label, &made.secret).unwrap())
    };
    let good = hushall::introduce::Introduction {
        id: made.id.clone(),
        with: air.clone(),
        by: studio.clone(),
        sealed: sealed_for(&own, &air, &key),
    };
    assert_eq!(
        opened(&household, &own, &studio, &key, &good).map(|s| s.to_vec()),
        Some(made.secret.to_vec())
    );
    let mut tampered = good.clone();
    tampered.sealed = sealed_for(&air, &own, &key);
    let other_key = [9u8; 32];
    let cases = [
        ("sealed for Air, not the phone", tampered),
        (
            "sealed with another key",
            hushall::introduce::Introduction {
                sealed: sealed_for(&own, &air, &other_key),
                ..good.clone()
            },
        ),
        (
            "naming an introducer that did not send it",
            hushall::introduce::Introduction {
                by: air.clone(),
                ..good.clone()
            },
        ),
        (
            "not base64",
            hushall::introduce::Introduction {
                sealed: "!".into(),
                ..good.clone()
            },
        ),
    ];
    for (case, given) in cases {
        assert!(
            opened(&household, &own, &studio, &key, &given).is_none(),
            "{case}"
        );
    }
}

#[test]
fn a_phone_with_its_clock_off_learns_the_time_and_is_heard() {
    let mut home = home();
    home.phone_clock.0.set(NOW_MS + 600_000);
    home.phone_exchange(Some("Pocket")).unwrap();
    assert_eq!(home.kept.offset_secs, -600);
    let phone = DeviceId::new(home.phone.device_id.as_str()).unwrap();
    assert_eq!(
        read(&home.studio)
            .unwrap()
            .device(&phone)
            .unwrap()
            .name
            .as_deref(),
        Some("Pocket"),
        "stamped by Studio's time, so taken at once"
    );
}

#[test]
fn a_kept_file_reads_back_and_a_file_from_before_reads_as_empty() {
    let mut home = home();
    home.air_exchange();
    home.phone_exchange(None).unwrap();
    home.air_exchange();
    let text = serde_json::to_string(&home.kept).unwrap();
    let back: PhoneHousehold = serde_json::from_str(&text).unwrap();
    assert_eq!(back, home.kept);
    assert_eq!(
        back.devices(&home.phone.device_id),
        home.kept.devices(&home.phone.device_id)
    );
    assert_eq!(
        serde_json::from_str::<PhoneHousehold>("{}").unwrap(),
        PhoneHousehold::default()
    );
    // A record this build cannot read stays in the file and is passed on.
    let mut later = home.kept.clone();
    later.records.push(json!({ "key": "", "value": 1 }));
    assert_eq!(later.household(), home.kept.household());
    // The secret never shows in a debug print.
    assert!(!format!("{:?}", home.kept).contains(&home.kept.known[0].secret));
}

#[test]
fn a_phone_paired_before_the_computer_was_updated_joins_with_no_new_pairing() {
    // As a computer from before the household left its file: the phone is
    // linked, it said what it is, and no household row exists.
    let studio = Sidecar::in_memory().unwrap();
    let paired = studio.add_device("iPhone", 1).unwrap();
    studio
        .save_presence(&paired.id, Some("iPhone"), &Presence::default(), NOW)
        .unwrap();
    assert!(read(&studio).unwrap().records().next().is_none());
    let link = link_to(&studio, &paired.id, &paired.secret);
    let clock = Fixed(Cell::new(NOW_MS));
    let mut kept = PhoneHousehold::default();
    exchange_by(
        &link,
        &mut kept,
        PhoneMe {
            kind: Some("iPhone"),
            name: Some("Pocket"),
        },
        &clock,
        &mut |body, _| answered_by(&studio, &clock, &paired.id, NOW, body),
    )
    .unwrap();
    let listed = kept.devices(&paired.id);
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed[0].keeps_rooms && listed[1].this_device);
    assert_eq!(listed[1].name.as_deref(), Some("Pocket"));
    assert_eq!(household::linked_computers(&studio).unwrap().len(), 0);
}

/// The verifier's third finding, second half: a phone that says it is a
/// Mac stays the phone it was linked as. It is never taken for a computer,
/// so it is not introduced to other phones.
#[test]
fn a_phone_that_calls_itself_a_mac_stays_a_phone() {
    let mut home = home();
    assert_eq!(home.air_exchange(), Reach::Ok);
    home.phone_exchange(None).unwrap();
    let phone = DeviceId::new(home.phone.device_id.as_str()).unwrap();
    // It signs a kind of its own, with its own key.
    let mut own = home.kept.household_as(phone.as_str());
    let mut hlc = hushall::Hlc::after(own.records().map(|r| &r.at));
    let said = own
        .write(
            &phone,
            &mut hlc,
            NOW_MS + 1,
            Key::Device(phone.clone(), DeviceField::Kind),
            json!("mac"),
        )
        .unwrap();
    home.kept.records.push(serde_json::to_value(&said).unwrap());
    home.phone_exchange(None).unwrap();
    let studio = read(&home.studio).unwrap();
    assert!(
        studio.records().any(|record| *record == said),
        "kept, signed"
    );
    let device = studio.device(&phone).unwrap();
    assert_eq!(device.shown_kind(), Some("iPhone"));
    assert!(!household::is_computer(&device));
    assert!(!household::linked_computers(&home.studio)
        .unwrap()
        .contains_key(&home.phone.device_id));
}

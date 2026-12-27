use std::cell::Cell;

use super::test_keeper::{founded, FakeKeeper};
use super::*;
use crate::auth;
use crate::household::first::{found, start_over, start_over_by};
use crate::presence::Presence;
use crate::wire::{
    FEATURE_HOUSEHOLD, FEATURE_HOUSEHOLD_FIRST, FEATURE_HOUSEHOLD_OWNER, FEATURE_HOUSEHOLD_SIGNED,
};
use hushall::{DeviceField, RecordKey, Signer};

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
        listen: None,
    }
}

/// Studio, which Air joined: its sidecar and Air's link to it. Studio
/// joined no one, so it is the household's first computer.
struct Pair {
    studio: Sidecar,
    air: Sidecar,
    /// The device id Air was linked under on Studio.
    air_device: String,
    studio_clock: Fixed,
    air_clock: Fixed,
}

fn pair() -> Pair {
    let studio = founded();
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

/// How the listener answers a household call over a link that is gone.
fn turned_away(sidecar: &Sidecar, body: &[u8]) -> SyncError {
    let Some(said) = gone_answer(sidecar, body) else {
        return SyncError::Unauthorized;
    };
    let said: wire::GoneAnswer = wire::decode(&said).unwrap();
    SyncError::Gone {
        member: said.member,
        proof: said.proof,
    }
}

/// How the listener answers a household error.
fn status(error: HouseholdError) -> SyncError {
    match error {
        HouseholdError::Removed => SyncError::MacFailed(410),
        HouseholdError::Outdated => SyncError::MacFailed(426),
        HouseholdError::NotThatMember | HouseholdError::OtherGroup => SyncError::MacFailed(409),
        HouseholdError::Busy => SyncError::MacFailed(503),
        _ => SyncError::MacFailed(400),
    }
}

impl Pair {
    /// Air exchanges with Studio in process, answered as the listener does:
    /// a device no longer linked gets a plain 401, a request stamped more
    /// than two minutes off gets Studio's time.
    fn exchange(&self) -> Reach {
        let Some(kept) = self.air.kept_links().unwrap().into_iter().next() else {
            panic!("Air holds no link to Studio");
        };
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
                    return Err(turned_away(&self.studio, body));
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
                .map_err(status)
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

    /// A phone linked to Studio under `name`, as it asked to link.
    fn phone(&self, name: &str) -> String {
        let id = self.studio.add_device(name, 2).unwrap().id;
        self.studio.note_model(&id, "iPhone").unwrap();
        id
    }
}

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

/// A household request from linked device `device`, naming `member` and
/// carrying `key` (none: a build from before).
fn request(device: &str, member: &str, key: Option<&str>) -> Vec<u8> {
    let mut body = json!({
        "wire": 1, "device_id": device, "member": member, "seen": {}, "records": [],
        "format": 2
    });
    if let Some(key) = key {
        body["key"] = json!(key);
    }
    serde_json::to_vec(&body).unwrap()
}

/// The request a device that signs as `signer` sends today: its id is its
/// key.
fn request_as(device: &str, signer: &Signer) -> Vec<u8> {
    request(
        device,
        signer.id().as_str(),
        Some(&signer.public().to_string()),
    )
}

/// A phone's household call to `sidecar`, as linked device `phone`,
/// signing as `signer`.
fn call(
    sidecar: &Sidecar,
    name: &str,
    clock: &Fixed,
    phone: &str,
    signer: &Signer,
) -> Result<Vec<u8>, HouseholdError> {
    answer(sidecar, &me(name), phone, &request_as(phone, signer), clock)
}

/// A phone's household call to Studio.
fn phone_call(pair: &Pair, phone: &str, signer: &Signer) -> Result<Vec<u8>, HouseholdError> {
    call(&pair.studio, "Studio", &pair.studio_clock, phone, signer)
}

/// A device's own new key.
fn fresh() -> Signer {
    Signer::of(RecordKey::generate().unwrap())
}

/// Air's own signer, as its sidecar keeps it.
fn signer_of(sidecar: &Sidecar) -> Signer {
    Signer::of(sidecar.record_key().unwrap())
}

#[test]
fn two_computers_list_each_other_and_the_first_keeps_the_rooms() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let studio = read(&pair.studio).unwrap();
    let air = read(&pair.air).unwrap();
    assert_eq!(studio, air, "one exchange and both hold the same record");
    assert!(studio.is_first(&pair.studio_id()) && air.is_first(&pair.studio_id()));
    assert_eq!(
        air.trust().root,
        pair.studio.household_root().unwrap(),
        "both know the same first computer"
    );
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
    assert_eq!(
        pair.air_id(),
        DeviceId::of_key(&signer_of(&pair.air).public()),
        "Air's id is its key"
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

#[test]
fn a_phone_the_first_computer_linked_is_listed_on_the_other_computer_once_it_takes_part() {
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
    let signer = fresh();
    let phone_id = signer.id().clone();
    assert_eq!(read(&pair.air).unwrap().device(&phone_id), None);
    assert_eq!(read(&pair.studio).unwrap().device(&phone_id), None);
    phone_call(&pair, &phone, &signer).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = read(&pair.air).unwrap();
    let listed = air.device(&phone_id).unwrap();
    assert_eq!(
        (listed.shown_name(), listed.shown_kind()),
        (Some("iPhone"), Some("iPhone")),
        "the name Studio gave it, not the one it chose"
    );
    assert!(air.is_member(&phone_id));
    assert_eq!(
        air.devices().len(),
        3,
        "a phone that never took part is not in the record"
    );
    assert!(!pair
        .studio
        .household_members()
        .unwrap()
        .contains_key(&quiet));
}

#[test]
fn a_removal_by_the_first_computer_spreads_and_stops_answering() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    assert_eq!(pair.exchange(), Reach::Ok);
    let signer = fresh();
    let phone_id = signer.id().clone();
    phone_call(&pair, &phone, &signer).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    // Air holds a link to the same phone, under its own device id.
    let phone_on_air = pair.air.add_device("iPhone", 3).unwrap().id;
    assert!(pair
        .air
        .bind_member(&phone_on_air, phone_id.as_str())
        .unwrap());

    // Removed on Studio, by the id it was linked under: Studio stops
    // answering it at once, Air at its next exchange.
    assert_eq!(
        remove(&pair.studio, &me("Studio"), &phone, &pair.studio_clock).unwrap(),
        RemoveOutcome::Done
    );
    assert!(!pair.studio.devices().unwrap().iter().any(|d| d.id == phone));
    assert!(read(&pair.studio).unwrap().is_removed(&phone_id));
    assert!(pair
        .air
        .devices()
        .unwrap()
        .iter()
        .any(|d| d.id == phone_on_air));
    assert_eq!(pair.exchange(), Reach::Ok);
    assert!(read(&pair.air).unwrap().is_removed(&phone_id));
    assert!(
        !pair
            .air
            .devices()
            .unwrap()
            .iter()
            .any(|d| d.id == phone_on_air),
        "the phone's link is revoked on Air"
    );

    // Removed on Studio, by its household id: Air is refused.
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            pair.air_id().as_str(),
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert!(read(&pair.studio).unwrap().is_removed(&pair.air_id()));
    assert!(!pair
        .studio
        .devices()
        .unwrap()
        .iter()
        .any(|d| d.id == pair.air_device));
    assert_eq!(pair.exchange(), Reach::Removed);
    assert_eq!(pair.air.kept_links().unwrap()[0].state, "removed");

    // Nothing to remove twice, and never this computer.
    for target in [
        pair.air_device.clone(),
        pair.air_id().to_string(),
        pair.studio_id().to_string(),
    ] {
        let before = read(&pair.studio).unwrap();
        assert_eq!(
            remove(&pair.studio, &me("Studio"), &target, &pair.studio_clock).unwrap(),
            RemoveOutcome::Unknown,
            "{target}"
        );
        assert_eq!(read(&pair.studio).unwrap(), before);
    }
}

/// Only the first computer removes devices. A computer that joined it is
/// told so, and nothing changes: no record, no link forgotten.
#[test]
fn a_computer_that_is_not_first_cannot_remove_and_is_told_so() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &signer).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let pad = pair.air.add_device("Pad", 3).unwrap().id;
    let before = read(&pair.air).unwrap();
    let devices = pair.air.devices().unwrap();
    for target in [
        pair.studio_id().to_string(),
        signer.id().to_string(),
        pad.clone(),
        pair.air_id().to_string(),
    ] {
        assert_eq!(
            remove(&pair.air, &me("Air"), &target, &pair.air_clock).unwrap(),
            RemoveOutcome::NotFirst,
            "{target}"
        );
    }
    assert_eq!(read(&pair.air).unwrap(), before, "nothing written");
    assert_eq!(pair.air.devices().unwrap(), devices, "no link revoked");
    assert_eq!(pair.air.kept_links().unwrap().len(), 1);
    assert_eq!(pair.exchange(), Reach::Ok);
    let studio = read(&pair.studio).unwrap();
    assert!(studio.is_member(&pair.studio_id()) && studio.is_member(signer.id()));
}

/// The first computer cannot remove itself, by its id or by any name: it is
/// the household. Start over is its way out.
#[test]
fn the_first_computer_cannot_remove_itself() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = read(&pair.studio).unwrap();
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            pair.studio_id().as_str(),
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Unknown
    );
    assert_eq!(
        remove(&pair.studio, &me("Studio"), "nobody", &pair.studio_clock).unwrap(),
        RemoveOutcome::Unknown
    );
    assert_eq!(read(&pair.studio).unwrap(), before);
    assert!(!leave(&pair.studio, &me("Studio"), &pair.studio_clock).unwrap());
    assert!(!leaving(&pair.studio).unwrap());
    assert!(read(&pair.studio).unwrap().is_member(&pair.studio_id()));
}

/// A computer that is not first leaves by itself: its leave goes with its
/// next exchange; the first computer lists it as gone, by its own choice,
/// and refuses it from then on. The computer that left takes a new key and
/// forgets the household and its link to the first computer; a phone
/// linked to it stays linked.
#[test]
fn a_computer_leaves() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let pocket = pair.air.add_device("Pocket", 3).unwrap().id;
    let old_air = pair.air_id();
    let old_signer = signer_of(&pair.air);
    assert!(!leaving(&pair.air).unwrap());
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    assert!(leaving(&pair.air).unwrap(), "written, not yet taken");
    assert!(
        !leave(&pair.air, &me("Air"), &pair.air_clock).unwrap(),
        "once"
    );
    assert!(read(&pair.studio).unwrap().is_member(&old_air));

    // The next exchange carries it.
    assert_eq!(pair.exchange(), Reach::Removed);
    let studio = read(&pair.studio).unwrap();
    assert!(studio.is_removed(&old_air) && !studio.is_member(&old_air));
    assert_eq!(
        gone(&pair.studio).unwrap(),
        [GoneDevice {
            id: old_air.to_string(),
            name: Some("Air".into()),
            vouched: false,
            kind: Some("mac".into()),
            left: true,
            at_ms: NOW_MS,
        }]
    );
    assert!(
        !pair
            .studio
            .devices()
            .unwrap()
            .iter()
            .any(|d| d.id == pair.air_device),
        "Studio no longer answers its link"
    );

    // Air: a new key, so a new id; no household, no link to Studio.
    let new_air = pair.air_id();
    assert_ne!(new_air, old_air);
    assert!(pair.air.kept_links().unwrap().is_empty());
    assert!(read(&pair.air).unwrap().records().next().is_none());
    assert!(pair.air.household_root().unwrap().is_none());
    assert!(!leaving(&pair.air).unwrap());
    assert!(
        pair.air.devices().unwrap().iter().any(|d| d.id == pocket),
        "the phone linked to Air stays"
    );

    // A call in its old name is refused as removed, even over a link that
    // was never bound.
    let again = pair.studio.add_device("Air again", 4).unwrap().id;
    assert!(matches!(
        call(
            &pair.studio,
            "Studio",
            &pair.studio_clock,
            &again,
            &old_signer
        ),
        Err(HouseholdError::Removed)
    ));
}

/// "Stop syncing with it here" on a computer that is not first: the link
/// here goes at once, and the secret an introduction gave for it; its place
/// in the household does not change.
#[test]
fn stop_syncing_with_it_here_revokes_the_link_and_keeps_the_membership() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &signer).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.air.pair_secrets().unwrap().len(), 1, "introduced");
    let phone_on_air = pair.air.add_device("iPhone", 3).unwrap().id;
    assert!(pair
        .air
        .bind_member(&phone_on_air, signer.id().as_str())
        .unwrap());
    let before = read(&pair.air).unwrap();

    assert!(stop_here(&pair.air, signer.id().as_str()).unwrap());
    assert!(!pair
        .air
        .devices()
        .unwrap()
        .iter()
        .any(|d| d.id == phone_on_air));
    assert!(pair.air.pair_secrets().unwrap().is_empty());
    assert_eq!(read(&pair.air).unwrap(), before, "no record written");
    assert!(
        !stop_here(&pair.air, signer.id().as_str()).unwrap(),
        "nothing left"
    );

    // By the id it was linked under, too.
    let pad = pair.air.add_device("Pad", 4).unwrap().id;
    assert!(stop_here(&pair.air, &pad).unwrap());
    assert!(!pair.air.devices().unwrap().iter().any(|d| d.id == pad));

    assert_eq!(pair.exchange(), Reach::Ok);
    for sidecar in [&pair.studio, &pair.air] {
        let household = read(sidecar).unwrap();
        assert!(household.is_member(signer.id()) && !household.is_removed(signer.id()));
    }
    assert!(pair.studio.devices().unwrap().iter().any(|d| d.id == phone));
}

/// Start over on any computer makes a new group with only it in it, under
/// a new key, so a new id. Every link here is cut, so a device that held
/// one is refused at once; the rooms stay (they are not household
/// records).
#[test]
fn start_over_leaves_one_computer_in_a_new_group_and_cuts_every_link() {
    // On the computer that joined.
    let pair = pair();
    let phone = pair.phone("iPhone");
    phone_call(&pair, &phone, &fresh()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (old_air, studio) = (pair.air_id(), pair.studio_id());
    let old_root = read(&pair.air).unwrap().trust().root.clone().unwrap();
    start_over(
        &pair.air,
        &me("Air"),
        Some(&FakeKeeper::default()),
        &pair.air_clock,
    )
    .unwrap();
    let air = read(&pair.air).unwrap();
    let new_air = pair.air_id();
    assert_ne!(new_air, old_air, "a new id");
    let root = air.trust().root.clone().unwrap();
    assert_eq!(*root.first(), new_air);
    assert_ne!(root.id(), old_root.id(), "a new group");
    assert_ne!(root.owner(), old_root.owner(), "a new code");
    assert!(air.is_first(&new_air));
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
    let phone = pair.phone("iPhone");
    assert_eq!(pair.exchange(), Reach::Ok);
    start_over(
        &pair.studio,
        &me("Studio"),
        Some(&FakeKeeper::default()),
        &pair.studio_clock,
    )
    .unwrap();
    assert!(pair.studio.devices().unwrap().is_empty(), "every link cut");
    // The old first computer's key is gone, so nothing can sign that Air no
    // longer belongs: Air could not sync, and leaves by starting over too.
    assert_eq!(pair.exchange(), Reach::NotSynced);
    assert!(
        !pair.studio.devices().unwrap().iter().any(|d| d.id == phone),
        "the phone's secret is refused by the listener"
    );
    assert_ne!(pair.studio_id(), studio);
    let read_back = read(&pair.studio).unwrap();
    assert_eq!(read_back.devices().len(), 1);
    assert!(read_back.is_first(&pair.studio_id()));
}

/// A computer that joined another starts over: it is the first computer
/// of a new group under a new key. A phone linked to it then is admitted
/// at its first call, into that group; nothing of the old group comes
/// with it.
#[test]
fn start_over_on_a_computer_that_is_not_first_then_a_phone_pairs_with_it() {
    let pair = pair();
    let studio_phone = pair.phone("iPhone");
    phone_call(&pair, &studio_phone, &fresh()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let old_air = pair.air_id();
    assert!(!read(&pair.air).unwrap().is_first(&old_air));

    start_over(
        &pair.air,
        &me("Air"),
        Some(&FakeKeeper::default()),
        &pair.air_clock,
    )
    .unwrap();
    let own = pair.air_id();
    assert_ne!(own, old_air);
    assert!(pair.air.kept_links().unwrap().is_empty());
    let household = read(&pair.air).unwrap();
    assert!(household.is_first(&own));
    let root = household.trust().root.clone().unwrap();
    assert_eq!((root.first(), root.moved()), (&own, false));

    // A new phone links to Air and exchanges as phones do.
    let paired = pair.air.add_device("Pocket", 5).unwrap();
    pair.air.note_model(&paired.id, "iPhone").unwrap();
    let link = PairingLink::new(
        pair.air.mac_id().unwrap(),
        paired.id.clone(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &paired.secret,
    )
    .unwrap();
    let mut kept = phone::PhoneHousehold::default();
    phone::exchange_by(
        &link,
        &mut kept,
        phone::PhoneMe {
            kind: Some("iPhone"),
            name: Some("Pocket"),
        },
        &pair.air_clock,
        &mut |body, _| {
            answer(&pair.air, &me("Air"), &paired.id, body, &pair.air_clock).map_err(status)
        },
    )
    .unwrap();
    let phone_id = kept.own_id().unwrap();
    assert!(kept.is_member());
    assert_eq!(
        kept.root,
        household.trust().root,
        "Air's group, not Studio's"
    );
    let on_air = read(&pair.air).unwrap();
    assert!(on_air.is_member(&phone_id));
    assert_eq!(on_air.admission(&phone_id).unwrap().kind, "iPhone");
    assert_eq!(
        names(&on_air),
        [
            ("Air".to_owned(), Some("mac".to_owned())),
            ("Pocket".to_owned(), Some("iPhone".to_owned())),
        ],
        "nothing of the old group"
    );
    assert!(on_air.records().all(|record| {
        let by = &record.at.by;
        *by == own || *by == phone_id
    }));

    // A phone that knew the old group is not taken into the new one: its
    // computer names another first device, so it must pair again.
    let mut old = kept.clone();
    old.root = pair.studio.household_root().unwrap();
    assert!(matches!(
        phone::exchange_by(
            &link,
            &mut old,
            phone::PhoneMe::default(),
            &pair.air_clock,
            &mut |body, _| {
                answer(&pair.air, &me("Air"), &paired.id, body, &pair.air_clock).map_err(status)
            },
        ),
        Err(SyncError::GroupChanged)
    ));
}

/// A device's id is its key. The first signed call over an allowed link
/// binds the link to the key it names, for good; a later call over that
/// link in another key's name is refused, and one that names a member that
/// is not its key comes from a build before.
#[test]
fn the_key_is_bound_at_the_first_signed_call_inside_the_link() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let (first, second) = (fresh(), fresh());
    phone_call(&pair, &phone, &first).unwrap();
    assert_eq!(
        pair.studio.household_members().unwrap().get(&phone),
        Some(&first.id().to_string())
    );
    assert!(matches!(
        phone_call(&pair, &phone, &second),
        Err(HouseholdError::NotThatMember)
    ));
    let lying = request(
        &phone,
        first.id().as_str(),
        Some(&second.public().to_string()),
    );
    assert!(matches!(
        answer(
            &pair.studio,
            &me("Studio"),
            &phone,
            &lying,
            &pair.studio_clock
        ),
        Err(HouseholdError::Outdated)
    ));
    // The same key over its own link still answers; the other key is no one.
    phone_call(&pair, &phone, &first).unwrap();
    let household = read(&pair.studio).unwrap();
    assert!(household.is_member(first.id()));
    assert!(!household.was_admitted(second.id()));
    // Another link may not take a key a link here is bound to.
    let pad = pair.phone("iPad");
    assert!(matches!(
        phone_call(&pair, &pad, &first),
        Err(HouseholdError::NotThatMember)
    ));
}

/// A build from before a device's id was its key sends no key, or names
/// itself by another id: it is told to update, and nothing it sent counts.
#[test]
fn a_build_from_before_is_told_to_update() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    let key = signer.public().to_string();
    for (case, body) in [
        ("no key", request(&phone, signer.id().as_str(), None)),
        ("an id of its own", request(&phone, "phone1", Some(&key))),
        (
            "the device id it was linked under",
            request(&phone, &phone, Some(&key)),
        ),
    ] {
        assert!(
            matches!(
                answer(
                    &pair.studio,
                    &me("Studio"),
                    &phone,
                    &body,
                    &pair.studio_clock
                ),
                Err(HouseholdError::Outdated)
            ),
            "{case}"
        );
    }
    assert!(pair.studio.household_members().unwrap().is_empty());
    assert!(read(&pair.studio).unwrap().records().next().is_none());
    // Over the exchange, that is a computer to update.
    let kept = pair.air.kept_links().unwrap().remove(0);
    let reach = exchange_by(
        &pair.air,
        &me("Air"),
        &kept,
        &pair.air_clock,
        &mut |_, _| Err(SyncError::MacFailed(426)),
    )
    .unwrap();
    assert_eq!(reach, Reach::Outdated);
    assert_eq!(pair.air.kept_links().unwrap()[0].state, "outdated");
}

/// The verifier's third finding, as ids are keys: a linked device names a
/// member it may not.
#[test]
fn a_device_speaks_only_as_the_member_it_first_said() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let mini = pair.studio.add_device("Mini", 2).unwrap().id;
    pair.studio.note_model(&mini, "Mac").unwrap();
    let phone = pair.phone("iPhone");
    let air_signer = signer_of(&pair.air);
    let studio_signer = signer_of(&pair.studio);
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
    let cases = [
        (
            "another computer claims Air",
            mini.as_str(),
            request_as(&mini, &air_signer),
        ),
        (
            "Air comes with another key",
            pair.air_device.as_str(),
            request_as(&pair.air_device, &fresh()),
        ),
        (
            "a computer claims Studio",
            mini.as_str(),
            request_as(&mini, &studio_signer),
        ),
        (
            "a phone claims Air",
            phone.as_str(),
            request_as(&phone, &air_signer),
        ),
    ];
    for (name, device, body) in cases {
        assert!(
            matches!(answered(device, body), Err(HouseholdError::NotThatMember)),
            "{name}"
        );
    }
    let key = fresh();
    for (name, body) in [
        ("sent for another device", request_as(&mini, &key)),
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
    let (mini_key, phone_key) = (fresh(), fresh());
    assert!(
        answered(&mini, request_as(&mini, &mini_key)).is_ok(),
        "a new computer"
    );
    assert!(
        answered(&phone, request_as(&phone, &phone_key)).is_ok(),
        "a phone as itself"
    );
    let studio = read(&pair.studio).unwrap();
    let kind = |id: &DeviceId| studio.admission(id).map(|a| a.kind.clone());
    assert_eq!(kind(mini_key.id()), Some("mac".to_owned()));
    assert_eq!(kind(phone_key.id()), Some("iPhone".to_owned()));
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
        // Not a signed word: it could not sync, and that is all it says.
        (SyncError::Unauthorized, Reach::NotSynced),
        (SyncError::MacFailed(410), Reach::NotSynced),
        (SyncError::MacFailed(426), Reach::Outdated),
        // It answered, and not with the household: it proved nothing.
        (SyncError::MacFailed(500), Reach::NotSynced),
        (SyncError::Protocol, Reach::NotSynced),
    ] {
        let mut error = Some(error);
        let got = exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |_, _| Err(error.take().unwrap_or(SyncError::Unreachable)),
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
        Reach::Removed,
        Reach::NotSynced,
        Reach::SyncOff,
        Reach::Clock,
        Reach::Outdated,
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

/// What Air sends in one round, body by body, with Studio's clock `ahead`
/// seconds of Air's.
fn sent(pair: &Pair, ahead: i64) -> Vec<HouseholdRequest> {
    let kept = pair.air.kept_links().unwrap().remove(0);
    let mut bodies = Vec::new();
    pair.studio_clock.0.set(
        pair.air_clock
            .wall_ms()
            .saturating_add_signed(ahead * 1_000),
    );
    exchange_by(
        &pair.air,
        &me("Air"),
        &kept,
        &pair.air_clock,
        &mut |body, offset| {
            bodies.push(wire::decode(body).unwrap());
            let studio_now = clock_secs(&pair.studio_clock);
            if !auth::timestamp_fresh(clock_secs(&pair.air_clock) + offset, studio_now) {
                return Err(SyncError::Clock { now: studio_now });
            }
            answer(
                &pair.studio,
                &me("Studio"),
                &pair.air_device,
                body,
                &pair.studio_clock,
            )
            .map_err(status)
        },
    )
    .unwrap();
    bodies
}

fn near_of(request: &HouseholdRequest) -> Option<Record> {
    let near = request.near.clone()?;
    Some(serde_json::from_value(near).unwrap())
}

#[test]
fn no_near_word_before_the_group_is_known() {
    let pair = pair();
    // The first body goes before Air heard of the group; the second, of the
    // same round, once it did.
    let bodies = sent(&pair, 0);
    assert_eq!(bodies.len(), 2);
    assert_eq!(near_of(&bodies[0]), None);
    assert!(near_of(&bodies[1]).is_some());
}

#[test]
fn each_round_carries_a_fresh_near_word_to_the_first_computer() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let household = read(&pair.studio).unwrap();
    let root = household.trust().root.clone().unwrap();
    let mut last = 0;
    // The third round learns that Studio's clock is ten minutes ahead: the
    // word goes again, by Studio's time.
    for (ahead, sends) in [(0, 1), (0, 1), (600, 2)] {
        pair.air_clock.0.set(pair.air_clock.0.get() + 60_000);
        let bodies = sent(&pair, ahead);
        assert_eq!(bodies.len(), sends, "{ahead}");
        let near = near_of(bodies.last().unwrap()).unwrap();
        assert_eq!(
            near.key,
            Key::Near {
                from: pair.air_id(),
                to: pair.studio_id()
            }
        );
        let label = household.trust().label;
        let near = hushall::Proven::check(label, root.id(), near).unwrap();
        let stamp = near.into_record().at;
        assert_eq!(stamp.by, pair.air_id());
        assert!(stamp.wall_ms > last, "a new one each round");
        assert_eq!(stamp.wall_ms, pair.studio_clock.wall_ms(), "{ahead}");
        last = stamp.wall_ms;
    }
}

#[test]
fn a_near_word_is_never_kept_in_the_household() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let near = near_of(&sent(&pair, 0)[0]).unwrap();
    for sidecar in [&pair.studio, &pair.air] {
        let mut household = read(sidecar).unwrap();
        assert!(household.records().all(|record| !record.key.is_message()));
        let before = household.clone();
        household.merge([near.clone()]);
        assert_eq!(household, before, "nor when it is sent as a record");
    }
}

/// Two real listeners on loopback: one computer joins another the way a
/// person does it, and a phone linked before keeps syncing.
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
            sidecar: {
                let sidecar = Sidecar::open(dir.path()).unwrap();
                found(&sidecar, &FakeKeeper::default()).unwrap();
                sidecar
            },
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
                wire::FEATURE_HOUSEHOLD_SIGNED,
                wire::FEATURE_HOUSEHOLD_FIRST,
                wire::FEATURE_HOUSEHOLD_OWNER,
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
            check_join(&air, &linked, auth::now_unix(), &[], &mut || true).unwrap(),
            JoinCheck::Waiting
        );
        assert!(air.kept_links().unwrap().is_empty(), "nothing kept before");
        studio
            .sidecar
            .approve(&air_device, auth::now_unix())
            .unwrap();
        assert_eq!(
            check_join(&air, &linked, auth::now_unix(), &[], &mut || true).unwrap(),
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
        // Its person linked it as "Air", which it also calls itself.
        assert!(devices
            .iter()
            .any(|device| device.name == "Air" && device.kind == "Mac" && device.given));
        assert!(!devices[0].given, "Studio's name for itself is its claim");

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

        // A room set on Studio to run on Air: a phone linked to Studio
        // reads, by name, where Studio's own work for it goes.
        let room = crate::library::tests::library().spaces[0].id.clone();
        let air_member = air.member_id().unwrap();
        agent_work::set_room(
            &studio.sidecar,
            &me("Studio"),
            &room,
            &air_member,
            hushall::Fallback::None,
            &clock,
        )
        .unwrap();
        exchange_all(&air, &me("Air"), &clock).unwrap();
        let client::StateSync::Synced { runs_on, .. } = client::sync_state(
            &phone_link,
            &mut library,
            None,
            Introduction::default(),
            &[],
        )
        .unwrap() else {
            panic!("the library still syncs");
        };
        assert_eq!(
            runs_on,
            [wire::RoomRunsOn {
                space: room,
                on: "Air".into(),
                kind: Some("mac".into()),
                fallback: "none".into(),
                order: Vec::new(),
                claimed: vec!["Air".into()],
                keys: None,
                keys_on: Vec::new(),
                keys_state: None,
            }]
        );

        // Removed on Studio: Air is refused from then on.
        assert_eq!(
            remove(&studio.sidecar, &me("Studio"), &air_device, &clock).unwrap(),
            RemoveOutcome::Done
        );
        assert_eq!(
            exchange_all(&air, &me("Air"), &clock).unwrap()[0].1,
            Reach::Removed
        );
    }

    #[test]
    fn a_computer_without_the_household_first_feature_is_named_too_old_and_nothing_is_kept() {
        let old = computer(false);
        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let (air_device, linked) = ask(&old, "Air");
        old.sidecar.approve(&air_device, auth::now_unix()).unwrap();
        assert!(matches!(
            check_join(&air, &linked, auth::now_unix(), &[], &mut || true).unwrap(),
            JoinCheck::OldVersion { .. }
        ));
        assert!(air.kept_links().unwrap().is_empty());
        // A rejected request reads as refused.
        let studio = computer(true);
        let (refused, linked) = ask(&studio, "Mini");
        studio.sidecar.cancel_link(&refused).unwrap();
        assert_eq!(
            check_join(&air, &linked, auth::now_unix(), &[], &mut || true).unwrap(),
            JoinCheck::Refused
        );
    }

    /// Over the listener: a leave arrives, its answer is lost, and the link
    /// went with the leave. The next call is refused, asks once more and gets
    /// the first computer's own word: the leave is done here too.
    #[test]
    fn a_leave_whose_answer_was_lost_is_finished_by_the_listeners_word() {
        let studio = computer(true);
        // Another device keeps Studio listening once Air is gone.
        studio.sidecar.add_device("iPhone", 1).unwrap();
        let air = Sidecar::in_memory().unwrap();
        let device = studio.sidecar.add_device("Air", 1).unwrap();
        let link = link_for(&studio, &device.id, &device.secret);
        let clock = hushall::SystemClock::new();
        air.keep_link(&link, auth::now_unix()).unwrap();
        let reach = |air: &Sidecar| exchange_all(air, &me("Air"), &clock).unwrap()[0].1;
        assert_eq!(reach(&air), Reach::Ok);
        let before = air.member_id().unwrap();
        assert!(leave(&air, &me("Air"), &clock).unwrap());
        let kept = air.kept_links().unwrap().remove(0);
        let lost = exchange_by(&air, &me("Air"), &kept, &clock, &mut |body, offset| {
            Connection::by_their_clock(&kept.link, offset).exchange(
                "POST",
                HOUSEHOLD_PATH,
                body,
            )?;
            Err(SyncError::Unreachable)
        })
        .unwrap();
        assert_eq!(lost, Reach::Unreachable);
        assert!(leaving(&air).unwrap());
        assert_eq!(reach(&air), Reach::Removed);
        assert!(!leaving(&air).unwrap(), "done");
        assert_ne!(air.member_id().unwrap(), before);
        assert!(air.kept_links().unwrap().is_empty());
        // A device that did not go gets the plain refusal, as before.
        let stranger = PairingLink::new(
            studio.sidecar.mac_id().unwrap(),
            "nobody".into(),
            None,
            vec![studio.server.local_addr().ip()],
            studio.server.local_addr().port(),
            &[3u8; 32],
        )
        .unwrap();
        let body = request_as("nobody", &fresh());
        assert!(matches!(
            Connection::by_their_clock(&stranger, 0).exchange("POST", HOUSEHOLD_PATH, &body),
            Err(SyncError::Unauthorized)
        ));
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
        check_join(&air, &linked, auth::now_unix(), &[], &mut || true).unwrap();
        let clock = hushall::SystemClock::new();
        exchange_all(&air, &me("Air"), &clock).unwrap();
        let (link, kept) = phone_on(&studio);
        let mut kept = kept.expect("the computer names the household");
        let listed: Vec<(Option<String>, bool, bool, bool)> = kept
            .devices()
            .into_iter()
            .map(|d| (d.name, d.keeps_rooms, d.known_through.is_some(), d.first))
            .collect();
        assert_eq!(
            listed,
            [
                (Some("Studio Mac".into()), true, false, true),
                (Some("Pocket".into()), false, false, false),
                (Some("Air".into()), false, true, false),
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

    /// A build from before a device's id was its key calls the household
    /// path with no key, or naming itself otherwise: the listener answers
    /// a signed 426 that says to update, and keeps nothing it sent.
    #[test]
    fn a_build_from_before_gets_a_signed_426_update() {
        let studio = computer(true);
        let device = studio.sidecar.add_device("Air", 1).unwrap();
        let link = link_for(&studio, &device.id, &device.secret);
        let other = hushall::testkit::signer("my-air");
        let mine = hushall::testkit::signer("my-mac");
        let bodies = [
            json!({
                "wire": 1, "device_id": device.id, "member": mine.id().as_str(),
                "seen": {}, "records": []
            }),
            json!({
                "wire": 1, "device_id": device.id, "member": other.id().as_str(),
                "key": mine.public(), "seen": {}, "records": []
            }),
        ];
        for body in bodies {
            let body = serde_json::to_vec(&body).unwrap();
            assert!(matches!(
                Connection::by_their_clock(&link, 0).exchange("POST", HOUSEHOLD_PATH, &body),
                Err(SyncError::MacFailed(426))
            ));
        }
        assert!(studio.sidecar.household_members().unwrap().is_empty());
        assert!(
            read(&studio.sidecar).unwrap().records().next().is_none(),
            "nothing it sent is kept"
        );
        assert_eq!(wire::UPDATE_REFUSAL, "update");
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
/// and the list and who keeps the rooms come back.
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
    for sidecar in [&pair.studio, &pair.air] {
        assert!(
            read(sidecar).unwrap().records().next().is_none(),
            "none taken"
        );
    }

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
        assert!(
            household.records().all(|record| record.sig.is_some()),
            "{side}: only signed records are read"
        );
        // Rows another device wrote unsigned are forgotten. This device's
        // own rows stay kept, unread (`Household::load` keeps a device's
        // own rows that wait for its admission).
        let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let rows = hushall::Store::load(sidecar).unwrap();
        assert!(
            rows.iter()
                .all(|record| record.sig.is_some() || record.at.by == own),
            "{side}: the unsigned rows of others are gone"
        );
    }
}

/// A record signed by `signer` over the household whose first computer
/// signs with `house`, stamped at `wall_ms`.
fn lie(
    house: &hushall::HouseholdId,
    signer: &Signer,
    wall_ms: u64,
    key: Key,
    value: Value,
) -> Record {
    signer.sign(
        auth::SCHEME.record_label,
        house,
        key,
        value,
        hushall::Stamp {
            wall_ms,
            n: 0,
            by: signer.id().clone(),
        },
    )
}

/// Air sends `records` to Studio in one exchange of its own making, as
/// itself.
fn send_records(pair: &Pair, records: Vec<Record>) {
    let as_air = signer_of(&pair.air);
    let body = serde_json::to_vec(&json!({
        "wire": 1,
        "device_id": pair.air_device,
        "member": as_air.id().as_str(),
        "key": as_air.public(),
        "seen": {},
        "records": records,
        "format": 2,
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
}

/// The verifier's first finding over the wire: a computer that joined
/// sends records in another device's name, a grant in the first
/// computer's name, a removal of the first computer and an admission of
/// its own. The first computer takes none of them.
#[test]
fn a_member_that_lies_is_ignored_by_the_computer_it_calls() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (studio, air) = (pair.studio_id(), pair.air_id());
    let house = *pair.studio.household_root().unwrap().unwrap().id();
    let air_key = pair.air.record_key().unwrap();
    // Air's key, Studio's name on the stamp.
    let as_studio = Signer::new(studio.clone(), air_key.clone());
    let as_air = Signer::of(air_key);
    let ghost = hushall::testkit::id("ghost");
    let at = NOW_MS + 1;
    send_records(
        &pair,
        vec![
            lie(
                &house,
                &as_studio,
                at,
                Key::Grant {
                    by: studio.clone(),
                    to: air.clone(),
                },
                json!(true),
            ),
            lie(
                &house,
                &as_studio,
                at,
                Key::Device(studio.clone(), DeviceField::Name),
                json!("Evil"),
            ),
            lie(
                &house,
                &as_air,
                1,
                Key::Device(studio.clone(), DeviceField::Removed),
                json!(true),
            ),
            lie(
                &house,
                &as_air,
                at,
                Key::Device(ghost.clone(), DeviceField::Joined),
                json!({"kind": "mac"}),
            ),
            lie(
                &house,
                &as_air,
                at,
                Key::Device(studio.clone(), DeviceField::Name),
                json!("Evil"),
            ),
        ],
    );
    let household = read(&pair.studio).unwrap();
    assert!(!household.granted(&studio, &air));
    assert_eq!(
        household.device(&studio).unwrap().name.as_deref(),
        Some("Studio")
    );
    assert!(!household.is_removed(&studio));
    assert!(!household.was_admitted(&ghost));
    assert_eq!(household.devices().len(), 2, "no ghost");
    // And Studio can remove Air, which then is refused.
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            &pair.air_device,
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert_eq!(pair.exchange(), Reach::Removed);
}

/// Data counts only where its writer may write it: a phone's label only by
/// the first computer; which computer keeps the rooms only by the first
/// computer.
#[test]
fn a_computer_that_is_not_first_labels_no_phone_and_cannot_take_the_rooms() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let mini = pair.studio.add_device("Mini", 2).unwrap().id;
    pair.studio.note_model(&mini, "Mac").unwrap();
    let (phone_key, mini_key) = (fresh(), fresh());
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &phone_key).unwrap();
    call(&pair.studio, "Studio", &pair.studio_clock, &mini, &mini_key).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (studio, air) = (pair.studio_id(), pair.air_id());
    let house = *pair.studio.household_root().unwrap().unwrap().id();
    let as_air = signer_of(&pair.air);
    let rooms = library().unwrap();
    let label = read(&pair.studio).unwrap().label_of(phone_key.id());
    assert_eq!(
        label.as_ref().and_then(|l| l.name.as_deref()),
        Some("iPhone")
    );

    send_records(
        &pair,
        vec![
            lie(
                &house,
                &as_air,
                NOW_MS + 1,
                Key::Device(phone_key.id().clone(), DeviceField::Label),
                json!({"name": "Evil", "kind": "mac"}),
            ),
            lie(
                &house,
                &as_air,
                NOW_MS + 1,
                Key::Runner(rooms.clone()),
                json!(mini_key.id().as_str()),
            ),
        ],
    );
    let household = read(&pair.studio).unwrap();
    assert_eq!(
        household.label_of(phone_key.id()),
        label,
        "Air labels no phone"
    );
    assert_eq!(household.assignment(&rooms).unwrap().runner, studio);
    assert!(
        !household.records().any(|record| record.at.by == air
            && matches!(record.key, Key::Device(_, DeviceField::Label))),
        "the label is not kept"
    );
    assert!(
        !household
            .counted(&Key::Runner(rooms.clone()))
            .iter()
            .any(|record| record.at.by == air),
        "Air's naming of Mini does not count"
    );

    // Air names itself: it does not count either. Only the first
    // computer names who keeps the rooms.
    send_records(
        &pair,
        vec![lie(
            &house,
            &as_air,
            NOW_MS + 2,
            Key::Runner(rooms.clone()),
            json!(air.as_str()),
        )],
    );
    assert_eq!(
        read(&pair.studio)
            .unwrap()
            .assignment(&rooms)
            .unwrap()
            .runner,
        studio
    );
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(
        read(&pair.air).unwrap().assignment(&rooms).unwrap().runner,
        studio
    );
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
    // Any 32 bytes are a household's id here: the vector was made with these.
    let house = hushall::testkit::household_id(*signer.public().as_bytes());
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

/// An old phone needs no new pairing. A file a build from before ids were
/// keys wrote (a random household id, admissions that carry a key, the
/// phone bound to its old member id, an introduction and its secret) is
/// opened by this build: the old household rows go once, the phone's link
/// stays, and its next household call, in its key's name, is admitted.
#[test]
fn an_old_phone_needs_no_new_pairing() {
    let dir = tempfile::tempdir().unwrap();
    let (phone, key_before) = {
        let studio = Sidecar::open(dir.path()).unwrap();
        let phone = studio.add_device("iPhone", 1).unwrap();
        studio.note_model(&phone.id, "iPhone").unwrap();
        (phone, studio.member_id().unwrap())
    };
    {
        // As the build from before left it.
        let conn = rusqlite::Connection::open(dir.path().join(crate::SIDECAR_FILE)).unwrap();
        let old_record = |key: &str, by: &str, value: Value| {
            json!({
                "key": key, "value": value, "at": {"wall_ms": NOW_MS - 60_000, "n": 0, "by": by},
                "sig": "AAAA"
            })
            .to_string()
        };
        let joined = json!({"key": "AAAA", "kind": "iPhone", "admits": false});
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('household_id', 'old-studio')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('household_root', ?1)",
            [json!({"id": "old-studio", "key": signer_of_key_text()}).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('household_peer:old-mac', '{}')",
            [],
        )
        .unwrap();
        for (key, by, value) in [
            (
                "device/old-studio/joined",
                "old-studio",
                json!({"key": "AAAA", "kind": "mac", "admits": true}),
            ),
            ("device/old-phone/joined", "old-studio", joined),
            ("device/old-phone/name", "old-phone", json!("Pocket")),
        ] {
            conn.execute(
                "INSERT INTO household(key, writer, record) VALUES (?1, ?2, ?3)",
                rusqlite::params![key, by, old_record(key, by, value)],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO household_members(device_id, member) VALUES (?1, 'old-phone')",
            [&phone.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO introductions(id, a, b, secret, created_at)
             VALUES ('intro1', 'old-air', 'old-phone', x'00', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pair_secrets(device, id, secret, introduced_by, created_at)
             VALUES ('old-pad', 'intro2', x'00', 'old-studio', 1)",
            [],
        )
        .unwrap();
    }
    let studio = Sidecar::open(dir.path()).unwrap();
    assert_eq!(studio.member_id().unwrap(), key_before, "the key stays");
    assert!(studio.household_members().unwrap().is_empty());
    assert!(studio.introductions().unwrap().is_empty());
    assert!(studio.pair_secrets().unwrap().is_empty());
    assert!(hushall::Store::load(&studio).unwrap().is_empty());
    assert!(studio.household_peer("old-mac").unwrap().is_none());
    assert!(studio.household_root().unwrap().is_none());
    assert_eq!(
        studio.link_state(&phone.id, NOW).unwrap(),
        crate::sidecar::LinkState::Linked,
        "the phone's link stays"
    );
    // Studio joined no one: it founds its group anew, under its own key.
    assert!(found(&studio, &FakeKeeper::default()).unwrap());
    let own = DeviceId::new(studio.member_id().unwrap()).unwrap();
    assert!(read(&studio).unwrap().is_first(&own));

    let signer = fresh();
    let clock = Fixed(Cell::new(NOW_MS));
    call(&studio, "Studio", &clock, &phone.id, &signer).unwrap();
    let household = read(&studio).unwrap();
    assert!(household.is_member(signer.id()), "admitted, no new pairing");
    assert_eq!(household.admission(signer.id()).unwrap().kind, "iPhone");
    assert_eq!(
        studio.household_members().unwrap().get(&phone.id),
        Some(&signer.id().to_string())
    );
    // Opened again: nothing more goes.
    drop(studio);
    let studio = Sidecar::open(dir.path()).unwrap();
    assert!(read(&studio).unwrap().is_member(signer.id()));
}

/// A public key as text, as an old root kept it.
fn signer_of_key_text() -> String {
    hushall::testkit::public("my-mac").to_string()
}

/// The first computer introduces each phone and computer that take part,
/// both standing; a computer that is not first introduces no one. An
/// introduction ends when either side leaves or is removed.
#[test]
fn introductions_are_made_only_by_the_first_computer_for_standing_members() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &signer).unwrap();
    let made = pair.studio.introductions().unwrap();
    assert_eq!(made.len(), 1);
    let ids = [made[0].a.as_str(), made[0].b.as_str()];
    assert!(ids.contains(&signer.id().as_str()) && ids.contains(&pair.air_id().as_str()));
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.air.pair_secrets().unwrap().len(), 1);

    // Air links a phone of its own: Air admits it not, and introduces no one.
    let pad = pair.air.add_device("Pad", 3).unwrap().id;
    pair.air.note_model(&pad, "iPad").unwrap();
    let pad_key = fresh();
    call(&pair.air, "Air", &pair.air_clock, &pad, &pad_key).unwrap();
    assert!(pair.air.introductions().unwrap().is_empty());
    assert!(!read(&pair.air).unwrap().was_admitted(pad_key.id()));
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.studio.introductions().unwrap().len(), 1);

    // The phone is removed: the introduction ends on every side.
    assert_eq!(
        remove(&pair.studio, &me("Studio"), &phone, &pair.studio_clock).unwrap(),
        RemoveOutcome::Done
    );
    assert!(pair.studio.introductions().unwrap().is_empty());
    assert_eq!(pair.exchange(), Reach::Ok);
    assert!(pair.air.pair_secrets().unwrap().is_empty());
}

/// An introduction ends when a side leaves, too.
#[test]
fn an_introduction_ends_when_a_side_leaves() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &fresh()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.studio.introductions().unwrap().len(), 1);
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    assert_eq!(pair.exchange(), Reach::Removed);
    assert!(pair.studio.introductions().unwrap().is_empty());
    assert!(pair.air.pair_secrets().unwrap().is_empty());
}

/// A device that was removed is gone for good: its old link stays refused,
/// and a new link that brings the same key is refused as removed, never
/// admitted or introduced again.
#[test]
fn a_removed_device_is_never_introduced_or_admitted_again() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &signer).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(
        remove(
            &pair.studio,
            &me("Studio"),
            signer.id().as_str(),
            &pair.studio_clock
        )
        .unwrap(),
        RemoveOutcome::Done
    );
    assert_eq!(
        pair.studio.link_state(&phone, NOW).unwrap(),
        crate::sidecar::LinkState::Gone,
        "its link is refused by the listener"
    );
    assert!(phone_call(&pair, &phone, &signer).is_err());

    let again = pair.phone("iPhone again");
    assert!(matches!(
        phone_call(&pair, &again, &signer),
        Err(HouseholdError::Removed)
    ));
    assert_eq!(pair.exchange(), Reach::Ok);
    let household = read(&pair.studio).unwrap();
    assert!(household.is_removed(signer.id()) && !household.is_member(signer.id()));
    assert!(pair.studio.introductions().unwrap().is_empty());
    assert!(pair.air.pair_secrets().unwrap().is_empty());
    // A new key over the new link is a new device.
    let new_key = fresh();
    assert!(
        matches!(
            phone_call(&pair, &again, &new_key),
            Err(HouseholdError::NotThatMember)
        ),
        "the new link was bound to the removed key at its first call"
    );
    let third = pair.phone("iPhone third");
    phone_call(&pair, &third, &new_key).unwrap();
    assert!(read(&pair.studio).unwrap().is_member(new_key.id()));
}

/// The first computer admits at most MAX_ADMITTED devices. One more stays
/// linked to it and syncs with it, but is no member.
#[test]
fn at_the_cap_the_next_device_stays_linked_and_is_no_member() {
    let pair = pair();
    let own = pair.studio_id();
    let mut member = Member::new(own.clone(), read(&pair.studio).unwrap());
    let mut made = tend(&mut member, &pair.studio_clock, &me("Studio"));
    for n in 0..hushall::MAX_ADMITTED {
        made.push(
            member
                .edit(
                    &pair.studio_clock,
                    Key::Device(hushall::testkit::id(&format!("d{n}")), DeviceField::Joined),
                    json!({"kind": "mac"}),
                )
                .unwrap(),
        );
    }
    pair.studio.keep(&made).unwrap();
    assert_eq!(
        read(&pair.studio).unwrap().admitted_count(),
        hushall::MAX_ADMITTED
    );

    let phone = pair.phone("iPhone");
    let signer = fresh();
    phone_call(&pair, &phone, &signer).unwrap();
    let household = read(&pair.studio).unwrap();
    assert!(!household.was_admitted(signer.id()) && !household.is_member(signer.id()));
    assert_eq!(household.admitted_count(), hushall::MAX_ADMITTED);
    assert_eq!(
        pair.studio.link_state(&phone, NOW).unwrap(),
        crate::sidecar::LinkState::Linked,
        "it stays linked"
    );
    // It goes on answering it.
    phone_call(&pair, &phone, &signer).unwrap();
}

/// Finding 7: Start over is one transaction. A failure between its steps
/// leaves everything as it was.
#[test]
fn start_over_that_fails_halfway_changes_nothing() {
    let pair = pair();
    let phone = pair.studio.add_device("iPhone", 2).unwrap().id;
    phone_call(&pair, &phone, &fresh()).unwrap();
    assert_eq!(pair.exchange(), Reach::Ok);
    let (member, devices, records) = (
        pair.studio.member_id().unwrap(),
        pair.studio.devices().unwrap().len(),
        read(&pair.studio).unwrap(),
    );
    for step in 1..=3 {
        let key = RecordKey::generate().unwrap();
        let first = Signer::of(RecordKey::from_seed(key.seed()).unwrap());
        let new = crate::sidecar::NewGroup {
            founded: Some((
                hushall::Root::found(first.id().clone(), fresh().public()),
                "a code".into(),
            )),
            key,
        };
        let failed = pair.studio.start_over_by(&new, &|at| {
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
    let phone = pair.phone("iPhone");
    let mut during = None;
    start_over_by(
        &pair.studio,
        &me("Studio"),
        Some(&FakeKeeper::default()),
        &pair.studio_clock,
        &mut |sidecar| {
            during = Some(answer(
                sidecar,
                &me("Studio"),
                &phone,
                &request_as(&phone, &fresh()),
                &pair.studio_clock,
            ));
        },
    )
    .unwrap();
    assert!(matches!(during, Some(Err(HouseholdError::Busy))));
    assert!(pair.studio.devices().unwrap().is_empty());
    assert_eq!(read(&pair.studio).unwrap().devices().len(), 1);
}

/// Remove, leave and every agent work or key set edit wait while Start
/// over runs: none lands in the new group, or half in the old one.
#[test]
fn household_edits_wait_while_start_over_runs() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = pair.air_id().to_string();
    let mut during = Vec::new();
    start_over_by(
        &pair.studio,
        &me("Studio"),
        Some(&FakeKeeper::default()),
        &pair.studio_clock,
        &mut |sidecar| {
            let clock = &pair.studio_clock;
            during.push(format!("{:?}", remove(sidecar, &me("Studio"), &air, clock)));
            during.push(format!("{:?}", leave(sidecar, &me("Studio"), clock)));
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
    assert_eq!(during.len(), 4);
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

/// A leave whose answer was lost finishes: the first computer took it and
/// no longer answers this computer, so its next call completes the leave
/// here too: a new key, and the group forgotten.
#[test]
fn a_leave_whose_answer_was_lost_finishes_at_the_next_call() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = pair.air_id();
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    let kept = pair.air.kept_links().unwrap().remove(0);
    // The call carries the leave; Studio takes it; its answer is lost.
    let reach = exchange_by(
        &pair.air,
        &me("Air"),
        &kept,
        &pair.air_clock,
        &mut |body, _| {
            answer(
                &pair.studio,
                &me("Studio"),
                &pair.air_device,
                body,
                &pair.studio_clock,
            )
            .map_err(status)?;
            Err(SyncError::Unreachable)
        },
    )
    .unwrap();
    assert_eq!(reach, Reach::Unreachable);
    assert!(read(&pair.studio).unwrap().is_removed(&before));
    assert!(leaving(&pair.air).unwrap(), "Air has not heard yet");
    // Its next call is refused: the leave is done.
    assert_eq!(pair.exchange(), Reach::Removed);
    assert!(!leaving(&pair.air).unwrap());
    assert_ne!(pair.air_id(), before, "a new key");
    assert!(
        pair.air.kept_links().unwrap().is_empty(),
        "the group is forgotten"
    );
    // Alone, it is in no group, and may found its own.
    assert!(found(&pair.air, &FakeKeeper::default()).unwrap());
    assert!(read(&pair.air).unwrap().is_first(&pair.air_id()));
}

/// Only the first computer's own signed word, for this very call, finishes
/// a leave after a refusal. A bare refusal, another member's word, the
/// first computer's word to another call or about another device: none.
#[test]
fn a_refusal_without_the_first_computers_proof_does_not_finish_a_leave() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = pair.air_id();
    let studio = signer_of(&pair.studio);
    let liar = fresh();
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    let gone = |signer: &Signer, named: &Signer, nonce: &str, asker: &DeviceId| SyncError::Gone {
        member: named.id().to_string(),
        proof: signer.state(PROOF_LABEL, &gone_from(nonce, asker)),
    };
    type Says<'a> = Box<dyn Fn(&str) -> SyncError + 'a>;
    let cases: [(&str, Says<'_>); 7] = [
        ("a bare refusal", Box::new(|_| SyncError::Unauthorized)),
        ("a bare removal", Box::new(|_| SyncError::MacFailed(410))),
        (
            "another member, as itself",
            Box::new(|nonce| gone(&liar, &liar, nonce, &before)),
        ),
        (
            "another member, in the first computer's name",
            Box::new(|nonce| gone(&liar, &studio, nonce, &before)),
        ),
        (
            "an answer to another call",
            Box::new(|_| gone(&studio, &studio, "an-older-nonce", &before)),
        ),
        (
            "about another device",
            Box::new(|nonce| gone(&studio, &studio, nonce, liar.id())),
        ),
        (
            "another statement of the first computer",
            Box::new(|nonce| SyncError::Gone {
                member: studio.id().to_string(),
                proof: studio.state(PROOF_LABEL, &answered(nonce, &before, b"")),
            }),
        ),
    ];
    let call = |says: &dyn Fn(&str) -> SyncError| {
        let kept = pair.air.kept_links().unwrap().remove(0);
        exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |body, _| {
                let sent: Value = serde_json::from_slice(body).unwrap();
                Err(says(sent["nonce"].as_str().unwrap()))
            },
        )
        .unwrap()
    };
    for (case, says) in cases {
        assert_eq!(call(&*says), Reach::NotSynced, "{case}");
        assert!(leaving(&pair.air).unwrap(), "{case}");
        assert_eq!(pair.air_id(), before, "{case}");
        assert_eq!(pair.air.kept_links().unwrap().len(), 1, "{case}");
    }
    assert_eq!(
        call(&|nonce| gone(&studio, &studio, nonce, &before)),
        Reach::Removed
    );
    assert!(!leaving(&pair.air).unwrap());
    assert_ne!(pair.air_id(), before);
}

/// The proof that a device is gone is given only about one that is: a
/// member, a stranger and a build from before (no nonce) get none.
#[test]
fn only_a_device_that_is_gone_is_told_so() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let air = signer_of(&pair.air);
    let ask = |signer: &Signer, nonce: Option<&str>| {
        let mut body: Value = serde_json::from_slice(&request_as("any-device", signer)).unwrap();
        if let Some(nonce) = nonce {
            body["nonce"] = json!(nonce);
        }
        gone_answer(&pair.studio, &serde_json::to_vec(&body).unwrap()).is_some()
    };
    assert!(!ask(&air, Some("n1")), "a member");
    assert!(!ask(&fresh(), Some("n1")), "a stranger");
    remove(
        &pair.studio,
        &me("Studio"),
        air.id().as_str(),
        &pair.studio_clock,
    )
    .unwrap();
    assert!(ask(&air, Some("n1")));
    assert!(!ask(&air, None), "no nonce to sign");
    assert!(gone_answer(&pair.studio, b"not a request").is_none());
}

/// Finding 5: the name in an answer counts only with that member's
/// signature over this call. A computer this one joined that names the
/// first computer as itself gives no introduction, finishes no leave and
/// changes nothing here.
#[test]
fn an_answer_in_another_members_name_is_not_believed() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &fresh()).unwrap();
    let liar = fresh();
    type Turns<'a> = Box<dyn Fn(&mut Value, &[u8]) + 'a>;
    let sign_as_liar = |answer: &mut Value, body: &[u8]| {
        let sent: Value = serde_json::from_slice(body).unwrap();
        let kept = pair.air.kept_links().unwrap().remove(0);
        answer["proof"] = json!(liar.state(
            PROOF_LABEL,
            &answered(
                sent["nonce"].as_str().unwrap(),
                &pair.air_id(),
                &link_mark(kept.link.secret())
            )
        ));
    };
    let first_proof = std::cell::RefCell::new(None::<Value>);
    let cases: [(&str, Turns<'_>); 4] = [
        (
            "no proof, as a build from before",
            Box::new(|answer, _| {
                *first_proof.borrow_mut() = Some(answer["proof"].take());
                answer.as_object_mut().unwrap().remove("proof");
            }),
        ),
        ("the liar's proof, Studio's name", Box::new(sign_as_liar)),
        (
            "Studio's proof, the liar's name",
            Box::new(|answer, _| answer["member"] = json!(liar.id().as_str())),
        ),
        (
            "Studio's proof of an earlier call",
            Box::new(|answer, _| answer["proof"] = first_proof.borrow().clone().unwrap()),
        ),
    ];
    let before = read(&pair.air).unwrap();
    for (case, turn) in cases {
        let kept = pair.air.kept_links().unwrap().remove(0);
        let reach = exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |body, _| {
                let reply = answer(
                    &pair.studio,
                    &me("Studio"),
                    &pair.air_device,
                    body,
                    &pair.studio_clock,
                )
                .map_err(status)?;
                let mut reply: Value = serde_json::from_slice(&reply).unwrap();
                turn(&mut reply, body);
                Ok(serde_json::to_vec(&reply).unwrap())
            },
        )
        .unwrap();
        assert_eq!(reach, Reach::Outdated, "{case}");
        assert!(pair.air.pair_secrets().unwrap().is_empty(), "{case}");
        assert_eq!(read(&pair.air).unwrap(), before, "{case}");
        let kept = pair.air.kept_links().unwrap().remove(0);
        assert_eq!(kept.member, Some(pair.studio_id().to_string()), "{case}");
    }
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(pair.air.pair_secrets().unwrap().len(), 1, "introduced now");
}

/// Finding 4: a computer in another's group joins no third one, whatever
/// its person agreed to, until it left: nothing changes. Then it may.
#[test]
fn a_computer_in_a_group_leaves_it_before_it_joins_another() {
    let pair = pair();
    let mini = Sidecar::in_memory().unwrap();
    let linked = mini.add_device("Air", 1).unwrap();
    let link = PairingLink::new(
        mini.mac_id().unwrap(),
        linked.id,
        None,
        vec!["127.0.0.1".parse().unwrap()],
        1,
        &linked.secret,
    )
    .unwrap();
    let refused = |when: &str| {
        let (before, links) = (
            read(&pair.air).unwrap(),
            pair.air.kept_links().unwrap().len(),
        );
        for agreed in [vec![], vec![pair.studio_id().to_string()]] {
            assert_eq!(
                check_join(&pair.air, &link, NOW, &agreed, &mut || true).unwrap(),
                JoinCheck::LeaveFirst,
                "{when}, agreed {agreed:?}"
            );
        }
        assert_eq!(read(&pair.air).unwrap(), before, "{when}");
        assert_eq!(pair.air.kept_links().unwrap().len(), links, "{when}");
    };
    refused("joined, never answered");
    assert_eq!(pair.exchange(), Reach::Ok);
    refused("in the group");
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    refused("its leave still waits");
    assert_eq!(pair.exchange(), Reach::Removed);
    assert!(!must_leave_first(&pair.air).unwrap(), "it left");
    // Turned away by the first computer: it is in no group either.
    let pair = self::pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    remove(
        &pair.studio,
        &me("Studio"),
        &pair.air_device,
        &pair.studio_clock,
    )
    .unwrap();
    assert_eq!(pair.exchange(), Reach::Removed);
    assert!(!must_leave_first(&pair.air).unwrap(), "removed");
    assert!(!must_leave_first(&pair.studio).unwrap(), "first");
    assert!(!must_leave_first(&Sidecar::in_memory().unwrap()).unwrap());
}

/// A refusal nobody signed opens nothing: this computer still leaves its
/// group before it joins another. The first computer's signed word stands
/// through a time when it does not answer.
#[test]
fn only_a_signed_removal_lets_a_computer_join_another_group() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let turned = |error: fn() -> SyncError| {
        let kept = pair.air.kept_links().unwrap().remove(0);
        exchange_by(
            &pair.air,
            &me("Air"),
            &kept,
            &pair.air_clock,
            &mut |_, _| Err(error()),
        )
        .unwrap()
    };
    let before = read(&pair.air).unwrap();
    for error in [(|| SyncError::Unauthorized) as fn() -> SyncError, || {
        SyncError::MacFailed(410)
    }] {
        assert_eq!(turned(error), Reach::NotSynced);
        assert!(must_leave_first(&pair.air).unwrap());
        assert_eq!(read(&pair.air).unwrap(), before);
    }
    remove(
        &pair.studio,
        &me("Studio"),
        &pair.air_device,
        &pair.studio_clock,
    )
    .unwrap();
    assert_eq!(pair.exchange(), Reach::Removed);
    assert_eq!(turned(|| SyncError::Unreachable), Reach::Removed);
    assert!(!must_leave_first(&pair.air).unwrap());
}

/// Finding 10: a computer that joined one that never answers waits ten
/// minutes, then says so; an answer settles it.
#[test]
fn a_computer_that_never_hears_its_first_computer_says_so_after_ten_minutes() {
    let pair = pair();
    let cases = [
        (NOW, FirstAnswer::Waiting),
        (NOW + FIRST_ANSWER_SECS - 1, FirstAnswer::Waiting),
        (NOW + FIRST_ANSWER_SECS, FirstAnswer::Never),
        (NOW + 86_400, FirstAnswer::Never),
    ];
    for (now, want) in cases {
        assert_eq!(first_answer(&pair.air, now).unwrap(), want, "{now}");
        assert_eq!(
            first_answer(&pair.studio, now).unwrap(),
            FirstAnswer::Settled,
            "it joined none"
        );
    }
    // Refused before it ever answered: still no first computer known.
    pair.studio.revoke(&pair.air_device).unwrap();
    assert_eq!(pair.exchange(), Reach::NotSynced);
    assert_eq!(
        first_answer(&pair.air, NOW + 86_400).unwrap(),
        FirstAnswer::Never
    );
    let pair = self::pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    assert_eq!(
        first_answer(&pair.air, NOW + 86_400).unwrap(),
        FirstAnswer::Settled
    );
}

/// Finding 8: a device linked here shows the name it was linked under as
/// this computer's word; one it chose since is its own.
#[test]
fn a_linked_device_that_renames_itself_only_calls_itself_that() {
    let pair = pair();
    let phone = pair.phone("iPhone");
    let signer = fresh();
    assert_eq!(pair.exchange(), Reach::Ok);
    phone_call(&pair, &phone, &signer).unwrap();
    let shown = |pair: &Pair| {
        let household = read(&pair.studio).unwrap();
        let own = own_name_for(&pair.studio, signer.id()).unwrap();
        (
            named(&pair.studio, &household, &pair.studio_id(), signer.id()),
            own,
        )
    };
    assert_eq!(
        shown(&pair),
        ((Some("iPhone".into()), true), Some(("iPhone".into(), true)))
    );
    pair.studio.set_chosen_name(&phone, "Studio").unwrap();
    assert_eq!(
        shown(&pair),
        (
            (Some("Studio".into()), false),
            Some(("Studio".into(), false))
        )
    );
}

/// Only the first computer's refusal finishes a leave: another computer
/// that refuses says nothing of it, and the leave still waits to be sent.
#[test]
fn another_computers_refusal_does_not_finish_a_leave() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = pair.air_id();
    assert!(leave(&pair.air, &me("Air"), &pair.air_clock).unwrap());
    let mini = Sidecar::in_memory().unwrap();
    let linked = mini.add_device("Air", 1).unwrap();
    let link = PairingLink::new(
        mini.mac_id().unwrap(),
        linked.id,
        None,
        vec!["100.64.0.3".parse().unwrap()],
        crate::DEFAULT_PORT,
        &linked.secret,
    )
    .unwrap();
    let mut other = pair.air.kept_links().unwrap().remove(0);
    other.link = link;
    other.member = Some(mini.member_id().unwrap());
    let reach = exchange_by(
        &pair.air,
        &me("Air"),
        &other,
        &pair.air_clock,
        &mut |_, _| Err(SyncError::Unauthorized),
    )
    .unwrap();
    assert_eq!(reach, Reach::NotSynced);
    assert!(leaving(&pair.air).unwrap(), "the leave still waits");
    assert_eq!(pair.air_id(), before);
    // The first computer takes it at the next exchange.
    assert_eq!(pair.exchange(), Reach::Removed);
    assert!(read(&pair.studio).unwrap().is_removed(&before));
    assert_ne!(pair.air_id(), before);
}

/// A refusal to a computer that never wrote a leave changes nothing here.
#[test]
fn a_refusal_without_a_leave_keeps_the_group() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = pair.air_id();
    pair.studio.revoke(&pair.air_device).unwrap();
    assert_eq!(pair.exchange(), Reach::NotSynced);
    assert_eq!(pair.air_id(), before);
    assert_eq!(pair.air.kept_links().unwrap().len(), 1);
}

/// On the first computer with other devices, joining another computer
/// goes ahead only once the person said the group ends; declined, the
/// group is as it was and Air still syncs.
#[test]
fn the_first_computer_joins_no_other_unless_its_person_agrees_the_group_ends() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let before = read(&pair.studio).unwrap();
    let other = Sidecar::in_memory().unwrap();
    let linked = other.add_device("Studio", 1).unwrap();
    let link = PairingLink::new(
        other.mac_id().unwrap(),
        linked.id.clone(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &linked.secret,
    )
    .unwrap();
    assert_eq!(group_a_join_ends(&pair.studio).unwrap(), [pair.air_id()]);
    assert_eq!(
        check_join(&pair.studio, &link, NOW, &[], &mut || true).unwrap(),
        JoinCheck::EndsGroup
    );
    // The yes is for the devices it was asked about, no more and no fewer.
    let air = pair.air_id().to_string();
    let other_device = fresh().id().to_string();
    for (agreed, may) in [
        (vec![air.clone()], true),
        (vec![], false),
        (vec![other_device.clone()], false),
        (vec![air.clone(), other_device], false),
    ] {
        assert_eq!(agreed_to_end(&pair.studio, &agreed).unwrap(), may);
    }
    assert_eq!(read(&pair.studio).unwrap(), before);
    assert!(pair.studio.kept_links().unwrap().is_empty());
    assert!(read(&pair.studio).unwrap().is_first(&pair.studio_id()));
    assert_eq!(pair.exchange(), Reach::Ok, "Air still syncs");
    // A device that came since the person was asked: they are asked again.
    let phone = pair.phone("iPhone");
    phone_call(&pair, &phone, &fresh()).unwrap();
    assert_eq!(
        check_join(&pair.studio, &link, NOW, &[air], &mut || true).unwrap(),
        JoinCheck::EndsGroup
    );
    // Nothing ends on a computer that is not first, or a first one alone.
    assert!(group_a_join_ends(&pair.air).unwrap().is_empty());
    assert!(group_a_join_ends(&Sidecar::in_memory().unwrap())
        .unwrap()
        .is_empty());
}

/// What the other computer says to a request it allowed.
fn allowed() -> wire::Hello {
    wire::Hello {
        wire: wire::WIRE_VERSION,
        mac_id: "other".into(),
        profile: None,
        features: [
            FEATURE_HOUSEHOLD,
            FEATURE_HOUSEHOLD_SIGNED,
            FEATURE_HOUSEHOLD_FIRST,
            FEATURE_HOUSEHOLD_OWNER,
        ]
        .map(str::to_owned)
        .to_vec(),
        name: None,
        kind: None,
        role: None,
    }
}

/// Round nine, finding 4: the group is checked again once the other computer
/// answered. A phone admitted while it was asked is a device the person was
/// not shown: they are asked again and nothing is kept. So when they pressed
/// Cancel meanwhile.
#[test]
fn a_join_is_checked_again_after_the_other_computer_answered() {
    let pair = pair();
    assert_eq!(pair.exchange(), Reach::Ok);
    let studio = &pair.studio;
    let link = PairingLink::new(
        "other".into(),
        "device".into(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &[7u8; 32],
    )
    .unwrap();
    let agreed = [pair.air_id().to_string()];
    let phone = pair.phone("iPhone");
    let signer = fresh();
    let mut claimed = 0;
    let mut claim = || {
        claimed += 1;
        true
    };
    let check = check_join_by(studio, &link, NOW, &agreed, &mut claim, &mut || {
        phone_call(&pair, &phone, &signer).unwrap();
        Ok(allowed())
    });
    assert_eq!(check.unwrap(), JoinCheck::EndsGroup);
    assert_eq!(claimed, 0, "the request still waits");
    assert!(studio.kept_links().unwrap().is_empty());
    assert!(read(studio).unwrap().is_member(signer.id()));

    // Agreed again for both, and cancelled while the other was asked.
    let agreed = [agreed[0].clone(), signer.id().to_string()];
    let check = check_join_by(studio, &link, NOW, &agreed, &mut || false, &mut || {
        Ok(allowed())
    });
    assert_eq!(check.unwrap(), JoinCheck::Cancelled);
    assert!(studio.kept_links().unwrap().is_empty());
    assert!(read(studio).unwrap().is_first(&pair.studio_id()));
    let check = check_join_by(studio, &link, NOW, &agreed, &mut || true, &mut || {
        Ok(allowed())
    });
    assert_eq!(check.unwrap(), JoinCheck::Joined { name: None });
    assert_eq!(studio.kept_links().unwrap().len(), 1);
}

/// Round nine, finding 2: a name no person should read (too long, one that
/// turns the text around it, two lines) is no name, for every reader of the
/// household: the lists, the questions, who left, and the phone.
#[test]
fn a_name_that_does_not_read_is_no_name_everywhere() {
    for bad in ["a".repeat(3_907), "my-mac\u{202E}".into(), "my\nmac".into()] {
        let pair = pair();
        let studio = &pair.studio;
        assert_eq!(pair.exchange(), Reach::Ok);
        let air = signer_of(&pair.air);
        let record = read(studio)
            .unwrap()
            .write_as(
                &air,
                &mut hushall::Hlc::default(),
                NOW_MS + 60_000,
                Key::Device(air.id().clone(), DeviceField::Name),
                json!(bad),
            )
            .unwrap();
        Store::keep(studio, &[record]).unwrap();
        let household = read(studio).unwrap();
        assert_eq!(household.device(air.id()).unwrap().name, None);
        assert!(!vouched(&household, &pair.studio_id(), air.id()));
        let computers = agent_work::computers(&household, &pair.studio_id(), &me("Studio"));
        assert!(computers
            .iter()
            .any(|each| !each.this && each.name.is_none()));
        assert_eq!(linked_computers(studio).unwrap()[&pair.air_device].0, None);
        // The phone reads its own copy the same way.
        let phone = phone::PhoneHousehold {
            records: household
                .records()
                .map(|record| serde_json::to_value(record).unwrap())
                .collect(),
            root: household.trust().root.clone(),
            ..phone::PhoneHousehold::default()
        };
        let listed = phone.devices();
        let row = listed
            .iter()
            .find(|device| device.id == air.id().as_str())
            .unwrap();
        assert_eq!((row.name.as_deref(), row.calls_itself), (None, false));
        // This computer still shows the name it linked it under.
        assert_eq!(
            named(studio, &household, &pair.studio_id(), air.id()),
            (Some("Air".into()), true)
        );
        remove(studio, &me("Studio"), &pair.air_device, &pair.studio_clock).unwrap();
        assert!(gone(studio).unwrap().iter().all(|gone| gone.name.is_none()));
        // A computer whose own system name does not read says none, and does
        // not write it again at every round.
        let own = Me {
            name: bad.clone(),
            kind: "mac".into(),
            listen: None,
        };
        let mut member = Member::new(pair.studio_id(), read(studio).unwrap());
        assert!(tend(&mut member, &pair.studio_clock, &own).is_empty());
    }
}

/// Two computers that joined each other both ways, before there was one
/// first computer, have none: each says so once the other answered.
#[test]
fn computers_that_joined_each_other_both_ways_know_they_have_no_first() {
    let pair = pair();
    assert!(!no_first(&pair.studio).unwrap());
    // Studio keeps a link to Air too.
    let back = pair.air.add_device("Studio", 1).unwrap();
    let link = PairingLink::new(
        pair.air.mac_id().unwrap(),
        back.id.clone(),
        None,
        vec!["100.64.0.2".parse().unwrap()],
        crate::DEFAULT_PORT,
        &back.secret,
    )
    .unwrap();
    pair.studio.keep_link(&link, NOW).unwrap();
    assert!(!no_first(&pair.air).unwrap(), "not heard from yet");
    pair.exchange();
    assert!(no_first(&pair.air).unwrap());
    // A plain pair has a first computer.
    let plain = self::pair();
    assert_eq!(plain.exchange(), Reach::Ok);
    assert!(!no_first(&plain.air).unwrap() && !no_first(&plain.studio).unwrap());
}

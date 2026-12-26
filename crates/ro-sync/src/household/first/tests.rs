//! Moving the first computer, end to end, in process: four computers and a
//! phone, each with its own state, the listener's part played by the test.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

use super::*;
use crate::client::{PairingLink, SyncError};
use crate::household::phone::{self, PhoneHousehold, PhoneMe};
use crate::household::relink::{self, Place, Places};
use crate::household::test_keeper::FakeKeeper;
use crate::household::{answer, exchange_by, gone_answer, read, tend_own, Reach};
use crate::sidecar::LinkState;
use crate::wire;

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

/// Where each computer listens: made-up tailnet addresses.
const MAC: &str = "100.64.0.1";
const LAPTOP: &str = "100.64.0.2";
const MINI: &str = "100.64.0.3";

struct Computer {
    name: &'static str,
    at: &'static str,
    sidecar: Sidecar,
    keeper: FakeKeeper,
}

impl Computer {
    fn new(name: &'static str, at: &'static str) -> Self {
        Self {
            name,
            at,
            sidecar: Sidecar::in_memory().unwrap(),
            keeper: FakeKeeper::default(),
        }
    }

    fn me(&self) -> Me {
        Me {
            name: self.name.into(),
            kind: "mac".into(),
            listen: Some(vec![self.at.into()]),
        }
    }

    fn id(&self) -> DeviceId {
        DeviceId::new(self.sidecar.member_id().unwrap()).unwrap()
    }

    fn standing(&self) -> BTreeSet<String> {
        read(&self.sidecar)
            .unwrap()
            .devices()
            .into_iter()
            .map(|device| device.id.to_string())
            .collect()
    }
}

#[derive(Clone)]
struct Phone {
    link: PairingLink,
    kept: PhoneHousehold,
}

/// my-mac is first; my-laptop and my-mini joined it; the phone and the
/// tablet are paired with it. Every computer listens but those that sleep.
struct Group {
    mac: Computer,
    laptop: Computer,
    mini: Computer,
    phone: Phone,
    tablet: Phone,
    clock: Fixed,
    asleep: RefCell<BTreeSet<&'static str>>,
    seen: RefCell<BTreeSet<String>>,
}

fn linked(first: &Computer, name: &str, model: &str) -> PairingLink {
    let device = first.sidecar.add_device(name, 1).unwrap();
    first.sidecar.note_model(&device.id, model).unwrap();
    PairingLink::new(
        first.sidecar.mac_id().unwrap(),
        device.id,
        None,
        vec![first.at.parse().unwrap()],
        crate::DEFAULT_PORT,
        &device.secret,
    )
    .unwrap()
}

fn group() -> Group {
    let (mac, laptop, mini) = (
        Computer::new("my-mac", MAC),
        Computer::new("my-laptop", LAPTOP),
        Computer::new("my-mini", MINI),
    );
    assert!(found(&mac.sidecar, &mac.keeper).unwrap());
    for computer in [&laptop, &mini] {
        let link = linked(&mac, computer.name, "Mac");
        computer.sidecar.keep_link(&link, NOW).unwrap();
    }
    let phone = Phone {
        link: linked(&mac, "Pocket", "iPhone"),
        kept: PhoneHousehold::default(),
    };
    let tablet = Phone {
        link: linked(&mac, "Tablet", "iPad"),
        kept: PhoneHousehold::default(),
    };
    let mut group = Group {
        mac,
        laptop,
        mini,
        phone,
        tablet,
        clock: Fixed(Cell::new(NOW_MS)),
        asleep: RefCell::default(),
        seen: RefCell::default(),
    };
    for _ in 0..2 {
        group.round();
    }
    group
}

impl Group {
    fn computers(&self) -> [&Computer; 3] {
        [&self.mac, &self.laptop, &self.mini]
    }

    fn at(&self, place: &str) -> Option<&Computer> {
        self.computers()
            .into_iter()
            .find(|computer| computer.at == place && !self.asleep.borrow().contains(computer.at))
    }

    /// A household call to the computer `link` leads to, as its listener
    /// answers it.
    fn call(&self, link: &PairingLink, body: &[u8]) -> Result<Vec<u8>, SyncError> {
        let at = link.ips[0].to_string();
        let computer = self.at(&at).ok_or(SyncError::Unreachable)?;
        let secret = computer.sidecar.device_secret(&link.device_id).unwrap();
        let known = secret.is_some_and(|secret| secret.as_slice() == link.secret());
        if !known || computer.sidecar.link_state(&link.device_id, NOW).unwrap() != LinkState::Linked
        {
            return Err(match gone_answer(&computer.sidecar, body) {
                Some(said) => {
                    let said: wire::GoneAnswer = wire::decode(&said).unwrap();
                    SyncError::Gone {
                        member: said.member,
                        proof: said.proof,
                    }
                }
                None => SyncError::Unauthorized,
            });
        }
        answer(
            &computer.sidecar,
            &computer.me(),
            &link.device_id,
            body,
            &self.clock,
        )
        .map_err(|error| match error {
            HouseholdError::Removed => SyncError::MacFailed(410),
            HouseholdError::OtherGroup => SyncError::MacFailed(409),
            HouseholdError::Outdated => SyncError::MacFailed(426),
            _ => SyncError::MacFailed(503),
        })
    }

    /// A question to the computer at `place` who is first.
    fn ask(&self, place: &Place, body: &[u8]) -> Result<Vec<u8>, SyncError> {
        let computer = self.at(&place.listen[0]).ok_or(SyncError::Unreachable)?;
        let mut fresh = |proof: &str, _| self.seen.borrow_mut().insert(proof.to_owned());
        relink::answer(&computer.sidecar, body, NOW, &mut fresh)
            .unwrap()
            .ok_or(SyncError::Unauthorized)
    }

    /// One round of a computer: it says what it is, calls the computer it
    /// joined, and looks for the first one when it must.
    fn round_of(&self, computer: &Computer) -> Option<Reach> {
        tend_own(&computer.sidecar, &computer.me(), &self.clock).unwrap();
        let mut reach = None;
        for kept in computer.sidecar.kept_links().unwrap() {
            reach = Some(
                exchange_by(
                    &computer.sidecar,
                    &computer.me(),
                    &kept,
                    &self.clock,
                    &mut |body, _| self.call(&kept.link, body),
                )
                .unwrap(),
            );
        }
        if relink::must_look(&computer.sidecar).unwrap() {
            self.look(computer);
        }
        reach
    }

    fn look(&self, computer: &Computer) -> bool {
        relink::look(&computer.sidecar, &self.clock, &mut |place, body| {
            self.ask(place, body)
        })
        .unwrap()
    }

    fn phone_round(&self, phone: &mut Phone, name: &str) -> Result<(), SyncError> {
        let link = phone.link.clone();
        let done = phone::exchange_by(
            &link,
            &mut phone.kept,
            PhoneMe {
                kind: None,
                name: Some(name),
            },
            &self.clock,
            &mut |body, _| self.call(&link, body),
        );
        if done.is_err() || phone::must_look(&phone.kept) {
            let answered = done.is_ok();
            let link = phone::look(
                &mut phone.kept,
                answered,
                &self.clock,
                &mut |place, body| self.ask(place, body),
            );
            if let Some(link) = link {
                phone.link = link;
            }
        }
        done.map(|_| ())
    }

    fn round(&mut self) {
        self.clock.0.set(self.clock.0.get() + 1_000);
        for computer in self.computers() {
            self.round_of(computer);
        }
        let (mut phone, mut tablet) = (self.phone.clone(), self.tablet.clone());
        let _ = self.phone_round(&mut phone, "Pocket");
        let _ = self.phone_round(&mut tablet, "Tablet");
        self.phone = phone;
        self.tablet = tablet;
    }

    fn code(&self) -> String {
        code(&self.mac.sidecar, &self.mac.keeper)
            .unwrap()
            .expect("not saved yet")
            .to_string()
    }

    /// The laptop becomes first and keeps `keep`.
    fn move_to_laptop(&self, code: &str, keep: &[&DeviceId]) -> Moved {
        let plan = check_code(&self.laptop.sidecar, code).unwrap().unwrap();
        let shown: Vec<String> = plan.devices.iter().map(|d| d.id.clone()).collect();
        let keep: Vec<String> = keep.iter().map(ToString::to_string).collect();
        become_first(
            &self.laptop.sidecar,
            &self.laptop.me(),
            code,
            &keep,
            &shown,
            &self.clock,
        )
        .unwrap()
    }
}

fn ids(devices: &[&DeviceId]) -> BTreeSet<String> {
    devices.iter().map(ToString::to_string).collect()
}

/// The person's story: my-mac is stolen and never answers again. On
/// my-laptop they type the code and keep every device but one. Nobody links
/// again.
#[test]
fn a_stolen_first_computer_is_out_and_nobody_links_again() {
    let mut group = group();
    let (mac, laptop, mini) = (group.mac.id(), group.laptop.id(), group.mini.id());
    let (phone, tablet) = (
        group.phone.kept.own_id().unwrap(),
        group.tablet.kept.own_id().unwrap(),
    );
    let all = ids(&[&mac, &laptop, &mini, &phone, &tablet]);
    for computer in group.computers() {
        assert_eq!(computer.standing(), all, "{}", computer.name);
    }
    let code = group.code();
    saved(&group.mac.sidecar, &group.mac.keeper).unwrap();
    let old_secrets: Vec<String> = [&group.phone.link, &group.tablet.link]
        .map(|link| crate::auth::b64(link.secret()))
        .to_vec();

    group.asleep.borrow_mut().insert(MAC);
    let done = group.move_to_laptop(&code, &[&mini, &phone]);
    assert!(
        matches!(done, Moved::Done { old_first: Some(_) }),
        "{done:?}"
    );
    assert_eq!(group.laptop.standing(), ids(&[&laptop, &mini, &phone]));
    assert!(relink::awaits_devices(&group.laptop.sidecar).unwrap());

    for _ in 0..3 {
        group.round();
    }
    let kept = ids(&[&laptop, &mini, &phone]);
    assert_eq!(group.laptop.standing(), kept);
    assert_eq!(
        group.mini.standing(),
        kept,
        "my-mini found my-laptop itself"
    );
    assert!(group.phone.kept.is_member(), "the phone too");
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
    assert_eq!(group.phone.kept.first_elsewhere(), None);
    let links = group.mini.sidecar.kept_links().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].member.as_deref(), Some(laptop.as_str()));
    assert_eq!(links[0].state, "ok");
    // Each has a secret the old first computer never had.
    assert!(!old_secrets.contains(&crate::auth::b64(group.phone.link.secret())));
    // my-laptop introduces the kept computer and the kept phone afresh.
    let made = group.laptop.sidecar.introductions().unwrap();
    assert_eq!(made.len(), 1);
    assert!(group
        .phone
        .kept
        .known
        .iter()
        .all(|known| known.by == laptop.as_str()));
    // The tablet was not kept: it knows, and holds no link to my-laptop.
    assert_eq!(group.tablet.kept.out(), Some(Some("my-laptop".into())));
    assert_eq!(group.tablet.link.ips[0].to_string(), MAC);
    assert!(!group.tablet.kept.is_member());

    // my-mac comes back in the wrong hands. It learns that it is out, and
    // what it signs changes nothing.
    group.asleep.borrow_mut().clear();
    let thief = Kind::Stolen.records(&group.mac, &[&tablet], &phone);
    crate::household::Store::keep(&group.mac.sidecar, &thief).unwrap();
    for _ in 0..3 {
        group.look(&group.mac);
        group.round();
    }
    assert_eq!(
        out(&group.mac.sidecar).unwrap(),
        Some(Some("my-laptop".into()))
    );
    for computer in [&group.laptop, &group.mini] {
        assert_eq!(computer.standing(), kept, "{}", computer.name);
        assert_eq!(out(&computer.sidecar).unwrap(), None);
    }
    assert!(group.phone.kept.is_member());
}

enum Kind {
    Stolen,
}

impl Kind {
    /// What a thief at `computer` signs: `bring` admitted, `cut` removed.
    fn records(
        &self,
        computer: &Computer,
        bring: &[&DeviceId],
        cut: &DeviceId,
    ) -> Vec<hushall::Record> {
        let own = computer.id();
        let mut member = Member::new(own, read(&computer.sidecar).unwrap());
        let late = Fixed(Cell::new(NOW_MS + 100_000));
        let mut made = Vec::new();
        for device in bring {
            made.extend(member.edit(
                &late,
                Key::Device((*device).clone(), DeviceField::Joined),
                json!({"kind": "mac"}),
            ));
        }
        made.extend(member.edit(
            &late,
            Key::Device(cut.clone(), DeviceField::Removed),
            json!(true),
        ));
        assert!(!made.is_empty());
        made
    }
}

/// my-mac is given away: it is awake, so everyone hears of the move from it
/// too, and it says itself that it is out.
#[test]
fn an_awake_old_first_computer_is_told_and_tells_the_others() {
    let mut group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let tablet = group.tablet.kept.own_id().unwrap();
    let code = group.code();
    let Moved::Done {
        old_first: Some(old),
    } = group.move_to_laptop(&code, &[&mini, &phone, &tablet])
    else {
        panic!("not done");
    };
    assert!(relink::tell(&group.laptop.sidecar, &old, &mut |body, _| {
        group.call(&old.link, body)
    })
    .unwrap());
    let root = group.mac.sidecar.household_root().unwrap().unwrap();
    assert_eq!(*root.first(), group.laptop.id());
    // Its code waits to be saved no more: the group has another keeper of
    // it, its person. The seed goes at the next round.
    for _ in 0..3 {
        group.round();
    }
    assert_eq!(
        out(&group.mac.sidecar).unwrap(),
        Some(Some("my-laptop".into()))
    );
    assert!(group.phone.kept.is_member() && group.tablet.kept.is_member());
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
    assert_eq!(group.laptop.standing().len(), 4);
    assert_eq!(group.mini.standing(), group.laptop.standing());
}

/// The thief at my-mac is quick: it removes my-laptop from the group before
/// its person types the code there. The code still works on it.
#[test]
fn a_computer_the_stolen_one_removed_takes_the_group_back() {
    let mut group = group();
    let (laptop, mini, phone) = (
        group.laptop.id(),
        group.mini.id(),
        group.phone.kept.own_id().unwrap(),
    );
    let code = group.code();
    crate::household::remove(
        &group.mac.sidecar,
        &group.mac.me(),
        laptop.as_str(),
        &group.clock,
    )
    .unwrap();
    for _ in 0..3 {
        group.round();
    }
    assert!(!group.mini.standing().contains(laptop.as_str()), "removed");
    let done = group.move_to_laptop(&code, &[&mini, &phone]);
    assert!(matches!(done, Moved::Done { .. }), "{done:?}");
    group.asleep.borrow_mut().insert(MAC);
    for _ in 0..3 {
        group.round();
    }
    let kept = ids(&[&laptop, &mini, &phone]);
    assert_eq!(group.laptop.standing(), kept);
    assert_eq!(group.mini.standing(), kept);
    assert!(group.phone.kept.is_member());
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
}

/// A phone linked only to a computer that is not the first is no member: who
/// is first does not change where it syncs.
#[test]
fn a_phone_of_another_computer_alone_keeps_syncing_there() {
    let mut group = group();
    let mut own = Phone {
        link: linked(&group.mini, "Old phone", "iPhone"),
        kept: PhoneHousehold::default(),
    };
    group.phone_round(&mut own, "Old phone").unwrap();
    let mini = group.mini.id();
    let code = group.code();
    group.asleep.borrow_mut().insert(MAC);
    group.move_to_laptop(&code, &[&mini]);
    for _ in 0..3 {
        group.round();
        group.phone_round(&mut own, "Old phone").unwrap();
    }
    assert_eq!(own.link.ips[0].to_string(), MINI);
    assert_eq!(own.kept.root.as_ref().unwrap().first(), &group.laptop.id());
    assert_eq!((own.kept.out(), own.kept.first_elsewhere()), (None, None));
    assert!(!own.kept.joined && !phone::must_look(&own.kept));
}

/// Nothing is signed until the person confirms, and only for what they were
/// shown.
#[test]
fn a_move_is_shown_first_and_signs_nothing_until_it_is_confirmed() {
    let group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let tablet = group.tablet.kept.own_id().unwrap();
    let code = group.code();
    let before = read(&group.laptop.sidecar).unwrap();
    let links = group.laptop.sidecar.kept_links().unwrap().len();
    let plan = check_code(&group.laptop.sidecar, &code).unwrap().unwrap();
    assert_eq!(
        plan.devices
            .iter()
            .map(|d| d.id.clone())
            .collect::<BTreeSet<_>>(),
        ids(&[&mini, &phone, &tablet])
    );
    assert_eq!(plan.old_first.id, group.mac.id().as_str());
    assert_eq!(plan.old_first.name.as_deref(), Some("my-mac"));
    assert!(plan.old_first.last_synced.is_some(), "it called it");
    let row = |id: &DeviceId| plan.devices.iter().find(|d| d.id == id.as_str()).unwrap();
    assert_eq!(row(&phone).name.as_deref(), Some("Pocket"));
    assert_eq!(row(&phone).kind.as_deref(), Some("iPhone"));
    assert!(
        !row(&phone).vouched && !row(&mini).vouched,
        "their own claims"
    );
    assert_eq!(row(&mini).last_synced, None, "never synced with this one");
    // Cancelled: nothing changed.
    assert_eq!(read(&group.laptop.sidecar).unwrap(), before);

    // A list that is not the one shown is shown again.
    let shown: Vec<String> = plan.devices.iter().map(|d| d.id.clone()).collect();
    for (case, keep, shown) in [
        ("a device that came since", vec![], shown[1..].to_vec()),
        (
            "one kept that was not shown",
            vec!["x".to_owned()],
            shown.clone(),
        ),
    ] {
        let done = become_first(
            &group.laptop.sidecar,
            &group.laptop.me(),
            &code,
            &keep,
            &shown,
            &group.clock,
        )
        .unwrap();
        assert!(
            matches!(done, Moved::Changed(again) if again == plan),
            "{case}"
        );
        assert_eq!(read(&group.laptop.sidecar).unwrap(), before, "{case}");
        assert_eq!(group.laptop.sidecar.kept_links().unwrap().len(), links);
    }

    // Confirmed: what is signed, exactly.
    group.move_to_laptop(&code, &[&phone]);
    let after = read(&group.laptop.sidecar).unwrap();
    let own = group.laptop.id();
    let signed: BTreeMap<String, bool> = after
        .records()
        .filter(|record| record.at.by == own && record.key.membership())
        .map(|record| (record.key.to_string(), record.value.get("kind").is_some()))
        .collect();
    let expected: BTreeMap<String, bool> = [
        (&own, DeviceField::Joined, true),
        (&phone, DeviceField::Joined, true),
        (&mini, DeviceField::Removed, false),
        (&tablet, DeviceField::Removed, false),
        (&group.mac.id(), DeviceField::Removed, false),
    ]
    .map(|(device, field, admits)| (Key::Device(device.clone(), field).to_string(), admits))
    .into();
    assert_eq!(signed, expected);
    assert!(group.laptop.sidecar.kept_links().unwrap().is_empty());
}

#[test]
fn a_code_that_does_nothing_says_why() {
    let group = group();
    let code = group.code();
    let other = Computer::new("their-mac", "100.64.0.9");
    found(&other.sidecar, &other.keeper).unwrap();
    let theirs = super::code(&other.sidecar, &other.keeper).unwrap().unwrap();
    let mut slip: Vec<char> = code.chars().collect();
    slip[0] = if slip[0] == '7' { '8' } else { '7' };
    let slip: String = slip.into_iter().collect();
    let check =
        |computer: &Computer, typed: &str| check_code(&computer.sidecar, typed).unwrap().err();
    assert_eq!(
        check(&group.laptop, &code.to_lowercase().replace(' ', "-")),
        None
    );
    for (case, computer, typed, why) in [
        (
            "empty",
            &group.laptop,
            "",
            CodeRefusal::Typed(CodeError::Length),
        ),
        (
            "a slip",
            &group.laptop,
            slip.as_str(),
            CodeRefusal::Typed(CodeError::Check),
        ),
        (
            "another group's",
            &group.laptop,
            theirs.as_str(),
            CodeRefusal::Wrong,
        ),
        (
            "on the first one",
            &group.mac,
            code.as_str(),
            CodeRefusal::AlreadyFirst,
        ),
        (
            "in no group",
            &Computer::new("new", "100.64.0.8"),
            code.as_str(),
            CodeRefusal::NoGroup,
        ),
    ] {
        assert_eq!(check(computer, typed), Some(why), "{case}");
    }
    // A new code: the old one opens nothing where the new one was heard of,
    // and the new one is not known where it was not.
    new_code(&group.mac.sidecar, &group.mac.keeper, None)
        .unwrap()
        .unwrap();
    let new = group.code();
    assert_ne!(new, code);
    assert_eq!(
        check(&group.laptop, &new),
        Some(CodeRefusal::Wrong),
        "not heard yet"
    );
    group.round_of(&group.laptop);
    assert_eq!(check(&group.laptop, &new), None);
    assert_eq!(check(&group.laptop, &code), Some(CodeRefusal::Replaced));
    assert!(matches!(
        become_first(
            &group.laptop.sidecar,
            &group.laptop.me(),
            &code,
            &[],
            &[],
            &group.clock
        ),
        Ok(Moved::Refused(CodeRefusal::Replaced))
    ));
}

/// The seed is in the secret store only until its person saved the code;
/// it is never in the state file.
#[test]
fn the_code_is_kept_only_until_it_is_saved() {
    let mac = Computer::new("my-mac", MAC);
    let dump = |mac: &Computer| mac.sidecar.meta_text();
    // A secret store that refuses: no group, and nothing left behind.
    mac.keeper.lock(true);
    assert!(found(&mac.sidecar, &mac.keeper).is_err());
    assert!(mac.sidecar.household_root().unwrap().is_none());
    mac.keeper.lock(false);
    assert!(found(&mac.sidecar, &mac.keeper).unwrap());
    assert!(!found(&mac.sidecar, &mac.keeper).unwrap(), "once");
    assert_eq!(mac.keeper.held().len(), 1);
    assert!(unsaved(&mac.sidecar).unwrap());
    let first = code(&mac.sidecar, &mac.keeper).unwrap().unwrap();
    let seed = mac
        .keeper
        .seeds
        .lock()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .clone();
    assert!(
        !dump(&mac).contains(&seed),
        "the seed is not in the state file"
    );

    // "I saved it" while the store is locked: the code still shows.
    mac.keeper.lock(true);
    assert!(saved(&mac.sidecar, &mac.keeper).is_err());
    assert!(unsaved(&mac.sidecar).unwrap());
    mac.keeper.lock(false);
    saved(&mac.sidecar, &mac.keeper).unwrap();
    assert!(mac.keeper.held().is_empty(), "no copy is left");
    assert!(!unsaved(&mac.sidecar).unwrap());
    assert!(code(&mac.sidecar, &mac.keeper).unwrap().is_none());

    // A new code then takes the one of now.
    let refused = |typed| {
        new_code(&mac.sidecar, &mac.keeper, typed)
            .unwrap()
            .unwrap_err()
    };
    assert_eq!(refused(None), CodeRefusal::Wrong);
    let theirs = hushall::recovery_code(&RecordKey::generate().unwrap());
    assert_eq!(refused(Some(&theirs)), CodeRefusal::Wrong);
    assert!(mac.keeper.held().is_empty(), "nothing was made");
    new_code(&mac.sidecar, &mac.keeper, Some(&first))
        .unwrap()
        .unwrap();
    assert_eq!(mac.keeper.held().len(), 1);
    let second = code(&mac.sidecar, &mac.keeper).unwrap().unwrap();
    assert_ne!(*first, *second);
    assert_eq!(refused(Some(&first)), CodeRefusal::Replaced);
    // Made again while it still holds one: the one before goes.
    new_code(&mac.sidecar, &mac.keeper, None).unwrap().unwrap();
    assert_eq!(mac.keeper.held().len(), 1);
    // Start over: a new group, a new code, and the old seed goes, at the
    // next call when the store refused.
    let before = mac.keeper.held();
    start_over(
        &mac.sidecar,
        &mac.me(),
        Some(&mac.keeper),
        &Fixed(Cell::new(NOW_MS)),
    )
    .unwrap();
    assert_eq!(mac.keeper.held().len(), 1);
    assert_ne!(mac.keeper.held(), before);
    // Joining another computer: this group's code is worth nothing.
    let link = linked(&Computer::new("other", LAPTOP), "my-mac", "Mac");
    mac.sidecar.keep_link(&link, NOW).unwrap();
    assert!(!unsaved(&mac.sidecar).unwrap());
    mac.keeper.lock(true);
    assert!(!found(&mac.sidecar, &mac.keeper).unwrap());
    assert_eq!(mac.keeper.held().len(), 1);
    mac.keeper.lock(false);
    assert!(
        !found(&mac.sidecar, &mac.keeper).unwrap(),
        "it joined another"
    );
    assert!(mac.keeper.held().is_empty());
}

/// Only a device of the group is answered, only with its own key, once, and
/// only a kept one gets a link.
#[test]
fn a_question_who_is_first_proves_its_asker() {
    let group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let code = group.code();
    group.move_to_laptop(&code, &[&mini, &phone]);
    let places = Places::read(&group.mini.sidecar);
    let place = places.0.get(group.laptop.id().as_str()).unwrap().clone();
    let household = read(&group.mini.sidecar).unwrap();
    let signer = hushall::Signer::of(group.mini.sidecar.record_key().unwrap());
    let devices = |group: &Group| group.laptop.sidecar.devices().unwrap().len();
    let before = devices(&group);

    // A stranger who knows the household's id learns who is first, no more.
    let stranger = hushall::Signer::of(RecordKey::generate().unwrap());
    let heard = relink::ask(
        &household,
        &stranger,
        &group.laptop.id(),
        &place,
        &group.clock,
        &mut |place, body| group.ask(place, body),
    )
    .unwrap();
    assert!(heard.link.is_none() && heard.root.is_some());
    assert_eq!(devices(&group), before);

    // Changed on the way, sent to another computer, or sent twice: nothing.
    let sent = RefCell::new(Vec::new());
    relink::ask(
        &household,
        &signer,
        &group.laptop.id(),
        &place,
        &group.clock,
        &mut |_, body| {
            sent.borrow_mut().push(body.to_vec());
            Err(SyncError::Unreachable)
        },
    );
    let body = sent.borrow()[0].clone();
    let mut ask: wire::RelinkAsk = wire::decode(&body).unwrap();
    ask.half = crate::auth::b64(&[9; 32]);
    let changed = wire::encode(&ask).unwrap();
    assert!(group.ask(&place, &changed).is_err(), "another half");
    let mut elsewhere = place.clone();
    elsewhere.listen = vec![MAC.into()];
    assert!(group.ask(&elsewhere, &body).is_err(), "another computer");
    assert!(group.ask(&place, &body).is_ok());
    assert!(group.ask(&place, &body).is_err(), "a replay");

    // An answer from the wrong computer is not believed.
    let lied = relink::ask(
        &household,
        &signer,
        &group.laptop.id(),
        &place,
        &group.clock,
        &mut |place, body| {
            let reply = group.ask(place, body)?;
            let mut reply: wire::RelinkAnswer = wire::decode(&reply)?;
            reply.link.as_mut().unwrap().half = crate::auth::b64(&[7; 32]);
            Ok(wire::encode(&reply)?)
        },
    );
    assert!(lied.is_none());

    // Asked again, the new link replaces the one before: never two for one.
    assert!(group.look(&group.mini));
    for _ in 0..3 {
        let again = relink::ask(
            &read(&group.mini.sidecar).unwrap(),
            &signer,
            &group.laptop.id(),
            &place,
            &group.clock,
            &mut |place, body| group.ask(place, body),
        );
        assert!(again.is_some_and(|heard| heard.link.is_some()));
    }
    let members = group.laptop.sidecar.household_members().unwrap();
    assert_eq!(
        members.values().filter(|m| **m == mini.to_string()).count(),
        1
    );
    // Its own link is worth nothing now: it asks for one again by itself.
    assert_eq!(group.round_of(&group.mini), Some(Reach::NotSynced));
    assert_eq!(group.round_of(&group.mini), Some(Reach::Ok));
}

/// A stolen first computer can add computers that never answer: one look
/// asks a bounded number, and over several looks everyone gets a turn.
#[test]
fn one_look_asks_a_bounded_number_of_computers() {
    let group = group();
    let household = read(&group.mini.sidecar).unwrap();
    let mut places = Places::read(&group.mini.sidecar);
    for n in 0..40 {
        let fake = hushall::testkit::id(&format!("fake-{n}"));
        let place = Place {
            name: None,
            listen: vec!["100.64.0.200".into()],
        };
        places.0.insert(fake.to_string(), place);
    }
    let mut asked = BTreeSet::new();
    for _ in 0..200 {
        let look = relink::whom(&household, &places, None);
        assert_eq!(look.len(), relink::MAX_ASKED);
        assert_eq!(look[0].0, group.mac.id(), "the first computer first");
        asked.extend(look.into_iter().map(|(id, _)| id));
    }
    assert!(asked.contains(&group.laptop.id()));
    let look = relink::whom(&household, &places, Some(group.mac.id().as_str()));
    assert!(look.iter().all(|(id, _)| *id != group.mac.id()), "called");
}

/// A phone whose clock is ten minutes off is told the time, asks again, and
/// is linked.
#[test]
fn a_clock_that_is_off_is_set_right_on_the_way() {
    let group = group();
    let phone = group.phone.kept.own_id().unwrap();
    let code = group.code();
    group.move_to_laptop(&code, &[&phone]);
    let mut kept = group.phone.kept.clone();
    let late = Fixed(Cell::new(NOW_MS - 600_000));
    let link = phone::look(&mut kept, true, &late, &mut |place, body| {
        group.ask(place, body)
    });
    assert!(link.is_some());
    assert_eq!(kept.offset_secs, 600);
}

/// A group of a build from before has no recovery code. Its first computer
/// founds the group anew; each device it had linked is in again at its next
/// call, with no new link, and the code waits to be saved.
#[test]
fn a_group_from_before_gets_its_code_and_nobody_links_again() {
    let dir = tempfile::tempdir().unwrap();
    let keeper = FakeKeeper::default();
    let (phone, own) = {
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let phone = sidecar.add_device("Pocket", 1).unwrap();
        sidecar.note_model(&phone.id, "iPhone").unwrap();
        (phone, sidecar.member_id().unwrap())
    };
    let kept = {
        let mut made = PhoneHousehold::default();
        made.made_id().unwrap();
        made
    };
    let phone_id = kept.own_id().unwrap();
    {
        // The first computer named itself nowhere; its records did.
        let conn = rusqlite::Connection::open(dir.path().join(crate::SIDECAR_FILE)).unwrap();
        for device in [own.as_str(), phone_id.as_str()] {
            conn.execute(
                "INSERT INTO household(key, writer, record) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    format!("device/{device}/joined"),
                    own,
                    json!({"key": format!("device/{device}/joined"), "value": {"kind": "mac"},
                        "at": {"wall_ms": 5, "n": 0, "by": own}, "sig": "AAAA"})
                    .to_string()
                ],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO household_members(device_id, member) VALUES (?1, ?2)",
            [phone.id.as_str(), phone_id.as_str()],
        )
        .unwrap();
    }
    let sidecar = Sidecar::open(dir.path()).unwrap();
    assert_eq!(read(&sidecar).unwrap().records().count(), 0, "dropped");
    assert_eq!(sidecar.member_id().unwrap(), own, "its key stays");
    assert_eq!(
        sidecar.devices().unwrap().len(),
        1,
        "the phone stays linked"
    );
    let clock = Fixed(Cell::new(NOW_MS));
    let me = Me {
        name: "my-mac".into(),
        kind: "mac".into(),
        listen: None,
    };
    let link = PairingLink::new(
        sidecar.mac_id().unwrap(),
        phone.id.clone(),
        None,
        vec![MAC.parse().unwrap()],
        crate::DEFAULT_PORT,
        &phone.secret,
    )
    .unwrap();
    // The phone, updated first, holds a first computer named the old way.
    let mut file = serde_json::to_value(&kept).unwrap();
    file["root"] = json!({"id": own, "key": own});
    let mut kept: PhoneHousehold = serde_json::from_value(file).unwrap();
    let call = |kept: &mut PhoneHousehold| {
        phone::exchange_by(&link, kept, PhoneMe::default(), &clock, &mut |body, _| {
            answer(&sidecar, &me, &phone.id, body, &clock).map_err(|error| match error {
                HouseholdError::Busy => SyncError::MacFailed(503),
                other => panic!("{other}"),
            })
        })
    };
    assert!(
        matches!(call(&mut kept), Err(SyncError::MacFailed(503))),
        "not founded yet"
    );
    assert!(found(&sidecar, &keeper).unwrap());
    call(&mut kept).unwrap();
    assert!(kept.is_member());
    assert_eq!(kept.own_id(), Some(phone_id));
    assert!(unsaved(&sidecar).unwrap());
    // Opened again: nothing more goes.
    let again = Sidecar::open(dir.path()).unwrap();
    assert_eq!(read(&again).unwrap(), read(&sidecar).unwrap());
    assert!(read(&again).unwrap().records().count() > 1);
}

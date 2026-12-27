//! Moving the first computer, end to end, in process: four computers and a
//! phone, each with its own state, the listener's part played by the test.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

use super::*;
use crate::client::{PairingLink, SyncError};
use crate::household::branch::{self, Chosen, Split};
use crate::household::phone::{self, PhoneHousehold, PhoneMe};
use crate::household::relink::{self, Place, Places, Turns};
use crate::household::test_keeper::FakeKeeper;
use crate::household::{answer, exchange_by, gone_answer, read, tend_own, Reach};
use crate::household::{cut_off, may_send_rooms};
use crate::sidecar::LinkState;
use crate::wire;

mod buried;
mod passed_on;
mod search;
mod typed;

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
const STUDIO: &str = "100.64.0.4";

struct Computer {
    name: &'static str,
    at: &'static str,
    sidecar: Sidecar,
    keeper: FakeKeeper,
    /// The last code its person wrote down here, as it was shown.
    written: RefCell<String>,
}

impl Computer {
    fn new(name: &'static str, at: &'static str) -> Self {
        Self::on(Sidecar::in_memory().unwrap(), name, at)
    }

    fn on(sidecar: Sidecar, name: &'static str, at: &'static str) -> Self {
        Self {
            name,
            at,
            sidecar,
            keeper: FakeKeeper::default(),
            written: RefCell::default(),
        }
    }

    /// The code to come, which its person writes down.
    fn next(&self) -> NextCode {
        let next = NextCode::new().unwrap();
        self.written.replace(next.code().to_string());
        next
    }

    /// Makes a new code, as its person sees it, saves it and says so.
    fn renew(&self, typed: Option<&str>) -> Result<String, CodeRefusal> {
        may_renew(&self.sidecar, &self.keeper, typed).unwrap()?;
        let next = self.next();
        new_code(&self.sidecar, &self.keeper, typed, &next).unwrap()?;
        Ok(self.written.borrow().clone())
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

    /// The code this computer holds until it is saved.
    fn code(&self) -> Option<String> {
        super::code(&self.sidecar, &self.keeper)
            .unwrap()
            .map(|code| code.to_string())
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
    /// A fourth computer, in the groups that need one.
    studio: Option<Computer>,
    phone: Phone,
    tablet: Phone,
    clock: Fixed,
    asleep: RefCell<BTreeSet<&'static str>>,
    /// Computers that refuse the household and answer all else: a thief's.
    refuses: RefCell<BTreeSet<&'static str>>,
    /// Computers of a thief that say who is first in words of their own.
    says: RefCell<BTreeMap<&'static str, serde_json::Value>>,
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
    group_with(Computer::new("my-laptop", LAPTOP))
}

/// [`group`] and my-studio, which joined too.
fn group_of_four() -> Group {
    let mut group = group();
    let studio = Computer::new("my-studio", STUDIO);
    let link = linked(&group.mac, studio.name, "Mac");
    studio.sidecar.keep_link(&link, NOW).unwrap();
    group.studio = Some(studio);
    for _ in 0..2 {
        group.round();
    }
    group
}

fn group_with(laptop: Computer) -> Group {
    let (mac, mini) = (Computer::new("my-mac", MAC), Computer::new("my-mini", MINI));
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
        studio: None,
        phone,
        tablet,
        clock: Fixed(Cell::new(NOW_MS)),
        asleep: RefCell::default(),
        refuses: RefCell::default(),
        says: RefCell::default(),
        seen: RefCell::default(),
    };
    for _ in 0..2 {
        group.round();
    }
    group
}

impl Group {
    fn computers(&self) -> Vec<&Computer> {
        let mut computers = vec![&self.mac, &self.laptop, &self.mini];
        computers.extend(&self.studio);
        computers
    }

    fn studio(&self) -> &Computer {
        self.studio.as_ref().expect("a group of four")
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
        if self.refuses.borrow().contains(computer.at) {
            return Err(SyncError::MacFailed(500));
        }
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

    /// A question put to the address `at`: who is first, or for a link.
    fn ask(&self, at: &str, body: &[u8]) -> Result<Vec<u8>, SyncError> {
        let computer = self.at(at).ok_or(SyncError::Unreachable)?;
        let mut fresh =
            |_: &DeviceId, proof: &str, _| self.seen.borrow_mut().insert(proof.to_owned());
        let answer = relink::answer(&computer.sidecar, None, body, NOW, &mut fresh)
            .unwrap()
            .ok_or(SyncError::Unauthorized)?;
        let Some(says) = self.says.borrow().get(computer.at).cloned() else {
            return Ok(answer);
        };
        // The chain proves itself, so the answer's own signature is as good
        // with any.
        let mut answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        answer["charter"] = says;
        Ok(serde_json::to_vec(&answer).unwrap())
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
        relink::look(
            &computer.sidecar,
            &mut Turns::default(),
            &self.clock,
            &mut |at, body| self.ask(at, body),
        )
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
                &mut Turns::default(),
                answered,
                &self.clock,
                &mut |at, body| self.ask(at, body),
                &mut |_| (),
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
        self.mac.code().expect("not saved yet")
    }

    /// The laptop becomes first and keeps `keep`.
    fn move_to_laptop(&self, code: &str, keep: &[&DeviceId]) -> Moved {
        self.move_to(&self.laptop, code, keep)
    }

    fn move_to(&self, computer: &Computer, code: &str, keep: &[&DeviceId]) -> Moved {
        let plan = check_code(&computer.sidecar, code, NOW).unwrap().unwrap();
        let shown: Vec<String> = plan.devices.iter().map(|d| d.id.clone()).collect();
        let keep: Vec<String> = keep.iter().map(ToString::to_string).collect();
        let (keep, shown) = (keep.as_slice(), shown.as_slice());
        let may = may_move(&computer.sidecar, code, (keep, shown), NOW).unwrap();
        assert_eq!(may, MayMove::Yes);
        become_first(
            &computer.sidecar,
            &computer.me(),
            code,
            &computer.next(),
            (keep, shown),
            &self.clock,
        )
        .unwrap()
    }

    fn choose(&self, computer: &Computer, code: &str) -> Chosen {
        branch::choose(
            &computer.sidecar,
            code,
            &mut Turns::default(),
            &self.clock,
            &mut |at, body| self.ask(at, body),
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
    let plan = check_code(&group.laptop.sidecar, &code, NOW)
        .unwrap()
        .unwrap();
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
        let may = may_move(&group.laptop.sidecar, &code, (&keep, &shown), NOW).unwrap();
        assert_eq!(may, MayMove::Changed(plan.clone()), "{case}");
        let done = become_first(
            &group.laptop.sidecar,
            &group.laptop.me(),
            &code,
            &group.laptop.next(),
            (&keep, &shown),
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
        |computer: &Computer, typed: &str| check_code(&computer.sidecar, typed, NOW).unwrap().err();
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
    let new = group.mac.renew(None).unwrap();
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
            &group.laptop.next(),
            (&[], &[]),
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
        let why = may_renew(&mac.sidecar, &mac.keeper, typed).unwrap();
        let next = NextCode::new().unwrap();
        let made = new_code(&mac.sidecar, &mac.keeper, typed, &next).unwrap();
        assert_eq!(made, why, "checked before the new one is shown");
        made.unwrap_err()
    };
    assert_eq!(refused(None), CodeRefusal::Wrong);
    let theirs = hushall::recovery_code(&RecordKey::generate().unwrap());
    assert_eq!(refused(Some(&theirs)), CodeRefusal::Wrong);
    assert!(mac.keeper.held().is_empty(), "nothing was made");
    let second = mac.renew(Some(&first)).unwrap();
    assert_ne!(*first, *second);
    assert_eq!(refused(Some(&first)), CodeRefusal::Replaced);
    assert!(mac.keeper.held().is_empty(), "its person saved it before");
    assert!(!unsaved(&mac.sidecar).unwrap());
    // Start over: a new group, a new code, which is held until it is saved.
    start_over(
        &mac.sidecar,
        &mac.me(),
        Some(&mac.keeper),
        &Fixed(Cell::new(NOW_MS)),
    )
    .unwrap();
    assert_eq!(mac.keeper.held().len(), 1);
    // A new code made while it still holds one: that one goes.
    mac.renew(None).unwrap();
    assert!(mac.keeper.held().is_empty() && !unsaved(&mac.sidecar).unwrap());
    start_over(
        &mac.sidecar,
        &mac.me(),
        Some(&mac.keeper),
        &Fixed(Cell::new(NOW_MS)),
    )
    .unwrap();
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
        (LAPTOP, &place),
        &group.clock,
        &mut |at, body| group.ask(at, body),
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
        (LAPTOP, &place),
        &group.clock,
        &mut |_, body| {
            sent.borrow_mut().push(body.to_vec());
            Err(SyncError::Unreachable)
        },
    );
    let body = sent.borrow()[0].clone();
    let mut ask: wire::RelinkAsk = wire::decode(&body).unwrap();
    ask.link.as_mut().unwrap().half = crate::auth::b64(&[9; 32]);
    let changed = wire::encode(&ask).unwrap();
    assert!(group.ask(LAPTOP, &changed).is_err(), "another half");
    assert!(group.ask(MAC, &body).is_err(), "another computer");
    assert!(group.ask(LAPTOP, &body).is_ok());
    assert!(group.ask(LAPTOP, &body).is_err(), "a replay");

    // An answer from the wrong computer is not believed.
    let lied = relink::ask(
        &household,
        &signer,
        &group.laptop.id(),
        (LAPTOP, &place),
        &group.clock,
        &mut |at, body| {
            let reply = group.ask(at, body)?;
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
            (LAPTOP, &place),
            &group.clock,
            &mut |at, body| group.ask(at, body),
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

/// A clock that a test moves on by the seconds each question takes.
struct Slow(Cell<u64>);

impl Clock for Slow {
    fn wall_ms(&self) -> u64 {
        NOW_MS
    }
    fn mono(&self) -> Duration {
        Duration::from_secs(self.0.get())
    }
}

/// Places of `count` computers a stolen first computer planted, first heard
/// of `since`, all in one second, beside the real ones.
fn planted(places: &Places, count: usize, since: i64, honest: &DeviceId) -> Places {
    let mut places = places.clone();
    for n in 0..count {
        let fake = hushall::testkit::id(&format!("fake-{n}"));
        let place = Place {
            listen: vec![format!("100.65.{}.{}", n / 250, n % 250)],
            since: Some(since),
            turn: Some(100 + n as u64),
            ..Place::default()
        };
        places.0.insert(fake.to_string(), place);
    }
    // All of them have their turn before the honest one.
    places.0.get_mut(honest.as_str()).unwrap().turn = Some(10_000);
    places.trusted()
}

/// The looks it takes until my-laptop is asked, when each question takes
/// `takes` seconds, and the most seconds one look took.
fn looks_until(places: &Places, first: &DeviceId, takes: u64) -> (usize, u64) {
    let mut turns = Turns::default();
    let mut longest = 0;
    for look in 1..1_000 {
        let clock = Slow(Cell::new(5));
        let mut search = relink::Search::new(
            places,
            Some(first.as_str()),
            &mut turns,
            relink::For::Look,
            &clock,
        );
        let mut met = false;
        while let Some(at) = search.next(&clock) {
            assert_ne!(at, MAC, "called just now");
            clock.0.set(clock.0.get() + takes);
            met |= at == LAPTOP;
        }
        longest = longest.max(clock.0.get() - 5);
        if met {
            return (look, longest);
        }
    }
    panic!("never asked");
}

/// The table of the check of 0da746f16: a stolen first computer adds as many
/// computers as a group takes, which answer slowly or never. A question takes
/// ten seconds at most.
#[test]
fn many_added_computers_do_not_hide_an_honest_one() {
    let group = group();
    let (first, honest) = (group.mac.id(), group.laptop.id());
    let places = Places::read(&group.mini.sidecar);
    assert_eq!(places.0.len(), 2);
    let long_ago = NOW - 30 * DAY;
    // Planted, when first heard of, when the honest one was, seconds a
    // question takes, and the looks it takes. my-mac and my-laptop have a
    // place too, so 510 more fill the table.
    let rows = [
        ("none planted", 0, NOW, NOW - DAY, 10, 1),
        ("known for long, 15 slow", 15, NOW, long_ago, 10, 1),
        ("known for long, 240 fast", 240, NOW, long_ago, 0, 1),
        ("known for long, 510 silent", 510, NOW, long_ago, 10, 1),
        ("new, 15 slow", 15, NOW, NOW - DAY, 10, 2),
        ("new, 60 slow", 60, NOW, NOW - DAY, 10, 6),
        ("new, 240 at 2 s", 240, NOW, NOW - DAY, 2, 11),
        ("new, 240 silent", 240, NOW, NOW - DAY, 10, 21),
        ("new, 510 silent", 510, NOW, NOW - DAY, 10, 43),
        // Planted a week and more ago, and known longer than the honest one.
        ("old, 240 at 2 s", 240, long_ago - DAY, long_ago, 2, 9),
        ("old, 240 silent", 240, long_ago - DAY, long_ago, 10, 40),
        ("old, 510 silent", 510, long_ago - DAY, long_ago, 10, 85),
    ];
    for (case, count, since, honest_since, takes, expected) in rows {
        let mut places = planted(&places, count, since, &honest);
        places.0.get_mut(honest.as_str()).unwrap().since = Some(honest_since);
        let (looks, longest) = looks_until(&places, &first, takes);
        assert_eq!(looks, expected, "{case}");
        assert!(looks <= relink::LOOKS_AT_MOST, "{case}");
        assert!(longest <= 130, "{case}: a look took {longest} s");
    }
    assert_eq!(relink::LOOKS_AT_MOST, 86);
}

/// Whom one look asks, in what order: the computers known for long, the one
/// known longest first, and then the ring, from where the look before
/// stopped.
#[test]
fn a_look_asks_the_computers_known_for_long_and_then_goes_on_round_the_ring() {
    let id = hushall::testkit::id;
    let mut places = Places::default();
    let mut turn = 0;
    let mut at = BTreeMap::new();
    let mut add = |name: &str, since: Option<i64>| {
        turn += 1;
        let address = format!("100.64.1.{turn}");
        at.insert(address.clone(), id(name));
        let place = Place {
            listen: vec![address],
            since,
            turn: Some(turn),
            ..Place::default()
        };
        places.0.insert(id(name).to_string(), place);
    };
    let news: Vec<String> = (0..40).map(|n| format!("new-{n}")).collect();
    for (n, name) in news.iter().enumerate() {
        add(name, Some(NOW - 7 * DAY + 1 + n as i64));
    }
    add("a week", Some(NOW - 7 * DAY));
    add("a month", Some(NOW - 30 * DAY));
    add("before times were kept", None);
    let places = places.trusted();
    let clock = Slow(Cell::new(5));
    let mut turns = Turns::default();
    let mut look = || {
        let mut search = relink::Search::new(&places, None, &mut turns, relink::For::Look, &clock);
        std::iter::from_fn(|| search.next(&clock).map(|address| at[&address].clone()))
            .collect::<Vec<_>>()
    };
    let ids = |names: &[String]| names.iter().map(|name| id(name)).collect::<Vec<_>>();
    let known = ["before times were kept", "a month", "a week"].map(id);
    let one = look();
    assert_eq!(one[..3], known, "the one known longest first");
    assert_eq!(one[3..], ids(&news[..relink::RING_AT_MOST]));
    // The next look goes on with those that had no turn yet, passes the known
    // ones it asked, and begins again.
    let two = look();
    assert_eq!(two[..3], known);
    assert_eq!(two[3..19], ids(&news[24..]));
    assert_eq!(two[19..], ids(&news[..8]));
}

/// A computer that lies about its clock is not asked a second time when its
/// answer took long.
#[test]
fn a_slow_computer_with_a_wrong_clock_is_asked_once() {
    let group = group();
    let household = read(&group.mini.sidecar).unwrap();
    let signer = hushall::Signer::of(group.mini.sidecar.record_key().unwrap());
    let place = Places::read(&group.mini.sidecar).0[group.laptop.id().as_str()].clone();
    for (takes, asks) in [(0, 2), (2, 2), (3, 1)] {
        let clock = Slow(Cell::new(5));
        let mut asked = 0;
        relink::ask(
            &household,
            &signer,
            &group.laptop.id(),
            (LAPTOP, &place),
            &clock,
            &mut |_, body| {
                asked += 1;
                clock.0.set(clock.0.get() + takes);
                let laptop = &group.laptop.sidecar;
                let answer = relink::answer(laptop, None, body, NOW + 600, &mut |_, _, _| true);
                Ok(answer.unwrap().unwrap())
            },
        );
        assert_eq!(asked, asks, "{takes} s");
    }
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
    let turns = &mut Turns::default();
    let link = phone::look(
        &mut kept,
        turns,
        true,
        &late,
        &mut |at, body| group.ask(at, body),
        &mut |_| (),
    );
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

/// The thief at my-mac refuses the household, and answers who is first
/// honestly, with its old word. Both the kept computer and the kept phone
/// still find my-laptop, at once.
#[test]
fn a_thief_that_says_it_is_still_first_does_not_end_the_search() {
    let mut group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let code = group.code();
    group.move_to_laptop(&code, &[&mini, &phone]);
    group.refuses.borrow_mut().insert(MAC);
    group.round();
    assert_eq!(
        group.mac.sidecar.household_root().unwrap().unwrap().first(),
        &group.mac.id(),
        "it says its old word"
    );
    let links = group.mini.sidecar.kept_links().unwrap();
    assert_eq!(links[0].member.as_deref(), Some(group.laptop.id().as_str()));
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
    group.round();
    assert!(group.phone.kept.is_member());
    assert_eq!(group.mini.standing(), group.laptop.standing());
}

/// While nobody else answers, a computer that refuses the household gets no
/// rooms, though this one knows of no move.
#[test]
fn a_first_computer_that_refuses_the_household_gets_no_rooms() {
    let group = group();
    let link = || group.mini.sidecar.kept_links().unwrap().remove(0);
    assert!(may_send_rooms(&group.mini.sidecar, &link()).unwrap());
    group.refuses.borrow_mut().insert(MAC);
    group.asleep.borrow_mut().insert(LAPTOP);
    assert_eq!(group.round_of(&group.mini), Some(Reach::NotSynced));
    assert!(!may_send_rooms(&group.mini.sidecar, &link()).unwrap());
    group.refuses.borrow_mut().clear();
    group.round_of(&group.mini);
    assert_eq!(group.round_of(&group.mini), Some(Reach::Ok));
    assert!(may_send_rooms(&group.mini.sidecar, &link()).unwrap());
}

/// A move puts the code its person saved in the place of the one they typed,
/// and no copy of it stays on the new first computer. The one typed is dead there, on every device that hears of
/// the move, and on the computer that was first, whose own copy goes.
#[test]
fn a_move_makes_a_new_code_and_the_old_one_is_dead_everywhere() {
    let mut group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let old = group.code();
    assert_eq!(group.mac.keeper.held().len(), 1, "never saved");
    let Moved::Done {
        old_first: Some(link),
    } = group.move_to_laptop(&old, &[&mini, &phone])
    else {
        panic!("not done");
    };
    assert!(!unsaved(&group.laptop.sidecar).unwrap());
    assert_eq!(group.laptop.code(), None);
    assert!(group.laptop.keeper.held().is_empty(), "never kept");
    let new = group.laptop.written.borrow().clone();
    assert_ne!(new, old);
    relink::tell(&group.laptop.sidecar, &link, &mut |body, _| {
        group.call(&link.link, body)
    })
    .unwrap();
    group.round();
    group.round();
    // The computer that was first: no code, no seed, and no way back with
    // either the code or the seed it held.
    assert_eq!(group.mac.code(), None);
    keep_up(&group.mac.sidecar, &group.mac.keeper).unwrap();
    assert!(group.mac.keeper.held().is_empty());
    assert_eq!(group.mac.renew(None), Err(CodeRefusal::NotFirst));
    for computer in [&group.mac, &group.mini] {
        assert_eq!(
            check_code(&computer.sidecar, &old, NOW).unwrap().err(),
            Some(CodeRefusal::Replaced),
            "{}",
            computer.name
        );
    }
    assert_eq!(
        check_code(&group.mini.sidecar, &new, NOW).unwrap().err(),
        None
    );
    assert_eq!(
        group.laptop.renew(None),
        Err(CodeRefusal::Wrong),
        "it asks for the code"
    );
    assert!(group.laptop.renew(Some(&new)).is_ok());
}

/// The person sees the new code and presses Cancel, or the computer breaks
/// then: nothing was signed or kept, and the old code still moves the group.
#[test]
fn a_new_code_that_was_only_shown_changes_nothing() {
    let group = group();
    let code = group.code();
    let state = |computer: &Computer| {
        (
            computer.sidecar.meta_text(),
            read(&computer.sidecar).unwrap(),
            computer.sidecar.kept_links().unwrap().len(),
            computer.keeper.held(),
        )
    };
    let before = [state(&group.laptop), state(&group.mac)];
    let plan = check_code(&group.laptop.sidecar, &code, NOW)
        .unwrap()
        .unwrap();
    let shown: Vec<String> = plan.devices.iter().map(|d| d.id.clone()).collect();
    let may = may_move(&group.laptop.sidecar, &code, (&shown, &shown), NOW).unwrap();
    assert_eq!(may, MayMove::Yes);
    let next = group.laptop.next();
    assert!(!format!("{next:?}").contains(&*next.code()));
    drop(next);
    let shown_only = group.laptop.written.borrow().clone();
    assert_eq!(
        may_renew(&group.mac.sidecar, &group.mac.keeper, Some(&code)).unwrap(),
        Ok(())
    );
    group.mac.next();
    assert_eq!([state(&group.laptop), state(&group.mac)], before);
    // The code that was only shown opens nothing.
    assert_eq!(
        check_code(&group.laptop.sidecar, &shown_only, NOW)
            .unwrap()
            .err(),
        Some(CodeRefusal::Wrong)
    );
    assert!(matches!(
        group.move_to_laptop(&code, &[]),
        Moved::Done { .. }
    ));
}

const DAY: i64 = 24 * 60 * 60;

/// The thief adds a device with the name of a real one, and stamps it years
/// ago. The person sees when this computer itself first heard of each, and
/// which share a name.
#[test]
fn the_list_says_since_when_this_computer_knows_each_device() {
    let mut group = group();
    let phone = group.phone.kept.own_id().unwrap();
    let code = group.code();
    let since = NOW + 1;
    group.clock.0.set(NOW_MS + 30 * 86_400_000);
    let mut twin = Phone {
        link: linked(&group.mac, "Twin", "iPhone"),
        kept: PhoneHousehold::default(),
    };
    group.phone_round(&mut twin, " pocket").unwrap_or(());
    group.phone_round(&mut twin, "pocket").unwrap();
    group.phone_round(&mut twin, "pocket").unwrap();
    group.round();
    let twin = twin.kept.own_id().unwrap();
    let now = NOW + 30 * DAY + 60;
    let plan = |now| {
        check_code(&group.laptop.sidecar, &code, now)
            .unwrap()
            .unwrap()
    };
    let at = |plan: &MovePlan, id: &DeviceId| {
        plan.devices
            .iter()
            .find(|d| d.id == id.as_str())
            .unwrap()
            .clone()
    };
    let today = plan(now);
    let (real, planted) = (at(&today, &phone), at(&today, &twin));
    assert!((since..since + 60).contains(&real.known_since.unwrap()));
    assert!(planted.known_since.unwrap() > now - DAY);
    assert_eq!((real.new, planted.new), (false, true));
    assert!(real.same_name && planted.same_name, "both are said");
    assert!(real.doubtful() && planted.doubtful());
    let mini = at(&today, &group.mini.id());
    assert!(!mini.doubtful(), "{mini:?}");
    // A week later it is no longer new; the shared name is still said.
    let later = at(&plan(now + 8 * DAY), &twin);
    assert_eq!((later.new, later.same_name), (false, true));
    // Its times are this computer's own: nothing of them is in a record.
    let records = serde_json::to_string(&relink::values(&read(&group.laptop.sidecar).unwrap()));
    assert!(!records.unwrap().contains("known_since"));
}

/// Devices linked to my-laptop only are in the list too. One that its person
/// does not choose is refused at once, and one they choose is a member.
#[test]
fn a_device_linked_here_only_is_listed_and_goes_unless_it_is_chosen() {
    for keeps in [false, true] {
        let group = group();
        let mut own = Phone {
            link: linked(&group.laptop, "Old tablet", "iPad"),
            kept: PhoneHousehold::default(),
        };
        // It never said its key.
        let silent = linked(&group.laptop, "Older phone", "iPhone");
        group.phone_round(&mut own, "Old tablet").unwrap();
        let own_id = own.kept.own_id().unwrap();
        let code = group.code();
        let plan = check_code(&group.laptop.sidecar, &code, NOW)
            .unwrap()
            .unwrap();
        let local: BTreeMap<&str, Option<&str>> = plan
            .devices
            .iter()
            .filter(|device| device.local_only)
            .map(|device| (device.id.as_str(), device.kind.as_deref()))
            .collect();
        let silent_id = DeviceId::new(silent.device_id.as_str()).unwrap();
        assert_eq!(
            local,
            BTreeMap::from([
                (own_id.as_str(), Some("iPad")),
                (silent.device_id.as_str(), Some("iPhone"))
            ])
        );
        let keep: &[&DeviceId] = if keeps { &[&own_id, &silent_id] } else { &[] };
        assert!(matches!(
            group.move_to_laptop(&code, keep),
            Moved::Done { .. }
        ));
        assert_eq!(group.laptop.sidecar.devices().unwrap().len(), keep.len());
        assert_eq!(
            group.laptop.standing().contains(own_id.as_str()),
            keeps,
            "at once"
        );
        let called = group.phone_round(&mut own, "Old tablet");
        assert_eq!(called.is_ok(), keeps);
        assert_eq!(group.laptop.standing().contains(own_id.as_str()), keeps);
        let mut late = Phone {
            link: silent,
            kept: PhoneHousehold::default(),
        };
        assert_eq!(group.phone_round(&mut late, "Older phone").is_ok(), keeps);
        assert_eq!(group.laptop.standing().len(), if keeps { 3 } else { 1 });
    }
}

/// The old code used twice: my-mac makes a new code while my-mini and the
/// phone are away, and a thief takes my-laptop over with the old one. Those
/// that heard the thief first follow it. They say that there are two, and
/// the code of now brings each back, with nobody linking again.
#[test]
fn a_typed_code_brings_a_captured_device_back() {
    let mut group = group();
    let old = group.code();
    let mine = group.mac.id();
    let (mini, phone_id) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let now = group.mac.renew(Some(&old)).unwrap();
    group.asleep.borrow_mut().insert(MAC);
    group.move_to_laptop(&old, &[&mini, &phone_id]);
    let theirs = group.laptop.written.borrow().clone();
    group.round();
    group.round();
    let mut phone = group.phone.clone();
    assert_eq!(phone.link.ips[0].to_string(), LAPTOP, "captured");
    assert_eq!(branch::split(&group.mini.sidecar).unwrap(), None);

    group.asleep.borrow_mut().clear();
    group.look(&group.mini);
    let turns = &mut Turns::default();
    phone::look(
        &mut phone.kept,
        turns,
        true,
        &group.clock,
        &mut |at, body| group.ask(at, body),
        &mut |_| (),
    );
    let split = Some(Split {
        followed: Some("my-laptop".into()),
        other: Some("my-mac".into()),
        followed_vouched: false,
        other_vouched: false,
    });
    assert_eq!(branch::split(&group.mini.sidecar).unwrap(), split);
    assert_eq!(phone.kept.split(), split);
    // Kept in the phone's file.
    let file = serde_json::to_string(&phone.kept).unwrap();
    assert_eq!(
        serde_json::from_str::<PhoneHousehold>(&file).unwrap(),
        phone.kept
    );

    let choose = |phone: &mut Phone, code: &str| {
        phone::choose(
            &mut phone.kept,
            code,
            &mut Turns::default(),
            &group.clock,
            &mut |at, body| group.ask(at, body),
        )
    };
    for (code, why) in [
        (old.as_str(), CodeRefusal::Replaced),
        ("7", CodeRefusal::Typed(CodeError::Length)),
    ] {
        assert_eq!(group.choose(&group.mini, code), Chosen::Refused(why));
        assert_eq!(choose(&mut phone, code), Chosen::Refused(why));
    }
    // The other way: a device that says which branch it follows keeps it.
    let mut other = phone.clone();
    assert_eq!(choose(&mut other, &theirs), Chosen::Kept);
    assert_eq!(other.kept.split(), None);

    assert_eq!(group.choose(&group.mini, &now), Chosen::Switched);
    assert_eq!(choose(&mut phone, &now), Chosen::Switched);
    let link = phone::look(
        &mut phone.kept,
        turns,
        false,
        &group.clock,
        &mut |at, body| group.ask(at, body),
        &mut |_| (),
    );
    phone.link = link.expect("my-mac kept it all along");
    group.phone = phone;
    for _ in 0..3 {
        group.round();
    }
    assert_eq!(group.phone.link.ips[0].to_string(), MAC);
    assert!(group.phone.kept.is_member());
    let links = group.mini.sidecar.kept_links().unwrap();
    assert_eq!(links[0].member.as_deref(), Some(mine.as_str()));
    assert_eq!(links[0].state, "ok");
    assert_eq!(group.mini.standing(), group.mac.standing());
    // Settled: the thief goes on saying so, and nobody is asked again.
    group.look(&group.mini);
    assert_eq!(branch::split(&group.mini.sidecar).unwrap(), None);
    assert_eq!(group.choose(&group.mini, &now), Chosen::Kept);
}

/// A branch this device heard nothing of is looked for when its code is
/// typed.
#[test]
fn a_typed_code_finds_its_branch_at_the_other_computers() {
    let group = group();
    let old = group.code();
    let mini = group.mini.id();
    let now = group.mac.renew(Some(&old)).unwrap();
    // Not another branch: a newer word this computer had not heard.
    assert_eq!(group.choose(&group.mini, &now), Chosen::Switched);
    assert_eq!(group.choose(&group.mini, &now), Chosen::Kept);
    group.asleep.borrow_mut().insert(MAC);
    group.move_to_laptop(&old, &[&mini]);
    let theirs = group.laptop.written.borrow().clone();
    assert_eq!(branch::split(&group.mini.sidecar).unwrap(), None);
    group.asleep.borrow_mut().insert(LAPTOP);
    assert_eq!(
        group.choose(&group.mini, &theirs),
        Chosen::Refused(CodeRefusal::Wrong)
    );
    group.asleep.borrow_mut().remove(LAPTOP);
    assert_eq!(group.choose(&group.mini, &theirs), Chosen::Switched);
}

/// A computer that knows of a move sends nothing more to the computer that
/// was first, though the new one does not answer yet.
#[test]
fn a_computer_that_knows_of_a_move_calls_the_old_first_one_no_more() {
    let mut group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let code = group.code();
    let Moved::Done {
        old_first: Some(old),
    } = group.move_to_laptop(&code, &[&mini, &phone])
    else {
        panic!("not done");
    };
    relink::tell(&group.laptop.sidecar, &old, &mut |body, _| {
        group.call(&old.link, body)
    })
    .unwrap();
    group.asleep.borrow_mut().insert(LAPTOP);
    group.round();
    let kept = group.mini.sidecar.kept_links().unwrap().remove(0);
    assert_eq!(kept.member.as_deref(), Some(group.mac.id().as_str()));
    assert!(cut_off(&group.mini.sidecar, &kept).unwrap());
    assert!(!may_send_rooms(&group.mini.sidecar, &kept).unwrap());
    let mut calls = 0;
    let reach = exchange_by(
        &group.mini.sidecar,
        &group.mini.me(),
        &kept,
        &group.clock,
        &mut |_, _| {
            calls += 1;
            Err(SyncError::Unreachable)
        },
    )
    .unwrap();
    assert_eq!((reach, calls), (Reach::NotSynced, 0));
    assert!(relink::must_look(&group.mini.sidecar).unwrap());
    group.asleep.borrow_mut().clear();
    for _ in 0..2 {
        group.round();
    }
    let kept = group.mini.sidecar.kept_links().unwrap().remove(0);
    assert!(may_send_rooms(&group.mini.sidecar, &kept).unwrap());
}

/// A stolen first computer adds more computers than there are places: none
/// known before goes for one, and the places kept free for computers a code
/// made first stay free. One whole answer of a new first computer that stood
/// for a week, and no later one, ends the places of those it did not keep.
#[test]
fn a_known_place_is_never_given_up_for_a_new_one() {
    use hushall::testkit::{at, id, Kit};
    let kit = Kit::new("my-mac");
    let own = id("my-mini");
    let listens = |name: &str, place: String, n: u32| {
        let key = Key::Device(id(name), DeviceField::Listen);
        kit.signed(key, json!([place]), at(9, n, name))
    };
    let mut household = kit.with(
        "my-mini",
        [
            kit.founding(1),
            kit.admit("my-mini", "mac", at(2, 0, "my-mac")),
            kit.admit("my-laptop", "mac", at(3, 0, "my-mac")),
            listens("my-laptop", LAPTOP.into(), 0),
            listens("my-mac", MAC.into(), 0),
        ],
    );
    let mut places = Places::default().updated(&household, &own, 10);
    assert_eq!(places.0.len(), 2);
    let laptop = id("my-laptop").to_string();
    // In waves, as a group admits at most so many: backdated, each removed
    // again for the next.
    for wave in 0..2 {
        let mut now = kit.with(
            "my-mini",
            [
                kit.founding(1),
                kit.admit("my-mini", "mac", at(2, 0, "my-mac")),
            ],
        );
        for n in 0..250 {
            let name = format!("puppet-{wave}-{n}");
            now.merge([
                kit.admit(&name, "mac", at(1, n, "my-mac")),
                listens(&name, format!("100.65.{wave}.{}", n % 250), n),
            ]);
        }
        places = places.updated(&now, &own, 20 + i64::from(wave));
    }
    assert_eq!(places.0.len(), relink::MAX_PLACES - hushall::MAX_MOVES - 1);
    assert_eq!(places.0[&laptop].listen, [LAPTOP]);
    assert_eq!(places.0[&laptop].since, Some(10));
    // my-laptop is first now, and kept my-mini alone.
    let root = kit
        .root()
        .move_to(
            &hushall::testkit::owner("my-mac"),
            &id("my-laptop"),
            &hushall::testkit::key("code 1"),
        )
        .unwrap();
    household.learn(
        &root,
        [
            kit.admit_in(&root, "my-laptop", "mac", at(50, 0, "my-laptop")),
            kit.admit_in(&root, "my-mini", "mac", at(50, 1, "my-laptop")),
        ],
    );
    // Not at once: the move may be a thief's. Not before my-laptop stood for a
    // week by this device's clock, and not before it answered then.
    let mut tenure = relink::Tenure::default();
    let week = 60 + 7 * DAY;
    for (now, from_first) in [(60, false), (60, true), (week - 1, true), (week, false)] {
        let kept = places.noted(&household, &own, now, &mut tenure, from_first);
        assert_eq!(kept.0.len(), places.0.len(), "{now} {from_first}");
        assert_eq!(tenure.settled, None);
    }
    // At once when the person typed the code of now here.
    let mut typed = tenure.clone();
    typed.typed(&root);
    let at_once = places.noted(&household, &own, 61, &mut typed, true);
    assert_eq!(typed.settled.as_deref(), Some(root.run()));
    // My-mac stays, as one that was first: it may be this group's own.
    let after = at_once;
    let mac = id("my-mac").to_string();
    assert_eq!(
        after.0.keys().collect::<BTreeSet<_>>(),
        BTreeSet::from([&laptop, &mac])
    );
    // One known for more than a week stays too, whoever is first.
    let old = id("my-old-mini").to_string();
    let mut long = places.clone();
    let place = Place {
        since: Some(5),
        ..places.0[&laptop].clone()
    };
    long.0.pop_last();
    long.0.insert(old.clone(), place);
    let later = 5 + 7 * DAY;
    let mut fresh = relink::Tenure::default();
    fresh.typed(&root);
    let after = long.noted(&household, &own, later, &mut fresh, true);
    // Once: no later answer of the same first computer takes one away.
    let again = long.noted(&household, &own, later, &mut typed, true);
    assert_eq!(again.0.len(), long.0.len());
    assert_eq!(
        after.0.keys().collect::<BTreeSet<_>>(),
        BTreeSet::from([&laptop, &mac, &old])
    );
}

/// What the first computer tells an asker, by who it is.
#[test]
fn a_stranger_learns_ids_alone_and_a_removed_device_where_it_stands() {
    let group = group();
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let code = group.code();
    group.move_to_laptop(&code, &[&mini]);
    let household = read(&group.mini.sidecar).unwrap();
    let place = Places::read(&group.mini.sidecar).0[group.laptop.id().as_str()].clone();
    let stranger = hushall::Signer::of(RecordKey::generate().unwrap());
    let removed = hushall::Signer::of(group.phone.kept.record_key().unwrap());
    assert_eq!(*removed.id(), phone);
    for (case, signer, says) in [("a stranger", stranger, false), ("removed", removed, true)] {
        let raw = RefCell::new(Vec::new());
        let heard = relink::ask(
            &household,
            &signer,
            &group.laptop.id(),
            (LAPTOP, &place),
            &group.clock,
            &mut |at, body| {
                let answer = group.ask(at, body)?;
                raw.replace(answer.clone());
                Ok(answer)
            },
        )
        .unwrap();
        let raw = String::from_utf8(raw.into_inner()).unwrap();
        assert!(heard.root.is_some() && heard.link.is_none(), "{case}");
        assert_eq!(heard.records.is_empty(), !says, "{case}");
        for word in ["my-laptop", LAPTOP] {
            assert_eq!(raw.contains(word), says, "{case}: {word}");
        }
        assert!(!raw.contains(mini.as_str()), "{case}: no other device");
    }
}

#[test]
fn an_asker_is_answered_only_so_often() {
    let mut limit = relink::AskLimit::default();
    let asked = |limit: &mut relink::AskLimit, who: &str, now| {
        (0..500).filter(|_| limit.admit(who, now)).count()
    };
    let most = relink::MAX_ASKS_A_MINUTE;
    assert_eq!(asked(&mut limit, "100.64.0.9", NOW), most);
    assert_eq!(asked(&mut limit, "100.64.0.9", NOW + 59), 0);
    assert_eq!(asked(&mut limit, "100.64.0.8", NOW + 59), most, "another");
    assert_eq!(asked(&mut limit, "100.64.0.9", NOW + 60), most);
    // Many askers at once take a bounded room and shut nobody out: the one
    // quiet longest is forgotten.
    let mut limit = relink::AskLimit::default();
    assert_eq!(asked(&mut limit, "busy", NOW), most);
    for n in 0..5_000 {
        assert!(limit.admit(&format!("key {n}"), NOW), "{n}");
        assert!(
            !limit.admit("busy", NOW),
            "it is never quiet, so it is kept"
        );
    }
    assert!(limit.admit("an honest one", NOW));
    // The verifier's 26 addresses, each at its most, with a new key a time.
    let mut limit = relink::AskLimit::default();
    for round in 0..most {
        for address in 0..26 {
            assert!(limit.admit(&format!("100.64.1.{address}"), NOW));
            assert!(limit.admit(&format!("key {round} {address}"), NOW));
        }
    }
    for n in 0..200 {
        assert!(limit.admit(&format!("honest {n}"), NOW), "{n}");
    }
    assert!(!limit.admit("100.64.1.0", NOW), "still over its own bound");
}

/// The code of now on a device that a thief reaches. The thief holds a code
/// that was used, and signs a branch whose next owner is the person's key of
/// now, which is no secret: that branch would open with the person's own code.
/// Nobody follows it, and the code of now leads to the person's computer or
/// nowhere.
#[test]
fn the_code_of_now_never_leads_to_a_branch_its_person_did_not_sign() {
    // P1: a device that hears the thief first. P2: one that knows the thief's
    // code is used up, and has not heard the newest one.
    for (case, heard_one) in [("P1", false), ("P2", true)] {
        let mut group = group();
        let (mac, laptop) = (group.mac.id(), group.laptop.id());
        let start = group.mac.sidecar.household_root().unwrap().unwrap();
        let old = group.code();
        let one = group.mac.renew(Some(&old)).unwrap();
        if heard_one {
            group.round();
        }
        let now = group.mac.renew(Some(&one)).unwrap();
        let newest = group.mac.sidecar.household_root().unwrap().unwrap();
        let thief = RecordKey::generate().unwrap();
        for holder in [&thief, &hushall::key_of_code(&old).unwrap()] {
            let forged = hushall::testkit::forged(
                &start,
                &hushall::key_of_code(&old).unwrap(),
                &laptop,
                *newest.owner(),
                holder,
            );
            group.says.borrow_mut().insert(LAPTOP, forged);
            group.asleep.borrow_mut().insert(MAC);
            let mut phone = group.phone.clone();
            let mut mini = |code: &str| {
                group.look(&group.mini);
                let _ = group.phone_round(&mut phone, "Pocket");
                let chosen = phone::choose(
                    &mut phone.kept,
                    code,
                    &mut Turns::default(),
                    &group.clock,
                    &mut |at, body| group.ask(at, body),
                );
                assert_eq!(group.choose(&group.mini, code), chosen, "{case}");
                let root = group.mini.sidecar.household_root().unwrap().unwrap();
                assert_eq!(phone.kept.root.as_ref(), Some(&root), "{case}");
                assert_eq!(*root.first(), mac, "{case}: never the thief's");
                assert_eq!(branch::split(&group.mini.sidecar).unwrap(), None);
                chosen
            };
            assert_eq!(
                mini(&now),
                Chosen::Refused(CodeRefusal::Wrong),
                "{case}: only the thief answers"
            );
        }
        // The person's own computer answers.
        group.asleep.borrow_mut().clear();
        assert_eq!(group.choose(&group.mini, &now), Chosen::Switched, "{case}");
        let root = group.mini.sidecar.household_root().unwrap().unwrap();
        assert_eq!(root, newest, "{case}");
        group.round();
        assert_eq!(group.phone.kept.root.as_ref(), Some(&newest), "{case}");
    }
}

/// Whoever holds a used code can make a branch that another used code owns.
/// A person who types that old code is told that a newer one took its place.
#[test]
fn a_replaced_code_chooses_no_branch() {
    let mut group = group();
    let old = group.code();
    let start = group.mac.sidecar.household_root().unwrap().unwrap();
    let one = group.mac.renew(Some(&old)).unwrap();
    group.mac.renew(Some(&one)).unwrap();
    group.round();
    let key = |code: &str| hushall::key_of_code(code).unwrap();
    let theirs = start
        .move_to(&key(&old), &group.laptop.id(), &key(&one))
        .unwrap();
    group
        .says
        .borrow_mut()
        .insert(LAPTOP, serde_json::to_value(theirs).unwrap());
    group.look(&group.mini);
    assert!(branch::split(&group.mini.sidecar).unwrap().is_some());
    let refused = Chosen::Refused(CodeRefusal::Replaced);
    assert_eq!(group.choose(&group.mini, &one), refused);
    let mut phone = group.phone.clone();
    phone::look(
        &mut phone.kept,
        &mut Turns::default(),
        true,
        &group.clock,
        &mut |at, body| group.ask(at, body),
        &mut |_| (),
    );
    assert!(phone.kept.split().is_some());
    let chosen = phone::choose(
        &mut phone.kept,
        &one,
        &mut Turns::default(),
        &group.clock,
        &mut |at, body| group.ask(at, body),
    );
    assert_eq!(chosen, refused);
}

/// The first computer signs an answer nobody can read. It did not take part:
/// rooms stop until it does.
#[test]
fn a_signed_answer_that_cannot_be_read_stops_the_rooms() {
    let group = group();
    let kept = || group.mini.sidecar.kept_links().unwrap().remove(0);
    assert!(may_send_rooms(&group.mini.sidecar, &kept()).unwrap());
    let reach = exchange_by(
        &group.mini.sidecar,
        &group.mini.me(),
        &kept(),
        &group.clock,
        &mut |body, _| {
            let answer = group.call(&kept().link, body)?;
            let mut answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
            answer["seen"] = json!({"x": 5});
            Ok(serde_json::to_vec(&answer).unwrap())
        },
    );
    assert_eq!(reach.unwrap(), Reach::NotSynced);
    assert_eq!(Reach::parse(&kept().state), Reach::NotSynced);
    assert!(!may_send_rooms(&group.mini.sidecar, &kept()).unwrap());
    assert_eq!(group.round_of(&group.mini), Some(Reach::Ok));
}

/// The state files of a group that build 0da746f16 made, and the code its
/// person may have written down since. They open unchanged, the code still
/// shows, and with it my-laptop becomes first; my-mini and the phone follow.
#[test]
fn a_group_made_by_0da746f16_loads_unchanged_and_its_code_still_works() {
    let opened = |sql: &str| {
        let dir = tempfile::tempdir().unwrap();
        let conn = rusqlite::Connection::open(dir.path().join(crate::SIDECAR_FILE)).unwrap();
        conn.execute_batch(sql).unwrap();
        drop(conn);
        (Sidecar::open(dir.path()).unwrap(), dir)
    };
    let mut group = group();
    let code = include_str!("made_by_0da746f16/code.txt").trim();
    let mut dirs = Vec::new();
    let mut roots = Vec::new();
    for (computer, sql) in [
        (&mut group.mac, include_str!("made_by_0da746f16/my-mac.sql")),
        (
            &mut group.laptop,
            include_str!("made_by_0da746f16/my-laptop.sql"),
        ),
        (
            &mut group.mini,
            include_str!("made_by_0da746f16/my-mini.sql"),
        ),
    ] {
        let (sidecar, dir) = opened(sql);
        computer.sidecar = sidecar;
        dirs.push(dir);
        let root = computer.sidecar.household_root().unwrap().unwrap();
        assert!(!root.moved());
        // Written back as that build wrote it, byte for byte.
        assert!(sql.contains(&serde_json::to_string(&root).unwrap()));
        assert_eq!(computer.standing().len(), 5, "{}", computer.name);
        roots.push(root);
    }
    assert!(roots.iter().all(|root| *root == roots[0]));
    group.phone = Phone {
        link: PairingLink::parse(include_str!("made_by_0da746f16/my-phone.link")).unwrap(),
        kept: serde_json::from_str(include_str!("made_by_0da746f16/my-phone.json")).unwrap(),
    };
    assert_eq!(group.phone.kept.root.as_ref(), Some(&roots[0]));
    assert!(group.phone.kept.is_member());

    // my-mac still holds the code, as its Keychain does, and shows the same.
    let key = hushall::key_of_code(code).unwrap();
    group.mac.keeper = FakeKeeper::default();
    group
        .mac
        .keeper
        .keep(&roots[0].owner().to_string(), &crate::auth::b64(key.seed()))
        .unwrap();
    assert_eq!(group.mac.code().as_deref(), Some(code));

    group.asleep.borrow_mut().insert(MAC);
    let (mini, phone) = (group.mini.id(), group.phone.kept.own_id().unwrap());
    let done = group.move_to_laptop(code, &[&mini, &phone]);
    assert!(matches!(done, Moved::Done { .. }), "{done:?}");
    for _ in 0..3 {
        group.round();
    }
    assert_eq!(group.mini.standing(), group.laptop.standing());
    assert_eq!(group.laptop.standing().len(), 3);
    assert!(group.phone.kept.is_member());
    assert_eq!(group.phone.link.ips[0].to_string(), LAPTOP);
}

/// A write that fails after the move was made takes the whole move with it:
/// "Nothing changed" is true, and the code typed still works.
#[test]
fn a_move_is_kept_whole_or_not_at_all() {
    let deletes = |table: &str| {
        format!(
            "CREATE TRIGGER fails BEFORE DELETE ON {table}
             BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;"
        )
    };
    let writes = |key: &str| {
        format!(
            "CREATE TRIGGER fails BEFORE INSERT ON meta WHEN NEW.key = '{key}'
             BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;"
        )
    };
    let state = |computer: &Computer| {
        (
            computer.sidecar.meta_text(),
            read(&computer.sidecar).unwrap(),
            computer.sidecar.kept_links().unwrap().len(),
        )
    };
    for (case, sql) in [
        ("the link to my-mac", deletes("household_links")),
        ("the other branches", writes("household_rivals")),
        ("the places", writes("household_places")),
    ] {
        let group = group();
        let code = group.code();
        let laptop = &group.laptop;
        let plan = check_code(&laptop.sidecar, &code, NOW).unwrap().unwrap();
        let shown: Vec<String> = plan.devices.iter().map(|d| d.id.clone()).collect();
        let before = state(laptop);
        laptop.sidecar.run_sql(&sql);
        let failed = become_first(
            &laptop.sidecar,
            &laptop.me(),
            &code,
            &laptop.next(),
            (&[], &shown),
            &group.clock,
        );
        assert!(failed.is_err(), "{case}");
        laptop.sidecar.run_sql("DROP TRIGGER fails");
        assert_eq!(state(laptop), before, "{case}: nothing changed");
        let done = group.move_to_laptop(&code, &[]);
        assert!(matches!(done, Moved::Done { .. }), "{case}");
    }
    // A new code, the same.
    let group = group();
    let (mac, code) = (&group.mac, group.code());
    let before = state(mac);
    mac.sidecar.run_sql(&writes("household_rivals"));
    let made = new_code(&mac.sidecar, &mac.keeper, Some(&code), &mac.next());
    assert!(made.is_err());
    mac.sidecar.run_sql("DROP TRIGGER fails");
    assert_eq!(state(mac), before);
    assert!(mac.renew(Some(&code)).is_ok(), "the old code still works");
}

/// The places of the devices its person did not keep go from the new first
/// computer; my-mini drops those that do not stand once my-laptop answered it.
#[test]
fn a_place_goes_when_its_person_removes_the_computer() {
    let mut group = group();
    let (mac, laptop, mini) = (group.mac.id(), group.laptop.id(), group.mini.id());
    let held = |computer: &Computer| {
        let places = Places::read(&computer.sidecar);
        places.0.into_keys().collect::<BTreeSet<_>>()
    };
    assert_eq!(held(&group.mac), ids(&[&laptop, &mini]));
    // The first computer's person removes my-mini there.
    let (sidecar, me) = (&group.mac.sidecar, group.mac.me());
    crate::household::remove(sidecar, &me, mini.as_str(), &group.clock).unwrap();
    assert_eq!(held(&group.mac), ids(&[&laptop]));
    group.round();
    assert_eq!(
        held(&group.laptop),
        ids(&[&mac, &mini]),
        "my-mac's word takes no place away here"
    );
    let code = group.code();
    group.move_to_laptop(&code, &[]);
    // My-laptop's person let my-mac go. My-mini was not in their list, so they
    // said nothing of it.
    assert_eq!(held(&group.laptop), ids(&[&mini]));
}

/// A group that build 0da746f16 itself moved: that move names no proof of the
/// next key. The computer says so, and founds no group by itself; Start over
/// is the way on.
#[test]
fn a_group_an_older_ro_moved_is_not_dropped_without_a_word() {
    let group = group();
    let code = group.code();
    group.mac.renew(Some(&code)).unwrap();
    let root = group.mac.sidecar.household_root().unwrap().unwrap();
    let mut old = serde_json::to_value(&root).unwrap();
    assert!(!older_move(&old.to_string()), "one of this build");
    for step in old["moves"].as_array_mut().unwrap() {
        step.as_object_mut().unwrap().remove("held");
    }
    let old = old.to_string();
    for (case, text, older) in [
        ("moved by an older ro", old.as_str(), true),
        ("an older form still", r#"{"id":"x","key":"x"}"#, false),
        ("no move", r#"{"first":"x","owner":"y","moves":[]}"#, false),
        ("not even JSON", "x", false),
    ] {
        assert_eq!(older_move(text), older, "{case}");
    }

    let dir = tempfile::tempdir().unwrap();
    {
        let sidecar = Sidecar::open(dir.path()).unwrap();
        sidecar.add_device("Pocket", 1).unwrap();
        let put = |text: &str| {
            sidecar.run_sql(&format!(
                "INSERT INTO meta(key, value) VALUES ('household_root', '{text}')"
            ));
        };
        put(&old);
    }
    let sidecar = Sidecar::open(dir.path()).unwrap();
    let keeper = FakeKeeper::default();
    for _ in 0..2 {
        assert!(sidecar.moved_by_older().unwrap());
        assert!(
            !keep_up(&sidecar, &keeper).unwrap(),
            "founds none by itself"
        );
        assert!(!found(&sidecar, &keeper).unwrap());
        assert!(keeper.held().is_empty(), "and makes no code");
        assert!(sidecar.household_root().unwrap().is_none());
    }
    let me = group.mac.me();
    start_over(&sidecar, &me, Some(&keeper), &group.clock).unwrap();
    assert!(!sidecar.moved_by_older().unwrap());
    assert!(sidecar.household_root().unwrap().is_some());
}

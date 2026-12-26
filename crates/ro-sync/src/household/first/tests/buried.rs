//! A thief at the first computer tries to hide a move from a device: my-mac
//! writes any record it can sign, stamped as it likes, before every exchange,
//! and the computers it planted never answer. my-laptop took over with the
//! code; my-mini has to hear of it within the bound [`relink`] states.

use hushall::testkit::{id, signer};
use hushall::{Record, Signer, Stamp};

use super::*;
use crate::household::relink::HeldRings;

/// A clock whose time goes on while a computer is asked.
pub(super) struct Ticking(pub(super) Cell<u64>);

impl Clock for Ticking {
    fn wall_ms(&self) -> u64 {
        self.0.get()
    }
    fn mono(&self) -> Duration {
        Duration::from_millis(self.0.get() - NOW_MS)
    }
}

/// my-mac, in the wrong hands.
struct Thief {
    signer: Signer,
    household: hushall::HouseholdId,
    /// The stamp of its next record: each is older than the one before.
    older: u64,
    /// Computers planted so far.
    planted: u32,
    /// Where they say they listen; each at an address of its own when none.
    names: Option<&'static str>,
}

impl Thief {
    fn at(group: &Group) -> Self {
        let root = group.mac.sidecar.household_root().unwrap().unwrap();
        Self {
            signer: Signer::of(group.mac.sidecar.record_key().unwrap()),
            household: *root.id(),
            older: NOW_MS - 1_000_000_000,
            planted: 0,
            names: None,
        }
    }

    fn signed(&self, by: &Signer, key: Key, value: serde_json::Value, wall_ms: u64) -> Record {
        let at = Stamp {
            wall_ms,
            n: 0,
            by: by.id().clone(),
        };
        by.sign(
            crate::auth::SCHEME.record_label,
            &self.household,
            key,
            value,
            at,
        )
    }

    fn admit(&self, device: &DeviceId, wall_ms: u64) -> Record {
        let key = Key::Device(device.clone(), DeviceField::Joined);
        self.signed(&self.signer, key, json!({"kind": "mac"}), wall_ms)
    }

    /// Admits a computer nobody has, with a place, stamped before all others.
    fn plant(&mut self, name: &str) -> [Record; 2] {
        self.older -= 1;
        self.planted += 1;
        let [_, _, high, low] = self.planted.to_be_bytes();
        let silent = format!("100.99.{high}.{low}");
        let at = self.names.map_or(silent, str::to_owned);
        let key = Key::Device(id(name), DeviceField::Listen);
        [
            self.admit(&id(name), self.older),
            self.signed(&signer(name), key, json!([at]), self.older),
        ]
    }

    /// A planted computer leaves by its own word.
    fn leave(&self, name: &str) -> Record {
        let key = Key::Device(id(name), DeviceField::Removed);
        self.signed(&signer(name), key, json!(true), self.older)
    }
}

struct Attack {
    group: Group,
    thief: Thief,
    clock: Ticking,
    /// Batches of planted computers so far.
    batches: usize,
    /// What my-laptop's listener counts, and the questions put to it.
    limit: RefCell<relink::AskLimit>,
    asked: Cell<usize>,
}

impl Attack {
    /// my-mini has known my-laptop for `days`.
    fn after(group: Group, days: u64) -> Self {
        Self {
            thief: Thief::at(&group),
            clock: Ticking(Cell::new(NOW_MS + days * 86_400_000 + 60_000)),
            group,
            batches: 0,
            limit: RefCell::default(),
            asked: Cell::new(0),
        }
    }

    fn write(&self, records: &[Record]) {
        crate::household::Store::keep(&self.group.mac.sidecar, records).unwrap();
    }

    /// Plants `count` more, and lets the last batch leave.
    fn swap(&mut self, count: usize) {
        let batch = self.batches;
        self.batches += 1;
        let mut records = Vec::new();
        for n in 0..count {
            records.extend(self.thief.plant(&format!("swap-{batch}-{n}")));
            if batch > 0 {
                records.push(self.thief.leave(&format!("swap-{}-{n}", batch - 1)));
            }
        }
        self.write(&records);
    }

    /// my-mini calls my-mac, as it does each round.
    fn exchange(&self) {
        let (group, mini) = (&self.group, &self.group.mini);
        group.clock.0.set(self.clock.0.get());
        tend_own(&mini.sidecar, &mini.me(), &self.clock).unwrap();
        for kept in mini.sidecar.kept_links().unwrap() {
            let link = kept.link.clone();
            exchange_by(
                &mini.sidecar,
                &mini.me(),
                &kept,
                &self.clock,
                &mut |body, _| group.call(&link, body),
            )
            .unwrap();
        }
    }

    /// One look of my-mini, ten minutes after the one before. A planted
    /// computer takes all the time a question has. ro starts anew each time:
    /// nothing goes from one look to the next but what my-mini keeps.
    fn look(&mut self) {
        let began = self.clock.0.get();
        let (group, clock) = (&self.group, &self.clock);
        relink::look(
            &group.mini.sidecar,
            &mut Turns::of(&group.mini.sidecar, &HeldRings::default()),
            clock,
            &mut |at, body| {
                if group.at(at).is_none() {
                    clock.0.set(clock.0.get() + 8_000);
                    return Err(SyncError::Unreachable);
                }
                if at == LAPTOP {
                    let minute = i64::try_from(clock.0.get() / 1000).unwrap();
                    let mut limit = self.limit.borrow_mut();
                    self.asked.set(self.asked.get() + 1);
                    if !limit.admit(MINI, minute) {
                        return Err(SyncError::MacFailed(429));
                    }
                }
                group.ask(at, body)
            },
        )
        .unwrap();
        self.clock.0.set(began + 600_000);
    }

    /// The looks until my-mini knows that my-laptop is first, `swapped`
    /// computers planted anew before each; None when it takes more than
    /// `most`.
    fn hears_after(&mut self, swapped: usize, most: usize) -> Option<usize> {
        (1..=most).find(|_| {
            self.swap(swapped);
            self.exchange();
            self.look();
            let root = self.group.mini.sidecar.household_root().unwrap().unwrap();
            *root.first() == self.group.laptop.id()
        })
    }
}

/// The looks within which any computer with a place here is asked.
const BOUND: usize = relink::LOOKS_AT_MOST;

/// The third check's table: 24 computers planted anew for each look, the last
/// ones gone; and 8 that this device knew before my-laptop, with 16 swapped.
/// With 100 known before it, my-laptop's turn comes only because the ring goes
/// on where the look before stopped, though ro starts anew each time.
#[test]
fn computers_swapped_at_every_look_do_not_hide_a_move() {
    for (case, days, earlier, swapped, most) in [
        ("none planted", 1, 0, 0, 1),
        ("24 swapped, known 20 days", 20, 0, 24, 1),
        ("24 swapped, known 1 day", 1, 0, 24, BOUND),
        ("8 planted earlier, 16 swapped", 20, 8, 16, BOUND),
        ("100 planted earlier, 16 swapped", 20, 100, 16, BOUND),
    ] {
        let group = group();
        let (laptop, mini) = (group.laptop.id(), group.mini.id());
        let code = group.code();
        let mut attack = Attack::after(group, days);
        // The real ones stay, so that my-mini sees nothing.
        let mut records = vec![attack.thief.admit(&mini, 1), attack.thief.admit(&laptop, 2)];
        for n in 0..earlier {
            records.extend(attack.thief.plant(&format!("earlier-{n}")));
        }
        attack.write(&records);
        attack.exchange();
        let mut places = Places::read(&attack.group.mini.sidecar);
        for place in places.0.values_mut() {
            place.turn = place.turn.map(|turn| turn + 1_000);
        }
        for n in 0..earlier {
            let place = places.0.get_mut(id(&format!("earlier-{n}")).as_str());
            let place = place.unwrap();
            (place.since, place.turn) = (Some(NOW - DAY), Some(n + 1));
        }
        let text = serde_json::to_string(&places).unwrap();
        attack.group.mini.sidecar.set_places(&text).unwrap();
        // It goes on for a while before the person takes the group back.
        assert_eq!(attack.hears_after(swapped, 8), None, "{case}");
        attack.group.move_to_laptop(&code, &[&mini]);
        let looks = attack.hears_after(swapped, most);
        assert!(looks.is_some(), "{case}: not within {most} looks");
    }
}

/// The attack on one place: once the code was renewed, the thief admits
/// my-laptop again with a new stamp, and then 254 made-up devices with older
/// ones, which leave at once. my-laptop is no longer among those the group
/// admitted, as far as my-mini can see.
#[test]
fn a_thief_does_not_make_a_device_forget_a_place() {
    let mut group = group();
    let (laptop, mini) = (group.laptop.id(), group.mini.id());
    let code = group.mac.renew(None).unwrap();
    group.round();
    let mut attack = Attack::after(group, 1);
    let now = attack.clock.0.get();
    attack.write(&[
        attack.thief.admit(&mini, 1),
        attack.thief.admit(&laptop, now),
    ]);
    attack.exchange();
    let held = |attack: &Attack| Places::read(&attack.group.mini.sidecar);
    let before = held(&attack).0[laptop.as_str()].clone();
    let mut records = Vec::new();
    for n in 0..254 {
        let name = format!("made-up-{n}");
        records.extend(attack.thief.plant(&name));
        records.push(attack.thief.leave(&name));
    }
    attack.write(&records);
    attack.exchange();
    let household = read(&attack.group.mini.sidecar).unwrap();
    assert!(!household.was_admitted(&laptop), "the attack works");
    assert_eq!(held(&attack).0.get(laptop.as_str()), Some(&before));
    attack.group.move_to_laptop(&code, &[&mini]);
    assert!(attack.hears_after(0, BOUND).is_some());
}

/// The fourth check's table: planted computers that give my-laptop's own
/// address, known here for longer than my-laptop or planted a moment ago, with
/// my-mac on the tailnet or off it. Each look asks one address once, so
/// my-laptop is asked no more often than with none planted, and answers.
#[test]
fn planted_computers_at_an_honest_address_use_up_none_of_its_questions() {
    for planted in [0, 20, 23, 47, 100] {
        for (days, before) in [(1, true), (20, true), (20, false)] {
            for on_the_tailnet in [true, false] {
                let case = format!("{planted} planted, {days} days, {before}, {on_the_tailnet}");
                let group = group();
                let (laptop, mini) = (group.laptop.id(), group.mini.id());
                let code = group.code();
                let mut attack = Attack::after(group, days);
                attack.thief.names = Some(LAPTOP);
                attack.write(&[attack.thief.admit(&mini, 1), attack.thief.admit(&laptop, 2)]);
                attack.swap(planted);
                attack.exchange();
                if before {
                    let sidecar = &attack.group.mini.sidecar;
                    let mut places = Places::read(sidecar);
                    for (held, place) in &mut places.0 {
                        if *held != laptop.to_string() {
                            place.since = Some(NOW - 30 * DAY);
                        }
                    }
                    sidecar
                        .set_places(&serde_json::to_string(&places).unwrap())
                        .unwrap();
                }
                // Before the move my-laptop has no news, so nothing ends the look
                // early: it is asked once all the same.
                attack.asked.set(0);
                attack.look();
                assert_eq!(attack.asked.get(), 1, "{case}");
                attack.group.move_to_laptop(&code, &[&mini]);
                if !on_the_tailnet {
                    attack.group.asleep.borrow_mut().insert(MAC);
                }
                attack.asked.set(0);
                attack.look();
                let root = attack.group.mini.sidecar.household_root().unwrap();
                assert_eq!(*root.unwrap().first(), laptop, "{case}");
                // Who is first; and for a link, the second time by its clock,
                // which stands still here.
                assert_eq!(attack.asked.get(), 3, "{case}");
                let links = attack.group.mini.sidecar.kept_links().unwrap();
                assert_eq!(links[0].member.as_deref(), Some(laptop.as_str()), "{case}");
            }
        }
    }
}

/// The same over the real listener: my-laptop answers on a socket, by its own
/// limit, and my-mini asks as it does in the app.
#[cfg(target_os = "macos")]
#[test]
fn an_honest_computer_is_heard_over_the_listener_whoever_names_its_address() {
    for planted in [0, 20, 23, 47, 100, 300] {
        for on_the_tailnet in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let sidecar = Sidecar::open(dir.path()).unwrap();
            let group = group_with(Computer::on(sidecar, "my-laptop", LAPTOP));
            let (laptop, mini) = (group.laptop.id(), group.mini.id());
            let code = group.code();
            let founding = group.mini.sidecar.household_root().unwrap().unwrap();
            let mut places = Places::read(&group.mini.sidecar);
            for n in 0..planted {
                let name = format!("planted-{n}");
                let place = Place {
                    turn: Some(100 + n),
                    ..Place::signed(&founding, &name, &[LAPTOP], 5)
                };
                places.0.insert(id(&name).to_string(), place);
            }
            places.0.get_mut(laptop.as_str()).unwrap().turn = Some(10_000);
            let text = serde_json::to_string(&places).unwrap();
            group.mini.sidecar.set_places(&text).unwrap();
            group.move_to_laptop(&code, &[&mini]);
            let (store, _) = crate::test_support::store_with_profile();
            let local = "127.0.0.1:0".parse().unwrap();
            let server =
                crate::server::serve_fixed_household(store, dir.path(), local, None).unwrap();
            let at = server.local_addr();
            let nobody = [0; crate::auth::SECRET_BYTES];
            let (ips, port) = (vec![at.ip()], at.port());
            let link = PairingLink::new("m".into(), "d".into(), None, ips, port, &nobody).unwrap();
            let mut refused = Vec::new();
            let mut asked = 0;
            let linked = relink::look(
                &group.mini.sidecar,
                &mut Turns::of(&group.mini.sidecar, &HeldRings::default()),
                &hushall::SystemClock::new(),
                &mut |at, body| match at {
                    LAPTOP => {
                        asked += 1;
                        crate::client::ask_unlinked(&link, wire::RELINK_PATH, body)
                            .inspect_err(|error| refused.push(error.to_string()))
                    }
                    MAC if on_the_tailnet => group.ask(at, body),
                    _ => Err(SyncError::Unreachable),
                },
            )
            .unwrap();
            assert_eq!(refused, [""; 0], "{planted}");
            assert!(linked, "{planted} {on_the_tailnet}");
            assert!(asked <= 3, "{planted}: asked {asked} times");
            assert!(group
                .mini
                .sidecar
                .household_root()
                .unwrap()
                .unwrap()
                .moved());
        }
    }
}

/// Many names that lead to one computer: the thief's places each give a name of
/// their own that reaches my-laptop. Over the real listener, three looks back to
/// back before the move and one after it: my-laptop refuses what is not put to an
/// address of its own, counts none of it against my-mini, and is heard.
#[cfg(target_os = "macos")]
#[test]
fn many_names_that_reach_one_computer_use_up_none_of_its_questions() {
    for names in [109, 300] {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let group = group_with(Computer::on(sidecar, "my-laptop", LAPTOP));
        let (laptop, mini) = (group.laptop.id(), group.mini.id());
        let code = group.code();
        let founding = group.mini.sidecar.household_root().unwrap().unwrap();
        let mut places = Places::read(&group.mini.sidecar);
        for n in 0..names {
            let name = format!("planted-{n}");
            let at = format!("{name}.example.ts.net");
            let place = Place {
                turn: Some(100 + n),
                ..Place::signed(&founding, &name, &[&at], 5)
            };
            places.0.insert(id(&name).to_string(), place);
        }
        places.0.get_mut(laptop.as_str()).unwrap().turn = Some(10_000);
        let text = serde_json::to_string(&places).unwrap();
        group.mini.sidecar.set_places(&text).unwrap();
        let (store, _) = crate::test_support::store_with_profile();
        let local = "127.0.0.1:0".parse().unwrap();
        let server = crate::server::serve_fixed_household(store, dir.path(), local, None).unwrap();
        let at = server.local_addr();
        let nobody = [0; crate::auth::SECRET_BYTES];
        let (ips, port) = (vec![at.ip()], at.port());
        let link = PairingLink::new("m".into(), "d".into(), None, ips, port, &nobody).unwrap();
        // What my-laptop said to a question put to its own address, and to one put
        // to another name.
        let (mut own, mut others) = (Vec::new(), BTreeMap::new());
        let mut look = || {
            relink::look(
                &group.mini.sidecar,
                &mut Turns::of(&group.mini.sidecar, &HeldRings::default()),
                &hushall::SystemClock::new(),
                &mut |at, body| {
                    if at == MAC {
                        return Err(SyncError::Unreachable);
                    }
                    let said = crate::client::ask_unlinked(&link, wire::RELINK_PATH, body);
                    let word = said.as_ref().err().map(ToString::to_string);
                    if at == LAPTOP {
                        own.push(word);
                    } else {
                        *others.entry(word).or_insert(0) += 1;
                    }
                    said
                },
            )
            .unwrap()
        };
        for _ in 0..3 {
            look();
        }
        group.move_to_laptop(&code, &[&mini]);
        assert!(look(), "{names}: linked");
        assert!(own.iter().all(Option::is_none), "{names}: {own:?}");
        assert!(own.len() >= 2, "{names}");
        let refused = Some(SyncError::Unauthorized.to_string());
        assert!(others.contains_key(&refused), "{names}");
        assert_eq!(others.len(), 1, "{names}: {others:?}");
    }
}

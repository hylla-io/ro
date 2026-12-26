//! A thief at the first computer tries to hide a move from a device: my-mac
//! writes any record it can sign, stamped as it likes, before every exchange,
//! and the computers it planted never answer. my-laptop took over with the
//! code; my-mini has to hear of it within the bound [`relink`] states.

use hushall::testkit::{id, signer};
use hushall::{Record, Signer, Stamp};

use super::*;

/// A clock whose time goes on while a computer is asked.
struct Ticking(Cell<u64>);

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
}

impl Thief {
    fn at(group: &Group) -> Self {
        let root = group.mac.sidecar.household_root().unwrap().unwrap();
        Self {
            signer: Signer::of(group.mac.sidecar.record_key().unwrap()),
            household: *root.id(),
            older: NOW_MS - 1_000_000_000,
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
        let key = Key::Device(id(name), DeviceField::Listen);
        [
            self.admit(&id(name), self.older),
            self.signed(&signer(name), key, json!(["100.64.9.9"]), self.older),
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
}

impl Attack {
    /// my-mini has known my-laptop for `days`.
    fn after(group: Group, days: u64) -> Self {
        Self {
            thief: Thief::at(&group),
            clock: Ticking(Cell::new(NOW_MS + days * 86_400_000 + 60_000)),
            group,
            batches: 0,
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
            &mut Turns::of(&group.mini.sidecar),
            clock,
            &mut |place, body| {
                if group.at(&place.listen[0]).is_none() {
                    clock.0.set(clock.0.get() + 8_000);
                    return Err(SyncError::Unreachable);
                }
                group.ask(place, body)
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

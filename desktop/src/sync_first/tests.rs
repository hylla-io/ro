use std::collections::BTreeMap;
use std::sync::Mutex;

use super::*;
use ro_sync::household::{self, Me};
use ro_sync::Zeroizing;

/// A secret store in memory; it may refuse everything, as a locked one.
#[derive(Default)]
pub(crate) struct Fake {
    seeds: Mutex<BTreeMap<String, String>>,
    locked: Mutex<bool>,
}

impl Fake {
    fn open(&self) -> Result<(), first::NotKept> {
        if *self.locked.lock().unwrap() {
            Err(first::NotKept)
        } else {
            Ok(())
        }
    }
}

impl CodeKeeper for Fake {
    fn keep(&self, owner: &str, seed: &str) -> Result<(), first::NotKept> {
        self.open()?;
        self.seeds.lock().unwrap().insert(owner.into(), seed.into());
        Ok(())
    }

    fn read(&self, owner: &str) -> Result<Option<Zeroizing<String>>, first::NotKept> {
        self.open()?;
        let seeds = self.seeds.lock().unwrap();
        Ok(seeds.get(owner).cloned().map(Zeroizing::new))
    }

    fn forget(&self, owner: &str) -> Result<(), first::NotKept> {
        self.open()?;
        self.seeds.lock().unwrap().remove(owner);
        Ok(())
    }
}

/// One computer's state, in a folder that goes with it.
struct Own {
    sidecar: Sidecar,
    _dir: tempfile::TempDir,
}

impl Own {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            sidecar: Sidecar::open(dir.path()).unwrap(),
            _dir: dir,
        }
    }
}

impl std::ops::Deref for Own {
    type Target = Sidecar;

    fn deref(&self) -> &Sidecar {
        &self.sidecar
    }
}

/// my-mac founds a group; my-laptop learned it, as an exchange brings it.
fn two() -> (Own, Fake, Own) {
    let (mac, laptop) = (Own::new(), Own::new());
    let keeper = Fake::default();
    assert!(first::found(&mac, &keeper).unwrap());
    laptop
        .set_household_root(&mac.household_root().unwrap().unwrap())
        .unwrap();
    let me = Me {
        name: "my-mac".into(),
        kind: "mac".into(),
        listen: None,
    };
    household::tend_own(&mac, &me, &SystemClock::new()).unwrap();
    (mac, keeper, laptop)
}

fn typed(mac: &Sidecar, keeper: &Fake) -> String {
    match show_code(mac, Some(keeper)) {
        SyncCode::Code { groups } => groups.join(" "),
        _ => panic!("no code"),
    }
}

#[test]
fn the_code_shows_in_groups_until_it_is_saved() {
    let (mac, keeper, laptop) = two();
    let SyncCode::Code { groups } = show_code(&mac, Some(&keeper)) else {
        panic!("no code");
    };
    assert_eq!(groups.len(), 14);
    assert!(
        groups.iter().all(|group| group.len() == 4),
        "{}",
        groups.len()
    );
    assert!(matches!(show_code(&laptop, Some(&keeper)), SyncCode::None));
    assert!(matches!(show_code(&mac, None), SyncCode::None), "no Mac");
    *keeper.locked.lock().unwrap() = true;
    assert!(matches!(show_code(&mac, Some(&keeper)), SyncCode::Failed));
    *keeper.locked.lock().unwrap() = false;
    first::saved(&mac, &keeper).unwrap();
    assert!(matches!(show_code(&mac, Some(&keeper)), SyncCode::None));
}

#[test]
fn every_answer_of_a_new_code_has_its_word() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper);
    let refused = |reason| SyncCodeNew::Refused { reason };
    assert_eq!(
        new_code(&laptop, Some(&keeper), Some(&code)),
        refused(SyncCodeRefusal::NotFirst)
    );
    assert_eq!(
        new_code(&mac, None, None),
        refused(SyncCodeRefusal::NotHere)
    );
    assert_eq!(new_code(&mac, Some(&keeper), None), SyncCodeNew::Done);
    assert_ne!(typed(&mac, &keeper), code);
    first::saved(&mac, &keeper).unwrap();
    assert_eq!(
        new_code(&mac, Some(&keeper), Some(&code)),
        refused(SyncCodeRefusal::Replaced)
    );
    *keeper.locked.lock().unwrap() = true;
    assert_eq!(
        new_code(&mac, Some(&keeper), Some("0000")),
        refused(SyncCodeRefusal::Length),
        "a slip is said before the store is asked"
    );
}

#[test]
fn becoming_first_asks_then_does_what_was_confirmed() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper);
    let refused = |reason| SyncFirstCheck::Refused { reason };
    assert_eq!(
        check(&laptop, false, &code, false),
        refused(SyncCodeRefusal::NotHere),
        "not a Mac"
    );
    laptop.set_enabled(false).unwrap();
    assert_eq!(
        check(&laptop, true, &code, false),
        refused(SyncCodeRefusal::SyncOff)
    );
    laptop.set_enabled(true).unwrap();
    assert_eq!(
        check(&laptop, true, "hello!", false),
        refused(SyncCodeRefusal::Character)
    );
    assert_eq!(
        check(&mac, true, &code, false),
        refused(SyncCodeRefusal::AlreadyFirst)
    );
    let SyncFirstCheck::Ready { plan } = check(&laptop, true, &code, true) else {
        panic!("not ready");
    };
    assert!(plan.devices.is_empty() && plan.has_its_rooms);
    assert_eq!(plan.old_first.id, mac.member_id().unwrap());
    assert_eq!(plan.old_first.last_synced, None);

    let mut told = 0;
    let mut go = |keep: &[String], shown: &[String]| {
        confirm(&laptop, true, &code, (keep, shown), true, &mut |_| {
            told += 1
        })
    };
    let stranger = ["x".to_owned()];
    assert!(matches!(
        go(&[], &stranger),
        SyncFirstDone::Changed { plan: again } if again == plan
    ));
    assert_eq!(go(&[], &[]), SyncFirstDone::Done);
    assert_eq!(
        go(&[], &[]),
        SyncFirstDone::Refused {
            reason: SyncCodeRefusal::AlreadyFirst
        }
    );
    assert_eq!(told, 0, "it had no link to the old first computer");
    let root = laptop.household_root().unwrap().unwrap();
    assert_eq!(root.first().as_str(), laptop.member_id().unwrap());
    // my-mac hears of it: it is out, and says so.
    assert_eq!(out(&mac), None);
    mac.set_household_root(&root).unwrap();
    assert_eq!(out(&mac), Some(SyncOut { first_name: None }));
}

#[test]
fn a_round_founds_the_group_of_a_computer_with_devices_only() {
    let keeper = Fake::default();
    let mac = Own::new();
    assert!(
        !first::keep_up(&mac, &keeper).unwrap(),
        "alone: nothing to found"
    );
    mac.add_device("Pocket", 1).unwrap();
    *keeper.locked.lock().unwrap() = true;
    assert!(
        first::keep_up(&mac, &keeper).is_err(),
        "locked: at a later round"
    );
    *keeper.locked.lock().unwrap() = false;
    assert!(first::keep_up(&mac, &keeper).unwrap());
    assert!(!first::keep_up(&mac, &keeper).unwrap(), "once");
    assert!(first::unsaved(&mac).unwrap());
}

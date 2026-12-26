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

    /// One that learned `root`.
    fn new_with(root: &ro_sync::household::hushall::Root) -> Self {
        let own = Self::new();
        own.set_household_root(root).unwrap();
        own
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
    let own = Fake::default();
    assert_eq!(
        confirm(&laptop, None, &code, (&[], &[]), true, &mut |_| ()),
        SyncFirstDone::Refused {
            reason: SyncCodeRefusal::NotHere
        },
        "no place to keep the new code"
    );
    let mut go = |keep: &[String], shown: &[String]| {
        confirm(&laptop, Some(&own), &code, (keep, shown), true, &mut |_| {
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
            reason: SyncCodeRefusal::Replaced
        },
        "the code typed is used up"
    );
    assert_eq!(told, 0, "it had no link to the old first computer");
    // The move made a new code, which waits here to be saved.
    let new = typed(&laptop, &own);
    assert_ne!(new, code);
    assert!(first::unsaved(&laptop).unwrap());
    assert_eq!(
        check(&laptop, true, &new, false),
        refused(SyncCodeRefusal::AlreadyFirst)
    );
    let root = laptop.household_root().unwrap().unwrap();
    assert_eq!(root.first().as_str(), laptop.member_id().unwrap());
    // my-mac hears of it: it is out, and says so.
    assert_eq!(out(&mac), None);
    mac.set_household_root(&root).unwrap();
    assert_eq!(out(&mac), Some(SyncOut { first_name: None }));
    assert!(matches!(show_code(&mac, Some(&keeper)), SyncCode::None));
}

/// my-mac and my-laptop each say they are first, by one old code used twice:
/// my-mini says so, and goes by the one whose code its person types.
#[test]
fn a_computer_that_hears_two_first_computers_asks_for_the_code() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper);
    let (mini, own, theirs) = (Own::new(), Fake::default(), Fake::default());
    let found = mac.household_root().unwrap().unwrap();
    for other in [&laptop, &mini] {
        other.set_household_root(&found).unwrap();
    }
    let go = |to: &Sidecar, keeper: &Fake| {
        assert_eq!(
            confirm(to, Some(keeper), &code, (&[], &[]), false, &mut |_| ()),
            SyncFirstDone::Done
        );
        to.household_root().unwrap().unwrap()
    };
    let (heard, other) = (go(&laptop, &own), go(&Own::new_with(&found), &theirs));
    mini.set_household_root(&heard).unwrap();
    assert_eq!(split(&mini), None);
    branch::note(&mini, &other).unwrap();
    assert!(split(&mini).is_some());
    let mut nobody = |_: &relink::Place, _: &[u8]| Err(ro_sync::client::SyncError::Unreachable);
    let mut try_it = |typed: &str| choose(&mini, typed, &mut nobody);
    let refused = |reason| SyncSplitDone::Refused { reason };
    assert_eq!(try_it("0000"), refused(SyncCodeRefusal::Length));
    assert_eq!(try_it(&code), refused(SyncCodeRefusal::Replaced));
    assert_eq!(try_it(&typed(&laptop, &own)), SyncSplitDone::Kept);
    assert_eq!(split(&mini), None, "settled");
    assert_eq!(mini.household_root().unwrap(), Some(heard));
}

#[test]
fn a_copy_takes_the_code_only_while_this_computer_holds_it() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper).replace(' ', "");
    let mut put = Vec::new();
    let copied = copy_code(&mac, Some(&keeper), |text| {
        put.push(text.replace([' ', '-'], ""));
        true
    });
    assert_eq!(
        copied,
        SyncCodeCopy::Copied {
            clears_in_secs: 120
        }
    );
    assert_eq!(put, [code]);
    let failed = SyncCodeCopy::Failed;
    assert_eq!(copy_code(&mac, Some(&keeper), |_| false), failed);
    assert_eq!(copy_code(&laptop, Some(&keeper), |_| true), failed);
    assert_eq!(copy_code(&mac, None, |_| true), failed);
    first::saved(&mac, &keeper).unwrap();
    assert_eq!(copy_code(&mac, Some(&keeper), |_| true), failed);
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

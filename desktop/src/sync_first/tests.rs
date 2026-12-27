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

/// Makes a new code as the dialog does: shown, saved, made.
fn renew(sidecar: &Sidecar, keeper: Option<&dyn CodeKeeper>, typed: Option<&str>) -> SyncCodeNew {
    let upcoming = Upcoming::default();
    let next = NextCode::new().unwrap();
    let made = |next: &NextCode| new_code(sidecar, keeper, typed, next);
    match next_code(sidecar, keeper, typed, &upcoming) {
        SyncCodeNext::Code { id, .. } => upcoming.with(&id, made).unwrap(),
        SyncCodeNext::Refused { reason } => {
            // What is refused before it is shown is refused after it too.
            assert_eq!(made(&next), SyncCodeNew::Refused { reason });
            SyncCodeNew::Refused { reason }
        }
        SyncCodeNext::Failed => SyncCodeNew::Failed,
    }
}

/// The code to come is shown before anything is signed, stays the same while
/// its person decides, and is used only under the id it was shown with.
#[test]
fn a_code_to_come_signs_nothing_until_its_person_saved_it() {
    let (mac, keeper, _) = two();
    let before = (mac.household_root().unwrap(), typed(&mac, &keeper));
    let upcoming = Upcoming::default();
    let show = || match next_code(&mac, Some(&keeper), None, &upcoming) {
        SyncCodeNext::Code { id, groups } => (id, groups),
        _ => panic!("no code"),
    };
    let (id, groups) = show();
    assert_eq!(groups.len(), 14);
    assert!((id.clone(), groups.clone()) == show(), "the one they saw");
    // Cancel: as before, and that code is gone.
    assert_eq!(
        (mac.household_root().unwrap(), typed(&mac, &keeper)),
        before
    );
    upcoming.forget();
    assert!(upcoming.with(&id, |_| ()).is_none());
    let (id, again) = show();
    assert!(again != groups);
    assert!(upcoming.with("another", |_| ()).is_none());
    // Saved: it is the group's code, and no copy of it or of the old one is
    // left in the secret store.
    let made = upcoming.with(&id, |next| new_code(&mac, Some(&keeper), None, next));
    assert_eq!(made, Some(SyncCodeNew::Done));
    assert!(keeper.seeds.lock().unwrap().is_empty());
    assert!(!first::unsaved(&mac).unwrap());
    let root = mac.household_root().unwrap().unwrap();
    let key = ro_sync::household::hushall::key_of_code(&again.join(" ")).unwrap();
    assert_eq!(root.opens_with(&key), Ok(()));
}

#[test]
fn every_answer_of_a_new_code_has_its_word() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper);
    let refused = |reason| SyncCodeNew::Refused { reason };
    assert_eq!(
        renew(&laptop, Some(&keeper), Some(&code)),
        refused(SyncCodeRefusal::NotFirst)
    );
    assert_eq!(renew(&mac, None, None), refused(SyncCodeRefusal::NotHere));
    assert_eq!(renew(&mac, Some(&keeper), None), SyncCodeNew::Done);
    assert_eq!(
        renew(&mac, Some(&keeper), None),
        refused(SyncCodeRefusal::Wrong),
        "it holds none now"
    );
    assert_eq!(
        renew(&mac, Some(&keeper), Some(&code)),
        refused(SyncCodeRefusal::Replaced)
    );
    *keeper.locked.lock().unwrap() = true;
    assert_eq!(
        renew(&mac, Some(&keeper), Some("0000")),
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
    let upcoming = Upcoming::default();
    let show = |hosts, typed: &str, shown: &[String]| {
        first_next(&laptop, hosts, typed, (&[], shown), true, &upcoming)
    };
    let stranger = ["x".to_owned()];
    for (case, shown, reason) in [
        (
            "not a Mac",
            show(false, &code, &[]),
            SyncCodeRefusal::NotHere,
        ),
        ("a slip", show(true, "0000", &[]), SyncCodeRefusal::Length),
    ] {
        assert!(shown == SyncFirstNext::Refused { reason }, "{case}");
    }
    assert!(
        show(true, &code, &stranger) == SyncFirstNext::Changed { plan: plan.clone() },
        "no code is shown for a list that changed"
    );
    assert!(upcoming.held().is_none());
    let before = laptop.household_root().unwrap();
    let SyncFirstNext::Code { id, groups } = show(true, &code, &[]) else {
        panic!("no code to come");
    };
    assert_eq!(
        laptop.household_root().unwrap(),
        before,
        "nothing is signed"
    );
    let new = groups.join(" ");
    let mut go = |hosts, keep: &[String], shown: &[String]| {
        let sign = |next: &NextCode| {
            let choice = (keep, shown);
            confirm(&laptop, hosts, &code, next, choice, true, &mut |_| {
                told += 1
            })
        };
        upcoming.with(&id, sign).unwrap()
    };
    assert_eq!(
        go(false, &[], &[]),
        SyncFirstDone::Refused {
            reason: SyncCodeRefusal::NotHere
        }
    );
    assert!(matches!(
        go(true, &[], &stranger),
        SyncFirstDone::Changed { plan: again } if again == plan
    ));
    assert_eq!(go(true, &[], &[]), SyncFirstDone::Done);
    assert_eq!(
        go(true, &[], &[]),
        SyncFirstDone::Refused {
            reason: SyncCodeRefusal::Replaced
        },
        "the code typed is used up"
    );
    assert_eq!(told, 0, "it had no link to the old first computer");
    // The code its person saved is the group's, and none is kept here.
    assert_ne!(new, code);
    assert!(!first::unsaved(&laptop).unwrap());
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
    let mini = Own::new();
    let (own, theirs) = (NextCode::new().unwrap(), NextCode::new().unwrap());
    let found = mac.household_root().unwrap().unwrap();
    for other in [&laptop, &mini] {
        other.set_household_root(&found).unwrap();
    }
    let go = |to: &Sidecar, next: &NextCode| {
        assert_eq!(
            confirm(to, true, &code, next, (&[], &[]), false, &mut |_| ()),
            SyncFirstDone::Done
        );
        to.household_root().unwrap().unwrap()
    };
    let (heard, other) = (go(&laptop, &own), go(&Own::new_with(&found), &theirs));
    mini.set_household_root(&heard).unwrap();
    assert_eq!(split(&mini), None);
    branch::note(&mini, &other).unwrap();
    assert!(split(&mini).is_some());
    let mut nobody = |_: &str, _: &[u8]| Err(ro_sync::client::SyncError::Unreachable);
    let mut try_it = |typed: &str| choose(&mini, typed, &mut nobody);
    let refused = |reason| SyncSplitDone::Refused { reason };
    assert_eq!(try_it("0000"), refused(SyncCodeRefusal::Length));
    assert_eq!(try_it(&code), refused(SyncCodeRefusal::Replaced));
    assert_eq!(try_it(&own.code()), SyncSplitDone::Kept);
    assert_eq!(split(&mini), None, "settled");
    assert_eq!(mini.household_root().unwrap(), Some(heard));
}

/// my-mac makes a new code with the one it still holds, and hears that another
/// computer used that one too: it is one of the two, under its own name. A
/// computer whose person typed the code hears of no such two.
#[test]
fn a_first_computer_that_hears_another_shows_its_own_name_plainly() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper);
    let next = || NextCode::new().unwrap();
    let found = mac.household_root().unwrap().unwrap();
    let elsewhere = Own::new_with(&found);
    for to in [&laptop, &elsewhere] {
        assert_eq!(
            confirm(to, true, &code, &next(), (&[], &[]), false, &mut |_| ()),
            SyncFirstDone::Done
        );
    }
    let other = elsewhere.household_root().unwrap().unwrap();
    assert_eq!(
        new_code(&mac, Some(&keeper), None, &next()),
        SyncCodeNew::Done
    );
    for computer in [&mac, &laptop] {
        branch::note(computer, &other).unwrap();
    }
    assert_eq!(
        split(&mac),
        Some(SyncSplit {
            followed: Some(ShownName::new("my-mac", true)),
            other: None,
        })
    );
    assert_eq!(split(&laptop), None, "its person typed the code there");
}

#[test]
fn a_copy_takes_the_code_only_while_this_computer_holds_it() {
    let (mac, keeper, laptop) = two();
    let code = typed(&mac, &keeper).replace(' ', "");
    let upcoming = Upcoming::default();
    let held = (&upcoming, None);
    let mut put = Vec::new();
    let copied = copy_code(&mac, Some(&keeper), held, |text| {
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
    assert_eq!(copy_code(&mac, Some(&keeper), held, |_| false), failed);
    assert_eq!(copy_code(&laptop, Some(&keeper), held, |_| true), failed);
    assert_eq!(copy_code(&mac, None, held, |_| true), failed);
    first::saved(&mac, &keeper).unwrap();
    assert_eq!(copy_code(&mac, Some(&keeper), held, |_| true), failed);
    // The code to come is copied by its id, on a computer that holds none.
    let (id, groups) = upcoming.show().unwrap();
    let mut put = String::new();
    copy_code(&laptop, None, (&upcoming, Some(&id)), |text| {
        put = text.to_owned();
        true
    });
    assert!(put == groups.join(" "));
    let gone = (&upcoming, Some("another"));
    assert_eq!(copy_code(&laptop, None, gone, |_| true), failed);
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

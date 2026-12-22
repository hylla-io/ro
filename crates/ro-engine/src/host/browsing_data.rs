//! Clearing and listing the website data of one durable store: a profile's
//! own, or one of its sign-in sets.
//!
//! The call is admitted for the exact store its partition names, only while
//! that profile is durable and not being erased, and reaches only that one
//! engine store: clearing a set leaves the profile's own store alone, and
//! the reverse. A private partition, another profile, another profile's set
//! and Work's own store are refused or simply never addressed.

use std::collections::{HashMap, HashSet};

use ro_core::browsing_data::{
    EngineDataCall, EngineDataCompletion, EngineDataFailure, EngineDataReply,
};
use ro_core::ids::{LoginSetId, ProfileId};
use ro_core::ports::engine::Partition;

use super::profiles::{
    bind_login_set_store, bind_profile_persistence_class, ProfilePersistenceClass,
};
use super::EngineHost;

/// The native identifier of the one store a data call may act on, or why
/// none.
pub(super) fn admitted_store(
    partition: Partition,
    classes: &mut HashMap<ProfileId, ProfilePersistenceClass>,
    owners: &mut HashMap<LoginSetId, ProfileId>,
    erasing: &HashSet<ProfileId>,
) -> Result<[u8; 16], EngineDataFailure> {
    let profile = match partition {
        Partition::Default(profile)
        | Partition::Persistent(profile)
        | Partition::Jar(profile, _) => profile,
        Partition::Ephemeral(_) => return Err(EngineDataFailure::Unsupported),
    };
    if erasing.contains(&profile) {
        return Err(EngineDataFailure::Unavailable);
    }
    // A profile already bound private never gains a durable store here, and
    // a set is reached only for the profile that owns it.
    if !bind_profile_persistence_class(classes, partition)
        || !bind_login_set_store(owners, classes, partition)
    {
        return Err(EngineDataFailure::Unsupported);
    }
    partition
        .store_identifier()
        .ok_or(EngineDataFailure::Unsupported)
}

impl EngineHost {
    pub(crate) fn browsing_data_call(
        &mut self,
        partition: Partition,
        call: EngineDataCall,
        done: EngineDataCompletion,
    ) {
        let store = match admitted_store(
            partition,
            &mut self.profile_persistence_classes,
            &mut self.login_set_owners,
            &self.erasure_tombstones,
        ) {
            Ok(store) => store,
            Err(failure) => {
                done.finish(EngineDataReply::Failed(failure));
                return;
            }
        };
        #[cfg(target_os = "macos")]
        {
            use crate::platform::imp::browsing_data as native;
            match call {
                EngineDataCall::Clear { kinds, since } => native::clear(store, kinds, since, done),
                EngineDataCall::Sites => native::sites(store, done),
                EngineDataCall::ForgetSite { site, .. } => native::forget_site(store, site, done),
                EngineDataCall::Forget => native::forget(store, done),
            }
        }
        #[cfg(target_os = "windows")]
        {
            // Admission refused a set here: this platform has no set stores.
            let _ = store;
            self.windows_browsing_data(partition, call, done);
        }
    }
}

#[cfg(target_os = "windows")]
impl EngineHost {
    fn windows_browsing_data(
        &mut self,
        partition: Partition,
        call: EngineDataCall,
        done: EngineDataCompletion,
    ) {
        use crate::platform::imp::browsing_data as native;
        let reached =
            self.reach_durable_profile(partition, |view| native::DataTarget::of(view).ok());
        let Some((target, page)) = reached else {
            done.finish(EngineDataReply::Failed(EngineDataFailure::Unavailable));
            return;
        };
        // A page opened only to reach the profile goes again once it answers.
        let done = match page {
            Some(page) => EngineDataCompletion::new(move |reply| {
                done.finish(reply);
                drop(page);
            }),
            None => done,
        };
        match call {
            EngineDataCall::Clear { kinds, since } => native::clear(&target, kinds, since, done),
            EngineDataCall::Sites => native::sites(&target, done),
            EngineDataCall::ForgetSite { site, origins } => {
                native::forget_site(&target, site, origins, done)
            }
            // Rooms keep no protection here, so no room forgets on quit.
            EngineDataCall::Forget => {
                done.finish(EngineDataReply::Failed(EngineDataFailure::Unsupported))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(
        profile: ProfileId,
        class: ProfilePersistenceClass,
    ) -> HashMap<ProfileId, ProfilePersistenceClass> {
        HashMap::from([(profile, class)])
    }

    #[test]
    fn a_durable_profile_is_admitted_as_itself_and_no_other() {
        let profile = ProfileId::generate();
        let other = ProfileId::generate();
        let mut classes = bound(other, ProfilePersistenceClass::Durable);
        let erasing = HashSet::new();
        for partition in [Partition::Persistent(profile), Partition::Default(profile)] {
            assert_eq!(
                admitted_store(partition, &mut classes, &mut HashMap::new(), &erasing),
                Ok(profile.bytes())
            );
        }
        assert_eq!(
            classes.get(&profile),
            Some(&ProfilePersistenceClass::Durable)
        );
        assert_eq!(classes.get(&other), Some(&ProfilePersistenceClass::Durable));
    }

    #[test]
    fn a_private_partition_is_refused_and_binds_nothing() {
        let profile = ProfileId::generate();
        let mut classes = HashMap::new();
        assert_eq!(
            admitted_store(
                Partition::Ephemeral(profile),
                &mut classes,
                &mut HashMap::new(),
                &HashSet::new()
            ),
            Err(EngineDataFailure::Unsupported)
        );
        assert!(classes.is_empty());
    }

    #[test]
    fn a_profile_bound_private_never_gets_a_durable_store() {
        let profile = ProfileId::generate();
        let mut classes = bound(profile, ProfilePersistenceClass::Ephemeral);
        assert_eq!(
            admitted_store(
                Partition::Persistent(profile),
                &mut classes,
                &mut HashMap::new(),
                &HashSet::new()
            ),
            Err(EngineDataFailure::Unsupported)
        );
        assert_eq!(
            classes.get(&profile),
            Some(&ProfilePersistenceClass::Ephemeral)
        );
    }

    #[test]
    fn an_erasing_profile_is_refused() {
        let profile = ProfileId::generate();
        let mut classes = HashMap::new();
        let erasing = HashSet::from([profile]);
        assert_eq!(
            admitted_store(
                Partition::Persistent(profile),
                &mut classes,
                &mut HashMap::new(),
                &erasing
            ),
            Err(EngineDataFailure::Unavailable)
        );
        assert!(classes.is_empty());
    }

    #[test]
    fn a_set_is_admitted_as_its_own_store_for_its_own_profile_only() {
        let profile = ProfileId::generate();
        let other = ProfileId::generate();
        let set = LoginSetId::generate();
        let mut classes = HashMap::new();
        let mut owners = HashMap::new();
        let erasing = HashSet::new();
        let jar = Partition::Jar(profile, set);
        if !super::super::profiles::PLATFORM_HAS_LOGIN_SET_STORES {
            assert_eq!(
                admitted_store(jar, &mut classes, &mut owners, &erasing),
                Err(EngineDataFailure::Unsupported)
            );
            return;
        }
        // Clearing one set reaches that set's store, never the profile's.
        assert_eq!(
            admitted_store(jar, &mut classes, &mut owners, &erasing),
            Ok(set.bytes())
        );
        assert_eq!(
            admitted_store(
                Partition::Persistent(profile),
                &mut classes,
                &mut owners,
                &erasing
            ),
            Ok(profile.bytes())
        );
        assert_eq!(
            admitted_store(
                Partition::Jar(other, set),
                &mut classes,
                &mut owners,
                &erasing
            ),
            Err(EngineDataFailure::Unsupported)
        );
        assert_eq!(
            admitted_store(jar, &mut classes, &mut owners, &HashSet::from([profile])),
            Err(EngineDataFailure::Unavailable)
        );
    }

    #[test]
    fn a_private_profile_never_reaches_a_set_store() {
        let profile = ProfileId::generate();
        let mut classes = bound(profile, ProfilePersistenceClass::Ephemeral);
        let mut owners = HashMap::new();
        assert_eq!(
            admitted_store(
                Partition::Jar(profile, LoginSetId::generate()),
                &mut classes,
                &mut owners,
                &HashSet::new()
            ),
            Err(EngineDataFailure::Unsupported)
        );
        assert!(owners.is_empty());
    }
}

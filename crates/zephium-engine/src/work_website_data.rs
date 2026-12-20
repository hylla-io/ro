//! Work's own website data: one persistent store per profile for the pages
//! Work opens without the person's session. It is apart from the profile's
//! store and from every run's anonymous store, and is erased with the profile.
use zephium_core::ids::ProfileId;

/// Stable native identifier of the profile's Work store; never the profile's.
/// The core derives it, so a sign-in set can be refused the same bytes on
/// every platform.
pub(crate) fn identifier(profile: ProfileId) -> [u8; 16] {
    zephium_core::logins::work_store_identifier(profile)
}

/// The Work store's own native profile key, for platforms that keep stores
/// in per-profile folders.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn native_profile(profile: ProfileId) -> ProfileId {
    ProfileId::from(u128::from_be_bytes(identifier(profile)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_is_stable_distinct_and_never_the_profiles_own() {
        let first = ProfileId::generate();
        let second = ProfileId::generate();
        assert_eq!(identifier(first), identifier(first));
        assert_ne!(identifier(first), identifier(second));
        assert_ne!(identifier(first), first.bytes());
        assert_eq!(identifier(first)[6] >> 4, 8);
        assert_eq!(identifier(first)[8] >> 6, 2);
        assert_eq!(native_profile(first).bytes(), identifier(first));
        assert_ne!(native_profile(first), first);
    }
}

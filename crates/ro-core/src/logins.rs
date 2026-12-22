//! Sign-in sets: named cookie jars a profile's spaces may use instead of the
//! profile's own store. A profile stays the person; a set only splits where
//! sites keep their sign-ins.

use std::collections::{BTreeSet, HashMap};

use crate::ids::{LoginSetId, ProfileId, SpaceId};
use crate::profiles::{ProfileKind, Profiles};
use crate::spaces::Spaces;

/// Sign-in sets one profile may hold, besides Main.
pub const MAX_PROFILE_LOGIN_SETS: usize = 8;
/// Sign-in sets one session may hold across all its profiles.
pub const MAX_SESSION_LOGIN_SETS: usize =
    crate::session::MAX_SESSION_PROFILES * MAX_PROFILE_LOGIN_SETS;
pub const MAX_LOGIN_SET_NAME_CHARS: usize = 48;

/// Which cookie jar a space's pages use. A space saved before sign-in sets
/// existed has no value and reads as `Main`, the profile's own store.
///
/// On the wire and on disk a jar is the set's id, or nothing for Main.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(from = "Option<LoginSetId>", into = "Option<LoginSetId>")]
pub enum Jar {
    /// The profile's own store, where every sign-in made before sets lives.
    #[default]
    Main,
    Set(LoginSetId),
}

impl Jar {
    pub fn is_main(&self) -> bool {
        *self == Self::Main
    }

    pub fn set(self) -> Option<LoginSetId> {
        match self {
            Self::Main => None,
            Self::Set(id) => Some(id),
        }
    }
}

impl From<Option<LoginSetId>> for Jar {
    fn from(value: Option<LoginSetId>) -> Self {
        value.map_or(Self::Main, Self::Set)
    }
}

impl From<Jar> for Option<LoginSetId> {
    fn from(value: Jar) -> Self {
        value.set()
    }
}

/// One named cookie jar. It belongs to exactly one profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginSet {
    pub id: LoginSetId,
    pub profile: ProfileId,
    pub name: String,
}

/// Why a sign-in set change was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginSetError {
    /// The name was blank once trimmed.
    BlankName,
    /// No set has this id.
    Unknown,
    /// No space has this id.
    UnknownSpace,
    /// The id is taken: by another set, or by a profile, whose own store
    /// already carries these 16 bytes.
    IdTaken,
    /// The owning profile is not known.
    UnknownProfile,
    /// A private profile keeps nothing; its pages never use a set.
    PrivateProfile,
    /// The profile already holds [`MAX_PROFILE_LOGIN_SETS`] sets, or the
    /// session holds [`MAX_SESSION_LOGIN_SETS`].
    Full,
    /// The set belongs to another profile than the space.
    OtherProfile,
    /// Spaces still use the set; it is deleted only once none does.
    InUse(Vec<SpaceId>),
}

/// The 16 bytes that name `profile`'s Work website data store: the store
/// Work's own pages use, apart from the profile's. Stable, and never the
/// profile's own bytes. The engine names that store with exactly these bytes.
pub fn work_store_identifier(profile: ProfileId) -> [u8; 16] {
    use sha2::{Digest, Sha256};
    const DOMAIN: &[u8] = b"zephium.work-website-data.v1\0";
    let digest = Sha256::new()
        .chain_update(DOMAIN)
        .chain_update(profile.bytes())
        .finalize();
    let mut id = [0_u8; 16];
    id.copy_from_slice(&digest[..16]);
    // WebKit takes the identifier as an RFC 9562 UUID; version 8 is custom.
    id[6] = (id[6] & 0x0f) | 0x80;
    id[8] = (id[8] & 0x3f) | 0x80;
    if id == profile.bytes() {
        id[15] ^= 1;
    }
    id
}

/// Whether set id `set` names a store that is already `profile`'s: its own
/// store or its Work store. Such a set would share that store's sign-ins,
/// and erasing it would erase them.
pub fn names_profile_store(set: LoginSetId, profile: ProfileId) -> bool {
    let store = set.bytes();
    store == profile.bytes() || store == work_store_identifier(profile)
}

/// A name a person gave a sign-in set, trimmed and bounded, or nothing when
/// blank.
pub fn login_set_name(name: &str) -> Option<String> {
    let name: String = crate::session::bounded_name(name.trim(), "")
        .trim()
        .chars()
        .take(MAX_LOGIN_SET_NAME_CHARS)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Clone, Debug, Default)]
pub struct LoginSets {
    order: Vec<LoginSetId>,
    map: HashMap<LoginSetId, LoginSet>,
}

impl LoginSets {
    /// Adds a restored set within the aggregate's bounds. It checks no name
    /// and no owner: `create` is the path for a new set.
    pub fn insert(&mut self, set: LoginSet) -> bool {
        if self.map.len() >= MAX_SESSION_LOGIN_SETS
            || self.map.contains_key(&set.id)
            || self.of(set.profile).len() >= MAX_PROFILE_LOGIN_SETS
        {
            return false;
        }
        self.order.push(set.id);
        self.map.insert(set.id, set);
        true
    }

    pub fn get(&self, id: LoginSetId) -> Option<&LoginSet> {
        self.map.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &LoginSet> {
        self.order.iter().filter_map(|id| self.map.get(id))
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The profile's sets in the order they were made.
    pub fn of(&self, profile: ProfileId) -> Vec<LoginSetId> {
        self.iter()
            .filter(|set| set.profile == profile)
            .map(|set| set.id)
            .collect()
    }

    /// Whether `jar` may hold pages of a space of `profile`: Main always,
    /// a set only when it exists and is the profile's own.
    pub fn admits(&self, profile: ProfileId, jar: Jar) -> bool {
        match jar {
            Jar::Main => true,
            Jar::Set(id) => self.get(id).is_some_and(|set| set.profile == profile),
        }
    }

    /// Makes a new, signed-out set for `profile`. The id is minted at the
    /// shell edge, or comes from a linked device; one that names any known
    /// profile's own store or Work store is refused, because that store
    /// already carries those bytes.
    pub fn create(
        &mut self,
        id: LoginSetId,
        profile: ProfileId,
        name: &str,
        profiles: &Profiles,
    ) -> Result<(), LoginSetError> {
        let name = login_set_name(name).ok_or(LoginSetError::BlankName)?;
        match profiles.get(profile) {
            None => return Err(LoginSetError::UnknownProfile),
            Some(found) if found.kind == ProfileKind::Incognito => {
                return Err(LoginSetError::PrivateProfile)
            }
            Some(_) => {}
        }
        if self.map.contains_key(&id)
            || profiles
                .iter()
                .any(|known| names_profile_store(id, known.id))
        {
            return Err(LoginSetError::IdTaken);
        }
        if self.map.len() >= MAX_SESSION_LOGIN_SETS
            || self.of(profile).len() >= MAX_PROFILE_LOGIN_SETS
        {
            return Err(LoginSetError::Full);
        }
        self.order.push(id);
        self.map.insert(id, LoginSet { id, profile, name });
        Ok(())
    }

    /// Names a set. `Ok(false)` when the name is already that.
    pub fn rename(&mut self, id: LoginSetId, name: &str) -> Result<bool, LoginSetError> {
        let name = login_set_name(name).ok_or(LoginSetError::BlankName)?;
        let set = self.map.get_mut(&id).ok_or(LoginSetError::Unknown)?;
        if set.name == name {
            return Ok(false);
        }
        set.name = name;
        Ok(true)
    }

    /// Deletes a set no space uses. Removing its store is the engine's work,
    /// done by the caller with the set this returns.
    pub fn delete(&mut self, id: LoginSetId, spaces: &Spaces) -> Result<LoginSet, LoginSetError> {
        let set = self.map.get(&id).ok_or(LoginSetError::Unknown)?;
        let users = spaces.using(set.profile, Jar::Set(id));
        if !users.is_empty() {
            return Err(LoginSetError::InUse(users));
        }
        self.order.retain(|x| *x != id);
        Ok(self.map.remove(&id).expect("checked above"))
    }

    /// Removes every set of `profile`, in order, for erasing that profile:
    /// each returned set names a store the engine must remove too.
    pub fn remove_for_profile(&mut self, profile: ProfileId) -> Vec<LoginSet> {
        let ids = self.of(profile);
        self.order.retain(|id| !ids.contains(id));
        ids.iter().filter_map(|id| self.map.remove(id)).collect()
    }

    /// The sets of `profile` that no space uses.
    pub fn unused(&self, profile: ProfileId, spaces: &Spaces) -> Vec<LoginSetId> {
        let used: BTreeSet<LoginSetId> = spaces.sets_in_use(profile);
        self.of(profile)
            .into_iter()
            .filter(|id| !used.contains(id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::Profile;
    use crate::spaces::SpaceLook;

    const ME: u128 = 1;
    const YOU: u128 = 2;

    fn profiles() -> Profiles {
        let mut profiles = Profiles::default();
        for (id, name) in [(ME, "Me"), (YOU, "You")] {
            assert!(profiles.insert(Profile {
                id: ProfileId::from(id),
                name: name.into(),
                kind: ProfileKind::Named,
            }));
        }
        profiles
    }

    fn set(id: u128) -> LoginSetId {
        LoginSetId::from(0x5e7 << 64 | id)
    }

    #[test]
    fn a_space_with_no_value_reads_as_main_and_main_writes_nothing() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Holder {
            #[serde(default, skip_serializing_if = "Jar::is_main")]
            jar: Jar,
        }
        let old: Holder = serde_json::from_str("{}").unwrap();
        assert_eq!(old.jar, Jar::Main);
        let null: Holder = serde_json::from_str(r#"{"jar":null}"#).unwrap();
        assert_eq!(null.jar, Jar::Main);
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
        let work = Holder {
            jar: Jar::Set(set(1)),
        };
        let text = serde_json::to_string(&work).unwrap();
        assert_eq!(text, format!(r#"{{"jar":"{}"}}"#, set(1)));
        assert_eq!(
            serde_json::from_str::<Holder>(&text).unwrap().jar,
            Jar::Set(set(1))
        );
        assert!(serde_json::from_str::<Holder>(r#"{"jar":"nope"}"#).is_err());
        assert_eq!(Jar::default(), Jar::Main);
        assert_eq!(Jar::Set(set(1)).set(), Some(set(1)));
    }

    #[test]
    fn create_names_bounds_and_caps_a_profiles_sets() {
        let profiles = profiles();
        let me = ProfileId::from(ME);
        let mut sets = LoginSets::default();
        assert_eq!(
            sets.create(set(1), me, "   ", &profiles),
            Err(LoginSetError::BlankName)
        );
        assert_eq!(
            sets.create(set(1), ProfileId::from(9), "Work", &profiles),
            Err(LoginSetError::UnknownProfile)
        );
        assert_eq!(sets.create(set(1), me, "  Work  ", &profiles), Ok(()));
        assert_eq!(sets.get(set(1)).unwrap().name, "Work");
        assert_eq!(
            sets.create(set(1), me, "Again", &profiles),
            Err(LoginSetError::IdTaken)
        );
        for id in 2..=MAX_PROFILE_LOGIN_SETS as u128 {
            assert_eq!(sets.create(set(id), me, "S", &profiles), Ok(()));
        }
        assert_eq!(
            sets.create(set(99), me, "S", &profiles),
            Err(LoginSetError::Full)
        );
        assert_eq!(
            sets.create(set(100), ProfileId::from(YOU), "S", &profiles),
            Ok(())
        );
        assert_eq!(sets.of(me).len(), MAX_PROFILE_LOGIN_SETS);
        let long = "x".repeat(200);
        assert_eq!(sets.rename(set(100), &long), Ok(true));
        assert_eq!(
            sets.get(set(100)).unwrap().name.chars().count(),
            MAX_LOGIN_SET_NAME_CHARS
        );
        assert_eq!(sets.rename(set(100), &long), Ok(false));
        assert_eq!(sets.rename(set(100), " "), Err(LoginSetError::BlankName));
        assert_eq!(sets.rename(set(404), "x"), Err(LoginSetError::Unknown));
    }

    #[test]
    fn a_set_id_that_names_a_profile_store_is_refused() {
        let mut profiles = profiles();
        let private = ProfileId::from(3);
        assert!(profiles.insert(Profile {
            id: private,
            name: "Private".into(),
            kind: ProfileKind::Incognito,
        }));
        assert_eq!(
            LoginSets::default().create(set(1), private, "Work", &profiles),
            Err(LoginSetError::PrivateProfile)
        );
        let mut sets = LoginSets::default();
        let clash = LoginSetId::from(YOU);
        assert_eq!(clash.bytes(), ProfileId::from(YOU).bytes());
        assert_eq!(
            sets.create(clash, ProfileId::from(ME), "Work", &profiles),
            Err(LoginSetError::IdTaken)
        );
        // Nor may a set take any known profile's Work store, the one asking
        // or another: that store keeps Work's own sign-ins.
        for owner in [ME, YOU] {
            let work = LoginSetId::from_bytes(work_store_identifier(ProfileId::from(owner)));
            assert_eq!(
                sets.create(work, ProfileId::from(ME), "Work", &profiles),
                Err(LoginSetError::IdTaken)
            );
        }
        assert!(sets.is_empty());
    }

    #[test]
    fn the_work_store_identifier_is_fixed_and_never_the_profiles_own() {
        // The engine names a profile's Work store with these bytes on disk;
        // they must never change.
        assert_eq!(
            work_store_identifier(ProfileId::from(1)),
            [29, 32, 228, 32, 109, 193, 130, 37, 179, 46, 210, 151, 245, 46, 45, 247]
        );
        let profile = ProfileId::generate();
        assert_ne!(work_store_identifier(profile), profile.bytes());
        assert_ne!(
            work_store_identifier(profile),
            work_store_identifier(ProfileId::generate())
        );
        assert!(names_profile_store(
            LoginSetId::from_bytes(profile.bytes()),
            profile
        ));
        assert!(names_profile_store(
            LoginSetId::from_bytes(work_store_identifier(profile)),
            profile
        ));
        assert!(!names_profile_store(LoginSetId::generate(), profile));
    }

    #[test]
    fn delete_is_refused_while_a_space_uses_the_set() {
        let profiles = profiles();
        let me = ProfileId::from(ME);
        let mut sets = LoginSets::default();
        sets.create(set(1), me, "Work", &profiles).unwrap();
        sets.create(set(2), me, "Bank", &profiles).unwrap();
        let mut spaces = Spaces::default();
        for id in [10, 11] {
            assert!(spaces.create(SpaceId::from(id), me, "S", SpaceLook::default()));
        }
        assert_eq!(
            spaces.set_jar(SpaceId::from(11), Jar::Set(set(1)), &sets),
            Ok(true)
        );
        assert_eq!(sets.unused(me, &spaces), [set(2)]);
        assert_eq!(
            sets.delete(set(1), &spaces),
            Err(LoginSetError::InUse(vec![SpaceId::from(11)]))
        );
        assert!(sets.get(set(1)).is_some());
        // Deleting the space leaves its set; then the set may go.
        assert!(spaces.remove(SpaceId::from(11)).is_some());
        assert_eq!(sets.delete(set(1), &spaces).unwrap().name, "Work");
        assert_eq!(sets.delete(set(1), &spaces), Err(LoginSetError::Unknown));
        assert_eq!(sets.of(me), [set(2)]);
    }

    #[test]
    fn removing_a_profile_returns_each_of_its_sets() {
        let profiles = profiles();
        let mut sets = LoginSets::default();
        sets.create(set(1), ProfileId::from(ME), "A", &profiles)
            .unwrap();
        sets.create(set(2), ProfileId::from(YOU), "B", &profiles)
            .unwrap();
        sets.create(set(3), ProfileId::from(ME), "C", &profiles)
            .unwrap();
        let removed = sets.remove_for_profile(ProfileId::from(ME));
        assert_eq!(
            removed.iter().map(|s| s.id).collect::<Vec<_>>(),
            [set(1), set(3)]
        );
        assert_eq!(sets.iter().map(|s| s.id).collect::<Vec<_>>(), [set(2)]);
        assert!(sets.remove_for_profile(ProfileId::from(ME)).is_empty());
    }
}

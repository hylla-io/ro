//! Who a device is, and what a thing is.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::PublicKey;

/// Characters a device id holds at most.
pub const MAX_ID_CHARS: usize = 64;
/// Characters an id that is a public key holds: 32 bytes as base64.
pub(crate) const KEY_ID_CHARS: usize = 43;
/// Characters a thing's kind or id holds at most.
pub const MAX_THING_CHARS: usize = 128;

/// Why a text is no id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    /// An id needs at least one character.
    #[error("an id needs at least one character")]
    Empty,
    /// The id is longer than its limit.
    #[error("an id is too long")]
    TooLong,
    /// The id holds a character outside its set.
    #[error("an id holds a character it may not")]
    Character,
}

/// A device's lasting id: 1 to [`MAX_ID_CHARS`] of `A-Z a-z 0-9 - _`, the
/// alphabet of URL-safe base64. A device that belongs to a household is its
/// public key ([`DeviceId::of_key`], 43 characters), so its id never has
/// another key and its signature checks against the id itself. The id
/// never changes; linking a removed device again gives it a new key and so
/// a new id.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DeviceId(String);

impl DeviceId {
    /// The id, when `text` is one.
    pub fn new(text: impl Into<String>) -> Result<Self, IdError> {
        let text = text.into();
        check(&text, MAX_ID_CHARS, |b| {
            b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
        })?;
        Ok(Self(text))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id of the device that signs with `key`: the key in URL-safe
    /// base64 without padding.
    pub fn of_key(key: &PublicKey) -> Self {
        Self(key.to_string())
    }

    /// The key this id is: None for an id that is not a key written the one
    /// way [`DeviceId::of_key`] writes it.
    pub fn key(&self) -> Option<PublicKey> {
        PublicKey::parse(&self.0).filter(|key| key.to_string() == self.0)
    }
}

impl TryFrom<String> for DeviceId {
    type Error = IdError;
    fn try_from(text: String) -> Result<Self, IdError> {
        Self::new(text)
    }
}

impl From<DeviceId> for String {
    fn from(id: DeviceId) -> String {
        id.0
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.0)
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Something a computer runs for the household: a room's agent work, an
/// applet, a shared document. Its kind is the application's word (this crate
/// gives kinds no meaning); its id tells two things of one kind apart.
/// Both are 1 to [`MAX_THING_CHARS`] of `a-z A-Z 0-9 . - _`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "ThingParts")]
pub struct Thing {
    kind: String,
    id: String,
}

#[derive(Deserialize)]
struct ThingParts {
    kind: String,
    id: String,
}

impl TryFrom<ThingParts> for Thing {
    type Error = IdError;
    fn try_from(parts: ThingParts) -> Result<Self, IdError> {
        Self::new(parts.kind, parts.id)
    }
}

fn thing_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')
}

impl Thing {
    /// The thing, when `kind` and `id` are well formed.
    pub fn new(kind: impl Into<String>, id: impl Into<String>) -> Result<Self, IdError> {
        let (kind, id) = (kind.into(), id.into());
        check(&kind, MAX_THING_CHARS, thing_byte)?;
        check(&id, MAX_THING_CHARS, thing_byte)?;
        Ok(Self { kind, id })
    }

    /// The application's word for what this is.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Which one of its kind.
    pub fn id(&self) -> &str {
        &self.id
    }
}

fn check(text: &str, max: usize, allowed: impl Fn(u8) -> bool) -> Result<(), IdError> {
    if text.is_empty() {
        Err(IdError::Empty)
    } else if text.len() > max {
        Err(IdError::TooLong)
    } else if !text.bytes().all(allowed) {
        Err(IdError::Character)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids_are_url_safe_words() {
        let long = "a".repeat(MAX_ID_CHARS);
        let too_long = "a".repeat(MAX_ID_CHARS + 1);
        let cases: [(&str, Result<(), IdError>); 8] = [
            ("AQEBAQEBAQEBAQEBAQEBAQ", Ok(())),
            ("studio-1_x", Ok(())),
            (&long, Ok(())),
            ("", Err(IdError::Empty)),
            (&too_long, Err(IdError::TooLong)),
            ("a/b", Err(IdError::Character)),
            ("a b", Err(IdError::Character)),
            ("å", Err(IdError::Character)),
        ];
        for (text, expected) in cases {
            assert_eq!(DeviceId::new(text).map(|_| ()), expected, "{text:?}");
        }
        let id: DeviceId = serde_json::from_str("\"studio\"").unwrap();
        assert_eq!(id.as_str(), "studio");
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"studio\"");
        assert!(serde_json::from_str::<DeviceId>("\"a/b\"").is_err());
    }

    #[test]
    fn a_device_id_is_its_key_written_one_way() {
        let key = crate::testkit::public("my-mac");
        let id = DeviceId::of_key(&key);
        assert_eq!(id.as_str().len(), 43);
        assert_eq!(DeviceId::new(id.as_str()), Ok(id.clone()));
        assert_eq!(id.key(), Some(key));
        // Another last character spells other bytes, or the same bytes
        // with spare bits set: never this key.
        for spare in ['A', 'B', 'C', 'D'] {
            let mut other = id.as_str().to_owned();
            other.pop();
            other.push(spare);
            let other = DeviceId::new(other).unwrap();
            assert!(other == id || other.key() != Some(key), "{other}");
        }
        assert_eq!(DeviceId::new("studio").unwrap().key(), None);
    }

    #[test]
    fn things_have_a_kind_and_an_id() {
        let room = Thing::new("room.agent", "01JH3X").unwrap();
        assert_eq!((room.kind(), room.id()), ("room.agent", "01JH3X"));
        assert_eq!(Thing::new("", "x"), Err(IdError::Empty));
        assert_eq!(Thing::new("room", ""), Err(IdError::Empty));
        assert_eq!(Thing::new("room/x", "y"), Err(IdError::Character));
        assert_eq!(Thing::new("room", "a:b"), Err(IdError::Character));
        let text = serde_json::to_string(&room).unwrap();
        assert_eq!(text, r#"{"kind":"room.agent","id":"01JH3X"}"#);
        assert_eq!(serde_json::from_str::<Thing>(&text).unwrap(), room);
        assert!(serde_json::from_str::<Thing>(r#"{"kind":"a b","id":"x"}"#).is_err());
    }
}

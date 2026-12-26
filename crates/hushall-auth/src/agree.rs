//! A new secret for two devices that know each other's record keys and share
//! no secret yet: each makes a key for this once (X25519), and both derive
//! the same secret from the two halves. The halves travel in the open; the
//! caller signs them with the record keys, which is what ties the secret to
//! the two devices.

use ring::{agreement, hkdf, rand::SystemRandom};
use zeroize::Zeroizing;

use crate::{RandomError, SECRET_BYTES};

/// Bytes of the half one side sends.
pub const HALF_BYTES: usize = 32;

/// One side's key for one agreement. It is used once.
pub struct Agreement {
    private: agreement::EphemeralPrivateKey,
    half: [u8; HALF_BYTES],
}

impl std::fmt::Debug for Agreement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Agreement(..)")
    }
}

impl Agreement {
    /// A new key for one agreement.
    pub fn new() -> Result<Self, RandomError> {
        let private =
            agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new())
                .map_err(|_| RandomError)?;
        let half = private
            .compute_public_key()
            .ok()
            .and_then(|public| public.as_ref().try_into().ok())
            .ok_or(RandomError)?;
        Ok(Self { private, half })
    }

    /// The half to send the other side.
    pub fn half(&self) -> &[u8; HALF_BYTES] {
        &self.half
    }

    /// The secret both sides derive from this key and `theirs`, under
    /// `label` and `about` (the two devices and both halves, which both
    /// sides give alike). None when `theirs` is no half.
    pub fn secret(self, theirs: &[u8], label: &str, about: &[&[u8]]) -> Option<Zeroizing<Vec<u8>>> {
        let theirs = agreement::UnparsedPublicKey::new(&agreement::X25519, theirs);
        let mut info = Vec::new();
        for part in [label.as_bytes()].iter().chain(about) {
            let length = u32::try_from(part.len()).ok()?;
            info.extend_from_slice(&length.to_be_bytes());
            info.extend_from_slice(part);
        }
        agreement::agree_ephemeral(self.private, &theirs, |shared| {
            let mut out = Zeroizing::new(vec![0u8; SECRET_BYTES]);
            hkdf::Salt::new(hkdf::HKDF_SHA256, &[])
                .extract(shared)
                .expand(&[&info], Length(SECRET_BYTES))
                .and_then(|okm| okm.fill(&mut out))
                .ok()
                .map(|()| out)
        })
        .ok()
        .flatten()
    }
}

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_derive_one_secret_and_nobody_else_does() {
        let (a, b, c) = (
            Agreement::new().unwrap(),
            Agreement::new().unwrap(),
            Agreement::new().unwrap(),
        );
        let (half_a, half_b) = (*a.half(), *b.half());
        let about: [&[u8]; 2] = [b"my-phone", b"my-laptop"];
        let of_a = a.secret(&half_b, "test", &about).unwrap();
        let of_b = b.secret(&half_a, "test", &about).unwrap();
        assert_eq!(of_a, of_b);
        assert_eq!(of_a.len(), SECRET_BYTES);
        assert_ne!(c.secret(&half_a, "test", &about).unwrap(), of_a);
    }

    #[test]
    fn the_label_and_the_devices_are_part_of_the_secret() {
        let pair = |label: &str, about: &[&[u8]]| {
            // One fixed other side is not possible with keys used once, so
            // each case compares its own two sides under two contexts.
            let (a, b) = (Agreement::new().unwrap(), Agreement::new().unwrap());
            let (half_a, half_b) = (*a.half(), *b.half());
            let one = a.secret(&half_b, "test", &[b"x", b"y"]).unwrap();
            let other = b.secret(&half_a, label, about).unwrap();
            one == other
        };
        assert!(pair("test", &[b"x", b"y"]));
        assert!(!pair("other", &[b"x", b"y"]));
        assert!(!pair("test", &[b"y", b"x"]));
        assert!(!pair("test", &[b"xy", b""]));
    }

    #[test]
    fn a_half_that_is_none_gives_no_secret() {
        for theirs in [&[][..], &[1u8; 31][..], &[0u8; 32][..]] {
            assert!(Agreement::new()
                .unwrap()
                .secret(theirs, "test", &[])
                .is_none());
        }
    }
}

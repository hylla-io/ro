//! A recovery code: the 32 bytes of a key's seed as text a person writes
//! down and types again.
//!
//! ```text
//! bytes = seed (32) then the first 3 bytes of
//!         SHA-256("hushall recovery code v1" then seed)
//! code  = bytes in Crockford's base 32, most significant bit first:
//!         56 characters, shown as 14 groups of four
//! ```
//!
//! Crockford's letters leave out I, L, O and U. A typed code forgives case,
//! spaces and dashes, and reads I and L as 1 and O as 0. The three check
//! bytes refuse a slip before the key is ever used: a wrong code passes
//! them once in 16,777,216 tries.

use zeroize::Zeroizing;

use crate::{sha256, RecordKey, SEED_BYTES};

/// Characters of a recovery code, without the spaces between its groups.
pub const CODE_CHARS: usize = 56;
/// Characters in one group of a shown code.
pub const CODE_GROUP: usize = 4;
const CHECK_BYTES: usize = 3;
const LABEL: &[u8] = b"hushall recovery code v1";
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Why a typed text is no recovery code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    /// It holds a character no code has.
    #[error("the code holds a character no code has")]
    Character,
    /// It has fewer or more than [`CODE_CHARS`] characters.
    #[error("the code is too short or too long")]
    Length,
    /// Its check does not match: at least one character is wrong.
    #[error("the code has a mistake in it")]
    Check,
}

fn check_of(seed: &[u8]) -> [u8; CHECK_BYTES] {
    let mut input = Zeroizing::new(Vec::with_capacity(LABEL.len() + seed.len()));
    input.extend_from_slice(LABEL);
    input.extend_from_slice(seed);
    let hash = sha256(&input);
    [hash[0], hash[1], hash[2]]
}

/// The recovery code of `key`: groups of four with a space between. It is
/// the key itself: show it to its person, and never log or send it.
pub fn recovery_code(key: &RecordKey) -> Zeroizing<String> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(SEED_BYTES + CHECK_BYTES));
    bytes.extend_from_slice(key.seed());
    bytes.extend_from_slice(&check_of(key.seed()));
    let mut out = Zeroizing::new(String::with_capacity(CODE_CHARS + CODE_CHARS / CODE_GROUP));
    let (mut held, mut bits, mut written) = (0u32, 0u32, 0usize);
    for byte in bytes.iter() {
        held = (held << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let letter = LETTERS[((held >> bits) & 31) as usize];
            if written > 0 && written % CODE_GROUP == 0 {
                out.push(' ');
            }
            out.push(char::from(letter));
            written += 1;
        }
        held &= (1 << bits) - 1;
    }
    out
}

fn letter(c: char) -> Option<u32> {
    let c = match c.to_ascii_uppercase() {
        'I' | 'L' => '1',
        'O' => '0',
        c => c,
    };
    LETTERS
        .iter()
        .position(|known| char::from(*known) == c)
        .and_then(|at| u32::try_from(at).ok())
}

/// The key a typed recovery code is.
pub fn key_of_code(text: &str) -> Result<RecordKey, CodeError> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(SEED_BYTES + CHECK_BYTES));
    let (mut held, mut bits, mut read) = (0u32, 0u32, 0usize);
    for c in text.chars() {
        // A pasted dash may be any of the dashes a program makes of one.
        if c.is_whitespace() || matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}') {
            continue;
        }
        let value = letter(c).ok_or(CodeError::Character)?;
        read += 1;
        if read > CODE_CHARS {
            return Err(CodeError::Length);
        }
        held = (held << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(((held >> bits) & 255) as u8);
        }
        held &= (1 << bits) - 1;
    }
    if read != CODE_CHARS {
        return Err(CodeError::Length);
    }
    let (seed, check) = bytes.split_at(SEED_BYTES);
    if check != check_of(seed) {
        return Err(CodeError::Check);
    }
    RecordKey::from_seed(seed).ok_or(CodeError::Check)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> RecordKey {
        RecordKey::from_seed(&std::array::from_fn::<u8, SEED_BYTES, _>(|n| {
            byte.wrapping_mul(31).wrapping_add(n as u8 * 7)
        }))
        .unwrap()
    }

    #[test]
    fn a_code_reads_back_as_its_key_however_it_is_typed() {
        for byte in 0..=255u8 {
            let key = key(byte);
            let code = recovery_code(&key);
            assert_eq!(code.len(), CODE_CHARS + 13, "14 groups, 13 spaces");
            assert!(code.split(' ').all(|group| group.len() == CODE_GROUP));
            let typed = [
                code.to_string(),
                code.to_lowercase(),
                code.replace(' ', ""),
                code.replace(' ', "-"),
                code.replace(' ', "\u{2013}\n"),
                code.replace('1', "l").replace('0', "o"),
                code.replace('1', "I").replace('0', "O"),
                format!("  {}  ", code.as_str()),
            ];
            for text in typed {
                assert_eq!(key_of_code(&text).unwrap().public(), key.public(), "{text}");
            }
        }
    }

    /// Fixed, and computed apart (Python's `hashlib`), so a code a person
    /// wrote down reads in every later build.
    #[test]
    fn a_code_is_written_one_way() {
        let zero = RecordKey::from_seed(&[0u8; SEED_BYTES]).unwrap();
        let ones = RecordKey::from_seed(&[0xff; SEED_BYTES]).unwrap();
        let (zero, ones) = (recovery_code(&zero), recovery_code(&ones));
        assert!(zero.starts_with(&"0000 ".repeat(12)), "{}", zero.as_str());
        assert!(ones.starts_with(&"ZZZZ ".repeat(12)), "{}", ones.as_str());
        assert_eq!(zero.as_str(), KNOWN_ZERO);
        assert_eq!(ones.as_str(), KNOWN_ONES);
    }

    const KNOWN_ZERO: &str =
        "0000 0000 0000 0000 0000 0000 0000 0000 0000 0000 0000 0000 000E A1GM";
    const KNOWN_ONES: &str =
        "ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZZ ZZZY 6RC9";

    #[test]
    fn a_wrong_code_is_refused_before_any_use() {
        let code = recovery_code(&key(7));
        let plain: Vec<char> = code.chars().filter(|c| *c != ' ').collect();
        let refused = |text: &str| key_of_code(text).err();
        assert_eq!(refused(""), Some(CodeError::Length));
        assert_eq!(refused(&code[..code.len() - 1]), Some(CodeError::Length));
        assert_eq!(
            refused(&format!("{}0", code.as_str())),
            Some(CodeError::Length)
        );
        assert_eq!(
            refused(&code.replacen(plain[0], "U", 1)),
            Some(CodeError::Character)
        );
        assert_eq!(
            refused(&format!("{}!", code.as_str())),
            Some(CodeError::Character)
        );
        // Every slip of one character, and every swap of two neighbours.
        for at in 0..plain.len() {
            for other in LETTERS.iter().map(|b| char::from(*b)) {
                let mut slip = plain.clone();
                if slip[at] != other {
                    slip[at] = other;
                    let text: String = slip.into_iter().collect();
                    assert_eq!(refused(&text), Some(CodeError::Check), "{at} {other}");
                }
            }
            if at > 0 && plain[at] != plain[at - 1] {
                let mut swap = plain.clone();
                swap.swap(at, at - 1);
                let text: String = swap.into_iter().collect();
                assert_eq!(refused(&text), Some(CodeError::Check), "swap at {at}");
            }
        }
    }
}

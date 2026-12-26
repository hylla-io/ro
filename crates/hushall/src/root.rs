//! Which computer is a household's first one, and who may say so.
//!
//! A household has an owner key, which no device keeps: its seed is the
//! recovery code its person holds ([`hushall_auth::recovery_code`]). The
//! household's id is the hash of its founding ([`Root::found`]): the first
//! computer it began with and the owner key's public half. Every signature in
//! the household covers that id, so neither can ever be put in another's
//! place, and no signature is needed to trust them.
//!
//! The first computer is the founding one until a [`Move`] says otherwise. A
//! move is signed by the owner key and names the first computer from then on
//! and the owner key from then on: the same key, or a new one (a new
//! recovery code), after which the old key says nothing more.
//!
//! # Which move counts
//!
//! A [`Root`] keeps the founding, every change of the owner key in order, and
//! the last move the owner key of now signed, if any. Of two moves one key
//! signed:
//!
//! 1. the one that hands over to a new key counts before one that does not:
//!    a key that was replaced says nothing more;
//! 2. of two that keep the key, the one with the higher number counts, and
//!    between equal numbers the one whose hash sorts first, so every device
//!    picks the same, in whatever order it hears them;
//! 3. of two that hand over to different new keys, a device keeps the one it
//!    learned first ([`Learned::Fork`]).
//!
//! The third is the only place where the order counts, and it takes a key
//! that was used twice to give up its place: by the person, on two computers
//! that had not heard of each other, or by a thief with the old code. A rule
//! that picked one of the two by what they say would let the thief make a
//! move that wins on every device, long after the person made a new code.
//! Kept so, nothing an old code signs changes a device that heard of the new
//! one.
//!
//! No stamp and no clock plays a part.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::sign::PublicKey;
use crate::{DeviceId, RecordKey};

/// Moves a household may ever make: every change of the owner key counts for
/// good, and the last move that keeps the key takes one place. Past it the
/// person starts over.
pub const MAX_MOVES: usize = 64;
/// Bytes a [`Root`] takes as JSON at most, whoever made it: the founding and
/// [`MAX_MOVES`] moves of at most 254 bytes, with a comma between.
pub const MAX_ROOT_BYTES: usize = 128 + MAX_MOVES * 255;
/// Characters of the name of a first computer's time ([`Root::run`]).
const RUN_CHARS: usize = 22;
const FOUND_LABEL: &[u8] = b"hushall household v1";
const MOVE_LABEL: &[u8] = b"hushall move v1";

/// A household's id: the SHA-256 of its founding. Every signature in the
/// household covers it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HouseholdId([u8; 32]);

impl HouseholdId {
    /// An id of these bytes, for the fixed vectors.
    #[cfg(any(test, feature = "sim"))]
    pub(crate) fn of_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Its bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for HouseholdId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hushall_auth::b64(&self.0))
    }
}

impl fmt::Debug for HouseholdId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HouseholdId({self})")
    }
}

/// One move, as it travels: the first computer and the owner key from then
/// on, signed by the owner key of before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    /// Which move of the key that signed it, from 1.
    n: u32,
    /// The first computer from now on.
    first: DeviceId,
    /// The owner key from now on.
    owner: PublicKey,
    /// Set when the move leaves the first computer as it was (a new owner
    /// key alone): the name of that computer's time, which goes on
    /// ([`Root::run`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    /// The signature of the owner key of before, URL-safe base64.
    sig: String,
}

fn part(out: &mut Vec<u8>, bytes: &[u8]) {
    let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(bytes);
}

impl Move {
    /// The bytes its signature covers. The household's id is the second
    /// part, so a move counts in no other household; the label is no
    /// record's, so a move never reads as one.
    fn input(&self, household: &HouseholdId, signer: &PublicKey) -> Vec<u8> {
        let mut out = Vec::new();
        part(&mut out, MOVE_LABEL);
        part(&mut out, household.as_bytes());
        part(&mut out, signer.as_bytes());
        out.extend_from_slice(&self.n.to_be_bytes());
        part(&mut out, self.first.as_str().as_bytes());
        part(&mut out, self.owner.as_bytes());
        match &self.run {
            None => out.push(0),
            Some(run) => {
                out.push(1);
                part(&mut out, run.as_bytes());
            }
        }
        out
    }

    fn hash(&self, household: &HouseholdId, signer: &PublicKey) -> [u8; 32] {
        hushall_auth::sha256(&self.input(household, signer))
    }

    /// Whether `signer` signed it for `household`, and its parts are ones a
    /// move has.
    fn holds(&self, household: &HouseholdId, signer: &PublicKey) -> bool {
        self.n > 0
            && self.first.key().is_some()
            && self.run.as_deref().is_none_or(|run| {
                run.is_empty()
                    || (run.len() == RUN_CHARS
                        && run
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
            })
            && signer.verifies(&self.input(household, signer), &self.sig)
    }
}

/// A household's founding and its moves as they travel.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Parts {
    first: DeviceId,
    owner: PublicKey,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    moves: Vec<Move>,
}

/// A household's founding and the moves that count, every signature checked:
/// one that does not check cannot be made or read. See the module's notes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Parts", into = "Parts")]
pub struct Root {
    id: HouseholdId,
    founder: DeviceId,
    founding_owner: PublicKey,
    /// Every one but the last hands over to a new owner key.
    moves: Vec<Move>,
    run: String,
}

/// Why a text is no root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BadRoot {
    /// More than [`MAX_MOVES`] moves.
    #[error("a household moves at most {MAX_MOVES} times")]
    TooMany,
    /// The founding computer's id is no key.
    #[error("the first computer's id is no key")]
    NotAKey,
    /// A move the owner key of its time did not sign, or out of its place.
    #[error("a move does not hold")]
    BadMove,
}

impl TryFrom<Parts> for Root {
    type Error = BadRoot;
    fn try_from(parts: Parts) -> Result<Self, BadRoot> {
        if parts.moves.len() > MAX_MOVES {
            return Err(BadRoot::TooMany);
        }
        if parts.first.key().is_none() {
            return Err(BadRoot::NotAKey);
        }
        let mut root = Self::found(parts.first, parts.owner);
        let mut owners = vec![parts.owner];
        let last = parts.moves.len().saturating_sub(1);
        for (at, step) in parts.moves.iter().enumerate() {
            let signer = owners.last().copied().ok_or(BadRoot::BadMove)?;
            if !step.holds(&root.id, &signer) {
                return Err(BadRoot::BadMove);
            }
            if step.owner == signer {
                if at != last {
                    return Err(BadRoot::BadMove);
                }
            } else if owners.contains(&step.owner) {
                // A key that was replaced never comes back.
                return Err(BadRoot::BadMove);
            } else {
                owners.push(step.owner);
            }
        }
        root.moves = parts.moves;
        root.run = root.run_of_last();
        Ok(root)
    }
}

impl From<Root> for Parts {
    fn from(root: Root) -> Self {
        Self {
            first: root.founder,
            owner: root.founding_owner,
            moves: root.moves,
        }
    }
}

/// What a device did with another's word on the first computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Learned {
    /// Both say the same.
    Same,
    /// The other's counts: it is kept now.
    Newer,
    /// The one kept here counts: the other device has not heard it yet.
    Older,
    /// One owner key signed two moves to different new keys. The one learned
    /// first stays, and the two devices do not agree again.
    Fork,
    /// The other is of another household.
    Another,
}

/// Why a move was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotMoved {
    /// The key is none this household has had, as far as this copy knows.
    #[error("the key is not this household's")]
    WrongKey,
    /// The key was this household's until a new one took its place.
    #[error("a newer key took this one's place")]
    OldKey,
    /// That computer is the first one already.
    #[error("that computer is the first one already")]
    AlreadyFirst,
    /// The household made [`MAX_MOVES`] moves.
    #[error("this household moved as often as it may")]
    Full,
    /// The new first computer's id is no key.
    #[error("the first computer's id is no key")]
    NotAKey,
}

impl Root {
    /// The household that begins with computer `first` and owner key
    /// `owner`. Its id is the hash of both:
    ///
    /// ```text
    /// id = SHA-256(part("hushall household v1") part(first's id) part(owner))
    /// part(x) = length of x (4 bytes, big-endian) then x
    /// ```
    pub fn found(first: DeviceId, owner: PublicKey) -> Self {
        let mut input = Vec::new();
        part(&mut input, FOUND_LABEL);
        part(&mut input, first.as_str().as_bytes());
        part(&mut input, owner.as_bytes());
        Self {
            id: HouseholdId(hushall_auth::sha256(&input)),
            founder: first,
            founding_owner: owner,
            moves: Vec::new(),
            run: String::new(),
        }
    }

    /// The household's id.
    pub fn id(&self) -> &HouseholdId {
        &self.id
    }

    /// The first computer now: the only device that writes who belongs.
    pub fn first(&self) -> &DeviceId {
        self.moves.last().map_or(&self.founder, |step| &step.first)
    }

    /// The owner key now, whose holder alone can name another first
    /// computer.
    pub fn owner(&self) -> &PublicKey {
        self.moves
            .last()
            .map_or(&self.founding_owner, |step| &step.owner)
    }

    /// The name of the first computer's time as the first: empty for the
    /// founding one's, else new with every move that names a computer. Who
    /// belongs is written under it, so what a computer wrote while it was
    /// first before does not count when it is first again.
    pub fn run(&self) -> &str {
        &self.run
    }

    /// Whether the household ever named another first computer or made a new
    /// owner key.
    pub fn moved(&self) -> bool {
        !self.moves.is_empty()
    }

    /// Whether the household may still move with the key of now.
    pub fn may_move(&self) -> bool {
        self.settled_moves() < MAX_MOVES
    }

    /// The owner key before each move, and the last move's own.
    fn signer_at(&self, at: usize) -> PublicKey {
        at.checked_sub(1)
            .and_then(|before| self.moves.get(before))
            .map_or(self.founding_owner, |step| step.owner)
    }

    /// The moves that handed over to a new key: all but a last one that kept
    /// it.
    fn settled_moves(&self) -> usize {
        match self.moves.len().checked_sub(1) {
            Some(last) if self.moves[last].owner == self.signer_at(last) => last,
            _ => self.moves.len(),
        }
    }

    fn run_of_last(&self) -> String {
        let Some(last) = self.moves.len().checked_sub(1) else {
            return String::new();
        };
        let step = &self.moves[last];
        step.run.clone().unwrap_or_else(|| {
            hushall_auth::b64(&step.hash(&self.id, &self.signer_at(last)))
                .chars()
                .take(RUN_CHARS)
                .collect()
        })
    }

    /// This household once its owner named `first` the first computer, and
    /// `next`, when given, the owner key from then on. `owner` is the key
    /// the person's recovery code is. The computer that is first already
    /// may only change the key; its time as the first goes on.
    pub fn move_to(
        &self,
        owner: &RecordKey,
        first: &DeviceId,
        next: Option<&PublicKey>,
    ) -> Result<Self, NotMoved> {
        let signer = PublicKey::of(owner);
        if signer != *self.owner() {
            let was =
                signer == self.founding_owner || self.moves.iter().any(|step| step.owner == signer);
            return Err(if was {
                NotMoved::OldKey
            } else {
                NotMoved::WrongKey
            });
        }
        if first.key().is_none() {
            return Err(NotMoved::NotAKey);
        }
        let stays = first == self.first();
        let next = next.copied().unwrap_or(signer);
        if stays && next == signer {
            return Err(NotMoved::AlreadyFirst);
        }
        let settled = self.settled_moves();
        if settled >= MAX_MOVES {
            return Err(NotMoved::Full);
        }
        let n = match self.moves.get(settled) {
            None => 1,
            Some(kept) => kept.n.saturating_add(1),
        };
        // Numbers order only the moves that keep the key. At the last one,
        // a move that keeps it could no longer win.
        if next == signer && self.moves.get(settled).is_some_and(|kept| kept.n == n) {
            return Err(NotMoved::Full);
        }
        let mut step = Move {
            n,
            first: first.clone(),
            owner: next,
            run: stays.then(|| self.run.clone()),
            sig: String::new(),
        };
        step.sig = hushall_auth::b64(&owner.sign(&step.input(&self.id, &signer)));
        let mut parts = Parts::from(self.clone());
        parts.moves.truncate(settled);
        parts.moves.push(step);
        Self::try_from(parts).map_err(|_| NotMoved::WrongKey)
    }

    /// Takes in what another device says of this household. What is kept
    /// after it counts by the module's rule, whoever passed it on.
    pub fn learn(&mut self, other: &Self) -> Learned {
        if self.id != other.id {
            return Learned::Another;
        }
        let mut at = 0;
        loop {
            let (mine, theirs) = match (self.moves.get(at), other.moves.get(at)) {
                (None, None) => return Learned::Same,
                (Some(_), None) => return Learned::Older,
                (None, Some(_)) => {
                    *self = other.clone();
                    return Learned::Newer;
                }
                (Some(mine), Some(theirs)) => (mine, theirs),
            };
            let signer = self.signer_at(at);
            let (hash, their_hash) = (mine.hash(&self.id, &signer), theirs.hash(&self.id, &signer));
            if hash == their_hash {
                at += 1;
                continue;
            }
            let hands_over = |step: &Move| step.owner != signer;
            let newer = match (hands_over(mine), hands_over(theirs)) {
                (true, true) => return Learned::Fork,
                (true, false) => false,
                (false, true) => true,
                (false, false) => {
                    (theirs.n, std::cmp::Reverse(their_hash)) > (mine.n, std::cmp::Reverse(hash))
                }
            };
            if !newer {
                return Learned::Older;
            }
            *self = other.clone();
            return Learned::Newer;
        }
    }
}

#[cfg(test)]
mod tests;

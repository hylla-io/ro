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
//! move names the first computer from then on and the owner key from then on.
//! That key is always a new one (a new recovery code): a code is used once,
//! and the key that signed a move says nothing more on any device that heard
//! of the move.
//!
//! Two keys sign a move: the owner key of before, which allows it, and the
//! owner key from then on, which shows that whoever made the move holds it.
//! So nobody can name a key they do not hold, such as the key of the person
//! they stole a code from. Both signatures cover the household's id, the
//! move's number and the hash of the move before it, and through that every
//! move before: a move fits one branch, at one place.
//!
//! # Which move counts
//!
//! A [`Root`] keeps the founding and every move in order, each with the
//! number of its place. Of two roots of one household, the one that goes on
//! from the other counts. Two that part, because one key signed two moves of
//! one number, are two *branches*: a device keeps the one it learned first
//! ([`Learned::Fork`]).
//!
//! That is the only place where the order counts, and only a holder of a code
//! that was the current one at that number can cause it: the person, on two
//! computers that had not heard of each other, or a thief with an old code
//! and a device that has not heard of the new one. A rule that picked one of
//! the two by what they say would let the thief make a move that wins on
//! every device, long after the person made a new code. Kept so, nothing an
//! old code signs changes a device that heard of the new one.
//!
//! The person settles it. The code they hold now signed its own way into one
//! branch, and no one else can sign it into another. A device where they type
//! it follows that branch ([`crate::Household::follow`]).
//!
//! No stamp and no clock plays a part.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::sign::PublicKey;
use crate::{DeviceId, RecordKey};

/// Moves a household may ever make: each counts for good. Past it the person
/// starts over.
pub const MAX_MOVES: usize = 64;
/// Bytes a [`Root`] takes as JSON at most, whoever made it: the founding and
/// [`MAX_MOVES`] moves of at most 338 bytes, with a comma between.
pub const MAX_ROOT_BYTES: usize = 128 + MAX_MOVES * 339;
/// Characters of the name of a first computer's time ([`Root::run`]).
const RUN_CHARS: usize = 22;
const FOUND_LABEL: &[u8] = b"hushall household v1";
/// What the owner key of before signs a move under.
const MOVE_LABEL: &[u8] = b"hushall move v2";
/// What the owner key from then on signs it under: never the same bytes, so
/// neither signature stands for the other.
const HOLD_LABEL: &[u8] = b"hushall move held v2";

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
/// on, signed by the owner key of before and by the one from then on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    /// Its place among the household's moves, from 1.
    n: u32,
    /// The first computer from now on.
    first: DeviceId,
    /// The owner key from now on: never one the household had before.
    owner: PublicKey,
    /// Set exactly when the move leaves the first computer as it was (a new
    /// owner key alone): the name of that computer's time, which goes on
    /// ([`Root::run`]). It is the one of before, or the move does not hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    /// The signature of the owner key of before, URL-safe base64.
    sig: String,
    /// The signature of the owner key from now on, URL-safe base64: whoever
    /// made the move holds that key.
    held: String,
}

/// Where a move stands: what both its signatures cover besides what it says.
struct Place<'a> {
    household: &'a HouseholdId,
    /// The hash of the move before it; of the founding (the household's id)
    /// for the first one.
    before: &'a [u8; 32],
    /// The owner key of before.
    signer: &'a PublicKey,
}

fn part(out: &mut Vec<u8>, bytes: &[u8]) {
    let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(bytes);
}

impl Move {
    /// The bytes a signature of it covers, under `label`. The household's id
    /// is the second part, so a move counts in no other household; the label
    /// is no record's, so a move never reads as one:
    ///
    /// ```text
    /// part(label) part(household's id) part(hash of the move before)
    /// part(owner key of before) number (4 bytes, big-endian)
    /// part(first's id) part(owner key from now on)
    /// 0, or 1 part(run)
    /// ```
    fn input(&self, label: &[u8], place: &Place<'_>) -> Vec<u8> {
        let mut out = Vec::new();
        part(&mut out, label);
        part(&mut out, place.household.as_bytes());
        part(&mut out, place.before);
        part(&mut out, place.signer.as_bytes());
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

    /// Its hash, which the move after it names. The signatures are outside
    /// it: a key can sign one thing in more than one way.
    fn hash(&self, place: &Place<'_>) -> [u8; 32] {
        hushall_auth::sha256(&self.input(MOVE_LABEL, place))
    }

    /// Whether both keys signed it, at this place.
    fn signed(&self, place: &Place<'_>) -> bool {
        place
            .signer
            .verifies(&self.input(MOVE_LABEL, place), &self.sig)
            && self
                .owner
                .verifies(&self.input(HOLD_LABEL, place), &self.held)
    }

    /// Whether it says what `other` says, whatever their signatures.
    fn says(&self, other: &Self) -> bool {
        (self.n, &self.first, &self.owner, &self.run)
            == (other.n, &other.first, &other.owner, &other.run)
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
    moves: Vec<Move>,
    run: String,
    /// The hash the next move names: the last move's, or the household's id.
    tip: [u8; 32],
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
    /// A move the owner key of its time or the one it names did not sign, or
    /// out of its place.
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
        for step in parts.moves {
            root.take(step)?;
        }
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
    /// One owner key signed two different moves. The one learned first stays,
    /// and the two devices do not agree until their person types the code of
    /// now on one of them ([`crate::Household::follow`]).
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
    /// The next key was this household's before: a move names a new one.
    #[error("a move names a new key")]
    UsedKey,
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
        let id = hushall_auth::sha256(&input);
        Self {
            id: HouseholdId(id),
            tip: id,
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

    /// Every computer that is or was first, the one of now first and the
    /// founding one last. One that was first twice comes twice.
    pub fn firsts(&self) -> impl Iterator<Item = &DeviceId> {
        self.moves
            .iter()
            .rev()
            .map(|step| &step.first)
            .chain(std::iter::once(&self.founder))
    }

    /// Whether `device` is the first computer or was at any time.
    pub fn was_first(&self, device: &DeviceId) -> bool {
        self.founder == *device || self.moves.iter().any(|step| step.first == *device)
    }

    /// Whether the household ever named another first computer or made a new
    /// owner key.
    pub fn moved(&self) -> bool {
        !self.moves.is_empty()
    }

    /// How many moves the household has made.
    pub fn moves(&self) -> usize {
        self.moves.len()
    }

    /// Whether `key` was the household's owner key at any time, now too.
    fn had(&self, key: &PublicKey) -> bool {
        *key == self.founding_owner || self.moves.iter().any(|step| step.owner == *key)
    }

    /// Adds the next move, when it holds: its place is the next one after
    /// this very chain, the owner key of now signed it, it names a key the
    /// household never had and that key signed it too, neither key it names is
    /// one that nobody holds (a signature would prove nothing), and it names the time
    /// of now exactly when it leaves the first computer as it was.
    fn take(&mut self, step: Move) -> Result<(), BadRoot> {
        let stays = step.first == *self.first();
        let time_holds = match &step.run {
            Some(run) => stays && *run == self.run,
            None => !stays,
        };
        let signer = *self.owner();
        let place = Place {
            household: &self.id,
            before: &self.tip,
            signer: &signer,
        };
        let holds = usize::try_from(step.n).is_ok_and(|n| n == self.moves.len() + 1)
            && step.first.key().is_some_and(|key| key.is_sound())
            && step.owner.is_sound()
            && time_holds
            && !self.had(&step.owner)
            && step.signed(&place);
        if !holds {
            return Err(BadRoot::BadMove);
        }
        let hash = step.hash(&place);
        if !stays {
            self.run = hushall_auth::b64(&hash).chars().take(RUN_CHARS).collect();
        }
        self.tip = hash;
        self.moves.push(step);
        Ok(())
    }

    /// Whether `owner`, the key a person's recovery code is, may move this
    /// household now; why not, else.
    pub fn opens_with(&self, owner: &RecordKey) -> Result<(), NotMoved> {
        let signer = PublicKey::of(owner);
        if signer != *self.owner() {
            return Err(if self.had(&signer) {
                NotMoved::OldKey
            } else {
                NotMoved::WrongKey
            });
        }
        if self.moves.len() >= MAX_MOVES {
            return Err(NotMoved::Full);
        }
        Ok(())
    }

    /// This household once its owner named `first` the first computer and
    /// `next` the owner key from then on, in one signed step. `owner` is the
    /// key the person's recovery code is; it says nothing more after. Both
    /// keys sign, so `next` is the key itself: the caller holds the code
    /// that counts from then on, and shows it to its person first. When
    /// `first` is the first computer already, only the key changes, and its
    /// time as the first goes on.
    pub fn move_to(
        &self,
        owner: &RecordKey,
        first: &DeviceId,
        next: &RecordKey,
    ) -> Result<Self, NotMoved> {
        self.opens_with(owner)?;
        if !first.key().is_some_and(|key| key.is_sound()) {
            return Err(NotMoved::NotAKey);
        }
        let owner_next = PublicKey::of(next);
        if self.had(&owner_next) {
            return Err(NotMoved::UsedKey);
        }
        let mut step = Move {
            n: u32::try_from(self.moves.len() + 1).map_err(|_| NotMoved::Full)?,
            first: first.clone(),
            owner: owner_next,
            run: (first == self.first()).then(|| self.run.clone()),
            sig: String::new(),
            held: String::new(),
        };
        let place = Place {
            household: &self.id,
            before: &self.tip,
            signer: self.owner(),
        };
        step.sig = hushall_auth::b64(&owner.sign(&step.input(MOVE_LABEL, &place)));
        step.held = hushall_auth::b64(&next.sign(&step.input(HOLD_LABEL, &place)));
        let mut root = self.clone();
        root.take(step).map_err(|_| NotMoved::WrongKey)?;
        Ok(root)
    }

    /// The place of the first move where this root and `other` say different
    /// things, from 0: they are two branches of one household. None when one
    /// goes on from the other, or `other` is another household's.
    pub fn parts_at(&self, other: &Self) -> Option<usize> {
        if self.id != other.id {
            return None;
        }
        self.moves
            .iter()
            .zip(&other.moves)
            .position(|(mine, theirs)| !mine.says(theirs))
    }

    /// Takes in what another device says of this household. What is kept
    /// after it counts by the module's rule, whoever passed it on.
    pub fn learn(&mut self, other: &Self) -> Learned {
        if self.id != other.id {
            return Learned::Another;
        }
        if self.parts_at(other).is_some() {
            return Learned::Fork;
        }
        match self.moves.len().cmp(&other.moves.len()) {
            std::cmp::Ordering::Equal => Learned::Same,
            std::cmp::Ordering::Greater => Learned::Older,
            std::cmp::Ordering::Less => {
                *self = other.clone();
                Learned::Newer
            }
        }
    }
}

#[cfg(any(test, feature = "sim"))]
impl Root {
    /// This root with a move more that names `named` as the next owner key
    /// and is signed in its place by `holder`, as JSON, whether it holds or
    /// not: what a thief who holds `owner` can write outside
    /// [`Root::move_to`].
    pub(crate) fn forged(
        &self,
        owner: &RecordKey,
        first: &DeviceId,
        named: PublicKey,
        holder: &RecordKey,
    ) -> serde_json::Value {
        let mut step = Move {
            n: u32::try_from(self.moves.len() + 1).unwrap_or(u32::MAX),
            first: first.clone(),
            owner: named,
            run: (first == self.first()).then(|| self.run.clone()),
            sig: String::new(),
            held: String::new(),
        };
        let place = Place {
            household: &self.id,
            before: &self.tip,
            signer: &PublicKey::of(owner),
        };
        step.sig = hushall_auth::b64(&owner.sign(&step.input(MOVE_LABEL, &place)));
        step.held = hushall_auth::b64(&holder.sign(&step.input(HOLD_LABEL, &place)));
        let mut parts = Parts::from(self.clone());
        parts.moves.push(step);
        serde_json::to_value(parts).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;

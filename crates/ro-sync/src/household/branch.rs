//! Two computers that say they are first.
//!
//! One code used twice makes two moves of one number, and so two branches of
//! one group ([`hushall::Learned::Fork`]). Only a holder of a code that was the
//! current one at that number can cause it. A device follows the branch it
//! heard first and refuses the other, so it cannot tell by itself which one
//! is its person's. It keeps the other branch ([`Rivals`]) and says that there
//! are two. Its person types the code of now: that code is the owner key of
//! one branch and of no other, since a move is signed by the key it names too
//! ([`hushall::Root`]), and the device follows that one ([`choose`]). A code
//! that was replaced on the branch the device follows chooses none.
//!
//! The code only proves which branch is its owner's. It signs nothing here,
//! so a phone may ask for it too, and never becomes first.

use hushall::{Clock, Learned, Proven, PublicKey, RecordKey, Root, Signer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::first::CodeRefusal;
use super::relink::{self, AskSender, Place, Places, Turns};
use super::{apply_removals, clock_secs, id, named, HouseholdError};
use crate::sidecar::Sidecar;

/// Other branches a device keeps at most. A thief with an old code can make
/// any number; one is enough to say that there are two, and a code that owns
/// none of the kept ones is looked for at the group's computers.
pub const MAX_RIVALS: usize = 4;
/// Bytes a [`Rivals`] takes as JSON at most.
pub const MAX_RIVALS_BYTES: usize =
    MAX_RIVALS * (hushall::MAX_ROOT_BYTES + 1 + relink::MAX_WORD_BYTES + MAX_WORD_REST) + 64;
/// Bytes a `listen` record takes at most beside its value: the id in its key
/// and as its writer, the stamp, the signature and the field names.
const MAX_WORD_REST: usize = 2 * hushall::MAX_ID_CHARS + 256;

/// The other branches of the group a device heard of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rivals {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    roots: Vec<Root>,
    /// How many moves the branch followed here had when its person typed its
    /// code. A branch that parts from it before that is settled, and is not
    /// spoken of again.
    #[serde(default)]
    settled: usize,
    /// Where the first computer of each kept branch says it listens, in its own
    /// signed records. It has no place in the table while this device follows
    /// another branch; it gets one when its person chooses this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    words: Vec<Value>,
}

impl Rivals {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Notes `other`, which another device follows, when it is another branch
    /// than `held` and not settled.
    pub fn note(&mut self, held: &Root, other: &Root) {
        if held.parts_at(other).is_none_or(|at| at < self.settled) {
            return;
        }
        for kept in &mut self.roots {
            // The longer of one branch stands for it.
            if kept.learn(other) != Learned::Fork {
                return;
            }
        }
        if self.roots.len() < MAX_RIVALS {
            self.roots.push(other.clone());
        }
    }

    /// Keeps what `words` say of where the first computers of the kept branches
    /// listen, the newest of each.
    pub(crate) fn hear(&mut self, words: &[Proven]) {
        for root in &self.roots {
            let first = root.first();
            let listens = |word: &&Proven| {
                word.record().at.by == *first
                    && word.household() == root.id()
                    && Place::said_by(word).is_some()
            };
            let held = self.words_of(root);
            let newest = words.iter().filter(listens).max_by_key(|word| at(word));
            let Some(newest) = newest.filter(|word| held.iter().all(|old| at(old) < at(word)))
            else {
                continue;
            };
            let Ok(value) = serde_json::to_value(newest.record()) else {
                continue;
            };
            self.words.retain(|kept| !is_by(kept, first));
            self.words.push(value);
        }
        // One whose branch went on to another computer says nothing any more.
        let roots = &self.roots;
        self.words
            .retain(|kept| roots.iter().any(|root| is_by(kept, root.first())));
    }

    /// What is kept of where the first computer of `root` says it listens.
    pub(crate) fn words_of(&self, root: &Root) -> Vec<Proven> {
        let mut words = relink::passed_on(root, self.words.clone());
        words.retain(|word| word.record().at.by == *root.first());
        words
    }

    /// The person typed the code of `held`: every branch known to part from it
    /// is settled.
    pub fn settle(&mut self, held: &Root) {
        self.roots.clear();
        self.words.clear();
        self.settled = held.moves();
    }

    /// The branches that are not `held`'s, the one heard first first.
    pub fn against<'a>(&'a self, held: &'a Root) -> impl Iterator<Item = &'a Root> {
        self.roots
            .iter()
            .filter(|root| held.parts_at(root).is_some_and(|at| at >= self.settled))
    }

    pub(crate) fn read(sidecar: &Sidecar) -> Self {
        sidecar
            .rivals()
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(crate) fn keep(&self, sidecar: &Sidecar) -> Result<(), HouseholdError> {
        let text = serde_json::to_string(self).map_err(|_| HouseholdError::Unreadable)?;
        Ok(sidecar.set_rivals(&text)?)
    }
}

/// When `word` was said, by its writer's stamp.
fn at(word: &Proven) -> (u64, u32) {
    let at = &word.record().at;
    (at.wall_ms, at.n)
}

/// Whether the kept record `value` names `writer` as its writer.
fn is_by(value: &Value, writer: &hushall::DeviceId) -> bool {
    value["at"]["by"].as_str() == Some(writer.as_str())
}

/// Notes on this computer that another device follows `other`.
pub fn note(sidecar: &Sidecar, other: &Root) -> Result<(), HouseholdError> {
    heard(sidecar, other, &[])
}

/// [`note`], with what the same answer said of the first computers of `other`.
pub(crate) fn heard(
    sidecar: &Sidecar,
    other: &Root,
    words: &[Proven],
) -> Result<(), HouseholdError> {
    let Some(held) = sidecar.household_root()? else {
        return Ok(());
    };
    let before = Rivals::read(sidecar);
    let mut now = before.clone();
    now.note(&held, other);
    now.hear(words);
    if now != before {
        now.keep(sidecar)?;
    }
    Ok(())
}

/// Whether `root`'s owner key now is the key a code is.
pub(crate) fn owns(key: &RecordKey, root: &Root) -> bool {
    PublicKey::of(key) == *root.owner()
}

/// The two computers that say they are first, by the names they show here:
/// the one this device follows, and another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub followed: Option<String>,
    pub other: Option<String>,
    /// Whether this computer gave that name ([`named`]), as it does its own.
    /// Never on a phone.
    pub followed_vouched: bool,
    pub other_vouched: bool,
}

/// Whether this computer heard of two computers that say they are first.
pub fn split(sidecar: &Sidecar) -> Result<Option<Split>, HouseholdError> {
    let rivals = Rivals::read(sidecar);
    if rivals.is_empty() {
        return Ok(None);
    }
    let household = super::read(sidecar)?;
    let Some(held) = household.trust().root.clone() else {
        return Ok(None);
    };
    let Some(other) = rivals.against(&held).next() else {
        return Ok(None);
    };
    let own = id(&sidecar.member_id()?)?;
    let places = Places::stored(sidecar);
    let name = |root: &Root| match named(sidecar, &household, &own, root.first()) {
        (Some(name), vouched) => (Some(name), vouched),
        (None, _) => (places.name_of(root.first()), false),
    };
    let ((followed, followed_vouched), (other, other_vouched)) = (name(&held), name(other));
    Ok(Some(Split {
        followed,
        other,
        followed_vouched,
        other_vouched,
    }))
}

/// What typing a code on a device that heard of two first computers did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The code owns the branch this device follows: it goes on as it was.
    Kept,
    /// [`Self::Kept`], and this device has no link to that branch's first
    /// computer yet: the caller has it look at once. The look goes on round the
    /// ring where the last one stopped, so typing often loses no ground.
    Looking,
    /// The code owns the other branch: this device follows that one now, and
    /// looks for its first computer.
    Switched,
    /// The code owns no branch this device heard of or could find.
    Refused(CodeRefusal),
}

/// This computer's person types the code of now to say which of two first
/// computers is theirs. A branch that is not kept here is looked for at the
/// group's computers (`send`). `turns`: [`Turns::of`] this computer.
pub fn choose(
    sidecar: &Sidecar,
    typed: &str,
    turns: &mut Turns<'_>,
    clock: &dyn Clock,
    send: &mut AskSender<'_>,
) -> Result<Chosen, HouseholdError> {
    let key = match hushall::key_of_code(typed) {
        Ok(key) => key,
        Err(error) => return Ok(Chosen::Refused(CodeRefusal::Typed(error))),
    };
    let household = super::read(sidecar)?;
    let Some(held) = household.trust().root.clone() else {
        return Ok(Chosen::Refused(CodeRefusal::NoGroup));
    };
    if replaced(&key, &held) {
        return Ok(Chosen::Refused(CodeRefusal::Replaced));
    }
    // Asked with no gate held: a slow answer holds up nothing.
    let signer = Signer::of(sidecar.record_key()?);
    let places = Places::read(sidecar);
    let found = known(&key, &held, &Rivals::read(sidecar), &places, || {
        relink::find(&household, &signer, &places, &key, turns, clock, send)
    });
    let _alone = super::first::alone(sidecar);
    let mut household = super::read(sidecar)?;
    // The group may have changed while it was asked.
    let Some(held) = household.trust().root.clone() else {
        return Ok(Chosen::Refused(CodeRefusal::NoGroup));
    };
    let Some((root, words)) = found else {
        return Ok(Chosen::Refused(refused(&key, &held)));
    };
    let own = id(&sidecar.member_id()?)?;
    // Its person said whose branch it is: what is kept of where its first
    // computers listen follows it.
    let settle = |rivals: &mut Rivals| {
        rivals.settle(&root);
        rivals.keep(sidecar)?;
        Places::typed(sidecar, (&held, &root), &words, &own, clock_secs(clock))?;
        Ok::<_, HouseholdError>(())
    };
    let mut rivals = Rivals::read(sidecar);
    let chosen = compared(&held, &root);
    match chosen {
        Chosen::Switched => {
            let merged = household.follow(&root);
            sidecar.atomically(|| {
                sidecar.take_household(Some(&root), &merged.kept, &merged.dropped)?;
                apply_removals(sidecar, &household)?;
                settle(&mut rivals)
            })?;
        }
        Chosen::Kept => sidecar.atomically(|| settle(&mut rivals))?,
        Chosen::Looking | Chosen::Refused(_) => {}
    }
    let looks = chosen == Chosen::Kept && relink::looks_for_first(sidecar).unwrap_or(false);
    Ok(if looks { Chosen::Looking } else { chosen })
}

/// What a code that owns `root` does on a device that follows `held`.
pub(crate) fn compared(held: &Root, root: &Root) -> Chosen {
    match held.clone().learn(root) {
        Learned::Same => Chosen::Kept,
        Learned::Fork | Learned::Newer => Chosen::Switched,
        // The group moved on while it was asked.
        Learned::Older => Chosen::Refused(CodeRefusal::Replaced),
        Learned::Another => Chosen::Refused(CodeRefusal::Wrong),
    }
}

/// The branch `key` owns, of the one followed and the others kept.
pub(crate) fn owned(key: &RecordKey, held: &Root, rivals: &Rivals) -> Option<Root> {
    std::iter::once(held)
        .chain(rivals.against(held))
        .find(|root| owns(key, root))
        .cloned()
}

/// A branch, and what is known of where its first computers listen.
pub(crate) type Found = (Root, Vec<Proven>);

/// [`owned`], with what is kept of where its first computer listens. When there
/// is no such branch here, or nothing says where that computer is, the group's
/// computers are asked (`find`).
pub(crate) fn known(
    key: &RecordKey,
    held: &Root,
    rivals: &Rivals,
    places: &Places,
    find: impl FnOnce() -> Option<Found>,
) -> Option<Found> {
    let Some(root) = owned(key, held, rivals) else {
        return find();
    };
    let words = rivals.words_of(&root);
    let placed = root == *held || places.0.contains_key(root.first().as_str());
    if placed || !words.is_empty() {
        return Some((root, words));
    }
    find().or(Some((root, words)))
}

/// Whether `key` was the code of the branch followed here until a newer one
/// took its place. Whoever has a used code can make a branch that it owns, so
/// it says nothing of which one is its person's.
pub(crate) fn replaced(key: &RecordKey, held: &Root) -> bool {
    held.opens_with(key) == Err(hushall::NotMoved::OldKey)
}

/// Why a code that owns no known branch does nothing.
pub(crate) fn refused(key: &RecordKey, held: &Root) -> CodeRefusal {
    if replaced(key, held) {
        CodeRefusal::Replaced
    } else {
        CodeRefusal::Wrong
    }
}

#[cfg(test)]
mod tests;

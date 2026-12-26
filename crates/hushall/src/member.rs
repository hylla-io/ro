//! One device's part in the household: its copy of the record, its clock,
//! and the exchange that keeps copies alike.
//!
//! An exchange is one call. The caller sends what it has seen and the records
//! it thinks the other lacks; the other merges them and answers with what
//! it has seen and the records the caller lacks. Either side may be cut off
//! at any point: a lost answer only means the records go again next time,
//! and merging a record twice changes nothing.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Clock, DeviceField, DeviceId, Digests, Hlc, Holds, Household, Key, Learned, Merged, Part,
    Record, Refused, Root, Seen, Transport, TransportError, MAX_LEDGER_BYTES, MAX_MEMBERS,
    MAX_ROOT_BYTES, MAX_VALUE_BYTES,
};

/// The path an exchange is sent to.
pub const EXCHANGE_PATH: &str = "/v1/household";
/// How far ahead of this device's wall clock a record's stamp may be. A
/// record further ahead waits until this clock catches up, so a device with
/// a clock set far ahead cannot make its edits win for days. The same
/// window a signed request is allowed.
pub const MAX_AHEAD_MS: u64 = 120_000;
/// Records one exchange message carries at most.
pub const MAX_PAGE_RECORDS: usize = 4096;
/// Bytes of records, as JSON, one exchange message carries at most (one
/// record more when a single record is larger).
pub const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
/// Bytes one exchange message takes at most, whatever any device wrote:
/// who is first ([`MAX_ROOT_BYTES`]), who belongs ([`MAX_LEDGER_BYTES`]), a page of data ([`MAX_PAGE_BYTES`],
/// one record more), and `seen`, digests and holds for at most
/// [`MAX_MEMBERS`] writers that stand.
pub const MAX_MESSAGE_BYTES: usize = MAX_PAGE_BYTES
    + MAX_ROOT_BYTES
    + MAX_LEDGER_BYTES
    + 2 * MAX_VALUE_BYTES
    + MAX_MEMBERS * 512
    + crate::MAX_HOLDS * 24
    + 64 * 1024;

/// Bytes a [`Peer`] takes at most as JSON, whatever the other side sent:
/// a message past these bounds is not read ([`ExchangeError::Unreadable`]).
/// Each record id it lists takes 19 (16 characters, two quotes, a comma);
/// for each of [`MAX_MEMBERS`] writers, its id three times, a stamp and a
/// digest take less than 512; the two parts and the field names, less than
/// 1024.
pub const MAX_PEER_BYTES: usize = crate::MAX_HOLDS * 19 + MAX_MEMBERS * 512 + 1024;

/// One side of an exchange as it travels.
#[derive(Debug, Serialize, Deserialize)]
struct Message {
    /// Who is the first computer, whole, in every message: the records are
    /// read under it. It proves itself, so it counts whoever passes it on.
    /// None from a device that has not learned its household yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    charter: Option<Root>,
    seen: Seen,
    /// Each writer's digest of the records kept, so the other side sends
    /// again what `seen` alone would skip. Absent from builds before it;
    /// without it only `seen` counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digests: Option<Digests>,
    /// For each writer whose records differ from what the other side was
    /// last known to keep, which of them this side holds, so it is sent
    /// only what it lacks. Absent from builds before it, and when nothing
    /// differs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holds: Option<Holds>,
    /// The part of who belongs this side keeps
    /// ([`Household::ledger_digest`]): the other side sends who belongs,
    /// whole, only when its own differs. Absent from builds before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ledger: Option<Part>,
    /// The part of gone devices' names this side keeps
    /// ([`Household::names_digest`]): the other side sends them alone when
    /// its own differ. Absent from builds before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    names: Option<Part>,
    /// Each record on its own, so one record this build cannot read does
    /// not lose the others.
    records: Vec<Value>,
}

/// One side's message, read.
struct Read {
    charter: Option<Root>,
    seen: Seen,
    digests: Option<Digests>,
    holds: Option<Holds>,
    ledger: Option<Part>,
    names: Option<Part>,
    records: Vec<Record>,
    unreadable: usize,
}

/// What another device was last known to keep: what it said it had seen,
/// its digests and the records it said it held. An application that makes
/// a new [`Member`] for each exchange keeps this between them
/// ([`Member::peer`], [`Member::knowing`]), so an offer starts from what
/// the other side has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// What it said it had seen.
    pub seen: Seen,
    /// Its digests, when it sent them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digests: Option<Digests>,
    /// What it said it held, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
    /// The part of who belongs it said it keeps, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger: Option<Part>,
    /// The part of gone devices' names it said it keeps, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<Part>,
}

impl Message {
    fn new(household: &Household, records: &[Record], holds: Option<Holds>) -> Self {
        Self {
            charter: household.trust().root.clone(),
            seen: household.seen(),
            digests: Some(household.digests()),
            holds,
            ledger: Some(household.ledger_digest()),
            names: Some(household.names_digest()),
            records: records
                .iter()
                .filter_map(|record| serde_json::to_value(record).ok())
                .collect(),
        }
    }

    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    fn decode(body: &[u8]) -> Result<Read, ExchangeError> {
        let message: Message =
            serde_json::from_slice(body).map_err(|_| ExchangeError::Unreadable)?;
        // No honest device lists more: refused before any of it is worked on.
        let within = message.seen.0.len() <= MAX_MEMBERS
            && message.digests.as_ref().is_none_or(Digests::within_bounds)
            && message.holds.as_ref().is_none_or(Holds::within_bounds)
            && message.ledger.as_ref().is_none_or(Part::within_bounds)
            && message.names.as_ref().is_none_or(Part::within_bounds);
        if !within {
            return Err(ExchangeError::Unreadable);
        }
        let total = message.records.len();
        let records: Vec<Record> = message
            .records
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect();
        let unreadable = total - records.len();
        Ok(Read {
            charter: message.charter,
            seen: message.seen,
            digests: message.digests,
            holds: message.holds,
            ledger: message.ledger,
            names: message.names,
            records,
            unreadable,
        })
    }
}

/// Why an exchange did not happen.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExchangeError {
    /// The other device is this one.
    #[error("a device does not exchange with itself")]
    Itself,
    /// The other device was removed from the household.
    #[error("that device was removed")]
    Removed,
    /// The message could not be read.
    #[error("the message could not be read")]
    Unreadable,
    /// The other device is in another household. Nothing it sent is kept.
    #[error("that device is in another household")]
    Another,
    /// One owner key signed two different moves, and the other device follows
    /// the one this device does not ([`Learned::Fork`]): its root, which
    /// proves itself. Nothing else it sent is kept.
    #[error("that device follows another recovery code")]
    Fork(Box<Root>),
    /// The call failed.
    #[error(transparent)]
    Transport(#[from] TransportError),
}

/// What one exchange brought.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exchanged {
    /// Records sent.
    pub sent: usize,
    /// Records new here: save them.
    pub kept: Vec<Record>,
    /// Records refused, with why.
    pub refused: Vec<(Record, Refused)>,
    /// Records stamped too far ahead of this clock; they come again later.
    pub held_back: usize,
    /// Records this build could not read.
    pub unreadable: usize,
    /// Records that wait for their writer's admission.
    pub waiting: usize,
    /// Records kept before that are no longer kept: forget them.
    pub dropped: Vec<(Key, DeviceId)>,
    /// Who is the first computer now, when this device learned it here:
    /// save it, before the records.
    pub root: Option<Root>,
}

/// What one exchange sends, from [`Member::offer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The bytes to send.
    pub body: Vec<u8>,
    /// How many records they carry.
    pub records: usize,
}

/// One device's part in the household.
#[derive(Clone, Debug)]
pub struct Member {
    me: DeviceId,
    household: Household,
    hlc: Hlc,
    /// What each other device said it had seen and kept, last time.
    peers: BTreeMap<DeviceId, Peer>,
}

impl Member {
    /// `me`, with the household as kept.
    pub fn new(me: DeviceId, household: Household) -> Self {
        let hlc = Hlc::after(household.records().map(|record| &record.at));
        Self {
            me,
            household,
            hlc,
            peers: BTreeMap::new(),
        }
    }

    /// This device.
    pub fn me(&self) -> &DeviceId {
        &self.me
    }

    /// This device's copy of the household.
    pub fn household(&self) -> &Household {
        &self.household
    }

    /// What `peer` was last known to keep, to keep for the next exchange.
    pub fn peer(&self, peer: &DeviceId) -> Option<&Peer> {
        self.peers.get(peer)
    }

    /// This member, knowing what `peer` was last known to keep.
    pub fn knowing(mut self, peer: DeviceId, known: Peer) -> Self {
        self.peers.insert(peer, known);
        self
    }

    /// Makes an edit now. Returns the record to save.
    pub fn edit(&mut self, clock: &dyn Clock, key: Key, value: Value) -> Result<Record, Refused> {
        self.household
            .write(&self.me, &mut self.hlc, clock.wall_ms(), key, value)
    }

    /// Makes this computer the household's first one under `root`, which
    /// its person's recovery code made ([`Root::move_to`]): admits itself as
    /// `kind` and each of `keep` (a device and its kind), and removes each
    /// of `out`, all in one step, so what the kept devices wrote stays.
    /// Nothing the first computer before it wrote counts from then on.
    /// Returns what to save, the root first.
    pub fn become_first(
        &mut self,
        clock: &dyn Clock,
        root: &Root,
        kind: &str,
        keep: &[(DeviceId, String)],
        out: &[DeviceId],
    ) -> Result<Exchanged, Refused> {
        let trust = self.household.trust();
        let signer = trust
            .signer
            .clone()
            .filter(|signer| *signer.id() == self.me && root.first() == &self.me)
            .ok_or(Refused::NotYours)?;
        let label = trust.label;
        if keep.len() > crate::MAX_ADMITTED {
            return Err(Refused::Full);
        }
        let run = (!root.run().is_empty()).then(|| root.run().to_owned());
        let mut records = Vec::new();
        let mut write = |device: &DeviceId, field, value| {
            let at = self.hlc.stamp(clock.wall_ms(), &self.me);
            let key = Key::Device(device.clone(), field);
            records.push(signer.sign(label, root.id(), key, value, at));
        };
        let itself = [(self.me.clone(), kind.to_owned())];
        for (device, kind) in itself.iter().chain(keep) {
            let admit = crate::Admit {
                kind: kind.clone(),
                run: run.clone(),
            };
            let value = serde_json::to_value(admit).map_err(|_| Refused::Shape)?;
            write(device, DeviceField::Joined, value);
        }
        for device in out {
            let value = match &run {
                Some(run) => serde_json::json!({ "run": run }),
                None => Value::Bool(true),
            };
            write(device, DeviceField::Removed, value);
        }
        let mut done = Exchanged::default();
        self.merge(Some(root), records, &mut done);
        Ok(done)
    }

    /// Takes in who is first and the records that came with it.
    fn merge(&mut self, root: Option<&Root>, records: Vec<Record>, done: &mut Exchanged) {
        let (learned, merged) = match root {
            Some(root) => self.household.learn(root, records),
            None => (Learned::Same, self.household.merge(records)),
        };
        if learned == Learned::Newer {
            done.root = self.household.trust().root.clone();
        }
        let Merged {
            kept,
            refused,
            waiting,
            dropped,
        } = merged;
        for record in &kept {
            self.hlc.observe(&record.at);
        }
        done.kept.extend(kept);
        done.refused.extend(refused);
        done.waiting += waiting;
        done.dropped.extend(dropped);
    }

    /// Refuses a message from a device in another household, or one that
    /// follows another recovery code, before any of it is used. A device
    /// that has not learned its household takes none's word here: its
    /// application decides whom to believe ([`Household::learn`]).
    fn agrees(&self, charter: Option<&Root>) -> Result<(), ExchangeError> {
        let (Some(held), Some(theirs)) = (&self.household.trust().root, charter) else {
            return Ok(());
        };
        match held.clone().learn(theirs) {
            Learned::Another => Err(ExchangeError::Another),
            Learned::Fork => Err(ExchangeError::Fork(Box::new(theirs.clone()))),
            Learned::Same | Learned::Newer | Learned::Older => Ok(()),
        }
    }

    /// Merges records, holding back those stamped too far ahead of this
    /// clock: they come again with a later exchange. Nothing else here
    /// depends on the clock or on what this copy held before.
    fn take_in(
        &mut self,
        clock: &dyn Clock,
        charter: Option<&Root>,
        records: Vec<Record>,
        done: &mut Exchanged,
    ) {
        let charter = charter.filter(|_| self.household.trust().root.is_some());
        let limit = clock.wall_ms().saturating_add(MAX_AHEAD_MS);
        let mut now = Vec::new();
        for record in records {
            if record.at.wall_ms > limit {
                done.held_back += 1;
            } else {
                now.push(record);
            }
        }
        self.merge(charter, now, done);
    }

    /// One exchange with `peer` over `net`.
    pub fn exchange(
        &mut self,
        net: &dyn Transport,
        clock: &dyn Clock,
        peer: &DeviceId,
        timeout: Duration,
    ) -> Result<Exchanged, ExchangeError> {
        let offer = self.offer(peer)?;
        let answer = net.call(peer, EXCHANGE_PATH, &offer.body, timeout)?;
        self.take_answer(clock, peer, &offer, &answer)
    }

    /// The first half of [`Member::exchange`]: what to send `peer`. Send
    /// [`Offer::body`] to [`EXCHANGE_PATH`] on `peer`, then hand the answer
    /// to [`Member::take_answer`]. Split this way, an application that
    /// shares its member between threads holds no lock while the network
    /// works; edits and answers made in between are kept.
    pub fn offer(&self, peer: &DeviceId) -> Result<Offer, ExchangeError> {
        if *peer == self.me {
            return Err(ExchangeError::Itself);
        }
        if self.household.is_removed(peer) {
            return Err(ExchangeError::Removed);
        }
        let known = self.peers.get(peer).cloned().unwrap_or_default();
        let offer = self.household.page_with(
            &known.seen,
            known.digests.as_ref(),
            known.ledger.as_ref(),
            known.names.as_ref(),
            known.holds.as_ref(),
            (MAX_PAGE_RECORDS, MAX_PAGE_BYTES),
        );
        let holds = self.household.holds_for(known.digests.as_ref());
        Ok(Offer {
            body: Message::new(&self.household, &offer, holds).encode(),
            records: offer.len(),
        })
    }

    /// The second half of [`Member::exchange`]: takes in `peer`'s answer
    /// to `offer`.
    pub fn take_answer(
        &mut self,
        clock: &dyn Clock,
        peer: &DeviceId,
        offer: &Offer,
        answer: &[u8],
    ) -> Result<Exchanged, ExchangeError> {
        let read = Message::decode(answer)?;
        self.agrees(read.charter.as_ref())?;
        let mut done = Exchanged {
            sent: offer.records,
            unreadable: read.unreadable,
            ..Exchanged::default()
        };
        self.take_in(clock, read.charter.as_ref(), read.records, &mut done);
        self.peers.insert(
            peer.clone(),
            Peer {
                seen: read.seen,
                digests: read.digests,
                holds: read.holds,
                ledger: read.ledger,
                names: read.names,
            },
        );
        Ok(done)
    }

    /// Answers an exchange `from` sent. `from` is who the transport proved
    /// sent it.
    pub fn answer(
        &mut self,
        clock: &dyn Clock,
        from: &DeviceId,
        body: &[u8],
    ) -> Result<(Vec<u8>, Exchanged), ExchangeError> {
        if self.household.is_removed(from) {
            return Err(ExchangeError::Removed);
        }
        let read = Message::decode(body)?;
        self.agrees(read.charter.as_ref())?;
        let mut done = Exchanged {
            unreadable: read.unreadable,
            ..Exchanged::default()
        };
        self.take_in(clock, read.charter.as_ref(), read.records, &mut done);
        let reply = self.household.page_with(
            &read.seen,
            read.digests.as_ref(),
            read.ledger.as_ref(),
            read.names.as_ref(),
            read.holds.as_ref(),
            (MAX_PAGE_RECORDS, MAX_PAGE_BYTES),
        );
        done.sent = reply.len();
        let holds = self.household.holds_for(read.digests.as_ref());
        // What it said it had seen, not what this answer brings it: an
        // answer can be lost on the way.
        self.peers.insert(
            from.clone(),
            Peer {
                seen: read.seen,
                digests: read.digests,
                holds: read.holds,
                ledger: read.ledger,
                names: read.names,
            },
        );
        Ok((Message::new(&self.household, &reply, holds).encode(), done))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use serde_json::json;

    use super::*;
    use crate::rng::Rng;
    use crate::testkit::{at, id, Kit};
    use crate::{DeviceField, Thing};
    use crate::{Household, Peer};

    struct Fixed(Cell<u64>);

    impl Clock for Fixed {
        fn wall_ms(&self) -> u64 {
            self.0.get()
        }
        fn mono(&self) -> Duration {
            Duration::ZERO
        }
    }

    /// A transport straight into another member, in the same thread.
    struct Direct<'a> {
        me: DeviceId,
        other: &'a RefCell<Member>,
        clock: &'a Fixed,
        lose_answer: bool,
    }

    impl Transport for Direct<'_> {
        fn call(
            &self,
            _: &DeviceId,
            path: &str,
            body: &[u8],
            _: Duration,
        ) -> Result<Vec<u8>, TransportError> {
            assert_eq!(path, EXCHANGE_PATH);
            let (answer, _) = self
                .other
                .borrow_mut()
                .answer(self.clock, &self.me, body)
                .map_err(|e| TransportError::Refused(e.to_string()))?;
            if self.lose_answer {
                return Err(TransportError::TimedOut);
            }
            Ok(answer)
        }
    }

    fn kit() -> Kit {
        Kit::new("studio")
    }

    fn member(me: &str) -> Member {
        Member::new(id(me), kit().household(me))
    }

    /// Studio, the first computer, with itself and Air admitted, at
    /// `clock`.
    fn founded(clock: &Fixed) -> Member {
        let mut studio = member("studio");
        for device in ["studio", "air"] {
            studio
                .edit(
                    clock,
                    Key::Device(id(device), DeviceField::Joined),
                    json!({"kind": "mac"}),
                )
                .unwrap();
        }
        studio
    }

    #[test]
    fn two_members_end_alike_and_a_lost_answer_costs_only_a_repeat() {
        let clock = Fixed(Cell::new(1_000_000));
        let (studio, air) = (id("studio"), id("air"));
        let mut a = founded(&clock);
        let b = RefCell::new(member("air"));
        let work = Thing::new("room.agent", "work").unwrap();
        a.edit(&clock, Key::Runner(work.clone()), json!(studio.as_str()))
            .unwrap();
        b.borrow_mut()
            .edit(
                &clock,
                Key::Device(air.clone(), DeviceField::Name),
                json!("Air"),
            )
            .unwrap();
        let lossy = Direct {
            me: studio.clone(),
            other: &b,
            clock: &clock,
            lose_answer: true,
        };
        assert_eq!(
            a.exchange(&lossy, &clock, &air, Duration::from_secs(1)),
            Err(ExchangeError::Transport(TransportError::TimedOut))
        );
        // Air has Studio's three records, and its own name, which counts now
        // that its admission came.
        assert_eq!(b.borrow().household().records().count(), 4);
        let net = Direct {
            lose_answer: false,
            ..lossy
        };
        let done = a
            .exchange(&net, &clock, &air, Duration::from_secs(1))
            .unwrap();
        assert_eq!((done.sent, done.kept.len()), (3, 1));
        assert_eq!(a.household(), b.borrow().household());
        assert_eq!(
            a.household().device(&air).unwrap().name.as_deref(),
            Some("Air")
        );
        // Nothing new: nothing goes, either way.
        let again = a
            .exchange(&net, &clock, &air, Duration::from_secs(1))
            .unwrap();
        assert_eq!((again.sent, again.kept.len()), (0, 0));
        assert_eq!(
            a.exchange(&net, &clock, &studio, Duration::from_secs(1)),
            Err(ExchangeError::Itself)
        );
    }

    #[test]
    fn an_exchange_split_in_two_keeps_what_came_in_between() {
        let clock = Fixed(Cell::new(1_000_000));
        let (studio, air) = (id("studio"), id("air"));
        let mut a = founded(&clock);
        let mut b = Member::new(
            air.clone(),
            kit().with("air", a.household().records().cloned()),
        );
        b.edit(
            &clock,
            Key::Device(air.clone(), DeviceField::Name),
            json!("Air"),
        )
        .unwrap();
        let offer = a.offer(&air).unwrap();
        assert_eq!(offer.records, 2, "who belongs, whole, to a peer not known");
        // While the call is out, Studio makes another edit.
        clock.0.set(1_000_001);
        a.edit(
            &clock,
            Key::Device(studio.clone(), DeviceField::Name),
            json!("Studio"),
        )
        .unwrap();
        let (answer, _) = b.answer(&clock, &studio, &offer.body).unwrap();
        let done = a.take_answer(&clock, &air, &offer, &answer).unwrap();
        assert_eq!(done.kept.len(), 1);
        assert_eq!(
            a.household().records().count(),
            4,
            "the edit in between stays"
        );
        assert_eq!(a.offer(&studio), Err(ExchangeError::Itself));
        // The next offer carries only the edit Air has not seen.
        assert_eq!(a.offer(&air).unwrap().records, 1);
    }

    #[test]
    fn a_record_stamped_far_ahead_waits_for_this_clock() {
        let clock = Fixed(Cell::new(1_000_000));
        let ahead = Fixed(Cell::new(1_000_000 + MAX_AHEAD_MS + 1));
        let (studio, air) = (id("studio"), id("air"));
        let a = RefCell::new(founded(&clock));
        let mut b = Member::new(
            air.clone(),
            kit().with("air", a.borrow().household().records().cloned()),
        );
        b.edit(&ahead, Key::Usual.own(&air), json!([air.as_str()]))
            .unwrap();
        let net = Direct {
            me: air.clone(),
            other: &a,
            clock: &clock,
            lose_answer: false,
        };
        b.exchange(&net, &ahead, &studio, Duration::from_secs(1))
            .unwrap();
        assert!(a.borrow().household().usual(&air).is_empty(), "held back");
        clock.0.set(1_000_000 + 2);
        b.exchange(&net, &ahead, &studio, Duration::from_secs(1))
            .unwrap();
        assert_eq!(
            a.borrow().household().usual(&air),
            std::slice::from_ref(&air)
        );
    }

    /// Two copies that got the same records in other orders end alike
    /// after full exchanges; a removal stamped long before its writer's
    /// newest record counts the same everywhere.
    #[test]
    fn copies_that_got_records_in_other_orders_end_alike() {
        let clock = Fixed(Cell::new(10_000_000));
        let k = kit();
        let base = |me: &str| {
            let mut member = Member::new(id(me), kit().household(me));
            let body = json!({"seen": {}, "records": [
                k.founding(1_000),
                k.admit("air", "mac", at(2_000, 0, "studio")),
                k.admit("phone", "iphone", at(3_000, 0, "studio")),
            ]})
            .to_string()
            .into_bytes();
            member.answer(&clock, &id("studio"), &body).unwrap();
            member
        };
        let late = k.signed(
            Key::Device(id("studio"), DeviceField::Name),
            json!("Studio"),
            at(9_000_000, 0, "studio"),
        );
        let early = k.remove("phone", at(9_000_000 - 2 * MAX_AHEAD_MS, 0, "studio"));
        let body = |records: Vec<Record>| {
            json!({"seen": {}, "records": records})
                .to_string()
                .into_bytes()
        };
        let studio = RefCell::new(base("studio"));
        let mut air = base("air");
        studio
            .borrow_mut()
            .answer(&clock, &id("studio"), &body(vec![late.clone()]))
            .unwrap();
        studio
            .borrow_mut()
            .answer(&clock, &id("studio"), &body(vec![early.clone()]))
            .unwrap();
        air.answer(&clock, &id("studio"), &body(vec![early]))
            .unwrap();
        air.answer(&clock, &id("studio"), &body(vec![late]))
            .unwrap();
        let net = Direct {
            me: id("air"),
            other: &studio,
            clock: &clock,
            lose_answer: false,
        };
        for _ in 0..3 {
            let done = air
                .exchange(&net, &clock, &id("studio"), Duration::from_secs(1))
                .unwrap();
            assert!(done.refused.is_empty(), "{:?}", done.refused);
        }
        assert!(air.household().is_removed(&id("phone")));
        assert!(studio.borrow().household().is_removed(&id("phone")));
        assert_eq!(air.household(), studio.borrow().household());
    }

    #[test]
    fn a_removed_device_gets_no_exchange() {
        let clock = Fixed(Cell::new(1_000_000));
        let (studio, air) = (id("studio"), id("air"));
        let mut a = founded(&clock);
        a.edit(
            &clock,
            Key::Device(air.clone(), DeviceField::Removed),
            json!(true),
        )
        .unwrap();
        assert_eq!(
            a.answer(&clock, &air, b"{}").map(|_| ()),
            Err(ExchangeError::Removed)
        );
        let b = RefCell::new(member("air"));
        let net = Direct {
            me: studio,
            other: &b,
            clock: &clock,
            lose_answer: false,
        };
        assert_eq!(
            a.exchange(&net, &clock, &air, Duration::from_secs(1)),
            Err(ExchangeError::Removed)
        );
    }

    #[test]
    fn unreadable_records_are_counted_and_the_rest_kept() {
        let clock = Fixed(Cell::new(1_000_000));
        let mut a = founded(&clock);
        let k = kit();
        let good = k.signed(
            Key::Usual.own(&id("air")),
            json!([]),
            at(1_000_000, 5, "air"),
        );
        let later = k.signed(
            Key::Other("later/thing".into()).own(&id("air")),
            json!({"new": 1}),
            at(1_000_000, 6, "air"),
        );
        let body = json!({
            "seen": {},
            "records": [
                good,
                {"key": "", "value": 1, "at": {"wall_ms": 5, "n": 0, "by": "air"}},
                {"key": "usual"},
                later
            ]
        });
        let (_, done) = a
            .answer(&clock, &id("air"), body.to_string().as_bytes())
            .unwrap();
        assert_eq!((done.kept.len(), done.unreadable), (2, 2));
        assert_eq!(
            a.answer(&clock, &id("air"), b"not json").map(|_| ()),
            Err(ExchangeError::Unreadable)
        );
    }

    /// A record stamped back in time (here one Air wrote after its newer
    /// name) reaches a copy that saw the newer one already, whichever side
    /// calls.
    #[test]
    fn a_record_stamped_back_in_time_still_reaches_every_copy() {
        let clock = Fixed(Cell::new(10_000_000));
        let k = kit();
        let base = vec![
            k.founding(1),
            k.admit("air", "mac", at(2, 0, "studio")),
            k.admit("keeper", "mac", at(3, 0, "studio")),
            k.signed(
                Key::Device(id("air"), DeviceField::Name),
                json!("Air"),
                at(100, 0, "air"),
            ),
        ];
        let backdated = k.signed(
            Key::Usual.own(&id("air")),
            json!([id("air").as_str()]),
            at(50, 0, "air"),
        );
        for root_calls in [true, false] {
            let root = RefCell::new(Member::new(id("studio"), k.with("studio", base.clone())));
            let keeper = RefCell::new(Member::new(
                id("keeper"),
                k.with("keeper", base.iter().cloned().chain([backdated.clone()])),
            ));
            let (caller, callee, me, peer) = if root_calls {
                (&root, &keeper, id("studio"), id("keeper"))
            } else {
                (&keeper, &root, id("keeper"), id("studio"))
            };
            let net = Direct {
                me,
                other: callee,
                clock: &clock,
                lose_answer: false,
            };
            for _ in 0..5 {
                caller
                    .borrow_mut()
                    .exchange(&net, &clock, &peer, Duration::from_secs(1))
                    .unwrap();
            }
            assert!(
                root.borrow().household().holds(&backdated),
                "root calls: {root_calls}"
            );
            assert_eq!(root.borrow().household(), keeper.borrow().household());
        }
    }

    /// An honest record that waited in memory was let go in a flood of
    /// records from keys no one admitted, and its writer's next record
    /// moved `seen` past it. The copy that kept it sends it again.
    #[test]
    fn a_record_let_go_while_it_waited_comes_again() {
        let clock = Fixed(Cell::new(10_000_000));
        let k = kit();
        let admission = k.admit("w", "mac", at(2, 0, "studio"));
        let honest = k.signed(
            Key::Usual.own(&id("w")),
            json!([id("w").as_str()]),
            at(500, 0, "w"),
        );
        let later = k.signed(
            Key::Device(id("w"), DeviceField::Name),
            json!("W"),
            at(600, 0, "w"),
        );
        let all = vec![
            k.founding(1),
            admission.clone(),
            honest.clone(),
            later.clone(),
        ];
        let mut lossy = k.with("studio", [k.founding(1)]);
        lossy.merge([honest.clone()]);
        let flood: Vec<Record> = (0..4200u64)
            .map(|n| {
                let ghost = format!("ghost{}", n % 200);
                k.signed(
                    Key::Other(format!("junk/{n}")).own(&id(&ghost)),
                    json!(n),
                    at(1_000 + n, 0, &ghost),
                )
            })
            .collect();
        lossy.merge(flood);
        lossy.merge([admission, later]);
        assert!(!lossy.holds(&honest), "let go in the flood");
        assert_eq!(lossy.seen().0.get(&id("w")).map(|s| s.wall_ms), Some(600));
        let keeper = RefCell::new(Member::new(id("keeper"), k.with("keeper", all)));
        let mut root = Member::new(id("studio"), lossy);
        let net = Direct {
            me: id("studio"),
            other: &keeper,
            clock: &clock,
            lose_answer: false,
        };
        for _ in 0..3 {
            root.exchange(&net, &clock, &id("keeper"), Duration::from_secs(1))
                .unwrap();
        }
        assert!(root.household().holds(&honest));
        assert_eq!(root.household().usual(&id("w")), [id("w")]);
    }

    /// An answer never carries more than one message may, and the caller
    /// catches up over several exchanges. Nine writers each keep their
    /// bound, more than one message holds.
    #[test]
    fn a_large_household_crosses_in_pages() {
        let clock = Fixed(Cell::new(1_000_000_000));
        let k = kit();
        let writers = [
            "studio", "air", "cloud", "mini", "pad", "w5", "w6", "w7", "w8",
        ];
        let mut records = vec![k.founding(1)];
        for (n, device) in writers.iter().enumerate().skip(1) {
            records.push(k.admit(device, "mac", at(2, n as u32, "studio")));
        }
        for device in writers {
            for n in 0..crate::MAX_PER_WRITER as u64 {
                let thing = Thing::new("room.agent", format!("{device}{n}")).unwrap();
                records.push(k.signed(
                    k.mine(device, Key::Runner(thing)),
                    json!(id(device).as_str()),
                    at(10 + n, 0, device),
                ));
            }
        }
        let b = RefCell::new(Member::new(id("studio"), k.with("studio", records)));
        assert!(b.borrow().household().records().count() > MAX_PAGE_RECORDS);
        let mut c = member("air");
        let net = Direct {
            me: id("air"),
            other: &b,
            clock: &clock,
            lose_answer: false,
        };
        let mut calls = 0;
        loop {
            let done = c
                .exchange(&net, &clock, &id("studio"), Duration::from_secs(1))
                .unwrap();
            if done.kept.is_empty() {
                break;
            }
            assert!(done.kept.len() <= MAX_PAGE_RECORDS);
            calls += 1;
        }
        assert_eq!(calls, 2);
        assert_eq!(c.household(), b.borrow().household());
    }

    /// A liar that stands floods both copies with other records at its
    /// bound, stamped back in time, so the oldest records fill each page.
    /// The first computer's removal of X, written on the root alone and
    /// stamped back in time too, still reaches A in the first exchange,
    /// and the copies end alike in a few, after which an exchange costs
    /// almost nothing. Each side makes a new member for every exchange.
    struct Flood {
        a: Household,
        root: Household,
        removal: Record,
    }

    fn flood() -> Flood {
        let k = kit();
        let base = vec![
            k.founding(1),
            k.admit("liar", "mac", at(2, 0, "studio")),
            k.admit("a", "mac", at(3, 0, "studio")),
            k.admit("x", "iphone", at(4, 0, "studio")),
        ];
        let removal = k.remove("x", at(5, 0, "studio"));
        let big: Vec<Record> = (0..112u64)
            .map(|n| {
                let thing = Thing::new("room.agent", format!("big{n}")).unwrap();
                k.signed(
                    Key::Fallback(thing).own(&id("liar")),
                    json!({ "order": vec![id("liar").as_str(); 70] }),
                    at(6 + n, 0, "liar"),
                )
            })
            .collect();
        let small: Vec<Record> = (0..1006u64)
            .map(|n| {
                let thing = Thing::new("room.agent", format!("small{n}")).unwrap();
                k.signed(
                    Key::Runner(thing).own(&id("liar")),
                    json!(id("a").as_str()),
                    at(6 + n, 1, "liar"),
                )
            })
            .collect();
        let a = k.with("a", base.iter().cloned().chain(big));
        let root = k.with(
            "studio",
            base.into_iter().chain([removal.clone()]).chain(small),
        );
        Flood { a, root, removal }
    }

    /// One exchange, A calling the root, each a new member, knowing what
    /// `known` says of the other (as kept between calls).
    fn call(
        clock: &Fixed,
        a: &mut Household,
        root: &mut Household,
        known: Option<Peer>,
    ) -> (Exchanged, Exchanged, usize, Option<Peer>) {
        let mut caller = Member::new(id("a"), a.clone());
        if let Some(known) = known {
            caller = caller.knowing(id("studio"), known);
        }
        let mut callee = Member::new(id("studio"), root.clone());
        let offer = caller.offer(&id("studio")).unwrap();
        let (answer, answered) = callee.answer(clock, &id("a"), &offer.body).unwrap();
        let bytes = offer.body.len() + answer.len();
        let done = caller
            .take_answer(clock, &id("studio"), &offer, &answer)
            .unwrap();
        *a = caller.household().clone();
        *root = callee.household().clone();
        let known = caller.peer(&id("studio")).cloned();
        (done, answered, bytes, known)
    }

    #[test]
    fn a_removal_reaches_every_copy_through_a_flood_and_idle_costs_nothing() {
        let clock = Fixed(Cell::new(10_000_000));
        let Flood {
            mut a,
            mut root,
            removal,
        } = flood();
        assert!(!a.is_removed(&id("x")) && root.is_removed(&id("x")));
        let mut known = None;
        let mut rounds = 0;
        loop {
            let (done, answered, bytes, peer) = call(&clock, &mut a, &mut root, known);
            known = peer;
            rounds += 1;
            if rounds == 1 {
                assert!(a.holds(&removal), "who belongs goes first");
                assert!(a.is_removed(&id("x")));
            }
            let quiet = done.kept.is_empty() && answered.kept.is_empty();
            if quiet || rounds > 12 {
                // Nothing changed: what is sent again is near nothing.
                assert!(
                    done.sent + answered.sent == 0,
                    "{rounds}: {} + {}",
                    done.sent,
                    answered.sent
                );
                assert!(bytes < 64 * 1024, "{rounds}: {bytes} bytes");
                break;
            }
        }
        assert!(rounds <= 6, "{rounds} rounds");
        assert_eq!(a.digests(), root.digests(), "the copies agree");
        assert_eq!(a, root);
    }

    /// Whatever devices other than the first computer write, a message is
    /// never larger than MAX_MESSAGE_BYTES: liars that stand fill their
    /// bounds with the largest records, keys from outside flood, and who
    /// belongs is as large as it may be.
    #[test]
    fn a_message_never_passes_its_bound_whatever_liars_write() {
        // An application's body bound of 8 MiB leaves room for it.
        const_assert_fits();
        let clock = Fixed(Cell::new(1_000_000_000));
        for seed in 0..3u64 {
            let mut rng = Rng::new(seed);
            let k = kit();
            let liars = 1 + rng.below(3) as usize;
            let mut records = vec![k.founding(1)];
            // Who belongs, at its largest: every admission there may be,
            // the liars among them.
            for n in 0..crate::MAX_ADMITTED {
                let name = format!("d{n}");
                records.push(k.admit(
                    &name,
                    &"k".repeat(crate::MAX_KIND_CHARS),
                    at(2, n as u32, "studio"),
                ));
                if n >= 14 {
                    records.push(k.remove(&name, at(3, n as u32, "studio")));
                    records.push(k.leave(&name, 4));
                    records.push(k.signed(
                        Key::Device(id(&name), DeviceField::Name),
                        json!("n".repeat(150)),
                        at(5, 0, &name),
                    ));
                }
            }
            let order: Vec<String> = (0..85)
                .map(|n| id(&format!("d{}", n % 3)).to_string())
                .collect();
            // The liars, and as many honest devices as fill a page, write
            // the largest records they may, at their bounds.
            let writers = liars.max(14);
            for liar in 0..writers {
                let name = format!("d{liar}");
                for n in 0..(100 + rng.below(50)) {
                    let thing = Thing::new("room", format!("{name}-{n}")).unwrap();
                    records.push(k.signed(
                        Key::Fallback(thing).own(&id(&name)),
                        json!({ "order": order }),
                        at(10 + rng.below(1_000_000), 0, &name),
                    ));
                }
            }
            for n in 0..(500 + rng.below(1_000)) {
                let out = format!("out{}", n % 40);
                records.push(k.signed(
                    Key::Other(format!("x/{n}")).own(&id(&out)),
                    json!("o".repeat(4_000)),
                    at(n, 0, &out),
                ));
            }
            let mut root = Member::new(id("studio"), k.with("studio", records));
            let offer = root.offer(&id("air")).unwrap();
            assert!(
                offer.body.len() <= MAX_MESSAGE_BYTES,
                "seed {seed}: {}",
                offer.body.len()
            );
            let fresh = Member::new(id("air"), k.household("air"));
            let ask = fresh.offer(&id("studio")).unwrap();
            let (answer, _) = root.answer(&clock, &id("d0"), &ask.body).unwrap();
            assert!(
                answer.len() <= MAX_MESSAGE_BYTES,
                "seed {seed}: {}",
                answer.len()
            );
            assert!(
                answer.len() > MAX_PAGE_BYTES / 2,
                "seed {seed}: the bound was reached"
            );
        }
    }

    /// What another device says it holds is read only within what an honest
    /// one could say, and what is kept of it stays within MAX_PEER_BYTES at
    /// every one of those limits.
    #[test]
    fn what_a_peer_says_it_holds_is_bounded_on_receipt() {
        let clock = Fixed(Cell::new(1_000_000));
        let writers: Vec<String> = (0..MAX_MEMBERS).map(|n| format!("{n:064}")).collect();
        let hold = "s".repeat(16);
        let all = |writers: &[String], holds: usize, id: &str, sum: &str| {
            let share = |n: usize| {
                let each = holds / writers.len();
                if n == 0 {
                    each + holds % writers.len()
                } else {
                    each
                }
            };
            let stamp = |by: &String| json!({ "wall_ms": u64::MAX, "n": u32::MAX, "by": by });
            let map = |of: &dyn Fn(usize, &String) -> Value| -> Value {
                writers
                    .iter()
                    .enumerate()
                    .map(|(n, by)| (by.clone(), of(n, by)))
                    .collect::<serde_json::Map<_, _>>()
                    .into()
            };
            let part = json!({ "n": u32::MAX, "sum": sum });
            json!({
                "seen": map(&|_, by| stamp(by)),
                "digests": map(&|_, _| part.clone()),
                "holds": map(&|n, _| json!(vec![id; share(n)])),
                "ledger": part,
                "names": part,
                "records": [],
            })
            .to_string()
            .into_bytes()
        };
        let sum = "f".repeat(64);
        let mut studio = founded(&clock);
        let whole = all(&writers, crate::MAX_HOLDS, &hold, &sum);
        studio.answer(&clock, &id("air"), &whole).unwrap();
        let kept = serde_json::to_vec(studio.peer(&id("air")).unwrap()).unwrap();
        assert!(kept.len() <= MAX_PEER_BYTES, "{} bytes", kept.len());
        assert!(kept.len() > MAX_PEER_BYTES * 9 / 10, "the bound is close");
        let mut more = writers.clone();
        more.push("one-more".into());
        let past = [
            all(&writers, crate::MAX_HOLDS + 1, &hold, &sum),
            all(&more, crate::MAX_HOLDS, &hold, &sum),
            all(&writers, 300, &"s".repeat(17), &sum),
            all(&writers, 300, "\u{1}", &sum),
            all(&writers, 300, &hold, &"f".repeat(65)),
            all(&writers, 300, &hold, "\"\""),
        ];
        for (n, body) in past.iter().enumerate() {
            assert_eq!(
                studio.answer(&clock, &id("air"), body).map(|_| ()),
                Err(ExchangeError::Unreadable),
                "{n}"
            );
        }
    }

    /// The bound a message keeps to fits an 8 MiB body bound.
    fn const_assert_fits() {
        const { assert!(MAX_MESSAGE_BYTES < 8 * 1024 * 1024) };
        // One heavy writer's records fit one page, so paging moves them.
        const { assert!(crate::MAX_BYTES_PER_HEAVY_WRITER < MAX_PAGE_BYTES) };
    }
}

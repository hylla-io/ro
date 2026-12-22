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
    Clock, DeviceId, Hlc, Household, Key, Merged, Record, Refused, Seen, Transport, TransportError,
};

/// The path an exchange is sent to.
pub const EXCHANGE_PATH: &str = "/v1/household";
/// How far ahead of this device's wall clock a record's stamp may be. A
/// record further ahead waits until this clock catches up, so a device with
/// a clock set far ahead cannot make its edits win for days. The same
/// window a signed request is allowed.
pub const MAX_AHEAD_MS: u64 = 120_000;

/// One side of an exchange as it travels.
#[derive(Debug, Serialize, Deserialize)]
struct Message {
    seen: Seen,
    /// Each record on its own, so one record this build cannot read does
    /// not lose the others.
    records: Vec<Value>,
}

impl Message {
    fn new(seen: Seen, records: &[Record]) -> Self {
        Self {
            seen,
            records: records
                .iter()
                .filter_map(|record| serde_json::to_value(record).ok())
                .collect(),
        }
    }

    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    fn decode(body: &[u8]) -> Result<(Seen, Vec<Record>, usize), ExchangeError> {
        let message: Message =
            serde_json::from_slice(body).map_err(|_| ExchangeError::Unreadable)?;
        let total = message.records.len();
        let records: Vec<Record> = message
            .records
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect();
        let unreadable = total - records.len();
        Ok((message.seen, records, unreadable))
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
    /// What each other device said it had seen, last time.
    peers: BTreeMap<DeviceId, Seen>,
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

    /// Makes an edit now. Returns the record to save.
    pub fn edit(&mut self, clock: &dyn Clock, key: Key, value: Value) -> Result<Record, Refused> {
        self.household
            .write(&self.me, &mut self.hlc, clock.wall_ms(), key, value)
    }

    /// Merges records, holding back those stamped too far ahead.
    fn take_in(&mut self, clock: &dyn Clock, records: Vec<Record>, done: &mut Exchanged) {
        let limit = clock.wall_ms().saturating_add(MAX_AHEAD_MS);
        let (now, later): (Vec<Record>, Vec<Record>) = records
            .into_iter()
            .partition(|record| record.at.wall_ms <= limit);
        done.held_back += later.len();
        let Merged { kept, refused } = self.household.merge(now);
        for record in &kept {
            self.hlc.observe(&record.at);
        }
        done.kept.extend(kept);
        done.refused.extend(refused);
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
        let they_saw = self.peers.get(peer).cloned().unwrap_or_default();
        let offer = self.household.since(&they_saw);
        Ok(Offer {
            body: Message::new(self.household.seen(), &offer).encode(),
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
        let (seen, records, unreadable) = Message::decode(answer)?;
        let mut done = Exchanged {
            sent: offer.records,
            unreadable,
            ..Exchanged::default()
        };
        self.take_in(clock, records, &mut done);
        self.peers.insert(peer.clone(), seen);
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
        let (seen, records, unreadable) = Message::decode(body)?;
        let mut done = Exchanged {
            unreadable,
            ..Exchanged::default()
        };
        self.take_in(clock, records, &mut done);
        let reply = self.household.since(&seen);
        done.sent = reply.len();
        // What it said it had seen, not what this answer brings it: an
        // answer can be lost on the way.
        self.peers.insert(from.clone(), seen);
        Ok((Message::new(self.household.seen(), &reply).encode(), done))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use serde_json::json;

    use super::*;
    use crate::{DeviceField, Thing};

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

    fn id(text: &str) -> DeviceId {
        DeviceId::new(text).unwrap()
    }

    #[test]
    fn two_members_end_alike_and_a_lost_answer_costs_only_a_repeat() {
        let clock = Fixed(Cell::new(1_000_000));
        let (studio, air) = (id("studio"), id("air"));
        let mut a = Member::new(studio.clone(), Household::new());
        let b = RefCell::new(Member::new(air.clone(), Household::new()));
        let work = Thing::new("room.agent", "work").unwrap();
        a.edit(
            &clock,
            Key::Device(studio.clone(), DeviceField::Joined),
            json!(true),
        )
        .unwrap();
        a.edit(
            &clock,
            Key::Device(air.clone(), DeviceField::Joined),
            json!(true),
        )
        .unwrap();
        a.edit(&clock, Key::Runner(work.clone()), json!("studio"))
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
        // Air has Studio's three records; Studio has nothing of Air's yet.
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
        // Nothing new: nothing goes.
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
        let mut a = Member::new(studio.clone(), Household::new());
        let mut b = Member::new(air.clone(), Household::new());
        a.edit(&clock, Key::Usual, json!(["studio"])).unwrap();
        b.edit(
            &clock,
            Key::Device(air.clone(), DeviceField::Name),
            json!("Air"),
        )
        .unwrap();
        let offer = a.offer(&air).unwrap();
        assert_eq!(offer.records, 1);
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
        assert_eq!((done.sent, done.kept.len()), (1, 1));
        assert_eq!(
            a.household().records().count(),
            3,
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
        let a = RefCell::new(Member::new(studio.clone(), Household::new()));
        let mut b = Member::new(air.clone(), Household::new());
        b.edit(&ahead, Key::Usual, json!(["air"])).unwrap();
        let net = Direct {
            me: air.clone(),
            other: &a,
            clock: &clock,
            lose_answer: false,
        };
        b.exchange(&net, &ahead, &studio, Duration::from_secs(1))
            .unwrap();
        assert!(a.borrow().household().usual().is_empty(), "held back");
        clock.0.set(1_000_000 + 2);
        b.exchange(&net, &ahead, &studio, Duration::from_secs(1))
            .unwrap();
        assert_eq!(a.borrow().household().usual(), [air]);
    }

    #[test]
    fn a_removed_device_gets_no_exchange() {
        let clock = Fixed(Cell::new(1_000_000));
        let (studio, air) = (id("studio"), id("air"));
        let mut a = Member::new(studio.clone(), Household::new());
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
        let b = RefCell::new(Member::new(air.clone(), Household::new()));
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
        let mut a = Member::new(id("studio"), Household::new());
        let body = json!({
            "seen": {},
            "records": [
                {"key": "usual", "value": ["air"], "at": {"wall_ms": 5, "n": 0, "by": "air"}},
                {"key": "", "value": 1, "at": {"wall_ms": 5, "n": 0, "by": "air"}},
                {"key": "usual"},
                {"key": "later/thing", "value": {"new": 1}, "at": {"wall_ms": 6, "n": 0, "by": "air"}}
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
}

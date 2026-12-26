//! A simulated household network and clocks, for tests here and in the
//! applications that use this crate.
//!
//! These are working implementations of [`Transport`] and [`Clock`], not mocks:
//! they hold no expectations and record no calls. A call reaches the other
//! device's handler in the same thread, unless the network says otherwise:
//! the other device sleeps, the two are cut apart, or a seeded roll loses
//! the request or its answer. A lost answer means the handler ran, as on a
//! real network. Everything follows from the seed, so a failing seed runs
//! the same way again.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

pub use crate::rng::Rng;
use crate::{Clock, DeviceId, Transport, TransportError};

/// A simulated device clock. Awake, all three clocks move; asleep, the
/// monotonic one stands still, as on macOS. Only the wall clock can be set.
#[derive(Debug, Default)]
pub struct SimClock {
    wall_ms: Cell<u64>,
    mono: Cell<Duration>,
    continuous: Cell<Duration>,
}

impl SimClock {
    /// A clock whose wall time is `wall_ms`.
    pub fn at(wall_ms: u64) -> Self {
        let clock = Self::default();
        clock.wall_ms.set(wall_ms);
        clock
    }

    /// Time passes while the device is awake.
    pub fn pass(&self, d: Duration) {
        self.mono.set(self.mono.get().saturating_add(d));
        self.sleep(d);
    }

    /// Time passes while the device sleeps.
    pub fn sleep(&self, d: Duration) {
        self.continuous.set(self.continuous.get().saturating_add(d));
        self.wall_ms
            .set(self.wall_ms.get().saturating_add(millis(d)));
    }

    /// The wall clock is set to `wall_ms`, back or forward.
    pub fn set_wall(&self, wall_ms: u64) {
        self.wall_ms.set(wall_ms);
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl Clock for SimClock {
    fn wall_ms(&self) -> u64 {
        self.wall_ms.get()
    }
    fn mono(&self) -> Duration {
        self.mono.get()
    }
    fn continuous(&self) -> Option<Duration> {
        Some(self.continuous.get())
    }
}

/// What a device does with a call: the caller, the path and the body in,
/// its answer or refusal out.
pub type Handler = Box<dyn FnMut(&DeviceId, &str, &[u8]) -> Result<Vec<u8>, String>>;

struct Net {
    rng: Rng,
    handlers: BTreeMap<DeviceId, Rc<RefCell<Handler>>>,
    asleep: BTreeSet<DeviceId>,
    cut: BTreeSet<(DeviceId, DeviceId)>,
    loss_per_mille: u32,
}

/// A simulated network. Clone it to share it: every clone is the same
/// network.
#[derive(Clone)]
pub struct SimNet(Rc<RefCell<Net>>);

fn pair(a: &DeviceId, b: &DeviceId) -> (DeviceId, DeviceId) {
    if a <= b {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

impl SimNet {
    /// A network whose losses follow `seed`.
    pub fn new(seed: u64) -> Self {
        Self(Rc::new(RefCell::new(Net {
            rng: Rng::new(seed),
            handlers: BTreeMap::new(),
            asleep: BTreeSet::new(),
            cut: BTreeSet::new(),
            loss_per_mille: 0,
        })))
    }

    /// `device` answers calls with `handler`. A device with no handler (a phone)
    /// can call but cannot be called.
    pub fn listen(&self, device: DeviceId, handler: Handler) {
        self.0
            .borrow_mut()
            .handlers
            .insert(device, Rc::new(RefCell::new(handler)));
    }

    /// The transport `device` calls through.
    pub fn link(&self, device: DeviceId) -> SimLink {
        SimLink {
            net: self.clone(),
            me: device,
        }
    }

    /// The device sleeps: it neither calls nor answers.
    pub fn sleep(&self, device: &DeviceId) {
        self.0.borrow_mut().asleep.insert(device.clone());
    }

    /// The device wakes.
    pub fn wake(&self, device: &DeviceId) {
        self.0.borrow_mut().asleep.remove(device);
    }

    /// Whether the device sleeps.
    pub fn is_asleep(&self, device: &DeviceId) -> bool {
        self.0.borrow().asleep.contains(device)
    }

    /// The two devices cannot reach each other.
    pub fn cut(&self, a: &DeviceId, b: &DeviceId) {
        self.0.borrow_mut().cut.insert(pair(a, b));
    }

    /// The two devices can reach each other again.
    pub fn heal(&self, a: &DeviceId, b: &DeviceId) {
        self.0.borrow_mut().cut.remove(&pair(a, b));
    }

    /// Every cut heals and every device wakes.
    pub fn heal_all(&self) {
        let mut net = self.0.borrow_mut();
        net.cut.clear();
        net.asleep.clear();
    }

    /// Each request, and each answer, is lost `per_mille` times in a
    /// thousand.
    pub fn set_loss(&self, per_mille: u32) {
        self.0.borrow_mut().loss_per_mille = per_mille;
    }

    /// Whether `from` can reach `to` now, losses aside.
    pub fn reachable(&self, from: &DeviceId, to: &DeviceId) -> bool {
        let net = self.0.borrow();
        from != to
            && net.handlers.contains_key(to)
            && !net.asleep.contains(from)
            && !net.asleep.contains(to)
            && !net.cut.contains(&pair(from, to))
    }

    fn lost(&self) -> bool {
        let mut net = self.0.borrow_mut();
        let per_mille = net.loss_per_mille;
        per_mille > 0 && net.rng.chance(per_mille)
    }
}

/// One device's way into a [`SimNet`].
#[derive(Clone)]
pub struct SimLink {
    net: SimNet,
    me: DeviceId,
}

impl Transport for SimLink {
    fn call(
        &self,
        to: &DeviceId,
        path: &str,
        body: &[u8],
        _timeout: Duration,
    ) -> Result<Vec<u8>, TransportError> {
        if !self.net.reachable(&self.me, to) {
            return Err(TransportError::Unreachable);
        }
        if self.net.lost() {
            return Err(TransportError::TimedOut);
        }
        let handler = self
            .net
            .0
            .borrow()
            .handlers
            .get(to)
            .cloned()
            .ok_or(TransportError::Unreachable)?;
        // The network is not borrowed while the handler runs, so a handler
        // may use it.
        let answer = (handler.borrow_mut())(&self.me, path, body);
        if self.net.lost() {
            return Err(TransportError::TimedOut);
        }
        answer.map_err(TransportError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> DeviceId {
        DeviceId::new(text).unwrap()
    }

    #[test]
    fn calls_reach_a_listening_awake_device_that_is_not_cut_off() {
        let net = SimNet::new(1);
        let (studio, air, phone) = (id("studio"), id("air"), id("phone"));
        let calls = Rc::new(Cell::new(0));
        let counted = calls.clone();
        net.listen(
            studio.clone(),
            Box::new(move |from, path, body| {
                counted.set(counted.get() + 1);
                Ok(format!("{from} {path} {}", body.len()).into_bytes())
            }),
        );
        let t = Duration::from_secs(1);
        let from_air = net.link(air.clone());
        assert_eq!(
            from_air.call(&studio, "/x", b"abc", t),
            Ok(b"air /x 3".to_vec())
        );
        assert_eq!(
            net.link(studio.clone()).call(&phone, "/x", b"", t),
            Err(TransportError::Unreachable)
        );
        net.sleep(&studio);
        assert_eq!(
            from_air.call(&studio, "/x", b"", t),
            Err(TransportError::Unreachable)
        );
        net.wake(&studio);
        net.cut(&studio, &air);
        assert_eq!(
            from_air.call(&studio, "/x", b"", t),
            Err(TransportError::Unreachable)
        );
        assert!(net.link(phone.clone()).call(&studio, "/x", b"", t).is_ok());
        net.heal(&air, &studio);
        assert!(from_air.call(&studio, "/x", b"", t).is_ok());
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn losses_follow_the_seed_and_a_lost_answer_still_ran() {
        let run = |seed| {
            let net = SimNet::new(seed);
            let studio = id("studio");
            let calls = Rc::new(Cell::new(0u32));
            let counted = calls.clone();
            net.listen(
                studio.clone(),
                Box::new(move |_, _, _| {
                    counted.set(counted.get() + 1);
                    Ok(Vec::new())
                }),
            );
            net.set_loss(300);
            let link = net.link(id("air"));
            let outcomes: Vec<bool> = (0..200)
                .map(|_| link.call(&studio, "/x", b"", Duration::ZERO).is_ok())
                .collect();
            (outcomes, calls.get())
        };
        let (first, ran) = run(9);
        assert_eq!(run(9), (first.clone(), ran));
        assert_ne!(run(10).0, first);
        let answered = first.iter().filter(|ok| **ok).count() as u32;
        assert!(answered < ran && ran < 200, "{answered} {ran}");
    }

    #[test]
    fn an_asleep_clock_stops_its_monotonic_time_only() {
        let clock = SimClock::at(1000);
        clock.pass(Duration::from_secs(1));
        clock.sleep(Duration::from_secs(180));
        assert_eq!(
            (clock.wall_ms(), clock.mono(), clock.continuous()),
            (
                182_000,
                Duration::from_secs(1),
                Some(Duration::from_secs(181))
            )
        );
        clock.set_wall(5);
        assert_eq!(clock.wall_ms(), 5);
        assert_eq!(clock.continuous(), Some(Duration::from_secs(181)));
    }
}

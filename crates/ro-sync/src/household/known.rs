//! When this computer first heard of each device of its group.
//!
//! The times are this computer's own, by its own clock, and stay here: a
//! stamp in a record is its writer's word, and a stolen first computer writes
//! any. A person who decides which devices stay reads them
//! ([`super::first::Standing`]).

use std::collections::BTreeMap;

use hushall::Household;

use super::HouseholdError;
use crate::sidecar::Sidecar;

/// A device this computer heard of less than this ago is new to it.
pub const NEW_FOR_SECS: i64 = 7 * 24 * 60 * 60;
/// Times kept at most: twice the devices one group ever admits. Past it a
/// device that is new gets none, and reads as new; none kept before goes for
/// it.
const MAX_HEARD: usize = 2 * hushall::MAX_ADMITTED;

/// Unix seconds by household id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Heard(BTreeMap<String, i64>);

impl Heard {
    pub(crate) fn read(sidecar: &Sidecar) -> Self {
        Self(
            sidecar
                .heard()
                .ok()
                .flatten()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default(),
        )
    }

    /// When this computer first heard of `device`.
    pub(crate) fn since(&self, device: &str) -> Option<i64> {
        self.0.get(device).copied()
    }

    /// Notes every device of `household` not known yet as heard of at `now`.
    /// A device that is gone makes room; no other does.
    fn note(&mut self, household: &Household, now: i64) {
        for device in household.devices() {
            let device = device.id.to_string();
            if self.0.contains_key(&device) {
                continue;
            }
            if self.0.len() >= MAX_HEARD {
                self.0.retain(|held, _| {
                    hushall::DeviceId::new(held.as_str())
                        .is_ok_and(|held| !household.is_removed(&held))
                });
            }
            if self.0.len() < MAX_HEARD {
                self.0.insert(device, now);
            }
        }
    }
}

/// Notes the devices of `household` this computer had not heard of, at `now`
/// by its own clock.
pub(crate) fn note(
    sidecar: &Sidecar,
    household: &Household,
    now: i64,
) -> Result<(), HouseholdError> {
    let before = Heard::read(sidecar);
    let mut heard = before.clone();
    heard.note(household, now);
    if heard != before {
        let text = serde_json::to_string(&heard.0).map_err(|_| HouseholdError::Unreadable)?;
        sidecar.set_heard(&text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hushall::testkit::{at, id, Kit};

    #[test]
    fn the_first_time_stays_and_no_new_device_takes_an_old_ones_place() {
        let kit = Kit::new("my-mac");
        let mut household = kit.with(
            "my-mac",
            [
                kit.founding(1),
                kit.admit("my-phone", "iphone", at(2, 0, "my-mac")),
            ],
        );
        let mut heard = Heard::default();
        let phone = id("my-phone").to_string();
        heard.note(&household, 100);
        // Stamped years ago by the first computer; heard of now.
        household.merge([kit.admit("puppet", "iphone", at(1, 0, "my-mac"))]);
        heard.note(&household, 900);
        assert_eq!(heard.since(&phone), Some(100));
        assert_eq!(heard.since(id("puppet").as_str()), Some(900));
        assert_eq!(heard.since("nobody"), None);
        // Full: a new one gets no time, and none kept goes for it.
        for n in heard.0.len()..MAX_HEARD {
            heard.0.insert(id(&format!("other-{n}")).to_string(), 50);
        }
        household.merge([kit.admit("late", "iphone", at(3, 0, "my-mac"))]);
        let before = heard.clone();
        heard.note(&household, 1_000);
        assert_eq!(heard, before);
        assert_eq!(heard.since(id("late").as_str()), None);
        // One that is removed makes room.
        household.merge([kit.remove("puppet", at(5, 0, "my-mac"))]);
        heard.note(&household, 2_000);
        assert_eq!(heard.since(id("late").as_str()), Some(2_000));
        assert_eq!(heard.since(&phone), Some(100));
    }
}

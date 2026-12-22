//! The messages of running a thing's work on another computer.
//!
//! Only the messages: what runs them comes later. Each restart of a run on
//! another computer is a new attempt of the same run id, numbered up, so a
//! computer that wakes with an older attempt knows it was replaced.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Thing;

/// Starts one attempt of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRequest {
    /// The run's id, the same for every attempt.
    pub run_id: String,
    /// The attempt: 1 first, one more for each restart.
    pub attempt: u32,
    /// The thing the work belongs to.
    pub thing: Thing,
    /// The application's word for the kind of work.
    pub kind: String,
    /// The work, in the application's terms.
    pub body: Value,
}

/// Why an attempt stopped before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// The person stopped it.
    Cancelled,
    /// Its computer slept past its lease ([`crate::Ended::Slept`]).
    Slept,
    /// Its lease ran out while awake ([`crate::Ended::Expired`]).
    LeaseEnded,
    /// A later attempt started elsewhere.
    Replaced,
}

/// Where an attempt is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Waiting for its turn.
    Queued,
    /// Working.
    Running,
    /// Waiting for the person to answer this question.
    Asking(String),
    /// Finished.
    Done,
    /// Failed, with the reason in the application's words.
    Failed(String),
    /// Stopped before its end.
    Stopped(Stop),
}

/// One thing that happened to an attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEvent {
    /// The run.
    pub run_id: String,
    /// The attempt it happened to.
    pub attempt: u32,
    /// Numbers the attempt's events from 1, so an asker asks for those after
    /// the last it has.
    pub seq: u64,
    /// The attempt's state after it.
    pub state: RunState,
}

impl RunEvent {
    /// Whether it belongs to an attempt older than `latest`: such an event
    /// tells of a computer that was replaced, and changes nothing the person
    /// is shown as the run's state.
    pub fn is_stale(&self, latest: u32) -> bool {
        self.attempt < latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_messages_keep_their_words_on_the_wire() {
        let request = RunRequest {
            run_id: "r1".into(),
            attempt: 2,
            thing: Thing::new("room.agent", "work").unwrap(),
            kind: "chat".into(),
            body: serde_json::json!({"prompt": "Compare these three vendors"}),
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(
            text,
            r#"{"run_id":"r1","attempt":2,"thing":{"kind":"room.agent","id":"work"},"kind":"chat","body":{"prompt":"Compare these three vendors"}}"#
        );
        assert_eq!(serde_json::from_str::<RunRequest>(&text).unwrap(), request);
        let states = [
            (RunState::Queued, r#""queued""#),
            (RunState::Running, r#""running""#),
            (
                RunState::Asking("Send it?".into()),
                r#"{"asking":"Send it?"}"#,
            ),
            (RunState::Done, r#""done""#),
            (RunState::Failed("no key".into()), r#"{"failed":"no key"}"#),
            (RunState::Stopped(Stop::Slept), r#"{"stopped":"slept"}"#),
            (
                RunState::Stopped(Stop::Replaced),
                r#"{"stopped":"replaced"}"#,
            ),
        ];
        for (state, text) in states {
            assert_eq!(serde_json::to_string(&state).unwrap(), text);
            assert_eq!(serde_json::from_str::<RunState>(text).unwrap(), state);
        }
    }

    #[test]
    fn events_of_a_replaced_attempt_are_stale() {
        let event = RunEvent {
            run_id: "r1".into(),
            attempt: 1,
            seq: 7,
            state: RunState::Stopped(Stop::Slept),
        };
        assert!(event.is_stale(2));
        assert!(!event.is_stale(1));
    }
}

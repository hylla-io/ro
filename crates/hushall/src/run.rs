//! The messages of running a thing's work on another computer.
//!
//! Two signed messages, each a [`Record`](crate::Record) used once and never
//! kept in the household or passed on:
//!
//! - an ask, under [`Key::Ask`](crate::Key::Ask), by the device that wants
//!   the work done: [`Ask`], to prepare one attempt, start it, stop it or read
//!   where it is;
//! - an answer, under [`Key::Ran`](crate::Key::Ran), by the computer that
//!   runs it: [`Ready`], the token a start needs, or [`Ran`], where the attempt
//!   is.
//!
//! A third, under [`Key::Near`](crate::Key::Near), says only that one device
//! hears another ([`crate::remote::Desk::contact`]).
//!
//! The work's text and its result travel beside them, each bound by its
//! hash. Each restart of a run is a new attempt of the same run id, numbered
//! up. What is done with the messages is in [`crate::remote`].

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::remote::{RunRefused, MAX_WORDS_BYTES};
use crate::Thing;

/// The number of the protocol these messages follow. A computer starts nothing
/// for an ask with another.
pub const PROTOCOL: u32 = 1;

/// Characters a run's id holds at most.
pub const MAX_RUN_CHARS: usize = 64;

/// A run's id, chosen by its asker: 1 to [`MAX_RUN_CHARS`] of
/// `A-Z a-z 0-9 - _`. It names a run of that asker only: two askers may use
/// the same one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RunId(String);

impl RunId {
    /// The id, when `text` is one.
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        let whole = (1..=MAX_RUN_CHARS).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        whole.then_some(Self(text))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RunId {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text).ok_or("a run's id is 1 to 64 letters, digits, - or _")
    }
}

impl From<RunId> for String {
    fn from(id: RunId) -> Self {
        id.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an asker allows one attempt at most. The runner's own limits hold
/// too, and the smaller counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Money, in millionths of a US dollar.
    pub micro_usd: u64,
    /// Time from its start to its end, in milliseconds.
    pub end_ms: u64,
}

/// The times of a runner, as it signs them with a token and as the asker
/// repeats them in its signed start: the asker waits by them, and the runner
/// holds itself to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    /// How long the token is good for, in milliseconds.
    pub fresh_ms: u64,
    /// The longest an attempt lasts, whatever its asker allows, in
    /// milliseconds.
    pub run_end_ms: u64,
    /// The longest the runner goes on past an end, in milliseconds.
    pub longest_step_ms: u64,
}

/// A runner's word that a start may come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// [`PROTOCOL`].
    pub v: u32,
    /// The attempt.
    pub attempt: u32,
    /// The token its start must carry: random, for one start of this asker,
    /// run, attempt and text, and good for [`Times::fresh_ms`].
    pub token: String,
    /// The runner's times.
    pub times: Times,
}

/// Asks a computer to start one attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// [`PROTOCOL`].
    pub v: u32,
    /// The attempt: 1 first, one more for each restart.
    pub attempt: u32,
    /// The thing the work belongs to.
    pub thing: Thing,
    /// The application's word for the kind of work.
    pub kind: String,
    /// The SHA-256 of the work's text, which travels beside the message
    /// ([`crate::remote::body_hash`]).
    pub body_sha256: String,
    /// What the attempt may take.
    pub limits: Limits,
    /// The runner's token ([`Ready::token`]).
    pub token: String,
    /// The runner's times, as it signed them ([`Ready::times`]).
    pub times: Times,
}

/// What an asker says to a runner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    /// Give the token a start needs. Nothing starts by it.
    Prepare {
        /// [`PROTOCOL`].
        v: u32,
        /// The attempt.
        attempt: u32,
        /// The SHA-256 of the text the start will bind.
        body_sha256: String,
    },
    /// Start an attempt.
    Start(Start),
    /// Stop an attempt, and every earlier one of the run. One that comes
    /// before its start holds: the start then starts nothing.
    Stop {
        /// The attempt.
        attempt: u32,
    },
    /// Say where an attempt is. Each is good for one answer: the runner answers
    /// none that is not signed later than the last one it answered.
    Read {
        /// The attempt.
        attempt: u32,
        /// Give the text of its result too, which travels beside the answer.
        #[serde(default, skip_serializing_if = "is_false")]
        result: bool,
    },
    /// The asker knows how the attempt ended, and has its result on disk when
    /// there is one, or needs it no more: the runner may let its own copy go.
    Got {
        /// The attempt.
        attempt: u32,
    },
}

/// Whether a word that is left out when it says nothing may be left out.
#[allow(clippy::trivially_copy_pass_by_ref)] // serde hands over a reference.
fn is_false(word: &bool) -> bool {
    !*word
}

/// Why an attempt stopped before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// The person stopped it.
    Cancelled,
    /// Its computer slept past one of its leases, or its clock was set, so
    /// nobody can tell ([`crate::Ended::Slept`]).
    Slept,
    /// Its computer, awake, heard from no other device of the household for
    /// [`crate::remote::ALONE_AFTER`].
    Alone,
    /// It took all the time it had.
    OutOfTime,
    /// It took all the money set aside for it.
    Spent,
    /// Its computer no longer lets the asker start work there, or one of the
    /// two no longer belongs.
    NotAllowed,
    /// The asker no longer lets its work on the thing go to this computer.
    NotSent,
    /// The program on its computer ended while it ran, or lost it.
    Restarted,
    /// Its computer does no agent work any more: its person turned that off, or
    /// it has no model left. The application says so ([`crate::remote::Hold::stop`]).
    Off,
    /// The keys it ran with do not count for its thing any more: the key set
    /// ended, or another was chosen. The application says so.
    KeysEnded,
}

/// Where an attempt is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Waiting for its turn.
    Queued,
    /// Working.
    Running,
    /// Waiting for the person to answer this question. At most
    /// [`MAX_WORDS_BYTES`] of it are told ([`RunState::cut`]).
    Asking(String),
    /// Finished.
    Done,
    /// Failed, with the reason in the application's words, cut like a question.
    Failed(String),
    /// Stopped before its end.
    Stopped(Stop),
    /// Never started: the runner refused it.
    Refused(RunRefused),
    /// The runner knows nothing of it any more: it is over, and nobody there
    /// can tell whether it ever started, how it ended or what it cost.
    NotKnown,
}

impl RunState {
    /// The state with the application's words cut to [`MAX_WORDS_BYTES`]: a
    /// longer text would make the runner's word too long to be read, and the
    /// asker would never hear that the attempt is over.
    pub fn cut(self) -> Self {
        let cut = |mut text: String| {
            if text.len() > MAX_WORDS_BYTES {
                text.truncate(text.floor_char_boundary(MAX_WORDS_BYTES - '…'.len_utf8()));
                text.push('…');
            }
            text
        };
        match self {
            Self::Asking(text) => Self::Asking(cut(text)),
            Self::Failed(text) => Self::Failed(cut(text)),
            other => other,
        }
    }

    /// Whether the attempt is over for good: it takes no step from here on.
    pub fn is_over(&self) -> bool {
        match self {
            Self::Queued | Self::Running | Self::Asking(_) => false,
            Self::Done | Self::Failed(_) | Self::Stopped(_) | Self::Refused(_) | Self::NotKnown => {
                true
            }
        }
    }
}

/// What a runner says of one attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// The attempt.
    pub attempt: u32,
    /// Numbers what the runner says of the attempt, from 1: a later number
    /// replaces an earlier one.
    pub seq: u64,
    /// Where it is.
    pub state: RunState,
    /// What it cost, in millionths of a US dollar; while it runs, or when
    /// the runner cannot tell, all that was set aside for it.
    pub spent_micro_usd: u64,
    /// The SHA-256 of its result, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_sha256: Option<String>,
    /// The runner has the text of that result no more.
    #[serde(default, skip_serializing_if = "is_false")]
    pub result_gone: bool,
    /// The runner took in the asker's [`Ask::Got`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub heard: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_run_messages_keep_their_bytes() {
        let times = Times {
            fresh_ms: 7,
            run_end_ms: 8,
            longest_step_ms: 9,
        };
        let start = Ask::Start(Start {
            v: PROTOCOL,
            attempt: 2,
            thing: Thing::new("room.agent", "work").unwrap(),
            kind: "chat".into(),
            body_sha256: "ab".into(),
            limits: Limits {
                micro_usd: 5,
                end_ms: 6,
            },
            token: "t".into(),
            times,
        });
        let prepare = Ask::Prepare {
            v: PROTOCOL,
            attempt: 2,
            body_sha256: "ab".into(),
        };
        let asks = [
            (
                prepare,
                r#"{"op":"prepare","v":1,"attempt":2,"body_sha256":"ab"}"#,
            ),
            (
                start,
                r#"{"op":"start","v":1,"attempt":2,"thing":{"kind":"room.agent","id":"work"},"kind":"chat","body_sha256":"ab","limits":{"micro_usd":5,"end_ms":6},"token":"t","times":{"fresh_ms":7,"run_end_ms":8,"longest_step_ms":9}}"#,
            ),
            (Ask::Stop { attempt: 1 }, r#"{"op":"stop","attempt":1}"#),
            (
                Ask::Read {
                    attempt: 1,
                    result: false,
                },
                r#"{"op":"read","attempt":1}"#,
            ),
            (
                Ask::Read {
                    attempt: 1,
                    result: true,
                },
                r#"{"op":"read","attempt":1,"result":true}"#,
            ),
            (Ask::Got { attempt: 1 }, r#"{"op":"got","attempt":1}"#),
        ];
        for (ask, text) in asks {
            assert_eq!(serde_json::to_string(&ask).unwrap(), text);
            assert_eq!(serde_json::from_str::<Ask>(text).unwrap(), ask);
        }
        let ready = Ready {
            v: PROTOCOL,
            attempt: 2,
            token: "t".into(),
            times,
        };
        let text = r#"{"v":1,"attempt":2,"token":"t","times":{"fresh_ms":7,"run_end_ms":8,"longest_step_ms":9}}"#;
        assert_eq!(serde_json::to_string(&ready).unwrap(), text);
        assert_eq!(serde_json::from_str::<Ready>(text).unwrap(), ready);
        assert!(serde_json::from_str::<Ran>(text).is_err(), "no state");
        let ran = Ran {
            attempt: 1,
            seq: 2,
            state: RunState::Done,
            spent_micro_usd: 7,
            result_sha256: None,
            result_gone: false,
            heard: false,
        };
        let text = r#"{"attempt":1,"seq":2,"state":"done","spent_micro_usd":7}"#;
        assert_eq!(serde_json::to_string(&ran).unwrap(), text);
        assert_eq!(serde_json::from_str::<Ran>(text).unwrap(), ran);
        let gone = Ran {
            result_sha256: Some("ab".into()),
            result_gone: true,
            heard: true,
            ..ran.clone()
        };
        let said = r#"{"attempt":1,"seq":2,"state":"done","spent_micro_usd":7,"result_sha256":"ab","result_gone":true,"heard":true}"#;
        assert_eq!(serde_json::to_string(&gone).unwrap(), said);
        assert_eq!(serde_json::from_str::<Ran>(said).unwrap(), gone);
        assert!(serde_json::from_str::<Ready>(text).is_err(), "no token");
        // A later build may say more.
        let more = r#"{"attempt":1,"seq":2,"state":"done","spent_micro_usd":7,"new":1}"#;
        assert_eq!(serde_json::from_str::<Ran>(more).unwrap(), ran);
    }

    #[test]
    fn each_state_has_its_word_and_says_whether_it_is_over() {
        let states = [
            (RunState::Queued, r#""queued""#, false),
            (RunState::Running, r#""running""#, false),
            (
                RunState::Asking("Send it?".into()),
                r#"{"asking":"Send it?"}"#,
                false,
            ),
            (RunState::Done, r#""done""#, true),
            (
                RunState::Failed("no key".into()),
                r#"{"failed":"no key"}"#,
                true,
            ),
            (
                RunState::Stopped(Stop::Slept),
                r#"{"stopped":"slept"}"#,
                true,
            ),
            (
                RunState::Stopped(Stop::Alone),
                r#"{"stopped":"alone"}"#,
                true,
            ),
            (
                RunState::Stopped(Stop::OutOfTime),
                r#"{"stopped":"out_of_time"}"#,
                true,
            ),
            (RunState::Stopped(Stop::Off), r#"{"stopped":"off"}"#, true),
            (
                RunState::Stopped(Stop::KeysEnded),
                r#"{"stopped":"keys_ended"}"#,
                true,
            ),
            (
                RunState::Refused(RunRefused::CapReached),
                r#"{"refused":"cap_reached"}"#,
                true,
            ),
            (RunState::NotKnown, r#""not_known""#, true),
        ];
        for (state, text, over) in states {
            assert_eq!(serde_json::to_string(&state).unwrap(), text);
            assert_eq!(serde_json::from_str::<RunState>(text).unwrap(), state);
            assert_eq!(state.is_over(), over, "{text}");
        }
    }

    #[test]
    fn a_run_id_is_a_short_word() {
        let long = "a".repeat(MAX_RUN_CHARS);
        for (text, good) in [
            ("r1", true),
            ("AZaz09-_", true),
            (long.as_str(), true),
            (&format!("{long}a"), false),
            ("", false),
            ("a/b", false),
            ("a.b", false),
            ("å", false),
        ] {
            assert_eq!(RunId::new(text).is_some(), good, "{text:?}");
        }
    }
}

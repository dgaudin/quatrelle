// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages the server sends later in a Talk conversation: one to be scheduled ([`NewLater`],
//! checked before anything is asked), one the server has ([`TalkLater`]), and why one wasn't
//! scheduled, changed or deleted ([`LaterError`]). Pure: the time is the caller's, so it builds for
//! wasm.
//!
//! What is hostile here: the ids, texts and dates are the server's. An id is 1 to 20 digits, kept as
//! they are written (it is longer than a number a double holds) and the only thing of the server's
//! that goes back into an address ([`later_id_ok`]).

use serde::{Deserialize, Serialize};

use super::super::teams::check_ahead;
use super::{Place, RULE_NOT_TAKEN, TALK_AWAY, TIME_AHEAD};

/// The most scheduled messages read of a conversation, and the most bytes their list is read for.
pub const LATERS_MAX: usize = 100;
pub const LATER_BODY: usize = 1 << 20;

/// The message is no longer among those waiting: it was sent, or deleted elsewhere.
pub const LATER_GONE: &str = "This message is no longer scheduled";
/// Longer than the server takes.
pub const LATER_TOO_LONG: &str = "This message is longer than the server takes";
/// The answer to the scheduling was lost, and the list doesn't tell: never asked again on its own.
pub const LATER_MAYBE: &str = "It may have been scheduled: look at the list before trying again";
/// What is said beside a message the server says it couldn't send ([`TalkLater::failed`]): one that
/// went can say so too.
pub const LATER_FAILED: &str = "The server says this one wasn't sent: look at the conversation first";

/// A message to be sent later by the server, or what one of its own is to become.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewLater {
    /// As Talk writes it (a mention is `@"id"`).
    pub text: String,
    /// When it goes, in seconds since 1970.
    pub at: i64,
    /// Changing one changes neither what it answers nor its thread: only `silent` is read then.
    #[serde(default)]
    pub place: Place,
}

impl NewLater {
    /// Whether it can be asked for at `now` (seconds since 1970), on a server that takes `longest`
    /// characters: a text, a time ahead and within a year, a place the server could take.
    pub fn check(&self, now: i64, longest: usize) -> Result<(), LaterError> {
        if self.text.trim().is_empty() || !self.place.sound() {
            return Err(LaterError::Refused { status: 0 });
        }
        if self.text.chars().count() > longest.min(super::MAX_TEXT) {
            return Err(LaterError::TooLong);
        }
        check_ahead(self.at, now).map(|_| ()).map_err(|_| LaterError::Time)
    }
}

/// A message waiting on the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkLater {
    /// The server's number for it, as it writes it ([`later_id_ok`]).
    pub id: String,
    /// At most [`MAX_TEXT`](super::MAX_TEXT) characters; a mention stays written `@"id"`, the server
    /// gives no name for it.
    pub text: String,
    /// When it goes, in seconds since 1970.
    pub at: i64,
    #[serde(default)]
    pub silent: bool,
    /// A line of the message it answers.
    #[serde(default)]
    pub answers: Option<String>,
    /// The thread it goes in.
    #[serde(default)]
    pub thread: Option<i64>,
    /// Its time came and the server says it wasn't sent, which isn't always so
    /// ([`LATER_FAILED`]).
    #[serde(default)]
    pub failed: bool,
}

/// Whether `id` could be the server's number of a scheduled message: 1 to 20 digits.
pub fn later_id_ok(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// Why a message wasn't scheduled, changed or deleted, or why the list can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum LaterError {
    /// Its time is past, or too far.
    Time,
    TooLong,
    /// It is no longer there, nor may the conversation be.
    Gone,
    /// The answer was lost, and the list doesn't have it: it may come.
    MaybeMade,
    /// The server can't be reached: nothing was asked.
    Offline,
    /// 0: refused here, before anything was asked.
    Refused {
        status: u16,
    },
}

impl LaterError {
    /// What a refusal of the server's says: its status and its word (`error`; may be empty).
    pub fn of_refusal(status: u16, word: &str) -> LaterError {
        match (word, status) {
            ("send-at", _) => LaterError::Time,
            (_, 413) => LaterError::TooLong,
            (_, 404) => LaterError::Gone,
            _ => LaterError::Refused { status },
        }
    }

    /// The sentence said of it, in English (the interface translates it).
    pub fn said(self) -> &'static str {
        match self {
            LaterError::Time => TIME_AHEAD,
            LaterError::TooLong => LATER_TOO_LONG,
            LaterError::Gone => LATER_GONE,
            LaterError::MaybeMade => LATER_MAYBE,
            LaterError::Offline => TALK_AWAY,
            LaterError::Refused { .. } => RULE_NOT_TAKEN,
        }
    }
}

/// Every sentence said of scheduled messages.
pub const LATER_SAID: [&str; 7] = [TIME_AHEAD, LATER_TOO_LONG, LATER_GONE, LATER_MAYBE, TALK_AWAY, RULE_NOT_TAKEN, LATER_FAILED];

#[cfg(test)]
mod tests {
    use super::super::MAX_TEXT;
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn a_message_is_checked_before_it_is_scheduled() {
        let later = |text: &str, at: i64| NewLater { text: text.into(), at, ..NewLater::default() };
        assert_eq!(later("Hello", NOW + 60).check(NOW, MAX_TEXT), Ok(()));
        for at in [NOW, NOW - 1, 0, i64::MIN, i64::MAX, NOW + 400 * 86_400] {
            assert_eq!(later("Hello", at).check(NOW, MAX_TEXT), Err(LaterError::Time), "{at}");
        }
        assert_eq!(later(" \n", NOW + 60).check(NOW, MAX_TEXT), Err(LaterError::Refused { status: 0 }));
        assert_eq!(later("ééé", NOW + 60).check(NOW, 3), Ok(()), "counted in characters");
        assert_eq!(later("éééé", NOW + 60).check(NOW, 3), Err(LaterError::TooLong));
        // A server that says it takes more than Talk ever does isn't believed.
        assert_eq!(later(&"a".repeat(MAX_TEXT + 1), NOW + 60).check(NOW, usize::MAX), Err(LaterError::TooLong));
        let nowhere = NewLater { place: Place::answering(Some(0)), ..later("Hello", NOW + 60) };
        assert_eq!(nowhere.check(NOW, MAX_TEXT), Err(LaterError::Refused { status: 0 }));
    }

    #[test]
    fn a_scheduled_messages_id_is_digits_only() {
        assert!(later_id_ok("7") && later_id_ok("18446744073709551615"));
        for bad in ["", "123456789012345678901", "12a", "-1", " 1", "1/2", "..", "١٢"] {
            assert!(!later_id_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_refusal_of_the_server_is_read_by_its_word_then_its_status() {
        for (status, word, read) in [
            (400, "send-at", LaterError::Time),
            (413, "", LaterError::TooLong),
            (404, "actor", LaterError::Gone),
            (404, "", LaterError::Gone),
            (400, "message", LaterError::Refused { status: 400 }),
            (400, "reply-to", LaterError::Refused { status: 400 }),
            (403, "", LaterError::Refused { status: 403 }),
            (400, "a word of another day", LaterError::Refused { status: 400 }),
        ] {
            assert_eq!(LaterError::of_refusal(status, word), read, "{status} {word:?}");
        }
    }

    #[test]
    fn every_reason_has_its_sentence() {
        let all = [
            LaterError::Time,
            LaterError::TooLong,
            LaterError::Gone,
            LaterError::MaybeMade,
            LaterError::Offline,
            LaterError::Refused { status: 403 },
        ];
        assert!(all.iter().all(|e| LATER_SAID.contains(&e.said())));
        for e in all {
            assert_eq!(serde_json::from_str::<LaterError>(&serde_json::to_string(&e).unwrap()).unwrap(), e);
        }
    }
}

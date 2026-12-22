// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How the user's answer to an invitation is told to its organizer: with a few words of theirs,
//! as it is, or not at all (the calendar alone has it), as Outlook offers for each answer.

use serde::{Deserialize, Serialize};

/// The longest note an answer takes, in characters: a few paragraphs. A longer one is refused,
/// never cut.
pub const MAX_ANSWER_NOTE: usize = 8000;

/// How an answer waiting to go to the server is told ([`super::StoredEvent::reply`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnswerReply {
    /// The user's own words to the organizer (Exchange and Microsoft 365, which send the answer
    /// themselves).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The organizer isn't told: the answer is in the calendar only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// The calendar had this answer already, and it's to be sent all the same (kept without
    /// telling the organizer before, say).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// On a calendar server (CalDAV), the answer kept without telling the organizer (no message
    /// waiting says which it was: [`super::Pim::notices`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer: String,
}

impl AnswerReply {
    /// An answer sent as it is.
    pub fn is_plain(&self) -> bool {
        *self == AnswerReply::default()
    }
}

/// The user's words to an organizer as they're kept: line ends as `\n`, without the characters
/// no format carries (control characters but tabs and line ends, and the two code points XML
/// refuses), nothing blank around them.
pub fn plain_note(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let kept: String = text.chars().filter(|c| matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))).collect();
    kept.trim().to_string()
}

/// One answer given on the server, as it was sent: which meeting (its occurrence), the answer
/// and how it was told. One given again here meanwhile, or told otherwise, is still to go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerGiven {
    pub uid: String,
    pub at: Option<i64>,
    pub answer: String,
    pub reply: AnswerReply,
    pub proposed: Option<super::Proposed>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_kept_without_what_no_format_carries() {
        assert_eq!(plain_note(" \r\nLate,\r\nsorry;\r \u{0}\u{b}\u{1b}\u{fffe}]]>\t<b>\u{85}\n"), "Late,\nsorry;\n ]]>\t<b>");
        assert_eq!(plain_note("\u{7}\r\n "), "");
        assert_eq!(plain_note("שלום \u{200f}✓"), "שלום \u{200f}✓", "marks that order the text stay");
    }

    #[test]
    fn a_plain_reply_isnt_written() {
        let e = super::super::StoredEvent::default();
        assert!(!serde_json::to_string(&e).unwrap().contains("reply"));
        let quiet = super::super::StoredEvent { reply: AnswerReply { quiet: true, ..Default::default() }, ..Default::default() };
        let back: super::super::StoredEvent = serde_json::from_str(&serde_json::to_string(&quiet).unwrap()).unwrap();
        assert_eq!(back, quiet);
    }
}

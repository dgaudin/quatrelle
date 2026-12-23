// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where something sent goes in a Talk conversation, and how: the message it answers, the thread
//! it is in, the thread it begins, and whether anyone is notified. Texts, files, voice messages and
//! scheduled messages all carry one. Pure, so it builds for wasm.

use serde::{Deserialize, Serialize};

use super::super::teams::short_line;

/// The most characters of the title of a thread.
pub const PLACE_TITLE: usize = 200;

/// Where and how something sent goes in a conversation; by default at its end, and those who follow
/// it are notified.
///
/// Written beside the other fields of what is kept (`#[serde(flatten)]`), `reply_to` reads what was
/// kept before there was a place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The id of the message it answers. An answer goes where that message is, whatever `thread`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    /// The thread it goes in (the id of its first message).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    /// The title of the thread it begins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Nobody is notified of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

impl Place {
    /// An answer to the message `reply_to`, or the end of the conversation.
    pub fn answering(reply_to: Option<i64>) -> Place {
        Place { reply_to, ..Place::default() }
    }

    /// Whether the server could take it: ids above 0, a title on one line within
    /// [`PLACE_TITLE`].
    pub fn sound(&self) -> bool {
        let id = |n: Option<i64>| n.is_none_or(|n| n > 0);
        id(self.reply_to) && id(self.thread) && self.title.as_deref().is_none_or(|t| !t.is_empty() && short_line(t, PLACE_TITLE) == t)
    }

    /// What of it the server could take: the rest is let go, and what is sent goes at the end of the
    /// conversation. Whether anyone is notified stays as it was asked.
    pub fn kept(mut self) -> Place {
        self.reply_to = self.reply_to.filter(|id| *id > 0);
        self.thread = self.thread.filter(|id| *id > 0);
        self.title = self.title.map(|t| short_line(&t, PLACE_TITLE)).filter(|t| !t.is_empty());
        self
    }

    /// The thread to name when it is sent: none for an answer, which goes where its message is.
    pub fn thread_sent(&self) -> Option<i64> {
        self.thread.filter(|_| self.reply_to.is_none())
    }

    /// The title to name when it is sent: only what begins a thread has one.
    pub fn title_sent(&self) -> Option<&str> {
        self.title.as_deref().filter(|_| self.reply_to.is_none() && self.thread.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_server_would_not_take_of_a_place_is_let_go_but_never_the_silence() {
        let odd = Place { reply_to: Some(0), thread: Some(-3), title: Some(" \n ".into()), silent: true };
        assert!(!odd.sound());
        assert_eq!(odd.kept(), Place { silent: true, ..Place::default() });
        let good = Place { reply_to: Some(7), thread: Some(5), title: Some("Roof".into()), silent: false };
        assert!(good.sound());
        assert_eq!(good.clone().kept(), good);
        let wide = Place { title: Some("a\nb".repeat(300)), ..Place::default() };
        assert!(!wide.sound() && wide.kept().sound());
    }

    #[test]
    fn an_answer_goes_where_its_message_is() {
        let all = Place { reply_to: Some(7), thread: Some(5), title: Some("Roof".into()), silent: false };
        assert_eq!((all.thread_sent(), all.title_sent()), (None, None));
        let thread = Place { reply_to: None, ..all.clone() };
        assert_eq!((thread.thread_sent(), thread.title_sent()), (Some(5), None));
        assert_eq!(Place { thread: None, ..thread }.title_sent(), Some("Roof"));
        assert_eq!(Place::answering(Some(7)), Place { reply_to: Some(7), ..Place::default() });
    }

    /// What was kept before there was a place had its `reply_to` alone, at the same level.
    #[test]
    fn a_place_reads_what_was_kept_before_it() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Kept {
            local: String,
            #[serde(flatten)]
            place: Place,
        }
        let old: Kept = serde_json::from_str(r#"{"local":"l1","reply_to":42}"#).unwrap();
        assert_eq!(old.place, Place::answering(Some(42)));
        let older: Kept = serde_json::from_str(r#"{"local":"l1"}"#).unwrap();
        assert_eq!(older.place, Place::default());
        let null: Kept = serde_json::from_str(r#"{"local":"l1","reply_to":null}"#).unwrap();
        assert_eq!(null.place, Place::default());
        let now = Kept { local: "l1".into(), place: Place { reply_to: Some(42), silent: true, ..Place::default() } };
        let written = serde_json::to_string(&now).unwrap();
        assert_eq!(serde_json::from_str::<Kept>(&written).unwrap(), now);
        assert!(written.contains(r#""reply_to":42"#), "a Quatrelle of before reads it still: {written}");
    }
}

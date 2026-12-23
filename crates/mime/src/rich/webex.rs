// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Webex message's text as the common chat text, and the user's written for sending.
//!
//! What a message says comes from strangers, in up to three forms (HTML, Markdown, plain text): each is
//! cut at [`MAX_WRITTEN`] bytes before it is read, and nothing in it is ever fetched.
//!
//! What the user types is only ever text: it goes as plain text (`text`), or, once something of it has a
//! look or mentions someone, as Markdown in which every character that could mean something is escaped.
//! Only a mention that was picked is written as one.

use quatrelle_model::pim::teams::{ChatText, Mention, one_line};
use quatrelle_model::pim::webex::MAX_WRITTEN;

mod reading;
mod writing;
pub use reading::webex_text;
pub use writing::webex_write;

/// What a message says, as Webex gives it.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebexBody<'a> {
    pub html: Option<&'a str>,
    pub markdown: Option<&'a str>,
    pub text: Option<&'a str>,
    /// The ids of the people it mentions (`mentionedPeople`): what the HTML calls a mention is one only
    /// when it is of one of these.
    pub people: &'a [String],
    /// It mentions everyone (`mentionedGroups`).
    pub everyone: bool,
}

/// A message read: its text, and the mentions in it (each run's `mention` is one's `id`).
///
/// A mention's `text` is what its sender wrote over it: what is shown is the member's own name, by `user_id`
/// ([`EVERYONE`](quatrelle_model::pim::webex::assumed::EVERYONE) for everyone).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebexText {
    pub body: ChatText,
    pub mentions: Vec<Mention>,
}

/// A message as it is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebexOut {
    /// `words` are Markdown (`markdown`), or plain (`text`).
    pub markdown: bool,
    pub words: String,
}

/// What is written is longer than Webex takes ([`LONGEST`] bytes as it is sent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

/// The start of `text`, at most [`MAX_WRITTEN`] bytes of it, on a character.
fn cut(text: &str) -> &str {
    text.get(..text.floor_char_boundary(MAX_WRITTEN)).unwrap_or(text)
}

/// A name as it stands in a mention written in Markdown: on one line, without what would end the mention or
/// what Markdown would read.
fn name_of(name: &str) -> String {
    one_line(&name.replace(|c: char| c.is_control() || "<>|\\`*_[]~&".contains(c), " "))
}

#[cfg(test)]
mod tests;

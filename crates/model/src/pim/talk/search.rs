// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the server's search finds in the conversations: a message, with the conversation it is
//! in, who wrote it, a line of it and when. Pure, so it builds for wasm.

use serde::{Deserialize, Serialize};

use super::super::teams::Sender;

/// The most hits read from a page of the server's answer.
pub const MAX_HITS: usize = 50;
/// The most hits kept for an account, over all its pages.
pub const HITS_KEPT: usize = 200;
/// The fewest characters of a search.
pub const SEARCH_MIN: usize = 2;
/// The most characters of a search.
pub const SEARCH_MAX: usize = 200;
/// The most characters of a hit's title or line.
pub const HIT_TEXT: usize = 200;
/// The most characters of the cursor of a next page.
pub const CURSOR_MAX: usize = 64;
/// What is said when the server has no search of messages.
pub const SEARCH_MISSING: &str = "Search isn't available on this server";
/// What is said when a search or a page of results was asked and the server never answered.
pub const SEARCH_NO_ANSWER: &str = "The server didn't answer the search";

/// One message the search found. The conversation and the message are named by a token and an id,
/// both checked; no address of the server's is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkHit {
    /// The conversation's token.
    pub token: String,
    /// The message's id (more than 0).
    pub message: i64,
    /// What the server titles the hit with, on one line.
    pub title: String,
    /// What the server says under the title, on one line.
    pub line: String,
    /// Who wrote it, without a name: a user, a guest or one of another server; `None` when the
    /// server doesn't say (or for an app or a deleted user).
    pub actor: Option<Sender>,
    /// When it was written, in seconds since 1970; 0 when the server doesn't say.
    pub at: i64,
    /// When it expires, as a message's own ([`super::super::teams::ChatMessage::expires`]): the
    /// server's search doesn't say it, the copy does when it has the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

/// A page of what was found: the hits, and the cursor of the page after, when there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkFound {
    pub hits: Vec<TalkHit>,
    pub cursor: Option<String>,
}

/// Whether `term` can be searched for: at least [`SEARCH_MIN`] and at most [`SEARCH_MAX`]
/// characters once trimmed, none of them a control character.
pub fn term_ok(term: &str) -> bool {
    let n = term.trim().chars().count();
    (SEARCH_MIN..=SEARCH_MAX).contains(&n) && !term.chars().any(char::is_control)
}

/// Whether `cursor` is one the server could have given: 1 to [`CURSOR_MAX`] characters of
/// `A-Za-z0-9._:-`.
pub fn cursor_ok(cursor: &str) -> bool {
    (1..=CURSOR_MAX).contains(&cursor.len()) && cursor.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

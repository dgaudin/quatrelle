// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Talk says of its threads, read as hostile JSON ([`threads_of`]): those of a room
//! (`…/chat/<token>/threads/recent`), one (`…/threads/<id>`), those the user follows
//! (`…/chat/subscribed-threads`).
//!
//! Not written yet: nothing is read.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::NOT_YET;
use quatrelle_model::pim::teams::{ChatMessage, ThreadSummary};

/// A thread as Talk says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadSaid {
    /// Its room's token.
    pub token: String,
    /// Within the model's bounds; `fresh` and `own` are for who knows what was seen, and who the user
    /// is.
    pub summary: ThreadSummary,
    /// Its first message as it is now, and its last one: the server may give neither.
    pub first: Option<ChatMessage>,
    pub last: Option<ChatMessage>,
}

/// The threads of an answer (a list, or one alone), in its order: each of a plain room and number,
/// once, at most [`FOLLOWED_PAGE`](quatrelle_model::pim::talk::FOLLOWED_PAGE) of them. A fuzz target.
pub fn threads_of(_body: &[u8]) -> Result<Vec<ThreadSaid>, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room, by kind ([`Job::Shared`]): the newest of each, then a page of one.
//!
//! Not written yet: nothing is asked of the server.
//!
//! [`Job::Shared`]: quatrelle_model::pim::talk::Job::Shared

use quatrelle_model::pim::talk::{NOT_YET, SharedAnswer, SharedKind};
use quatrelle_model::pim::teams::ChatMessage;

use super::*;

/// The newest messages of each kind of a `…/share/overview` answer for room `token`, within the
/// bounds of the model. A fuzz target.
pub fn overview_of(_body: &[u8], _token: &str) -> Result<SharedAnswer, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

/// The messages of a `…/share` answer for room `token` (an object by id, or an array), the newest
/// first, within the bounds of the model. A fuzz target.
pub fn shared_of(_body: &[u8], _token: &str) -> Result<Vec<ChatMessage>, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

impl Worker {
    /// What was shared in `room` (a token or a row's id): the newest of each kind, or a page of
    /// `kind`, those before the message `before`.
    pub(in super::super) fn shared_job(&mut self, room: &str, ask: u64, kind: Option<SharedKind>, _before: Option<i64>) {
        let room = token_of(room).unwrap_or_else(|| room.to_string());
        self.emit(Event::SharedCame { account: self.account.clone(), room, ask, kind, result: Err(NOT_YET.into()) });
    }
}

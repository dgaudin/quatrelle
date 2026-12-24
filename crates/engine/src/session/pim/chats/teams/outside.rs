// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who writes to the user for the first time from another organisation, until they are accepted
//! ([`ChatRow::stranger`]). Teams has a barrier of its own, which Graph doesn't show: this one is
//! Quatrelle's.
//!
//! What is protected here, whatever the window draws: until the user accepts them, nothing goes to a
//! stranger (a message, a reaction, a call: each would tell them that somebody is there), and nothing they
//! sent is opened (a file, a picture from elsewhere). Who is one isn't written yet: no row says so, and there
//! is nobody to accept.

use super::*;

/// The refusal of what a stranger's conversation doesn't allow.
pub const TEAMS_STRANGER: &str = "someone outside your organization began this conversation: accept them first";

impl TeamsState {
    /// Refused when `chat` is a stranger's, not accepted yet.
    pub(crate) fn past_the_barrier(&self, chat: &str) -> Result<(), CmdError> {
        match self.row(chat) {
            Some(r) if r.stranger => Err(CmdError::Disabled(TEAMS_STRANGER.into())),
            _ => Ok(()),
        }
    }
}

impl Session {
    /// Whoever wrote to the user from outside in `chat` accepted ([`teams::Job::Vet`]): their links and
    /// files come on, and they can be answered. Not written yet.
    pub(crate) fn teams_accept(&mut self, _chat: &str) -> Result<(), CmdError> {
        Err(CmdError::Disabled(TEAMS_NOT_YET.into()))
    }
}

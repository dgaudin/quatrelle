// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A new one-to-one conversation: who the directory finds, and its first message, which makes it. Not
//! written yet: nobody is looked for, and none begins.

use quatrelle_mime::Typed;
use quatrelle_model::pim::teams::{NotCreated, Person as Found};
use quatrelle_model::pim::webex::DirectTo;

use super::super::Created;
use super::*;

/// Who the directory found for the query last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebexFound {
    pub ask: u64,
    pub query: String,
    pub people: Vec<Found>,
    /// The directory couldn't be asked.
    pub failed: bool,
    /// The answer is waited for.
    pub waiting: bool,
}

/// Where the first message of a new conversation stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebexStarting {
    Waiting { local: String },
    Failed { why: NotCreated },
}

impl Session {
    /// `query` looked up in the organisation's directory: the ask's number (0: emptied, nothing asked).
    pub(crate) fn webex_search_people(&mut self, _query: &str) -> Result<u64, CmdError> {
        Err(not_yet())
    }

    /// `typed` written to `to`: in the conversation there is with them, opened, else in one made with it.
    pub(crate) fn webex_start_with(&mut self, _to: DirectTo, _typed: &Typed) -> Result<Created, CmdError> {
        Err(not_yet())
    }

    /// The conversation just made, once, for the window to show.
    pub fn take_webex_started(&mut self) -> Option<String> {
        self.webex_chats.reading.started.take()
    }
}

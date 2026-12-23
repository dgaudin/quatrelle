// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a room its moderators change ([`Job::Rule`]): asked now or never, one call (two
//! to open it to guests with a password on an older Talk), and the room the server gives back in
//! place of the one kept. Nothing of them is ever written: they wait nowhere, and a password goes
//! in a buffer that is wiped.
//!
//! Not written yet: nothing is asked of the server.
//!
//! [`Job::Rule`]: quatrelle_model::pim::talk::Job::Rule

use quatrelle_model::pim::talk::{RoomRule, RuleError};

use super::super::super::worker::token_of;
use super::super::*;

impl Worker {
    /// `rule` made one of `room`'s (a token or a row's id).
    pub(in super::super::super) fn rule_job(&mut self, room: &str, ask: u64, _rule: &RoomRule) {
        let room = token_of(room).unwrap_or_else(|| room.to_string());
        self.emit(Event::RuleDone { account: self.account.clone(), room, ask, result: Err(RuleError::Refused { status: 0 }) });
    }
}

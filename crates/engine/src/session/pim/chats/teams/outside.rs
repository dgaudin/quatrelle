// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who writes to the user for the first time from another organisation, until they are accepted
//! ([`ChatRow::stranger`]). Not written yet: nobody is a stranger, so there is nobody to accept.

use super::*;

impl Session {
    /// Whoever wrote to the user from outside in `chat` accepted ([`teams::Job::Vet`]): their links and
    /// files come on, and they can be answered. Not written yet.
    pub(crate) fn teams_accept(&mut self, _chat: &str) -> Result<(), CmdError> {
        Err(CmdError::Disabled(TEAMS_NOT_YET.into()))
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Webex command an AI agent asks for would do, as things are, in the terms Talk's are said in
//! ([`AgentTalk`]). Not written yet: the window says the command and its params as they are.

use super::super::AgentTalk;
use super::*;

impl Session {
    /// What the Webex command `id` (`webex.send`), run with `v`, would do; none for one that nothing is
    /// said of here.
    pub(in crate::session::pim::chats) fn agent_webex(&self, _id: &str, _v: &serde_json::Value) -> Option<AgentTalk> {
        None
    }
}

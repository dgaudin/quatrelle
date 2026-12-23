// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Webex worker reports. An event of another start than the last (`run`) is let go: a worker
//! that is ending, or one started before, still says what it had to. For now, where the connection
//! stands; the rest is written with what shows it.

use quatrelle_model::pim::webex::Event;

use super::*;

impl Session {
    /// An event of the worker's start `run`.
    pub fn webex_apply(&mut self, run: u64, event: Event) {
        if self.webex_chats.running.is_none() || run != self.webex_chats.run {
            return;
        }
        match event {
            Event::Status { status, again } => (self.webex_chats.status, self.webex_chats.again) = (status, again),
            Event::Chats { .. }
            | Event::Kept { .. }
            | Event::Gone { .. }
            | Event::Opened { .. }
            | Event::Messages { .. }
            | Event::Changed { .. }
            | Event::Outbox { .. }
            | Event::News { .. }
            | Event::People { .. }
            | Event::Started { .. }
            | Event::File { .. } => {}
        }
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is announced of the new messages the worker reports. Not written yet: nothing is.

use super::*;

impl Session {
    /// The announcements due, for the window to show (it takes them each frame).
    pub fn take_webex_announcements(&mut self) -> Vec<TeamsAnnouncement> {
        self.webex_chats.announcer.queue.drain(..).collect()
    }

    /// When the next announcement held is due, in Unix seconds (the window looks again then).
    pub fn webex_next_announcement(&self) -> Option<i64> {
        self.webex_chats.announcer.next_due(self.clock.now)
    }
}

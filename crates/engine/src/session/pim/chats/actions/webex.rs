// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's entries: what a space and a message offer. What Webex doesn't know of (how far a space is
//! read, a favourite, its notifications, a mute) is kept on this computer (`local`). Not written yet:
//! only the filter of the list is offered.

use serde_json::json;

use super::*;

use ActionGroup as G;
use ChatActionId as A;

impl Session {
    /// Webex's entries for the space `chat`, in the order of the menu.
    pub(super) fn webex_actions(&self, _chat: Option<&str>) -> Vec<ChatAction> {
        let ready = self.webex_unavailable().is_none();
        vec![ChatAction::new(A::Filter, Some("webex.filter"), json!({"filter": self.webex_chats.filter.code()}), G::View, ready)]
    }

    /// Webex's entries for message `message` of the open space `chat`, in the order of its menu.
    pub(super) fn webex_message_actions(&self, _chat: &str, _message: &str) -> Vec<ChatAction> {
        Vec::new()
    }
}

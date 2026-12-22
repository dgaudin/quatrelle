// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of the fake Nextcloud's rooms: a group's conversation made with them, someone added
//! or taken out, a moderator made or unmade.

use super::*;

/// How the fake makes groups' conversations and takes people in.
#[derive(Clone, Debug, Default)]
pub struct Membership {
    /// The user can't make groups' conversations (`config.conversations.can-create` is false).
    pub no_groups: bool,
    /// People of other servers can't be added (`config.federation` says so).
    pub no_federation: bool,
}

/// Whether `body` asks for a group's conversation (`roomType` 2, in JSON).
pub(super) fn is_group(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|v| v["roomType"] == 2)
}

impl ChatRoom {
    /// Participant `i`'s number and role (`participantType`): those set, else its place and 3.
    pub(super) fn attendee(&self, i: usize) -> (i64, u8) {
        self.attendees.get(i).copied().unwrap_or((i64::try_from(i).unwrap_or(0) + 1, 3))
    }
}

impl Data {
    /// Whether this write is about a room's people: `rest` is the path after `…/v4/room/`.
    pub(super) fn is_member_write(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            [token, "participants"] => !token.is_empty() && method == "POST",
            [token, "attendees"] => !token.is_empty() && method == "DELETE",
            [token, "moderators"] => !token.is_empty() && matches!(method, "POST" | "DELETE"),
            _ => false,
        }
    }

    /// `POST …/room` for a group's conversation.
    pub(super) fn make_group(&mut self, _body: &[u8]) -> (u16, Value) {
        if self.chat.membership.no_groups {
            return rooms::error(403, "permissions");
        }
        ocs(405, json!({}))
    }

    /// Someone added to room `token`, taken out of it, or made or unmade a moderator: `what` is
    /// `participants`, `attendees` or `moderators`.
    pub(super) fn member_call(&mut self, _method: &str, token: &str, _what: &str, _sent: &[(String, String)], _body: &[u8]) -> (u16, Value) {
        let Some(room) = self.chat.rooms.iter().find(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        if !room.moderated() {
            return ocs(403, json!({}));
        }
        ocs(405, json!({}))
    }
}

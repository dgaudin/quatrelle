// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of the fake Nextcloud's rooms their moderators change: guests, the password,
//! read-only, the waiting room, how long messages last, who writes to everyone, whom it is open to.
//! What a room is set to is in [`ChatRoom`]; each setting is coupled to its feature, but for the
//! guests and the password.
//!
//! Not written yet: 501 to all of them.

use super::rooms::error;
use super::*;

/// How the fake takes a change of a room's settings.
#[derive(Clone, Debug, Default)]
pub struct RuleBook {
    /// The next change is answered with this status and this word (`error`), nothing changed.
    pub refuse_next: Option<(u16, &'static str)>,
}

/// The feature a setting needs, by the path after the room's token; none: not a setting.
fn feature_of(method: &str, rest: &[&str]) -> Option<&'static str> {
    match (method, rest) {
        ("POST" | "DELETE", ["public"]) | ("PUT", ["password"]) => Some(""),
        ("PUT", ["read-only"]) => Some("read-only-rooms"),
        ("PUT", ["webinar", "lobby"]) => Some("webinary-lobby"),
        ("POST", ["message-expiration"]) => Some("message-expiration"),
        ("PUT", ["mention-permissions"]) => Some("mention-permissions"),
        ("PUT", ["listable"]) => Some("listable-rooms"),
        _ => None,
    }
}

impl Data {
    /// Whether this write is one of these settings: `rest` is the path after `…/v4/room/`.
    pub(super) fn is_rule_write(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            [token, what @ ..] => !token.is_empty() && feature_of(method, what).is_some(),
            [] => false,
        }
    }

    /// A change of a setting of room `token`, `rest` the path after it.
    pub(super) fn rule_call(&mut self, method: &str, token: &str, rest: &[&str], _sent: &[(String, String)], _body: &[u8]) -> (u16, Value) {
        let Some(room) = self.chat.rooms.iter().find(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        if feature_of(method, rest).is_none_or(|f| self.lacks(f)) {
            return ocs(404, json!({}));
        }
        if !room.moderated() {
            return ocs(403, json!({}));
        }
        match self.chat.rules.refuse_next.take() {
            Some((status, why)) => error(status, why),
            None => ocs(501, json!({})),
        }
    }
}

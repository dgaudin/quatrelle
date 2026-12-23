// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations the fake Nextcloud opens to its users: listed (`…/v4/listed-room`), joined and
//! their session ended (`POST` and `DELETE …/room/<token>/participants/active`); and the user's
//! conversation with themself (`GET …/room/note-to-self`). Coupled to the features `listable-rooms`
//! and `note-to-self`.
//!
//! Not written yet: 501 to all of them.

use super::*;

/// How the fake lets the user in.
#[derive(Clone, Debug, Default)]
pub struct Doors {
    /// The next call is answered with this status, nobody let in.
    pub refuse_next: Option<u16>,
}

impl Data {
    /// Whether this call is one of these: `rest` is the path after `…/api/`.
    pub(super) fn is_entering(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            ["v4", "listed-room"] | ["v4", "room", "note-to-self"] => method == "GET",
            ["v4", "room", token, "participants", "active"] => !token.is_empty() && matches!(method, "POST" | "DELETE"),
            _ => false,
        }
    }

    /// One of these calls, `parts` its path after `…/api/v4/`. The request itself, with its
    /// `Cookie`, is the last of [`Data::calls`].
    pub(super) fn entering_call(&mut self, _method: &str, parts: &[&str], _sent: &[(String, String)]) -> (u16, Value) {
        let feature = match parts {
            ["listed-room"] => "listable-rooms",
            ["room", "note-to-self"] => "note-to-self",
            _ => "",
        };
        if self.lacks(feature) {
            return ocs(404, json!({}));
        }
        ocs(self.chat.doors.refuse_next.take().unwrap_or(501), json!({}))
    }
}

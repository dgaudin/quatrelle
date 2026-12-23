// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of the fake Nextcloud's rooms (`GET …/v1/room/<token>/avatar`): what a test puts
//! there, given as it is (any status, type and bytes, or a redirect). What the room says of its
//! avatar is in [`ChatRoom`]. Coupled to the feature `avatar`.

use std::collections::BTreeMap;

use super::*;

/// The avatars there are.
#[derive(Clone, Debug, Default)]
pub struct Avatars {
    /// What each room's is answered with, by token; a room with none is a 404.
    pub given: BTreeMap<String, FakePreview>,
}

impl Data {
    /// The avatar of room `token`, as raw bytes (in `raw_out`).
    pub(super) fn avatar_call(&mut self, token: &str) -> (u16, Value) {
        let there = self.chat.rooms.iter().any(|r| r.token == token && !r.gone);
        let Some(found) = self.chat.avatars.given.get(token).filter(|_| there && !self.lacks("avatar")).cloned() else {
            return ocs(404, json!({}));
        };
        if let Some(location) = found.location {
            self.headers_out.push(("Location".into(), location));
        }
        self.raw_out = Some((found.content_type, found.bytes));
        (found.status, Value::Null)
    }
}

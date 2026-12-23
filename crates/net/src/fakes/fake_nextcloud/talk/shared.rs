// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the fake Nextcloud's rooms share, by kind: the first of each (`…/share/overview`), then a
//! page of one (`…/share`, its `objectType` another than `pinned`, which is `pins.rs`'s). Coupled to
//! the feature `rich-object-list-media`.
//!
//! Not written yet: 501 to both.

use super::*;

/// How the fake lists what is shared.
#[derive(Clone, Debug, Default)]
pub struct SharedLists {
    /// The next list is answered with this status.
    pub refuse_next: Option<u16>,
}

impl Data {
    /// `GET …/chat/<token>/share/overview` of the room at `at`.
    pub(super) fn share_overview(&mut self, at: usize, _sent: &[(String, String)]) -> (u16, Value) {
        self.no_list(at)
    }

    /// `GET …/chat/<token>/share?objectType=…` of the room at `at`.
    pub(super) fn share_items(&mut self, at: usize, _sent: &[(String, String)]) -> (u16, Value) {
        self.no_list(at)
    }

    fn no_list(&mut self, at: usize) -> (u16, Value) {
        if self.lacks("rich-object-list-media") {
            return ocs(404, json!({}));
        }
        if self.chat.rooms.get(at).is_none_or(|r| r.lobby && !r.moderated()) {
            return ocs(412, json!({}));
        }
        ocs(self.chat.shared.refuse_next.take().unwrap_or(501), json!({}))
    }
}

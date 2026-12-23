// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of a fake Nextcloud's conversation put in a folder of its own, in Talk's two calls:
//! `POST …/chat/<token>/attachment/folder` says where, a `PUT` puts the file there (`webdav.rs`), and
//! `POST …/chat/<token>/attachment` moves it and writes its message. A server set otherwise
//! ([`Chat::no_subfolders`]) answers 501 to both, as Talk does.
//!
//! Not written yet: 501 to both.

use super::*;

/// How the fake takes the files of a conversation's own folder.
#[derive(Debug, Default)]
pub struct Attachments {
    /// The next of the two calls is answered with this status, nothing done.
    pub refuse_next: Option<u16>,
}

impl Data {
    /// A `POST` to `…/chat/<token>/attachment` of the room at `at` (`folder`: to
    /// `…/attachment/folder`), its body in JSON.
    pub(in super::super) fn attachment_call(&mut self, at: usize, _folder: bool, _body: &[u8]) -> (u16, Value) {
        if self.chat.rooms.get(at).is_none_or(|r| r.read_only) {
            return ocs(403, json!({}));
        }
        if let Some(status) = self.dav.attachments.refuse_next.take() {
            return ocs(status, json!({}));
        }
        ocs(501, json!({}))
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of conversations ([`Job::Avatar`]): asked of the user's own server for the rows the
//! window shows, an image by its first bytes, or the emoji an SVG is made of. The SVG itself is
//! never drawn.
//!
//! Not written yet: every room is said to have none that can be shown.
//!
//! [`Job::Avatar`]: quatrelle_model::pim::talk::Job::Avatar

use std::collections::BTreeSet;

use quatrelle_model::pim::talk::{AvatarLook, avatar_version_ok};

use super::*;

/// The avatars asked for, in memory only.
#[derive(Default)]
pub(in super::super) struct Avatars {
    /// Being fetched: (room, version), as the engine named them.
    running: BTreeSet<(String, String)>,
}

/// The emoji an avatar drawn as an SVG shows, when that is all its first text is; none for anything
/// else (a word, a script, a document type, one longer than
/// [`AVATAR_SVG`](quatrelle_model::pim::talk::AVATAR_SVG)). A fuzz target.
pub fn avatar_emoji_of(_svg: &[u8]) -> Option<String> {
    None
}

impl Worker {
    /// The avatar of `room` (a token or a row's id) at `version`, fetched on a thread of its own.
    pub(in super::super) fn avatar_job(&mut self, room: &str, version: String) {
        let sound = token_of(room).is_some() && avatar_version_ok(&version);
        if sound && !self.avatars.running.insert((room.to_string(), version.clone())) {
            return;
        }
        let _ = self.tx.send(Msg::Avatar { room: room.into(), version, result: Ok((AvatarLook::None, Vec::new())) });
    }

    /// What an avatar's thread found: told to the engine, and the next one started.
    pub(in super::super) fn avatar_came(&mut self, room: String, version: String, result: Result<(AvatarLook, Vec<u8>), NextcloudError>) {
        self.avatars.running.remove(&(room.clone(), version.clone()));
        let (look, bytes) = match result {
            Ok((look, bytes)) => (Some(look), bytes),
            Err(e) => {
                self.trouble_unless_refused(&e);
                (None, Vec::new())
            }
        };
        self.emit(Event::Avatar { account: self.account.clone(), room, version, look, bytes });
    }
}

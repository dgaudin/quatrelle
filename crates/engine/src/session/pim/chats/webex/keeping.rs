// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A space's settings (a favourite, its notifications, a mute): Webex doesn't know of them, they are kept
//! on this computer, by the worker, in its copy. Not written yet: none changes.

use quatrelle_model::pim::teams::{ChatSetting, LocalChat};

use super::*;

/// What `keeping.rs` keeps.
#[derive(Default)]
pub(super) struct Keeping {
    /// The settings of the spaces that have some, by space.
    pub(super) local: HashMap<String, LocalChat>,
}

impl WebexChats {
    /// The settings of `chat` kept on this computer; none: as it is at first.
    pub fn local(&self, chat: &str) -> Option<&LocalChat> {
        self.keeping.local.get(chat)
    }
}

impl Session {
    /// A setting of `chat` kept on this computer.
    pub(crate) fn webex_keep(&mut self, _chat: &str, _setting: ChatSetting) -> Result<(), CmdError> {
        Err(not_yet())
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message the server replaced by a copy (its subject changed on IMAP or JMAP, issue #392):
//! its window stays the same window, where it was, with its find bar, its dialog and, in the
//! browser, its page; only the message it shows is the copy now.

use std::collections::HashMap;

use crate::*;

/// The window message `key` is shown in: the one it was opened in, gone on to it from another
/// message (issue #391), followed to its copy, or one of its own.
pub(super) fn message_viewport(window_of: &HashMap<String, egui::ViewportId>, key: &MessageKey) -> egui::ViewportId {
    let id = key.to_id();
    window_of.get(&id).copied().unwrap_or_else(|| egui::ViewportId::from_hash_of(("message-window", id)))
}

impl MailApp {
    /// What's kept by message for its window follows the messages replaced since the last frame;
    /// the windows closed since are let go.
    pub(crate) fn windows_follow_replaced(&mut self) {
        for (from, to) in self.session.take_replaced() {
            let id = message_viewport(&self.ui.window_of, &from);
            self.ui.window_of.remove(&from.to_id());
            if self.session.windows.iter().any(|w| w.key == to) {
                self.ui.window_of.insert(to.to_id(), id);
            }
            if self.ui.page_message.as_ref() == Some(&from) {
                self.ui.page_message = Some(to.clone());
            }
            if let Some((k, _)) = self.ui.window_dialog.as_mut()
                && *k == from
            {
                *k = to.clone();
            }
            self.ui.find.follow(&from, &to);
        }
        let windows = &self.session.windows;
        self.ui.window_of.retain(|k, _| windows.iter().any(|w| w.key.to_id() == *k));
    }
}

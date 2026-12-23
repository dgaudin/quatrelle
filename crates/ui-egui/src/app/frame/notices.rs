// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done on the desktop's notifications of conversations (Talk's and Teams'): clicked, the
//! window comes forward at the message; "Reply" gives the keyboard to its box too; "Mark as read"
//! only marks it.
//!
//! What is hostile here: a notification outlives what it was about, so a conversation no longer
//! listed only brings its module forward, and nothing is marked in it.

use quatrelle_engine::ChatService;

use crate::*;

impl MailApp {
    /// Every wake: what was done on the conversations' notifications since the last.
    pub(crate) fn chat_notices(&mut self, ctx: &egui::Context) {
        for (spot, what) in self.services.take_chat_answers() {
            ctx.request_repaint();
            let listed = match spot.service {
                ChatService::Talk => self.session.talk_chats.row(&spot.chat).is_some(),
                ChatService::Teams => self.session.teams.has_chat(&spot.chat),
            };
            if what == ChatNoteAction::Read {
                if listed {
                    self.mark_chat_read(&spot);
                }
                continue;
            }
            self.show_chat(ctx, &spot, listed);
            if listed && what == ChatNoteAction::Reply {
                self.ui.write_in = Some(spot.chat);
            }
        }
    }

    /// As the conversation's menu does it; nothing when it has nothing unread any more.
    fn mark_chat_read(&mut self, spot: &ChatSpot) {
        use quatrelle_engine::ChatActionId::MarkRead;
        let entry = self.session.chat_actions(spot.service, Some(&spot.chat)).into_iter().find(|a| a.id == MarkRead && a.possible);
        if let Some((command, params)) = entry.and_then(|a| Some((a.command?, a.params))) {
            self.run(command, params);
        }
    }

    /// The window forward, at this conversation's message.
    pub(crate) fn show_chat(&mut self, ctx: &egui::Context, spot: &ChatSpot, listed: bool) {
        self.bring_forward(ctx);
        self.ui.backstage = None;
        let (module, at_message) = match spot.service {
            // What Talk names a message by is a number; anything else stands for a notification.
            ChatService::Talk => ("talk", spot.message.parse::<i64>().is_ok_and(|m| m > 0)),
            ChatService::Teams => ("conversations", !spot.message.is_empty()),
        };
        self.act(Action::Run("view.module", json!({"name": module})));
        if !listed {
            return;
        }
        let (command, params) = match (spot.service, at_message) {
            (ChatService::Talk, true) => ("talk.openHit", json!({"chat": spot.chat, "message": spot.message})),
            (ChatService::Teams, true) => ("teams.open", json!({"chat": spot.chat, "message": spot.message})),
            (ChatService::Talk, false) => ("talk.open", json!({"chat": spot.chat})),
            (ChatService::Teams, false) => ("teams.open", json!({"chat": spot.chat})),
        };
        self.act(Action::Run(command, params));
    }

    /// "Reply" on a notification: the keyboard goes to the conversation's box, asked for until the
    /// box is drawn and has it; let go once another conversation is shown.
    pub(super) fn keyboard_to_box(&mut self, ctx: &egui::Context) {
        let Some(chat) = self.ui.write_in.as_deref() else { return };
        let open = match self.session.module {
            Module::Talk => self.session.talk_chats.open.as_deref(),
            Module::Conversations => self.session.teams.open.as_deref(),
            _ => None,
        };
        let id = chat_box(&self.ui.conversations.reading.key(chat));
        if open != Some(chat) || ctx.memory(|m| m.has_focus(id)) {
            self.ui.write_in = None;
            return;
        }
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// The text box of a conversation, by its draft's key (as `conversations/writing.rs` names it: a
/// test writes in it).
fn chat_box(key: &str) -> egui::Id {
    egui::Id::unique(("teams-box", key))
}

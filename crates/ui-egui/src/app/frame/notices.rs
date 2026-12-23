// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done on the desktop's notifications of conversations (Talk's and Teams'): clicked, the
//! window comes forward at the message; "Reply" gives the keyboard to its box too; "Mark as read"
//! only marks it, up to its message. And, while File › Options › Notifications is shown, whether the desktop hides
//! them, asked of it once as the page opens.
//!
//! What is hostile here: a notification outlives what it was about, so a conversation no longer
//! listed only brings its module forward, and nothing is marked in it.

use quatrelle_engine::ChatService;

use crate::*;

/// Whether the desktop hides the notifications, for the page that says so.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DesktopLook {
    asked: bool,
    pub(crate) hidden: Option<NoticesHidden>,
}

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

    /// Up to the notification's message, as the conversation's menu marks the whole of it: what came
    /// since, which may never have been announced, stays unread. Nothing when the conversation has
    /// nothing unread any more, nor for a notification about no message.
    fn mark_chat_read(&mut self, spot: &ChatSpot) {
        use quatrelle_engine::ChatActionId::MarkRead;
        if !spot.names_message() {
            return;
        }
        let entry = self.session.chat_actions(spot.service, Some(&spot.chat)).into_iter().find(|a| a.id == MarkRead && a.possible);
        if let Some((command, mut params)) = entry.and_then(|a| Some((a.command?, a.params))) {
            if let Some(p) = params.as_object_mut() {
                p.insert("message".into(), json!(spot.message));
            }
            self.run(command, params);
        }
    }

    /// The window forward, at this conversation's message.
    pub(crate) fn show_chat(&mut self, ctx: &egui::Context, spot: &ChatSpot, listed: bool) {
        self.bring_forward(ctx);
        self.ui.backstage = None;
        let module = match spot.service {
            ChatService::Talk => "talk",
            ChatService::Teams => "conversations",
        };
        let at_message = spot.names_message();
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

    /// The desktop asked once as the Notifications page opens, away from the window; its answer
    /// taken when it comes. The page closed, the next opening asks again.
    pub(super) fn look_at_desktop(&mut self) {
        if !self.ui.backstage.as_ref().is_some_and(backstage::Backstage::shows_notifications) {
            self.ui.desktop_look = DesktopLook::default();
            return;
        }
        if !std::mem::replace(&mut self.ui.desktop_look.asked, true) {
            self.services.ask_notices_hidden();
        }
        self.ui.desktop_look.hidden = self.services.notices_hidden();
    }
}

/// The text box of a conversation, by its draft's key (as `conversations/writing.rs` names it: a
/// test writes in it).
fn chat_box(key: &str) -> egui::Id {
    egui::Id::unique(("teams-box", key))
}

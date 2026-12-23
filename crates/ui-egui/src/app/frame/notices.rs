// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done on the desktop's notifications of conversations (Talk's, Teams' and Webex's): clicked, the
//! window comes forward at the message, in its thread when it answers in one; "Reply" gives the keyboard
//! to the box there too; "Mark as read" only marks the conversation, up to that message. And, while File ›
//! Options › Notifications is shown, whether the desktop hides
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
            let listed = self.session.chat_row(spot.service, &spot.chat).is_some();
            if what == ChatNoteAction::Read {
                if listed {
                    self.mark_chat_read(&spot);
                }
                continue;
            }
            self.show_chat(ctx, &spot, listed);
            if listed && what == ChatNoteAction::Reply {
                // In its thread, once that one is open; the conversation's box otherwise.
                let thread = self.session.talk_chats.thread.as_ref().map(|t| t.root.to_string());
                let there = spot.thread.filter(|t| spot.service == ChatService::Talk && thread.as_ref() == Some(t));
                self.ui.write_in = Some(there.map_or_else(|| spot.chat.clone(), |root| conversations::thread_draft(&spot.chat, &root)));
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
        let at_message = spot.names_message();
        self.act(Action::Run("view.module", json!({"name": spot.service.module()})));
        if !listed {
            return;
        }
        // Said in a thread: the conversation, then the thread, at the message. A server that has no
        // threads any more, or a notification that names something else, opens the conversation.
        let number = |t: &String| t.parse::<i64>().is_ok_and(|n| n > 0);
        if let Some(root) =
            spot.thread.as_ref().filter(|t| spot.service == ChatService::Talk && number(t) && self.session.talk_can_threads(&spot.chat))
        {
            let mut params = json!({"chat": spot.chat, "thread": root});
            if at_message {
                params["message"] = json!(spot.message);
            }
            self.act(Action::Run("talk.openThread", params));
            if self.session.talk_chats.thread.as_ref().is_some_and(|t| t.root.to_string() == *root) {
                return;
            }
        }
        let (command, params) = match (spot.service, at_message) {
            (ChatService::Talk, true) => ("talk.openHit", json!({"chat": spot.chat, "message": spot.message})),
            (ChatService::Teams, true) => ("teams.open", json!({"chat": spot.chat, "message": spot.message})),
            (ChatService::Talk, false) => ("talk.open", json!({"chat": spot.chat})),
            (ChatService::Teams, false) => ("teams.open", json!({"chat": spot.chat})),
            (ChatService::Webex, _) => ("webex.open", json!({"chat": spot.chat})),
        };
        self.act(Action::Run(command, params));
        // Webex's spaces open at their last messages: the screen goes to this one among them.
        if at_message && spot.service == ChatService::Webex && self.session.webex_chats.open.as_deref() == Some(&spot.chat) {
            crate::panes::webex::go_to(&mut self.ui.conversations, &spot.chat, &spot.message);
        }
    }

    /// "Reply" on a notification: the keyboard goes to the conversation's box, asked for until the
    /// box is drawn and has it; let go once another conversation is shown.
    pub(super) fn keyboard_to_box(&mut self, ctx: &egui::Context) {
        // The box is named by its draft: the conversation's, or that of the thread beside it.
        let Some(key) = self.ui.write_in.as_deref() else { return };
        let open = ChatService::of_module(self.session.module).and_then(|service| self.session.chat_open(service));
        let thread = self.session.talk_chats.thread.as_ref().filter(|_| self.session.module == Module::Talk).map(|t| t.root.to_string());
        let here = |chat: &str| {
            self.ui.conversations.reading.key(chat) == key || thread.as_ref().is_some_and(|root| conversations::thread_draft(chat, root) == key)
        };
        let id = chat_box(key);
        if !open.is_some_and(here) || ctx.memory(|m| m.has_focus(id)) {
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

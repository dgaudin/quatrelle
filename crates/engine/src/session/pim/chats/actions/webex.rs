// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's entries: what a space and a message offer. What Webex doesn't know of (how far a space is
//! read, a favourite, its notifications, a mute) is kept on this computer (`local`), of any space listed,
//! even one that can't be read here. A conversation of two opens, and is called, in the Webex application,
//! once the other person's address is known.
//!
//! A message, as the bar over it: nothing on a system line, a message deleted, that can't be shown or
//! being deleted; answering in a space that can be written in; its text copied; one's own edited or
//! deleted ([`Session::webex_editable`], [`Session::webex_deletable`]). Webex tells nothing of the
//! reactions: none is offered.

use quatrelle_model::pim::teams::{ChatKind, MessageKind, NotifyLevel, OutKind};
use quatrelle_model::pim::webex::{MayWrite, app_address};
use serde_json::json;

use super::super::common::chat_change_in;
use super::*;

use ActionGroup as G;
use ChatActionId as A;

impl Session {
    /// Webex's entries for the space `chat`, in the order of the menu.
    pub(super) fn webex_actions(&self, chat: Option<&str>) -> Vec<ChatAction> {
        let ready = self.webex_unavailable().is_none();
        let row = chat.filter(|_| ready).and_then(|c| self.webex_chats.row(c));
        let aimed = row.map(|r| r.id.as_str());
        let kept = aimed.and_then(|c| self.webex_chats.local(c));
        let p = |v: Value| if aimed.is_some() { with_chat(aimed, v) } else { json!({}) };
        let here = |id: ChatActionId, command: &'static str, params: Value, group: ActionGroup| {
            ChatAction::new(id, Some(command), p(params), group, aimed.is_some()).kept_here()
        };
        let level = kept.map_or(NotifyLevel::Default, |c| c.level);
        let muted = kept.is_some_and(|c| c.muted_until > self.clock.now);
        // Nothing of the sample's is handed to the real application.
        let reached = !self.sample_webex() && row.is_some_and(|r| r.kind == ChatKind::OneOnOne && r.link.as_deref().and_then(app_address).is_some());
        vec![
            ChatAction::new(A::NewChat, None, json!({}), G::New, ready),
            if row.is_none_or(|r| r.unread > 0) {
                here(A::MarkRead, "webex.setRead", json!({"read": true}), G::Read)
            } else {
                here(A::MarkUnread, "webex.setRead", json!({"read": false}), G::Read)
            },
            if row.is_some_and(|r| r.favorite) {
                here(A::Unfavorite, "webex.setFavorite", json!({"on": false}), G::Local)
            } else {
                here(A::Favorite, "webex.setFavorite", json!({"on": true}), G::Local)
            },
            here(A::Notifications, "webex.setNotify", json!({"level": level.code()}), G::Local),
            if muted { here(A::Unmute, "webex.mute", json!({"until": 0}), G::Local) } else { here(A::Mute, "webex.mute", json!({}), G::Local) },
            ChatAction::new(A::OpenInWebex, Some("webex.openInWebex"), p(json!({})), G::Share, reached),
            ChatAction::new(A::CallInWebex, Some("webex.call"), p(json!({})), G::Call, reached),
            ChatAction::new(A::Filter, Some("webex.filter"), json!({"filter": self.webex_chats.filter.code()}), G::View, ready),
        ]
    }

    /// Webex's entries for message `message` of the open space `chat`, in the order of its menu.
    pub(super) fn webex_message_actions(&self, chat: &str, message: &str) -> Vec<ChatAction> {
        let c = &self.webex_chats;
        if self.webex_unavailable().is_some() || c.open.as_deref() != Some(chat) {
            return Vec::new();
        }
        let Some(m) = c.message(message) else { return Vec::new() };
        let deleting = chat_change_in(&c.outgoing, message).is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
        if m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable || deleting {
            return Vec::new();
        }
        let entry = |id: ChatActionId, command: Option<&'static str>, possible: bool| {
            ChatAction::new(id, command, json!({"chat": chat, "message": message}), G::Message, possible)
        };
        vec![
            entry(A::Reply, None, c.may_write == MayWrite::Yes),
            entry(A::CopyText, None, true),
            entry(A::Edit, Some("webex.edit"), self.webex_editable(m)),
            entry(A::Delete, Some("webex.delete"), self.webex_deletable(m)),
        ]
    }
}

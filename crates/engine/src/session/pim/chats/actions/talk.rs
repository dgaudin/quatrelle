// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's entries: what a room offers by its kind, the user's role in it, what the server says
//! the user may do (`canLeaveConversation`, `canDeleteConversation`) and what the server can
//! (its capabilities); the list as filtered; a room's link.
//!
//! The rules, from what spreed 25 (the latest published) accepts: renaming and the description
//! are a moderator's, never in a conversation of two nor in a room of another server; clearing
//! the history is a moderator's, in a room that can be written in, not of another server;
//! deleting is offered when the server says the user may, never for a conversation of two nor a
//! room of another server; the link by mail only for a public room of this server. Talk's mute
//! (`mute-conversations`) is in no published version: it isn't listed, whatever the server says.
//! Its settings, the messages it waits to send and what was shared in it are listed where some
//! account's server has them, and possible as the engine says it for each
//! (`Session::talk_rules`, `talk_can_scheduled`, `talk_can_shared`).
//!
//! A message's entries follow the bar over it: nothing on a system line, a message deleted, that
//! can't be shown or being deleted; replying and reacting in a room that can be written in;
//! replying privately to another user of this server, from a group of this server; forwarding a
//! text without files, to a room of the same account; pinning a moderator's; editing and
//! deleting one's own message, as the server allows; unread from another's message, of those the
//! conversation shows: the server has one mark for it and all its threads, so not from a reply that its
//! thread alone shows. "Mark as read" stands too for the new replies of its threads, which no count of
//! the server says.

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::{call_link, split_row_id};
use quatrelle_model::pim::teams::{ChatKind, MessageKind, OutKind};
use serde_json::json;

use super::*;

use ActionGroup as G;
use ChatActionId as A;

impl Session {
    /// Talk's entries for `chat` (a row id), in the order of the menu.
    pub(super) fn talk_actions(&self, chat: Option<&str>) -> Vec<ChatAction> {
        let ready = self.talk_unavailable().is_none();
        // The room aimed at: listed, of an account Talk runs for.
        let aimed = chat.filter(|_| ready).and_then(|c| Some((c, self.talk_chats.room(c)?, self.talk_chats.row(c)?)));
        let caps: Option<&NextcloudCaps> =
            aimed.and_then(|(c, _, _)| split_row_id(c)).and_then(|(account, _)| self.nextcloud.accounts.get(account)?.caps.as_ref());
        let has = |f: fn(&NextcloudCaps) -> bool| caps.is_some_and(f);
        let id = aimed.map(|(c, _, _)| c);
        let p = |v: Value| if id.is_some() { with_chat(id, v) } else { json!({}) };
        let (room, row) = (aimed.map(|(_, r, _)| r), aimed.map(|(_, _, w)| w));
        let on = |f: &dyn Fn(&quatrelle_model::pim::talk::TalkRoom, &ChatRow) -> bool| aimed.is_some_and(|(_, r, w)| f(r, w));
        // Renaming, the description: a moderator's, not in a conversation of two nor of another server.
        let manages = on(&|r, _| r.moderates() && r.kind != ChatKind::OneOnOne && !r.federated);
        let link = id.and_then(|c| self.talk_link_of(c));

        let mut out = vec![ChatAction::new(A::NewChat, None, json!({}), G::New, ready)];
        let replies = id.is_some_and(|c| self.talk_chats.threads_of(c).iter().any(|t| t.fresh.any()));
        out.push(if aimed.is_none() || replies || row.is_some_and(|w| w.unread > 0) {
            ChatAction::new(A::MarkRead, Some("talk.setRead"), p(json!({"read": true})), G::Read, aimed.is_some())
        } else {
            ChatAction::new(A::MarkUnread, Some("talk.setRead"), p(json!({"read": false})), G::Read, has(|c| c.chat_unread))
        });
        let favorite = room.is_some_and(|r| r.favorite);
        let (fav, fav_on) = if favorite { (A::Unfavorite, false) } else { (A::Favorite, true) };
        out.push(ChatAction::new(fav, Some("talk.setFavorite"), p(json!({"on": fav_on})), G::Organize, has(|c| c.favorites)));
        let level = room.map_or("default", |r| r.level().code());
        out.push(ChatAction::new(A::Notifications, Some("talk.setNotify"), p(json!({"level": level})), G::Organize, has(|c| c.notification_levels)));
        let calls = room.is_some_and(|r| r.notify_calls);
        out.push(ChatAction::new(A::Calls, Some("talk.setCalls"), p(json!({"on": !calls})), G::Organize, has(|c| c.notification_calls)));
        let archived = room.is_some_and(|r| r.archived);
        let (arch, arch_on) = if archived { (A::Unarchive, false) } else { (A::Archive, true) };
        out.push(ChatAction::new(arch, Some("talk.setArchived"), p(json!({"on": arch_on})), G::Organize, has(|c| c.archived)));
        let name = row.map_or("", |w| w.name.as_str());
        out.push(ChatAction::new(A::Rename, Some("talk.rename"), p(json!({"name": name})), G::Manage, manages));
        let description = room.map_or("", |r| r.description.as_str());
        let describes = manages && has(|c| c.room_description);
        out.push(ChatAction::new(A::Describe, Some("talk.describe"), p(json!({"text": description})), G::Manage, describes));
        // Its people: the window's own (it opens the list, `talk.members`).
        let people = id.is_some_and(|c| self.talk_has_people(c));
        out.push(ChatAction::new(A::People, None, p(json!({})), G::Manage, people));
        // The window's own too (they open a window or a column), where some server has them.
        if self.talk_has_settings() {
            let settings = id.is_some_and(|c| self.talk_rules(c).any());
            out.push(ChatAction::new(A::Settings, None, p(json!({})), G::Manage, settings));
        }
        if self.talk_has_laters() {
            let scheduled = id.is_some_and(|c| self.talk_can_scheduled(c));
            out.push(ChatAction::new(A::Scheduled, None, p(json!({})), G::Manage, scheduled));
        }
        out.push(ChatAction::new(A::CopyLink, Some("talk.link"), p(json!({})), G::Share, link.is_some()));
        let public = on(&|r, _| r.kind == ChatKind::Public && !r.federated);
        out.push(ChatAction::new(A::MailLink, Some("talk.mailLink"), p(json!({})), G::Share, public && link.is_some()));
        if self.talk_has_shared() {
            let shared = id.is_some_and(|c| self.talk_can_shared(c));
            out.push(ChatAction::new(A::SharedItems, None, p(json!({})), G::Share, shared));
        }
        if self.talk_has_threads() {
            out.push(ChatAction::new(A::Threads, None, p(json!({})), G::Share, id.is_some_and(|c| self.talk_can_threads(c))));
        }
        let joins = on(&|_, w| w.call) && link.as_deref().is_some_and(|l| l.starts_with("https://"));
        out.push(ChatAction::new(A::JoinCall, Some("talk.joinCall"), p(json!({})), G::Call, joins));
        let clears = has(|c| c.clear_history) && on(&|r, _| r.moderates() && !r.federated && !r.read_only);
        out.push(ChatAction::new(A::ClearHistory, Some("talk.clearHistory"), p(json!({})), G::Remove, clears));
        out.push(ChatAction::new(A::Leave, Some("talk.leave"), p(json!({})), G::Remove, on(&|r, _| r.can_leave)));
        let deletes = on(&|r, _| r.can_delete && r.kind != ChatKind::OneOnOne && !r.federated);
        out.push(ChatAction::new(A::DeleteConversation, Some("talk.deleteConversation"), p(json!({})), G::Remove, deletes));
        out.push(ChatAction::new(A::Filter, Some("talk.filter"), json!({"filter": self.talk_chats.filter.code()}), G::View, ready));
        out
    }

    /// Talk's entries for message `message` of the open room `chat` (a row id), in the order of
    /// its menu, all in [`ActionGroup::Message`]; each names `chat` and `message`.
    pub(super) fn talk_message_actions(&self, chat: &str, message: &str) -> Vec<ChatAction> {
        let t = &self.talk_chats;
        if self.talk_unavailable().is_some() || t.open.as_deref() != Some(chat) {
            return Vec::new();
        }
        let Some(m) = t.held(message) else { return Vec::new() };
        let deleting = t.going_out().any(|o| matches!(&o.what, OutKind::Delete { message: d, .. } if d == message));
        if m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable || deleting {
            return Vec::new();
        }
        let (Some(room), Some((account, _))) = (t.room(chat), split_row_id(chat)) else { return Vec::new() };
        let caps: Option<&NextcloudCaps> = self.nextcloud.accounts.get(account).and_then(|n| n.caps.as_ref());
        let has = |f: fn(&NextcloudCaps) -> bool| caps.is_some_and(f);
        let me = self.talk_user(account).unwrap_or_default();
        let now = self.clock.now;
        let writable = !t.read_only;
        let entry = |id: ChatActionId, command: Option<&'static str>, extra: Value, possible: bool| {
            let mut params = json!({"chat": chat, "message": message});
            if let (Some(o), Value::Object(extra)) = (params.as_object_mut(), extra) {
                o.extend(extra);
            }
            ChatAction::new(id, command, params, G::Message, possible)
        };
        let pinned = t.pinned.as_ref().is_some_and(|(row, list)| row == chat && list.iter().any(|p| p.id == message));
        let reminded = t.reminders_here.iter().any(|r| r.room == chat && r.message == message);
        let forwards = self.forward_text(ChatService::Talk, chat, message).is_some() && !self.talk_forward_targets(chat).is_empty();
        let pins = has(|c| c.pinned_messages) && room.moderates();
        let reminds = has(|c| c.remind_me_later);
        vec![
            entry(A::Reply, None, json!({}), writable && m.replyable),
            entry(A::ReplyPrivately, Some("talk.replyPrivately"), json!({}), self.talk_private_to(chat, m).is_some()),
            entry(A::React, Some("talk.react"), json!({}), writable && has(|c| c.reactions)),
            entry(A::CopyText, None, json!({}), true),
            entry(A::CopyMessageLink, Some("talk.messageLink"), json!({}), self.talk_message_link(chat, message).is_some()),
            entry(A::Forward, Some("talk.forward"), json!({}), forwards),
            if pinned {
                entry(A::Unpin, Some("talk.pin"), json!({"on": false}), pins)
            } else {
                entry(A::Pin, Some("talk.pin"), json!({"on": true}), pins)
            },
            entry(A::Remind, Some("talk.remind"), json!({}), reminds),
            entry(A::Unremind, Some("talk.remind"), json!({"at": 0}), reminds && reminded),
            entry(
                A::UnreadFrom,
                Some("talk.unreadFrom"),
                json!({}),
                has(|c| c.chat_unread) && !self.talk_mine(chat, m) && t.window.iter().any(|w| w.id == message),
            ),
            entry(A::Edit, Some("talk.edit"), json!({}), writable && t.editable(m, me, now)),
            entry(A::Delete, Some("talk.delete"), json!({}), writable && t.deletable(m, me, now)),
        ]
    }

    /// The rows the list shows: the filter chosen ([`TalkChats::filter`]), favourites first, then
    /// by activity.
    pub fn talk_listed(&self) -> Vec<&ChatRow> {
        let filter = self.talk_chats.filter;
        self.talk_chats.rows.iter().filter(|r| shows(filter, r)).collect()
    }

    /// A listed room's link on its account's server, open or not: made from the account's own
    /// server and the token checked ([`split_row_id`]), never from a text of the server.
    pub fn talk_link_of(&self, chat: &str) -> Option<String> {
        let (account, token) = split_row_id(chat)?;
        if !self.talk_chats.runs_for(account) {
            return None;
        }
        self.talk_chats.room(chat)?;
        let base = self.account(account)?.config.nextcloud.as_deref()?;
        Some(call_link(base, token))
    }
}

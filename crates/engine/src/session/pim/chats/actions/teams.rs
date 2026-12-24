// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Teams' entries: what a chat offers by its kind and state, and what a message offers.
//!
//! A chat: a new conversation; read or unread, for a chat the user is still in and can read;
//! what only Quatrelle keeps, on this computer, for any chat listed (`local`, in
//! [`ActionGroup::Local`]: a favourite, its notifications, a mute, archived); renaming, a group's; its link copied and opened in Teams, only one of Teams' own chat links
//! (the row's, or the open chat's); a call, the open chat's; hiding (or showing again) any;
//! leaving, a group the user is still in, absent while its permission is missing
//! ([`TeamsState::leave_missing`]); the filter. A meeting's chat and a conversation of two are
//! neither renamed nor left here; a chat left stays listed, read-only, and is only hidden. Teams
//! never has a description, a link by mail, a call to join, its history cleared nor a chat
//! deleted (an administrator's).
//!
//! A message, as the bar over it: nothing on a system line, a message that can't be shown or
//! being deleted; a deleted message offers only its restore, when it is the user's own. Replying
//! privately to another user of the user's organisation, from a group or a meeting's chat; a
//! reaction, a pin, unread from another's message, an edit and a deletion of one's own, in a chat
//! the user is still in and can read; a reminder kept on this computer, set on any and taken off
//! the one set (`local`); the text copied; its link, only one of Teams' own; forwarded
//! as a text without files, to a chat that can be written in.
//!
//! The list as filtered: the hidden left out (alone under "Hidden"), and those whose messages
//! Graph refuses unless the user shows them (File › Options › Teams).

use quatrelle_model::ical::teams_call_link;
use quatrelle_model::pim::teams::{ChatKind, MessageKind, NotifyLevel, Sender};
use serde_json::json;

use super::*;

use ActionGroup as G;
use ChatActionId as A;

impl Session {
    /// Teams' entries for `chat` (a chat's id), in the order of the menu.
    pub(super) fn teams_actions(&self, chat: Option<&str>) -> Vec<ChatAction> {
        let ready = self.prefs.teams.on && self.prefs.teams.signed_in;
        let aimed = chat.filter(|c| ready && self.teams.has_chat(c));
        let row = aimed.and_then(|c| self.teams.row(c));
        let open = aimed.filter(|c| self.teams.open.as_deref() == Some(*c));
        let link = aimed.and_then(|c| self.teams.link_of(c));
        let me = self.prefs.teams.object_id.as_str();
        let calls = open.is_some() && self.teams.callable(me).is_some_and(|a| teams_call_link(&a, false).is_some());
        let p = |v: Value| if aimed.is_some() { with_chat(aimed, v) } else { json!({}) };
        let writable = row.is_some_and(|r| !r.left && !r.unreadable);
        // Nothing goes to someone outside not accepted yet.
        let stranger = row.is_some_and(|r| r.stranger);
        let group = writable && row.is_some_and(|r| r.kind == ChatKind::Group);

        let mut out = vec![ChatAction::new(A::NewChat, None, json!({}), G::New, ready)];
        out.push(if aimed.is_none() || row.is_some_and(|r| r.unread > 0) {
            ChatAction::new(A::MarkRead, Some("teams.setRead"), p(json!({"read": true})), G::Read, writable)
        } else {
            ChatAction::new(A::MarkUnread, Some("teams.setRead"), p(json!({"read": false})), G::Read, writable)
        });
        out.extend(self.teams_local_actions(aimed));
        let name = row.map_or("", |r| r.name.as_str());
        out.push(ChatAction::new(A::Rename, Some("teams.rename"), p(json!({"name": name})), G::Manage, group && !stranger));
        let copy = match link {
            Some(l) => p(json!({"link": l})),
            None => p(json!({})),
        };
        out.push(ChatAction::new(A::CopyLink, Some("teams.link"), copy, G::Share, link.is_some()));
        out.push(ChatAction::new(A::Call, Some("teams.call"), json!({}), G::Call, calls && !stranger));
        out.push(ChatAction::new(A::OpenInTeams, Some("teams.openInTeams"), p(json!({})), G::Share, link.is_some()));
        out.push(if row.is_some_and(|r| r.hidden) {
            ChatAction::new(A::Unhide, Some("teams.hide"), p(json!({"on": false})), G::Manage, true)
        } else {
            ChatAction::new(A::Hide, Some("teams.hide"), p(json!({"on": true})), G::Manage, aimed.is_some())
        });
        if !self.teams.leave_missing {
            out.push(ChatAction::new(A::Leave, Some("teams.leave"), p(json!({})), G::Remove, group));
        }
        out.push(ChatAction::new(A::Filter, Some("teams.filter"), json!({"filter": self.teams.filter.code()}), G::View, ready));
        out
    }

    /// Teams' entries for message `message` of the open chat `chat`, in the order of its menu, all
    /// in [`ActionGroup::Message`]; each names `chat` and `message`.
    pub(super) fn teams_message_actions(&self, chat: &str, message: &str) -> Vec<ChatAction> {
        let t = &self.teams;
        let ready = self.prefs.teams.on && self.prefs.teams.signed_in;
        if !ready || t.open.as_deref() != Some(chat) {
            return Vec::new();
        }
        let (Some(m), Some(row)) = (t.window.iter().find(|m| m.id == message), t.row(chat)) else { return Vec::new() };
        if m.kind != MessageKind::Message || m.unshowable || t.deleting(message) {
            return Vec::new();
        }
        let me = self.prefs.teams.object_id.as_str();
        let mine = !me.is_empty() && matches!(&m.sender, Sender::User { id, .. } if id.eq_ignore_ascii_case(me));
        let writable = !row.left && !row.unreadable && !row.stranger;
        let entry = |id: ChatActionId, command: Option<&'static str>, extra: Value, possible: bool| {
            let mut params = json!({"chat": chat, "message": message});
            if let (Some(o), Value::Object(extra)) = (params.as_object_mut(), extra) {
                o.extend(extra);
            }
            ChatAction::new(id, command, params, G::Message, possible)
        };
        if m.deleted.is_some() {
            return if mine { vec![entry(A::Undelete, Some("teams.undelete"), json!({}), writable && t.restorable(m, me))] } else { Vec::new() };
        }
        let pinned = t.pinned.as_ref().is_some_and(|(c, list)| c == chat && list.iter().any(|p| p.id == message));
        let forwards = self.forward_text(ChatService::Teams, chat, message).is_some() && t.forward_targets().next().is_some();
        vec![
            entry(A::ReplyPrivately, Some("teams.replyPrivately"), json!({}), self.teams_private_to(chat, m).is_some()),
            entry(A::React, Some("teams.react"), json!({}), writable),
            entry(A::CopyText, None, json!({}), true),
            entry(A::CopyMessageLink, Some("teams.messageLink"), json!({}), t.message_link(chat, message).is_some()),
            entry(A::Forward, Some("teams.forward"), json!({}), forwards),
            if pinned {
                entry(A::Unpin, Some("teams.pin"), json!({"on": false}), writable)
            } else {
                entry(A::Pin, Some("teams.pin"), json!({"on": true}), writable)
            },
            entry(A::Remind, Some("teams.remind"), json!({}), true).kept_here(),
            entry(A::Unremind, Some("teams.remind"), json!({"at": 0}), t.local_reminded(chat, message)).kept_here(),
            entry(A::UnreadFrom, Some("teams.unreadFrom"), json!({}), !row.left && !row.unreadable && !mine),
            entry(A::Edit, Some("teams.edit"), json!({}), writable && t.editable(m, me)),
            entry(A::Delete, Some("teams.delete"), json!({}), writable && t.deletable(m, me)),
        ]
    }

    /// The entries of what only Quatrelle keeps of `chat` (listed, or none), on this computer, as
    /// it is kept now: each the setting's change (Mute's time is the window's to add).
    fn teams_local_actions(&self, chat: Option<&str>) -> Vec<ChatAction> {
        let kept = chat.and_then(|c| self.teams.local.get(c));
        let p = |v: Value| if chat.is_some() { with_chat(chat, v) } else { json!({}) };
        let entry = |id: ChatActionId, command: &'static str, params: Value| {
            ChatAction::new(id, Some(command), p(params), G::Local, chat.is_some()).kept_here()
        };
        let favorite = kept.is_some_and(|c| c.favorite);
        let level = kept.map_or(NotifyLevel::Default, |c| c.level);
        let muted = kept.is_some_and(|c| c.muted_until > self.clock.now);
        let archived = kept.is_some_and(|c| c.archived);
        vec![
            if favorite {
                entry(A::Unfavorite, "teams.setFavorite", json!({"on": false}))
            } else {
                entry(A::Favorite, "teams.setFavorite", json!({"on": true}))
            },
            entry(A::Notifications, "teams.setNotify", json!({"level": level.code()})),
            if muted { entry(A::Unmute, "teams.mute", json!({"until": 0})) } else { entry(A::Mute, "teams.mute", json!({})) },
            if archived {
                entry(A::Unarchive, "teams.setArchived", json!({"on": false}))
            } else {
                entry(A::Archive, "teams.setArchived", json!({"on": true}))
            },
        ]
    }

    /// The rows the list shows: the filter chosen ([`TeamsState::filter`]), favourites first, then
    /// by activity; a hidden chat only under "Hidden", and one whose messages Graph refuses only
    /// when `show_unreadable`.
    pub fn teams_listed(&self, show_unreadable: bool) -> Vec<&ChatRow> {
        let filter = self.teams.filter;
        self.teams
            .rows
            .iter()
            .filter(|r| (show_unreadable || !r.unreadable) && (filter == ChatFilter::Hidden || !r.hidden) && shows(filter, r))
            .collect()
    }
}

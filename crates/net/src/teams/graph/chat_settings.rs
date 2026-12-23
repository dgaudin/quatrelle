// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A chat's settings for the signed-in user through Graph: marked unread (or read up to a time),
//! hidden and shown again, a group renamed, the user's own membership read and removed (leaving),
//! the pinned messages read, a message pinned and unpinned, and the user's own message deleted
//! brought back.
//!
//! What is sent is the user's: a chat's name, checked here before any request as Graph takes it
//! ([`topic_ok`]: 1 to [`TOPIC_MAX`] characters on one line, no `:`). What comes back is a
//! server's, and hostile: a membership id goes into an address only when it is one segment or
//! Graph's base64 ([`membership_ok`]), encoded; a pinned message is read into its id, author and
//! text on one line, cut ([`pinned_of`]), [`MAX_PINNED`] of them at most, newest first. Every id
//! is checked before any request ([`own_segment`]). Nothing here writes a log: an error says
//! Graph's status and code, never a name, a text or an id.

use quatrelle_model::pim::teams::{MAX_PINNED, PinnedMessage, Sender, is_bidi, is_invisible, one_line};

use super::*;

/// The longest name Graph takes for a group chat, in characters (`chat-patch`).
pub const TOPIC_MAX: usize = 250;
/// The most characters of a pinned message's text kept.
pub const PINNED_EXCERPT: usize = 200;
/// The most items of a page of pins read: the newest [`MAX_PINNED`] are taken from them.
const PINS_READ: usize = 1_000;

/// Whether Graph takes `topic` as a group chat's name: 1 to [`TOPIC_MAX`] characters once
/// trimmed, on one line, no `:` (Graph refuses it), no control, bidi or invisible character.
pub fn topic_ok(topic: &str) -> bool {
    let t = topic.trim();
    !t.is_empty()
        && t == topic
        && t.chars().nth(TOPIC_MAX).is_none()
        && !t.contains(':')
        && !t.chars().any(|c| c.is_control() || is_bidi(c) || is_invisible(c))
}

/// Whether a membership id may go into an address: one segment ([`own_segment`]), or Graph's
/// base64 (letters, digits, `+`, `/`, `=`: no dot, so nothing that climbs a path), encoded.
pub(crate) fn membership_ok(id: &str) -> bool {
    own_segment(id) || (path_id(id) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')))
}

/// A pinned message of Graph's list read with its message (`$expand=message`): the pin's own id,
/// and the message as the band shows it (its id, its author's name on one line, its text on one
/// line cut to [`PINNED_EXCERPT`] characters, its time). `None` without both ids or a time.
pub fn pinned_of(v: &Value) -> Option<(String, PinnedMessage)> {
    let pin = v.get("id").and_then(Value::as_str).filter(|id| own_segment(id))?.to_string();
    let m = message_of("", v.get("message")?);
    if m.id.is_empty() || !own_segment(&m.id) {
        return None;
    }
    let author = match &m.sender {
        Sender::User { name, .. } | Sender::App { name, .. } | Sender::Guest { name, .. } | Sender::Federated { name, .. } => one_line(name),
        Sender::Nobody | Sender::Deleted => String::new(),
    };
    let text = if m.deleted.is_some() || m.unshowable { String::new() } else { one_line(&m.body.plain()) };
    let excerpt: String = text.chars().take(PINNED_EXCERPT).collect();
    Some((pin, PinnedMessage { id: m.id, author, excerpt, at: m.created, expires: m.expires }))
}

impl TeamsClient {
    /// Mark a chat unread for the signed-in user (`user`, in `tenant`): its last message, or every
    /// message after `read_at` (milliseconds).
    pub fn mark_unread(&self, chat: &str, user: &str, tenant: &str, read_at: Option<i64>) -> Result<()> {
        let mut body = json!({"user": {"id": user, "tenantId": tenant}});
        if let Some(at) = read_at {
            body["lastMessageReadDateTime"] = json!(crate::teams::sync::rfc3339(at));
        }
        self.chat_post(chat, "markChatUnreadForUser", &body)
    }

    /// Up to when the signed-in user has read a chat, on whichever device, as Graph has it now; none:
    /// never. An answer that doesn't say is an error.
    pub fn read_up_to(&self, chat: &str) -> Result<Option<i64>> {
        if !own_segment(chat) {
            return Err(NetError::Refused("not a chat's id".into()));
        }
        let v = self.json("GET", &self.at(&format!("/chats/{}", seg(chat))), None, false)?;
        read_time(&v).ok_or_else(|| NetError::Refused("Teams doesn't say up to where the chat is read".into()))
    }

    /// Hide a chat for the signed-in user (`on`), or show it again.
    pub fn hide(&self, chat: &str, user: &str, tenant: &str, on: bool) -> Result<()> {
        let body = json!({"user": {"id": user, "tenantId": tenant}});
        self.chat_post(chat, if on { "hideForUser" } else { "unhideForUser" }, &body)
    }

    /// Rename a group chat; a name Graph wouldn't take ([`topic_ok`]) is refused before any
    /// request.
    pub fn rename(&self, chat: &str, topic: &str) -> Result<()> {
        if !own_segment(chat) {
            return Err(NetError::Refused("not a chat's id".into()));
        }
        if !topic_ok(topic) {
            return Err(NetError::Refused("not a name Teams takes".into()));
        }
        self.json("PATCH", &self.at(&format!("/chats/{}", seg(chat))), Some(&json!({"topic": topic})), false).map(drop)
    }

    /// The signed-in user's (`user`) membership id in a chat, as its members say it; none when
    /// they don't have the user, or its id isn't one that can go into an address. Read when
    /// leaving, never kept.
    pub fn my_membership(&self, chat: &str, user: &str) -> Result<Option<String>> {
        if !own_segment(chat) {
            return Err(NetError::Refused("not a chat's id".into()));
        }
        let members = self.members(chat)?;
        let mine = members.iter().find(|m| m.get("userId").and_then(Value::as_str).is_some_and(|u| u.eq_ignore_ascii_case(user)));
        Ok(mine.and_then(|m| m.get("id")).and_then(Value::as_str).filter(|id| membership_ok(id)).map(str::to_string))
    }

    /// Remove a membership of a chat (the user's own: leaving).
    pub fn remove_member(&self, chat: &str, membership: &str) -> Result<()> {
        if !own_segment(chat) || !membership_ok(membership) {
            return Err(NetError::Refused("not a chat's or a membership's id".into()));
        }
        self.json("DELETE", &self.at(&format!("/chats/{}/members/{}", seg(chat), seg(membership))), None, false).map(drop)
    }

    /// A chat's pinned messages, the newest [`MAX_PINNED`], newest first (one page, read with
    /// its messages); those that can't be read are left out.
    pub fn pinned(&self, chat: &str) -> Result<Vec<PinnedMessage>> {
        let mut out: Vec<PinnedMessage> = self.pins(chat)?.into_iter().map(|(_, m)| m).collect();
        out.sort_by_key(|m| std::cmp::Reverse(m.at));
        out.truncate(MAX_PINNED);
        Ok(out)
    }

    /// The pin's own id of a message pinned in a chat; none when it isn't pinned.
    pub fn pinned_id(&self, chat: &str, message: &str) -> Result<Option<String>> {
        Ok(self.pins(chat)?.into_iter().find(|(_, m)| m.id == message).map(|(pin, _)| pin))
    }

    /// Pin a message of a chat.
    pub fn pin(&self, chat: &str, message: &str) -> Result<()> {
        if !own_segment(chat) || !own_segment(message) {
            return Err(NetError::Refused("not a chat's or a message's id".into()));
        }
        let bind = format!("{}/chats/{}/messages/{}", GRAPH_V1, seg(chat), seg(message));
        let body = json!({"message@odata.bind": bind});
        self.json("POST", &self.at(&format!("/chats/{}/pinnedMessages", seg(chat))), Some(&body), false).map(drop)
    }

    /// Unpin a pinned message, by the pin's own id ([`Self::pinned_id`]).
    pub fn unpin(&self, chat: &str, pinned_id: &str) -> Result<()> {
        if !own_segment(chat) || !own_segment(pinned_id) {
            return Err(NetError::Refused("not a chat's or a pin's id".into()));
        }
        self.json("DELETE", &self.at(&format!("/chats/{}/pinnedMessages/{}", seg(chat), seg(pinned_id))), None, false).map(drop)
    }

    /// Bring back the user's (`user`) own message of a chat, deleted.
    pub fn undelete(&self, chat: &str, message: &str, user: &str) -> Result<()> {
        if !own_segment(chat) || !own_segment(message) || !own_segment(user) {
            return Err(NetError::Refused("not a chat's, a message's or a user's id".into()));
        }
        let url = self.at(&format!("/users/{}/chats/{}/messages/{}/undoSoftDelete", seg(user), seg(chat), seg(message)));
        self.json("POST", &url, None, false).map(drop)
    }

    /// A chat's action of Graph (`/chats/{chat}/{action}`) with its body; a chat id that isn't
    /// one segment is refused before any request.
    fn chat_post(&self, chat: &str, action: &str, body: &Value) -> Result<()> {
        if !own_segment(chat) {
            return Err(NetError::Refused("not a chat's id".into()));
        }
        self.json("POST", &self.at(&format!("/chats/{}/{action}", seg(chat))), Some(body), false).map(drop)
    }

    /// The pins of a chat, read with their messages: (the pin's id, the message), one page, its
    /// first [`PINS_READ`] items at most.
    fn pins(&self, chat: &str) -> Result<Vec<(String, PinnedMessage)>> {
        if !own_segment(chat) {
            return Err(NetError::Refused("not a chat's id".into()));
        }
        let url = self.at(&format!("/chats/{}/pinnedMessages?$expand=message", seg(chat)));
        let items = page(self.json("GET", &url, None, true)?)?.items;
        Ok(items.iter().take(PINS_READ).filter_map(pinned_of).collect())
    }
}

/// Graph's own address, as a pin's `message@odata.bind` names a message (whatever address this
/// client speaks to).
const GRAPH_V1: &str = "https://graph.microsoft.com/v1.0";

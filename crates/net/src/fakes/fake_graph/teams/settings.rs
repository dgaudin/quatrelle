// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's per-user chat settings, as Graph v1.0 answers them: marking a chat
//! unread, hiding and unhiding it, renaming a group, removing a member, and the pinned messages;
//! and which permission each of these routes wants (`missing_scope`).

use super::*;

/// The longest chat topic Graph takes, in characters (`chat-patch`).
const TOPIC_LIMIT: usize = 250;

/// A membership's id as the fake gives it: opaque base64 as Graph's are (it may carry `/`, `+`
/// and `=`), of the chat's and the user's ids.
pub(crate) fn membership_id(chat: &str, user: &str) -> String {
    crate::imap::base64(format!("{chat}#{user}").as_bytes())
}

/// The delegated permissions that let a route through, the least privileged first (Microsoft's
/// pages for each route).
fn wanted(name: &str) -> &'static [&'static str] {
    match name {
        "markChatUnreadForUser" | "hideForUser" | "unhideForUser" | "updateChat" | "unpin" | "undoSoftDelete" => &["Chat.ReadWrite"],
        "removeMember" => &["ChatMember.ReadWrite"],
        "pin" => &["ChatMessage.Send", "Chat.ReadWrite"],
        "pins" => &["Chat.Read", "Chat.ReadWrite"],
        _ => &[],
    }
}

impl FakeTeams {
    /// The token lacks every permission `name` accepts. Lacking `Chat.ReadWrite` is lacking the
    /// whole chat family (the token has none of `Chat.Read` or `ChatMessage.Send` either).
    pub(super) fn lacks_scope(&self, name: &str) -> bool {
        let Some(missing) = self.missing_scope else { return false };
        let umbrella = missing == "Chat.ReadWrite";
        let held = |p: &str| p != missing && !(umbrella && matches!(p, "Chat.Read" | "ChatMessage.Send"));
        let list = wanted(name);
        !list.is_empty() && !list.iter().any(|p| held(p))
    }

    /// The settings routes, or `None` when `name` is another's.
    pub(super) fn state_route(&mut self, name: &str, p: &[&str], query: &str, input: &Value) -> Option<Reply> {
        if !matches!(name, "markChatUnreadForUser" | "hideForUser" | "unhideForUser" | "updateChat" | "removeMember" | "pins" | "pin" | "unpin") {
            return None;
        }
        let not_found = || Reply::error(404, "NotFound", "Not found.");
        let bad = |m: &str| Reply::error(400, "BadRequest", m);
        let Some(ci) = p.get(1).and_then(|id| self.chats.iter().position(|c| c.id == *id)) else { return Some(not_found()) };
        let now = rfc3339(self.now());
        let (mine, tenant) = (self.me.id.clone(), self.tenant.clone());
        let me_only = matches!(name, "markChatUnreadForUser" | "hideForUser" | "unhideForUser");
        if me_only && (input["user"]["id"].as_str() != Some(mine.as_str()) || input["user"]["tenantId"].as_str() != Some(tenant.as_str())) {
            return Some(bad("The user is not the signed-in user."));
        }
        let chat = self.chats.get_mut(ci)?;
        Some(match name {
            "hideForUser" | "unhideForUser" => {
                chat.hidden = name == "hideForUser";
                Reply::empty(204)
            }
            "markChatUnreadForUser" => {
                let read = match input.get("lastMessageReadDateTime") {
                    Some(t) => match t.as_str().and_then(ms_of) {
                        Some(ms) => Some(ms),
                        None => return Some(bad("lastMessageReadDateTime is not a date and time.")),
                    },
                    None => chat.messages.iter().filter_map(|m| ms_of(&m.created)).max().map(|t| t - 1),
                };
                if let Some(ms) = read {
                    chat.read_time = rfc3339(ms);
                }
                Reply::empty(204)
            }
            "updateChat" => {
                let Some(topic) = input["topic"].as_str() else { return Some(bad("A topic is wanted.")) };
                if chat.kind != "group" {
                    return Some(bad("Only a group chat has a topic."));
                }
                if topic.chars().count() > TOPIC_LIMIT || topic.contains(':') {
                    return Some(bad("A topic is 250 characters at most and has no ':'."));
                }
                chat.topic = Some(topic.to_string());
                chat.updated = Some(now);
                let chat = chat.clone();
                Reply::json(200, &self.chat_json(&chat, false))
            }
            "removeMember" => {
                if chat.kind == "oneOnOne" {
                    return Some(bad("Members can't be removed from a one-on-one chat."));
                }
                let key = p.get(3).copied().unwrap_or_default();
                let Some(at) = chat.members.iter().position(|u| membership_id(&chat.id, &u.id) == key) else { return Some(not_found()) };
                chat.members.remove(at);
                chat.updated = Some(now);
                Reply::empty(204)
            }
            "pins" => {
                let chat = chat.clone();
                let expand = params(query).get("$expand").is_some_and(|e| e == "message");
                let value: Vec<Value> = chat
                    .pinned
                    .iter()
                    .map(|id| {
                        let mut v = json!({"@odata.type": "#microsoft.graph.pinnedChatMessageInfo", "id": id});
                        if let Some(m) = expand.then(|| chat.messages.iter().find(|m| m.id == *id)).flatten() {
                            v["message"] = self.message_json(&chat, m);
                        }
                        v
                    })
                    .collect();
                Reply::json(200, &json!({ "value": value }))
            }
            "pin" => {
                let Some(url) = input["message@odata.bind"].as_str() else { return Some(bad("message@odata.bind is wanted.")) };
                let Some(id) = url.rsplit_once("/messages/").map(|(_, m)| m.to_string()) else { return Some(bad("Not a message's address.")) };
                if !chat.messages.iter().any(|m| m.id == id) {
                    return Some(not_found());
                }
                if !chat.pinned.contains(&id) {
                    chat.pinned.push(id.clone());
                }
                Reply::json(201, &json!({"@odata.type": "#microsoft.graph.pinnedChatMessageInfo", "id": id}))
            }
            _ => {
                let Some(at) = chat.pinned.iter().position(|id| Some(id.as_str()) == p.get(3).copied()) else { return Some(not_found()) };
                chat.pinned.remove(at);
                Reply::empty(204)
            }
        })
    }
}

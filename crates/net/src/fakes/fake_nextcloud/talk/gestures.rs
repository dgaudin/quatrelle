// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done to a message from another place (another device, another person): the room gets
//! the system message Talk writes for it, whose `parent` is the message as it now is.

use super::*;

impl Chat {
    /// Someone else reacts to message `id` of room `token` with `emoji`.
    pub fn react_elsewhere(&mut self, token: &str, id: i64, emoji: &str) {
        self.change_elsewhere(token, id, "reaction", |m| match m.reactions.iter_mut().find(|(e, _)| e == emoji) {
            Some((_, n)) => *n += 1,
            None => m.reactions.push((emoji.to_string(), 1)),
        });
    }

    /// Message `id` is edited elsewhere: its text is now `text`.
    pub fn edit_elsewhere(&mut self, token: &str, id: i64, text: &str) {
        self.change_elsewhere(token, id, "message_edited", |m| {
            m.text = text.to_string();
            m.edited = m.timestamp + 1;
        });
    }

    /// Message `id` is deleted elsewhere.
    pub fn delete_elsewhere(&mut self, token: &str, id: i64) {
        self.change_elsewhere(token, id, "message_deleted", |m| {
            m.deleted = true;
            m.text.clear();
        });
    }

    fn change_elsewhere(&mut self, token: &str, id: i64, system: &str, change: impl FnOnce(&mut Message)) {
        self.change_by("bob", token, id, system, change);
    }

    /// `actor` changes message `id` and the room gets the system message for it; that message, as Talk gives it.
    fn change_by(&mut self, actor: &str, token: &str, id: i64, system: &str, change: impl FnOnce(&mut Message)) -> Option<Value> {
        let room = self.rooms.iter_mut().find(|r| r.token == token)?;
        let target = room.messages.iter_mut().find(|m| m.id == id)?;
        change(target);
        let parent = target.json(token);
        self.next_message += 1;
        let mut said = Message::said(self.next_message, actor, "");
        said.system = system.to_string();
        said.parent = parent;
        let json = said.json(token);
        room.messages.push(said);
        Some(json)
    }
}

/// How long after a message the user may edit it, and delete it, in seconds.
const EDIT_WITHIN: i64 = 86_400;
const DELETE_WITHIN: i64 = 21_600;

impl Data {
    /// The room's comment `id` as text from the path, if it is one that can be changed at all.
    fn comment(&self, at: usize, id: &str) -> Option<Message> {
        let id: i64 = id.parse().ok()?;
        self.chat.rooms[at].messages.iter().find(|m| m.id == id && m.system.is_empty() && !m.deleted).cloned()
    }

    /// `PUT chat/<token>/<id>`: the user's own message, within a day (the fake's `now`; 0: no limit).
    pub(super) fn edit_mine(&mut self, at: usize, id: &str, sent: &[(String, String)]) -> (u16, Value) {
        let Some(m) = self.comment(at, id) else { return ocs(404, json!({})) };
        let text = field(sent, "message").unwrap_or_default().to_string();
        if m.actor_id != LOGIN {
            return ocs(403, json!({}));
        }
        if self.chat.now > 0 && self.chat.now - m.timestamp > EDIT_WITHIN || text.trim().is_empty() {
            return ocs(400, json!({}));
        }
        if text.chars().count() > self.chat.max_length {
            return ocs(413, json!({}));
        }
        let token = self.chat.rooms[at].token.clone();
        match self.chat.change_by(LOGIN, &token, m.id, "message_edited", |m| {
            m.text = text;
            m.edited = m.timestamp + 1;
        }) {
            Some(_) if std::mem::take(&mut self.chat.lose_next_change) => (0, Value::Null),
            Some(_) if std::mem::take(&mut self.chat.answer_202) => ocs(202, json!([])),
            Some(said) => ocs(200, said),
            None => ocs(404, json!({})),
        }
    }

    /// `DELETE chat/<token>/<id>`: the user's own message, within six hours. One already deleted
    /// is still there for Talk (`comment_deleted`), which refuses deleting it again: 405.
    pub(super) fn delete_mine(&mut self, at: usize, id: &str) -> (u16, Value) {
        let deleted_mine = |m: &Message| m.deleted && m.actor_id == LOGIN && id.parse::<i64>() == Ok(m.id);
        if self.chat.rooms[at].messages.iter().any(deleted_mine) {
            return ocs(405, json!({}));
        }
        let Some(m) = self.comment(at, id) else { return ocs(404, json!({})) };
        if m.actor_id != LOGIN {
            return ocs(403, json!({}));
        }
        if !self.chat.delete_unlimited && self.chat.now > 0 && self.chat.now - m.timestamp > DELETE_WITHIN {
            return ocs(400, json!({}));
        }
        let token = self.chat.rooms[at].token.clone();
        let done = self.chat.change_by(LOGIN, &token, m.id, "message_deleted", |m| {
            m.deleted = true;
            m.text.clear();
        });
        match done {
            Some(_) if std::mem::take(&mut self.chat.lose_next_change) => (0, Value::Null),
            Some(_) if std::mem::take(&mut self.chat.answer_202) => ocs(202, json!([])),
            Some(said) => ocs(200, said),
            None => ocs(404, json!({})),
        }
    }

    /// `POST`, `DELETE` and `GET reaction/<token>/<id>`: the user sets, takes back or asks for who reacted.
    pub(super) fn reaction_call(&mut self, method: &str, token: &str, id: &str, sent: &[(String, String)]) -> (u16, Value) {
        let Some(at) = self.chat.rooms.iter().position(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        let Some(m) = self.comment(at, id) else { return ocs(404, json!({})) };
        let emoji = field(sent, "reaction").unwrap_or_default().to_string();
        let mine = m.mine.contains(&emoji);
        match method {
            "GET" => ocs(200, reactors_json(&m)),
            "POST" if mine => ocs(409, json!({})),
            "POST" if emoji.is_empty() => ocs(400, json!({})),
            "POST" => {
                let done = self.chat.change_by(LOGIN, token, m.id, "reaction", |m| {
                    m.mine.push(emoji.clone());
                    match m.reactions.iter_mut().find(|(e, _)| *e == emoji) {
                        Some((_, n)) => *n += 1,
                        None => m.reactions.push((emoji.clone(), 1)),
                    }
                });
                self.reacted(done.is_some(), at, m.id, 201)
            }
            "DELETE" if !mine => ocs(404, json!({})),
            "DELETE" => {
                let done = self.chat.change_by(LOGIN, token, m.id, "reaction_deleted", |m| {
                    m.mine.retain(|e| *e != emoji);
                    if let Some((_, n)) = m.reactions.iter_mut().find(|(e, _)| *e == emoji) {
                        *n = n.saturating_sub(1);
                    }
                    m.reactions.retain(|(_, n)| *n > 0);
                });
                self.reacted(done.is_some(), at, m.id, 200)
            }
            _ => ocs(405, json!({})),
        }
    }

    fn reacted(&self, done: bool, at: usize, id: i64, status: u16) -> (u16, Value) {
        match self.chat.rooms[at].messages.iter().find(|m| m.id == id).filter(|_| done) {
            Some(m) => ocs(status, reactors_json(m)),
            None => ocs(404, json!({})),
        }
    }
}

/// Who reacted to a message, as Talk gives it: emoji to the actors (`[]` when none). The user is
/// one of them for what is in `mine`; the others are made up from the counts.
fn reactors_json(m: &Message) -> Value {
    if m.reactions.is_empty() {
        return json!([]);
    }
    let all = m.reactions.iter().map(|(emoji, count)| {
        let me = m.mine.contains(emoji);
        let others = usize::try_from(*count).unwrap_or(0).saturating_sub(usize::from(me));
        let mut actors: Vec<Value> = (0..others)
            .map(
                |i| json!({"actorType": "users", "actorId": format!("user{i}"), "actorDisplayName": format!("User {i}"), "timestamp": 1_793_520_000}),
            )
            .collect();
        if me {
            actors.push(json!({"actorType": "users", "actorId": LOGIN, "actorDisplayName": LOGIN, "timestamp": 1_793_520_000}));
        }
        (emoji.clone(), Value::Array(actors))
    });
    Value::Object(all.collect())
}

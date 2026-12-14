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
        self.change_elsewhere(token, id, "message_edited", |m| m.text = text.to_string());
    }

    /// Message `id` is deleted elsewhere.
    pub fn delete_elsewhere(&mut self, token: &str, id: i64) {
        self.change_elsewhere(token, id, "message_deleted", |m| {
            m.deleted = true;
            m.text.clear();
        });
    }

    fn change_elsewhere(&mut self, token: &str, id: i64, system: &str, change: impl FnOnce(&mut Message)) {
        let Some(room) = self.rooms.iter_mut().find(|r| r.token == token) else { return };
        let Some(target) = room.messages.iter_mut().find(|m| m.id == id) else { return };
        change(target);
        let parent = target.json(token);
        self.next_message += 1;
        let mut said = Message::said(self.next_message, "bob", "");
        said.system = system.to_string();
        said.parent = parent;
        room.messages.push(said);
    }
}

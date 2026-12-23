// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the commands that write would do: a message sent, changed, answered or taken back; and a
//! file taken out of a conversation. The words go whole.

use quatrelle_model::pim::talk::NewRoom;
use quatrelle_model::pim::teams::{Attachment, MAX_REACTIONS, same_reaction};

use super::*;

impl Asked<'_> {
    pub(super) fn of_a_message(&mut self, verb: &str) {
        match verb {
            "send" => {
                let chat = self.open_room();
                if self.v.get("replyTo").is_some_and(|r| !r.is_null()) {
                    self.message(chat, "replyTo", true);
                }
                self.written();
            }
            "edit" => {
                let chat = self.open_room();
                match (self.text("message"), self.text("local")) {
                    (None, Some(local)) => self.going_out(local, chat),
                    _ => self.message(chat, "message", false),
                }
                self.written();
            }
            "delete" => {
                let chat = self.open_room();
                self.message(chat, "message", false);
                self.does(Does::DeletesMessage);
            }
            "react" => {
                let chat = self.open_room();
                self.message(chat, "message", false);
                let Some(emoji) = self.needed("emoji") else { return };
                self.params.push("emoji");
                let t = &self.s.talk_chats;
                let mine = t
                    .window
                    .iter()
                    .find(|m| self.text("message") == Some(m.id.as_str()))
                    .is_some_and(|m| t.shown_reactions(m).iter().take(MAX_REACTIONS).any(|r| r.mine && same_reaction(r.emoji, emoji)));
                self.field(if mine { Field::ReactionBack } else { Field::Reaction }, emoji, LINE);
            }
            "sendPrivately" => {
                // Said by the reply that waits, which is what is sent.
                self.params.extend(["chat", "message"]);
                let (chat, message) = (self.text("chat").unwrap_or_default(), self.text("message").unwrap_or_default());
                match self.s.talk_chats.private_reply.as_ref().filter(|p| p.chat == chat && p.message == message) {
                    Some(p) => {
                        self.who(TalkSource::User, &p.name, &p.user);
                        self.account(&p.account);
                    }
                    None => self.unknown(self.text("message").unwrap_or("`message`")),
                }
                self.words("text");
            }
            // `retry`, `discard`.
            _ => {
                if let Some(local) = self.needed("local") {
                    self.going_out(local, None);
                }
            }
        }
    }

    /// The message going out `local`: its conversation (unless it is `chat`, said already), and its
    /// words or the message it changes.
    fn going_out(&mut self, local: &str, chat: Option<&str>) {
        self.params.push("local");
        let all = self.s.talk_chats.accounts.values().flat_map(|a| a.outbox.iter());
        let Some(o) = all.filter(|o| o.local == local).find(|o| chat.is_none_or(|c| o.chat == c)) else {
            self.unknown(local);
            return;
        };
        if chat.is_none() {
            self.room_of(&o.chat);
        }
        let words = o.body.plain();
        self.stamp.push(format!("{:?}", o.what));
        if !words.trim().is_empty() {
            self.say(Said::Text(words));
        } else if let Some(m) = o.what.message().and_then(|m| self.s.talk_chats.window.iter().find(|w| w.id == m)) {
            let (source, name, id) = author(&m.sender);
            self.say(Said::Message { line: short_line(&m.plain_or_files(), LINE), source, name, id, answered: false });
        } else {
            self.unknown(local);
        }
    }

    pub(super) fn start_with(&mut self) {
        self.params.push("account");
        let account = self.needed("account");
        let picked = self.people(account.unwrap_or_default());
        let room = NewRoom { people: picked, name: p::str(self.v, "name").unwrap_or_default().to_string() };
        match room.one_to_one() {
            // Named by the server; one there already is opened and written to.
            Some(one) => {
                if let Some(row) = account.and_then(|a| self.s.talk_two_with(a, &one.id)) {
                    self.stamp.push(row);
                }
                if room.name.trim().is_empty() {
                    self.params.push("name");
                }
            }
            None => {
                self.field(Field::GroupName, &room.shown_name(), talk::MAX_NAME);
                self.params.push("name");
            }
        }
        if let Some(a) = account {
            self.account(a);
        }
        self.words("text");
    }

    pub(super) fn download(&mut self) {
        let chat = self.open_room();
        self.message(chat, "message", false);
        self.params.push("attachment");
        if let Some(id) = self.needed("attachment") {
            let of = self.text("message").and_then(|m| self.s.talk_chats.window.iter().find(|w| w.id == m));
            let name = of.and_then(|m| {
                m.attachments.iter().find_map(|a| match a {
                    Attachment::Shared { id: i, name, .. } if i == id => Some(name.as_str()),
                    _ => None,
                })
            });
            match name {
                Some(name) => self.field(Field::File, name, talk::MAX_NAME),
                None => self.unknown(id),
            }
        }
        match self.text("to") {
            Some(to) => {
                self.field(Field::SaveTo, to, talk::MAX_TEXT);
                self.params.push("to");
            }
            None => self.does(Does::OpensFile),
        }
    }
}

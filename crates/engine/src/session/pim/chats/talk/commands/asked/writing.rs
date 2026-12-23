// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the commands that write would do: a message sent, changed, answered or taken back, files and
//! voice messages, one the server sends later; and a file taken out of a conversation. The words go
//! whole, a file by its full path, and whoever isn't notified is said.

use quatrelle_model::pim::talk::{NewRoom, TalkLater};
use quatrelle_model::pim::teams::{Attachment, MAX_REACTIONS, same_reaction};

use super::*;

impl<'a> Asked<'a> {
    pub(super) fn of_a_message(&mut self, verb: &str) {
        match verb {
            "send" => {
                let chat = self.open_room();
                self.in_thread(chat, false);
                self.answers(chat);
                self.written();
                self.silence(None);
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
                let mine = self
                    .text("message")
                    .and_then(|id| t.held(id))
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
        } else if let Some(m) = o.what.message().and_then(|m| self.s.talk_chats.held(m)) {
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
            let of = self.text("message").and_then(|m| self.s.talk_chats.message_here(m));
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

    /// `sendVoice`, `attach`, `sendFiles`.
    pub(super) fn of_files(&mut self, verb: &str) {
        let chat = self.open_room();
        if verb == "sendFiles" {
            // Sent again, a file goes no further than it was: nothing more to say of it.
            self.params.extend(["paths", "again"]);
            let given = self.v.get("paths").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            for path in given.iter().take(LISTED) {
                match path.as_str().filter(|p| !p.is_empty()) {
                    Some(path) => self.field(Field::File, path, talk::MAX_TEXT),
                    None => self.unknown(&path.to_string()),
                }
            }
            if given.is_empty() || given.len() > LISTED {
                self.unknown("`paths`");
            }
        } else if let Some(path) = self.needed("path") {
            self.field(Field::File, path, talk::MAX_TEXT);
            self.params.push("path");
        }
        self.in_thread(chat, verb == "attach");
        self.answers(chat);
        if verb == "sendFiles" {
            match self.v.get("text") {
                None | Some(Value::Null) => {}
                Some(Value::String(t)) if t.is_empty() => {}
                Some(Value::String(_)) => self.written(),
                Some(_) => self.unknown("`text`"),
            }
        }
        self.silence(None);
    }

    /// The message what is sent answers, when it answers one.
    fn answers(&mut self, chat: Option<&str>) {
        if self.v.get("replyTo").is_some_and(|r| !r.is_null()) {
            self.message(chat, "replyTo", true);
        }
    }

    /// Whether anyone is notified: said when nobody is, and when people are again of what nobody was to
    /// be notified of (`as_it_is`, which it stays without the param).
    fn silence(&mut self, as_it_is: Option<bool>) {
        self.params.push("silent");
        match self.v.get("silent") {
            Some(Value::Bool(true)) => self.does(Does::Silent),
            Some(Value::Bool(false)) if as_it_is == Some(true) => self.does(Does::NotifiesAgain),
            Some(Value::Bool(false)) => {}
            None | Some(Value::Null) if as_it_is == Some(true) => self.does(Does::Silent),
            None | Some(Value::Null) => {}
            Some(_) => self.unknown("`silent`"),
        }
    }

    /// When the server is to send it.
    fn sent_at(&mut self) {
        match p::i64(self.v, "at") {
            Some(at) => {
                self.say(Said::SentAt(at));
                self.params.push("at");
            }
            None => self.unknown("`at`"),
        }
    }

    /// `schedule`, `reschedule`, `unschedule`: the words that go and when, and, for one the server
    /// has already, how it begins.
    pub(super) fn of_a_later(&mut self, verb: &str) {
        let chat = self.room(false);
        if verb == "schedule" {
            self.in_thread(chat, false);
            self.answers(chat);
            self.sent_at();
            self.written();
            return self.silence(None);
        }
        let later = self.later(chat);
        let begins = later.map(|l| short_line(&l.text, LINE)).unwrap_or_default();
        if verb == "unschedule" {
            if later.is_some() {
                self.say(Said::NotSent(begins));
            }
            return;
        }
        if later.is_some() {
            self.say(Said::Was(begins));
        }
        // It stays the answer it is, which only the server's list says.
        if let Some(answers) = later.and_then(|l| l.answers.as_deref()) {
            self.say(Said::InAnswer(short_line(answers, LINE)));
        }
        self.sent_at();
        self.words("text");
        self.silence(later.map(|l| l.silent));
    }

    /// The scheduled message the param `scheduled` names, of the list the server gave of `chat`'s.
    fn later(&mut self, chat: Option<&str>) -> Option<&'a TalkLater> {
        self.params.push("scheduled");
        let id = self.needed("scheduled")?;
        let later = chat.and_then(|c| self.s.talk_chats.later(c, id));
        match later {
            Some(l) => {
                self.stamp.push(format!("{l:?}"));
                if l.failed {
                    self.does(Does::MayHaveGone);
                }
            }
            None => self.unknown(id),
        }
        later
    }
}

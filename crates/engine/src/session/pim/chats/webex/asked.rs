// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Webex command an AI agent asks for would do, as things are, in the terms Talk's are said in
//! ([`AgentTalk`]): in which space, to whom, with which words and files, on whose account. Every
//! `webex.*` command that always asks has its place here: a test fails for one that hasn't
//! (`webex.settings`, which asks for some of its params, is said as they are).
//!
//! What is hostile here: the params (an agent's: anything) and the names (a stranger's: each on one line,
//! cut, with the address beside it). Someone is named as the space's members say, never as a message
//! does. What can't be named is said as such ([`AgentTalkSaid::Unknown`]): the window then lets nobody
//! allow it. Who is in a space is known once its members were read: until then its name is Webex's or a
//! stranger's word, and nothing says that someone there is of another organisation, so that nothing an
//! agent would do there can be allowed ([`AgentTalkSaid::MembersUnread`]). Nothing here asks Webex or
//! reads a file: a file is said by its path.

use quatrelle_mime::Typed;
use quatrelle_model::pim::talk::{MAX_NAME, MAX_TEXT, TalkSource};
use quatrelle_model::pim::teams::{Attachment, ChatKind, Member, NotifyLevel, OutKind, OutState, Part, Sender, Unsent, one_line, short_line};
use quatrelle_model::pim::webex::{AppLink, DirectTo, MAX_SPACE_MEMBERS, app_link, assumed, is_internal, webex_address_ok};
use serde_json::Value;

use super::super::{AgentTalk, AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Said};
use super::*;
use crate::p;

/// The most characters of a message said to tell which it is.
const LINE: usize = 200;

/// What is said, being put together.
struct Asking<'a> {
    s: &'a Session,
    v: &'a Value,
    said: Vec<Said>,
    params: Vec<&'static str>,
    stamp: Vec<String>,
}

impl Session {
    /// What the Webex command `id` (`webex.send`), run with `v`, would do; none for one that nothing is
    /// said of here.
    pub(in crate::session::pim::chats) fn agent_webex(&self, id: &str, v: &Value) -> Option<AgentTalk> {
        let mut a = Asking { s: self, v, said: vec![], params: vec![], stamp: vec![] };
        a.of(id.strip_prefix("webex.")?)?;
        Some(AgentTalk { said: a.said, params: a.params, accounts: vec![], stamp: a.stamp })
    }
}

impl<'a> Asking<'a> {
    fn say(&mut self, said: Said) {
        self.said.push(said);
    }

    fn does(&mut self, what: Does) {
        self.say(Said::Does(what));
    }

    fn unknown(&mut self, what: &str) {
        self.say(Said::Unknown(short_line(what, MAX_NAME)));
    }

    /// The param `k`, a text that isn't empty; missing, that is said.
    fn needed(&mut self, k: &'static str) -> Option<&'a str> {
        self.params.push(k);
        let given = p::str(self.v, k).filter(|t| !t.is_empty());
        if given.is_none() {
            self.unknown(&format!("`{k}`"));
        }
        given
    }

    /// The switch `k`, which must be there.
    fn switch(&mut self, k: &'static str, what: fn(bool) -> Does) -> Option<bool> {
        self.params.push(k);
        let on = p::bool(self.v, k);
        match on {
            Some(on) => self.does(what(on)),
            None => self.unknown(&format!("`{k}`")),
        }
        on
    }

    /// The account of the messages, by its address.
    fn account(&mut self) {
        self.say(Said::Account(short_line(&self.s.prefs.webex_chat.me.address, MAX_NAME)));
    }

    /// The account of the meetings, when there is one.
    fn meetings_account(&mut self) {
        let user = &self.s.prefs.webex_user;
        if !user.is_empty() {
            self.say(Said::Account(short_line(user, MAX_NAME)));
        }
    }

    /// The space `chat`, which something is done in: its name, the other person's address, how many are in
    /// it, and whether someone there is of another organisation. That is known of its members alone: not
    /// read yet, or read without the other person's address, nothing can be allowed there.
    fn room_of(&mut self, chat: &str) -> Option<&'a ChatRow> {
        self.space(chat, false)
    }

    /// The same; `opened`: it is only shown, which is what reads its members, and may be allowed without.
    fn space(&mut self, chat: &str, opened: bool) -> Option<&'a ChatRow> {
        let s = self.s;
        let Some(row) = s.webex_chats.row(chat) else {
            self.unknown(chat);
            return None;
        };
        let direct = row.kind == ChatKind::OneOnOne;
        let address = s.webex_address_of(chat);
        let id = address.as_deref().unwrap_or(&row.id);
        // The open one's come before its row says how many they are.
        let here = (s.webex_chats.open.as_deref() == Some(chat)).then_some(&s.webex_chats.members);
        let count = usize::try_from(row.members).unwrap_or(usize::MAX).max(here.map_or(0, ChatMembers::len));
        self.say(Said::Room { name: one_line(&row.name), id: short_line(id, MAX_NAME), people: Some(count).filter(|n| *n > 0 && !direct) });
        let me = &s.prefs.webex_chat.me;
        let outside = |m: &Member| m.user_id != me.id && !is_internal(m, &me.org);
        if row.external || here.is_some_and(|m| m.iter().any(outside)) {
            self.does(if direct { Does::Outsider } else { Does::OutsidersHere });
        } else if !direct && count >= MAX_SPACE_MEMBERS {
            self.does(Does::MoreMembers(MAX_SPACE_MEMBERS));
        }
        // A message may give the other person's address first: it doesn't say of which organisation they are.
        let unread = if direct { address.is_none() || (row.unchecked && count == 0) } else { count == 0 };
        if unread {
            self.say(Said::MembersUnread { allowed: opened });
        }
        self.stamp.push(row.id.clone());
        Some(row)
    }

    /// The space the `chat` param names.
    fn room(&mut self) -> Option<&'a ChatRow> {
        let chat = self.needed("chat")?;
        self.room_of(chat)
    }

    /// The same, which the command needs open: another named isn't it.
    fn open_room(&mut self) -> Option<&'a ChatRow> {
        let row = self.room()?;
        if self.s.webex_chats.open.as_deref() == Some(row.id.as_str()) {
            return Some(row);
        }
        self.unknown(&row.id);
        None
    }

    /// Someone of the open space, as its members name them, else by their id alone.
    fn person(&self, id: &str) -> (String, String) {
        let me = &self.s.prefs.webex_chat.me;
        match self.s.webex_chats.members.get(id).filter(|m| m.user_id == id) {
            Some(m) if !m.address.is_empty() => (one_line(&m.name), short_line(&m.address, MAX_NAME)),
            Some(m) => (one_line(&m.name), short_line(id, MAX_NAME)),
            None if me.id == id => (one_line(&me.name), short_line(&me.address, MAX_NAME)),
            None => (String::new(), short_line(id, MAX_NAME)),
        }
    }

    /// `m`, a message of the open space.
    fn message_of(&mut self, m: &ChatMessage, answered: bool) {
        let words = m.plain_or_files();
        let (name, id) = if let Sender::User { id, .. } = &m.sender { self.person(id) } else { Default::default() };
        self.say(Said::Message { line: short_line(&words, LINE), source: TalkSource::User, name, id, answered });
        self.stamp.extend([m.id.clone(), words]);
    }

    /// The message the param `k` names, in the space `row`: only the open one's are here.
    fn message(&mut self, row: Option<&ChatRow>, k: &'static str, answered: bool) -> Option<&'a ChatMessage> {
        let id = self.needed(k)?;
        let c = &self.s.webex_chats;
        let here = row.is_some_and(|r| c.open.as_deref() == Some(r.id.as_str()));
        let m = c.message(id).filter(|m| here && m.deleted.is_none());
        match m {
            Some(m) => self.message_of(m, answered),
            None => self.unknown(id),
        }
        m
    }

    /// The words that go, whole, whom they mention by their address; `known`: whom the message edited
    /// mentions already.
    fn written(&mut self, row: Option<&ChatRow>, known: &[&str]) {
        let Ok(typed) = crate::cmd::message_typed(self.v) else {
            self.unknown("`text`");
            return;
        };
        self.params.extend(["text", "mentions"]);
        // Its looks aren't said: the params, which say them, stay in sight.
        for (k, none) in [("bold", typed.bold.is_empty()), ("italic", typed.italic.is_empty())] {
            if none {
                self.params.push(k);
            }
        }
        if writing::text_of(&typed).is_err() {
            self.say(Said::Text(typed.text.chars().take(MAX_TEXT).collect()));
            self.unknown("`text`");
        } else if row.is_none_or(|r| self.s.webex_chats.mentions_ok(r, &typed, known).is_ok()) {
            let text = self.with_addresses(&typed);
            if !text.trim().is_empty() {
                self.say(Said::Text(text));
            }
            if typed.mentions.iter().any(|(_, id)| id == assumed::EVERYONE) {
                self.does(Does::TellsEveryone);
            }
        } else {
            self.say(Said::Text(typed.text));
            self.unknown("`mentions`");
        }
        self.stamp.push(self.v.get("mentions").map(Value::to_string).unwrap_or_default());
    }

    /// `typed`'s text, each mention (checked) as `@Name (address)`: whoever is told is read, whatever
    /// the words call them.
    fn with_addresses(&self, typed: &Typed) -> String {
        let mut mentions: Vec<_> = typed.mentions.iter().collect();
        mentions.sort_by_key(|(range, _)| range.start);
        let (mut text, mut from) = (String::with_capacity(typed.text.len()), 0);
        for (range, id) in mentions {
            text.push_str(typed.text.get(from..range.start).unwrap_or_default());
            let name = typed.text.get(range.clone()).unwrap_or_default();
            if id == assumed::EVERYONE {
                text.push_str(&format!("@{name}"));
            } else {
                text.push_str(&format!("@{name} ({})", self.person(id).1));
            }
            from = range.end;
        }
        text.push_str(typed.text.get(from..).unwrap_or_default());
        text
    }

    /// The files that go, by their full paths.
    fn files(&mut self) {
        self.params.extend(["files", "pictures"]);
        let Ok(parts) = crate::cmd::message_parts(self.v) else {
            self.unknown("`files`");
            return;
        };
        for Part::File { path } | Part::Picture { path } in &parts {
            self.say(Said::Field(Field::File, short_line(path, MAX_TEXT)));
        }
    }

    /// What `verb` does; none for a command nothing is said of here.
    fn of(&mut self, verb: &str) -> Option<()> {
        match verb {
            // Nothing goes out: neither always asks, and what it shows is named all the same.
            "open" | "older" | "actions" => {
                let chat = p::str(self.v, "chat").filter(|c| !c.is_empty())?;
                self.params.push("chat");
                self.space(chat, true);
            }
            "send" => {
                let row = self.room();
                if self.v.get("replyTo").is_some_and(|r| !r.is_null()) {
                    self.message(row, "replyTo", true);
                }
                self.params.push("replyTo");
                self.written(row, &[]);
                self.account();
                // Last: their paths can be long, and nothing else is to be pushed out of sight by them.
                self.files();
            }
            "edit" => {
                let row = self.open_room();
                let m = self.message(row, "message", false);
                let known: Vec<&str> = m.iter().flat_map(|m| &m.mentions).filter_map(|x| x.user_id.as_deref()).collect();
                self.written(row, &known);
                self.account();
            }
            "delete" => {
                let row = self.open_room();
                self.message(row, "message", false);
                self.does(Does::DeletesMessage);
                self.account();
            }
            "retry" | "discard" => self.going_out(verb == "discard"),
            "startWith" => self.start_with(),
            "download" => self.download(),
            "openInWebex" | "call" => {
                let (to, does) = if verb == "call" { (AppLink::Call, Does::CallsInWebex) } else { (AppLink::Im, Does::OpensInWebex) };
                if let Some(row) = self.room()
                    && self.s.webex_address_of(&row.id).and_then(|a| app_link(to, &a)).is_none()
                {
                    self.unknown(&row.id);
                }
                self.does(does);
            }
            "setRead" | "setFavorite" | "setNotify" | "mute" => self.of_a_room(verb),
            "chat" => {
                let on = self.switch("on", Does::UseWebex);
                self.params.push("deleteCopy");
                if self.s.prefs.webex_chat.me.usable() {
                    self.account();
                }
                match (on, p::bool(self.v, "deleteCopy")) {
                    (Some(false), Some(true)) => self.copy_deleted(),
                    (Some(false), _) => {
                        let lost = u32::try_from(self.s.webex_not_taken()).unwrap_or(u32::MAX);
                        if lost > 0 {
                            self.does(Does::LosesNotKept(lost));
                        }
                    }
                    _ => {}
                }
            }
            "signIn" => {
                if self.s.prefs.webex_chat.on {
                    self.does(Does::UseWebex(true));
                }
                self.does(Does::OpensBrowser);
                self.meetings_account();
            }
            "signOut" => {
                self.meetings_account();
                self.does(Does::SignsOut);
                if self.s.prefs.webex_chat.me.usable() {
                    self.copy_deleted();
                }
            }
            "createMeeting" | "updateMeeting" | "deleteMeeting" => self.meeting(verb),
            _ => return None,
        }
        Some(())
    }

    /// The copy of the messages goes, with what waits to be sent.
    fn copy_deleted(&mut self) {
        self.does(Does::CopyDeleted);
        let waiting = self.s.webex_unsent();
        if waiting > 0 {
            self.does(Does::Loses(waiting));
        }
    }

    /// What `local` names of what goes out, sent again or let go (`dropped`).
    fn going_out(&mut self, dropped: bool) {
        let Some(local) = self.needed("local") else { return };
        let Some(o) = self.s.webex_chats.going_out(local) else { return self.unknown(local) };
        let first = self.s.webex_chats.first(local);
        let row = match first {
            // No space has it yet: for whom it is, which must be known.
            Some(f) if f.name.is_empty() && f.address.is_empty() => {
                self.unknown(local);
                None
            }
            Some(f) => {
                self.say(Said::Who { source: TalkSource::User, name: one_line(&f.name), id: short_line(&f.address, MAX_NAME) });
                self.stamp.extend([f.name.clone(), f.address.clone()]);
                None
            }
            None => self.room_of(&o.chat),
        };
        let open = row.is_some_and(|r| self.s.webex_chats.open.as_deref() == Some(r.id.as_str()));
        self.stamp.push(format!("{:?} {:?}", o.what, o.state));
        let changed = o.what.message().map(|m| self.s.webex_chats.message(m).filter(|_| open));
        match changed {
            Some(Some(m)) => self.message_of(m, false),
            // A change of a message that isn't here can't be said.
            Some(None) => self.unknown(local),
            None => {}
        }
        let words = o.body.plain();
        if !words.trim().is_empty() {
            self.say(Said::Text(words));
        }
        match &o.what {
            OutKind::Delete { .. } if !dropped => self.does(Does::DeletesMessage),
            _ if !dropped => {
                for m in &o.mentions {
                    match m.user_id.as_deref() {
                        Some(assumed::EVERYONE) => self.does(Does::TellsEveryone),
                        Some(id) => {
                            let id = if open { self.person(id).1 } else { short_line(id, MAX_NAME) };
                            self.say(Said::Who { source: TalkSource::User, name: one_line(&m.text), id });
                        }
                        None => {}
                    }
                }
            }
            _ => {}
        }
        if matches!(o.state, OutState::NotSent { reason: Unsent::Unconfirmed, .. }) {
            self.does(Does::MayBeInWebex);
        }
        self.account();
        for part in &o.parts {
            self.say(Said::Field(Field::File, short_line(&part.name, MAX_NAME)));
        }
    }

    fn start_with(&mut self) {
        let s = self.s;
        self.params.extend(["person", "address"]);
        let (person, address) = (p::str(self.v, "person"), p::str(self.v, "address").map(str::trim));
        let to = match (person, address) {
            (Some(id), None) => DirectTo::Person(id.to_string()),
            (None, Some(a)) if webex_address_ok(a) => DirectTo::Address(a.to_string()),
            _ => return self.unknown(address.or(person).unwrap_or("`person`")),
        };
        let known = match &to {
            DirectTo::Person(id) => s.webex_chats.starts.known(id),
            DirectTo::Address(a) => s.webex_chats.starts.at(a),
        };
        let row = s.webex_direct_with(&to);
        if s.webex_to_oneself(&to) {
            self.unknown(address.or(person).unwrap_or_default());
        } else if let Some(p) = known {
            let id = if p.address.is_empty() { &p.id } else { &p.address };
            self.say(Said::Who { source: TalkSource::User, name: one_line(&p.name), id: short_line(id, MAX_NAME) });
            if p.guest && !row.is_some_and(|r| r.external) {
                self.does(Does::Outsider);
            }
        } else if let DirectTo::Address(a) = &to {
            self.say(Said::Who { source: TalkSource::Email, name: String::new(), id: short_line(a, MAX_NAME) });
        } else if row.is_none() {
            self.unknown(person.unwrap_or_default());
        }
        // The one there is, which is written to.
        if let Some(row) = row {
            self.room_of(&row.id);
        }
        let none_known = self.v.get("mentions").and_then(Value::as_array).is_some_and(|m| !m.is_empty());
        self.written(None, &[]);
        if none_known {
            self.unknown("`mentions`");
        }
        self.account();
    }

    fn download(&mut self) {
        let c = &self.s.webex_chats;
        let open = c.open.as_deref().and_then(|o| c.row(o));
        match open {
            Some(row) => {
                self.room_of(&row.id);
            }
            None => self.unknown("`chat`"),
        }
        let m = self.message(open, "message", false);
        if let Some(id) = self.needed("attachment") {
            let named = m.and_then(|m| {
                m.attachments.iter().find_map(|a| match a {
                    Attachment::Shared { id: i, name, .. } if i == id => Some(name.as_str()),
                    _ => None,
                })
            });
            match named {
                // Webex says a file's name once it is asked for: until then, its id.
                Some(name) => self.say(Said::Field(Field::File, short_line(if name.is_empty() { id } else { name }, MAX_NAME))),
                None => self.unknown(id),
            }
        }
        self.params.extend(["to", "unscanned"]);
        match p::str(self.v, "to").filter(|t| !t.is_empty()) {
            Some(to) => self.say(Said::Field(Field::SaveTo, short_line(to, MAX_TEXT))),
            None => self.does(Does::OpensFile),
        }
        if p::bool(self.v, "unscanned") == Some(true) {
            self.does(Does::Unchecked);
        }
    }

    /// How a space is kept on this computer.
    fn of_a_room(&mut self, verb: &str) {
        let row = self.room();
        match verb {
            "setRead" => {
                self.switch("read", Does::Read);
                if self.v.get("message").is_some_and(|m| !m.is_null()) {
                    self.message(row, "message", false);
                }
                self.params.push("message");
            }
            "setFavorite" => {
                self.switch("on", Does::Favorite);
            }
            "setNotify" => {
                if let Some(level) = self.needed("level") {
                    match NotifyLevel::from_code(level) {
                        Some(level) => self.does(Does::Notify(level)),
                        None => self.unknown(level),
                    }
                }
            }
            _ => {
                self.params.push("until");
                match p::i64(self.v, "until") {
                    Some(0) => self.does(Does::Unmutes),
                    Some(until) => self.say(Said::MutedUntil(until)),
                    None => self.unknown("`until`"),
                }
            }
        }
    }

    fn meeting(&mut self, verb: &str) {
        let s = self.s;
        // The one there is, or the one a window gave up on, by its number.
        if let (true, Some(ask)) = (verb == "deleteMeeting", p::u64(self.v, "ask")) {
            self.params.push("ask");
            let answered = || s.webex.answers.get(&ask).and_then(|m| m.as_ref().ok()).and_then(|m| s.webex_meeting_known(&m.id));
            match s.webex.asks.get(&ask).map(|a| (a.fields.title.clone(), a.fields.start)).or_else(answered) {
                Some((name, start)) => self.say(Said::Meeting { name: one_line(&name), start }),
                None => self.unknown(&ask.to_string()),
            }
        } else if verb != "createMeeting"
            && let Some(id) = self.needed("id")
        {
            match s.webex_meeting_known(id) {
                Some((name, start)) => self.say(Said::Meeting { name: one_line(&name), start }),
                None => self.unknown(id),
            }
            self.stamp.push(id.to_string());
        }
        // What it becomes; its end, whether it lasts all day and its repeat are left to the params.
        if verb != "deleteMeeting" {
            match crate::cmd::meeting_given(s, self.v) {
                Some((name, start)) => {
                    self.say(Said::Meeting { name: one_line(&name), start });
                    self.params.extend(["summary", "start"]);
                }
                None => self.unknown("`summary`, `start`"),
            }
        }
        if p::bool(self.v, "quiet") == Some(true) {
            self.params.push("quiet");
            self.does(Does::Silent);
        }
        self.meetings_account();
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Teams command an AI agent asks for would do, as things are, in the terms Talk's are said in
//! ([`AgentTalk`]): in which conversation, with whom, each person of another organisation by their name and
//! their address, with which words and files, on whose account; and who comes in to a meeting. Every
//! `teams.*` command that asks has its place here, and so have the two of the calendar that are Teams':
//! a test fails for one that hasn't. A conversation and its people are said in `asked/people.rs`, the
//! meetings in `asked/meetings.rs`.
//!
//! What is hostile here: the params (an agent's: anything) and the names (a stranger's: each on one line,
//! cut, with the address Teams gives beside it, and what doesn't add up between the two). Someone is named
//! as the conversation's members say, never as a message does. What can't be named is said as such, and
//! the window then lets nobody allow it: a param that names nothing here ([`AgentTalkSaid::Unknown`]),
//! people Teams doesn't say ([`AgentTalkSaid::PeopleUnsaid`]) or gives no address for
//! ([`AgentTalkSaid::NoAddress`]). Nor can anything that would reach someone outside who isn't accepted yet
//! ([`AgentTalkSaid::Stranger`]). Nothing here asks Teams or reads a file: a file is said by its path.

use quatrelle_mime::{Typed, teams_compose_typed};
use quatrelle_model::pim::talk::{MAX_NAME, MAX_TEXT, TalkSource};
use quatrelle_model::pim::teams::{Attachment, ChatRow, NotifyLevel, OutKind, OutState, Part, Sender, Unsent, one_line, same_reaction, short_line};
use serde_json::Value;

use super::super::{AgentTalk, AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Said};
use super::*;
use crate::p;

mod meetings;
mod people;

use people::Reach;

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
    /// What the command `id` (`teams.send`, `event.teamsMeeting`), run with `v`, would do; none for one
    /// that nothing is said of here.
    pub(in crate::session::pim::chats) fn agent_teams(&self, id: &str, v: &Value) -> Option<AgentTalk> {
        let mut a = Asking { s: self, v, said: vec![], params: vec![], stamp: vec![] };
        match id {
            "event.teamsMeeting" => a.meeting(),
            "calendar.teamsMeetingAccess" => a.meetings_to_come(),
            _ => a.of(id.strip_prefix("teams.")?)?,
        }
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

    fn field(&mut self, field: Field, value: &str, most: usize) {
        self.say(Said::Field(field, short_line(value, most)));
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
    fn switch(&mut self, k: &'static str, what: fn(bool) -> Does) {
        self.params.push(k);
        match p::bool(self.v, k) {
            Some(on) => self.does(what(on)),
            None => self.unknown(&format!("`{k}`")),
        }
    }

    /// The account it is done with, by its address.
    fn account(&mut self) {
        self.say(Said::Account(short_line(&self.s.prefs.teams.address, MAX_NAME)));
    }

    /// `m`, a message of the open conversation.
    fn message_of(&mut self, m: &ChatMessage) {
        let words = m.plain_or_files();
        let (name, id) = if let Sender::User { id, .. } = &m.sender { self.person(id) } else { (settings::sender_shown(&m.sender), String::new()) };
        self.say(Said::Message { line: short_line(&words, LINE), source: TalkSource::User, name, id, answered: false });
        self.stamp.extend([m.id.clone(), words]);
    }

    /// The message the param `k` names, in the conversation `row`: only the open one's are here. `gone`: a
    /// deleted one, which is what is asked for.
    fn message(&mut self, row: Option<&ChatRow>, k: &'static str, gone: bool) -> Option<&'a ChatMessage> {
        let id = self.needed(k)?;
        let t = &self.s.teams;
        let here = row.is_some_and(|r| t.open.as_deref() == Some(r.id.as_str()));
        let m = t.window.iter().find(|m| here && m.id == id && m.deleted.is_some() == gone);
        match m {
            Some(m) => self.message_of(m),
            None => self.unknown(id),
        }
        m
    }

    /// The words that go, whole, whom they mention with their address; `known`: whom the message edited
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
        let chat = row.map_or("", |r| r.id.as_str());
        let (body, marks) = teams_compose_typed(&typed);
        if !files::fits(&body, &marks, &[]) {
            self.say(Said::Text(typed.text.chars().take(MAX_TEXT).collect()));
            self.unknown("`text`");
        } else if self.s.teams.mentions_ok(chat, &typed, &self.s.prefs.teams.tenant_id, known).is_err() {
            self.say(Said::Text(typed.text));
            self.unknown("`mentions`");
        } else {
            let text = self.with_addresses(&typed);
            if !text.trim().is_empty() {
                self.say(Said::Text(text));
            }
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
            text.push_str(&format!("@{name} ({})", self.person(id).1));
            from = range.end;
        }
        text.push_str(typed.text.get(from..).unwrap_or_default());
        text
    }

    /// The files that go, by their full paths; `outside`: to someone outside the organisation too.
    fn files(&mut self, outside: bool) {
        self.params.extend(["files", "pictures"]);
        let parts = crate::cmd::message_parts(self.v).ok().filter(|p| files::parts_ok(p).is_ok());
        let Some(parts) = parts else { return self.unknown("`files`") };
        self.shared(parts.iter().any(|p| matches!(p, Part::File { .. })), outside);
        for Part::File { path } | Part::Picture { path } in &parts {
            self.field(Field::File, path, MAX_TEXT);
        }
    }

    /// What comes with files that go to people `outside`: they are shared from the user's OneDrive, or not
    /// at all while the user keeps them inside.
    fn shared(&mut self, files: bool, outside: bool) {
        match self.s.prefs.teams.files_outside {
            _ if !(files && outside) => {}
            true => self.does(Does::SharesOutside),
            false => self.say(Said::FilesStay),
        }
    }

    /// What `verb` does; none for a command nothing is said of here.
    fn of(&mut self, verb: &str) -> Option<()> {
        match verb {
            // Nothing goes out, nor always asks; what it shows is named all the same.
            "open" | "older" | "actions" | "link" => {
                let chat = p::str(self.v, "chat").filter(|c| !c.is_empty())?;
                self.params.push("chat");
                self.space(chat, Reach::Nobody);
            }
            "forward" | "replyPrivately" | "messageLink" => {
                let row = self.room(Reach::Nobody);
                self.message(row, "message", false);
                if verb == "forward"
                    && let Some(to) = self.needed("to")
                {
                    self.space(to, Reach::Nobody);
                }
            }
            "send" => {
                let row = self.room(Reach::Them);
                self.written(row, &[]);
                self.account();
                // Last: their paths can be long, and nothing else is to be pushed out of sight by them.
                self.files(row.is_some_and(|r| r.external));
            }
            "edit" => {
                let row = self.room(Reach::Them);
                let m = self.message(row, "message", false);
                let known: Vec<&str> = m.iter().flat_map(|m| &m.mentions).filter_map(|x| x.user_id.as_deref()).collect();
                self.written(row, &known);
                self.account();
            }
            "delete" => {
                let row = self.room(Reach::Them);
                self.message(row, "message", false);
                self.does(Does::DeletesMessage);
                self.account();
            }
            "undelete" => {
                let row = self.room(Reach::Them);
                self.message(row, "message", true);
                self.does(Does::Restores);
                self.account();
            }
            "react" => {
                let row = self.room(Reach::Them);
                let m = self.message(row, "message", false);
                if let Some(emoji) = self.needed("emoji") {
                    let shown = m.map(|m| self.s.teams.shown_reactions(m, &self.s.prefs.teams.object_id)).unwrap_or_default();
                    let mine = shown.iter().any(|r| r.mine && same_reaction(r.emoji, emoji));
                    self.field(if mine { Field::ReactionBack } else { Field::Reaction }, emoji, MAX_NAME);
                }
                self.account();
            }
            "retry" | "discard" => self.going_out(verb == "discard"),
            "shareInOneDrive" => self.on_onedrive(),
            "create" => self.create(),
            "newInTeams" => {
                self.addresses();
                self.does(Does::OpensInTeams);
            }
            "mailInstead" => self.mail_instead(),
            "accept" => {
                let row = self.room(Reach::Accepted);
                if row.is_some_and(|r| !r.stranger) {
                    self.unknown("`chat`");
                }
                self.does(Does::Accepts);
            }
            "call" => self.call(),
            "openInTeams" => {
                self.room_or_open();
                self.does(Does::OpensInTeams);
            }
            "openFile" => self.open_file(),
            "picture" => {
                // One kept with a message, or a photo: Teams', and never asked about.
                if p::str(self.v, "kind").is_some_and(|k| k == "hosted" || k == "photo") {
                    return None;
                }
                // The open one is what counts, whichever the params name.
                if self.s.teams.open_is_strangers() {
                    self.open_room(Reach::Them);
                }
                self.params.push("kind");
                if let Some(url) = self.needed("url") {
                    self.say(Said::PictureFrom(short_line(url, MAX_TEXT)));
                }
            }
            "setRead" | "hide" | "rename" | "leave" | "setFavorite" | "setNotify" | "mute" | "setArchived" | "remind" | "pin" | "unreadFrom" => {
                self.of_a_room(verb)
            }
            "settings" => self.settings(),
            "signIn" | "reopenSignIn" => self.does(Does::OpensBrowser),
            "signOut" => {
                self.does(Does::SignsOutOfTeams);
                self.params.push("deleteCopy");
                match self.v.get("deleteCopy") {
                    None | Some(Value::Null | Value::Bool(false)) => {}
                    Some(Value::Bool(true)) => self.does(Does::CopyDeleted),
                    Some(_) => self.unknown("`deleteCopy`"),
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// How a conversation is, for everyone in it or for the user alone.
    fn of_a_room(&mut self, verb: &str) {
        // What everyone in it sees; the rest is the user's own.
        let theirs = matches!(verb, "rename" | "leave" | "pin");
        let row = self.room(if theirs { Reach::Them } else { Reach::Nobody });
        match verb {
            "setRead" => {
                self.switch("read", Does::Read);
                if self.v.get("message").is_some_and(|m| !m.is_null()) {
                    self.message(row, "message", false);
                }
                self.params.push("message");
            }
            "unreadFrom" => {
                self.message(row, "message", false);
                self.does(Does::UnreadFrom);
            }
            "hide" => self.switch("on", Does::Hides),
            "rename" => {
                if let Some(name) = self.needed("name") {
                    self.field(Field::Name, name, MAX_NAME);
                }
            }
            "leave" => self.does(Does::Leaves),
            "setFavorite" => self.switch("on", Does::Favorite),
            "setArchived" => self.switch("on", Does::Archived),
            "setNotify" => {
                if let Some(level) = self.needed("level") {
                    match NotifyLevel::from_code(level) {
                        Some(level) => self.does(Does::Notify(level)),
                        None => self.unknown(level),
                    }
                }
            }
            "mute" => {
                self.params.push("until");
                match p::i64(self.v, "until") {
                    Some(0) => self.does(Does::Unmutes),
                    Some(until) => self.say(Said::MutedUntil(until)),
                    None => self.unknown("`until`"),
                }
            }
            "remind" => {
                self.message(row, "message", false);
                self.params.push("at");
                match p::i64(self.v, "at") {
                    Some(0) => self.does(Does::Unremind),
                    Some(at) => self.say(Said::Remind(at)),
                    None => self.unknown("`at`"),
                }
            }
            _ => self.pin(row),
        }
    }

    /// A message pinned; or unpinned, which may be one that is only in the band.
    fn pin(&mut self, row: Option<&ChatRow>) {
        let t = &self.s.teams;
        let id = p::str(self.v, "message").unwrap_or_default();
        let pinned = t.pinned.as_ref().filter(|(chat, _)| row.is_some_and(|r| r.id == *chat)).and_then(|(_, l)| l.iter().find(|p| p.id == id));
        match pinned {
            Some(pin) if !t.window.iter().any(|m| m.id == id) => {
                self.params.push("message");
                self.say(Said::Message {
                    line: short_line(&pin.excerpt, LINE),
                    source: TalkSource::User,
                    name: pin.author.clone(),
                    id: String::new(),
                    answered: false,
                });
                self.stamp.push(pin.id.clone());
            }
            _ => {
                self.message(row, "message", false);
            }
        }
        self.switch("on", Does::Pin);
    }

    /// What goes out in the open conversation and the params name.
    fn outgoing(&mut self) -> Option<&'a Outgoing> {
        self.params.extend(["seq", "local"]);
        let t = &self.s.teams;
        let found = crate::cmd::outgoing_given(self.v).and_then(|(seq, local)| t.outgoing_at(seq, local)).ok().and_then(|i| t.outgoing.get(i));
        match found {
            Some(o) => self.stamp.push(format!("{} {:?} {:?}", o.local, o.what, o.state)),
            None => self.unknown("`seq`"),
        }
        found
    }

    /// The files of a message going out: by their full paths when this run was given them, else by their names.
    fn parts_of(&mut self, o: &Outgoing) {
        let paths = self.s.teams.files.paths_of(&o.chat, &o.local);
        for Part::File { path } | Part::Picture { path } in paths {
            self.field(Field::File, path, MAX_TEXT);
        }
        for part in o.parts.iter().filter(|_| paths.is_empty()) {
            self.field(Field::File, &part.name, MAX_NAME);
        }
    }

    /// What `seq` names of what goes out, sent again or let go (`dropped`).
    fn going_out(&mut self, dropped: bool) {
        let Some(o) = self.outgoing() else { return };
        let row = self.space(&o.chat, if dropped { Reach::Nobody } else { Reach::Them });
        if let Some(id) = o.what.message() {
            match self.s.teams.window.iter().find(|m| m.id == id) {
                Some(m) => self.message_of(m),
                // A change of a message that isn't here can't be said.
                None => self.unknown(id),
            }
        }
        let words = o.body.plain();
        if !words.trim().is_empty() {
            self.say(Said::Text(words));
        }
        match &o.what {
            OutKind::Delete { .. } if !dropped => self.does(Does::DeletesMessage),
            OutKind::Undelete { .. } if !dropped => self.does(Does::Restores),
            OutKind::React { emoji, on, .. } => self.field(if *on { Field::Reaction } else { Field::ReactionBack }, emoji, MAX_NAME),
            _ => {}
        }
        if !dropped {
            for user in o.mentions.iter().filter_map(|m| m.user_id.as_deref()) {
                let (name, id) = self.person(user);
                self.say(Said::Who { source: TalkSource::User, name, id });
            }
        }
        if matches!(o.state, OutState::NotSent { reason: Unsent::Unconfirmed, .. }) {
            self.does(Does::MayBeInTeams);
        }
        self.account();
        if !dropped {
            // Others outside than the list of its people has yet: it goes to them now.
            if matches!(o.state, OutState::NotSent { reason: Unsent::OutsideChanged, .. }) {
                o.refused.iter().for_each(|address| self.outsider("", address));
            }
            self.shared(o.parts.iter().any(|p| !p.picture), row.is_some_and(|r| r.external));
        }
        self.parts_of(o);
    }

    /// A message whose file couldn't be shared with someone outside: the file's own page, in the browser.
    fn on_onedrive(&mut self) {
        let Some(o) = self.outgoing() else { return };
        self.space(&o.chat, Reach::Them);
        for address in &o.refused {
            self.outsider("", address);
        }
        self.parts_of(o);
        match &o.page {
            Some(page) => self.field(Field::Link, page, MAX_TEXT),
            None => self.unknown("`seq`"),
        }
        self.does(Does::OpensBrowser);
    }

    /// The open conversation's other members called, in Teams.
    fn call(&mut self) {
        self.params.push("video");
        let row = self.open_room(Reach::Them);
        if row.is_some() && self.s.teams_callable().is_none() {
            self.unknown("`chat`");
        }
        self.does(Does::CallsInTeams(p::bool(self.v, "video") == Some(true)));
    }

    /// A file someone shared, opened with its program.
    fn open_file(&mut self) {
        let row = self.room(Reach::Them);
        let m = self.message(row, "message", false);
        if let Some(id) = self.needed("attachment") {
            let file = m.and_then(|m| {
                m.attachments.iter().find_map(|a| match a {
                    Attachment::File { id: i, name, url, .. } if i == id => Some((name, url)),
                    _ => None,
                })
            });
            match file {
                Some((name, url)) => {
                    self.field(Field::File, name, MAX_NAME);
                    self.stamp.push(url.clone());
                }
                None => self.unknown(id),
            }
        }
        self.does(Does::OpensFile);
    }

    /// The settings: those that say where Teams signs in and what may leave the organisation; the others
    /// are left to the params.
    fn settings(&mut self) {
        let v = self.v;
        for (k, field) in [("clientId", Field::ClientId), ("tenant", Field::Tenant)] {
            if let Some(id) = v.get(k) {
                self.params.push(k);
                match id.as_str() {
                    Some(id) => self.field(field, id, MAX_NAME),
                    None => self.unknown(&format!("`{k}`")),
                }
            }
        }
        for (k, what) in [("on", Does::UseTeams as fn(bool) -> Does), ("filesOutside", Does::FilesOutside)] {
            if v.get(k).is_some() {
                self.switch(k, what);
            }
        }
    }
}

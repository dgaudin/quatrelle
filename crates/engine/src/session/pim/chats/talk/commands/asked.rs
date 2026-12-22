// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Talk command an AI agent asks for would do, as things are ([`Session::agent_talk`]): on
//! whose account, in which conversation, to whom, with which words, answers or file. The window
//! says it in the user's language before they allow it; the params alone say a token, a number.
//! Every `talk.*` command that asks has its place here: a test fails for one that hasn't.
//!
//! What is hostile here: the params (an agent's: anything) and the names (a stranger's: each on one
//! line, without direction characters, cut, its id beside it). What can't be named is said as such
//! ([`AgentTalkSaid::Unknown`]): the window then lets nobody allow it. Nothing here asks a server or
//! reads a file: a file is said by its path.

use quatrelle_model::pim::talk::{
    ClearAfter, NewPoll, NewRoom, POLL_ANSWER, POLL_OPTIONS_MAX, POLL_QUESTION, StatusKind, TalkPoll, TalkSource, poll_number,
};
use quatrelle_model::pim::teams::{MAX_REACTIONS, NotifyLevel, Sender, same_reaction, short_line};
use serde_json::Value;

use super::*;
use crate::p;

/// The most characters of a message said to tell which it is.
const LINE: usize = 200;
/// The most of a list's entries looked at (a command takes fewer: such a one is refused).
const LISTED: usize = 100;

/// What a Talk command an agent asks for would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentTalk {
    /// In the order it is said: the conversation, who and what, then what follows from it.
    pub said: Vec<AgentTalkSaid>,
    /// The params `said` says whole.
    pub params: Vec<&'static str>,
    /// The accounts it acts for (their ids).
    pub accounts: Vec<String>,
    /// What isn't said but tells whether it is still what was asked about: a poll whole, a message
    /// past what is shown of it.
    pub stamp: Vec<String>,
}

/// One thing the question says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentTalkSaid {
    /// The account, by its address.
    Account(String),
    /// The conversation: its name, what tells it from another of that name (the other person's id in
    /// one of two, else its token), and how many people are in it when that is known.
    Room {
        name: String,
        id: String,
        people: Option<usize>,
    },
    /// Someone, a group or an address (the name empty for a guest who gave none).
    Who {
        source: TalkSource,
        name: String,
        id: String,
    },
    /// A message: how it begins, and whose it is; `answered`, the one what is sent answers.
    Message {
        line: String,
        source: TalkSource,
        name: String,
        id: String,
        answered: bool,
    },
    /// An appointment's title and start (seconds since 1970).
    Meeting {
        name: String,
        start: i64,
    },
    /// An invitation waiting.
    Invitation {
        inviter: String,
        room: String,
        server: String,
    },
    /// Who calls.
    Caller {
        name: String,
        guest: bool,
    },
    Field(AgentTalkField, String),
    /// A reminder's time (seconds since 1970).
    Remind(i64),
    /// A text that goes, whole (at most [`talk::MAX_TEXT`] characters).
    Text(String),
    Does(AgentTalkDoes),
    /// What the params name isn't here: this much of what they say.
    Unknown(String),
}

/// What an [`AgentTalkSaid::Field`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentTalkField {
    /// A new name.
    Name,
    GroupName,
    Question,
    /// An answer of a poll to be made, by its place from 1.
    Answer(usize),
    /// An answer voted for.
    Vote,
    File,
    SaveTo,
    StatusMessage,
    Reaction,
    ReactionBack,
    Link,
}

/// What a command does, or what comes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentTalkDoes {
    /// Everyone in a group or a team joins.
    GroupJoins,
    /// Someone is invited by e-mail: guests may then join with the link.
    GuestsMayJoin,
    /// Those here only through the group leave with it.
    GroupLeaves,
    PersonLeaves,
    Moderator(bool),
    /// The conversation is one anyone with its link joins; it is on another server.
    OpenByLink,
    Elsewhere,
    Read(bool),
    Favorite(bool),
    Notify(NotifyLevel),
    Calls(bool),
    Archived(bool),
    Pin(bool),
    Unremind,
    Anonymous,
    Multiple,
    VoteBack,
    /// Nobody votes any more; it has ended already.
    PollEnds,
    PollEnded,
    Clears,
    Leaves,
    Deletes,
    DeletesMessage,
    NoDescription,
    Status(StatusKind),
    ClearAfter(ClearAfter),
    OpensBrowser,
    OpensFile,
}

use AgentTalkDoes as Does;
use AgentTalkField as Field;
use AgentTalkSaid as Said;

impl AgentTalk {
    /// Whether everything it acts on could be named.
    pub fn named(&self) -> bool {
        !self.said.iter().any(|s| matches!(s, Said::Unknown(_)))
    }
}

/// What is said, being put together.
struct Asked<'a> {
    s: &'a Session,
    v: &'a Value,
    said: Vec<Said>,
    /// Said after the rest: what comes with it.
    then: Vec<Said>,
    params: Vec<&'static str>,
    accounts: Vec<String>,
    stamp: Vec<String>,
}

impl Session {
    /// What the Talk command `id`, run with `v`, would do as things are; none for one that isn't
    /// Talk's, or that no agent is asked about.
    pub fn agent_talk(&self, id: &str, v: &Value) -> Option<AgentTalk> {
        let verb = id.strip_prefix("talk.")?;
        let mut a = Asked { s: self, v, said: vec![], then: vec![], params: vec![], accounts: vec![], stamp: vec![] };
        a.of(verb)?;
        let mut said = a.said;
        said.append(&mut a.then);
        Some(AgentTalk { said, params: a.params, accounts: a.accounts, stamp: a.stamp })
    }

    /// The account kept from agents that the Talk command `id` with `v` would act for without its
    /// params naming it: the open conversation's, or the one it falls back on.
    pub(crate) fn agent_talk_hidden(&self, id: &str, v: &Value) -> Option<String> {
        id.strip_prefix("talk.")?;
        let accounts = match self.agent_talk(id, v) {
            Some(a) => a.accounts,
            // The search asks the server of each account.
            None if matches!(id, "talk.search" | "talk.searchMore") => self.talk_chats.running.keys().cloned().collect(),
            // One that isn't asked about and names nothing is about the open conversation.
            None if v.get("chat").is_some_and(|c| !c.is_null()) || v.get("account").is_some_and(|c| !c.is_null()) => Vec::new(),
            None => self.talk_chats.open.as_deref().and_then(talk::split_row_id).map(|(a, _)| a.to_string()).into_iter().collect(),
        };
        accounts.into_iter().find(|a| !self.agent_sees(a))
    }
}

/// Someone who wrote a message: what they are, their name, their id (with its server for someone of
/// another).
fn author(from: &Sender) -> (TalkSource, String, String) {
    let line = |t: &str| short_line(t, talk::MAX_NAME);
    match from {
        Sender::User { id, name, .. } => (TalkSource::User, line(name), line(id)),
        Sender::Guest { id, name } => (TalkSource::Guest, line(name), line(id)),
        Sender::Federated { id, name, server } if id.contains('@') || server.is_empty() => (TalkSource::Federated, line(name), line(id)),
        Sender::Federated { id, name, server } => (TalkSource::Federated, line(name), line(&format!("{id}@{server}"))),
        Sender::App { id, name } => (TalkSource::Other, line(name), line(id)),
        Sender::Deleted | Sender::Nobody => (TalkSource::Other, String::new(), String::new()),
    }
}

impl<'a> Asked<'a> {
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
        self.say(Said::Unknown(short_line(what, talk::MAX_NAME)));
    }

    /// The param `k`, a text that isn't empty.
    fn text(&self, k: &str) -> Option<&'a str> {
        p::str(self.v, k).filter(|t| !t.is_empty())
    }

    /// The param `k`, a text; missing, that is said.
    fn needed(&mut self, k: &'static str) -> Option<&'a str> {
        let given = self.text(k);
        if given.is_none() {
            self.unknown(&format!("`{k}`"));
        }
        given
    }

    /// The switch `k`, which must be there.
    fn switch(&mut self, k: &'static str, what: fn(bool) -> Does) {
        match p::bool(self.v, k) {
            Some(on) => {
                self.does(what(on));
                self.params.push(k);
            }
            None => self.unknown(&format!("`{k}`")),
        }
    }

    /// The account it is for, by its address, after the rest.
    fn account(&mut self, id: &str) {
        self.accounts.push(id.to_string());
        match self.s.account(id) {
            Some(a) => self.then.push(Said::Account(short_line(&a.config.email, talk::MAX_NAME))),
            None => self.unknown(id),
        }
    }

    /// The conversation `chat` (a row id), then its account.
    fn room_of(&mut self, chat: &str) {
        let t = &self.s.talk_chats;
        let account = talk::split_row_id(chat).map(|(a, _)| a.to_string());
        match (t.row(chat), t.room(chat)) {
            (Some(row), Some(room)) => {
                let id = row.person.as_deref().unwrap_or(&room.token);
                self.say(Said::Room { name: bounded_name(&row.name), id: short_line(id, talk::MAX_NAME), people: self.s.talk_people_of(chat) });
                if room.federated {
                    self.then.push(Said::Does(Does::Elsewhere));
                }
                if room.kind == ChatKind::Public {
                    self.then.push(Said::Does(Does::OpenByLink));
                }
            }
            _ => self.unknown(chat),
        }
        if let Some(account) = account {
            self.account(&account);
        }
    }

    /// The conversation the `chat` param names; without it, the open one where `or_open`.
    fn room(&mut self, or_open: bool) -> Option<&'a str> {
        let chat = match self.text("chat") {
            Some(c) => Some(c),
            None if or_open && self.v.get("chat").is_none_or(Value::is_null) => self.s.talk_chats.open.as_deref(),
            None => None,
        };
        self.params.push("chat");
        match chat {
            Some(c) => self.room_of(c),
            None => self.unknown("`chat`"),
        }
        chat
    }

    /// The conversation the command needs open: another named isn't it.
    fn open_room(&mut self) -> Option<&'a str> {
        let chat = self.room(true)?;
        if self.s.talk_chats.open.as_deref() != Some(chat) {
            self.unknown(chat);
        }
        Some(chat)
    }

    fn who(&mut self, source: TalkSource, name: &str, id: &str) {
        self.say(Said::Who { source, name: bounded_name(name), id: short_line(id, talk::MAX_NAME) });
    }

    /// The message the param `k` names, of the conversation `chat`: only the open one's are here.
    fn message(&mut self, chat: Option<&str>, k: &'static str, answered: bool) {
        self.params.push(k);
        let Some(id) = self.needed(k) else { return };
        let here = chat.is_some_and(|c| self.s.talk_chats.open.as_deref() == Some(c));
        match self.s.talk_chats.window.iter().find(|m| here && m.id == id) {
            Some(m) => {
                let words = m.plain_or_files();
                let (source, name, id) = author(&m.sender);
                self.say(Said::Message { line: short_line(&words, LINE), source, name, id, answered });
                self.stamp.push(words);
            }
            None => self.unknown(id),
        }
    }

    /// `text`, which goes; past a message's length, which no command takes, it is cut and said not
    /// to be whole.
    fn goes(&mut self, text: &str, k: &'static str) {
        match text.char_indices().nth(talk::MAX_TEXT) {
            Some((end, _)) => {
                self.say(Said::Text(text.get(..end).unwrap_or_default().to_string()));
                self.unknown(&format!("`{k}`"));
            }
            None => self.say(Said::Text(text.to_string())),
        }
    }

    /// The text the param `k` gives, as it goes.
    fn words(&mut self, k: &'static str) {
        if let Some(t) = self.needed(k) {
            self.goes(t, k);
            self.params.push(k);
        }
    }

    /// The text the param `text` gives with its mentions, as Talk is given it: each is `@"id"`, so
    /// what a mention names is read whatever it is called.
    fn written(&mut self) {
        let Some(typed) = self.needed("text") else { return };
        if typed.chars().nth(talk::MAX_TEXT).is_some() {
            return self.goes(typed, "text");
        }
        match self.s.talk_written(typed, self.v.get("mentions")) {
            Ok(text) => {
                self.goes(&text, "text");
                self.params.extend(["text", "mentions"]);
            }
            Err(_) => {
                self.goes(typed, "text");
                self.unknown("`mentions`");
            }
        }
    }

    /// Those the `people` param names, as `account`'s directory gave them.
    fn people(&mut self, account: &str) -> Vec<talk::TalkPick> {
        self.params.push("people");
        let given = self.v.get("people").and_then(Value::as_array).filter(|l| !l.is_empty());
        let Some(given) = given else {
            self.unknown("`people`");
            return Vec::new();
        };
        let mut picked = Vec::new();
        for one in given.iter().take(LISTED) {
            let source = one.get("source").and_then(Value::as_str).and_then(TalkSource::from_code);
            let id = one.get("id").and_then(Value::as_str);
            match (source, id) {
                (Some(source), Some(id)) => match self.s.talk_known(account, source, id) {
                    Some(p) => {
                        self.who(p.source, &p.name, &p.id);
                        picked.push(p);
                    }
                    None => self.unknown(id),
                },
                _ => self.unknown(&one.to_string()),
            }
        }
        if given.len() > LISTED {
            self.unknown("`people`");
        }
        let brings = |of: fn(TalkSource) -> bool| picked.iter().any(|p| of(p.source));
        if brings(|k| matches!(k, TalkSource::Group | TalkSource::Team)) {
            self.then.push(Said::Does(Does::GroupJoins));
        }
        if brings(|k| k == TalkSource::Email) {
            self.then.push(Said::Does(Does::GuestsMayJoin));
        }
        picked
    }

    /// The participant the `person` param numbers, in the conversation `chat`.
    fn person(&mut self, chat: Option<&str>) -> Option<TalkSource> {
        self.params.push("person");
        let Some(n) = p::i64(self.v, "person") else {
            self.unknown("`person`");
            return None;
        };
        match chat.and_then(|c| self.s.talk_someone(c, n)) {
            Some(m) => {
                let source = m.source;
                self.who(source, &m.name, &m.id);
                Some(source)
            }
            None => {
                self.unknown(&n.to_string());
                None
            }
        }
    }

    /// The poll the `poll` param numbers, by its question.
    fn poll(&mut self) -> Option<&'a TalkPoll> {
        self.params.push("poll");
        let given = self.needed("poll")?;
        let Some(poll) = poll_number(given).and_then(|n| self.s.talk_chats.polls.known.get(&n)) else {
            self.unknown(given);
            return None;
        };
        self.field(Field::Question, &poll.question, POLL_QUESTION);
        if poll.closed {
            self.does(Does::PollEnded);
        }
        self.stamp.push(format!("{:?}", (poll.id, &poll.options, poll.cut, poll.closed, poll.anonymous, poll.max_votes)));
        Some(poll)
    }

    /// The accounts a change of the user's own status is for.
    fn own_accounts(&mut self) {
        self.params.extend(["account", "all"]);
        let all = p::bool(self.v, "all").unwrap_or(false);
        match self.s.talk_status_targets(p::str(self.v, "account"), all) {
            Ok(accounts) => accounts.iter().for_each(|a| self.account(a)),
            Err(_) => self.unknown(self.text("account").unwrap_or("`account`")),
        }
    }

    /// What `verb` does; none for a command nobody is asked about.
    fn of(&mut self, verb: &str) -> Option<()> {
        match verb {
            "createMeeting" | "updateMeeting" | "deleteMeeting" => self.meeting(verb),
            "send" | "edit" | "delete" | "react" | "sendPrivately" | "retry" | "discard" => self.of_a_message(verb),
            "pin" | "remind" | "unreadFrom" => {
                let chat = self.room(false);
                self.message(chat, "message", false);
                match verb {
                    "pin" => self.switch("on", Does::Pin),
                    "remind" => match p::i64(self.v, "at") {
                        Some(0) => self.does(Does::Unremind),
                        Some(at) => self.say(Said::Remind(at)),
                        None => self.unknown("`at`"),
                    },
                    _ => {}
                }
                self.params.push("at");
            }
            "setStatus" | "setStatusMessage" | "clearStatusMessage" => self.own_status(verb),
            "startWith" => self.start_with(),
            "addPeople" => {
                let chat = self.room(false);
                let account = chat.and_then(talk::split_row_id).map(|(a, _)| a).unwrap_or_default();
                self.people(account);
            }
            "removePerson" => {
                let chat = self.room(false);
                let group = self.person(chat).map(|s| matches!(s, TalkSource::Group | TalkSource::Team));
                match group {
                    Some(true) => self.does(Does::GroupLeaves),
                    Some(false) => self.does(Does::PersonLeaves),
                    None => {}
                }
            }
            "setModerator" => {
                let chat = self.room(false);
                self.person(chat);
                self.switch("on", Does::Moderator);
            }
            "createPoll" | "vote" | "closePoll" => self.of_a_poll(verb),
            "sendVoice" | "attach" => {
                let chat = self.open_room();
                if let Some(path) = self.needed("path") {
                    self.field(Field::File, path, talk::MAX_TEXT);
                    self.params.push("path");
                }
                if self.v.get("replyTo").is_some_and(|r| !r.is_null()) {
                    self.message(chat, "replyTo", true);
                }
            }
            "download" => self.download(),
            "setRead" | "setFavorite" | "setNotify" | "setCalls" | "setArchived" | "rename" | "describe" | "clearHistory" | "leave"
            | "deleteConversation" => self.of_a_room(verb),
            "create" | "newWithMail" | "replyByTalk" => self.make(verb),
            "accept" | "decline" => self.invitation(),
            "joinCall" | "joinRinging" => self.join(verb),
            _ => return None,
        }
        Some(())
    }

    fn meeting(&mut self, verb: &str) {
        let s = self.s;
        // A window gave up on one asked for: named by its number.
        if let (true, Some(ask)) = (verb == "deleteMeeting", p::u64(self.v, "ask")) {
            self.params.push("ask");
            let asked = s.talk.asks.get(&ask).map(|a| (a.account.clone(), Some(a.fields.clone())));
            match asked
                .or_else(|| s.talk.answers.get(&ask).map(|(a, m)| (a.clone(), m.as_ref().ok().and_then(|m| s.talk.sent.get(&m.link)).cloned())))
            {
                Some((account, Some(f))) => {
                    self.say(Said::Meeting { name: bounded_name(&f.title), start: f.start });
                    self.account(&account);
                }
                Some((account, None)) => {
                    self.unknown(&ask.to_string());
                    self.account(&account);
                }
                None => self.unknown(&ask.to_string()),
            }
            self.does(Does::Deletes);
            return;
        }
        let account = match self.text("account") {
            Some(a) => Some(a.to_string()),
            None if verb == "createMeeting" => {
                let current = s.current_account().map(|a| a.config.id.clone()).unwrap_or_default();
                s.talk_server_for(&current)
            }
            None => None,
        };
        // The one there is, by what it was last sent with, its appointment or its conversation.
        if verb != "createMeeting"
            && let Some(link) = self.needed("link")
        {
            self.params.push("link");
            let ours = account.as_deref().is_some_and(|a| s.talk_on(a, link).is_some());
            match s.talk_meeting_at(link).filter(|_| ours) {
                Some((name, start)) => self.say(Said::Meeting { name, start }),
                None => match account.as_deref().and_then(|a| s.talk_row_at(a, link)).filter(|_| ours) {
                    Some((name, id)) => self.say(Said::Room { name, id, people: None }),
                    None => self.unknown(link),
                },
            }
            self.field(Field::Link, link, talk::MAX_TEXT);
        }
        // What it becomes; its end, whether it lasts all day and its repeat are left to the params.
        if verb != "deleteMeeting" {
            match crate::cmd::meeting_given(s, self.v) {
                Some((name, start)) => {
                    self.say(Said::Meeting { name: bounded_name(&name), start });
                    self.params.extend(["summary", "start"]);
                }
                None => self.unknown("`summary`, `start`"),
            }
        } else {
            self.does(Does::Deletes);
        }
        self.params.push("account");
        match account {
            Some(a) => self.account(&a),
            None => self.unknown("`account`"),
        }
    }

    fn of_a_message(&mut self, verb: &str) {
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

    fn own_status(&mut self, verb: &str) {
        match verb {
            "setStatus" => match self.needed("status").map(|k| (k, StatusKind::of_server(k))) {
                Some((_, Some(kind))) => self.does(Does::Status(kind)),
                Some((k, None)) => self.unknown(k),
                None => {}
            },
            "setStatusMessage" => {
                let icon = p::str(self.v, "icon").unwrap_or_default();
                match self.text("predefined") {
                    // Ready made: it is named by an id, and said by its words.
                    Some(id) => {
                        let ready = self.s.talk_chats.predefined.as_ref().and_then(|(_, _, list)| list.iter().find(|p| p.id == id));
                        match ready {
                            Some(p) => {
                                self.field(Field::StatusMessage, &format!("{} {}", p.icon, p.message), LINE);
                                if self.text("clear").is_none() {
                                    self.does(Does::ClearAfter(p.clear));
                                }
                            }
                            None => self.unknown(id),
                        }
                    }
                    None => {
                        if let Some(message) = self.needed("message") {
                            self.field(Field::StatusMessage, &format!("{icon} {message}"), LINE);
                        }
                    }
                }
                match self.text("clear").map(|c| (c, own::parse_clear(c))) {
                    Some((_, Ok(after))) => self.does(Does::ClearAfter(after)),
                    Some((c, Err(_))) => self.unknown(c),
                    None => {}
                }
                self.params.extend(["message", "icon", "predefined", "clear"]);
            }
            _ => {}
        }
        self.params.push("status");
        self.own_accounts();
    }

    fn start_with(&mut self) {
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

    fn of_a_poll(&mut self, verb: &str) {
        self.open_room();
        match verb {
            "createPoll" => {
                let given = self.v.get("options").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let options: Vec<String> = given.iter().take(LISTED).filter_map(Value::as_str).map(str::to_string).collect();
                let all = options.len() == given.len();
                let question = p::str(self.v, "question").unwrap_or_default().to_string();
                let poll = NewPoll { question, options, ..NewPoll::default() }.trimmed();
                self.field(Field::Question, &poll.question, POLL_QUESTION);
                for (n, answer) in poll.options.iter().enumerate().take(POLL_OPTIONS_MAX) {
                    self.field(Field::Answer(n + 1), answer, POLL_ANSWER);
                }
                if !all || poll.check().is_err() {
                    self.unknown("`question`, `options`");
                }
                for (k, what) in [("anonymous", Does::Anonymous), ("multiple", Does::Multiple)] {
                    if p::bool(self.v, k) == Some(true) {
                        self.does(what);
                    }
                }
                self.params.extend(["question", "options", "anonymous", "multiple"]);
            }
            "vote" => {
                let Some(poll) = self.poll() else { return };
                self.params.push("options");
                match self.v.get("options").and_then(Value::as_array) {
                    Some(given) if given.is_empty() => self.does(Does::VoteBack),
                    Some(given) => {
                        for n in given.iter().take(LISTED) {
                            match n.as_u64().and_then(|n| usize::try_from(n).ok()).and_then(|n| poll.options.get(n)) {
                                Some(answer) => self.field(Field::Vote, answer, POLL_ANSWER),
                                None => self.unknown(&n.to_string()),
                            }
                        }
                        if given.len() > LISTED {
                            self.unknown("`options`");
                        }
                    }
                    None => self.unknown("`options`"),
                }
            }
            _ => {
                if self.poll().is_some_and(|p| !p.closed) {
                    self.does(Does::PollEnds);
                }
            }
        }
    }

    fn download(&mut self) {
        let chat = self.open_room();
        self.message(chat, "message", false);
        self.params.push("attachment");
        if let Some(id) = self.needed("attachment") {
            let of = self.text("message").and_then(|m| self.s.talk_chats.window.iter().find(|w| w.id == m));
            let name = of.and_then(|m| {
                m.attachments.iter().find_map(|a| match a {
                    quatrelle_model::pim::teams::Attachment::Shared { id: i, name, .. } if i == id => Some(name.as_str()),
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

    fn of_a_room(&mut self, verb: &str) {
        self.room(false);
        match verb {
            "setRead" => self.switch("read", Does::Read),
            "setFavorite" => self.switch("on", Does::Favorite),
            "setCalls" => self.switch("on", Does::Calls),
            "setArchived" => self.switch("on", Does::Archived),
            "setNotify" => {
                self.params.push("level");
                match self.needed("level").map(|l| (l, NotifyLevel::from_code(l))) {
                    Some((_, Some(level))) => self.does(Does::Notify(level)),
                    Some((l, None)) => self.unknown(l),
                    None => {}
                }
            }
            "rename" => {
                if let Some(name) = self.needed("name") {
                    self.field(Field::Name, name, talk::MAX_NAME);
                    self.params.push("name");
                }
            }
            "describe" => match p::str(self.v, "text") {
                Some(t) if t.trim().is_empty() => {
                    self.does(Does::NoDescription);
                    self.params.push("text");
                }
                _ => self.words("text"),
            },
            "clearHistory" => self.does(Does::Clears),
            "leave" => self.does(Does::Leaves),
            _ => self.does(Does::Deletes),
        }
    }

    /// A conversation made with a name alone, for a mail or not: anyone with its link joins it.
    fn make(&mut self, verb: &str) {
        self.params.push("account");
        let given = p::str(self.v, "account");
        let made = match verb {
            "create" => self.needed("account").zip(self.needed("name")).map(|(a, n)| (a.to_string(), n.to_string())),
            "newWithMail" => self.s.talk_new_mail_account(given).ok().zip(self.needed("name")).map(|(a, n)| (a, n.to_string())),
            _ => self.s.talk_reply_room(p::str(self.v, "untitled")),
        };
        match made {
            Some((account, name)) => {
                self.field(Field::Name, &name, talk::MAX_NAME);
                self.params.extend(["name", "untitled"]);
                self.account(&account);
            }
            None if verb == "replyByTalk" => self.unknown("`account`"),
            None => self.unknown(given.unwrap_or("`account`")),
        }
        self.does(Does::OpenByLink);
        if let Some(intro) = self.text("intro") {
            self.goes(intro, "intro");
            self.params.push("intro");
        }
    }

    fn invitation(&mut self) {
        self.params.extend(["account", "id"]);
        let (Some(account), Some(id)) = (self.needed("account"), p::i64(self.v, "id")) else {
            self.unknown("`id`");
            return;
        };
        match self.s.talk_chats.invitations.iter().find(|(a, i)| a == account && i.id == id) {
            Some((_, i)) => {
                self.say(Said::Invitation { inviter: bounded_name(&i.inviter), room: bounded_name(&i.room), server: bounded_name(&i.server) })
            }
            None => self.unknown(&id.to_string()),
        }
        self.account(account);
    }

    fn join(&mut self, verb: &str) {
        let chat = self.room(verb == "joinCall");
        if verb == "joinRinging" {
            match chat.and_then(|c| self.s.talk_ring_of(c)) {
                Some(r) => self.say(Said::Caller { name: bounded_name(&r.caller), guest: r.guest }),
                None => self.unknown(chat.unwrap_or("`chat`")),
            }
        }
        match chat.and_then(|c| self.s.talk_link_of(c)) {
            Some(link) => {
                self.field(Field::Link, &link, talk::MAX_TEXT);
                self.does(Does::OpensBrowser);
            }
            None => self.unknown(chat.unwrap_or("`chat`")),
        }
    }
}

impl Session {
    /// How many people the conversation `chat` has, when something here says it: the open one's
    /// server, or a list of them read whole. Not of one of two.
    fn talk_people_of(&self, chat: &str) -> Option<usize> {
        let t = &self.talk_chats;
        if t.row(chat).is_none_or(|r| matches!(r.kind, ChatKind::OneOnOne | ChatKind::NoteToSelf)) {
            return None;
        }
        let open = (t.open.as_deref() == Some(chat) && t.people_count > 0).then(|| usize::try_from(t.people_count).ok());
        open.flatten().or_else(|| t.groups.how_many(chat))
    }

    /// `id` of `account`'s server, as its directory gave it or as a conversation of two names it.
    fn talk_known(&self, account: &str, source: TalkSource, id: &str) -> Option<talk::TalkPick> {
        self.talk_picked(account, &[(source, id.to_string())]).ok()?.pop()
    }
}

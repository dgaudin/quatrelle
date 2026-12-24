// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Talk command an AI agent asks for would do, as things are ([`Session::agent_talk`]): on
//! whose account, in which conversation, to whom, with which words, answers or file. The window
//! says it in the user's language before they allow it; the params alone say a token, a number.
//! Every `talk.*` command that asks has its place here: a test fails for one that hasn't. What each
//! says is by topic: what is written (`asked/writing.rs`), a conversation itself (`asked/rooms.rs`),
//! a poll (`asked/polls.rs`), a thread (`asked/threads.rs`), a meeting and one's own status here.
//!
//! What is hostile here: the params (an agent's: anything) and the names (a stranger's: each on one
//! line, without direction characters, cut, its id beside it). What can't be named is said as such
//! ([`AgentTalkSaid::Unknown`]): the window then lets nobody allow it. Nothing here asks a server or
//! reads a file: a file is said by its path.

use quatrelle_model::lookalike::SenderWarning;
use quatrelle_model::pim::talk::{ClearAfter, MentionAll, OpenTo, StatusKind, TalkSource};
use quatrelle_model::pim::teams::{Lobby, NotifyLevel, Presenters, Sender, short_line};
use serde_json::Value;

use super::*;
use crate::p;

mod polls;
mod rooms;
mod threads;
mod writing;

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
    /// past what is shown of it, a conversation's settings as they are, a scheduled message.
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
    /// A thread of the conversation: its title and its number.
    Thread {
        title: String,
        id: String,
    },
    /// The title of the thread that what goes begins.
    NewThread(String),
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
    /// When the server sends it (seconds since 1970).
    SentAt(i64),
    /// How the message a scheduled one answers begins, as the server gives it.
    InAnswer(String),
    /// How a scheduled message began before it is changed, and one that isn't sent any more.
    Was(String),
    NotSent(String),
    /// Its news aren't announced until then (seconds since 1970).
    MutedUntil(i64),
    /// Only moderators come in, until then (seconds since 1970).
    LobbyUntil(i64),
    /// A text that goes, whole (at most [`talk::MAX_TEXT`] characters).
    Text(String),
    Does(AgentTalkDoes),
    /// Webex: who is in the space was never read, so that nothing says who would read what is written
    /// there, nor whether they are of the organisation. `allowed`: what is asked for is still named, and
    /// may be allowed (opening the space is what reads them).
    MembersUnread {
        allowed: bool,
    },
    /// Teams: someone of another organisation, by the name they chose (empty: known by their address alone)
    /// and the address Teams gives.
    Outside {
        name: String,
        id: String,
    },
    /// Teams: those of the conversation who are of the user's organisation, by name and address, and how many
    /// more there are.
    Inside {
        people: Vec<(String, String)>,
        more: usize,
    },
    /// Teams doesn't say who is in the conversation, or gives no address for someone outside; `allowed`: what is
    /// asked for reaches nobody.
    PeopleUnsaid {
        allowed: bool,
    },
    NoAddress {
        name: String,
        allowed: bool,
    },
    /// Teams: whoever began the conversation from outside isn't accepted yet; `allowed`: what is asked for isn't
    /// something they would get.
    Stranger {
        allowed: bool,
    },
    /// Teams: files would go outside the organisation, and the user keeps them in it.
    FilesStay,
    /// What doesn't add up about someone outside, as the sender check says it.
    Careful(SenderWarning),
    /// Who comes in to a Teams meeting without waiting, and who presents; none: the organisation decides.
    Lobby(Option<Lobby>),
    Presenters(Option<Presenters>),
    /// A calendar, and the mailbox it is in.
    Calendar {
        name: String,
        account: String,
    },
    /// An address a picture is loaded from.
    PictureFrom(String),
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
    /// A thread's new title.
    ThreadTitle,
    /// The application (client) ID and the directory (tenant) ID Teams signs in to.
    ClientId,
    Tenant,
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
    /// Nobody is notified of it; or people are again, of one nobody was to be notified of.
    Silent,
    NotifiesAgain,
    /// The server said it couldn't send this scheduled message, which isn't always so.
    MayHaveGone,
    /// Guests join with the link, or no longer.
    Guests(bool),
    /// A password is set, or taken off; it is never said.
    PasswordSet(bool),
    ReadOnly(bool),
    /// Only moderators come in, or everyone again.
    Lobby(bool),
    /// Messages go this many seconds after they were written; 0: never.
    Expire(u32),
    MentionAll(MentionAll),
    OpenTo(OpenTo),
    /// The user becomes one of the people of a conversation, who see it.
    Joins,
    /// A password goes with it; it is never said.
    WithPassword,
    /// The user's conversation with themself is opened, or made.
    OpensNote,
    /// A thread is renamed, for everyone.
    RenamesThread,
    /// How a thread tells the user of its replies; by default, as its conversation does.
    NotifyThread(NotifyLevel),
    /// Webex: everyone in the space is told of the message.
    TellsEveryone,
    /// Webex: the person is of another organisation; someone in the space is.
    Outsider,
    OutsidersHere,
    /// Webex: only this many of the space's members are known, all of the organisation; others may not be.
    MoreMembers(usize),
    /// Webex: what is sent again, or let go, may have arrived.
    MayBeInWebex,
    /// Webex: the organisation's antivirus couldn't check the file.
    Unchecked,
    /// Webex: the conversation, or a call, in the Webex application.
    OpensInWebex,
    CallsInWebex,
    /// Webex: the messaging is switched on or off; signed out of it, and of the meetings.
    UseWebex(bool),
    SignsOut,
    SignsOutOfTeams,
    /// Webex, Teams: the copy kept on this computer goes; Webex: with this many messages that wait to be sent.
    CopyDeleted,
    Loses(u32),
    /// Webex: this many messages that weren't sent are in memory alone: they go whatever becomes of the copy.
    LosesNotKept(u32),
    Unmutes,
    /// Teams: a deleted message is brought back; the conversation is unread from a message on.
    Restores,
    UnreadFrom,
    /// Teams: a conversation is hidden from the list, or shown again.
    Hides(bool),
    /// Teams: a page of its own, or a call, in the meetings browser's window.
    OpensInTeams,
    /// With video, or not.
    CallsInTeams(bool),
    /// Teams: whoever wrote first from outside is accepted.
    Accepts,
    /// Teams: the files are shared with the people outside too, who may become guests.
    SharesOutside,
    /// Teams: what is sent again, or let go, may have arrived.
    MayBeInTeams,
    /// Teams: whoever is written to from here first is asked, and may have to accept.
    SendsRequest,
    /// Teams: a guest sees what is written to them in the user's organisation only.
    GuestMustSwitch,
    /// Someone outside: their organisation has no domain of its own; they have a colleague's name; their address
    /// is at the user's organisation's own domain.
    NoDomain,
    ColleaguesName,
    OwnDomain,
    /// A new mail opens, and nothing is sent.
    OpensMail,
    UseTeams(bool),
    FilesOutside(bool),
    /// A Teams meeting is deleted; who comes in is only read; it is for every meeting to come.
    DeletesMeeting,
    OnlyReads,
    MeetingsToCome,
}

use AgentTalkDoes as Does;
use AgentTalkField as Field;
use AgentTalkSaid as Said;

impl AgentTalkSaid {
    /// Whether nobody can allow what this is said of, for the reason it says: people unknown, someone who isn't
    /// accepted yet and is written to by nobody before, files kept in the organisation.
    pub fn refuses(&self) -> bool {
        matches!(
            self,
            Said::MembersUnread { allowed: false }
                | Said::PeopleUnsaid { allowed: false }
                | Said::NoAddress { allowed: false, .. }
                | Said::Stranger { allowed: false }
                | Said::FilesStay
        )
    }
}

impl AgentTalk {
    /// Whether the user can allow it: everything it acts on could be named, and nothing in it is refused
    /// whatever they say ([`AgentTalkSaid::refuses`]).
    pub fn named(&self) -> bool {
        !self.said.iter().any(|s| matches!(s, Said::Unknown(_)) || s.refuses())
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
    /// What the Talk, Webex or Teams command `id`, run with `v`, would do as things are; none for one that is
    /// none of theirs, or that no agent is asked about.
    pub fn agent_talk(&self, id: &str, v: &Value) -> Option<AgentTalk> {
        if id.starts_with("webex.") {
            return self.agent_webex(id, v);
        }
        if id.starts_with("teams.") || matches!(id, "event.teamsMeeting" | "calendar.teamsMeetingAccess") {
            return self.agent_teams(id, v);
        }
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
        match self.s.talk_chats.message_here(id).filter(|_| here) {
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
            "startThread" | "renameThread" | "notifyThread" => self.of_a_thread(verb),
            "sendVoice" | "attach" | "sendFiles" => self.of_files(verb),
            "schedule" | "reschedule" | "unschedule" => self.of_a_later(verb),
            "configure" => self.configure(),
            "joinRoom" => self.join_room(),
            "note" => self.note(),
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

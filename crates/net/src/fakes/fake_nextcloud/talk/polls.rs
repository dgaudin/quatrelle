// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's polls (`…/api/v1/poll/<token>…`), in the rooms of its Talk chat: made,
//! read, voted in and ended, by the user or elsewhere, each change said in the room. What is
//! hidden is as Talk's documentation has it: the counts until the reader voted (or, anonymous,
//! until the end), the names until the end, how many voted from everyone but its author and the
//! moderators.

use super::*;

/// What the fake keeps of the polls.
#[derive(Clone, Debug, Default)]
pub struct Polls {
    /// The polls, with the token of their room.
    pub all: Vec<(String, FakePoll)>,
    /// The next poll made, vote or end is taken but its answer is lost: the connection closes.
    pub lose_next: bool,
    /// The server refuses a vote in a room that can't be written in with this status, when not 0
    /// (Talk before December 2026 takes it).
    pub vote_read_only: u16,
}

/// A poll as the fake keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakePoll {
    pub id: i64,
    /// The account that made it.
    pub author: String,
    pub question: String,
    pub options: Vec<String>,
    /// `resultMode`: 0 public, 1 anonymous.
    pub result_mode: i64,
    /// 0: no limit.
    pub max_votes: u32,
    pub closed: bool,
    /// Who voted, and for which answers (from 0).
    pub votes: Vec<(String, Vec<u32>)>,
}

impl FakePoll {
    /// A public poll of `bob`'s, one answer each.
    pub fn asked(id: i64, question: &str, options: &[&str]) -> FakePoll {
        let options = options.iter().map(|o| o.to_string()).collect();
        FakePoll { id, author: "bob".into(), question: question.into(), options, max_votes: 1, ..FakePoll::default() }
    }

    /// The vote of `who`, in place of the one before; none: taken back.
    fn vote(&mut self, who: &str, options: Vec<u32>) {
        self.votes.retain(|(w, _)| w != who);
        if !options.is_empty() {
            self.votes.push((who.to_string(), options));
        }
    }

    /// The poll as Talk says it to the user, who `moderates` its room or not.
    fn json(&self, moderates: bool) -> Value {
        let mine = self.votes.iter().find(|(who, _)| who == LOGIN).map(|(_, options)| options.clone()).unwrap_or_default();
        let public = self.result_mode == 0;
        let counted = self.closed || (public && !mine.is_empty());
        let mut poll = json!({
            "id": self.id, "question": self.question, "options": self.options, "actorType": "users", "actorId": self.author,
            "actorDisplayName": self.author, "status": i32::from(self.closed), "resultMode": self.result_mode,
            "maxVotes": self.max_votes, "votedSelf": mine,
        });
        if counted {
            let mut votes = serde_json::Map::new();
            for n in self.votes.iter().flat_map(|(_, options)| options) {
                let at = votes.entry(format!("option-{n}")).or_insert(json!(0));
                *at = json!(at.as_i64().unwrap_or(0) + 1);
            }
            // PHP says an empty object as a list.
            poll["votes"] = if votes.is_empty() { json!([]) } else { Value::Object(votes) };
        }
        if counted || moderates || self.author == LOGIN {
            poll["numVoters"] = json!(self.votes.len());
        }
        if self.closed && public {
            let names = self.votes.iter().flat_map(|(who, options)| {
                options.iter().map(move |n| json!({"actorType": "users", "actorId": who, "actorDisplayName": who, "optionId": n}))
            });
            poll["details"] = names.collect();
        }
        poll
    }
}

impl Chat {
    /// `who` votes in poll `poll` from another place.
    pub fn vote_elsewhere(&mut self, token: &str, poll: i64, who: &str, options: &[u32]) {
        self.change_poll(token, poll, who, "poll_voted", |p| p.vote(who, options.to_vec()));
    }

    /// Poll `poll` is ended from another place, by its author.
    pub fn close_elsewhere(&mut self, token: &str, poll: i64) {
        self.change_poll(token, poll, "bob", "poll_closed", |p| p.closed = true);
    }

    fn change_poll(&mut self, token: &str, poll: i64, who: &str, system: &str, change: impl FnOnce(&mut FakePoll)) {
        let Some((_, p)) = self.polls.all.iter_mut().find(|(t, p)| t == token && p.id == poll) else { return };
        change(p);
        let said = said_of(who, "poll", poll, &p.question);
        self.next_message += 1;
        let message = Message { system: system.into(), parameters: said, ..Message::said(self.next_message, who, "{actor} … {poll}") };
        if let Some(room) = self.rooms.iter_mut().find(|r| r.token == token) {
            room.messages.push(message);
        }
    }
}

/// What a message about the poll `poll` names: `who`, and the poll as `object`.
fn said_of(who: &str, object: &str, poll: i64, question: &str) -> Value {
    let mut said = json!({"actor": {"type": "user", "id": who, "name": who}});
    said[object] = json!({"type": "talk-poll", "id": poll.to_string(), "name": question});
    said
}

/// A poll as the server writes it: who voted for what after all the rest, however long it is.
fn as_written(mut poll: Value) -> (u16, Value) {
    let details = poll.as_object_mut().and_then(|p| p.remove("details"));
    let (status, answer) = ocs(200, json!("<poll>"));
    let mut text = poll.to_string();
    if let Some(details) = details {
        text.truncate(text.len() - 1);
        text.push_str(&format!(r#","details":{details}}}"#));
    }
    (status, Value::String(answer.to_string().replace(r#""<poll>""#, &text)))
}

/// The bytes `options` take in the JSON the server keeps them in, written as PHP does: in ASCII
/// alone, `/` escaped.
fn json_bytes(options: &[String]) -> usize {
    let wide = |c: char| if c.is_ascii() { usize::from(c == '/') } else { 6 * c.len_utf16() - c.len_utf8() };
    json!(options).to_string().chars().map(|c| c.len_utf8() + wide(c)).sum()
}

impl Data {
    /// A call about the polls of room `token`: `rest` is the path after the token, `body` the
    /// request's own (JSON).
    pub(super) fn poll_call(&mut self, method: &str, token: &str, rest: &[&str], body: &[u8]) -> (u16, Value) {
        let room = self.chat.rooms.iter().find(|r| r.token == token && !r.gone);
        let Some(room) = room.filter(|_| !self.lacks("talk-polls")) else { return ocs(404, json!({})) };
        let (kind, read_only, lobby, moderates) = (room.kind, room.read_only, room.lobby, room.moderated());
        if lobby && !moderates {
            return ocs(412, json!({}));
        }
        let sent: Value = serde_json::from_slice(body).unwrap_or_default();
        if rest.is_empty() && method == "POST" {
            return self.make_poll(token, kind, read_only, &sent);
        }
        let [id] = rest else { return ocs(405, json!({})) };
        let vote_refused = if read_only { self.chat.polls.vote_read_only } else { 0 };
        let Some((_, p)) = self.chat.polls.all.iter_mut().find(|(t, p)| t == token && p.id.to_string() == *id) else {
            return rooms::error(404, "poll");
        };
        let poll = p.id;
        match method {
            "GET" => return as_written(p.json(moderates)),
            "POST" => {
                if vote_refused != 0 {
                    return rooms::error(vote_refused, "room");
                }
                let list = sent["optionIds"].as_array().cloned().unwrap_or_default();
                let options: Option<Vec<u32>> = list.iter().map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
                let known = |n: &u32| usize::try_from(*n).is_ok_and(|n| n < p.options.len());
                let taken = options.filter(|o| o.iter().all(known) && (p.max_votes == 0 || o.len() <= p.max_votes as usize));
                let Some(options) = taken.filter(|_| !p.closed) else { return ocs(400, json!({})) };
                self.chat.change_poll(token, poll, LOGIN, "poll_voted", |p| p.vote(LOGIN, options));
            }
            "DELETE" => {
                if read_only || !(moderates || p.author == LOGIN) {
                    return rooms::error(403, "room");
                }
                if p.closed {
                    return rooms::error(400, "poll");
                }
                self.chat.change_poll(token, poll, LOGIN, "poll_closed", |p| p.closed = true);
            }
            _ => return ocs(405, json!({})),
        }
        self.poll_answer(200, poll, moderates)
    }

    fn make_poll(&mut self, token: &str, kind: i64, read_only: bool, sent: &Value) -> (u16, Value) {
        // A conversation of two (with someone, or someone who left) and the notes to oneself.
        if matches!(kind, 1 | 5 | 6) {
            return rooms::error(400, "room");
        }
        if read_only {
            return rooms::error(403, "room");
        }
        let question = sent["question"].as_str().unwrap_or_default();
        let options: Vec<String> = sent["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(str::to_string)).collect();
        if question.trim().is_empty() || question.len() > 32_000 {
            return rooms::error(400, "question");
        }
        if options.len() < 2 || json_bytes(&options) > 60_000 || options.iter().any(|o| o.trim().is_empty()) {
            return rooms::error(400, "options");
        }
        let id = self.chat.polls.all.iter().map(|(_, p)| p.id).max().unwrap_or(0) + 1;
        let made = FakePoll {
            id,
            author: LOGIN.into(),
            question: question.into(),
            options,
            result_mode: sent["resultMode"].as_i64().unwrap_or(0),
            max_votes: sent["maxVotes"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            ..FakePoll::default()
        };
        let aim = Aim { thread: sent["threadId"].as_i64().filter(|n| *n > 0), ..Aim::default() };
        let at = self.chat.rooms.iter().position(|r| r.token == token).unwrap_or_default();
        self.chat.next_message += 1;
        let mut message = Message::said(self.chat.next_message, LOGIN, "{object}");
        message.parameters = said_of(LOGIN, "object", id, &made.question);
        if let Err(refused) = self.chat.put_message(at, message, &aim) {
            return refused;
        }
        self.chat.polls.all.push((token.to_string(), made));
        self.poll_answer(201, id, false)
    }

    /// The poll as it is after a change that was made, unless its answer is to be lost.
    fn poll_answer(&mut self, status: u16, poll: i64, moderates: bool) -> (u16, Value) {
        if std::mem::take(&mut self.chat.polls.lose_next) {
            return (0, Value::Null);
        }
        match self.chat.polls.all.iter().find(|(_, p)| p.id == poll) {
            Some((_, p)) => ocs(status, p.json(moderates)),
            None => ocs(404, json!({})),
        }
    }
}

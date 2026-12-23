// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Polls: one read, made, voted in and ended ([`Job::Poll`], [`Job::MakePoll`], [`Job::Vote`],
//! [`Job::ClosePoll`]), and those of the open room read again when it says someone voted in them.
//!
//! What is hostile here: the poll, read for at most [`POLL_BODY`] (past it, what is whole of the
//! beginning is shown, cut, and takes no vote) and brought within the model's bounds; and a burst
//! of votes, which costs one read of a poll every [`BETWEEN`] at most, one request at a time, only
//! for the polls the window asked for, forgotten once the room is left. A poll that can't be read
//! is its own trouble: it never slows the rest of the conversations down. It is gone only when the
//! server says so; anything else is read again later.
//!
//! Nothing is asked twice on its own: a poll whose making got no answer may have been made (Talk
//! keeps no reference of it), so it is said, not made again. A vote replaces the one before, so one
//! whose answer was lost is only read again. The server's words are never shown.
//!
//! [`Job::Poll`]: quatrelle_model::pim::talk::Job::Poll
//! [`Job::MakePoll`]: quatrelle_model::pim::talk::Job::MakePoll
//! [`Job::Vote`]: quatrelle_model::pim::talk::Job::Vote
//! [`Job::ClosePoll`]: quatrelle_model::pim::talk::Job::ClosePoll

use std::collections::BTreeSet;
use std::time::Duration;

use quatrelle_model::pim::talk::{
    Event, NewPoll, POLL_ANSWER, POLL_BODY, POLL_CLOSED_ROOM, POLL_ENDED, POLL_GONE, POLL_MAYBE, POLL_NAMES, POLL_NO_VOTE, POLL_NOT_HERE,
    POLL_NOT_YOURS, POLL_OFFLINE, POLL_OPTIONS_READ, POLL_QUESTION, POLL_REFUSED, POLLS_KEPT, Place, THREAD_GONE, TalkPoll,
};
use quatrelle_model::pim::teams::ChatKind;
use serde_json::json;

use super::super::super::cut::mended;
use super::super::outbox::unplaced;
use super::super::worker::{Worker, kind, token_of};
use super::*;

/// The least time between two reads of one poll.
const BETWEEN: Duration = Duration::from_secs(3);
/// The most polls read in a turn: the messages don't wait for a screen full of them.
const A_TURN: usize = 4;
/// How a poll's status is written: open, a draft (its author's alone). Any other is ended.
const OPEN: i64 = 0;
const DRAFT: i64 = 2;
/// The bit of `resultMode` that says nobody is told who voted (the whole of it before Talk 26).
const ANONYMOUS: i64 = 1;

/// The polls the window asked for, and when they are read again.
#[derive(Default)]
pub(in super::super) struct Ballots {
    /// The room they are of: another one open, they are forgotten.
    token: String,
    /// At most [`POLLS_KEPT`], the one asked for last at the end.
    shown: Vec<Ballot>,
}

struct Ballot {
    poll: i64,
    /// When it was last read.
    read: Option<Duration>,
    /// When it is to be read; none: nobody said it changed.
    due: Option<Duration>,
}

impl Ballot {
    /// To be read as soon as it may be.
    fn wanted(&mut self, now: Duration) {
        self.due = Some(self.read.map_or(now, |read| now.max(read.saturating_add(BETWEEN))));
    }
}

/// The poll of a `/poll/<token>/<id>` answer, within the bounds of the model; an error for one
/// without a number, a question or an answer, and for a draft. A fuzz target.
pub fn poll_of(body: &[u8]) -> Result<TalkPoll, NextcloudError> {
    poll_in(body, false)
}

/// [`poll_of`] of an answer of which only this beginning was read: what is whole of it, said to be
/// cut. A fuzz target.
pub fn poll_begun(beginning: &[u8]) -> Result<TalkPoll, NextcloudError> {
    // In the answer, its `ocs`, its `data`, a list of it: each of the names is whole or isn't there.
    poll_in(&mended(beginning, 4).ok_or_else(unusable)?, true)
}

fn unusable() -> NextcloudError {
    NextcloudError::Failed("Talk's answer has no usable poll".into())
}

fn poll_in(body: &[u8], begun: bool) -> Result<TalkPoll, NextcloudError> {
    let data = ocs_data(body)?;
    let (id, status) = (int(data.get("id")), int(data.get("status")));
    let question = short_line(text(data.get("question")), POLL_QUESTION);
    let all = data.get("options").and_then(Value::as_array).ok_or_else(unusable)?;
    if id <= 0 || question.is_empty() || all.is_empty() || status == DRAFT {
        return Err(unusable());
    }
    // One that isn't a text keeps its place: the numbers of the others are theirs.
    let options: Vec<String> = all.iter().take(POLL_OPTIONS_READ).map(|o| short_line(o.as_str().unwrap_or_default(), POLL_ANSWER)).collect();
    let here = |n: u32| usize::try_from(n).is_ok_and(|n| n < options.len());
    let chosen: Vec<u32> = data.get("votedSelf").and_then(Value::as_array).into_iter().flatten().filter_map(number).collect();
    let mine: BTreeSet<u32> = chosen.iter().copied().filter(|n| here(*n)).collect();
    // Talk writes the names after the counts: without them, the counts may be a part of them.
    let counted = !begun || data.get("details").is_some();
    let anonymous = int(data.get("resultMode")) & ANONYMOUS != 0;
    let details = data.get("details").and_then(Value::as_array).filter(|_| !anonymous).into_iter().flatten();
    Ok(TalkPoll {
        id,
        question,
        cut: begun || all.len() > options.len() || chosen.iter().any(|n| !here(*n)),
        votes: votes_of(data.get("votes").filter(|_| counted), options.len()),
        voters: data.get("numVoters").filter(|n| n.is_number()).map(|n| count(Some(n))),
        author: voter(&data),
        closed: status != OPEN,
        anonymous,
        max_votes: count(data.get("maxVotes")),
        mine: mine.into_iter().collect(),
        details: details
            .filter_map(|d| Some((d.get("optionId").and_then(number).filter(|n| here(*n))?, voter(d))))
            .filter(|(_, who)| *who != Sender::Nobody)
            .take(POLL_NAMES)
            .collect(),
        options,
    })
}

/// The number of an answer: a whole one, from 0. Nothing else is taken for the first answer.
fn number(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn voter(v: &Value) -> Sender {
    sender_of(text(v.get("actorType")), text(v.get("actorId")), text(v.get("actorDisplayName")))
}

/// How many voted for each of `n` answers: an object of `option-<number>` to a count (PHP says
/// `[]` for none, and a list when the numbers follow each other from 0). None when the server
/// doesn't say.
fn votes_of(v: Option<&Value>, n: usize) -> Option<Vec<u32>> {
    let mut votes = vec![0u32; n];
    match v? {
        Value::Object(all) => {
            for (key, at) in all {
                let place = key.strip_prefix("option-").and_then(|k| k.parse::<usize>().ok().filter(|n| n.to_string() == k));
                if let Some(vote) = place.and_then(|n| votes.get_mut(n)) {
                    *vote = count(Some(at));
                }
            }
        }
        Value::Array(all) => votes.iter_mut().zip(all).for_each(|(vote, at)| *vote = count(Some(at))),
        _ => return None,
    }
    Some(votes)
}

/// The path of a room's polls, or of one of them.
fn polls_path(token: &str, poll: Option<i64>) -> Result<String, NextcloudError> {
    if !valid_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    let base = format!("apps/spreed/api/v1/poll/{token}");
    match poll {
        None => Ok(base),
        Some(id) if id > 0 => Ok(format!("{base}/{id}")),
        Some(_) => Err(NextcloudError::Failed("not a poll".into())),
    }
}

impl Nextcloud {
    /// Poll `poll` of room `token`.
    pub fn talk_poll(&self, token: &str, poll: i64) -> Result<TalkPoll, NextcloudError> {
        the_poll(&self.poll_call("GET", &polls_path(token, Some(poll))?, None)?, poll)
    }

    /// `poll` made in room `token`. Whatever says it was taken is a yes: what the answer holds
    /// isn't read, the room says the poll. In `thread`, when it is given.
    pub fn talk_poll_make(&self, token: &str, poll: &NewPoll, thread: Option<i64>) -> Result<(), NextcloudError> {
        let mut body = json!({
            "question": poll.question, "options": poll.options,
            "resultMode": i32::from(poll.anonymous), "maxVotes": i32::from(!poll.multiple),
        });
        if let Some(thread) = thread {
            body["threadId"] = json!(thread);
        }
        self.poll_call("POST", &polls_path(token, None)?, Some(body)).map(|_| ())
    }

    /// The user's vote in poll `poll`: `options` in place of the one before (none: taken back).
    /// The poll as it is then, when the answer says it.
    pub fn talk_poll_vote(&self, token: &str, poll: i64, options: &[u32]) -> Result<Option<TalkPoll>, NextcloudError> {
        // In JSON: a form can't say an empty list.
        let body = json!({ "optionIds": options });
        Ok(the_poll(&self.poll_call("POST", &polls_path(token, Some(poll))?, Some(body))?, poll).ok())
    }

    /// Poll `poll` ended, for everyone and for good; as [`talk_poll_vote`](Self::talk_poll_vote)
    /// says it.
    pub fn talk_poll_close(&self, token: &str, poll: i64) -> Result<Option<TalkPoll>, NextcloudError> {
        Ok(the_poll(&self.poll_call("DELETE", &polls_path(token, Some(poll))?, None)?, poll).ok())
    }

    /// An OCS call about polls, its body in JSON, its answer cut at [`POLL_BODY`] (whether it was).
    /// A room's lobby (412) is a refusal here.
    fn poll_call(&self, method: &str, path: &str, body: Option<Value>) -> Result<(Vec<u8>, bool), NextcloudError> {
        let mut req = self.ocs_json(method, path, body)?;
        req.max = POLL_BODY;
        let (r, cut) = self.send_cut(req, "talk poll", WITHIN)?;
        match r.status {
            200..=299 => Ok((r.body, cut)),
            429 | 503 => Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) }),
            _ => Err(refusal(&r)),
        }
    }
}

/// The poll an answer (and whether it was cut) holds, when it is the one asked for.
fn the_poll((body, cut): &(Vec<u8>, bool), asked: i64) -> Result<TalkPoll, NextcloudError> {
    let read = if *cut { poll_begun(body) } else { poll_of(body) };
    read.and_then(|p| if p.id == asked { Ok(p) } else { Err(NextcloudError::Failed("Talk's answer is another poll".into())) })
}

/// Whether what failed is the connection's or the sign-in's, not the poll's own.
fn is_connection(e: &NextcloudError) -> bool {
    matches!(e, NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn)
}

/// What the user asked of a poll there is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Vote,
    End,
}

impl Worker {
    /// Poll `poll` of `room` (a token or a row's id) to be read, now and at each vote said.
    pub(in super::super) fn poll_job(&mut self, room: &str, poll: i64) {
        let Some(token) = token_of(room).filter(|t| poll > 0 && self.open.as_ref().is_some_and(|o| o.token == *t)) else { return };
        if self.ballots.token != token {
            self.ballots = Ballots { token, shown: Vec::new() };
        }
        let shown = &mut self.ballots.shown;
        let mut ballot = shown.iter().position(|b| b.poll == poll).map_or(Ballot { poll, read: None, due: None }, |at| shown.remove(at));
        ballot.wanted(self.d.clock.now());
        if shown.len() >= POLLS_KEPT {
            shown.remove(0);
        }
        shown.push(ballot);
    }

    /// `poll` made in `room`, once.
    pub(in super::super) fn make_poll_job(&mut self, room: &str, ask: u64, poll: &NewPoll, place: &Place) {
        // A poll answers nothing: its thread is the one named, never let go for the conversation.
        let error = match unplaced(place) {
            Some(why) => Some(why.to_string()),
            None => self.make_poll(room, poll, place.thread).err(),
        };
        self.poll_done(ask, error);
    }

    fn make_poll(&mut self, room: &str, poll: &NewPoll, thread: Option<i64>) -> Result<(), String> {
        let poll = poll.trimmed();
        poll.check().map_err(|p| p.said().to_string())?;
        let token = token_of(room).ok_or_else(|| NextcloudError::Gone.to_string())?;
        let n = self.poll_client()?;
        match n.talk_poll_make(&token, &poll, thread) {
            Ok(()) => {
                self.succeeded();
                // Its message is read now, in a room not waited on too.
                self.dirty.insert(token);
                Ok(())
            }
            Err(e) => {
                self.trouble_unless_refused(&e);
                // The room may well be there: only what the poll was for is said to be gone.
                let of_thread = thread.is_some() && matches!(e, NextcloudError::Refused { status: 404, .. });
                Err(if of_thread { THREAD_GONE.into() } else { self.why_not_made(&token, &e) })
            }
        }
    }

    fn why_not_made(&self, token: &str, e: &NextcloudError) -> String {
        let without_polls = self.rooms.get(token).is_some_and(|r| matches!(r.room.kind, ChatKind::OneOnOne | ChatKind::NoteToSelf));
        match e {
            NextcloudError::Refused { status: 400, message } if without_polls || message == "room" => POLL_NOT_HERE.into(),
            NextcloudError::Refused { status: 400 | 413 | 422, .. } => POLL_REFUSED.into(),
            NextcloudError::Refused { status: 403 | 412, .. } => POLL_CLOSED_ROOM.into(),
            NextcloudError::Refused { status: 404, .. } => NextcloudError::Gone.to_string(),
            NextcloudError::SignIn | NextcloudError::Busy { .. } => e.to_string(),
            NextcloudError::Refused { status, .. } if *status < 500 => refused(*status),
            // No answer, one that can't be read, or a proxy's in place of the server's: it may be
            // made.
            _ => POLL_MAYBE.into(),
        }
    }

    /// The user's vote in poll `poll`: `options`, in place of the one before.
    pub(in super::super) fn vote_job(&mut self, room: &str, ask: u64, poll: i64, options: &[u32]) {
        let each_once = options.iter().collect::<BTreeSet<_>>().len() == options.len();
        // One past what is read of a poll can't have been shown.
        let shown = options.iter().all(|n| usize::try_from(*n).is_ok_and(|n| n < POLL_OPTIONS_READ));
        let error = if each_once && shown {
            self.change_poll(room, poll, Asked::Vote, |n, token| n.talk_poll_vote(token, poll, options)).err()
        } else {
            Some(POLL_NO_VOTE.to_string())
        };
        self.poll_done(ask, error);
    }

    /// Poll `poll` ended.
    pub(in super::super) fn close_poll_job(&mut self, room: &str, ask: u64, poll: i64) {
        let error = self.change_poll(room, poll, Asked::End, |n, token| n.talk_poll_close(token, poll)).err();
        self.poll_done(ask, error);
    }

    /// A vote or an end asked by `ask`, once: the poll as it is then told, or why it wasn't taken.
    fn change_poll(
        &mut self,
        room: &str,
        poll: i64,
        what: Asked,
        ask: impl FnOnce(&Nextcloud, &str) -> Result<Option<TalkPoll>, NextcloudError>,
    ) -> Result<(), String> {
        let token = token_of(room).filter(|_| poll > 0).ok_or(POLL_GONE)?;
        let n = self.poll_client()?;
        let e = match ask(&n, &token) {
            Ok(now) => {
                self.succeeded();
                match now {
                    Some(now) => self.poll_read(&token, now),
                    None => self.poll_changed(&token, poll),
                }
                return Ok(());
            }
            Err(e) => e,
        };
        self.trouble_unless_refused(&e);
        let read_only = self.rooms.get(&token).is_some_and(|r| r.room.read_only);
        match e {
            NextcloudError::Refused { status: 404, .. } => {
                self.poll_gone(&token, poll);
                Err(POLL_GONE.into())
            }
            NextcloudError::Refused { status: 412, .. } => Err(POLL_CLOSED_ROOM.into()),
            NextcloudError::Refused { status: 403, .. } if what == Asked::End && !read_only => Err(POLL_NOT_YOURS.into()),
            NextcloudError::Refused { status: 403, .. } => Err(POLL_CLOSED_ROOM.into()),
            // It may have ended meanwhile: the poll itself says.
            NextcloudError::Refused { status: 400, .. } => {
                let ended = n.talk_poll(&token, poll).ok().map(|now| {
                    let closed = now.closed;
                    self.poll_read(&token, now);
                    closed
                });
                match (ended, what) {
                    // What was wanted is so, whoever did it.
                    (Some(true), Asked::End) => Ok(()),
                    (Some(true), Asked::Vote) => Err(POLL_ENDED.into()),
                    _ if read_only => Err(POLL_CLOSED_ROOM.into()),
                    (_, Asked::Vote) => Err(POLL_NO_VOTE.into()),
                    (_, Asked::End) => Err(refused(400)),
                }
            }
            NextcloudError::Refused { status, .. } => Err(refused(status)),
            NextcloudError::SignIn | NextcloudError::Busy { .. } => Err(e.to_string()),
            // It may have been taken: what is shown is read again.
            _ => {
                self.poll_changed(&token, poll);
                Err(POLL_OFFLINE.into())
            }
        }
    }

    /// The client for what is asked of a poll, now or never.
    fn poll_client(&mut self) -> Result<Nextcloud, String> {
        if self.offline || self.blocked() {
            return Err(POLL_OFFLINE.into());
        }
        self.client().ok_or_else(|| NextcloudError::SignIn.to_string())
    }

    fn poll_done(&self, ask: u64, error: Option<String>) {
        self.emit(Event::PollDone { account: self.account.clone(), ask, error });
    }

    /// Poll `now` of room `token`, just read: told, and not read again too soon.
    fn poll_read(&mut self, token: &str, now: TalkPoll) {
        let at = self.now();
        if let Some(b) = self.ballot(token, now.id) {
            (b.read, b.due) = (Some(at), None);
        }
        self.emit(Event::Poll { account: self.account.clone(), room: token.to_string(), poll: now });
    }

    fn poll_gone(&mut self, token: &str, poll: i64) {
        if self.ballots.token == token {
            self.ballots.shown.retain(|b| b.poll != poll);
        }
        self.emit(Event::PollGone { account: self.account.clone(), room: token.to_string(), poll });
    }

    /// Poll `poll` changed: read again if the window shows it.
    fn poll_changed(&mut self, token: &str, poll: i64) {
        let now = self.now();
        if let Some(b) = self.ballot(token, poll) {
            b.wanted(now);
        }
    }

    fn ballot(&mut self, token: &str, poll: i64) -> Option<&mut Ballot> {
        Some(&mut self.ballots).filter(|b| b.token == token)?.shown.iter_mut().find(|b| b.poll == poll)
    }

    /// A page of room `token` says these polls changed.
    pub(in super::super) fn polls_said(&mut self, token: &str, polls: &[i64]) {
        for poll in polls {
            self.poll_changed(token, *poll);
        }
    }

    /// The polls due, read and told.
    pub(in super::super) fn ballots(&mut self) {
        if self.open.as_ref().is_none_or(|o| o.token != self.ballots.token) {
            self.ballots = Ballots::default();
            return;
        }
        let (now, token) = (self.now(), self.ballots.token.clone());
        let due: Vec<i64> = self.ballots.shown.iter().filter(|b| b.due.is_some_and(|due| due <= now)).map(|b| b.poll).collect();
        self.again |= due.len() > A_TURN;
        for poll in due.into_iter().take(A_TURN) {
            let Some(n) = self.client() else { return };
            match n.talk_poll(&token, poll) {
                Ok(read) => {
                    self.succeeded();
                    self.poll_read(&token, read);
                }
                // Still due: read once the server can be asked again.
                Err(e) if is_connection(&e) => return self.trouble(&e),
                // The server says that it isn't there, or not for the user.
                Err(NextcloudError::Refused { status: status @ (400 | 403 | 404 | 410), .. }) => {
                    log::info!("{}: talk: a poll isn't known: {status}", self.account);
                    self.poll_gone(&token, poll);
                }
                // The lobby is closed, the server fails on this poll, or what came isn't its
                // answer (a proxy's page): no word of the poll, so later.
                Err(e) => {
                    log::info!("{}: talk: a poll can't be read now: {}", self.account, kind(&e));
                    let later = now.saturating_add(self.d.timing.people);
                    if let Some(b) = self.ballot(&token, poll) {
                        (b.read, b.due) = (Some(now), Some(later));
                    }
                }
            }
        }
    }

    /// When the next poll is due, if one is.
    pub(in super::super) fn ballots_due(&self) -> Option<Duration> {
        self.ballots.shown.iter().filter_map(|b| b.due).min()
    }
}

/// A refusal without the server's words.
fn refused(status: u16) -> String {
    NextcloudError::Refused { status, message: status.to_string() }.to_string()
}

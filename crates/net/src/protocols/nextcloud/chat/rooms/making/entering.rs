// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations a server opens to its users: looked for ([`Job::Listed`]) and joined
//! ([`Job::Enter`]), the session that joining begins ended at once; and the user's conversation with
//! themself ([`Job::Note`]).
//!
//! * Joining (`POST …/participants/active`) also begins a session, and while one lasts the server
//!   takes the user for someone who is looking at the conversation and notifies them of nothing.
//!   So it is ended (`DELETE`) before anything else is done of the answer, whatever that is: only
//!   a plain refusal, which begins none, leaves nothing to end. A failure to end it is tried again.
//! * The session is told by the cookies of the answer. They go back with that one call and nowhere
//!   else: not to the copy, not to the log, not to another call. Every copy Quatrelle makes of them is
//!   wiped; what the connection read them into isn't.
//! * The answer lost, its cookies are too, and Talk's documentation has a session known by them alone:
//!   ending it is asked for all the same, and the log says that it may last. One that says nothing for a
//!   minute is an old one to Talk (whether the user is notified again from then on is to be seen on a
//!   real server).
//! * The conversation is then read again: who came by the link alone is no longer in it once the
//!   session ended. Only someone in it for good is told to have joined.
//! * What was said before the user came is not news.
//! * Asking twice is harmless, for a conversation as for the note: a lost answer is looked into,
//!   and never made a second conversation.
//!
//! Hostile: the names and descriptions of the list ([`ListedRoom::of`]), the cookies (their number,
//! their length, what they hold), and an answer about another conversation than the one asked for.
//! The log says counts and statuses.
//!
//! [`Job::Listed`]: quatrelle_model::pim::talk::Job::Listed
//! [`Job::Enter`]: quatrelle_model::pim::talk::Job::Enter
//! [`Job::Note`]: quatrelle_model::pim::talk::Job::Note

use std::collections::HashSet;

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{LISTED_BODY, LISTED_MAX, LISTED_TERM, ListedRoom, NotEntered, ROOM_PASSWORD, TALK_AWAY};

use super::super::super::store::RoomRecord;
use super::*;

/// The longest answer read of one conversation (it comes with its description).
const ROOM_BODY: usize = 256 << 10;
/// How long ending a session may take, and how many times it is tried.
const LEAVE_WITHIN: Duration = Duration::from_secs(10);
const LEAVE_TRIES: usize = 3;
/// The most cookies given back, and the longest one, its name and its value each.
const COOKIES: usize = 20;
const COOKIE: usize = 4_096;

/// The open conversations of a `listed-room` answer, each once, within the bounds of the model. A
/// fuzz target.
pub fn listed_of(body: &[u8]) -> Result<Vec<ListedRoom>, NextcloudError> {
    let data = ocs_data(body)?;
    let Some(list) = data.as_array() else { return Err(NextcloudError::Failed("Talk's answer has no list of conversations".into())) };
    let mut seen = HashSet::new();
    let open = list.iter().filter_map(|v| ListedRoom::of(&room_of(v)?)).filter(|l| seen.insert(l.token.clone()));
    Ok(open.take(LISTED_MAX).collect())
}

/// The cookies `headers` set, as they are given back (`a=1; b=2`): the last value of each name,
/// none that is taken off or couldn't be one. Empty: none.
pub(super) fn cookies_of(headers: Vec<(String, String)>) -> Zeroizing<String> {
    // Wiped when dropped, those not kept too.
    let set: Vec<Zeroizing<String>> =
        headers.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie")).map(|(_, v)| v).collect();
    let mut kept: Vec<(&str, &str)> = Vec::new();
    for cookie in &set {
        let mut parts = cookie.split(';');
        let Some((name, value)) = parts.next().and_then(|pair| pair.split_once('=')) else { continue };
        let (name, value) = (name.trim(), value.trim());
        let sound = |s: &str| !s.is_empty() && s.len() <= COOKIE && s.bytes().all(|b| b.is_ascii_graphic());
        if !sound(name) {
            continue;
        }
        kept.retain(|(n, _)| *n != name);
        let ended = parts.filter_map(|a| a.split_once('=')).any(|(k, v)| {
            let (k, v) = (k.trim(), v.trim());
            k.eq_ignore_ascii_case("max-age") && (v == "0" || v.starts_with('-'))
        });
        if sound(value) && !ended && kept.len() < COOKIES {
            kept.push((name, value));
        }
    }
    // Sized first: it never grows, so no copy is left behind.
    let room = kept.iter().fold(0usize, |n, (k, v)| n.saturating_add(k.len()).saturating_add(v.len()).saturating_add(3));
    let mut out = Zeroizing::new(String::with_capacity(room));
    for (name, value) in kept {
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(name);
        out.push('=');
        out.push_str(value);
    }
    out
}

/// Whether the user is in `room` for good: a guest, or who came by its link, is only while a
/// session lasts, and a conversation shown to who isn't in it says neither.
fn kept_in(room: &TalkRoom) -> bool {
    (1..=3).contains(&room.participant_type)
}

/// The conversation `token` of an answer, when it is that one and one that can be open.
fn that_room(body: &[u8], token: &str) -> Option<TalkRoom> {
    let room = room_of(&ocs_data(body).ok()?)?;
    (room.token == token && matches!(room.kind, ChatKind::Group | ChatKind::Public)).then_some(room)
}

/// What the call that joins came to, its session ended.
enum Knocked {
    /// Let in, as the answer says when it can be read.
    In(Option<Box<TalkRoom>>),
    /// Nobody was let in.
    Refused(NotEntered),
    /// The answer was lost, or is a failure of the server's: the user may be in.
    Unknown(NextcloudError),
}

impl Nextcloud {
    /// The open conversations `term` finds.
    fn talk_listed(&self, term: &str) -> Result<Vec<ListedRoom>, NextcloudError> {
        let r = self.ocs_small("GET", "apps/spreed/api/v4/listed-room", &[("searchTerm", term)], WITHIN, "open conversations", LISTED_BODY)?;
        if r.status != 200 {
            return Err(NextcloudError::Refused { status: r.status, message: String::new() });
        }
        listed_of(&r.body)
    }

    /// Conversation `token` joined, with `password` when there is one, and the session that begins
    /// ended before the answer is read. An error is a call that reached nobody.
    fn talk_knock(&self, token: &str, password: Option<&Secret>) -> Result<Knocked, NextcloudError> {
        let mut fields = vec![("force", "true")];
        fields.extend(password.map(|p| ("password", p.0.as_str())));
        let mut req = self.active("POST", token)?;
        req.headers.push(("Content-Type".into(), Zeroizing::new("application/x-www-form-urlencoded".into())));
        req.body = http::form(&fields);
        let r = match self.send_headed(req, "talk joining", WITHIN) {
            Ok((r, _)) => r,
            Err(e @ NextcloudError::SignIn) => return Err(e),
            Err(e) => {
                // A session may have begun all the same, its cookies lost with the answer.
                log::info!("nextcloud: no answer to joining a conversation: a session it began may last a while");
                self.talk_leave_session(token, &Zeroizing::default());
                return Ok(Knocked::Unknown(e));
            }
        };
        let (status, body) = (r.status, r.body);
        let retry_after = r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Retry-After")).and_then(|(_, v)| v.trim().parse().ok());
        // Out of the answer at once: wiped with it, whatever that was.
        let cookies = cookies_of(r.headers);
        if (400..500).contains(&status) {
            if status == 429 {
                return Err(NextcloudError::Busy { retry_after });
            }
            let data = ocs_data(&body).unwrap_or_default();
            return Ok(Knocked::Refused(NotEntered::of_refusal(status, text(data.get("error")))));
        }
        self.talk_leave_session(token, &cookies);
        Ok(match status {
            200..=299 => Knocked::In(that_room(&body, token).map(Box::new)),
            503 => Knocked::Unknown(NextcloudError::Busy { retry_after }),
            status => Knocked::Unknown(NextcloudError::Refused { status, message: String::new() }),
        })
    }

    /// The session of conversation `token` that `cookies` name, ended; tried again when the server
    /// doesn't answer or fails.
    fn talk_leave_session(&self, token: &str, cookies: &Zeroizing<String>) {
        for left in (0..LEAVE_TRIES).rev() {
            let Ok(mut req) = self.active("DELETE", token) else { return };
            if !cookies.is_empty() {
                req.headers.push(("Cookie".into(), cookies.clone()));
            }
            let why = match self.send_headed(req, "talk session ended", LEAVE_WITHIN) {
                // A conversation that isn't there has no session either.
                Ok((r, _)) if r.ok() || r.status == 404 => return,
                Ok((r, _)) => format!("answered {}", r.status),
                Err(e) => kind(&e),
            };
            if left == 0 {
                log::warn!("nextcloud: the session begun to join a conversation couldn't be ended: {why}");
            }
        }
    }

    /// A call about the user's session in conversation `token`, for a token of Talk's pattern only.
    fn active(&self, method: &str, token: &str) -> Result<http::Request, NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let mut req = self.ocs_json(method, &format!("apps/spreed/api/v4/room/{token}/participants/active"), None)?;
        req.max = ROOM_BODY;
        Ok(req)
    }

    /// Conversation `token` as the server says it to the user, now; none when they aren't in it.
    fn talk_kept_in(&self, token: &str) -> Result<Option<TalkRoom>, NextcloudError> {
        match self.ocs_small("GET", &format!("apps/spreed/api/v4/room/{token}"), &[], WITHIN, "talk room", ROOM_BODY) {
            Ok(r) => Ok(that_room(&r.body, token).filter(kept_in)),
            Err(NextcloudError::Refused { status: 403 | 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The user's conversation with themself, made when it is missing.
    fn talk_note(&self) -> Result<TalkRoom, NextcloudError> {
        let r = self.ocs_small("GET", "apps/spreed/api/v4/room/note-to-self", &[], WITHIN, "talk note", ROOM_BODY)?;
        room_of(&ocs_data(&r.body)?)
            .filter(|room| room.kind == ChatKind::NoteToSelf)
            .ok_or_else(|| NextcloudError::Failed("Talk's answer isn't the note to oneself".into()))
    }
}

/// What a call that failed is said as.
fn not_entered(e: &NextcloudError) -> NotEntered {
    match e {
        NextcloudError::Network(_) | NextcloudError::Busy { .. } => NotEntered::Offline,
        NextcloudError::SignIn => NotEntered::Refused { status: 401 },
        NextcloudError::Refused { status: 404, .. } => NotEntered::Gone,
        NextcloudError::Refused { status, .. } => NotEntered::Refused { status: *status },
        _ => NotEntered::Refused { status: 0 },
    }
}

impl Worker {
    /// The open conversations `term` finds; empty: all of them.
    pub(in super::super::super) fn listed_job(&mut self, ask: u64, term: &str) {
        let result = self.listed(term);
        self.emit(Event::ListedFound { account: self.account.clone(), ask, result });
    }

    /// They, or why they can't be read: words of ours, never the server's.
    fn listed(&mut self, term: &str) -> Result<Vec<ListedRoom>, String> {
        let n = self.asking()?;
        let term: String = term.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LISTED_TERM).collect();
        match n.talk_listed(term.trim()) {
            Ok(found) => {
                self.succeeded();
                log::info!("{}: talk: {} open conversations", self.account, found.len());
                Ok(found)
            }
            Err(e) => {
                log::info!("{}: talk: the open conversations aren't known: {}", self.account, kind(&e));
                self.trouble_unless_refused(&e);
                Err(match e {
                    NextcloudError::Network(_) | NextcloudError::Busy { .. } => TALK_AWAY.to_string(),
                    NextcloudError::Refused { status, .. } => NextcloudError::Refused { status, message: String::new() }.to_string(),
                    e => e.to_string(),
                })
            }
        }
    }

    /// The open conversation `token` joined for good, with `password` when it asks for one.
    pub(in super::super::super) fn enter_job(&mut self, ask: u64, token: &str, password: Option<Secret>) {
        let result = self.enter(token, password.filter(|p| !p.0.is_empty()));
        self.entered(ask, result);
    }

    fn enter(&mut self, token: &str, password: Option<Secret>) -> Result<Box<TalkRoom>, NotEntered> {
        if !valid_token(token) {
            return Err(NotEntered::Refused { status: 0 });
        }
        if let Some(listed) = self.rooms.get(token) {
            return Ok(Box::new(listed.room.clone()));
        }
        // Longer than any the server keeps: not that one.
        if password.as_ref().is_some_and(|p| p.0.chars().count() > ROOM_PASSWORD) {
            return Err(NotEntered::Password);
        }
        let n = self.at_the_door()?;
        let said = match n.talk_knock(token, password.as_ref()) {
            Ok(Knocked::Refused(why)) => {
                self.succeeded();
                return Err(why);
            }
            Ok(said) => said,
            Err(e) => return Err(self.door_failed(&e)),
        };
        drop(password);
        // Whatever comes next, the list says where the user is.
        let now = self.now();
        (self.list_due, self.full_due) = (now, now);
        match (n.talk_kept_in(token), said) {
            (Ok(Some(room)), _) => Ok(self.came_in(room)),
            (Ok(None), Knocked::Unknown(e)) => Err(self.door_failed(&e)),
            (Ok(None), _) => {
                self.succeeded();
                Err(NotEntered::NotKept)
            }
            // It can't be read again: the answer already said that the user is in it for good.
            (Err(_), Knocked::In(Some(room))) if kept_in(&room) => Ok(self.came_in(*room)),
            (Err(e), _) => Err(self.door_failed(&e)),
        }
    }

    /// The user's conversation with themself, found or made.
    pub(in super::super::super) fn note_job(&mut self, ask: u64) {
        let result = self.note();
        self.entered(ask, result);
    }

    fn note(&mut self) -> Result<Box<TalkRoom>, NotEntered> {
        if let Some(listed) = self.rooms.values().find(|r| r.room.kind == ChatKind::NoteToSelf) {
            return Ok(Box::new(listed.room.clone()));
        }
        match self.at_the_door()?.talk_note() {
            Ok(room) => {
                self.list_due = self.now();
                Ok(self.came_in(room))
            }
            Err(e) => Err(self.door_failed(&e)),
        }
    }

    /// The client to ask with, or why nothing is asked.
    fn at_the_door(&mut self) -> Result<Nextcloud, NotEntered> {
        if self.offline || self.blocked() {
            return Err(NotEntered::Offline);
        }
        self.client().ok_or(NotEntered::Refused { status: 401 })
    }

    /// `room`, which the user is now in, kept and told as one of theirs. What was said in it before
    /// they came isn't news.
    fn came_in(&mut self, room: TalkRoom) -> Box<TalkRoom> {
        self.succeeded();
        self.rooms.entry(room.token.clone()).or_insert_with(|| {
            let mut rec = RoomRecord::new(room.clone());
            rec.seen_activity = room.last_activity;
            rec
        });
        self.room_said(room.clone());
        Box::new(room)
    }

    fn door_failed(&mut self, e: &NextcloudError) -> NotEntered {
        if passing(e) {
            self.trouble(e);
        }
        not_entered(e)
    }

    fn entered(&self, ask: u64, result: Result<Box<TalkRoom>, NotEntered>) {
        match &result {
            Ok(_) => log::info!("{}: talk: a conversation was entered", self.account),
            Err(why) => log::info!("{}: talk: a conversation wasn't entered: {why:?}", self.account),
        }
        self.emit(Event::Entered { account: self.account.clone(), ask, result });
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's messages the server sends later in a room: read ([`Job::Laters`]), made
//! ([`Job::MakeLater`]), changed ([`Job::ChangeLater`]) and deleted ([`Job::DropLater`]). They are
//! the server's to keep and to send: nothing of them is in the copy, nor in the outbox beside.
//!
//! Everything here is asked now or never, one write at a time, and the list is read after each.
//! A making whose answer was lost is never asked again on its own (the server has no reference of
//! it): the list read before it and the one read after tell, a message of the same words and time
//! that wasn't there being the one asked for; when they don't, it is said that it may be there,
//! and the same message asked for again by the user is first looked for. One of that time in other
//! words may be it, written the server's own way, or another: that is said too, and it isn't made
//! before the user had that list before them. A change or a deletion can be asked twice: the list says
//! whether it was made.
//!
//! The rooms say how many wait in each their own way (a flag, for all that is known): once a list was
//! read, what it had stands for the room until the rooms say something else than they did then. So the
//! list isn't read again and again to settle the two.
//!
//! What is hostile here: the list, read for at most [`LATER_BODY`] and brought within the model's
//! bounds; an id goes back into an address only when it is digits ([`later_id_ok`]). The server's
//! words are looked up, never shown. The times are compared with the server's clock: it is the one
//! that sends.
//!
//! [`Job::Laters`]: quatrelle_model::pim::talk::Job::Laters
//! [`Job::MakeLater`]: quatrelle_model::pim::talk::Job::MakeLater
//! [`Job::ChangeLater`]: quatrelle_model::pim::talk::Job::ChangeLater
//! [`Job::DropLater`]: quatrelle_model::pim::talk::Job::DropLater

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use quatrelle_model::pim::talk::{Event, LATER_BODY, LATERS_MAX, LaterError, MAX_TEXT, NewLater, TalkLater, TalkRoom, later_id_ok};
use serde_json::{Value, json};

use super::super::gestures::quote_of;
use super::super::worker::{Worker, kind, token_of};
use super::super::{Nextcloud, NextcloudError, chat_path, flag, int, ocs_data, secs, text};

/// How long after a message was to go its room's are read again: the server sends them when its
/// tasks run, minutes late.
const AFTER: i64 = 180;
/// The most rooms read again in a turn.
const A_TURN: usize = 4;
/// The most makings without an answer remembered.
const LOST_MAX: usize = 20;

/// What the worker holds of the scheduled messages, in memory only.
#[derive(Default)]
pub(in super::super) struct Laters {
    /// What each room's list said last.
    known: BTreeMap<String, Known>,
    /// The makings whose answer was lost and that the list didn't tell of, the latest last.
    lost: Vec<Lost>,
    /// What the rooms say of how many wait in each, as they said it last.
    said: BTreeMap<String, u32>,
}

/// What a room's list said.
#[derive(Default)]
struct Known {
    /// When each message goes, by its id.
    at: BTreeMap<String, i64>,
    /// When the list is read again by the worker itself, by the server's clock: a while after the
    /// next one is to go.
    due: Option<i64>,
    /// What the rooms said of how many wait there when it was read.
    said: Option<u32>,
}

/// A making whose answer was lost.
struct Lost {
    token: String,
    text: String,
    at: i64,
    /// What the server had before it, and what the user was told since that may be it.
    before: BTreeSet<String>,
}

impl Lost {
    /// Whether it is that of `later` in room `token`.
    fn of(&self, token: &str, later: &NewLater) -> bool {
        self.token == token && self.at == later.at && same_words(&self.text, &later.text)
    }
}

/// The user's scheduled messages of a `…/schedule` answer, the soonest first, within the bounds of
/// the model. A fuzz target.
pub fn laters_of(body: &[u8]) -> Result<Vec<TalkLater>, NextcloudError> {
    let listed: Vec<Value> = match ocs_data(body)? {
        Value::Array(all) => all,
        Value::Object(all) => all.into_iter().map(|(_, v)| v).collect(),
        _ => return Err(NextcloudError::Failed("Talk's answer has no scheduled messages".into())),
    };
    let mut seen = BTreeSet::new();
    let mut out: Vec<TalkLater> = listed.iter().filter_map(later_of).filter(|l| seen.insert(l.id.clone())).collect();
    out.sort_by_key(|l| l.at);
    out.truncate(LATERS_MAX);
    Ok(out)
}

/// One scheduled message; none without an id that can go into an address.
fn later_of(v: &Value) -> Option<TalkLater> {
    let id = match v.get("id")? {
        Value::String(id) => id.clone(),
        // Written as a number, it is read whole or not at all.
        Value::Number(id) => id.as_u64()?.to_string(),
        _ => return None,
    };
    later_id_ok(&id).then(|| TalkLater {
        id,
        text: text(v.get("message")).chars().take(MAX_TEXT).collect(),
        at: secs(v.get("sendAt")),
        silent: flag(v.get("silent")),
        answers: quote_of(v).map(|q| q.line),
        thread: Some(int(v.get("threadId"))).filter(|t| *t > 0),
        failed: secs(v.get("originalSendAt")) > 0,
    })
}

/// Whether two texts are the same message: the server may trim what it is given.
fn same_words(a: &str, b: &str) -> bool {
    a.trim() == b.trim()
}

/// How a write went.
enum Went {
    Taken,
    /// The server said no, and did nothing.
    Refused(LaterError),
    /// No answer, or none that says: it may be done.
    Lost(NextcloudError),
}

impl Nextcloud {
    /// The user's messages to be sent later in room `token`, at most [`LATERS_MAX`].
    pub fn talk_laters(&self, token: &str) -> Result<Vec<TalkLater>, NextcloudError> {
        let mut req = self.ocs_json("GET", &later_path(token, None)?, None)?;
        req.max = LATER_BODY;
        let r = self.send(&req, "talk scheduled")?;
        match r.status {
            200..=299 => laters_of(&r.body),
            429 | 503 => Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) }),
            status => Err(NextcloudError::Refused { status, message: status.to_string() }),
        }
    }

    /// A write about them. Its answer isn't read past whether it was taken: the list says the rest.
    fn talk_later_write(&self, method: &str, path: &str, body: Option<Value>) -> Went {
        let mut req = match self.ocs_json(method, path, body) {
            Ok(req) => req,
            Err(_) => return Went::Refused(LaterError::Refused { status: 401 }),
        };
        req.max = LATER_BODY;
        let r = match self.send(&req, "talk schedule") {
            Ok(r) => r,
            Err(NextcloudError::SignIn) => return Went::Refused(LaterError::Refused { status: 401 }),
            Err(e) => return Went::Lost(e),
        };
        let word = || ocs_data(&r.body).ok().and_then(|d| d.get("error").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
        match r.status {
            200..=299 => Went::Taken,
            // Turned away at the door.
            429 => Went::Refused(LaterError::Offline),
            // The server's failure, or a proxy's in its place: what was asked may be done.
            500.. => Went::Lost(NextcloudError::Refused { status: r.status, message: r.status.to_string() }),
            status => Went::Refused(LaterError::of_refusal(status, &word())),
        }
    }
}

/// The path of a room's scheduled messages, or of one of them.
fn later_path(token: &str, id: Option<&str>) -> Result<String, NextcloudError> {
    let base = format!("{}/schedule", chat_path(token)?);
    match id {
        None => Ok(base),
        Some(id) if later_id_ok(id) => Ok(format!("{base}/{id}")),
        Some(_) => Err(NextcloudError::Failed("not a scheduled message".into())),
    }
}

/// Why the list can't be read.
fn why(e: &NextcloudError) -> LaterError {
    match e {
        NextcloudError::Gone | NextcloudError::Refused { status: 404, .. } => LaterError::Gone,
        NextcloudError::Network(_) | NextcloudError::Busy { .. } => LaterError::Offline,
        NextcloudError::SignIn => LaterError::Refused { status: 401 },
        NextcloudError::Refused { status, .. } => LaterError::Refused { status: *status },
        _ => LaterError::Refused { status: 0 },
    }
}

/// What is asked of a scheduled message.
enum Wish<'a> {
    Make(&'a NewLater),
    Change(&'a str, &'a NewLater),
    Drop(&'a str),
}

/// What a room's list said, or why it wasn't read.
type Read = Result<Vec<TalkLater>, LaterError>;

impl Worker {
    /// The user's scheduled messages of `room` (a token or a row's id).
    pub(in super::super) fn laters_job(&mut self, room: &str, ask: u64) {
        let result = self.laters(room);
        self.laters_read(room, ask, result);
    }

    /// `later` to be sent in `room` by the server, at its time.
    pub(in super::super) fn make_later_job(&mut self, room: &str, ask: u64, later: &NewLater) {
        self.wish(room, ask, &Wish::Make(later));
    }

    /// The scheduled message `id` of `room` is now `later`.
    pub(in super::super) fn change_later_job(&mut self, room: &str, ask: u64, id: &str, later: &NewLater) {
        self.wish(room, ask, &Wish::Change(id, later));
    }

    /// The scheduled message `id` of `room` isn't to be sent.
    pub(in super::super) fn drop_later_job(&mut self, room: &str, ask: u64, id: &str) {
        self.wish(room, ask, &Wish::Drop(id));
    }

    /// One write at a time, then the list: how it went is told, then what waits now.
    fn wish(&mut self, room: &str, ask: u64, wish: &Wish<'_>) {
        let mut list = None;
        let error = self.granted(room, wish, &mut list).err();
        self.emit(Event::LaterDone { account: self.account.clone(), room: said_of(room), ask, error });
        // The list read to know how it went is the one of after.
        let result = list.unwrap_or_else(|| self.laters(room));
        self.laters_read(room, ask, result);
    }

    /// `wish` asked once. `list`: what the room had after it, when it was read to know.
    fn granted(&mut self, room: &str, wish: &Wish<'_>, list: &mut Option<Read>) -> Result<(), LaterError> {
        let refused = LaterError::Refused { status: 0 };
        let token = token_of(room).ok_or(LaterError::Gone)?;
        if let Wish::Change(id, _) | Wish::Drop(id) = wish
            && !later_id_ok(id)
        {
            return Err(LaterError::Gone);
        }
        if let Wish::Make(later) | Wish::Change(_, later) = wish {
            later.check(self.server_clock.now(), MAX_TEXT)?;
        }
        let n = self.later_client(&token)?;
        if let Wish::Make(later) | Wish::Change(_, later) = wish {
            let caps = n.capabilities().map_err(|e| self.not_read(&e))?;
            if !caps.later {
                return Err(refused);
            }
            later.check(self.server_clock.now(), usize::try_from(caps.max_length).unwrap_or(MAX_TEXT))?;
        }
        let path = |id| later_path(&token, id).map_err(|_| refused);
        let (went, before) = match wish {
            Wish::Make(later) => {
                // What is there before, or a lost answer couldn't be told from a message made
                // earlier: not read, nothing is asked.
                let before = self.laters_from(&n, &token)?;
                if let Some(said) = self.lost_before(&token, later, &before) {
                    *list = Some(Ok(before));
                    return said;
                }
                (n.talk_later_write("POST", &path(None)?, Some(made(later))), before.into_iter().map(|l| l.id).collect())
            }
            Wish::Change(id, later) => {
                let body = json!({ "message": later.text, "sendAt": later.at, "silent": later.place.silent });
                (n.talk_later_write("POST", &path(Some(id))?, Some(body)), BTreeSet::new())
            }
            Wish::Drop(id) => (n.talk_later_write("DELETE", &path(Some(id))?, None), BTreeSet::new()),
        };
        let e = match went {
            Went::Taken => {
                self.succeeded();
                // Made: what was lost before it is no longer looked for.
                if let Wish::Make(later) = wish {
                    self.laters.lost.retain(|l| !l.of(&token, later));
                }
                return Ok(());
            }
            Went::Refused(e) => {
                match e {
                    LaterError::Offline => self.back_off(None),
                    LaterError::Refused { status: 401 } => self.trouble(&NextcloudError::SignIn),
                    _ => self.succeeded(),
                }
                return Err(e);
            }
            Went::Lost(e) => e,
        };
        log::info!("{}: talk: no answer about a scheduled message: {}", self.account, kind(&e));
        let goes = match wish {
            Wish::Drop(id) => self.laters.known.get(&token).and_then(|k| k.at.get(*id)).copied(),
            Wish::Make(_) | Wish::Change(..) => None,
        };
        let now = self.laters_from(&n, &token);
        let done = match (&now, wish) {
            (Ok(now), Wish::Make(later)) => now.iter().any(|l| is_it(l, later, &before)),
            (Ok(now), Wish::Change(id, later)) => now.iter().any(|l| l.id == *id && l.at == later.at && same_words(&l.text, &later.text)),
            (Ok(now), Wish::Drop(id)) => now.iter().all(|l| l.id != *id),
            (Err(_), _) => false,
        };
        *list = Some(now);
        match wish {
            // Its time came meanwhile: it may have been sent, not deleted.
            Wish::Drop(_) if done && goes.is_some_and(|at| at <= self.server_clock.now()) => Err(LaterError::Gone),
            _ if done => Ok(()),
            Wish::Make(later) => {
                self.laters.lost.retain(|l| !l.of(&token, later));
                if self.laters.lost.len() >= LOST_MAX {
                    self.laters.lost.remove(0);
                }
                self.laters.lost.push(Lost { token, text: later.text.clone(), at: later.at, before });
                Err(LaterError::MaybeMade)
            }
            Wish::Change(..) | Wish::Drop(_) => Err(LaterError::Offline),
        }
    }

    /// What `now` says of `later`, asked for again after an answer that was lost; none when nothing of it
    /// is there. Made then, it isn't made twice. A message of that time that wasn't there before, in
    /// other words, may be it: said once more, the user having the list; asked for again after that, it
    /// is another.
    fn lost_before(&mut self, token: &str, later: &NewLater, now: &[TalkLater]) -> Option<Result<(), LaterError>> {
        let at = self.laters.lost.iter().position(|l| l.of(token, later))?;
        let lost = self.laters.lost.get_mut(at)?;
        if now.iter().any(|m| is_it(m, later, &lost.before)) {
            self.laters.lost.remove(at);
            return Some(Ok(()));
        }
        let perhaps: Vec<String> = now.iter().filter(|m| m.at == later.at && !lost.before.contains(&m.id)).map(|m| m.id.clone()).collect();
        if perhaps.is_empty() {
            return None;
        }
        lost.before.extend(perhaps);
        Some(Err(LaterError::MaybeMade))
    }

    /// The client for what is asked of the scheduled messages of room `token`, now or never.
    fn later_client(&mut self, token: &str) -> Result<Nextcloud, LaterError> {
        if self.rooms.get(token).is_some_and(|r| r.room.federated) {
            return Err(LaterError::Refused { status: 0 });
        }
        if self.offline || self.blocked() {
            return Err(LaterError::Offline);
        }
        self.client().ok_or(LaterError::Refused { status: 401 })
    }

    fn laters(&mut self, room: &str) -> Read {
        let token = token_of(room).ok_or(LaterError::Gone)?;
        let n = self.later_client(&token)?;
        self.laters_from(&n, &token)
    }

    /// The scheduled messages of room `token`, just read: when they are to be read again is noted,
    /// and the room says how many there are.
    fn laters_from(&mut self, n: &Nextcloud, token: &str) -> Read {
        let list = n.talk_laters(token).map_err(|e| self.not_read(&e))?;
        self.succeeded();
        let now = self.server_clock.now();
        let due = list.iter().map(|l| l.at.saturating_add(AFTER)).filter(|at| *at > now).min();
        let said = self.laters.said.get(token).copied();
        let known = Known { at: list.iter().map(|l| (l.id.clone(), l.at)).collect(), due, said };
        self.laters.known.insert(token.to_string(), known);
        let many = u32::try_from(list.len()).unwrap_or(u32::MAX);
        if let Some(room) = self.rooms.get(token).map(|r| &r.room).filter(|r| r.scheduled != many) {
            let mut room = room.clone();
            room.scheduled = many;
            self.room_kept(room);
        }
        Ok(list)
    }

    /// How many wait in `room`, which the server just said with the rooms or alone: what its list had,
    /// once read, for as long as that says the same as it did then.
    pub(in super::super) fn laters_counted(&mut self, room: &mut TalkRoom) {
        let says = room.scheduled;
        if let Some(k) = self.laters.known.get(&room.token).filter(|k| k.said == Some(says)) {
            room.scheduled = u32::try_from(k.at.len()).unwrap_or(u32::MAX);
        }
        self.laters.said.insert(room.token.clone(), says);
    }

    /// Why the server said nothing of them; the connection waits if it is its trouble.
    fn not_read(&mut self, e: &NextcloudError) -> LaterError {
        log::info!("{}: talk: the scheduled messages aren't known: {}", self.account, kind(e));
        self.trouble_unless_refused(e);
        why(e)
    }

    fn laters_read(&self, room: &str, ask: u64, result: Read) {
        self.emit(Event::LatersRead { account: self.account.clone(), room: said_of(room), ask, result });
    }

    /// The scheduled messages due to be read again, read and told (`ask` 0). What can't be read is
    /// not told: nothing was asked by the user.
    pub(in super::super) fn laters_turn(&mut self) {
        let rooms = &self.rooms;
        self.laters.known.retain(|token, _| rooms.contains_key(token));
        self.laters.said.retain(|token, _| rooms.contains_key(token));
        let now = self.server_clock.now();
        let due: Vec<String> = self.laters.known.iter().filter(|(_, k)| k.due.is_some_and(|at| at <= now)).map(|(token, _)| token.clone()).collect();
        self.again |= due.len() > A_TURN;
        for token in due.into_iter().take(A_TURN) {
            let Ok(n) = self.later_client(&token) else { return };
            match self.laters_from(&n, &token) {
                Ok(list) => self.laters_read(&token, 0, Ok(list)),
                // Still due: read once the server can be asked again.
                Err(_) if self.blocked() => return,
                Err(_) => {
                    self.laters.known.remove(&token);
                }
            }
        }
    }

    /// When that is next due, if it is.
    pub(in super::super) fn laters_due(&self) -> Option<Duration> {
        let next = self.laters.known.values().filter_map(|k| k.due).min()?;
        let left = u64::try_from(next.saturating_sub(self.server_clock.now())).unwrap_or(0);
        Some(self.now().saturating_add(Duration::from_secs(left)))
    }
}

/// Whether `l` is the message `later` asked for, `before` being what the server had.
fn is_it(l: &TalkLater, later: &NewLater, before: &BTreeSet<String>) -> bool {
    l.at == later.at && same_words(&l.text, &later.text) && !before.contains(&l.id)
}

/// What a making asks.
fn made(later: &NewLater) -> Value {
    let place = later.place.clone().kept();
    let mut body = json!({ "message": later.text, "sendAt": later.at, "silent": place.silent });
    if let Some(id) = place.reply_to {
        body["replyTo"] = json!(id);
    }
    if let Some(thread) = place.thread_sent() {
        body["threadId"] = json!(thread);
    }
    if let Some(title) = place.title_sent() {
        body["threadTitle"] = json!(title);
    }
    body
}

/// The room a job names as the events say it: its token, else as it came.
fn said_of(room: &str) -> String {
    token_of(room).unwrap_or_else(|| room.to_string())
}

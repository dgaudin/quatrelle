// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is in a conversation ([`Job::Members`]), and what a moderator changes of it: people added
//! ([`Job::AddPeople`]), one taken out ([`Job::RemoveMember`]), a moderator made or unmade
//! ([`Job::SetModerator`]).
//!
//! * The server takes one person at a time: each turn of the worker adds one, between its other
//!   work, for a conversation being made or one there is ([`Worker::adding`]). At most one of each
//!   waits. Nobody is asked for twice when the answer was lost: they may be there. A server that
//!   asks to wait (429, 503) added nobody, so the same one is asked again after it, a few times.
//!   When nothing goes through for five minutes, those left are given up: refused when the server
//!   asked to wait longer than that, else said never to have been asked for.
//! * Who is in a conversation of another server isn't changed from here: Talk's calls for it can't
//!   say whose it is.
//! * After any change the list is read again and told: what is shown is the server's, never a guess.
//!
//! Hostile: the list (read for [`MEMBERS_BODY`] bytes and [`MEMBERS_MAX`] people, the first of them
//! told when it is longer; a number to act by from 1 up, names on one line, a role not known is
//! none) and the words of a refusal (looked up among those known, never told). The log says counts
//! and statuses, never who.
//!
//! [`Job::Members`]: quatrelle_model::pim::talk::Job::Members
//! [`Job::AddPeople`]: quatrelle_model::pim::talk::Job::AddPeople
//! [`Job::RemoveMember`]: quatrelle_model::pim::talk::Job::RemoveMember
//! [`Job::SetModerator`]: quatrelle_model::pim::talk::Job::SetModerator

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use quatrelle_model::pim::talk::{
    Event, Left, MEMBERS_BODY, MEMBERS_HIDDEN, MEMBERS_MAX, MemberError, TalkMember, TalkPick, TalkRole, TalkSource, picks_ok, sort_members,
};
use quatrelle_model::pim::teams::short_line;
use serde_json::json;

use super::super::super::cut::mended;
use super::super::worker::{Worker, kind, token_of};
use super::making::same_id;
use super::*;

/// The longest answer read of a change (a conversation made comes with its description).
const WRITE_BODY: usize = 256 << 10;
/// The longest id shown of someone in a conversation, in characters.
const MAX_ID: usize = 255;
/// How many times the same person is asked for again when the server asks to wait.
const BUSY_TRIES: u8 = 3;
/// How long people wait to be added while nothing goes through (offline, a server that keeps asking
/// to wait): past it they are given up, so that nobody is added hours after it was asked.
const STALLED: Duration = Duration::from_secs(300);

/// The additions under way: one is made at each turn of the worker, between its other work, so a
/// long list never holds the messages up.
#[derive(Default)]
pub(in super::super) struct Joining {
    /// What is left to try: at most a conversation being made and one people are added to.
    waiting: VecDeque<Batch>,
    /// The kinds the server can add, and until when that is believed (`making.rs`).
    pub(super) kinds: Option<(Duration, Vec<TalkSource>)>,
}

impl Joining {
    /// Whether a conversation being made waits for its people.
    pub(super) fn starting(&self) -> bool {
        self.waiting.iter().any(|b| matches!(b.then, Then::Start { .. }))
    }
}

/// The people being added to a room.
pub(super) struct Batch {
    token: String,
    waiting: VecDeque<TalkPick>,
    left: Vec<(TalkPick, Left)>,
    /// Someone was added.
    someone: bool,
    /// The room is now one that guests can join by its link.
    opened: bool,
    /// How many times the server asked to wait for the one tried.
    busy: u8,
    /// When the server last answered for one of them.
    since: Duration,
    then: Then,
}

/// What follows the last of them.
pub(super) enum Then {
    /// The conversation just made is told, and `text` sent to it.
    Start { ask: u64, room: Box<TalkRoom>, local: String, text: String },
    /// Those not added are told, then the list.
    Tell { ask: u64, room: String },
}

impl Batch {
    pub(super) fn new(token: String, people: Vec<TalkPick>, then: Then) -> Batch {
        Batch { token, waiting: people.into(), left: Vec::new(), someone: false, opened: false, busy: 0, since: Duration::ZERO, then }
    }

    /// All those left to try aren't added, for `why`.
    fn give_up(&mut self, why: Left) {
        self.left.extend(self.waiting.drain(..).map(|p| (p, why)));
    }

    /// `who` isn't added for `why`, nor those left to try for `others`.
    fn give_up_at(&mut self, who: TalkPick, why: Left, others: Left) {
        self.left.push((who, why));
        self.give_up(others);
    }
}

/// What the server answered to a change: its status, and its data (none when it can't be read).
pub(super) struct Said {
    pub(super) status: u16,
    pub(super) data: Value,
}

impl Said {
    pub(super) fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The word of its refusal, to look up: never shown.
    pub(super) fn why(&self) -> &str {
        text(self.data.get("error"))
    }

    /// Why someone wasn't added.
    fn left(&self) -> Left {
        match (self.why(), self.status) {
            ("ban", _) => Left::Banned,
            ("classified", _) => Left::Guests,
            ("cloud-id" | "federation" | "outgoing" | "reach-remote" | "trusted-servers", _) => Left::OtherServers,
            ("moderator", _) | (_, 403) => Left::NotModerator,
            ("new-participant", _) | (_, 404) => Left::NotFound,
            // A gateway that never heard the server: it may have been done.
            (_, 502 | 504) => Left::NoAnswer,
            (_, status) => Left::Refused { status },
        }
    }

    /// Why someone's place wasn't changed.
    fn member_error(&self) -> MemberError {
        match (self.why(), self.status) {
            ("last-moderator", _) => MemberError::LastModerator,
            ("owner", _) => MemberError::Owner,
            ("participant", _) | (_, 404) => MemberError::NotHere,
            ("moderator" | "", 403) => MemberError::NotModerator,
            (_, status) => MemberError::Refused { status },
        }
    }
}

/// The people of a `…/participants` answer, within the bounds of the model, in the order they are
/// shown, and whether there are more; `me`: the user's own id. Someone without an id, or without a
/// number to act on them by, is left out; a number said twice is the first's. A fuzz target.
pub fn members_of(body: &[u8], me: &str) -> Result<(Vec<TalkMember>, bool), NextcloudError> {
    let data = ocs_data(body)?;
    let Some(list) = data.as_array() else { return Err(NextcloudError::Failed("Talk's answer has no list of people".into())) };
    let mut seen = HashSet::new();
    let mut all = list.iter().filter_map(|v| member_of(v, me)).filter(|m| seen.insert(m.attendee));
    let mut people: Vec<TalkMember> = all.by_ref().take(MEMBERS_MAX).collect();
    let more = all.next().is_some();
    sort_members(&mut people);
    Ok((people, more))
}

/// [`members_of`] of an answer of which only this beginning was read: those who are whole in it,
/// said not to be all. A fuzz target.
pub fn members_begun(beginning: &[u8], me: &str) -> Result<(Vec<TalkMember>, bool), NextcloudError> {
    // In the answer, its `ocs`, its `data`: nobody by half.
    let whole = mended(beginning, 3).ok_or_else(|| NextcloudError::Failed("Talk's answer has no list of people".into()))?;
    members_of(&whole, me).map(|(people, _)| (people, true))
}

fn member_of(v: &Value, me: &str) -> Option<TalkMember> {
    let attendee = int(v.get("attendeeId"));
    let said = text(v.get("actorId"));
    let id = word(said, MAX_ID);
    if attendee < 1 || id.is_empty() {
        return None;
    }
    let source = TalkSource::of_actor(text(v.get("actorType")));
    let mut name = short_line(text(v.get("displayName")), MAX_NAME);
    // A guest may have given no name: the window says so.
    if name.is_empty() && !matches!(source, TalkSource::Guest | TalkSource::Email) {
        name = short_line(&id, MAX_NAME);
    }
    let me = source == TalkSource::User && same_id(said, me);
    Some(TalkMember { attendee, source, id, name, role: TalkRole::of(int(v.get("participantType"))), me })
}

/// The path of what is about a room's people, for a token of Talk's pattern only.
fn people_path(token: &str, what: &str) -> Result<String, NextcloudError> {
    if !valid_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    Ok(format!("apps/spreed/api/v4/room/{token}/{what}"))
}

impl Nextcloud {
    /// A change of who is in a conversation, `body` in JSON, `attendee` in the address. Its
    /// refusals are answers here, their word kept to be looked up; 401 is a sign-in to make again,
    /// 429 and 503 a server that asks to wait.
    pub(super) fn talk_people_write(&self, method: &str, path: &str, attendee: Option<i64>, body: Option<Value>) -> Result<Said, NextcloudError> {
        let mut req = self.ocs_json(method, path, body)?;
        if let Some(n) = attendee {
            req.url.push_str(&format!("&attendeeId={n}"));
        }
        req.max = WRITE_BODY;
        let r = self.send(&req, "talk people")?;
        if matches!(r.status, 429 | 503) {
            return Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) });
        }
        Ok(Said { status: r.status, data: ocs_data(&r.body).unwrap_or_default() })
    }

    /// Everyone in room `token`, at most [`MEMBERS_MAX`] and as many as [`MEMBERS_BODY`] holds, and
    /// whether there are more; `me`: the user's own id.
    pub(super) fn talk_members(&self, token: &str, me: &str) -> Result<(Vec<TalkMember>, bool), NextcloudError> {
        let mut req = self.ocs_json("GET", &people_path(token, "participants")?, None)?;
        req.max = MEMBERS_BODY;
        let (r, cut) = self.send_cut(req, "talk participants", WITHIN)?;
        match r.status {
            200 if cut => members_begun(&r.body, me),
            200 => members_of(&r.body, me),
            429 | 503 => Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) }),
            status => Err(NextcloudError::Refused { status, message: String::new() }),
        }
    }

    /// `who` added to room `token`.
    fn talk_add(&self, token: &str, who: &TalkPick) -> Result<Said, NextcloudError> {
        let source = who.source.add_code().ok_or_else(|| NextcloudError::Failed("not someone who can be added".into()))?;
        self.talk_people_write("POST", &people_path(token, "participants")?, None, Some(json!({"newParticipant": who.id, "source": source})))
    }

    /// Participant `attendee` taken out of room `token`.
    fn talk_remove(&self, token: &str, attendee: i64) -> Result<Said, NextcloudError> {
        self.talk_people_write("DELETE", &people_path(token, "attendees")?, Some(attendee), None)
    }

    /// Participant `attendee` of room `token` made a moderator (`on`), or no longer one.
    fn talk_moderator(&self, token: &str, attendee: i64, on: bool) -> Result<Said, NextcloudError> {
        let path = people_path(token, "moderators")?;
        if on {
            self.talk_people_write("POST", &path, None, Some(json!({"attendeeId": attendee})))
        } else {
            self.talk_people_write("DELETE", &path, Some(attendee), None)
        }
    }
}

/// The room a job names as the events say it: its token, else as it came.
fn named(room: &str) -> String {
    token_of(room).unwrap_or_else(|| room.to_string())
}

impl Worker {
    /// Who is in `room` (a token or a row's id).
    pub(in super::super) fn members_job(&mut self, room: &str, ask: u64) {
        let result = self.members(room);
        self.members_read(room, ask, result);
    }

    fn members_read(&self, room: &str, ask: u64, result: Result<(Vec<TalkMember>, bool), String>) {
        self.emit(Event::MembersRead { account: self.account.clone(), room: named(room), ask, result });
    }

    /// Everyone in `room`, or why it can't be read: words of ours, never the server's.
    fn members(&mut self, room: &str) -> Result<(Vec<TalkMember>, bool), String> {
        let token = token_of(room).ok_or_else(|| NextcloudError::Gone.to_string())?;
        let n = self.asking()?;
        match n.talk_members(&token, &self.me()) {
            Ok(read) => {
                self.succeeded();
                Ok(read)
            }
            Err(e) => {
                log::info!("{}: talk: the people of a conversation aren't known: {}", self.account, kind(&e));
                self.trouble_unless_refused(&e);
                Err(match e {
                    // A lobby the user waits in (412) hides them too.
                    NextcloudError::Refused { status: 403 | 412, .. } => MEMBERS_HIDDEN.to_string(),
                    NextcloudError::Refused { status: 404, .. } => NextcloudError::Gone.to_string(),
                    NextcloudError::Refused { status, .. } => NextcloudError::Refused { status, message: status.to_string() }.to_string(),
                    e => e.to_string(),
                })
            }
        }
    }

    /// `people` to be added to `room`, one at each turn ([`Worker::adding`]). Refused here when
    /// they can't be asked for (each once, at most 20, not the user, nor in a conversation of
    /// another server) or others are being added.
    pub(in super::super) fn add_people_job(&mut self, room: &str, ask: u64, people: Vec<TalkPick>) {
        let me = self.me();
        let busy = self.joining.waiting.iter().any(|b| matches!(b.then, Then::Tell { .. }));
        let sound = !busy && picks_ok(&people) && !people.iter().any(|p| p.source == TalkSource::User && same_id(&p.id, &me));
        let token = token_of(room).filter(|t| sound && !self.elsewhere(t));
        // Nothing is asked: they aren't there, whatever the list would say.
        let why = if token.is_none() { Left::Refused { status: 0 } } else { Left::Offline };
        match token.filter(|_| !self.offline && !self.blocked()) {
            Some(token) => self.join(Batch::new(token, people, Then::Tell { ask, room: room.to_string() })),
            None => self.people_added(room, ask, people.into_iter().map(|p| (p, why)).collect(), false),
        }
    }

    /// Whether room `token` is another server's.
    fn elsewhere(&self, token: &str) -> bool {
        self.rooms.get(token).is_some_and(|r| r.room.federated)
    }

    fn people_added(&mut self, room: &str, ask: u64, left: Vec<(TalkPick, Left)>, opened: bool) {
        self.emit(Event::PeopleAdded { account: self.account.clone(), room: named(room), ask, left, opened });
        self.members_job(room, ask);
    }

    /// `batch` waits for its turns.
    pub(super) fn join(&mut self, mut batch: Batch) {
        batch.since = self.now();
        self.joining.waiting.push_back(batch);
    }

    /// One addition of those waiting, for a conversation being made or one there is; the next at
    /// the next turn, at once.
    pub(in super::super) fn adding(&mut self) {
        let Some(mut batch) = self.joining.waiting.pop_front() else { return };
        if let Some(who) = batch.waiting.pop_front() {
            self.add_one(&mut batch, who);
        }
        if batch.waiting.is_empty() {
            self.joined(batch);
        } else {
            self.joining.waiting.push_back(batch);
        }
        self.again |= !self.joining.waiting.is_empty() && !self.blocked();
    }

    /// Those who have waited too long ([`STALLED`]) are given up, whether or not the server can be
    /// asked: the window has its answer.
    pub(in super::super) fn adding_stalled(&mut self) {
        let now = self.now();
        let Some(at) = self.joining.waiting.iter().position(|b| now.saturating_sub(b.since) > STALLED) else { return };
        let Some(mut batch) = self.joining.waiting.remove(at) else { return };
        log::info!("{}: talk: people waiting to be added are given up", self.account);
        // The first of them got the server's word, to wait, or none of them was asked for.
        batch.give_up(if batch.busy > 0 { Left::Refused { status: 429 } } else { Left::Offline });
        self.joined(batch);
    }

    fn add_one(&mut self, batch: &mut Batch, who: TalkPick) {
        let refused = |status: u16| Left::Refused { status };
        let Some(n) = self.client() else { return batch.give_up_at(who, refused(401), refused(401)) };
        match n.talk_add(&batch.token, &who) {
            Ok(said) => {
                self.succeeded();
                (batch.busy, batch.since) = (0, self.now());
                if said.ok() {
                    batch.someone = true;
                    batch.opened |= kind_of(int(said.data.get("type"))) == Some(ChatKind::Public);
                } else {
                    batch.left.push((who, said.left()));
                }
            }
            // It added nobody: the same one again, once the wait is over.
            Err(e @ NextcloudError::Busy { .. }) => {
                self.trouble(&e);
                if batch.busy >= BUSY_TRIES {
                    return batch.give_up_at(who, refused(429), refused(429));
                }
                batch.busy += 1;
                batch.waiting.push_front(who);
            }
            Err(e @ NextcloudError::SignIn) => {
                self.trouble(&e);
                batch.give_up_at(who, refused(401), refused(401));
            }
            // The window waits for its answer: the others aren't tried once the network is back.
            Err(e @ NextcloudError::Network(_)) => {
                self.trouble(&e);
                batch.give_up_at(who, Left::NoAnswer, Left::Offline);
            }
            // An answer that can't be read.
            Err(_) => batch.left.push((who, Left::NoAnswer)),
        }
    }

    /// Each was tried.
    fn joined(&mut self, batch: Batch) {
        let Batch { left, someone, opened, then, .. } = batch;
        // Its row says its kind and what was said in it.
        self.list_due = self.now();
        match then {
            Then::Start { ask, mut room, local, text } => {
                if opened {
                    room.kind = ChatKind::Public;
                }
                self.room_started(ask, *room, left, someone, local, text);
            }
            Then::Tell { ask, room } => {
                log::info!("{}: talk: people were added, {} weren't", self.account, left.len());
                self.people_added(&room, ask, left, opened);
            }
        }
    }

    /// Participant `attendee` taken out of `room`.
    pub(in super::super) fn remove_member_job(&mut self, room: &str, ask: u64, attendee: i64) {
        self.change_member(room, ask, attendee, |n, token| n.talk_remove(token, attendee));
    }

    /// Participant `attendee` of `room` made a moderator (`on`), or no longer one.
    pub(in super::super) fn set_moderator_job(&mut self, room: &str, ask: u64, attendee: i64, on: bool) {
        self.change_member(room, ask, attendee, |n, token| n.talk_moderator(token, attendee, on));
    }

    /// `change` made to participant `attendee` of `room`, then the list read again: how it went is
    /// told, then the list.
    fn change_member(&mut self, room: &str, ask: u64, attendee: i64, change: impl FnOnce(&Nextcloud, &str) -> Result<Said, NextcloudError>) {
        let mut error = match token_of(room) {
            None => Some(MemberError::Gone),
            Some(_) if attendee < 1 => Some(MemberError::NotHere),
            Some(token) if self.elsewhere(&token) => Some(MemberError::Refused { status: 0 }),
            Some(_) if self.offline || self.blocked() => Some(MemberError::Offline),
            Some(token) => match self.client() {
                None => Some(MemberError::Refused { status: 401 }),
                Some(n) => self.member_changed(change(&n, &token)),
            },
        };
        let read = self.members(room);
        // A 404 says that they aren't there, or that the conversation isn't.
        if error == Some(MemberError::NotHere) && read.as_ref().is_err_and(|why| *why == NextcloudError::Gone.to_string()) {
            error = Some(MemberError::Gone);
        }
        self.emit(Event::MemberChanged { account: self.account.clone(), room: named(room), ask, error });
        self.members_read(room, ask, read);
    }

    /// Why a change wasn't made; none when it was.
    fn member_changed(&mut self, answer: Result<Said, NextcloudError>) -> Option<MemberError> {
        match answer {
            Ok(said) if said.ok() => {
                self.succeeded();
                None
            }
            Ok(said) => {
                log::info!("{}: talk: a change of who is in a conversation was refused: {}", self.account, said.status);
                if said.status >= 500 {
                    self.trouble(&NextcloudError::Refused { status: said.status, message: String::new() });
                }
                Some(said.member_error())
            }
            Err(e) => {
                self.trouble_unless_refused(&e);
                Some(match e {
                    NextcloudError::Network(_) | NextcloudError::Busy { .. } => MemberError::Offline,
                    NextcloudError::SignIn => MemberError::Refused { status: 401 },
                    _ => MemberError::Refused { status: 0 },
                })
            }
        }
    }
}

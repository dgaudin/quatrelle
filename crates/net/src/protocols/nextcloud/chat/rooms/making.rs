// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation made with people: the server's directory searched for them ([`Job::Find`]), then
//! the conversation of two or the group's made, and its first message handed to the outbox
//! ([`Job::StartRoom`]).
//!
//! * The directory (`core/autocomplete/get`) is asked for the kinds the server can add, and only
//!   those are kept of its answer. The conversation is always named (`itemId`, or `new`): without
//!   it Talk fails.
//! * With one account of the server, the conversation of two is found or made: asking again is
//!   harmless. A group's is asked for once: nothing in Talk's API finds it again, so when the
//!   answer is lost, cut or not one of a new group, it is said that it may exist and the list is
//!   read whole.
//! * A server that takes everyone at once (`conversation-creation-all`) is asked once, and says who
//!   isn't in it (202); on an older one the group is made empty, then each is added in turn
//!   (`members.rs`), and the answer goes after the last.
//! * The message goes only once someone is known to be there, and never to a conversation that isn't
//!   the one asked for.
//!
//! Hostile: the names, ids and details of the directory (the model's [`pick_of`]), an answer that
//! gives another conversation (one listed already, one of another kind), and a 202 that doesn't say
//! plainly who is missing (nobody is then taken for present). The log says counts and statuses.
//!
//! [`Job::Find`]: quatrelle_model::pim::talk::Job::Find
//! [`Job::StartRoom`]: quatrelle_model::pim::talk::Job::StartRoom

use std::time::Duration;

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::{
    Event, FOUND_BODY, FOUND_MAX, Left, MAX_TEXT, NewRoom, NotStarted, Place, StartedRoom, TalkPick, TalkSource, pick_of,
};
use serde_json::{Map, json};

use super::super::outbox::{MAX_LOCAL, MAX_OUTBOX};
use super::super::worker::{Worker, kind, token_of};
use super::members::{Batch, Said, Then};
use super::pending::passing;
use super::*;

mod entering;
#[cfg(test)]
mod entering_tests;

pub use entering::listed_of;

/// The longest search asked of the directory, in characters.
const QUERY: usize = 64;
/// How long what the server offers is believed between two searches: one is made at each pause in
/// the typing.
const CAPS_FOR: Duration = Duration::from_secs(300);
/// A group's conversation (`roomType`).
const GROUP: u8 = 2;

/// The people, groups and teams of an answer of the directory (`core/autocomplete/get`), within
/// the bounds of the model: at most [`FOUND_MAX`], each once (by its kind and id), none without a
/// usable id or of a kind that can't be added. A fuzz target.
pub fn found_of(body: &[u8]) -> Result<Vec<TalkPick>, NextcloudError> {
    let data = ocs_data(body)?;
    let mut found: Vec<TalkPick> = Vec::new();
    for v in data.as_array().into_iter().flatten() {
        if found.len() >= FOUND_MAX {
            break;
        }
        let source = TalkSource::of_search(text(v.get("source")));
        let Some(pick) = pick_of(source, text(v.get("id")), text(v.get("label")), text(v.get("subline"))) else { continue };
        if !found.iter().any(|f| f.is(pick.source, &pick.id)) {
            found.push(pick);
        }
    }
    Ok(found)
}

/// The kinds the server of `caps` can add to a conversation.
pub(super) fn kinds_of(caps: &NextcloudCaps) -> Vec<TalkSource> {
    let can = |s: &TalkSource| match s {
        TalkSource::User => true,
        TalkSource::Group | TalkSource::Email => caps.invite_groups,
        TalkSource::Team => caps.teams,
        TalkSource::Federated => caps.invite_servers,
        TalkSource::Guest | TalkSource::Other => false,
    };
    TalkSource::PICKED.into_iter().filter(can).collect()
}

/// Whether `a` and `b` are the same account: the server doesn't tell capitals apart.
pub(super) fn same_id(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Those of `people` who aren't in the conversation just made, by the `invalidParticipants` of its
/// answer (a list of ids by kind). A list that names someone who wasn't asked for, or a 202 that
/// names nobody, says that someone is missing but not who: those it may be are left as not known
/// to be there.
fn missing(status: u16, data: &Value, people: &[TalkPick]) -> Vec<(TalkPick, Left)> {
    let said = data.get("invalidParticipants");
    let mut left = Vec::new();
    let mut any = false;
    for source in TalkSource::PICKED {
        let Some(list) = source.create_key().and_then(|key| said?.get(key)) else { continue };
        // PHP writes a list with a hole in it as an object.
        let ids: Vec<&str> = match list {
            Value::Array(a) => a.iter().map(|v| text(Some(v))).collect(),
            Value::Object(o) => o.values().map(|v| text(Some(v))).collect(),
            _ => continue,
        };
        any |= !ids.is_empty();
        let asked = || people.iter().filter(|p| p.source == source);
        let stranger = ids.iter().any(|id| !asked().any(|p| same_id(&p.id, id)));
        for p in asked() {
            if ids.iter().any(|id| same_id(&p.id, id)) {
                left.push((p.clone(), Left::NotFound));
            } else if stranger {
                left.push((p.clone(), Left::NoAnswer));
            }
        }
    }
    if status == 202 && !any {
        return people.iter().map(|p| (p.clone(), Left::NoAnswer)).collect();
    }
    left
}

impl Nextcloud {
    /// `query` looked for in the directory: those of `kinds` it finds, those in `room` (a token)
    /// left out by the server when it is given.
    pub(super) fn talk_find(&self, query: &str, room: Option<&str>, kinds: &[TalkSource]) -> Result<Vec<TalkPick>, NextcloudError> {
        let limit = FOUND_MAX.to_string();
        let types: Vec<String> = kinds.iter().filter_map(|k| k.share_type()).map(|n| n.to_string()).collect();
        let mut fields = vec![("search", query), ("itemType", "call"), ("itemId", room.unwrap_or("new")), ("limit", limit.as_str())];
        fields.extend(types.iter().map(|t| ("shareTypes[]", t.as_str())));
        let r = self.ocs_small("GET", "core/autocomplete/get", &fields, WITHIN, "directory", FOUND_BODY)?;
        let mut found = found_of(&r.body)?;
        found.retain(|p| kinds.contains(&p.source));
        Ok(found)
    }

    /// The conversation of a group asked for, `with` its people when the server takes them so.
    fn talk_make_group(&self, name: &str, with: Option<&[TalkPick]>) -> Result<Said, NextcloudError> {
        let mut body = json!({"roomType": GROUP, "roomName": name});
        if let Some(people) = with {
            let mut lists = Map::new();
            for p in people {
                let Some(key) = p.source.create_key() else { continue };
                if let Value::Array(list) = lists.entry(key).or_insert_with(|| json!([])) {
                    list.push(json!(p.id));
                }
            }
            body["participants"] = Value::Object(lists);
        }
        self.talk_people_write("POST", "apps/spreed/api/v4/room", None, Some(body))
    }
}

impl Worker {
    /// `query` looked for in the directory; `room` (a token or a row's id): those in it left out.
    pub(in super::super) fn find_job(&mut self, ask: u64, query: &str, room: Option<&str>) {
        let people = self.find(query, room);
        let failed = people.is_none();
        self.emit(Event::FoundPeople { account: self.account.clone(), ask, people: people.unwrap_or_default(), failed });
    }

    /// What the directory finds, the user left out; none when it can't be asked.
    fn find(&mut self, query: &str, room: Option<&str>) -> Option<Vec<TalkPick>> {
        let token = match room {
            Some(room) => Some(token_of(room)?),
            None => None,
        };
        let query: String = query.chars().filter(|c| !c.is_control()).take(QUERY).collect();
        if query.trim().is_empty() {
            return Some(Vec::new());
        }
        let n = self.asking().ok()?;
        let found = match self.kinds(&n) {
            Ok(kinds) => n.talk_find(query.trim(), token.as_deref(), &kinds),
            Err(e) => Err(e),
        };
        match found {
            Ok(mut people) => {
                self.succeeded();
                let me = self.me();
                people.retain(|p| p.source != TalkSource::User || !same_id(&p.id, &me));
                Some(people)
            }
            Err(e) => {
                log::info!("{}: talk: the directory couldn't be searched: {}", self.account, kind(&e));
                self.trouble_unless_refused(&e);
                None
            }
        }
    }

    /// The kinds the server can add, asked again every [`CAPS_FOR`].
    fn kinds(&mut self, n: &Nextcloud) -> Result<Vec<TalkSource>, NextcloudError> {
        let now = self.now();
        if let Some((_, kinds)) = self.joining.kinds.as_ref().filter(|(until, _)| now < *until) {
            return Ok(kinds.clone());
        }
        let kinds = kinds_of(&n.capabilities()?);
        self.joining.kinds = Some((now + CAPS_FOR, kinds.clone()));
        Ok(kinds)
    }

    /// `room` made or found, then `text` sent to it as `local`. Refused here when it can't be asked
    /// (the people or the name, the user among them, a text that can't go, the outbox full, another
    /// being made); offline without the network.
    pub(in super::super) fn start_room_job(&mut self, ask: u64, room: NewRoom, local: String, text: String) {
        let me = self.me();
        let sound = room.check().is_ok()
            && !room.people.iter().any(|p| p.source == TalkSource::User && same_id(&p.id, &me))
            && !text.trim().is_empty()
            && text.chars().count() <= MAX_TEXT
            && !local.is_empty()
            && local.chars().count() <= MAX_LOCAL
            && !self.outbox.iter().any(|r| r.local == local)
            && self.outbox.len() < MAX_OUTBOX
            && !self.joining.starting();
        if !sound {
            return self.not_started(ask, NotStarted::Refused { status: 0 });
        }
        if self.offline || self.blocked() {
            return self.not_started(ask, NotStarted::Offline);
        }
        let Some(n) = self.client() else { return self.not_started(ask, NotStarted::Refused { status: 401 }) };
        match room.one_to_one() {
            Some(who) => self.start_with_one(&n, ask, who, local, text),
            None => self.start_group(&n, ask, &room, local, text),
        }
    }

    /// The conversation of two with `who`, found or made. Asking again is harmless, so a lost
    /// answer is only a server that can't be reached.
    fn start_with_one(&mut self, n: &Nextcloud, ask: u64, who: &TalkPick, local: String, text: String) {
        match n.talk_one_to_one(&who.id) {
            Ok(token) => {
                self.succeeded();
                let listed = self.rooms.get(&token).map(|r| r.room.clone());
                let room = listed.unwrap_or_else(|| TalkRoom {
                    token,
                    name: who.name.clone(),
                    kind: ChatKind::OneOnOne,
                    peer: Some(who.id.clone()),
                    ..TalkRoom::default()
                });
                self.room_started(ask, room, Vec::new(), true, local, text);
            }
            Err(e) => self.start_failed(ask, &e),
        }
    }

    /// A group's conversation, asked for once.
    fn start_group(&mut self, n: &Nextcloud, ask: u64, room: &NewRoom, local: String, text: String) {
        // Read now: a server that no longer takes everyone at once would make it without them, and
        // one that can't be reached is seen before anything is asked.
        let caps = match n.capabilities() {
            Ok(caps) => caps,
            Err(e) => return self.start_failed(ask, &e),
        };
        self.succeeded();
        if !caps.create_groups {
            return self.not_started(ask, NotStarted::OnlyOne);
        }
        let said = match n.talk_make_group(&room.shown_name(), caps.create_all.then_some(room.people.as_slice())) {
            Ok(said) => said,
            // It said no before it did anything.
            Err(e @ (NextcloudError::SignIn | NextcloudError::Busy { .. })) => return self.start_failed(ask, &e),
            Err(e) => {
                log::warn!("{}: talk: the answer to a conversation made was lost: {}", self.account, kind(&e));
                return self.may_exist(ask);
            }
        };
        if said.status >= 500 {
            log::warn!("{}: talk: a conversation was answered {}", self.account, said.status);
            return self.may_exist(ask);
        }
        if !said.ok() {
            return self.not_started(ask, NotStarted::Refused { status: said.status });
        }
        // An invitation by e-mail makes it one that guests can join.
        let mails = room.people.iter().any(|p| p.source == TalkSource::Email);
        let made = room_of(&said.data).filter(|r| {
            let asked_for = r.kind == ChatKind::Group || (mails && r.kind == ChatKind::Public);
            asked_for && !r.federated && !self.rooms.contains_key(&r.token)
        });
        let Some(made) = made else {
            log::warn!("{}: talk: the answer isn't the conversation asked for", self.account);
            return self.may_exist(ask);
        };
        self.succeeded();
        self.list_due = self.now();
        if caps.create_all {
            let left = missing(said.status, &said.data, &room.people);
            let someone = left.len() < room.people.len();
            return self.room_started(ask, made, left, someone, local, text);
        }
        let token = made.token.clone();
        self.join(Batch::new(token, room.people.clone(), Then::Start { ask, room: Box::new(made), local, text }));
    }

    /// The conversation is there: its first message goes to the outbox when `someone` is in it, and
    /// the list is read at once.
    pub(super) fn room_started(&mut self, ask: u64, room: TalkRoom, left: Vec<(TalkPick, Left)>, someone: bool, local: String, text: String) {
        self.list_due = self.now();
        if someone {
            self.send_job(&room.token, local.clone(), text, Place::default());
        }
        // The outbox may have filled up while the people were added.
        let sent = someone && self.outbox.iter().any(|r| r.local == local);
        log::info!("{}: talk: a conversation begins, {} not in it, message {}", self.account, left.len(), if sent { "going" } else { "kept" });
        self.emit(Event::RoomStarted { account: self.account.clone(), ask, result: Ok(Box::new(StartedRoom { room, left, sent })) });
    }

    /// It may have been made: the whole list is read at once, which also tells whether the server
    /// is there.
    fn may_exist(&mut self, ask: u64) {
        let now = self.now();
        (self.list_due, self.full_due) = (now, now);
        self.not_started(ask, NotStarted::MayExist);
    }

    /// Nothing was made, for `e`.
    fn start_failed(&mut self, ask: u64, e: &NextcloudError) {
        if passing(e) {
            self.trouble(e);
        }
        let why = match e {
            NextcloudError::Network(_) | NextcloudError::Busy { .. } => NotStarted::Offline,
            NextcloudError::SignIn => NotStarted::Refused { status: 401 },
            NextcloudError::Refused { status, .. } => NotStarted::Refused { status: *status },
            _ => NotStarted::Refused { status: 0 },
        };
        self.not_started(ask, why);
    }

    fn not_started(&self, ask: u64, why: NotStarted) {
        log::info!("{}: talk: a conversation wasn't begun: {why:?}", self.account);
        self.emit(Event::RoomStarted { account: self.account.clone(), ask, result: Err(why) });
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations the fake Nextcloud opens to its users: listed (`…/v4/listed-room`), joined and
//! their session ended (`POST` and `DELETE …/room/<token>/participants/active`); and the user's
//! conversation with themself (`GET …/room/note-to-self`). Coupled to the features `listable-rooms`
//! and `note-to-self`.
//!
//! A session is known by its cookie alone: a call that ends one without giving it back ends
//! nothing. Who came by the link (a conversation of [`Doors::open`] that isn't listed) is in it
//! only as long as the session lasts.

use super::rooms::error;
use super::*;

/// How the fake lets the user in.
#[derive(Clone, Debug, Default)]
pub struct Doors {
    /// The next call is answered with this status, nobody let in.
    pub refuse_next: Option<u16>,
    /// The conversations the user isn't in and can join: those with a [`ChatRoom::listable`] above 0
    /// are listed, and joined for good.
    pub open: Vec<ChatRoom>,
    /// Those the user is banned from, by token.
    pub banned: Vec<String>,
    /// The sessions that last, as (token, cookie): while there is one, the user is notified of nothing.
    pub sessions: Vec<(String, String)>,
    /// How many sessions were begun.
    pub begun: u32,
    /// The next one let in is, and its answer is lost: the connection closes.
    pub lose_next_enter: bool,
    /// The next one let in is, and this is what is answered in place of the conversation.
    pub answer_next_enter: Option<(u16, &'static str)>,
    /// How many times, first, a session isn't ended: the server fails (500).
    pub keep_sessions: u32,
    /// The conversations with oneself made: never more than one.
    pub notes_made: u32,
}

impl Data {
    /// Whether this call is one of these: `rest` is the path after `…/api/`.
    pub(super) fn is_entering(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            ["v4", "listed-room"] | ["v4", "room", "note-to-self"] => method == "GET",
            ["v4", "room", token, "participants", "active"] => !token.is_empty() && matches!(method, "POST" | "DELETE"),
            _ => false,
        }
    }

    /// One of these calls, `parts` its path after `…/api/v4/`. The request itself, with its
    /// `Cookie`, is the last of [`Data::calls`].
    pub(super) fn entering_call(&mut self, method: &str, parts: &[&str], sent: &[(String, String)]) -> (u16, Value) {
        let feature = match parts {
            ["listed-room"] => "listable-rooms",
            ["room", "note-to-self"] => "note-to-self",
            _ => "",
        };
        if self.lacks(feature) {
            return ocs(404, json!({}));
        }
        if let Some(status) = self.chat.doors.refuse_next.take() {
            return ocs(status, json!({}));
        }
        match (method, parts) {
            (_, ["listed-room"]) => self.listed_rooms(field(sent, "searchTerm").unwrap_or_default()),
            (_, ["room", "note-to-self"]) => self.note_to_self(),
            ("POST", ["room", token, ..]) => self.let_in(token, field(sent, "password").unwrap_or_default()),
            ("DELETE", ["room", token, ..]) => self.end_session(token),
            _ => ocs(405, json!({})),
        }
    }

    fn listed_rooms(&self, term: &str) -> (u16, Value) {
        let (term, off) = (term.to_lowercase(), self.chat.absent());
        let found = self.chat.doors.open.iter().filter(|r| r.listable > 0 && r.name.to_lowercase().contains(&term));
        ocs(200, json!(found.map(|r| r.json(None, &off)).collect::<Vec<_>>()))
    }

    fn note_to_self(&mut self) -> (u16, Value) {
        if !self.chat.rooms.iter().any(|r| r.kind == 6 && !r.gone) {
            self.chat.doors.notes_made += 1;
            self.chat.rooms.push(ChatRoom { participant_type: 1, ..ChatRoom::new("note0001", "Note to self", 6) });
        }
        let off = self.chat.absent();
        let note = self.chat.rooms.iter().find(|r| r.kind == 6 && !r.gone);
        ocs(200, note.map_or(Value::Null, |r| r.json(None, &off)))
    }

    /// `POST …/participants/active`: the user in the conversation, a session begun.
    fn let_in(&mut self, token: &str, password: &str) -> (u16, Value) {
        if self.chat.doors.banned.iter().any(|t| t == token) {
            return error(403, "ban");
        }
        if let Some(at) = self.chat.doors.open.iter().position(|r| r.token == token) {
            let asked = self.chat.doors.open.get(at).map(|r| r.password.clone()).unwrap_or_default();
            if !asked.is_empty() && asked != password {
                return error(403, "password");
            }
            let mut room = self.chat.doors.open.remove(at);
            room.participant_type = if room.listable > 0 { 3 } else { 5 };
            self.chat.rooms.push(room);
        }
        let off = self.chat.absent();
        let Some(room) = self.chat.rooms.iter().find(|r| r.token == token && !r.gone).map(|r| r.json(None, &off)) else {
            return ocs(404, json!({}));
        };
        let doors = &mut self.chat.doors;
        doors.begun += 1;
        let cookie = format!("sid=s{}", doors.begun);
        doors.sessions.push((token.to_string(), cookie.clone()));
        // As a server does that renews its session on the way: the last of a name is the one.
        for set in
            ["sid=before; Path=/; HttpOnly".to_string(), "old=deleted; Max-Age=0".into(), format!("{cookie}; Path=/; HttpOnly"), "kind=lax".into()]
        {
            self.headers_out.push(("Set-Cookie".into(), set));
        }
        if std::mem::take(&mut doors.lose_next_enter) {
            return (0, Value::Null);
        }
        match doors.answer_next_enter.take() {
            Some((status, raw)) => (status, Value::String(raw.into())),
            None => ocs(200, room),
        }
    }

    /// `DELETE …/participants/active`: the session its cookie names ended.
    fn end_session(&mut self, token: &str) -> (u16, Value) {
        let doors = &mut self.chat.doors;
        if doors.keep_sessions > 0 {
            doors.keep_sessions -= 1;
            return ocs(500, json!({}));
        }
        let given = self.calls.last().and_then(|c| c.header("Cookie")).unwrap_or_default();
        doors.sessions.retain(|(t, cookie)| t != token || !given.split("; ").any(|c| c == cookie));
        if !doors.sessions.iter().any(|(t, _)| t == token)
            && let Some(at) = self.chat.rooms.iter().position(|r| r.token == token && r.participant_type == 5)
        {
            let room = self.chat.rooms.remove(at);
            self.chat.doors.open.push(room);
        }
        ocs(200, json!([]))
    }
}

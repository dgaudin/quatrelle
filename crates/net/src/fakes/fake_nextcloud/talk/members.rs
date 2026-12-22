// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of the fake Nextcloud's rooms: a group's conversation made with them, someone added
//! or taken out, a moderator made or unmade. Whom it can add is who its directory has
//! ([`Directory::entries`]).

use super::super::people::in_directory;
use super::rooms::error;
use super::*;

/// How the fake makes groups' conversations and takes people in.
#[derive(Clone, Debug, Default)]
pub struct Membership {
    /// The user can't make groups' conversations (`config.conversations.can-create` is false).
    pub no_groups: bool,
    /// People of other servers can't be added (`config.federation` says so).
    pub no_federation: bool,
    /// Whom the server doesn't add, by id: with this status and this word.
    pub refused: Vec<(String, u16, &'static str)>,
    /// The people of each group or team, (id, name): they come with it, and leave with it.
    pub groups: Vec<(String, Vec<(String, String)>)>,
    /// The next group's conversation is made but its answer is lost: the connection closes.
    pub lose_next_make: bool,
    /// The next addition, removal or change of role is made but its answer is lost.
    pub lose_next_change: bool,
    /// What a 429 of [`refused`](Self::refused) asks to wait (`Retry-After`), in seconds; 0: it doesn't say.
    pub retry_after: u64,
    /// Adding someone who is there already is answered with this status; 0: 200, nothing changed.
    /// Which of them a real server does isn't written down.
    pub already_there: u16,
    /// How many groups' conversations were made.
    pub made: u32,
}

/// Whether `body` asks for a group's conversation (`roomType` 2, in JSON).
pub(super) fn is_group(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body).is_ok_and(|v| v["roomType"] == 2)
}

impl ChatRoom {
    /// Participant `i`'s number and role (`participantType`): those set, else its place and 3.
    pub(super) fn attendee(&self, i: usize) -> (i64, u8) {
        self.attendees.get(i).copied().unwrap_or((i64::try_from(i).unwrap_or(0) + 1, 3))
    }

    /// Each participant with a number and a role of its own.
    fn number_all(&mut self) {
        self.attendees = (0..self.members.len()).map(|i| self.attendee(i)).collect();
    }

    /// Someone in the room, once.
    fn put(&mut self, kind: &str, id: &str, name: &str) {
        if self.members.iter().any(|(k, i, _)| k == kind && i == id) {
            return;
        }
        self.number_all();
        let next = self.attendees.iter().map(|a| a.0).max().unwrap_or(0) + 1;
        self.members.push((kind.into(), id.into(), name.into()));
        self.attendees.push((next, 3));
    }

    fn drop_at(&mut self, i: usize) {
        self.members.remove(i);
        self.attendees.remove(i);
    }
}

impl Data {
    /// Whether this write is about a room's people: `rest` is the path after `…/v4/room/`.
    pub(super) fn is_member_write(method: &str, rest: &str) -> bool {
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            [token, "participants"] => !token.is_empty() && method == "POST",
            [token, "attendees"] => !token.is_empty() && method == "DELETE",
            [token, "moderators"] => !token.is_empty() && matches!(method, "POST" | "DELETE"),
            _ => false,
        }
    }

    /// `id` of the kind `source` put in room `at`, with those it brings; or why not. An e-mail
    /// address makes the room one that guests can join (kind 3).
    fn take_in(&mut self, at: usize, source: &str, id: &str) -> Result<(), (u16, &'static str)> {
        let lacking = match source {
            "users" => false,
            "groups" | "emails" => self.lacks("invite-groups-and-mails"),
            "circles" | "teams" => self.lacks("circles-support"),
            "federated_users" => false,
            _ => true,
        };
        if lacking {
            return Err((400, "source"));
        }
        if let Some((_, status, why)) = self.chat.membership.refused.iter().find(|r| r.0 == id) {
            return Err((*status, why));
        }
        if source == "federated_users" && self.chat.membership.no_federation {
            return Err((400, "federation"));
        }
        let kind = in_directory(source);
        let Some(name) = self.directory.entries.iter().find(|e| e.source == kind && e.id == id).map(|e| e.label.clone()) else {
            return Err((404, "new-participant"));
        };
        let already = self.chat.membership.already_there;
        let there = self.chat.rooms.get(at).is_some_and(|r| r.members.iter().any(|m| in_directory(&m.0) == kind && m.1 == id));
        if there && already != 0 {
            return Err((already, "participant"));
        }
        let brought = self.chat.membership.groups.iter().find(|g| matches!(kind, "groups" | "circles") && g.0 == id).map(|g| g.1.clone());
        let Some(room) = self.chat.rooms.get_mut(at) else { return Err((404, "room")) };
        // A participant's kind is written otherwise than the directory's for other servers.
        room.put(if kind == "remotes" { "federated_users" } else { kind }, id, &name);
        for (id, name) in brought.into_iter().flatten() {
            room.put("users", &id, &name);
        }
        if kind == "emails" {
            room.kind = 3;
        }
        Ok(())
    }

    /// `POST …/room` for a group's conversation: made with the user as its owner, and with its
    /// people when the server takes them so (`conversation-creation-all`); those who couldn't be
    /// added are said by kind (202).
    pub(super) fn make_group(&mut self, body: &[u8]) -> (u16, Value) {
        if self.chat.membership.no_groups {
            return error(403, "permissions");
        }
        let asked: Value = serde_json::from_slice(body).unwrap_or_default();
        let name = asked["roomName"].as_str().unwrap_or_default().trim();
        if name.is_empty() || name.chars().count() > 255 {
            return error(400, "name");
        }
        // The kinds a making knows: a team is `teams` here, and `circles` when it is added.
        let known = |k: &String| ["users", "federated_users", "groups", "emails", "phones", "teams"].contains(&k.as_str());
        if !asked["participants"].as_object().into_iter().flatten().all(|(k, _)| known(k)) {
            return error(400, "participants");
        }
        self.chat.membership.made += 1;
        self.chat.next_message += 1;
        let mut room = ChatRoom::new(&format!("gr{:06}", self.chat.membership.made), name, 2);
        (room.participant_type, room.can_delete) = (1, true);
        (room.members, room.attendees) = (vec![("users".into(), LOGIN.into(), LOGIN.into())], vec![(1, 1)]);
        let mut said = Message::said(self.chat.next_message, LOGIN, "");
        said.system = "conversation_created".into();
        room.messages.push(said);
        self.chat.rooms.push(room);
        let at = self.chat.rooms.len() - 1;
        let mut invalid = serde_json::Map::new();
        if !self.lacks("conversation-creation-all") {
            for (source, ids) in asked["participants"].as_object().into_iter().flatten() {
                let out: Vec<&str> =
                    ids.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| self.take_in(at, source, id).is_err()).collect();
                if !out.is_empty() {
                    invalid.insert(source.clone(), json!(out));
                }
            }
        }
        if std::mem::take(&mut self.chat.membership.lose_next_make) {
            return (0, Value::Null);
        }
        let mut json = self.chat.rooms[at].json(None, &self.chat.absent());
        if invalid.is_empty() {
            return ocs(201, json);
        }
        json["invalidParticipants"] = Value::Object(invalid);
        ocs(202, json)
    }

    /// Someone added to room `token`, taken out of it, or made or unmade a moderator: `what` is
    /// `participants`, `attendees` or `moderators`.
    pub(super) fn member_call(&mut self, method: &str, token: &str, what: &str, sent: &[(String, String)], body: &[u8]) -> (u16, Value) {
        let Some(at) = self.chat.rooms.iter().position(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        if !self.chat.rooms[at].moderated() {
            return ocs(403, json!({}));
        }
        let asked: Value = serde_json::from_slice(body).unwrap_or_default();
        // A conversation of two; one of another server, which these calls have no way to name.
        if self.chat.rooms[at].kind == 1 || !self.chat.rooms[at].remote.is_empty() {
            return error(400, "room-type");
        }
        let done = if what == "participants" {
            let get = |name: &str| asked[name].as_str().or_else(|| field(sent, name)).unwrap_or_default();
            let before = self.chat.rooms[at].kind;
            self.take_in(at, get("source"), get("newParticipant")).map(|()| {
                let kind = self.chat.rooms[at].kind;
                if kind == before { json!([]) } else { json!({"type": kind}) }
            })
        } else {
            let number = asked["attendeeId"].as_i64().or_else(|| field(sent, "attendeeId").and_then(|n| n.parse().ok()));
            self.change_attendee(at, method, what, number.unwrap_or(0))
        };
        match done {
            Err((404, _)) => ocs(404, json!({})),
            Err((429, _)) if self.chat.membership.retry_after > 0 => {
                self.headers_out.push(("Retry-After".into(), self.chat.membership.retry_after.to_string()));
                ocs(429, json!({}))
            }
            Err((status, why)) => error(status, why),
            Ok(_) if std::mem::take(&mut self.chat.membership.lose_next_change) => (0, Value::Null),
            Ok(data) => ocs(200, data),
        }
    }

    /// Participant `number` of room `at` taken out, or their role changed. An owner stays, so does
    /// the last moderator; a group takes away those who are there only through it, moderators aside.
    fn change_attendee(&mut self, at: usize, method: &str, what: &str, number: i64) -> Result<Value, (u16, &'static str)> {
        let groups = self.chat.membership.groups.clone();
        let room = self.chat.rooms.get_mut(at).ok_or((404, "room"))?;
        room.number_all();
        let i = room.attendees.iter().position(|a| a.0 == number).ok_or((404, "participant"))?;
        let role = room.attendees[i].1;
        let last = matches!(role, 1 | 2) && room.attendees.iter().filter(|a| matches!(a.1, 1 | 2)).count() == 1;
        match (method, what) {
            _ if last && method == "DELETE" => return Err((400, "last-moderator")),
            _ if role == 1 => return Err((403, "owner")),
            ("DELETE", "attendees") => {
                let (kind, id, _) = room.members[i].clone();
                room.drop_at(i);
                let of = |g: &str| groups.iter().find(|(id, _)| id == g).map(|g| g.1.as_slice()).unwrap_or_default();
                if matches!(kind.as_str(), "groups" | "circles") {
                    for (gone, _) in of(&id) {
                        let elsewhere =
                            room.members.iter().any(|(k, g, _)| matches!(k.as_str(), "groups" | "circles") && of(g).iter().any(|p| p.0 == *gone));
                        let place = room.members.iter().position(|(k, i, _)| k == "users" && i == gone);
                        if let Some(p) = place.filter(|p| !elsewhere && room.attendees[*p].1 == 3) {
                            room.drop_at(p);
                        }
                    }
                }
            }
            ("POST", "moderators") if role == 3 => room.attendees[i].1 = 2,
            ("POST", "moderators") if role == 4 => room.attendees[i].1 = 6,
            ("DELETE", "moderators") if role == 2 => room.attendees[i].1 = 3,
            ("DELETE", "moderators") if role == 6 => room.attendees[i].1 = 4,
            _ => return Err((400, "participant-type")),
        }
        Ok(json!([]))
    }
}

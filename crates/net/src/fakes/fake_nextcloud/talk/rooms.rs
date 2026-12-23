// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the user does to a room of Talk's chat: favorite, notifications, calls, archive, mute
//! (Talk 26, development branch only), unread, rename, description, clearing the history,
//! leaving, deleting. Each is a feature (capability) the server may lack (404, and no field in
//! the list), and a room can be set to refuse every write with a status. The answers and
//! refusals follow what Talk 25's controllers say (`RoomController`, `ChatController`).

use super::*;

/// A description is at most this long in characters, a name too (Talk's limits).
const MAX_NAME: usize = 255;
const MAX_DESCRIPTION: usize = 2000;

/// An answer `{"error": what}` with this status, as Talk gives a refusal.
pub(super) fn error(status: u16, what: &str) -> (u16, Value) {
    ocs(status, json!({ "error": what }))
}

impl ChatRoom {
    /// The user can change the room's name and description, delete it and clear its history
    /// (owner, moderator, guest moderator).
    pub(in super::super) fn moderated(&self) -> bool {
        matches!(self.participant_type, 1 | 2 | 6)
    }
}

impl Data {
    /// Whether this write is one of the room settings, `path` the whole path.
    pub(super) fn is_room_write(method: &str, path: &str) -> bool {
        let Some(rest) = path.strip_prefix(&format!("{SPREED}v4/room/")) else { return false };
        match rest.split('/').collect::<Vec<_>>().as_slice() {
            [token, "favorite" | "archive" | "mute"] => !token.is_empty() && matches!(method, "POST" | "DELETE"),
            [token, "notify" | "notify-calls"] => !token.is_empty() && method == "POST",
            [token, "description"] => !token.is_empty() && method == "PUT",
            [token, "participants", "self"] => !token.is_empty() && method == "DELETE",
            _ => false,
        }
    }

    /// `PUT` or `DELETE …/room/<token>` of a room of the chat (the appointment conversations have the same routes).
    pub(in super::super) fn is_chat_room_write(&self, method: &str, path: &str) -> bool {
        let Some(token) = path.strip_prefix(&format!("{SPREED}v4/room/")) else { return false };
        matches!(method, "PUT" | "DELETE") && self.chat.rooms.iter().any(|r| r.token == token)
    }

    pub(super) fn lacks(&self, feature: &str) -> bool {
        self.chat.features_off.contains(&feature) || (feature == "mute-conversations" && !self.chat.mute)
    }

    pub(super) fn now_seconds(&self) -> i64 {
        if self.chat.now > 0 {
            return self.chat.now;
        }
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
    }

    /// A write to room `token`, `rest` the path after its token.
    pub(super) fn room_write(&mut self, method: &str, token: &str, rest: &[&str], sent: &[(String, String)]) -> (u16, Value) {
        let Some(at) = self.chat.rooms.iter().position(|r| r.token == token && !r.gone) else { return ocs(404, json!({})) };
        let feature = match (method, rest) {
            ("POST" | "DELETE", ["favorite"]) => "favorites",
            ("POST", ["notify"]) => "notification-levels",
            ("POST", ["notify-calls"]) => "notification-calls",
            ("POST" | "DELETE", ["archive"]) => "archived-conversations-v2",
            ("POST" | "DELETE", ["mute"]) => "mute-conversations",
            ("PUT", ["description"]) => "room-description",
            ("PUT", []) | ("DELETE", [] | ["participants", "self"]) => "",
            _ => return ocs(405, json!({})),
        };
        if !feature.is_empty() && self.lacks(feature) {
            return ocs(404, json!({}));
        }
        if let Some(status) = self.chat.rooms.get(at).and_then(|r| r.refuse) {
            return error(status, "refused");
        }
        let now = self.now_seconds();
        let off = self.chat.absent();
        let Some(room) = self.chat.rooms.get_mut(at) else { return ocs(404, json!({})) };
        let number = field(sent, "level").and_then(|n| n.parse::<i64>().ok());
        match (method, rest) {
            (m, ["favorite"]) => room.favorite = m == "POST",
            (m, ["archive"]) => room.archived = m == "POST",
            ("POST", ["notify"]) => match number {
                Some(n @ 1..=3) => room.level = n as u8,
                _ => return error(400, "level"),
            },
            ("POST", ["notify-calls"]) => match number {
                Some(n @ 0..=1) => room.calls = n == 1,
                _ => return error(400, "level"),
            },
            ("POST", ["mute"]) => match field(sent, "muteUntil").and_then(|n| n.parse::<i64>().ok()) {
                Some(until) if until > now => room.muted_until = until,
                _ => return error(400, "mute-until"),
            },
            ("DELETE", ["mute"]) => room.muted_until = 0,
            ("PUT", ["description"]) => {
                let text = field(sent, "description").unwrap_or_default().trim().to_string();
                if !room.moderated() {
                    return ocs(403, json!({}));
                }
                if text.chars().count() > MAX_DESCRIPTION {
                    return error(400, "value");
                }
                if room.kind == 1 {
                    return error(400, "type");
                }
                room.description = text;
            }
            ("PUT", []) => {
                let name = field(sent, "roomName").unwrap_or_default().trim().to_string();
                if !room.moderated() {
                    return ocs(403, json!({}));
                }
                if room.kind == 1 {
                    return error(400, "type");
                }
                if name.is_empty() || name.chars().count() > MAX_NAME {
                    return error(400, "value");
                }
                room.name = name;
            }
            ("DELETE", ["participants", "self"]) => {
                if !room.can_leave {
                    return error(400, "announcement");
                }
                room.gone = true;
                return ocs(200, Value::Null);
            }
            ("DELETE", []) => {
                if !room.moderated() {
                    return ocs(403, json!({}));
                }
                if !room.can_delete {
                    return if room.kind == 1 { ocs(400, Value::Null) } else { error(403, "preserved") };
                }
                room.gone = true;
                return ocs(200, Value::Null);
            }
            _ => return ocs(405, json!({})),
        }
        ocs(200, room.json(None, &off))
    }

    /// Whether this is `POST …/room` for a conversation of two or a group's, which are Talk's chat
    /// (the public conversations of that route belong to the appointments).
    pub(in super::super) fn is_chat_room_made(method: &str, path: &str, body: &[u8]) -> bool {
        method == "POST" && path == format!("{SPREED}v4/room") && (members::is_group(body) || field(&params("", body), "roomType") == Some("1"))
    }

    /// `POST …/room` with `roomType=1` and `invite`: the conversation of two with that user, 201
    /// when it is made and 200 with the same token when it was there (`createOneToOneRoom`).
    pub(super) fn one_to_one(&mut self, sent: &[(String, String)]) -> (u16, Value) {
        let who = field(sent, "invite").unwrap_or_default().to_string();
        if who.is_empty() || who.contains('/') {
            return error(404, "invite");
        }
        if who == LOGIN {
            return error(403, "invite");
        }
        let off = self.chat.absent();
        if let Some(room) = self.chat.rooms.iter().find(|r| r.kind == 1 && r.peer == who && !r.gone) {
            return ocs(200, room.json(None, &off));
        }
        self.chat.rooms_made += 1;
        let mut room = ChatRoom::new(&format!("dm{:06}", self.chat.rooms_made), &who, 1);
        room.peer = who;
        let json = room.json(None, &off);
        self.chat.rooms.push(room);
        ocs(201, json)
    }

    /// `DELETE …/chat/<token>`: the comments go, the room gets a system message that says so.
    pub(super) fn clear_history(&mut self, at: usize) -> (u16, Value) {
        if self.lacks("clear-history") {
            return ocs(404, json!({}));
        }
        let next = self.chat.next_message + 1;
        let Some(room) = self.chat.rooms.get_mut(at) else { return ocs(404, json!({})) };
        if let Some(status) = room.refuse {
            return error(status, "refused");
        }
        if !room.moderated() || room.kind == 1 {
            return ocs(403, Value::Null);
        }
        self.chat.next_message = next;
        let mut said = Message::said(next, LOGIN, "");
        said.system = "history_cleared".into();
        let json = said.json(&room.token);
        room.messages = vec![said];
        room.threads.clear();
        ocs(200, json)
    }

    /// `DELETE …/chat/<token>/read`: the marker goes back to before the last message.
    pub(super) fn mark_unread(&mut self, at: usize) -> (u16, Value) {
        if self.lacks("chat-unread") {
            return ocs(404, json!({}));
        }
        let off = self.chat.absent();
        let Some(room) = self.chat.rooms.get_mut(at) else { return ocs(404, json!({})) };
        if let Some(status) = room.refuse {
            return error(status, "refused");
        }
        let mut ids: Vec<(i64, bool)> = room.messages.iter().map(|m| (m.id, m.system.is_empty())).collect();
        ids.sort_unstable();
        let last = ids.pop();
        // The last comment before the newest message, else any message before it, else -1.
        let before = ids.iter().rev().find(|(_, comment)| *comment).or(ids.last()).map(|(id, _)| *id);
        room.last_read = if last.is_some() { before.unwrap_or(-1) } else { -1 };
        ocs(200, room.json(None, &off))
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_model::job::Secret;

    use super::*;
    use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, LOGIN, Message, Server};
    use quatrelle_model::NextcloudError;

    use crate::protocols::nextcloud::{Nextcloud, ocs_data};

    const API: &str = "apps/spreed/api/";
    const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

    fn serving(chat: Chat) -> Server {
        fake_nextcloud::serve(Data { chat: Chat { caps: true, ..chat }, ..Data::default() })
    }

    fn signed_in(server: &Server) -> Nextcloud {
        Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
    }

    fn room() -> ChatRoom {
        ChatRoom {
            participant_type: 2,
            can_delete: true,
            messages: (1..=3).map(|i| Message::said(i, "bob", &format!("m{i}"))).collect(),
            ..ChatRoom::new("abc123", "Budget", 2)
        }
    }

    fn call(n: &Nextcloud, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<Value, NextcloudError> {
        n.ocs(method, &format!("{API}{path}"), fields, WAIT).and_then(|a| ocs_data(&a.body))
    }

    fn listed(n: &Nextcloud) -> Value {
        let rooms = call(n, "GET", "v4/room", &[]).unwrap();
        rooms.as_array().and_then(|a| a.iter().find(|r| r["token"] == "abc123")).cloned().unwrap_or(Value::Null)
    }

    fn refused(r: Result<Value, NextcloudError>) -> u16 {
        match r {
            Err(NextcloudError::Refused { status, .. }) => status,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn the_fake_keeps_each_setting() {
        let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
        let n = signed_in(&server);
        let one = listed(&n);
        assert_eq!((one["isFavorite"].clone(), one["isArchived"].clone(), one["notificationLevel"].clone()), (json!(false), json!(false), json!(1)));
        call(&n, "POST", "v4/room/abc123/favorite", &[]).unwrap();
        call(&n, "POST", "v4/room/abc123/archive", &[]).unwrap();
        call(&n, "POST", "v4/room/abc123/notify", &[("level", "2")]).unwrap();
        call(&n, "POST", "v4/room/abc123/notify-calls", &[("level", "0")]).unwrap();
        call(&n, "PUT", "v4/room/abc123", &[("roomName", "  Budget 2027 ")]).unwrap();
        call(&n, "PUT", "v4/room/abc123/description", &[("description", "Numbers")]).unwrap();
        let one = listed(&n);
        assert_eq!(one["isFavorite"], true);
        assert_eq!(one["isArchived"], true);
        assert_eq!(one["notificationLevel"], 2);
        assert_eq!(one["notificationCalls"], 0);
        assert_eq!(one["name"], "Budget 2027");
        assert_eq!(one["description"], "Numbers");
        assert_eq!(
            (one["canLeaveConversation"].clone(), one["canDeleteConversation"].clone(), one["participantType"].clone()),
            (json!(true), json!(true), json!(2))
        );
        // Undone, the room says so; the answer to a write is the room.
        let back = call(&n, "DELETE", "v4/room/abc123/favorite", &[]).unwrap();
        assert_eq!(back["isFavorite"], false);
        call(&n, "DELETE", "v4/room/abc123/archive", &[]).unwrap();
        assert_eq!(listed(&n)["isArchived"], false);
        // A level or a description Talk doesn't take is a 400.
        assert_eq!(refused(call(&n, "POST", "v4/room/abc123/notify", &[("level", "0")])), 400);
        assert_eq!(refused(call(&n, "POST", "v4/room/abc123/notify-calls", &[("level", "2")])), 400);
        assert_eq!(refused(call(&n, "PUT", "v4/room/abc123", &[("roomName", "   ")])), 400);
        assert_eq!(refused(call(&n, "PUT", "v4/room/abc123", &[("roomName", &"x".repeat(256))])), 400);
        assert_eq!(refused(call(&n, "PUT", "v4/room/abc123/description", &[("description", &"x".repeat(2001))])), 400);
        // Unread: the marker goes back to the message before the last.
        call(&n, "POST", "v1/chat/abc123/read", &[("lastReadMessage", "3")]).unwrap();
        assert_eq!(listed(&n)["unreadMessages"], 0);
        call(&n, "DELETE", "v1/chat/abc123/read", &[]).unwrap();
        let one = listed(&n);
        assert_eq!((one["lastReadMessage"].clone(), one["unreadMessages"].clone()), (json!(2), json!(1)));
        // The sourdine is Talk 26's: without it the route is a 404, with it a past time is a 400.
        assert_eq!(refused(call(&n, "POST", "v4/room/abc123/mute", &[("muteUntil", "4102444800")])), 404);
        assert!(one.get("muteUntil").is_none());
        let server = serving(Chat { rooms: vec![room()], mute: true, now: 1_000, ..Chat::default() });
        let n = signed_in(&server);
        call(&n, "POST", "v4/room/abc123/mute", &[("muteUntil", "5000")]).unwrap();
        assert_eq!(listed(&n)["muteUntil"], 5000);
        assert_eq!(refused(call(&n, "POST", "v4/room/abc123/mute", &[("muteUntil", "900")])), 400);
        call(&n, "DELETE", "v4/room/abc123/mute", &[]).unwrap();
        assert_eq!(listed(&n)["muteUntil"], 0);
        assert!(server.data.lock().unwrap().chat.writes().contains(&("POST".into(), "v4/room/abc123/mute".into())));
    }

    #[test]
    fn the_fake_refuses_with_the_code_asked() {
        for code in [400, 403, 404] {
            let server = serving(Chat { rooms: vec![ChatRoom { refuse: Some(code), ..room() }], ..Chat::default() });
            let n = signed_in(&server);
            assert_eq!(refused(call(&n, "POST", "v4/room/abc123/favorite", &[])), code);
            assert_eq!(
                refused(call(&n, "PUT", "v4/room", &[("roomName", "x")]).or_else(|_| call(&n, "PUT", "v4/room/abc123", &[("roomName", "x")]))),
                code
            );
            assert_eq!(refused(call(&n, "DELETE", "v1/chat/abc123", &[])), code);
            assert_eq!(refused(call(&n, "DELETE", "v1/chat/abc123/read", &[])), code);
            assert_eq!(refused(call(&n, "DELETE", "v4/room/abc123/participants/self", &[])), code);
            assert_eq!(refused(call(&n, "DELETE", "v4/room/abc123", &[])), code);
            // Nothing changed, and every try was written down.
            assert!(!listed(&n)["isFavorite"].as_bool().unwrap_or(true));
            assert_eq!(server.data.lock().unwrap().chat.writes().len(), 6);
        }
        // The rights are checked as Talk does: a user can't rename, delete or clear.
        let server = serving(Chat { rooms: vec![ChatRoom { participant_type: 3, can_delete: false, ..room() }], ..Chat::default() });
        let n = signed_in(&server);
        assert_eq!(refused(call(&n, "PUT", "v4/room/abc123", &[("roomName", "x")])), 403);
        assert_eq!(refused(call(&n, "DELETE", "v4/room/abc123", &[])), 403);
        assert_eq!(refused(call(&n, "DELETE", "v1/chat/abc123", &[])), 403);
        // A room that can't be left is a 400.
        let server = serving(Chat { rooms: vec![ChatRoom { can_leave: false, ..room() }], ..Chat::default() });
        assert_eq!(refused(call(&signed_in(&server), "DELETE", "v4/room/abc123/participants/self", &[])), 400);
    }

    #[test]
    fn the_fake_without_a_feature_answers_404_and_hides_it() {
        let cases: [(&str, &str, &str, &str); 7] = [
            ("favorites", "POST", "v4/room/abc123/favorite", "isFavorite"),
            ("notification-calls", "POST", "v4/room/abc123/notify-calls", "notificationCalls"),
            ("archived-conversations-v2", "POST", "v4/room/abc123/archive", "isArchived"),
            ("room-description", "PUT", "v4/room/abc123/description", "description"),
            ("notification-levels", "POST", "v4/room/abc123/notify", ""),
            ("chat-unread", "DELETE", "v1/chat/abc123/read", ""),
            ("clear-history", "DELETE", "v1/chat/abc123", ""),
        ];
        for (feature, method, path, shown) in cases {
            let server = serving(Chat { rooms: vec![room()], features_off: vec![feature], ..Chat::default() });
            let n = signed_in(&server);
            assert_eq!(refused(call(&n, method, path, &[("level", "1"), ("description", "x")])), 404, "{feature}");
            if !shown.is_empty() {
                assert!(listed(&n).get(shown).is_none(), "{feature} still written as {shown}");
            }
            // The capabilities don't name it either, and the others stay.
            let caps = n.ocs("GET", "cloud/capabilities", &[], WAIT).and_then(|a| ocs_data(&a.body)).unwrap_or_default();
            let features = caps["capabilities"]["spreed"]["features"].to_string();
            assert!(!features.contains(&format!("\"{feature}\"")), "{feature}");
            assert!(features.contains("favorites") || feature == "favorites");
        }
    }

    #[test]
    fn leaving_and_deleting_remove_the_room() {
        for (method, path) in [("DELETE", "v4/room/abc123/participants/self"), ("DELETE", "v4/room/abc123")] {
            let server = serving(Chat { rooms: vec![room(), ChatRoom::new("def456", "Other", 2)], ..Chat::default() });
            let n = signed_in(&server);
            assert_eq!(call(&n, method, path, &[]).unwrap(), Value::Null);
            let tokens: Vec<Value> =
                call(&n, "GET", "v4/room", &[]).unwrap().as_array().cloned().unwrap_or_default().iter().map(|r| r["token"].clone()).collect();
            assert_eq!(tokens, vec![json!("def456")], "{path}");
            assert_eq!(refused(call(&n, "GET", "v4/room/abc123", &[])), 404);
            assert_eq!(refused(call(&n, "POST", "v4/room/abc123/favorite", &[])), 404);
        }
        // A conversation of two can't be deleted unless the server lets it (400), a kept one is a 403.
        let two = ChatRoom { kind: 1, ..room() };
        let n_server = serving(Chat { rooms: vec![two], ..Chat::default() });
        let n = signed_in(&n_server);
        assert_eq!(refused(call(&n, "PUT", "v4/room/abc123", &[("roomName", "x")])), 400);
        let kept = serving(Chat { rooms: vec![ChatRoom { can_delete: false, ..room() }], ..Chat::default() });
        assert_eq!(refused(call(&signed_in(&kept), "DELETE", "v4/room/abc123", &[])), 403);
    }

    #[test]
    fn clearing_the_history_empties_the_messages() {
        let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
        let n = signed_in(&server);
        let said = call(&n, "DELETE", "v1/chat/abc123", &[]).unwrap();
        assert_eq!(said["systemMessage"], "history_cleared");
        let history = call(&n, "GET", "v1/chat/abc123", &[("lookIntoFuture", "0"), ("limit", "100")]).unwrap();
        let comments: Vec<&Value> = history.as_array().into_iter().flatten().filter(|m| m["messageType"] == "comment").collect();
        assert!(comments.is_empty(), "{history}");
        assert_eq!(history.as_array().map(Vec::len), Some(1));
        assert_eq!(listed(&n)["lastMessage"]["systemMessage"], "history_cleared");
        // The room stays, and a send still works.
        call(&n, "POST", "v1/chat/abc123", &[("message", "after")]).unwrap();
    }
}

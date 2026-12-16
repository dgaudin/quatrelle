// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Pinned messages and reminders of Talk's chat, as Talk 25's `ChatController` has them: pinning
//! needs a moderator, the pinned are listed by the shared-objects route (`objectType=pinned`),
//! a reminder replaces the one for the same message, is never limited, and when due it is a
//! notification of the kind `reminder`.

use super::rooms::error;
use super::*;

/// The `pinnedAt` of the first pinned message; the next ones are a second later each.
const PINNED_AT: i64 = 1_793_600_000;
/// The most a list of the pinned gives (`limit`, 1 to 200).
const MOST: usize = 200;

impl Data {
    /// The reminder of message `message` of room `token` is due: the server forgets it and, when
    /// the message is still there, tells the user with a notification of the kind `reminder`
    /// dated at the time it was set for (Talk 25's `ReminderService`). No reminder, nothing.
    pub(crate) fn remind_now(&mut self, token: &str, message: i64) {
        let Some(room) = self.chat.rooms.iter_mut().find(|r| r.token == token) else { return };
        let Some(due) = room.reminders.iter().find(|(id, _)| *id == message).map(|r| r.1) else { return };
        room.reminders.retain(|(id, _)| *id != message);
        let Some(actor) = room.messages.iter().find(|m| m.id == message).map(|m| m.actor_id.clone()) else { return };
        let note = FakeNote { room_name: room.name.clone(), ..FakeNote::reminder(token, message, &actor, due) };
        self.notes.add(note);
    }

    /// A room's message `id` as the pinned list gives it, with who pinned it and when.
    fn pinned_json(room: &ChatRoom, at: usize, id: i64) -> Option<Value> {
        let mut json = room.messages.iter().find(|m| m.id == id)?.json(&room.token);
        let n = i64::try_from(at).unwrap_or(0);
        json["metaData"] = json!({
            "pinnedActorType": "users", "pinnedActorId": LOGIN, "pinnedActorDisplayName": LOGIN, "pinnedAt": PINNED_AT + n,
        });
        Some(json)
    }

    /// `POST` or `DELETE …/chat/<token>/<id>/pin`: a moderator pins or unpins a comment; the
    /// answer is the system message that says so (not kept: it is not a message of the room here).
    pub(super) fn pin_call(&mut self, at: usize, method: &str, id: &str, sent: &[(String, String)]) -> (u16, Value) {
        if self.lacks("pinned-messages") {
            return ocs(404, json!({}));
        }
        let now = self.now_seconds();
        let Some(room) = self.chat.rooms.get_mut(at) else { return ocs(404, json!({})) };
        if let Some(status) = room.refuse {
            return error(status, "refused");
        }
        if !room.moderated() {
            return ocs(403, json!({}));
        }
        let Some(message) = id.parse::<i64>().ok().and_then(|id| room.messages.iter().find(|m| m.id == id)) else {
            return error(404, "message");
        };
        let (id, system) = (message.id, !message.system.is_empty());
        if method == "POST" {
            if system {
                return error(400, "message");
            }
            let until = field(sent, "pinUntil").and_then(|n| n.parse::<i64>().ok()).unwrap_or(0);
            if until != 0 && until < now {
                return error(400, "until");
            }
            room.pinned.retain(|p| *p != id);
            room.pinned.push(id);
        } else {
            room.pinned.retain(|p| *p != id);
        }
        let mut said = Message::said(id, LOGIN, "");
        said.system = if method == "POST" { "message_pinned" } else { "message_unpinned" }.into();
        ocs(200, said.json(&room.token))
    }

    /// `DELETE …/chat/<token>/<id>/pin/self`: the user hides a pinned message for themself (it
    /// stays pinned for the others), which this fake takes as nothing to change.
    pub(super) fn hide_pin(&mut self, at: usize, id: &str) -> (u16, Value) {
        if self.lacks("pinned-messages") {
            return ocs(404, json!({}));
        }
        let Some(room) = self.chat.rooms.get(at) else { return ocs(404, json!({})) };
        match id.parse::<i64>() {
            Ok(id) if room.messages.iter().any(|m| m.id == id) => ocs(200, Value::Null),
            _ => error(404, "message"),
        }
    }

    /// `GET …/chat/<token>/share?objectType=pinned`: the pinned messages as an object by id, the
    /// newest pinned first by `pinnedAt`; any other kind of object is none here.
    pub(super) fn shared(&mut self, at: usize, sent: &[(String, String)]) -> (u16, Value) {
        let Some(room) = self.chat.rooms.get(at) else { return ocs(404, json!({})) };
        if room.lobby {
            return ocs(412, json!({}));
        }
        if field(sent, "objectType") != Some("pinned") {
            return ocs(200, json!({}));
        }
        if self.lacks("pinned-messages") {
            return ocs(404, json!({}));
        }
        let limit = field(sent, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(100).clamp(1, MOST);
        let known = field(sent, "lastKnownMessageId").and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
        let found: serde_json::Map<String, Value> = room
            .pinned
            .iter()
            .enumerate()
            .rev()
            .skip(known)
            .take(limit)
            .filter_map(|(at, id)| Data::pinned_json(room, at, *id).map(|m| (id.to_string(), m)))
            .collect();
        ocs(200, Value::Object(found))
    }

    /// `POST`, `GET` or `DELETE …/chat/<token>/<id>/reminder`.
    pub(super) fn reminder_call(&mut self, at: usize, method: &str, id: &str, sent: &[(String, String)]) -> (u16, Value) {
        if self.lacks("remind-me-later") {
            return ocs(404, json!({}));
        }
        let Some(room) = self.chat.rooms.get_mut(at) else { return ocs(404, json!({})) };
        if let Some(status) = room.refuse {
            return error(status, "refused");
        }
        let Some(id) = id.parse::<i64>().ok().filter(|id| room.messages.iter().any(|m| m.id == *id)) else {
            return error(404, "message");
        };
        let token = room.token.clone();
        let json = |due: i64| json!({"userId": LOGIN, "token": token, "messageId": id, "timestamp": due});
        let found = room.reminders.iter().position(|(m, _)| *m == id);
        match (method, found) {
            ("POST", _) => {
                let Some(due) = field(sent, "timestamp").and_then(|n| n.parse::<i64>().ok()) else { return error(400, "timestamp") };
                match found.and_then(|i| room.reminders.get_mut(i)) {
                    Some(one) => one.1 = due,
                    None => room.reminders.push((id, due)),
                }
                ocs(201, json(due))
            }
            ("GET", Some(i)) => ocs(200, json(room.reminders.get(i).map_or(0, |r| r.1))),
            ("GET", None) => error(404, "reminder"),
            // A reminder set goes; one already due takes its notification along.
            (_, Some(_)) => {
                room.reminders.retain(|(m, _)| *m != id);
                ocs(200, json!([]))
            }
            _ => {
                self.notes
                    .remove_where(|n| n.object_type == "reminder" && n.object_id.split('/').next() == Some(token.as_str()) && n.message_id == id);
                ocs(200, json!([]))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_model::job::Secret;

    use super::*;
    use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, LOGIN, Message, Server};
    use crate::protocols::nextcloud::{Nextcloud, ocs_data};
    use quatrelle_model::NextcloudError;

    const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

    fn serving(rooms: Vec<ChatRoom>) -> Server {
        fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms, ..Chat::default() }, ..Data::default() })
    }

    fn signed_in(server: &Server) -> Nextcloud {
        Nextcloud::on(&server.base).with_app_password(LOGIN, Secret(APP_PASSWORD.into()))
    }

    fn room(participant_type: u8) -> ChatRoom {
        let mut system = Message::said(4, "bob", "joined");
        system.system = "user_added".into();
        ChatRoom {
            participant_type,
            messages: vec![Message::said(1, "bob", "m1"), Message::said(2, "bob", "m2"), Message::said(3, "bob", "m3"), system],
            ..ChatRoom::new("abc123", "Budget", 2)
        }
    }

    fn call(n: &Nextcloud, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<Value, NextcloudError> {
        n.ocs(method, &format!("apps/{path}"), fields, WAIT).and_then(|a| ocs_data(&a.body))
    }

    fn talk(n: &Nextcloud, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<Value, NextcloudError> {
        call(n, method, &format!("spreed/api/{path}"), fields)
    }

    fn status(r: Result<Value, NextcloudError>) -> u16 {
        match r {
            Err(NextcloudError::Refused { status, .. }) => status,
            Ok(_) => 200,
            Err(_) => 0,
        }
    }

    fn pinned_ids(n: &Nextcloud) -> Vec<i64> {
        let list = talk(n, "GET", "v1/chat/abc123/share", &[("objectType", "pinned")]).unwrap();
        let mut found: Vec<(i64, i64)> = list
            .as_object()
            .map(|o| o.values().map(|m| (m["metaData"]["pinnedAt"].as_i64().unwrap_or(0), m["id"].as_i64().unwrap_or(0))).collect())
            .unwrap_or_default();
        found.sort_unstable_by(|a, b| b.cmp(a));
        found.into_iter().map(|(_, id)| id).collect()
    }

    #[test]
    fn the_fake_pins_lists_and_unpins() {
        let server = serving(vec![room(2)]);
        let n = signed_in(&server);
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/2/pin", &[])), 200);
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/3/pin", &[])), 200);
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/3/pin", &[])), 200, "pinning twice keeps one");
        assert_eq!(pinned_ids(&n), vec![3, 2], "the newest first, each once");
        let rooms = talk(&n, "GET", "v4/room", &[]).unwrap();
        assert_eq!(rooms[0]["lastPinnedId"], 3);
        assert_eq!(status(talk(&n, "DELETE", "v1/chat/abc123/3/pin", &[])), 200);
        assert_eq!(pinned_ids(&n), vec![2]);
        assert_eq!(talk(&n, "GET", "v4/room", &[]).unwrap()[0]["lastPinnedId"], 2);
        // The refusals Talk gives.
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/99/pin", &[])), 404);
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/4/pin", &[])), 400, "a system message");
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/1/pin", &[("pinUntil", "5")])), 400, "a time in the past");
        assert_eq!(status(talk(&n, "DELETE", "v1/chat/abc123/99/pin", &[])), 404);
        // A participant who isn't a moderator may list, not pin; hiding is theirs.
        let plain = serving(vec![ChatRoom { pinned: vec![2], ..room(3) }]);
        let m = signed_in(&plain);
        assert_eq!(status(talk(&m, "POST", "v1/chat/abc123/1/pin", &[])), 403);
        assert_eq!(status(talk(&m, "DELETE", "v1/chat/abc123/2/pin", &[])), 403);
        assert_eq!(pinned_ids(&m), vec![2]);
        assert_eq!(status(talk(&m, "DELETE", "v1/chat/abc123/2/pin/self", &[])), 200);
        // The server without the feature.
        let off = fake_nextcloud::serve(Data {
            chat: Chat { caps: true, rooms: vec![room(2)], features_off: vec!["pinned-messages"], ..Chat::default() },
            ..Data::default()
        });
        assert_eq!(status(talk(&signed_in(&off), "POST", "v1/chat/abc123/1/pin", &[])), 404);
    }

    fn notes(n: &Nextcloud) -> Vec<Value> {
        call(n, "GET", "notifications/api/v2/notifications", &[]).unwrap().as_array().cloned().unwrap_or_default()
    }

    #[test]
    fn the_fake_keeps_and_removes_a_reminder_then_notifies() {
        let server = serving(vec![room(3)]);
        let n = signed_in(&server);
        let made = talk(&n, "POST", "v1/chat/abc123/2/reminder", &[("timestamp", "1793600000")]).unwrap();
        assert_eq!((made["messageId"].as_i64(), made["token"].as_str(), made["timestamp"].as_i64()), (Some(2), Some("abc123"), Some(1_793_600_000)));
        // A second one for the same message replaces the first; there is no 429 to meet.
        for _ in 0..70 {
            assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/2/reminder", &[("timestamp", "1793700000")])), 200);
        }
        assert_eq!(talk(&n, "GET", "v1/chat/abc123/2/reminder", &[]).unwrap()["timestamp"], 1_793_700_000);
        assert_eq!(status(talk(&n, "POST", "v1/chat/abc123/99/reminder", &[("timestamp", "1793700000")])), 404);
        assert_eq!(status(talk(&n, "GET", "v1/chat/abc123/3/reminder", &[])), 404, "none for this message");
        // Due: a notification of the kind Talk makes.
        server.data.lock().unwrap().remind_now("abc123", 2);
        let list = notes(&n);
        assert_eq!(list.len(), 1);
        assert_eq!(
            (list[0]["object_type"].as_str(), list[0]["object_id"].as_str(), list[0]["subject"].as_str()),
            (Some("reminder"), Some("abc123/2"), Some("reminder"))
        );
        // Dated at the time it was set for; the message is said in the object only.
        assert_eq!(list[0]["datetime"], "2026-11-03T10:00:00+00:00");
        assert!(list[0]["subjectRichParameters"].get("message").is_none());
        // Due again: none is set any more, nothing more is said.
        server.data.lock().unwrap().remind_now("abc123", 2);
        assert_eq!(notes(&n).len(), 1);
        // Removing it takes the reminder and the notification; removing again is not an error.
        assert_eq!(status(talk(&n, "DELETE", "v1/chat/abc123/2/reminder", &[])), 200);
        assert_eq!(status(talk(&n, "DELETE", "v1/chat/abc123/2/reminder", &[])), 200);
        assert_eq!(status(talk(&n, "GET", "v1/chat/abc123/2/reminder", &[])), 404);
        assert!(notes(&n).is_empty());
        assert_eq!(status(talk(&n, "DELETE", "v1/chat/abc123/99/reminder", &[])), 404);
    }

    #[test]
    fn a_one_to_one_is_made_once_and_found_after() {
        let server = serving(Vec::new());
        let n = signed_in(&server);
        let first = talk(&n, "POST", "v4/room", &[("roomType", "1"), ("invite", "bob")]).unwrap();
        let again = talk(&n, "POST", "v4/room", &[("roomType", "1"), ("invite", "bob")]).unwrap();
        assert_eq!(first["token"], again["token"]);
        assert_eq!(first["type"], 1);
        assert_eq!(server.data.lock().unwrap().chat.rooms_made, 1);
        assert_eq!(server.data.lock().unwrap().chat.rooms.len(), 1);
        let listed = talk(&n, "GET", "v4/room", &[]).unwrap();
        assert_eq!(listed.as_array().map(Vec::len), Some(1));
        assert_eq!(status(talk(&n, "POST", "v4/room", &[("roomType", "1"), ("invite", LOGIN)])), 403, "oneself");
        assert_eq!(status(talk(&n, "POST", "v4/room", &[("roomType", "1")])), 404, "nobody");
        let other = talk(&n, "POST", "v4/room", &[("roomType", "1"), ("invite", "carol")]).unwrap();
        assert_ne!(other["token"], first["token"]);
        assert_eq!(server.data.lock().unwrap().chat.rooms_made, 2);
    }
}

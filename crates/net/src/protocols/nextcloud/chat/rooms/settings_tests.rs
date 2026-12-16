// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of what a room says of the user's settings (favourite, archive, notifications, rights,
//! description), of the capabilities Talk announces for them, and of the calls that change them:
//! each reaches its route, one the server lacks sends nothing, a bad token or id sends nothing,
//! and a refusal becomes an outcome. The fake Nextcloud serves them; hostile answers are by hand.

use quatrelle_model::job::{NextcloudCaps, Secret};
use quatrelle_model::pim::teams::{ChatSetting, MAX_DESCRIPTION, NotifyLevel, Outcome, Removal};
use serde_json::json;

use super::settings::outcome_of;
use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, LOGIN, Server};

fn wire(data: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": data}}).to_string().into_bytes()
}

fn serving(chat: Chat) -> Server {
    fake_nextcloud::serve(Data { chat: Chat { caps: true, ..chat }, ..Data::default() })
}

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret(APP_PASSWORD.into()))
}

fn room() -> ChatRoom {
    ChatRoom { participant_type: 2, can_leave: true, can_delete: true, ..ChatRoom::new("abc123", "Budget", 2) }
}

fn writes(server: &Server) -> Vec<(String, String)> {
    server.data.lock().unwrap().chat.writes()
}

fn everything() -> NextcloudCaps {
    NextcloudCaps {
        talk: true,
        chat_read_last: true,
        favorites: true,
        notification_levels: true,
        notification_calls: true,
        archived: true,
        chat_unread: true,
        room_description: true,
        clear_history: true,
        remind_me_later: true,
        pinned_messages: true,
        mute: true,
        private_reply: true,
        ..NextcloudCaps::default()
    }
}

#[test]
fn a_room_reads_its_new_fields() {
    let given = json!([
        {"token": "abc123", "type": 2, "name": "Team", "isFavorite": true, "isArchived": true, "notificationCalls": 0,
         "participantType": 2, "canLeaveConversation": true, "canDeleteConversation": false, "description": "Plans"},
        {"token": "def456", "type": 1, "name": "bob", "displayName": "Bob", "notificationCalls": 1, "participantType": 3},
        {"token": "ghi789", "type": 2, "name": "Old", "participantType": 9999, "isFavorite": "yes"},
    ]);
    let rooms = rooms_of(&wire(given)).unwrap();
    let by = |t: &str| rooms.iter().find(|r| r.token == t).unwrap();
    let team = by("abc123");
    assert!(team.favorite && team.archived && !team.notify_calls && team.can_leave && !team.can_delete);
    assert_eq!((team.participant_type, team.description.as_str(), team.peer.clone()), (2, "Plans", None));
    // A conversation of two names its other person.
    let duo = by("def456");
    assert!(duo.notify_calls && !duo.favorite && !duo.can_leave);
    assert_eq!((duo.participant_type, duo.peer.as_deref()), (3, Some("bob")));
    // A number out of range or a string is read as none.
    let odd = by("ghi789");
    assert_eq!((odd.participant_type, odd.favorite), (0, false));
}

#[test]
fn a_room_description_loses_controls_and_is_capped() {
    let long = "x".repeat(MAX_DESCRIPTION + 500);
    let given = json!([
        {"token": "abc123", "type": 2, "name": "A", "description": "line\u{7}one\ntwo\u{202E}\u{200B}end"},
        {"token": "def456", "type": 2, "name": "B", "description": long},
        {"token": "ghi789", "type": 1, "name": format!("bob\u{7}{}", "y".repeat(5000))},
    ]);
    let rooms = rooms_of(&wire(given)).unwrap();
    let by = |t: &str| rooms.iter().find(|r| r.token == t).unwrap();
    assert_eq!(by("abc123").description, "lineone\ntwoend");
    assert_eq!(by("def456").description.chars().count(), MAX_DESCRIPTION);
    let peer = by("ghi789").peer.clone().unwrap();
    assert!(peer.chars().count() <= 2_048 && !peer.chars().any(char::is_control));
}

#[test]
fn the_capabilities_read_each_flag() {
    let server = serving(Chat { mute: true, ..Chat::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    for (name, on) in [
        ("favorites", caps.favorites),
        ("notification_levels", caps.notification_levels),
        ("notification_calls", caps.notification_calls),
        ("archived", caps.archived),
        ("chat_unread", caps.chat_unread),
        ("room_description", caps.room_description),
        ("clear_history", caps.clear_history),
        ("remind_me_later", caps.remind_me_later),
        ("pinned_messages", caps.pinned_messages),
        ("mute", caps.mute),
        ("private_reply", caps.private_reply),
    ] {
        assert!(on, "{name}");
    }
    // An older server announces none of them, and each is read alone.
    let off = vec![
        "favorites",
        "notification-levels",
        "notification-calls",
        "archived-conversations-v2",
        "chat-unread",
        "room-description",
        "clear-history",
        "remind-me-later",
        "pinned-messages",
        "private-reply",
    ];
    let server = serving(Chat { features_off: off, ..Chat::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.talk);
    let left = NextcloudCaps { favorites: false, ..everything() };
    assert!(!left.favorites && everything().favorites);
    assert!(
        !(caps.favorites
            || caps.notification_levels
            || caps.notification_calls
            || caps.archived
            || caps.chat_unread
            || caps.room_description
            || caps.clear_history
            || caps.remind_me_later
            || caps.pinned_messages
            || caps.mute
            || caps.private_reply)
    );
    // One alone: the others stay off.
    let all_but = ["notification-levels", "notification-calls", "archived-conversations-v2", "chat-unread", "room-description"];
    let server = serving(Chat { features_off: all_but.to_vec(), ..Chat::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.favorites && caps.clear_history && !caps.notification_levels && !caps.archived && !caps.chat_unread && !caps.room_description);
}

#[test]
fn each_setting_reaches_its_route() {
    let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
    let n = signed_in(&server);
    let caps = everything();
    let set = |s: ChatSetting| n.talk_setting("abc123", &s, 9, &caps).unwrap();
    set(ChatSetting::Read);
    set(ChatSetting::Unread);
    set(ChatSetting::ReadUpTo { message: "2".into(), at: 0 });
    set(ChatSetting::Favorite(true));
    set(ChatSetting::Favorite(false));
    set(ChatSetting::Notify(NotifyLevel::Mentions));
    set(ChatSetting::Calls(false));
    set(ChatSetting::Archived(true));
    set(ChatSetting::Archived(false));
    set(ChatSetting::Name("  Budget 2027 ".into()));
    set(ChatSetting::Description("Numbers".into()));
    n.talk_removal("abc123", Removal::ClearHistory).unwrap();
    let post = |p: &str| ("POST".to_string(), p.to_string());
    let delete = |p: &str| ("DELETE".to_string(), p.to_string());
    assert_eq!(
        writes(&server),
        vec![
            post("v1/chat/abc123/read"),
            delete("v1/chat/abc123/read"),
            post("v1/chat/abc123/read"),
            post("v4/room/abc123/favorite"),
            delete("v4/room/abc123/favorite"),
            post("v4/room/abc123/notify"),
            post("v4/room/abc123/notify-calls"),
            post("v4/room/abc123/archive"),
            delete("v4/room/abc123/archive"),
            ("PUT".into(), "v4/room/abc123".into()),
            ("PUT".into(), "v4/room/abc123/description".into()),
            delete("v1/chat/abc123"),
        ]
    );
    // What was sent is what the room keeps.
    let listed = n.talk_rooms(None, false).unwrap().rooms;
    let r = listed.iter().find(|r| r.token == "abc123").unwrap();
    assert_eq!((r.name.as_str(), r.description.as_str(), r.notification_level, r.notify_calls), ("Budget 2027", "Numbers", 2, false));
    // Leaving and deleting have their own routes.
    n.talk_removal("abc123", Removal::Leave).unwrap();
    assert_eq!(writes(&server).last(), Some(&delete("v4/room/abc123/participants/self")));
    let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
    signed_in(&server).talk_removal("abc123", Removal::Delete).unwrap();
    assert_eq!(writes(&server), vec![("DELETE".to_string(), "v4/room/abc123".to_string())]);
}

#[test]
fn a_read_marker_follows_the_capability_to_read_to_the_last() {
    let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
    let n = signed_in(&server);
    // Without `chat-read-last` the newest message is named; with a marker of nothing, nothing is sent.
    let older = NextcloudCaps { chat_read_last: false, ..everything() };
    n.talk_setting("abc123", &ChatSetting::Read, 7, &older).unwrap();
    assert_eq!(server.data.lock().unwrap().chat.rooms[0].last_read, 7);
    assert!(n.talk_setting("abc123", &ChatSetting::Read, 0, &older).is_err());
    assert_eq!(writes(&server).len(), 1);
    // With it, the server reads to the last by itself: no marker goes.
    n.talk_setting("abc123", &ChatSetting::Read, 3, &everything()).unwrap();
    let calls = server.calls();
    assert!(!calls.last().unwrap().target.contains("lastReadMessage"), "{}", calls.last().unwrap().target);
}

#[test]
fn a_setting_without_its_capability_sends_nothing() {
    let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
    let n = signed_in(&server);
    let none = NextcloudCaps::default();
    for s in [
        ChatSetting::Unread,
        ChatSetting::ReadUpTo { message: "2".into(), at: 0 },
        ChatSetting::Favorite(true),
        ChatSetting::Notify(NotifyLevel::Never),
        ChatSetting::Calls(true),
        ChatSetting::Archived(true),
        ChatSetting::Description("x".into()),
    ] {
        assert!(matches!(n.talk_setting("abc123", &s, 9, &none), Err(NextcloudError::Failed(_))), "{s:?}");
    }
    // The default level can't be written: Talk takes 1 to 3 only.
    assert!(n.talk_setting("abc123", &ChatSetting::Notify(NotifyLevel::Default), 9, &everything()).is_err());
    // A mute, a pin, a reminder and a hiding are not this call's.
    for s in [ChatSetting::MuteUntil(1), ChatSetting::Hidden(true)] {
        assert!(n.talk_setting("abc123", &s, 9, &everything()).is_err(), "{s:?}");
    }
    assert!(writes(&server).is_empty(), "{:?}", writes(&server));
}

#[test]
fn a_bad_token_or_message_id_sends_nothing() {
    let server = serving(Chat { rooms: vec![room()], ..Chat::default() });
    let n = signed_in(&server);
    let caps = everything();
    for token in ["", "../x", "abc 123", "abc/123", "a?b=c"] {
        assert!(n.talk_setting(token, &ChatSetting::Favorite(true), 1, &caps).is_err(), "{token:?}");
        assert!(n.talk_setting(token, &ChatSetting::Read, 1, &caps).is_err(), "{token:?}");
        for what in [Removal::Leave, Removal::Delete, Removal::ClearHistory] {
            assert!(n.talk_removal(token, what).is_err(), "{token:?}");
        }
    }
    for message in ["", "0", "-3", "1/2", "abc", "99999999999999999999", "1&x=2"] {
        let s = ChatSetting::ReadUpTo { message: message.into(), at: 0 };
        assert!(n.talk_setting("abc123", &s, 1, &caps).is_err(), "{message:?}");
    }
    // A name or a description Quatrelle wouldn't write is not sent either.
    assert!(n.talk_setting("abc123", &ChatSetting::Name("a\nb".into()), 1, &caps).is_err());
    assert!(n.talk_setting("abc123", &ChatSetting::Description("x".repeat(MAX_DESCRIPTION + 1)), 1, &caps).is_err());
    assert!(writes(&server).is_empty(), "{:?}", writes(&server));
}

#[test]
fn refusals_map_to_outcomes() {
    let server = serving(Chat { rooms: vec![ChatRoom { refuse: Some(403), ..room() }], ..Chat::default() });
    let n = signed_in(&server);
    let caps = everything();
    let refused = n.talk_setting("abc123", &ChatSetting::Favorite(true), 1, &caps);
    assert_eq!(outcome_of(&refused), Outcome::Refused { code: 403 });
    assert_eq!(outcome_of(&n.talk_removal("abc123", Removal::Delete)), Outcome::Refused { code: 403 });
    // A room that isn't there is gone, by a setting and by a removal.
    let gone = n.talk_setting("zzz999", &ChatSetting::Favorite(true), 1, &caps);
    assert!(matches!(gone, Err(NextcloudError::Gone)), "{gone:?}");
    assert_eq!(outcome_of(&gone), Outcome::Gone);
    assert_eq!(outcome_of(&n.talk_removal("zzz999", Removal::Leave)), Outcome::Gone);
    assert_eq!(outcome_of(&Err(NextcloudError::Refused { status: 404, message: String::new() })), Outcome::Gone);
    assert_eq!(outcome_of(&Ok(())), Outcome::Done);
    assert_eq!(outcome_of(&Err(NextcloudError::Busy { retry_after: Some(3) })), Outcome::Offline);
    assert_eq!(outcome_of(&Err(NextcloudError::Failed("x".into()))), Outcome::Refused { code: 0 });
    // A server that answers nothing: nothing was done.
    let down = Nextcloud::on("http://127.0.0.1:1").with_app_password(LOGIN, Secret(APP_PASSWORD.into()));
    assert_eq!(outcome_of(&down.talk_setting("abc123", &ChatSetting::Favorite(true), 1, &caps)), Outcome::Offline);
}

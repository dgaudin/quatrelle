// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the notifications' requests, a room alone and a message alone, over the fake server.

use quatrelle_model::pim::talk::{NoteKind, TalkNote};

use serde_json::{Value, json};

use super::notes::usable_etag;
use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, FakeNote, LOGIN, Message, Server};

fn serving(rooms: Vec<ChatRoom>) -> Server {
    fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms, ..Chat::default() }, ..Data::default() })
}

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

fn listed(answer: NotesAnswer) -> (Option<String>, Vec<TalkNote>) {
    match answer {
        NotesAnswer::Listed { etag, notes } => (etag, notes),
        other => panic!("expected a list, got {other:?}"),
    }
}

#[test]
fn notes_answer_304_while_nothing_changed() {
    let server = serving(Vec::new());
    let n = signed_in(&server);
    let (etag, notes) = listed(n.talk_notes(None).unwrap());
    assert!(notes.is_empty());
    let etag = etag.expect("the server gave an ETag");
    assert_eq!(n.talk_notes(Some(&etag)).unwrap(), NotesAnswer::Same);
    assert_eq!(server.calls()[1].header("If-None-Match"), Some(etag.as_str()));

    let id = server.add_note(FakeNote::call("abc123", "bob"));
    let (etag, notes) = listed(n.talk_notes(Some(&etag)).unwrap());
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].id, notes[0].kind.clone()), (id, NoteKind::Call));
    let etag = etag.expect("a new ETag");
    assert_eq!(n.talk_notes(Some(&etag)).unwrap(), NotesAnswer::Same);

    server.remove_note(id);
    let (_, notes) = listed(n.talk_notes(Some(&etag)).unwrap());
    assert!(notes.is_empty());
    assert_eq!(server.notes_deleted(), 0);
}

#[test]
fn notes_missing_app_is_missing() {
    let server = serving(Vec::new());
    server.set_notifications_app(false);
    assert_eq!(signed_in(&server).talk_notes(None).unwrap(), NotesAnswer::Missing);
    server.set_notifications_app(true);
    assert!(matches!(signed_in(&server).talk_notes(None).unwrap(), NotesAnswer::Listed { .. }));
}

#[test]
fn an_etag_with_control_characters_is_not_sent_back() {
    for hostile in ["ab\u{1}cd", &"x".repeat(201), "caf\u{e9}"] {
        let server = serving(Vec::new());
        server.data.lock().unwrap().notes.etag_out = Some(hostile.into());
        let (etag, _) = listed(signed_in(&server).talk_notes(None).unwrap());
        assert_eq!(etag, None, "{hostile:?}");
    }
    // What the connection can't carry, the reader still refuses: a line break, a tab, nothing.
    for bad in ["ab\r\ncd", "a\tb", "", "a\u{7f}b"] {
        assert!(!usable_etag(bad), "{bad:?}");
    }
    assert!(usable_etag("\"notes-3\"") && usable_etag(&"x".repeat(200)));
    // An ETag that is not usable is not sent either.
    let server = serving(Vec::new());
    let _ = signed_in(&server).talk_notes(Some("a\r\nb")).unwrap();
    assert_eq!(server.calls()[0].header("If-None-Match"), None);
}

#[test]
fn a_single_room_says_its_call() {
    let server = serving(vec![ChatRoom::new("abc123", "Budget", 2), ChatRoom::new("def456", "Other", 2)]);
    server.set_call("abc123", 1_765_700_000);
    let n = signed_in(&server);
    let room = n.talk_room("abc123").unwrap().unwrap();
    assert!(room.call);
    assert_eq!(room.call_started, 1_765_700_000);
    let quiet = n.talk_room("def456").unwrap().unwrap();
    assert!(!quiet.call);
    assert_eq!(quiet.call_started, 0);
    server.set_call("abc123", 0);
    assert!(!n.talk_room("abc123").unwrap().unwrap().call);
    assert_eq!(n.talk_room("zzz999").unwrap(), None);
    assert!(n.talk_room("../x").is_err());
}

#[test]
fn a_note_message_says_mentions_and_parent() {
    let mut mine = Message::said(5, LOGIN, "my question");
    mine.actor_id = "me".into();
    let mut mention = Message::said(7, "bob", "Hello {mention-user1}\nsecond line");
    mention.parameters =
        json!({"mention-user1": {"type": "user", "id": "me", "name": "Me"}, "mention-user2": {"type": "guest", "id": "g", "name": "G"}});
    mention.parent = json!({"id": 5, "actorType": "users", "actorId": "me", "actorDisplayName": "Me", "message": "my question"});
    let mut all = Message::said(8, "bob", "{mention-call1} look");
    all.parameters = json!({"mention-call1": {"type": "call", "id": "abc123", "name": "Budget"}});
    let server =
        serving(vec![ChatRoom { messages: vec![mine, mention, all, Message::said(9, "bob", "later")], ..ChatRoom::new("abc123", "Budget", 2) }]);
    let n = signed_in(&server);

    let got = n.talk_note_message("abc123", 7).unwrap().unwrap();
    assert_eq!(got.mentioned, ["me"]);
    assert!(!got.everyone);
    assert_eq!(got.parent_actor.as_deref(), Some("me"));
    assert_eq!(got.text, "Hello @Me");

    let got = n.talk_note_message("abc123", 8).unwrap().unwrap();
    assert!(got.everyone);
    assert!(got.mentioned.is_empty());
    assert_eq!(got.parent_actor, None);

    // Not there: a hole, a room that doesn't exist.
    assert_eq!(n.talk_note_message("abc123", 6).unwrap(), None);
    assert_eq!(n.talk_note_message("def456", 7).unwrap(), None);
    assert_eq!(n.talk_note_message("abc123", 0).unwrap(), None);
    let ask = server.calls().iter().find(|c| c.target.contains("lastKnownMessageId=8")).cloned().expect("asked before id + 1");
    assert!(ask.target.contains("limit=1") && ask.target.contains("lookIntoFuture=0"), "{}", ask.target);
}

#[test]
fn a_federated_mention_or_a_stray_call_parameter_mentions_no_one() {
    let mut m = Message::said(7, "bob", "{mention-federated-user1} {other} {mention-user2}");
    m.parameters = json!({
        "mention-federated-user1": {"type": "user", "id": "me", "name": "Me", "server": "https://far.example"},
        "mention-user2": {"type": "user", "id": "Me", "name": "Other", "server": ""},
        "other": {"type": "call", "id": "abc123", "name": "Budget"},
    });
    let server = serving(vec![ChatRoom { messages: vec![m], ..ChatRoom::new("abc123", "Budget", 2) }]);
    let got = signed_in(&server).talk_note_message("abc123", 7).unwrap().unwrap();
    assert!(!got.everyone, "a call parameter that isn't a mention is no @all");
    assert_eq!(got.mentioned, ["Me"], "the federated one is another account's");
}

#[test]
fn a_parent_who_is_not_a_user_is_no_parent() {
    let mut reply = Message::said(7, "bob", "ok");
    reply.parent = json!({"id": 5, "actorType": "guests", "actorId": "me"});
    let server = serving(vec![ChatRoom { messages: vec![reply], ..ChatRoom::new("abc123", "Budget", 2) }]);
    assert_eq!(signed_in(&server).talk_note_message("abc123", 7).unwrap().unwrap().parent_actor, None);
}

#[test]
fn every_kind_of_note_comes_through_and_none_is_deleted() {
    let server = serving(Vec::new());
    server.add_note(FakeNote::chat("abc123", 7, "bob"));
    server.add_note(FakeNote::room("def456", "dora"));
    server.add_note(FakeNote { app: "files".into(), ..FakeNote::call("abc123", "bob") });
    let (_, notes) = listed(signed_in(&server).talk_notes(None).unwrap());
    let kinds: Vec<_> = notes.iter().map(|n| n.kind.clone()).collect();
    assert_eq!(kinds, [NoteKind::Chat { message: 7, thread: None }, NoteKind::Room]);
    assert_eq!(server.notes_deleted(), 0);
}

#[test]
fn at_most_twenty_users_are_kept_as_mentioned() {
    let params: serde_json::Map<String, Value> =
        (0..60).map(|i| (format!("mention-user{i}"), json!({"type": "user", "id": format!("u{i}"), "name": "x"}))).collect();
    let body = json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": [{"id": 7, "actorType": "users", "actorId": "bob", "message": "hi", "messageParameters": params}]}});
    let got = note_message_of(body.to_string().as_bytes(), "abc123", 7).unwrap();
    assert_eq!(got.mentioned.len(), 20);
}

fn body_of(list: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": list}}).to_string().into_bytes()
}

#[test]
fn suggestions_are_bounded_and_ids_without_quotes() {
    let mut all: Vec<Value> = (0..25).map(|i| json!({"id": format!("u{i}"), "label": format!("User {i}"), "source": "users"})).collect();
    all.insert(0, json!({"id": "a\"b", "label": "Quote", "source": "users"}));
    all.insert(1, json!({"id": "x", "mentionId": "a\"c", "label": "Quote too", "source": "users"}));
    all.insert(2, json!({"id": "g", "label": "A group", "source": "groups"}));
    let got = suggestions_of(&body_of(json!(all))).unwrap();
    assert_eq!(got.len(), 20);
    assert!(got.iter().all(|s| !s.id.contains('"') && s.source == "users"));
    assert_eq!(got[0].id, "u0");
    // The same through a request: at most 20, asked with a limit.
    let server = serving(vec![ChatRoom::new("abc123", "Budget", 2)]);
    server.data.lock().unwrap().chat.mentionable = all;
    let got = signed_in(&server).talk_mentions("abc123", "user").unwrap();
    assert_eq!(got.len(), 20);
    let ask = server.calls().iter().find(|c| c.target.contains("/mentions")).cloned().expect("asked");
    assert!(ask.target.contains("search=user") && ask.target.contains("limit=20"), "{}", ask.target);
}

#[test]
fn a_suggestion_takes_the_mention_id_else_the_id_and_keeps_its_source() {
    let all = json!([
        {"id": "alice", "label": "Alice", "source": "users", "mentionId": "alice"},
        {"id": "old", "label": "Old\nServer", "source": "users"},
        {"id": "abc123", "label": "Everyone", "source": "calls", "mentionId": "all"},
        {"id": "guest-1", "label": "Gus", "source": "guests", "mentionId": "guest/0123"},
        {"id": "bob@far.example", "label": "Bob", "source": "federated_users", "mentionId": "federated_user/bob@far.example"},
        {"id": "e", "label": "No id", "source": "users", "mentionId": 7},
        {"id": "", "label": "Empty", "source": "users"},
    ]);
    let got = suggestions_of(&body_of(all)).unwrap();
    let seen: Vec<(&str, &str, &str)> = got.iter().map(|s| (s.id.as_str(), s.name.as_str(), s.source.as_str())).collect();
    assert_eq!(
        seen,
        [
            ("alice", "Alice", "users"),
            ("old", "Old Server", "users"),
            ("all", "Everyone", "calls"),
            ("guest/0123", "Gus", "guests"),
            ("federated_user/bob@far.example", "Bob", "federated_users"),
            ("e", "No id", "users"),
        ]
    );
    // Not a Talk conversation's token: nothing is asked.
    assert!(signed_in(&serving(Vec::new())).talk_mentions("../x", "a").is_err());
}

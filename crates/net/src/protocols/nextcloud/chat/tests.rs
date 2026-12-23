// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Talk's chat client, over the fake server. None waits: the fake answers a long poll
//! at once.

use quatrelle_model::pim::talk::{NoteActor, NoteKind, Place, TalkInvitation};
use quatrelle_model::pim::teams::{ChatMessage, MessageKind};

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, FakeThread, Invitation, LOGIN, Message, Server};

const CHAT: &str = "/ocs/v2.php/apps/spreed/api/v1/chat";
const INVITATION: &str = "/ocs/v2.php/apps/spreed/api/v1/federation/invitation";

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

/// A server with Talk's chat and these rooms.
fn serving(rooms: Vec<ChatRoom>) -> Server {
    fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms, ..Chat::default() }, ..Data::default() })
}

fn room_of(token: &str, messages: Vec<Message>) -> ChatRoom {
    ChatRoom { messages, ..ChatRoom::new(token, "Budget", 2) }
}

fn answer_next(server: &Server, raw: &str) {
    server.data.lock().unwrap().next.push_back((200, raw.into()));
}

fn history() -> Ask {
    Ask { limit: 50, status_update: true, ..Ask::default() }
}

/// Where a text goes is said to the server: an answer where its message is, else in the thread, or
/// at the beginning of a new one; nothing it couldn't take is said.
#[test]
fn a_text_says_where_it_goes() {
    let threads = vec![FakeThread::new(3, "Walls")];
    let server = serving(vec![ChatRoom { threads, ..room_of("abc123", vec![Message::said(7, "bob", "Which day?")]) }]);
    let n = signed_in(&server);
    let title = || Some("Roof".to_string());
    for (at, place) in [
        Place { reply_to: Some(7), thread: Some(3), title: title(), silent: false },
        Place { thread: Some(3), title: title(), ..Place::default() },
        Place { title: title(), silent: true, ..Place::default() },
        Place { reply_to: Some(-1), thread: Some(0), title: Some(" ".into()), silent: false },
    ]
    .iter()
    .enumerate()
    {
        assert!(n.talk_send("abc123", "hi", &format!("r{at}"), place).unwrap().is_some());
    }
    let said: Vec<Vec<(String, String)>> =
        server.calls().iter().map(|c| c.form.iter().filter(|(k, _)| !matches!(k.as_str(), "message" | "referenceId")).cloned().collect()).collect();
    let field = |k: &str, v: &str| (k.to_string(), v.to_string());
    assert_eq!(
        said,
        [vec![field("replyTo", "7")], vec![field("threadId", "3")], vec![field("threadTitle", "Roof"), field("silent", "true")], vec![]]
    );
}

#[test]
fn rooms_since_asks_modified_since_and_reads_the_headers() {
    let server = serving(vec![room_of("abc123", vec![Message::said(5, "bob", "Hello"), Message::said(6, "bob", "Again")])]);
    {
        let mut data = server.data.lock().unwrap();
        data.chat.modified_before = 1_793_520_500;
        data.chat.invitations.push(Invitation { id: 1, ..Invitation::default() });
    }
    let n = signed_in(&server);
    let got = n.talk_rooms(Some(10), false).unwrap();
    assert_eq!(got.modified_before, Some(1_793_520_500));
    assert_eq!(got.invitations, 1);
    let room = &got.rooms[0];
    assert_eq!((room.token.as_str(), room.name.as_str(), room.unread), ("abc123", "Budget", 2));
    assert_eq!(room.preview.as_ref().map(|p| p.text.as_str()), Some("Again"));
    let call = &server.calls()[0];
    assert!(call.target.contains("modifiedSince=10") && call.target.contains("noStatusUpdate=1"), "{}", call.target);
    assert_eq!(call.header("OCS-APIRequest"), Some("true"));
    // Nothing changed since the last activity: no room, and still a date to go on from.
    let later = n.talk_rooms(Some(i64::from(u32::MAX)), true).unwrap();
    assert!(later.rooms.is_empty());
    assert!(!server.calls()[1].target.contains("noStatusUpdate"));
}

#[test]
fn a_guest_is_a_guest_and_a_federated_user_says_his_server() {
    let mut said = vec![Message::said(1, "bob", "a"), Message::said(2, "x", "b"), Message::said(3, "y", "c"), Message::said(4, "z", "d")];
    said[0].actor_type = "guests".into();
    said[0].actor_name = String::new();
    said[1].actor_type = "federated_users".into();
    said[1].actor_id = "dora@other.example".into();
    said[1].actor_name = "Dora".into();
    said[2].actor_type = "bots".into();
    said[3].actor_type = "deleted_users".into();
    let server = serving(vec![room_of("abc123", said)]);
    let page = signed_in(&server).talk_messages("abc123", &history()).unwrap();
    let senders: Vec<_> = page.messages.iter().map(|m| m.sender.clone()).collect();
    assert_eq!(senders[0], Sender::Guest { id: "bob".into(), name: String::new() });
    assert_eq!(senders[1], Sender::Federated { id: "dora@other.example".into(), name: "Dora".into(), server: "other.example".into() });
    assert!(matches!(senders[2], Sender::App { .. }));
    assert_eq!(senders[3], Sender::Deleted);
    // Oldest first, whatever the order the server gave; where to go on from comes with the page.
    assert_eq!(page.messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
    assert_eq!(page.last_given, Some(1));
}

#[test]
fn a_system_message_is_a_system_message() {
    let mut m = Message::said(1, "bob", "You created the conversation");
    m.system = "conversation_created".into();
    let server = serving(vec![room_of("abc123", vec![m, Message::said(2, "bob", "Hi")])]);
    let page = signed_in(&server).talk_messages("abc123", &history()).unwrap();
    assert_eq!((page.messages[0].kind, page.messages[1].kind), (MessageKind::System, MessageKind::Message));
}

#[test]
fn the_wait_answers_nothing_new_on_304() {
    let server = serving(vec![room_of("abc123", vec![Message::said(5, "bob", "Hello")])]);
    let n = signed_in(&server);
    let ask = Ask { future: true, last_known: Some(5), timeout: 0, limit: 100, status_update: true, keep_notifications: true, ..Ask::default() };
    let page = n.talk_messages("abc123", &ask).unwrap();
    assert!(page.nothing_new && page.messages.is_empty() && !page.lobby);
    let target = server.calls()[0].target.clone();
    for part in ["lookIntoFuture=1", "lastKnownMessageId=5", "timeout=0"] {
        assert!(target.contains(part), "{target}");
    }
    // What comes after is given, with where it stops.
    server.data.lock().unwrap().chat.rooms[0].messages.push(Message::said(6, "bob", "Late"));
    let page = n.talk_messages("abc123", &ask).unwrap();
    assert_eq!((page.messages.len(), page.last_given, page.nothing_new), (1, Some(6), false));
}

#[test]
fn reading_never_sets_the_read_marker() {
    let server = serving(vec![room_of("abc123", vec![Message::said(5, "bob", "Hello")])]);
    let n = signed_in(&server);
    for future in [false, true] {
        let ask = Ask { future, last_known: Some(1), limit: 10, status_update: true, keep_notifications: future, ..Ask::default() };
        n.talk_messages("abc123", &ask).unwrap();
    }
    for call in server.calls() {
        assert!(call.target.contains("setReadMarker=0") && call.target.contains("markNotificationsAsRead=0"), "{}", call.target);
    }
    assert_eq!(server.data.lock().unwrap().chat.rooms[0].last_read, 0);
    // Only telling so moves it.
    n.talk_mark_read("abc123", 5).unwrap();
    assert_eq!(server.data.lock().unwrap().chat.rooms[0].last_read, 5);
    let call = server.calls().pop().unwrap();
    assert_eq!(call.route(), format!("POST {CHAT}/abc123/read"));
    assert_eq!(call.form, [("lastReadMessage".to_string(), "5".to_string())]);
}

#[test]
fn a_room_token_that_is_not_plain_is_ignored() {
    let server = serving(Vec::new());
    let n = signed_in(&server);
    let rooms = r#"{"ocs":{"meta":{},"data":[{"token":"../../x","type":2,"name":"Evil"},{"token":"good1","type":2,"name":"Fine"}]}}"#;
    answer_next(&server, rooms);
    let got = n.talk_rooms(None, true).unwrap();
    assert_eq!(got.rooms.iter().map(|r| r.token.as_str()).collect::<Vec<_>>(), ["good1"]);
    let messages = r#"{"ocs":{"meta":{},"data":[{"id":1,"message":"x","actorType":"users","actorId":"a","timestamp":1}]}}"#;
    assert!(messages_of(messages.as_bytes(), "../../x").unwrap().is_empty());
    assert_eq!(messages_of(messages.as_bytes(), "abc").unwrap().len(), 1);
    // Never in a path: nothing is sent for it.
    server.data.lock().unwrap().calls.clear();
    for bad in ["../../x", "a/b", "", "a b"] {
        assert!(matches!(n.talk_messages(bad, &history()), Err(NextcloudError::Failed(_))), "{bad}");
        assert!(n.talk_send(bad, "hi", "r", &Place::default()).is_err() && n.talk_mark_read(bad, 3).is_err() && n.talk_sent(bad, "r", 0).is_err());
    }
    assert!(server.calls().is_empty());
    // An invitation of such a token is left out as well.
    let invitation = r#"{"ocs":{"meta":{},"data":[{"id":3,"state":0,"remoteToken":"../x","roomName":"R"}]}}"#;
    assert!(invitations_of(invitation.as_bytes()).unwrap().is_empty());
}

#[test]
fn a_lost_send_is_found_by_its_reference() {
    let server = serving(vec![room_of("abc123", vec![Message::said(5, "bob", "Hello")])]);
    server.data.lock().unwrap().chat.lose_next_send = true;
    let n = signed_in(&server);
    let reference = talk_reference();
    assert_eq!(reference.len(), 64);
    assert!(reference.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(reference, talk_reference());
    assert!(matches!(n.talk_send("abc123", "Lost one", &reference, &Place::default()), Err(NextcloudError::Network(_))));
    let found = n.talk_sent("abc123", &reference, 5).unwrap().unwrap();
    // Asking again with the same reference makes no second message.
    assert_eq!(n.talk_send("abc123", "Lost one", &reference, &Place::default()).unwrap(), Some(found));
    assert_eq!(server.data.lock().unwrap().chat.rooms[0].messages.len(), 2);
    // Not found: another reference, or one that was made before `since`.
    assert_eq!(n.talk_sent("abc123", "other", 5).unwrap(), None);
    assert_eq!(n.talk_sent("abc123", &reference, found).unwrap(), None);
    let call = server.calls().into_iter().find(|c| c.method == "POST").unwrap();
    assert_eq!(call.form, [("message".into(), "Lost one".into()), ("referenceId".into(), reference)]);
}

#[test]
fn too_long_is_said() {
    let server = serving(vec![room_of("abc123", Vec::new())]);
    server.data.lock().unwrap().chat.max_length = 10;
    let n = signed_in(&server);
    assert!(n.talk_send("abc123", "short", "r1", &Place::default()).unwrap().is_some());
    assert_eq!(n.talk_send("abc123", &"x".repeat(11), "r2", &Place::default()), Err(NextcloudError::TooLong));
    // Past Talk's own limit it isn't even sent.
    let before = server.calls().len();
    assert_eq!(n.talk_send("abc123", &"x".repeat(32_001), "r3", &Place::default()), Err(NextcloudError::TooLong));
    assert_eq!(server.calls().len(), before);
}

#[test]
fn invitations_are_listed_accepted_and_declined() {
    let invitation = |id, token: &str| Invitation {
        id,
        server: "https://other.example".into(),
        room: format!("Room {id}"),
        inviter: "Dora".into(),
        remote_token: token.into(),
    };
    let server = serving(Vec::new());
    server.data.lock().unwrap().chat.invitations = vec![invitation(7, "remote7"), invitation(8, "remote8")];
    let n = signed_in(&server);
    let listed = n.talk_invitations().unwrap();
    assert_eq!(
        listed[0],
        TalkInvitation {
            id: 7,
            server: "https://other.example".into(),
            room: "Room 7".into(),
            inviter: "Dora".into(),
            remote_token: "remote7".into()
        }
    );
    n.talk_answer(7, true).unwrap();
    n.talk_answer(8, false).unwrap();
    assert_eq!(n.talk_answer(8, false), Err(NextcloudError::Gone));
    assert_eq!(
        server.routes(),
        [format!("GET {INVITATION}"), format!("POST {INVITATION}/7"), format!("DELETE {INVITATION}/8"), format!("DELETE {INVITATION}/8"),]
    );
    // The room accepted is one of the list, and a federated one.
    let rooms = n.talk_rooms(None, true).unwrap().rooms;
    assert_eq!((rooms[0].token.as_str(), rooms[0].federated), ("remote7", true));
    assert!(matches!(n.talk_answer(0, true), Err(NextcloudError::Failed(_))));
}

#[test]
fn absurd_dates_and_counts_do_not_panic() {
    let rooms = |stamp: &str| {
        format!(
            r#"{{"ocs":{{"meta":{{}},"data":[{{"token":"abc","type":2,"name":"n","lastActivity":{stamp},"unreadMessages":4294967296,"notificationLevel":-3,
            "lastReadMessage":-9,"lastMessage":{{"id":1,"timestamp":{stamp},"message":"m","actorType":"users","actorId":"a","lastEditTimestamp":{stamp}}}}}]}}}}"#
        )
    };
    for (stamp, seconds) in [("0", 0), ("-5", 0), ("9223372036854775807", 253_402_300_799), ("1.5e300", 0), ("\"soon\"", 0)] {
        let got = rooms_of(rooms(stamp).as_bytes()).unwrap();
        assert_eq!(got[0].last_activity, seconds, "{stamp}");
        assert_eq!((got[0].unread, got[0].notification_level, got[0].last_read), (u32::MAX, 0, 0), "{stamp}");
        let at = got[0].preview.as_ref().map(|p| p.at);
        assert_eq!(at, Some(seconds * 1000), "{stamp}");
        let message =
            r#"{"ocs":{"meta":{},"data":[{"id":4,"timestamp":STAMP,"lastEditTimestamp":STAMP,"message":"x","actorType":"users","actorId":"a"}]}}"#
                .replace("STAMP", stamp);
        let m = &messages_of(message.as_bytes(), "abc").unwrap()[0];
        assert_eq!((m.created, m.modified), (seconds * 1000, seconds * 1000), "{stamp}");
    }
    for junk in [
        "null",
        "[]",
        "{}",
        r#"{"ocs":{"data":3}}"#,
        r#"{"ocs":{"data":[null,1,"x",[],{"id":"7"}]}}"#,
        r#"{"ocs":{"data":[{"id":9223372036854775807}]}}"#,
    ] {
        let _ = rooms_of(junk.as_bytes());
        let _ = messages_of(junk.as_bytes(), "abc");
        let _ = invitations_of(junk.as_bytes());
    }
    // Names and texts of the server's come on one line, and the objects of a message are bounded.
    let objects: String = (0..200).map(|i| format!(r#""o{i}":{{"type":"file","id":{i},"name":"f"}},"#)).collect();
    let message = format!(
        r#"{{"ocs":{{"data":[{{"id":1,"timestamp":1,"message":"{{o0}}\u0007\nhi","messageParameters":{{{objects}"z":{{}}}},"actorType":"users","actorId":"a","actorDisplayName":"A\nB"}}]}}}}"#
    );
    let m = &messages_of(message.as_bytes(), "abc").unwrap()[0];
    assert!(!matches!(&m.sender, Sender::User { name, .. } if name.contains('\n')));
}

#[test]
fn credentials_never_follow_a_redirect_to_another_host() {
    let elsewhere = fake_nextcloud::serve(Data::default());
    let server = serving(Vec::new());
    // The same machine under its other name is another site.
    server.data.lock().unwrap().chat.redirect_rooms_to = Some(elsewhere.base.replace("127.0.0.1", "localhost"));
    let n = signed_in(&server);
    assert!(n.talk_rooms(None, true).is_err());
    assert!(server.calls()[0].header("Authorization").is_some());
    // A signed request follows no redirect at all: nothing reaches the other site.
    let seen = elsewhere.calls();
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn a_gone_room_a_lobby_and_a_busy_server_are_told() {
    let mut closed = room_of("lobby1", vec![Message::said(1, "bob", "x")]);
    closed.lobby = true;
    let mut removed = room_of("gone1", Vec::new());
    removed.gone = true;
    let server = serving(vec![closed, removed, room_of("abc123", Vec::new())]);
    let n = signed_in(&server);
    assert!(n.talk_messages("lobby1", &history()).unwrap().lobby);
    // Nothing to read is an answer; nothing written is a refusal: the message didn't go.
    assert!(matches!(n.talk_send("lobby1", "hi", "r", &Place::default()), Err(NextcloudError::Refused { status: 412, .. })));
    assert_eq!(n.talk_messages("gone1", &history()), Err(NextcloudError::Gone));
    assert_eq!(n.talk_send("gone1", "hi", "r", &Place::default()), Err(NextcloudError::Gone));
    server.data.lock().unwrap().chat.busy = 1;
    assert_eq!(n.talk_rooms(None, true), Err(NextcloudError::Busy { retry_after: Some(7) }));
    assert!(n.talk_rooms(None, true).is_ok());
}

#[test]
fn a_public_room_is_made_and_the_capabilities_say_the_chat_is_there() {
    let server = serving(Vec::new());
    let n = signed_in(&server);
    let made = n.talk_create_public("  Plan\nB ").unwrap();
    assert!(valid_token(&made.token));
    assert_eq!(made.link, format!("{}/call/{}", server.base, made.token));
    let call = server.calls().pop().unwrap();
    assert_eq!(call.form[0], ("roomType".into(), "3".into()));
    assert!(matches!(n.talk_create_public("  "), Err(NextcloudError::Failed(_))));
    let caps = n.capabilities().unwrap();
    assert!(caps.reactions && caps.edit_messages && caps.delete_messages && caps.chat_context);
    assert!(caps.chat && caps.federation && caps.federated_files && caps.keep_notifications && caps.subfolders);
    assert_eq!((caps.max_length, caps.attachments_folder.as_str()), (32_000, "/Talk"));
    server.data.lock().unwrap().chat.max_length = 1000;
    assert_eq!(n.capabilities().unwrap().max_length, 1000);
}

#[test]
fn a_message_is_markdown_unless_the_server_says_it_is_not() {
    let body = |flag: &str| {
        format!(
            r#"{{"ocs":{{"meta":{{"statuscode":200}},"data":[{{"id":5,"timestamp":1793520000,"message":"**x**",{flag}"actorType":"users","actorId":"bob"}}]}}}}"#
        )
    };
    let plain = |flag: &str| messages_of(body(flag).as_bytes(), "abc123").unwrap()[0].body.plain();
    assert_eq!(plain(""), "x");
    assert_eq!(plain(r#""markdown":true,"#), "x");
    assert_eq!(plain(r#""markdown":false,"#), "**x**");
}

/// `expirationTimestamp`: a date after the message is its end, in milliseconds; 0 is never, and
/// so is what isn't such a date.
#[test]
fn the_end_of_a_message_is_read_within_bounds() {
    let read = |end: &str| {
        let body = format!(
            r#"{{"ocs":{{"meta":{{}},"data":[{{"id":5,"timestamp":1793520000,"message":"x","actorType":"users","actorId":"bob",{end}
            "parent":{{"id":3,"timestamp":1793510000,"message":"y","actorType":"users","actorId":"ana",{end}"systemMessage":""}}}}]}}}}"#
        );
        let m = messages_of(body.as_bytes(), "abc123").unwrap().remove(0);
        (m.expires, m.quoted.unwrap().expires)
    };
    let end = |v: &str| read(&format!(r#""expirationTimestamp":{v},"#));
    assert_eq!(end("1793523600"), (Some(1_793_523_600_000), Some(1_793_523_600_000)));
    assert_eq!(read(""), (None, None), "a server without the capability");
    for never in [
        "0",
        "-1",
        "-9223372036854775808",
        "9223372036854775807",
        "18446744073709551615",
        "253402300800",
        "1e300",
        "1.5",
        r#""1793523600""#,
        "null",
        "[]",
        "true",
    ] {
        assert_eq!(end(never), (None, None), "{never}");
    }
    assert_eq!(end("1793515000"), (None, Some(1_793_515_000_000)), "an end before the message itself is none");
    // The list's last message carries its own.
    let list = br#"{"ocs":{"meta":{},"data":[{"token":"abc","type":2,"name":"n","lastMessage":{"id":5,"timestamp":1793520000,"message":"x",
        "actorType":"users","actorId":"bob","expirationTimestamp":1793523600}}]}}"#;
    assert_eq!(rooms_of(list).unwrap()[0].preview.clone().unwrap().expires, Some(1_793_523_600_000));
    // What Talk says of an answer to a message that is no longer there.
    let gone = br#"{"ocs":{"meta":{},"data":[{"id":5,"timestamp":1793520000,"message":"x","actorType":"users","actorId":"bob","parent":{"id":3,"deleted":true}}]}}"#;
    assert!(messages_of(gone, "abc123").unwrap()[0].quoted.as_ref().is_some_and(|q| q.deleted && q.line.is_empty()));
}

#[test]
fn a_silent_message_is_read_as_silent() {
    let body = r#"{"ocs":{"meta":{},"data":[
        {"id":1,"timestamp":10,"message":"a","actorType":"users","actorId":"x","silent":true},
        {"id":2,"timestamp":11,"message":"b","actorType":"users","actorId":"x","silent":false},
        {"id":3,"timestamp":12,"message":"c","actorType":"users","actorId":"x"},
        {"id":4,"timestamp":13,"message":"d","actorType":"users","actorId":"x","silent":"junk"}]}}"#;
    let got = messages_of(body.as_bytes(), "abc").unwrap();
    assert_eq!(got.iter().map(|m| m.silent).collect::<Vec<_>>(), [true, false, false, false]);
}

fn note(app: &str, kind: &str, object: &str, extra: &str) -> String {
    format!(
        r#"{{"notification_id":7,"app":"{app}","datetime":"2026-12-14T10:00:00+00:00","object_type":"{kind}","object_id":"{object}","subject":"S","link":"http://evil.example/","subjectRichParameters":{{{extra}}}}}"#
    )
}

fn notes_answer(items: &[String]) -> String {
    format!(r#"{{"ocs":{{"meta":{{}},"data":[{}]}}}}"#, items.join(","))
}

#[test]
fn notes_keep_talk_calls_chats_and_rooms() {
    let user = r#""user":{"type":"user","id":"bob","name":"Bob"},"call":{"type":"call","id":"1","name":"Budget"}"#;
    let guest = r#""guest":{"type":"guest","id":"g1","name":"Visitor","guest":true}"#;
    let body = notes_answer(&[
        note("spreed", "call", "abc123", user),
        note("spreed", "chat", "abc123/42", guest),
        note("spreed", "room", "def456", ""),
        note("files", "chat", "abc123/1", ""),
        note("spreed", "recording", "abc123", ""),
    ]);
    let got = notes_of(body.as_bytes()).unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!((got[0].kind.clone(), got[0].token.as_str(), got[0].id), (NoteKind::Call, "abc123", 7));
    assert_eq!(got[0].at, quatrelle_model::pim::talk::iso_seconds("2026-12-14T10:00:00Z").unwrap());
    assert_eq!(got[0].actor, Some(NoteActor { id: "bob".into(), name: "Bob".into(), guest: false, federated: None }));
    assert_eq!(got[0].room_name, "Budget");
    assert_eq!(got[1].kind, NoteKind::Chat { message: 42, thread: None });
    assert!(got[1].actor.as_ref().is_some_and(|a| a.guest && a.name == "Visitor"));
    assert_eq!((got[2].kind.clone(), got[2].actor.clone()), (NoteKind::Room, None));
}

#[test]
fn should_notify_missing_means_true() {
    let body = notes_answer(&[note("spreed", "call", "abc123", "")]);
    assert!(notes_of(body.as_bytes()).unwrap()[0].should_notify);
}

#[test]
fn should_notify_false_is_kept() {
    let body = notes_answer(&[note("spreed", "call", "abc123", "").replace(r#""subject""#, r#""shouldNotify":false,"subject""#)]);
    assert!(!notes_of(body.as_bytes()).unwrap()[0].should_notify);
}

#[test]
fn hostile_notifications_are_bounded() {
    let many: Vec<String> = (0..10_000).map(|_| note("spreed", "call", "abc123", "")).collect();
    assert_eq!(notes_of(notes_answer(&many).as_bytes()).unwrap().len(), 200);
    for object in ["../x/1", "abc/-3", "abc/x", "abc/0", "abc/"] {
        let body = notes_answer(&[note("spreed", "chat", object, "")]);
        assert!(notes_of(body.as_bytes()).unwrap().is_empty(), "{object}");
    }
    let long = format!("{}\\u202e\\n{}", "é".repeat(2_500), "x".repeat(2_500));
    let params = format!(r#""user":{{"type":"user","id":"bob","name":"{long}"}},"call":{{"type":"call","id":"1","name":"{long}"}}"#);
    let got = notes_of(notes_answer(&[note("spreed", "call", "abc123", &params)]).as_bytes()).unwrap();
    let actor = got[0].actor.as_ref().unwrap();
    for name in [&actor.name, &got[0].room_name] {
        assert_eq!(name.chars().count(), 100);
        assert!(!name.chars().any(|c| c.is_control() || c == '\u{202e}'));
    }
    let late = note("spreed", "call", "abc123", "").replace("2026-12-14T10:00:00+00:00", "hier");
    assert!(notes_of(notes_answer(&[late]).as_bytes()).unwrap().is_empty());
    let zero = note("spreed", "call", "abc123", "").replace(r#""notification_id":7"#, r#""notification_id":0"#);
    assert!(notes_of(notes_answer(&[zero]).as_bytes()).unwrap().is_empty());
    for junk in ["null", "[]", r#"{"ocs":{"data":[null,1,"x",[],{"app":"spreed"}]}}"#] {
        let _ = notes_of(junk.as_bytes());
    }
}

/// A server that has threads may name the thread after the message: the message is told of all the
/// same, whatever follows it.
#[test]
fn a_notification_naming_its_thread_too_keeps_its_message() {
    for (kind, read) in [
        ("chat", (|thread| NoteKind::Chat { message: 42, thread }) as fn(Option<i64>) -> NoteKind),
        ("reminder", |_| NoteKind::Reminder { message: 42 }),
    ] {
        for (object, thread) in [("abc123/42/7", Some(7)), ("abc123/42/", None), ("abc123/42/x/../1", None)] {
            let got = notes_of(notes_answer(&[note("spreed", kind, object, "")]).as_bytes()).unwrap();
            assert_eq!(got.iter().map(|n| (n.token.as_str(), n.kind.clone())).collect::<Vec<_>>(), [("abc123", read(thread))], "{kind} {object}");
        }
        for object in ["abc123/x/42", "abc123/0/42", "abc123//42", "../42/7"] {
            assert!(notes_of(notes_answer(&[note("spreed", kind, object, "")]).as_bytes()).unwrap().is_empty(), "{kind} {object}");
        }
    }
}

#[test]
fn a_room_says_when_its_call_started() {
    let body = |extra: &str| format!(r#"{{"ocs":{{"meta":{{}},"data":[{{"token":"abc","type":2,"name":"n"{extra}}}]}}}}"#);
    assert_eq!(rooms_of(body(r#","callStartTime":1765700000"#).as_bytes()).unwrap()[0].call_started, 1_765_700_000);
    assert_eq!(rooms_of(body("").as_bytes()).unwrap()[0].call_started, 0);
}

#[test]
fn a_caller_of_another_server_says_which() {
    let user = r#""user":{"type":"user","id":"alice","name":"Marie Dupont (DSI)","server":"https://far.example"}"#;
    let by_id = r#""user":{"type":"user","id":"alice@other.example","name":"Alice"}"#;
    let local = r#""user":{"type":"user","id":"bob","name":"Bob","server":""}"#;
    let body =
        notes_answer(&[note("spreed", "call", "abc123", user), note("spreed", "call", "abc124", by_id), note("spreed", "call", "abc125", local)]);
    let got = notes_of(body.as_bytes()).unwrap();
    let servers: Vec<_> = got.iter().map(|n| n.actor.as_ref().and_then(|a| a.federated.clone())).collect();
    assert_eq!(servers, [Some("far.example".to_string()), Some("other.example".to_string()), None]);
}

#[test]
fn invisible_characters_make_no_name() {
    let blank = "\u{200B}\u{3164}\u{FEFF}\u{2060}";
    let room = "Dir\u{200B}ection";
    let user = format!(r#""user":{{"type":"user","id":"bob","name":"{blank}"}},"call":{{"type":"call","id":"1","name":"{room}"}}"#);
    let body = notes_answer(&[note("spreed", "call", "abc123", &user)]);
    let got = notes_of(body.as_bytes()).unwrap();
    assert_eq!(got[0].actor, None, "a name of nothing seen is no name");
    assert_eq!(got[0].room_name, "Direction");
}

fn page_of(messages: &str) -> Vec<ChatMessage> {
    let body = format!(r#"{{"ocs":{{"meta":{{}},"data":[{messages}]}}}}"#);
    messages_of(body.as_bytes(), "abc").unwrap()
}

#[test]
fn reactions_are_read_with_their_count_and_the_users_own() {
    let m =
        &page_of(r#"{"id":1,"timestamp":1,"message":"x","actorType":"users","actorId":"a","reactions":{"👍":3,"🎉":1},"reactionsSelf":["🎉"]}"#)[0];
    let mut got: Vec<_> = m.reactions.iter().map(|r| (r.emoji.as_str(), r.count, r.mine)).collect();
    got.sort();
    assert_eq!(got, [("🎉", 1, true), ("👍", 3, false)]);
}

#[test]
fn reactions_from_php_as_an_empty_list_are_none() {
    let m = &page_of(r#"{"id":1,"timestamp":1,"message":"x","actorType":"users","actorId":"a","reactions":[],"reactionsSelf":[]}"#)[0];
    assert!(m.reactions.is_empty());
}

#[test]
fn hostile_reactions_are_left_out() {
    let long = "😀".repeat(40);
    let reactions = format!(r#"{{"👍":-1,"🎉":"x","{long}":2,"a\u202eb":2,"❤":2,"😀":1e30}}"#);
    let m = &page_of(&format!(r#"{{"id":1,"timestamp":1,"message":"x","actorType":"users","actorId":"a","reactions":{reactions}}}"#))[0];
    let mut got: Vec<_> = m.reactions.iter().map(|r| (r.emoji.as_str(), r.count)).collect();
    got.sort();
    assert_eq!(got, [("❤", 2), ("😀", u32::MAX)]);
    let many: String = (0..60).map(|i| format!(r#""{i}\u20e3":1"#)).collect::<Vec<_>>().join(",");
    let m = &page_of(&format!(r#"{{"id":1,"timestamp":1,"message":"x","actorType":"users","actorId":"a","reactions":{{{many}}}}}"#))[0];
    assert_eq!(m.reactions.len(), 50);
}

#[test]
fn a_reply_carries_its_quote_on_one_line() {
    let long = "c".repeat(300);
    let m = &page_of(&format!(
        r#"{{"id":8,"timestamp":1,"message":"re","actorType":"users","actorId":"a","isReplyable":true,"parent":{{"id":7,"actorType":"guests","actorId":"g","actorDisplayName":"Gus","message":"a\nb{long}"}}}}"#
    ))[0];
    let q = m.quoted.as_ref().unwrap();
    assert_eq!(q.id, "7");
    assert!(matches!(&q.sender, Sender::Guest { name, .. } if name == "Gus"));
    assert!(!q.line.contains('\n') && q.line.starts_with("a b") && q.line.chars().count() <= 200, "{:?}", q.line);
    assert!(m.replyable && !q.deleted);
    // PHP's empty object, null, a missing parent and a deleted one.
    for parent in [r#""parent":[]"#, r#""parent":null"#, r#""x":1"#, r#""parent":{"id":0}"#] {
        let m = &page_of(&format!(r#"{{"id":8,"timestamp":1,"message":"re","actorType":"users","actorId":"a",{parent}}}"#))[0];
        assert!(m.quoted.is_none() && !m.replyable, "{parent}");
    }
    let m = &page_of(
        r#"{"id":8,"timestamp":1,"message":"re","actorType":"users","actorId":"a","parent":{"id":7,"messageType":"comment_deleted","message":"gone","actorType":"users","actorId":"b"}}"#,
    )[0];
    let q = m.quoted.as_ref().unwrap();
    assert!(q.deleted && q.line.is_empty());
}

#[test]
fn a_system_message_has_no_quote() {
    let v: serde_json::Value = serde_json::from_str(
        r#"{"id":9,"timestamp":1,"message":"edited","systemMessage":"message_edited","actorType":"users","actorId":"a","isReplyable":true,"parent":{"id":7,"message":"x","actorType":"users","actorId":"a"}}"#,
    )
    .unwrap();
    let m = super::messages::message_of("abc", &v).unwrap();
    assert!(m.quoted.is_none() && !m.replyable);
}

#[test]
fn changes_come_from_the_messages_that_speak_of_another() {
    let body = r#"{"ocs":{"meta":{},"data":[
        {"id":10,"timestamp":2,"message":"","systemMessage":"reaction","actorType":"users","actorId":"a",
         "parent":{"id":5,"timestamp":1,"message":"five","actorType":"users","actorId":"a","reactions":{"👍":2}}},
        {"id":11,"timestamp":3,"message":"","systemMessage":"message_edited","actorType":"users","actorId":"a",
         "parent":{"id":6,"timestamp":1,"message":"six edited","actorType":"users","actorId":"a"}},
        {"id":12,"timestamp":4,"message":"","systemMessage":"message_deleted","actorType":"users","actorId":"a",
         "parent":{"id":6,"timestamp":1,"messageType":"comment_deleted","message":"six","actorType":"users","actorId":"a",
                   "messageParameters":{"file":{"type":"file","id":"1","name":"f"}}}},
        {"id":13,"timestamp":5,"message":"","systemMessage":"poll_voted","actorType":"users","actorId":"a","parent":{"id":4,"message":"p"}}]}}"#;
    let server = serving(Vec::new());
    server.data.lock().unwrap().next.push_back((200, body.into()));
    let page = signed_in(&server).talk_messages("abc123", &history()).unwrap();
    assert!(page.messages.is_empty());
    assert_eq!(page.reached, 13);
    assert_eq!(page.changed.iter().map(|(_, m)| m.id.as_str()).collect::<Vec<_>>(), ["5", "6"]);
    assert_eq!(page.changed.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [10, 12], "each with the system message that says it");
    assert_eq!(page.changed[0].1.reactions[0].count, 2);
    let six = &page.changed[1].1;
    assert!(six.deleted.is_some() && six.body.plain().is_empty() && six.attachments.is_empty());
}

#[test]
fn reactors_are_named_and_mine_is_found() {
    let actors: String =
        (0..150).map(|i| format!(r#"{{"actorType":"users","actorId":"u{i}","actorDisplayName":"User {i}"}}"#)).collect::<Vec<_>>().join(",");
    let body = format!(
        r#"{{"ocs":{{"data":{{"👍":[{{"actorType":"guests","actorId":"g","actorDisplayName":"Gus"}},{{"actorType":"users","actorId":"Me","actorDisplayName":"Me\u202e"}}],"😀":[{actors}],"x":[1]}}}}}}"#
    );
    let got = reactors_of(body.as_bytes(), "me").unwrap();
    let thumbs = got.iter().find(|r| r.emoji == "👍").unwrap();
    assert!(thumbs.mine && thumbs.people.len() == 2);
    assert!(matches!(&thumbs.people[0], Sender::Guest { name, .. } if name == "Gus"));
    assert!(matches!(&thumbs.people[1], Sender::User { name, .. } if name == "Me"));
    let party = got.iter().find(|r| r.emoji == "😀").unwrap();
    assert!(!party.mine);
    // 100 people in all.
    assert_eq!(got.iter().map(|r| r.people.len()).sum::<usize>(), 100);
    assert_eq!(got.len(), 2);
    // The counts are of everyone, the names are capped.
    assert_eq!((thumbs.count, party.count), (2, 150));
    assert!(reactors_of(br#"{"ocs":{"data":[]}}"#, "me").unwrap().is_empty());
    assert!(reactors_of(b"junk", "me").is_err());
}

fn change_of(id: i64, text: &str) -> ChatMessage {
    use quatrelle_model::pim::teams::{Block, ChatText, Run};
    let body = ChatText { blocks: vec![Block { runs: vec![Run { text: text.into(), ..Run::default() }], ..Block::default() }] };
    ChatMessage { id: id.to_string(), chat: "abc123".into(), body, ..Default::default() }
}

#[test]
fn the_changes_kept_across_pages_are_bounded_and_the_highest_system_message_wins() {
    let mut kept = std::collections::BTreeMap::new();
    // The newer page first (as the pages are read), then an older one: the newer say stays.
    messages::merge_changes(&mut kept, vec![(90, change_of(5, "newest"))]);
    messages::merge_changes(&mut kept, vec![(40, change_of(5, "older"))]);
    assert_eq!(kept[&5].1.body.plain(), "newest");
    // Whichever the order they come in.
    let mut kept = std::collections::BTreeMap::new();
    messages::merge_changes(&mut kept, vec![(40, change_of(5, "older"))]);
    messages::merge_changes(&mut kept, vec![(90, change_of(5, "newest"))]);
    assert_eq!(kept[&5].1.body.plain(), "newest");
    // Never more than a page's worth of messages kept.
    let mut kept = std::collections::BTreeMap::new();
    for page in 0..20 {
        messages::merge_changes(&mut kept, (0..500).map(|i| (1, change_of(page * 500 + i + 1, "x"))).collect());
    }
    assert!(kept.len() <= messages::MAX_CHANGES, "{}", kept.len());
}

#[test]
fn a_deleted_message_keeps_no_quote_of_its_own() {
    let body = r#"{"ocs":{"meta":{},"data":[{"id":8,"timestamp":1,"messageType":"comment_deleted","message":"x","actorType":"users","actorId":"a",
        "parent":{"id":3,"timestamp":1,"message":"someone else's words","actorType":"users","actorId":"b"}},
        {"id":9,"timestamp":2,"message":"kept","actorType":"users","actorId":"a",
        "parent":{"id":3,"timestamp":1,"message":"someone else's words","actorType":"users","actorId":"b"}}]}}"#;
    let all = messages_of(body.as_bytes(), "abc123").unwrap();
    assert!(all[0].deleted.is_some() && all[0].quoted.is_none(), "{:?}", all[0]);
    assert!(all[1].quoted.is_some(), "a message that isn't deleted keeps its quote");
}

#[test]
fn a_room_whose_last_message_is_only_a_file_previews_the_files_name() {
    let body = |text: &str| {
        format!(
            r#"{{"ocs":{{"meta":{{}},"data":[{{"token":"abc","type":2,"name":"n","lastMessage":{{"id":5,"actorType":"users","actorId":"bob","actorDisplayName":"Bob","timestamp":1793520000,"message":{text},"messageType":"comment","messageParameters":{{"file":{{"type":"file","id":"9","name":"plan.pdf","path":"Talk/plan.pdf"}}}}}}}}]}}}}"#
        )
    };
    let preview = |text: &str| rooms_of(body(text).as_bytes()).unwrap()[0].preview.clone().unwrap().text;
    assert_eq!(preview(r#""{file}""#), "plan.pdf");
    assert_eq!(preview(r#""A caption""#), "A caption");
}

/// A chat answer holding one message whose `{file}` object is `object` (JSON), and the shared
/// files of that message as the window gets them.
fn shared_of(object: &str) -> Vec<quatrelle_model::pim::teams::Attachment> {
    let body = format!(
        r#"{{"ocs":{{"meta":{{}},"data":[{{"id":7,"actorType":"users","actorId":"bob","actorDisplayName":"Bob","timestamp":1793520000,"message":"{{file}}","messageType":"comment","messageParameters":{{"file":{object}}}}}]}}}}"#
    );
    messages_of(body.as_bytes(), "abc123").unwrap().remove(0).attachments
}

/// The preview a message's file has, `None` when it has no right to one.
fn preview_of(object: &str) -> Option<(u32, u32)> {
    use quatrelle_model::pim::teams::Attachment;
    match shared_of(object).first() {
        Some(Attachment::Shared { preview, .. }) => preview.map(|p| (p.width, p.height)),
        other => panic!("{other:?}"),
    }
}

/// A share that asks that its file not be saved says `hide-download`: any yes counts, for it only
/// takes an offer away.
#[test]
fn a_file_that_is_not_to_be_saved_is_read_as_such() {
    use quatrelle_model::pim::teams::Attachment;
    let asks = |extra: &str| {
        let files = shared_of(&format!(r#"{{"type":"file","id":"42","name":"a.pdf","path":"Talk/a.pdf"{extra}}}"#));
        matches!(files[..], [Attachment::Shared { no_save: true, .. }])
    };
    for yes in [r#","hide-download":"yes""#, r#","hide-download":true"#, r#","hide-download":1"#] {
        assert!(asks(yes), "{yes}");
    }
    for no in
        ["", r#","hide-download":"no""#, r#","hide-download":false"#, r#","hide-download":0"#, r#","hide-download":null"#, r#","hide-download":[]"#]
    {
        assert!(!asks(no), "{no}");
    }
}

#[test]
fn a_files_preview_is_read_only_when_the_server_says_yes_for_an_image_of_its_own() {
    let file = |extra: &str| format!(r#"{{"type":"file","id":"42","name":"cat.png","mimetype":"image/png","path":"Talk/cat.png"{extra}}}"#);
    // The flag: absent, `no` and anything else are no preview; `yes` is one.
    assert_eq!(preview_of(&file("")), None);
    assert_eq!(preview_of(&file(r#","preview-available":"no""#)), None);
    assert_eq!(preview_of(&file(r#","preview-available":"YES""#)), None);
    assert_eq!(preview_of(&file(r#","preview-available":true"#)), None);
    assert_eq!(preview_of(&file(r#","preview-available":"yes""#)), Some((0, 0)));
    // The shape: numbers or digits in a string, from 1 to 65535; the rest is no shape (the preview stays).
    let shaped = |w: &str, h: &str| preview_of(&file(&format!(r#","preview-available":"yes","width":{w},"height":{h}"#)));
    assert_eq!(shaped("640", "480"), Some((640, 480)));
    assert_eq!(shaped(r#""640""#, r#""480""#), Some((640, 480)));
    for (w, h) in [("-1", "480"), ("640", "-3"), ("0", "480"), ("640", "0"), ("65536", "480"), ("1e9", "480"), ("99999999999999999999", "480")] {
        assert_eq!(shaped(w, h), Some((0, 0)), "{w} x {h}");
    }
    for (w, h) in [(r#""wide""#, r#""480""#), (r#""6 40""#, "480"), (r#""-5""#, "480"), ("640.5", "480"), ("null", "480"), ("[640]", "480")] {
        assert_eq!(shaped(w, h), Some((0, 0)), "{w} x {h}");
    }
    // One side alone is no shape.
    assert_eq!(preview_of(&file(r#","preview-available":"yes","width":640"#)), Some((0, 0)));
}

#[test]
fn a_file_of_another_server_or_not_an_image_or_with_an_odd_number_has_no_preview() {
    let yes = r#","preview-available":"yes""#;
    let with =
        |id: &str, mime: &str, server: &str| format!(r#"{{"type":"file","id":{id},"name":"a","mimetype":"{mime}","path":"Talk/a"{yes}{server}}}"#);
    assert_eq!(preview_of(&with(r#""42""#, "image/jpeg", "")), Some((0, 0)));
    assert_eq!(preview_of(&with("42", "image/jpeg", "")), Some((0, 0)), "a number is as good as digits in a string");
    // A federated file (it names its server): never.
    assert_eq!(preview_of(&with(r#""42""#, "image/jpeg", r#","server":"https://other.example""#)), None);
    // Not an image.
    assert_eq!(preview_of(&with(r#""42""#, "application/pdf", "")), None);
    assert_eq!(preview_of(&with(r#""42""#, "", "")), None);
    // A number that is not made of digits only, or too long, or none.
    for id in [r#""4a""#, r#""../x""#, r#""""#, r#""12345678901234567890""#, r#""-4""#, r#""4 2""#, "null", "4.5"] {
        assert_eq!(preview_of(&with(id, "image/png", "")), None, "{id}");
    }
}

#[test]
fn a_quote_of_an_image_keeps_its_file_and_shape() {
    let body = r#"{"ocs":{"meta":{},"data":[{"id":8,"actorType":"users","actorId":"ana","actorDisplayName":"Ana","timestamp":1793520001,"message":"nice","messageType":"comment","messageParameters":[],
        "parent":{"id":7,"actorType":"users","actorId":"bob","actorDisplayName":"Bob","timestamp":1793520000,"message":"{file}","messageType":"comment",
        "messageParameters":{"file":{"type":"file","id":"42","name":"cat.png","mimetype":"image/png","preview-available":"yes","width":640,"height":480}}}}]}}"#;
    let message = messages_of(body.as_bytes(), "abc123").unwrap().remove(0);
    let image = message.quoted.and_then(|q| q.image).expect("the quote's image");
    assert_eq!((image.file.as_str(), image.preview.width, image.preview.height), ("42", 640, 480));
    // A quote of words has none.
    let words = body.replace(r#""message":"{file}""#, r#""message":"hello""#).replace(r#""mimetype":"image/png""#, r#""mimetype":"text/plain""#);
    assert!(messages_of(words.as_bytes(), "abc123").unwrap().remove(0).quoted.is_some_and(|q| q.image.is_none()));
}

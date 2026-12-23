// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a server says it offers of files with words, silent messages, messages sent later, what is
//! shared, a room's settings, open rooms, the note to oneself and avatars; and the fake's own word
//! on each: its capability, its fields and its routes go together.

use std::collections::BTreeMap;

use quatrelle_model::pim::talk::{DESCRIPTION_DEFAULT, OpenTo};
use quatrelle_model::pim::teams::MAX_DESCRIPTION;

use super::*;
use crate::fake_nextcloud::{Attachments, Avatars, ChatRoom, Doors, FakeLater, FakePreview, Files, RuleBook, Scheduling, SharedLists, ThreadBook};

/// Each capability, its feature, and where it is read.
type Offer = (&'static str, fn(&NextcloudCaps) -> bool);

const OFFERS: [Offer; 14] = [
    ("media-caption", |c| c.captions),
    ("silent-send", |c| c.silent),
    ("scheduled-messages", |c| c.later),
    ("rich-object-list-media", |c| c.shared_items),
    ("note-to-self", |c| c.note),
    ("avatar", |c| c.avatars),
    ("read-only-rooms", |c| c.read_only_rooms),
    ("webinary-lobby", |c| c.lobby),
    ("message-expiration", |c| c.expiration),
    ("mention-permissions", |c| c.mention_rules),
    ("listable-rooms", |c| c.open_rooms),
    ("conversation-creation-password", |c| c.room_password),
    ("chat-permission", |c| c.chat_permission),
    ("threads", |c| c.threads),
];

fn serving(chat: Chat) -> Server {
    fake_nextcloud::serve(Data { chat: Chat { caps: true, ..chat }, ..Data::default() })
}

/// Each is read from its own feature: the server that lacks one lacks that one alone.
#[test]
fn each_offer_is_read_from_its_own_feature() {
    let caps = |off: Vec<&'static str>| signed_in(&serving(Chat { features_off: off, ..Chat::default() })).capabilities().unwrap();
    let all = caps(Vec::new());
    assert!(OFFERS.iter().all(|(_, read)| read(&all)));
    for (off, _) in OFFERS {
        let lacking: Vec<&str> = OFFERS.iter().filter(|(_, read)| !read(&caps(vec![off]))).map(|(name, _)| *name).collect();
        assert_eq!(lacking, [off]);
    }
    // Without Talk, or without its chat's features, nothing is offered.
    for data in [Data { no_talk: true, chat: Chat { caps: true, ..Chat::default() }, ..Data::default() }, Data::default()] {
        let none = signed_in(&fake_nextcloud::serve(data)).capabilities().unwrap();
        assert!(OFFERS.iter().all(|(_, read)| !read(&none)) && !none.force_passwords);
    }
}

/// The settings of the conversations, as hostile as any answer: a length within what Quatrelle
/// takes, passwords forced only by a plain `true`.
#[test]
fn what_the_server_wants_of_a_conversation_is_bounded() {
    let server = serving(Chat { force_passwords: true, description_max: Some(1_000), ..Chat::default() });
    let caps = signed_in(&server).capabilities().unwrap();
    assert!(caps.force_passwords && caps.description_max == 1_000);
    let caps = signed_in(&serving(Chat::default())).capabilities().unwrap();
    assert!(!caps.force_passwords && caps.description_max == DESCRIPTION_DEFAULT);
    let most = u32::try_from(MAX_DESCRIPTION).unwrap();
    for (said, read) in [
        (json!(0), DESCRIPTION_DEFAULT),
        (json!(-5), DESCRIPTION_DEFAULT),
        (json!("900"), DESCRIPTION_DEFAULT),
        (json!(1), 1),
        (json!(u64::MAX), most),
        (json!(2.5), DESCRIPTION_DEFAULT),
    ] {
        let config = json!({"conversations": {"description-length": said, "force-passwords": "yes"}});
        let spreed = json!({"features": ["conversation-v4"], "config": config});
        answer_next(&server, 200, json!({"ocs": {"meta": {}, "data": {"capabilities": {"spreed": spreed}}}}).to_string());
        let caps = signed_in(&server).capabilities().unwrap();
        assert_eq!((caps.description_max, caps.force_passwords), (read, false), "{said}");
    }
}

/// A call of each new route of the fake, by the feature it needs (none: it is always there).
const ROUTES: [(&str, &str, &str, &[(&str, &str)]); 14] = [
    ("scheduled-messages", "GET", "v1/chat/abc123/schedule", &[]),
    ("rich-object-list-media", "GET", "v1/chat/abc123/share/overview", &[("limit", "7")]),
    ("rich-object-list-media", "GET", "v1/chat/abc123/share", &[("objectType", "file")]),
    ("read-only-rooms", "PUT", "v4/room/abc123/read-only", &[("state", "1")]),
    ("webinary-lobby", "PUT", "v4/room/abc123/webinar/lobby", &[("state", "1")]),
    ("message-expiration", "POST", "v4/room/abc123/message-expiration", &[("seconds", "3600")]),
    ("mention-permissions", "PUT", "v4/room/abc123/mention-permissions", &[("mentionPermissions", "1")]),
    ("listable-rooms", "PUT", "v4/room/abc123/listable", &[("scope", "1")]),
    ("listable-rooms", "GET", "v4/listed-room", &[("searchTerm", "")]),
    ("note-to-self", "GET", "v4/room/note-to-self", &[]),
    ("threads", "GET", "v1/chat/abc123/threads/recent", &[("limit", "50")]),
    ("threads", "GET", "v1/chat/subscribed-threads", &[("limit", "100"), ("offset", "0")]),
    ("", "POST", "v4/room/abc123/public", &[]),
    ("", "PUT", "v4/room/abc123/password", &[("password", "s3same!")]),
];

fn moderated() -> ChatRoom {
    ChatRoom { participant_type: 1, ..ChatRoom::new("abc123", "Budget", 3) }
}

fn status(server: &Server, method: &str, path: &str, fields: &[(&str, &str)]) -> u16 {
    match signed_in(server).ocs(method, &format!("apps/spreed/api/{path}"), fields, Duration::from_secs(60)) {
        Ok(a) => a.status,
        Err(NextcloudError::Refused { status, .. }) => status,
        Err(e) => panic!("{method} {path}: {e:?}"),
    }
}

/// Each route is there with its feature and nowhere without it, and answers as a test asks it to.
#[test]
fn the_fake_has_a_route_for_each_offer() {
    for (feature, method, path, fields) in ROUTES {
        let server = serving(Chat { rooms: vec![moderated()], ..Chat::default() });
        assert!(!matches!(status(&server, method, path, fields), 404 | 405), "{method} {path}");
        if !feature.is_empty() {
            let without = serving(Chat { rooms: vec![moderated()], features_off: vec![feature], ..Chat::default() });
            assert_eq!(status(&without, method, path, fields), 404, "{method} {path}");
        }
        let refusing = serving(Chat {
            rooms: vec![moderated()],
            scheduling: Scheduling { refuse_next: Some((418, "message")), ..Scheduling::default() },
            shared: SharedLists { refuse_next: Some(418) },
            rules: RuleBook { refuse_next: Some((418, "forced")), ..RuleBook::default() },
            doors: Doors { refuse_next: Some(418), ..Doors::default() },
            threads: ThreadBook { refuse_next: Some((418, "level")), ..ThreadBook::default() },
            ..Chat::default()
        });
        assert_eq!(status(&refusing, method, path, fields), 418, "{method} {path}");
        // A password sent is never in the log a test reads.
        assert!(!format!("{:?}", refusing.calls()).contains("s3same!"));
    }
    // The settings are for who moderates the room.
    let user = serving(Chat { rooms: vec![ChatRoom { participant_type: 3, ..moderated() }], ..Chat::default() });
    assert_eq!(status(&user, "PUT", "v4/room/abc123/read-only", &[("state", "1")]), 403);
    // A server set to keep the files together says so of the two calls that keep them apart.
    let files = Files { attachments: Attachments { refuse_next: Some(507), ..Attachments::default() }, ..Files::default() };
    let chat = Chat { caps: true, no_subfolders: true, rooms: vec![moderated()], ..Chat::default() };
    let flat = fake_nextcloud::serve(Data { chat, dav: files, ..Data::default() });
    let folder = "v1/chat/abc123/attachment/folder";
    assert_eq!((status(&flat, "POST", folder, &[]), status(&flat, "POST", folder, &[])), (507, 501));
    assert_eq!(status(&flat, "POST", "v1/chat/abc123/attachment", &[]), 501);
}

/// An avatar comes as it was put there, whatever it is.
#[test]
fn the_fake_gives_an_avatar_as_it_is() {
    let given = BTreeMap::from([("abc123".to_string(), FakePreview::found("image/svg+xml", b"<svg/>".to_vec()))]);
    let server = serving(Chat { rooms: vec![moderated()], avatars: Avatars { given }, ..Chat::default() });
    let got = signed_in(&server).ocs("GET", "apps/spreed/api/v1/room/abc123/avatar", &[], Duration::from_secs(60)).unwrap();
    assert_eq!((got.header("Content-Type"), got.body.as_slice()), (Some("image/svg+xml"), b"<svg/>".as_slice()));
    assert_eq!(status(&server, "GET", "v1/room/none1234/avatar", &[]), 404);
    server.data.lock().unwrap().chat.features_off = vec!["avatar"];
    assert_eq!(status(&server, "GET", "v1/room/abc123/avatar", &[]), 404);
}

/// A room says what it is set to, and nothing of what its server lacks.
#[test]
fn a_room_says_what_it_is_set_to_as_far_as_its_server_can() {
    let room = || ChatRoom {
        password: "s3same!".into(),
        lobby: true,
        lobby_until: 1_800_000_000,
        expire_after: 3_600,
        mention_permissions: 1,
        listable: 2,
        attributes: 2,
        object: ("event".into(), "1".into()),
        permissions: 127,
        laters: vec![FakeLater::new("18446744073709551615", "Hello", 1_800_000_000)],
        avatar_version: "d1f0a2".into(),
        custom_avatar: true,
        ..moderated()
    };
    let read = |off: Vec<&'static str>| {
        let server = serving(Chat { rooms: vec![room()], features_off: off, ..Chat::default() });
        signed_in(&server).talk_rooms(None, false).unwrap().rooms.remove(0)
    };
    let all = read(Vec::new());
    assert_eq!((all.has_password, all.lobby_until, all.expire_after, all.mentions_moderators), (true, 1_800_000_000, 3_600, true));
    assert_eq!((all.open_to, all.scheduled, all.avatar.as_str(), all.custom_avatar), (OpenTo::Everyone, 1, "d1f0a2", true));
    assert!(all.preserved() && !all.can_write(true) && all.pictured(true));
    let old = read(OFFERS.iter().map(|(name, _)| *name).collect());
    assert_eq!((old.lobby_until, old.expire_after, old.mentions_moderators, old.open_to), (0, 0, false, OpenTo::Participants));
    assert_eq!((old.scheduled, old.pictured(true), old.has_password), (0, false, true));
}

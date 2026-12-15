// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;
use crate::ical::is_meeting_link;
use crate::pim::teams::{Attachment, ChatRow, Sender};
use crate::{Event as AnyEvent, Job as AnyJob, NextcloudCaps, attachments_folder_or_default};

#[test]
fn tokens_are_ascii_words_of_one_to_64() {
    assert!(valid_token("abc123XY"));
    assert!(!valid_token("../x"));
    assert!(!valid_token(""));
    assert!(!valid_token(&"a".repeat(65)));
    assert!(valid_token(&"a".repeat(64)));
    assert!(!valid_token("é"));
}

#[test]
fn a_row_id_splits_back_and_refuses_what_isnt_one() {
    assert_eq!(split_row_id(&row_id("acc-1", "k9z")), Some(("acc-1", "k9z")));
    assert_eq!(split_row_id("bad id@x"), None);
    assert_eq!(split_row_id("k9z@"), None);
    assert_eq!(split_row_id("nothing"), None);
}

#[test]
fn room_types_become_kinds() {
    assert_eq!(kind_of(1), Some(ChatKind::OneOnOne));
    assert_eq!(kind_of(2), Some(ChatKind::Group));
    assert_eq!(kind_of(5), Some(ChatKind::Group));
    assert_eq!(kind_of(3), Some(ChatKind::Public));
    assert_eq!(kind_of(6), Some(ChatKind::NoteToSelf));
    assert_eq!(kind_of(4), None);
    assert!(matches!(kind_of(99), Some(ChatKind::Other { .. })));
    assert!(matches!(kind_of(-1), Some(ChatKind::Other { .. })));
}

#[test]
fn a_call_link_is_a_meeting_link() {
    assert_eq!(call_link("https://cloud.example", "k9z"), "https://cloud.example/call/k9z");
    assert_eq!(call_link("https://cloud.example/", "k9z"), "https://cloud.example/call/k9z");
    // Talk's own tokens are 8 characters or more (the meeting link wants 4 to 30 lower case).
    assert!(is_meeting_link(&call_link("https://cloud.example", "k9zabc12")));
}

#[test]
fn what_was_written_before_talk_reads_back_the_same() {
    let user: Sender = serde_json::from_str(r#"{"from":"user","id":"u","name":"Ana","identity_type":null,"tenant_id":null}"#).unwrap();
    assert_eq!(user, Sender::User { id: "u".into(), name: "Ana".into(), identity_type: None, tenant_id: None });
    let row: ChatRow = serde_json::from_str(
        r#"{"id":"c","name":"N","kind":{"kind":"group"},"last_line":"","last_external":false,"at":null,"unread":0,"hidden":false,"left":false,"unreadable":false,"external":false,"members":3,"person":null}"#,
    )
    .unwrap();
    assert!(!row.call && !row.federated && row.source.is_none());
    assert_eq!(row.kind, ChatKind::Group);
    let caps: NextcloudCaps = serde_json::from_str(r#"{"talk":true,"event_rooms":false}"#).unwrap();
    assert!(caps.talk);
    assert_eq!(caps.max_length, 32_000);
    assert_eq!(caps.attachments_folder, "/Talk");
}

#[test]
fn new_senders_and_attachments_round_trip() {
    let senders = [
        Sender::Guest { id: "g".into(), name: "Guest".into() },
        Sender::Federated { id: "f".into(), name: "Fay".into(), server: "https://other.example".into() },
        Sender::Deleted,
    ];
    for s in senders {
        assert_eq!(serde_json::from_str::<Sender>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    }
    let a = Attachment::Shared {
        id: "1".into(),
        name: "a.odt".into(),
        path: Some("Talk/a.odt".into()),
        link: Some("https://cloud.example/f/1".into()),
        size: Some(9),
        mime: Some("application/vnd.oasis.opendocument.text".into()),
    };
    assert_eq!(serde_json::from_str::<Attachment>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
}

#[test]
fn jobs_and_events_round_trip_through_the_common_enums() {
    let job = AnyJob::Talk { job: Job::Send { account: "a".into(), room: "k9z".into(), local: "l1".into(), text: "hi".into(), reply_to: None } };
    assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    let ev = AnyEvent::Talk {
        event: Event::Rooms {
            account: "a".into(),
            rooms: vec![TalkRoom { token: "k9z".into(), ..Default::default() }],
            invitations: vec![],
            full: true,
        },
    };
    assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&ev).unwrap()).unwrap(), ev);
    // A send written before replies existed, and the new jobs, read back.
    let old = r#"{"talk":"send","account":"a","room":"k9z","local":"l1","text":"hi"}"#;
    assert!(matches!(serde_json::from_str::<Job>(old), Ok(Job::Send { reply_to: None, .. })));
    let change = Job::Change {
        account: "a".into(),
        room: "k9z".into(),
        local: "g".into(),
        what: crate::pim::teams::OutKind::Edit { message: "5".into(), created: 0 },
        text: "t".into(),
    };
    assert_eq!(serde_json::from_str::<Job>(&serde_json::to_string(&change).unwrap()).unwrap(), change);
    let made = Event::Created { account: "a".into(), ask: 1, created: Err("no".into()) };
    assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&made).unwrap()).unwrap(), made);
}

#[test]
fn the_attachments_folder_falls_back_to_the_default() {
    assert_eq!(attachments_folder_or_default("/Pièces"), "/Pièces");
    assert_eq!(attachments_folder_or_default("/Talk"), "/Talk");
    for bad in ["", "/a/../b", "..", "/a\nb", "/a\u{0}b", &"x".repeat(256)] {
        assert_eq!(attachments_folder_or_default(bad), "/Talk", "{bad:?}");
    }
    assert_eq!(attachments_folder_or_default(&"x".repeat(255)).len(), 255);
}

#[test]
fn iso_seconds_reads_utc_and_offsets() {
    let utc = iso_seconds("2026-12-14T10:00:00Z");
    assert!(utc.is_some());
    assert_eq!(iso_seconds("2026-12-14T10:00:00+00:00"), utc);
    assert_eq!(iso_seconds("2026-12-14T11:00:00+01:00"), utc);
    assert_eq!(iso_seconds("2026-12-14T10:00:00.250Z"), utc);
    assert_eq!(iso_seconds("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(iso_seconds("2026-12-14T10:00:00Z"), Some(1_797_242_400));
    assert_eq!(iso_seconds("9999-99-99T10:00:00Z"), None);
    assert_eq!(iso_seconds("hier"), None);
    assert_eq!(iso_seconds("2026-12-14T10:00:00"), None);
    assert_eq!(iso_seconds("1969-12-31T23:59:59Z"), None);
    assert_eq!(iso_seconds(""), None);
}

#[test]
fn kinds_map_to_presence_and_unknown_is_none() {
    use crate::pim::teams::Presence;
    let all = [
        ("online", StatusKind::Online, Presence::Available),
        ("away", StatusKind::Away, Presence::Away),
        ("dnd", StatusKind::Dnd, Presence::DoNotDisturb),
        ("busy", StatusKind::Busy, Presence::Busy),
        ("invisible", StatusKind::Invisible, Presence::Offline),
        ("offline", StatusKind::Offline, Presence::Offline),
    ];
    for (word, kind, presence) in all {
        assert_eq!(StatusKind::of_server(word), Some(kind), "{word}");
        assert_eq!(kind.code(), word);
        assert_eq!(kind.presence(), presence, "{word}");
    }
    // A word nobody knows draws no dot: it is never taken for "offline".
    for word in ["weird", "", "ONLINE", "online ", "\u{202E}online"] {
        assert_eq!(StatusKind::of_server(word), None, "{word:?}");
    }
    // Only these four can be chosen.
    let settable: Vec<_> = all.iter().filter(|(_, k, _)| k.settable()).map(|(w, _, _)| *w).collect();
    assert_eq!(settable, ["online", "away", "dnd", "invisible"]);
    assert_eq!(StatusKind::default(), StatusKind::Online);
}

#[test]
fn an_expired_message_is_not_shown() {
    let status = |message: &str, clear_at: i64| TalkStatus { kind: StatusKind::Dnd, icon: "📅".into(), message: message.into(), clear_at };
    // Never clearing, or not yet.
    assert_eq!(status("In a meeting", 0).shown_message(1_000), Some(("📅", "In a meeting")));
    assert_eq!(status("In a meeting", 1_001).shown_message(1_000), Some(("📅", "In a meeting")));
    // Past, or just now: the server may still say it, the screen doesn't show it.
    assert_eq!(status("In a meeting", 1_000).shown_message(1_000), None);
    assert_eq!(status("In a meeting", 999).shown_message(1_000), None);
    // No text, no message (an icon alone isn't one).
    assert_eq!(status("", 0).shown_message(1_000), None);
    // A time far in the future never overflows anything.
    assert!(status("x", i64::MAX).shown_message(i64::MAX - 1).is_some());
}

#[test]
fn what_was_written_before_presence_reads_back_the_same() {
    let room: TalkRoom = serde_json::from_str(
        r#"{"token":"k9z","name":"N","kind":{"kind":"group"},"readOnly":false,"call":false,"federated":false,"lobby":false,"notificationLevel":1,"lastRead":0,"unread":0,"mentioned":false,"lastActivity":0,"preview":null}"#,
    )
    .unwrap();
    assert_eq!((room.status, room.participants), (None, 0));
    let with = TalkRoom {
        token: "k9z".into(),
        status: Some(TalkStatus { kind: StatusKind::Away, ..Default::default() }),
        participants: 2,
        ..Default::default()
    };
    assert_eq!(serde_json::from_str::<TalkRoom>(&serde_json::to_string(&with).unwrap()).unwrap(), with);
    let ev = Event::People {
        account: "a".into(),
        room: "k9z".into(),
        people: vec![TalkPerson { who: Sender::Guest { id: "g".into(), name: "G".into() }, status: None }],
    };
    assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&ev).unwrap()).unwrap(), ev);
}

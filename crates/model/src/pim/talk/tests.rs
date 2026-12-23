// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;
use crate::ical::is_meeting_link;
use crate::pim::teams::{Attachment, ChatMessage, ChatRow, Fresh, Outgoing, Quote, QuotedImage, Sender, SharedPreview, ThreadMark, ThreadSummary};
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
        preview: None,
        audio: false,
        voice: true,
        no_save: false,
    };
    assert_eq!(serde_json::from_str::<Attachment>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
    // One written before previews existed reads back without one, and one with a preview round trips.
    let old = r#"{"type":"shared","id":"1","name":"a.png","path":null,"link":null,"size":null,"mime":"image/png"}"#;
    assert!(matches!(serde_json::from_str::<Attachment>(old), Ok(Attachment::Shared { preview: None, .. })));
    let b = Attachment::Shared {
        id: "1".into(),
        name: "a.png".into(),
        path: None,
        link: None,
        size: None,
        mime: Some("image/png".into()),
        preview: Some(SharedPreview { width: 640, height: 480 }),
        audio: false,
        voice: false,
        no_save: false,
    };
    assert_eq!(serde_json::from_str::<Attachment>(&serde_json::to_string(&b).unwrap()).unwrap(), b);
}

#[test]
fn a_preview_is_asked_and_answered_through_the_common_enums() {
    let job = AnyJob::Talk { job: Job::Preview { account: "a".into(), room: "k9z".into(), file: "42".into() } };
    assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    for answer in [PreviewAnswer::Bytes { bytes: vec![0, 255, 7] }, PreviewAnswer::Refused, PreviewAnswer::Later] {
        let ev = AnyEvent::Talk { event: Event::Preview { account: "a".into(), room: "k9z".into(), file: "42".into(), answer } };
        assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&ev).unwrap()).unwrap(), ev);
    }
    // A quote without an image (written before) reads back without one.
    let written = serde_json::to_string(&Quote::default()).unwrap();
    assert!(!written.contains("image"), "{written}");
    assert!(serde_json::from_str::<Quote>(&written).is_ok_and(|q| q.image.is_none()));
    let with = Quote { image: Some(QuotedImage { file: "7".into(), preview: SharedPreview { width: 3, height: 2 } }), ..Default::default() };
    assert_eq!(serde_json::from_str::<Quote>(&serde_json::to_string(&with).unwrap()).unwrap(), with);
}

#[test]
fn a_file_has_a_preview_only_from_its_own_server_as_an_image_with_a_plain_number() {
    let file = RichObject {
        key: "file".into(),
        kind: "file".into(),
        id: "42".into(),
        name: "cat.png".into(),
        mime: Some("IMAGE/PNG".into()),
        preview: true,
        width: Some(640),
        height: Some(480),
        ..Default::default()
    };
    assert_eq!(preview_of(&file), Some(SharedPreview { width: 640, height: 480 }));
    // A shape gone wrong keeps the preview and loses the shape; a side alone is no shape.
    assert_eq!(preview_of(&RichObject { width: Some(MAX_SIDE + 1), ..file.clone() }), Some(SharedPreview::default()));
    assert_eq!(preview_of(&RichObject { height: None, ..file.clone() }), Some(SharedPreview::default()));
    assert_eq!(preview_of(&RichObject { width: Some(0), ..file.clone() }), Some(SharedPreview::default()));
    // No preview of: a file of another server, a server that has none, a document, a file that
    // isn't one, a number that isn't a number.
    assert_eq!(preview_of(&RichObject { server: Some("https://far.example".into()), ..file.clone() }), None);
    assert_eq!(preview_of(&RichObject { preview: false, ..file.clone() }), None);
    assert_eq!(preview_of(&RichObject { mime: Some("application/pdf".into()), ..file.clone() }), None);
    assert_eq!(preview_of(&RichObject { mime: None, ..file.clone() }), None);
    assert_eq!(preview_of(&RichObject { kind: "user".into(), ..file.clone() }), None);
    for id in ["", "4a", "../x", "-1", " 1", "12345678901234567890"] {
        assert_eq!(preview_of(&RichObject { id: id.into(), ..file.clone() }), None, "{id:?}");
    }
    assert!(file_number_ok("1") && file_number_ok("9223372036854775807") && !file_number_ok("0x1"));
}

#[test]
fn jobs_and_events_round_trip_through_the_common_enums() {
    let job =
        AnyJob::Talk { job: Job::Send { account: "a".into(), room: "k9z".into(), local: "l1".into(), text: "hi".into(), place: Place::default() } };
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
    // A send written before there was a place, and the new jobs, read back.
    let old = r#"{"talk":"send","account":"a","room":"k9z","local":"l1","text":"hi"}"#;
    assert!(matches!(serde_json::from_str::<Job>(old), Ok(Job::Send { place, .. }) if place == Place::default()));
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
    assert_eq!(room.status, None);
    let with = TalkRoom { token: "k9z".into(), status: Some(TalkStatus { kind: StatusKind::Away, ..Default::default() }), ..Default::default() };
    assert_eq!(serde_json::from_str::<TalkRoom>(&serde_json::to_string(&with).unwrap()).unwrap(), with);
    let ev = Event::People {
        account: "a".into(),
        room: "k9z".into(),
        people: vec![TalkPerson { who: Sender::Guest { id: "g".into(), name: "G".into() }, status: None }],
        count: 150,
    };
    assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&ev).unwrap()).unwrap(), ev);
}

mod own {
    use super::super::{ClearAfter, StatusChange, StatusKind};
    use crate::dates::Clock;
    use crate::zone::Zone;

    /// Tuesday 2026-12-15, 10:00 at +01:00.
    const TUESDAY: i64 = 1_797_325_200;

    fn paris(now: i64) -> Clock {
        Clock::new(now, 3600).in_zone(Zone::named("Europe/Paris"))
    }

    #[test]
    fn clear_after_follows_the_local_calendar() {
        let clock = Clock::new(TUESDAY, 3600);
        assert_eq!(ClearAfter::Never.at(&clock), 0);
        assert_eq!(ClearAfter::Minutes(30).at(&clock), TUESDAY + 1_800);
        // The next local midnight, and the next Monday's.
        assert_eq!(ClearAfter::Today.at(&clock), 1_797_375_600);
        assert_eq!(ClearAfter::Week.at(&clock), 1_797_807_600);
        // A Sunday: the next day's midnight is a Monday's.
        let sunday = Clock::new(1_797_757_200, 3600);
        assert_eq!(ClearAfter::Week.at(&sunday), 1_797_807_600);
        // A Monday: the one after (the one now is gone).
        let monday = Clock::new(1_797_843_600, 3600);
        assert_eq!(ClearAfter::Week.at(&monday), 1_797_807_600 + 7 * 86_400);
        // At 23:59 "today" is a minute away.
        let late = Clock::new(1_797_375_540, 3600);
        assert_eq!(ClearAfter::Today.at(&late), 1_797_375_600);
        // The same instant where it is already Wednesday (+02:00): the midnight is Thursday's.
        let east = Clock::new(1_797_375_540, 2 * 3600);
        assert_eq!(ClearAfter::Today.at(&east), 1_797_458_400);
    }

    #[test]
    fn a_week_across_the_change_of_hour_still_ends_at_a_local_midnight() {
        // Thursday 2026-03-26 10:00 in Paris: the clocks go forward on the Sunday, so Monday's
        // midnight is 22:00 UTC the evening before, not 23:00.
        let clock = paris(1_774_515_600);
        assert_eq!(ClearAfter::Week.at(&clock), 1_774_821_600);
        // Saturday the 28th: midnight comes before the change (+01:00); Sunday the 29th, after it.
        assert_eq!(ClearAfter::Today.at(&paris(1_774_688_400)), 1_774_738_800);
        assert_eq!(ClearAfter::Today.at(&paris(1_774_771_200)), 1_774_821_600);
    }

    #[test]
    fn a_status_kind_is_sent_only_when_settable() {
        for kind in [StatusKind::Online, StatusKind::Away, StatusKind::Dnd, StatusKind::Invisible] {
            assert!(kind.settable(), "{kind:?}");
        }
        for kind in [StatusKind::Busy, StatusKind::Offline] {
            assert!(!kind.settable(), "{kind:?}");
        }
        // What is sent is the word the server knows, and it reads back as the same kind.
        for kind in [StatusKind::Online, StatusKind::Away, StatusKind::Dnd, StatusKind::Invisible] {
            assert_eq!(StatusKind::of_server(kind.code()), Some(kind));
        }
    }

    #[test]
    fn a_change_round_trips_through_json() {
        for change in [
            StatusChange::Kind(StatusKind::Dnd),
            StatusChange::Predefined { id: "meeting".into(), clear_at: 5 },
            StatusChange::Custom { icon: "x".into(), text: "t".into(), clear_at: 0 },
            StatusChange::ClearMessage,
        ] {
            let back: StatusChange = serde_json::from_str(&serde_json::to_string(&change).unwrap()).unwrap();
            assert_eq!(back, change);
        }
    }
}

#[test]
fn term_ok_bounds() {
    assert!(!term_ok(""));
    assert!(!term_ok("a"));
    assert!(!term_ok(" a "));
    assert!(!term_ok("   "));
    assert!(term_ok("ab"));
    assert!(term_ok(" ab "));
    assert!(term_ok("é\u{e9}"));
    assert!(term_ok(&"é".repeat(SEARCH_MAX)));
    assert!(!term_ok(&"é".repeat(SEARCH_MAX + 1)));
    assert!(!term_ok("ab\ncd"));
    assert!(!term_ok("ab\u{0}"));
    assert!(term_ok("a&b=c#d+%"));
}

#[test]
fn a_cursor_is_a_short_plain_word() {
    assert!(cursor_ok("20"));
    assert!(cursor_ok("a.b_c:d-E9"));
    assert!(cursor_ok(&"x".repeat(CURSOR_MAX)));
    assert!(!cursor_ok(&"x".repeat(CURSOR_MAX + 1)));
    for bad in ["", " ", "a b", "a/b", "a?b", "a&b", "é", "a\n", "../x", "%20"] {
        assert!(!cursor_ok(bad), "{bad:?}");
    }
}

#[test]
fn talk_push_events_round_trip() {
    let push = Event::Push { account: "a".into(), state: PushState::NotOffered };
    let json = serde_json::to_string(&push).unwrap();
    assert!(json.contains(r#""state":"notOffered""#), "{json}");
    assert_eq!(serde_json::from_str::<Event>(&json).unwrap(), push);
    let files = Event::FilesChanged { account: "a".into() };
    assert_eq!(serde_json::from_str::<Event>(&serde_json::to_string(&files).unwrap()).unwrap(), files);
    let any = AnyEvent::Talk { event: push };
    assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&any).unwrap()).unwrap(), any);
}

/// What a poll and a voice message ask and answer goes through the common enums; a message kept by
/// a Quatrelle that knew neither reads back as it was.
#[test]
fn polls_and_sounds_go_through_the_common_enums() {
    let (account, room) = ("a".to_string(), "k9z".to_string());
    let made = NewPoll { question: "Which day?".into(), options: vec!["Monday".into(), "Tuesday".into()], anonymous: true, multiple: false };
    for job in [
        Job::Poll { account: account.clone(), room: room.clone(), poll: 7 },
        Job::MakePoll { account: account.clone(), room: room.clone(), ask: 1, poll: made, place: Default::default() },
        Job::Vote { account: account.clone(), room: room.clone(), ask: 2, poll: 7, options: vec![0, 1] },
        Job::ClosePoll { account: account.clone(), room: room.clone(), ask: 3, poll: 7 },
        Job::Voice { account: account.clone(), room: room.clone(), ask: 4, file: "/tmp/a.wav".into(), place: Place::answering(Some(5)) },
        Job::Listen { account: account.clone(), room: room.clone(), ask: 5, path: "/Talk/a.mp3".into(), size: Some(9) },
    ] {
        let job = AnyJob::Talk { job };
        assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    }
    let poll = TalkPoll {
        id: 7,
        question: "Which day?".into(),
        options: vec!["Monday".into(), "Tuesday".into()],
        votes: Some(vec![1, 0]),
        voters: Some(1),
        author: Sender::User { id: "ana".into(), name: "Ana Exemple".into(), identity_type: None, tenant_id: None },
        max_votes: 1,
        mine: vec![0],
        details: vec![(0, Sender::Guest { id: "g".into(), name: "Eve".into() })],
        ..TalkPoll::default()
    };
    for event in [
        Event::Poll { account: account.clone(), room: room.clone(), poll },
        Event::PollDone { account: account.clone(), ask: 1, error: Some(POLL_MAYBE.into()) },
        Event::PollGone { account: account.clone(), room, poll: 7 },
        Event::VoiceSent { account: account.clone(), ask: 4, error: None },
        Event::ServerTime { account: account.clone(), ahead: -60 },
        Event::Heard { account, ask: 5, result: Ok(vec![0, 255]) },
    ] {
        let event = AnyEvent::Talk { event };
        assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&event).unwrap()).unwrap(), event);
    }
}

#[test]
fn a_shared_sound_and_a_poll_are_kept_and_an_old_copy_reads_back_without_them() {
    let old = r#"{"type":"shared","id":"1","name":"a.mp3","path":null,"link":null,"size":null,"mime":"audio/mpeg"}"#;
    assert!(matches!(serde_json::from_str::<Attachment>(old), Ok(Attachment::Shared { audio: false, voice: false, no_save: false, .. })));
    let file = Attachment::Shared {
        id: "1".into(),
        name: "a.odt".into(),
        path: None,
        link: None,
        size: None,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    };
    // One that is neither is written as it always was: an older Quatrelle reads the same copy.
    let written = serde_json::to_string(&file).unwrap();
    assert!(!written.contains("audio") && !written.contains("voice") && !written.contains("no_save"), "{written}");
    let poll = Attachment::Poll { id: "7".into(), question: "Which day?".into() };
    assert_eq!(serde_json::from_str::<Attachment>(&serde_json::to_string(&poll).unwrap()).unwrap(), poll);
    let m = ChatMessage { attachments: vec![poll], ..ChatMessage::default() };
    assert_eq!(m.plain_or_files(), "Which day?", "the list and a quote say its question");
}

/// What is asked and answered of the people of a conversation goes through the common enums.
#[test]
fn the_people_of_a_conversation_go_through_the_common_enums() {
    let (account, room) = ("a".to_string(), "k9z".to_string());
    let ana = pick_of(TalkSource::User, "ana", "Ana Exemple", "studio").unwrap();
    let new = NewRoom { people: vec![ana.clone()], name: "Roof quote".into() };
    for job in [
        Job::Find { account: account.clone(), ask: 1, query: "an".into(), room: None },
        Job::StartRoom { account: account.clone(), ask: 2, room: new, local: "l".into(), text: "Hello".into() },
        Job::Members { account: account.clone(), room: room.clone(), ask: 3 },
        Job::AddPeople { account: account.clone(), room: room.clone(), ask: 4, people: vec![ana.clone()] },
        Job::RemoveMember { account: account.clone(), room: room.clone(), ask: 5, attendee: 9 },
        Job::SetModerator { account: account.clone(), room: room.clone(), ask: 6, attendee: 9, on: true },
    ] {
        let job = AnyJob::Talk { job };
        assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    }
    let member = TalkMember { attendee: 9, source: TalkSource::User, id: "ana".into(), name: "Ana Exemple".into(), role: TalkRole::of(2), me: true };
    let started = StartedRoom { room: TalkRoom { token: room.clone(), ..TalkRoom::default() }, left: vec![(ana.clone(), Left::Banned)], sent: true };
    let refused = Left::Refused { status: 403 };
    for event in [
        Event::FoundPeople { account: account.clone(), ask: 1, people: vec![ana.clone()], failed: false },
        Event::RoomStarted { account: account.clone(), ask: 2, result: Ok(Box::new(started)) },
        Event::RoomStarted { account: account.clone(), ask: 2, result: Err(NotStarted::Refused { status: 403 }) },
        Event::MembersRead { account: account.clone(), room: room.clone(), ask: 3, result: Ok((vec![member], true)) },
        Event::MembersRead { account: account.clone(), room: room.clone(), ask: 3, result: Err(MEMBERS_HIDDEN.into()) },
        Event::PeopleAdded { account: account.clone(), room: room.clone(), ask: 4, left: vec![(ana, refused)], opened: true },
        Event::MemberChanged { account, room, ask: 5, error: Some(MemberError::LastModerator) },
    ] {
        let event = AnyEvent::Talk { event };
        assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&event).unwrap()).unwrap(), event);
    }
    // A server's capabilities kept before these existed: groups can be made until it says not.
    let old: NextcloudCaps = serde_json::from_str(r#"{"talk":true}"#).unwrap();
    assert!(old.create_groups && !old.create_all && !old.invite_groups && !old.teams && !old.invite_servers);
}

/// What is asked and answered of the files, the scheduled messages, what is shared, the settings,
/// the open conversations and the avatars goes through the common enums.
#[test]
fn the_second_delivery_goes_through_the_common_enums() {
    let (account, room) = ("a".to_string(), "k9z".to_string());
    let silent = Place { reply_to: Some(5), silent: true, ..Place::default() };
    let later = NewLater { text: "Hello".into(), at: 1_800_000_000, place: silent.clone() };
    let parcel = NewParcel { files: vec!["/home/ana/plan.pdf".into()], caption: "The plan".into(), place: silent.clone(), ..NewParcel::default() };
    for job in [
        Job::Attach { account: account.clone(), room: room.clone(), ask: 1, file: "/a".into(), place: silent },
        Job::Parcel { account: account.clone(), room: room.clone(), ask: 2, parcel },
        Job::Laters { account: account.clone(), room: room.clone(), ask: 3 },
        Job::MakeLater { account: account.clone(), room: room.clone(), ask: 4, later: later.clone() },
        Job::ChangeLater { account: account.clone(), room: room.clone(), ask: 5, id: "18446744073709551615".into(), later },
        Job::DropLater { account: account.clone(), room: room.clone(), ask: 6, id: "7".into() },
        Job::Shared { account: account.clone(), room: room.clone(), ask: 7, kind: Some(SharedKind::Voice), before: Some(9) },
        Job::Rule { account: account.clone(), room: room.clone(), ask: 8, rule: RoomRule::Lobby { on: true, until: 0 } },
        Job::Rule { account: account.clone(), room: room.clone(), ask: 9, rule: RoomRule::Password(None) },
        Job::Listed { account: account.clone(), ask: 10, term: "lunch".into() },
        Job::Enter { account: account.clone(), ask: 11, token: "lunch123".into(), password: None },
        Job::Note { account: account.clone(), ask: 12 },
        Job::Avatar { account: account.clone(), room: room.clone(), version: "d1f0a2".into() },
    ] {
        let job = AnyJob::Talk { job };
        assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    }
    let waiting = TalkLater { id: "7".into(), text: "Hello".into(), at: 1_800_000_000, silent: true, ..TalkLater::default() };
    let boxed = || Box::new(TalkRoom { token: room.clone(), scheduled: 2, bound: Some(Bound::Event), ..TalkRoom::default() });
    let shared = SharedAnswer { kinds: vec![(SharedKind::File, vec![ChatMessage::default()])], next: Some(4) };
    let words = RuleError::PasswordRefused { words: "Too short".into() };
    let left = vec![ParcelLeft { file: 1, why: PARCEL_NO_ROOM.into() }];
    for event in [
        Event::ParcelStep { account: account.clone(), ask: 2, done: 1, of: 2 },
        Event::ParcelDone { account: account.clone(), ask: 2, left, caption_left: true },
        Event::LatersRead { account: account.clone(), room: room.clone(), ask: 3, result: Ok(vec![waiting]) },
        Event::LaterDone { account: account.clone(), room: room.clone(), ask: 4, error: Some(LaterError::MaybeMade) },
        Event::SharedCame { account: account.clone(), room: room.clone(), ask: 7, kind: None, result: Ok(shared) },
        Event::RuleDone { account: account.clone(), room: room.clone(), ask: 8, result: Ok(boxed()) },
        Event::RuleDone { account: account.clone(), room: room.clone(), ask: 9, result: Err(words) },
        Event::ListedFound { account: account.clone(), ask: 10, result: Ok(vec![ListedRoom { token: "lunch123".into(), ..Default::default() }]) },
        Event::Entered { account: account.clone(), ask: 11, result: Err(NotEntered::NotKept) },
        Event::Entered { account: account.clone(), ask: 12, result: Ok(boxed()) },
        Event::Avatar { account, room: room.clone(), version: "d1f0a2".into(), look: Some(AvatarLook::None), bytes: vec![] },
    ] {
        let event = AnyEvent::Talk { event };
        assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&event).unwrap()).unwrap(), event);
    }
}

/// What is asked and answered of the threads goes through the common enums, and a job of before says
/// nothing of them.
#[test]
fn the_threads_go_through_the_common_enums() {
    let (account, room) = ("a".to_string(), "k9z".to_string());
    let place = Place { thread: Some(5), ..Place::default() };
    let poll = NewPoll { question: "When?".into(), options: vec!["Monday".into(), "Friday".into()], ..NewPoll::default() };
    for job in [
        Job::Start { account: account.clone(), base: "https://cloud.example.org".into(), user: "ana".into(), threads: true },
        Job::MakePoll { account: account.clone(), room: room.clone(), ask: 1, poll: poll.clone(), place },
        Job::Threads { account: account.clone(), room: room.clone() },
        Job::OpenThread { account: account.clone(), room: room.clone(), thread: Some(5), at: Some(9) },
        Job::OpenThread { account: account.clone(), room: room.clone(), thread: None, at: None },
        Job::ThreadOlder { account: account.clone(), room: room.clone(), thread: 5, before: 9 },
        Job::ThreadSeen { account: account.clone(), room: room.clone(), thread: 5, last: 9 },
        Job::Followed { account: account.clone() },
        Job::RenameThread { account: account.clone(), room: room.clone(), ask: 2, thread: 5, title: "Roof".into() },
        Job::ThreadLevel { account: account.clone(), room: room.clone(), ask: 3, thread: 5, level: NotifyLevel::All },
    ] {
        let job = AnyJob::Talk { job };
        assert_eq!(serde_json::from_str::<AnyJob>(&serde_json::to_string(&job).unwrap()).unwrap(), job);
    }
    let summary =
        ThreadSummary { root: "5".into(), title: Some("Roof".into()), replies: 2, fresh: Fresh::Some, followed: true, ..Default::default() };
    let mark = ThreadMark { root: "5".into(), title: None, replies: Some(2) };
    let reply = ChatMessage { id: "9".into(), thread: Some(mark), ..ChatMessage::default() };
    let page = ThreadPage { summary: summary.clone(), messages: vec![reply], at: Some("9".into()), more_before: true, ..ThreadPage::default() };
    for event in [
        Event::Threads { account: account.clone(), room: room.clone(), threads: vec![summary.clone()], up_to: 9 },
        Event::Thread { account: account.clone(), room: room.clone(), thread: 5, page: Ok(Box::new(page)) },
        Event::Thread { account: account.clone(), room: room.clone(), thread: 5, page: Err(THREAD_GONE.into()) },
        Event::Followed { account: account.clone(), threads: vec![(room.clone(), summary)], more: true, error: None },
        Event::ThreadDone { account: account.clone(), room: room.clone(), ask: 2, error: Some(THREAD_NOT_YOURS.into()) },
    ] {
        let event = AnyEvent::Talk { event };
        assert_eq!(serde_json::from_str::<AnyEvent>(&serde_json::to_string(&event).unwrap()).unwrap(), event);
    }
    let old: Job = serde_json::from_str(r#"{"talk":"start","account":"a","base":"https://cloud.example.org","user":"ana"}"#).unwrap();
    assert_eq!(old, Job::Start { account: account.clone(), base: "https://cloud.example.org".into(), user: "ana".into(), threads: false });
    let old: Job = serde_json::from_str(
        r#"{"talk":"makePoll","account":"a","room":"k9z","ask":1,"poll":{"question":"When?","options":[],"anonymous":false,"multiple":false}}"#,
    )
    .unwrap();
    assert!(matches!(old, Job::MakePoll { place, .. } if place == Place::default()));
}

/// What was kept before there were threads reads back, and says nothing of them; and what says
/// nothing of them is written as it was.
#[test]
fn what_was_kept_before_the_threads_reads_back() {
    let m = ChatMessage { id: "9".into(), chat: "k9z".into(), ..ChatMessage::default() };
    let p = Preview { sender: Sender::Nobody, text: "Hello".into(), at: 5, expires: None, thread: false };
    let o = Outgoing { local: "l1".into(), ..Outgoing::default() };
    for written in [serde_json::to_string(&m).unwrap(), serde_json::to_string(&p).unwrap(), serde_json::to_string(&o).unwrap()] {
        assert!(!written.contains("thread") && !written.contains("title"), "{written}");
    }
    assert_eq!(serde_json::from_str::<ChatMessage>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    assert_eq!(serde_json::from_str::<Preview>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    let old: NoteKind = serde_json::from_str(r#"{"Chat":{"message":7}}"#).unwrap();
    assert_eq!(old, NoteKind::Chat { message: 7, thread: None });
    let caps: NextcloudCaps = serde_json::from_str(r#"{"talk":true,"chat":true}"#).unwrap();
    assert!(!caps.threads);
}

/// A password on its way is in neither what a job shows of itself nor what it is written as.
#[test]
fn a_conversations_password_is_never_written_with_its_job() {
    let enter = Job::Enter { account: "a".into(), ask: 1, token: "lunch123".into(), password: Some("s3same!".into()) };
    let rule = Job::Rule { account: "a".into(), room: "k9z".into(), ask: 2, rule: RoomRule::Guests { on: true, password: Some("s3same!".into()) } };
    for job in [enter, rule] {
        let written = format!("{job:?} {}", serde_json::to_string(&job).unwrap());
        assert!(!written.contains("s3same!"), "{written}");
    }
}

/// A room and a server's capabilities kept before all this read back, and say nothing more than
/// they did: nothing is refused that wasn't, nothing is offered.
#[test]
fn what_was_kept_before_the_second_delivery_reads_back() {
    let old: TalkRoom = serde_json::from_str(
        r#"{"token":"k9z","name":"N","kind":{"kind":"group"},"readOnly":false,"call":false,"federated":false,"lobby":true,"notificationLevel":1,"lastRead":0,"unread":0,"mentioned":false,"lastActivity":0,"preview":null,"participantType":1}"#,
    )
    .unwrap();
    let new = TalkRoom { token: "k9z".into(), name: "N".into(), kind: ChatKind::Group, lobby: true, notification_level: 1, ..Default::default() };
    assert_eq!(old, TalkRoom { participant_type: 1, ..new });
    assert!(old.can_write(true) && !old.pictured(true) && !old.preserved());
    let caps: NextcloudCaps = serde_json::from_str(r#"{"talk":true}"#).unwrap();
    assert!(!caps.captions && !caps.later && !caps.chat_permission && !caps.force_passwords);
    assert_eq!(caps.description_max, DESCRIPTION_DEFAULT);
    let rules = rules_of(&old, &caps);
    assert_eq!((rules.guests, rules.lobby, rules.expire), (RuleState::Possible, RuleState::Absent, RuleState::Absent));
}

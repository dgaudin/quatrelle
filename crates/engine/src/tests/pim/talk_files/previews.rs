// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the previews of images shared in Talk's open room. Only an image the window holds
//! (shared, or quoted) with a preview the server said it has is asked, once, never for a room of
//! another server, never while offline; what is answered is taken only when asked, and a refusal
//! is remembered until the room is left.

use quatrelle_model::pim::talk::{PREVIEW_MAX, PreviewAnswer};
use quatrelle_model::pim::teams::{Picture, Quote, QuotedImage, SharedPreview, Status};

use super::*;

/// An image shared with a preview (or without), of the user's own server.
fn image(id: &str, previewed: bool) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: format!("{id}.png"),
        path: Some(format!("/Talk/{id}.png")),
        link: None,
        size: Some(8),
        mime: Some("image/png".into()),
        preview: previewed.then_some(SharedPreview { width: 640, height: 480 }),
        audio: false,
        voice: false,
        no_save: false,
    }
}

fn room() -> String {
    row_id("sample", "r2")
}

fn picture(file: &str) -> Picture {
    Picture::Shared { room: room(), file: file.into() }
}

fn preview(s: &mut Session, file: &str) -> Result<Value, crate::CmdError> {
    s.run("talk.preview", &json!({ "file": file }))
}

fn answered(s: &mut Session, file: &str, answer: PreviewAnswer) {
    s.apply(event(talk::Event::Preview { account: "sample".into(), room: "r2".into(), file: file.into(), answer }));
}

#[test]
fn only_an_image_of_the_open_window_with_a_preview_is_asked_once() {
    let mut s = with_files("talk-previews-ask", vec![image("42", true), image("43", false), shared("44", "plan.pdf", Some("/Talk/plan.pdf"))]);
    // The messages arrived: nothing was asked by itself.
    assert!(talk_jobs(&mut s).is_empty());
    assert!(!s.talk_chats.preview_asked(&picture("42")));
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], true);
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Preview { account, room, file }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((account.as_str(), room.as_str(), file.as_str()), ("sample", "r2", "42"));
    assert!(s.talk_chats.preview_asked(&picture("42")));
    // The same file again: not asked twice.
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], false);
    assert!(talk_jobs(&mut s).is_empty());
    // A file with no preview, a document, a number the window doesn't hold, and numbers that are not numbers: nothing asked.
    for bad in ["43", "44", "7", "", "4a", "-1", "../x", "12345678901234567890", "42 "] {
        assert!(preview(&mut s, bad).is_err(), "{bad:?}");
    }
    assert!(s.run("talk.preview", &json!({})).is_err());
    assert!(s.run("talk.preview", &json!({"file": 42})).is_err());
    assert!(talk_jobs(&mut s).is_empty(), "nothing was asked");
    done(s);
}

#[test]
fn the_image_a_quote_shows_is_asked_when_its_message_is_not_in_the_window() {
    let mut s = with_files("talk-previews-quote", vec![]);
    let quoted = Quote {
        id: "3".into(),
        line: "cat.png".into(),
        image: Some(QuotedImage { file: "55".into(), preview: SharedPreview::default() }),
        ..Default::default()
    };
    let m = ChatMessage { id: "8".into(), chat: "r2".into(), created: 1_763_200_000_008, quoted: Some(quoted), ..Default::default() };
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r2".into(), messages: vec![m] }));
    s.take_jobs();
    assert_eq!(preview(&mut s, "55").unwrap()["asked"], true);
    assert!(matches!(&talk_jobs(&mut s)[..], [talk::Job::Preview { file, .. }] if file == "55"));
    done(s);
}

#[test]
fn a_deleted_messages_image_is_not_asked() {
    let mut s = with_files("talk-previews-deleted", vec![image("42", true)]);
    let m = ChatMessage { id: "7".into(), chat: "r2".into(), created: 1_763_200_000_007, deleted: Some(1), ..Default::default() };
    s.apply(event(talk::Event::Changed { account: "sample".into(), room: "r2".into(), messages: vec![m] }));
    s.take_jobs();
    assert!(preview(&mut s, "42").is_err());
    done(s);
}

#[test]
fn a_room_of_another_server_or_no_room_or_an_offline_account_asks_nothing() {
    // No room open.
    let mut s = with_files("talk-previews-none", vec![image("42", true)]);
    s.run("talk.open", &json!({"chat": null})).unwrap();
    s.take_jobs();
    assert!(preview(&mut s, "42").is_err());
    done(s);
    // Offline: not asked now, and not remembered as asked.
    let mut s = with_files("talk-previews-offline", vec![image("42", true)]);
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], false);
    assert!(talk_jobs(&mut s).is_empty());
    assert!(!s.talk_chats.preview_asked(&picture("42")));
    done(s);
    // A room of another server numbers its own files: the user's server isn't asked about them.
    let mut s = started("talk-previews-federated");
    let far = TalkRoom { token: "r9".into(), name: "Far".into(), kind: ChatKind::Group, federated: true, last_activity: 300, ..Default::default() };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![far], invitations: vec![], full: false }));
    s.run("talk.open", &json!({"chat": row_id("sample", "r9")})).unwrap();
    let m = ChatMessage { id: "7".into(), chat: "r9".into(), attachments: vec![image("42", true)], ..Default::default() };
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r9".into(), messages: vec![m], older: false, more_before: false }));
    s.take_jobs();
    assert!(preview(&mut s, "42").is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn at_most_sixteen_are_asked_at_once_and_the_rest_wait_to_be_asked_again() {
    let files: Vec<Attachment> = (1..=20).map(|i| image(&i.to_string(), true)).collect();
    let mut s = with_files("talk-previews-flight", files);
    for i in 1..=16 {
        assert_eq!(preview(&mut s, &i.to_string()).unwrap()["asked"], true, "{i}");
    }
    assert_eq!(preview(&mut s, "17").unwrap()["asked"], false);
    assert_eq!(talk_jobs(&mut s).len(), 16);
    // One answered: a place is free, and the file that waited is asked.
    answered(&mut s, "1", PreviewAnswer::Refused);
    assert_eq!(preview(&mut s, "17").unwrap()["asked"], true);
    done(s);
}

#[test]
fn a_preview_comes_once_for_what_was_asked_within_the_bounds() {
    let mut s = with_files("talk-previews-answer", vec![image("42", true), image("43", true)]);
    preview(&mut s, "42").unwrap();
    s.take_jobs();
    // An answer to nothing asked is dropped; so is one for another account's room.
    answered(&mut s, "43", PreviewAnswer::Bytes { bytes: vec![1, 2, 3] });
    assert!(s.talk_chats.take_previews().is_empty());
    answered(&mut s, "42", PreviewAnswer::Bytes { bytes: vec![1, 2, 3] });
    assert_eq!(s.talk_chats.take_previews(), vec![(picture("42"), vec![1, 2, 3])]);
    assert!(s.talk_chats.take_previews().is_empty(), "once");
    // Taken, it may be asked again (the window lets images go).
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], true);
    s.take_jobs();
    // More bytes than a preview is: refused, whatever the worker says.
    answered(&mut s, "42", PreviewAnswer::Bytes { bytes: vec![0; PREVIEW_MAX + 1] });
    assert!(s.talk_chats.take_previews().is_empty());
    assert_eq!(s.talk_chats.take_no_previews(), vec![picture("42")]);
    // A refusal stays: not asked again, and the window isn't told twice.
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], false);
    assert!(s.talk_chats.take_no_previews().is_empty());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_preview_that_could_not_be_asked_is_asked_again_when_the_server_answers() {
    let mut s = with_files("talk-previews-later", vec![image("42", true)]);
    preview(&mut s, "42").unwrap();
    s.take_jobs();
    answered(&mut s, "42", PreviewAnswer::Later);
    // Said nothing to the window, and not asked again by itself.
    assert!(s.talk_chats.take_no_previews().is_empty() && s.talk_chats.take_previews().is_empty());
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], false);
    // The server answers (a listing): the window may ask again.
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::UpToDate }));
    assert_eq!(preview(&mut s, "42").unwrap()["asked"], true);
    assert!(matches!(&talk_jobs(&mut s)[..], [talk::Job::Preview { .. }]));
    done(s);
}

#[test]
fn leaving_the_room_forgets_its_previews() {
    let mut s = with_files("talk-previews-leave", vec![image("42", true)]);
    preview(&mut s, "42").unwrap();
    s.take_jobs();
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    s.take_jobs();
    assert!(!s.talk_chats.preview_asked(&picture("42")));
    // The answer comes late: nobody asked for it in this room any more.
    answered(&mut s, "42", PreviewAnswer::Bytes { bytes: vec![1] });
    assert!(s.talk_chats.take_previews().is_empty());
    done(s);
}

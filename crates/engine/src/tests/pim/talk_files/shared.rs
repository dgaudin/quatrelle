// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what was shared in the open conversation (`talk.shared`): what the command takes,
//! and that a message of its lists is acted on as one of the window is, goes when its time is past
//! or when it is deleted, and is forgotten with its conversation.

use quatrelle_model::pim::talk::{NOT_YET, SharedKind};
use quatrelle_model::pim::teams::SharedPreview;

use super::*;
use crate::{CmdError, TalkShared, TalkSharedList};

const NOW: i64 = 1_763_200_000;

/// Message `id` of `r2`, long gone from the window, that shares this.
fn old(id: &str, file: Attachment) -> ChatMessage {
    let sender = Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None };
    ChatMessage { id: id.into(), chat: "r2".into(), sender, created: 1_700_000_000_000, attachments: vec![file], ..Default::default() }
}

/// `r2` open, message 7 in its window, and these among what was shared in it.
fn sharing(name: &str, messages: Vec<ChatMessage>) -> Session {
    let mut s = with_files(name, vec![]);
    s.talk_chats.shared = TalkShared { lists: vec![TalkSharedList { kind: SharedKind::Media, messages, next: None }], ..Default::default() };
    s
}

fn left(s: &Session) -> Vec<&str> {
    s.talk_chats.shared.lists.iter().flat_map(|l| &l.messages).map(|m| m.id.as_str()).collect()
}

#[test]
fn a_kind_is_one_of_talks_and_the_conversation_the_open_one() {
    let mut s = with_files("talk-shared-params", vec![]);
    let chat = row_id("sample", "r2");
    for bad in [
        json!({}),
        json!({"chat": chat, "kind": "pinned"}),
        json!({"chat": chat, "kind": 3}),
        json!({"chat": chat, "more": true}),
        json!({"chat": chat, "kind": "file", "more": "yes"}),
    ] {
        assert!(matches!(s.run("talk.shared", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    let run = |s: &mut Session, v: &serde_json::Value| s.run("talk.shared", v);
    assert!(matches!(run(&mut s, &json!({"chat": row_id("sample", "r1")})), Err(CmdError::Disabled(_))), "not the open one");
    assert!(matches!(run(&mut s, &json!({"chat": chat})), Err(CmdError::Disabled(why)) if why != NOT_YET), "this server lists none");
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, shared_items: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert_eq!(run(&mut s, &json!({"chat": chat, "kind": "file", "more": true})), Err(CmdError::Disabled(NOT_YET.into())));
    assert!(!s.talk_can_shared(&chat) && talk_jobs(&mut s).is_empty());
    done(s);
}

/// A file found among what was shared opens, is saved and is listened to as one of the window's; its
/// preview comes the same way.
#[test]
fn a_message_shared_long_ago_is_acted_on_as_one_of_the_window_is() {
    let sound = Attachment::Shared {
        id: "31".into(),
        name: "note.wav".into(),
        path: Some("/Talk/note.wav".into()),
        link: None,
        size: Some(9),
        mime: Some("audio/wav".into()),
        preview: None,
        audio: true,
        voice: true,
        no_save: false,
    };
    let picture = Attachment::Shared {
        id: "32".into(),
        name: "roof.jpg".into(),
        path: Some("/Talk/roof.jpg".into()),
        link: None,
        size: Some(9),
        mime: Some("image/jpeg".into()),
        preview: Some(SharedPreview::default()),
        audio: false,
        voice: false,
        no_save: false,
    };
    let mut s = sharing("talk-shared-act", vec![old("3", sound), old("4", picture)]);
    let chat = row_id("sample", "r2");
    assert_eq!(s.run("talk.download", &json!({"message": "4", "attachment": "32"})).unwrap()["asked"], true);
    assert!(s.talk_can_listen("3", "31"));
    assert_eq!(s.run("talk.listen", &json!({"chat": chat, "message": "3", "attachment": "31"})).unwrap()["asked"], true);
    assert_eq!(s.run("talk.preview", &json!({"file": "32"})).unwrap()["asked"], true);
    let jobs = talk_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [talk::Job::Download { path, .. }, talk::Job::Listen { path: sound, .. }, talk::Job::Preview { file, .. }]
            if path == "/Talk/roof.jpg" && sound == "/Talk/note.wav" && file == "32"),
        "{jobs:?}"
    );
    assert!(s.run("talk.preview", &json!({"file": "31"})).is_err() && s.run("talk.download", &json!({"message": "5", "attachment": "32"})).is_err());
    // What can only be done to a message shown stays so.
    assert!(s.run("talk.delete", &json!({"chat": chat, "message": "4"})).is_err());
    // Left, nothing of it is here any more.
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    assert!(s.talk_chats.message_here("4").is_none() && s.run("talk.download", &json!({"message": "4", "attachment": "32"})).is_err());
    done(s);
}

#[test]
fn what_was_shared_goes_once_it_is_over_or_deleted() {
    let file = |id: &str| shared(id, "plan.pdf", Some("/Talk/plan.pdf"));
    let ending = ChatMessage { expires: Some((NOW + 60) * 1000), ..old("3", file("31")) };
    let mut s = sharing("talk-shared-over", vec![ending, old("4", file("41")), old("5", file("51"))]);
    s.set_clock(NOW, 0);
    assert_eq!(s.talk_next_expiry(), Some(NOW + 60), "the window looks again then");
    let changed =
        |s: &mut Session, m: ChatMessage| s.apply(event(talk::Event::Changed { account: "sample".into(), room: "r2".into(), messages: vec![m] }));
    changed(&mut s, ChatMessage { deleted: Some(1), ..old("4", file("41")) });
    changed(&mut s, ChatMessage { edited: Some(1), ..old("5", file("51")) });
    assert_eq!((left(&s), s.talk_chats.message_here("5").unwrap().edited), (vec!["3", "5"], Some(1)));
    // Another room's message of the same number changes nothing here.
    s.apply(event(talk::Event::Changed {
        account: "sample".into(),
        room: "r2".into(),
        messages: vec![ChatMessage { chat: "r1".into(), deleted: Some(1), ..old("5", file("51")) }],
    }));
    s.set_clock(NOW + 60, 0);
    s.tick();
    assert_eq!((left(&s), s.talk_next_expiry()), (vec!["5"], None));
    done(s);
}

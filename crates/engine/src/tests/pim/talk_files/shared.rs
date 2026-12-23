// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what was shared in the open conversation (`talk.shared`): what the command takes,
//! and that a message of its lists is acted on as one of the window is, goes when its time is past
//! or when it is deleted, and is forgotten with its conversation.

use quatrelle_model::pim::talk::{NOT_YET, SHARED_KEPT, SharedAnswer, SharedKind};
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
    // Nothing of it is here yet: there is no page after it.
    assert_eq!(run(&mut s, &json!({"chat": chat, "kind": "file", "more": true})).unwrap()["asked"], false);
    assert!(s.talk_can_shared(&chat) && talk_jobs(&mut s).is_empty());
    // A conversation of another server: only where files go between servers.
    let far = |federated_files| quatrelle_model::NextcloudCaps { talk: true, chat: true, shared_items: true, federated_files, ..Default::default() };
    let room = TalkRoom { token: "r2".into(), name: "Far".into(), federated: true, ..TalkRoom::default() };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![room], invitations: vec![], full: false }));
    for (files, shown) in [(false, false), (true, true)] {
        s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(far(files)), error: None, token_user: None });
        assert_eq!(s.talk_can_shared(&chat), shown);
    }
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

/// `r2` open on a server that lists what was shared.
fn listing(name: &str) -> Session {
    let mut s = with_files(name, vec![]);
    let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, shared_items: true, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    s.take_jobs();
    s
}

fn files(ids: impl IntoIterator<Item = i64>) -> Vec<ChatMessage> {
    ids.into_iter().map(|id| old(&id.to_string(), shared(&id.to_string(), "plan.pdf", Some("/Talk/plan.pdf")))).collect()
}

/// Asked, the ask's number and where it goes on from.
fn ask(s: &mut Session, kind: Option<&str>, more: bool) -> (u64, Option<i64>) {
    let mut v = json!({"chat": row_id("sample", "r2"), "more": more});
    if let Some(kind) = kind {
        v["kind"] = json!(kind);
    }
    assert_eq!(s.run("talk.shared", &v).unwrap()["asked"], true);
    match &talk_jobs(s)[..] {
        [talk::Job::Shared { room, ask, before, .. }] if room == "r2" => (*ask, *before),
        other => panic!("{other:?}"),
    }
}

fn came(s: &mut Session, ask: u64, kind: Option<SharedKind>, result: Result<SharedAnswer, String>) {
    s.apply(event(talk::Event::SharedCame { account: "sample".into(), room: "r2".into(), ask, kind, result }));
}

fn page(kind: SharedKind, ids: impl IntoIterator<Item = i64>, next: Option<i64>) -> Result<SharedAnswer, String> {
    Ok(SharedAnswer { kinds: vec![(kind, files(ids))], next })
}

fn ids_of(s: &Session, kind: SharedKind) -> Vec<i64> {
    s.talk_chats.shared.of(kind).map(|l| l.messages.iter().map(|m| m.id.parse().unwrap()).collect()).unwrap_or_default()
}

/// The first look, then one kind a page at a time to its end; a look taken again keeps what was
/// read further back.
#[test]
fn what_was_shared_is_read_a_page_at_a_time() {
    let mut s = listing("talk-shared-pages");
    let (first, before) = ask(&mut s, None, false);
    assert_eq!(before, None);
    let run = |s: &mut Session| s.run("talk.shared", &json!({"chat": row_id("sample", "r2")})).unwrap()["asked"].clone();
    assert_eq!(run(&mut s), false, "the same is waited for already");
    // An answer to something else changes nothing.
    came(&mut s, first + 99, None, page(SharedKind::File, [1], None));
    assert!(left(&s).is_empty() && !s.talk_chats.shared.told);
    let both = SharedAnswer { kinds: vec![(SharedKind::File, files([9, 8])), (SharedKind::Media, files([7]))], next: None };
    came(&mut s, first, None, Ok(both.clone()));
    assert_eq!(left(&s), ["7", "9", "8"], "in the order the kinds are shown");
    let (all, before) = ask(&mut s, Some("file"), false);
    assert_eq!(before, None);
    came(&mut s, all, Some(SharedKind::File), page(SharedKind::File, [10, 9, 8, 6], Some(6)));
    let (more, before) = ask(&mut s, Some("file"), true);
    assert_eq!(before, Some(6));
    assert!(s.talk_chats.shared.waits_for(Some(SharedKind::File)) && !s.talk_chats.shared.waits_for(None));
    // A server that gives one again: it is there once.
    came(&mut s, more, Some(SharedKind::File), page(SharedKind::File, [6, 5, 4], None));
    assert_eq!(ids_of(&s, SharedKind::File), [10, 9, 8, 6, 5, 4]);
    assert_eq!(s.run("talk.shared", &json!({"chat": row_id("sample", "r2"), "kind": "file", "more": true})).unwrap()["asked"], false, "its end");
    // Looked at again, one new and one gone since: the older pages stay.
    let (again, _) = ask(&mut s, None, false);
    came(&mut s, again, None, Ok(SharedAnswer { kinds: vec![(SharedKind::File, files([11, 10, 8]))], next: None }));
    assert_eq!((ids_of(&s, SharedKind::File), ids_of(&s, SharedKind::Media)), (vec![11, 10, 8, 6, 5, 4], vec![]));
    assert_eq!(s.talk_chats.shared.of(SharedKind::File).unwrap().next, None);
    done(s);
}

/// A failure is said and leaves what is there; an answer for a conversation left is dropped.
#[test]
fn a_look_that_fails_says_why_and_one_too_late_is_dropped() {
    let mut s = listing("talk-shared-fails");
    let (n, _) = ask(&mut s, None, false);
    came(&mut s, n, None, page(SharedKind::File, [9], None));
    let (n, _) = ask(&mut s, None, false);
    came(&mut s, n, None, Err("Nextcloud can't be\nreached".into()));
    assert_eq!((s.talk_chats.shared.error.as_deref(), left(&s)), (Some("Nextcloud can't be reached"), vec!["9"]));
    let (n, _) = ask(&mut s, None, false);
    assert_eq!(s.talk_chats.shared.error, None);
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    came(&mut s, n, None, page(SharedKind::File, [9], None));
    assert_eq!(s.talk_chats.shared, TalkShared::default());
    done(s);
}

/// However much there is, no more than the bound is kept: the other kinds give their room back
/// first, and the end is the end.
#[test]
fn what_is_kept_is_bounded() {
    let mut s = listing("talk-shared-bound");
    let most = i64::try_from(SHARED_KEPT).unwrap();
    let (n, _) = ask(&mut s, Some("voice"), false);
    came(&mut s, n, Some(SharedKind::Voice), page(SharedKind::Voice, (1..=500).rev(), Some(1)));
    let mut top = 5 * most;
    let (mut n, _) = ask(&mut s, Some("file"), false);
    for _ in 0..2 {
        came(&mut s, n, Some(SharedKind::File), page(SharedKind::File, (top - 499..=top).rev(), Some(top - 499)));
        top -= 500;
        if s.talk_chats.shared.of(SharedKind::File).unwrap().next.is_some() {
            n = ask(&mut s, Some("file"), true).0;
        }
    }
    assert_eq!(left(&s).len(), SHARED_KEPT);
    assert_eq!((ids_of(&s, SharedKind::Voice).len(), s.talk_chats.shared.of(SharedKind::Voice).unwrap().next), (20, Some(481)));
    assert!(s.talk_chats.shared.full() && s.talk_chats.shared.of(SharedKind::File).unwrap().next.is_none());
    done(s);
}

/// What an agent asks never takes the place of what the window waits for.
#[test]
fn an_agents_look_waits_for_the_windows() {
    let mut s = listing("talk-shared-agent");
    let (n, _) = ask(&mut s, Some("file"), false);
    s.talk_chats.groups.by_agent = true;
    assert_eq!(s.run("talk.shared", &json!({"chat": row_id("sample", "r2")})).unwrap()["asked"], false);
    s.talk_chats.groups.by_agent = false;
    came(&mut s, n, Some(SharedKind::File), page(SharedKind::File, [9], None));
    assert_eq!(left(&s), ["9"]);
    done(s);
}

/// A file whose share asks that it not be saved opens, and isn't saved where the user says.
#[test]
fn a_file_that_is_not_to_be_saved_opens_all_the_same() {
    let mut file = shared("9", "plan.pdf", Some("/Talk/plan.pdf"));
    if let Attachment::Shared { no_save, .. } = &mut file {
        *no_save = true;
    }
    let mut s = with_files("talk-no-save", vec![file]);
    let to = std::env::temp_dir().join("plan.pdf");
    let save = json!({"message": "7", "attachment": "9", "to": to.to_string_lossy()});
    assert!(matches!(s.run("talk.download", &save), Err(CmdError::Disabled(why)) if why.contains("not be saved")));
    assert!(talk_jobs(&mut s).is_empty());
    assert_eq!(s.run("talk.download", &json!({"message": "7", "attachment": "9"})).unwrap()["asked"], true);
    assert!(matches!(&talk_jobs(&mut s)[..], [talk::Job::Download { to: None, .. }]));
    done(s);
}

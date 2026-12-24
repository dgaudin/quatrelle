// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: the chats another organisation made, and who writes for the first time from outside.

use super::*;
use crate::fake_graph::outside::{DESK, HOME, THEIR_GROUP, with_clients};

const ZOE: &str = "19:zoe-and-me@unq.gbl.spaces";

/// A row says that another organisation made the chat, and the link its meeting is joined by: one of
/// Teams' own, or none.
#[test]
fn a_row_says_whose_chat_it_is_and_its_meetings_link() {
    const LINK: &str = "https://teams.microsoft.com/l/meetup-join/marzipan";
    let mut r = run_as(with_clients(), HOME, |_| {});
    let (theirs, zoe) = (r.row(THEIR_GROUP), r.row(ZOE));
    assert!(theirs.foreign && theirs.join_url.as_deref() == Some(LINK), "{theirs:?}");
    assert!(!zoe.foreign && zoe.join_url.is_none(), "{zoe:?}");
    // Said no more: the one known stays. Another, elsewhere: it isn't taken.
    r.fake(|t| t.outside.meetings.clear());
    r.turns(Duration::from_secs(11));
    assert_eq!(r.record(THEIR_GROUP).chat.join_url.as_deref(), Some(LINK));
    for bad in ["https://teams.microsoft.com.evil.example/l/meetup-join/x", "http://teams.microsoft.com/l/meetup-join/x", "javascript:alert(1)"] {
        let mut t = with_clients();
        t.outside.meetings.insert(ZOE.into(), bad.into());
        assert_eq!(run_as(t, HOME, |_| {}).row(ZOE).join_url, None, "{bad}");
    }
}

/// Read from Graph, before the copy has its say: a link that isn't one of Teams' own is none.
#[test]
fn a_join_link_is_read_from_graph_only_when_it_is_teams_own() {
    let read = |link: serde_json::Value| {
        let v = serde_json::json!({"id": ZOE, "chatType": "meeting", "onlineMeetingInfo": {"joinWebUrl": link}});
        crate::teams::chat_of(&v).unwrap().join_url
    };
    let ours = "https://teams.microsoft.com/l/meetup-join/x";
    assert_eq!(read(ours.into()).as_deref(), Some(ours));
    for bad in ["https://evil.example/l/meetup-join/x", "https://teams.microsoft.com@evil.example/l/meetup-join/x", ""] {
        assert_eq!(read(bad.into()), None, "{bad}");
    }
    assert_eq!((read(3.into()), read(serde_json::Value::Null)), (None, None));
}

/// The copy is a file: a link forged in it isn't a meeting's either.
#[test]
fn a_join_link_forged_in_the_copy_is_let_go() {
    let r = run_as(with_clients(), HOME, |_| {});
    let copy = r.w.copy.as_ref().unwrap();
    let mut forged = r.record(ZOE);
    forged.chat.join_url = Some("https://evil.example/l/meetup-join/x".into());
    copy.put_chat(&forged).unwrap();
    assert_eq!(copy.chat(ZOE).unwrap().chat.join_url, None);
}

/// Not written yet: a stranger's chat is listed as any other, and accepting it changes nothing and asks
/// nothing.
#[test]
fn accepting_someone_changes_nothing_yet() {
    let mut t = with_clients();
    let chat = t.writes_from_outside(DESK, "<p>Your password expires</p>", &rfc3339(NOW - MINUTE));
    let mut r = run_as(t, HOME, |_| {});
    let row = r.row(&chat);
    assert!(row.foreign && row.external && row.last_external && !row.stranger, "{row:?}");
    let (asked, said) = (r.all_hits(), r.events().len());
    r.w.job(Job::Vet { chat });
    r.w.job(Job::Vet { chat: "19:unknown@thread.v2".into() });
    assert_eq!((r.all_hits(), r.events().len()), (asked, said));
}

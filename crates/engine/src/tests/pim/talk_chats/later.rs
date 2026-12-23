// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: messages the server sends later (`talk.schedule` and the three beside it): what the
//! commands take, and what they say while they aren't written.

use quatrelle_model::pim::talk::{LaterError, NOT_YET, TalkLater};

use super::*;
use crate::CmdError;

/// The worker read the list of `token` by itself.
pub(super) fn read(s: &mut Session, token: &str, result: Result<Vec<TalkLater>, LaterError>) {
    s.apply(event(talk::Event::LatersRead { account: "sample".into(), room: token.into(), ask: 0, result }));
}

fn refused(s: &mut Session, id: &str, v: serde_json::Value) -> CmdError {
    s.run(id, &v).unwrap_err()
}

#[test]
fn a_text_and_a_time_ahead_are_wanted_and_one_of_the_list_is_named_by_its_number() {
    let mut s = started("talk-later-params");
    let chat = row_id("sample", "r1");
    let good = json!({"chat": chat, "text": "Hello", "at": NOW + 3_600});
    let with = |k: &str, v: serde_json::Value| {
        let mut p = good.clone();
        p[k] = v;
        p
    };
    for (what, bad) in [
        ("no text", with("text", json!(" \n"))),
        ("a time past", with("at", json!(NOW))),
        ("a time in two years", with("at", json!(NOW + 730 * 86_400))),
        ("no time", with("at", json!(null))),
        ("too long", with("text", json!("a".repeat(40_000)))),
    ] {
        assert!(matches!(refused(&mut s, "talk.schedule", bad), CmdError::Params(_)), "{what}");
    }
    assert!(matches!(refused(&mut s, "talk.schedule", with("replyTo", json!("1"))), CmdError::Disabled(_)), "an answer is of the open conversation");
    let without = refused(&mut s, "talk.schedule", good.clone());
    assert!(matches!(&without, CmdError::Disabled(why) if why != NOT_YET), "this server doesn't send later: {without}");
    s.apply(Event::NextcloudChecked {
        account: "sample".into(),
        caps: Some(NextcloudCaps { later: true, ..caps(true) }),
        error: None,
        token_user: None,
    });
    assert_eq!(refused(&mut s, "talk.schedule", good), CmdError::Disabled(NOT_YET.into()));
    assert_eq!(refused(&mut s, "talk.scheduled", json!({"chat": chat})), CmdError::Disabled(NOT_YET.into()));
    let one = json!({"chat": chat, "scheduled": "12", "text": "Hello again", "at": NOW + 60});
    for id in ["talk.reschedule", "talk.unschedule"] {
        assert!(matches!(refused(&mut s, id, one.clone()), CmdError::Params(_)), "{id}: not of a list that was read");
    }
    read(&mut s, "r1", Ok(vec![TalkLater { id: "12".into(), text: "Hello".into(), at: NOW + 30, ..Default::default() }]));
    for id in ["talk.reschedule", "talk.unschedule"] {
        assert_eq!(refused(&mut s, id, one.clone()), CmdError::Disabled(NOT_YET.into()), "{id}");
    }
    assert!(!s.talk_can_schedule(&chat) && !s.talk_can_scheduled(&chat) && talk_jobs(&mut s).is_empty());
    // They go with the conversation.
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    assert!(s.talk_chats.laters(&chat).is_none());
    done(s);
}

/// A list is taken for what was asked, bounded; one that couldn't be read leaves the one there was,
/// and nothing is kept of a conversation that isn't listed.
#[test]
fn a_list_is_taken_for_what_was_asked() {
    let mut s = started("talk-later-list");
    let chat = row_id("sample", "r1");
    let one = |n: usize| TalkLater { id: n.to_string(), text: "Hello".into(), at: NOW + 60, ..Default::default() };
    read(&mut s, "r1", Ok((1..=300).map(one).collect()));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list.as_ref().map(Vec::len), Some(100));
    read(&mut s, "r1", Err(LaterError::Offline));
    let l = s.talk_chats.laters(&chat).unwrap();
    assert_eq!((l.list.as_ref().map(Vec::len), l.error), (Some(100), Some(LaterError::Offline)));
    let stray = talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask: 77, result: Ok(vec![]) };
    s.apply(event(stray));
    read(&mut s, "gone", Ok(vec![one(1)]));
    assert_eq!(s.talk_chats.laters(&chat).unwrap().list.as_ref().map(Vec::len), Some(100), "an answer to nothing asked");
    assert!(s.talk_chats.laters(&row_id("sample", "gone")).is_none());
    done(s);
}

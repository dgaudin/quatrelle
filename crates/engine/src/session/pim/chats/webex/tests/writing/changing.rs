// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: one's own message edited or deleted, and Webex's ten edits.

use super::*;
use crate::{TEAMS_NOTHING_LEFT, WEBEX_MODERATORS, WEBEX_TEN_EDITS};

fn edit(s: &mut Session, message: &str, text: &str) -> Result<Value, CmdError> {
    run(s, "webex.edit", json!({"chat": ROOF, "message": message, "text": text}))
}

fn delete(s: &mut Session, message: &str) -> Result<Value, CmdError> {
    run(s, "webex.delete", json!({"chat": ROOF, "message": message}))
}

#[test]
fn ones_own_words_are_changed() {
    let mut s = writing("webex-write-edit");
    let local = edit(&mut s, MINE, "Qui vient demain ?").unwrap()["local"].as_str().unwrap().to_string();
    let jobs = asked(&mut s);
    let [Asked::Edit { chat, local: l, message, created: 1, text }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((chat.as_str(), l, message.as_str(), text.body.plain().as_str()), (ROOF, &local, MINE, "Qui vient demain ?"));
    let shown = &s.webex_chats.outgoing[0];
    assert_eq!((&shown.local, &shown.what), (&local, &OutKind::Edit { message: MINE.into(), created: 1 }));
    assert_eq!(s.webex_typed(MINE).unwrap().text, "Qui vient demain ?", "the box goes on from it");
    done(s);
}

/// A message with a file, someone else's, one deleted, one that isn't there: none is changed.
#[test]
fn another_message_isnt_edited() {
    let mut s = writing("webex-write-edit-others");
    for message in [SHARED, THEIRS, REPLY, "TTk"] {
        assert!(matches!(edit(&mut s, message, "x"), Err(CmdError::Disabled(_))), "{message}");
    }
    for message in [THEIRS, REPLY, "TTk"] {
        assert!(matches!(delete(&mut s, message), Err(CmdError::Disabled(_))), "{message}");
    }
    assert_eq!(edit(&mut s, MINE, "\u{7}"), refused(TEAMS_NOTHING_LEFT));
    s.webex_chats.may_write = MayWrite::Moderators;
    assert_eq!(edit(&mut s, MINE, "x"), disabled(WEBEX_MODERATORS));
    assert_eq!((asked(&mut s), states(&s)), (vec![], vec![]));
    done(s);
}

/// Webex takes ten edits of a message: the eleventh made from here is refused, and one that wasn't made
/// doesn't count.
#[test]
fn the_eleventh_edit_is_refused() {
    let mut s = writing("webex-write-edit-ten");
    for n in 0..10 {
        edit(&mut s, MINE, &format!("version {n}")).unwrap();
    }
    assert_eq!(edit(&mut s, MINE, "version 11"), disabled(WEBEX_TEN_EDITS));
    let last = s.webex_chats.outgoing.last().unwrap().clone();
    // It may have been made: counted still.
    outbox(&mut s, vec![listed(&last, not_sent(Unsent::Unconfirmed))]);
    assert_eq!(edit(&mut s, MINE, "version 11"), disabled(WEBEX_TEN_EDITS));
    outbox(&mut s, vec![listed(&last, not_sent(Unsent::Refused))]);
    asked(&mut s);
    edit(&mut s, MINE, "version 10, encore").unwrap();
    let jobs = asked(&mut s);
    assert!(matches!(&jobs[..], [Asked::Discard { local }, Asked::Edit { .. }] if *local == last.local), "in its place: {jobs:?}");
    outbox(&mut s, vec![]);
    assert_eq!(edit(&mut s, MINE, "version 12"), disabled(WEBEX_TEN_EDITS), "made, they still count");
    done(s);
}

/// Deleted once; an edit that wasn't made isn't sent after its message's deletion.
#[test]
fn deleted_once_and_for_all() {
    let mut s = writing("webex-write-delete");
    edit(&mut s, MINE, "x").unwrap();
    let o = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![listed(&o, not_sent(Unsent::Refused))]);
    asked(&mut s);
    delete(&mut s, MINE).unwrap();
    let jobs = asked(&mut s);
    assert!(matches!(&jobs[..], [Asked::Discard { .. }, Asked::Delete { message, created: 1, .. }] if message == MINE), "{jobs:?}");
    assert!(matches!(delete(&mut s, MINE), Err(CmdError::Disabled(_))));
    assert!(matches!(edit(&mut s, MINE, "y"), Err(CmdError::Disabled(_))));
    // The worker says the edit once more, as it crossed the discard: not sent again.
    let deletion = listed(&s.webex_chats.outgoing[0].clone(), OutState::Waiting);
    outbox(&mut s, vec![listed(&o, not_sent(Unsent::Refused)), deletion]);
    assert!(matches!(run(&mut s, "webex.retry", json!({"local": o.local})), Err(CmdError::Disabled(_))));
    assert_eq!(asked(&mut s), []);
    // One with a file can be.
    delete(&mut s, SHARED).unwrap();
    done(s);
}

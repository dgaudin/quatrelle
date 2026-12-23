// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the open space's window: what goes in, its bound, the page before it, the changes.

use quatrelle_model::pim::teams::{Quote, WINDOW_MAX};

use super::*;

fn older(before: i64) -> Asked {
    Asked::Older { chat: ROOF.into(), before: AT + before }
}

/// The page before the window is asked for once, when there is one, and goes before it.
#[test]
fn an_older_page_is_asked_once() {
    let mut s = listed("webex-window-older");
    assert!(s.webex_older().is_err(), "none is open");
    s.webex_show(Some(ROOF.into()));
    assert_eq!(s.webex_older(), Ok(false), "nothing is shown yet");
    says(&mut s, messages(ROOF, 100..150, true, true));
    asked(&mut s);
    assert_eq!((s.webex_older(), s.webex_older()), (Ok(true), Ok(false)));
    assert_eq!(asked(&mut s), [older(100)]);
    says(&mut s, messages(ROOF, 50..100, false, true));
    // The newest said again: what is before the window is no news of theirs.
    says(&mut s, messages(ROOF, 120..150, true, false));
    assert_eq!((shown(&s), s.webex_chats.more_before), ((50, 149, 100), true));
    assert_eq!(s.webex_older(), Ok(true));
    says(&mut s, messages(ROOF, 1..50, false, false));
    assert_eq!((shown(&s), s.webex_chats.more_before, s.webex_older()), ((1, 149, 149), false, Ok(false)));
    done(s);
}

/// Asked for while Webex couldn't be reached, a page can be asked for again once it can.
#[test]
fn an_older_page_is_asked_again_after_a_cut() {
    let mut s = listed("webex-window-cut");
    let status = |status| Said::Status { status, again: None };
    says(&mut s, status(Status::UpToDate));
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 100..150, true, true));
    says(&mut s, status(Status::Offline));
    assert_eq!((s.webex_older(), s.webex_older()), (Ok(true), Ok(false)));
    says(&mut s, status(Status::UpToDate));
    assert_eq!((s.webex_older(), s.webex_older()), (Ok(true), Ok(false)));
    done(s);
}

/// A page that isn't of this opening, or of this space, would leave a gap: it isn't taken.
#[test]
fn a_page_of_before_the_opening_is_let_go() {
    let mut s = listed("webex-window-stray");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..50, false, true));
    assert_eq!(shown(&s).2, 0);
    says(&mut s, messages(ROOF, 100..150, true, true));
    says(&mut s, messages(ROOF, 1..50, false, true));
    says(&mut s, messages(GARDEN, 150..160, true, true));
    // Hostile: another space's message among its own, and an id no message has.
    let stray = vec![message(GARDEN, 150), ChatMessage { id: "../x".into(), ..message(ROOF, 151) }];
    says(&mut s, Said::Messages { chat: ROOF.into(), messages: stray, fresh: true, older: true });
    assert_eq!(shown(&s), (100, 149, 50));
    // The same space opened again begins anew, asked of the worker again.
    asked(&mut s);
    s.webex_show(Some(ROOF.into()));
    assert_eq!((shown(&s).2, asked(&mut s)), (0, vec![opens(Some(ROOF), true)]));
    done(s);
}

/// 500 messages at most: the oldest go, or the newest once the user went back; what comes then isn't
/// taken, for it would follow a gap, and nothing is marked read.
#[test]
fn the_window_is_bounded() {
    let bound = WINDOW_MAX as i64;
    let mut s = listed("webex-window-bound");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1000..1000 + bound + 200, true, false));
    assert_eq!((shown(&s).2, shown(&s).1), (WINDOW_MAX, 1000 + bound + 199));
    let front = shown(&s).0;
    says(&mut s, messages(ROOF, 1000 + bound + 200..1000 + bound + 210, true, true));
    assert_eq!((shown(&s), s.webex_chats.more_before), ((front + 10, 1000 + bound + 209, WINDOW_MAX), true), "the oldest went");
    assert_eq!(s.webex_older(), Ok(true));
    says(&mut s, messages(ROOF, front - 40..front + 10, false, true));
    assert_eq!((shown(&s), s.webex_chats.newer_left_out), ((front - 40, front - 40 + bound - 1, WINDOW_MAX), true), "the newest went");
    asked(&mut s);
    says(&mut s, Said::Chats { rows: vec![at(ROOF, "Roof", 3, 1)], whole: false });
    says(&mut s, messages(ROOF, 2000..2001, true, true));
    assert_eq!((shown(&s).1, asked(&mut s)), (front - 40 + bound - 1, vec![]), "partly shown, it isn't read");
    done(s);
}

/// A change replaces the window's message, never adds one; a deletion keeps who and where, and reaches
/// the quotes of it.
#[test]
fn a_change_is_put_in_place() {
    let mut s = listed("webex-window-changed");
    s.webex_show(Some(ROOF.into()));
    let quote = Quote { id: "TQ00001".into(), line: "message 1".into(), ..Quote::default() };
    let answer = ChatMessage { quoted: Some(quote), ..message(ROOF, 3) };
    let all = vec![message(ROOF, 1), message(ROOF, 2), answer];
    says(&mut s, Said::Messages { chat: ROOF.into(), messages: all, fresh: true, older: false });
    let gone = ChatMessage { id: "TQ00001".into(), chat: ROOF.into(), deleted: Some(AT + 9), ..ChatMessage::default() };
    let edited = ChatMessage { edited: Some(AT + 9), body: quatrelle_mime::teams_text("other words"), ..message(ROOF, 2) };
    says(&mut s, Said::Changed { chat: ROOF.into(), messages: vec![gone.clone(), edited, message(ROOF, 7)] });
    let w = &s.webex_chats.window;
    assert_eq!((w.len(), w[0].deleted, w[0].created, w[0].sender.clone()), (3, Some(AT + 9), AT + 1, message(ROOF, 1).sender));
    assert_eq!((w[0].body.plain(), w[1].body.plain()), (String::new(), "other words".into()));
    let quoted = w[2].quoted.as_ref().unwrap();
    assert_eq!((quoted.deleted, quoted.line.as_str()), (true, ""), "its words are nowhere any more");
    says(&mut s, Said::Changed { chat: GARDEN.into(), messages: vec![ChatMessage { chat: GARDEN.into(), ..gone }] });
    assert_eq!(shown(&s), (1, 3, 3));
    done(s);
}

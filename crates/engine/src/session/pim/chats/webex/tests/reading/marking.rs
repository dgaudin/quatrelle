// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of how far a space is read: on screen, by the user's word, and kept unread.

use super::*;

fn unread(chat: &str, n: u32) -> Said {
    Said::Chats { rows: vec![at(chat, "Roof", 3, n)], whole: false }
}

fn row_unread(s: &Session, chat: &str) -> u32 {
    s.webex_chats.row(chat).unwrap().unread
}

/// On screen, in a window with the focus, a space is read up to its last message, once for each, whether
/// the message or its count comes first; and never before its messages are there.
#[test]
fn on_screen_it_is_read() {
    let mut s = listed("webex-mark-screen");
    says(&mut s, unread(ROOF, 2));
    s.webex_show(Some(ROOF.into()));
    assert_eq!(asked(&mut s), [opens(Some(ROOF), true)], "nothing of it is shown yet");
    says(&mut s, messages(ROOF, 1..4, true, false));
    assert_eq!(asked(&mut s), [up_to(ROOF, 3)]);
    s.webex_focus(true);
    says(&mut s, messages(ROOF, 1..4, true, false));
    assert_eq!(asked(&mut s), [], "once");
    says(&mut s, unread(ROOF, 0));
    says(&mut s, messages(ROOF, 4..5, true, true));
    assert_eq!(asked(&mut s), []);
    says(&mut s, unread(ROOF, 1));
    assert_eq!(asked(&mut s), [up_to(ROOF, 4)], "its count came after it");
    says(&mut s, unread(ROOF, 1));
    says(&mut s, messages(ROOF, 5..6, true, true));
    assert_eq!(asked(&mut s), [up_to(ROOF, 5)]);
    done(s);
}

/// In the background, or behind another module, it isn't; it is once it comes back. The worker is told
/// each time whether it is looked at.
#[test]
fn out_of_sight_it_isnt_read() {
    let mut s = listed("webex-mark-away");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..4, true, false));
    s.webex_focus(true);
    asked(&mut s);
    s.webex_focus(false);
    says(&mut s, unread(ROOF, 1));
    says(&mut s, messages(ROOF, 4..5, true, true));
    s.webex_focus(false);
    assert_eq!(asked(&mut s), [opens(Some(ROOF), false)], "told once, and not read");
    s.webex_focus(true);
    assert_eq!(asked(&mut s), [opens(Some(ROOF), true), up_to(ROOF, 4)]);
    s.module = Module::Mail;
    s.webex_focus(true);
    says(&mut s, messages(ROOF, 5..6, true, true));
    assert_eq!(asked(&mut s), [opens(Some(ROOF), false)]);
    s.module = Module::Webex;
    s.webex_focus(true);
    assert_eq!(asked(&mut s), [opens(Some(ROOF), true), up_to(ROOF, 5)]);
    done(s);
}

/// Marked unread, the open space stays so on screen, through the focus and what comes, until it is
/// opened again.
#[test]
fn marked_unread_it_stays_so_until_opened_again() {
    let mut s = listed("webex-mark-unread");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..4, true, false));
    asked(&mut s);
    s.run("webex.setRead", &json!({"chat": ROOF, "read": false})).unwrap();
    assert_eq!((row_unread(&s, ROOF), asked(&mut s)), (1, vec![Asked::Mark { chat: ROOF.into(), mark: Mark::Unread }]), "shown at once");
    says(&mut s, unread(ROOF, 1));
    s.webex_focus(false);
    s.webex_focus(true);
    says(&mut s, unread(ROOF, 2));
    says(&mut s, messages(ROOF, 4..5, true, true));
    assert_eq!((row_unread(&s, ROOF), asked(&mut s)), (2, vec![opens(Some(ROOF), false), opens(Some(ROOF), true)]));
    s.run("webex.open", &json!({"chat": ROOF})).unwrap();
    says(&mut s, messages(ROOF, 1..5, true, false));
    assert_eq!(asked(&mut s), [opens(Some(ROOF), true), up_to(ROOF, 4)]);
    done(s);
}

/// Read by the user's word: whole, at once; up to a message, the worker says what is left. Another
/// space marked unread doesn't keep the open one so.
#[test]
fn the_users_word_marks() {
    let mut s = listed("webex-mark-word");
    says(&mut s, unread(GARDEN, 4));
    s.run("webex.setRead", &json!({"chat": GARDEN, "read": true, "message": "TQ00002"})).unwrap();
    assert_eq!((row_unread(&s, GARDEN), asked(&mut s)), (4, vec![up_to(GARDEN, 2)]));
    s.run("webex.setRead", &json!({"chat": GARDEN, "read": true})).unwrap();
    assert_eq!((row_unread(&s, GARDEN), asked(&mut s)), (0, vec![Asked::Mark { chat: GARDEN.into(), mark: Mark::All }]));
    s.webex_show(Some(ROOF.into()));
    s.webex_mark(GARDEN, Mark::Unread).unwrap();
    assert_eq!(s.webex_chats.unread_kept, None);
    // Kept unread, then read by the same menu: what comes next is read again on screen.
    s.webex_mark(ROOF, Mark::Unread).unwrap();
    s.webex_mark(ROOF, Mark::All).unwrap();
    asked(&mut s);
    says(&mut s, unread(ROOF, 1));
    says(&mut s, messages(ROOF, 1..2, true, false));
    assert_eq!(asked(&mut s), [up_to(ROOF, 1)]);
    assert!(s.webex_mark("Uk9PTTM", Mark::All).is_err(), "not listed");
    assert_eq!(asked(&mut s), []);
    done(s);
}

/// Scrolled up, its last messages aren't on screen: what comes isn't read, and is announced as any other's,
/// until the bottom is there again. What the window said of another space doesn't hold for this one.
#[test]
fn scrolled_up_it_isnt_read() {
    let mut s = listed("webex-mark-scrolled");
    s.webex_show(Some(ROOF.into()));
    says(&mut s, messages(ROOF, 1..4, true, false));
    s.webex_focus(true);
    asked(&mut s);
    s.chat_end_shown(crate::ChatService::Webex, None);
    says(&mut s, messages(ROOF, 4..5, true, true));
    says(&mut s, unread(ROOF, 1));
    s.webex_focus(true);
    assert_eq!(asked(&mut s), [], "neither read, nor said to be out of sight");
    says(&mut s, Said::News { news: vec![announcing::news(ROOF, "TQ00004")] });
    assert_eq!(s.take_webex_announcements().len(), 1);
    s.chat_end_shown(crate::ChatService::Webex, Some(GARDEN));
    s.webex_focus(true);
    assert_eq!(asked(&mut s), []);
    s.chat_end_shown(crate::ChatService::Webex, Some(ROOF));
    s.webex_focus(true);
    assert_eq!(asked(&mut s), [up_to(ROOF, 4)]);
    done(s);
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the conversations a server opens to its users, and the user's own notes: the menu
//! beside "New conversation", and their window.

use super::*;
use crate::panes::talk::entering;

#[test]
fn the_menu_offers_only_what_can_be_done() {
    let (mut a, dir, jobs) = capable("talk-enter-offered");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    texts(&ctx, &mut a);
    let more = named_at(&ctx, &mut a, "New items");
    let press = |pressed| Event::PointerButton { pos: more, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(more), press(true), press(false)] {
        frame(&ctx, &mut a, vec![e]);
    }
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "New conversation with a customer").is_some(), "{seen:?}");
    for later in ["Open conversations…", "Note to self"] {
        assert!(rect_of(&seen, later).is_none(), "{later}");
    }
    assert!(entering::open(&a.session).is_none());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Listed { .. } | talk::Job::Note { .. } })));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_window_says_whose_server_and_what_was_refused() {
    let (mut a, dir, _) = capable("talk-enter-window");
    let ctx = egui::Context::default();
    let email = a.session.account("sample").unwrap().config.email.clone();
    a.ui.dialog = Some(Dialog::TalkEntering(Box::new(entering::EnteringForm { account: "sample".into(), error: None })));
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Open conversations").is_some() && rect_of(&seen, &email).is_some(), "{seen:?}");
    a.act(Action::Run("talk.openRooms", json!({"account": "sample"})));
    assert!(matches!(&a.ui.dialog, Some(Dialog::TalkEntering(f)) if f.error.is_some()));
    let _ = std::fs::remove_dir_all(dir);
}

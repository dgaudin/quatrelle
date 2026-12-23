// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: messages the server sends later: nothing of them is offered before it can be done, and
//! one refused comes back in the box with why.

use quatrelle_engine::model::pim::talk::TalkLater;

use super::*;
use crate::panes::talk::later;

#[test]
fn nothing_is_offered_before_it_can_be_done() {
    let (mut a, dir, jobs) = capable("talk-later-offered");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Write a message").is_some() && !seen.iter().any(|(t, _)| t.starts_with("Scheduled messages")), "{seen:?}");
    assert!(!labelled(&ctx, &mut a).iter().any(|(l, _)| l == "Send later"));
    assert!(later::open(&a.session, &r1()).is_none());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Laters { .. } })), "nor asked of the server");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_message_that_cant_be_scheduled_comes_back_in_the_box() {
    let (mut a, dir, _) = capable("talk-later-refused");
    for (at, why) in [(NOW - 60, "Pick a time in the future."), (NOW + 3_600, "This message couldn't be scheduled")] {
        a.ui.conversations.drafts.clear();
        a.act(Action::Run("talk.schedule", json!({"chat": r1(), "text": "See you", "at": at})));
        assert_eq!(held(&a).0, "See you");
        assert_eq!(a.ui.conversations.drafts.get(&r1()).unwrap().said(), Some(why));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The window lists them as the server says them, or says there are none.
#[test]
fn the_window_lists_what_waits() {
    let (mut a, dir, _) = capable("talk-later-window");
    let ctx = egui::Context::default();
    let read = |a: &mut MailApp, list| {
        a.session.apply(talk_event(talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask: 0, result: Ok(list) }))
    };
    read(&mut a, vec![TalkLater { id: "12".into(), text: "The quote is ready".into(), at: NOW + 3_600, ..Default::default() }]);
    a.ui.dialog = Some(Dialog::TalkLater(Box::new(later::LaterForm { chat: r1(), name: "Agenda".into(), ..Default::default() })));
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Scheduled messages").is_some() && rect_of(&seen, "The quote is ready").is_some(), "{seen:?}");
    read(&mut a, vec![]);
    assert!(rect_of(&texts(&ctx, &mut a), "No message is scheduled here").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

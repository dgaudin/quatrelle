// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a window opened again is as wide as the first time.

use super::*;

/// A poll made closes its window by itself, drawn empty a last time: the next one's is as wide as the
/// first, not as narrow as what was last drawn.
#[test]
fn the_window_opens_as_wide_as_the_first_time() {
    let mut s = Seen::new("talk-poll-again", None);
    let (a, chat) = (&mut s.a, row_id("sample", "r1"));
    let (ctx, size) = (egui::Context::default(), egui::vec2(1280.0, 800.0));
    let mut wide = Vec::new();
    for _ in 0..3 {
        let Action::Dialog(d) = poll::open(&chat, None, false) else { panic!("the window") };
        let id = egui::Id::unique(("dialog", std::mem::discriminant(&d)));
        a.ui.dialog = Some(d);
        settled_text_at(&ctx, a, "Create", size).expect("Create");
        wide.push(ctx.memory(|m| m.area_rect(id)).expect("its place").width());
        let Some(Dialog::TalkPoll(f)) = &mut a.ui.dialog else { panic!("the window is open") };
        f.making = true;
        a.session.talk_chats.polls.making = Some(PollMaking::Made);
        assert!(settled_text_at(&ctx, a, "Create", size).is_none() && a.ui.dialog.is_none(), "made: it closes");
    }
    assert!(wide[0] > 500.0, "{wide:?}");
    assert_eq!((wide[1], wide[2]), (wide[0], wide[0]), "{wide:?}");
}

/// Opened once in a narrow window of the app, it takes its width back when there is room for it.
#[test]
fn it_is_wide_again_once_there_is_room() {
    let mut s = Seen::new("talk-poll-room", None);
    let (a, chat) = (&mut s.a, row_id("sample", "r1"));
    let ctx = egui::Context::default();
    let mut wide = Vec::new();
    for size in [egui::vec2(420.0, 800.0), egui::vec2(1280.0, 800.0)] {
        let Action::Dialog(d) = poll::open(&chat, None, false) else { panic!("the window") };
        let id = egui::Id::unique(("dialog", std::mem::discriminant(&d)));
        a.ui.dialog = Some(d);
        settled_text_at(&ctx, a, "Create", size).expect("Create");
        wide.push(ctx.memory(|m| m.area_rect(id)).expect("its place").width());
        a.ui.dialog = None;
        settled_text_at(&ctx, a, "Create", size);
    }
    assert!(wide[0] < 430.0 && wide[1] > 500.0, "{wide:?}");
}

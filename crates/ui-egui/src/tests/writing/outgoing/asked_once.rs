// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A question about a message being written is asked in one window, that message's: with a reply
//! in the reading pane and another message in a window of its own, Esc in the reply asked in both.
//! Each put its buttons where the other's were, drawing over and over, and an answer given in the
//! other window was done to the other message.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1600.0, 1000.0);
const ASKED: &str = "Want to save your changes?";

/// A message written in a window of its own, and a reply in the reading pane: their ids.
fn two_written(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, u64, u64) {
    let (mut a, dir) = app(name);
    a.session.prefs.reply_window = false;
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Apart", "body": "Written in its window."}));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let apart = a.session.compose.as_ref().map(|c| c.id).expect("a new message");
    let k = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("mail.reply", json!({}));
    a.run("compose.update", json!({"body": "Written in the reading pane."}));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let reply = a.session.all_composes().find(|c| !c.window).map(|c| c.id).expect("a reply in the reading pane");
    assert_ne!(apart, reply);
    (a, dir, ctx, apart, reply)
}

fn times(shapes: &[egui::Shape], text: &str) -> usize {
    shapes.iter().filter(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == text)).count()
}

/// Esc in the reply: asked once, about it, its buttons under the question; No closes the reply
/// alone, the other message kept as it was.
#[test]
fn esc_in_the_reply_asks_about_it_alone() {
    let (mut a, dir, ctx, apart, reply) = two_written("asked-once");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    let mut shapes = Vec::new();
    for _ in 0..4 {
        shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        assert_eq!(times(&shapes, ASKED), 1, "asked in one window");
    }
    let title = text_at(&shapes, ASKED).expect("the question");
    for button in ["Yes", "No", "Cancel"] {
        let at = text_at(&shapes, button).unwrap_or_else(|| panic!("{button}"));
        assert!(at.y > title.y && (at.x - title.x).abs() < 260.0 && at.y - title.y < 160.0, "{button} at {at:?}, the question at {title:?}");
    }
    assert_eq!(a.ui.dialog_for, Some(reply));
    let no = settled_text_at(&ctx, &mut a, "No", SIZE).expect("No");
    click_at(&ctx, &mut a, no, 1, SIZE);
    let left: Vec<(u64, bool)> = a.session.all_composes().map(|c| (c.id, c.body.contains("Written in its window."))).collect();
    assert_eq!(left, [(apart, true)], "only the reply is closed");
    let _ = std::fs::remove_dir_all(dir);
}

/// Two messages, each in its window, and a question that doesn't say whose it is (Ctrl+Enter's):
/// it's the one's acted on, and stays its own though the other is gone to.
#[test]
fn a_question_stays_its_messages() {
    let (mut a, dir, ctx, apart, reply) = two_written("asked-whose");
    assert!(a.use_compose(reply));
    a.ui.dialog_for = None;
    a.ui.dialog = Some(Dialog::CtrlEnter { remember: false });
    for _ in 0..3 {
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        assert_eq!(times(&shapes, "Send this message?"), 1);
        assert_eq!(a.ui.dialog_for, Some(reply));
        assert!(a.use_compose(apart), "the other is gone to");
    }
    // Its message gone, so is the question: it would be answered for another.
    a.act(crate::Action::ForCompose(reply, Box::new(crate::Action::Run("compose.close", json!({"save": false})))));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile in effect: a question answered in one window doesn't draw the next one there. Esc then
/// Cancel in the window of a message, and Ctrl+Enter in the reply asked « Send this message? » in
/// that window: Send would have sent the other message.
#[test]
fn a_question_answered_says_nothing_of_the_next() {
    let (mut a, dir, ctx, apart, reply) = two_written("asked-next");
    a.act(crate::Action::ForCompose(apart, Box::new(crate::Action::Dialog(Dialog::SaveChanges))));
    let cancel = {
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        settled_text_at(&ctx, &mut a, "Cancel", SIZE).expect("Cancel")
    };
    assert_eq!(a.ui.dialog_for, Some(apart));
    click_at(&ctx, &mut a, cancel, 1, SIZE);
    assert!(a.ui.dialog.is_none() && a.ui.dialog_for.is_none(), "{:?}", a.ui.dialog_for);
    // Now in the reply: whichever way it's opened, it's the reply's.
    for d in [Dialog::CtrlEnter { remember: false }, Dialog::EmptySubject] {
        assert!(a.use_compose(reply));
        a.act(crate::Action::Dialog(d));
        assert_eq!(a.ui.dialog_for, Some(reply));
        a.ui.dialog = None;
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert!(a.use_compose(reply));
    a.act(crate::Action::Templates { new: false, text: None });
    assert_eq!(a.ui.dialog_for, Some(reply));
    let _ = std::fs::remove_dir_all(dir);
}

// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the user wrote for a thread stays within reach whatever becomes of it: a message that
//! wasn't sent, and what is being written in its box. With `QUATRELLE_FRAME_PNG` set to a folder, the
//! conversation is painted there.

use quatrelle_engine::model::pim::teams::{Block, ChatText, OutState, Outgoing, Run, Unsent};

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::panes::conversations::thread_draft;

const WIDE: f32 = 1600.0;
const UNSENT: &str = "This message couldn't be sent";
const GONE: &str = "This thread is no longer there";

fn going(seq: u64, thread: Option<&str>, state: OutState) -> Outgoing {
    let run = Run { text: format!("Word {seq}"), ..Run::default() };
    let body = ChatText { blocks: vec![Block { runs: vec![run], ..Block::default() }] };
    Outgoing { seq, local: format!("l{seq}"), chat: r1(), body, thread: thread.map(Into::into), state, ..Outgoing::default() }
}

fn refused_as(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

fn outbox(a: &mut MailApp, outgoing: Vec<Outgoing>) {
    a.session.apply(talk_event(talk::Event::Outbox { account: "sample".into(), outgoing }));
}

/// The threads of `r1`, as its worker says them now.
fn listed(a: &mut MailApp, threads: Vec<ThreadSummary>) {
    a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads, up_to: 7 }));
}

fn said(a: &mut MailApp) -> Vec<String> {
    std::mem::take(&mut a.session.notices).into_iter().map(|n| n.text).collect()
}

/// Refused once its thread is closed, a message is said with the thread's name, and is in the
/// conversation under it, to be sent again, copied or deleted; there still when that thread is gone.
#[test]
fn a_message_refused_out_of_sight_is_said_and_found_in_its_conversation() {
    let (mut a, dir, jobs) = threaded("talk-threads-unsent", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    outbox(&mut a, vec![going(1, Some("5"), OutState::Waiting)]);
    outbox(&mut a, vec![going(1, Some("5"), refused_as(Unsent::Refused))]);
    a.logic(&ctx);
    assert_eq!(said(&mut a), Vec::<String>::new(), "its box is there to show it");
    let both = panes(&ctx, &mut a, WIDE);
    assert_eq!((where_is(&both, "Not sent").len(), where_is(&both, "In the thread “Delivery”").len()), (1, 0));
    // Closed: the next one refused is told.
    a.act(Action::Run("talk.closeThread", json!({"chat": r1()})));
    outbox(&mut a, vec![going(1, Some("5"), refused_as(Unsent::Refused)), going(2, Some("5"), OutState::Sending), going(3, None, OutState::Waiting)]);
    said(&mut a);
    let failed = || vec![going(2, Some("5"), refused_as(Unsent::ThreadGone)), going(3, None, refused_as(Unsent::Refused))];
    outbox(&mut a, failed());
    a.logic(&ctx);
    assert_eq!(said(&mut a), [format!("Agenda › Delivery: {UNSENT}")], "not the conversation's, which is on screen");
    let shown = panes(&ctx, &mut a, WIDE);
    let one = |shown: &[(String, egui::Rect)], text: &str| where_is(shown, text).len();
    assert_eq!((one(&shown, "Word 2"), one(&shown, "In the thread “Delivery”"), one(&shown, GONE)), (1, 1, 1), "{shown:?}");
    assert_eq!((one(&shown, "Not sent"), one(&shown, "Retry"), one(&shown, "Copy"), one(&shown, "Delete")), (2, 2, 2, 2));
    // Its thread gone from the list, it is there all the same.
    listed(&mut a, vec![]);
    let shown = panes(&ctx, &mut a, WIDE);
    assert_eq!((one(&shown, "Word 2"), one(&shown, "In a thread")), (1, 1), "{shown:?}");
    let size = egui::vec2(WIDE, SIZE.1 as f32);
    let its = |name: &str, shown: &[(String, egui::Rect)]| {
        let row = where_is(shown, "In a thread")[0].bottom();
        where_is(shown, name).into_iter().find(|r| r.top() > row).expect("under it").center()
    };
    let copied = click_for_text(&ctx, &mut a, its("Copy", &shown), size);
    assert_eq!(copied.as_deref(), Some("Word 2"));
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, its("Delete", &shown), 1, size);
    let dropped = |j: &Job| matches!(j, Job::Talk { job: talk::Job::Discard { local, .. } } if local == "l2");
    assert!(jobs.borrow().iter().any(dropped), "{:?}", jobs.borrow());
    // Another module, and another conversation.
    a.session.module = quatrelle_engine::Module::Mail;
    outbox(&mut a, vec![going(3, None, OutState::Waiting)]);
    outbox(&mut a, vec![going(3, None, refused_as(Unsent::Unconfirmed))]);
    a.logic(&ctx);
    assert_eq!(said(&mut a), [format!("Agenda: {UNSENT}")]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A click at `at`, and what it put on the clipboard.
fn click_for_text(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, size: egui::Vec2) -> Option<String> {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut copied = None;
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        for c in out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                copied = Some(t);
            }
        }
    }
    copied
}

/// What was being written in a thread that is gone comes in the conversation's box, which says why; never
/// over what is written there, nor in with it: it waits for that to go.
#[test]
fn what_was_written_in_a_thread_that_is_gone_is_in_its_conversations_box() {
    let (mut a, dir, _) = threaded("talk-threads-left", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    seen(&ctx, &mut a, WIDE);
    let there = thread_draft(&r1(), "5");
    let text = |a: &mut MailApp, key: &str| a.ui.conversations.drafts.get(key).map(|d| d.text.clone()).unwrap_or_default();
    draft(&mut a.ui.conversations, &there).text = "I'll be there".into();
    draft(&mut a.ui.conversations, &r1()).text = "Good".into();
    a.act(Action::Run("talk.closeThread", json!({"chat": r1()})));
    a.logic(&ctx);
    assert_eq!((text(&mut a, &r1()), text(&mut a, &there)), ("Good".into(), "I'll be there".into()), "closed, it can be opened");
    listed(&mut a, vec![]);
    a.logic(&ctx);
    assert_eq!((text(&mut a, &r1()), text(&mut a, &there)), ("Good".into(), "I'll be there".into()));
    // Elsewhere meanwhile, nothing moves.
    open(&mut a, "r2");
    draft(&mut a.ui.conversations, &r1()).text.clear();
    a.logic(&ctx);
    assert_eq!(text(&mut a, &there), "I'll be there");
    open(&mut a, "r1");
    listed(&mut a, vec![]);
    a.logic(&ctx);
    assert_eq!((text(&mut a, &r1()), text(&mut a, &there)), ("I'll be there".into(), String::new()));
    let shown = panes(&ctx, &mut a, WIDE);
    assert_eq!(where_is(&shown, GONE).len(), 1, "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The conversation with two that weren't sent, painted.
#[test]
fn what_wasnt_sent_light_dark_and_arabic() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (name, lang, dark) in [("light", "fr", false), ("dark", "en", true), ("arabic", "ar", false)] {
        let (mut a, dir, _) = threaded("talk-threads-unsent-frame", true, true);
        (a.ui.dark, a.ui.language) = (Some(dark), lang.into());
        outbox(&mut a, vec![going(1, Some("5"), refused_as(Unsent::Refused)), going(2, Some("4"), refused_as(Unsent::ThreadGone))]);
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").filter(|_| lang == "ar").and_then(|p| std::fs::read(p).ok()) {
            crate::theme::install_fonts_with(&ctx, None, None, Vec::new(), Some(font));
            a.ui.fonts_ready = true;
        }
        for _ in 0..12 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-unsent-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let words = texts_of(&shapes).into_iter().filter(|(t, _)| t.starts_with("Word ")).count();
        assert_eq!(words, 2, "{name}");
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}

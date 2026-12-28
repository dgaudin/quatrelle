// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Undo on a message just sent: its notice in the corner, Ctrl+Z, the setting, and
//! closing Quatrelle meanwhile.

use super::*;

/// The app with a message being written beside the list, Sends kept back ten seconds.
fn undoing(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Sent) {
    let (mut a, dir, ctx, jobs) = writing(name, "Plans");
    a.session.prefs.undo_send = 10;
    (a, dir, ctx, jobs)
}

/// `secs` after the test's start.
fn at(a: &mut MailApp, secs: i64) {
    a.services = Box::new(NullServices(NOW + secs));
}

fn drawn(texts: &[String], text: &str) -> bool {
    texts.iter().any(|t| t == text)
}

/// What a screen reader is told by itself of the messages kept back.
fn read_out(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    let live = tree.nodes.iter().filter(|(_, n)| n.live() == Some(egui::accesskit::Live::Polite));
    live.filter_map(|(_, n)| n.label()).filter(|l| l.contains("Sending in")).map(str::to_string).collect()
}

/// Sent, the message leaves the pane and its notice counts down, whatever the page; Undo brings
/// it back there as it was. Let be, it goes once.
#[test]
fn its_notice_counts_down_and_undoes() {
    let (mut a, dir, ctx, jobs) = undoing("held-notice");
    let before = as_written(&a).unwrap();
    a.run("compose.send", json!({}));
    assert!(a.session.all_composes().next().is_none());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(read_out(&ctx, &mut a), ["Sending in 10 s. Undo (Ctrl+Z)"], "read out with what it does");
    at(&mut a, 3);
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "mail");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_texts(&ctx, &mut a);
    assert!(drawn(&texts, "Sending in 7 s") && drawn(&texts, "Plans"), "{texts:?}");
    assert_eq!(read_out(&ctx, &mut a), ["Sending in 10 s. Undo (Ctrl+Z)"], "the same words: not read out each second");
    let undo = settled_text_at(&ctx, &mut a, "Undo (Ctrl+Z)", egui::vec2(1280.0, 800.0)).unwrap();
    click(&ctx, &mut a, undo);
    assert!(a.ui.backstage.is_none(), "brought in sight");
    let back = as_written(&a).unwrap();
    assert_eq!(quatrelle_engine::Compose { saved_id: String::new(), saved_at: None, unlisted: false, ..back }, before);
    at(&mut a, 60);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(went(&jobs), 0);
    a.run("compose.send", json!({}));
    at(&mut a, 70);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(went(&jobs), 1);
    assert!(!drawn_texts(&ctx, &mut a).iter().any(|t| t.starts_with("Sending in")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+Z undoes the last Send, in any module; not with the keyboard in a box, whose own it is.
#[test]
fn ctrl_z_undoes_the_last_send() {
    let (mut a, dir, ctx, _) = undoing("held-ctrl-z");
    a.run("compose.send", json!({}));
    frame(&ctx, &mut a, vec![]);
    a.ui.focus_search = true;
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.search_focused);
    frame(&ctx, &mut a, tap(Key::Z, Modifiers::COMMAND));
    assert_eq!(a.session.held_sends().len(), 1, "the search box's");
    ctx.memory_mut(|m| m.stop_text_input());
    a.session.module = quatrelle_engine::Module::Calendar;
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, tap(Key::Z, Modifiers::COMMAND));
    assert!(a.session.held_sends().is_empty() && a.session.compose.is_some());
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail, "where it's written");
    let _ = std::fs::remove_dir_all(dir);
}

/// Five at once: the last three, the others a click away, each with its Undo.
#[test]
fn past_three_the_others_are_a_click_away() {
    let (mut a, dir, ctx, _) = undoing("held-five");
    let account = a.session.compose.as_ref().unwrap().account.clone();
    a.session.compose = None;
    for n in 1..=5 {
        a.run("mail.new", json!({"account": account}));
        a.run("compose.update", json!({"to": "ann@studio.example", "subject": format!("Plan {n}"), "body": "See you"}));
        a.run("compose.send", json!({}));
    }
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_texts(&ctx, &mut a);
    let plans = |texts: &[String]| texts.iter().filter(|t| t.starts_with("Plan ")).cloned().collect::<Vec<_>>();
    assert_eq!(plans(&texts), ["Plan 5", "Plan 4", "Plan 3"]);
    let more = settled_text_at(&ctx, &mut a, "and 2 more", egui::vec2(1280.0, 800.0)).unwrap();
    click(&ctx, &mut a, more);
    assert_eq!(plans(&drawn_texts(&ctx, &mut a)), ["Plan 5", "Plan 4", "Plan 3", "Plan 2", "Plan 1"]);
    // The first of them, by its own Undo (the lowest one drawn).
    let undo = settled_text_at(&ctx, &mut a, "Undo", egui::vec2(1280.0, 800.0)).unwrap();
    click(&ctx, &mut a, undo);
    assert_eq!(a.session.compose.as_ref().map(|c| c.subject.as_str()), Some("Plan 1"));
    assert_eq!(a.session.held_sends().len(), 4);
    let _ = std::fs::remove_dir_all(dir);
}

/// A frame in which the window is asked to close; whether it's let.
fn close(ctx: &egui::Context, a: &mut MailApp) -> bool {
    let info = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let told = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
    !told.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose))
}

/// Closing meanwhile: the message goes at once, the close waits for it, and goes on by itself once
/// the server has it, or the Outbox. Refused, the message is back and it's asked about.
#[test]
fn closing_sends_it_and_waits_for_it() {
    for (n, how) in ["sent", "queued", "refused"].into_iter().enumerate() {
        let (mut a, dir, ctx, jobs) = undoing(["held-close-sent", "held-close-queued", "held-close-refused"][n]);
        let account = a.session.compose.as_ref().unwrap().account.clone();
        a.run("compose.send", json!({}));
        frame(&ctx, &mut a, vec![]);
        assert!(!close(&ctx, &mut a), "{how}: held");
        assert_eq!(went(&jobs), 1, "{how}");
        assert!(matches!(a.ui.dialog, Some(Dialog::LostOnClose { sending: 1, .. })), "{how}: {:?}", a.ui.dialog);
        frame(&ctx, &mut a, vec![]);
        let id = jobs.borrow().iter().find_map(|j| if let quatrelle_engine::model::Job::Send { id, .. } = j { Some(*id) } else { None }).unwrap();
        a.session.apply(match how {
            "sent" => MailEvent::Sent { account, id },
            "queued" => MailEvent::Queued { account, id, error: "offline".into() },
            _ => MailEvent::SendFailed { account, id, error: "refused".into(), unconfirmed: false },
        });
        frame(&ctx, &mut a, vec![]);
        if how == "refused" {
            assert!(matches!(a.ui.dialog, Some(Dialog::SaveOnClose(1))), "{:?}", a.ui.dialog);
        } else {
            assert!(a.ui.dialog.is_none() && a.ui.closing_anyway, "{how}: it closes");
            assert!(close(&ctx, &mut a), "{how}");
        }
        assert_eq!(went(&jobs), 1, "{how}: once");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// With another message being written, that one is asked about first, then the one on its way.
#[test]
fn closing_while_writing_still_waits_for_it() {
    let (mut a, dir, ctx, jobs) = undoing("held-close-writing");
    let account = a.session.compose.as_ref().unwrap().account.clone();
    a.run("compose.send", json!({}));
    a.run("mail.new", json!({"account": account}));
    a.run("compose.update", json!({"subject": "Half written"}));
    frame(&ctx, &mut a, vec![]);
    assert!(!close(&ctx, &mut a));
    assert_eq!(went(&jobs), 1);
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveOnClose(1))));
    a.ui.dialog = None;
    a.act(crate::Action::CloseAnyway);
    assert!(matches!(a.ui.dialog, Some(Dialog::LostOnClose { sending: 1, .. })), "{:?}", a.ui.dialog);
    // Close anyway: not asked again.
    a.ui.dialog = None;
    a.act(crate::Action::CloseAnyway);
    assert!(a.ui.closing_anyway);
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Mail: off at first; ten seconds chosen is set. Off, the window's Send is what
/// it was: gone at once, in sight until it has.
#[test]
fn it_is_chosen_in_options_and_off_at_first() {
    let (mut a, dir, ctx, jobs) = writing("held-options", "Plans");
    a.run("compose.send", json!({}));
    assert!(a.session.held_sends().is_empty() && a.session.compose.as_ref().is_some_and(|c| c.sending));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(went(&jobs), 1);
    let tall = egui::vec2(1280.0, 3000.0);
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "mail");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], tall);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], tall);
    let ten = text_at(&shapes, "10 s").expect("10 s is drawn");
    click_at(&ctx, &mut a, ten, tall);
    assert_eq!(a.session.prefs.undo_send, 10);
    let _ = std::fs::remove_dir_all(dir);
}

/// Sent as Quatrelle starts (`--cmd`), where nobody is there to undo it: it goes at once.
#[test]
fn a_send_said_not_to_be_undone_goes_at_once() {
    let (mut a, dir, ctx, jobs) = undoing("held-script");
    a.run("compose.send", json!({"undoable": false}));
    assert!(a.session.held_sends().is_empty());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(went(&jobs), 1);
    let _ = std::fs::remove_dir_all(dir);
}

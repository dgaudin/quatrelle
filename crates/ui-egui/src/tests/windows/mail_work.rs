// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the ribbon's last small pieces. Mail's Home makes a meeting about the message
//! selected (Respond's Meeting, small beside Forward, More holding Forward as attachment); Folder
//! copies a folder where its server can (greyed where it can't) and orders the folder pane from A
//! to Z; Send / Receive shows the work going on in a small window and cancels what stops with
//! nothing lost, saying so.

use super::ribbons::main_ribbon::{click, size, texts};
use super::*;
use crate::RibbonTab;

/// Where `label` is drawn on top, once settled.
fn at(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Option<egui::Pos2> {
    settled_text_at(ctx, a, label, size())
}

/// Reply with Meeting from Respond's Meeting button, small beside Forward.
fn meeting_from_its_button(ctx: &egui::Context, a: &mut MailApp) {
    let button = at(ctx, a, "Meeting").expect("Respond's Meeting");
    click_at(ctx, a, button, 1, size());
}

/// Respond's Meeting: greyed without a message; for the one selected, its subject, its sender
/// invited, never the user, its text; nothing sent. More, under it, holds Forward as attachment.
#[test]
fn mail_home_meeting_invites_those_the_message_went_to() {
    let (mut a, dir) = app("ribbon-meeting");
    let ctx = egui::Context::default();
    a.ui.tab = RibbonTab::Home;
    a.session.selection.clear();
    meeting_from_its_button(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && a.ui.event_windows.is_empty(), "greyed without a message");
    let me = a.session.accounts.first().map(|x| x.config.email.clone()).unwrap();
    let m = a.session.list.iter().find(|m| m.from.email != me && !m.from.email.is_empty()).cloned().unwrap();
    a.run("list.open", json!({"key": m.key.to_id()}));
    let (meeting, more) = (at(&ctx, &mut a, "Meeting").expect("Meeting"), at(&ctx, &mut a, "More").expect("More"));
    assert!((more.x - meeting.x).abs() < 20.0 && more.y > meeting.y, "small, stacked: {meeting:?} {more:?}");
    click_at(&ctx, &mut a, more, 1, size());
    let item = at(&ctx, &mut a, "Forward as attachment").expect("Forward as attachment in More's menu");
    click_at(&ctx, &mut a, item, 1, size());
    assert!(a.session.compose.is_some(), "forwarded as attachment");
    a.run("compose.discard", json!({}));
    meeting_from_its_button(&ctx, &mut a);
    // In a window of its own, as every appointment opens (or a dialog where there are none).
    let f = match a.ui.dialog.take() {
        Some(Dialog::Event(f)) => Some(*f),
        _ => a.ui.event_windows.pop().map(|(_, f)| *f),
    };
    let Some(f) = f else { panic!("a meeting opens") };
    assert_eq!(f.summary, m.subject);
    assert!(f.guests.contains(&m.from.email), "its sender invited: {}", f.guests);
    assert!(!f.guests.to_lowercase().contains(&me.to_lowercase()), "never the user: {}", f.guests);
    assert!(!f.description.trim().is_empty(), "the message read: its text goes in");
    assert!(a.session.outbox.is_empty(), "nothing sent");
    let _ = std::fs::remove_dir_all(dir);
}

/// Copy folder: greyed, saying why, for the sample mailbox (kept on this computer); where the
/// server copies folders, the destination chosen as Move does, the copy goes to the engine.
#[test]
fn the_folder_tab_copies_a_folder_where_its_server_can() {
    let (mut a, dir) = app("ribbon-copy-folder");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "Projects"}));
    a.ui.tab = RibbonTab::Folder;
    click(&ctx, &mut a, "Copy folder");
    assert!(a.ui.dialog.is_none(), "greyed: the sample mailbox doesn't copy folders from here");
    // As an IMAP account's.
    a.session.accounts.iter_mut().for_each(|x| x.config.imap.host = "imap.studio.example".into());
    click(&ctx, &mut a, "Copy folder");
    assert!(matches!(&a.ui.dialog, Some(Dialog::MoveFolder { folder, copy: true, .. }) if folder == "Projects"), "{:?}", a.ui.dialog.is_some());
    let shown = texts(&ctx, &mut a);
    assert!(shown.iter().any(|t| t == "Copy “Projects” to"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "The folder and every folder in it are copied on the server; nothing is taken from it."));
    let to = at(&ctx, &mut a, "Archive").expect("Archive offered");
    click_at(&ctx, &mut a, to, 1, size());
    assert!(a.ui.dialog.is_none(), "chosen: the copy goes");
    let lines = a.session.work_lines();
    assert!(lines.iter().any(|l| l.kind == quatrelle_engine::WorkKind::CopyFolder && l.what == "Projects"), "{lines:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Show all folders A to Z: the special folders but the top four go among the rest from A to
/// Z (Deleted Items comes up above Archive), and back again.
#[test]
fn show_all_folders_a_to_z_orders_the_folder_pane() {
    let (mut a, dir) = app("ribbon-a-to-z");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "Projects"}));
    a.ui.tab = RibbonTab::Folder;
    let ys = |ctx: &egui::Context, a: &mut MailApp| {
        (at(ctx, a, "Deleted Items").unwrap().y, at(ctx, a, "Archive").unwrap().y, at(ctx, a, "Junk Email").unwrap().y)
    };
    let (trash, archive, junk) = ys(&ctx, &mut a);
    assert!(archive < junk && junk < trash, "every special folder first, in its order");
    click(&ctx, &mut a, "Show all folders A to Z");
    assert!(a.session.prefs.folders_a_to_z);
    let (trash, archive, junk) = ys(&ctx, &mut a);
    assert!(trash < archive && archive < junk, "the top four, then from A to Z");
    click(&ctx, &mut a, "Show all folders A to Z");
    assert!(!a.session.prefs.folders_a_to_z);
    let (trash, archive, _) = ys(&ctx, &mut a);
    assert!(archive < trash, "back as it was");
    let _ = std::fs::remove_dir_all(dir);
}

/// Show progress opens a small window of the work going on; Cancel all stops what stops with
/// nothing lost, the window saying it was cancelled; the window closes.
#[test]
fn send_receive_shows_progress_and_cancels_all() {
    let (mut a, dir) = app("ribbon-progress");
    let ctx = egui::Context::default();
    a.ui.tab = RibbonTab::SendReceive;
    click(&ctx, &mut a, "Cancel all");
    assert!(a.session.notices.iter().all(|n| !n.text.contains("cancelled")), "greyed: nothing to cancel");
    click(&ctx, &mut a, "Show progress");
    assert!(a.ui.progress.is_some());
    let shown = texts(&ctx, &mut a);
    assert!(shown.iter().any(|t| t == "Progress") && shown.iter().any(|t| t == "Nothing is going on."), "{shown:?}");
    // A search of the servers going on: listed, then cancelled from the window.
    a.session.server_search =
        Some(quatrelle_engine::ServerSearch { id: 4, query: "storyboard".into(), pending: 1, found: Default::default(), errors: Vec::new() });
    // Read again at once (the window reads the work each second of its clock).
    a.ui.progress = Some(Default::default());
    let shown = texts(&ctx, &mut a);
    assert!(shown.iter().any(|t| t == "Searching the servers for “storyboard”"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "Every account"), "{shown:?}");
    click(&ctx, &mut a, "Cancel all");
    assert!(a.session.server_search.as_ref().is_some_and(|ss| ss.pending == 0), "stopped, what it found kept");
    assert!(a.session.notices.iter().any(|n| n.text == "The search of the servers was cancelled"), "{:?}", a.session.notices);
    let shown = texts(&ctx, &mut a);
    assert!(shown.iter().any(|t| t == "Searching the servers for “storyboard” — cancelled, what was done is kept"), "{shown:?}");
    click(&ctx, &mut a, "Close");
    assert!(a.ui.progress.is_none(), "closed");
    let _ = std::fs::remove_dir_all(dir);
}

fn popped(name: &str) -> (MailApp, std::path::PathBuf, Vec<MessageKey>) {
    let (mut a, dir) = app(name);
    let rows = a.session.row_keys();
    a.run("message.popOut", json!({"key": rows[0].to_id()}));
    (a, dir, rows)
}

/// What the message windows show now.
fn shown(a: &MailApp) -> Vec<MessageKey> {
    a.session.windows.iter().map(|w| w.key.clone()).collect()
}

/// Ctrl+. shows the next message in the same window, Ctrl+, the one before; the window's ribbon
/// has both arrows, the one with nothing to go to dimmed (its click does nothing).
#[test]
fn a_message_window_goes_on_to_the_next_message_and_back() {
    let (mut a, dir, rows) = popped("message-window-step");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    // Both arrows in the window's ribbon.
    assert!(settled_text_at(&ctx, &mut a, "Previous message", size()).is_some(), "the previous arrow");
    assert!(settled_text_at(&ctx, &mut a, "Next message", size()).is_some(), "the next arrow");
    // Ctrl+. : the next message, in the same window.
    frame(&ctx, &mut a, vec![key(Key::Period, Modifiers::COMMAND)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a), [rows[1].clone()], "the next message");
    let own = egui::ViewportId::from_hash_of(("message-window", rows[0].to_id()));
    assert_eq!(a.ui.window_of.get(&rows[1].to_id()), Some(&own), "the same window, not a new one");
    // The ribbon's Next arrow goes on as the key does.
    let next = settled_text_at(&ctx, &mut a, "Next message", size()).expect("the next arrow");
    click_at(&ctx, &mut a, next, 1, size());
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a), [rows[2].clone()], "the arrow goes on too");
    // Ctrl+, back to the first; there, the dimmed arrow and the key do nothing, and say nothing.
    frame(&ctx, &mut a, vec![key(Key::Comma, Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![key(Key::Comma, Modifiers::COMMAND)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a), [rows[0].clone()], "and back to the first");
    let prev = settled_text_at(&ctx, &mut a, "Previous message", size()).expect("the previous arrow");
    click_at(&ctx, &mut a, prev, 1, size());
    frame(&ctx, &mut a, vec![key(Key::Comma, Modifiers::COMMAND)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a), [rows[0].clone()], "nothing before the first: the dimmed arrow and the key do nothing");
    assert!(a.ui.toasts.is_empty(), "and nothing said: {:?}", a.ui.toasts);
    // Gone on to the next, and the first opened again from the list: two windows, not one drawn
    // twice (the first's own window was the one that went on).
    frame(&ctx, &mut a, vec![key(Key::Period, Modifiers::COMMAND)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a), [rows[1].clone()]);
    a.run("message.popOut", json!({"key": rows[0].to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(shown(&a).len(), 2, "two windows open");
    let ids: std::collections::HashSet<egui::ViewportId> = a.ui.window_of.values().copied().collect();
    assert_eq!(ids.len(), 2, "two windows drawn, not one twice: {ids:?}");
    let _ = std::fs::remove_dir_all(dir);
}

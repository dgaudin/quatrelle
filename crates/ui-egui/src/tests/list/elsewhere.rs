// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a conversation's messages in the account's other folders, listed above the message
//! read with their folder's name, and the setting that turns them off.

use super::*;
use crate::RibbonTab;
use crate::tests::pictures::{WINDOW, raster::Screen};
use crate::tests::windows::main_ribbon::{click, texts};

/// The app on a conversation of the Inbox with the user's answer in Sent Items, its list
/// unfolded: the answer's key too.
pub(super) fn answered(name: &str) -> (MailApp, std::path::PathBuf, quatrelle_engine::model::MessageKey) {
    let (mut a, dir) = app(name);
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("view.conversations", json!({"on": true}));
    a.run("view.expandConversation", json!({"on": true}));
    let first = a.session.threads.iter().find(|t| t.messages.len() > 1).and_then(|t| t.messages.first()).and_then(|&i| a.session.list.get(i));
    let first = first.expect("a conversation in the sample").clone();
    let store = a.session.store.clone().unwrap();
    let mut sent = store.load_folder("sample", "Sent").unwrap();
    let mut mine = quatrelle_engine::model::Summary::clone(&first);
    mine.key = quatrelle_engine::model::MessageKey { folder: "Sent".into(), validity: sent.validity, uid: sent.uid_next, ..mine.key };
    (mine.message_id, mine.in_reply_to, mine.references) = ("mine@x".into(), first.message_id.clone(), vec![first.message_id.clone()]);
    mine.from = quatrelle_engine::model::EmailAddress { name: "Quill Answers".into(), email: "riley@example.org".into() };
    let key = mine.key.clone();
    sent.uid_next += 1;
    sent.messages.push(mine);
    store.save_folder("sample", "Sent", &sent).unwrap();
    // As a sync says it wrote the folder.
    a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: "Sent".into() });
    a.run("list.open", json!({"key": first.key.to_id()}));
    (a, dir, key)
}

/// Frames until the conversation was looked for in every folder (a page of a list a frame,
/// where there's no lane).
pub(super) fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..200 {
        frame(ctx, a, vec![]);
        if !a.session.looking_elsewhere() {
            return;
        }
    }
    panic!("the look never ended");
}

#[test]
fn an_answer_in_sent_items_is_listed_with_its_folder_and_opens() {
    let (mut a, dir, mine) = answered("elsewhere-listed");
    let ctx = egui::Context::default();
    let rows = a.session.list.len();
    settle(&ctx, &mut a);
    assert_eq!(a.session.list.len(), rows, "not in the list");
    let of = |a: &MailApp| a.session.reading.as_ref().map_or(0, |r| r.thread.len());
    let n = of(&a);
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Quill Answers"), "{drawn:?}");
    assert!(drawn.iter().any(|t| t.ends_with(&format!("of {n} in this conversation"))), "{drawn:?}");
    // Its folder's name, beside the folder pane's own.
    let named = |drawn: &[String]| drawn.iter().filter(|t| *t == "Sent Items").count();
    let with = named(&drawn);
    click(&ctx, &mut a, "Quill Answers");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(mine));
    assert!(
        matches!(&a.session.view, quatrelle_engine::View::Folder { folder, .. } if folder == "INBOX"),
        "the Inbox stays open: {:?}",
        a.session.view
    );
    settle(&ctx, &mut a);
    assert_eq!(of(&a), n, "the conversation stays around it");
    // Turned off from View › Conversation settings.
    a.ui.tab = RibbonTab::View;
    click(&ctx, &mut a, "Conversation settings");
    click(&ctx, &mut a, "Show messages from other folders");
    assert!(!a.session.prefs.conversation_folders);
    settle(&ctx, &mut a);
    let drawn = texts(&ctx, &mut a);
    assert!(!drawn.iter().any(|t| t == "Quill Answers") && named(&drawn) < with, "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing in the conversation's rows is drawn over something else: a long preview ran under the
/// message's time, neither readable.
#[test]
fn a_rows_preview_ends_before_its_time() {
    let (mut a, dir, _) = answered("elsewhere-overlap");
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    texts(&ctx, &mut a);
    let drawn: Vec<(String, egui::Rect)> = frame_shapes(&ctx, &mut a, vec![], WINDOW)
        .into_iter()
        .filter_map(
            |s| if let egui::Shape::Text(t) = s { Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))) } else { None },
        )
        .collect();
    let row = drawn.iter().find(|(t, _)| t == "Quill Answers").expect("the answer's row").1;
    let line: Vec<&(String, egui::Rect)> =
        drawn.iter().filter(|(_, r)| r.left() >= row.left() && (r.center().y - row.center().y).abs() < 6.0).collect();
    assert!(line.len() >= 4, "its sender, folder, preview and time: {line:?}");
    for (i, (what, r)) in line.iter().enumerate() {
        for (other, o) in line.iter().skip(i + 1) {
            assert!(r.right() <= o.left() || o.right() <= r.left(), "{what:?} over {other:?}: {r:?} {o:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The conversation as the screen shows it, in both themes: written to `MC_PICTURES` as PNGs
/// (`conversation-light.png`, `conversation-dark.png`), to be looked at. `MC_FONT`: the font
/// file drawn with (without one, bold text shows as boxes).
///
/// ```text
/// MC_PICTURES=/var/tmp MC_FONT=/usr/share/fonts/…/NotoSans.ttf cargo test -p quatrelle-ui-egui --lib the_conversation_in_pixels -- --ignored
/// ```
#[test]
#[ignore]
fn the_conversation_in_pixels() {
    let to = std::path::PathBuf::from(std::env::var("MC_PICTURES").expect("MC_PICTURES: a folder"));
    for (dark, name) in [(false, "conversation-light.png"), (true, "conversation-dark.png")] {
        let (mut a, dir, _) = answered(if dark { "elsewhere-dark" } else { "elsewhere-light" });
        a.ui.dark = Some(dark);
        let ctx = egui::Context::default();
        settle(&ctx, &mut a);
        let ctx = egui::Context::default();
        if let Some(font) = std::env::var("MC_FONT").ok().and_then(|f| std::fs::read(f).ok()) {
            crate::theme::install_fonts(&ctx, Some(font.clone()), Some(font));
        }
        let mut screen = Screen::new(WINDOW, 2.0);
        for _ in 0..12 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW)).save(to.join(name)).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}

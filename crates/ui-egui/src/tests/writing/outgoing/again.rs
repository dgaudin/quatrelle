// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a message sent again, or made the start of a new one: how the menus name it, what's
//! said before it opens, and where.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);
const ME: &str = "riley@studio.example";

/// Every text drawn.
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let text = |s: &egui::Shape| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None };
    frame_shapes(ctx, a, vec![], SIZE).iter().filter_map(text).collect()
}

/// A message in `folder` the user wrote (`mine`), or someone else did.
fn message(a: &mut MailApp, folder: &str, mine: bool) -> MessageKey {
    a.run("folder.open", json!({"account": "sample", "folder": folder}));
    a.session.list.iter().find(|m| (m.from.email == ME) == mine && !m.has_attachments).map(|m| m.key.clone()).expect("one there")
}

/// The question on screen, in the main window.
fn asked(a: &MailApp) -> bool {
    matches!(a.ui.dialog, Some(Dialog::Again(_)))
}

/// Respond's More offers to send one's own message again, and to start a new message from
/// someone else's: one of the two, never both.
#[test]
fn the_menu_says_which_of_the_two_it_is() {
    let (mut a, dir) = app("again-menu");
    let ctx = egui::Context::default();
    a.ui.tab = crate::RibbonTab::Home;
    for (folder, mine, offered, other) in
        [("Sent", true, "Send again…", "Edit as new message…"), ("INBOX", false, "Edit as new message…", "Send again…")]
    {
        let key = message(&mut a, folder, mine);
        a.run("list.open", json!({"key": key.to_id()}));
        let more = settled_text_at(&ctx, &mut a, "More", SIZE).expect("Respond's More");
        click_at(&ctx, &mut a, more, 1, SIZE);
        let item = settled_text_at(&ctx, &mut a, offered, SIZE).unwrap_or_else(|| panic!("{offered}"));
        assert!(!texts(&ctx, &mut a).iter().any(|t| t == other), "{folder}: {other}");
        click_at(&ctx, &mut a, item, 1, SIZE);
        assert_eq!((asked(&a), a.session.compose.is_some()), (!mine, mine), "{folder}: asked first only for someone else's");
        assert!(a.session.outbox.is_empty(), "nothing sent");
        a.ui.dialog = None;
        a.session.compose = None;
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone else's: who wrote it and who it goes from, before anything opens. Cancel opens nothing;
/// Open opens it.
#[test]
fn someone_elses_is_said_before_it_opens() {
    let (mut a, dir) = app("again-ask");
    let ctx = egui::Context::default();
    let key = message(&mut a, "INBOX", false);
    a.run("list.open", json!({"key": key.to_id()}));
    let author = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.from.email.clone()).unwrap();
    for button in ["Cancel", "Open"] {
        a.run("mail.editAsNew", json!({}));
        assert!(asked(&a) && a.session.compose.is_none());
        let at = settled_text_at(&ctx, &mut a, button, SIZE).unwrap_or_else(|| panic!("{button}"));
        let shown = texts(&ctx, &mut a);
        assert!(shown.iter().any(|t| t.contains(&author) && t.contains("not from one of your addresses")), "{shown:?}");
        assert!(shown.iter().any(|t| t.contains("goes from you") && t.contains(ME)), "{shown:?}");
        assert!(shown.iter().any(|t| t == "Nothing is sent until you press Send."));
        click_at(&ctx, &mut a, at, 1, SIZE);
        assert!(!asked(&a));
        assert_eq!(a.session.compose.is_some(), button == "Open", "{button}");
    }
    assert!(a.session.outbox.is_empty(), "nothing sent");
    let _ = std::fs::remove_dir_all(dir);
}

/// From a message's own window, the question shows there and the new message opens in a window of
/// its own; the main window's message is left as it was.
#[test]
fn asked_from_a_messages_window_it_shows_there() {
    let (mut a, dir) = app("again-window");
    let ctx = egui::Context::default();
    a.session.prefs.new_mail_window = false;
    let key = message(&mut a, "INBOX", false);
    let main = a.session.list.iter().find(|m| m.key != key).map(|m| m.key.clone()).unwrap();
    a.run("message.popOut", json!({"key": key.to_id()}));
    a.run("list.open", json!({"key": main.to_id()}));
    frame(&ctx, &mut a, vec![]);
    let (_, label, take) = crate::dialogs::again_item(&a.session, &key);
    assert_eq!(label, "Edit as new message…");
    a.act(crate::Action::InWindow(key.clone(), Box::new(take)));
    assert!(a.ui.dialog.is_none(), "not asked in the main window");
    assert!(matches!(&a.ui.window_dialog, Some((k, Dialog::Again(_))) if *k == key));
    let at = settled_text_at(&ctx, &mut a, "Open", SIZE).expect("the question's Open");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(a.ui.window_dialog.is_none(), "answered");
    assert!(a.session.compose.iter().chain(&a.session.composes).any(|c| c.window), "in a window of its own");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(main), "the main window reads its own message");
    let _ = std::fs::remove_dir_all(dir);
}

/// A message file opened apart offers the same, last in its bar, by its icon alone where there's no
/// room for its name; someone else's asks in the main window, brought forward.
#[test]
fn a_message_opened_apart_offers_it_too() {
    let (mut a, dir) = app("again-apart");
    let ctx = egui::Context::default();
    let file = dir.join("theirs.eml");
    std::fs::write(&file, "From: Sam <sam@else.example>\r\nTo: riley@studio.example\r\nSubject: Apart\r\n\r\nA file\r\n").unwrap();
    a.open_handed(&file.to_string_lossy());
    let key = a.session.loose.first().map(|l| l.key.clone()).expect("open apart");
    let at = settled_text_at(&ctx, &mut a, "Edit as new message…", SIZE).expect("in its bar");
    let save = settled_text_at(&ctx, &mut a, "Save as…", SIZE).expect("Save as");
    assert!(at.x > save.x, "last: {at:?} {save:?}");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(asked(&a), "{:?}", a.session.notices);
    let open = settled_text_at(&ctx, &mut a, "Open", SIZE).expect("Open");
    click_at(&ctx, &mut a, open, 1, SIZE);
    let c = a.session.compose.as_ref().expect("written from it");
    assert!(c.window && c.body.contains("A file") && c.source.is_none());
    assert!(a.session.loose(&key).is_some(), "its window stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// One's own message laid out in columns is the message, not something under it: it starts where the
/// text does, with one line over it to write on and no word asking to write.
#[test]
fn a_message_in_columns_starts_where_the_text_does() {
    let table = "<p>Programme</p><table width=\"400\"><tr><td>9:00</td><td>Rough cut</td></tr></table>";
    let (mut a, dir) = app_with_html("again-columns", "Programme for Friday", table);
    let ctx = egui::Context::default();
    for x in a.session.accounts.iter_mut() {
        x.config.send_from = vec!["Studio Shop <shop@studio.example>".into()];
    }
    a.session.prefs.new_mail_window = false;
    let key = a.session.list.iter().find(|m| m.subject == "Programme for Friday").map(|m| m.key.clone()).unwrap();
    a.run("mail.resend", json!({"key": key.to_id()}));
    assert!(a.session.compose.as_ref().is_some_and(|c| c.quote.is_some() && c.body.is_empty()));
    let (first, cell) = (settled_text_at(&ctx, &mut a, "Programme", SIZE).expect("its text"), settled_text_at(&ctx, &mut a, "Rough cut", SIZE));
    assert!(cell.is_some_and(|c| c.y > first.y), "its columns");
    let field = a.ui.editor.as_ref().and_then(|e| e.drawn.as_ref()).map(|d| d.rect).expect("a line to write on");
    assert!(field.height() < 40.0 && first.y - field.top() < 70.0, "{field:?} {first:?}");
    assert!(!texts(&ctx, &mut a).iter().any(|t| t == "Write your message…"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A refusal is said, with what to do instead: it isn't a button that does nothing.
#[test]
fn a_refusal_is_said() {
    let (mut a, dir) = app("again-refused");
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let key = a
        .session
        .list
        .iter()
        .map(|m| m.key.clone())
        .find(|k| a.session.message_calendar(k).is_some_and(|c| c.method.is_some()))
        .expect("an invitation");
    a.run("mail.editAsNew", json!({"key": key.to_id()}));
    assert!(!asked(&a) && a.session.compose.is_none());
    assert!(a.session.notices.last().is_some_and(|n| n.error && n.text.contains("calendar")), "{:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// The question whatever is said in it, in a narrow window and in a language read from the right:
/// a name that turns letters around is drawn plain, a long one doesn't push the buttons out.
#[test]
fn a_hostile_name_is_drawn_plain() {
    let (mut a, dir) = app("again-name");
    let ctx = egui::Context::default();
    let name = format!("Bo\u{202e}ss\r\n{} <x@else.example>", "very long ".repeat(200));
    let answer = json!({"key": "sample:1:1:INBOX", "ask": [
        {"kind": "notYours", "author": name, "from": ME}, {"kind": "notEncrypted"}, {"kind": "people", "count": 5000}
    ]});
    for (lang, open) in [("en", "Open"), ("he", "פתח")] {
        a.ui.language = lang.into();
        let small = egui::vec2(520.0, 480.0);
        a.ui.dialog = crate::dialogs::AgainForm::from_answer("mail.editAsNew", &answer).map(Dialog::Again);
        assert!(asked(&a));
        frame_sized(&ctx, &mut a, vec![], small);
        let shapes = frame_shapes(&ctx, &mut a, vec![], small);
        let drawn: Vec<String> =
            shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
        assert!(!drawn.iter().any(|t| t.contains('\u{202e}')), "{lang}: {drawn:?}");
        if lang == "en" {
            let at = settled_text_at(&ctx, &mut a, open, small).expect("Open");
            assert!(at.x > 0.0 && at.x < small.x && at.y < small.y, "in sight: {at:?}");
        }
    }
    a.ui.language = "en".into();
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    let _ = std::fs::remove_dir_all(dir);
    // An answer that asks nothing, or another command's, is no question.
    for (cmd, v) in [("mail.resend", json!({"compose": 1})), ("mail.reply", answer), ("mail.resend", json!({"ask": "junk", "key": "x"}))] {
        assert!(crate::dialogs::AgainForm::from_answer(cmd, &v).is_none());
    }
}

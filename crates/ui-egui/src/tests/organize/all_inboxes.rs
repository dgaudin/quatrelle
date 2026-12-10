// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Issue #106: All Inboxes says which account each message came to, by its address up to the @
//! (the whole address when two accounts' addresses start the same). Every row's folder is an
//! Inbox there, so each said "Inbox".

use super::*;

/// An account of this address with one message in its Inbox, of this subject; its id.
fn another_account(a: &mut MailApp, email: &str, subject: &str) -> String {
    let s = &mut a.session;
    let id = s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox = quatrelle_engine::model::Folder {
        account: id.clone(),
        path: "INBOX".into(),
        role: quatrelle_engine::model::FolderRole::Inbox,
        selectable: true,
        ..Default::default()
    };
    let store = s.store.clone().unwrap();
    store.save_folders(&id, std::slice::from_ref(&inbox)).unwrap();
    s.apply(MailEvent::Folders { account: id.clone(), folders: vec![inbox] });
    let d = quatrelle_engine::mime::Draft { subject: subject.into(), body: "See you there.".into(), ..Default::default() };
    let from = quatrelle_engine::model::EmailAddress::new("Ana Lima", "ana@example.net");
    let raw = quatrelle_engine::mime::build(&d, &from, NOW, "<opening@x>").unwrap();
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let summary = quatrelle_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW);
    let st = quatrelle_engine::store::FolderState { validity: 1, uid_next: 2, messages: vec![summary], ..Default::default() };
    store.save_folder(&id, "INBOX", &st).unwrap();
    store.write_body(&key, &raw).unwrap();
    s.apply(MailEvent::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    id
}

/// What one frame drew: each text and where.
struct Drawn {
    text: String,
    rect: egui::Rect,
}

fn drawn_text(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<Drawn> {
    frame_shapes(ctx, a, vec![], size)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(Drawn { text: t.galley.text().to_string(), rect: egui::Rect::from_min_size(t.pos, t.galley.size()) }),
            _ => None,
        })
        .collect()
}

/// What the list draws on the line of the row whose subject is `subject` that holds its time:
/// in a combined list, where the message is, too.
fn place_of(drawn: &[Drawn], subject: &str) -> Vec<String> {
    let Some(row) = drawn.iter().find(|d| d.text == subject) else { return Vec::new() };
    let h = row.rect.height();
    let line = row.rect.center().y - h * 1.3;
    // Right of the folder pane.
    drawn
        .iter()
        .filter(|d| d.text != subject && d.rect.left() > 260.0 && (d.rect.center().y - line).abs() < h * 0.6)
        .map(|d| d.text.clone())
        .collect()
}

#[test]
fn all_inboxes_names_each_messages_account() {
    let (mut a, dir) = app("all-inboxes-account");
    another_account(&mut a, "zoe@example.org", "Gallery opening");
    let ctx = egui::Context::default();
    a.run("folder.unified", json!({"role": "inbox"}));
    let size = egui::vec2(1280.0, 900.0);
    let mut drawn = Vec::new();
    for _ in 0..3 {
        drawn = drawn_text(&ctx, &mut a, size);
    }
    let theirs = place_of(&drawn, "Gallery opening");
    assert!(theirs.iter().any(|t| t == "zoe"), "{theirs:?}");
    let ours = place_of(&drawn, "Storyboard review on Thursday");
    assert!(ours.iter().any(|t| t == "riley"), "{ours:?}");
    assert!(!ours.iter().chain(&theirs).any(|t| t == "Inbox"), "{ours:?} {theirs:?}");
    // Two accounts whose addresses start the same: each row has the whole address.
    another_account(&mut a, "riley@example.net", "Invoice 22");
    a.run("folder.unified", json!({"role": "inbox"}));
    let mut drawn = Vec::new();
    for _ in 0..3 {
        drawn = drawn_text(&ctx, &mut a, size);
    }
    let ours = place_of(&drawn, "Storyboard review on Thursday");
    assert!(ours.iter().any(|t| t == "riley@studio.example"), "{ours:?}");
    let other = place_of(&drawn, "Invoice 22");
    assert!(other.iter().any(|t| t == "riley@example.net"), "{other:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Two long addresses that start the same and differ only near their ends are cut in the middle,
/// so the rows still tell them apart: cut at the end, both read the same.
#[test]
fn long_addresses_alike_stay_apart() {
    let (mut a, dir) = app("all-inboxes-long");
    another_account(&mut a, "raily@verylongcompanyname-europe.example", "Quarterly figures");
    another_account(&mut a, "raily@verylongcompanyname-asia.example", "Shipping dates");
    let ctx = egui::Context::default();
    a.run("folder.unified", json!({"role": "inbox"}));
    let size = egui::vec2(1280.0, 900.0);
    let mut drawn = Vec::new();
    for _ in 0..3 {
        drawn = drawn_text(&ctx, &mut a, size);
    }
    let europe = place_of(&drawn, "Quarterly figures");
    let asia = place_of(&drawn, "Shipping dates");
    let label = |shown: &[String]| shown.iter().find(|t| t.starts_with("raily@")).cloned().unwrap_or_default();
    let (europe, asia) = (label(&europe), label(&asia));
    assert!(europe.contains('…') && europe.chars().count() <= 25, "{europe:?}");
    assert!(asia.contains('…') && asia.chars().count() <= 25, "{asia:?}");
    assert!(europe.ends_with("europe.example") && asia.ends_with("asia.example"), "{europe:?} {asia:?}");
    let _ = std::fs::remove_dir_all(dir);
}

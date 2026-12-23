// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail going to another account, from the window's side: what it loses there is said before it
//! goes, in the *Move to folder* window and under the pointer of a drag.

use super::rules_across::with_second_account;
use super::*;

const LOST: &str = "In Microsoft 365, messages from another account lose their conversation and most of their headers.";

/// The sample mailbox, a message of its Inbox selected, and a second account on Microsoft 365 or
/// (`graph` off) as the first one is.
pub(super) fn beside(name: &str, graph: bool) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = with_second_account(name);
    a.session.accounts[1].config.graph = graph.then(|| "https://graph.example.com/v1.0".to_string());
    let k = a.session.list[1].key.to_id();
    a.run("list.select", json!({"key": k}));
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    (a, dir, ctx)
}

/// Where a message's row is drawn: its subject, the one most to the left (the reading pane has it too).
fn row_at(ctx: &egui::Context, a: &mut MailApp, key: &MessageKey) -> egui::Pos2 {
    let subject = a.session.summary(key).expect("in the list").subject.clone();
    let shapes = frame_shapes(ctx, a, vec![], SIZE);
    let drawn = shapes.iter().filter_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == subject => Some(t.pos + t.galley.rect.center().to_vec2()),
        _ => None,
    });
    drawn.min_by(|x, y| x.x.total_cmp(&y.x)).expect("its row")
}

/// Found in review: nothing said that Microsoft 365 makes the messages again and what they lose.
#[test]
fn the_folder_window_says_what_microsoft_365_doesnt_keep() {
    for (graph, to, said) in [(true, "b2", true), (true, "sample", false), (false, "b2", false)] {
        let (mut a, dir, ctx) = beside(&format!("across-window-{graph}-{to}"), graph);
        for (copy, picked) in [(false, false), (false, true), (true, true)] {
            let chosen = picked.then(|| (to.to_string(), "Projects".to_string()));
            a.ui.dialog = Some(Dialog::MoveTo { filter: String::new(), chosen, copy, new_folder: None });
            assert_eq!(
                settled_text_at(&ctx, &mut a, LOST, SIZE).is_some(),
                said && picked,
                "graph: {graph}, to {to}, copy: {copy}, picked: {picked}"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_drag_says_what_microsoft_365_doesnt_keep() {
    for graph in [true, false] {
        let (mut a, dir, ctx) = beside(&format!("across-drag-{graph}"), graph);
        let key = a.session.list[1].key.clone();
        let from = row_at(&ctx, &mut a, &key);
        // The second account's Inbox: the lowest one in the pane.
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        let inboxes = shapes.iter().filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Projects" => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        });
        let onto = inboxes.max_by(|x, y| x.y.total_cmp(&y.y)).expect("Projects in the pane");
        frame_sized(&ctx, &mut a, vec![Event::PointerMoved(from)], SIZE);
        let press = Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        frame_sized(&ctx, &mut a, vec![press], SIZE);
        let mut said = Vec::new();
        for step in 1..=10 {
            let at = from + (onto - from) * (step.min(8) as f32 / 8.0);
            for s in frame_shapes(&ctx, &mut a, vec![Event::PointerMoved(at)], SIZE) {
                if let egui::Shape::Text(t) = s {
                    said.push(t.galley.text().to_string());
                }
            }
        }
        let moves: Vec<&String> = said.iter().filter(|t| t.starts_with("Move ")).collect();
        assert!(moves.iter().any(|t| t.starts_with("Move to me@home.example › Projects")), "graph: {graph}: the drag names the folder: {moves:?}");
        assert_eq!(said.iter().any(|t| t.contains(LOST)), graph, "graph: {graph}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Two messages grabbed and carried onto the folder Archive; `meanwhile` is what happens before
/// they are let go.
fn carried(name: &str, meanwhile: impl FnOnce(&mut MailApp, &[MessageKey])) -> (MailApp, std::path::PathBuf, Vec<MessageKey>) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let keys: Vec<MessageKey> = a.session.list.iter().take(3).map(|m| m.key.clone()).collect();
    a.run("list.select", json!({"key": keys[0].to_id()}));
    a.run("list.select", json!({"key": keys[1].to_id(), "add": true}));
    let from = row_at(&ctx, &mut a, &keys[1]);
    let onto = settled_text_at(&ctx, &mut a, "Archive", SIZE).expect("the Archive folder");
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(from)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(from, true)], SIZE);
    for step in 1..=8 {
        frame_sized(&ctx, &mut a, vec![Event::PointerMoved(from + (onto - from) * (step as f32 / 8.0))], SIZE);
    }
    assert_eq!(egui::DragAndDrop::payload::<crate::list::DragKeys>(&ctx).map(|p| p.0.len()), Some(2), "both are carried");
    meanwhile(&mut a, &keys);
    frame_sized(&ctx, &mut a, vec![press(onto, false)], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    (a, dir, keys)
}

fn listed(a: &MailApp, keys: &[MessageKey]) -> Vec<bool> {
    keys.iter().map(|k| a.session.list.iter().any(|m| m.key == *k)).collect()
}

/// Found in review: several messages dragged were the selection when let go, not those grabbed.
#[test]
fn the_messages_grabbed_go_whatever_is_selected_when_they_are_let_go() {
    let (a, dir, keys) = carried("across-grabbed", |a, keys| a.run("list.select", json!({"key": keys[2].to_id()})));
    assert_eq!(listed(&a, &keys), [false, false, true]);
    let _ = std::fs::remove_dir_all(dir);
}

/// One of those grabbed is gone by then (deleted from another device): the others go.
#[test]
fn a_message_gone_during_the_drag_doesnt_hold_back_the_others() {
    let (a, dir, keys) = carried("across-gone", |a, keys| a.run("mail.delete", json!({"keys": [keys[0].to_id()]})));
    assert_eq!(listed(&a, &keys), [false, false, true]);
    assert!(a.session.notices.iter().all(|n| !n.error), "{:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// Found while looking at the window: mail that can't go to another account at all (one message
/// too big, more than 50,000) stayed without a word, its refusal only logged.
#[test]
fn mail_that_cant_go_at_all_says_why() {
    let (mut a, dir, _) = beside("across-refused", false);
    let key = a.session.selection[0].clone();
    for m in &mut a.session.list {
        if m.key == key {
            std::sync::Arc::make_mut(m).size = 70 << 20;
        }
    }
    a.run("mail.move", json!({"account": "b2", "folder": "Projects"}));
    let why = quatrelle_engine::model::job::transfer::TRANSFER_TOO_BIG;
    assert!(a.session.notices.iter().any(|n| n.error && n.text.contains(why)), "{:?}", a.session.notices);
    assert!(a.session.list.iter().any(|m| m.key == key), "and it stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// Its refusal names the size its new server allows: no less said than the others.
#[test]
fn a_message_over_its_new_servers_limit_says_the_size_allowed() {
    let (mut a, dir, _) = beside("across-limit", false);
    let key = a.session.selection[0].clone();
    for m in &mut a.session.list {
        if m.key == key {
            std::sync::Arc::make_mut(m).size = 30 << 20;
        }
    }
    let to = a.session.accounts.iter().find(|x| x.config.id == "b2").unwrap().config.clone();
    let said = json!({"server": quatrelle_engine::model::job::transfer::target_server(&to), "all": 25 << 20});
    a.session.store.as_ref().unwrap().save_account_doc("b2", "limits.json", &said).unwrap();
    a.run("mail.move", json!({"account": "b2", "folder": "Projects"}));
    let why = "too large for its new folder, largest message allowed: 25 MB";
    assert!(a.session.notices.iter().any(|n| n.error && n.text.contains(why)), "{:?}", a.session.notices);
    assert!(a.session.list.iter().any(|m| m.key == key), "and it stays");
    let _ = std::fs::remove_dir_all(dir);
}

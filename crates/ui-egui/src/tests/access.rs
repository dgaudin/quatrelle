// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a screen reader is told: every control that can be clicked has a role and a name.

use egui::accesskit::{Action, Node, Role};

use super::*;

pub(in crate::tests) mod audit;
mod told;

/// The controls a screen reader would read as nameless or as "unknown", in a frame drawn with
/// AccessKit on: `role: name` for each, nameless ones as `role: ?`.
pub(in crate::tests) fn unnamed(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    let name = |n: &Node| n.label().filter(|l| !l.trim().is_empty()).or(n.value()).map(str::to_string);
    tree.nodes
        .iter()
        // egui's own scroll bars are named by what they scroll.
        .filter(|(_, n)| n.supports_action(Action::Click) && n.role() != Role::ScrollBar)
        .filter(|(_, n)| n.role() == Role::Unknown || (name(n).is_none() && n.labelled_by().is_empty()))
        .map(|(_, n)| format!("{:?}: {} at {:?}", n.role(), name(n).unwrap_or_else(|| "?".into()), n.bounds()))
        .collect()
}

/// The main window (ribbon, folders, list, reading pane), a message being written and the File
/// page, light and dark: no control a screen reader can't name (wordcraft's ribbon fields taught
/// this: drawn buttons say nothing unless told).
#[test]
fn every_control_says_what_it_is() {
    let (mut a, dir) = app("access");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut seen = Vec::new();
    let mut check = |a: &mut MailApp, what: &str| {
        // The first frames lay out (the ribbon fits, panes settle); the last is read.
        for _ in 0..3 {
            frame(&ctx, a, vec![]);
        }
        for u in unnamed(&ctx, a) {
            seen.push(format!("{what}: {u}"));
        }
    };
    let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    for tab in [crate::RibbonTab::Home, crate::RibbonTab::SendReceive, crate::RibbonTab::Folder, crate::RibbonTab::View] {
        a.ui.tab = tab;
        check(&mut a, &format!("{tab:?}"));
    }
    a.ui.tab = crate::RibbonTab::Home;
    a.ui.dark = Some(true);
    a.run("mail.reply", json!({}));
    check(&mut a, "reply");
    a.run("mail.new", json!({}));
    check(&mut a, "new message");
    a.run("ui.file", json!({}));
    check(&mut a, "File page");
    seen.sort();
    seen.dedup();
    assert!(seen.is_empty(), "{} controls a screen reader can't name:\n{}", seen.len(), seen.join("\n"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A question that must be answered is read as an alert, by its title; a form is a dialog
/// (wordcraft's save prompt taught this).
#[test]
fn a_question_is_read_as_an_alert_by_its_title() {
    let (mut a, dir) = app("access-alert");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for (d, role, title) in [
        (
            Dialog::ConfirmDelete { count: 2, exchange: false, asked: Vec::new(), keys: Vec::new(), refused: false },
            Role::AlertDialog,
            "Delete permanently?",
        ),
        (Dialog::SaveOnClose(1), Role::AlertDialog, "Save the message you're writing?"),
        (Dialog::trust_domain("sample", "fastmailusercontent.com"), Role::AlertDialog, "Allow another server?"),
        (Dialog::move_to(), Role::Dialog, "Move to folder"),
    ] {
        a.ui.dialog = Some(d);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
        // (The modal's own area has the dialog role too, without being modal: which of the two
        // comes first depends on their ids, so the one asked for is the modal.)
        let dialog = nodes.iter().find(|(_, n)| n.role() == role && n.is_modal()).map(|(_, n)| n.clone()).unwrap_or_else(|| {
            panic!("no modal {role:?} for {title}: {:?}", nodes.iter().map(|(_, n)| (n.role(), n.is_modal())).collect::<Vec<_>>())
        });
        let named: Vec<String> = dialog
            .labelled_by()
            .iter()
            .filter_map(|id| nodes.iter().find(|(n, _)| n == id))
            .filter_map(|(_, n)| n.value().or(n.label()).map(str::to_string))
            .collect();
        assert_eq!(named, vec![title.to_string()]);
        a.ui.dialog = None;
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Every update the window sends is one the system's screen-reader adapter takes: its focus is
/// among its nodes. The search box holds the keyboard, then the File page covers it (the box isn't
/// drawn), then a message is written and the page goes: each frame's update is fed to the
/// consumer the adapters run, which panics, closing the window, on one that breaks the rule
/// (wordcraft #2726).
#[test]
fn every_update_keeps_its_focus_among_its_nodes() {
    struct Quiet;
    impl accesskit_consumer::TreeChangeHandler for Quiet {
        fn node_added(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}
        fn node_updated(&mut self, _: &accesskit_consumer::NodeRef<'_>, _: &accesskit_consumer::NodeRef<'_>) {}
        fn focus_moved(&mut self, _: Option<&accesskit_consumer::NodeRef<'_>>, _: Option<&accesskit_consumer::NodeRef<'_>>) {}
        fn node_removed(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}
    }
    let (mut a, dir) = app("access-focus");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut tree: Option<accesskit_consumer::Tree> = None;
    let mut step = |a: &mut MailApp, events: Vec<Event>| {
        let input =
            RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let Some(update) = out.platform_output.accesskit_update else { return };
        assert!(update.nodes.iter().any(|(id, _)| *id == update.focus), "the focus is among the update's nodes");
        tree = Some(match tree.take() {
            None => accesskit_consumer::Tree::new(update, true),
            Some(mut t) => {
                t.update_and_process_changes(update, &mut Quiet);
                t
            }
        });
    };
    for _ in 0..3 {
        step(&mut a, vec![]);
    }
    a.act(crate::Action::FocusSearch);
    step(&mut a, vec![]);
    step(&mut a, vec![Event::Text("budget".into())]);
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    step(&mut a, vec![]);
    step(&mut a, vec![]);
    a.ui.backstage = None;
    a.run("mail.new", json!({}));
    step(&mut a, vec![Event::Text("Hello".into())]);
    a.run("compose.discard", json!({}));
    step(&mut a, vec![]);
    let tree = tree.expect("the window sends AccessKit updates");
    assert!(tree.state().has_node(tree.state().focus_id_in_tree()));
    let _ = std::fs::remove_dir_all(dir);
}

/// Esc in a File page field leaves the field, and only the next Esc leaves the File page: it used
/// to close the whole page while typing, the edit with it.
#[test]
fn esc_leaves_a_file_page_field_before_the_page() {
    let (mut a, dir) = app("esc-backstage");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    let mut field = None;
    for _ in 0..4 {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 2400.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
        // One on the screen: the page scrolls, and a field below the fold takes no click.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 2400.0));
        field = nodes.iter().filter(|(_, n)| n.role() == Role::TextInput && !n.is_disabled()).find_map(|(_, n)| {
            let b = n.bounds()?;
            let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            screen.contains(at).then_some(b)
        });
    }
    let r = field.expect("the Options page has a text field");
    let at = egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
    let tall = |events: Vec<Event>| RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 2400.0))),
        events,
        ..Default::default()
    };
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        let mut out = ctx.run_ui(tall(events), |ui| a.ui(ui));
        out.textures_delta.clear();
    }
    assert!(ctx.text_edit_focused(), "the field has the keyboard");
    let mut out = ctx.run_ui(tall(vec![key(Key::Escape, Modifiers::NONE)]), |ui| a.ui(ui));
    out.textures_delta.clear();
    assert!(!ctx.text_edit_focused(), "Esc left the field");
    assert!(a.ui.backstage.is_some(), "and the File page is still open");
    for events in [vec![], vec![key(Key::Escape, Modifiers::NONE)]] {
        let mut out = ctx.run_ui(tall(events), |ui| a.ui(ui));
        out.textures_delta.clear();
    }
    assert!(a.ui.backstage.is_none(), "the next Esc leaves the File page");
    let _ = std::fs::remove_dir_all(dir);
}

/// The ribbon's buttons that open a menu (To-Do bar in Mail's View tab, Categorize and Move in
/// Tasks' Home, Expand/Collapse in its View) show their icon and their name, as the other
/// buttons do, not a bare arrow.
#[test]
fn the_ribbons_menu_buttons_show_their_names() {
    let (mut a, dir) = app("ribbon-menu-names");
    let ctx = egui::Context::default();
    let size = egui::vec2(1600.0, 900.0);
    let drawn = |a: &mut MailApp, ctx: &egui::Context| {
        for _ in 0..3 {
            frame_shapes(ctx, a, vec![], size);
        }
        let mut out = Vec::new();
        for s in frame_shapes(ctx, a, vec![], size) {
            if let egui::Shape::Text(t) = s {
                out.push(t.galley.job.text.clone());
            }
        }
        out
    };
    a.ui.tab = crate::RibbonTab::View;
    let mail = drawn(&mut a, &ctx);
    assert!(mail.iter().any(|t| t == "To-Do bar"), "{mail:?}");
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tab = crate::RibbonTab::Home;
    let tasks = drawn(&mut a, &ctx);
    assert!(tasks.iter().any(|t| t == "Categorize") && tasks.iter().any(|t| t == "Move"), "{tasks:?}");
    a.ui.tab = crate::RibbonTab::View;
    let view = drawn(&mut a, &ctx);
    assert!(view.iter().any(|t| t == "Expand/Collapse"), "{view:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The text boxes a frame tells a screen reader of with nothing to say what they're for: no name
/// of their own (a hint counts: egui gives it as the name), no label they're named by.
fn unnamed_text_boxes(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    tree.nodes
        .iter()
        .filter(|(_, n)| matches!(n.role(), Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput))
        .filter(|(_, n)| n.label().is_none_or(|l| l.trim().is_empty()) && n.labelled_by().is_empty())
        .map(|(_, n)| format!("{:?} holding {:?} at {:?}", n.role(), n.value().unwrap_or_default(), n.bounds()))
        .collect()
}

/// A message being written (its To, Cc, Subject and its text), the main window and the File
/// page: every text box says what it's for, as a screen reader reads it (the message's boxes read
/// as "edit", nothing more, before).
#[test]
fn every_text_box_says_what_it_is_for() {
    let (mut a, dir) = app("access-text-boxes");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut seen = Vec::new();
    let mut check = |a: &mut MailApp, what: &str| {
        for _ in 0..3 {
            frame(&ctx, a, vec![]);
        }
        for u in unnamed_text_boxes(&ctx, a) {
            seen.push(format!("{what}: {u}"));
        }
    };
    check(&mut a, "main window");
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Plans", "body": "Hello"}));
    check(&mut a, "new message");
    a.run("compose.discard", json!({}));
    a.run("ui.file", json!({}));
    check(&mut a, "File page");
    seen.sort();
    seen.dedup();
    assert!(seen.is_empty(), "{} text boxes a screen reader can't say the purpose of:\n{}", seen.len(), seen.join("\n"));
    let _ = std::fs::remove_dir_all(dir);
}

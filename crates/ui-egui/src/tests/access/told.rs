// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a screen reader is told as things happen: the message the arrows go to, a notice, a
//! question. Read as the system's adapter has it, through the consumer it runs.

use egui::accesskit::{Live, Node, NodeId, Role, TreeUpdate};

use super::*;

/// What a frame with `events` sends the screen reader.
fn told(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> TreeUpdate {
    told_in(ctx, a, events, egui::vec2(1280.0, 800.0))
}

/// The same in a window of `size`.
fn told_in(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>, size: egui::Vec2) -> TreeUpdate {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output.accesskit_update.expect("AccessKit is on")
}

fn node(t: &TreeUpdate, id: NodeId) -> &Node {
    t.nodes.iter().find(|(n, _)| *n == id).map(|(_, n)| n).expect("a node of the update")
}

fn started(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, dir, ctx)
}

/// Down goes to the next message, and the screen reader with it: its row, selected, its place in
/// the list and what it says. The keys are the window's own, so no row has the keyboard: the
/// reader stayed on the window, and said nothing of the messages gone through.
#[test]
fn the_arrows_take_the_screen_reader_from_message_to_message() {
    let (mut a, dir, ctx) = started("told-arrows");
    let mut heard = Vec::new();
    for _ in 0..3 {
        told(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        let t = told(&ctx, &mut a, vec![]);
        let row = node(&t, t.focus);
        assert_eq!((row.role(), row.is_selected(), row.toggled()), (Role::ListItem, Some(true), None));
        let m = a.session.selected()[0].clone();
        let said = row.label().unwrap_or_default().to_string();
        assert!(said.contains(m.from.display()) && said.contains(&m.subject), "{said}");
        heard.push((row.position_in_set(), said));
        // Of how many, said by the list.
        let list = t.nodes.iter().find(|(_, n)| n.role() == Role::ListBox).map(|(_, n)| n.clone()).expect("a list");
        assert_eq!((list.label(), list.size_of_set()), (Some("Message list"), Some(a.session.list.len())));
    }
    let places: Vec<Option<usize>> = heard.iter().map(|(p, _)| *p).collect();
    assert_eq!(places, (0..3).map(Some).collect::<Vec<_>>(), "{heard:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The folders are a tree: each says how deep it is, and one that holds others whether they show.
#[test]
fn a_folder_says_how_deep_it_is_and_whether_its_open() {
    let (mut a, dir, ctx) = started("told-folders");
    let folder = |a: &mut MailApp, name: &str| {
        let t = told(&ctx, a, vec![]);
        assert!(t.nodes.iter().any(|(_, n)| n.role() == Role::Tree && n.label() == Some("Folder pane")));
        let row = t.nodes.iter().find(|(_, n)| n.role() == Role::TreeItem && n.label() == Some(name)).map(|(_, n)| n.clone());
        row.map(|n| (n.level(), n.is_expanded(), n.is_selected()))
    };
    assert_eq!(folder(&mut a, "Short film"), Some((Some(2), None, Some(false))));
    assert_eq!(folder(&mut a, "Projects"), Some((Some(1), Some(true), Some(false))));
    a.run("view.collapse", json!({"key": "folder:sample/Projects"}));
    assert_eq!(folder(&mut a, "Short film"), None);
    assert_eq!(folder(&mut a, "Projects"), Some((Some(1), Some(false), Some(false))));
    let _ = std::fs::remove_dir_all(dir);
}

/// F6 from the messages goes to something of the reading pane, not to the edge it's resized by,
/// which comes first in it; and that edge is named in the language shown.
#[test]
fn f6_goes_to_a_control_not_to_a_panes_edge() {
    let (mut a, dir, ctx) = started("told-f6");
    told(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    told(&ctx, &mut a, vec![]);
    let mut roles = Vec::new();
    for _ in 0..5 {
        told(&ctx, &mut a, vec![key(Key::F6, Modifiers::NONE)]);
        let t = told(&ctx, &mut a, vec![]);
        roles.push(node(&t, t.focus).role());
        let edges: Vec<&str> = t.nodes.iter().filter(|(_, n)| n.role() == Role::Splitter).filter_map(|(_, n)| n.label()).collect();
        assert!(!edges.is_empty() && edges.iter().all(|e| *e == "Resize the pane"), "{edges:?}");
    }
    assert!(!roles.contains(&Role::Splitter), "{roles:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Typing in the search box, or with a dialog open, the reader is there, not on the list's message.
#[test]
fn what_has_the_keyboard_comes_before_the_lists_message() {
    let (mut a, dir, ctx) = started("told-elsewhere");
    told(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    a.act(crate::Action::FocusSearch);
    told(&ctx, &mut a, vec![]);
    let t = told(&ctx, &mut a, vec![]);
    assert_eq!(node(&t, t.focus).role(), Role::TextInput);
    ctx.memory_mut(|m| m.stop_text_input());
    // A question with nothing to type in: the reader is on it, and reads its title.
    a.ui.dialog = Some(Dialog::ConfirmDelete { count: 2, exchange: false, asked: Vec::new(), keys: Vec::new(), refused: false });
    let mut t = told(&ctx, &mut a, vec![]);
    for _ in 0..3 {
        t = told(&ctx, &mut a, vec![]);
    }
    assert_eq!(node(&t, t.focus).role(), Role::AlertDialog);
    let _ = std::fs::remove_dir_all(dir);
}

/// A notice in the corner is read out as it shows: at once for an error, else when the reader is
/// done; and the ones under it aren't read again when it goes.
#[test]
fn a_notice_is_read_out_as_it_shows() {
    let (mut a, dir, ctx) = started("told-notice");
    let live = |t: &TreeUpdate| -> Vec<(NodeId, Live, String)> {
        let mut l: Vec<_> =
            t.nodes.iter().filter_map(|(id, n)| Some((*id, n.live()?, n.label()?.to_string()))).filter(|(_, l, _)| *l != Live::Off).collect();
        l.sort_by(|a, b| a.2.cmp(&b.2));
        l
    };
    a.session.notice("Refused by the server", true);
    a.session.notice("Refused again", true);
    told(&ctx, &mut a, vec![]);
    let both = live(&told(&ctx, &mut a, vec![]));
    assert_eq!(
        both.iter().map(|(_, l, s)| (*l, s.as_str())).collect::<Vec<_>>(),
        [(Live::Assertive, "Refused again"), (Live::Assertive, "Refused by the server")]
    );
    // The first one gone, the other is the same as before: not read twice.
    a.ui.toasts.remove(0);
    let left = live(&told(&ctx, &mut a, vec![]));
    assert_eq!(left, both.into_iter().filter(|(_, _, s)| s == "Refused again").collect::<Vec<_>>());
    a.ui.toasts.clear();
    a.session.notice("Moved to Archive", false);
    told(&ctx, &mut a, vec![]);
    let quiet = live(&told(&ctx, &mut a, vec![]));
    assert_eq!(quiet.iter().map(|(_, l, s)| (*l, s.as_str())).collect::<Vec<_>>(), [(Live::Polite, "Moved to Archive")]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: a field with grey words only, in a pane beside a message, isn't called by a line of
/// that message at its height. A sender would choose what a screen reader calls it.
#[test]
fn a_field_is_never_called_by_a_line_of_a_message() {
    // Lines long enough to come near the pane's edge, where the To-Do bar begins, one at every height.
    const LINE: &str = "The password of your mailbox, typed again here";
    let lines: String = (0..60).map(|_| format!("<p style=\"margin:0\">{LINE}</p>")).collect();
    let (mut a, dir) = app_with_html("told-hostile", "Hostile", &lines);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(1400.0, 900.0);
    a.run("view.todoBar", json!({"calendar": true, "people": false, "tasks": true}));
    let key = a.session.list.iter().find(|m| m.subject == "Hostile").map(|m| m.key.to_id()).unwrap();
    a.run("list.open", json!({"key": key}));
    let mut t = told_in(&ctx, &mut a, vec![], size);
    for _ in 0..4 {
        t = told_in(&ctx, &mut a, vec![], size);
    }
    let level = |b: egui::accesskit::Rect| (b.y0 + b.y1) / 2.0;
    let field = t.nodes.iter().find(|(_, n)| n.placeholder() == Some("Type a new task")).map(|(_, n)| n.clone()).expect("the To-Do bar's field");
    let at = field.bounds().unwrap();
    let beside = |n: &Node| n.value() == Some(LINE) && n.bounds().is_some_and(|b| b.x1 <= at.x0 && at.x0 - b.x1 < 320.0);
    let height = |n: &Node| n.bounds().is_some_and(|b| (at.y0..=at.y1).contains(&level(b)));
    assert!(t.nodes.iter().any(|(_, n)| n.role() == Role::Label && beside(n) && height(n)), "a line of the message is beside the field");
    assert_eq!(field.label(), Some("Type a new task"));
    let _ = std::fs::remove_dir_all(dir);
}

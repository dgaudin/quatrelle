// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Options › Junk Email: the levels, each with what it does, and the safe recipients.

use egui::accesskit::{Role, Toggled};
use quatrelle_engine::JunkLevel;

use super::*;

/// Every level says what it files before it's chosen (to a screen reader too); a click on the
/// sentence chooses it.
#[test]
fn a_junk_level_says_what_it_files_and_is_chosen_with_a_click() {
    let (mut a, dir) = app("junk-level");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "junk");
    let size = egui::vec2(1280.0, 1600.0);
    let frame = |a: &mut MailApp, events: Vec<Event>| {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
        nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::RadioButton)
            .map(|(_, n)| (n.label().unwrap_or_default().to_string(), n.toggled() == Some(Toggled::True), n.bounds().expect("on the screen")))
            .collect::<Vec<_>>()
    };
    for _ in 0..3 {
        frame(&mut a, vec![]);
    }
    let levels = frame(&mut a, vec![]);
    assert_eq!(levels.len(), 4, "{levels:?}");
    assert_eq!(levels.iter().map(|(_, on, _)| *on).collect::<Vec<_>>(), [true, false, false, false], "today's is the one at first");
    let (said, _, b) = levels.last().cloned().expect("four of them");
    assert!(said.contains("Safe lists only") && said.contains("files a lot of mail"), "{said}");
    // On its second line.
    #[allow(clippy::cast_possible_truncation)]
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, (b.y1 - 6.0) as f32);
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        frame(&mut a, events);
    }
    assert_eq!(a.session.prefs.junk_level, JunkLevel::Lists);
    assert!(frame(&mut a, vec![])[3].1, "and shown so");
    let _ = std::fs::remove_dir_all(dir);
}

/// Never block this mailing list names the address first: it's added once the user said so.
#[test]
fn the_mailing_list_is_named_before_it_is_made_safe() {
    let (mut a, dir) = app("junk-list-named");
    let ctx = egui::Context::default();
    a.ui.dialog = Some(crate::Dialog::TrustLists { lists: vec!["films@lists.example.org".into()] });
    assert!(settled_text_at(&ctx, &mut a, "films@lists.example.org", SIZE).is_some());
    let cancel = settled_text_at(&ctx, &mut a, "Cancel", SIZE).expect("Cancel");
    click_at(&ctx, &mut a, cancel, 1, SIZE);
    assert!(a.ui.dialog.is_none() && a.session.prefs.safe_recipients.is_empty());

    // From the menu, with a message written to others too: they're named, and added with Add.
    let written = |a: &mut MailApp| {
        let keys = a.session.row_keys();
        keys.into_iter().find_map(|k| {
            a.session.run("list.select", &json!({"key": k.to_id()})).ok()?;
            Some(a.session.lists_of_selection()).filter(|l| !l.is_empty())
        })
    };
    let lists = written(&mut a).expect("a message written to someone else too");
    let menu = egui::Context::default();
    let mut acts = Vec::new();
    let mut at = egui::Pos2::ZERO;
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for n in 0..5 {
        let events = match n {
            2 => vec![Event::PointerMoved(at)],
            3 => vec![press(at, true)],
            4 => vec![press(at, false)],
            _ => vec![],
        };
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), events, ..Default::default() };
        let mut out = menu.run_ui(input, |ui| crate::junk_menu(ui, &a.session, &mut acts));
        out.textures_delta.clear();
        let shapes: Vec<egui::Shape> = out.shapes.into_iter().map(|s| s.shape).collect();
        at = text_at(&shapes, "Never block this mailing list").expect("the item");
    }
    assert!(matches!(acts.as_slice(), [crate::Action::Dialog(crate::Dialog::TrustLists { lists: l })] if *l == lists), "asked, nothing done");
    acts.into_iter().for_each(|x| a.act(x));
    assert!(a.session.prefs.safe_recipients.is_empty());
    let add = settled_text_at(&ctx, &mut a, "Add", SIZE).expect("Add");
    click_at(&ctx, &mut a, add, 1, SIZE);
    assert_eq!(a.session.prefs.safe_recipients.iter().cloned().collect::<Vec<_>>(), lists);
    let _ = std::fs::remove_dir_all(dir);
}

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

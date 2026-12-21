// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The panes' sizes over a window made small, then large again (upstream #488).

use super::*;
use quatrelle_engine::ReadingPane;

const BIG: egui::Vec2 = egui::vec2(1920.0, 1040.0);
const SMALL: egui::Vec2 = egui::vec2(700.0, 420.0);
/// Room for less of the list than it has in [`BIG`], and more than its least.
const MEDIUM: egui::Vec2 = egui::vec2(700.0, 700.0);

/// A few frames `size` large, the first with `events`; the main window's id.
fn settle(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>, size: egui::Vec2) -> egui::Id {
    let mut root = egui::Id::NULL;
    let mut events = Some(events);
    for _ in 0..4 {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: events.take().unwrap_or_default(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            root = ui.scope_id();
            a.ui(ui);
        });
        out.textures_delta.clear();
    }
    root
}

fn pane(ctx: &egui::Context, root: egui::Id, name: &str) -> egui::Rect {
    let id = root.with_salt(egui::IdSalt::new(name));
    egui::containers::panel::PanelState::load(ctx, id).map(|p| p.outer_rect).expect("the pane")
}

/// The pointer pressed at `from`, moved by `by`, let go.
fn drag(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, by: egui::Vec2, size: egui::Vec2) {
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    settle(ctx, a, vec![Event::PointerMoved(from)], size);
    frame_sized(ctx, a, vec![press(from, true)], size);
    frame_sized(ctx, a, vec![Event::PointerMoved(from + by * 0.5)], size);
    frame_sized(ctx, a, vec![Event::PointerMoved(from + by)], size);
    frame_sized(ctx, a, vec![press(from + by, false)], size);
    settle(ctx, a, vec![], size);
}

/// The message list dragged larger, then the window small for a moment (restored, then maximized
/// again): the list is as it was dragged once there's room, not at what it was squeezed to; and a
/// drag after that is the size it has from then on.
#[test]
fn the_panes_take_their_sizes_back_when_the_window_grows() {
    for (at, name) in [(ReadingPane::Bottom, "list-above"), (ReadingPane::Right, "list")] {
        let below = at == ReadingPane::Bottom;
        let (mut a, dir) = app(if below { "panes-squeezed-below" } else { "panes-squeezed-beside" });
        a.session.prefs.reading_pane = at;
        let ctx = egui::Context::default();
        let shown = |root| {
            let r = pane(&ctx, root, name);
            if below { r.height() } else { r.width() }
        };
        let edge = |root| {
            let r = pane(&ctx, root, name);
            if below { egui::pos2(r.center().x, r.bottom()) } else { egui::pos2(r.right() - 1.0, r.center().y) }
        };
        let by = |n: f32| if below { egui::vec2(0.0, n) } else { egui::vec2(n, 0.0) };
        let root = settle(&ctx, &mut a, vec![], BIG);
        let first = shown(root);
        drag(&ctx, &mut a, edge(root), by(250.0), BIG);
        let chosen = shown(root);
        assert!((chosen - first - 250.0).abs() <= 3.0, "{at:?}: dragged from {first} to {chosen}");
        for _ in 0..2 {
            settle(&ctx, &mut a, vec![], SMALL);
            let squeezed = shown(root);
            assert!(squeezed < chosen - 50.0, "{at:?}: the small window squeezes it ({squeezed})");
            settle(&ctx, &mut a, vec![], BIG);
            assert!((shown(root) - chosen).abs() <= 1.0, "{at:?}: {} once there's room, not {chosen}", shown(root));
        }
        // Dragged smaller: that's its size now, through a small window too.
        drag(&ctx, &mut a, edge(root), by(-100.0), BIG);
        assert!((shown(root) - (chosen - 100.0)).abs() <= 3.0, "{at:?}: dragged to {}", shown(root));
        settle(&ctx, &mut a, vec![], SMALL);
        settle(&ctx, &mut a, vec![], BIG);
        assert!((shown(root) - (chosen - 100.0)).abs() <= 3.0, "{at:?}: {} after the drag", shown(root));
        // Dragged while the window has less room: the size chosen there is the one kept.
        settle(&ctx, &mut a, vec![], MEDIUM);
        let squeezed = shown(root);
        drag(&ctx, &mut a, edge(root), by(-30.0), MEDIUM);
        settle(&ctx, &mut a, vec![], BIG);
        assert!((shown(root) - (squeezed - 30.0)).abs() <= 3.0, "{at:?}: {} after a drag in a smaller window from {squeezed}", shown(root));
        let _ = std::fs::remove_dir_all(dir);
    }
}

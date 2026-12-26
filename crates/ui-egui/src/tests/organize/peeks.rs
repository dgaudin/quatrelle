// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The looks at the calendar, the favorite people and the tasks that the pointer resting on their
//! buttons of the modules' bar opens; and a folder's menu to count all its items.

use quatrelle_engine::Module;

use super::folder_pane::frame_at;
use super::*;

const WINDOW: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Where a button of the modules' bar is, by the name a screen reader says.
fn button(ctx: &egui::Context, a: &mut MailApp, time: f64, name: &str) -> egui::Pos2 {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW)), time: Some(time), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    let found = nodes.iter().filter(|(_, n)| n.label().or(n.value()).is_some_and(|l| l == name)).filter_map(|(_, n)| n.bounds());
    let b = found.min_by(|p, q| p.x0.total_cmp(&q.x0)).unwrap_or_else(|| panic!("{name} in the bar"));
    #[allow(clippy::cast_possible_truncation)]
    egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}

fn moved(to: egui::Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(to)]
}

/// The pointer at rest on Calendar shows its peek after a pause, stays while the pointer goes in
/// it, and goes when it leaves; going by, or on the module already shown, shows nothing.
#[test]
fn resting_on_a_module_shows_its_peek() {
    let (mut a, dir) = app("peeks");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for n in 0..5 {
        frame_at(&ctx, &mut a, f64::from(n) * 0.1, vec![], WINDOW);
    }
    let (mail, calendar) = (button(&ctx, &mut a, 0.6, "Mail"), button(&ctx, &mut a, 0.7, "Calendar"));
    let (people, tasks) = (button(&ctx, &mut a, 0.8, "People"), button(&ctx, &mut a, 0.9, "Tasks"));
    let step = |a: &mut MailApp, time: f64, events: Vec<Event>| frame_at(&ctx, a, time, events, WINDOW);

    // Going by: each button for a moment.
    for (n, at) in [mail, calendar, people, tasks].into_iter().enumerate() {
        step(&mut a, 1.0 + n as f64 * 0.2, moved(at));
        step(&mut a, 1.1 + n as f64 * 0.2, vec![]);
        assert_eq!(a.ui.peek.shown(), None, "going by shows nothing");
    }
    // At rest: not at once, then there, beside the bar.
    step(&mut a, 3.0, moved(calendar));
    step(&mut a, 3.3, vec![]);
    assert_eq!(a.ui.peek.shown(), None, "not before the pause");
    step(&mut a, 3.7, vec![]);
    assert_eq!(a.ui.peek.shown(), Some(Module::Calendar));
    step(&mut a, 3.8, vec![]);
    let shapes = step(&mut a, 3.9, vec![]);
    let heading = text_at(&shapes, "Calendar").expect("the peek's heading");
    assert!(heading.x > 48.0, "beside the bar, over none of its buttons");
    // Day after day: Friday's all-day appointment isn't said before today's.
    let today = text_at(&shapes, "Today").filter(|p| p.x < 330.0).expect("today's appointments");
    assert!(text_at(&shapes, "Poster to the print shop").is_none_or(|p| p.y > today.y), "in the order of the days");
    // In it, and it stays; out of both, it goes.
    let inside = egui::pos2(120.0, calendar.y + 60.0);
    step(&mut a, 4.0, moved(inside));
    step(&mut a, 6.0, vec![]);
    assert_eq!(a.ui.peek.shown(), Some(Module::Calendar), "the pointer is on it");
    step(&mut a, 6.1, moved(egui::pos2(900.0, 600.0)));
    step(&mut a, 6.6, vec![]);
    assert_eq!(a.ui.peek.shown(), None, "gone once the pointer left");

    // Esc closes it, and it doesn't come back while the pointer hasn't left the button.
    step(&mut a, 7.0, moved(tasks));
    step(&mut a, 7.7, vec![]);
    assert_eq!(a.ui.peek.shown(), Some(Module::Tasks));
    step(&mut a, 7.8, vec![Event::Key { key: Key::Escape, pressed: true, repeat: false, modifiers: Modifiers::NONE, physical_key: None }]);
    step(&mut a, 9.0, vec![]);
    assert_eq!(a.ui.peek.shown(), None, "Esc");
    // The module shown has none; a click goes to the module and shows none.
    step(&mut a, 9.5, moved(mail));
    step(&mut a, 11.0, vec![]);
    assert_eq!(a.ui.peek.shown(), None);
    step(&mut a, 11.1, moved(people));
    let press = |pressed| Event::PointerButton { pos: people, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    step(&mut a, 11.2, vec![press(true)]);
    step(&mut a, 11.3, vec![press(false)]);
    step(&mut a, 12.5, vec![]);
    assert_eq!((a.session.module, a.ui.peek.shown()), (Module::People, None));
    let _ = std::fs::remove_dir_all(dir);
}

/// By the keyboard: Alt+Down on the button opens the peek and goes in it, the pointer anywhere;
/// Esc closes it and the button has the keyboard again.
#[test]
fn a_peek_opens_by_the_keyboard() {
    let (mut a, dir) = app("peeks-keys");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut time = 0.0;
    let mut step = |a: &mut MailApp, events: Vec<Event>| {
        time += 0.1;
        frame_at(&ctx, a, time, events, WINDOW);
    };
    let key = |key, modifiers| vec![Event::Key { key, pressed: true, repeat: false, modifiers, physical_key: None }];
    for _ in 0..5 {
        step(&mut a, vec![]);
    }
    let at = button(&ctx, &mut a, 0.55, "Tasks");
    let id = ctx
        .viewport(|v| {
            v.prev_pass.widgets.get_layer(egui::LayerId::background()).filter(|w| w.rect.contains(at) && w.sense.is_focusable()).map(|w| w.id).last()
        })
        .expect("the button");
    ctx.memory_mut(|m| m.request_focus(id));
    step(&mut a, vec![]);
    step(&mut a, vec![]);
    step(&mut a, key(Key::ArrowDown, Modifiers::ALT));
    assert_eq!(a.ui.peek.shown(), Some(Module::Tasks));
    for _ in 0..10 {
        step(&mut a, vec![]);
    }
    assert_eq!(a.ui.peek.shown(), Some(Module::Tasks), "it stays, wherever the pointer is");
    let focused = ctx.memory(|m| m.focused()).expect("something in it has the keyboard");
    assert_ne!(focused, id);
    assert_ne!(ctx.read_response(focused).map(|r| r.layer_id), Some(egui::LayerId::background()), "in the peek");
    step(&mut a, key(Key::Escape, Modifiers::NONE));
    step(&mut a, vec![]);
    assert_eq!(a.ui.peek.shown(), None);
    assert_eq!(ctx.memory(|m| m.focused()), Some(id), "back on the button");
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder's menu sets its row to count all it holds, between brackets, and back.
#[test]
fn a_folders_menu_counts_all_its_items() {
    let (mut a, dir) = app("folder-menu-items");
    let ctx = egui::Context::default();
    let total = a.session.folder("sample", "Projects").map(|f| f.total).unwrap();
    assert!(total > 0);
    let shown = format!("[{total}]");
    let drawn = |ctx: &egui::Context, a: &mut MailApp| {
        let row = settled_text_at(ctx, a, "Projects", SIZE).expect("the folder").y;
        frame_shapes(ctx, a, vec![], SIZE).iter().any(|s| match s {
            egui::Shape::Text(t) => t.galley.text() == shown && (t.pos.y + t.galley.rect.center().y - row).abs() < 6.0,
            _ => false,
        })
    };
    assert!(!drawn(&ctx, &mut a), "unread mail until it's chosen");
    let row = settled_text_at(&ctx, &mut a, "Projects", SIZE).unwrap();
    let press = |pressed| Event::PointerButton { pos: row, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(row)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(true)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(false)], SIZE);
    let item = settled_text_at(&ctx, &mut a, "Show the total number of items", SIZE).expect("the menu item");
    click_at(&ctx, &mut a, item, 1, SIZE);
    assert!(a.session.counts_items("sample", "Projects"));
    assert!(drawn(&ctx, &mut a), "all it holds, between brackets");
    let _ = std::fs::remove_dir_all(dir);
}

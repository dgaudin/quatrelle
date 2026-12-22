// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a meeting its organizer called off stays in the calendar, its title said cancelled
//! in every view, until "Remove from calendar" takes it out, from its menu or its window; no one
//! is told.

use super::from_window::settle;
use super::*;
use crate::tests::pim::calendar_menu::{SIZE, choose, day_view, right_click, shown};
use crate::tests::reading::header_actions::edit_subject::{at, click_in, desktop, pass, told_in};

const MIX: &str = "mix@sample.quatrelle";

/// The sample's invitation to the sound mix, called off by Ana since.
fn called_off(a: &mut MailApp) {
    let mix = a.session.pim_mut("sample").events.iter_mut().find(|e| e.event.uid == MIX).expect("the sound mix");
    mix.event.status = "CANCELLED".into();
    a.session.pim_revision += 1;
}

fn sent(a: &MailApp) -> usize {
    a.session.store.as_ref().and_then(|s| s.load_folder("sample", "Sent").ok()).map_or(0, |f| f.messages.len())
}

fn drawn_texts(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    let shapes = frame_shapes(ctx, a, vec![], size);
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// Called off: drawn in each view as cancelled; its menu offers only to remove it, which takes
/// it out of the calendar and sends nothing.
#[test]
fn a_cancelled_meeting_is_said_so_and_removed_from_its_menu() {
    let (mut a, dir, ctx) = day_view("cancelled-menu", 1);
    called_off(&mut a);
    // Drawn without fault in every view; said cancelled where its title shows whole (the
    // Schedule view cuts it to its block, the month folds a full day into "n more").
    for mode in ["schedule", "month", "week", "workWeek", "day"] {
        a.run("calendar.view", json!({"mode": mode}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let texts = drawn_texts(&ctx, &mut a, SIZE);
        let whole = !matches!(mode, "schedule" | "month");
        assert!(!whole || texts.iter().any(|t| t.contains("Cancelled:")), "said cancelled in the {mode} view: {texts:?}");
    }
    let texts = drawn_texts(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t.contains("Cancelled: Sound mix playback")), "{texts:?}");
    let mix = shown(&a, "Sound mix playback");
    assert!(mix.cancelled() && !mix.needs_reply, "{mix:?}");
    let menu = right_click(&ctx, &mut a, &mix);
    assert!(menu.iter().any(|t| t == "Remove from calendar"), "{menu:?}");
    for gone in ["Accept", "Tentative", "Decline", "Show As", "Forward meeting…"] {
        assert!(!menu.iter().any(|t| t == gone), "no {gone}: {menu:?}");
    }
    let before = sent(&a);
    choose(&ctx, &mut a, &["Remove from calendar"]);
    assert!(a.session.find_event(MIX).is_none(), "out of the calendar");
    assert_eq!(sent(&a), before, "no one told");
    assert!(a.ui.cal_pick.is_none(), "nothing left selected");
    let _ = std::fs::remove_dir_all(dir);
}

/// Its window knows it was cancelled (said above its fields) and has Remove from calendar where
/// the answers were.
#[test]
fn a_cancelled_meetings_window_removes_it() {
    let (mut a, dir) = app("cancelled-window");
    let (ctx, d) = desktop();
    pass(&ctx, &mut a, vec![]);
    called_off(&mut a);
    let start = a.session.find_event(MIX).map(|(_, e)| e.event.start).expect("the sound mix");
    a.ui.dialog = Dialog::open_event(&a.session, MIX, start);
    settle(&ctx, &mut a, &d);
    let w = a.ui.event_windows.last().map(|(w, _)| *w).expect("its window");
    let window = egui::ViewportId::from_hash_of(("event-window", w));
    let form = a.ui.event_windows.last().map(|(_, f)| (f.cancelled, f.answer.is_some()));
    assert_eq!(form, Some((true, false)), "said cancelled, nothing to answer");
    let drawn = settle(&ctx, &mut a, &d);
    let told = told_in(&drawn, window);
    assert!(at(&told, "Accept").is_none(), "nothing to answer: {told:?}");
    let Some(button) = at(&told, "Remove from calendar") else { panic!("offered in the ribbon: {told:?}") };
    let before = sent(&a);
    click_in(&ctx, &mut a, &d, button);
    settle(&ctx, &mut a, &d);
    assert!(a.session.find_event(MIX).is_none(), "out of the calendar");
    assert_eq!(sent(&a), before, "no one told");
    let _ = std::fs::remove_dir_all(dir);
}

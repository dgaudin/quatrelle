// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a meeting its organizer called off stays in the calendar, its title said cancelled
//! in every view, until "Remove from calendar" takes it out, from its menu or its window; no one
//! is told. The cancellation of a meeting that isn't in the calendar can be deleted from its card.

use super::from_window::settle;
use super::*;
use crate::tests::pim::calendar_menu::{SIZE, choose, day_view, right_click, shown};
use crate::tests::reading::header_actions::edit_subject::{at, click_in, desktop, pass, told_in};
use quatrelle_engine::model::ical::{Attendee, CalEvent};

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

/// The cancellation of a meeting that isn't in the calendar (never answered, it went as the
/// cancellation came): its card says so and has Delete, which puts the message away; it had
/// nothing. Out of the way in Deleted Items, the card has no button there.
#[test]
fn the_cancellation_of_a_meeting_not_in_the_calendar_is_deleted_from_its_card() {
    let (mut a, dir) = app("cancelled-gone");
    let ctx = egui::Context::default();
    let ana = Attendee { email: "ana@soundlab.example".into(), name: "Ana Exemple".into(), ..Default::default() };
    let event = CalEvent {
        uid: "gone@soundlab.example".into(),
        summary: "Listening session".into(),
        start: NOW + 2 * 86_400,
        end: NOW + 2 * 86_400 + 3600,
        organizer: Some(ana),
        status: "CANCELLED".into(),
        ..Default::default()
    };
    super::proposing::deliver(&mut a, ("Ana Exemple", "ana@soundlab.example"), "CANCEL", &event, 1);
    let key = a.session.reading.as_ref().map(|r| r.key.clone()).expect("open");
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..4 {
        drawn_texts(&ctx, &mut a, size);
    }
    let texts = drawn_texts(&ctx, &mut a, size);
    for said in ["This event was cancelled.", "The meeting isn't in your calendar."] {
        assert!(texts.iter().any(|t| t == said), "{said}: {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "Remove from calendar"), "{texts:?}");
    // The pill beside what the card says, not the ribbon's Delete.
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let place = |what: &str| -> Vec<egui::Rect> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == what => Some(t.visual_bounding_rect()),
                _ => None,
            })
            .collect()
    };
    let said = place("The meeting isn't in your calendar.")[0];
    let pill = place("Delete").into_iter().find(|r| (r.center().y - said.center().y).abs() < 40.0 && r.left() > said.right()).expect("its button");
    let button =
        |pressed| egui::Event::PointerButton { pos: pill.center(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame_shapes(&ctx, &mut a, vec![egui::Event::PointerMoved(pill.center())], size);
    frame_shapes(&ctx, &mut a, vec![button(true)], size);
    frame_shapes(&ctx, &mut a, vec![button(false)], size);
    drawn_texts(&ctx, &mut a, size);
    let inbox = a.session.store.as_ref().unwrap().load_folder("sample", "INBOX").unwrap();
    assert!(!inbox.messages.iter().any(|m| m.key == key), "put away");
    let _ = std::fs::remove_dir_all(dir);
}

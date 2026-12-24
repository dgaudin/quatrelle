// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: clicks in the calendar's grid, as Outlook's: a click selects an appointment or an
//! empty half hour, a double click opens it (or a new appointment there), Enter opens the
//! appointment selected, a right click selects it too; in the Month view a click on a day's
//! background selects the day.

use quatrelle_engine::AgendaItem;
use quatrelle_engine::model::dates::civil_from_days;

use super::calendar_menu::{SIZE, day_view, right_click, shown};
use super::*;
use crate::calendar::{HOUR, Pick, all_day_id, chip_id, month_day_id};

pub(super) fn chip_rect(ctx: &egui::Context, item: &AgendaItem) -> egui::Rect {
    ctx.read_response(chip_id(item)).map(|r| r.rect).expect("the chip is drawn")
}

/// The appointment's form opened (as a dialog, or already in a window of its own).
pub(in crate::tests) fn form(a: &MailApp) -> Option<&crate::dialogs::pim_dialogs::EventForm> {
    match &a.ui.dialog {
        Some(Dialog::Event(f)) => Some(&**f),
        _ => a.ui.event_windows.last().map(|(_, f)| &**f),
    }
}

/// The subject of the appointment opened.
fn opened(a: &MailApp) -> Option<String> {
    form(a).map(|f| f.summary.clone())
}

/// Nothing opened: no dialog, no appointment's window.
pub(super) fn nothing_opened(a: &MailApp) -> bool {
    a.ui.dialog.is_none() && a.ui.event_windows.is_empty()
}

/// The pointer away from the grid (on the window's title), a frame drawn: what it drew.
pub(super) fn drawn_away(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<egui::Shape> {
    frame_sized(ctx, a, vec![Event::PointerMoved(egui::pos2(640.0, 2.0))], size);
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame_shapes(ctx, a, vec![], size);
    }
    shapes
}

/// A box drawn round `r` with a border at least 2 points thick: how the selected chip is drawn.
fn outlined(shapes: &[egui::Shape], r: egui::Rect) -> bool {
    shapes.iter().any(|s| matches!(s, egui::Shape::Rect(x) if x.rect == r && x.stroke.width >= 2.0))
}

/// One click on an appointment, the 3 views it's drawn in: nothing opens, it's selected (drawn
/// with a thick border); a double click opens it (in a window of `size`).
fn click_then_double_click(ctx: &egui::Context, a: &mut MailApp, item: &AgendaItem, size: egui::Vec2) {
    let r = chip_rect(ctx, item);
    assert!(!outlined(&drawn_away(ctx, a, size), r), "not selected yet");
    click_at(ctx, a, r.center(), 1, size);
    assert!(nothing_opened(a), "a click opens nothing: {:?}", opened(a));
    assert_eq!(a.ui.cal_pick, Some(Pick::of(item)), "a click selects it");
    assert!(outlined(&drawn_away(ctx, a, size), r), "drawn selected, the pointer away");
    click_at(ctx, a, r.center(), 2, size);
    assert_eq!(opened(a).as_deref(), Some(item.summary.as_str()), "a double click opens it");
}

#[test]
fn a_click_selects_an_appointment_a_double_click_opens_it() {
    let (mut a, dir, ctx) = day_view("clicks-day", 0);
    let lunch = shown(&a, "Lunch with Jun");
    click_then_double_click(&ctx, &mut a, &lunch, SIZE);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_click_selects_a_month_chip_a_double_click_opens_it() {
    let (mut a, dir, ctx) = day_view("clicks-month", 0);
    a.run("calendar.view", json!({"mode": "month"}));
    // Tall enough for a day's two appointments (at 800 points, one and "1 more"; their boxes
    // as tall as a line and 6 points).
    let tall = egui::vec2(1280.0, 1500.0);
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], tall);
    }
    let lunch = shown(&a, "Lunch with Jun");
    click_then_double_click(&ctx, &mut a, &lunch, tall);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_click_selects_an_all_day_chip_a_double_click_opens_it() {
    let (mut a, dir, ctx) = day_view("clicks-all-day", 2);
    let poster = shown(&a, "Poster to the print shop");
    assert!(poster.all_day);
    click_then_double_click(&ctx, &mut a, &poster, SIZE);
    let _ = std::fs::remove_dir_all(dir);
}

/// One click on an empty half hour: nothing opens, it's selected (and stays lit with the pointer
/// away), the appointment selected before isn't any more; a double click opens a new appointment
/// at that time; a click on an appointment then unselects the half hour.
#[test]
fn a_click_selects_an_empty_half_hour_a_double_click_adds_an_appointment() {
    let (mut a, dir, ctx) = day_view("clicks-slot", 0);
    let lunch = shown(&a, "Lunch with Jun");
    let chip = chip_rect(&ctx, &lunch);
    let day = a.session.cal_days().0;
    let midnight = a.session.local_midnight(day);
    // Where the grid starts, from where the chip is drawn.
    let top = chip.min.y - 1.0 - ((lunch.start - midnight) as f32 / 3600.0) * HOUR;
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    let half = (20..30_i64)
        .find(|h| {
            let (from, to) = (midnight + h * 1800, midnight + (h + 1) * 1800);
            !items.iter().any(|i| !i.all_day && i.start < to && i.end > from)
        })
        .expect("an empty half hour between 10:00 and 15:00");
    let at = egui::pos2(chip.center().x, top + (half as f32 + 0.5) * HOUR / 2.0);
    click_at(&ctx, &mut a, chip.center(), 1, SIZE);
    assert_eq!(a.ui.cal_pick, Some(Pick::of(&lunch)));
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(nothing_opened(&a), "a click opens nothing: {:?}", opened(&a));
    assert_eq!(a.ui.cal_pick, Some(Pick::Slot { day, half, last: half, pane: 0 }), "the half hour selected, the appointment not");
    let accent_soft = a.ui.tokens.accent_soft;
    let lit = |shapes: &[egui::Shape]| {
        shapes.iter().any(|s| matches!(s, egui::Shape::Rect(x) if x.fill == accent_soft && x.rect.contains(at) && x.rect.height() < HOUR))
    };
    assert!(lit(&drawn_away(&ctx, &mut a, SIZE)), "the half hour stays lit, the pointer away");
    assert!(!outlined(&drawn_away(&ctx, &mut a, SIZE), chip), "the appointment isn't drawn selected");
    click_at(&ctx, &mut a, at, 2, SIZE);
    let f = form(&a).expect("a new appointment opened");
    assert!(f.summary.is_empty(), "a new appointment: {}", f.summary);
    assert_eq!(f.start, format!("{:02}:{:02}", half / 2, (half % 2) * 30));
    (a.ui.dialog, a.ui.event_windows) = (None, Vec::new());
    click_at(&ctx, &mut a, chip.center(), 1, SIZE);
    assert_eq!(a.ui.cal_pick, Some(Pick::of(&lunch)), "the appointment selected, the half hour not");
    assert!(!lit(&drawn_away(&ctx, &mut a, SIZE)), "the half hour no longer lit");
    let _ = std::fs::remove_dir_all(dir);
}

/// Enter opens the appointment selected (nothing when none is).
#[test]
fn enter_opens_the_appointment_selected() {
    let (mut a, dir, ctx) = day_view("clicks-enter", 0);
    let lunch = shown(&a, "Lunch with Jun");
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(nothing_opened(&a), "nothing selected, nothing opens");
    click_at(&ctx, &mut a, chip_rect(&ctx, &lunch).center(), 1, SIZE);
    assert!(nothing_opened(&a));
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(opened(&a).as_deref(), Some("Lunch with Jun"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A right click selects the appointment too, and opens its menu (no window).
#[test]
fn a_right_click_selects_the_appointment() {
    let (mut a, dir, ctx) = day_view("clicks-right", 0);
    let lunch = shown(&a, "Lunch with Jun");
    let menu = right_click(&ctx, &mut a, &lunch);
    assert!(menu.iter().any(|t| t == "Open"), "{menu:?}");
    assert_eq!(a.ui.cal_pick, Some(Pick::of(&lunch)));
    assert!(nothing_opened(&a));
    let _ = std::fs::remove_dir_all(dir);
}

/// In the Month view, a click on an empty day's background selects the day (lit, the pointer
/// away; the appointment selected before isn't any more); a click on an appointment then
/// unselects it; a double click on the day still opens a new appointment there, at 9:00.
#[test]
fn a_click_selects_a_month_day() {
    let (mut a, dir, ctx) = day_view("clicks-month-day", 0);
    a.run("calendar.view", json!({"mode": "month"}));
    let tall = egui::vec2(1280.0, 1500.0);
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], tall);
    }
    let lunch = shown(&a, "Lunch with Jun");
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    let day = (d0..d1)
        .find(|d| {
            let (from, to) = (a.session.local_midnight(*d), a.session.local_midnight(d + 1));
            !items.iter().any(|i| i.start < to && i.end.max(i.start + 1) > from)
        })
        .expect("an empty day in the month");
    let cell = ctx.read_response(month_day_id(day)).map(|r| r.rect).expect("the day is drawn");
    let at = cell.center();
    click_at(&ctx, &mut a, chip_rect(&ctx, &lunch).center(), 1, tall);
    assert_eq!(a.ui.cal_pick, Some(Pick::of(&lunch)));
    click_at(&ctx, &mut a, at, 1, tall);
    assert!(nothing_opened(&a), "a click opens nothing: {:?}", opened(&a));
    assert_eq!(a.ui.cal_pick, Some(Pick::Day { day }), "the day selected, the appointment not");
    let accent_soft = a.ui.tokens.accent_soft;
    let lit = |shapes: &[egui::Shape]| shapes.iter().any(|s| matches!(s, egui::Shape::Rect(x) if x.fill == accent_soft && x.rect.contains(at)));
    assert!(lit(&drawn_away(&ctx, &mut a, tall)), "the day stays lit, the pointer away");
    click_at(&ctx, &mut a, chip_rect(&ctx, &lunch).center(), 1, tall);
    assert_eq!(a.ui.cal_pick, Some(Pick::of(&lunch)), "the appointment selected, the day not");
    assert!(!lit(&drawn_away(&ctx, &mut a, tall)), "the day no longer lit");
    click_at(&ctx, &mut a, at, 2, tall);
    let f = form(&a).expect("a new appointment opened");
    assert!(f.summary.is_empty(), "a new appointment: {}", f.summary);
    assert_eq!(f.start, "09:00");
    let _ = std::fs::remove_dir_all(dir);
}

/// A double click on the all-day strip opens a new all-day event on that day, in a week with
/// no all-day event (the strip is drawn all the same) as in one with some.
#[test]
fn a_double_click_on_the_all_day_strip_adds_an_all_day_event() {
    for (name, step) in [("all-day-strip", 0), ("all-day-strip-busy", 2)] {
        let (mut a, dir, ctx) = day_view(name, step);
        let day = a.session.cal_days().0;
        let strip = ctx.read_response(all_day_id(day, 0)).map(|r| r.rect).expect("the all-day strip is drawn");
        let (d0, d1) = a.session.cal_days();
        let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
        // Below the chips when there are some: the strip's last lane (left empty or not, the
        // first empty point found under the chips).
        let at = (0..strip.height() as i32)
            .rev()
            .map(|dy| egui::pos2(strip.max.x - 4.0, strip.min.y + dy as f32))
            .find(|p| !items.iter().any(|i| ctx.read_response(chip_id(i)).is_some_and(|r| r.rect.contains(*p))))
            .expect("an empty point in the strip");
        click_at(&ctx, &mut a, at, 2, SIZE);
        let f = form(&a).expect("a new event opened");
        assert!(f.summary.is_empty(), "a new event: {}", f.summary);
        assert!(f.all_day, "all day");
        let (y, m, d) = civil_from_days(day);
        let date = format!("{y:04}-{m:02}-{d:02}");
        assert_eq!((f.date.as_str(), f.end_date.as_str()), (date.as_str(), date.as_str()), "on the day clicked");
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn press(at: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// The Week view of the sample, its chips settled.
fn week_view(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = day_view(name, 0);
    a.run("calendar.view", json!({"mode": "week"}));
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    (a, dir, ctx)
}

/// The middle of `day`'s part of the all-day strip, low enough to be under any chip.
fn strip_point(ctx: &egui::Context, day: i64) -> egui::Pos2 {
    let r = ctx.read_response(all_day_id(day, 0)).map(|r| r.rect).expect("the all-day strip is drawn");
    egui::pos2(r.center().x, r.max.y - 3.0)
}

/// A press at `from`, dragged to `to`, then let go.
fn drag_between(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, to: egui::Pos2) {
    frame_sized(ctx, a, vec![Event::PointerMoved(from)], SIZE);
    frame_sized(ctx, a, vec![press(from, true)], SIZE);
    frame_sized(ctx, a, vec![Event::PointerMoved(from + (to - from) * 0.1)], SIZE);
    frame_sized(ctx, a, vec![Event::PointerMoved(to)], SIZE);
    frame_sized(ctx, a, vec![press(to, false)], SIZE);
    frame_sized(ctx, a, vec![], SIZE);
}

/// A drag over three days of the all-day strip selects them (the other half hours' selection
/// gone), a double click on them adds one all-day event from the first to the last; Esc lets go.
#[test]
fn a_drag_over_the_all_day_strip_selects_days_and_a_double_click_adds_an_event_over_them() {
    let (mut a, dir, ctx) = week_view("all-day-strip-drag");
    let d0 = a.session.cal_days().0;
    let (d1, d3) = (d0 + 1, d0 + 3);
    drag_between(&ctx, &mut a, strip_point(&ctx, d1), strip_point(&ctx, d3));
    assert_eq!(a.ui.cal_pick, Some(Pick::Strip { first: d1, last: d3, pane: 0 }), "three days selected");
    assert!(nothing_opened(&a));
    click_at(&ctx, &mut a, strip_point(&ctx, d1 + 1), 2, SIZE);
    let f = form(&a).expect("a new event opened");
    assert!(f.all_day && f.summary.is_empty(), "a new all-day event");
    let day = |d: i64| {
        let (y, m, d) = civil_from_days(d);
        format!("{y:04}-{m:02}-{d:02}")
    };
    assert_eq!((f.date.as_str(), f.end_date.as_str()), (day(d1).as_str(), day(d3).as_str()), "over the three days");
    (a.ui.dialog, a.ui.event_windows) = (None, Vec::new());
    // Enter: the same days as a meeting.
    frame_sized(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let f = form(&a).expect("a meeting opened");
    assert!(f.all_day && f.inviting);
    assert_eq!((f.date.as_str(), f.end_date.as_str()), (day(d1).as_str(), day(d3).as_str()));
    (a.ui.dialog, a.ui.event_windows) = (None, Vec::new());
    // A double click on a day outside the selection: that day alone.
    click_at(&ctx, &mut a, strip_point(&ctx, d0), 2, SIZE);
    let f = form(&a).expect("a new event opened");
    assert_eq!((f.date.as_str(), f.end_date.as_str()), (day(d0).as_str(), day(d0).as_str()));
    (a.ui.dialog, a.ui.event_windows) = (None, Vec::new());
    // Esc during a drag lets go of it.
    let (from, to) = (strip_point(&ctx, d0), strip_point(&ctx, d0 + 2));
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(from)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(from, true)], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(to)], SIZE);
    assert!(a.ui.cal_strip_drag.is_some(), "being dragged out");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    assert!(a.ui.cal_strip_drag.is_none() && a.ui.cal_pick.is_none(), "let go of");
    let _ = std::fs::remove_dir_all(dir);
}

/// The strip's label stays within the 52-point gutter in every language ("Toute la journée"
/// was cut on the left): on two lines at most, a smaller size when a word is still too wide.
#[test]
fn the_all_day_label_fits_the_gutter_in_every_language() {
    let (mut a, dir, ctx) = week_view("all-day-label");
    let gutter_left = ctx.read_response(all_day_id(a.session.cal_days().0, 0)).map(|r| r.rect.min.x).expect("the strip is drawn") - 52.0;
    for lang in crate::i18n::Lang::all() {
        a.ui.language = lang.code().to_string();
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        let word = crate::i18n::t("All day").to_string();
        let Some(text) = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().replace('\n', " ") == word => Some(t),
            _ => None,
        }) else {
            panic!("{}: the label {word:?} isn't drawn", lang.code());
        };
        let (left, right) = (text.pos.x + text.galley.rect.min.x, text.pos.x + text.galley.rect.max.x);
        assert!(text.galley.rows.len() <= 2, "{}: {} lines", lang.code(), text.galley.rows.len());
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(right - left <= 52.0 - 8.0 + 0.5, "{}: {} wide", lang.code(), right - left);
        // Right to left, the whole window is mirrored: the width is all that's checked there.
        assert!(
            lang.rtl() || (left >= gutter_left && right <= gutter_left + 52.0),
            "{}: {left}..{right} outside {gutter_left}..{}",
            lang.code(),
            gutter_left + 52.0
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The poster's all-day chip taken hold of by one edge (`left`) and dragged by `by` days (as
/// far as the week allows, `want` at most): what it covers after, and by how many days it moved.
fn stretched(name: &str, left: bool, want: i64) -> (AgendaItem, AgendaItem, i64) {
    let (mut a, dir, ctx) = day_view(name, 2);
    a.run("calendar.view", json!({"mode": "week"}));
    for _ in 0..10 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let before = shown(&a, "Poster to the print shop");
    assert!(before.all_day && before.movable);
    let (d0, d1) = a.session.cal_days();
    let day = day_of_item(&a, &before);
    let by = if left { (day - d0).min(want) } else { (d1 - 1 - day).min(want) };
    assert!(by >= 1, "room to stretch: {day} in {d0}..{d1}");
    let cw = ctx.read_response(all_day_id(day, 0)).map(|r| r.rect.width()).expect("the strip is drawn");
    let r = chip_rect(&ctx, &before);
    let from = if left { egui::pos2(r.min.x + 2.0, r.center().y) } else { egui::pos2(r.max.x - 2.0, r.center().y) };
    let to = from + egui::vec2(if left { -(by as f32) * cw } else { by as f32 * cw }, 0.0);
    drag_between(&ctx, &mut a, from, to);
    // A plain event asks nothing: the engine moved it.
    assert!(nothing_opened(&a), "nothing asked: {:?}", a.ui.dialog.as_ref().map(|_| "a dialog"));
    let after = shown(&a, "Poster to the print shop");
    let _ = std::fs::remove_dir_all(dir);
    (before, after, by)
}

fn day_of_item(a: &MailApp, item: &AgendaItem) -> i64 {
    item.start.div_euclid(86_400) + a.session.clock.offset_at(item.start).div_euclid(86_400)
}

/// An all-day event's right edge dragged right ends it later by whole days, its start staying.
#[test]
fn the_right_edge_of_an_all_day_chip_changes_its_last_day() {
    let (before, after, by) = stretched("strip-right-edge", false, 2);
    assert_eq!(after.start, before.start, "starts when it did");
    assert_eq!(after.end, before.end + by * 86_400, "ends {by} days later");
}

/// Its left edge dragged left starts it earlier by whole days, its end staying.
#[test]
fn the_left_edge_of_an_all_day_chip_changes_its_first_day() {
    let (before, after, by) = stretched("strip-left-edge", true, 2);
    assert_eq!(after.end, before.end, "ends when it did");
    assert_eq!(after.start, before.start - by * 86_400, "starts {by} days earlier");
}

/// A new event starts with the reminder chosen for what it is (File › Options › Calendar): an
/// appointment's or, all day, that one's, as All day is ticked or not; one chosen in its window
/// stays, and an event that's there keeps its own.
#[test]
fn a_new_events_reminder_is_the_default_for_what_it_is() {
    let (mut a, dir) = app("default-reminder");
    a.run("calendar.defaultReminder", json!({"minutes": 30, "allDay": 720}));
    let form = |d: Dialog| if let Dialog::Event(f) = d { f } else { panic!("an event's form") };
    let mut f = form(Dialog::new_event(&a.session, Some(NOW)));
    assert_eq!(f.reminder, Some(30));
    f.all_day = true;
    f.follow_all_day(&a.session);
    assert_eq!(f.reminder, Some(720));
    let day = a.session.cal_day();
    f.set_all_day_range(&a.session, day, day);
    assert_eq!(f.reminder, Some(720));
    f.all_day = false;
    f.follow_all_day(&a.session);
    assert_eq!(f.reminder, Some(30));
    // Chosen, even the same as it was: it stays.
    f.reminder_chosen = true;
    f.all_day = true;
    f.follow_all_day(&a.session);
    assert_eq!(f.reminder, Some(30));
    a.run("calendar.defaultReminder", json!({"minutes": null}));
    assert_eq!(form(Dialog::new_event(&a.session, None)).reminder, None);
    // One that's there, made all day: its reminder is its own.
    let it = a.session.agenda(NOW - 7 * 86_400, NOW + 7 * 86_400).into_iter().find(|i| i.summary == "Lunch with Jun").unwrap();
    let mut f = form(Dialog::open_event(&a.session, &it.uid, it.occurrence).unwrap());
    let own = f.reminder;
    f.all_day = true;
    f.follow_all_day(&a.session);
    assert_eq!(f.reminder, own);
    let _ = std::fs::remove_dir_all(dir);
}

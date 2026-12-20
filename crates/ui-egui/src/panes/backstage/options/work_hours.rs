// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar › Working hours: when the working day starts and ends, by the half
//! hour (`calendar.workHours`), which the calendar's View › Working hours shows alone.

use quatrelle_engine::{WORK_STEP, time_of_day_text};

use super::work_days::WEEKDAYS;
use super::*;

/// The setting's rows: one set of hours for all the days worked, or (the switch) each day's own.
pub(super) fn work_hours(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let each = s.hours_each_day();
    if !each {
        let about = tl!("Calendar › View › Working hours shows only these; the rest of the day is there again once it's off");
        setting_row(ui, t, false, name(t, tl!("Working hours")), Some(note(t, about)), |ui| {
            hours_choice(ui, t, "work", s.prefs.calendar_look.work_hours(), None, acts);
        });
    }
    let about = tl!("A mailbox is given the earliest start and the latest end");
    setting_row(ui, t, false, name(t, tl!("Different hours each day")), Some(note(t, about)), |ui| {
        let mut on = each;
        if widgets::switch(ui, t, &mut on, tl!("Different hours each day")).changed() {
            acts.push(Action::Run("calendar.workHours", json!({"eachDay": on})));
        }
    });
    if each {
        let worked = s.work_time();
        for d in quatrelle_engine::model::dates::week_days(s.clock.first_day).into_iter().filter(|d| worked.works_on(*d)) {
            let day = WEEKDAYS.get(d as usize).copied().unwrap_or("");
            setting_row(ui, t, false, name(t, tl!(day)), None, |ui| {
                hours_choice(ui, t, &format!("work-{d}"), s.day_hours(d), Some(d), acts);
            });
        }
    }
}

/// From one time to another, each picked in a list by the half hour; a start only before the
/// end, an end only after the start. `day`: the weekday whose own hours they are (none: all's).
fn hours_choice(ui: &mut Ui, t: &Tokens, salt: &str, (start, end): (u16, u16), day: Option<u32>, acts: &mut Vec<Action>) {
    let run = |what: &str, m: u16| {
        let mut params = json!({ what: time_of_day_text(m) });
        if let Some(d) = day {
            params["day"] = json!(d);
        }
        Action::Run("calendar.workHours", params)
    };
    ui.horizontal(|ui| {
        let steps: Vec<u16> = (0..=24 * 60 / WORK_STEP).map(|i| i * WORK_STEP).collect();
        egui::ComboBox::from_id_salt(format!("options-{salt}-start")).width(80.0).selected_text(time_of_day_text(start)).show_ui(ui, |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for m in steps.iter().copied().filter(|m| *m < end) {
                    if ui.selectable_label(m == start, time_of_day_text(m)).clicked() {
                        acts.push(run("start", m));
                    }
                }
            });
        });
        ui.label(RichText::new(tl!("to")).color(t.dim));
        egui::ComboBox::from_id_salt(format!("options-{salt}-end")).width(80.0).selected_text(time_of_day_text(end)).show_ui(ui, |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for m in steps.iter().copied().filter(|m| *m > start) {
                    if ui.selectable_label(m == end, time_of_day_text(m)).clicked() {
                        acts.push(run("end", m));
                    }
                }
            });
        });
    });
}

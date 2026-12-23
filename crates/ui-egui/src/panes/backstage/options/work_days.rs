// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar › Work days: the days of the week worked (`calendar.workHours`
//! `days`), which the work week shows alone, in the order the calendar's weeks go.

use super::*;

/// The weekdays, Monday first, as the interface names them.
pub(super) const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The setting's row: a box for each day of the week, from the week's first day, ticked for those
/// worked, in the language's reading order. The last day worked can't be unticked (a week without
/// work has no work week to show).
pub(super) fn work_days(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let worked = s.work_time();
    let about = tl!("The work week shows these days alone, from the first one worked after a day off");
    setting_row(ui, t, false, name(t, tl!("Work days")), Some(note(t, about)), |ui| {
        in_reading_order(ui, |ui| {
            for d in quatrelle_engine::model::dates::week_days(s.clock.first_day) {
                let day = WEEKDAYS.get(d as usize).copied().unwrap_or("");
                let mut on = worked.works_on(d);
                if widgets::checkbox_wrapped(ui, &mut on, tl!(day)).changed() {
                    let days: Vec<u32> = (0..7).filter(|x| if *x == d { on } else { worked.works_on(*x) }).collect();
                    if !days.is_empty() {
                        acts.push(Action::Run("calendar.workHours", json!({"days": days})));
                    }
                }
            }
        });
    });
}

/// A run of controls in the language's reading order: the first on the side its lines start from
/// (the left in English, the right in Hebrew), wrapped when the row is narrower. A row's controls
/// are laid out from its end (`setting_row`), the other way in a language read from the left:
/// there the run goes in a box as wide as it is, measured first, unseen.
pub(super) fn in_reading_order(ui: &mut Ui, mut add: impl FnMut(&mut Ui)) {
    let rtl = crate::i18n::current().rtl();
    if ui.layout().prefer_right_to_left() == rtl {
        ui.horizontal_wrapped(add);
        return;
    }
    let reading = if rtl { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
    // As wide as the run is on one line: given all the room it wants, laid out once, not drawn.
    let room = egui::Rect::from_min_size(ui.available_rect_before_wrap().min, vec2(4096.0, 64.0));
    let mut sized = ui.new_child(egui::UiBuilder::new().id_salt("reading-order-size").max_rect(room).layout(reading).sizing_pass().invisible());
    add(&mut sized);
    let one_line = sized.min_rect().width();
    let wide = if one_line.is_finite() { one_line.clamp(0.0, ui.available_width().max(0.0)) } else { ui.available_width().max(0.0) };
    ui.allocate_ui_with_layout(vec2(wide, ui.spacing().interact_size.y), reading.with_main_wrap(true), add);
}

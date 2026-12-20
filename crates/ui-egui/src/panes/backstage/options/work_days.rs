// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar › Work days: the days of the week worked (`calendar.workHours`
//! `days`), which the work week shows alone, in the order the calendar's weeks go.

use super::*;

/// The weekdays, Monday first, as the interface names them.
pub(super) const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The setting's row: a box for each day of the week, from the week's first day, ticked for those
/// worked. The last day
/// worked can't be unticked (a week without work has no work week to show).
pub(super) fn work_days(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let worked = s.work_time();
    let about = tl!("The work week shows these days alone, from the first one worked after a day off");
    setting_row(ui, t, false, name(t, tl!("Work days")), Some(note(t, about)), |ui| {
        ui.horizontal_wrapped(|ui| {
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

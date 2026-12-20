// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar › First day of week: the day the calendar's weeks start on
//! (`calendar.firstDay`), the interface language's unless one is chosen.

use super::work_days::WEEKDAYS;
use super::*;

/// The setting's row: a list of the seven days and the language's own.
pub(super) fn week_start(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let about = tl!("The calendar's weeks start on it");
    setting_row(ui, t, false, name(t, tl!("First day of week")), Some(note(t, about)), |ui| {
        let day_name = |d: u8| tl!(WEEKDAYS.get(usize::from(d)).copied().unwrap_or("Monday"));
        let chosen = s.prefs.calendar_look.first_day.filter(|d| *d < 7);
        let shown = match chosen {
            Some(d) => day_name(d).to_string(),
            None => tf!("{day} (as the interface language)", day = day_name(s.first_day())),
        };
        egui::ComboBox::from_id_salt("first-day-of-week")
            .width(260.0)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_none(), tl!("As the interface language")).clicked() && chosen.is_some() {
                    acts.push(Action::Run("calendar.firstDay", json!({"day": null})));
                }
                for d in 0..7u8 {
                    if ui.selectable_label(chosen == Some(d), day_name(d)).clicked() && chosen != Some(d) {
                        acts.push(Action::Run("calendar.firstDay", json!({"day": d})));
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(tl!("First day of week"));
    });
}

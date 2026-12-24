// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar: the reminder a new appointment starts with, and a new event that
//! lasts all day (`calendar.defaultReminder`), or none.

use super::*;
use crate::pim_dialogs::REMINDER_CHOICES;

/// The setting's rows.
pub(super) fn reminders(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let d = &s.prefs.defaults;
    row(ui, t, tl!("Reminder for new appointments"), "minutes", d.reminder, acts);
    row(ui, t, tl!("Reminder for new all-day events"), "allDay", d.all_day_reminder, acts);
}

fn row(ui: &mut Ui, t: &Tokens, label: &str, which: &'static str, now: Option<i64>, acts: &mut Vec<Action>) {
    let text = |m: Option<i64>| m.map_or_else(|| tl!("None").to_string(), crate::calendar::reminder_text);
    setting_row(ui, t, false, name(t, label), None, |ui| {
        egui::ComboBox::from_id_salt(("default-reminder", which))
            .width(200.0)
            .selected_text(text(now))
            .show_ui(ui, |ui| {
                let offered = std::iter::once(None).chain(REMINDER_CHOICES.into_iter().map(Some));
                // One set by a command that isn't offered is in the list too.
                for m in Some(now).filter(|m| m.is_some_and(|m| !REMINDER_CHOICES.contains(&m))).into_iter().chain(offered) {
                    if ui.selectable_label(m == now, text(m)).clicked() && m != now {
                        acts.push(Action::Run("calendar.defaultReminder", json!({which: m})));
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(label);
    });
}

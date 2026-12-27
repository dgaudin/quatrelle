// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An appointment window's reminder: how long before it starts, or none. A new event's is the
//! default for what it is (File › Options › Calendar), a time in the day or all day, until one is
//! chosen.

use super::*;

impl EventForm {
    /// Whether it lasts all day was changed: a new event whose reminder nobody chose takes the
    /// default for what it is now, as Outlook does.
    pub(crate) fn follow_all_day(&mut self, s: &Session) {
        if self.uid.is_none() && !self.reminder_chosen {
            self.reminder = s.prefs.defaults.reminder_for(self.all_day);
        }
    }
}

/// Outlook's reminder: how long before it starts, or none.
pub(in crate::dialogs::pim_dialogs) fn reminder_choice(ui: &mut Ui, f: &mut EventForm, width: f32) {
    let label = |m: Option<i64>| match m {
        None => tl!("None").to_string(),
        Some(m) => crate::calendar::reminder_text(m),
    };
    let mut choices: Vec<Option<i64>> = std::iter::once(None).chain(REMINDER_CHOICES.iter().map(|m| Some(*m))).collect();
    // One set elsewhere (another app, a server) stays offered as it is.
    if !choices.contains(&f.reminder) {
        choices.push(f.reminder);
    }
    egui::ComboBox::from_id_salt("event-reminder")
        .width(width)
        .selected_text(label(f.reminder))
        .show_ui(ui, |ui| {
            for c in choices {
                if ui.selectable_value(&mut f.reminder, c, label(c)).clicked() {
                    f.reminder_chosen = true;
                }
            }
        })
        .response
        .accessible_name(tl!("Reminder"));
}
